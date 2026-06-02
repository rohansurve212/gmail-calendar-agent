use axum::{
    extract::State,
    http::{header, Method, StatusCode},
    response::{Html, IntoResponse, Json},
    routing::{get, post},
    Router,
};
use serde::Serialize;
use tower_http::cors::{Any, CorsLayer};

use crate::state::SharedState;
use std::sync::Arc;
use tokio::sync::Notify;

/// Shared trigger notifier so the API can wake the scheduler.
pub type TriggerNotify = Arc<Notify>;

/// Build the API router with all routes and middleware.
pub fn build_router(state: SharedState, trigger: TriggerNotify) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::POST])
        .allow_headers([header::CONTENT_TYPE]);

    Router::new()
        .route("/", get(serve_dashboard))
        .route("/api/status", get(get_status))
        .route("/api/emails", get(get_emails))
        .route("/api/stats", get(get_stats))
        .route("/api/trigger", post(trigger_cycle))
        .layer(cors)
        .with_state((state, trigger))
}

// ── Route Handlers ──────────────────────────────────────────────────

type AppState = (SharedState, TriggerNotify);

/// GET / — Serve the dashboard HTML.
async fn serve_dashboard() -> impl IntoResponse {
    Html(include_str!("dashboard.html"))
}

/// GET /api/status — Agent status (running, cycles, last run time).
async fn get_status(State((state, _)): State<AppState>) -> impl IntoResponse {
    let s = state.read().await;
    Json(StatusResponse {
        is_running: s.is_running,
        cycles_completed: s.cycles_completed,
        last_cycle_at: s.last_cycle_at.map(|dt| dt.to_rfc3339()),
        last_errors: s.last_errors.clone(),
    })
}

/// GET /api/emails — List of processed emails with extracted events.
async fn get_emails(State((state, _)): State<AppState>) -> impl IntoResponse {
    let s = state.read().await;
    Json(s.email_history.iter().cloned().collect::<Vec<_>>())
}

/// GET /api/stats — Aggregate statistics.
async fn get_stats(State((state, _)): State<AppState>) -> impl IntoResponse {
    let s = state.read().await;
    Json(s.stats.clone())
}

/// POST /api/trigger — Request an immediate processing cycle.
async fn trigger_cycle(State((state, trigger)): State<AppState>) -> impl IntoResponse {
    let s = state.read().await;
    if s.is_running {
        return (
            StatusCode::CONFLICT,
            Json(TriggerResponse {
                accepted: false,
                message: "A cycle is already running.".into(),
            }),
        );
    }
    drop(s);

    // Set the running flag and notify the scheduler to wake up.
    let mut s = state.write().await;
    s.is_running = true;
    drop(s);

    trigger.notify_one();

    (
        StatusCode::ACCEPTED,
        Json(TriggerResponse {
            accepted: true,
            message: "Cycle triggered.".into(),
        }),
    )
}

// ── Response Types ──────────────────────────────────────────────────

#[derive(Serialize)]
struct StatusResponse {
    is_running: bool,
    cycles_completed: u64,
    last_cycle_at: Option<String>,
    last_errors: Vec<String>,
}

#[derive(Serialize)]
struct TriggerResponse {
    accepted: bool,
    message: String,
}
