//! Types Unicode text directly with synthetic keyboard events; the clipboard is not touched.
//!
//! There is no preedit, so the controller autocorrects with `delete_chars` + `inject_text`.
//! Events are posted with all modifier flags cleared, so typing while the trigger modifier
//! is held does not turn Backspace into Option+Backspace or text into shortcuts.

use std::ffi::c_ulong;
use std::time::Duration;

use dictate_core::{DictateError, Result, TextInjector};

use super::ffi;
use super::keys;
use super::text::{MAX_UNITS_PER_EVENT, utf16_chunks};

pub const ACCESSIBILITY_HELP: &str = "grant Accessibility in System Settings > \
     Privacy & Security > Accessibility (to this app, or to the terminal that launches it), \
     then restart it";

/// Gives the focused application time to consume each keystroke.
const KEY_PAUSE: Duration = Duration::from_millis(3);

pub struct UnicodeInjector;

impl UnicodeInjector {
    pub fn new() -> Result<Self> {
        if ffi::can_post_events() || ffi::request_post_access() {
            return Ok(Self);
        }
        Err(DictateError::Injector(format!(
            "Accessibility permission is missing; {ACCESSIBILITY_HELP}"
        )))
    }
}

impl TextInjector for UnicodeInjector {
    fn backend_name(&self) -> &'static str {
        "cgevent-unicode"
    }

    fn supports_live_while_held(&self) -> bool {
        true
    }

    fn delete_chars(&mut self, count: usize) -> Result<()> {
        if count == 0 {
            return Ok(());
        }
        let source = EventSource::new()?;
        for _ in 0..count {
            source.tap_key(keys::BACKSPACE, None)?;
        }
        Ok(())
    }

    fn inject_text(&mut self, text: &str) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let source = EventSource::new()?;
        for chunk in utf16_chunks(text, MAX_UNITS_PER_EVENT) {
            source.tap_key(0, Some(&chunk))?;
        }
        Ok(())
    }
}

/// A private event source, so physically held keys are not part of its state.
struct EventSource(ffi::CGEventSourceRef);

impl EventSource {
    fn new() -> Result<Self> {
        // SAFETY: plain constructor; a null result is checked.
        let source = unsafe { ffi::CGEventSourceCreate(ffi::SOURCE_STATE_PRIVATE) };
        if source.is_null() {
            return Err(DictateError::Injector(
                "CGEventSourceCreate failed".to_string(),
            ));
        }
        Ok(Self(source))
    }

    /// Presses and releases `keycode`, optionally overriding the characters it produces.
    fn tap_key(&self, keycode: u16, text: Option<&[u16]>) -> Result<()> {
        for down in [true, false] {
            // SAFETY: the source is valid, the event is null-checked and released once, and
            // `text` outlives the call that copies it.
            unsafe {
                let event = ffi::CGEventCreateKeyboardEvent(self.0, keycode, down);
                if event.is_null() {
                    return Err(DictateError::Injector(
                        "CGEventCreateKeyboardEvent failed".to_string(),
                    ));
                }
                ffi::CGEventSetFlags(event, 0);
                ffi::CGEventSetIntegerValueField(
                    event,
                    ffi::FIELD_SOURCE_USER_DATA,
                    ffi::SYNTHETIC_EVENT_MARKER,
                );
                if let Some(units) = text {
                    ffi::CGEventKeyboardSetUnicodeString(
                        event,
                        units.len() as c_ulong,
                        units.as_ptr(),
                    );
                }
                ffi::CGEventPost(ffi::SESSION_EVENT_TAP, event);
                ffi::CFRelease(event);
            }
            std::thread::sleep(KEY_PAUSE);
        }
        Ok(())
    }
}

impl Drop for EventSource {
    fn drop(&mut self) {
        // SAFETY: created by `CGEventSourceCreate` and released only here.
        unsafe { ffi::CFRelease(self.0) };
    }
}
