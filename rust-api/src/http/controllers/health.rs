//! Probes. Liveness never touches dependencies (a database blip must not restart every pod);
//! readiness does, so a pod that cannot reach Postgres / Redis is taken out of rotation.

use std::time::Duration;

use axum::{Json, extract::State, http::StatusCode};
use serde_json::{Value, json};

use crate::state::AppState;

pub async fn live() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

pub async fn ready(State(state): State<AppState>) -> (StatusCode, Json<Value>) {
    let timeout = Duration::from_secs(2);
    let database = matches!(tokio::time::timeout(timeout, sqlx::query("SELECT 1").execute(&state.db)).await, Ok(Ok(_)));
    let redis = tokio::time::timeout(timeout, state.cache.ping()).await.unwrap_or(false);
    let status = if database && redis { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE };
    (
        status,
        Json(json!({
            "status": if status == StatusCode::OK { "ok" } else { "unavailable" },
            "database": database,
            "redis": redis,
            // Open WebSockets on this replica (capacity planning / connection draining)
            "websockets": state.hub.connection_count(),
        })),
    )
}
