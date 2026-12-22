//! The few CoreGraphics / CoreFoundation / ApplicationServices symbols this backend needs.

use std::ffi::{c_ulong, c_void};

pub type CFTypeRef = *const c_void;
pub type CFStringRef = *const c_void;
pub type CFMachPortRef = *mut c_void;
pub type CFRunLoopRef = *mut c_void;
pub type CFRunLoopSourceRef = *mut c_void;
pub type CGEventRef = *mut c_void;
pub type CGEventSourceRef = *mut c_void;

pub type CGEventTapCallBack = unsafe extern "C" fn(
    proxy: *mut c_void,
    event_type: u32,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef;

pub const SESSION_EVENT_TAP: u32 = 1;
pub const HEAD_INSERT_EVENT_TAP: u32 = 0;
pub const TAP_OPTION_LISTEN_ONLY: u32 = 1;

pub const EVENT_KEY_DOWN: u32 = 10;
pub const EVENT_KEY_UP: u32 = 11;
pub const EVENT_FLAGS_CHANGED: u32 = 12;
pub const EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
pub const EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;

pub const FIELD_KEYBOARD_KEYCODE: u32 = 9;
pub const FIELD_SOURCE_USER_DATA: u32 = 42;

pub const SOURCE_STATE_PRIVATE: i32 = -1;
pub const SOURCE_STATE_HID_SYSTEM: i32 = 1;

pub const RUN_LOOP_RUN_FINISHED: i32 = 1;

/// Tags the events we post so our own event taps skip them.
pub const SYNTHETIC_EVENT_MARKER: i64 = 0x5348_4E56_4443_5400;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    pub fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: CGEventTapCallBack,
        user_info: *mut c_void,
    ) -> CFMachPortRef;
    pub fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    pub fn CGEventSourceCreate(state_id: i32) -> CGEventSourceRef;
    pub fn CGEventSourceKeyState(state_id: i32, key: u16) -> bool;
    pub fn CGEventCreateKeyboardEvent(
        source: CGEventSourceRef,
        keycode: u16,
        key_down: bool,
    ) -> CGEventRef;
    pub fn CGEventKeyboardSetUnicodeString(event: CGEventRef, length: c_ulong, string: *const u16);
    pub fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    pub fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
    pub fn CGEventGetFlags(event: CGEventRef) -> u64;
    pub fn CGEventSetFlags(event: CGEventRef, flags: u64);
    pub fn CGEventPost(tap: u32, event: CGEventRef);

    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
    fn CGPreflightPostEventAccess() -> bool;
    fn CGRequestPostEventAccess() -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    #[allow(non_upper_case_globals)]
    pub static kCFRunLoopDefaultMode: CFStringRef;

    pub fn CFRelease(cf: CFTypeRef);
    pub fn CFMachPortCreateRunLoopSource(
        allocator: CFTypeRef,
        port: CFMachPortRef,
        order: isize,
    ) -> CFRunLoopSourceRef;
    pub fn CFMachPortInvalidate(port: CFMachPortRef);
    pub fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    pub fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFStringRef);
    pub fn CFRunLoopRemoveSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFStringRef);
    pub fn CFRunLoopRunInMode(
        mode: CFStringRef,
        seconds: f64,
        return_after_source_handled: u8,
    ) -> i32;
}

/// Input Monitoring: may this process observe keyboard events?
pub fn can_listen_events() -> bool {
    // SAFETY: takes no arguments and only queries the permission.
    unsafe { CGPreflightListenEventAccess() }
}

/// Shows the system prompt (once) and lists this app under Input Monitoring.
pub fn request_listen_access() -> bool {
    // SAFETY: takes no arguments.
    unsafe { CGRequestListenEventAccess() }
}

/// Accessibility: may this process post keyboard events?
pub fn can_post_events() -> bool {
    // SAFETY: takes no arguments and only queries the permission.
    unsafe { CGPreflightPostEventAccess() }
}

/// Shows the system prompt (once) and lists this app under Accessibility.
pub fn request_post_access() -> bool {
    // SAFETY: takes no arguments.
    unsafe { CGRequestPostEventAccess() }
}
