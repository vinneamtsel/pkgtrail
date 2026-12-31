use crate::backends::SourceBackend;
use crate::model::*;
use anyhow::Result;
use std::process::Command;

/// Fedora / RHEL (`dnf` + `rpm`) backend.
pub struct DnfBackend;

impl SourceBackend for DnfBackend {
    fn name(&self) -> &'static str {
        "dnf"
    }

    fn managed_sources(&self) -> &'static [SourceKind] {
        &[SourceKind::Dnf]
    }

    fn is_available(&self) -> bool {
        Command::new("rpm")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
            && Command::new("dnf")
                .arg("--version")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
    }

    fn scan_installed(&self) -> Result<Vec<ScannedSoftware>> {
        if !self.is_available() {
            return Ok(Vec::new());
        }

        let output = Command::new("rpm")
            .args([
                "-qa",
                "--qf",
                "%{NAME}\t%{VERSION}-%{RELEASE}\t%{INSTALLTIME}\t%{SIZE}\t%{URL}\t%{SUMMARY}\n",
            ])
            .output()?;
        if !output.status.success() {
            return Ok(Vec::new());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut out = Vec::new();
        for line in stdout.lines() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 4 {
                continue;
            }
            let name = cols[0].trim();
            if name.is_empty() {
                continue;
            }
            let version = Some(cols[1].trim().to_string());
            let installed_at = cols[2].trim().parse::<i64>().ok();
            let size_bytes = cols[3].trim().parse::<i64>().ok();
            let url = cols
                .get(4)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && *s != "(none)")
                .map(ToString::to_string);
            let description = cols
                .get(5)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);

            let category = classify_category(
                name,
                SourceKind::Dnf,
                InstallReason::Unknown,
                description.as_deref(),
                &[],
                false,
                false,
            );

            out.push(ScannedSoftware {
                id: make_software_id(SourceKind::Dnf, name),
                name: name.to_string(),
                source: SourceKind::Dnf,
                category,
                install_reason: InstallReason::Unknown,
                version,
                description,
                url,
                size_bytes,
                install_path: None,
                installed_at,
                content_hash: None,
                dependencies: Vec::new(),
                binaries: Vec::new(),
            });
        }
        Ok(out)
    }

    fn read_history(&self) -> Result<Vec<HistoricalEvent>> {
        // Future enhancement: parse dnf5 / dnf4 sqlite history database directly.
        Ok(Vec::new())
    }
}
