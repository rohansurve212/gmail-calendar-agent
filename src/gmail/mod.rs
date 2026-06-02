use anyhow::{Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::{TimeZone, Utc};
use reqwest::Client;
use serde::Deserialize;

use crate::auth::GoogleAuth;
use crate::config::GoogleConfig;
use crate::models::Email;

const GMAIL_API_BASE: &str = "https://gmail.googleapis.com/gmail/v1/users/me";

/// Client for interacting with the Gmail REST API.
pub struct GmailClient {
    http: Client,
    auth: GoogleAuth,
    config: GoogleConfig,
}

// ── Gmail API response types ────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct MessageListResponse {
    messages: Option<Vec<MessageRef>>,
    #[allow(dead_code)]
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MessageRef {
    id: String,
    #[allow(dead_code)]
    #[serde(rename = "threadId")]
    thread_id: String,
}

#[derive(Debug, Deserialize)]
struct MessageDetail {
    id: String,
    #[serde(rename = "threadId")]
    thread_id: String,
    #[serde(rename = "labelIds")]
    label_ids: Option<Vec<String>>,
    payload: Option<Payload>,
    #[serde(rename = "internalDate")]
    internal_date: Option<String>,
    snippet: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Payload {
    #[serde(default)]
    headers: Vec<Header>,
    body: Option<Body>,
    parts: Option<Vec<Part>>,
    #[serde(rename = "mimeType")]
    mime_type: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Header {
    name: String,
    value: String,
}

#[derive(Debug, Deserialize)]
struct Body {
    data: Option<String>,
    #[allow(dead_code)]
    size: u64,
}

#[derive(Debug, Deserialize)]
struct Part {
    #[serde(rename = "mimeType")]
    mime_type: Option<String>,
    body: Option<Body>,
    parts: Option<Vec<Part>>,
}

impl GmailClient {
    pub fn new(auth: GoogleAuth, config: GoogleConfig) -> Self {
        Self {
            http: Client::new(),
            auth,
            config,
        }
    }

    /// Fetch unread emails from the configured labels.
    pub async fn fetch_unread_emails(&self, after_epoch: Option<i64>) -> Result<Vec<Email>> {
        let token = self.auth.access_token().await?;

        // Build the Gmail search query: from the watched labels, unread only.
        let label_query = self
            .config
            .watch_labels
            .iter()
            .map(|l| format!("label:{}", l))
            .collect::<Vec<_>>()
            .join(" OR ");

        let mut query = format!("is:unread ({})", label_query);

        // If we have a previous checkpoint, only fetch newer emails.
        if let Some(epoch) = after_epoch {
            query.push_str(&format!(" after:{}", epoch));
        }

        tracing::info!(query = %query, "Fetching emails from Gmail");

        // List message IDs matching our query.
        let list_url = format!("{}/messages", GMAIL_API_BASE);
        let resp = self
            .http
            .get(&list_url)
            .bearer_auth(&token)
            .query(&[
                ("q", query.as_str()),
                (
                    "maxResults",
                    &self.config.max_emails_per_cycle.to_string(),
                ),
            ])
            .send()
            .await
            .context("Failed to list Gmail messages")?;

        let list: MessageListResponse = resp
            .json()
            .await
            .context("Failed to parse Gmail message list")?;

        let message_refs = match list.messages {
            Some(msgs) if !msgs.is_empty() => msgs,
            _ => {
                tracing::info!("No unread emails found");
                return Ok(vec![]);
            }
        };

        tracing::info!(count = message_refs.len(), "Found unread emails");

        // Fetch full details for each message.
        let mut emails = Vec::with_capacity(message_refs.len());
        for msg_ref in &message_refs {
            match self.fetch_message_detail(&token, &msg_ref.id).await {
                Ok(email) => emails.push(email),
                Err(e) => {
                    tracing::warn!(
                        message_id = %msg_ref.id,
                        error = %e,
                        "Skipping email due to fetch error"
                    );
                }
            }
        }

        Ok(emails)
    }

    /// Fetch the full detail of a single message and convert to our Email model.
    async fn fetch_message_detail(&self, token: &str, message_id: &str) -> Result<Email> {
        let url = format!("{}/messages/{}", GMAIL_API_BASE, message_id);

        let resp = self
            .http
            .get(&url)
            .bearer_auth(token)
            .query(&[("format", "full")])
            .send()
            .await
            .context("Failed to fetch message detail")?;

        let resp_text = resp
            .text()
            .await
            .context("Failed to read message detail response")?;

        let detail: MessageDetail = serde_json::from_str(&resp_text)
            .context(format!(
                "Failed to parse message detail for {}. First 500 chars: {}",
                message_id,
                &resp_text[..resp_text.len().min(500)]
            ))?;

        // Extract headers from payload (if present).
        let headers = detail
            .payload
            .as_ref()
            .map(|p| &p.headers[..])
            .unwrap_or(&[]);

        let subject = Self::find_header(headers, "Subject")
            .unwrap_or_else(|| "(no subject)".into());
        let from = Self::find_header(headers, "From")
            .unwrap_or_else(|| "(unknown)".into());
        let to = Self::find_header(headers, "To")
            .unwrap_or_else(|| "(unknown)".into());

        // Extract body text, falling back to snippet.
        let body = if let Some(ref payload) = detail.payload {
            Self::extract_body(payload).unwrap_or_default()
        } else {
            detail.snippet.clone().unwrap_or_default()
        };

        // Parse internal date (milliseconds since epoch).
        let received_at = detail
            .internal_date
            .as_deref()
            .and_then(|d| d.parse::<i64>().ok())
            .and_then(|ms| Utc.timestamp_millis_opt(ms).single())
            .unwrap_or_else(Utc::now);

        Ok(Email {
            id: detail.id,
            thread_id: detail.thread_id,
            subject,
            from,
            to,
            body,
            received_at,
            labels: detail.label_ids.unwrap_or_default(),
        })
    }
    
    /// Add a label to a message (e.g., to mark as processed).
    pub async fn add_label(&self, message_id: &str, label_id: &str) -> Result<()> {
        let token = self.auth.access_token().await?;
        let url = format!("{}/messages/{}/modify", GMAIL_API_BASE, message_id);

        self.http
            .post(&url)
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "addLabelIds": [label_id],
            }))
            .send()
            .await
            .context("Failed to add label to message")?;

        Ok(())
    }

    /// Mark a message as read by removing the UNREAD label.
    pub async fn mark_as_read(&self, message_id: &str) -> Result<()> {
        let token = self.auth.access_token().await?;
        let url = format!("{}/messages/{}/modify", GMAIL_API_BASE, message_id);

        self.http
            .post(&url)
            .bearer_auth(&token)
            .json(&serde_json::json!({
                "removeLabelIds": ["UNREAD"],
            }))
            .send()
            .await
            .context("Failed to mark message as read")?;

        Ok(())
    }

    // ── Helpers ──────────────────────────────────────────────────────

    fn find_header(headers: &[Header], name: &str) -> Option<String> {
        headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.clone())
    }

    /// Recursively extract the plain text body from a MIME message.
    fn extract_body(payload: &Payload) -> Result<String> {
        // Try to find text/plain in parts first.
        if let Some(parts) = &payload.parts {
            if let Some(text) = Self::find_text_in_parts(parts) {
                return Ok(text);
            }
        }

        // Fall back to top-level body.
        if let Some(body) = &payload.body {
            if let Some(data) = &body.data {
                let decoded = URL_SAFE_NO_PAD
                    .decode(data)
                    .context("Failed to base64-decode message body")?;
                let text = String::from_utf8_lossy(&decoded).to_string();

                // If the top-level is HTML, convert to plain text.
                if payload
                    .mime_type
                    .as_deref()
                    .map_or(false, |m| m.contains("html"))
                {
                    return Ok(html2text::from_read(text.as_bytes(), 80));
                }

                return Ok(text);
            }
        }

        Ok(String::new())
    }

    /// Recursively search MIME parts for text/plain content.
    fn find_text_in_parts(parts: &[Part]) -> Option<String> {
        for part in parts {
            if let Some(mime) = &part.mime_type {
                if mime == "text/plain" {
                    if let Some(body) = &part.body {
                        if let Some(data) = &body.data {
                            if let Ok(decoded) = URL_SAFE_NO_PAD.decode(data) {
                                return Some(String::from_utf8_lossy(&decoded).to_string());
                            }
                        }
                    }
                }
            }

            // Recurse into nested parts.
            if let Some(sub_parts) = &part.parts {
                if let Some(text) = Self::find_text_in_parts(sub_parts) {
                    return Some(text);
                }
            }
        }
        None
    }
}
