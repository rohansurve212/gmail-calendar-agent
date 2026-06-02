use std::sync::Arc;
use anyhow::Result;
use tokio::sync::Notify;

use crate::config::AppConfig;
use crate::gmail::GmailClient;
use crate::extractor::EventExtractor;
use crate::calendar::CalendarClient;
use crate::state::{
    CalendarStatus, EmailRecord, EmailStatus, EventRecord, SharedState,
};

/// Orchestrates the email-to-calendar pipeline.
pub struct AgentScheduler {
    gmail: GmailClient,
    extractor: EventExtractor,
    calendar: CalendarClient,
    config: AppConfig,
    /// In-memory set of processed email IDs (persisted to disk in future iteration).
    processed_ids: std::collections::HashSet<String>,
    /// Shared state for the API/dashboard.
    state: SharedState,
    /// Notifier to trigger an immediate cycle from the API.
    trigger: Arc<Notify>,
}

impl AgentScheduler {
    pub fn new(
        gmail: GmailClient,
        extractor: EventExtractor,
        calendar: CalendarClient,
        config: AppConfig,
        state: SharedState,
        trigger: Arc<Notify>,
    ) -> Self {
        Self {
            gmail,
            extractor,
            calendar,
            config,
            processed_ids: std::collections::HashSet::new(),
            state,
            trigger,
        }
    }

    /// Run the agent — either once or in a continuous polling loop.
    pub async fn run(&mut self) -> Result<()> {
        if self.config.agent.run_once {
            tracing::info!("Running single cycle");
            self.run_cycle().await?;
        } else {
            tracing::info!(
                interval_secs = self.config.agent.poll_interval_secs,
                "Starting continuous polling"
            );
            self.run_loop().await?;
        }
        Ok(())
    }

    /// Continuous polling loop with graceful shutdown on Ctrl+C.
    async fn run_loop(&mut self) -> Result<()> {
        let shutdown = Arc::new(Notify::new());
        let shutdown_clone = shutdown.clone();

        // Listen for Ctrl+C.
        tokio::spawn(async move {
            tokio::signal::ctrl_c()
                .await
                .expect("Failed to listen for Ctrl+C");
            tracing::info!("Shutdown signal received");
            shutdown_clone.notify_one();
        });

        loop {
            if let Err(e) = self.run_cycle().await {
                tracing::error!(error = %e, "Cycle failed — will retry next interval");
                let mut s = self.state.write().await;
                s.last_errors.push(format!("{}", e));
            }

            let interval =
                tokio::time::Duration::from_secs(self.config.agent.poll_interval_secs);

            tokio::select! {
                _ = tokio::time::sleep(interval) => {
                    tracing::debug!("Starting next polling cycle");
                }
                _ = self.trigger.notified() => {
                    tracing::info!("Manual cycle triggered from dashboard");
                }
                _ = shutdown.notified() => {
                    tracing::info!("Shutting down gracefully");
                    break;
                }
            }
        }

        Ok(())
    }

    /// Execute one full cycle: fetch → extract → create events.
    async fn run_cycle(&mut self) -> Result<()> {
        tracing::info!("=== Starting processing cycle ===");

        // // Clear processed IDs so we reprocess all emails (testing mode).
        // self.processed_ids.clear();

        // Mark as running.
        {
            let mut s = self.state.write().await;
            s.is_running = true;
            s.last_errors.clear();
        }

        // 1. Fetch unread emails (only newer than last checkpoint).
        let after_epoch = {
            let s = self.state.read().await;
            s.last_processed_epoch
        };
        // let after_epoch: Option<i64> = None;
        let emails = self.gmail.fetch_unread_emails(after_epoch).await?;
        tracing::info!(count = emails.len(), "Fetched emails");

        let mut total_events_created = 0;

        for email in &emails {
            // Skip already-processed emails.
            if self.processed_ids.contains(&email.id) {
                tracing::debug!(email_id = %email.id, "Skipping already-processed email");
                continue;
            }

            tracing::info!(
                email_id = %email.id,
                subject = %email.subject,
                from = %email.from,
                "Processing email"
            );

            // 2. Extract events using Claude.
            let extraction = match self.extractor.extract_events(email).await {
                Ok(result) => result,
                Err(e) => {
                    tracing::error!(
                        email_id = %email.id,
                        error = %e,
                        "Event extraction failed"
                    );

                    // Record error in state.
                    let mut s = self.state.write().await;
                    s.stats.errors += 1;
                    s.push_email_record(EmailRecord {
                        id: email.id.clone(),
                        subject: email.subject.clone(),
                        from: email.from.clone(),
                        received_at: email.received_at,
                        labels: email.labels.clone(),
                        status: EmailStatus::Error,
                        events: vec![],
                        processed_at: chrono::Utc::now(),
                    });

                    continue;
                }
            };

            if !extraction.has_events {
                tracing::info!(
                    email_id = %email.id,
                    reason = %extraction.reasoning,
                    "No events found in email"
                );

                // Record as skipped.
                let mut s = self.state.write().await;
                s.stats.emails_skipped += 1;
                s.push_email_record(EmailRecord {
                    id: email.id.clone(),
                    subject: email.subject.clone(),
                    from: email.from.clone(),
                    received_at: email.received_at,
                    labels: email.labels.clone(),
                    status: EmailStatus::Skipped,
                    events: vec![],
                    processed_at: chrono::Utc::now(),
                });

                self.processed_ids.insert(email.id.clone());
                continue;
            }

            // 3. Create calendar events.
            let mut event_records = Vec::new();

            for event in &extraction.events {
                // Skip low-confidence extractions.
                if event.confidence < 0.5 {
                    tracing::warn!(
                        title = %event.title,
                        confidence = event.confidence,
                        "Skipping low-confidence event"
                    );
                    event_records.push(EventRecord {
                        title: event.title.clone(),
                        start_time: event.start_time.clone(),
                        end_time: event.end_time.clone(),
                        location: event.location.clone(),
                        confidence: event.confidence,
                        calendar_status: CalendarStatus::Skipped,
                        calendar_event_id: None,
                        calendar_link: None,
                    });
                    continue;
                }

                if self.config.agent.dry_run {
                    tracing::info!(
                        title = %event.title,
                        start = %event.start_time,
                        end = ?event.end_time,
                        location = ?event.location,
                        confidence = event.confidence,
                        "[DRY RUN] Would create calendar event"
                    );
                    event_records.push(EventRecord {
                        title: event.title.clone(),
                        start_time: event.start_time.clone(),
                        end_time: event.end_time.clone(),
                        location: event.location.clone(),
                        confidence: event.confidence,
                        calendar_status: CalendarStatus::DryRun,
                        calendar_event_id: None,
                        calendar_link: None,
                    });
                    continue;
                }

                match self
                    .calendar
                    .create_event(
                        event,
                        &self.config.agent.default_reminder_minutes,
                        &email.subject,
                    )
                    .await
                {
                    Ok(result) => {
                        tracing::info!(
                            event_id = %result.event_id,
                            title = %result.summary,
                            link = %result.html_link,
                            "✅ Calendar event created"
                        );
                        event_records.push(EventRecord {
                            title: event.title.clone(),
                            start_time: event.start_time.clone(),
                            end_time: event.end_time.clone(),
                            location: event.location.clone(),
                            confidence: event.confidence,
                            calendar_status: CalendarStatus::Created,
                            calendar_event_id: Some(result.event_id),
                            calendar_link: Some(result.html_link),
                        });
                        total_events_created += 1;
                    }
                    Err(e) => {
                        tracing::error!(
                            title = %event.title,
                            error = %e,
                            "Failed to create calendar event"
                        );
                        event_records.push(EventRecord {
                            title: event.title.clone(),
                            start_time: event.start_time.clone(),
                            end_time: event.end_time.clone(),
                            location: event.location.clone(),
                            confidence: event.confidence,
                            calendar_status: CalendarStatus::Failed,
                            calendar_event_id: None,
                            calendar_link: None,
                        });
                    }
                }
            }

            // 4. Post-processing: mark email as read, add label.
            if self.config.agent.mark_as_read {
                if let Err(e) = self.gmail.mark_as_read(&email.id).await {
                    tracing::warn!(error = %e, "Failed to mark email as read");
                }
            }

            if let Some(ref label) = self.config.agent.processed_label {
                if let Err(e) = self.gmail.add_label(&email.id, label).await {
                    tracing::warn!(error = %e, "Failed to add processed label");
                }
            }

            // Record in shared state.
            {
                let mut s = self.state.write().await;
                s.stats.emails_processed += 1;
                s.stats.events_created += event_records
                    .iter()
                    .filter(|e| matches!(e.calendar_status, CalendarStatus::Created))
                    .count() as u64;
                s.push_email_record(EmailRecord {
                    id: email.id.clone(),
                    subject: email.subject.clone(),
                    from: email.from.clone(),
                    received_at: email.received_at,
                    labels: email.labels.clone(),
                    status: EmailStatus::Processed,
                    events: event_records,
                    processed_at: chrono::Utc::now(),
                });
            }

            self.processed_ids.insert(email.id.clone());

            tracing::debug!(email_id = %email.id, "Processed email recorded");
        }

        // Mark cycle complete and update the checkpoint to the newest email.
        {
            let mut s = self.state.write().await;
            s.is_running = false;
            s.cycles_completed += 1;
            s.last_cycle_at = Some(chrono::Utc::now());

            // Update checkpoint to the newest email timestamp in this batch.
            if let Some(newest) = emails.iter().map(|e| e.received_at.timestamp()).max() {
                let current = s.last_processed_epoch.unwrap_or(0);
                if newest > current {
                    s.last_processed_epoch = Some(newest);
                    tracing::debug!(epoch = newest, "Updated checkpoint to newest email");
                }
            }
        }

        tracing::info!(
            total_events = total_events_created,
            "=== Cycle complete ==="
        );

        Ok(())
    }
}
