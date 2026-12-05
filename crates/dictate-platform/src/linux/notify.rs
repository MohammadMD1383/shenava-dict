use std::process::{Command, Stdio};

use dictate_core::Notifier;

pub struct NotifySendNotifier {
    enabled: bool,
}

impl NotifySendNotifier {
    pub fn new(enabled: bool) -> Self {
        Self { enabled }
    }
}

impl Notifier for NotifySendNotifier {
    fn notify(&self, summary: &str, body: &str) {
        if !self.enabled {
            return;
        }
        let _ = Command::new("notify-send")
            .args([
                "-a",
                "shenava-dict",
                "-t",
                "2500",
                "--",
                summary,
                body,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}
