use crate::backends::{SourceBackend, discover_xdg_dirs};
use crate::model::*;
use anyhow::Result;
use rusqlite::{Connection, OpenFlags};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Fedora / RHEL (`dnf5` / `dnf4` + `rpm`) backend.
/// Reads installed packages, dependencies, and binary/desktop files from `rpm`,
/// explicit install status from `dnf repoquery --userinstalled`, and historical
/// transactions from DNF5 or DNF4 SQLite history databases.
pub struct DnfBackend {
    pub dnf5_history_db: PathBuf,
    pub dnf4_history_db: PathBuf,
}

impl Default for DnfBackend {
    fn default() -> Self {
        Self {
            dnf5_history_db: PathBuf::from("/usr/lib/sysimage/libdnf5/transaction_history.sqlite"),
            dnf4_history_db: PathBuf::from("/var/lib/dnf/history.sqlite"),
        }
    }
}

impl DnfBackend {
    fn detect_user_installed(&self) -> HashSet<String> {
        let mut explicit = HashSet::new();
        for cmd in ["dnf5", "dnf"] {
            if let Ok(out) = Command::new(cmd)
                .args(["repoquery", "--userinstalled", "--qf", "%{name}\n"])
                .output()
            {
                if out.status.success() {
                    let text = String::from_utf8_lossy(&out.stdout);
                    for line in text.lines() {
                        let name = line.trim();
                        if !name.is_empty() {
                            explicit.insert(name.to_string());
                        }
                    }
                    if !explicit.is_empty() {
                        return explicit;
                    }
                }
            }
        }
        explicit
    }

    fn collect_rpm_files() -> HashMap<String, (Vec<BinaryEntry>, Vec<DependencyEntry>, bool)> {
        let mut map: HashMap<String, (Vec<BinaryEntry>, Vec<DependencyEntry>, bool)> =
            HashMap::new();
        let Ok(out) = Command::new("rpm")
            .args(["-qa", "--qf", "[%{NAME}\t%{FILENAMES}\n]"])
            .output()
        else {
            return map;
        };
        if !out.status.success() {
            return map;
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut seen_etc: HashMap<String, HashSet<String>> = HashMap::new();

        for line in stdout.lines() {
            let Some((pkg, file_path)) = line.split_once('\t') else {
                continue;
            };
            let p = file_path.trim();
            if p.is_empty() {
                continue;
            }
            let entry = map
                .entry(pkg.to_string())
                .or_insert_with(|| (Vec::new(), Vec::new(), false));

            if p.starts_with("/usr/share/applications/") && p.ends_with(".desktop") {
                entry.2 = true;
            }

            let is_bin = p.starts_with("/usr/bin/")
                || p.starts_with("/usr/sbin/")
                || p.starts_with("/bin/")
                || p.starts_with("/sbin/")
                || (p.starts_with("/opt/") && p.contains("/bin/"));
            if is_bin {
                if let Some(bin_name) = Path::new(p).file_name().and_then(|s| s.to_str()) {
                    if !bin_name.is_empty() {
                        entry.0.push(BinaryEntry {
                            path: p.to_string(),
                            bin_name: bin_name.to_string(),
                        });
                    }
                }
            }

            if let Some(rest) = p.strip_prefix("/etc/") {
                let top = rest.split('/').next().unwrap_or(rest);
                if !top.is_empty() {
                    let cfg_path = format!("/etc/{top}");
                    if seen_etc
                        .entry(pkg.to_string())
                        .or_default()
                        .insert(cfg_path.clone())
                    {
                        entry.1.push(DependencyEntry {
                            dep_name: cfg_path,
                            dep_kind: DepKind::ConfigDir,
                            version_constraint: None,
                        });
                    }
                }
            }
        }
        map
    }

    fn collect_rpm_requires() -> HashMap<String, Vec<DependencyEntry>> {
        let mut map: HashMap<String, Vec<DependencyEntry>> = HashMap::new();
        let Ok(out) = Command::new("rpm")
            .args(["-qa", "--qf", "[%{NAME}\t%{REQUIRENAME}\n]"])
            .output()
        else {
            return map;
        };
        if !out.status.success() {
            return map;
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut seen: HashMap<String, HashSet<String>> = HashMap::new();

        for line in stdout.lines() {
            let Some((pkg, req)) = line.split_once('\t') else {
                continue;
            };
            let r = req.trim();
            if r.is_empty() || r.starts_with("rpmlib(") || r.starts_with('/') {
                continue;
            }
            let kind = if r.contains(".so") {
                DepKind::SharedLib
            } else {
                DepKind::Runtime
            };
            let clean = r.split('(').next().unwrap_or(r).trim().to_string();
            if clean.is_empty() {
                continue;
            }
            if seen
                .entry(pkg.to_string())
                .or_default()
                .insert(clean.clone())
            {
                map.entry(pkg.to_string()).or_default().push(DependencyEntry {
                    dep_name: clean,
                    dep_kind: kind,
                    version_constraint: None,
                });
            }
        }
        map
    }

    /// Reads historical transactions from a DNF5 (`transaction_history.sqlite`)
    /// or DNF4 (`history.sqlite`) SQLite database.
    pub fn read_dnf_sqlite_history(path: &Path) -> Result<Vec<HistoricalEvent>> {
        if !path.is_file() {
            return Ok(Vec::new());
        }
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;

        // Inspect schema to distinguish DNF5 (`trans_item` + `rpm` + `pkg_name`) vs DNF4 (`trans_item` + `rpm`)
        let has_pkg_name_table: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='pkg_name'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            > 0;

        let mut events = Vec::new();
        if has_pkg_name_table {
            // DNF5 schema: trans (id, dt_end), trans_item (trans_id, item_id, action), rpm (item_id, name_id, version, release), pkg_name (id, name)
            let mut stmt = conn.prepare(
                "SELECT pn.name, r.version || '-' || r.release, ti.action, COALESCE(t.dt_end, t.dt_begin, 0)
                 FROM trans_item ti
                 JOIN trans t ON t.id = ti.trans_id
                 JOIN rpm r ON r.item_id = ti.item_id
                 JOIN pkg_name pn ON pn.id = r.name_id
                 ORDER BY t.id ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })?;
            for row in rows.flatten() {
                if let Some(ev) = map_dnf_action(&row.0, &row.1, row.2, row.3, "dnf5-history") {
                    events.push(ev);
                }
            }
        } else {
            // DNF4 schema: trans (id, dt_end), trans_item (trans_id, item_id, action), rpm (item_id, name, version, release)
            let has_rpm_table: bool = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='rpm'",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap_or(0)
                > 0;
            if has_rpm_table {
                let mut stmt = conn.prepare(
                    "SELECT r.name, r.version || '-' || r.release, ti.action, COALESCE(t.dt_end, t.dt_begin, 0)
                     FROM trans_item ti
                     JOIN trans t ON t.id = ti.trans_id
                     JOIN rpm r ON r.item_id = ti.item_id
                     ORDER BY t.id ASC",
                )?;
                let rows = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                })?;
                for row in rows.flatten() {
                    if let Some(ev) = map_dnf_action(&row.0, &row.1, row.2, row.3, "dnf4-history") {
                        events.push(ev);
                    }
                }
            }
        }

        Ok(events)
    }
}

/// Maps libdnf transaction item action codes to `EventType`.
/// Action codes: 1=Install, 2=Downgrade, 3=Downgraded, 4=Obsolete, 5=Obsoleted,
/// 6=Upgrade, 7=Upgraded, 8=Remove, 9=Reinstall, 10=Reinstalled.
fn map_dnf_action(
    name: &str,
    version: &str,
    action: i64,
    timestamp: i64,
    detail: &str,
) -> Option<HistoricalEvent> {
    let (event_type, from_v, to_v) = match action {
        1 => (EventType::Installed, None, Some(version.to_string())),
        2 => (EventType::Downgraded, None, Some(version.to_string())),
        6 => (EventType::Upgraded, None, Some(version.to_string())),
        8 => (EventType::Removed, Some(version.to_string()), None),
        9 => (EventType::Reinstalled, None, Some(version.to_string())),
        _ => return None,
    };

    Some(HistoricalEvent {
        software_id: make_software_id(SourceKind::Dnf, name),
        name: name.to_string(),
        source: SourceKind::Dnf,
        event_type,
        from_version: from_v,
        to_version: to_v,
        timestamp,
        source_detail: detail.to_string(),
    })
}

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
            && (Command::new("dnf")
                .arg("--version")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
                || Command::new("dnf5")
                    .arg("--version")
                    .output()
                    .map(|o| o.status.success())
                    .unwrap_or(false))
    }

    fn scan_installed(&self) -> Result<Vec<ScannedSoftware>> {
        if !self.is_available() {
            return Ok(Vec::new());
        }

        let explicit_set = self.detect_user_installed();
        let mut files_map = Self::collect_rpm_files();
        let mut req_map = Self::collect_rpm_requires();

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

            let install_reason = if explicit_set.is_empty() {
                InstallReason::Unknown
            } else if explicit_set.contains(name) {
                InstallReason::Explicit
            } else {
                InstallReason::Dependency
            };

            let (binaries, mut data_deps, has_desktop) =
                files_map.remove(name).unwrap_or_default();
            let mut dependencies = req_map.remove(name).unwrap_or_default();
            dependencies.append(&mut data_deps);
            if install_reason == InstallReason::Explicit {
                dependencies.extend(discover_xdg_dirs(name));
            }

            let category = classify_category(
                name,
                SourceKind::Dnf,
                install_reason,
                description.as_deref(),
                &[],
                has_desktop,
                !binaries.is_empty(),
            );
            let install_path = binaries.first().map(|b| b.path.clone());

            out.push(ScannedSoftware {
                id: make_software_id(SourceKind::Dnf, name),
                name: name.to_string(),
                source: SourceKind::Dnf,
                category,
                install_reason,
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
        Ok(out)
    }

    fn read_history(&self) -> Result<Vec<HistoricalEvent>> {
        if self.dnf5_history_db.is_file() {
            if let Ok(events) = Self::read_dnf_sqlite_history(&self.dnf5_history_db) {
                if !events.is_empty() {
                    return Ok(events);
                }
            }
        }
        if self.dnf4_history_db.is_file() {
            return Self::read_dnf_sqlite_history(&self.dnf4_history_db);
        }
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn parses_dnf5_sqlite_history_database() {
        let tmp = TempDir::new().unwrap();
        let db_path = tmp.path().join("transaction_history.sqlite");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE trans (id INTEGER PRIMARY KEY, dt_begin INTEGER, dt_end INTEGER);
             CREATE TABLE pkg_name (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE rpm (item_id INTEGER PRIMARY KEY, name_id INTEGER, version TEXT, release TEXT);
             CREATE TABLE trans_item (trans_id INTEGER, item_id INTEGER, action INTEGER);
             INSERT INTO trans VALUES (1, 1700000000, 1700000010);
             INSERT INTO trans VALUES (2, 1701000000, 1701000015);
             INSERT INTO pkg_name VALUES (1, 'ripgrep');
             INSERT INTO rpm VALUES (10, 1, '14.0.0', '1.fc41');
             INSERT INTO rpm VALUES (11, 1, '14.1.0', '1.fc41');
             INSERT INTO trans_item VALUES (1, 10, 1);
             INSERT INTO trans_item VALUES (2, 11, 6);",
        )
        .unwrap();

        let events = DnfBackend::read_dnf_sqlite_history(&db_path).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].name, "ripgrep");
        assert_eq!(events[0].event_type, EventType::Installed);
        assert_eq!(events[0].to_version.as_deref(), Some("14.0.0-1.fc41"));
        assert_eq!(events[1].event_type, EventType::Upgraded);
        assert_eq!(events[1].to_version.as_deref(), Some("14.1.0-1.fc41"));
    }
}
