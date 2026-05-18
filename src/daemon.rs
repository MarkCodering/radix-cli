use crate::{
    agent::{AgentEngine, AgentRun},
    config::AppConfig,
    llm::OllamaProvider,
    memory::{EventLog, MemoryStore, SqliteMemoryStore},
};
use anyhow::Result;
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::net::TcpListener;

#[derive(Clone)]
struct DaemonState {
    config: AppConfig,
    memory: SqliteMemoryStore,
    events: EventLog,
}

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub name: &'static str,
    pub local_only: bool,
}

#[derive(Debug, Deserialize)]
pub struct RunRequest {
    pub goal: String,
}

#[derive(Debug, Serialize)]
struct ErrorResponse {
    error: String,
}

struct ApiError(anyhow::Error);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse {
                error: self.0.to_string(),
            }),
        )
            .into_response()
    }
}

impl<E> From<E> for ApiError
where
    E: Into<anyhow::Error>,
{
    fn from(value: E) -> Self {
        Self(value.into())
    }
}

pub async fn serve(config: AppConfig, memory: SqliteMemoryStore, events: EventLog) -> Result<()> {
    let bind = config.daemon.bind.clone();
    let state = Arc::new(DaemonState {
        config,
        memory,
        events,
    });
    let app = Router::new()
        .route("/health", get(health))
        .route("/runs", post(run_goal))
        .route("/memory", get(list_memory))
        .with_state(state);

    let listener = TcpListener::bind(&bind).await?;
    tracing::info!("Radix daemon listening on {}", bind);
    axum::serve(listener, app).await?;
    Ok(())
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        name: "Radix",
        local_only: true,
    })
}

async fn list_memory(
    State(state): State<Arc<DaemonState>>,
) -> Result<Json<Vec<crate::memory::MemoryEntry>>, ApiError> {
    Ok(Json(state.memory.list_memories(50)?))
}

async fn run_goal(
    State(state): State<Arc<DaemonState>>,
    Json(request): Json<RunRequest>,
) -> Result<Json<AgentRun>, ApiError> {
    let provider = OllamaProvider::new(
        state.config.ollama.endpoint.clone(),
        state.config.ollama.model.clone(),
    );
    let engine = AgentEngine::new(
        state.config.clone(),
        state.memory.clone(),
        state.events.clone(),
        provider,
    );
    Ok(Json(engine.run(&request.goal).await?))
}
