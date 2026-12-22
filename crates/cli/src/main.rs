//! kordus: a chat client for the terminal. (For scripts and bots, use
//! `kordus-cli`.) Shares accounts with the desktop app and kordus-cli.

mod common;
mod tui;
use common::*;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "kordus", version, about = "Kordus chat in the terminal. For scripts and bots, use kordus-cli")]
struct Cli {
    /// Account to use (id or name). Default: the desktop app's active account.
    #[arg(long, global = true)]
    account: Option<String>,
    /// Kordus server (default: kordusclient.com, or the one chosen in the desktop app).
    #[arg(long, global = true)]
    server: Option<String>,
    /// Room to open first.
    #[arg(long, short)]
    room: Option<String>,
    /// No terminal bell when someone pings you.
    #[arg(long)]
    no_bell: bool,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Sign in with the Steam mobile app (QR code in the terminal).
    Login,
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("KORDUS_LOG").unwrap_or_else(|_| "warn".into()))
        .init();
    let cli = Cli::parse();
    let result = async {
        choose_server(cli.server.as_deref())?;
        match cli.cmd {
            Some(Cmd::Login) => login().await,
            None => tui::run(cli.account.as_deref(), tui::Options { bell: !cli.no_bell, room: cli.room }).await,
        }
    }
    .await;
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
