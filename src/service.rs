use anyhow::{Context, Result};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

pub fn unit_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from(".config"))
        .join("systemd/user/pkgtrail.service")
}

pub fn install_service(interval_ms: u64) -> Result<PathBuf> {
    let exe = std::env::current_exe().context("failed to determine pkgtrail binary path")?;
    let unit = unit_path();
    if let Some(parent) = unit.parent() {
        fs::create_dir_all(parent)?;
    }

    let content = format!(
        r#"[Unit]
Description=pkgtrail user-space software history & usage tracker
After=default.target

[Service]
Type=simple
ExecStart={} daemon --interval {}
Restart=on-failure
RestartSec=5
Nice=15

[Install]
WantedBy=default.target
"#,
        exe.display(),
        interval_ms
    );

    fs::write(&unit, content)
        .with_context(|| format!("failed to write systemd unit at {}", unit.display()))?;

    let _ = Command::new("systemctl")
        .args(["--user", "daemon-reload"])
        .status();
    let _ = Command::new("systemctl")
        .args(["--user", "enable", "--now", "pkgtrail.service"])
        .status();

    Ok(unit)
}

pub fn uninstall_service() -> Result<()> {
    let _ = Command::new("systemctl")
        .args(["--user", "disable", "--now", "pkgtrail.service"])
        .status();
    let unit = unit_path();
    if unit.exists() {
        fs::remove_file(&unit)?;
    }
    let _ = Command::new("systemctl")
        .args(["--user", "daemon-reload"])
        .status();
    Ok(())
}

pub fn service_status() -> Result<String> {
    let out = Command::new("systemctl")
        .args(["--user", "status", "--no-pager", "pkgtrail.service"])
        .output();
    match out {
        Ok(o) => {
            let stdout = String::from_utf8_lossy(&o.stdout);
            let stderr = String::from_utf8_lossy(&o.stderr);
            if !stdout.trim().is_empty() {
                Ok(stdout.to_string())
            } else {
                Ok(stderr.to_string())
            }
        }
        Err(e) => Ok(format!("systemctl not available: {e}")),
    }
}
