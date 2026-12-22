//! Press-and-hold listener and native hotkey capture on top of [`KeyboardTap`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

use dictate_core::{DictateError, HotkeyEvent, HotkeyListener, KeyTrigger, Result};

use super::ffi;
use super::state::{CaptureState, HotkeyState};
use super::tap::{KeyboardTap, TapEvent};

pub const INPUT_MONITORING_HELP: &str = "grant Input Monitoring in System Settings > \
     Privacy & Security > Input Monitoring (to this app, or to the terminal that launches it), \
     then restart it";

/// Upper bound on how long a shutdown or cancel request goes unnoticed.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

fn ensure_listen_access() -> Result<()> {
    if ffi::can_listen_events() || ffi::request_listen_access() {
        return Ok(());
    }
    Err(DictateError::Hotkey(format!(
        "Input Monitoring permission is missing; {INPUT_MONITORING_HELP}"
    )))
}

pub struct EventTapHotkeyListener {
    state: HotkeyState,
}

impl EventTapHotkeyListener {
    pub fn new(trigger: &KeyTrigger) -> Result<Self> {
        let state = HotkeyState::new(trigger)?;
        // Checked here so that startup fails, rather than only the hotkey thread.
        ensure_listen_access()?;
        Ok(Self { state })
    }
}

impl HotkeyListener for EventTapHotkeyListener {
    fn backend_name(&self) -> &'static str {
        "cgeventtap"
    }

    fn run(self: Box<Self>, tx: Sender<HotkeyEvent>, shutdown: Arc<AtomicBool>) -> Result<()> {
        let mut state = self.state;
        let mut tap = KeyboardTap::new()?;
        while !shutdown.load(Ordering::Relaxed) {
            for event in tap.poll(POLL_INTERVAL)? {
                let transition = match event {
                    TapEvent::Key(input) => state.handle(input),
                    // SAFETY: plain query of the hardware key state.
                    TapEvent::Interrupted => state.reconcile(|code| unsafe {
                        ffi::CGEventSourceKeyState(ffi::SOURCE_STATE_HID_SYSTEM, code)
                    }),
                };
                if let Some(transition) = transition
                    && tx.send(transition).is_err()
                {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

/// Captures the next key press or modifier-only tap.
/// Returns `Ok(None)` if `Escape` is pressed or `cancel` is set.
pub fn capture_next_hotkey(cancel: Arc<AtomicBool>) -> Result<Option<KeyTrigger>> {
    ensure_listen_access()?;
    let mut tap = KeyboardTap::new()?;
    let mut state = CaptureState::default();
    while !cancel.load(Ordering::Relaxed) {
        for event in tap.poll(POLL_INTERVAL)? {
            if let TapEvent::Key(input) = event
                && let Some(result) = state.handle(input)
            {
                return Ok(result);
            }
        }
    }
    Ok(None)
}
