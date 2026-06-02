use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Represents a raw email fetched from Gmail.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Email {
    /// Gmail message ID.
    pub id: String,

    /// Gmail thread ID.
    pub thread_id: String,

    /// Email subject line.
    pub subject: String,

    /// Sender address.
    pub from: String,

    /// Recipient address.
    pub to: String,

    /// Email body as plain text (decoded from base64, HTML stripped).
    pub body: String,

    /// When the email was received.
    pub received_at: DateTime<Utc>,

    /// Original labels on the message.
    pub labels: Vec<String>,
}

/// An event extracted from an email by the LLM.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedEvent {
    /// Short title for the event.
    pub title: String,

    /// Longer description or context from the email.
    pub description: String,

    /// Event start time (ISO 8601).
    pub start_time: String,

    /// Event end time (ISO 8601). If not specified, defaults to start + 1 hour.
    pub end_time: Option<String>,

    /// Location if mentioned.
    pub location: Option<String>,

    /// Whether the event spans an entire day.
    pub all_day: bool,

    /// Confidence score from the LLM (0.0 - 1.0).
    pub confidence: f64,
}

/// Response from the LLM event extraction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractionResult {
    /// Whether any events were found in the email.
    pub has_events: bool,

    /// Extracted events.
    pub events: Vec<ExtractedEvent>,

    /// Brief reasoning from the LLM about its extraction.
    pub reasoning: String,
}

/// Result of creating a calendar event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarEventResult {
    /// Google Calendar event ID.
    pub event_id: String,

    /// Link to the event in Google Calendar.
    pub html_link: String,

    /// The event title as created.
    pub summary: String,
}


// #[derive(Debug, Clone, Serialize, Deserialize)]
// pub struct ProcessedRecord {
//     /// Gmail message ID.
//     pub email_id: String,

//     /// When the email was processed.
//     pub processed_at: DateTime<Utc>,

//     /// Number of events extracted.
//     pub events_created: usize,

//     /// Calendar event IDs created from this email.
//     pub calendar_event_ids: Vec<String>,
// }
