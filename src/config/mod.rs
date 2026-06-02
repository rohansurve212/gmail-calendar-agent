use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::PathBuf;

/// Top-level application configuration.
#[derive(Debug, Deserialize, Clone)]
pub struct AppConfig {
    pub google: GoogleConfig,
    pub anthropic: AnthropicConfig,
    pub agent: AgentConfig,
}

/// Google API credentials and settings.
#[derive(Debug, Deserialize, Clone)]
pub struct GoogleConfig {
    /// Path to the OAuth2 client secret JSON file downloaded from Google Cloud Console.
    pub client_secret_path: PathBuf,

    /// Path to persist the OAuth2 token cache so we don't re-auth every run.
    pub token_cache_path: PathBuf,

    /// Gmail labels to monitor (e.g., ["INBOX", "Events"]).
    pub watch_labels: Vec<String>,

    /// Maximum number of emails to fetch per polling cycle.
    pub max_emails_per_cycle: u32,

    /// Calendar ID to create events in (usually "primary").
    pub calendar_id: String,
}

/// Anthropic API settings for event extraction.
#[derive(Debug, Deserialize, Clone)]
pub struct AnthropicConfig {
    /// Anthropic API key.
    pub api_key: String,

    /// Model to use for event extraction.
    pub model: String,

    /// Max tokens for the extraction response.
    pub max_tokens: u32,
}

/// Agent behavior settings.
#[derive(Debug, Deserialize, Clone)]
pub struct AgentConfig {
    /// Polling interval in seconds.
    pub poll_interval_secs: u64,

    /// How many minutes before the event to set the reminder alarm.
    pub default_reminder_minutes: Vec<u32>,

    /// Whether to mark emails as read after processing.
    pub mark_as_read: bool,

    /// Gmail label to apply to processed emails (optional).
    pub processed_label: Option<String>,

    /// Run once and exit (vs. continuous polling).
    pub run_once: bool,

    /// Dry run mode — extract events but don't create calendar entries.
    pub dry_run: bool,
}

impl AppConfig {
    /// Load configuration from a TOML file, with environment variable overrides.
    pub fn load(path: Option<&str>) -> Result<Self> {
        let config_path = path.unwrap_or("config.toml");

        let settings = config::Config::builder()
            .add_source(config::File::with_name(config_path).required(false))
            .add_source(
                config::Environment::with_prefix("AGENT")
                    .separator("__")
                    .try_parsing(true),
            )
            .build()
            .context("Failed to build configuration")?;

        settings
            .try_deserialize::<AppConfig>()
            .context("Failed to deserialize configuration")
    }
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            poll_interval_secs: 300, // 5 minutes
            default_reminder_minutes: vec![30, 10],
            mark_as_read: false,
            processed_label: Some("AgentProcessed".to_string()),
            run_once: false,
            dry_run: false,
        }
    }
}

impl Default for AnthropicConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            model: "claude-sonnet-4-20250514".to_string(),
            max_tokens: 2048,
        }
    }
}
