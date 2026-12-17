//! Desktop notifications for pings (mentions). Windows toasts; no-op elsewhere.

/// Shows a notification without blocking the UI thread.
pub fn mention(title: String, body: String) {
    #[cfg(windows)]
    std::thread::spawn(move || {
        let r = notify_rust::Notification::new().appname("Kordus").summary(&title).body(&body).show();
        if let Err(e) = r {
            tracing::warn!(error = %e, "notification failed");
        }
    });
    #[cfg(not(windows))]
    tracing::debug!(%title, len = body.len(), "mention notification (not shown on this platform)");
}
