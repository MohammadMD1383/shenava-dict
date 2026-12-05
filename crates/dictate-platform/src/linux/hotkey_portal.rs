use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

use dictate_core::{DictateError, HotkeyEvent, HotkeyListener, KeyTrigger, Result};
use zbus::Connection;
use zbus::export::ordered_stream::OrderedStreamExt;
use zbus::zvariant::{OwnedObjectPath, Value};

use crate::linux::keymap::trigger_to_portal_string;
use crate::linux::portal_common::{
    PORTAL_BUS, PORTAL_PATH, call_portal_request, has_portal_interface, next_token,
    register_host_app,
};

const GLOBAL_SHORTCUTS_IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
const SHORTCUT_ID: &str = "dictate";

pub struct PortalHotkeyListener {
    preferred_trigger: String,
    is_bare_modifier: bool,
}

impl PortalHotkeyListener {
    pub fn is_available() -> bool {
        has_portal_interface(GLOBAL_SHORTCUTS_IFACE)
    }

    pub fn new(trigger: &KeyTrigger) -> Self {
        Self {
            preferred_trigger: trigger_to_portal_string(trigger),
            is_bare_modifier: trigger.is_bare_modifier(),
        }
    }
}

impl HotkeyListener for PortalHotkeyListener {
    fn backend_name(&self) -> &'static str {
        "portal"
    }

    fn run(self: Box<Self>, tx: Sender<HotkeyEvent>, shutdown: Arc<AtomicBool>) -> Result<()> {
        if self.is_bare_modifier {
            return Err(DictateError::Hotkey(format!(
                "bare modifier key '{}' is not supported by the XDG GlobalShortcuts portal; \
                 run `sudo ./scripts/install-udev.sh` and re-login to enable evdev, \
                 or set a non-modifier hotkey like `F9` or `Super+Space`",
                self.preferred_trigger
            )));
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| DictateError::Hotkey(format!("failed to create tokio runtime: {e}")))?;

        rt.block_on(async move {
            let conn = Connection::session()
                .await
                .map_err(|e| DictateError::Hotkey(format!("D-Bus session error: {e}")))?;

            register_host_app(&conn).await;

            let proxy = zbus::Proxy::new(&conn, PORTAL_BUS, PORTAL_PATH, GLOBAL_SHORTCUTS_IFACE)
                .await
                .map_err(|e| DictateError::Hotkey(format!("GlobalShortcuts proxy error: {e}")))?;

            let mut activated = proxy
                .receive_signal("Activated")
                .await
                .map_err(|e| DictateError::Hotkey(format!("Activated signal error: {e}")))?;
            let mut deactivated = proxy
                .receive_signal("Deactivated")
                .await
                .map_err(|e| DictateError::Hotkey(format!("Deactivated signal error: {e}")))?;

            let session_token = next_token("gs_sess");
            let req_token = next_token("gs_create");
            let results = call_portal_request(&conn, &req_token, |tok| {
                let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
                opts.insert("handle_token", Value::from(tok));
                opts.insert("session_handle_token", Value::from(session_token.as_str()));
                let p = proxy.clone();
                async move { p.call("CreateSession", &(opts,)).await }
            })
            .await?;

            let session_handle: String = results
                .get("session_handle")
                .and_then(|v| String::try_from(v.clone()).ok())
                .ok_or_else(|| {
                    DictateError::Hotkey("GlobalShortcuts CreateSession missing session_handle".into())
                })?;

            let session_path = OwnedObjectPath::try_from(session_handle.as_str())
                .map_err(|e| DictateError::Hotkey(format!("invalid session_handle: {e}")))?;

            let bind_token = next_token("gs_bind");
            let shortcuts: Vec<(&str, HashMap<&str, Value<'_>>)> = vec![(
                SHORTCUT_ID,
                HashMap::from([
                    ("description", Value::from("Hold to dictate speech")),
                    ("preferred_trigger", Value::from(self.preferred_trigger.as_str())),
                ]),
            )];

            call_portal_request(&conn, &bind_token, |tok| {
                let opts: HashMap<&str, Value<'_>> =
                    HashMap::from([("handle_token", Value::from(tok))]);
                let p = proxy.clone();
                let sp = session_path.clone();
                async move { p.call("BindShortcuts", &(sp, shortcuts, "", opts)).await }
            })
            .await?;

            tracing::info!(
                preferred_trigger = %self.preferred_trigger,
                "GlobalShortcuts portal bound"
            );

            let mut is_pressed = false;
            while !shutdown.load(Ordering::Relaxed) {
                tokio::select! {
                    maybe_msg = activated.next() => {
                        let Some(msg) = maybe_msg else { break; };
                        if let Ok((sess, id, _ts, _opts)) = msg.body().deserialize::<(OwnedObjectPath, String, u64, HashMap<String, zbus::zvariant::OwnedValue>)>()
                            && sess.as_str() == session_handle
                            && id == SHORTCUT_ID
                            && !is_pressed
                        {
                            is_pressed = true;
                            if tx.send(HotkeyEvent::Pressed).is_err() {
                                break;
                            }
                        }
                    }
                    maybe_msg = deactivated.next() => {
                        let Some(msg) = maybe_msg else { break; };
                        if let Ok((sess, id, _ts, _opts)) = msg.body().deserialize::<(OwnedObjectPath, String, u64, HashMap<String, zbus::zvariant::OwnedValue>)>()
                            && sess.as_str() == session_handle
                            && id == SHORTCUT_ID
                            && is_pressed
                        {
                            is_pressed = false;
                            if tx.send(HotkeyEvent::Released).is_err() {
                                break;
                            }
                        }
                    }
                    _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
                }
            }

            Ok(())
        })
    }
}
