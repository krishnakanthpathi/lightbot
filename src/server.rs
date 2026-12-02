//! Minimal HTTP API exposing a Vercel AI SDK-compatible streaming chat endpoint and config API.

use crate::agent::{Agent, AgentEvent, SettingsPatch};
use crate::llm::ChatMessage;
use axum::{
    extract::State,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse,
    },
    routing::{get, post},
    Json, Router,
};
use futures_core::Stream;
use serde::Deserialize;
use serde_json::{json, Value};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tower_http::cors::{Any, CorsLayer};
use tracing::info;

#[derive(Clone)]
pub struct AppState {
    pub agent: Arc<Agent>,
}

#[derive(Debug, Deserialize)]
struct UiChatRequest {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    messages: Vec<UiMessagePayload>,
}

#[derive(Debug, Deserialize)]
struct UiMessagePayload {
    role: String,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    parts: Vec<UiPartPayload>,
}

#[derive(Debug, Deserialize)]
struct UiPartPayload {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PresetPayload {
    preset: String,
}

#[derive(Debug, Deserialize)]
struct ResetPayload {
    session_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ListModelsPayload {
    openai_base_url: Option<String>,
    openai_api_key: Option<String>,
}

struct UnboundedEventStream(mpsc::UnboundedReceiver<Result<Event, Infallible>>);

impl Stream for UnboundedEventStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.poll_recv(cx)
    }
}

pub fn build_router(agent: Arc<Agent>) -> Router {
    let state = AppState { agent };
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any)
        .expose_headers([HeaderName_vercel_stream()]);

    Router::new()
        .route("/health", get(health))
        .route("/api/health", get(health))
        .route("/api/chat", post(handle_ui_chat))
        .route("/api/config", get(get_config).put(update_config).post(update_config))
        .route("/api/config/preset", post(apply_preset))
        .route("/api/models", get(list_models).post(list_models_with_override))
        .route("/sessions/reset", post(reset_session))
        .layer(cors)
        .with_state(state)
}

#[allow(non_snake_case)]
fn HeaderName_vercel_stream() -> header::HeaderName {
    header::HeaderName::from_static("x-vercel-ai-ui-message-stream")
}

pub async fn serve(agent: Arc<Agent>, bind_addr: &str) -> anyhow::Result<()> {
    let app = build_router(agent);
    let listener = TcpListener::bind(bind_addr).await?;
    info!(addr = %bind_addr, "LightBot HTTP server listening");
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
    }))
}

async fn get_config(State(st): State<AppState>) -> Json<Value> {
    let cfg = st.agent.config_snapshot().await;
    Json(config_to_json(&cfg))
}

async fn update_config(
    State(st): State<AppState>,
    Json(patch): Json<SettingsPatch>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match st.agent.apply_settings_patch(patch).await {
        Ok(cfg) => Ok(Json(config_to_json(&cfg))),
        Err(e) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        )),
    }
}

async fn apply_preset(
    State(st): State<AppState>,
    Json(payload): Json<PresetPayload>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let patch = SettingsPatch {
        preset: Some(payload.preset),
        ..Default::default()
    };
    match st.agent.apply_settings_patch(patch).await {
        Ok(cfg) => Ok(Json(config_to_json(&cfg))),
        Err(e) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        )),
    }
}

async fn list_models(State(st): State<AppState>) -> Json<Value> {
    match st.agent.list_models().await {
        Ok(models) => Json(json!({ "models": models, "error": Value::Null })),
        Err(e) => Json(json!({ "models": [], "error": e.to_string() })),
    }
}

async fn list_models_with_override(
    State(st): State<AppState>,
    Json(payload): Json<ListModelsPayload>,
) -> Json<Value> {
    match st
        .agent
        .list_models_for(
            payload.openai_base_url.as_deref(),
            payload.openai_api_key.as_deref(),
        )
        .await
    {
        Ok(models) => Json(json!({ "models": models, "error": Value::Null })),
        Err(e) => Json(json!({ "models": [], "error": e.to_string() })),
    }
}

fn config_to_json(cfg: &crate::config::AppConfig) -> Value {
    let temperature = ((cfg.temperature as f64) * 100.0).round() / 100.0;
    json!({
        "openai_base_url": cfg.openai_base_url,
        "openai_model": cfg.openai_model,
        "masked_api_key": cfg.masked_api_key(),
        "has_api_key": !cfg.openai_api_key.trim().is_empty(),
        "fallback_models": cfg.fallback_models,
        "temperature": temperature,
        "history_turns": cfg.history_turns,
        "system_prompt": cfg.system_prompt,
        "bind_addr": cfg.bind_addr,
        "config_file_path": cfg.config_file_path,
        "config_source": cfg.config_source,
        "presets": ["ollama", "groq", "openrouter", "openai"],
    })
}

async fn reset_session(
    State(st): State<AppState>,
    Json(payload): Json<ResetPayload>,
) -> Json<Value> {
    let session = payload.session_id.unwrap_or_else(|| "web:default".to_string());
    st.agent.reset_session(&session).await;
    Json(json!({ "status": "cleared", "session_id": session }))
}

async fn handle_ui_chat(
    State(st): State<AppState>,
    Json(req): Json<UiChatRequest>,
) -> Result<impl IntoResponse, (StatusCode, Json<Value>)> {
    let _chat_id = req.id;
    let conversation = extract_chat_messages(&req.messages);
    if conversation.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "messages cannot be empty" })),
        ));
    }

    let (tx, rx) = mpsc::unbounded_channel::<Result<Event, Infallible>>();
    let agent = Arc::clone(&st.agent);

    tokio::spawn(async move {
        let mut writer = UiStreamWriter::new(tx.clone());
        let stream_fut = async {
            let mut active_model = agent.config_snapshot().await.openai_model;
            writer.send_start(&active_model);
            writer.send_start_step();

            let res = agent
                .stream_messages_with_events(conversation, |ev| match ev {
                    AgentEvent::Thinking { model } => {
                        active_model = model;
                    }
                    AgentEvent::ReasoningDelta(delta) => {
                        writer.send_reasoning_delta(&delta);
                    }
                    AgentEvent::TokenDelta(delta) => {
                        writer.send_text_delta(&delta);
                    }
                })
                .await;

            match res {
                Ok(reply) => {
                    writer.close_open_parts();
                    writer.send_finish_step();
                    writer.send_finish("stop", &reply.model);
                    writer.send_done();
                }
                Err(err) => {
                    writer.close_open_parts();
                    writer.send_error(&format!("{err:#}"));
                    writer.send_done();
                }
            }
        };

        tokio::select! {
            _ = tx.closed() => {}
            _ = stream_fut => {}
        }
    });

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName_vercel_stream(),
        HeaderValue::from_static("v1"),
    );
    headers.insert(
        header::HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );

    let sse = Sse::new(UnboundedEventStream(rx)).keep_alive(KeepAlive::default());
    Ok((headers, sse))
}

fn extract_chat_messages(raw: &[UiMessagePayload]) -> Vec<ChatMessage> {
    let mut out = Vec::with_capacity(raw.len());
    for msg in raw {
        let role = match msg.role.as_str() {
            "system" | "user" | "assistant" => msg.role.clone(),
            _ => continue,
        };
        let mut text = String::new();
        for part in &msg.parts {
            if part.kind == "text" {
                if let Some(t) = &part.text {
                    text.push_str(t);
                }
            }
        }
        if text.is_empty() {
            if let Some(c) = &msg.content {
                text.push_str(c);
            }
        }
        if !text.trim().is_empty() {
            out.push(ChatMessage { role, content: text });
        }
    }
    out
}

/// Stateful encoder ensuring strict `start -> start-step -> (reasoning|text)-start/delta/end -> finish-step -> finish -> [DONE]` ordering.
struct UiStreamWriter {
    tx: mpsc::UnboundedSender<Result<Event, Infallible>>,
    reasoning_seq: usize,
    text_seq: usize,
    open_reasoning_id: Option<String>,
    open_text_id: Option<String>,
}

impl UiStreamWriter {
    fn new(tx: mpsc::UnboundedSender<Result<Event, Infallible>>) -> Self {
        Self {
            tx,
            reasoning_seq: 0,
            text_seq: 0,
            open_reasoning_id: None,
            open_text_id: None,
        }
    }

    fn emit_json(&self, val: Value) {
        let _ = self.tx.send(Ok(Event::default().data(val.to_string())));
    }

    fn send_start(&self, model: &str) {
        self.emit_json(json!({
            "type": "start",
            "messageMetadata": { "model": model }
        }));
    }

    fn send_start_step(&self) {
        self.emit_json(json!({ "type": "start-step" }));
    }

    fn send_reasoning_delta(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        if self.open_text_id.is_some() {
            self.close_text();
        }
        let id = match &self.open_reasoning_id {
            Some(id) => id.clone(),
            None => {
                self.reasoning_seq += 1;
                let next_id = format!("reasoning_{}", self.reasoning_seq);
                self.emit_json(json!({
                    "type": "reasoning-start",
                    "id": next_id
                }));
                self.open_reasoning_id = Some(next_id.clone());
                next_id
            }
        };
        self.emit_json(json!({
            "type": "reasoning-delta",
            "id": id,
            "delta": delta
        }));
    }

    fn send_text_delta(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        if self.open_reasoning_id.is_some() {
            self.close_reasoning();
        }
        let id = match &self.open_text_id {
            Some(id) => id.clone(),
            None => {
                self.text_seq += 1;
                let next_id = format!("text_{}", self.text_seq);
                self.emit_json(json!({
                    "type": "text-start",
                    "id": next_id
                }));
                self.open_text_id = Some(next_id.clone());
                next_id
            }
        };
        self.emit_json(json!({
            "type": "text-delta",
            "id": id,
            "delta": delta
        }));
    }

    fn close_reasoning(&mut self) {
        if let Some(id) = self.open_reasoning_id.take() {
            self.emit_json(json!({
                "type": "reasoning-end",
                "id": id
            }));
        }
    }

    fn close_text(&mut self) {
        if let Some(id) = self.open_text_id.take() {
            self.emit_json(json!({
                "type": "text-end",
                "id": id
            }));
        }
    }

    fn close_open_parts(&mut self) {
        self.close_reasoning();
        self.close_text();
    }

    fn send_finish_step(&self) {
        self.emit_json(json!({ "type": "finish-step" }));
    }

    fn send_finish(&self, reason: &str, model: &str) {
        self.emit_json(json!({
            "type": "finish",
            "finishReason": reason,
            "messageMetadata": { "model": model }
        }));
    }

    fn send_error(&self, error_text: &str) {
        self.emit_json(json!({
            "type": "error",
            "errorText": error_text
        }));
    }

    fn send_done(&self) {
        let _ = self.tx.send(Ok(Event::default().data("[DONE]")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::llm::LlmClient;
    use axum::{body::Body, http::Request};
    use tempfile::tempdir;

    #[tokio::test]
    async fn streams_vercel_ai_sdk_ui_message_chunks() {
        let dir = tempdir().unwrap();
        let mock_llm = Router::new().route(
            "/chat/completions",
            post(|| async {
                let sse = concat!(
                    "data: {\"choices\":[{\"delta\":{\"reasoning\":\"Let me think. \"}}]}\n\n",
                    "data: {\"choices\":[{\"delta\":{\"content\":\"Hi there!\"}}]}\n\n",
                    "data: [DONE]\n\n"
                );
                ([(header::CONTENT_TYPE, "text/event-stream")], sse)
            }),
        );
        let llm_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(llm_listener, mock_llm).await.unwrap();
        });

        let mut cfg = AppConfig::default();
        cfg.home_dir = dir.path().join("home");
        cfg.workspace_dir = dir.path().to_path_buf();
        cfg.config_file_path = cfg.home_dir.join("config.json");
        cfg.openai_base_url = format!("http://{llm_addr}");
        cfg.openai_api_key = "test-key".to_string();
        cfg.openai_model = "mock-think".to_string();

        let llm = LlmClient::new(
            cfg.openai_base_url.clone(),
            cfg.openai_api_key.clone(),
            cfg.openai_model.clone(),
            vec![],
            0.2,
        )
        .unwrap();
        let agent = Arc::new(Agent::new(cfg, llm));
        let app = build_router(agent);

        let api_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_addr = api_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(api_listener, app).await.unwrap();
        });

        let resp = reqwest::Client::new()
            .post(format!("http://{api_addr}/api/chat"))
            .json(&json!({
                "id": "chat-1",
                "messages": [{
                    "id": "u1",
                    "role": "user",
                    "parts": [{ "type": "text", "text": "hello" }]
                }]
            }))
            .send()
            .await
            .unwrap();

        assert_eq!(resp.status(), 200);
        assert_eq!(
            resp.headers()
                .get("x-vercel-ai-ui-message-stream")
                .and_then(|v| v.to_str().ok()),
            Some("v1")
        );

        let body = resp.text().await.unwrap();
        let data_lines: Vec<&str> = body
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        assert_eq!(data_lines.last().copied(), Some("[DONE]"));

        let chunks: Vec<Value> = data_lines[..data_lines.len() - 1]
            .iter()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        let types: Vec<&str> = chunks
            .iter()
            .map(|c| c["type"].as_str().unwrap())
            .collect();
        assert_eq!(
            types,
            vec![
                "start",
                "start-step",
                "reasoning-start",
                "reasoning-delta",
                "reasoning-end",
                "text-start",
                "text-delta",
                "text-end",
                "finish-step",
                "finish",
            ]
        );
        assert_eq!(chunks[2]["id"], "reasoning_1");
        assert_eq!(chunks[3]["id"], "reasoning_1");
        assert_eq!(chunks[3]["delta"], "Let me think. ");
        assert_eq!(chunks[4]["id"], "reasoning_1");
        assert_eq!(chunks[5]["id"], "text_1");
        assert_eq!(chunks[6]["id"], "text_1");
        assert_eq!(chunks[6]["delta"], "Hi there!");
        assert_eq!(chunks[7]["id"], "text_1");
    }

    #[tokio::test]
    async fn gets_and_updates_settings_safely() {
        let dir = tempdir().unwrap();
        let mut cfg = AppConfig::default();
        cfg.home_dir = dir.path().join("home");
        cfg.workspace_dir = dir.path().to_path_buf();
        cfg.config_file_path = cfg.home_dir.join("config.json");
        cfg.openai_api_key = "sk-secret-value-1234".to_string();

        let llm = LlmClient::new(
            cfg.openai_base_url.clone(),
            cfg.openai_api_key.clone(),
            cfg.openai_model.clone(),
            vec![],
            0.2,
        )
        .unwrap();
        let agent = Arc::new(Agent::new(cfg, llm));
        let app = build_router(agent);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let client = reqwest::Client::new();
        let updated: Value = client
            .put(format!("http://{addr}/api/config"))
            .json(&json!({
                "openai_model": "qwen3:8b",
                "openai_api_key": "",
                "temperature": 0.6,
                "system_prompt": "Be concise."
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();

        assert_eq!(updated["openai_model"], "qwen3:8b");
        assert_eq!(updated["masked_api_key"], "sk-s...1234");
        assert_eq!(updated["system_prompt"], "Be concise.");
        let _ = Request::<Body>::default();
    }

    #[tokio::test]
    async fn lists_models_from_override_provider_url() {
        let dir = tempdir().unwrap();
        let mock_provider = Router::new().route(
            "/v1/models",
            get(|| async {
                Json(json!({
                    "data": [
                        { "id": "llama-3.3-70b-versatile" },
                        { "id": "qwen/qwen3-32b" }
                    ]
                }))
            }),
        );
        let provider_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let provider_addr = provider_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(provider_listener, mock_provider).await.unwrap();
        });

        let mut cfg = AppConfig::default();
        cfg.home_dir = dir.path().join("home");
        cfg.workspace_dir = dir.path().to_path_buf();
        cfg.config_file_path = cfg.home_dir.join("config.json");
        cfg.openai_base_url = "http://127.0.0.1:1/v1".to_string();

        let llm = LlmClient::new(
            cfg.openai_base_url.clone(),
            cfg.openai_api_key.clone(),
            cfg.openai_model.clone(),
            vec![],
            0.2,
        )
        .unwrap();
        let agent = Arc::new(Agent::new(cfg, llm));
        let app = build_router(agent);

        let api_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_addr = api_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(api_listener, app).await.unwrap();
        });

        let res: Value = reqwest::Client::new()
            .post(format!("http://{api_addr}/api/models"))
            .json(&json!({
                "openai_base_url": format!("http://{provider_addr}/v1"),
                "openai_api_key": "test-key"
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();

        assert_eq!(res["error"], Value::Null);
        assert_eq!(
            res["models"],
            json!(["llama-3.3-70b-versatile", "qwen/qwen3-32b"])
        );
    }
}
