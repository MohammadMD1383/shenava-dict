use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use dictate_core::{DictateError, Result};
use zbus::export::ordered_stream::OrderedStreamExt;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Variant};

pub const PORTAL_APP_ID: &str = "io.github.shenavadict.Daemon";
pub const PORTAL_BUS: &str = "org.freedesktop.portal.Desktop";
pub const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

static TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn next_token(prefix: &str) -> String {
    let n = TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("shenava_{prefix}_{n}")
}

pub fn ensure_desktop_file() -> Result<PathBuf> {
    let sys_candidates = [
        PathBuf::from(format!(
            "/usr/local/share/applications/{PORTAL_APP_ID}.desktop"
        )),
        PathBuf::from(format!("/usr/share/applications/{PORTAL_APP_ID}.desktop")),
    ];
    for p in sys_candidates {
        if p.exists() {
            return Ok(p);
        }
    }

    let data_home = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .filter(|s| !s.is_empty())
                .map(|h| PathBuf::from(h).join(".local").join("share"))
        })
        .ok_or_else(|| DictateError::Config("cannot determine XDG_DATA_HOME".to_string()))?;

    let apps_dir = data_home.join("applications");
    fs::create_dir_all(&apps_dir)?;
    let desktop_path = apps_dir.join(format!("{PORTAL_APP_ID}.desktop"));
    let exec_path = std::env::current_exe()
        .ok()
        .and_then(|p| p.into_os_string().into_string().ok())
        .unwrap_or_else(|| "shenava-dict".to_string());

    let content = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Shenava Dictation\n\
         Comment=Offline Persian and English speech-to-text service\n\
         Exec={exec_path} daemon\n\
         NoDisplay=true\n\
         Categories=Utility;Accessibility;\n"
    );
    fs::write(&desktop_path, content)?;
    Ok(desktop_path)
}

pub async fn register_host_app(conn: &Connection) {
    let _ = ensure_desktop_file();
    let empty: HashMap<&str, Variant<'_>> = HashMap::new();
    let res = conn
        .call_method(
            Some(PORTAL_BUS),
            PORTAL_PATH,
            Some("org.freedesktop.host.portal.Registry"),
            "Register",
            &(PORTAL_APP_ID, empty),
        )
        .await;
    if let Err(e) = res {
        tracing::debug!("host portal Registry.Register returned: {e}");
    }
}

pub fn predicted_request_path(conn: &Connection, token: &str) -> Result<String> {
    let unique = conn
        .unique_name()
        .ok_or_else(|| DictateError::Hotkey("D-Bus connection has no unique name".to_string()))?;
    let sender = unique.as_str().trim_start_matches(':').replace('.', "_");
    Ok(format!(
        "/org/freedesktop/portal/desktop/request/{sender}/{token}"
    ))
}

pub async fn call_portal_request<F, Fut>(
    conn: &Connection,
    token: &str,
    call: F,
) -> Result<HashMap<String, OwnedVariant>>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = zbus::Result<OwnedObjectPath>>,
{
    let req_path = predicted_request_path(conn, token)?;
    let req_proxy = zbus::Proxy::new(
        conn,
        PORTAL_BUS,
        req_path.as_str(),
        "org.freedesktop.portal.Request",
    )
    .await
    .map_err(|e| DictateError::Hotkey(format!("failed to create Request proxy: {e}")))?;

    let mut stream = req_proxy.receive_signal("Response").await.map_err(|e| {
        DictateError::Hotkey(format!("failed to subscribe to Request.Response: {e}"))
    })?;

    let _returned_path = call(token.to_string())
        .await
        .map_err(|e| DictateError::Hotkey(format!("portal method call failed: {e}")))?;

    let msg = tokio::time::timeout(std::time::Duration::from_secs(120), stream.next())
        .await
        .map_err(|_| DictateError::Hotkey("portal request timed out".to_string()))?
        .ok_or_else(|| DictateError::Hotkey("portal Request.Response stream ended".to_string()))?;

    let (code, results): (u32, HashMap<String, OwnedVariant>) = msg
        .body()
        .deserialize()
        .map_err(|e| DictateError::Hotkey(format!("failed to decode Request.Response: {e}")))?;

    match code {
        0 => Ok(results),
        1 => Err(DictateError::Hotkey(
            "portal request cancelled by user".to_string(),
        )),
        other => Err(DictateError::Hotkey(format!(
            "portal request failed with response code {other}"
        ))),
    }
}

pub fn has_portal_interface(interface: &str) -> bool {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return false;
    };
    rt.block_on(async move {
        let Ok(conn) = Connection::session().await else {
            return false;
        };
        let Ok(proxy) = zbus::Proxy::new(
            &conn,
            PORTAL_BUS,
            PORTAL_PATH,
            "org.freedesktop.DBus.Properties",
        )
        .await
        else {
            return false;
        };
        let res: std::result::Result<OwnedVariant, _> =
            proxy.call("Get", &(interface, "version")).await;
        res.is_ok()
    })
}
