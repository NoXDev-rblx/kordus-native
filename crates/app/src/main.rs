//! Kordus Native — a native desktop client for Kordus Client.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod assets;
mod chat;
mod emoji;
mod format;
mod imgur;
mod notify;
mod sound;
mod tray;
#[cfg(feature = "preview")]
mod preview;
mod theme;
mod view;

use iced::{window, Size};
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

fn main() -> iced::Result {
    let paths = assets::Paths::discover();
    let file = tracing_appender::rolling::daily(paths.logs(), "kordus-native.log");
    let (writer, _guard) = tracing_appender::non_blocking(file);
    let filter = EnvFilter::try_from_env("KORDUS_LOG").unwrap_or_else(|_| EnvFilter::new("info,wgpu=warn,naga=warn,iced_wgpu=warn,cosmic_text=warn"));
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(writer).with_ansi(false))
        .with(fmt::layer().with_writer(std::io::stderr))
        .init();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "starting Kordus Native");

    iced::application(app::App::boot, app::App::update, view::view)
        .title(app::App::title)
        .subscription(app::App::subscription)
        .theme(|_: &app::App| iced::Theme::Dark)
        .style(|_, _| iced::theme::Style { background_color: theme::PAGE, text_color: theme::FG })
        .default_font(theme::MONO)
        .font(emoji::FONT_BYTES)
        .window(window::Settings {
            size: Size::new(1280.0, 860.0),
            min_size: Some(Size::new(900.0, 560.0)),
            exit_on_close_request: false,
            icon: tray::window_icon(),
            ..Default::default()
        })
        .antialiasing(true)
        .run()
}
