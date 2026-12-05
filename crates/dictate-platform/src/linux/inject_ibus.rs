use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use dictate_core::{DictateError, Result, TextInjector};
#[cfg(test)]
use serde::Serialize;
use tokio::sync::Notify;
use zbus::Connection;
use zbus::object_server::SignalEmitter;
#[cfg(test)]
use zbus::zvariant::Type;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, StructureBuilder, Value};

const IBUS_BUS_NAME: &str = "org.freedesktop.IBus.Shenava";
const IBUS_ENGINE_NAME: &str = "shenava";
const IBUS_ENGINE_PATH: &str = "/org/freedesktop/IBus/engine/shenava/1";
const IBUS_FACTORY_PATH: &str = "/org/freedesktop/IBus/Factory";

#[cfg(test)]
#[derive(Serialize, Type)]
struct IBusEngineDesc<'a>(
    &'a str,                  // "IBusEngineDesc"
    HashMap<&'a str, Value<'a>>,
    &'a str,                  // name
    &'a str,                  // longname
    &'a str,                  // description
    &'a str,                  // language
    &'a str,                  // license
    &'a str,                  // author
    &'a str,                  // icon
    &'a str,                  // layout
    u32,                      // rank
    &'a str,                  // hotkeys
    &'a str,                  // symbol
    &'a str,                  // setup
    &'a str,                  // layout_variant
    &'a str,                  // layout_option
    &'a str,                  // version
    &'a str,                  // textdomain
    &'a str,                  // icon_prop_key
);

#[cfg(test)]
#[derive(Serialize, Type)]
struct IBusComponent<'a>(
    &'a str,                  // "IBusComponent"
    HashMap<&'a str, Value<'a>>,
    &'a str,                  // name
    &'a str,                  // description
    &'a str,                  // version
    &'a str,                  // license
    &'a str,                  // author
    &'a str,                  // homepage
    &'a str,                  // textdomain
    &'a str,                  // exec
    Vec<Value<'a>>,           // observed_paths
    Vec<Value<'a>>,           // engines
);

#[cfg(test)]
#[derive(Serialize, Type)]
struct IBusAttribute<'a>(
    &'a str, // "IBusAttribute"
    HashMap<&'a str, Value<'a>>,
    u32,     // type (1 = UNDERLINE)
    u32,     // value (1 = SINGLE)
    u32,     // start_index
    u32,     // end_index
);

#[cfg(test)]
#[derive(Serialize, Type)]
struct IBusAttrList<'a>(
    &'a str,        // "IBusAttrList"
    HashMap<&'a str, Value<'a>>,
    Vec<Value<'a>>, // attributes
);

#[cfg(test)]
#[derive(Serialize, Type)]
struct IBusText<'a>(
    &'a str,                  // "IBusText"
    HashMap<&'a str, Value<'a>>,
    &'a str,                  // text
    Value<'a>,                // attrs (IBusAttrList)
);

fn make_ibus_text_owned(text: &str, underline: bool) -> Value<'static> {
    let char_len = text.chars().count() as u32;
    let attrs: Vec<OwnedValue> = if underline && char_len > 0 {
        let attr = (
            "IBusAttribute".to_string(),
            HashMap::<String, OwnedValue>::new(),
            1_u32,
            1_u32,
            0_u32,
            char_len,
        );
        vec![OwnedValue::try_from(Value::from(attr)).expect("IBusAttribute OwnedValue")]
    } else {
        Vec::new()
    };
    let attr_list = (
        "IBusAttrList".to_string(),
        HashMap::<String, OwnedValue>::new(),
        attrs,
    );
    let attr_list_val =
        OwnedValue::try_from(Value::from(attr_list)).expect("IBusAttrList OwnedValue");
    let ibus_text = (
        "IBusText".to_string(),
        HashMap::<String, OwnedValue>::new(),
        text.to_string(),
        attr_list_val,
    );
    Value::from(ibus_text)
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
    }

    async fn focus_in(&self) {
        tracing::debug!("IBus FocusIn");
        self.focused.store(true, Ordering::SeqCst);
        self.focus_notify.notify_one();
    }

    async fn focus_in_id(&self, object_path: &str, client: &str) {
        tracing::debug!(object_path = %object_path, client = %client, "IBus FocusInId");
        self.focused.store(true, Ordering::SeqCst);
        self.focus_notify.notify_one();
    }

    async fn focus_out(&self) {
        tracing::debug!("IBus FocusOut");
        self.focused.store(false, Ordering::SeqCst);
    }

    async fn focus_out_id(&self, object_path: &str) {
        tracing::debug!(object_path = %object_path, "IBus FocusOutId");
        self.focused.store(false, Ordering::SeqCst);
    }

    async fn reset(&self) {}
    async fn set_capabilities(&self, _caps: u32) {}
    async fn set_cursor_location(&self, _x: i32, _y: i32, _w: i32, _h: i32) {}
    async fn set_surrounding_text(&self, _text: OwnedValue, _cursor_pos: u32, _anchor_pos: u32) {}
    async fn property_activate(&self, _name: &str, _state: u32) {}
    async fn property_show(&self, _name: &str) {}
    async fn property_hide(&self, _name: &str) {}
    async fn page_up(&self) {}
    async fn page_down(&self) {}
    async fn cursor_up(&self) {}
    async fn cursor_down(&self) {}
    async fn candidate_clicked(&self, _index: u32, _button: u32, _state: u32) {}

    #[zbus(signal)]
    async fn commit_text(emitter: &SignalEmitter<'_>, text: Value<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn update_preedit_text(
        emitter: &SignalEmitter<'_>,
        text: Value<'_>,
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
            .map_err(|e| DictateError::Injector(format!("invalid IBus address: {e}")))?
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
    let val: OwnedValue = proxy
        .call("Get", &("org.freedesktop.IBus", "GlobalEngine"))
        .await
        .ok()?;
    // GlobalEngine is `v` wrapping `(sa{sv}ssssssssussssssss)` where field index 2 is `name`.
    let inner = val.downcast_ref::<zbus::zvariant::Value>().ok()?;
    if let Value::Structure(s) = inner {
        let fields = s.fields();
        if let Some(Value::Str(name)) = fields.get(2) {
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
        let conn = rt.block_on(async {
            let conn = zbus::connection::Builder::address(addr.as_str())
                .map_err(|e| DictateError::Injector(format!("invalid IBus address: {e}")))?
                .name(IBUS_BUS_NAME)
                .map_err(|e| DictateError::Injector(format!("IBus bus name failed: {e}")))?
                .serve_at(IBUS_FACTORY_PATH, ShenavaFactory)
                .map_err(|e| DictateError::Injector(format!("IBus Factory serve failed: {e}")))?
                .serve_at(
                    IBUS_ENGINE_PATH,
                    ShenavaEngine {
                        focused: Arc::clone(&focused),
                        focus_notify: Arc::clone(&focus_notify),
                    },
                )
                .map_err(|e| DictateError::Injector(format!("IBus Engine serve failed: {e}")))?
                .build()
                .await
                .map_err(|e| DictateError::Injector(format!("IBus D-Bus connect failed: {e}")))?;

            let desc = StructureBuilder::new()
                .add_field("IBusEngineDesc")
                .add_field(HashMap::<&str, Value<'_>>::new())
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

            let comp = StructureBuilder::new()
                .add_field("IBusComponent")
                .add_field(HashMap::<&str, Value<'_>>::new())
                .add_field(IBUS_BUS_NAME)
                .add_field("Shenava Dictation")
                .add_field("0.1.0")
                .add_field("GPL-3.0-or-later")
                .add_field("shenava-dict")
                .add_field("")
                .add_field("")
                .add_field("shenava")
                .add_field(Vec::<Value<'_>>::new())
                .add_field(vec![Value::Structure(desc)])
                .build()
                .map_err(|e| DictateError::Injector(format!("IBusComponent build failed: {e}")))?;

            conn.call_method(
                Some("org.freedesktop.IBus"),
                "/org/freedesktop/IBus",
                Some("org.freedesktop.IBus"),
                "RegisterComponent",
                &(Value::Structure(comp),),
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
            prev_engine: None,
            in_session: false,
            using_ibus_for_session: false,
            fallback,
        })
    }

    fn emit_preedit(&self, text: &str) -> Result<()> {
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
        })
    }

    fn emit_commit(&self, text: &str) -> Result<()> {
        let val = make_ibus_text_owned(text, false);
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
        })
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

        let got_focus = self.rt.block_on(async {
            let deadline = tokio::time::Instant::now() + Duration::from_millis(150);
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
        });
        if got_focus {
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
            let _ = self.emit_preedit("");
            self.emit_commit(text)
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
            std::thread::sleep(Duration::from_millis(25));
            self.restore_prev_engine();
            self.using_ibus_for_session = false;
            Ok(())
        } else if let Some(fb) = self.fallback.as_mut() {
            fb.end_session()
        } else {
            Ok(())
        }
    }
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
        assert_eq!(
            <IBusText<'_> as Type>::SIGNATURE.to_string(),
            "(sa{sv}sv)"
        );
    }
}
