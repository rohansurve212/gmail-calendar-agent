use anyhow::{Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::config::AnthropicConfig;
use crate::models::{Email, ExtractionResult};

const ANTHROPIC_API_URL: &str = "https://api.anthropic.com/v1/messages";

/// Uses the Anthropic API (Claude) to extract scheduled events from email content.
pub struct EventExtractor {
    http: Client,
    config: AnthropicConfig,
}

// ── Anthropic API request/response types ────────────────────────────

#[derive(Debug, Serialize)]
struct AnthropicRequest {
    model: String,
    max_tokens: u32,
    system: String,
    messages: Vec<Message>,
}

#[derive(Debug, Serialize)]
struct Message {
    role: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct AnthropicResponse {
    content: Vec<ContentBlock>,
}

#[derive(Debug, Deserialize)]
struct ContentBlock {
    #[serde(rename = "type")]
    block_type: String,
    text: Option<String>,
}

impl EventExtractor {
    pub fn new(config: AnthropicConfig) -> Self {
        Self {
            http: Client::new(),
            config,
        }
    }

    /// Analyze an email and extract any scheduled events.
    pub async fn extract_events(&self, email: &Email) -> Result<ExtractionResult> {
        let system_prompt = Self::build_system_prompt();
        let user_prompt = Self::build_user_prompt(email);

        let request = AnthropicRequest {
            model: self.config.model.clone(),
            max_tokens: self.config.max_tokens,
            system: system_prompt,
            messages: vec![Message {
                role: "user".into(),
                content: user_prompt,
            }],
        };

        tracing::debug!(
            email_id = %email.id,
            subject = %email.subject,
            "Sending email to Claude for event extraction"
        );

        let resp = self
            .http
            .post(ANTHROPIC_API_URL)
            .header("x-api-key", &self.config.api_key)
            .header("anthropic-version", "2023-06-01")
            .header("content-type", "application/json")
            .json(&request)
            .send()
            .await
            .context("Failed to call Anthropic API")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("Anthropic API error ({}): {}", status, body);
        }

        let api_resp: AnthropicResponse = resp
            .json()
            .await
            .context("Failed to parse Anthropic API response")?;

        // Extract the text content from the response.
        let response_text = api_resp
            .content
            .iter()
            .filter_map(|block| {
                if block.block_type == "text" {
                    block.text.clone()
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("");

        // Parse the JSON response from Claude.
        let extraction: ExtractionResult = Self::parse_extraction(&response_text)
            .context("Failed to parse event extraction from Claude's response")?;

        tracing::info!(
            email_id = %email.id,
            has_events = extraction.has_events,
            event_count = extraction.events.len(),
            "Event extraction complete"
        );

        Ok(extraction)
    }

    fn build_system_prompt() -> String {
        r#"You are an AI assistant that extracts scheduled events from emails. 
Your job is to carefully read an email and identify any events, meetings, 
appointments, deadlines, or scheduled activities mentioned in it.

You MUST respond with ONLY valid JSON matching this exact schema — no 
markdown fences, no extra text, no preamble:

{
  "has_events": true/false,
  "events": [
    {
      "title": "Short descriptive title for the event",
      "description": "Context and details from the email",
      "start_time": "ISO 8601 datetime string (e.g., 2025-06-15T14:00:00-04:00)",
      "end_time": "ISO 8601 datetime string or null if not specified",
      "location": "Location string or null",
      "all_day": false,
      "confidence": 0.95
    }
  ],
  "reasoning": "Brief explanation of what you found or why no events were detected"
}

Rules:
- Only extract events with specific dates/times mentioned or clearly implied.
- If a date is relative (e.g., "next Tuesday"), resolve it relative to the 
  email's received date provided in the context.
- Set confidence between 0.0 and 1.0 based on how clearly the event is defined.
- If no events are found, return has_events: false with an empty events array.
- For all-day events (e.g., "June 15th" with no time), set all_day: true and 
  use the date with T00:00:00 as start_time.
- Always include timezone offset when available; default to the timezone 
  indicated in the email headers or body.
- Do NOT extract events that have clearly already passed relative to the 
  email date.
- Do NOT invent events that aren't in the email."#
            .to_string()
    }

    fn build_user_prompt(email: &Email) -> String {
        format!(
            r#"Analyze this email for scheduled events.

--- EMAIL METADATA ---
From: {}
To: {}
Subject: {}
Received: {}

--- EMAIL BODY ---
{}
--- END ---

Extract any scheduled events as JSON."#,
            email.from,
            email.to,
            email.subject,
            email.received_at.to_rfc3339(),
            email.body
        )
    }

    /// Parse the extraction JSON from Claude's response text.
    /// Handles potential markdown code fences around the JSON.
    fn parse_extraction(text: &str) -> Result<ExtractionResult> {
        let cleaned = text
            .trim()
            .trim_start_matches("```json")
            .trim_start_matches("```")
            .trim_end_matches("```")
            .trim();

        serde_json::from_str(cleaned).context("Invalid JSON in extraction response")
    }
}
