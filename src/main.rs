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

use crate::agent::Agent;
use crate::config::{mask_secret, AppConfig};
use crate::gateway::GatewayRouter;
use crate::llm::LlmClient;
use crate::mcp::McpManager;
use crate::skills::SkillRegistry;
use crate::tools::ToolRegistry;
use anyhow::Result;
use clap::{Parser, Subcommand};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;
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
    /// Interactive terminal chat REPL
    Chat {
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
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("lightbot=info")),
        )
        .with_target(false)
        .init();

    let cli = Cli::parse();
    let use_color = brand::should_use_color(cli.no_color);
    let mut cfg = AppConfig::load(cli.config.as_deref())?;

    let Some(command) = cli.command else {
        let info = banner_info(&cfg, None, None);
        println!("{}\n", brand::render_banner(use_color, &info));
        println!("Commands: chat | run \"<prompt>\" | config | serve | tools | skills | gateway status | version");
        return Ok(());
    };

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
            match agent.run(&session, "cli", &prompt).await {
                Ok(reply) => {
                    println!("{}", reply.output);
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
        Commands::Chat { session } => {
            run_chat_repl(&agent, &cfg, &tools, &session, use_color).await?;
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
    println!("Slash commands: /config | /model <name> | /url <url> | /key <key> | /preset <name> | /save | /reset | /exit\n");

    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout();
    let mut line = String::new();

    loop {
        print!("> ");
        let _ = stdout.flush();
        line.clear();
        let bytes = stdin.read_line(&mut line)?;
        if bytes == 0 {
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
            if handle_repl_command(agent, tools, trimmed).await {
                continue;
            }
        }

        match agent.run(session, "cli", trimmed).await {
            Ok(reply) => println!("\n{}\n", reply.output),
            Err(e) => {
                let snap = agent.config_snapshot().await;
                eprintln!("\nError: {e:#}");
                eprintln!(
                    "Active endpoint: {} (model: {}). Use '/url <url>', '/model <name>', '/preset ollama|groq|openrouter', or '/config'.\n",
                    snap.openai_base_url, snap.openai_model
                );
            }
        }
    }
    Ok(())
}

async fn handle_repl_command(agent: &Arc<Agent>, tools: &Arc<ToolRegistry>, cmd: &str) -> bool {
    let mut parts = cmd.splitn(2, char::is_whitespace);
    let op = parts.next().unwrap_or("");
    let arg = parts.next().unwrap_or("").trim();

    match op {
        "/help" => {
            println!(
                "\nCommands:\n  /config              Show active config\n  /model <name>        Switch model live\n  /url <base_url>      Switch OpenAI-compatible URL live\n  /key <api_key>       Switch API key live\n  /preset <name>       Apply ollama | groq | openrouter\n  /save                Save current settings to ~/.lightbot/config.json\n  /tools               List tools\n  /skills              List skills\n  /reset               Clear session history\n  /exit                Quit\n"
            );
            true
        }
        "/config" => {
            let snap = agent.config_snapshot().await;
            println!();
            print_config_summary(&snap, &tools.mcp().connected_servers());
            println!();
            true
        }
        "/model" => {
            if arg.is_empty() {
                let snap = agent.config_snapshot().await;
                println!("Current model: {} (fallbacks: {:?})\nUsage: /model <model_name>", snap.openai_model, snap.fallback_models);
            } else {
                match agent.update_llm_field("model", arg).await {
                    Ok(snap) => println!("Switched model to '{}' (run /save to persist).\n", snap.openai_model),
                    Err(e) => eprintln!("Error: {e}\n"),
                }
            }
            true
        }
        "/url" => {
            if arg.is_empty() {
                let snap = agent.config_snapshot().await;
                println!("Current url: {}\nUsage: /url http://127.0.0.1:11434/v1", snap.openai_base_url);
            } else {
                match agent.update_llm_field("url", arg).await {
                    Ok(snap) => println!("Switched url to '{}' (run /save to persist).\n", snap.openai_base_url),
                    Err(e) => eprintln!("Error: {e}\n"),
                }
            }
            true
        }
        "/key" => {
            if arg.is_empty() {
                println!("Usage: /key <api_key>");
            } else {
                match agent.update_llm_field("key", arg).await {
                    Ok(snap) => println!("Updated api key ({}) (run /save to persist).\n", snap.masked_api_key()),
                    Err(e) => eprintln!("Error: {e}\n"),
                }
            }
            true
        }
        "/preset" => {
            if arg.is_empty() {
                println!("Usage: /preset ollama | groq | openrouter");
            } else {
                match agent.apply_preset(arg).await {
                    Ok((desc, snap)) => println!("Applied {desc}, model='{}' (run /save to persist).\n", snap.openai_model),
                    Err(e) => eprintln!("Error: {e}\n"),
                }
            }
            true
        }
        "/save" => {
            match agent.save_config().await {
                Ok(path) => println!("Saved config to {}\n", path.display()),
                Err(e) => eprintln!("Error saving config: {e}\n"),
            }
            true
        }
        "/tools" => {
            println!("MCP servers: {:?}", tools.mcp().connected_servers());
            for t in tools.all_definitions() {
                println!("- {}: {}", t.function.name, t.function.description);
            }
            println!();
            true
        }
        "/skills" => {
            for s in agent.skills().list() {
                println!("- {} ({}) triggers={:?}", s.name, s.description, s.triggers);
            }
            println!();
            true
        }
        "/reset" => false, // handled by Agent::run
        _ => {
            println!("Unknown slash command '{op}'. Type /help for commands.\n");
            true
        }
    }
}
