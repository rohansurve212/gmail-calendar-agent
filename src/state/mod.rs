use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Maximum number of processed emails to keep in memory for the dashboard.
const MAX_HISTORY: usize = 200;

/// Shared application state accessible by both the scheduler and the API.
pub type SharedState = Arc<RwLock<AppState>>;

/// Creates a new shared state instance.
pub fn new_shared_state() -> SharedState {
    Arc::new(RwLock::new(AppState::default()))
}

/// Central state that tracks everything the dashboard needs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppState {
    /// Whether the agent is currently running a cycle.
    pub is_running: bool,

    /// Total number of completed cycles.
    pub cycles_completed: u64,

    /// Timestamp of the last completed cycle.
    pub last_cycle_at: Option<DateTime<Utc>>,

    /// Aggregate statistics.
    pub stats: AgentStats,

    /// Recent email processing results (newest first).
    pub email_history: VecDeque<EmailRecord>,

    /// Any errors from the most recent cycle.
    pub last_errors: Vec<String>,

    /// Timestamp (epoch seconds) of the newest email processed.
    /// Used to fetch only newer emails on the next cycle.
    pub last_processed_epoch: Option<i64>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            is_running: false,
            cycles_completed: 0,
            last_cycle_at: None,
            stats: AgentStats::default(),
            email_history: VecDeque::new(),
            last_errors: Vec::new(),
            last_processed_epoch: None,
        }
    }
}

impl AppState {
    /// Push a new email record, keeping history bounded.
    pub fn push_email_record(&mut self, record: EmailRecord) {
        self.email_history.push_front(record);
        while self.email_history.len() > MAX_HISTORY {
            self.email_history.pop_back();
        }
    }
}

/// Aggregate counters for the dashboard stat cards.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AgentStats {
    pub emails_processed: u64,
    pub events_created: u64,
    pub emails_skipped: u64,
    pub errors: u64,
}

/// A single email's processing result, shown in the dashboard list.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmailRecord {
    /// Gmail message ID.
    pub id: String,

    /// Email subject.
    pub subject: String,

    /// Sender.
    pub from: String,

    /// When the email was received.
    pub received_at: DateTime<Utc>,

    /// Gmail labels.
    pub labels: Vec<String>,

    /// Processing status.
    pub status: EmailStatus,

    /// Events extracted from this email (empty if none).
    pub events: Vec<EventRecord>,

    /// When this email was processed by the agent.
    pub processed_at: DateTime<Utc>,
}

/// Processing outcome for an email.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EmailStatus {
    Processed,
    Skipped,
    Pending,
    Error,
}

/// An extracted event with its calendar creation status.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventRecord {
    pub title: String,
    pub start_time: String,
    pub end_time: Option<String>,
    pub location: Option<String>,
    pub confidence: f64,
    pub calendar_status: CalendarStatus,
    /// Google Calendar event ID, if created.
    pub calendar_event_id: Option<String>,
    /// Google Calendar HTML link, if created.
    pub calendar_link: Option<String>,
}

/// Whether the calendar event was successfully created.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CalendarStatus {
    Created,
    Pending,
    Failed,
    DryRun,
    Skipped,
}
