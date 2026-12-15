//! Best-effort OS desktop notifications and Dock attention badge helpers.

#[cfg(not(windows))]
use std::process::{Command, Stdio};

/// Delivers an OS notification on macOS/Linux without blocking the UI thread.
pub fn send_system_notification(title: &str, body: &str) {
    let title = title.trim().to_owned();
    let body = body.trim().to_owned();
    if title.is_empty() && body.is_empty() {
        return;
    }

    std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        {
            let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
            let script = format!(
                "display notification \"{}\" with title \"{}\"",
                esc(&body),
                esc(&title)
            );
            let _ = Command::new("osascript")
                .arg("-e")
                .arg(script)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let _ = Command::new("notify-send")
                .arg(&title)
                .arg(&body)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        #[cfg(windows)]
        {
            let _ = (title, body);
        }
    });
}
