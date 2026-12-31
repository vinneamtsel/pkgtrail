use crate::backends::{SourceBackend, build_backends};
use crate::config::Config;
use crate::db::Database;
use crate::model::*;
use anyhow::Result;
use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Default, Clone)]
pub struct SyncReport {
    pub backends_run: Vec<String>,
    pub scanned_installed: usize,
    pub newly_tracked: usize,
    pub updated_entries: usize,
    pub marked_removed: usize,
    pub events_added: usize,
    pub snapshot_created: Option<i64>,
}

pub fn run_sync(db: &mut Database, config: &Config) -> Result<SyncReport> {
    let backends = build_backends(config);
    run_sync_with_backends(db, &backends)
}

pub fn run_sync_with_backends(
    db: &mut Database,
    backends: &[Box<dyn SourceBackend>],
) -> Result<SyncReport> {
    let now_ts = Utc::now().timestamp();
    let mut report = SyncReport::default();

    let mut all_scanned: Vec<ScannedSoftware> = Vec::new();
    let mut all_history: Vec<HistoricalEvent> = Vec::new();
    let mut active_sources: HashSet<SourceKind> = HashSet::new();

    for backend in backends {
        if !backend.is_available() {
            continue;
        }
        report.backends_run.push(backend.name().to_string());
        for src in backend.managed_sources() {
            active_sources.insert(*src);
        }
        if let Ok(hist) = backend.read_history() {
            all_history.extend(hist);
        }
        if let Ok(scanned) = backend.scan_installed() {
            all_scanned.extend(scanned);
        }
    }

    report.scanned_installed = all_scanned.len();

    // Map historical package names to their currently-detected source (e.g. pacman vs aur)
    let mut name_to_current_source: HashMap<String, SourceKind> = HashMap::new();
    for item in &all_scanned {
        if matches!(item.source, SourceKind::Pacman | SourceKind::Aur) {
            name_to_current_source.insert(item.name.clone(), item.source);
        }
    }

    let tx = db.conn_mut().transaction()?;

    // 1. Insert historical events (deduplicated) and track historical-only packages
    let mut hist_packages: HashMap<String, (String, SourceKind, Option<String>, i64, Option<i64>)> =
        HashMap::new();

    for mut ev in all_history {
        if matches!(ev.source, SourceKind::Pacman | SourceKind::Aur) {
            if let Some(&actual_src) = name_to_current_source.get(&ev.name) {
                ev.source = actual_src;
                ev.software_id = make_software_id(actual_src, &ev.name);
            }
        }
        if Database::insert_event_dedup(
            &tx,
            &ev.software_id,
            &ev.name,
            ev.source,
            ev.event_type,
            ev.from_version.as_deref(),
            ev.to_version.as_deref(),
            ev.timestamp,
            &ev.source_detail,
        )? {
            report.events_added += 1;
        }

        let entry = hist_packages.entry(ev.software_id.clone()).or_insert((
            ev.name.clone(),
            ev.source,
            ev.to_version.clone().or_else(|| ev.from_version.clone()),
            ev.timestamp,
            if ev.event_type == EventType::Removed {
                Some(ev.timestamp)
            } else {
                None
            },
        ));
        if ev.timestamp < entry.3 {
            entry.3 = ev.timestamp;
        }
        if ev.event_type == EventType::Removed {
            entry.4 = Some(ev.timestamp);
        } else if ev.to_version.is_some() {
            entry.2 = ev.to_version.clone();
            entry.4 = None;
        }
    }

    // 2. Upsert all currently scanned installed software
    let mut seen_ids: HashSet<String> = HashSet::new();

    for item in &all_scanned {
        seen_ids.insert(item.id.clone());

        let existing: Option<(String, Option<String>, Option<String>, Option<i64>)> = tx
            .query_row(
                "SELECT status, current_version, content_hash, first_installed_at FROM software WHERE id = ?1",
                params![item.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;

        let fallback_ts = item.installed_at.unwrap_or(now_ts);

        match existing {
            None => {
                report.newly_tracked += 1;
                tx.execute(
                    "INSERT INTO software (
                        id, name, source, category, status, install_reason, current_version, description, url,
                        size_bytes, install_path, content_hash, first_installed_at, last_updated_at,
                        removed_at, last_seen_at
                    ) VALUES (?1, ?2, ?3, ?4, 'installed', ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12, NULL, ?13)",
                    params![
                        item.id,
                        item.name,
                        item.source.as_str(),
                        item.category.as_str(),
                        item.install_reason.as_str(),
                        item.version,
                        item.description,
                        item.url,
                        item.size_bytes,
                        item.install_path,
                        item.content_hash,
                        fallback_ts,
                        now_ts,
                    ],
                )?;

                // If no event exists from logs, record a birth/discovered event
                let has_events: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM events WHERE software_id = ?1",
                    params![item.id],
                    |r| r.get(0),
                )?;
                if has_events == 0 {
                    let ev_type = if matches!(item.source, SourceKind::AppImage | SourceKind::Portable) {
                        EventType::Discovered
                    } else {
                        EventType::Installed
                    };
                    if Database::insert_event_dedup(
                        &tx,
                        &item.id,
                        &item.name,
                        item.source,
                        ev_type,
                        None,
                        item.version.as_deref(),
                        fallback_ts,
                        "sync-scan",
                    )? {
                        report.events_added += 1;
                    }
                }
            }
            Some((prev_status, prev_ver, prev_hash, prev_first)) => {
                let version_changed = prev_ver != item.version && item.version.is_some();
                let hash_changed = prev_hash.is_some()
                    && item.content_hash.is_some()
                    && prev_hash != item.content_hash;
                let was_removed = prev_status == "removed";

                if was_removed || version_changed || hash_changed {
                    report.updated_entries += 1;
                    let ev_type = if was_removed {
                        EventType::Reinstalled
                    } else if hash_changed && !version_changed {
                        EventType::Modified
                    } else {
                        EventType::Upgraded
                    };

                    // Only synthesize a sync event if no log event already recorded this exact transition recently
                    let recent_match: i64 = tx.query_row(
                        "SELECT COUNT(*) FROM events
                         WHERE software_id = ?1 AND to_version IS ?2 AND timestamp >= ?3",
                        params![item.id, item.version, now_ts - 3600],
                        |r| r.get(0),
                    )?;
                    if recent_match == 0 {
                        if Database::insert_event_dedup(
                            &tx,
                            &item.id,
                            &item.name,
                            item.source,
                            ev_type,
                            prev_ver.as_deref(),
                            item.version.as_deref(),
                            now_ts,
                            "sync-diff",
                        )? {
                            report.events_added += 1;
                        }
                    }
                }

                let first_ts = match (prev_first, item.installed_at) {
                    (Some(a), Some(b)) => a.min(b),
                    (Some(a), None) => a,
                    (None, Some(b)) => b,
                    (None, None) => now_ts,
                };

                tx.execute(
                    "UPDATE software SET
                        status = 'installed',
                        category = ?2,
                        install_reason = ?3,
                        current_version = ?4,
                        description = COALESCE(?5, description),
                        url = COALESCE(?6, url),
                        size_bytes = COALESCE(?7, size_bytes),
                        install_path = COALESCE(?8, install_path),
                        content_hash = COALESCE(?9, content_hash),
                        first_installed_at = ?10,
                        removed_at = NULL,
                        last_seen_at = ?11
                     WHERE id = ?1",
                    params![
                        item.id,
                        item.category.as_str(),
                        item.install_reason.as_str(),
                        item.version,
                        item.description,
                        item.url,
                        item.size_bytes,
                        item.install_path,
                        item.content_hash,
                        first_ts,
                        now_ts,
                    ],
                )?;
            }
        }

        // Refresh dependencies for this software
        tx.execute(
            "DELETE FROM dependencies WHERE software_id = ?1",
            params![item.id],
        )?;
        {
            let mut dep_stmt = tx.prepare_cached(
                "INSERT OR IGNORE INTO dependencies (software_id, dep_name, dep_kind, version_constraint)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for dep in &item.dependencies {
                dep_stmt.execute(params![
                    item.id,
                    dep.dep_name,
                    dep.dep_kind.as_str(),
                    dep.version_constraint,
                ])?;
            }
        }

        // Refresh binaries index for this software
        tx.execute(
            "DELETE FROM binaries WHERE software_id = ?1",
            params![item.id],
        )?;
        {
            let mut bin_stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO binaries (path, software_id, bin_name) VALUES (?1, ?2, ?3)",
            )?;
            for bin in &item.binaries {
                bin_stmt.execute(params![bin.path, item.id, bin.bin_name])?;
            }
        }
    }

    // 3. Ensure historically-removed packages from logs exist as 'removed' records
    for (sid, (name, source, last_ver, first_ts, removed_ts)) in hist_packages {
        if seen_ids.contains(&sid) {
            continue;
        }
        let exists: i64 = tx.query_row(
            "SELECT COUNT(*) FROM software WHERE id = ?1",
            params![sid],
            |r| r.get(0),
        )?;
        if exists == 0 {
            let cat = classify_category(&name, source, InstallReason::Unknown, None, &[], false, false);
            tx.execute(
                "INSERT INTO software (
                    id, name, source, category, status, install_reason, current_version,
                    first_installed_at, last_updated_at, removed_at, last_seen_at
                ) VALUES (?1, ?2, ?3, ?4, 'removed', 'unknown', ?5, ?6, ?6, ?7, ?8)",
                params![
                    sid,
                    name,
                    source.as_str(),
                    cat.as_str(),
                    last_ver,
                    first_ts,
                    removed_ts.unwrap_or(first_ts),
                    now_ts,
                ],
            )?;
        }
    }

    // 4. Mark previously installed software from active backends as removed if missing now
    if !active_sources.is_empty() {
        let existing_installed: Vec<(String, String, String, Option<String>)> = {
            let mut stmt = tx.prepare(
                "SELECT id, name, source, current_version FROM software WHERE status = 'installed'",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        for (sid, name, src_str, prev_ver) in existing_installed {
            let Ok(src) = src_str.parse::<SourceKind>() else {
                continue;
            };
            if !active_sources.contains(&src) || seen_ids.contains(&sid) {
                continue;
            }
            report.marked_removed += 1;
            tx.execute(
                "UPDATE software SET status = 'removed', removed_at = ?2 WHERE id = ?1",
                params![sid, now_ts],
            )?;
            tx.execute("DELETE FROM binaries WHERE software_id = ?1", params![sid])?;

            let recent_rem: i64 = tx.query_row(
                "SELECT COUNT(*) FROM events
                 WHERE software_id = ?1 AND event_type = 'removed' AND timestamp >= ?2",
                params![sid, now_ts - 86_400],
                |r| r.get(0),
            )?;
            if recent_rem == 0 {
                if Database::insert_event_dedup(
                    &tx,
                    &sid,
                    &name,
                    src,
                    EventType::Removed,
                    prev_ver.as_deref(),
                    None,
                    now_ts,
                    "sync-diff",
                )? {
                    report.events_added += 1;
                }
            }
        }
    }

    // 5. Reconcile first_installed_at and last_updated_at from events ledger
    tx.execute_batch(
        r#"
        UPDATE software
        SET first_installed_at = COALESCE(
            (SELECT MIN(e.timestamp) FROM events e
             WHERE e.software_id = software.id
               AND e.event_type IN ('installed', 'discovered')),
            first_installed_at
        ),
        last_updated_at = COALESCE(
            (SELECT MAX(e.timestamp) FROM events e
             WHERE e.software_id = software.id
               AND e.event_type IN ('installed', 'upgraded', 'downgraded', 'reinstalled', 'modified', 'discovered')),
            last_updated_at
        );
        "#,
    )?;

    tx.commit()?;

    // 6. Auto-create a generation snapshot if state changed (or first sync)
    if !db.latest_snapshot_matches_current()? {
        let snap = db.create_snapshot(Some("auto-sync"), now_ts)?;
        report.snapshot_created = Some(snap.id);
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::EventFilter;

    struct FakeBackend {
        items: Vec<ScannedSoftware>,
        events: Vec<HistoricalEvent>,
    }

    impl SourceBackend for FakeBackend {
        fn name(&self) -> &'static str {
            "fake"
        }
        fn managed_sources(&self) -> &'static [SourceKind] {
            &[SourceKind::Pacman, SourceKind::Portable]
        }
        fn is_available(&self) -> bool {
            true
        }
        fn scan_installed(&self) -> Result<Vec<ScannedSoftware>> {
            Ok(self.items.clone())
        }
        fn read_history(&self) -> Result<Vec<HistoricalEvent>> {
            Ok(self.events.clone())
        }
    }

    fn make_pkg(name: &str, ver: &str, src: SourceKind) -> ScannedSoftware {
        ScannedSoftware {
            id: make_software_id(src, name),
            name: name.to_string(),
            source: src,
            category: Category::CliDev,
            install_reason: InstallReason::Explicit,
            version: Some(ver.to_string()),
            description: Some(format!("{name} tool")),
            url: None,
            size_bytes: Some(1024),
            install_path: Some(format!("/usr/bin/{name}")),
            installed_at: Some(1_700_000_000),
            content_hash: None,
            dependencies: vec![DependencyEntry {
                dep_name: "glibc".to_string(),
                dep_kind: DepKind::Runtime,
                version_constraint: None,
            }],
            binaries: vec![BinaryEntry {
                path: format!("/usr/bin/{name}"),
                bin_name: name.to_string(),
            }],
        }
    }

    #[test]
    fn full_lifecycle_sync_and_snapshot_diff() {
        let mut db = Database::open_in_memory().unwrap();

        // Sync 1: install ripgrep 14.0.0 and portable tool v1
        let b1: Vec<Box<dyn SourceBackend>> = vec![Box::new(FakeBackend {
            items: vec![
                make_pkg("ripgrep", "14.0.0", SourceKind::Pacman),
                make_pkg("mytool", "sha:aaa111", SourceKind::Portable),
            ],
            events: vec![HistoricalEvent {
                software_id: "pacman:ripgrep".to_string(),
                name: "ripgrep".to_string(),
                source: SourceKind::Pacman,
                event_type: EventType::Installed,
                from_version: None,
                to_version: Some("14.0.0".to_string()),
                timestamp: 1_700_000_000,
                source_detail: "pacman.log".to_string(),
            }],
        })];
        let r1 = run_sync_with_backends(&mut db, &b1).unwrap();
        assert_eq!(r1.newly_tracked, 2);
        assert!(r1.snapshot_created.is_some());

        // Sync 2: identical state -> idempotent, no duplicate events, no new snapshot
        let r2 = run_sync_with_backends(&mut db, &b1).unwrap();
        assert_eq!(r2.newly_tracked, 0);
        assert_eq!(r2.events_added, 0);
        assert!(r2.snapshot_created.is_none());

        // Sync 3: upgrade ripgrep to 14.1.0, remove mytool, add fd 10.0.0
        let b3: Vec<Box<dyn SourceBackend>> = vec![Box::new(FakeBackend {
            items: vec![
                make_pkg("ripgrep", "14.1.0", SourceKind::Pacman),
                make_pkg("fd", "10.0.0", SourceKind::Pacman),
            ],
            events: vec![],
        })];
        let r3 = run_sync_with_backends(&mut db, &b3).unwrap();
        assert_eq!(r3.newly_tracked, 1);
        assert_eq!(r3.updated_entries, 1);
        assert_eq!(r3.marked_removed, 1);
        assert!(r3.snapshot_created.is_some());

        // Verify generation diff between gen #1 and gen #2
        let diff = db.diff_snapshots(r1.snapshot_created.unwrap(), r3.snapshot_created).unwrap();
        assert_eq!(diff.added.len(), 1);
        assert_eq!(diff.added[0].name, "fd");
        assert_eq!(diff.removed.len(), 1);
        assert_eq!(diff.removed[0].name, "mytool");
        assert_eq!(diff.changed.len(), 1);
        assert_eq!(diff.changed[0].name, "ripgrep");
        assert_eq!(diff.changed[0].from_version.as_deref(), Some("14.0.0"));
        assert_eq!(diff.changed[0].to_version.as_deref(), Some("14.1.0"));

        // Verify reverse dependencies
        let rdeps = db.get_reverse_dependencies("glibc").unwrap();
        assert_eq!(rdeps.len(), 2);

        // Verify events ledger recorded upgrade and removal
        let events = db.list_events(&EventFilter {
            limit: 20,
            ..Default::default()
        }).unwrap();
        assert!(events.iter().any(|e| e.software_name == "ripgrep" && e.event_type == EventType::Upgraded));
        assert!(events.iter().any(|e| e.software_name == "mytool" && e.event_type == EventType::Removed));
    }
}
