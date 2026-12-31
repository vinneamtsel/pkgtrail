use crate::backends::{SourceBackend, discover_xdg_dirs};
use crate::model::*;
use anyhow::Result;
use chrono::{NaiveDateTime, TimeZone};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Debian / Ubuntu (`dpkg` + `apt`) backend.
/// Reads `/var/lib/dpkg/status`, `/var/lib/dpkg/info/*.list`,
/// `/var/lib/apt/extended_states`, and `/var/log/dpkg.log`.
pub struct AptBackend {
    pub status_path: PathBuf,
    pub info_dir: PathBuf,
    pub extended_states_path: PathBuf,
    pub log_path: PathBuf,
}

impl Default for AptBackend {
    fn default() -> Self {
        Self {
            status_path: PathBuf::from("/var/lib/dpkg/status"),
            info_dir: PathBuf::from("/var/lib/dpkg/info"),
            extended_states_path: PathBuf::from("/var/lib/apt/extended_states"),
            log_path: PathBuf::from("/var/log/dpkg.log"),
        }
    }
}

impl AptBackend {
    fn read_auto_installed(&self) -> HashSet<String> {
        let mut auto_pkgs = HashSet::new();
        let Ok(content) = fs::read_to_string(&self.extended_states_path) else {
            return auto_pkgs;
        };
        for block in content.split("\n\n") {
            let mut pkg = None;
            let mut is_auto = false;
            for line in block.lines() {
                if let Some(p) = line.strip_prefix("Package:") {
                    pkg = Some(p.trim().to_string());
                } else if let Some(a) = line.strip_prefix("Auto-Installed:") {
                    is_auto = a.trim() == "1";
                }
            }
            if is_auto {
                if let Some(p) = pkg {
                    auto_pkgs.insert(p);
                }
            }
        }
        auto_pkgs
    }

    fn find_list_file(&self, pkg_name: &str, arch: Option<&str>) -> Option<PathBuf> {
        let direct = self.info_dir.join(format!("{pkg_name}.list"));
        if direct.is_file() {
            return Some(direct);
        }
        if let Some(a) = arch {
            let arch_list = self.info_dir.join(format!("{pkg_name}:{a}.list"));
            if arch_list.is_file() {
                return Some(arch_list);
            }
        }
        None
    }

    fn parse_dpkg_list(path: &Path) -> (Vec<BinaryEntry>, Vec<DependencyEntry>, bool) {
        let mut binaries = Vec::new();
        let mut data_deps = Vec::new();
        let mut seen_etc = HashSet::new();
        let mut has_desktop = false;

        let Ok(content) = fs::read_to_string(path) else {
            return (binaries, data_deps, false);
        };

        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed == "/." {
                continue;
            }
            if trimmed.starts_with("/usr/share/applications/") && trimmed.ends_with(".desktop") {
                has_desktop = true;
            }
            let is_bin = trimmed.starts_with("/usr/bin/")
                || trimmed.starts_with("/usr/sbin/")
                || trimmed.starts_with("/bin/")
                || trimmed.starts_with("/sbin/")
                || (trimmed.starts_with("/opt/") && trimmed.contains("/bin/"));
            if is_bin {
                if let Some(bin_name) = Path::new(trimmed).file_name().and_then(|s| s.to_str()) {
                    if !bin_name.is_empty() {
                        binaries.push(BinaryEntry {
                            path: trimmed.to_string(),
                            bin_name: bin_name.to_string(),
                        });
                    }
                }
            }
            if let Some(rest) = trimmed.strip_prefix("/etc/") {
                let top = rest.split('/').next().unwrap_or(rest);
                if !top.is_empty() {
                    let cfg_path = format!("/etc/{top}");
                    if seen_etc.insert(cfg_path.clone()) {
                        data_deps.push(DependencyEntry {
                            dep_name: cfg_path,
                            dep_kind: DepKind::ConfigDir,
                            version_constraint: None,
                        });
                    }
                }
            }
        }

        (binaries, data_deps, has_desktop)
    }

    fn parse_dep_spec(raw: &str) -> (String, Option<String>) {
        let primary = raw.split('|').next().unwrap_or("").trim();
        if let Some(open) = primary.find('(') {
            let name = primary[..open].trim().split(':').next().unwrap_or("").trim();
            let constraint = primary[open + 1..].trim_end_matches(')').trim();
            return (
                name.to_string(),
                if constraint.is_empty() {
                    None
                } else {
                    Some(constraint.to_string())
                },
            );
        }
        let name = primary.split(':').next().unwrap_or(primary).trim();
        (name.to_string(), None)
    }
}

pub fn parse_dpkg_log_line(line: &str) -> Option<HistoricalEvent> {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() < 5 {
        return None;
    }
    let dt_str = format!("{} {}", parts[0], parts[1]);
    let timestamp = NaiveDateTime::parse_from_str(&dt_str, "%Y-%m-%d %H:%M:%S")
        .ok()
        .and_then(|ndt| chrono::Local.from_local_datetime(&ndt).earliest())
        .map(|d| d.timestamp())?;

    let action = parts[2];
    let pkg_raw = parts[3];
    let pkg_name = pkg_raw.split(':').next().unwrap_or(pkg_raw).to_string();

    let (event_type, from_v, to_v) = match action {
        "install" => (
            EventType::Installed,
            None,
            parts.get(5).filter(|&&s| s != "<none>").map(|s| s.to_string()),
        ),
        "upgrade" => (
            EventType::Upgraded,
            parts.get(4).filter(|&&s| s != "<none>").map(|s| s.to_string()),
            parts.get(5).filter(|&&s| s != "<none>").map(|s| s.to_string()),
        ),
        "remove" | "purge" => (
            EventType::Removed,
            parts.get(4).filter(|&&s| s != "<none>").map(|s| s.to_string()),
            None,
        ),
        _ => return None,
    };

    Some(HistoricalEvent {
        software_id: make_software_id(SourceKind::Apt, &pkg_name),
        name: pkg_name,
        source: SourceKind::Apt,
        event_type,
        from_version: from_v,
        to_version: to_v,
        timestamp,
        source_detail: "dpkg.log".to_string(),
    })
}

impl SourceBackend for AptBackend {
    fn name(&self) -> &'static str {
        "apt"
    }

    fn managed_sources(&self) -> &'static [SourceKind] {
        &[SourceKind::Apt]
    }

    fn is_available(&self) -> bool {
        self.status_path.is_file()
    }

    fn scan_installed(&self) -> Result<Vec<ScannedSoftware>> {
        if !self.is_available() {
            return Ok(Vec::new());
        }
        let auto_pkgs = self.read_auto_installed();
        let content = fs::read_to_string(&self.status_path)?;
        let mut results = Vec::new();

        for block in content.split("\n\n") {
            let mut name = None;
            let mut arch = None;
            let mut status = None;
            let mut version = None;
            let mut desc = None;
            let mut url = None;
            let mut section = None;
            let mut size_kb = None;
            let mut deps = Vec::new();

            for line in block.lines() {
                if let Some(v) = line.strip_prefix("Package:") {
                    name = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("Architecture:") {
                    arch = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("Status:") {
                    status = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("Version:") {
                    version = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("Description:") {
                    desc = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("Homepage:") {
                    url = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("Section:") {
                    section = Some(v.trim().to_string());
                } else if let Some(v) = line.strip_prefix("Installed-Size:") {
                    size_kb = v.trim().parse::<i64>().ok();
                } else if let Some(v) = line.strip_prefix("Depends:") {
                    for dep_item in v.split(',') {
                        let (dep_name, constraint) = Self::parse_dep_spec(dep_item);
                        if !dep_name.is_empty() {
                            deps.push(DependencyEntry {
                                dep_name,
                                dep_kind: DepKind::Runtime,
                                version_constraint: constraint,
                            });
                        }
                    }
                } else if let Some(v) = line.strip_prefix("Recommends:") {
                    for dep_item in v.split(',') {
                        let (dep_name, constraint) = Self::parse_dep_spec(dep_item);
                        if !dep_name.is_empty() {
                            deps.push(DependencyEntry {
                                dep_name,
                                dep_kind: DepKind::Optional,
                                version_constraint: constraint,
                            });
                        }
                    }
                }
            }

            if !status
                .as_deref()
                .map(|s| s.contains("install ok installed"))
                .unwrap_or(false)
            {
                continue;
            }
            let Some(pkg_name) = name else {
                continue;
            };
            let reason = if auto_pkgs.contains(&pkg_name) {
                InstallReason::Dependency
            } else {
                InstallReason::Explicit
            };

            let (binaries, mut data_deps, has_desktop) = self
                .find_list_file(&pkg_name, arch.as_deref())
                .map(|p| Self::parse_dpkg_list(&p))
                .unwrap_or_default();
            deps.append(&mut data_deps);

            if reason == InstallReason::Explicit {
                deps.extend(discover_xdg_dirs(&pkg_name));
            }

            let groups: Vec<String> = section.into_iter().collect();
            let category = classify_category(
                &pkg_name,
                SourceKind::Apt,
                reason,
                desc.as_deref(),
                &groups,
                has_desktop,
                !binaries.is_empty(),
            );

            let install_path = binaries.first().map(|b| b.path.clone());

            results.push(ScannedSoftware {
                id: make_software_id(SourceKind::Apt, &pkg_name),
                name: pkg_name,
                source: SourceKind::Apt,
                category,
                install_reason: reason,
                version,
                description: desc,
                url,
                size_bytes: size_kb.map(|k| k * 1024),
                install_path,
                installed_at: None,
                content_hash: None,
                dependencies: deps,
                binaries,
            });
        }

        Ok(results)
    }

    fn read_history(&self) -> Result<Vec<HistoricalEvent>> {
        if !self.log_path.is_file() {
            return Ok(Vec::new());
        }
        let content = fs::read_to_string(&self.log_path)?;
        Ok(content.lines().filter_map(parse_dpkg_log_line).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn scans_dpkg_status_list_extended_states_and_history() {
        let tmp = TempDir::new().unwrap();
        let status = tmp.path().join("status");
        let ext = tmp.path().join("extended_states");
        let info = tmp.path().join("info");
        let log = tmp.path().join("dpkg.log");
        fs::create_dir_all(&info).unwrap();

        fs::write(
            &status,
            "Package: firefox\nStatus: install ok installed\nArchitecture: amd64\nInstalled-Size: 250000\nVersion: 132.0-1\nDepends: libc6 (>= 2.38), libgtk-3-0\nDescription: Safe and easy web browser\n\nPackage: libgtk-3-0\nStatus: install ok installed\nArchitecture: amd64\nInstalled-Size: 12000\nVersion: 3.24.41-1\nDescription: GTK graphical user interface library\n",
        )
        .unwrap();

        fs::write(&ext, "Package: libgtk-3-0\nAuto-Installed: 1\n").unwrap();
        fs::write(
            info.join("firefox:amd64.list"),
            "/.\n/usr/bin/firefox\n/usr/share/applications/firefox.desktop\n/etc/firefox/syspref.js\n",
        )
        .unwrap();
        fs::write(
            &log,
            "2026-10-01 10:00:00 install firefox:amd64 <none> 131.0-1\n2026-11-01 11:30:00 upgrade firefox:amd64 131.0-1 132.0-1\n2026-11-05 12:00:00 remove htop:amd64 3.3.0-1 <none>\n",
        )
        .unwrap();

        let backend = AptBackend {
            status_path: status,
            info_dir: info,
            extended_states_path: ext,
            log_path: log,
        };

        let items = backend.scan_installed().unwrap();
        assert_eq!(items.len(), 2);

        let ff = items.iter().find(|i| i.name == "firefox").unwrap();
        assert_eq!(ff.install_reason, InstallReason::Explicit);
        assert_eq!(ff.category, Category::Apps);
        assert_eq!(ff.binaries.len(), 1);
        assert_eq!(ff.binaries[0].path, "/usr/bin/firefox");
        assert!(ff.dependencies.iter().any(|d| d.dep_name == "libc6" && d.version_constraint.as_deref() == Some(">= 2.38")));
        assert!(ff.dependencies.iter().any(|d| d.dep_name == "/etc/firefox" && d.dep_kind == DepKind::ConfigDir));

        let gtk = items.iter().find(|i| i.name == "libgtk-3-0").unwrap();
        assert_eq!(gtk.install_reason, InstallReason::Dependency);
        assert_eq!(gtk.category, Category::Libraries);

        let hist = backend.read_history().unwrap();
        assert_eq!(hist.len(), 3);
        assert_eq!(hist[0].event_type, EventType::Installed);
        assert_eq!(hist[1].event_type, EventType::Upgraded);
        assert_eq!(hist[1].from_version.as_deref(), Some("131.0-1"));
        assert_eq!(hist[1].to_version.as_deref(), Some("132.0-1"));
        assert_eq!(hist[2].event_type, EventType::Removed);
    }
}
