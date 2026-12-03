//! LightBot CLI entry point for minimal chat backend and configuration.

mod agent;
mod brand;
mod config;
mod llm;
mod server;
mod tools;

use crate::agent::{Agent, AgentEvent, AgentReply};
use crate::config::AppConfig;
use crate::llm::LlmClient;
use anyhow::Result;
use clap::{Parser, Subcommand};
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(name = "lightbot", version, about = "LightBot: minimal Rust AI chat backend with Vercel AI SDK streaming")]
struct Cli {
    /// Optional path to config.json
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// Disable ANSI color in CLI banner output
    #[arg(long, global = true)]
    no_color: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Show LightBot mascot banner and active config summary
    Version,
    /// View or update LightBot configuration
    Config {
        #[command(subcommand)]
        action: Option<ConfigCmd>,
    },
    /// Run a single prompt and print the response
    Run {
        prompt: String,
        #[arg(short, long, default_value = "cli:default")]
        session: String,
    },
    /// Plain inline terminal chat REPL
    Chat {
        #[arg(short, long, default_value = "cli:repl")]
        session: String,
    },
    /// Start HTTP API server for the Vercel AI SDK web frontend
    Serve {
        #[arg(long)]
        bind: Option<String>,
    },
}

#[derive(Subcommand)]
enum ConfigCmd {
    /// Show active endpoint, model, source file, and paths
    Show,
    /// Update a field in config.json (url, model, key, fallbacks, temperature, history-turns, system-prompt, bind, primary-vision, vision-model, vision-url, vision-key, voice-model, voice-url, voice-key)
    Set {
        key: String,
        value: String,
    },
    /// Apply a provider preset (ollama, groq, openrouter, openai)
    Preset {
        name: String,
    },
    /// Write default config.json to ~/.lightbot/config.json
    Init,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let use_color = brand::should_use_color(cli.no_color);
    let mut cfg = AppConfig::load(cli.config.as_deref())?;

    let Some(command) = cli.command else {
        let info = banner_info(&cfg);
        println!("{}\n", brand::render_banner(use_color, &info));
        println!("Commands: serve | chat | run \"<prompt>\" | config | version");
        return Ok(());
    };

    init_logging();

    match command {
        Commands::Version => {
            let info = banner_info(&cfg);
            println!("{}", brand::render_banner(use_color, &info));
            return Ok(());
        }
        Commands::Config { action } => {
            handle_config_cmd(&mut cfg, action)?;
            return Ok(());
        }
        _ => {}
    }

    let llm = LlmClient::new(
        cfg.openai_base_url.clone(),
        cfg.openai_api_key.clone(),
        cfg.openai_model.clone(),
        cfg.fallback_models.clone(),
        cfg.temperature,
    )?;
    let agent = Arc::new(Agent::new(cfg.clone(), llm));

    match command {
        Commands::Version | Commands::Config { .. } => unreachable!(),
        Commands::Run { prompt, session } => {
            if let Err(e) = run_inline_stream(&agent, &session, "cli", &prompt, use_color).await {
                eprintln!("Error: {e:#}");
                eprintln!("Hint: check 'lightbot config' or run 'lightbot config preset ollama|groq|openrouter|openai'.");
                std::process::exit(1);
            }
        }
        Commands::Chat { session } => {
            run_chat_repl(&agent, &cfg, &session, use_color).await?;
        }
        Commands::Serve { bind } => {
            let addr = bind.unwrap_or_else(|| cfg.bind_addr.clone());
            server::serve(agent, &addr).await?;
        }
    }

    Ok(())
}

fn banner_info(cfg: &AppConfig) -> Vec<String> {
    vec![
        format!("model:  {}", cfg.openai_model),
        format!("url:    {}", cfg.openai_base_url),
        format!("config: {}", cfg.config_source),
        "Chat · Thinking · Vercel AI SDK Stream".to_string(),
    ]
}

fn handle_config_cmd(cfg: &mut AppConfig, action: Option<ConfigCmd>) -> Result<()> {
    match action.unwrap_or(ConfigCmd::Show) {
        ConfigCmd::Show => print_config_summary(cfg),
        ConfigCmd::Init => {
            let path = cfg.save()?;
            println!("Saved LightBot config to {}", path.display());
        }
        ConfigCmd::Set { key, value } => {
            let field = cfg.set_field(&key, &value)?;
            let path = cfg.save()?;
            println!("Updated {field} and saved to {}", path.display());
            print_config_summary(cfg);
        }
        ConfigCmd::Preset { name } => {
            let desc = cfg.apply_preset(&name)?;
            let path = cfg.save()?;
            println!("Applied preset {desc} -> {}", path.display());
            print_config_summary(cfg);
        }
    }
    Ok(())
}

fn print_config_summary(cfg: &AppConfig) {
    println!("LightBot Config");
    println!(
        "  config file : {} (exists: {})",
        cfg.config_file_path.display(),
        cfg.config_file_path.is_file()
    );
    println!("  loaded from : {}", cfg.config_source);
    println!("  bind addr   : {}", cfg.bind_addr);
    println!("  url         : {}", cfg.openai_base_url);
    println!("  model       : {}", cfg.openai_model);
    println!("  primary vis : {}", cfg.primary_model_vision);
    println!(
        "  vision mdl  : {}",
        if cfg.vision_model.trim().is_empty() { "(unset)" } else { &cfg.vision_model }
    );
    if !cfg.vision_base_url.trim().is_empty() {
        println!("  vision url  : {}", cfg.vision_base_url);
    }
    println!(
        "  voice mdl   : {}",
        if cfg.voice_model.trim().is_empty() { "(unset)" } else { &cfg.voice_model }
    );
    if !cfg.voice_base_url.trim().is_empty() {
        println!("  voice url   : {}", cfg.voice_base_url);
    }
    println!("  fallbacks   : {:?}", cfg.fallback_models);
    println!("  temperature : {}", cfg.temperature);
    println!("  history     : {} turns", cfg.history_turns);
    println!("  api key     : {}", cfg.masked_api_key());
}

async fn run_chat_repl(
    agent: &Arc<Agent>,
    initial_cfg: &AppConfig,
    session: &str,
    use_color: bool,
) -> Result<()> {
    let info = banner_info(initial_cfg);
    println!("{}\n", brand::render_banner(use_color, &info));
    println!("Commands: /config · /model · /url · /preset · /save · /reset · /exit");

    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout();
    let mut line = String::new();

    loop {
        if use_color {
            println!("\n\x1b[38;2;64;64;56m────────────────────────────────────────────────────────\x1b[0m");
            print!("\x1b[1;38;2;248;248;242m>\x1b[0m ");
        } else {
            println!("\n--------------------------------------------------------");
            print!("> ");
        }
        let _ = stdout.flush();

        line.clear();
        let bytes = stdin.read_line(&mut line)?;
        if bytes == 0 {
            println!();
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "/exit" || trimmed == "/quit" {
            break;
        }
        if trimmed.starts_with('/') && handle_repl_command(agent, trimmed).await {
            continue;
        }

        tokio::select! {
            res = run_inline_stream(agent, session, "cli", trimmed, use_color) => {
                if let Err(e) = res {
                    let snap = agent.config_snapshot().await;
                    eprintln!("\nError: {e:#}");
                    eprintln!("Active endpoint: {} (model: {}).", snap.openai_base_url, snap.openai_model);
                }
            }
            _ = tokio::signal::ctrl_c() => {
                if io::stderr().is_terminal() {
                    eprint!("\r\x1b[2K");
                    let _ = io::stderr().flush();
                }
                println!("\nRequest cancelled.");
            }
        }
    }
    Ok(())
}

async fn handle_repl_command(agent: &Arc<Agent>, cmd: &str) -> bool {
    let mut parts = cmd.splitn(2, char::is_whitespace);
    let op = parts.next().unwrap_or("");
    let arg = parts.next().unwrap_or("").trim();

    match op {
        "/help" => {
            println!("\nCommands: /config /model /url /key /preset /save /reset /exit");
            true
        }
        "/config" => {
            let snap = agent.config_snapshot().await;
            println!();
            print_config_summary(&snap);
            true
        }
        "/model" => {
            if arg.is_empty() {
                let snap = agent.config_snapshot().await;
                println!("Current model: {}", snap.openai_model);
            } else if let Err(e) = agent.update_llm_field("model", arg).await {
                eprintln!("Error: {e}");
            } else {
                println!("Switched model to '{arg}' (run /save to persist).");
            }
            true
        }
        "/url" => {
            if arg.is_empty() {
                let snap = agent.config_snapshot().await;
                println!("Current url: {}", snap.openai_base_url);
            } else if let Err(e) = agent.update_llm_field("url", arg).await {
                eprintln!("Error: {e}");
            } else {
                println!("Switched url to '{arg}' (run /save to persist).");
            }
            true
        }
        "/key" => {
            if arg.is_empty() {
                println!("Usage: /key <api_key>");
            } else if let Err(e) = agent.update_llm_field("key", arg).await {
                eprintln!("Error: {e}");
            } else {
                println!("Updated api key (run /save to persist).");
            }
            true
        }
        "/preset" => {
            if arg.is_empty() {
                println!("Usage: /preset ollama | groq | openrouter | openai");
            } else {
                match agent.apply_preset(arg).await {
                    Ok((desc, snap)) => println!("Applied {desc}, model='{}'", snap.openai_model),
                    Err(e) => eprintln!("Error: {e}"),
                }
            }
            true
        }
        "/save" => {
            match agent.save_config().await {
                Ok(path) => println!("Saved config to {}", path.display()),
                Err(e) => eprintln!("Error saving config: {e}"),
            }
            true
        }
        "/reset" => false,
        _ => {
            println!("Unknown command '{op}'. Type /help.");
            true
        }
    }
}

fn init_logging() {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("lightbot=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

async fn run_inline_stream(
    agent: &Arc<Agent>,
    session: &str,
    source: &str,
    prompt: &str,
    use_color: bool,
) -> Result<AgentReply> {
    let is_tty = io::stderr().is_terminal();
    let spinner_active = Arc::new(AtomicBool::new(is_tty));
    let spinner_label = Arc::new(Mutex::new("Thinking…".to_string()));

    let spin_flag = Arc::clone(&spinner_active);
    let spin_lbl = Arc::clone(&spinner_label);
    let spinner_task = tokio::spawn(async move {
        const FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        let started = Instant::now();
        let mut idx = 0usize;
        while spin_flag.load(Ordering::Relaxed) {
            let lbl = spin_lbl.lock().map(|g| g.clone()).unwrap_or_default();
            let secs = started.elapsed().as_secs_f32();
            eprint!("\r\x1b[2K{} {} ({secs:.1}s)", FRAMES[idx], lbl);
            let _ = io::stderr().flush();
            idx = (idx + 1) % FRAMES.len();
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    });

    let mut streamed_reasoning = false;
    let mut streamed_any = false;
    let res = agent
        .run_with_events(session, source, prompt, |ev| match ev {
            AgentEvent::Thinking { model } => {
                if !streamed_any && !streamed_reasoning {
                    if let Ok(mut g) = spinner_label.lock() {
                        *g = format!("Thinking ({model})…");
                    }
                }
            }
            AgentEvent::ReasoningDelta(chunk) => {
                if !streamed_reasoning {
                    spinner_active.store(false, Ordering::Relaxed);
                    if is_tty {
                        eprint!("\r\x1b[2K");
                        let _ = io::stderr().flush();
                    }
                    if use_color {
                        println!("\n\x1b[2;38;2;160;160;150mThought:\x1b[0m");
                    } else {
                        println!("\nThought:");
                    }
                    streamed_reasoning = true;
                }
                if use_color {
                    print!("\x1b[2;38;2;160;160;150m{chunk}\x1b[0m");
                } else {
                    print!("{chunk}");
                }
                let _ = io::stdout().flush();
            }
            AgentEvent::TokenDelta(chunk) => {
                if !streamed_any {
                    spinner_active.store(false, Ordering::Relaxed);
                    if is_tty {
                        eprint!("\r\x1b[2K");
                        let _ = io::stderr().flush();
                    }
                    if use_color {
                        println!("\n\x1b[1;38;2;248;248;242m◆ LightBot\x1b[0m");
                    } else {
                        println!("\nLightBot:");
                    }
                    streamed_any = true;
                }
                print!("{chunk}");
                let _ = io::stdout().flush();
            }
            AgentEvent::ToolInputAvailable { tool_name, .. } => {
                spinner_active.store(false, Ordering::Relaxed);
                if is_tty {
                    eprintln!("\r\x1b[2K[tool] {tool_name}");
                }
            }
            AgentEvent::ToolOutputError { error_text, .. } => {
                eprintln!("[tool error] {error_text}");
            }
            AgentEvent::ToolApprovalRequested { .. }
            | AgentEvent::ToolOutputAvailable { .. }
            | AgentEvent::ToolOutputDenied { .. }
            | AgentEvent::FileChangesUpdated(_)
            | AgentEvent::StepCompleted => {}
        })
        .await;

    spinner_active.store(false, Ordering::Relaxed);
    spinner_task.abort();
    if is_tty && !streamed_any && !streamed_reasoning {
        eprint!("\r\x1b[2K");
        let _ = io::stderr().flush();
    }

    match res {
        Ok(reply) => {
            if !streamed_any && !reply.output.is_empty() {
                println!("\n{}", reply.output);
            } else if streamed_any || streamed_reasoning {
                println!();
            }
            Ok(reply)
        }
        Err(e) => Err(e),
    }
}
