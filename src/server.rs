//! Minimal local HTTP API for testing prompts, tools, skills, and MCP gateways.

use crate::agent::{mcp_status_json, Agent};
use crate::gateway::GatewayRouter;
use axum::{
    extract::State,
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::net::TcpListener;
use tracing::info;

#[derive(Clone)]
pub struct AppState {
    pub agent: Arc<Agent>,
    pub gateways: Arc<GatewayRouter>,
}

#[derive(Deserialize)]
pub struct PromptPayload {
    pub text: String,
    pub session_id: Option<String>,
    pub source: Option<String>,
}

#[derive(Deserialize)]
pub struct ResetPayload {
    pub session_id: Option<String>,
}

#[derive(Deserialize)]
pub struct GatewaySendPayload {
    pub channel: String,
    pub target: String,
    pub message: String,
}

pub async fn serve(agent: Arc<Agent>, gateways: Arc<GatewayRouter>, bind_addr: &str) -> anyhow::Result<()> {
    let state = AppState { agent, gateways };

    let app = Router::new()
        .route("/health", get(health))
        .route("/tools", get(list_tools))
        .route("/skills", get(list_skills))
        .route("/gateways", get(gateway_status))
        .route("/prompt", post(handle_prompt))
        .route("/sessions/reset", post(reset_session))
        .route("/gateway/send", post(gateway_send))
        .with_state(state);

    let listener = TcpListener::bind(bind_addr).await?;
    info!(addr = %bind_addr, "LightBot HTTP gateway listening");
    axum::serve(listener, app).await?;
    Ok(())
}

async fn health(State(st): State<AppState>) -> Json<Value> {
    let cfg = st.agent.config_snapshot().await;
    Json(json!({
        "status": "ok",
        "service": "lightbot",
        "version": env!("CARGO_PKG_VERSION"),
        "model": cfg.openai_model,
        "endpoint": cfg.openai_base_url,
        "mcp": mcp_status_json(st.agent.tools()),
        "gateways": st.gateways.status(),
    }))
}

async fn list_tools(State(st): State<AppState>) -> Json<Value> {
    let defs: Vec<Value> = st
        .agent
        .tools()
        .all_definitions()
        .into_iter()
        .map(|t| {
            json!({
                "name": t.function.name,
                "description": t.function.description
            })
        })
        .collect();
    Json(json!({ "count": defs.len(), "tools": defs }))
}

async fn list_skills(State(st): State<AppState>) -> Json<Value> {
    let skills = st.agent.skills().list();
    Json(json!({ "count": skills.len(), "skills": skills }))
}

async fn gateway_status(State(st): State<AppState>) -> Json<Value> {
    Json(json!(st.gateways.status()))
}

async fn handle_prompt(
    State(st): State<AppState>,
    Json(payload): Json<PromptPayload>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let session = payload.session_id.unwrap_or_else(|| "http:default".to_string());
    let source = payload.source.unwrap_or_else(|| "http".to_string());
    match st.agent.run(&session, &source, &payload.text).await {
        Ok(reply) => Ok(Json(json!(reply))),
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )),
    }
}

async fn reset_session(
    State(st): State<AppState>,
    Json(payload): Json<ResetPayload>,
) -> Json<Value> {
    let session = payload.session_id.unwrap_or_else(|| "http:default".to_string());
    st.agent.reset_session(&session).await;
    Json(json!({ "status": "cleared", "session_id": session }))
}

async fn gateway_send(
    State(st): State<AppState>,
    Json(payload): Json<GatewaySendPayload>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match st
        .gateways
        .send(&payload.channel, &payload.target, &payload.message)
        .await
    {
        Ok(result) => Ok(Json(json!({ "status": "sent", "result": result }))),
        Err(e) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        )),
    }
}
