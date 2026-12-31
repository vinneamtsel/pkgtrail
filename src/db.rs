use crate::model::*;
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::Path;

pub struct Database {
    conn: Connection,
}

#[derive(Debug, Clone, Default)]
pub struct ListFilter {
    pub source: Option<SourceKind>,
    pub include_removed: bool,
    pub explicit_only: bool,
    pub search: Option<String>,
    pub sort: SortBy,
    pub sort_dir: Option<SortDir>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SortDir {
    #[default]
    Asc,
    Desc,
}

impl SortDir {
    pub fn flip(self) -> Self {
        match self {
            SortDir::Asc => SortDir::Desc,
            SortDir::Desc => SortDir::Asc,
        }
    }

    pub fn arrow(self) -> &'static str {
        match self {
            SortDir::Asc => "▲",
            SortDir::Desc => "▼",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SortDir::Asc => "Ascending (▲)",
            SortDir::Desc => "Descending (▼)",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SortBy {
    #[default]
    Name,
    Installed,
    Updated,
    Used,
    Opens,
    Runtime,
    Size,
}

impl SortBy {
    pub fn default_dir(self) -> SortDir {
        match self {
            SortBy::Name => SortDir::Asc,
            SortBy::Installed
            | SortBy::Updated
            | SortBy::Used
            | SortBy::Opens
            | SortBy::Runtime
            | SortBy::Size => SortDir::Desc,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EventSortBy {
    #[default]
    Timestamp,
    Software,
    Action,
    Source,
}

impl EventSortBy {
    pub fn default_dir(self) -> SortDir {
        match self {
            EventSortBy::Timestamp => SortDir::Desc,
            EventSortBy::Software | EventSortBy::Action | EventSortBy::Source => SortDir::Asc,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct EventFilter {
    pub software_id: Option<String>,
    pub software_query: Option<String>,
    pub source: Option<SourceKind>,
    pub event_type: Option<EventType>,
    pub since: Option<i64>,
    pub sort_by: EventSortBy,
    pub sort_dir: Option<SortDir>,
    pub limit: usize,
}

#[derive(Debug, Clone, Default)]
pub struct BinaryIndex {
    pub by_path: HashMap<String, String>,
    pub by_bin_name: HashMap<String, Vec<String>>,
    pub by_flatpak_id: HashMap<String, String>,
    pub by_appimage_path: HashMap<String, String>,
}

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS software (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    source TEXT NOT NULL,
    category TEXT NOT NULL DEFAULT 'other',
    status TEXT NOT NULL DEFAULT 'installed',
    install_reason TEXT NOT NULL DEFAULT 'unknown',
    current_version TEXT,
    description TEXT,
    url TEXT,
    size_bytes INTEGER,
    install_path TEXT,
    content_hash TEXT,
    first_installed_at INTEGER,
    last_updated_at INTEGER,
    removed_at INTEGER,
    last_seen_at INTEGER NOT NULL,
    open_count INTEGER NOT NULL DEFAULT 0,
    last_used_at INTEGER,
    total_runtime_secs INTEGER NOT NULL DEFAULT 0,
    notes TEXT
);

CREATE INDEX IF NOT EXISTS idx_software_name ON software(name);
CREATE INDEX IF NOT EXISTS idx_software_source_status ON software(source, status);

CREATE TABLE IF NOT EXISTS events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    software_id TEXT NOT NULL,
    software_name TEXT NOT NULL,
    source TEXT NOT NULL,
    event_type TEXT NOT NULL,
    from_version TEXT,
    to_version TEXT,
    timestamp INTEGER NOT NULL,
    source_detail TEXT,
    dedup_key TEXT NOT NULL UNIQUE
);

CREATE INDEX IF NOT EXISTS idx_events_timestamp ON events(timestamp DESC);
CREATE INDEX IF NOT EXISTS idx_events_software ON events(software_id, timestamp DESC);

CREATE TABLE IF NOT EXISTS dependencies (
    software_id TEXT NOT NULL,
    dep_name TEXT NOT NULL,
    dep_kind TEXT NOT NULL,
    version_constraint TEXT,
    PRIMARY KEY (software_id, dep_name, dep_kind)
);

CREATE INDEX IF NOT EXISTS idx_deps_dep_name ON dependencies(dep_name);

CREATE TABLE IF NOT EXISTS binaries (
    path TEXT PRIMARY KEY,
    software_id TEXT NOT NULL,
    bin_name TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_binaries_name ON binaries(bin_name);
CREATE INDEX IF NOT EXISTS idx_binaries_software ON binaries(software_id);

CREATE TABLE IF NOT EXISTS usage_sessions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    software_id TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    ended_at INTEGER,
    duration_secs INTEGER NOT NULL DEFAULT 0,
    executable TEXT NOT NULL,
    pid INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_usage_software ON usage_sessions(software_id, started_at DESC);

CREATE TABLE IF NOT EXISTS snapshots (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    label TEXT,
    created_at INTEGER NOT NULL,
    installed_count INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS snapshot_items (
    snapshot_id INTEGER NOT NULL,
    software_id TEXT NOT NULL,
    name TEXT NOT NULL,
    source TEXT NOT NULL,
    version TEXT,
    install_reason TEXT NOT NULL,
    PRIMARY KEY (snapshot_id, software_id),
    FOREIGN KEY (snapshot_id) REFERENCES snapshots(id) ON DELETE CASCADE
);
"#;

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create db directory {}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("failed to open sqlite db at {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.execute_batch(SCHEMA_SQL)
            .context("failed to initialize database schema")?;
        Self::migrate(&conn)?;
        Ok(Self { conn })
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA_SQL)?;
        Self::migrate(&conn)?;
        Ok(Self { conn })
    }

    fn migrate(conn: &Connection) -> Result<()> {
        let has_category: bool = conn
            .prepare("PRAGMA table_info(software)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(|r| r.ok())
            .any(|col| col == "category");
        if !has_category {
            conn.execute(
                "ALTER TABLE software ADD COLUMN category TEXT NOT NULL DEFAULT 'other'",
                [],
            )?;
        }
        Ok(())
    }

    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn insert_event_dedup(
        tx: &Connection,
        software_id: &str,
        software_name: &str,
        source: SourceKind,
        event_type: EventType,
        from_version: Option<&str>,
        to_version: Option<&str>,
        timestamp: i64,
        source_detail: &str,
    ) -> Result<bool> {
        let dedup_key = format!(
            "{}|{}|{}|{}|{}",
            software_id,
            event_type.as_str(),
            from_version.unwrap_or(""),
            to_version.unwrap_or(""),
            timestamp
        );
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO events
             (software_id, software_name, source, event_type, from_version, to_version, timestamp, source_detail, dedup_key)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                software_id,
                software_name,
                source.as_str(),
                event_type.as_str(),
                from_version,
                to_version,
                timestamp,
                source_detail,
                dedup_key,
            ],
        )?;
        Ok(inserted > 0)
    }

    pub fn list_software(&self, filter: &ListFilter) -> Result<Vec<SoftwareRecord>> {
        let mut sql = String::from(
            "SELECT id, name, source, category, status, install_reason, current_version, description, url,
                    size_bytes, install_path, content_hash, first_installed_at, last_updated_at,
                    removed_at, last_seen_at, open_count, last_used_at, total_runtime_secs, notes
             FROM software WHERE 1=1",
        );
        let mut bind_vals: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

        if !filter.include_removed {
            sql.push_str(" AND status = 'installed'");
        }
        if let Some(src) = filter.source {
            sql.push_str(" AND source = ?");
            bind_vals.push(Box::new(src.as_str().to_string()));
        }
        if filter.explicit_only {
            sql.push_str(" AND install_reason = 'explicit'");
        }
        if let Some(ref q) = filter.search {
            if !q.trim().is_empty() {
                sql.push_str(" AND (LOWER(name) LIKE ? OR LOWER(COALESCE(description, '')) LIKE ? OR LOWER(id) LIKE ? OR LOWER(COALESCE(notes, '')) LIKE ?)");
                let pattern = format!("%{}%", q.trim().to_ascii_lowercase());
                for _ in 0..4 {
                    bind_vals.push(Box::new(pattern.clone()));
                }
            }
        }

        let dir = filter.sort_dir.unwrap_or_else(|| filter.sort.default_dir());
        let dir_sql = match dir {
            SortDir::Asc => "ASC",
            SortDir::Desc => "DESC",
        };
        let order_clause = match filter.sort {
            SortBy::Name => format!(" ORDER BY LOWER(name) {dir_sql}, source ASC"),
            SortBy::Installed => {
                format!(" ORDER BY COALESCE(first_installed_at, 0) {dir_sql}, LOWER(name) ASC")
            }
            SortBy::Updated => {
                format!(" ORDER BY COALESCE(last_updated_at, 0) {dir_sql}, LOWER(name) ASC")
            }
            SortBy::Used => format!(
                " ORDER BY COALESCE(last_used_at, 0) {dir_sql}, open_count {dir_sql}, LOWER(name) ASC"
            ),
            SortBy::Opens => format!(
                " ORDER BY open_count {dir_sql}, COALESCE(last_used_at, 0) {dir_sql}, LOWER(name) ASC"
            ),
            SortBy::Runtime => format!(
                " ORDER BY total_runtime_secs {dir_sql}, open_count {dir_sql}, LOWER(name) ASC"
            ),
            SortBy::Size => {
                format!(" ORDER BY COALESCE(size_bytes, 0) {dir_sql}, LOWER(name) ASC")
            }
        };
        sql.push_str(&order_clause);

        let refs: Vec<&dyn rusqlite::ToSql> = bind_vals.iter().map(|b| b.as_ref()).collect();
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(refs.as_slice(), Self::map_software_row)?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    fn map_software_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SoftwareRecord> {
        let source_str: String = row.get(2)?;
        let cat_str: String = row.get(3)?;
        let status_str: String = row.get(4)?;
        let reason_str: String = row.get(5)?;
        Ok(SoftwareRecord {
            id: row.get(0)?,
            name: row.get(1)?,
            source: source_str.parse().unwrap_or(SourceKind::Portable),
            category: Category::from_db(&cat_str),
            status: SoftwareStatus::from_db(&status_str),
            install_reason: InstallReason::from_db(&reason_str),
            current_version: row.get(6)?,
            description: row.get(7)?,
            url: row.get(8)?,
            size_bytes: row.get(9)?,
            install_path: row.get(10)?,
            content_hash: row.get(11)?,
            first_installed_at: row.get(12)?,
            last_updated_at: row.get(13)?,
            removed_at: row.get(14)?,
            last_seen_at: row.get(15)?,
            open_count: row.get(16)?,
            last_used_at: row.get(17)?,
            total_runtime_secs: row.get(18)?,
            notes: row.get(19)?,
        })
    }

    pub fn find_software(&self, query: &str) -> Result<Vec<SoftwareRecord>> {
        let q = query.trim();
        let mut stmt = self.conn.prepare(
            "SELECT id, name, source, category, status, install_reason, current_version, description, url,
                    size_bytes, install_path, content_hash, first_installed_at, last_updated_at,
                    removed_at, last_seen_at, open_count, last_used_at, total_runtime_secs, notes
             FROM software
             WHERE id = ?1 OR LOWER(name) = LOWER(?1)
             ORDER BY CASE status WHEN 'installed' THEN 0 ELSE 1 END, source ASC",
        )?;
        let exact: Vec<SoftwareRecord> = stmt
            .query_map(params![q], Self::map_software_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if !exact.is_empty() {
            return Ok(exact);
        }

        let pattern = format!("%{}%", q.to_ascii_lowercase());
        let mut stmt = self.conn.prepare(
            "SELECT id, name, source, category, status, install_reason, current_version, description, url,
                    size_bytes, install_path, content_hash, first_installed_at, last_updated_at,
                    removed_at, last_seen_at, open_count, last_used_at, total_runtime_secs, notes
             FROM software
             WHERE LOWER(name) LIKE ?1 OR LOWER(id) LIKE ?1
             ORDER BY CASE status WHEN 'installed' THEN 0 ELSE 1 END, LOWER(name) ASC
             LIMIT 25",
        )?;
        let fuzzy = stmt
            .query_map(params![pattern], Self::map_software_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(fuzzy)
    }

    pub fn list_events(&self, filter: &EventFilter) -> Result<Vec<EventRecord>> {
        let mut sql = String::from(
            "SELECT id, software_id, software_name, source, event_type, from_version, to_version, timestamp, source_detail
             FROM events WHERE 1=1",
        );
        let mut bind_vals: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

        if let Some(ref sid) = filter.software_id {
            sql.push_str(" AND software_id = ?");
            bind_vals.push(Box::new(sid.clone()));
        }
        if let Some(ref q) = filter.software_query {
            if !q.trim().is_empty() {
                sql.push_str(" AND (LOWER(software_name) LIKE ? OR LOWER(software_id) LIKE ?)");
                let pat = format!("%{}%", q.trim().to_ascii_lowercase());
                bind_vals.push(Box::new(pat.clone()));
                bind_vals.push(Box::new(pat));
            }
        }
        if let Some(src) = filter.source {
            sql.push_str(" AND source = ?");
            bind_vals.push(Box::new(src.as_str().to_string()));
        }
        if let Some(et) = filter.event_type {
            sql.push_str(" AND event_type = ?");
            bind_vals.push(Box::new(et.as_str().to_string()));
        }
        if let Some(since) = filter.since {
            sql.push_str(" AND timestamp >= ?");
            bind_vals.push(Box::new(since));
        }

        let dir = filter
            .sort_dir
            .unwrap_or_else(|| filter.sort_by.default_dir());
        let dir_sql = match dir {
            SortDir::Asc => "ASC",
            SortDir::Desc => "DESC",
        };
        let order_sql = match filter.sort_by {
            EventSortBy::Timestamp => format!(" ORDER BY timestamp {dir_sql}, id {dir_sql}"),
            EventSortBy::Software => {
                format!(" ORDER BY LOWER(software_name) {dir_sql}, timestamp DESC")
            }
            EventSortBy::Action => format!(" ORDER BY event_type {dir_sql}, timestamp DESC"),
            EventSortBy::Source => format!(" ORDER BY source {dir_sql}, timestamp DESC"),
        };
        sql.push_str(&order_sql);
        let limit = if filter.limit == 0 { 200 } else { filter.limit };
        sql.push_str(&format!(" LIMIT {}", limit));

        let refs: Vec<&dyn rusqlite::ToSql> = bind_vals.iter().map(|b| b.as_ref()).collect();
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(refs.as_slice(), |row| {
            let source_str: String = row.get(3)?;
            let et_str: String = row.get(4)?;
            Ok(EventRecord {
                id: row.get(0)?,
                software_id: row.get(1)?,
                software_name: row.get(2)?,
                source: source_str.parse().unwrap_or(SourceKind::Portable),
                event_type: EventType::from_db(&et_str),
                from_version: row.get(5)?,
                to_version: row.get(6)?,
                timestamp: row.get(7)?,
                source_detail: row.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_dependencies(&self, software_id: &str) -> Result<Vec<DependencyRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT d.software_id, d.dep_name, d.dep_kind, d.version_constraint,
                    s.description, s.id
             FROM dependencies d
             LEFT JOIN software s
               ON LOWER(s.name) = LOWER(d.dep_name) AND s.status = 'installed'
             WHERE d.software_id = ?1
             GROUP BY d.software_id, d.dep_name, d.dep_kind
             ORDER BY d.dep_kind ASC, LOWER(d.dep_name) ASC",
        )?;
        let rows = stmt.query_map(params![software_id], |row| {
            let kind_str: String = row.get(2)?;
            let dep_sid: Option<String> = row.get(5)?;
            Ok(DependencyRecord {
                software_id: row.get(0)?,
                dep_name: row.get(1)?,
                dep_kind: DepKind::from_db(&kind_str),
                version_constraint: row.get(3)?,
                dep_description: row.get(4)?,
                dep_installed: dep_sid.is_some(),
                dep_software_id: dep_sid,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn get_reverse_dependencies(&self, pkg_name: &str) -> Result<Vec<ReverseDepRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT s.id, s.name, s.source, s.install_reason, d.dep_kind
             FROM dependencies d
             JOIN software s ON s.id = d.software_id
             WHERE s.status = 'installed' AND LOWER(d.dep_name) = LOWER(?1)
             ORDER BY CASE s.install_reason WHEN 'explicit' THEN 0 ELSE 1 END, LOWER(s.name) ASC",
        )?;
        let rows = stmt.query_map(params![pkg_name], |row| {
            let src_str: String = row.get(2)?;
            let reason_str: String = row.get(3)?;
            let kind_str: String = row.get(4)?;
            Ok(ReverseDepRecord {
                software_id: row.get(0)?,
                name: row.get(1)?,
                source: src_str.parse().unwrap_or(SourceKind::Pacman),
                install_reason: InstallReason::from_db(&reason_str),
                dep_kind: DepKind::from_db(&kind_str),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn get_binaries(&self, software_id: &str) -> Result<Vec<BinaryEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT path, bin_name FROM binaries WHERE software_id = ?1 ORDER BY path ASC",
        )?;
        let rows = stmt.query_map(params![software_id], |row| {
            Ok(BinaryEntry {
                path: row.get(0)?,
                bin_name: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn set_note(&self, software_id: &str, note: Option<&str>) -> Result<bool> {
        let cleaned = note.and_then(|s| {
            let t = s.trim();
            if t.is_empty() { None } else { Some(t) }
        });
        let changed = self.conn.execute(
            "UPDATE software SET notes = ?1 WHERE id = ?2",
            params![cleaned, software_id],
        )?;
        Ok(changed > 0)
    }

    pub fn list_unused(
        &self,
        min_days: i64,
        never_only: bool,
        explicit_only: bool,
        now_ts: i64,
    ) -> Result<Vec<SoftwareRecord>> {
        let cutoff = now_ts - (min_days * 86_400);
        let mut sql = String::from(
            "SELECT id, name, source, category, status, install_reason, current_version, description, url,
                    size_bytes, install_path, content_hash, first_installed_at, last_updated_at,
                    removed_at, last_seen_at, open_count, last_used_at, total_runtime_secs, notes
             FROM software
             WHERE status = 'installed'",
        );
        if explicit_only {
            sql.push_str(" AND install_reason = 'explicit'");
        }
        if never_only {
            sql.push_str(" AND open_count = 0 AND last_used_at IS NULL");
        } else {
            sql.push_str(&format!(
                " AND ((last_used_at IS NULL AND COALESCE(first_installed_at, last_seen_at) <= {}) OR (last_used_at IS NOT NULL AND last_used_at <= {}))",
                cutoff, cutoff
            ));
        }
        sql.push_str(" ORDER BY COALESCE(size_bytes, 0) DESC, COALESCE(last_used_at, 0) ASC, LOWER(name) ASC");

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], Self::map_software_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn create_snapshot(&mut self, label: Option<&str>, now_ts: i64) -> Result<SnapshotRecord> {
        let tx = self.conn.transaction()?;
        let items: Vec<(String, String, String, Option<String>, String)> = {
            let mut stmt = tx.prepare(
                "SELECT id, name, source, current_version, install_reason
                 FROM software
                 WHERE status = 'installed'
                 ORDER BY id ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        let count = items.len() as i64;
        tx.execute(
            "INSERT INTO snapshots (label, created_at, installed_count) VALUES (?1, ?2, ?3)",
            params![label, now_ts, count],
        )?;
        let snapshot_id = tx.last_insert_rowid();

        {
            let mut insert = tx.prepare(
                "INSERT INTO snapshot_items (snapshot_id, software_id, name, source, version, install_reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for (sid, name, source, version, reason) in items {
                insert.execute(params![snapshot_id, sid, name, source, version, reason])?;
            }
        }
        tx.commit()?;

        Ok(SnapshotRecord {
            id: snapshot_id,
            label: label.map(ToString::to_string),
            created_at: now_ts,
            installed_count: count,
        })
    }

    pub fn list_snapshots(&self) -> Result<Vec<SnapshotRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, label, created_at, installed_count FROM snapshots ORDER BY id DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(SnapshotRecord {
                id: row.get(0)?,
                label: row.get(1)?,
                created_at: row.get(2)?,
                installed_count: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn latest_snapshot_matches_current(&self) -> Result<bool> {
        let latest_id: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM snapshots ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        let Some(id) = latest_id else {
            return Ok(false);
        };
        let diff = self.diff_snapshots(id, None)?;
        Ok(diff.added.is_empty() && diff.removed.is_empty() && diff.changed.is_empty())
    }

    fn load_snapshot_map(&self, snapshot_id: Option<i64>) -> Result<(String, BTreeMap<String, SnapshotItem>)> {
        let mut map = BTreeMap::new();
        if let Some(id) = snapshot_id {
            let label: String = self
                .conn
                .query_row(
                    "SELECT COALESCE(label, 'gen-' || id) FROM snapshots WHERE id = ?1",
                    params![id],
                    |row| row.get(0),
                )
                .with_context(|| format!("snapshot #{id} not found"))?;
            let mut stmt = self.conn.prepare(
                "SELECT software_id, name, source, version, install_reason
                 FROM snapshot_items WHERE snapshot_id = ?1",
            )?;
            let rows = stmt.query_map(params![id], |row| {
                let src_str: String = row.get(2)?;
                let reason_str: String = row.get(4)?;
                Ok(SnapshotItem {
                    software_id: row.get(0)?,
                    name: row.get(1)?,
                    source: src_str.parse().unwrap_or(SourceKind::Portable),
                    version: row.get(3)?,
                    install_reason: InstallReason::from_db(&reason_str),
                })
            })?;
            for r in rows {
                let item = r?;
                map.insert(item.software_id.clone(), item);
            }
            Ok((format!("#{} ({})", id, label), map))
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, name, source, current_version, install_reason
                 FROM software WHERE status = 'installed'",
            )?;
            let rows = stmt.query_map([], |row| {
                let src_str: String = row.get(2)?;
                let reason_str: String = row.get(4)?;
                Ok(SnapshotItem {
                    software_id: row.get(0)?,
                    name: row.get(1)?,
                    source: src_str.parse().unwrap_or(SourceKind::Portable),
                    version: row.get(3)?,
                    install_reason: InstallReason::from_db(&reason_str),
                })
            })?;
            for r in rows {
                let item = r?;
                map.insert(item.software_id.clone(), item);
            }
            Ok(("current".to_string(), map))
        }
    }

    pub fn diff_snapshots(&self, from_id: i64, to_id: Option<i64>) -> Result<SnapshotDiff> {
        let (from_label, from_map) = self.load_snapshot_map(Some(from_id))?;
        let (to_label, to_map) = self.load_snapshot_map(to_id)?;

        let mut added = Vec::new();
        let mut removed = Vec::new();
        let mut changed = Vec::new();

        for (sid, to_item) in &to_map {
            match from_map.get(sid) {
                None => added.push(to_item.clone()),
                Some(from_item) => {
                    if from_item.version != to_item.version {
                        changed.push(VersionChange {
                            software_id: sid.clone(),
                            name: to_item.name.clone(),
                            source: to_item.source,
                            from_version: from_item.version.clone(),
                            to_version: to_item.version.clone(),
                        });
                    }
                }
            }
        }
        for (sid, from_item) in &from_map {
            if !to_map.contains_key(sid) {
                removed.push(from_item.clone());
            }
        }

        Ok(SnapshotDiff {
            from_label,
            to_label,
            added,
            removed,
            changed,
        })
    }

    pub fn load_binary_index(&self) -> Result<BinaryIndex> {
        let mut idx = BinaryIndex::default();

        {
            let mut stmt = self.conn.prepare(
                "SELECT b.path, b.software_id, b.bin_name
                 FROM binaries b
                 JOIN software s ON s.id = b.software_id
                 WHERE s.status = 'installed'",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            for r in rows {
                let (path, sid, bin_name) = r?;
                idx.by_path.insert(path, sid.clone());
                idx.by_bin_name.entry(bin_name).or_default().push(sid);
            }
        }

        {
            let mut stmt = self.conn.prepare(
                "SELECT id, name, source, install_path FROM software WHERE status = 'installed'",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })?;
            for r in rows {
                let (sid, name, source, install_path) = r?;
                if source == "flatpak" {
                    idx.by_flatpak_id.insert(name, sid.clone());
                }
                if let Some(p) = install_path {
                    if source == "appimage" {
                        idx.by_appimage_path.insert(p.clone(), sid.clone());
                    }
                    idx.by_path.entry(p).or_insert(sid);
                }
            }
        }

        // Deduplicate bin_name vectors
        for vals in idx.by_bin_name.values_mut() {
            let mut seen = HashSet::new();
            vals.retain(|v| seen.insert(v.clone()));
        }

        Ok(idx)
    }

    pub fn record_usage_start(
        &mut self,
        software_id: &str,
        pid: i64,
        executable: &str,
        started_at: i64,
    ) -> Result<i64> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO usage_sessions (software_id, started_at, executable, pid)
             VALUES (?1, ?2, ?3, ?4)",
            params![software_id, started_at, executable, pid],
        )?;
        let session_id = tx.last_insert_rowid();
        tx.execute(
            "UPDATE software
             SET open_count = open_count + 1,
                 last_used_at = MAX(COALESCE(last_used_at, 0), ?1)
             WHERE id = ?2",
            params![started_at, software_id],
        )?;
        tx.commit()?;
        Ok(session_id)
    }

    pub fn record_usage_delta(
        &mut self,
        session_id: i64,
        software_id: &str,
        ended_at: Option<i64>,
        delta_secs: i64,
        last_seen_ts: i64,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE usage_sessions
             SET ended_at = COALESCE(?1, ended_at),
                 duration_secs = duration_secs + ?2
             WHERE id = ?3",
            params![ended_at, delta_secs, session_id],
        )?;
        tx.execute(
            "UPDATE software
             SET total_runtime_secs = total_runtime_secs + ?1,
                 last_used_at = MAX(COALESCE(last_used_at, 0), ?2)
             WHERE id = ?3",
            params![delta_secs, last_seen_ts, software_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Fast binary lookup for shell `record-exec` hooks.
    pub fn resolve_binary_for_exec(&self, token: &str, bin_name: &str) -> Result<Option<String>> {
        if token.starts_with('/') {
            let exact: Option<String> = self
                .conn
                .query_row(
                    "SELECT b.software_id
                     FROM binaries b
                     JOIN software s ON s.id = b.software_id
                     WHERE s.status = 'installed' AND b.path = ?1
                     LIMIT 1",
                    params![token],
                    |r| r.get(0),
                )
                .optional()?;
            if exact.is_some() {
                return Ok(exact);
            }
        }

        // Prefer portable/appimage over system packages if a user binary shadows a system command
        let matched: Option<String> = self
            .conn
            .query_row(
                "SELECT b.software_id
                 FROM binaries b
                 JOIN software s ON s.id = b.software_id
                 WHERE s.status = 'installed' AND b.bin_name = ?1
                 ORDER BY CASE s.source
                    WHEN 'portable' THEN 0
                    WHEN 'appimage' THEN 1
                    WHEN 'flatpak' THEN 2
                    WHEN 'aur' THEN 3
                    ELSE 4
                 END
                 LIMIT 1",
                params![bin_name],
                |r| r.get(0),
            )
            .optional()?;
        Ok(matched)
    }

    /// Lightweight single-invocation usage update used by shell hooks for short-lived CLI commands.
    pub fn record_quick_open(&mut self, software_id: &str, executable: &str, ts: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO usage_sessions (software_id, started_at, ended_at, duration_secs, executable, pid)
             VALUES (?1, ?2, ?2, 0, ?3, 0)",
            params![software_id, ts, executable],
        )?;
        tx.execute(
            "UPDATE software
             SET open_count = open_count + 1,
                 last_used_at = MAX(COALESCE(last_used_at, 0), ?1)
             WHERE id = ?2",
            params![ts, software_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Returns all currently-installed stored data/config/cache paths so `leftovers` never flags active dirs.
    pub fn installed_data_paths(&self) -> Result<HashSet<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT d.dep_name
             FROM dependencies d
             JOIN software s ON s.id = d.software_id
             WHERE s.status = 'installed'
               AND d.dep_kind IN ('config_dir', 'data_dir', 'cache_dir')",
        )?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().collect())
    }

    pub fn get_stats(&self) -> Result<StatsSummary> {
        let installed_total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM software WHERE status = 'installed'",
            [],
            |r| r.get(0),
        )?;
        let explicit_total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM software WHERE status = 'installed' AND install_reason = 'explicit'",
            [],
            |r| r.get(0),
        )?;
        let removed_total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM software WHERE status = 'removed'",
            [],
            |r| r.get(0),
        )?;
        let events_total: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))?;
        let snapshots_total: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM snapshots", [], |r| r.get(0))?;
        let total_size_bytes: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(size_bytes), 0) FROM software WHERE status = 'installed'",
            [],
            |r| r.get(0),
        )?;
        let total_opens: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(open_count), 0) FROM software",
            [],
            |r| r.get(0),
        )?;

        let mut stmt = self.conn.prepare(
            "SELECT source, COUNT(*) FROM software WHERE status = 'installed' GROUP BY source ORDER BY COUNT(*) DESC",
        )?;
        let by_source = stmt
            .query_map([], |row| {
                let src: String = row.get(0)?;
                let cnt: i64 = row.get(1)?;
                Ok((src.parse().unwrap_or(SourceKind::Portable), cnt))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(StatsSummary {
            installed_total,
            explicit_total,
            removed_total,
            events_total,
            snapshots_total,
            total_size_bytes,
            total_opens,
            by_source,
        })
    }
}
