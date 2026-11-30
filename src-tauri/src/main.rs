use std::path::PathBuf;

use clap::{Parser, Subcommand};
use pineburst_lib::cli_bridge::{self, CallArgs, ProtocolArgs, RunArgs, ToolsArgs};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "pine", about = "Pineburst multi-agent coding workbench")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Run in MCP stdio proxy mode for agents that only support stdio
    #[arg(long)]
    mcp_stdio: bool,

    /// Run headless Hub (Axum + MCP + Pulse + Watcher + Branch + Stream) without Tauri GUI
    #[arg(long)]
    headless: bool,

    /// Agent identifier tag when running as MCP stdio proxy
    #[arg(long, default_value = "agent")]
    agent: String,

    /// Working directory / project path for MCP stdio proxy or headless mode
    #[arg(long)]
    cwd: Option<PathBuf>,

    /// Workspace root directory (defaults to --cwd or current working directory)
    #[arg(long)]
    workspace: Option<PathBuf>,

    /// Hub HTTP/MCP port (defaults to ~/.pineburst/hub.json in stdio proxy mode, or 47831)
    #[arg(long)]
    port: Option<u16>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Read the current project's Pineburst orchestration protocol
    Protocol(ProtocolArgs),
    /// List live MCP tools and argument schemas
    Tools(ToolsArgs),
    /// Call a Pineburst MCP tool once with JSON arguments
    Call(CallArgs),
    /// Run a goal through the Core orchestration engine (stops before landing)
    Run(RunArgs),
    /// Configure Pineburst MCP server and Pulse hooks for AI coding agents
    Setup(pineburst_lib::setup::SetupArgs),
    /// Check pine binary, Hub health, and agent MCP/hook configurations
    Doctor(pineburst_lib::setup::DoctorArgs),
    /// Remove Pineburst MCP server and Pulse hooks from AI coding agent configs
    Uninstall(pineburst_lib::setup::UninstallArgs),
}

/// Keep the console attached but hide its window when the GUI owns it.
/// Keeping the console attached stops child processes (git, where, agent CLIs)
/// from allocating a new console window on every spawn.
#[cfg(all(windows, not(debug_assertions)))]
fn hide_console_for_gui() {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleWindow() -> *mut c_void;
        fn GetConsoleProcessList(process_list: *mut u32, count: u32) -> u32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(hwnd: *mut c_void, cmd_show: i32) -> i32;
    }

    const SW_HIDE: i32 = 0;

    // SAFETY: Both calls take plain handles/arrays and have no other
    // preconditions. A null window handle means there is no console.
    unsafe {
        let hwnd = GetConsoleWindow();
        if hwnd.is_null() {
            return;
        }
        let mut pids = [0u32; 2];
        let attached = GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32);
        // Hide only a console created for this process. A console shared with
        // the launching terminal is already visible and must stay that way.
        if attached <= 1 {
            ShowWindow(hwnd, SW_HIDE);
        }
    }
}

#[cfg(not(all(windows, not(debug_assertions))))]
fn hide_console_for_gui() {}

fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();

    let cli = Cli::parse();

    match cli.command {
        Some(Commands::Setup(args)) => {
            if let Err(err) = pineburst_lib::setup::execute_setup(&args) {
                eprintln!("pine setup error: {err}");
                std::process::exit(1);
            }
            return;
        }
        Some(Commands::Doctor(args)) => {
            let rt = tokio::runtime::Runtime::new().expect("failed to start tokio runtime");
            if let Err(err) = rt.block_on(pineburst_lib::setup::execute_doctor(&args)) {
                eprintln!("pine doctor error: {err}");
                std::process::exit(1);
            }
            return;
        }
        Some(Commands::Uninstall(args)) => {
            if let Err(err) = pineburst_lib::setup::execute_uninstall(&args) {
                eprintln!("pine uninstall error: {err}");
                std::process::exit(1);
            }
            return;
        }
        Some(command) => {
            let rt = tokio::runtime::Runtime::new().expect("failed to start tokio runtime");
            let result = rt.block_on(async {
                match command {
                    Commands::Protocol(args) => cli_bridge::protocol(args).await,
                    Commands::Tools(args) => cli_bridge::tools(args).await,
                    Commands::Call(args) => cli_bridge::call(args).await,
                    Commands::Run(args) => cli_bridge::run(args).await,
                    _ => unreachable!(),
                }
            });
            if let Err(error) = result {
                eprintln!("{error}");
                std::process::exit(1);
            }
            return;
        }
        None => {}
    }

    if cli.mcp_stdio {
        let rt = tokio::runtime::Runtime::new().expect("failed to start tokio runtime");
        let proxy_cwd = cli.cwd.or(cli.workspace);
        if let Err(err) = rt.block_on(pineburst_lib::stdio_proxy::run_stdio_proxy(
            cli.agent,
            proxy_cwd,
            cli.port,
        )) {
            eprintln!("pine stdio proxy error: {err}");
            std::process::exit(1);
        }
        return;
    }

    let workspace = cli
        .workspace
        .or(cli.cwd)
        .unwrap_or_else(pineburst_lib::config::resolve_default_workspace);
    let port = cli.port.unwrap_or(pineburst_lib::hub::DEFAULT_HUB_PORT);

    if cli.headless {
        let rt = tokio::runtime::Runtime::new().expect("failed to start tokio runtime");
        if let Err(err) = rt.block_on(pineburst_lib::run_headless(workspace, port)) {
            eprintln!("pine headless hub error: {err}");
            std::process::exit(1);
        }
        return;
    }

    hide_console_for_gui();
    pineburst_lib::run_gui(workspace, port);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_preserves_top_level_flags_and_parses_subcommands() {
        let stdio = Cli::try_parse_from([
            "pine",
            "--mcp-stdio",
            "--agent",
            "claude-code",
            "--cwd",
            "/tmp/repo",
            "--port",
            "47831",
        ])
        .unwrap();
        assert!(stdio.command.is_none());
        assert!(stdio.mcp_stdio);
        assert_eq!(stdio.agent, "claude-code");
        assert_eq!(stdio.cwd, Some(PathBuf::from("/tmp/repo")));
        assert_eq!(stdio.port, Some(47831));

        let headless = Cli::try_parse_from([
            "pine",
            "--headless",
            "--workspace",
            "/tmp/ws",
            "--port",
            "48000",
        ])
        .unwrap();
        assert!(headless.command.is_none());
        assert!(headless.headless);
        assert_eq!(headless.workspace, Some(PathBuf::from("/tmp/ws")));
        assert_eq!(headless.port, Some(48000));

        let setup = Cli::try_parse_from([
            "pine",
            "setup",
            "--agent",
            "cursor",
            "--scope",
            "project",
            "--no-hooks",
            "--dry-run",
            "--json",
        ])
        .unwrap();
        match setup.command {
            Some(Commands::Setup(args)) => {
                assert_eq!(args.agent, "cursor");
                assert_eq!(args.scope, "project");
                assert!(!args.hooks_enabled());
                assert!(args.dry_run);
                assert!(args.json);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let doctor = Cli::try_parse_from(["pine", "doctor", "--port", "49000", "--json"]).unwrap();
        match doctor.command {
            Some(Commands::Doctor(args)) => {
                assert_eq!(args.port, 49000);
                assert!(args.json);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let run = Cli::try_parse_from([
            "pine",
            "run",
            "Add login retry",
            "--playbook",
            "bugfix",
            "--mode",
            "race",
            "--wait",
        ])
        .unwrap();
        match run.command {
            Some(Commands::Run(args)) => {
                assert_eq!(args.goal, "Add login retry");
                assert_eq!(args.playbook.as_deref(), Some("bugfix"));
                assert_eq!(args.mode.as_deref(), Some("race"));
                assert!(args.wait);
                let built = cli_bridge::run_arguments(&args);
                assert_eq!(built["task_type"], "bugfix");
                assert_eq!(built["wait_for_result"], true);
            }
            other => panic!("unexpected command: {other:?}"),
        }
        assert!(Cli::try_parse_from(["pine", "run", "x", "--mode", "bogus"]).is_err());

        let uninstall = Cli::try_parse_from([
            "pine",
            "uninstall",
            "--agent",
            "codex",
            "--dry-run",
            "--json",
        ])
        .unwrap();
        match uninstall.command {
            Some(Commands::Uninstall(args)) => {
                assert_eq!(args.agent, "codex");
                assert!(args.dry_run);
                assert!(args.json);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }
}
