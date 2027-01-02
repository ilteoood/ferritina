use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use clap::{Parser, Subcommand};
use ferritina::store::{MemoryStore, Target};

#[derive(Parser)]
#[command(
    name = "ferritina",
    about = "Hosted second brain for AI coding harnesses",
    version
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run the HTTP + MCP server
    Serve {
        #[arg(long, env = "FERRITINA_DB_PATH", default_value = "/data/ferritina.db")]
        db: PathBuf,
        #[arg(long, env = "FERRITINA_PORT", default_value_t = 8080)]
        port: u16,
        #[arg(long, env = "FERRITINA_ALLOWED_HOSTS", value_delimiter = ',')]
        allowed_hosts: Vec<String>,
    },
    /// Manage access tokens
    Token {
        #[command(subcommand)]
        command: TokenCommands,
    },
    /// Exit non-zero when the server is not answering
    Healthcheck {
        #[arg(long, env = "FERRITINA_PORT", default_value_t = 8080)]
        port: u16,
    },
}

#[derive(Subcommand)]
enum TokenCommands {
    /// Issue a new token
    Issue {
        #[arg(long)]
        name: String,
        #[arg(long, value_delimiter = ',')]
        targets: Vec<TargetArg>,
        #[arg(long, default_value_t = false)]
        deny_read: bool,
        #[arg(long, default_value_t = false)]
        deny_write: bool,
    },
    /// Revoke a token by name
    Revoke {
        #[arg(long)]
        name: String,
    },
    /// List tokens
    List,
}

#[derive(clap::ValueEnum, Clone, Copy)]
enum TargetArg {
    Memory,
    User,
    Project,
    Failure,
}

impl From<TargetArg> for Target {
    fn from(value: TargetArg) -> Self {
        match value {
            TargetArg::Memory => Target::Memory,
            TargetArg::User => Target::User,
            TargetArg::Project => Target::Project,
            TargetArg::Failure => Target::Failure,
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Serve {
            db,
            port,
            allowed_hosts,
        } => {
            if let Some(parent) = db.parent() {
                std::fs::create_dir_all(parent).context("creating database directory")?;
            }
            let store = Arc::new(
                MemoryStore::open(db.to_str().context("database path is not valid UTF-8")?)
                    .context("opening database")?,
            );
            let allowed: Vec<String> = allowed_hosts
                .into_iter()
                .map(|host| host.trim().to_string())
                .filter(|host| !host.is_empty())
                .collect();
            let allowed = if allowed.is_empty() {
                vec!["localhost".to_string(), "127.0.0.1".to_string()]
            } else {
                allowed
            };
            ferritina::mcp::serve(store, port, allowed, env!("CARGO_PKG_VERSION").to_string())
                .await
                .context("serving")?;
        }
        Commands::Token { command } => {
            let db_path = std::env::var("FERRITINA_DB_PATH")
                .unwrap_or_else(|_| "/data/ferritina.db".to_string());
            let store = Arc::new(MemoryStore::open(db_path.as_str()).context("opening database")?);
            match command {
                TokenCommands::Issue {
                    name,
                    targets,
                    deny_read,
                    deny_write,
                } => {
                    let targets: Vec<Target> = targets.into_iter().map(Target::from).collect();
                    let token = store.issue_token(&name, !deny_read, !deny_write, &targets)?;
                    println!("{token}");
                }
                TokenCommands::Revoke { name } => {
                    if store.revoke_token(&name)? {
                        println!("revoked {name}");
                    } else {
                        eprintln!("token {name} not found");
                        std::process::exit(1);
                    }
                }
                TokenCommands::List => {
                    for token in store.list_tokens()? {
                        println!(
                            "{}\tread={}\twrite={}\ttargets={}",
                            token.name, token.read_access, token.write_access, token.targets
                        );
                    }
                }
            }
        }
        Commands::Healthcheck { port } => {
            let address = format!("http://127.0.0.1:{port}/health");
            let response = reqwest::get(&address)
                .await
                .with_context(|| format!("healthcheck request to {address}"))?;
            if !response.status().is_success() {
                eprintln!("healthcheck failed: HTTP {}", response.status());
                std::process::exit(1);
            }
        }
    }
    Ok(())
}
