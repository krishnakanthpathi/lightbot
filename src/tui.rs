//! Interactive OpenCode / Gemini CLI-inspired Ratatui TUI for LightBot.

use crate::agent::{Agent, AgentEvent, AgentReply};
use crate::brand::{palette_rgb, EVE_SPRITE};
use crate::config::mask_secret;
use anyhow::Result;
use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyModifiers,
        MouseEventKind,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Paragraph},
    Frame, Terminal,
};
use std::io::{self, Stdout};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

const SLASH_HELP: &[(&str, &str)] = &[
    ("/config", "Show active endpoint, model, and MCP servers"),
    ("/model <name>", "Switch active LLM model"),
    ("/url <url>", "Switch OpenAI-compatible base URL"),
    ("/key <key>", "Set API key"),
    ("/preset <name>", "Apply ollama | groq | openrouter preset"),
    ("/save", "Save current config to ~/.lightbot/config.json"),
    ("/tools", "List loaded native and MCP tools"),
    ("/skills", "List loaded markdown skills"),
    ("/reset", "Clear conversation history"),
    ("/help", "Show TUI keybindings and slash commands"),
    ("/exit", "Exit LightBot TUI"),
];

enum ChatEntry {
    User(String),
    Assistant {
        model: String,
        text: String,
    },
    Tool {
        name: String,
        args_preview: String,
        ok: Option<bool>,
        duration_ms: Option<u128>,
        summary: String,
    },
    Info(String),
    Error(String),
}

enum UiEvent {
    Agent(AgentEvent),
    Finished(Result<AgentReply, String>),
}

struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;
        terminal.clear()?;
        Ok(Self { terminal })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(
            self.terminal.backend_mut(),
            LeaveAlternateScreen,
            DisableMouseCapture
        );
        let _ = self.terminal.show_cursor();
    }
}

struct TuiState {
    entries: Vec<ChatEntry>,
    input: String,
    cursor_chars: usize,
    history: Vec<String>,
    history_idx: Option<usize>,
    scroll_offset: u16,
    auto_follow: bool,
    busy: bool,
    status_text: String,
    started_at: Option<Instant>,
    spinner_idx: usize,
    active_task: Option<JoinHandle<()>>,
    streaming_idx: Option<usize>,
    should_quit: bool,
}

impl TuiState {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            input: String::new(),
            cursor_chars: 0,
            history: Vec::new(),
            history_idx: None,
            scroll_offset: 0,
            auto_follow: true,
            busy: false,
            status_text: String::new(),
            started_at: None,
            spinner_idx: 0,
            active_task: None,
            streaming_idx: None,
            should_quit: false,
        }
    }

    fn insert_char(&mut self, c: char) {
        let byte_idx = char_to_byte_idx(&self.input, self.cursor_chars);
        self.input.insert(byte_idx, c);
        self.cursor_chars += 1;
    }

    fn backspace(&mut self) {
        if self.cursor_chars > 0 {
            let end = char_to_byte_idx(&self.input, self.cursor_chars);
            let start = char_to_byte_idx(&self.input, self.cursor_chars - 1);
            self.input.replace_range(start..end, "");
            self.cursor_chars -= 1;
        }
    }

    fn delete_char(&mut self) {
        let total = self.input.chars().count();
        if self.cursor_chars < total {
            let start = char_to_byte_idx(&self.input, self.cursor_chars);
            let end = char_to_byte_idx(&self.input, self.cursor_chars + 1);
            self.input.replace_range(start..end, "");
        }
    }

    fn delete_word_back(&mut self) {
        if self.cursor_chars == 0 {
            return;
        }
        let chars: Vec<char> = self.input.chars().collect();
        let mut idx = self.cursor_chars;
        while idx > 0 && chars[idx - 1].is_whitespace() {
            idx -= 1;
        }
        while idx > 0 && !chars[idx - 1].is_whitespace() {
            idx -= 1;
        }
        let start = char_to_byte_idx(&self.input, idx);
        let end = char_to_byte_idx(&self.input, self.cursor_chars);
        self.input.replace_range(start..end, "");
        self.cursor_chars = idx;
    }

    fn cancel_active(&mut self) {
        if let Some(handle) = self.active_task.take() {
            handle.abort();
            self.busy = false;
            self.streaming_idx = None;
            self.started_at = None;
            self.entries
                .push(ChatEntry::Info("Request cancelled.".to_string()));
            self.auto_follow = true;
        }
    }
}

/// Launch interactive Ratatui TUI chat loop.
pub async fn run_tui(agent: Arc<Agent>, session_id: String) -> Result<()> {
    let mut guard = TerminalGuard::enter()?;
    let mut state = TuiState::new();

    let (key_tx, mut key_rx) = mpsc::unbounded_channel::<Event>();
    std::thread::spawn(move || {
        while let Ok(ev) = event::read() {
            if key_tx.send(ev).is_err() {
                break;
            }
        }
    });

    let (ui_tx, mut ui_rx) = mpsc::unbounded_channel::<UiEvent>();
    let mut tick = tokio::time::interval(Duration::from_millis(80));

    loop {
        let cfg = agent.config_snapshot().await;
        let tools_count = agent.tools().all_definitions().len();
        let mcp_count = agent.tools().mcp().connected_servers().len();

        guard
            .terminal
            .draw(|f| draw_ui(f, &mut state, &cfg, tools_count, mcp_count))?;

        if state.should_quit {
            break;
        }

        tokio::select! {
            _ = tick.tick() => {
                if state.busy {
                    state.spinner_idx = (state.spinner_idx + 1) % SPINNER.len();
                }
            }
            Some(ev) = ui_rx.recv() => {
                handle_ui_event(&mut state, ev);
            }
            Some(term_ev) = key_rx.recv() => {
                match term_ev {
                    Event::Key(key) => {
                        handle_key_event(&mut state, &agent, &session_id, &ui_tx, key).await;
                    }
                    Event::Mouse(mouse) => match mouse.kind {
                        MouseEventKind::ScrollUp => {
                            state.auto_follow = false;
                            state.scroll_offset = state.scroll_offset.saturating_sub(3);
                        }
                        MouseEventKind::ScrollDown => {
                            state.scroll_offset = state.scroll_offset.saturating_add(3);
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
    }

    state.cancel_active();
    Ok(())
}

fn handle_ui_event(state: &mut TuiState, ev: UiEvent) {
    match ev {
        UiEvent::Agent(ae) => match ae {
            AgentEvent::Thinking { turn, model } => {
                state.streaming_idx = None;
                state.status_text = if turn > 1 {
                    format!("Thinking (step {turn}, {model})…")
                } else {
                    format!("Thinking ({model})…")
                };
            }
            AgentEvent::ReasoningDelta => {
                state.status_text = "Reasoning…".to_string();
            }
            AgentEvent::TokenDelta(chunk) => {
                state.status_text = "Streaming…".to_string();
                if let Some(idx) = state.streaming_idx {
                    if let Some(ChatEntry::Assistant { text, .. }) = state.entries.get_mut(idx) {
                        text.push_str(&chunk);
                    }
                } else {
                    state.entries.push(ChatEntry::Assistant {
                        model: String::new(),
                        text: chunk,
                    });
                    state.streaming_idx = Some(state.entries.len() - 1);
                }
                state.auto_follow = true;
            }
            AgentEvent::ToolStart { name, args_preview } => {
                state.streaming_idx = None;
                state.status_text = format!("Running {name}…");
                state.entries.push(ChatEntry::Tool {
                    name,
                    args_preview,
                    ok: None,
                    duration_ms: None,
                    summary: String::new(),
                });
                state.auto_follow = true;
            }
            AgentEvent::ToolEnd {
                name,
                ok,
                duration_ms,
                summary,
            } => {
                if let Some(ChatEntry::Tool {
                    name: t_name,
                    ok: t_ok,
                    duration_ms: t_dur,
                    summary: t_sum,
                    ..
                }) = state
                    .entries
                    .iter_mut()
                    .rev()
                    .find(|e| matches!(e, ChatEntry::Tool { name: n, ok: None, .. } if n == &name))
                {
                    let _ = t_name;
                    *t_ok = Some(ok);
                    *t_dur = Some(duration_ms);
                    *t_sum = summary;
                }
                state.auto_follow = true;
            }
        },
        UiEvent::Finished(res) => {
            state.busy = false;
            state.started_at = None;
            state.active_task = None;
            match res {
                Ok(reply) => {
                    if let Some(idx) = state.streaming_idx {
                        if let Some(ChatEntry::Assistant { model, text }) =
                            state.entries.get_mut(idx)
                        {
                            *model = reply.model;
                            if text.trim().is_empty() && !reply.output.is_empty() {
                                *text = reply.output;
                            }
                        }
                    } else if !reply.output.is_empty() {
                        state.entries.push(ChatEntry::Assistant {
                            model: reply.model,
                            text: reply.output,
                        });
                    }
                }
                Err(err_msg) => {
                    state.entries.push(ChatEntry::Error(err_msg));
                }
            }
            state.streaming_idx = None;
            state.auto_follow = true;
        }
    }
}

async fn handle_key_event(
    state: &mut TuiState,
    agent: &Arc<Agent>,
    session_id: &str,
    ui_tx: &mpsc::UnboundedSender<UiEvent>,
    key: KeyEvent,
) {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        if state.busy {
            state.cancel_active();
        } else {
            state.should_quit = true;
        }
        return;
    }

    match key.code {
        KeyCode::Esc => {
            if state.busy {
                state.cancel_active();
            } else {
                state.input.clear();
                state.cursor_chars = 0;
            }
        }
        KeyCode::PageUp => {
            state.auto_follow = false;
            state.scroll_offset = state.scroll_offset.saturating_sub(8);
        }
        KeyCode::PageDown => {
            state.scroll_offset = state.scroll_offset.saturating_add(8);
        }
        KeyCode::Up => {
            if state.history.is_empty() {
                return;
            }
            let next = match state.history_idx {
                None => state.history.len() - 1,
                Some(0) => 0,
                Some(i) => i - 1,
            };
            state.history_idx = Some(next);
            state.input = state.history[next].clone();
            state.cursor_chars = state.input.chars().count();
        }
        KeyCode::Down => {
            if let Some(i) = state.history_idx {
                if i + 1 < state.history.len() {
                    state.history_idx = Some(i + 1);
                    state.input = state.history[i + 1].clone();
                } else {
                    state.history_idx = None;
                    state.input.clear();
                }
                state.cursor_chars = state.input.chars().count();
            }
        }
        KeyCode::Left => {
            state.cursor_chars = state.cursor_chars.saturating_sub(1);
        }
        KeyCode::Right => {
            let max = state.input.chars().count();
            if state.cursor_chars < max {
                state.cursor_chars += 1;
            }
        }
        KeyCode::Home => state.cursor_chars = 0,
        KeyCode::End => state.cursor_chars = state.input.chars().count(),
        KeyCode::Backspace => state.backspace(),
        KeyCode::Delete => state.delete_char(),
        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.input.clear();
            state.cursor_chars = 0;
        }
        KeyCode::Char('w') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.delete_word_back();
        }
        KeyCode::Tab => {
            if state.input.starts_with('/') {
                let prefix = state.input.trim();
                if let Some((cmd, _)) = SLASH_HELP
                    .iter()
                    .find(|(c, _)| c.split_whitespace().next().unwrap_or("").starts_with(prefix))
                {
                    let base = cmd.split_whitespace().next().unwrap_or(cmd);
                    state.input = if cmd.contains('<') {
                        format!("{base} ")
                    } else {
                        base.to_string()
                    };
                    state.cursor_chars = state.input.chars().count();
                }
            }
        }
        KeyCode::Enter => {
            if state.busy {
                return;
            }
            let prompt = state.input.trim().to_string();
            if prompt.is_empty() {
                return;
            }
            state.input.clear();
            state.cursor_chars = 0;
            state.history_idx = None;
            state.history.push(prompt.clone());

            if prompt.starts_with('/') {
                if handle_tui_slash(state, agent, session_id, &prompt).await {
                    return;
                }
            }

            state.entries.push(ChatEntry::User(prompt.clone()));
            state.auto_follow = true;
            state.busy = true;
            state.started_at = Some(Instant::now());
            state.status_text = "Connecting…".to_string();
            state.streaming_idx = None;

            let agent_ref = Arc::clone(agent);
            let sess = session_id.to_string();
            let tx = ui_tx.clone();
            let handle = tokio::spawn(async move {
                let tx_ev = tx.clone();
                let res = agent_ref
                    .run_with_events(&sess, "tui", &prompt, move |ev| {
                        let _ = tx_ev.send(UiEvent::Agent(ev));
                    })
                    .await
                    .map_err(|e| format!("{e:#}"));
                let _ = tx.send(UiEvent::Finished(res));
            });
            state.active_task = Some(handle);
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            state.insert_char(c);
        }
        _ => {}
    }
}

async fn handle_tui_slash(
    state: &mut TuiState,
    agent: &Arc<Agent>,
    session_id: &str,
    cmd: &str,
) -> bool {
    let mut parts = cmd.splitn(2, char::is_whitespace);
    let op = parts.next().unwrap_or("");
    let arg = parts.next().unwrap_or("").trim();

    match op {
        "/exit" | "/quit" => {
            state.should_quit = true;
            true
        }
        "/help" => {
            let lines: Vec<String> = SLASH_HELP
                .iter()
                .map(|(c, d)| format!("{c:<16} {d}"))
                .collect();
            state.entries.push(ChatEntry::Info(lines.join("\n")));
            state.auto_follow = true;
            true
        }
        "/config" => {
            let snap = agent.config_snapshot().await;
            let servers = agent.tools().mcp().connected_servers();
            let info = format!(
                "config file : {} (exists: {})\nloaded from : {}\nurl         : {}\nmodel       : {}\napi key     : {}\nmcp active  : {:?}\ntelegram    : {}",
                snap.config_file_path.display(),
                snap.config_file_path.is_file(),
                snap.config_source,
                snap.openai_base_url,
                snap.openai_model,
                snap.masked_api_key(),
                servers,
                if snap.gateways.telegram_bot_token.trim().is_empty() {
                    "(unset)".to_string()
                } else {
                    mask_secret(&snap.gateways.telegram_bot_token)
                }
            );
            state.entries.push(ChatEntry::Info(info));
            state.auto_follow = true;
            true
        }
        "/model" => {
            if arg.is_empty() {
                let snap = agent.config_snapshot().await;
                state.entries.push(ChatEntry::Info(format!(
                    "Current model: {} (fallbacks: {:?})\nUsage: /model <model_name>",
                    snap.openai_model, snap.fallback_models
                )));
            } else {
                match agent.update_llm_field("model", arg).await {
                    Ok(snap) => state.entries.push(ChatEntry::Info(format!(
                        "Switched model to '{}' (use /save to persist).",
                        snap.openai_model
                    ))),
                    Err(e) => state.entries.push(ChatEntry::Error(e.to_string())),
                }
            }
            state.auto_follow = true;
            true
        }
        "/url" => {
            if arg.is_empty() {
                let snap = agent.config_snapshot().await;
                state.entries.push(ChatEntry::Info(format!(
                    "Current url: {}\nUsage: /url http://127.0.0.1:11434/v1",
                    snap.openai_base_url
                )));
            } else {
                match agent.update_llm_field("url", arg).await {
                    Ok(snap) => state.entries.push(ChatEntry::Info(format!(
                        "Switched url to '{}' (use /save to persist).",
                        snap.openai_base_url
                    ))),
                    Err(e) => state.entries.push(ChatEntry::Error(e.to_string())),
                }
            }
            state.auto_follow = true;
            true
        }
        "/key" => {
            if arg.is_empty() {
                state
                    .entries
                    .push(ChatEntry::Info("Usage: /key <api_key>".to_string()));
            } else {
                match agent.update_llm_field("key", arg).await {
                    Ok(snap) => state.entries.push(ChatEntry::Info(format!(
                        "Updated api key ({}) (use /save to persist).",
                        snap.masked_api_key()
                    ))),
                    Err(e) => state.entries.push(ChatEntry::Error(e.to_string())),
                }
            }
            state.auto_follow = true;
            true
        }
        "/preset" => {
            if arg.is_empty() {
                state.entries.push(ChatEntry::Info(
                    "Usage: /preset ollama | groq | openrouter".to_string(),
                ));
            } else {
                match agent.apply_preset(arg).await {
                    Ok((desc, snap)) => state.entries.push(ChatEntry::Info(format!(
                        "Applied {desc}, model='{}' (use /save to persist).",
                        snap.openai_model
                    ))),
                    Err(e) => state.entries.push(ChatEntry::Error(e.to_string())),
                }
            }
            state.auto_follow = true;
            true
        }
        "/save" => {
            match agent.save_config().await {
                Ok(p) => state
                    .entries
                    .push(ChatEntry::Info(format!("Saved config to {}", p.display()))),
                Err(e) => state.entries.push(ChatEntry::Error(e.to_string())),
            }
            state.auto_follow = true;
            true
        }
        "/tools" => {
            let names: Vec<String> = agent
                .tools()
                .all_definitions()
                .into_iter()
                .map(|t| format!("- {}: {}", t.function.name, t.function.description))
                .collect();
            state.entries.push(ChatEntry::Info(names.join("\n")));
            state.auto_follow = true;
            true
        }
        "/skills" => {
            let lines: Vec<String> = agent
                .skills()
                .list()
                .into_iter()
                .map(|s| format!("- {}: {}", s.name, s.description))
                .collect();
            let text = if lines.is_empty() {
                "No custom markdown skills loaded.".to_string()
            } else {
                lines.join("\n")
            };
            state.entries.push(ChatEntry::Info(text));
            state.auto_follow = true;
            true
        }
        "/reset" => {
            agent.reset_session(session_id).await;
            state.entries.clear();
            state
                .entries
                .push(ChatEntry::Info("Session history cleared.".to_string()));
            state.auto_follow = true;
            true
        }
        _ => {
            state.entries.push(ChatEntry::Info(format!(
                "Unknown command '{op}'. Type /help for slash commands."
            )));
            state.auto_follow = true;
            true
        }
    }
}

fn draw_ui(
    f: &mut Frame<'_>,
    state: &mut TuiState,
    cfg: &crate::config::AppConfig,
    tools_count: usize,
    mcp_count: usize,
) {
    let area = f.area();
    let show_slash = state.input.starts_with('/') && !state.busy;
    let slash_matches: Vec<&(&str, &str)> = if show_slash {
        let q = state.input.trim();
        SLASH_HELP
            .iter()
            .filter(|(c, _)| c.starts_with(q))
            .take(5)
            .collect()
    } else {
        Vec::new()
    };
    let slash_height = if slash_matches.is_empty() {
        0
    } else {
        slash_matches.len() as u16 + 2
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(slash_height),
            Constraint::Length(3),
            Constraint::Length(1),
        ])
        .split(area);

    draw_header(f, chunks[0], cfg, tools_count, mcp_count);
    draw_chat(f, chunks[1], state, cfg);
    if slash_height > 0 {
        draw_slash_menu(f, chunks[2], &slash_matches);
    }
    draw_input(f, chunks[3], state);
    draw_footer(f, chunks[4], state);
}

fn draw_header(
    f: &mut Frame<'_>,
    area: Rect,
    cfg: &crate::config::AppConfig,
    tools_count: usize,
    mcp_count: usize,
) {
    let line = Line::from(vec![
        Span::styled("( ", Style::default().fg(Color::White)),
        Span::styled("≡ ≡", Style::default().fg(Color::Rgb(36, 178, 250)).add_modifier(Modifier::BOLD)),
        Span::styled(" ) ", Style::default().fg(Color::White)),
        Span::styled(
            format!("LightBot v{}", env!("CARGO_PKG_VERSION")),
            Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
        Span::styled(cfg.openai_model.clone(), Style::default().fg(Color::Cyan)),
        Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
        Span::styled(cfg.openai_base_url.clone(), Style::default().fg(Color::Gray)),
        Span::styled(
            format!("  ·  mcp:{mcp_count} tools:{tools_count}"),
            Style::default().fg(Color::DarkGray),
        ),
    ]);

    let header = Paragraph::new(line).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Rgb(42, 68, 88))),
    );
    f.render_widget(header, area);
}

fn draw_chat(
    f: &mut Frame<'_>,
    area: Rect,
    state: &mut TuiState,
    cfg: &crate::config::AppConfig,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Rgb(45, 52, 64)));
    let inner = block.inner(area);
    f.render_widget(block, area);

    if state.entries.is_empty() && !state.busy {
        let welcome = build_eve_welcome_lines(cfg);
        let top_pad = inner.height.saturating_sub(welcome.len() as u16) / 2;
        let mut padded = vec![Line::raw(""); top_pad as usize];
        padded.extend(welcome);
        let widget = Paragraph::new(padded).alignment(Alignment::Center);
        f.render_widget(widget, inner);
        return;
    }

    let wrap_w = inner.width.saturating_sub(4).max(16) as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();

    for entry in &state.entries {
        match entry {
            ChatEntry::User(text) => {
                for (i, wline) in wrap_text(text, wrap_w).into_iter().enumerate() {
                    let prefix = if i == 0 {
                        Span::styled(
                            "┃ You: ",
                            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
                        )
                    } else {
                        Span::styled("┃      ", Style::default().fg(Color::Cyan))
                    };
                    lines.push(Line::from(vec![
                        prefix,
                        Span::styled(wline, Style::default().fg(Color::White)),
                    ]));
                }
                lines.push(Line::raw(""));
            }
            ChatEntry::Tool {
                name,
                args_preview,
                ok,
                duration_ms,
                summary,
            } => {
                let (badge, color) = match ok {
                    None => ("⠋", Color::Yellow),
                    Some(true) => ("✓", Color::Green),
                    Some(false) => ("✗", Color::Red),
                };
                let dur = duration_ms
                    .map(|d| format!(" {d}ms"))
                    .unwrap_or_default();
                let mut spans = vec![
                    Span::styled("  ⚙ ", Style::default().fg(Color::DarkGray)),
                    Span::styled(name.clone(), Style::default().fg(Color::Rgb(160, 210, 255))),
                    Span::styled(format!("({args_preview}) "), Style::default().fg(Color::DarkGray)),
                    Span::styled(format!("{badge}{dur}"), Style::default().fg(color)),
                ];
                if !summary.is_empty() && ok == &Some(false) {
                    spans.push(Span::styled(format!(" — {summary}"), Style::default().fg(Color::Red)));
                }
                lines.push(Line::from(spans));
            }
            ChatEntry::Assistant { model, text } => {
                let header_label = if model.is_empty() {
                    "◆ LightBot".to_string()
                } else {
                    format!("◆ LightBot ({model})")
                };
                lines.push(Line::from(vec![Span::styled(
                    header_label,
                    Style::default().fg(Color::Rgb(36, 178, 250)).add_modifier(Modifier::BOLD),
                )]));
                for wline in wrap_text(text, wrap_w) {
                    lines.push(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(wline, Style::default().fg(Color::Rgb(240, 244, 248))),
                    ]));
                }
                lines.push(Line::raw(""));
            }
            ChatEntry::Info(text) => {
                for wline in wrap_text(text, wrap_w) {
                    lines.push(Line::from(vec![
                        Span::styled("• ", Style::default().fg(Color::Yellow)),
                        Span::styled(wline, Style::default().fg(Color::Gray)),
                    ]));
                }
                lines.push(Line::raw(""));
            }
            ChatEntry::Error(text) => {
                for wline in wrap_text(text, wrap_w) {
                    lines.push(Line::from(vec![
                        Span::styled("✗ ", Style::default().fg(Color::Red)),
                        Span::styled(wline, Style::default().fg(Color::LightRed)),
                    ]));
                }
                lines.push(Line::raw(""));
            }
        }
    }

    if state.busy {
        let spin = SPINNER[state.spinner_idx];
        let secs = state
            .started_at
            .map(|t| format!("{:.1}s", t.elapsed().as_secs_f32()))
            .unwrap_or_default();
        lines.push(Line::from(vec![
            Span::styled(
                format!("{spin} "),
                Style::default().fg(Color::Rgb(36, 178, 250)).add_modifier(Modifier::BOLD),
            ),
            Span::styled(state.status_text.clone(), Style::default().fg(Color::Cyan)),
            Span::styled(format!(" ({secs})"), Style::default().fg(Color::DarkGray)),
        ]));
    }

    let total_lines = lines.len() as u16;
    let max_scroll = total_lines.saturating_sub(inner.height);
    if state.auto_follow {
        state.scroll_offset = max_scroll;
    } else if state.scroll_offset >= max_scroll {
        state.scroll_offset = max_scroll;
        state.auto_follow = true;
    }

    let paragraph = Paragraph::new(lines).scroll((state.scroll_offset, 0));
    f.render_widget(paragraph, inner);
}

fn build_eve_welcome_lines(cfg: &crate::config::AppConfig) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for pair in EVE_SPRITE.chunks_exact(2) {
        let mut spans = Vec::new();
        for (tc, bc) in pair[0].chars().zip(pair[1].chars()) {
            let tc_rgb = palette_rgb(tc);
            let bc_rgb = palette_rgb(bc);
            match (tc_rgb, bc_rgb) {
                (None, None) => spans.push(Span::raw(" ")),
                (Some((r, g, b)), Some((r2, g2, b2))) if (r, g, b) == (r2, g2, b2) => {
                    spans.push(Span::styled("█", Style::default().fg(Color::Rgb(r, g, b))));
                }
                (Some((r, g, b)), Some((r2, g2, b2))) => {
                    spans.push(Span::styled(
                        "▀",
                        Style::default()
                            .fg(Color::Rgb(r, g, b))
                            .bg(Color::Rgb(r2, g2, b2)),
                    ));
                }
                (Some((r, g, b)), None) => {
                    spans.push(Span::styled("▀", Style::default().fg(Color::Rgb(r, g, b))));
                }
                (None, Some((r2, g2, b2))) => {
                    spans.push(Span::styled("▄", Style::default().fg(Color::Rgb(r2, g2, b2))));
                }
            }
        }
        out.push(Line::from(spans));
    }
    out.push(Line::raw(""));
    out.push(Line::from(vec![
        Span::styled("LightBot ", Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
        Span::styled(
            format!("v{}", env!("CARGO_PKG_VERSION")),
            Style::default().fg(Color::Rgb(36, 178, 250)),
        ),
    ]));
    out.push(Line::from(vec![Span::styled(
        format!("endpoint: {} · source: {}", cfg.openai_base_url, cfg.config_source),
        Style::default().fg(Color::DarkGray),
    )]));
    out.push(Line::from(vec![Span::styled(
        "Type a message, or try /preset groq, /preset ollama, /config, /tools",
        Style::default().fg(Color::Gray),
    )]));
    out
}

fn draw_slash_menu(f: &mut Frame<'_>, area: Rect, matches: &[&(&str, &str)]) {
    let lines: Vec<Line<'static>> = matches
        .iter()
        .map(|(cmd, desc)| {
            Line::from(vec![
                Span::styled(format!(" {cmd:<16}"), Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
                Span::styled((*desc).to_string(), Style::default().fg(Color::Gray)),
            ])
        })
        .collect();
    let block = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(" Commands (Tab to complete) ")
            .border_style(Style::default().fg(Color::Rgb(42, 68, 88))),
    );
    f.render_widget(block, area);
}

fn draw_input(f: &mut Frame<'_>, area: Rect, state: &TuiState) {
    let border_color = if state.busy {
        Color::Yellow
    } else {
        Color::Rgb(36, 178, 250)
    };
    let title = if state.busy {
        " Busy (Esc to cancel) "
    } else {
        " Prompt "
    };

    let display = if state.input.is_empty() && !state.busy {
        Line::from(vec![
            Span::styled("> ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
            Span::styled("Ask LightBot anything or type /help…", Style::default().fg(Color::DarkGray)),
        ])
    } else {
        Line::from(vec![
            Span::styled("> ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
            Span::styled(state.input.clone(), Style::default().fg(Color::White)),
        ])
    };

    let widget = Paragraph::new(display).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(title)
            .border_style(Style::default().fg(border_color)),
    );
    f.render_widget(widget, area);

    if !state.busy {
        let max_cursor_x = area.width.saturating_sub(4) as usize;
        let x_off = state.cursor_chars.min(max_cursor_x) as u16;
        f.set_cursor_position((area.x + 3 + x_off, area.y + 1));
    }
}

fn draw_footer(f: &mut Frame<'_>, area: Rect, state: &TuiState) {
    let right = if state.busy {
        "Streaming response…"
    } else if !state.auto_follow {
        "Scroll locked (PgDn to bottom)"
    } else {
        "Ready"
    };
    let text = format!(
        " Enter send · Esc cancel · ↑↓ history · PgUp/Dn scroll · /help · Ctrl+C quit   [{right}]"
    );
    let footer = Paragraph::new(text).style(Style::default().fg(Color::DarkGray));
    f.render_widget(footer, area);
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(i, _)| i)
        .unwrap_or(s.len())
}

fn wrap_text(text: &str, max_width: usize) -> Vec<String> {
    if max_width == 0 {
        return vec![text.to_string()];
    }
    let mut lines = Vec::new();
    for raw_line in text.split('\n') {
        if raw_line.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut cur_len = 0usize;
        for word in raw_line.split_inclusive(' ') {
            let wlen = word.chars().count();
            if cur_len + wlen > max_width && cur_len > 0 {
                lines.push(current.trim_end().to_string());
                current.clear();
                cur_len = 0;
            }
            if wlen > max_width {
                for ch in word.chars() {
                    if cur_len >= max_width {
                        lines.push(current.clone());
                        current.clear();
                        cur_len = 0;
                    }
                    current.push(ch);
                    cur_len += 1;
                }
            } else {
                current.push_str(word);
                cur_len += wlen;
            }
        }
        if !current.is_empty() {
            lines.push(current.trim_end().to_string());
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}
