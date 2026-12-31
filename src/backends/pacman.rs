use crate::backends::{SourceBackend, discover_xdg_dirs};
use crate::model::*;
use anyhow::Result;
use chrono::{DateTime, NaiveDateTime, TimeZone};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct PacmanBackend {
    pub local_db_dir: PathBuf,
    pub log_path: PathBuf,
}

impl Default for PacmanBackend {
    fn default() -> Self {
        Self {
            local_db_dir: PathBuf::from("/var/lib/pacman/local"),
            log_path: PathBuf::from("/var/log/pacman.log"),
        }
    }
}

impl PacmanBackend {
    fn detect_foreign_packages(&self) -> HashSet<String> {
        let mut foreign = HashSet::new();
        if let Ok(out) = Command::new("pacman").args(["-Qmq"]).output() {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        foreign.insert(trimmed.to_string());
                    }
                }
            }
        }
        foreign
    }

    fn parse_desc_file(path: &Path) -> Result<HashMap<String, Vec<String>>> {
        let content = fs::read_to_string(path)?;
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        let mut current_key: Option<String> = None;

        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('%') && trimmed.ends_with('%') && trimmed.len() > 2 {
                current_key = Some(trimmed[1..trimmed.len() - 1].to_string());
                map.entry(current_key.clone().unwrap()).or_default();
            } else if trimmed.is_empty() {
                continue;
            } else if let Some(ref key) = current_key {
                map.entry(key.clone()).or_default().push(trimmed.to_string());
            }
        }
        Ok(map)
    }

    fn parse_files_list(path: &Path) -> (Vec<BinaryEntry>, Vec<DependencyEntry>, bool) {
        let mut binaries = Vec::new();
        let mut data_deps = Vec::new();
        let mut seen_etc = HashSet::new();
        let mut has_desktop = false;

        let Ok(content) = fs::read_to_string(path) else {
            return (binaries, data_deps, false);
        };

        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed == "%FILES%" || trimmed.ends_with('/') {
                continue;
            }
            if trimmed.starts_with("usr/share/applications/") && trimmed.ends_with(".desktop") {
                has_desktop = true;
            }
            let abs = format!("/{}", trimmed.trim_start_matches('/'));

            // Collect executables in standard bin directories
            let is_bin = trimmed.starts_with("usr/bin/")
                || trimmed.starts_with("usr/sbin/")
                || trimmed.starts_with("bin/")
                || trimmed.starts_with("sbin/")
                || (trimmed.starts_with("opt/") && trimmed.contains("/bin/"));

            if is_bin {
                if let Some(bin_name) = Path::new(&abs).file_name().and_then(|s| s.to_str()) {
                    binaries.push(BinaryEntry {
                        path: abs.clone(),
                        bin_name: bin_name.to_string(),
                    });
                }
            }

            // Collect top-level /etc config paths owned by package
            if let Some(rest) = trimmed.strip_prefix("etc/") {
                let top = rest.split('/').next().unwrap_or(rest);
                let cfg_path = format!("/etc/{}", top);
                if seen_etc.insert(cfg_path.clone()) {
                    data_deps.push(DependencyEntry {
                        dep_name: cfg_path,
                        dep_kind: DepKind::ConfigDir,
                        version_constraint: None,
                    });
                }
            }
        }

        (binaries, data_deps, has_desktop)
    }

    fn parse_dep_spec(raw: &str) -> (String, Option<String>) {
        for op in [">=", "<=", "=", ">", "<"] {
            if let Some(idx) = raw.find(op) {
                let name = raw[..idx].trim().to_string();
                let constraint = raw[idx..].trim().to_string();
                return (name, Some(constraint));
            }
        }
        (raw.trim().to_string(), None)
    }
}

pub fn parse_pacman_log_timestamp(raw: &str) -> Option<i64> {
    // Modern pacman ISO-8601 format: 2026-12-30T08:19:20+0700
    if let Ok(dt) = DateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S%z") {
        return Some(dt.timestamp());
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        return Some(dt.timestamp());
    }
    // Legacy pacman format: 2019-05-01 12:34
    if let Ok(ndt) = NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M") {
        if let Some(local) = chrono::Local.from_local_datetime(&ndt).earliest() {
            return Some(local.timestamp());
        }
        return Some(ndt.and_utc().timestamp());
    }
    if let Ok(ndt) = NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S") {
        if let Some(local) = chrono::Local.from_local_datetime(&ndt).earliest() {
            return Some(local.timestamp());
        }
        return Some(ndt.and_utc().timestamp());
    }
    None
}

pub fn parse_pacman_log_line(
    line: &str,
    foreign_pkgs: &HashSet<String>,
) -> Option<HistoricalEvent> {
    if !line.starts_with('[') {
        return None;
    }
    let ts_end = line.find(']')?;
    let ts_raw = &line[1..ts_end];
    let timestamp = parse_pacman_log_timestamp(ts_raw)?;

    let rest = line[ts_end + 1..].trim_start();
    let after_tag = rest.strip_prefix("[ALPM] ")?;

    let (action, payload) = after_tag.split_once(' ')?;
    let event_type = match action {
        "installed" => EventType::Installed,
        "upgraded" => EventType::Upgraded,
        "downgraded" => EventType::Downgraded,
        "reinstalled" => EventType::Reinstalled,
        "removed" => EventType::Removed,
        _ => return None,
    };

    let open_paren = payload.find(" (")?;
    let close_paren = payload.rfind(')')?;
    if close_paren <= open_paren + 2 {
        return None;
    }
    let pkg_name = payload[..open_paren].trim().to_string();
    let ver_part = payload[open_paren + 2..close_paren].trim();

    let (from_version, to_version) = match event_type {
        EventType::Installed | EventType::Reinstalled => (None, Some(ver_part.to_string())),
        EventType::Removed => (Some(ver_part.to_string()), None),
        EventType::Upgraded | EventType::Downgraded => {
            if let Some((from, to)) = ver_part.split_once(" -> ") {
                (Some(from.trim().to_string()), Some(to.trim().to_string()))
            } else {
                (None, Some(ver_part.to_string()))
            }
        }
        _ => (None, Some(ver_part.to_string())),
    };

    let source = if foreign_pkgs.contains(&pkg_name) {
        SourceKind::Aur
    } else {
        SourceKind::Pacman
    };

    Some(HistoricalEvent {
        software_id: make_software_id(source, &pkg_name),
        name: pkg_name,
        source,
        event_type,
        from_version,
        to_version,
        timestamp,
        source_detail: "pacman.log".to_string(),
    })
}

impl SourceBackend for PacmanBackend {
    fn name(&self) -> &'static str {
        "pacman"
    }

    fn managed_sources(&self) -> &'static [SourceKind] {
        &[SourceKind::Pacman, SourceKind::Aur]
    }

    fn is_available(&self) -> bool {
        self.local_db_dir.is_dir()
    }

    fn scan_installed(&self) -> Result<Vec<ScannedSoftware>> {
        if !self.is_available() {
            return Ok(Vec::new());
        }

        let foreign = self.detect_foreign_packages();
        let mut results = Vec::new();

        for entry in fs::read_dir(&self.local_db_dir)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let desc_path = path.join("desc");
            if !desc_path.is_file() {
                continue;
            }
            let Ok(fields) = Self::parse_desc_file(&desc_path) else {
                continue;
            };
            let Some(name) = fields.get("NAME").and_then(|v| v.first()).cloned() else {
                continue;
            };
            let version = fields.get("VERSION").and_then(|v| v.first()).cloned();
            let description = fields.get("DESC").and_then(|v| v.first()).cloned();
            let url = fields.get("URL").and_then(|v| v.first()).cloned();
            let size_bytes = fields
                .get("SIZE")
                .and_then(|v| v.first())
                .and_then(|s| s.parse::<i64>().ok());
            let installed_at = fields
                .get("INSTALLDATE")
                .and_then(|v| v.first())
                .and_then(|s| s.parse::<i64>().ok());
            let reason = match fields
                .get("REASON")
                .and_then(|v| v.first())
                .map(|s| s.as_str())
            {
                Some("1") => InstallReason::Dependency,
                _ => InstallReason::Explicit,
            };

            let source = if foreign.contains(&name) {
                SourceKind::Aur
            } else {
                SourceKind::Pacman
            };

            let mut dependencies = Vec::new();
            if let Some(deps) = fields.get("DEPENDS") {
                for raw in deps {
                    let (dep_name, constraint) = Self::parse_dep_spec(raw);
                    if !dep_name.is_empty() {
                        dependencies.push(DependencyEntry {
                            dep_name,
                            dep_kind: DepKind::Runtime,
                            version_constraint: constraint,
                        });
                    }
                }
            }
            if let Some(optdeps) = fields.get("OPTDEPENDS") {
                for raw in optdeps {
                    let dep_part = raw.split(':').next().unwrap_or(raw).trim();
                    let (dep_name, constraint) = Self::parse_dep_spec(dep_part);
                    if !dep_name.is_empty() {
                        dependencies.push(DependencyEntry {
                            dep_name,
                            dep_kind: DepKind::Optional,
                            version_constraint: constraint,
                        });
                    }
                }
            }

            let files_path = path.join("files");
            let (binaries, mut data_deps, has_desktop) = Self::parse_files_list(&files_path);
            dependencies.append(&mut data_deps);

            // For explicitly installed packages, also detect user XDG config/data dirs
            if reason == InstallReason::Explicit {
                dependencies.extend(discover_xdg_dirs(&name));
            }

            let groups = fields.get("GROUPS").cloned().unwrap_or_default();
            let category = classify_category(
                &name,
                source,
                reason,
                description.as_deref(),
                &groups,
                has_desktop,
                !binaries.is_empty(),
            );

            let install_path = binaries.first().map(|b| b.path.clone());

            results.push(ScannedSoftware {
                id: make_software_id(source, &name),
                name,
                source,
                category,
                install_reason: reason,
                version,
                description,
                url,
                size_bytes,
                install_path,
                installed_at,
                content_hash: None,
                dependencies,
                binaries,
            });
        }

        Ok(results)
    }

    fn read_history(&self) -> Result<Vec<HistoricalEvent>> {
        if !self.log_path.is_file() {
            return Ok(Vec::new());
        }
        let foreign = self.detect_foreign_packages();
        let content = fs::read_to_string(&self.log_path)?;
        let mut events = Vec::new();
        for line in content.lines() {
            if let Some(ev) = parse_pacman_log_line(line, &foreign) {
                events.push(ev);
            }
        }
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modern_pacman_log_events() {
        let mut foreign = HashSet::new();
        foreign.insert("yay".to_string());

        let up = parse_pacman_log_line(
            "[2026-12-30T08:19:20+0700] [ALPM] upgraded zsh (5.9.3-1 -> 5.9.3-2)",
            &foreign,
        )
        .unwrap();
        assert_eq!(up.name, "zsh");
        assert_eq!(up.source, SourceKind::Pacman);
        assert_eq!(up.event_type, EventType::Upgraded);
        assert_eq!(up.from_version.as_deref(), Some("5.9.3-1"));
        assert_eq!(up.to_version.as_deref(), Some("5.9.3-2"));

        let ins = parse_pacman_log_line(
            "[2026-12-30T08:23:57+0700] [ALPM] installed yay (12.4.2-1)",
            &foreign,
        )
        .unwrap();
        assert_eq!(ins.source, SourceKind::Aur);
        assert_eq!(ins.software_id, "aur:yay");
        assert_eq!(ins.event_type, EventType::Installed);
        assert_eq!(ins.to_version.as_deref(), Some("12.4.2-1"));

        let rem = parse_pacman_log_line(
            "[2026-12-30T08:25:00+0700] [ALPM] removed htop (3.3.0-1)",
            &foreign,
        )
        .unwrap();
        assert_eq!(rem.event_type, EventType::Removed);
        assert_eq!(rem.from_version.as_deref(), Some("3.3.0-1"));
        assert_eq!(rem.to_version, None);
    }
}
