//! A listen-only keyboard `CGEventTap` attached to the current thread's run loop.

use std::ffi::c_void;
use std::ptr;
use std::time::Duration;

use dictate_core::{DictateError, Result};

use super::ffi;
use super::state::{KeyInput, KeyKind};

#[derive(Debug, Clone, Copy)]
pub enum TapEvent {
    Key(KeyInput),
    /// macOS disabled the tap for a while, so key events may have been lost.
    Interrupted,
}

struct TapContext {
    port: ffi::CFMachPortRef,
    queue: Vec<TapEvent>,
}

/// Holds raw pointers, so it is `!Send` and stays on the thread whose run loop it uses.
pub struct KeyboardTap {
    context: *mut TapContext,
    source: ffi::CFRunLoopSourceRef,
}

impl KeyboardTap {
    pub fn new() -> Result<Self> {
        let context = Box::into_raw(Box::new(TapContext {
            port: ptr::null_mut(),
            queue: Vec::new(),
        }));
        let mask = (1u64 << ffi::EVENT_KEY_DOWN)
            | (1u64 << ffi::EVENT_KEY_UP)
            | (1u64 << ffi::EVENT_FLAGS_CHANGED);

        // SAFETY: `context` stays allocated until the port has been invalidated.
        let port = unsafe {
            ffi::CGEventTapCreate(
                ffi::SESSION_EVENT_TAP,
                ffi::HEAD_INSERT_EVENT_TAP,
                ffi::TAP_OPTION_LISTEN_ONLY,
                mask,
                tap_callback,
                context.cast::<c_void>(),
            )
        };
        if port.is_null() {
            // SAFETY: no tap was created, so nothing else refers to `context`.
            drop(unsafe { Box::from_raw(context) });
            return Err(DictateError::Hotkey(format!(
                "could not create the keyboard event tap; {}",
                super::hotkey::INPUT_MONITORING_HELP
            )));
        }

        // SAFETY: `port` is a valid mach port that we own; `context` is not yet in use by
        // the callback because the run loop has not run.
        unsafe {
            (*context).port = port;
            let source = ffi::CFMachPortCreateRunLoopSource(ptr::null(), port, 0);
            if source.is_null() {
                ffi::CFMachPortInvalidate(port);
                ffi::CFRelease(port);
                drop(Box::from_raw(context));
                return Err(DictateError::Hotkey(
                    "could not create a run loop source for the event tap".to_string(),
                ));
            }
            ffi::CFRunLoopAddSource(
                ffi::CFRunLoopGetCurrent(),
                source,
                ffi::kCFRunLoopDefaultMode,
            );
            ffi::CGEventTapEnable(port, true);
            Ok(Self { context, source })
        }
    }

    /// Runs the run loop until an event arrives or `timeout` passes.
    pub fn poll(&mut self, timeout: Duration) -> Result<Vec<TapEvent>> {
        // SAFETY: the callback only runs inside `CFRunLoopRunInMode`, on this thread, and no
        // reference to the context is held across that call.
        unsafe {
            let status =
                ffi::CFRunLoopRunInMode(ffi::kCFRunLoopDefaultMode, timeout.as_secs_f64(), 1);
            if status == ffi::RUN_LOOP_RUN_FINISHED {
                return Err(DictateError::Hotkey(
                    "keyboard event tap was removed from the run loop".to_string(),
                ));
            }
            Ok(std::mem::take(&mut (*self.context).queue))
        }
    }
}

impl Drop for KeyboardTap {
    fn drop(&mut self) {
        // SAFETY: created in `new` on this thread; invalidating the port stops callbacks
        // before the context is freed.
        unsafe {
            let port = (*self.context).port;
            ffi::CGEventTapEnable(port, false);
            ffi::CFRunLoopRemoveSource(
                ffi::CFRunLoopGetCurrent(),
                self.source,
                ffi::kCFRunLoopDefaultMode,
            );
            ffi::CFMachPortInvalidate(port);
            ffi::CFRelease(self.source);
            ffi::CFRelease(port);
            drop(Box::from_raw(self.context));
        }
    }
}

unsafe extern "C" fn tap_callback(
    _proxy: *mut c_void,
    event_type: u32,
    event: ffi::CGEventRef,
    user_info: *mut c_void,
) -> ffi::CGEventRef {
    // SAFETY: `user_info` is the `TapContext` passed to `CGEventTapCreate`, alive while the
    // tap is, and `event` is valid for the key event types we subscribed to.
    unsafe {
        let context = &mut *user_info.cast::<TapContext>();
        let kind = match event_type {
            ffi::EVENT_TAP_DISABLED_BY_TIMEOUT | ffi::EVENT_TAP_DISABLED_BY_USER_INPUT => {
                ffi::CGEventTapEnable(context.port, true);
                context.queue.push(TapEvent::Interrupted);
                return event;
            }
            ffi::EVENT_KEY_DOWN => KeyKind::Down,
            ffi::EVENT_KEY_UP => KeyKind::Up,
            ffi::EVENT_FLAGS_CHANGED => KeyKind::Flags(ffi::CGEventGetFlags(event)),
            _ => return event,
        };
        if ffi::CGEventGetIntegerValueField(event, ffi::FIELD_SOURCE_USER_DATA)
            == ffi::SYNTHETIC_EVENT_MARKER
        {
            return event;
        }
        let code = ffi::CGEventGetIntegerValueField(event, ffi::FIELD_KEYBOARD_KEYCODE);
        if let Ok(code) = u16::try_from(code) {
            context.queue.push(TapEvent::Key(KeyInput { code, kind }));
        }
    }
    event
}
