use anyhow::Result;
use clap::{Parser, Subcommand};
use radix::{
    agent::AgentEngine,
    config::AppConfig,
    daemon,
    guardrails::SandboxMode,
    llm::OllamaProvider,
    memory::{EventLog, MemoryStore, SqliteMemoryStore},
    policy::ensure_workspace,
    tui,
};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(name = "radix", version, about = "Radix local-first agent harness")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Open the Radix terminal command center.
    Tui,
    /// Run a goal through the local plan-act-reflect engine.
    Run {
        /// Goal for Radix to work on.
        goal: String,
    },
    /// Start the local Radix daemon.
    Daemon {
        #[command(subcommand)]
        command: DaemonCommand,
    },
    /// Manage durable local memory.
    Memory {
        #[command(subcommand)]
        command: MemoryCommand,
    },
    /// Manage sandboxed workspace roots.
    Workspace {
        #[command(subcommand)]
        command: WorkspaceCommand,
    },
    /// Inspect Radix configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Inspect or update agent guardrails and sandbox mode.
    Guardrails {
        #[command(subcommand)]
        command: GuardrailsCommand,
    },
}

#[derive(Debug, Subcommand)]
enum DaemonCommand {
    /// Start the HTTP daemon.
    Start,
}

#[derive(Debug, Subcommand)]
enum MemoryCommand {
    /// List recent memory entries.
    List {
        #[arg(short, long, default_value_t = 20)]
        limit: usize,
    },
    /// Search memory entries.
    Search {
        query: String,
        #[arg(short, long, default_value_t = 20)]
        limit: usize,
    },
    /// Delete a memory entry by id.
    Forget { id: String },
}

#[derive(Debug, Subcommand)]
enum WorkspaceCommand {
    /// Add a workspace root Radix may access.
    Add { path: PathBuf },
    /// List configured workspace roots.
    List,
}

#[derive(Debug, Subcommand)]
enum ConfigCommand {
    /// Show the active local configuration.
    Show,
}

#[derive(Debug, Subcommand)]
enum GuardrailsCommand {
    /// Show active guardrails, sandbox mode, and network posture.
    Status,
    /// Set the file sandbox mode.
    Sandbox {
        #[arg(value_enum)]
        mode: SandboxMode,
    },
    /// Enable guardrail enforcement.
    Enable,
    /// Disable guardrail enforcement.
    Disable,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let cli = Cli::parse();
    let mut config = AppConfig::load_or_create()?;
    let memory = SqliteMemoryStore::open(&config.memory_db_path())?;
    for root in &config.workspaces {
        let _ = memory.add_workspace(root);
    }
    let events = EventLog::new(config.events_dir())?;

    match cli.command {
        Commands::Tui => tui::run(config, memory, events).await,
        Commands::Run { goal } => {
            let provider =
                OllamaProvider::new(config.ollama.endpoint.clone(), config.ollama.model.clone());
            let engine = AgentEngine::new(config, memory, events, provider);
            let run = engine.run(&goal).await?;
            println!("Radix run {}", run.id);
            println!("Status: {:?}", run.status);
            println!();
            for step in run.steps {
                println!("## {}", step.label);
                println!("{}", step.detail);
                println!();
            }
            Ok(())
        }
        Commands::Daemon {
            command: DaemonCommand::Start,
        } => daemon::serve(config, memory, events).await,
        Commands::Memory { command } => {
            match command {
                MemoryCommand::List { limit } => {
                    for entry in memory.list_memories(limit)? {
                        println!("{} [{}] {}", entry.id, entry.kind, entry.content);
                    }
                }
                MemoryCommand::Search { query, limit } => {
                    for entry in memory.search_memories(&query, limit)? {
                        println!("{} [{}] {}", entry.id, entry.kind, entry.content);
                    }
                }
                MemoryCommand::Forget { id } => {
                    if memory.forget_memory(&id)? {
                        println!("Forgot memory {id}");
                    } else {
                        println!("No memory found for {id}");
                    }
                }
            }
            Ok(())
        }
        Commands::Workspace { command } => {
            match command {
                WorkspaceCommand::Add { path } => {
                    let root = ensure_workspace(&path)?;
                    if !config.workspaces.iter().any(|existing| existing == &root) {
                        config.workspaces.push(root.clone());
                    }
                    config.save()?;
                    memory.add_workspace(&root)?;
                    println!("Added workspace {}", root.display());
                }
                WorkspaceCommand::List => {
                    let roots = memory.list_workspaces()?;
                    for root in roots {
                        println!("{}", root.display());
                    }
                }
            }
            Ok(())
        }
        Commands::Config {
            command: ConfigCommand::Show,
        } => {
            println!("{}", toml::to_string_pretty(&config)?);
            Ok(())
        }
        Commands::Guardrails { command } => {
            match command {
                GuardrailsCommand::Status => print_guardrails(&config),
                GuardrailsCommand::Sandbox { mode } => {
                    config.guardrails.sandbox = mode;
                    config.save()?;
                    println!("Radix sandbox mode set to {}", mode);
                }
                GuardrailsCommand::Enable => {
                    config.guardrails.enabled = true;
                    config.save()?;
                    println!("Radix guardrails enabled");
                }
                GuardrailsCommand::Disable => {
                    config.guardrails.enabled = false;
                    config.save()?;
                    println!("Radix guardrails disabled");
                }
            }
            Ok(())
        }
    }
}

fn print_guardrails(config: &AppConfig) {
    println!("Radix guardrails");
    println!("enabled: {}", config.guardrails.enabled);
    println!("sandbox: {}", config.guardrails.sandbox);
    println!(
        "network: {}",
        if config.guardrails.allow_network {
            "allowed"
        } else {
            "local endpoints only"
        }
    );
    println!(
        "write approval required: {}",
        config.guardrails.require_approval_for_writes
    );
    println!(
        "max file read bytes: {}",
        config.guardrails.max_file_read_bytes
    );
}
