use dictate_core::{DictateError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceStatus {
    pub supported: bool,
    pub installed: bool,
    pub active: bool,
    pub enabled: bool,
    pub state_label: String,
    pub detail: String,
}

#[cfg(target_os = "linux")]
const SERVICE_NAME: &str = "shenava-dict.service";

pub fn query_service_status() -> ServiceStatus {
    #[cfg(target_os = "linux")]
    {
        query_systemd_user_status()
    }
    #[cfg(not(target_os = "linux"))]
    {
        ServiceStatus {
            supported: false,
            installed: false,
            active: false,
            enabled: false,
            state_label: "Unsupported".to_string(),
            detail: format!(
                "System service controls are not yet implemented for {}",
                std::env::consts::OS
            ),
        }
    }
}

pub fn start_service() -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        run_systemctl(&["--user", "start", SERVICE_NAME])
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(DictateError::Unsupported(
            "service control is only supported on Linux".to_string(),
        ))
    }
}

pub fn stop_service() -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        run_systemctl(&["--user", "stop", SERVICE_NAME])
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(DictateError::Unsupported(
            "service control is only supported on Linux".to_string(),
        ))
    }
}

pub fn restart_service() -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        run_systemctl(&["--user", "restart", SERVICE_NAME])
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(DictateError::Unsupported(
            "service control is only supported on Linux".to_string(),
        ))
    }
}

pub fn set_service_enabled(enabled: bool) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        let action = if enabled { "enable" } else { "disable" };
        run_systemctl(&["--user", action, SERVICE_NAME])
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = enabled;
        Err(DictateError::Unsupported(
            "service control is only supported on Linux".to_string(),
        ))
    }
}

pub fn recent_service_logs(lines: usize) -> Result<String> {
    #[cfg(target_os = "linux")]
    {
        let n = lines.max(1).to_string();
        let out = std::process::Command::new("journalctl")
            .args(["--user", "-u", SERVICE_NAME, "-n", &n, "--no-pager"])
            .output()
            .map_err(|e| {
                DictateError::Io(std::io::Error::other(format!(
                    "failed to run journalctl: {e}"
                )))
            })?;

        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if stderr.is_empty() {
                return Err(DictateError::Io(std::io::Error::other(format!(
                    "journalctl exited with {}",
                    out.status
                ))));
            }
            return Err(DictateError::Io(std::io::Error::other(stderr)));
        }
        Ok(stdout)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = lines;
        Err(DictateError::Unsupported(
            "service logs are only supported on Linux".to_string(),
        ))
    }
}

#[cfg(target_os = "linux")]
fn run_systemctl(args: &[&str]) -> Result<()> {
    let out = std::process::Command::new("systemctl")
        .args(args)
        .output()
        .map_err(|e| {
            DictateError::Io(std::io::Error::other(format!(
                "failed to run systemctl: {e}"
            )))
        })?;

    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let detail = if !stderr.is_empty() {
        stderr
    } else if !stdout.is_empty() {
        stdout
    } else {
        format!("systemctl exited with {}", out.status)
    };
    Err(DictateError::Io(std::io::Error::other(detail)))
}

#[cfg(target_os = "linux")]
fn query_systemd_user_status() -> ServiceStatus {
    let out = std::process::Command::new("systemctl")
        .args([
            "--user",
            "show",
            SERVICE_NAME,
            "--property=LoadState,ActiveState,SubState,UnitFileState,MainPID",
            "--no-pager",
        ])
        .output();

    match out {
        Ok(output) if output.status.success() => {
            let raw = String::from_utf8_lossy(&output.stdout);
            parse_systemctl_show(&raw)
        }
        Ok(output) => {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
            ServiceStatus {
                supported: true,
                installed: false,
                active: false,
                enabled: false,
                state_label: "Unavailable".to_string(),
                detail: if err.is_empty() {
                    format!("systemctl exited with {}", output.status)
                } else {
                    err
                },
            }
        }
        Err(e) => ServiceStatus {
            supported: true,
            installed: false,
            active: false,
            enabled: false,
            state_label: "Unavailable".to_string(),
            detail: format!("failed to run systemctl: {e}"),
        },
    }
}

pub fn parse_systemctl_show(raw: &str) -> ServiceStatus {
    let mut load_state = "";
    let mut active_state = "";
    let mut sub_state = "";
    let mut unit_file_state = "";
    let mut main_pid = "";

    for line in raw.lines() {
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "LoadState" => load_state = v.trim(),
                "ActiveState" => active_state = v.trim(),
                "SubState" => sub_state = v.trim(),
                "UnitFileState" => unit_file_state = v.trim(),
                "MainPID" => main_pid = v.trim(),
                _ => {}
            }
        }
    }

    let installed = load_state == "loaded";
    let active = active_state == "active";
    let enabled = unit_file_state == "enabled" || unit_file_state == "enabled-runtime";

    let state_label = if !installed {
        "Not installed".to_string()
    } else if active {
        if sub_state.is_empty() {
            "Active".to_string()
        } else {
            format!("Active ({sub_state})")
        }
    } else if active_state == "failed" {
        "Failed".to_string()
    } else if active_state.is_empty() || active_state == "inactive" {
        "Inactive".to_string()
    } else {
        active_state.to_string()
    };

    let detail = if !installed {
        "Run `shenava-dict setup --install-service` or `./scripts/install-system.sh`".to_string()
    } else if active && !main_pid.is_empty() && main_pid != "0" {
        format!("PID {main_pid}")
    } else if !unit_file_state.is_empty() {
        format!("Unit {unit_file_state}")
    } else {
        "Systemd user unit loaded".to_string()
    };

    ServiceStatus {
        supported: true,
        installed,
        active,
        enabled,
        state_label,
        detail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_active_enabled_service() {
        let raw = "\
LoadState=loaded
ActiveState=active
SubState=running
UnitFileState=enabled
MainPID=4219
";
        let st = parse_systemctl_show(raw);
        assert!(st.supported);
        assert!(st.installed);
        assert!(st.active);
        assert!(st.enabled);
        assert_eq!(st.state_label, "Active (running)");
        assert_eq!(st.detail, "PID 4219");
    }

    #[test]
    fn parses_not_installed_service() {
        let raw = "\
LoadState=not-found
ActiveState=inactive
SubState=dead
UnitFileState=
MainPID=0
";
        let st = parse_systemctl_show(raw);
        assert!(!st.installed);
        assert!(!st.active);
        assert!(!st.enabled);
        assert_eq!(st.state_label, "Not installed");
    }

    #[test]
    fn parses_failed_disabled_service() {
        let raw = "\
LoadState=loaded
ActiveState=failed
SubState=failed
UnitFileState=disabled
MainPID=0
";
        let st = parse_systemctl_show(raw);
        assert!(st.installed);
        assert!(!st.active);
        assert!(!st.enabled);
        assert_eq!(st.state_label, "Failed");
        assert_eq!(st.detail, "Unit disabled");
    }
}
