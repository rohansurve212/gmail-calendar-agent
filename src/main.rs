mod api;
mod auth;
mod calendar;
mod config;
mod extractor;
mod gmail;
mod models;
mod scheduler;
mod state;

use std::sync::Arc;
use anyhow::Result;
use clap::Parser;
use tokio::sync::Notify;
use tracing_subscriber::{fmt, EnvFilter};

/// Gmail Calendar Agent — reads emails and creates calendar events with reminders.
#[derive(Parser, Debug)]
#[command(name = "gmail-calendar-agent", version, about)]
struct Cli {
    /// Path to the configuration file.
    #[arg(short, long, default_value = "config.toml")]
    config: String,

    /// Run once and exit (overrides config).
    #[arg(long)]
    once: bool,

    /// Dry run — extract events but don't create calendar entries.
    #[arg(long)]
    dry_run: bool,

    /// Enable verbose logging.
    #[arg(short, long)]
    verbose: bool,

    /// Start the web dashboard on this port (default: 3000).
    /// Set to 0 to disable the dashboard.
    #[arg(short, long, default_value = "3000")]
    port: u16,
}

#[tokio::main]
async fn main() -> Result<()> {
    // Parse CLI arguments.
    let cli = Cli::parse();

    // Initialize tracing/logging.
    let filter = if cli.verbose {
        "gmail_calendar_agent=debug,info"
    } else {
        "gmail_calendar_agent=info,warn"
    };

    fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(filter)),
        )
        .with_target(false)
        .with_timer(fmt::time::ChronoLocal::rfc_3339())
        .init();

    tracing::info!("🚀 Gmail Calendar Agent starting up");

    // Load configuration.
    let mut app_config =
        config::AppConfig::load(Some(&cli.config)).expect("Failed to load configuration");

    // CLI overrides.
    if cli.once {
        app_config.agent.run_once = true;
    }
    if cli.dry_run {
        app_config.agent.dry_run = true;
    }

    tracing::info!(
        watch_labels = ?app_config.google.watch_labels,
        calendar_id = %app_config.google.calendar_id,
        poll_interval = app_config.agent.poll_interval_secs,
        dry_run = app_config.agent.dry_run,
        "Configuration loaded"
    );

    // Initialize shared state.
    let shared_state = state::new_shared_state();
    let trigger = Arc::new(Notify::new());

    // Initialize Google auth.
    let gmail_auth = auth::GoogleAuth::new(&app_config.google)
        .await
        .expect("Failed to initialize Gmail auth");

    let calendar_auth = auth::GoogleAuth::new(&app_config.google)
        .await
        .expect("Failed to initialize Calendar auth");

    let gmail_client = gmail::GmailClient::new(gmail_auth, app_config.google.clone());
    let extractor = extractor::EventExtractor::new(app_config.anthropic.clone());
    let calendar_client =
        calendar::CalendarClient::new(calendar_auth, app_config.google.clone());

    // Build the scheduler.
    let mut agent = scheduler::AgentScheduler::new(
        gmail_client,
        extractor,
        calendar_client,
        app_config,
        shared_state.clone(),
        trigger.clone(),
    );

    // Start the web dashboard (unless port is 0 or --once mode).
    if cli.port > 0 && !cli.once {
        let dashboard_state = shared_state.clone();
        let trigger_clone = trigger.clone();
        let port = cli.port;

        tokio::spawn(async move {
            let app = api::build_router(dashboard_state, trigger_clone);
            let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
            tracing::info!("📊 Dashboard available at http://{}", addr);

            let listener = tokio::net::TcpListener::bind(addr)
                .await
                .expect("Failed to bind dashboard port");

            axum::serve(listener, app)
                .await
                .expect("Dashboard server failed");
        });
    }

    // Run the agent.
    agent.run().await?;

    tracing::info!("👋 Gmail Calendar Agent shutting down");
    Ok(())
}
