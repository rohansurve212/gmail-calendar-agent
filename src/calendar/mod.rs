use anyhow::{Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::auth::GoogleAuth;
use crate::config::GoogleConfig;
use crate::models::{CalendarEventResult, ExtractedEvent};

const CALENDAR_API_BASE: &str = "https://www.googleapis.com/calendar/v3";

/// Client for creating events in Google Calendar.
pub struct CalendarClient {
    http: Client,
    auth: GoogleAuth,
    config: GoogleConfig,
}

// ── Google Calendar API types ───────────────────────────────────────

#[derive(Debug, Serialize)]
struct CalendarEvent {
    summary: String,
    description: String,
    start: EventDateTime,
    end: EventDateTime,
    #[serde(skip_serializing_if = "Option::is_none")]
    location: Option<String>,
    reminders: EventReminders,
}

#[derive(Debug, Serialize)]
struct EventDateTime {
    /// For timed events: ISO 8601 datetime with timezone.
    #[serde(rename = "dateTime", skip_serializing_if = "Option::is_none")]
    date_time: Option<String>,
    /// For all-day events: date only (YYYY-MM-DD).
    #[serde(skip_serializing_if = "Option::is_none")]
    date: Option<String>,
    /// IANA timezone identifier.
    #[serde(rename = "timeZone", skip_serializing_if = "Option::is_none")]
    time_zone: Option<String>,
}

#[derive(Debug, Serialize)]
struct EventReminders {
    #[serde(rename = "useDefault")]
    use_default: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    overrides: Option<Vec<ReminderOverride>>,
}

#[derive(Debug, Serialize)]
struct ReminderOverride {
    method: String,
    minutes: u32,
}

#[derive(Debug, Deserialize)]
struct CalendarEventResponse {
    id: String,
    #[serde(rename = "htmlLink")]
    html_link: String,
    summary: Option<String>,
}

impl CalendarClient {
    pub fn new(auth: GoogleAuth, config: GoogleConfig) -> Self {
        Self {
            http: Client::new(),
            auth,
            config,
        }
    }

    /// Create a calendar event with reminders from an extracted event.
    pub async fn create_event(
        &self,
        event: &ExtractedEvent,
        reminder_minutes: &[u32],
        source_email_subject: &str,
    ) -> Result<CalendarEventResult> {
        let token = self.auth.access_token().await?;

        let description = format!(
            "{}\n\n---\nAuto-created by Gmail Calendar Agent\nSource email: {}",
            event.description, source_email_subject
        );

        let (start, end) = self.build_event_times(event)?;

        let reminders = EventReminders {
            use_default: false,
            overrides: Some(
                reminder_minutes
                    .iter()
                    .map(|&mins| ReminderOverride {
                        method: "popup".to_string(),
                        minutes: mins,
                    })
                    .collect(),
            ),
        };

        let calendar_event = CalendarEvent {
            summary: event.title.clone(),
            description,
            start,
            end,
            location: event.location.clone(),
            reminders,
        };

        let url = format!(
            "{}/calendars/{}/events",
            CALENDAR_API_BASE, self.config.calendar_id
        );

        tracing::info!(
            title = %event.title,
            start = %event.start_time,
            "Creating calendar event"
        );

        let resp = self
            .http
            .post(&url)
            .bearer_auth(&token)
            .json(&calendar_event)
            .send()
            .await
            .context("Failed to create calendar event")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("Calendar API error ({}): {}", status, body);
        }

        let created: CalendarEventResponse = resp
            .json()
            .await
            .context("Failed to parse calendar event response")?;

        tracing::info!(
            event_id = %created.id,
            link = %created.html_link,
            "Calendar event created successfully"
        );

        Ok(CalendarEventResult {
            event_id: created.id,
            html_link: created.html_link,
            summary: created.summary.unwrap_or_else(|| event.title.clone()),
        })
    }

    /// Build start/end EventDateTime structs, handling all-day vs timed events.
    fn build_event_times(
        &self,
        event: &ExtractedEvent,
    ) -> Result<(EventDateTime, EventDateTime)> {
        if event.all_day {
            // All-day events use date-only format (YYYY-MM-DD).
            let start_date = event
                .start_time
                .split('T')
                .next()
                .unwrap_or(&event.start_time)
                .to_string();

            let end_date = event
                .end_time
                .as_ref()
                .map(|e| e.split('T').next().unwrap_or(e).to_string())
                .unwrap_or_else(|| start_date.clone());

            Ok((
                EventDateTime {
                    date_time: None,
                    date: Some(start_date),
                    time_zone: None,
                },
                EventDateTime {
                    date_time: None,
                    date: Some(end_date),
                    time_zone: None,
                },
            ))
        } else {
            // Timed events use full datetime.
            let end_time = event.end_time.clone().unwrap_or_else(|| {
                // Default to start + 1 hour if no end time specified.
                // Simple approach: try to parse and add an hour.
                if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(&event.start_time) {
                    (dt + chrono::Duration::hours(1)).to_rfc3339()
                } else {
                    event.start_time.clone()
                }
            });

            Ok((
                EventDateTime {
                    date_time: Some(event.start_time.clone()),
                    date: None,
                    time_zone: None,
                },
                EventDateTime {
                    date_time: Some(end_time),
                    date: None,
                    time_zone: None,
                },
            ))
        }
    }
}
