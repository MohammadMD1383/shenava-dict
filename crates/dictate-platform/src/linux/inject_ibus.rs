use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use dictate_core::{DictateError, Result, TextInjector};
#[cfg(test)]
use serde::Serialize;
use tokio::sync::Notify;
#[cfg(test)]
use zbus::Type;
use zbus::object_server::SignalEmitter;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Structure, Variant};

const IBUS_BUS_NAME: &str = "org.freedesktop.IBus.Shenava";
const IBUS_ENGINE_NAME: &str = "shenava";
const IBUS_ENGINE_PATH: &str = "/org/freedesktop/IBus/engine/shenava/1";
const IBUS_FACTORY_PATH: &str = "/org/freedesktop/IBus/Factory";
const IBUS_CAP_PREEDIT_TEXT: u32 = 1 << 0;
const PREEDIT_CLEAR_SETTLE: Duration = Duration::from_millis(15);
const END_SESSION_COMMIT_SETTLE: Duration = Duration::from_millis(60);
const END_SESSION_IDLE_SETTLE: Duration = Duration::from_millis(10);
const FOCUS_RECOVERY_WAIT: Duration = Duration::from_millis(50);
const MAX_COMMIT_CHUNK_BYTES: usize = 1024;
const COMMIT_CHUNK_GAP: Duration = Duration::from_millis(10);

#[cfg(test)]
#[derive(Serialize, Type)]
struct IBusEngineDesc<'a>(
    &'a str, // "IBusEngineDesc"
    HashMap<&'a str, Variant<'a>>,
    &'a str, // name
    &'a str, // longname
    &'a str, // description
    &'a str, // language
    &'a str, // license
    &'a str, // author
    &'a str, // icon
    &'a str, // layout
    u32,     // rank
    &'a str, // hotkeys
    &'a str, // symbol
    &'a str, // setup
    &'a str, // layout_variant
    &'a str, // layout_option
    &'a str, // version
    &'a str, // textdomain
    &'a str, // icon_prop_key
);

#[cfg(test)]
#[derive(Serialize, Type)]
struct IBusComponent<'a>(
    &'a str, // "IBusComponent"
    HashMap<&'a str, Variant<'a>>,
    &'a str,          // name
    &'a str,          // description
    &'a str,          // version
    &'a str,          // license
    &'a str,          // author
    &'a str,          // homepage
    &'a str,          // textdomain
    &'a str,          // exec
    Vec<Variant<'a>>, // observed_paths
    Vec<Variant<'a>>, // engines
);

#[cfg(test)]
#[derive(Serialize, Type)]
struct IBusAttribute<'a>(
    &'a str, // "IBusAttribute"
    HashMap<&'a str, Variant<'a>>,
    u32, // type (1 = UNDERLINE)
    u32, // value (1 = SINGLE)
    u32, // start_index
    u32, // end_index
);

#[cfg(test)]
#[derive(Serialize, Type)]
struct IBusAttrList<'a>(
    &'a str, // "IBusAttrList"
    HashMap<&'a str, Variant<'a>>,
    Vec<Variant<'a>>, // attributes
);

#[cfg(test)]
#[derive(Serialize, Type)]
struct IBusText<'a>(
    &'a str, // "IBusText"
    HashMap<&'a str, Variant<'a>>,
    &'a str,     // text
    Variant<'a>, // attrs (IBusAttrList)
);

fn make_ibus_text_owned(text: &str, underline: bool) -> Variant<'static> {
    let char_len = text.chars().count() as u32;
    let attrs: Vec<OwnedVariant> = if underline && char_len > 0 {
        let attr = (
            "IBusAttribute".to_string(),
            HashMap::<String, OwnedVariant>::new(),
            1_u32,
            1_u32,
            0_u32,
            char_len,
        );
        vec![OwnedVariant::try_from(Variant::from(attr)).expect("IBusAttribute OwnedVariant")]
    } else {
        Vec::new()
    };
    let attr_list = (
        "IBusAttrList".to_string(),
        HashMap::<String, OwnedVariant>::new(),
        attrs,
    );
    let attr_list_val =
        OwnedVariant::try_from(Variant::from(attr_list)).expect("IBusAttrList OwnedVariant");
    let ibus_text = (
        "IBusText".to_string(),
        HashMap::<String, OwnedVariant>::new(),
        text.to_string(),
        attr_list_val,
    );
    Variant::from(ibus_text)
}

struct ShenavaFactory;

#[zbus::interface(name = "org.freedesktop.IBus.Factory")]
impl ShenavaFactory {
    async fn create_engine(&self, name: &str) -> zbus::fdo::Result<OwnedObjectPath> {
        tracing::debug!(name = %name, "IBus CreateEngine");
        OwnedObjectPath::try_from(IBUS_ENGINE_PATH)
            .map_err(|e| zbus::fdo::Error::Failed(format!("invalid engine path: {e}")))
    }
}

struct ShenavaEngine {
    focused: Arc<AtomicBool>,
    focus_notify: Arc<Notify>,
    preedit_active: Arc<AtomicBool>,
    client_caps: Arc<AtomicU32>,
}

#[zbus::interface(name = "org.freedesktop.IBus.Engine")]
impl ShenavaEngine {
    async fn process_key_event(&self, _keyval: u32, _keycode: u32, _state: u32) -> bool {
        false
    }

    async fn enable(&self) {
        tracing::debug!("IBus Enable");
        self.focused.store(true, Ordering::SeqCst);
        self.focus_notify.notify_one();
    }

    async fn disable(&self) {
        tracing::debug!("IBus Disable");
        self.focused.store(false, Ordering::SeqCst);
        self.preedit_active.store(false, Ordering::SeqCst);
    }

    async fn focus_in(&self) {
        tracing::debug!("IBus FocusIn");
        self.focused.store(true, Ordering::SeqCst);
        self.focus_notify.notify_one();
    }

    async fn focus_in_id(&self, object_path: &str, client: &str) {
        tracing::debug!(object_path = %object_path, client = %client, "IBus FocusInId");
        if client.eq_ignore_ascii_case("fake") {
            self.focused.store(false, Ordering::SeqCst);
            self.preedit_active.store(false, Ordering::SeqCst);
            return;
        }
        self.focused.store(true, Ordering::SeqCst);
        self.focus_notify.notify_one();
    }

    async fn focus_out(&self) {
        tracing::debug!("IBus FocusOut");
        self.focused.store(false, Ordering::SeqCst);
        self.preedit_active.store(false, Ordering::SeqCst);
    }

    async fn focus_out_id(&self, object_path: &str) {
        tracing::debug!(object_path = %object_path, "IBus FocusOutId");
        self.focused.store(false, Ordering::SeqCst);
        self.preedit_active.store(false, Ordering::SeqCst);
    }

    async fn reset(&self) {
        tracing::debug!("IBus Reset");
        self.preedit_active.store(false, Ordering::SeqCst);
    }
    async fn set_capabilities(&self, caps: u32) {
        tracing::debug!(caps, "IBus SetCapabilities");
        self.client_caps.store(caps, Ordering::SeqCst);
    }
    async fn set_cursor_location(&self, _x: i32, _y: i32, _w: i32, _h: i32) {}
    async fn set_surrounding_text(&self, _text: OwnedVariant, _cursor_pos: u32, _anchor_pos: u32) {}
    async fn property_activate(&self, _name: &str, _state: u32) {}
    async fn property_show(&self, _name: &str) {}
    async fn property_hide(&self, _name: &str) {}
    async fn page_up(&self) {}
    async fn page_down(&self) {}
    async fn cursor_up(&self) {}
    async fn cursor_down(&self) {}
    async fn candidate_clicked(&self, _index: u32, _button: u32, _state: u32) {}

    #[zbus(signal)]
    async fn commit_text(emitter: &SignalEmitter<'_>, text: Variant<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn update_preedit_text(
        emitter: &SignalEmitter<'_>,
        text: Variant<'_>,
        cursor_pos: u32,
        visible: bool,
        mode: u32,
    ) -> zbus::Result<()>;
}

pub fn discover_ibus_address() -> Result<String> {
    if let Ok(addr) = std::env::var("IBUS_ADDRESS")
        && !addr.trim().is_empty()
    {
        return Ok(addr.trim().to_string());
    }

    let bus_dir = ibus_bus_dir()?;
    if !bus_dir.exists() {
        return Err(DictateError::Injector(format!(
            "IBus bus directory {} does not exist",
            bus_dir.display()
        )));
    }

    let wayland = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    if let Ok(machine_id) = fs::read_to_string("/etc/machine-id") {
        let mid = machine_id.trim();
        if !mid.is_empty() && !wayland.is_empty() {
            let candidate = bus_dir.join(format!("{mid}-unix-{wayland}"));
            if let Some(addr) = parse_ibus_bus_file(&candidate) {
                return Ok(addr);
            }
        }
    }

    let entries = fs::read_dir(&bus_dir)?;
    for entry in entries.flatten() {
        if let Some(addr) = parse_ibus_bus_file(&entry.path()) {
            return Ok(addr);
        }
    }

    Err(DictateError::Injector(
        "no active ibus-daemon address found in ~/.config/ibus/bus/".to_string(),
    ))
}

fn ibus_bus_dir() -> Result<PathBuf> {
    let cfg = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|h| PathBuf::from(h).join(".config"))
        })
        .ok_or_else(|| DictateError::Injector("cannot determine ~/.config".to_string()))?;
    Ok(cfg.join("ibus").join("bus"))
}

fn parse_ibus_bus_file(path: &PathBuf) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let mut addr = None;
    let mut pid = None;
    for line in raw.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("IBUS_ADDRESS=") {
            addr = Some(rest.trim().to_string());
        } else if let Some(rest) = line.strip_prefix("IBUS_DAEMON_PID=") {
            pid = rest.trim().parse::<u32>().ok();
        }
    }
    let addr = addr?;
    if let Some(p) = pid
        && !PathBuf::from(format!("/proc/{p}")).exists()
    {
        return None;
    }
    // Check unix socket path if present
    if let Some(sock_part) = addr.strip_prefix("unix:path=") {
        let sock_path = sock_part.split(',').next().unwrap_or("");
        if !sock_path.is_empty() && !PathBuf::from(sock_path).exists() {
            return None;
        }
    }
    Some(addr)
}

pub fn probe_ibus_connection() -> Result<String> {
    let addr = discover_ibus_address()?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| DictateError::Injector(format!("tokio error: {e}")))?;
    rt.block_on(async {
        let conn = zbus::connection::Builder::address(addr.as_str())
            .build()
            .await
            .map_err(|e| DictateError::Injector(format!("failed to connect to IBus: {e}")))?;
        let engine = get_global_engine_name(&conn).await.unwrap_or_default();
        Ok(format!("connected (current engine: {engine})"))
    })
}

async fn get_global_engine_name(conn: &Connection) -> Option<String> {
    let proxy = zbus::Proxy::new(
        conn,
        "org.freedesktop.IBus",
        "/org/freedesktop/IBus",
        "org.freedesktop.DBus.Properties",
    )
    .await
    .ok()?;
    let val: OwnedVariant = proxy
        .call("Get", &("org.freedesktop.IBus", "GlobalEngine"))
        .await
        .ok()?;
    // GlobalEngine is `v` wrapping `(sa{sv}ssssssssussssssss)` where field index 2 is `name`.
    let inner = val.downcast_ref::<Variant>().ok()?;
    if let Variant::Structure(s) = inner {
        let fields = s.fields();
        if let Some(Variant::Str(name)) = fields.get(2) {
            return Some(name.to_string());
        }
    }
    None
}

async fn set_global_engine(conn: &Connection, name: &str) -> Result<()> {
    conn.call_method(
        Some("org.freedesktop.IBus"),
        "/org/freedesktop/IBus",
        Some("org.freedesktop.IBus"),
        "SetGlobalEngine",
        &(name,),
    )
    .await
    .map_err(|e| DictateError::Injector(format!("IBus SetGlobalEngine({name}) failed: {e}")))?;
    Ok(())
}

pub struct IBusInjector {
    rt: tokio::runtime::Runtime,
    conn: Connection,
    focused: Arc<AtomicBool>,
    focus_notify: Arc<Notify>,
    preedit_active: Arc<AtomicBool>,
    client_caps: Arc<AtomicU32>,
    last_preedit: String,
    committed_in_session: bool,
    prev_engine: Option<String>,
    in_session: bool,
    using_ibus_for_session: bool,
    fallback: Option<Box<dyn TextInjector>>,
}

impl IBusInjector {
    pub fn is_available() -> bool {
        discover_ibus_address().is_ok()
    }

    pub fn new(fallback: Option<Box<dyn TextInjector>>) -> Result<Self> {
        let addr = discover_ibus_address()?;
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|e| DictateError::Injector(format!("tokio runtime error: {e}")))?;

        let focused = Arc::new(AtomicBool::new(false));
        let focus_notify = Arc::new(Notify::new());
        let preedit_active = Arc::new(AtomicBool::new(false));
        let client_caps = Arc::new(AtomicU32::new(IBUS_CAP_PREEDIT_TEXT));
        let conn = rt.block_on(async {
            let conn = zbus::connection::Builder::address(addr.as_str())
                .name(IBUS_BUS_NAME)
                .serve_at(IBUS_FACTORY_PATH, ShenavaFactory)
                .serve_at(
                    IBUS_ENGINE_PATH,
                    ShenavaEngine {
                        focused: Arc::clone(&focused),
                        focus_notify: Arc::clone(&focus_notify),
                        preedit_active: Arc::clone(&preedit_active),
                        client_caps: Arc::clone(&client_caps),
                    },
                )
                .build()
                .await
                .map_err(|e| DictateError::Injector(format!("IBus D-Bus connect failed: {e}")))?;

            let desc = Structure::builder()
                .add_field("IBusEngineDesc")
                .add_field(HashMap::<&str, Variant<'_>>::new())
                .add_field(IBUS_ENGINE_NAME)
                .add_field("Shenava Dictation")
                .add_field("Offline Persian and English speech-to-text")
                .add_field("fa")
                .add_field("GPL-3.0-or-later")
                .add_field("shenava-dict")
                .add_field("audio-input-microphone")
                .add_field("us")
                .add_field(0_u32)
                .add_field("")
                .add_field("")
                .add_field("")
                .add_field("")
                .add_field("")
                .add_field("0.1.0")
                .add_field("")
                .add_field("")
                .build()
                .map_err(|e| DictateError::Injector(format!("IBusEngineDesc build failed: {e}")))?;

            let comp = Structure::builder()
                .add_field("IBusComponent")
                .add_field(HashMap::<&str, Variant<'_>>::new())
                .add_field(IBUS_BUS_NAME)
                .add_field("Shenava Dictation")
                .add_field("0.1.0")
                .add_field("GPL-3.0-or-later")
                .add_field("shenava-dict")
                .add_field("")
                .add_field("")
                .add_field("shenava")
                .add_field(Vec::<Variant<'_>>::new())
                .add_field(vec![Variant::Structure(desc)])
                .build()
                .map_err(|e| DictateError::Injector(format!("IBusComponent build failed: {e}")))?;

            conn.call_method(
                Some("org.freedesktop.IBus"),
                "/org/freedesktop/IBus",
                Some("org.freedesktop.IBus"),
                "RegisterComponent",
                &(Variant::Structure(comp),),
            )
            .await
            .map_err(|e| DictateError::Injector(format!("IBus RegisterComponent failed: {e}")))?;

            Ok::<_, DictateError>(conn)
        })?;

        Ok(Self {
            rt,
            conn,
            focused,
            focus_notify,
            preedit_active,
            client_caps,
            last_preedit: String::new(),
            committed_in_session: false,
            prev_engine: None,
            in_session: false,
            using_ibus_for_session: false,
            fallback,
        })
    }

    fn wait_for_focus(&self, timeout: Duration) -> bool {
        self.rt.block_on(async {
            let deadline = tokio::time::Instant::now() + timeout;
            loop {
                if self.focused.load(Ordering::SeqCst) {
                    return true;
                }
                if tokio::time::timeout_at(deadline, self.focus_notify.notified())
                    .await
                    .is_err()
                {
                    return self.focused.load(Ordering::SeqCst);
                }
            }
        })
    }

    fn emit_preedit(&mut self, text: &str) -> Result<bool> {
        let was_active = self.preedit_active.load(Ordering::SeqCst);
        if text.is_empty() && !was_active && self.last_preedit.is_empty() {
            return Ok(false);
        }
        if !text.is_empty() && was_active && self.last_preedit == text {
            return Ok(false);
        }
        let char_len = text.chars().count() as u32;
        let visible = !text.is_empty();
        let val = make_ibus_text_owned(text, visible);
        self.rt.block_on(async {
            let iface_ref = self
                .conn
                .object_server()
                .interface::<_, ShenavaEngine>(IBUS_ENGINE_PATH)
                .await
                .map_err(|e| DictateError::Injector(format!("IBus engine iface error: {e}")))?;
            ShenavaEngine::update_preedit_text(
                iface_ref.signal_emitter(),
                val,
                char_len,
                visible,
                0,
            )
            .await
            .map_err(|e| DictateError::Injector(format!("IBus UpdatePreeditText error: {e}")))
        })?;
        self.last_preedit.clear();
        self.last_preedit.push_str(text);
        self.preedit_active.store(visible, Ordering::SeqCst);
        Ok(true)
    }

    fn emit_commit(&self, text: &str) -> Result<()> {
        let chunks = split_commit_chunks(text, MAX_COMMIT_CHUNK_BYTES);
        for (idx, chunk) in chunks.iter().enumerate() {
            if idx > 0 {
                std::thread::sleep(COMMIT_CHUNK_GAP);
            }
            let val = make_ibus_text_owned(chunk, false);
            self.rt.block_on(async {
                let iface_ref = self
                    .conn
                    .object_server()
                    .interface::<_, ShenavaEngine>(IBUS_ENGINE_PATH)
                    .await
                    .map_err(|e| DictateError::Injector(format!("IBus engine iface error: {e}")))?;
                ShenavaEngine::commit_text(iface_ref.signal_emitter(), val)
                    .await
                    .map_err(|e| DictateError::Injector(format!("IBus CommitText error: {e}")))
            })?;
        }
        Ok(())
    }

    fn restore_prev_engine(&mut self) {
        if let Some(prev) = self.prev_engine.take() {
            tracing::debug!(prev = %prev, "restoring previous IBus GlobalEngine");
            if let Err(e) = self.rt.block_on(set_global_engine(&self.conn, &prev)) {
                tracing::warn!("failed to restore IBus GlobalEngine({prev}): {e}");
            }
        }
    }
}

impl Drop for IBusInjector {
    fn drop(&mut self) {
        if self.using_ibus_for_session {
            let _ = self.emit_preedit("");
            self.restore_prev_engine();
        }
    }
}

impl TextInjector for IBusInjector {
    fn backend_name(&self) -> &'static str {
        match &self.fallback {
            Some(fb) => match fb.backend_name() {
                "uinput" => "ibus+uinput",
                "portal" => "ibus+portal",
                "wtype" => "ibus+wtype",
                "xdotool" => "ibus+xdotool",
                _ => "ibus+clipboard",
            },
            None => "ibus",
        }
    }

    fn begin_session(&mut self) -> Result<()> {
        if self.in_session {
            return Ok(());
        }
        self.in_session = true;
        self.using_ibus_for_session = false;
        self.committed_in_session = false;
        self.last_preedit.clear();
        self.preedit_active.store(false, Ordering::SeqCst);
        self.client_caps
            .store(IBUS_CAP_PREEDIT_TEXT, Ordering::SeqCst);

        let prev = self.rt.block_on(get_global_engine_name(&self.conn));
        tracing::debug!(prev = ?prev, "captured previous IBus GlobalEngine");
        if prev.as_deref() != Some(IBUS_ENGINE_NAME) {
            self.prev_engine = prev;
        }
        self.focused.store(false, Ordering::SeqCst);

        if let Err(e) = self
            .rt
            .block_on(set_global_engine(&self.conn, IBUS_ENGINE_NAME))
        {
            tracing::debug!("IBus SetGlobalEngine failed, using fallback: {e}");
            self.prev_engine = None;
            if let Some(fb) = self.fallback.as_mut() {
                return fb.begin_session();
            }
            return Err(e);
        }

        if self.wait_for_focus(Duration::from_millis(150)) {
            self.using_ibus_for_session = true;
            return Ok(());
        }

        tracing::debug!("IBus engine did not receive FocusIn within 150ms; using fallback");
        self.restore_prev_engine();
        if let Some(fb) = self.fallback.as_mut() {
            fb.begin_session()
        } else {
            Ok(())
        }
    }

    fn supports_live_while_held(&self) -> bool {
        if self.using_ibus_for_session {
            true
        } else {
            self.fallback
                .as_ref()
                .is_some_and(|fb| fb.supports_live_while_held())
        }
    }

    fn update_preedit(&mut self, text: &str) -> Result<bool> {
        if self.using_ibus_for_session {
            if !text.is_empty()
                && ((self.client_caps.load(Ordering::SeqCst) & IBUS_CAP_PREEDIT_TEXT) == 0
                    || !self.focused.load(Ordering::SeqCst))
            {
                return Ok(true);
            }
            self.emit_preedit(text)?;
            Ok(true)
        } else if let Some(fb) = self.fallback.as_mut() {
            fb.update_preedit(text)
        } else {
            Ok(false)
        }
    }

    fn delete_chars(&mut self, count: usize) -> Result<()> {
        if !self.using_ibus_for_session
            && let Some(fb) = self.fallback.as_mut()
        {
            return fb.delete_chars(count);
        }
        Ok(())
    }

    fn inject_text(&mut self, text: &str) -> Result<()> {
        if !self.in_session {
            self.begin_session()?;
            let res = self.inject_text(text);
            let _ = self.end_session();
            return res;
        }
        if self.using_ibus_for_session {
            if !self.focused.load(Ordering::SeqCst) && !self.wait_for_focus(FOCUS_RECOVERY_WAIT) {
                if let Some(fb) = self.fallback.as_mut() {
                    tracing::warn!(
                        backend = fb.backend_name(),
                        "IBus lost focus before commit; using fallback injector to avoid dropping text"
                    );
                    self.last_preedit.clear();
                    self.preedit_active.store(false, Ordering::SeqCst);
                    return fb.inject_text(text);
                }
                tracing::warn!("IBus focus is inactive during commit and no fallback is available");
            }

            // Clear active preedit and give the compositor/browser one brief frame to finish
            // compositionend before CommitText arrives, preventing duplicate text in textareas.
            if self.emit_preedit("").unwrap_or(false) {
                std::thread::sleep(PREEDIT_CLEAR_SETTLE);
            }
            self.emit_commit(text)?;
            self.committed_in_session = true;
            Ok(())
        } else if let Some(fb) = self.fallback.as_mut() {
            fb.inject_text(text)
        } else {
            Err(DictateError::Injector(
                "IBus focus not active and no fallback injector configured".to_string(),
            ))
        }
    }

    fn end_session(&mut self) -> Result<()> {
        if !self.in_session {
            return Ok(());
        }
        self.in_session = false;
        if self.using_ibus_for_session {
            let _ = self.emit_preedit("");
            let settle = if self.committed_in_session {
                END_SESSION_COMMIT_SETTLE
            } else {
                END_SESSION_IDLE_SETTLE
            };
            std::thread::sleep(settle);
            self.restore_prev_engine();
            self.using_ibus_for_session = false;
            self.committed_in_session = false;
            self.last_preedit.clear();
            self.preedit_active.store(false, Ordering::SeqCst);
            Ok(())
        } else if let Some(fb) = self.fallback.as_mut() {
            fb.end_session()
        } else {
            Ok(())
        }
    }
}

/// Splits long UTF-8 commit strings into chunks under `max_bytes` so Wayland `text-input-v3`
/// (~4 KiB protocol string cap) and IBus clients never truncate or drop long dictations.
fn split_commit_chunks(text: &str, max_bytes: usize) -> Vec<&str> {
    if text.is_empty() || max_bytes == 0 || text.len() <= max_bytes {
        return vec![text];
    }

    let mut chunks = Vec::new();
    let mut rest = text;
    while rest.len() > max_bytes {
        let mut limit = max_bytes;
        while limit > 0 && !rest.is_char_boundary(limit) {
            limit -= 1;
        }
        if limit == 0 {
            // Single character exceeds max_bytes; take one full char to guarantee progress.
            limit = rest.chars().next().map_or(rest.len(), char::len_utf8);
        }
        let candidate = &rest[..limit];
        let split_at = candidate
            .rfind(char::is_whitespace)
            .filter(|&pos| pos > 0)
            .map(|pos| pos + candidate[pos..].chars().next().map_or(0, char::len_utf8))
            .unwrap_or(limit);
        chunks.push(&rest[..split_at]);
        rest = &rest[split_at..];
    }
    if !rest.is_empty() {
        chunks.push(rest);
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ibus_gvariant_signatures_match_libibus() {
        assert_eq!(
            <IBusEngineDesc<'_> as Type>::SIGNATURE.to_string(),
            "(sa{sv}ssssssssussssssss)"
        );
        assert_eq!(
            <IBusComponent<'_> as Type>::SIGNATURE.to_string(),
            "(sa{sv}ssssssssavav)"
        );
        assert_eq!(
            <IBusAttribute<'_> as Type>::SIGNATURE.to_string(),
            "(sa{sv}uuuu)"
        );
        assert_eq!(
            <IBusAttrList<'_> as Type>::SIGNATURE.to_string(),
            "(sa{sv}av)"
        );
        assert_eq!(<IBusText<'_> as Type>::SIGNATURE.to_string(), "(sa{sv}sv)");
    }

    #[test]
    fn splits_long_persian_commits_safely_on_utf8_and_word_boundaries() {
        let sentence = "سلام این یک متن نسبتاً طولانی به زبان فارسی با نیم\u{200c}فاصله است برای تست تقسیم\u{200c}بندی امن ";
        let long = sentence.repeat(12);
        let chunks = split_commit_chunks(&long, 200);
        assert!(chunks.len() > 1);
        for c in &chunks {
            assert!(c.len() <= 200, "chunk len {} exceeded limit", c.len());
            assert!(!c.is_empty());
        }
        assert_eq!(chunks.concat(), long);
    }

    #[test]
    fn splits_unbroken_multibyte_word_without_panicking() {
        let word = "آ".repeat(40); // 80 bytes
        let chunks = split_commit_chunks(&word, 15);
        assert_eq!(chunks.concat(), word);
        assert!(chunks.iter().all(|c| c.len() <= 15 && !c.is_empty()));
    }

    #[test]
    fn chunking_prefers_whitespace_and_always_progresses() {
        assert_eq!(split_commit_chunks("", 8), vec![""]);
        assert_eq!(split_commit_chunks("short", 8), vec!["short"]);
        assert_eq!(split_commit_chunks("unlimited", 0), vec!["unlimited"]);
        assert_eq!(
            split_commit_chunks("aaaa bbbb cccc", 6),
            vec!["aaaa ", "bbbb ", "cccc"]
        );
        // A character wider than the limit is emitted whole.
        assert_eq!(split_commit_chunks("آآ", 1), vec!["آ", "آ"]);
    }

    fn parse_bus(tag: &str, body: &str) -> Option<String> {
        let path = std::env::temp_dir().join(format!("shenava_ibus_{tag}_{}", std::process::id()));
        fs::write(&path, body).unwrap();
        let parsed = parse_ibus_bus_file(&path);
        let _ = fs::remove_file(&path);
        parsed
    }

    #[test]
    fn bus_file_yields_the_address_of_a_live_daemon() {
        let body = format!(
            "# comment\nIBUS_ADDRESS=unix:abstract=/tmp/x,guid=1\nIBUS_DAEMON_PID={}\n",
            std::process::id()
        );
        assert_eq!(
            parse_bus("live", &body).as_deref(),
            Some("unix:abstract=/tmp/x,guid=1")
        );
    }

    #[test]
    fn bus_file_rejects_stale_or_incomplete_entries() {
        assert_eq!(parse_bus("noaddr", "IBUS_DAEMON_PID=1\n"), None);
        let dead = "IBUS_ADDRESS=unix:abstract=/tmp/x\nIBUS_DAEMON_PID=4294967295\n";
        assert_eq!(parse_bus("dead", dead), None);
        let gone = "IBUS_ADDRESS=unix:path=/nonexistent/shenava-test.sock,guid=1\n";
        assert_eq!(parse_bus("gone", gone), None);
    }

    #[test]
    fn missing_bus_file_is_ignored() {
        let path = PathBuf::from("/nonexistent/shenava-test-bus");
        assert_eq!(parse_ibus_bus_file(&path), None);
    }
}
