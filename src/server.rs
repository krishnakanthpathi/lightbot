//! Minimal HTTP API exposing a Vercel AI SDK-compatible streaming chat endpoint and config API.

use crate::agent::{
    Agent, AgentEvent, PendingToolApproval, RefreshMcpRequest, SettingsPatch, ToolsPatch,
};
use crate::llm::{ChatMessage, ToolCall};
use axum::{
    extract::{DefaultBodyLimit, Multipart, State},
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
    #[serde(default)]
    permission_preset: Option<String>,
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
    #[serde(default, alias = "mediaType", alias = "mimeType")]
    media_type: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    image: Option<String>,
    #[serde(default, alias = "toolCallId")]
    tool_call_id: Option<String>,
    #[serde(default, alias = "toolName")]
    tool_name: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    input: Option<Value>,
    #[serde(default)]
    output: Option<Value>,
    #[serde(default, alias = "errorText")]
    error_text: Option<String>,
    #[serde(default)]
    approval: Option<UiToolApprovalPayload>,
}

#[derive(Debug, Deserialize)]
struct UiToolApprovalPayload {
    #[serde(default)]
    approved: Option<bool>,
    #[serde(default)]
    reason: Option<String>,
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
        .route(
            "/api/chat",
            post(handle_ui_chat).layer(DefaultBodyLimit::max(32 * 1024 * 1024)),
        )
        .route("/api/config", get(get_config).put(update_config).post(update_config))
        .route("/api/config/preset", post(apply_preset))
        .route("/api/models", get(list_models).post(list_models_with_override))
        .route("/api/tools", get(get_tools).put(update_tools).post(update_tools))
        .route("/api/tools/mcp/refresh", post(refresh_mcp_tools))
        .route(
            "/api/audio/transcriptions",
            post(transcribe_audio).layer(DefaultBodyLimit::max(25 * 1024 * 1024)),
        )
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
    match st.agent.discover_models_for(None, None).await {
        Ok(disc) => Json(json!({
            "models": disc.models,
            "capabilities": disc.capabilities,
            "error": Value::Null
        })),
        Err(e) => Json(json!({
            "models": [],
            "capabilities": {},
            "error": e.to_string()
        })),
    }
}

async fn list_models_with_override(
    State(st): State<AppState>,
    Json(payload): Json<ListModelsPayload>,
) -> Json<Value> {
    match st
        .agent
        .discover_models_for(
            payload.openai_base_url.as_deref(),
            payload.openai_api_key.as_deref(),
        )
        .await
    {
        Ok(disc) => Json(json!({
            "models": disc.models,
            "capabilities": disc.capabilities,
            "error": Value::Null
        })),
        Err(e) => Json(json!({
            "models": [],
            "capabilities": {},
            "error": e.to_string()
        })),
    }
}

async fn transcribe_audio(
    State(st): State<AppState>,
    mut multipart: Multipart,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let mut audio_bytes: Option<Vec<u8>> = None;
    let mut filename = String::from("recording.webm");
    let mut mime_type = String::from("audio/webm");

    while let Some(field) = multipart.next_field().await.map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("Invalid multipart audio upload: {e}") })),
        )
    })? {
        if field.name() != Some("file") {
            continue;
        }
        if let Some(name) = field.file_name() {
            if !name.trim().is_empty() {
                filename = name.to_string();
            }
        }
        if let Some(ct) = field.content_type() {
            if !ct.trim().is_empty() {
                mime_type = ct.to_string();
            }
        }
        let bytes = field.bytes().await.map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Failed reading audio upload: {e}") })),
            )
        })?;
        audio_bytes = Some(bytes.to_vec());
        break;
    }

    let bytes = audio_bytes.ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Missing 'file' audio field" })),
        )
    })?;
    if bytes.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Recorded audio is empty" })),
        ));
    }

    match st.agent.transcribe_audio(bytes, &filename, &mime_type).await {
        Ok(text) => Ok(Json(json!({ "text": text }))),
        Err(e) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("{e:#}") })),
        )),
    }
}

async fn get_tools(State(st): State<AppState>) -> Json<Value> {
    let view = st.agent.tools_snapshot().await;
    Json(json!(view))
}

async fn update_tools(
    State(st): State<AppState>,
    Json(patch): Json<ToolsPatch>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match st.agent.update_tools_config(patch).await {
        Ok(view) => Ok(Json(json!(view))),
        Err(e) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        )),
    }
}

async fn refresh_mcp_tools(
    State(st): State<AppState>,
    Json(req): Json<RefreshMcpRequest>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match st.agent.refresh_mcp_server(req).await {
        Ok(res) => Ok(Json(json!(res))),
        Err(e) => Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        )),
    }
}

fn config_to_json(cfg: &crate::config::AppConfig) -> Value {
    let temperature = ((cfg.temperature as f64) * 100.0).round() / 100.0;
    json!({
        "openai_base_url": cfg.openai_base_url,
        "openai_model": cfg.openai_model,
        "masked_api_key": cfg.masked_api_key(),
        "has_api_key": !cfg.openai_api_key.trim().is_empty(),
        "primary_model_vision": cfg.primary_model_vision,
        "vision_model": cfg.vision_model,
        "vision_base_url": cfg.vision_base_url,
        "masked_vision_api_key": cfg.masked_vision_api_key(),
        "has_vision_api_key": !cfg.vision_api_key.trim().is_empty(),
        "voice_model": cfg.voice_model,
        "voice_base_url": cfg.voice_base_url,
        "masked_voice_api_key": cfg.masked_voice_api_key(),
        "has_voice_api_key": !cfg.voice_api_key.trim().is_empty(),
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
    let chat_id = req
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("web:default")
        .to_string();
    let (conversation, pending_approvals) = extract_chat_turn(&req.messages);
    if conversation.is_empty() && pending_approvals.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "messages cannot be empty" })),
        ));
    }

    let prepared = st
        .agent
        .prepare_chat_turn_for_chat(chat_id, conversation, pending_approvals)
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": e.to_string() })),
            )
        })?
        .with_permission_preset(req.permission_preset.as_deref());
    let initial_model = prepared.model().to_string();

    let (tx, rx) = mpsc::unbounded_channel::<Result<Event, Infallible>>();
    let agent = Arc::clone(&st.agent);

    tokio::spawn(async move {
        let mut writer = UiStreamWriter::new(tx.clone());
        let stream_fut = async {
            let mut active_model = initial_model;
            writer.send_start(&active_model);
            writer.send_start_step();

            let res = agent
                .stream_prepared_with_events(prepared, |ev| match ev {
                    AgentEvent::Thinking { model } => {
                        active_model = model;
                    }
                    AgentEvent::ReasoningDelta(delta) => {
                        writer.send_reasoning_delta(&delta);
                    }
                    AgentEvent::TokenDelta(delta) => {
                        writer.send_text_delta(&delta);
                    }
                    AgentEvent::ToolInputAvailable {
                        tool_call_id,
                        tool_name,
                        title,
                        input,
                    } => {
                        writer.send_tool_input_available(
                            &tool_call_id,
                            &tool_name,
                            &title,
                            &input,
                        );
                    }
                    AgentEvent::ToolApprovalRequested {
                        approval_id,
                        tool_call_id,
                        reason,
                    } => {
                        writer.send_tool_approval_request(&approval_id, &tool_call_id, &reason);
                    }
                    AgentEvent::ToolOutputAvailable {
                        tool_call_id,
                        output,
                    } => {
                        writer.send_tool_output_available(&tool_call_id, &output);
                    }
                    AgentEvent::ToolOutputError {
                        tool_call_id,
                        error_text,
                    } => {
                        writer.send_tool_output_error(&tool_call_id, &error_text);
                    }
                    AgentEvent::ToolOutputDenied { tool_call_id } => {
                        writer.send_tool_output_denied(&tool_call_id);
                    }
                    AgentEvent::FileChangesUpdated(changes) => {
                        writer.send_file_changes(&changes);
                    }
                    AgentEvent::StepCompleted => {
                        writer.close_open_parts();
                        writer.send_finish_step();
                        writer.send_start_step();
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

fn is_image_part(part: &UiPartPayload) -> Option<&str> {
    if part.kind == "file" {
        let url = part.url.as_deref().map(str::trim).filter(|s| !s.is_empty())?;
        let media = part.media_type.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        let looks_like_image = media == "image"
            || media.starts_with("image/")
            || url.starts_with("data:image/");
        return looks_like_image.then_some(url);
    }
    if part.kind == "image" || part.kind == "image_url" {
        return part
            .url
            .as_deref()
            .or(part.image.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());
    }
    None
}

fn extract_tool_name(part: &UiPartPayload) -> Option<String> {
    if part.kind == "dynamic-tool" {
        return part
            .tool_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
    }
    if let Some(static_name) = part.kind.strip_prefix("tool-") {
        if !static_name.is_empty() {
            return Some(
                part.tool_name
                    .as_deref()
                    .unwrap_or(static_name)
                    .trim()
                    .to_string(),
            );
        }
    }
    None
}

fn extract_chat_turn(raw: &[UiMessagePayload]) -> (Vec<ChatMessage>, Vec<PendingToolApproval>) {
    let mut out = Vec::with_capacity(raw.len());
    let mut pending_approvals = Vec::new();
    let last_idx = raw.len().saturating_sub(1);

    for (msg_idx, msg) in raw.iter().enumerate() {
        let role = match msg.role.as_str() {
            "system" | "user" | "assistant" => msg.role.as_str(),
            _ => continue,
        };

        if role != "assistant" {
            let mut text = String::new();
            let mut images = Vec::new();
            for part in &msg.parts {
                if part.kind == "text" {
                    if let Some(t) = &part.text {
                        text.push_str(t);
                    }
                } else if let Some(img_url) = is_image_part(part) {
                    images.push(img_url.to_string());
                }
            }
            if text.is_empty() {
                if let Some(c) = &msg.content {
                    text.push_str(c);
                }
            }
            if !text.trim().is_empty() || !images.is_empty() {
                out.push(if images.is_empty() {
                    if role == "system" {
                        ChatMessage::system(text)
                    } else {
                        ChatMessage::user(text)
                    }
                } else {
                    ChatMessage::user_with_images(text, images)
                });
            }
            continue;
        }

        // Reconstruct ordered assistant steps (text / tool_calls / tool_results) plus any final approvals.
        let mut text_buf = String::new();
        let mut step_calls: Vec<ToolCall> = Vec::new();
        let mut step_results: Vec<ChatMessage> = Vec::new();
        let is_last_assistant = msg_idx == last_idx;

        let flush_step = |out_msgs: &mut Vec<ChatMessage>,
                          t_buf: &mut String,
                          calls: &mut Vec<ToolCall>,
                          results: &mut Vec<ChatMessage>| {
            if calls.is_empty() {
                if !t_buf.trim().is_empty() {
                    out_msgs.push(ChatMessage::assistant(std::mem::take(t_buf)));
                } else {
                    t_buf.clear();
                }
                return;
            }
            out_msgs.push(ChatMessage::assistant_tool_calls(
                std::mem::take(t_buf),
                std::mem::take(calls),
            ));
            out_msgs.append(results);
        };

        for part in &msg.parts {
            if part.kind == "step-start" {
                flush_step(&mut out, &mut text_buf, &mut step_calls, &mut step_results);
                continue;
            }
            if part.kind == "text" {
                if !step_calls.is_empty() {
                    flush_step(&mut out, &mut text_buf, &mut step_calls, &mut step_results);
                }
                if let Some(t) = &part.text {
                    text_buf.push_str(t);
                }
                continue;
            }

            if let Some(tool_name) = extract_tool_name(part) {
                let Some(call_id) = part
                    .tool_call_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    continue;
                };
                let input_val = part.input.clone().unwrap_or_else(|| json!({}));
                let args_str = input_val.to_string();
                let state = part.state.as_deref().unwrap_or("");

                match state {
                    "output-available" => {
                        step_calls.push(ToolCall {
                            id: call_id.to_string(),
                            name: tool_name.clone(),
                            arguments: args_str,
                        });
                        let output_str = match &part.output {
                            Some(Value::String(s)) => s.clone(),
                            Some(other) => other.to_string(),
                            None => String::new(),
                        };
                        step_results.push(ChatMessage::tool_result(
                            call_id,
                            tool_name,
                            output_str,
                        ));
                    }
                    "output-error" => {
                        step_calls.push(ToolCall {
                            id: call_id.to_string(),
                            name: tool_name.clone(),
                            arguments: args_str,
                        });
                        let err_str = part
                            .error_text
                            .as_deref()
                            .unwrap_or("Tool execution failed");
                        step_results.push(ChatMessage::tool_result(
                            call_id,
                            tool_name,
                            json!({ "error": err_str }).to_string(),
                        ));
                    }
                    "output-denied" => {
                        step_calls.push(ToolCall {
                            id: call_id.to_string(),
                            name: tool_name.clone(),
                            arguments: args_str,
                        });
                        step_results.push(ChatMessage::tool_result(
                            call_id,
                            tool_name,
                            json!({ "denied": "Tool execution denied by user." }).to_string(),
                        ));
                    }
                    "approval-responded" if is_last_assistant => {
                        if let Some(appr) = &part.approval {
                            if let Some(approved) = appr.approved {
                                step_calls.push(ToolCall {
                                    id: call_id.to_string(),
                                    name: tool_name.clone(),
                                    arguments: args_str,
                                });
                                pending_approvals.push(PendingToolApproval {
                                    tool_call_id: call_id.to_string(),
                                    tool_name,
                                    input: input_val,
                                    approved,
                                    reason: appr.reason.clone(),
                                });
                            }
                        }
                    }
                    "input-streaming"
                    | "input-available"
                    | "approval-requested"
                    | "approval-responded"
                        if !is_last_assistant =>
                    {
                        step_calls.push(ToolCall {
                            id: call_id.to_string(),
                            name: tool_name.clone(),
                            arguments: args_str,
                        });
                        let skipped_payload = if tool_name == "ask_question" {
                            json!({
                                "skipped": true,
                                "note": "User skipped the question by sending a new message.",
                                "answers": []
                            })
                        } else {
                            json!({
                                "skipped": true,
                                "note": "Tool execution skipped because the user sent a new message instead of granting or denying permission."
                            })
                        };
                        step_results.push(ChatMessage::tool_result(
                            call_id,
                            tool_name,
                            skipped_payload.to_string(),
                        ));
                    }
                    _ => {}
                }
            }
        }

        flush_step(&mut out, &mut text_buf, &mut step_calls, &mut step_results);
        if msg.parts.is_empty() {
            if let Some(c) = &msg.content {
                if !c.trim().is_empty() {
                    out.push(ChatMessage::assistant(c.clone()));
                }
            }
        }
    }

    (out, pending_approvals)
}

#[allow(dead_code)]
fn extract_chat_messages(raw: &[UiMessagePayload]) -> Vec<ChatMessage> {
    extract_chat_turn(raw).0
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

    fn send_tool_input_available(
        &mut self,
        tool_call_id: &str,
        tool_name: &str,
        title: &str,
        input: &Value,
    ) {
        self.close_open_parts();
        self.emit_json(json!({
            "type": "tool-input-available",
            "toolCallId": tool_call_id,
            "toolName": tool_name,
            "title": title,
            "input": input,
            "dynamic": true
        }));
    }

    fn send_tool_approval_request(&mut self, approval_id: &str, tool_call_id: &str, reason: &str) {
        self.close_open_parts();
        self.emit_json(json!({
            "type": "tool-approval-request",
            "approvalId": approval_id,
            "toolCallId": tool_call_id,
            "reason": reason
        }));
    }

    fn send_tool_output_available(&mut self, tool_call_id: &str, output: &Value) {
        self.close_open_parts();
        self.emit_json(json!({
            "type": "tool-output-available",
            "toolCallId": tool_call_id,
            "output": output,
            "dynamic": true
        }));
    }

    fn send_tool_output_error(&mut self, tool_call_id: &str, error_text: &str) {
        self.close_open_parts();
        self.emit_json(json!({
            "type": "tool-output-error",
            "toolCallId": tool_call_id,
            "errorText": error_text,
            "dynamic": true
        }));
    }

    fn send_tool_output_denied(&mut self, tool_call_id: &str) {
        self.close_open_parts();
        self.emit_json(json!({
            "type": "tool-output-denied",
            "toolCallId": tool_call_id
        }));
    }

    fn send_file_changes(&mut self, changes: &crate::tools::TurnFileChanges) {
        self.close_open_parts();
        self.emit_json(json!({
            "type": "data-file-changes",
            "id": "turn_file_changes",
            "data": changes
        }));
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

        let home_dir = dir.path().join("home");
        let cfg = AppConfig {
            home_dir: home_dir.clone(),
            workspace_dir: dir.path().to_path_buf(),
            config_file_path: home_dir.join("config.json"),
            openai_base_url: format!("http://{llm_addr}"),
            openai_api_key: "test-key".to_string(),
            openai_model: "mock-think".to_string(),
            ..Default::default()
        };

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
        let home_dir = dir.path().join("home");
        let cfg = AppConfig {
            home_dir: home_dir.clone(),
            workspace_dir: dir.path().to_path_buf(),
            config_file_path: home_dir.join("config.json"),
            openai_api_key: "sk-secret-value-1234".to_string(),
            ..Default::default()
        };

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

        let home_dir = dir.path().join("home");
        let cfg = AppConfig {
            home_dir: home_dir.clone(),
            workspace_dir: dir.path().to_path_buf(),
            config_file_path: home_dir.join("config.json"),
            openai_base_url: "http://127.0.0.1:1/v1".to_string(),
            ..Default::default()
        };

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

    #[tokio::test]
    async fn handles_multimodal_chat_and_audio_transcription() {
        let dir = tempdir().unwrap();
        let mock_provider = Router::new()
            .route(
                "/v1/chat/completions",
                post(|Json(body): Json<Value>| async move {
                    assert_eq!(body["model"], "vision-pro");
                    assert!(body.to_string().contains("data:image/png;base64,AAAA"));
                    ([(header::CONTENT_TYPE, "text/event-stream")], "data: {\"choices\":[{\"delta\":{\"content\":\"I see a test image.\"}}]}\n\ndata: [DONE]\n\n")
                }),
            )
            .route(
                "/v1/audio/transcriptions",
                post(|mut mp: Multipart| async move {
                    let mut model = String::new();
                    let mut bytes = Vec::new();
                    while let Some(f) = mp.next_field().await.unwrap() {
                        match f.name() {
                            Some("model") => model = f.text().await.unwrap(),
                            Some("file") => bytes = f.bytes().await.unwrap().to_vec(),
                            _ => {}
                        }
                    }
                    assert_eq!(model, "whisper-1");
                    assert_eq!(bytes, b"audio-data");
                    Json(json!({ "text": "transcribed prompt" }))
                }),
            );

        let provider_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let provider_addr = provider_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(provider_listener, mock_provider).await.unwrap();
        });

        let home_dir = dir.path().join("home");
        let cfg = AppConfig {
            home_dir: home_dir.clone(),
            workspace_dir: dir.path().to_path_buf(),
            config_file_path: home_dir.join("config.json"),
            openai_base_url: format!("http://{provider_addr}/v1"),
            openai_model: "text-base".to_string(),
            vision_model: "vision-pro".to_string(),
            voice_model: "whisper-1".to_string(),
            ..Default::default()
        };

        let llm = LlmClient::new(
            cfg.openai_base_url.clone(),
            "k".to_string(),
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

        let client = reqwest::Client::new();
        let chat_resp = client
            .post(format!("http://{api_addr}/api/chat"))
            .json(&json!({
                "id": "chat-vision",
                "messages": [{
                    "id": "u1",
                    "role": "user",
                    "parts": [
                        { "type": "text", "text": "What is in this?" },
                        { "type": "file", "mediaType": "image/png", "url": "data:image/png;base64,AAAA" }
                    ]
                }]
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(chat_resp.status(), 200);
        let chat_body = chat_resp.text().await.unwrap();
        assert!(chat_body.contains("I see a test image."));
        assert!(chat_body.contains("\"model\":\"vision-pro\""));

        let form = reqwest::multipart::Form::new().part(
            "file",
            reqwest::multipart::Part::bytes(b"audio-data".to_vec())
                .file_name("mic.webm")
                .mime_str("audio/webm")
                .unwrap(),
        );
        let stt_resp: Value = client
            .post(format!("http://{api_addr}/api/audio/transcriptions"))
            .multipart(form)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(stt_resp["text"], "transcribed prompt");
    }

    #[tokio::test]
    async fn manages_tools_config_and_executes_with_approval_flow() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let turn_counter = Arc::new(AtomicUsize::new(0));
        let turn_ref = Arc::clone(&turn_counter);
        let mock_llm = Router::new().route(
            "/chat/completions",
            post(move |Json(body): Json<Value>| {
                let n = turn_ref.fetch_add(1, Ordering::SeqCst);
                async move {
                    if n == 0 {
                        // Turn 1: tools array includes read_file, excludes disabled get_datetime
                        let tools_json = body["tools"].to_string();
                        assert!(tools_json.contains("write_file"));
                        assert!(!tools_json.contains("get_datetime"));
                        let sse = concat!(
                            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_w1\",\"function\":{\"name\":\"write_file\",\"arguments\":\"{\\\"path\\\":\\\"note.txt\\\",\\\"content\\\":\\\"saved ok\\\"}\"}}]}}]}\n\n",
                            "data: [DONE]\n\n"
                        );
                        ([(header::CONTENT_TYPE, "text/event-stream")], sse)
                    } else {
                        // Turn 2 (after approval): includes tool result from write_file
                        assert!(body["messages"].to_string().contains("bytes_written"));
                        let sse = concat!(
                            "data: {\"choices\":[{\"delta\":{\"content\":\"File saved successfully.\"}}]}\n\n",
                            "data: [DONE]\n\n"
                        );
                        ([(header::CONTENT_TYPE, "text/event-stream")], sse)
                    }
                }
            }),
        );
        let llm_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(llm_listener, mock_llm).await.unwrap();
        });

        let dir = tempdir().unwrap();
        let home_dir = dir.path().join("home");
        let work_dir = dir.path().join("work");
        std::fs::create_dir_all(&work_dir).unwrap();
        let cfg = AppConfig {
            home_dir: home_dir.clone(),
            workspace_dir: work_dir.clone(),
            config_file_path: home_dir.join("config.json"),
            openai_base_url: format!("http://{llm_addr}"),
            openai_api_key: "k".to_string(),
            openai_model: "mock-tools".to_string(),
            ..Default::default()
        };
        let llm = LlmClient::new(
            cfg.openai_base_url.clone(),
            "k".to_string(),
            "mock-tools".to_string(),
            vec![],
            0.0,
        )
        .unwrap();
        let agent = Arc::new(Agent::new(cfg, llm));
        let api_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_addr = api_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(api_listener, build_router(agent)).await.unwrap();
        });

        let client = reqwest::Client::new();
        // Disable get_datetime via PUT /api/tools
        let updated: Value = client
            .put(format!("http://{api_addr}/api/tools"))
            .json(&json!({
                "builtin_enabled": { "get_datetime": false },
                "confirm_mutations": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(updated["config"]["confirm_mutations"], true);
        let dt_entry = updated["builtins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["name"] == "get_datetime")
            .unwrap();
        assert_eq!(dt_entry["enabled"], false);

        // Step 1: request pauses with tool-approval-request before executing write_file
        let body1 = client
            .post(format!("http://{api_addr}/api/chat"))
            .json(&json!({
                "id": "chat-tools",
                "messages": [{
                    "id": "u1",
                    "role": "user",
                    "parts": [{ "type": "text", "text": "Write note.txt" }]
                }]
            }))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(body1.contains("\"type\":\"tool-input-available\""));
        assert!(body1.contains("\"type\":\"tool-approval-request\""));
        assert!(!work_dir.join("note.txt").exists());

        // Step 2: client sends approval-responded -> file is written & final text streams
        let body2 = client
            .post(format!("http://{api_addr}/api/chat"))
            .json(&json!({
                "id": "chat-tools",
                "messages": [
                    {
                        "id": "u1",
                        "role": "user",
                        "parts": [{ "type": "text", "text": "Write note.txt" }]
                    },
                    {
                        "id": "a1",
                        "role": "assistant",
                        "parts": [{
                            "type": "dynamic-tool",
                            "toolCallId": "call_w1",
                            "toolName": "write_file",
                            "state": "approval-responded",
                            "input": { "path": "note.txt", "content": "saved ok" },
                            "approval": { "id": "appr_call_w1", "approved": true }
                        }]
                    }
                ]
            }))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(body2.contains("\"type\":\"tool-output-available\""));
        assert!(body2.contains("\"type\":\"data-file-changes\""));
        assert!(body2.contains("File saved successfully."));
        assert_eq!(std::fs::read_to_string(work_dir.join("note.txt")).unwrap(), "saved ok");
    }

    #[tokio::test]
    async fn streams_file_changes_diff_parts_across_edits() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let turn_counter = Arc::new(AtomicUsize::new(0));
        let turn_ref = Arc::clone(&turn_counter);
        let mock_llm = Router::new().route(
            "/chat/completions",
            post(move || {
                let n = turn_ref.fetch_add(1, Ordering::SeqCst);
                async move {
                    let sse = match n {
                        0 => concat!(
                            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_e1\",\"function\":{\"name\":\"edit_file\",\"arguments\":\"{\\\"path\\\":\\\"src/app.rs\\\",\\\"old_text\\\":\\\"line2\\\",\\\"new_text\\\":\\\"line2_updated\\\"}\"}}]}}]}\n\n",
                            "data: [DONE]\n\n"
                        ),
                        1 => concat!(
                            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_e2\",\"function\":{\"name\":\"edit_file\",\"arguments\":\"{\\\"path\\\":\\\"src/app.rs\\\",\\\"old_text\\\":\\\"line3\\\",\\\"new_text\\\":\\\"line3_updated\\\\nline3_extra\\\"}\"}}]}}]}\n\n",
                            "data: [DONE]\n\n"
                        ),
                        _ => concat!(
                            "data: {\"choices\":[{\"delta\":{\"content\":\"Updated src/app.rs.\"}}]}\n\n",
                            "data: [DONE]\n\n"
                        ),
                    };
                    ([(header::CONTENT_TYPE, "text/event-stream")], sse)
                }
            }),
        );
        let llm_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(llm_listener, mock_llm).await.unwrap();
        });

        let dir = tempdir().unwrap();
        let home_dir = dir.path().join("home");
        let work_dir = dir.path().join("work");
        std::fs::create_dir_all(work_dir.join("src")).unwrap();
        std::fs::write(work_dir.join("src/app.rs"), "line1\nline2\nline3\nline4\n").unwrap();

        let mut cfg = AppConfig {
            home_dir: home_dir.clone(),
            workspace_dir: work_dir.clone(),
            config_file_path: home_dir.join("config.json"),
            openai_base_url: format!("http://{llm_addr}"),
            openai_api_key: "k".to_string(),
            openai_model: "mock-diff".to_string(),
            ..Default::default()
        };
        cfg.tools.confirm_mutations = false;
        let llm = LlmClient::new(
            cfg.openai_base_url.clone(),
            "k".to_string(),
            "mock-diff".to_string(),
            vec![],
            0.0,
        )
        .unwrap();
        let agent = Arc::new(Agent::new(cfg, llm));
        let api_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_addr = api_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(api_listener, build_router(agent)).await.unwrap();
        });

        let body = reqwest::Client::new()
            .post(format!("http://{api_addr}/api/chat"))
            .json(&json!({
                "id": "chat-diff",
                "messages": [{
                    "id": "u1",
                    "role": "user",
                    "parts": [{ "type": "text", "text": "Update app.rs" }]
                }]
            }))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();

        let file_change_chunks: Vec<Value> = body
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .filter_map(|raw| serde_json::from_str::<Value>(raw.trim()).ok())
            .filter(|val| val["type"] == "data-file-changes")
            .collect();

        assert_eq!(file_change_chunks.len(), 2);
        let latest = file_change_chunks.last().unwrap();
        assert_eq!(latest["id"], "turn_file_changes");
        assert_eq!(latest["data"]["files"].as_array().unwrap().len(), 1);
        assert_eq!(latest["data"]["total_added"], 3);
        assert_eq!(latest["data"]["total_deleted"], 2);
        assert!(body.contains("Updated src/app.rs."));
    }

    async fn assert_ask_question_roundtrip(
        is_multi_select: bool,
        options: Vec<&str>,
        selected: Vec<&str>,
        expected_reply: &str,
    ) {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let turn_counter = Arc::new(AtomicUsize::new(0));
        let turn_ref = Arc::clone(&turn_counter);
        let options_owned: Vec<String> = options.iter().map(|s| (*s).to_string()).collect();
        let selected_owned: Vec<String> = selected.iter().map(|s| (*s).to_string()).collect();
        let expected_owned = expected_reply.to_string();

        let mock_llm = Router::new().route(
            "/chat/completions",
            post(move |Json(body): Json<Value>| {
                let n = turn_ref.fetch_add(1, Ordering::SeqCst);
                let opts = options_owned.clone();
                let sel = selected_owned.clone();
                let reply = expected_owned.clone();
                async move {
                    if n == 0 {
                        let tools_json = body["tools"].to_string();
                        assert!(tools_json.contains("ask_question"));
                        let args = json!({
                            "questions": [{
                                "question": "Pick database?",
                                "options": opts,
                                "is_multi_select": is_multi_select
                            }]
                        })
                        .to_string();
                        let sse = format!(
                            "data: {}\n\ndata: [DONE]\n\n",
                            json!({
                                "choices": [{
                                    "delta": {
                                        "tool_calls": [{
                                            "index": 0,
                                            "id": "call_q1",
                                            "function": {
                                                "name": "ask_question",
                                                "arguments": args
                                            }
                                        }]
                                    }
                                }]
                            })
                        );
                        ([(header::CONTENT_TYPE, "text/event-stream")], sse)
                    } else {
                        let msgs_json = body["messages"].to_string();
                        for choice in &sel {
                            assert!(
                                msgs_json.contains(choice),
                                "missing selected choice {choice} in {msgs_json}"
                            );
                        }
                        let sse = format!(
                            "data: {}\n\ndata: [DONE]\n\n",
                            json!({
                                "choices": [{ "delta": { "content": reply } }]
                            })
                        );
                        ([(header::CONTENT_TYPE, "text/event-stream")], sse)
                    }
                }
            }),
        );
        let llm_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(llm_listener, mock_llm).await.unwrap();
        });

        let dir = tempdir().unwrap();
        let home_dir = dir.path().join("home");
        let cfg = AppConfig {
            home_dir: home_dir.clone(),
            workspace_dir: dir.path().join("work"),
            config_file_path: home_dir.join("config.json"),
            openai_base_url: format!("http://{llm_addr}"),
            openai_api_key: "k".to_string(),
            openai_model: "mock-ask".to_string(),
            ..Default::default()
        };
        let llm = LlmClient::new(
            cfg.openai_base_url.clone(),
            "k".to_string(),
            "mock-ask".to_string(),
            vec![],
            0.0,
        )
        .unwrap();
        let agent = Arc::new(Agent::new(cfg, llm));
        let api_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api_addr = api_listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(api_listener, build_router(agent)).await.unwrap();
        });

        let client = reqwest::Client::new();
        let body1 = client
            .post(format!("http://{api_addr}/api/chat"))
            .json(&json!({
                "id": "chat-q",
                "permission_preset": "turbo",
                "messages": [{
                    "id": "u1",
                    "role": "user",
                    "parts": [{ "type": "text", "text": "Set up a database" }]
                }]
            }))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(body1.contains("\"type\":\"tool-input-available\""));
        assert!(body1.contains("ask_question"));
        assert!(!body1.contains("\"type\":\"tool-output-error\""));

        let body2 = client
            .post(format!("http://{api_addr}/api/chat"))
            .json(&json!({
                "id": "chat-q",
                "permission_preset": "turbo",
                "messages": [
                    {
                        "id": "u1",
                        "role": "user",
                        "parts": [{ "type": "text", "text": "Set up a database" }]
                    },
                    {
                        "id": "a1",
                        "role": "assistant",
                        "parts": [{
                            "type": "dynamic-tool",
                            "toolCallId": "call_q1",
                            "toolName": "ask_question",
                            "state": "output-available",
                            "input": {
                                "questions": [{
                                    "question": "Pick database?",
                                    "options": options,
                                    "is_multi_select": is_multi_select
                                }]
                            },
                            "output": {
                                "answers": [{
                                    "question": "Pick database?",
                                    "selected": selected
                                }]
                            }
                        }]
                    }
                ]
            }))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(body2.contains(expected_reply));
    }

    #[tokio::test]
    async fn pauses_for_ask_question_and_resumes_on_output() {
        assert_ask_question_roundtrip(
            false,
            vec!["SQLite", "PostgreSQL"],
            vec!["PostgreSQL"],
            "Great, setting up PostgreSQL.",
        )
        .await;

        assert_ask_question_roundtrip(
            true,
            vec!["SQLite", "PostgreSQL", "Redis"],
            vec!["PostgreSQL", "Redis"],
            "Setting up both PostgreSQL and Redis.",
        )
        .await;
    }

    #[tokio::test]
    async fn skips_pending_question_and_approval_on_new_user_message() {
        let raw: Vec<UiMessagePayload> = serde_json::from_value(json!([
            {
                "id": "u1",
                "role": "user",
                "parts": [{ "type": "text", "text": "Write notes.txt and ask format" }]
            },
            {
                "id": "a1",
                "role": "assistant",
                "parts": [
                    {
                        "type": "dynamic-tool",
                        "toolCallId": "call_q_pending",
                        "toolName": "ask_question",
                        "state": "input-available",
                        "input": { "questions": [{ "question": "Format?", "options": ["Markdown", "Plain"] }] }
                    },
                    {
                        "type": "dynamic-tool",
                        "toolCallId": "call_w_pending",
                        "toolName": "write_file",
                        "state": "approval-requested",
                        "input": { "path": "notes.txt", "content": "hi" },
                        "approval": { "id": "appr-1" }
                    }
                ]
            },
            {
                "id": "u2",
                "role": "user",
                "parts": [{ "type": "text", "text": "Skip those and summarize instead." }]
            }
        ]))
        .unwrap();

        let (msgs, approvals) = extract_chat_turn(&raw);
        assert!(approvals.is_empty());

        let tool_results: Vec<(&str, &str)> = msgs
            .iter()
            .filter(|m| m.role == "tool")
            .map(|m| {
                (
                    m.tool_call_id.as_deref().unwrap_or(""),
                    m.content.as_str(),
                )
            })
            .collect();
        assert_eq!(tool_results.len(), 2);
        assert_eq!(tool_results[0].0, "call_q_pending");
        assert!(tool_results[0].1.contains("\"skipped\":true"));
        assert!(!tool_results[0].1.contains("\"denied\""));
        assert_eq!(tool_results[1].0, "call_w_pending");
        assert!(tool_results[1].1.contains("\"skipped\":true"));
        assert!(!tool_results[1].1.contains("\"denied\""));
        assert_eq!(
            msgs.last().map(|m| m.content.as_str()),
            Some("Skip those and summarize instead.")
        );
    }
}
