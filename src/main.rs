//! LightBot CLI entry point.

mod agent;
mod brand;
mod config;
mod gateway;
mod llm;
mod mcp;
mod server;
mod skills;
mod tools;
mod tui;

use crate::agent::{Agent, AgentEvent, AgentReply};
use crate::config::{mask_secret, AppConfig};
use crate::gateway::GatewayRouter;
use crate::llm::LlmClient;
use crate::mcp::McpManager;
use crate::skills::SkillRegistry;
use crate::tools::ToolRegistry;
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
#[command(name = "lightbot", version, about = "LightBot: minimal, small, accurate Rust AI agent with MCP gateways")]
struct Cli {
    /// Optional path to config.json
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// Disable connecting to stdio MCP servers for faster dry runs
    #[arg(long, global = true)]
    no_mcp: bool,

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
        /// Optional outbound dispatch formatted as channel:target (e.g. whatsapp:dad or discord:12345)
        #[arg(long)]
        send: Option<String>,
    },
    /// Interactive chat (launches full-screen TUI on interactive TTY; use --plain for line mode)
    Chat {
        #[arg(short, long, default_value = "cli:repl")]
        session: String,
        /// Use plain inline terminal REPL instead of full-screen TUI
        #[arg(long)]
        plain: bool,
    },
    /// Launch full-screen Ratatui TUI chat interface
    Tui {
        #[arg(short, long, default_value = "cli:repl")]
        session: String,
    },
    /// Start HTTP test server and configured polling gateways
    Serve {
        #[arg(long)]
        bind: Option<String>,
    },
    /// List loaded native and MCP tools
    Tools,
    /// List loaded markdown skills
    Skills,
    /// Inspect or test messaging gateways
    Gateway {
        #[command(subcommand)]
        action: GatewayCmd,
    },
}

#[derive(Subcommand)]
enum ConfigCmd {
    /// Show active endpoint, model, source file, and paths
    Show,
    /// Update a field in config.json (url, model, key, fallbacks, temperature, restrict-workspace)
    Set {
        key: String,
        value: String,
    },
    /// Apply a provider preset (ollama, groq, openrouter)
    Preset {
        name: String,
    },
    /// Write default config.json to ~/.lightbot/config.json
    Init,
}

#[derive(Subcommand)]
enum GatewayCmd {
    /// Show connection status for WhatsApp MCP, Discord MCP, and Telegram
    Status,
    /// Send a test message through a configured gateway
    Send {
        #[arg(long)]
        channel: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        text: String,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let use_color = brand::should_use_color(cli.no_color);
    let mut cfg = AppConfig::load(cli.config.as_deref())?;

    let Some(command) = cli.command else {
        let info = banner_info(&cfg, None, None);
        println!("{}\n", brand::render_banner(use_color, &info));
        println!("Commands: chat | tui | run \"<prompt>\" | config | serve | tools | skills | gateway status | version");
        return Ok(());
    };

    let will_run_tui = match &command {
        Commands::Tui { .. } => true,
        Commands::Chat { plain, .. } => {
            !*plain && io::stdin().is_terminal() && io::stdout().is_terminal()
        }
        _ => false,
    };

    init_logging(&cfg, will_run_tui);

    match command {
        Commands::Version => {
            let info = banner_info(&cfg, None, None);
            println!("{}", brand::render_banner(use_color, &info));
            return Ok(());
        }
        Commands::Config { action } => {
            handle_config_cmd(&mut cfg, action)?;
            return Ok(());
        }
        _ => {}
    }

    let mcp_configs = if cli.no_mcp {
        Default::default()
    } else {
        cfg.load_mcp_servers()?
    };
    let mcp = Arc::new(McpManager::connect_all(&mcp_configs).await);
    let tools = Arc::new(ToolRegistry::new(cfg.clone(), Arc::clone(&mcp))?);
    let skills = SkillRegistry::load(&cfg.workspace_dir, &cfg.skill_dirs());
    let llm = LlmClient::new(
        cfg.openai_base_url.clone(),
        cfg.openai_api_key.clone(),
        cfg.openai_model.clone(),
        cfg.fallback_models.clone(),
        cfg.temperature,
    )?;
    let agent = Arc::new(Agent::new(cfg.clone(), llm, skills, Arc::clone(&tools)));
    let gateways = Arc::new(GatewayRouter::new(cfg.clone(), Arc::clone(&mcp))?);

    match command {
        Commands::Version | Commands::Config { .. } => unreachable!(),
        Commands::Run {
            prompt,
            session,
            send,
        } => {
            match run_inline_stream(&agent, &session, "cli", &prompt, use_color).await {
                Ok(reply) => {
                    if let Some(target_spec) = send {
                        let Some((chan, dest)) = target_spec.split_once(':') else {
                            anyhow::bail!("--send must be formatted as channel:target");
                        };
                        let res = gateways.send(chan, dest, &reply.output).await?;
                        eprintln!("[gateway:{chan}] {res}");
                    }
                }
                Err(e) => {
                    eprintln!("Error: {e:#}");
                    eprintln!("Hint: check 'lightbot config' or run 'lightbot config preset groq|ollama|openrouter'.");
                    std::process::exit(1);
                }
            }
        }
        Commands::Chat { session, plain } => {
            if !plain && io::stdin().is_terminal() && io::stdout().is_terminal() {
                tui::run_tui(agent, session).await?;
            } else {
                run_chat_repl(&agent, &cfg, &tools, &session, use_color).await?;
            }
        }
        Commands::Tui { session } => {
            tui::run_tui(agent, session).await?;
        }
        Commands::Serve { bind } => {
            if let Some(tg) = gateways.telegram().cloned() {
                let agent_tg = Arc::clone(&agent);
                tokio::spawn(async move {
                    tg.run_polling_loop(agent_tg).await;
                });
            }
            let addr = bind.unwrap_or_else(|| cfg.bind_addr.clone());
            server::serve(agent, gateways, &addr).await?;
        }
        Commands::Tools => {
            println!("Connected MCP servers: {:?}", mcp.connected_servers());
            if !mcp.failed_servers().is_empty() {
                println!("Failed MCP servers: {:?}", mcp.failed_servers());
            }
            for t in tools.all_definitions() {
                println!("- {}: {}", t.function.name, t.function.description);
            }
        }
        Commands::Skills => {
            for s in agent.skills().list() {
                println!(
                    "- {} ({}) triggers={:?}",
                    s.name, s.description, s.triggers
                );
            }
        }
        Commands::Gateway { action } => match action {
            GatewayCmd::Status => {
                println!("{}", serde_json::to_string_pretty(&gateways.status())?);
            }
            GatewayCmd::Send { channel, to, text } => {
                let out = gateways.send(&channel, &to, &text).await?;
                println!("{out}");
            }
        },
    }

    Ok(())
}

fn banner_info(cfg: &AppConfig, tools_count: Option<usize>, skills_count: Option<usize>) -> Vec<String> {
    let mut lines = vec![
        format!("model:  {}", cfg.openai_model),
        format!("url:    {}", cfg.openai_base_url),
        format!("config: {}", cfg.config_source),
    ];
    if let (Some(t), Some(s)) = (tools_count, skills_count) {
        lines.push(format!("ready:  {t} tools · {s} skills"));
    } else {
        lines.push("MCP Gateways · Skills · LightMem".to_string());
    }
    lines
}

fn handle_config_cmd(cfg: &mut AppConfig, action: Option<ConfigCmd>) -> Result<()> {
    match action.unwrap_or(ConfigCmd::Show) {
        ConfigCmd::Show => {
            print_config_summary(cfg, &[]);
        }
        ConfigCmd::Init => {
            let path = cfg.save()?;
            println!("Saved LightBot config to {}", path.display());
        }
        ConfigCmd::Set { key, value } => {
            let field = cfg.set_field(&key, &value)?;
            let path = cfg.save()?;
            println!("Updated {field} and saved to {}", path.display());
            print_config_summary(cfg, &[]);
        }
        ConfigCmd::Preset { name } => {
            let desc = cfg.apply_preset(&name)?;
            let path = cfg.save()?;
            println!("Applied preset {desc} -> {}", path.display());
            print_config_summary(cfg, &[]);
        }
    }
    Ok(())
}

fn print_config_summary(cfg: &AppConfig, mcp_servers: &[String]) {
    println!("LightBot Config");
    println!("  config file : {} (exists: {})", cfg.config_file_path.display(), cfg.config_file_path.is_file());
    println!("  loaded from : {}", cfg.config_source);
    println!("  url         : {}", cfg.openai_base_url);
    println!("  model       : {}", cfg.openai_model);
    println!("  fallbacks   : {:?}", cfg.fallback_models);
    println!("  api key     : {}", cfg.masked_api_key());
    println!("  workspace   : {}", cfg.workspace_dir.display());
    println!(
        "  mcp config  : {}",
        cfg.resolve_mcp_config_path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "(none)".to_string())
    );
    if !mcp_servers.is_empty() {
        println!("  mcp active  : {:?}", mcp_servers);
    }
    println!(
        "  telegram    : {}",
        if cfg.gateways.telegram_bot_token.trim().is_empty() {
            "(unset)".to_string()
        } else {
            mask_secret(&cfg.gateways.telegram_bot_token)
        }
    );
}

async fn run_chat_repl(
    agent: &Arc<Agent>,
    initial_cfg: &AppConfig,
    tools: &Arc<ToolRegistry>,
    session: &str,
    use_color: bool,
) -> Result<()> {
    let info = banner_info(
        initial_cfg,
        Some(tools.all_definitions().len()),
        Some(agent.skills().list().len()),
    );
    println!("{}\n", brand::render_banner(use_color, &info));
    if use_color {
        println!("\x1b[38;2;117;113;94mCommands: \x1b[38;2;102;217;239m/config\x1b[38;2;117;113;94m · \x1b[38;2;102;217;239m/model\x1b[38;2;117;113;94m · \x1b[38;2;102;217;239m/url\x1b[38;2;117;113;94m · \x1b[38;2;102;217;239m/preset\x1b[38;2;117;113;94m · \x1b[38;2;102;217;239m/save\x1b[38;2;117;113;94m · \x1b[38;2;102;217;239m/reset\x1b[38;2;117;113;94m · \x1b[38;2;102;217;239m/exit\x1b[0m");
    } else {
        println!("Commands: /config · /model · /url · /preset · /save · /reset · /exit");
    }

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

        if trimmed.starts_with('/') {
            if handle_repl_command(agent, tools, trimmed, use_color).await {
                continue;
            }
        }

        tokio::select! {
            res = run_inline_stream(agent, session, "cli", trimmed, use_color) => {
                if let Err(e) = res {
                    let snap = agent.config_snapshot().await;
                    if use_color {
                        eprintln!("\n\x1b[38;2;249;38;114m✗ Error:\x1b[0m {e:#}");
                        eprintln!(
                            "\x1b[38;2;230;219;116m! Active endpoint:\x1b[0m {} (model: {}). Use \x1b[38;2;102;217;239m/url\x1b[0m, \x1b[38;2;102;217;239m/model\x1b[0m, \x1b[38;2;102;217;239m/preset ollama|groq|openrouter\x1b[0m, or \x1b[38;2;102;217;239m/config\x1b[0m.",
                            snap.openai_base_url, snap.openai_model
                        );
                    } else {
                        eprintln!("\nError: {e:#}");
                        eprintln!(
                            "Active endpoint: {} (model: {}). Use '/url <url>', '/model <name>', '/preset ollama|groq|openrouter', or '/config'.",
                            snap.openai_base_url, snap.openai_model
                        );
                    }
                }
            }
            _ = tokio::signal::ctrl_c() => {
                if io::stderr().is_terminal() {
                    eprint!("\r\x1b[2K");
                    let _ = io::stderr().flush();
                }
                if use_color {
                    println!("\n\x1b[38;2;230;219;116m! Request cancelled.\x1b[0m");
                } else {
                    println!("\nRequest cancelled.");
                }
            }
        }
    }
    Ok(())
}

async fn handle_repl_command(
    agent: &Arc<Agent>,
    tools: &Arc<ToolRegistry>,
    cmd: &str,
    use_color: bool,
) -> bool {
    let mut parts = cmd.splitn(2, char::is_whitespace);
    let op = parts.next().unwrap_or("");
    let arg = parts.next().unwrap_or("").trim();

    let ok_tag = if use_color { "\x1b[38;2;166;226;46m✓\x1b[0m" } else { "✓" };
    let err_tag = if use_color { "\x1b[38;2;249;38;114m✗\x1b[0m" } else { "✗" };
    let attn_tag = if use_color { "\x1b[38;2;230;219;116m!\x1b[0m" } else { "!" };

    match op {
        "/help" => {
            println!(
                "\nCommands:\n  /config              Show active config\n  /model <name>        Switch model live\n  /url <base_url>      Switch OpenAI-compatible URL live\n  /key <api_key>       Switch API key live\n  /preset <name>       Apply ollama | groq | openrouter\n  /save                Save current settings to ~/.lightbot/config.json\n  /tools               List tools\n  /skills              List skills\n  /reset               Clear session history\n  /exit                Quit"
            );
            true
        }
        "/config" => {
            let snap = agent.config_snapshot().await;
            println!();
            print_config_summary(&snap, &tools.mcp().connected_servers());
            true
        }
        "/model" => {
            if arg.is_empty() {
                let snap = agent.config_snapshot().await;
                println!("{attn_tag} Current model: {} (fallbacks: {:?})\n  Usage: /model <model_name>", snap.openai_model, snap.fallback_models);
            } else {
                match agent.update_llm_field("model", arg).await {
                    Ok(snap) => println!("{ok_tag} Switched model to '{}' (run /save to persist).", snap.openai_model),
                    Err(e) => eprintln!("{err_tag} {e}"),
                }
            }
            true
        }
        "/url" => {
            if arg.is_empty() {
                let snap = agent.config_snapshot().await;
                println!("{attn_tag} Current url: {}\n  Usage: /url http://127.0.0.1:11434/v1", snap.openai_base_url);
            } else {
                match agent.update_llm_field("url", arg).await {
                    Ok(snap) => println!("{ok_tag} Switched url to '{}' (run /save to persist).", snap.openai_base_url),
                    Err(e) => eprintln!("{err_tag} {e}"),
                }
            }
            true
        }
        "/key" => {
            if arg.is_empty() {
                println!("{attn_tag} Usage: /key <api_key>");
            } else {
                match agent.update_llm_field("key", arg).await {
                    Ok(snap) => println!("{ok_tag} Updated api key ({}) (run /save to persist).", snap.masked_api_key()),
                    Err(e) => eprintln!("{err_tag} {e}"),
                }
            }
            true
        }
        "/preset" => {
            if arg.is_empty() {
                println!("{attn_tag} Usage: /preset ollama | groq | openrouter");
            } else {
                match agent.apply_preset(arg).await {
                    Ok((desc, snap)) => println!("{ok_tag} Applied {desc}, model='{}' (run /save to persist).", snap.openai_model),
                    Err(e) => eprintln!("{err_tag} {e}"),
                }
            }
            true
        }
        "/save" => {
            match agent.save_config().await {
                Ok(path) => println!("{ok_tag} Saved config to {}", path.display()),
                Err(e) => eprintln!("{err_tag} Error saving config: {e}"),
            }
            true
        }
        "/tools" => {
            println!("MCP servers: {:?}", tools.mcp().connected_servers());
            for t in tools.all_definitions() {
                println!("- {}: {}", t.function.name, t.function.description);
            }
            true
        }
        "/skills" => {
            for s in agent.skills().list() {
                println!("- {} ({}) triggers={:?}", s.name, s.description, s.triggers);
            }
            true
        }
        "/reset" => false,
        _ => {
            println!("{attn_tag} Unknown slash command '{op}'. Type /help for commands.");
            true
        }
    }
}

fn init_logging(cfg: &AppConfig, to_file_only: bool) {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("lightbot=info"));
    if to_file_only {
        let _ = std::fs::create_dir_all(&cfg.home_dir);
        let log_path = cfg.home_dir.join("lightbot.log");
        if let Ok(file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)
        {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_ansi(false)
                .with_writer(Mutex::new(file))
                .try_init();
        }
    } else {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_target(false)
            .try_init();
    }
}

/// Ollama-style inline loading spinner + live token streaming for `run` and `--plain` REPL.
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
            if use_color {
                eprint!(
                    "\r\x1b[2K\x1b[38;2;102;217;239m{}\x1b[0m \x1b[38;2;230;219;116m{}\x1b[0m \x1b[38;2;117;113;94m({secs:.1}s)\x1b[0m",
                    FRAMES[idx], lbl
                );
            } else {
                eprint!("\r\x1b[2K{} {} ({secs:.1}s)", FRAMES[idx], lbl);
            }
            let _ = io::stderr().flush();
            idx = (idx + 1) % FRAMES.len();
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    });

    let mut streamed_any = false;
    let res = agent
        .run_with_events(session, source, prompt, |ev| match ev {
            AgentEvent::Thinking { turn, model } => {
                if !streamed_any {
                    if let Ok(mut g) = spinner_label.lock() {
                        *g = if turn > 1 {
                            format!("Thinking (step {turn}, {model})…")
                        } else {
                            format!("Thinking ({model})…")
                        };
                    }
                    spinner_active.store(is_tty, Ordering::Relaxed);
                }
            }
            AgentEvent::ReasoningDelta => {
                if !streamed_any {
                    if let Ok(mut g) = spinner_label.lock() {
                        *g = "Reasoning…".to_string();
                    }
                }
            }
            AgentEvent::ToolStart { name, args_preview } => {
                spinner_active.store(false, Ordering::Relaxed);
                if is_tty {
                    eprint!("\r\x1b[2K");
                }
                if use_color {
                    eprintln!(
                        "\x1b[38;2;230;219;116m⚙ {name}\x1b[38;2;117;113;94m({args_preview})\x1b[0m"
                    );
                } else {
                    eprintln!("* {name}({args_preview})");
                }
                if let Ok(mut g) = spinner_label.lock() {
                    *g = format!("Running {name}…");
                }
                spinner_active.store(is_tty, Ordering::Relaxed);
            }
            AgentEvent::ToolEnd {
                name,
                ok,
                duration_ms,
                ..
            } => {
                spinner_active.store(false, Ordering::Relaxed);
                if is_tty {
                    eprint!("\r\x1b[2K");
                }
                if use_color {
                    let badge = if ok {
                        "\x1b[38;2;166;226;46m✓\x1b[0m"
                    } else {
                        "\x1b[38;2;249;38;114m✗\x1b[0m"
                    };
                    eprintln!("  \x1b[38;2;207;207;194m{name}\x1b[0m {badge} \x1b[38;2;117;113;94m{duration_ms}ms\x1b[0m");
                } else {
                    let badge = if ok { "✓" } else { "✗" };
                    eprintln!("  {name} {badge} {duration_ms}ms");
                }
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
                if use_color {
                    print!("\x1b[38;2;248;248;242m{chunk}\x1b[0m");
                } else {
                    print!("{chunk}");
                }
                let _ = io::stdout().flush();
            }
        })
        .await;

    spinner_active.store(false, Ordering::Relaxed);
    spinner_task.abort();
    if is_tty && !streamed_any {
        eprint!("\r\x1b[2K");
        let _ = io::stderr().flush();
    }

    match res {
        Ok(reply) => {
            if !streamed_any && !reply.output.is_empty() {
                if use_color {
                    println!("\n\x1b[1;38;2;248;248;242m◆ LightBot\x1b[0m\n\x1b[38;2;248;248;242m{}\x1b[0m", reply.output);
                } else {
                    println!("{}", reply.output);
                }
            } else if streamed_any {
                println!();
            }
            Ok(reply)
        }
        Err(e) => Err(e),
    }
}
