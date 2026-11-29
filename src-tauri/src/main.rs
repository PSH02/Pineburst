#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use clap::Parser;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "pine", about = "Pineburst multi-agent coding workbench")]
struct Cli {
    /// Run in MCP stdio proxy mode for agents that only support stdio
    #[arg(long)]
    mcp_stdio: bool,

    /// Agent identifier tag when running as MCP stdio proxy
    #[arg(long, default_value = "agent")]
    agent: String,

    /// Workspace root directory (defaults to current working directory)
    #[arg(long)]
    workspace: Option<PathBuf>,

    /// Hub HTTP/MCP port
    #[arg(long, default_value_t = pineburst_lib::hub::DEFAULT_HUB_PORT)]
    port: u16,
}

fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();

    let cli = Cli::parse();

    if cli.mcp_stdio {
        let rt = tokio::runtime::Runtime::new().expect("failed to start tokio runtime");
        if let Err(err) = rt.block_on(pineburst_lib::stdio_proxy::run_stdio_proxy(
            cli.agent,
            cli.port,
        )) {
            eprintln!("pine stdio proxy error: {err}");
            std::process::exit(1);
        }
        return;
    }

    let workspace = cli
        .workspace
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    pineburst_lib::run_gui(workspace, cli.port);
}
