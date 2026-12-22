//! `WH_KEYBOARD_LL` hook, its message loop, and the listener / capture built on it.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use dictate_core::{DictateError, HotkeyEvent, HotkeyListener, KeyName, KeyTrigger, Result};
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WAIT_FAILED, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetWindowThreadProcessId, HC_ACTION, HHOOK,
    KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED, LLKHF_UP, MSG, MsgWaitForMultipleObjects,
    PM_NOREMOVE, PM_REMOVE, PeekMessageW, QS_ALLINPUT, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_KEYBOARD_LL,
};

use super::inject;
use super::keymap::{key_from_event, modifier_bit, virtual_key};
use super::state::{Capture, CaptureState, HotkeyState};

/// Longest wait between checks of the shutdown flag.
const LOOP_WAIT_MS: u32 = 30;
const RECONCILE_INTERVAL: Duration = Duration::from_millis(100);

/// Receives a physical key event and returns whether to swallow it.
type Handler = Box<dyn FnMut(KeyName, bool) -> bool>;

thread_local! {
    /// Low-level hooks are called on the thread that installed them.
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
}

/// Modifiers the injector released while the user may still be holding them;
/// their OS key state is unreliable until the next physical event.
static FORCED_UP: AtomicU32 = AtomicU32::new(0);

pub(super) fn note_forced_release(keys: &[KeyName]) {
    let bits = keys.iter().fold(0, |acc, &k| acc | modifier_bit(k));
    FORCED_UP.fetch_or(bits, Ordering::SeqCst);
}

fn os_key_down(key: KeyName) -> bool {
    // SAFETY: GetAsyncKeyState has no preconditions.
    unsafe { GetAsyncKeyState(i32::from(virtual_key(key))) < 0 }
}

fn is_held(key: KeyName) -> bool {
    FORCED_UP.load(Ordering::SeqCst) & modifier_bit(key) != 0 || os_key_down(key)
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, `lparam` points to a KBDLLHOOKSTRUCT.
        let event = unsafe { *(lparam as *const KBDLLHOOKSTRUCT) };
        // Injected events (including our own typing) are never hotkeys.
        if event.flags & LLKHF_INJECTED == 0
            && let Some(key) = key_from_event(
                event.vkCode,
                event.scanCode,
                event.flags & LLKHF_EXTENDED != 0,
            )
        {
            FORCED_UP.fetch_and(!modifier_bit(key), Ordering::SeqCst);
            let down = event.flags & LLKHF_UP == 0;
            let swallow = HANDLER.with(|cell| {
                cell.try_borrow_mut()
                    .ok()
                    .and_then(|mut h| h.as_mut().map(|handle| handle(key, down)))
                    .unwrap_or(false)
            });
            if swallow {
                return 1;
            }
        }
    }
    // SAFETY: forwarding the unchanged arguments to the next hook.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

struct Hook(HHOOK);

impl Hook {
    fn install() -> Result<Self> {
        // SAFETY: `hook_proc` has the HOOKPROC signature and lives for the whole
        // program; a null module name yields the handle of this executable.
        let hook = unsafe {
            SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(hook_proc),
                GetModuleHandleW(std::ptr::null()),
                0,
            )
        };
        if hook.is_null() {
            return Err(DictateError::Hotkey(format!(
                "SetWindowsHookExW failed: {}",
                std::io::Error::last_os_error()
            )));
        }
        Ok(Self(hook))
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: the handle came from SetWindowsHookExW and is released once.
        unsafe { UnhookWindowsHookEx(self.0) };
        HANDLER.with(|cell| cell.borrow_mut().take());
    }
}

/// Installs the hook on this thread and pumps messages until `stop` is set or
/// `idle` returns `false`. `idle` runs after each wakeup, outside the hook.
fn run_hook(stop: &AtomicBool, handler: Handler, mut idle: impl FnMut() -> bool) -> Result<()> {
    let mut msg = MSG::default();
    // SAFETY: `msg` is valid; this call creates the thread's message queue.
    unsafe { PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE) };

    HANDLER.with(|cell| *cell.borrow_mut() = Some(handler));
    let _hook = Hook::install()?;

    while !stop.load(Ordering::Relaxed) {
        // SAFETY: no handles are passed.
        let wait =
            unsafe { MsgWaitForMultipleObjects(0, std::ptr::null(), 0, LOOP_WAIT_MS, QS_ALLINPUT) };
        if wait == WAIT_FAILED {
            return Err(DictateError::Hotkey(format!(
                "keyboard hook message wait failed: {}",
                std::io::Error::last_os_error()
            )));
        }
        // Hook callbacks are delivered from inside PeekMessageW.
        // SAFETY: `msg` is valid for writes.
        while unsafe { PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) } != 0 {}
        if !idle() {
            break;
        }
    }
    Ok(())
}

pub(super) fn probe() -> Result<()> {
    Hook::install().map(drop)
}

pub(super) struct WindowsHotkeyListener {
    trigger: KeyTrigger,
}

impl WindowsHotkeyListener {
    pub(super) fn new(trigger: KeyTrigger) -> Self {
        Self { trigger }
    }
}

impl HotkeyListener for WindowsHotkeyListener {
    fn backend_name(&self) -> &'static str {
        "windows-hook"
    }

    fn run(self: Box<Self>, tx: Sender<HotkeyEvent>, shutdown: Arc<AtomicBool>) -> Result<()> {
        let state = Rc::new(RefCell::new(HotkeyState::new(self.trigger)));
        let needs_mask = state.borrow().needs_menu_mask();
        let mask_pending = Rc::new(Cell::new(false));
        let disconnected = Rc::new(Cell::new(false));

        let handler: Handler = {
            let state = Rc::clone(&state);
            let mask_pending = Rc::clone(&mask_pending);
            let disconnected = Rc::clone(&disconnected);
            let tx = tx.clone();
            Box::new(move |key, down| {
                let outcome = state.borrow_mut().on_key(key, down, is_held);
                if let Some(event) = outcome.event {
                    if event == HotkeyEvent::Pressed && needs_mask {
                        mask_pending.set(true);
                    }
                    if tx.send(event).is_err() {
                        disconnected.set(true);
                    }
                }
                outcome.swallow
            })
        };

        let mut last_reconcile = Instant::now();
        run_hook(&shutdown, handler, move || {
            // Sent here rather than from the hook, which re-enters on SendInput.
            if mask_pending.take()
                && let Err(e) = inject::send_menu_mask()
            {
                tracing::debug!("failed to mask Alt/Win release: {e}");
            }
            if last_reconcile.elapsed() >= RECONCILE_INTERVAL {
                last_reconcile = Instant::now();
                let event = state.borrow_mut().tick(is_held);
                if let Some(event) = event
                    && tx.send(event).is_err()
                {
                    return false;
                }
            }
            !disconnected.get()
        })
    }
}

/// Keys are swallowed during capture only while one of our windows has focus.
fn own_window_focused() -> bool {
    let mut pid = 0u32;
    // SAFETY: a null or stale window handle makes the call fail, leaving `pid` at 0.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    pid == std::process::id()
}

fn keys_currently_down() -> HashSet<KeyName> {
    (1u32..=0xFE)
        // Generic Shift/Ctrl/Alt codes cannot tell the two sides apart.
        .filter(|vk| !(0x10..=0x12).contains(vk))
        // SAFETY: GetAsyncKeyState has no preconditions.
        .filter(|&vk| unsafe { GetAsyncKeyState(vk as i32) } < 0)
        // Extended is assumed so that a held Insert is recognised.
        .filter_map(|vk| key_from_event(vk, 0, vk == u32::from(virtual_key(KeyName::Insert))))
        .collect()
}

pub(super) fn capture_next_hotkey(cancel: Arc<AtomicBool>) -> Result<Option<KeyTrigger>> {
    let result = Rc::new(RefCell::new(Capture::Pending));

    let handler: Handler = {
        let result = Rc::clone(&result);
        let mut capture = CaptureState::new(keys_currently_down());
        let mut swallowed = HashSet::new();
        Box::new(move |key, down| {
            let mut result = result.borrow_mut();
            if *result == Capture::Pending {
                *result = capture.on_key(key, down);
            }
            // A release is hidden exactly when its press was.
            if down {
                let hide = own_window_focused();
                if hide {
                    swallowed.insert(key);
                }
                hide
            } else {
                swallowed.remove(&key)
            }
        })
    };

    run_hook(&cancel, handler, || *result.borrow() == Capture::Pending)?;

    Ok(match result.replace(Capture::Pending) {
        Capture::Captured(trigger) => Some(trigger),
        Capture::Pending | Capture::Cancelled => None,
    })
}
