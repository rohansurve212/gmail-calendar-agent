# Gmail Calendar Agent 📬 → 📅

A Rust-based AI agent that reads your Gmail inbox, uses Claude to intelligently
extract scheduled events from emails, and automatically creates Google Calendar
events with reminder alarms.

## Architecture

```
┌──────────────┐     ┌───────────────┐     ┌─────────────────┐     ┌──────────────────┐
│   Gmail API  │────▶│ Event         │────▶│  Google         │────▶│  Calendar Event  │
│  (fetch mail)│     │ Extractor     │     │  Calendar API   │     │  with Reminders  │
│              │     │ (Claude LLM)  │     │  (create event) │     │                  │
└──────────────┘     └───────────────┘     └─────────────────┘     └──────────────────┘
       ▲                                              ▲
       │              ┌───────────────┐               │
       └──────────────│ Google OAuth2 │──────────────-┘
                      │ (shared auth) │
                      └───────────────┘
```

**Core pipeline:**

1. **Gmail Client** — polls specific labels for unread emails, decodes MIME bodies
2. **Event Extractor** — sends email content to Claude with a structured prompt;
   Claude returns JSON with extracted events, times, locations, and confidence scores
3. **Calendar Client** — creates Google Calendar events with popup reminders
4. **Scheduler** — orchestrates the pipeline on a configurable interval with
   graceful shutdown

## Prerequisites

- **Rust** (1.75+ recommended) — [rustup.rs](https://rustup.rs)
- **Google Cloud Project** with Gmail and Calendar APIs enabled
- **Anthropic API key** — [console.anthropic.com](https://console.anthropic.com)

## Google Cloud Setup

1. Go to [Google Cloud Console](https://console.cloud.google.com)
2. Create a new project (or use an existing one)
3. Enable these APIs:
   - **Gmail API**
   - **Google Calendar API**
4. Go to **APIs & Services → Credentials**
5. Click **Create Credentials → OAuth 2.0 Client ID**
6. Choose **Desktop Application** as the application type
7. Download the JSON file and save it as `client_secret.json` in the project root

## Setup

```bash
# Clone and enter the project
cd gmail-calendar-agent

# Copy and edit the configuration
cp config.example.toml config.toml
# Edit config.toml with your settings

# Set your Anthropic API key (recommended via environment variable)
export AGENT__ANTHROPIC__API_KEY="sk-ant-your-key-here"

# Build the project
cargo build --release
```

## Usage

```bash
# First run — will open a browser for Google OAuth2 authorization
cargo run --release

# Run once (process current emails and exit)
cargo run --release -- --once

# Dry run (extract events but don't create calendar entries)
cargo run --release -- --dry-run

# Verbose logging
cargo run --release -- --verbose

# Combine flags
cargo run --release -- --once --dry-run --verbose

# Custom config file
cargo run --release -- --config /path/to/my-config.toml
```

## Configuration

Configuration is loaded from `config.toml` with environment variable overrides.
Environment variables use the prefix `AGENT__` with double underscores as
separators:

```bash
AGENT__GOOGLE__WATCH_LABELS='["INBOX","Events"]'
AGENT__ANTHROPIC__API_KEY="sk-ant-..."
AGENT__AGENT__POLL_INTERVAL_SECS=600
AGENT__AGENT__DRY_RUN=true
```

See `config.example.toml` for all available options with documentation.

## Project Structure

```
src/
├── main.rs              # Entry point, CLI parsing, component wiring
├── auth/mod.rs          # Google OAuth2 authentication
├── config/mod.rs        # Configuration loading and validation
├── models/mod.rs        # Shared data types (Email, ExtractedEvent, etc.)
├── gmail/mod.rs         # Gmail API client (fetch, label, mark as read)
├── extractor/mod.rs     # Claude-powered event extraction from email text
├── calendar/mod.rs      # Google Calendar API client (create events)
└── scheduler/mod.rs     # Orchestrator with polling loop and shutdown
```

## How It Works

1. The agent authenticates with Google using OAuth2 (browser flow on first run,
   cached token thereafter)
2. It polls Gmail for unread emails matching your configured labels
3. Each email body is sent to Claude with a carefully crafted prompt that
   instructs it to extract events as structured JSON
4. Claude returns events with titles, times, locations, and confidence scores
5. High-confidence events (≥0.5) are created as Google Calendar events with
   popup reminders at your configured intervals (default: 30min and 10min before)
6. Processed emails are tracked to avoid duplicates

## Future Enhancements

- [ ] Persistent storage for processed email IDs (SQLite or file-based)
- [ ] Gmail push notifications (webhook) instead of polling
- [ ] Duplicate event detection in Google Calendar
- [ ] Configurable confidence threshold
- [ ] Support for recurring events
- [ ] Wrap as an MCP server for Nexus integration
- [ ] Email sender allowlist/blocklist filtering
