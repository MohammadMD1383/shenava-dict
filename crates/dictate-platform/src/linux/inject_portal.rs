use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use dictate_core::{DictateError, InjectorConfig, PasteShortcut, Result, TextInjector};
use zbus::{Connection, OwnedObjectPath, Variant};

use crate::linux::clipboard;
use crate::linux::keymap::paste_shortcut_keys;
use crate::linux::portal_common::{
    PORTAL_BUS, PORTAL_PATH, call_portal_request, has_portal_interface, next_token,
    register_host_app,
};

const REMOTE_DESKTOP_IFACE: &str = "org.freedesktop.portal.RemoteDesktop";

struct PortalSession {
    rt: tokio::runtime::Runtime,
    conn: Connection,
    session_path: OwnedObjectPath,
}

pub struct PortalInjector {
    session: PortalSession,
    shortcut: PasteShortcut,
    restore_clipboard: bool,
    paste_delay: Duration,
    restore_delay: Duration,
}

impl PortalInjector {
    pub fn is_available() -> bool {
        has_portal_interface(REMOTE_DESKTOP_IFACE)
    }

    pub fn new(config: &InjectorConfig) -> Result<Self> {
        let shortcut = PasteShortcut::parse(&config.paste_shortcut)?;
        let session = open_remote_desktop_session()?;
        Ok(Self {
            session,
            shortcut,
            restore_clipboard: config.restore_clipboard,
            paste_delay: Duration::from_millis(config.paste_delay_ms),
            restore_delay: Duration::from_millis(config.restore_delay_ms),
        })
    }

    fn send_paste_keys(&mut self) -> Result<()> {
        let (mods, key) = paste_shortcut_keys(self.shortcut);
        if let Err(e) = send_combo_once(&self.session, mods, key) {
            tracing::warn!("RemoteDesktop key injection failed ({e}), reconnecting session");
            self.session = open_remote_desktop_session()?;
            send_combo_once(&self.session, mods, key)?;
        }
        Ok(())
    }
}

impl TextInjector for PortalInjector {
    fn backend_name(&self) -> &'static str {
        "portal"
    }

    fn delete_chars(&mut self, count: usize) -> Result<()> {
        for _ in 0..count {
            if let Err(e) = send_combo_once(&self.session, &[], evdev::KeyCode::KEY_BACKSPACE) {
                tracing::warn!("RemoteDesktop backspace failed ({e}), reconnecting session");
                self.session = open_remote_desktop_session()?;
                send_combo_once(&self.session, &[], evdev::KeyCode::KEY_BACKSPACE)?;
            }
        }
        Ok(())
    }

    fn inject_text(&mut self, text: &str) -> Result<()> {
        let snapshot = if self.restore_clipboard {
            Some(clipboard::capture_snapshot())
        } else {
            None
        };

        let generation = clipboard::set_text_both(text)?;
        std::thread::sleep(self.paste_delay);
        self.send_paste_keys()?;

        if let Some(snap) = snapshot {
            clipboard::schedule_restore(snap, generation, self.restore_delay);
        }
        Ok(())
    }
}

fn send_combo_once(
    sess: &PortalSession,
    mods: &[evdev::KeyCode],
    key: evdev::KeyCode,
) -> Result<()> {
    sess.rt.block_on(async {
        let proxy = zbus::Proxy::new(
            &sess.conn,
            PORTAL_BUS,
            PORTAL_PATH,
            REMOTE_DESKTOP_IFACE,
        )
        .await
        .map_err(|e| DictateError::Injector(format!("RemoteDesktop proxy error: {e}")))?;

        let empty: HashMap<&str, Variant<'_>> = HashMap::new();
        for &m in mods {
            proxy
                .call::<_, _, ()>(
                    "NotifyKeyboardKeycode",
                    &(&sess.session_path, &empty, m.0 as i32, 1_u32),
                )
                .await
                .map_err(|e| DictateError::Injector(format!("NotifyKeyboardKeycode error: {e}")))?;
        }
        proxy
            .call::<_, _, ()>(
                "NotifyKeyboardKeycode",
                &(&sess.session_path, &empty, key.0 as i32, 1_u32),
            )
            .await
            .map_err(|e| DictateError::Injector(format!("NotifyKeyboardKeycode error: {e}")))?;
        proxy
            .call::<_, _, ()>(
                "NotifyKeyboardKeycode",
                &(&sess.session_path, &empty, key.0 as i32, 0_u32),
            )
            .await
            .map_err(|e| DictateError::Injector(format!("NotifyKeyboardKeycode error: {e}")))?;
        for &m in mods.iter().rev() {
            proxy
                .call::<_, _, ()>(
                    "NotifyKeyboardKeycode",
                    &(&sess.session_path, &empty, m.0 as i32, 0_u32),
                )
                .await
                .map_err(|e| DictateError::Injector(format!("NotifyKeyboardKeycode error: {e}")))?;
        }
        Ok(())
    })
}

fn open_remote_desktop_session() -> Result<PortalSession> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| DictateError::Injector(format!("tokio runtime error: {e}")))?;

    let (conn, session_path) = rt.block_on(async {
        let conn = Connection::session()
            .await
            .map_err(|e| DictateError::Injector(format!("D-Bus session error: {e}")))?;

        register_host_app(&conn).await;

        let proxy = zbus::Proxy::new(&conn, PORTAL_BUS, PORTAL_PATH, REMOTE_DESKTOP_IFACE)
            .await
            .map_err(|e| DictateError::Injector(format!("RemoteDesktop proxy error: {e}")))?;

        let sess_tok = next_token("rd_sess");
        let create_tok = next_token("rd_create");
        let create_res = call_portal_request(&conn, &create_tok, |tok| {
            let mut opts: HashMap<&str, Variant<'_>> = HashMap::new();
            opts.insert("handle_token", Variant::from(tok));
            opts.insert("session_handle_token", Variant::from(sess_tok.as_str()));
            let p = proxy.clone();
            async move { p.call("CreateSession", &(opts,)).await }
        })
        .await
        .map_err(|e| DictateError::Injector(format!("RemoteDesktop CreateSession failed: {e}")))?;

        let session_handle: String = create_res
            .get("session_handle")
            .and_then(|v| String::try_from(v.clone()).ok())
            .ok_or_else(|| {
                DictateError::Injector("RemoteDesktop CreateSession missing session_handle".into())
            })?;
        let session_path = OwnedObjectPath::try_from(session_handle.as_str())
            .map_err(|e| DictateError::Injector(format!("invalid session_handle: {e}")))?;

        let saved_token = read_restore_token();
        let select_tok = next_token("rd_sel");
        call_portal_request(&conn, &select_tok, |tok| {
            let mut opts: HashMap<&str, Variant<'_>> = HashMap::new();
            opts.insert("handle_token", Variant::from(tok));
            opts.insert("types", Variant::from(1_u32)); // 1 = KEYBOARD
            opts.insert("persist_mode", Variant::from(2_u32)); // 2 = persist until revoked
            if let Some(ref rt_str) = saved_token {
                opts.insert("restore_token", Variant::from(rt_str.as_str()));
            }
            let p = proxy.clone();
            let sp = session_path.clone();
            async move { p.call("SelectDevices", &(sp, opts)).await }
        })
        .await
        .map_err(|e| DictateError::Injector(format!("RemoteDesktop SelectDevices failed: {e}")))?;

        let start_tok = next_token("rd_start");
        let start_res = call_portal_request(&conn, &start_tok, |tok| {
            let opts: HashMap<&str, Variant<'_>> =
                HashMap::from([("handle_token", Variant::from(tok))]);
            let p = proxy.clone();
            let sp = session_path.clone();
            async move { p.call("Start", &(sp, "", opts)).await }
        })
        .await
        .map_err(|e| DictateError::Injector(format!("RemoteDesktop Start failed: {e}")))?;

        if let Some(new_token) = start_res
            .get("restore_token")
            .and_then(|v| String::try_from(v.clone()).ok())
        {
            write_restore_token(&new_token);
        }

        Ok::<_, DictateError>((conn, session_path))
    })?;

    Ok(PortalSession {
        rt,
        conn,
        session_path,
    })
}

fn token_path() -> Option<PathBuf> {
    dictate_core::model_manager::data_dir()
        .ok()
        .map(|d| d.join("remote_desktop_token"))
}

fn read_restore_token() -> Option<String> {
    let p = token_path()?;
    fs::read_to_string(p)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn write_restore_token(token: &str) {
    let Some(p) = token_path() else {
        return;
    };
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::write(&p, token).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600));
        }
    }
}
