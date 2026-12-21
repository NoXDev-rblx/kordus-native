//! Kordus Native — a native desktop client for Kordus Client.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod assets;
mod chat;
mod emoji;
mod format;
mod imgur;
mod sound;
mod tray;
mod windows;
#[cfg(feature = "preview")]
mod preview;
mod presence;
mod theme;
mod view;

use tracing_subscriber::{fmt, prelude::*, EnvFilter};

fn main() -> iced::Result {
    // `--server URL` for this run, else the one chosen in Settings.
    let args: Vec<String> = std::env::args().collect();
    let from_args = args.iter().position(|a| a == "--server").and_then(|i| args.get(i + 1)).and_then(|u| kordus_api::Server::parse(u).ok());
    if let Some(s) = from_args.or_else(assets::saved_server) {
        kordus_api::set_server(s);
    }
    let paths = assets::Paths::discover();
    let file = tracing_appender::rolling::daily(paths.logs(), "kordus-native.log");
    let (writer, _guard) = tracing_appender::non_blocking(file);
    let filter = EnvFilter::try_from_env("KORDUS_LOG").unwrap_or_else(|_| EnvFilter::new("info,wgpu=warn,naga=warn,iced_wgpu=warn,cosmic_text=warn"));
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(writer).with_ansi(false))
        .with(fmt::layer().with_writer(std::io::stderr))
        .init();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), server = kordus_api::base_url(), "starting Kordus Native");

    iced::daemon(app::App::boot, app::App::update, view::view)
        .title(app::App::title)
        .subscription(app::App::subscription)
        .theme(|_: &app::App, _| iced::Theme::Dark)
        .style(|_, _| iced::theme::Style { background_color: theme::PAGE(), text_color: theme::FG() })
        .scale_factor(app::App::scale)
        .default_font(theme::MONO())
        .font(emoji::FONT_BYTES)
        .antialiasing(true)
        .run()
}
