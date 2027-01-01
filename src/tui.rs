use crate::backends::{compute_path_size, discover_stored_data_live};
use crate::commands::{format_ts, format_ts_date, format_version_delta, truncate};
use crate::config::{Config, TuiPrefs};
use crate::db::{Database, EventFilter, EventSortBy, ListFilter, SortBy, SortDir};
use crate::model::*;
use crate::remove::{self, RemovalPlan};
use crate::sync;
use anyhow::Result;
use chrono::Utc;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::prelude::*;
use ratatui::widgets::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

// ---------------------------------------------------------------------------
// Core UI Enums & Per-Tab Isolated State
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Software,
    History,
    Snapshots,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SoftwareScope {
    MySoftware,
    Everything,
    Unused,
    Removed,
}

impl SoftwareScope {
    fn label(self) -> &'static str {
        match self {
            SoftwareScope::MySoftware => "My Software (Explicit)",
            SoftwareScope::Everything => "Everything (+Dependencies)",
            SoftwareScope::Unused => "Unused (30d+ idle)",
            SoftwareScope::Removed => "Removed",
        }
    }

    fn short_label(self) -> &'static str {
        match self {
            SoftwareScope::MySoftware => "Explicit",
            SoftwareScope::Everything => "All",
            SoftwareScope::Unused => "Unused",
            SoftwareScope::Removed => "Removed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupMode {
    Category,
    Family,
    Source,
    Flat,
}

impl GroupMode {
    fn label(self) -> &'static str {
        match self {
            GroupMode::Category => "Category",
            GroupMode::Family => "Family (alsa-*, etc.)",
            GroupMode::Source => "Source",
            GroupMode::Flat => "Flat (No groups)",
        }
    }

    fn short_label(self) -> &'static str {
        match self {
            GroupMode::Category => "Category",
            GroupMode::Family => "Family",
            GroupMode::Source => "Source",
            GroupMode::Flat => "Flat",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SoftwareViewPreset {
    Overview,
    Age,
    Usage,
    Lifecycle,
    Compact,
    Custom,
}

impl SoftwareViewPreset {
    fn label(self) -> &'static str {
        match self {
            SoftwareViewPreset::Overview => "Overview (Version + Age + Size)",
            SoftwareViewPreset::Age => "Age (Age + Installed + Updated + Size)",
            SoftwareViewPreset::Usage => "Usage (Opens + Last Opened + Runtime)",
            SoftwareViewPreset::Lifecycle => "Lifecycle (Version + Installed + Updated)",
            SoftwareViewPreset::Compact => "Compact (Version + Size)",
            SoftwareViewPreset::Custom => "Custom",
        }
    }

    fn as_key(self) -> &'static str {
        match self {
            SoftwareViewPreset::Overview => "overview",
            SoftwareViewPreset::Age => "age",
            SoftwareViewPreset::Usage => "usage",
            SoftwareViewPreset::Lifecycle => "lifecycle",
            SoftwareViewPreset::Compact => "compact",
            SoftwareViewPreset::Custom => "custom",
        }
    }

    fn from_key(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "age" => SoftwareViewPreset::Age,
            "usage" => SoftwareViewPreset::Usage,
            "lifecycle" => SoftwareViewPreset::Lifecycle,
            "compact" => SoftwareViewPreset::Compact,
            "custom" => SoftwareViewPreset::Custom,
            _ => SoftwareViewPreset::Overview,
        }
    }

    fn short_label(self) -> &'static str {
        match self {
            SoftwareViewPreset::Overview => "Overview",
            SoftwareViewPreset::Age => "Age",
            SoftwareViewPreset::Usage => "Usage",
            SoftwareViewPreset::Lifecycle => "Lifecycle",
            SoftwareViewPreset::Compact => "Compact",
            SoftwareViewPreset::Custom => "Custom",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SoftwareColumns {
    source: bool,
    version: bool,
    description: bool,
    age: bool,
    opens: bool,
    last_used: bool,
    runtime: bool,
    installed: bool,
    updated: bool,
    size: bool,
    category: bool,
}

impl SoftwareColumns {
    fn from_preset(preset: SoftwareViewPreset) -> Self {
        match preset {
            SoftwareViewPreset::Overview => Self {
                source: true,
                version: true,
                description: false,
                age: true,
                opens: false,
                last_used: false,
                runtime: false,
                installed: false,
                updated: false,
                size: true,
                category: false,
            },
            SoftwareViewPreset::Age => Self {
                source: true,
                version: false,
                description: false,
                age: true,
                opens: false,
                last_used: false,
                runtime: false,
                installed: true,
                updated: true,
                size: true,
                category: false,
            },
            SoftwareViewPreset::Usage => Self {
                source: true,
                version: false,
                description: false,
                age: false,
                opens: true,
                last_used: true,
                runtime: true,
                installed: false,
                updated: false,
                size: true,
                category: false,
            },
            SoftwareViewPreset::Lifecycle => Self {
                source: true,
                version: true,
                description: false,
                age: false,
                opens: false,
                last_used: false,
                runtime: false,
                installed: true,
                updated: true,
                size: true,
                category: false,
            },
            SoftwareViewPreset::Compact | SoftwareViewPreset::Custom => Self {
                source: true,
                version: true,
                description: false,
                age: false,
                opens: false,
                last_used: false,
                runtime: false,
                installed: false,
                updated: false,
                size: true,
                category: false,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SoftwareColId {
    Source,
    Version,
    Description,
    Age,
    Opens,
    LastUsed,
    Runtime,
    Installed,
    Updated,
    Size,
    Category,
}

impl SoftwareColId {
    fn label(self) -> &'static str {
        match self {
            SoftwareColId::Source => "Source Badge (SRC)",
            SoftwareColId::Version => "Version",
            SoftwareColId::Description => "Description / Note",
            SoftwareColId::Age => "Age (xD / xM / xY)",
            SoftwareColId::Opens => "Opens Count",
            SoftwareColId::LastUsed => "Last Opened Date",
            SoftwareColId::Runtime => "Total Runtime",
            SoftwareColId::Installed => "First Installed Date",
            SoftwareColId::Updated => "Last Updated Date",
            SoftwareColId::Size => "Disk Size",
            SoftwareColId::Category => "Category",
        }
    }

    fn header(self) -> &'static str {
        match self {
            SoftwareColId::Source => "SRC",
            SoftwareColId::Version => "VERSION",
            SoftwareColId::Description => "DESCRIPTION",
            SoftwareColId::Age => "AGE",
            SoftwareColId::Opens => "OPENS",
            SoftwareColId::LastUsed => "LAST OPENED",
            SoftwareColId::Runtime => "RUNTIME",
            SoftwareColId::Installed => "INSTALLED",
            SoftwareColId::Updated => "UPDATED",
            SoftwareColId::Size => "SIZE",
            SoftwareColId::Category => "CATEGORY",
        }
    }

    fn width(self) -> usize {
        match self {
            SoftwareColId::Source => 3,
            SoftwareColId::Version => 15,
            SoftwareColId::Description => 24,
            SoftwareColId::Age => 7,
            SoftwareColId::Opens => 6,
            SoftwareColId::LastUsed => 11,
            SoftwareColId::Runtime => 8,
            SoftwareColId::Installed => 10,
            SoftwareColId::Updated => 10,
            SoftwareColId::Size => 9,
            SoftwareColId::Category => 15,
        }
    }

    fn is_right_aligned(self) -> bool {
        matches!(
            self,
            SoftwareColId::Opens
                | SoftwareColId::LastUsed
                | SoftwareColId::Runtime
                | SoftwareColId::Age
                | SoftwareColId::Installed
                | SoftwareColId::Updated
                | SoftwareColId::Size
        )
    }

    fn is_enabled(self, cols: &SoftwareColumns) -> bool {
        match self {
            SoftwareColId::Source => cols.source,
            SoftwareColId::Version => cols.version,
            SoftwareColId::Description => cols.description,
            SoftwareColId::Age => cols.age,
            SoftwareColId::Opens => cols.opens,
            SoftwareColId::LastUsed => cols.last_used,
            SoftwareColId::Runtime => cols.runtime,
            SoftwareColId::Installed => cols.installed,
            SoftwareColId::Updated => cols.updated,
            SoftwareColId::Size => cols.size,
            SoftwareColId::Category => cols.category,
        }
    }

    fn toggle(self, cols: &mut SoftwareColumns) {
        match self {
            SoftwareColId::Source => cols.source = !cols.source,
            SoftwareColId::Version => cols.version = !cols.version,
            SoftwareColId::Description => cols.description = !cols.description,
            SoftwareColId::Age => cols.age = !cols.age,
            SoftwareColId::Opens => cols.opens = !cols.opens,
            SoftwareColId::LastUsed => cols.last_used = !cols.last_used,
            SoftwareColId::Runtime => cols.runtime = !cols.runtime,
            SoftwareColId::Installed => cols.installed = !cols.installed,
            SoftwareColId::Updated => cols.updated = !cols.updated,
            SoftwareColId::Size => cols.size = !cols.size,
            SoftwareColId::Category => cols.category = !cols.category,
        }
    }

    fn matches_sort(self, sort: SortBy) -> bool {
        matches!(
            (self, sort),
            (SoftwareColId::Opens, SortBy::Opens)
                | (SoftwareColId::LastUsed, SortBy::Used)
                | (SoftwareColId::Runtime, SortBy::Runtime)
                | (SoftwareColId::Installed, SortBy::Installed)
                | (SoftwareColId::Age, SortBy::Installed)
                | (SoftwareColId::Updated, SortBy::Updated)
                | (SoftwareColId::Size, SortBy::Size)
        )
    }

    fn all() -> &'static [SoftwareColId] {
        &[
            SoftwareColId::Source,
            SoftwareColId::Version,
            SoftwareColId::Age,
            SoftwareColId::Description,
            SoftwareColId::Opens,
            SoftwareColId::LastUsed,
            SoftwareColId::Runtime,
            SoftwareColId::Installed,
            SoftwareColId::Updated,
            SoftwareColId::Size,
            SoftwareColId::Category,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HistoryTimeRange {
    AllTime,
    Last24h,
    Last7d,
    Last30d,
    Last90d,
}

impl HistoryTimeRange {
    fn label(self) -> &'static str {
        match self {
            HistoryTimeRange::AllTime => "All Time",
            HistoryTimeRange::Last24h => "Last 24 Hours",
            HistoryTimeRange::Last7d => "Last 7 Days",
            HistoryTimeRange::Last30d => "Last 30 Days",
            HistoryTimeRange::Last90d => "Last 90 Days",
        }
    }

    fn short_label(self) -> &'static str {
        match self {
            HistoryTimeRange::AllTime => "All time",
            HistoryTimeRange::Last24h => "24h",
            HistoryTimeRange::Last7d => "7d",
            HistoryTimeRange::Last30d => "30d",
            HistoryTimeRange::Last90d => "90d",
        }
    }

    fn since_ts(self, now: i64) -> Option<i64> {
        match self {
            HistoryTimeRange::AllTime => None,
            HistoryTimeRange::Last24h => Some(now - 86_400),
            HistoryTimeRange::Last7d => Some(now - 7 * 86_400),
            HistoryTimeRange::Last30d => Some(now - 30 * 86_400),
            HistoryTimeRange::Last90d => Some(now - 90 * 86_400),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HistoryColumns {
    timestamp: bool,
    source: bool,
    action: bool,
    version: bool,
    origin: bool,
}

impl Default for HistoryColumns {
    fn default() -> Self {
        Self {
            timestamp: true,
            source: true,
            action: true,
            version: true,
            origin: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HistoryColId {
    Timestamp,
    Source,
    Action,
    Version,
    Origin,
}

impl HistoryColId {
    fn label(self) -> &'static str {
        match self {
            HistoryColId::Timestamp => "Timestamp",
            HistoryColId::Source => "Source Badge (SRC)",
            HistoryColId::Action => "Action (installed/upgraded/...)",
            HistoryColId::Version => "Version Change",
            HistoryColId::Origin => "Log Origin",
        }
    }

    fn is_enabled(self, c: &HistoryColumns) -> bool {
        match self {
            HistoryColId::Timestamp => c.timestamp,
            HistoryColId::Source => c.source,
            HistoryColId::Action => c.action,
            HistoryColId::Version => c.version,
            HistoryColId::Origin => c.origin,
        }
    }

    fn toggle(self, c: &mut HistoryColumns) {
        match self {
            HistoryColId::Timestamp => c.timestamp = !c.timestamp,
            HistoryColId::Source => c.source = !c.source,
            HistoryColId::Action => c.action = !c.action,
            HistoryColId::Version => c.version = !c.version,
            HistoryColId::Origin => c.origin = !c.origin,
        }
    }

    fn all() -> &'static [HistoryColId] {
        &[
            HistoryColId::Timestamp,
            HistoryColId::Source,
            HistoryColId::Action,
            HistoryColId::Version,
            HistoryColId::Origin,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SnapshotSortBy {
    Created,
    InstalledCount,
    Label,
}

impl SnapshotSortBy {
    fn label(self) -> &'static str {
        match self {
            SnapshotSortBy::Created => "Generation / Date",
            SnapshotSortBy::InstalledCount => "Installed Count",
            SnapshotSortBy::Label => "Label",
        }
    }

    fn default_dir(self) -> SortDir {
        match self {
            SnapshotSortBy::Created | SnapshotSortBy::InstalledCount => SortDir::Desc,
            SnapshotSortBy::Label => SortDir::Asc,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FocusPane {
    List,
    Inspector,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InspectorDock {
    Right,
    Bottom,
    Left,
    Top,
}

impl InspectorDock {
    fn label(self) -> &'static str {
        match self {
            InspectorDock::Right => "Right",
            InspectorDock::Bottom => "Bottom",
            InspectorDock::Left => "Left",
            InspectorDock::Top => "Top",
        }
    }

    fn as_key(self) -> &'static str {
        match self {
            InspectorDock::Right => "right",
            InspectorDock::Bottom => "bottom",
            InspectorDock::Left => "left",
            InspectorDock::Top => "top",
        }
    }

    fn from_key(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "bottom" => InspectorDock::Bottom,
            "left" => InspectorDock::Left,
            "top" => InspectorDock::Top,
            _ => InspectorDock::Right,
        }
    }

    fn next(self) -> Self {
        match self {
            InspectorDock::Right => InspectorDock::Bottom,
            InspectorDock::Bottom => InspectorDock::Left,
            InspectorDock::Left => InspectorDock::Top,
            InspectorDock::Top => InspectorDock::Right,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputMode {
    Normal,
    Search,
    EditNote,
    NewSnapshot,
    FilterMenu,
    SortMenu,
    ViewMenu,
    FullInspector,
    RemoveConfirm,
}

#[derive(Debug, Clone)]
enum TreeRow {
    Group {
        key: String,
        label: String,
        count: usize,
        explicit_count: usize,
        total_size: i64,
        collapsed: bool,
    },
    Software {
        rec_idx: usize,
        indent: usize,
        expanded: bool,
    },
    DepChild {
        dep_name: String,
        dep_kind: DepKind,
        dep_description: Option<String>,
        dep_software_id: Option<String>,
        is_last: bool,
        indent: usize,
    },
}

struct DetailCache {
    software: SoftwareRecord,
    events: Vec<EventRecord>,
    deps: Vec<DependencyRecord>,
    rdeps: Vec<ReverseDepRecord>,
    bins: Vec<BinaryEntry>,
    stored_data: Vec<(PathBuf, DepKind, u64)>,
}

// Per-tab completely isolated state structs!
struct SoftwareTabState {
    scope: SoftwareScope,
    group_mode: GroupMode,
    source_filter: Option<SourceKind>,
    sort_by: SortBy,
    sort_dir: SortDir,
    search_query: String,
    unused_days: i64,
    view_preset: SoftwareViewPreset,
    columns: SoftwareColumns,

    software: Vec<SoftwareRecord>,
    tree_rows: Vec<TreeRow>,
    collapsed_groups: HashSet<String>,
    expanded_software: HashSet<String>,
    inline_deps_cache: HashMap<String, Vec<DependencyRecord>>,
    tree_state: ListState,

    detail: Option<DetailCache>,
    detail_scroll: u16,
    inspector_visible: bool,
    inspector_dock: InspectorDock,
    inspector_pct: u16,
}

struct HistoryTabState {
    source_filter: Option<SourceKind>,
    event_type_filter: Option<EventType>,
    time_range: HistoryTimeRange,
    sort_by: EventSortBy,
    sort_dir: SortDir,
    search_query: String,
    columns: HistoryColumns,

    events: Vec<EventRecord>,
    event_state: ListState,
}

struct SnapshotsTabState {
    sort_by: SnapshotSortBy,
    sort_dir: SortDir,
    search_query: String,
    diff_current: bool,

    snapshots: Vec<SnapshotRecord>,
    snap_state: ListState,
    snap_diff: Option<SnapshotDiff>,
    diff_scroll: u16,
    diff_pct: u16,
}

// Modal items for strictly separated Filter (f), Sort (s), and View (v) dialogs
#[derive(Debug, Clone)]
enum ModalItem {
    Heading(&'static str),
    // Software Filter
    SwScope(SoftwareScope),
    SwGroup(GroupMode),
    SwSource(Option<SourceKind>, usize),
    SwResetFilters,
    // History Filter
    HistAction(Option<EventType>),
    HistTimeRange(HistoryTimeRange),
    HistSource(Option<SourceKind>, usize),
    HistResetFilters,
    // Snapshot Filter
    SnapDiffMode(bool),
    SnapClearSearch,
    // Sort Direction & Field (per active tab)
    Direction(SortDir),
    SwSort(SortBy),
    HistSort(EventSortBy),
    SnapSort(SnapshotSortBy),
    // Software View Presets, Inspector & Columns
    SwToggleInspector,
    SwInspectorDock(InspectorDock),
    SwInspectorResize(i16),
    SwPreset(SoftwareViewPreset),
    SwColumn(SoftwareColId),
    // History Columns
    HistColumn(HistoryColId),
}

struct AppState<'a> {
    db: &'a mut Database,
    config: &'a mut Config,
    persist_prefs: bool,
    tab: ActiveTab,
    focus: FocusPane,
    input_mode: InputMode,
    input_buf: String,
    status_msg: String,

    sw: SoftwareTabState,
    hist: HistoryTabState,
    snaps: SnapshotsTabState,

    // Active modal state (used by Filter, Sort, View modals)
    modal_title: String,
    modal_items: Vec<ModalItem>,
    modal_cursor: usize,

    // Remove modal state
    remove_plan: Option<RemovalPlan>,
    remove_cursor: usize,

    stats: StatsSummary,
}

impl<'a> AppState<'a> {
    fn new(db: &'a mut Database, config: &'a mut Config, persist_prefs: bool) -> Result<Self> {
        let stats = db.get_stats()?;
        let mut collapsed_groups = HashSet::new();
        collapsed_groups.insert(format!("cat:{}", Category::Libraries.as_str()));

        let prefs = config.tui.clone();
        let view_preset = SoftwareViewPreset::from_key(&prefs.view_preset);
        let columns = if view_preset == SoftwareViewPreset::Custom {
            SoftwareColumns {
                source: prefs.col_source,
                version: prefs.col_version,
                description: prefs.col_description,
                age: prefs.col_age,
                opens: prefs.col_opens,
                last_used: prefs.col_last_used,
                runtime: prefs.col_runtime,
                installed: prefs.col_installed,
                updated: prefs.col_updated,
                size: prefs.col_size,
                category: prefs.col_category,
            }
        } else {
            SoftwareColumns::from_preset(view_preset)
        };
        let hist_columns = HistoryColumns {
            timestamp: prefs.hist_timestamp,
            source: prefs.hist_source,
            action: prefs.hist_action,
            version: prefs.hist_version,
            origin: prefs.hist_origin,
        };

        let mut app = Self {
            db,
            config,
            persist_prefs,
            tab: ActiveTab::Software,
            focus: FocusPane::List,
            input_mode: InputMode::Normal,
            input_buf: String::new(),
            status_msg: "Tip: [f] Filter · [s] Sort (▲/▼) · [v] Views/Layout · [i] Inspector · [/] Search"
                .to_string(),
            sw: SoftwareTabState {
                scope: SoftwareScope::MySoftware,
                group_mode: GroupMode::Category,
                source_filter: None,
                sort_by: SortBy::Name,
                sort_dir: SortDir::Asc,
                search_query: String::new(),
                unused_days: 30,
                view_preset,
                columns,
                software: Vec::new(),
                tree_rows: Vec::new(),
                collapsed_groups,
                expanded_software: HashSet::new(),
                inline_deps_cache: HashMap::new(),
                tree_state: ListState::default(),
                detail: None,
                detail_scroll: 0,
                inspector_visible: prefs.inspector_visible,
                inspector_dock: InspectorDock::from_key(&prefs.inspector_dock),
                inspector_pct: prefs.inspector_pct.clamp(20, 75),
            },
            hist: HistoryTabState {
                source_filter: None,
                event_type_filter: None,
                time_range: HistoryTimeRange::AllTime,
                sort_by: EventSortBy::Timestamp,
                sort_dir: SortDir::Desc,
                search_query: String::new(),
                columns: hist_columns,
                events: Vec::new(),
                event_state: ListState::default(),
            },
            snaps: SnapshotsTabState {
                sort_by: SnapshotSortBy::Created,
                sort_dir: SortDir::Desc,
                search_query: String::new(),
                diff_current: false,
                snapshots: Vec::new(),
                snap_state: ListState::default(),
                snap_diff: None,
                diff_scroll: 0,
                diff_pct: prefs.diff_pct.clamp(25, 80),
            },
            modal_title: String::new(),
            modal_items: Vec::new(),
            modal_cursor: 1,
            remove_plan: None,
            remove_cursor: 0,
            stats,
        };
        app.reload_all()?;
        Ok(app)
    }

    fn save_tui_prefs(&mut self) {
        self.config.tui = TuiPrefs {
            view_preset: self.sw.view_preset.as_key().to_string(),
            col_source: self.sw.columns.source,
            col_version: self.sw.columns.version,
            col_description: self.sw.columns.description,
            col_age: self.sw.columns.age,
            col_opens: self.sw.columns.opens,
            col_last_used: self.sw.columns.last_used,
            col_runtime: self.sw.columns.runtime,
            col_installed: self.sw.columns.installed,
            col_updated: self.sw.columns.updated,
            col_size: self.sw.columns.size,
            col_category: self.sw.columns.category,
            inspector_visible: self.sw.inspector_visible,
            inspector_dock: self.sw.inspector_dock.as_key().to_string(),
            inspector_pct: self.sw.inspector_pct,
            diff_pct: self.snaps.diff_pct,
            hist_timestamp: self.hist.columns.timestamp,
            hist_source: self.hist.columns.source,
            hist_action: self.hist.columns.action,
            hist_version: self.hist.columns.version,
            hist_origin: self.hist.columns.origin,
        };
        if self.persist_prefs {
            let _ = self.config.save();
        }
    }

    fn reload_all(&mut self) -> Result<()> {
        self.stats = self.db.get_stats()?;
        self.reload_software()?;
        self.reload_history()?;
        self.reload_snapshots()?;
        Ok(())
    }

    fn reload_software(&mut self) -> Result<()> {
        let now_ts = Utc::now().timestamp();
        let search_opt = if self.sw.search_query.trim().is_empty() {
            None
        } else {
            Some(self.sw.search_query.trim().to_string())
        };

        let mut rows = match self.sw.scope {
            SoftwareScope::MySoftware => self.db.list_software(&ListFilter {
                source: self.sw.source_filter,
                include_removed: false,
                explicit_only: true,
                search: search_opt,
                sort: self.sw.sort_by,
                sort_dir: Some(self.sw.sort_dir),
            })?,
            SoftwareScope::Everything => self.db.list_software(&ListFilter {
                source: self.sw.source_filter,
                include_removed: false,
                explicit_only: false,
                search: search_opt,
                sort: self.sw.sort_by,
                sort_dir: Some(self.sw.sort_dir),
            })?,
            SoftwareScope::Unused => {
                let mut rows = self
                    .db
                    .list_unused(self.sw.unused_days, false, true, now_ts)?;
                if let Some(src) = self.sw.source_filter {
                    rows.retain(|r| r.source == src);
                }
                if let Some(ref q) = search_opt {
                    let ql = q.to_ascii_lowercase();
                    rows.retain(|r| {
                        r.name.to_ascii_lowercase().contains(&ql)
                            || r.description
                                .as_deref()
                                .unwrap_or("")
                                .to_ascii_lowercase()
                                .contains(&ql)
                    });
                }
                rows
            }
            SoftwareScope::Removed => {
                let mut rows = self.db.list_software(&ListFilter {
                    source: self.sw.source_filter,
                    include_removed: true,
                    explicit_only: false,
                    search: search_opt,
                    sort: self.sw.sort_by,
                    sort_dir: Some(self.sw.sort_dir),
                })?;
                rows.retain(|r| r.status == SoftwareStatus::Removed);
                rows
            }
        };

        sort_software_records(&mut rows, self.sw.sort_by, self.sw.sort_dir);
        self.sw.software = rows;
        self.rebuild_tree(false)?;
        Ok(())
    }

    fn rebuild_tree(&mut self, preserve_selection: bool) -> Result<()> {
        let prev_sel = self.sw.tree_state.selected();
        let mut rows = Vec::new();
        let searching = !self.sw.search_query.trim().is_empty();

        match self.sw.group_mode {
            GroupMode::Flat => {
                for idx in 0..self.sw.software.len() {
                    let sid = self.sw.software[idx].id.clone();
                    let expanded = self.sw.expanded_software.contains(&sid);
                    rows.push(TreeRow::Software {
                        rec_idx: idx,
                        indent: 0,
                        expanded,
                    });
                    if expanded {
                        self.push_inline_deps(&mut rows, &sid, 2)?;
                    }
                }
            }
            GroupMode::Category => {
                let mut buckets: BTreeMap<Category, Vec<usize>> = BTreeMap::new();
                for (idx, rec) in self.sw.software.iter().enumerate() {
                    buckets.entry(rec.category).or_default().push(idx);
                }
                for (cat, indices) in buckets {
                    let key = format!("cat:{}", cat.as_str());
                    let collapsed = !searching && self.sw.collapsed_groups.contains(&key);
                    let total_size: i64 = indices
                        .iter()
                        .filter_map(|&i| self.sw.software[i].size_bytes)
                        .sum();
                    let explicit_count = indices
                        .iter()
                        .filter(|&&i| self.sw.software[i].install_reason == InstallReason::Explicit)
                        .count();
                    rows.push(TreeRow::Group {
                        key,
                        label: cat.label().to_string(),
                        count: indices.len(),
                        explicit_count,
                        total_size,
                        collapsed,
                    });
                    if !collapsed {
                        for idx in indices {
                            let sid = self.sw.software[idx].id.clone();
                            let expanded = self.sw.expanded_software.contains(&sid);
                            rows.push(TreeRow::Software {
                                rec_idx: idx,
                                indent: 2,
                                expanded,
                            });
                            if expanded {
                                self.push_inline_deps(&mut rows, &sid, 4)?;
                            }
                        }
                    }
                }
            }
            GroupMode::Source => {
                let mut buckets: BTreeMap<String, (SourceKind, Vec<usize>)> = BTreeMap::new();
                for (idx, rec) in self.sw.software.iter().enumerate() {
                    buckets
                        .entry(rec.source.as_str().to_string())
                        .or_insert_with(|| (rec.source, Vec::new()))
                        .1
                        .push(idx);
                }
                for (_, (src, indices)) in buckets {
                    let key = format!("src:{}", src.as_str());
                    let collapsed = !searching && self.sw.collapsed_groups.contains(&key);
                    let total_size: i64 = indices
                        .iter()
                        .filter_map(|&i| self.sw.software[i].size_bytes)
                        .sum();
                    let explicit_count = indices
                        .iter()
                        .filter(|&&i| self.sw.software[i].install_reason == InstallReason::Explicit)
                        .count();
                    let label = match src {
                        SourceKind::Pacman => "Arch Official (pacman)",
                        SourceKind::Aur => "AUR / Foreign",
                        SourceKind::Flatpak => "Flatpak",
                        SourceKind::AppImage => "AppImage (Portable)",
                        SourceKind::Portable => "Single-File Executables",
                        SourceKind::Apt => "Debian / APT",
                        SourceKind::Dnf => "Fedora / DNF",
                    };
                    rows.push(TreeRow::Group {
                        key,
                        label: label.to_string(),
                        count: indices.len(),
                        explicit_count,
                        total_size,
                        collapsed,
                    });
                    if !collapsed {
                        for idx in indices {
                            let sid = self.sw.software[idx].id.clone();
                            let expanded = self.sw.expanded_software.contains(&sid);
                            rows.push(TreeRow::Software {
                                rec_idx: idx,
                                indent: 2,
                                expanded,
                            });
                            if expanded {
                                self.push_inline_deps(&mut rows, &sid, 4)?;
                            }
                        }
                    }
                }
            }
            GroupMode::Family => {
                let mut counts: HashMap<String, usize> = HashMap::new();
                for rec in &self.sw.software {
                    if let Some(prefix) = extract_family_prefix(&rec.name) {
                        *counts.entry(prefix).or_insert(0) += 1;
                    }
                }
                let mut families: BTreeMap<String, Vec<usize>> = BTreeMap::new();
                let mut standalone: Vec<usize> = Vec::new();
                for (idx, rec) in self.sw.software.iter().enumerate() {
                    if let Some(prefix) = extract_family_prefix(&rec.name) {
                        if counts.get(&prefix).copied().unwrap_or(0) >= 2 {
                            families.entry(prefix).or_default().push(idx);
                            continue;
                        }
                    }
                    standalone.push(idx);
                }

                for (prefix, indices) in families {
                    let key = format!("fam:{}", prefix);
                    let collapsed = !searching && self.sw.collapsed_groups.contains(&key);
                    let total_size: i64 = indices
                        .iter()
                        .filter_map(|&i| self.sw.software[i].size_bytes)
                        .sum();
                    let explicit_count = indices
                        .iter()
                        .filter(|&&i| self.sw.software[i].install_reason == InstallReason::Explicit)
                        .count();
                    rows.push(TreeRow::Group {
                        key,
                        label: format!("{}-*", prefix),
                        count: indices.len(),
                        explicit_count,
                        total_size,
                        collapsed,
                    });
                    if !collapsed {
                        for idx in indices {
                            let sid = self.sw.software[idx].id.clone();
                            let expanded = self.sw.expanded_software.contains(&sid);
                            rows.push(TreeRow::Software {
                                rec_idx: idx,
                                indent: 2,
                                expanded,
                            });
                            if expanded {
                                self.push_inline_deps(&mut rows, &sid, 4)?;
                            }
                        }
                    }
                }

                if !standalone.is_empty() {
                    let key = "fam:__standalone".to_string();
                    let collapsed = !searching && self.sw.collapsed_groups.contains(&key);
                    let total_size: i64 = standalone
                        .iter()
                        .filter_map(|&i| self.sw.software[i].size_bytes)
                        .sum();
                    let explicit_count = standalone
                        .iter()
                        .filter(|&&i| self.sw.software[i].install_reason == InstallReason::Explicit)
                        .count();
                    rows.push(TreeRow::Group {
                        key,
                        label: "Standalone".to_string(),
                        count: standalone.len(),
                        explicit_count,
                        total_size,
                        collapsed,
                    });
                    if !collapsed {
                        for idx in standalone {
                            let sid = self.sw.software[idx].id.clone();
                            let expanded = self.sw.expanded_software.contains(&sid);
                            rows.push(TreeRow::Software {
                                rec_idx: idx,
                                indent: 2,
                                expanded,
                            });
                            if expanded {
                                self.push_inline_deps(&mut rows, &sid, 4)?;
                            }
                        }
                    }
                }
            }
        }

        self.sw.tree_rows = rows;
        if self.sw.tree_rows.is_empty() {
            self.sw.tree_state.select(None);
            self.sw.detail = None;
        } else {
            let next = if preserve_selection {
                prev_sel
                    .unwrap_or(0)
                    .min(self.sw.tree_rows.len().saturating_sub(1))
            } else if self.sw.tree_rows.len() > 1
                && matches!(self.sw.tree_rows[1], TreeRow::Software { .. })
            {
                1
            } else {
                0
            };
            self.sw.tree_state.select(Some(next));
            self.sync_inspector_to_selection()?;
        }
        Ok(())
    }

    fn push_inline_deps(
        &mut self,
        rows: &mut Vec<TreeRow>,
        software_id: &str,
        indent: usize,
    ) -> Result<()> {
        if !self.sw.inline_deps_cache.contains_key(software_id) {
            let deps = self.db.get_dependencies(software_id)?;
            self.sw
                .inline_deps_cache
                .insert(software_id.to_string(), deps);
        }
        let deps: Vec<DependencyRecord> = self
            .sw
            .inline_deps_cache
            .get(software_id)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|d| {
                matches!(
                    d.dep_kind,
                    DepKind::Runtime
                        | DepKind::SharedLib
                        | DepKind::ConfigDir
                        | DepKind::DataDir
                        | DepKind::CacheDir
                )
            })
            .collect();

        let total = deps.len();
        if total == 0 {
            rows.push(TreeRow::DepChild {
                dep_name: "(no tracked dependencies)".to_string(),
                dep_kind: DepKind::Runtime,
                dep_description: None,
                dep_software_id: None,
                is_last: true,
                indent,
            });
            return Ok(());
        }

        for (i, d) in deps.into_iter().take(25).enumerate() {
            rows.push(TreeRow::DepChild {
                dep_name: d.dep_name,
                dep_kind: d.dep_kind,
                dep_description: d.dep_description,
                dep_software_id: d.dep_software_id,
                is_last: i + 1 == total.min(25),
                indent,
            });
        }
        Ok(())
    }

    fn sync_inspector_to_selection(&mut self) -> Result<()> {
        let Some(sel) = self.sw.tree_state.selected() else {
            return Ok(());
        };
        let Some(row) = self.sw.tree_rows.get(sel).cloned() else {
            return Ok(());
        };
        match row {
            TreeRow::Software { rec_idx, .. } => {
                if let Some(rec) = self.sw.software.get(rec_idx).cloned() {
                    self.load_inspector_for(&rec)?;
                }
            }
            TreeRow::DepChild {
                dep_software_id: Some(ref sid),
                ..
            } => {
                let matches = self.db.find_software(sid)?;
                if let Some(rec) = matches.into_iter().next() {
                    self.load_inspector_for(&rec)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn load_inspector_for(&mut self, rec: &SoftwareRecord) -> Result<()> {
        if self
            .sw
            .detail
            .as_ref()
            .map(|d| d.software.id == rec.id)
            .unwrap_or(false)
        {
            return Ok(());
        }
        let events = self.db.list_events(&EventFilter {
            software_id: Some(rec.id.clone()),
            limit: 30,
            ..Default::default()
        })?;
        let deps = self.db.get_dependencies(&rec.id)?;
        let rdeps = self.db.get_reverse_dependencies(&rec.name)?;
        let bins = self.db.get_binaries(&rec.id)?;

        let mut stored_data = Vec::new();
        let mut seen_paths: HashSet<PathBuf> = HashSet::new();
        for d in &deps {
            if matches!(
                d.dep_kind,
                DepKind::ConfigDir | DepKind::DataDir | DepKind::CacheDir
            ) {
                let p = PathBuf::from(&d.dep_name);
                if p.exists() && seen_paths.insert(p.clone()) {
                    let sz = compute_path_size(&p);
                    stored_data.push((p, d.dep_kind, sz));
                }
            }
        }
        for d in discover_stored_data_live(&rec.name, rec.install_path.as_deref()) {
            let p = PathBuf::from(&d.dep_name);
            if p.exists() && seen_paths.insert(p.clone()) {
                let sz = compute_path_size(&p);
                stored_data.push((p, d.dep_kind, sz));
            }
        }
        stored_data.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));

        self.sw.detail = Some(DetailCache {
            software: rec.clone(),
            events,
            deps,
            rdeps,
            bins,
            stored_data,
        });
        self.sw.detail_scroll = 0;
        Ok(())
    }

    fn reload_history(&mut self) -> Result<()> {
        let now_ts = Utc::now().timestamp();
        self.hist.events = self.db.list_events(&EventFilter {
            software_id: None,
            software_query: if self.hist.search_query.trim().is_empty() {
                None
            } else {
                Some(self.hist.search_query.trim().to_string())
            },
            source: self.hist.source_filter,
            event_type: self.hist.event_type_filter,
            since: self.hist.time_range.since_ts(now_ts),
            sort_by: self.hist.sort_by,
            sort_dir: Some(self.hist.sort_dir),
            limit: 500,
        })?;
        if self.hist.events.is_empty() {
            self.hist.event_state.select(None);
        } else {
            let cur = self.hist.event_state.selected().unwrap_or(0);
            self.hist
                .event_state
                .select(Some(cur.min(self.hist.events.len().saturating_sub(1))));
        }
        Ok(())
    }

    fn reload_snapshots(&mut self) -> Result<()> {
        let mut snaps = self.db.list_snapshots()?;
        if !self.snaps.search_query.trim().is_empty() {
            let q = self.snaps.search_query.trim().to_ascii_lowercase();
            snaps.retain(|s| {
                s.label
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&q)
                    || format!("#{}", s.id).contains(&q)
            });
        }
        snaps.sort_by(|a, b| {
            let ord = match self.snaps.sort_by {
                SnapshotSortBy::Created => a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)),
                SnapshotSortBy::InstalledCount => {
                    a.installed_count.cmp(&b.installed_count).then(a.id.cmp(&b.id))
                }
                SnapshotSortBy::Label => a
                    .label
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .cmp(&b.label.as_deref().unwrap_or("").to_ascii_lowercase())
                    .then(a.id.cmp(&b.id)),
            };
            match self.snaps.sort_dir {
                SortDir::Asc => ord,
                SortDir::Desc => ord.reverse(),
            }
        });
        self.snaps.snapshots = snaps;
        if self.snaps.snapshots.is_empty() {
            self.snaps.snap_state.select(None);
            self.snaps.snap_diff = None;
        } else {
            let cur = self.snaps.snap_state.selected().unwrap_or(0);
            self.snaps
                .snap_state
                .select(Some(cur.min(self.snaps.snapshots.len().saturating_sub(1))));
            self.refresh_snap_diff()?;
        }
        Ok(())
    }

    fn refresh_snap_diff(&mut self) -> Result<()> {
        let Some(idx) = self.snaps.snap_state.selected() else {
            self.snaps.snap_diff = None;
            return Ok(());
        };
        let Some(selected) = self.snaps.snapshots.get(idx) else {
            self.snaps.snap_diff = None;
            return Ok(());
        };
        self.snaps.diff_scroll = 0;
        if self.snaps.diff_current {
            self.snaps.snap_diff = Some(self.db.diff_snapshots(selected.id, None)?);
        } else {
            // Find chronological predecessor (largest snapshot id < selected.id)
            let prev_id = self
                .snaps
                .snapshots
                .iter()
                .filter(|s| s.id < selected.id)
                .map(|s| s.id)
                .max();
            if let Some(pid) = prev_id {
                self.snaps.snap_diff = Some(self.db.diff_snapshots(pid, Some(selected.id))?);
            } else {
                self.snaps.snap_diff = Some(self.db.diff_snapshots(selected.id, None)?);
            }
        }
        Ok(())
    }

    fn toggle_selected_expand(&mut self, expand_only: Option<bool>) -> Result<()> {
        let Some(sel) = self.sw.tree_state.selected() else {
            return Ok(());
        };
        let Some(row) = self.sw.tree_rows.get(sel).cloned() else {
            return Ok(());
        };

        match row {
            TreeRow::Group { key, collapsed, .. } => {
                let should_collapse = match expand_only {
                    Some(true) => false,
                    Some(false) => true,
                    None => !collapsed,
                };
                if should_collapse {
                    self.sw.collapsed_groups.insert(key);
                } else {
                    self.sw.collapsed_groups.remove(&key);
                }
                self.rebuild_tree(true)?;
            }
            TreeRow::Software {
                rec_idx, expanded, ..
            } => {
                if let Some(rec) = self.sw.software.get(rec_idx) {
                    let sid = rec.id.clone();
                    match expand_only {
                        Some(true) => {
                            self.sw.expanded_software.insert(sid);
                            self.rebuild_tree(true)?;
                        }
                        Some(false) => {
                            if expanded {
                                self.sw.expanded_software.remove(&sid);
                                self.rebuild_tree(true)?;
                            } else {
                                for i in (0..sel).rev() {
                                    if matches!(self.sw.tree_rows[i], TreeRow::Group { .. }) {
                                        self.sw.tree_state.select(Some(i));
                                        break;
                                    }
                                }
                            }
                        }
                        None => {
                            if expanded {
                                self.sw.expanded_software.remove(&sid);
                            } else {
                                self.sw.expanded_software.insert(sid);
                            }
                            self.rebuild_tree(true)?;
                        }
                    }
                }
            }
            TreeRow::DepChild { .. } => {
                if expand_only == Some(false) {
                    for i in (0..sel).rev() {
                        if matches!(self.sw.tree_rows[i], TreeRow::Software { .. }) {
                            self.sw.tree_state.select(Some(i));
                            self.sync_inspector_to_selection()?;
                            break;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn collapse_all_groups(&mut self, collapse: bool) -> Result<()> {
        if collapse {
            self.sw.expanded_software.clear();
            for row in &self.sw.tree_rows {
                if let TreeRow::Group { key, .. } = row {
                    self.sw.collapsed_groups.insert(key.clone());
                }
            }
            if self.sw.group_mode == GroupMode::Family {
                let mut counts: HashMap<String, usize> = HashMap::new();
                for rec in &self.sw.software {
                    if let Some(p) = extract_family_prefix(&rec.name) {
                        *counts.entry(p).or_insert(0) += 1;
                    }
                }
                for (p, c) in counts {
                    if c >= 2 {
                        self.sw.collapsed_groups.insert(format!("fam:{}", p));
                    }
                }
                self.sw
                    .collapsed_groups
                    .insert("fam:__standalone".to_string());
            }
        } else {
            self.sw.collapsed_groups.clear();
        }
        self.rebuild_tree(true)?;
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Isolated Per-Tab Modals: Filter (f), Sort (s), View & Columns (v)
    // -----------------------------------------------------------------------

    fn open_filter_modal(&mut self) {
        let mut items = Vec::new();
        match self.tab {
            ActiveTab::Software => {
                self.modal_title = " Software Filter & Grouping ".to_string();
                items.push(ModalItem::Heading("SCOPE"));
                items.push(ModalItem::SwScope(SoftwareScope::MySoftware));
                items.push(ModalItem::SwScope(SoftwareScope::Everything));
                items.push(ModalItem::SwScope(SoftwareScope::Unused));
                items.push(ModalItem::SwScope(SoftwareScope::Removed));

                items.push(ModalItem::Heading("GROUP BY (Collapsible)"));
                items.push(ModalItem::SwGroup(GroupMode::Category));
                items.push(ModalItem::SwGroup(GroupMode::Family));
                items.push(ModalItem::SwGroup(GroupMode::Source));
                items.push(ModalItem::SwGroup(GroupMode::Flat));

                items.push(ModalItem::Heading("SOURCE"));
                items.push(ModalItem::SwSource(None, self.stats.installed_total as usize));
                for (src, cnt) in &self.stats.by_source {
                    if *cnt > 0 {
                        items.push(ModalItem::SwSource(Some(*src), *cnt as usize));
                    }
                }

                items.push(ModalItem::Heading("ACTIONS"));
                items.push(ModalItem::SwResetFilters);
            }
            ActiveTab::History => {
                self.modal_title = " History Filter ".to_string();
                items.push(ModalItem::Heading("ACTION"));
                items.push(ModalItem::HistAction(None));
                items.push(ModalItem::HistAction(Some(EventType::Installed)));
                items.push(ModalItem::HistAction(Some(EventType::Upgraded)));
                items.push(ModalItem::HistAction(Some(EventType::Downgraded)));
                items.push(ModalItem::HistAction(Some(EventType::Reinstalled)));
                items.push(ModalItem::HistAction(Some(EventType::Removed)));
                items.push(ModalItem::HistAction(Some(EventType::Discovered)));
                items.push(ModalItem::HistAction(Some(EventType::Modified)));

                items.push(ModalItem::Heading("TIME RANGE"));
                items.push(ModalItem::HistTimeRange(HistoryTimeRange::AllTime));
                items.push(ModalItem::HistTimeRange(HistoryTimeRange::Last24h));
                items.push(ModalItem::HistTimeRange(HistoryTimeRange::Last7d));
                items.push(ModalItem::HistTimeRange(HistoryTimeRange::Last30d));
                items.push(ModalItem::HistTimeRange(HistoryTimeRange::Last90d));

                items.push(ModalItem::Heading("SOURCE"));
                items.push(ModalItem::HistSource(None, self.stats.events_total as usize));
                for (src, cnt) in &self.stats.by_source {
                    if *cnt > 0 {
                        items.push(ModalItem::HistSource(Some(*src), *cnt as usize));
                    }
                }

                items.push(ModalItem::Heading("ACTIONS"));
                items.push(ModalItem::HistResetFilters);
            }
            ActiveTab::Snapshots => {
                self.modal_title = " Snapshots Filter & Compare ".to_string();
                items.push(ModalItem::Heading("DIFF COMPARISON TARGET"));
                items.push(ModalItem::SnapDiffMode(false));
                items.push(ModalItem::SnapDiffMode(true));
                if !self.snaps.search_query.is_empty() {
                    items.push(ModalItem::Heading("ACTIVE SEARCH"));
                    items.push(ModalItem::SnapClearSearch);
                }
            }
        }
        self.modal_items = items;
        self.modal_cursor = 1;
        self.input_mode = InputMode::FilterMenu;
    }

    fn open_sort_modal(&mut self) {
        let mut items = Vec::new();
        items.push(ModalItem::Heading("DIRECTION (d to flip)"));
        items.push(ModalItem::Direction(SortDir::Asc));
        items.push(ModalItem::Direction(SortDir::Desc));

        match self.tab {
            ActiveTab::Software => {
                self.modal_title = " Software Sort ".to_string();
                items.push(ModalItem::Heading("SORT BY"));
                items.push(ModalItem::SwSort(SortBy::Name));
                items.push(ModalItem::SwSort(SortBy::Opens));
                items.push(ModalItem::SwSort(SortBy::Used));
                items.push(ModalItem::SwSort(SortBy::Runtime));
                items.push(ModalItem::SwSort(SortBy::Installed));
                items.push(ModalItem::SwSort(SortBy::Updated));
                items.push(ModalItem::SwSort(SortBy::Size));
            }
            ActiveTab::History => {
                self.modal_title = " History Sort ".to_string();
                items.push(ModalItem::Heading("SORT BY"));
                items.push(ModalItem::HistSort(EventSortBy::Timestamp));
                items.push(ModalItem::HistSort(EventSortBy::Software));
                items.push(ModalItem::HistSort(EventSortBy::Action));
                items.push(ModalItem::HistSort(EventSortBy::Source));
            }
            ActiveTab::Snapshots => {
                self.modal_title = " Snapshots Sort ".to_string();
                items.push(ModalItem::Heading("SORT BY"));
                items.push(ModalItem::SnapSort(SnapshotSortBy::Created));
                items.push(ModalItem::SnapSort(SnapshotSortBy::InstalledCount));
                items.push(ModalItem::SnapSort(SnapshotSortBy::Label));
            }
        }
        self.modal_items = items;
        self.modal_cursor = 4.min(self.modal_items.len().saturating_sub(1));
        self.input_mode = InputMode::SortMenu;
    }

    fn open_view_modal(&mut self) {
        let mut items = Vec::new();
        match self.tab {
            ActiveTab::Software => {
                self.modal_title = " Software Views, Layout & Headers ".to_string();
                items.push(ModalItem::Heading("INSPECTOR PANEL"));
                items.push(ModalItem::SwToggleInspector);
                items.push(ModalItem::SwInspectorDock(InspectorDock::Right));
                items.push(ModalItem::SwInspectorDock(InspectorDock::Bottom));
                items.push(ModalItem::SwInspectorDock(InspectorDock::Left));
                items.push(ModalItem::SwInspectorDock(InspectorDock::Top));
                items.push(ModalItem::SwInspectorResize(5));
                items.push(ModalItem::SwInspectorResize(-5));

                items.push(ModalItem::Heading("VIEW PRESETS"));
                items.push(ModalItem::SwPreset(SoftwareViewPreset::Overview));
                items.push(ModalItem::SwPreset(SoftwareViewPreset::Age));
                items.push(ModalItem::SwPreset(SoftwareViewPreset::Usage));
                items.push(ModalItem::SwPreset(SoftwareViewPreset::Lifecycle));
                items.push(ModalItem::SwPreset(SoftwareViewPreset::Compact));

                items.push(ModalItem::Heading("CUSTOM HEADERS (Space/Enter toggle)"));
                for &col in SoftwareColId::all() {
                    items.push(ModalItem::SwColumn(col));
                }
            }
            ActiveTab::History => {
                self.modal_title = " History Data Headers ".to_string();
                items.push(ModalItem::Heading("VISIBLE COLUMNS (Space/Enter toggle)"));
                for &col in HistoryColId::all() {
                    items.push(ModalItem::HistColumn(col));
                }
            }
            ActiveTab::Snapshots => {
                self.status_msg = "Snapshots already displays all fields (Gen, Date, Count, Label).".to_string();
                return;
            }
        }
        self.modal_items = items;
        self.modal_cursor = 1;
        self.input_mode = InputMode::ViewMenu;
    }

    fn move_modal_cursor(&mut self, delta: isize) {
        if self.modal_items.is_empty() {
            return;
        }
        let len = self.modal_items.len() as isize;
        let mut idx = self.modal_cursor as isize;
        for _ in 0..len {
            idx = (idx + delta).rem_euclid(len);
            if !matches!(self.modal_items[idx as usize], ModalItem::Heading(_)) {
                self.modal_cursor = idx as usize;
                return;
            }
        }
    }

    fn flip_active_sort_dir(&mut self) -> Result<()> {
        match self.tab {
            ActiveTab::Software => {
                self.sw.sort_dir = self.sw.sort_dir.flip();
                self.reload_software()?;
            }
            ActiveTab::History => {
                self.hist.sort_dir = self.hist.sort_dir.flip();
                self.reload_history()?;
            }
            ActiveTab::Snapshots => {
                self.snaps.sort_dir = self.snaps.sort_dir.flip();
                self.reload_snapshots()?;
            }
        }
        Ok(())
    }

    fn apply_modal_selection(&mut self) -> Result<()> {
        let Some(opt) = self.modal_items.get(self.modal_cursor).cloned() else {
            return Ok(());
        };
        match opt {
            ModalItem::Heading(_) => {}
            // --- Software Filter ---
            ModalItem::SwScope(s) => {
                self.sw.scope = s;
                self.reload_software()?;
            }
            ModalItem::SwGroup(g) => {
                let to_family = g == GroupMode::Family && self.sw.group_mode != GroupMode::Family;
                self.sw.group_mode = g;
                if to_family {
                    self.collapse_all_groups(true)?;
                    self.sw.collapsed_groups.remove("fam:__standalone");
                    self.rebuild_tree(false)?;
                } else {
                    self.rebuild_tree(false)?;
                }
            }
            ModalItem::SwSource(src, _) => {
                self.sw.source_filter = src;
                self.reload_software()?;
            }
            ModalItem::SwResetFilters => {
                self.sw.scope = SoftwareScope::MySoftware;
                self.sw.group_mode = GroupMode::Category;
                self.sw.source_filter = None;
                self.sw.search_query.clear();
                self.reload_software()?;
            }
            // --- History Filter ---
            ModalItem::HistAction(a) => {
                self.hist.event_type_filter = a;
                self.reload_history()?;
            }
            ModalItem::HistTimeRange(tr) => {
                self.hist.time_range = tr;
                self.reload_history()?;
            }
            ModalItem::HistSource(src, _) => {
                self.hist.source_filter = src;
                self.reload_history()?;
            }
            ModalItem::HistResetFilters => {
                self.hist.source_filter = None;
                self.hist.event_type_filter = None;
                self.hist.time_range = HistoryTimeRange::AllTime;
                self.hist.search_query.clear();
                self.reload_history()?;
            }
            // --- Snapshot Filter ---
            ModalItem::SnapDiffMode(cur) => {
                self.snaps.diff_current = cur;
                self.refresh_snap_diff()?;
            }
            ModalItem::SnapClearSearch => {
                self.snaps.search_query.clear();
                self.reload_snapshots()?;
            }
            // --- Sort Direction & Field ---
            ModalItem::Direction(dir) => match self.tab {
                ActiveTab::Software => {
                    self.sw.sort_dir = dir;
                    self.reload_software()?;
                }
                ActiveTab::History => {
                    self.hist.sort_dir = dir;
                    self.reload_history()?;
                }
                ActiveTab::Snapshots => {
                    self.snaps.sort_dir = dir;
                    self.reload_snapshots()?;
                }
            },
            ModalItem::SwSort(sort) => {
                if self.sw.sort_by == sort {
                    self.sw.sort_dir = self.sw.sort_dir.flip();
                } else {
                    self.sw.sort_by = sort;
                    self.sw.sort_dir = sort.default_dir();
                }
                self.reload_software()?;
            }
            ModalItem::HistSort(sort) => {
                if self.hist.sort_by == sort {
                    self.hist.sort_dir = self.hist.sort_dir.flip();
                } else {
                    self.hist.sort_by = sort;
                    self.hist.sort_dir = sort.default_dir();
                }
                self.reload_history()?;
            }
            ModalItem::SnapSort(sort) => {
                if self.snaps.sort_by == sort {
                    self.snaps.sort_dir = self.snaps.sort_dir.flip();
                } else {
                    self.snaps.sort_by = sort;
                    self.snaps.sort_dir = sort.default_dir();
                }
                self.reload_snapshots()?;
            }
            // --- Software Inspector, Views & Columns ---
            ModalItem::SwToggleInspector => {
                self.sw.inspector_visible = !self.sw.inspector_visible;
                if !self.sw.inspector_visible {
                    self.focus = FocusPane::List;
                }
                self.save_tui_prefs();
            }
            ModalItem::SwInspectorDock(dock) => {
                self.sw.inspector_dock = dock;
                self.sw.inspector_visible = true;
                self.save_tui_prefs();
            }
            ModalItem::SwInspectorResize(delta) => {
                self.sw.inspector_visible = true;
                self.sw.inspector_pct = (self.sw.inspector_pct as i16 + delta).clamp(20, 75) as u16;
                self.save_tui_prefs();
            }
            ModalItem::SwPreset(preset) => {
                self.sw.view_preset = preset;
                self.sw.columns = SoftwareColumns::from_preset(preset);
                self.save_tui_prefs();
            }
            ModalItem::SwColumn(col) => {
                col.toggle(&mut self.sw.columns);
                self.sw.view_preset = SoftwareViewPreset::Custom;
                self.save_tui_prefs();
            }
            // --- History Columns ---
            ModalItem::HistColumn(col) => {
                col.toggle(&mut self.hist.columns);
                self.save_tui_prefs();
            }
        }
        Ok(())
    }

    fn open_remove_modal(&mut self) -> Result<()> {
        let target_rec = if self.input_mode == InputMode::FullInspector {
            self.sw.detail.as_ref().map(|d| d.software.clone())
        } else if self.tab == ActiveTab::Software {
            self.sw.tree_state.selected().and_then(|sel| {
                match self.sw.tree_rows.get(sel) {
                    Some(TreeRow::Software { rec_idx, .. }) => self.sw.software.get(*rec_idx).cloned(),
                    _ => self.sw.detail.as_ref().map(|d| d.software.clone()),
                }
            })
        } else {
            None
        };

        let Some(rec) = target_rec else {
            self.status_msg = "Select an installed software item to remove.".to_string();
            return Ok(());
        };
        if rec.status == SoftwareStatus::Removed {
            self.status_msg = format!("'{}' is already removed.", rec.name);
            return Ok(());
        }

        let plan = remove::build_removal_plan(self.db, &rec)?;
        self.remove_plan = Some(plan);
        self.remove_cursor = 0;
        self.input_mode = InputMode::RemoveConfirm;
        Ok(())
    }

    fn active_search_query(&self) -> &str {
        match self.tab {
            ActiveTab::Software => &self.sw.search_query,
            ActiveTab::History => &self.hist.search_query,
            ActiveTab::Snapshots => &self.snaps.search_query,
        }
    }

    fn set_active_search_query(&mut self, query: String) -> Result<()> {
        match self.tab {
            ActiveTab::Software => {
                self.sw.search_query = query;
                self.reload_software()?;
            }
            ActiveTab::History => {
                self.hist.search_query = query;
                self.reload_history()?;
            }
            ActiveTab::Snapshots => {
                self.snaps.search_query = query;
                self.reload_snapshots()?;
            }
        }
        Ok(())
    }

    fn move_selection(&mut self, delta: isize) -> Result<()> {
        if self.input_mode == InputMode::FullInspector || self.focus == FocusPane::Inspector {
            match self.tab {
                ActiveTab::Software | ActiveTab::History => {
                    self.sw.detail_scroll =
                        (self.sw.detail_scroll as isize + delta).clamp(0, 500) as u16;
                }
                ActiveTab::Snapshots => {
                    self.snaps.diff_scroll =
                        (self.snaps.diff_scroll as isize + delta).clamp(0, 500) as u16;
                }
            }
            return Ok(());
        }

        match self.tab {
            ActiveTab::Software => {
                step_list(&mut self.sw.tree_state, self.sw.tree_rows.len(), delta);
                self.sync_inspector_to_selection()?;
            }
            ActiveTab::History => {
                step_list(&mut self.hist.event_state, self.hist.events.len(), delta);
            }
            ActiveTab::Snapshots => {
                step_list(&mut self.snaps.snap_state, self.snaps.snapshots.len(), delta);
                self.refresh_snap_diff()?;
            }
        }
        Ok(())
    }
}

fn sort_software_records(rows: &mut [SoftwareRecord], sort_by: SortBy, dir: SortDir) {
    rows.sort_by(|a, b| {
        let ord = match sort_by {
            SortBy::Name => a
                .name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase()),
            SortBy::Installed => a
                .first_installed_at
                .unwrap_or(0)
                .cmp(&b.first_installed_at.unwrap_or(0))
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
            SortBy::Updated => a
                .last_updated_at
                .unwrap_or(0)
                .cmp(&b.last_updated_at.unwrap_or(0))
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
            SortBy::Used => a
                .last_used_at
                .unwrap_or(0)
                .cmp(&b.last_used_at.unwrap_or(0))
                .then_with(|| a.open_count.cmp(&b.open_count))
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
            SortBy::Opens => a
                .open_count
                .cmp(&b.open_count)
                .then_with(|| a.last_used_at.unwrap_or(0).cmp(&b.last_used_at.unwrap_or(0)))
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
            SortBy::Runtime => a
                .total_runtime_secs
                .cmp(&b.total_runtime_secs)
                .then_with(|| a.open_count.cmp(&b.open_count))
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
            SortBy::Size => a
                .size_bytes
                .unwrap_or(0)
                .cmp(&b.size_bytes.unwrap_or(0))
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
        };
        match dir {
            SortDir::Asc => ord,
            SortDir::Desc => ord.reverse(),
        }
    });
}

fn step_list(state: &mut ListState, len: usize, delta: isize) {
    if len == 0 {
        state.select(None);
        return;
    }
    let cur = state.selected().unwrap_or(0) as isize;
    let next = (cur + delta).clamp(0, (len - 1) as isize) as usize;
    state.select(Some(next));
}

// ---------------------------------------------------------------------------
// Terminal Event Loop
// ---------------------------------------------------------------------------

pub fn run_tui(db: &mut Database, config: &mut Config) -> Result<()> {
    if db.get_stats()?.installed_total == 0 {
        let _ = sync::run_sync(db, config);
    }

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = tui_loop(&mut terminal, db, config);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    res
}

fn tui_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    db: &mut Database,
    config: &mut Config,
) -> Result<()> {
    let mut app = AppState::new(db, config, true)?;

    loop {
        terminal.draw(|f| draw_ui(f, &mut app))?;

        if !event::poll(Duration::from_millis(120))? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }

        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            break;
        }

        if !app.status_msg.is_empty() && !app.status_msg.starts_with("Tip:") {
            app.status_msg.clear();
        }

        match app.input_mode {
            InputMode::RemoveConfirm => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => {
                    app.remove_plan = None;
                    app.input_mode = InputMode::Normal;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if let Some(ref plan) = app.remove_plan {
                        if !plan.user_data.is_empty() {
                            app.remove_cursor =
                                (app.remove_cursor + 1).min(plan.user_data.len() - 1);
                        }
                    }
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    app.remove_cursor = app.remove_cursor.saturating_sub(1);
                }
                KeyCode::Char(' ') => {
                    if let Some(ref mut plan) = app.remove_plan {
                        if let Some(item) = plan.user_data.get_mut(app.remove_cursor) {
                            item.selected = !item.selected;
                        }
                    }
                }
                KeyCode::Char('a') => {
                    if let Some(ref mut plan) = app.remove_plan {
                        let any_unselected = plan.user_data.iter().any(|u| !u.selected);
                        for item in &mut plan.user_data {
                            item.selected = any_unselected;
                        }
                    }
                }
                KeyCode::Enter => {
                    if let Some(plan) = app.remove_plan.take() {
                        app.input_mode = InputMode::Normal;
                        let msg = execute_tui_removal(terminal, &mut app, &plan)?;
                        app.status_msg = msg;
                    }
                }
                _ => {}
            },
            InputMode::FilterMenu | InputMode::SortMenu | InputMode::ViewMenu => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => {
                    app.input_mode = InputMode::Normal;
                }
                KeyCode::Char('f') if app.input_mode == InputMode::FilterMenu => {
                    app.input_mode = InputMode::Normal;
                }
                KeyCode::Char('s') if app.input_mode == InputMode::SortMenu => {
                    app.input_mode = InputMode::Normal;
                }
                KeyCode::Char('v') if app.input_mode == InputMode::ViewMenu => {
                    app.input_mode = InputMode::Normal;
                }
                KeyCode::Down | KeyCode::Char('j') => app.move_modal_cursor(1),
                KeyCode::Up | KeyCode::Char('k') => app.move_modal_cursor(-1),
                KeyCode::Char('d') if app.input_mode == InputMode::SortMenu => {
                    app.flip_active_sort_dir()?;
                }
                KeyCode::Enter | KeyCode::Char(' ') => {
                    app.apply_modal_selection()?;
                }
                _ => {}
            },
            InputMode::FullInspector => match key.code {
                KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q') => {
                    app.input_mode = InputMode::Normal;
                    app.focus = FocusPane::List;
                }
                KeyCode::Down | KeyCode::Char('j') => app.move_selection(1)?,
                KeyCode::Up | KeyCode::Char('k') => app.move_selection(-1)?,
                KeyCode::PageDown => app.move_selection(12)?,
                KeyCode::PageUp => app.move_selection(-12)?,
                KeyCode::Char('n') => {
                    if let Some(ref d) = app.sw.detail {
                        app.input_mode = InputMode::EditNote;
                        app.input_buf = d.software.notes.clone().unwrap_or_default();
                    }
                }
                KeyCode::Char('d') | KeyCode::Delete => {
                    app.open_remove_modal()?;
                }
                _ => {}
            },
            InputMode::Search | InputMode::EditNote | InputMode::NewSnapshot => match key.code {
                KeyCode::Esc => {
                    if app.input_mode == InputMode::Search {
                        app.set_active_search_query(String::new())?;
                    }
                    app.input_buf.clear();
                    app.input_mode = InputMode::Normal;
                }
                KeyCode::Enter => {
                    let text = app.input_buf.clone();
                    let mode = app.input_mode;
                    app.input_mode = InputMode::Normal;
                    app.input_buf.clear();
                    match mode {
                        InputMode::Search => {
                            app.set_active_search_query(text)?;
                        }
                        InputMode::EditNote => {
                            if let Some(ref d) = app.sw.detail {
                                let sid = d.software.id.clone();
                                app.db.set_note(&sid, Some(&text))?;
                                app.sw.detail = None;
                                app.reload_software()?;
                                app.status_msg = format!("Saved note on {}", sid);
                            }
                        }
                        InputMode::NewSnapshot => {
                            let label = if text.trim().is_empty() {
                                None
                            } else {
                                Some(text.trim())
                            };
                            let snap = app.db.create_snapshot(label, Utc::now().timestamp())?;
                            app.reload_snapshots()?;
                            app.stats = app.db.get_stats()?;
                            app.status_msg = format!("Created snapshot #{}", snap.id);
                        }
                        _ => {}
                    }
                }
                KeyCode::Backspace => {
                    app.input_buf.pop();
                    if app.input_mode == InputMode::Search {
                        let q = app.input_buf.clone();
                        app.set_active_search_query(q)?;
                    }
                }
                KeyCode::Char(c) => {
                    app.input_buf.push(c);
                    if app.input_mode == InputMode::Search {
                        let q = app.input_buf.clone();
                        app.set_active_search_query(q)?;
                    }
                }
                _ => {}
            },
            InputMode::Normal => match key.code {
                KeyCode::Char('q') => break,
                KeyCode::Char('1') => {
                    app.tab = ActiveTab::Software;
                    app.focus = FocusPane::List;
                }
                KeyCode::Char('2') => {
                    app.tab = ActiveTab::History;
                    app.focus = FocusPane::List;
                }
                KeyCode::Char('3') => {
                    app.tab = ActiveTab::Snapshots;
                    app.focus = FocusPane::List;
                }
                KeyCode::Tab => {
                    let can_focus_inspector = match app.tab {
                        ActiveTab::Software => app.sw.inspector_visible,
                        ActiveTab::Snapshots => true,
                        ActiveTab::History => false,
                    };
                    if can_focus_inspector {
                        app.focus = match app.focus {
                            FocusPane::List => FocusPane::Inspector,
                            FocusPane::Inspector => FocusPane::List,
                        };
                    }
                }
                KeyCode::Char('i') if app.tab == ActiveTab::Software => {
                    app.sw.inspector_visible = !app.sw.inspector_visible;
                    if !app.sw.inspector_visible {
                        app.focus = FocusPane::List;
                    }
                    app.save_tui_prefs();
                }
                KeyCode::Char('I') if app.tab == ActiveTab::Software => {
                    if !app.sw.inspector_visible {
                        app.sw.inspector_visible = true;
                    } else {
                        app.sw.inspector_dock = app.sw.inspector_dock.next();
                    }
                    app.save_tui_prefs();
                }
                KeyCode::Char('+') | KeyCode::Char('=') | KeyCode::Char('>') => match app.tab {
                    ActiveTab::Software if app.sw.inspector_visible => {
                        app.sw.inspector_pct = (app.sw.inspector_pct + 5).min(75);
                        app.save_tui_prefs();
                    }
                    ActiveTab::Snapshots => {
                        app.snaps.diff_pct = (app.snaps.diff_pct + 5).min(80);
                        app.save_tui_prefs();
                    }
                    _ => {}
                },
                KeyCode::Char('-') | KeyCode::Char('<') => match app.tab {
                    ActiveTab::Software if app.sw.inspector_visible => {
                        app.sw.inspector_pct = app.sw.inspector_pct.saturating_sub(5).max(20);
                        app.save_tui_prefs();
                    }
                    ActiveTab::Snapshots => {
                        app.snaps.diff_pct = app.snaps.diff_pct.saturating_sub(5).max(25);
                        app.save_tui_prefs();
                    }
                    _ => {}
                },
                KeyCode::Esc => {
                    if app.focus == FocusPane::Inspector {
                        app.focus = FocusPane::List;
                    } else if !app.active_search_query().is_empty() {
                        app.set_active_search_query(String::new())?;
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => app.move_selection(1)?,
                KeyCode::Up | KeyCode::Char('k') => app.move_selection(-1)?,
                KeyCode::PageDown => app.move_selection(12)?,
                KeyCode::PageUp => app.move_selection(-12)?,
                KeyCode::Home | KeyCode::Char('g') => app.move_selection(-100_000)?,
                KeyCode::End | KeyCode::Char('G') => app.move_selection(100_000)?,
                KeyCode::Char('/') => {
                    app.input_buf = app.active_search_query().to_string();
                    app.input_mode = InputMode::Search;
                }
                KeyCode::Char('f') => app.open_filter_modal(),
                KeyCode::Char('s') => app.open_sort_modal(),
                KeyCode::Char('v') => app.open_view_modal(),
                KeyCode::Char(' ')
                    if app.tab == ActiveTab::Software && app.focus == FocusPane::List =>
                {
                    app.toggle_selected_expand(None)?;
                }
                KeyCode::Right | KeyCode::Char('l')
                    if app.tab == ActiveTab::Software && app.focus == FocusPane::List =>
                {
                    app.toggle_selected_expand(Some(true))?;
                }
                KeyCode::Left | KeyCode::Char('h')
                    if app.tab == ActiveTab::Software && app.focus == FocusPane::List =>
                {
                    app.toggle_selected_expand(Some(false))?;
                }
                KeyCode::Char('[') if app.tab == ActiveTab::Software => {
                    app.collapse_all_groups(true)?;
                }
                KeyCode::Char(']') if app.tab == ActiveTab::Software => {
                    app.collapse_all_groups(false)?;
                }
                KeyCode::Enter => match app.tab {
                    ActiveTab::Software => {
                        if let Some(sel) = app.sw.tree_state.selected() {
                            match app.sw.tree_rows.get(sel) {
                                Some(TreeRow::Group { .. }) => {
                                    app.toggle_selected_expand(None)?;
                                }
                                Some(TreeRow::Software { .. })
                                | Some(TreeRow::DepChild {
                                    dep_software_id: Some(_),
                                    ..
                                }) => {
                                    app.sync_inspector_to_selection()?;
                                    app.input_mode = InputMode::FullInspector;
                                }
                                _ => {}
                            }
                        }
                    }
                    ActiveTab::History => {
                        if let Some(sel) = app.hist.event_state.selected() {
                            if let Some(ev) = app.hist.events.get(sel) {
                                let matches = app.db.find_software(&ev.software_id)?;
                                if let Some(rec) = matches.into_iter().next() {
                                    app.load_inspector_for(&rec)?;
                                    app.input_mode = InputMode::FullInspector;
                                }
                            }
                        }
                    }
                    ActiveTab::Snapshots => {
                        app.focus = match app.focus {
                            FocusPane::List => FocusPane::Inspector,
                            FocusPane::Inspector => FocusPane::List,
                        };
                    }
                },
                KeyCode::Char('n') if app.tab == ActiveTab::Software => {
                    if let Some(ref d) = app.sw.detail {
                        app.input_mode = InputMode::EditNote;
                        app.input_buf = d.software.notes.clone().unwrap_or_default();
                    }
                }
                KeyCode::Char('d') | KeyCode::Delete if app.tab == ActiveTab::Software => {
                    app.open_remove_modal()?;
                }
                KeyCode::Char('S') => {
                    app.input_mode = InputMode::NewSnapshot;
                    app.input_buf.clear();
                }
                KeyCode::Char('r') => {
                    app.status_msg = "Syncing backends...".to_string();
                    let rep = sync::run_sync(app.db, app.config)?;
                    app.sw.detail = None;
                    app.sw.inline_deps_cache.clear();
                    app.reload_all()?;
                    app.status_msg = format!(
                        "Synced ({}): {} installed, +{} events",
                        rep.backends_run.join(", "),
                        rep.scanned_installed,
                        rep.events_added
                    );
                }
                _ => {}
            },
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Removal Execution & TTY Handoff
// ---------------------------------------------------------------------------

fn execute_tui_removal(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut AppState<'_>,
    plan: &RemovalPlan,
) -> Result<String> {
    let selected_data: Vec<PathBuf> = plan
        .user_data
        .iter()
        .filter(|u| u.selected)
        .map(|u| u.path.clone())
        .collect();

    let message = if plan.method.needs_tty() {
        disable_raw_mode()?;
        execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
        terminal.show_cursor()?;

        println!(
            "\n==> Removing '{}' via: {}\n",
            plan.software.name,
            plan.method.description()
        );
        let msg = match remove::execute_uninstall(plan) {
            Ok(freed_bin) => {
                let mut summary = format!(
                    "Removed '{}' ({})",
                    plan.software.name,
                    format_bytes(freed_bin as i64)
                );
                if !selected_data.is_empty() {
                    println!(
                        "\n==> Deleting {} selected user data path(s)...",
                        selected_data.len()
                    );
                    let outcome = remove::delete_user_data_paths(&selected_data);
                    for p in &outcome.data_deleted {
                        println!("  deleted {}", p.display());
                    }
                    for err in &outcome.errors {
                        eprintln!("  warning: {}", err);
                    }
                    summary.push_str(&format!(
                        " + {} data path(s) ({})",
                        outcome.data_deleted.len(),
                        format_bytes(outcome.bytes_freed as i64)
                    ));
                }
                summary
            }
            Err(e) => {
                eprintln!("\nRemoval did not complete: {}", e);
                format!("Removal aborted/failed for '{}': {}", plan.software.name, e)
            }
        };

        print!("\nPress Enter to return to pkgtrail...");
        let _ = io::stdout().flush();
        let mut line = String::new();
        let _ = io::stdin().read_line(&mut line);

        enable_raw_mode()?;
        execute!(terminal.backend_mut(), EnterAlternateScreen)?;
        terminal.clear()?;
        msg
    } else {
        match remove::execute_uninstall(plan) {
            Ok(freed_bin) => {
                let mut summary = format!(
                    "Deleted '{}' ({})",
                    plan.software.name,
                    format_bytes(freed_bin as i64)
                );
                if !selected_data.is_empty() {
                    let outcome = remove::delete_user_data_paths(&selected_data);
                    summary.push_str(&format!(
                        " + {} data path(s) ({})",
                        outcome.data_deleted.len(),
                        format_bytes(outcome.bytes_freed as i64)
                    ));
                }
                summary
            }
            Err(e) => format!("Failed to delete '{}': {}", plan.software.name, e),
        }
    };

    let _ = sync::run_sync(app.db, app.config);
    app.sw.detail = None;
    app.sw.inline_deps_cache.clear();
    app.reload_all()?;
    Ok(message)
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

fn draw_ui(f: &mut Frame<'_>, app: &mut AppState<'_>) {
    let area = f.area();

    if area.width < 36 || area.height < 10 {
        let msg = format!(
            "pkgtrail\nTerminal too small ({}x{})\nPlease resize to at least 36x10.",
            area.width, area.height
        );
        let p = Paragraph::new(msg)
            .alignment(Alignment::Center)
            .style(Style::default().fg(Color::Yellow));
        f.render_widget(p, area);
        return;
    }

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(6),
            Constraint::Length(1),
        ])
        .split(area);

    draw_top_bar(f, app, outer[0]);
    draw_toolbar(f, app, outer[1]);

    if app.input_mode == InputMode::FullInspector {
        draw_inspector_pane(f, app, outer[2], true);
    } else {
        match app.tab {
            ActiveTab::Software => draw_software_view(f, app, outer[2]),
            ActiveTab::History => draw_history_view(f, app, outer[2]),
            ActiveTab::Snapshots => draw_snapshots_view(f, app, outer[2]),
        }
    }

    draw_footer(f, app, outer[3]);

    match app.input_mode {
        InputMode::FilterMenu | InputMode::SortMenu | InputMode::ViewMenu => {
            draw_generic_modal(f, app, area);
        }
        InputMode::RemoveConfirm => draw_remove_modal(f, app, area),
        _ => {}
    }
}

fn draw_top_bar(f: &mut Frame<'_>, app: &AppState<'_>, area: Rect) {
    let tab_style = |active: bool| {
        if active {
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        }
    };

    let mut left_spans = vec![
        Span::styled(
            " pkgtrail ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        Span::styled(" 1 Software ", tab_style(app.tab == ActiveTab::Software)),
        Span::raw(" "),
        Span::styled(" 2 History ", tab_style(app.tab == ActiveTab::History)),
        Span::raw(" "),
        Span::styled(" 3 Snapshots ", tab_style(app.tab == ActiveTab::Snapshots)),
    ];

    let right_text = if area.width >= 92 {
        format!(
            "{} explicit · {} total · {} ",
            app.stats.explicit_total,
            app.stats.installed_total,
            format_bytes(app.stats.total_size_bytes)
        )
    } else if area.width >= 66 {
        format!(
            "{} explicit · {} total ",
            app.stats.explicit_total, app.stats.installed_total
        )
    } else {
        String::new()
    };

    let left_len: usize = left_spans.iter().map(|s| s.content.chars().count()).sum();
    let avail = area.width as usize;
    if !right_text.is_empty() && avail > left_len + right_text.chars().count() + 1 {
        let pad = avail - left_len - right_text.chars().count();
        left_spans.push(Span::raw(" ".repeat(pad)));
        left_spans.push(Span::styled(right_text, Style::default().fg(Color::DarkGray)));
    }

    f.render_widget(Paragraph::new(Line::from(left_spans)), area);
}

fn sw_sort_label(sort: SortBy) -> &'static str {
    match sort {
        SortBy::Name => "Name",
        SortBy::Installed => "Installed",
        SortBy::Updated => "Updated",
        SortBy::Used => "Last Opened",
        SortBy::Opens => "Opens",
        SortBy::Runtime => "Runtime",
        SortBy::Size => "Size",
    }
}

fn hist_sort_label(sort: EventSortBy) -> &'static str {
    match sort {
        EventSortBy::Timestamp => "Date",
        EventSortBy::Software => "Software",
        EventSortBy::Action => "Action",
        EventSortBy::Source => "Source",
    }
}

fn draw_toolbar(f: &mut Frame<'_>, app: &AppState<'_>, area: Rect) {
    let w = area.width as usize;
    let spans: Vec<Span> = match app.tab {
        ActiveTab::Software => {
            let mut s = vec![
                Span::styled(" [f] ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
                Span::styled(
                    format!("{} · {}", app.sw.scope.short_label(), app.sw.group_mode.short_label()),
                    Style::default().fg(Color::White),
                ),
            ];
            if let Some(src) = app.sw.source_filter {
                s.push(Span::styled(
                    format!(" · {}", src.as_str()),
                    Style::default().fg(Color::Yellow),
                ));
            }
            if w >= 52 {
                s.push(Span::styled(
                    "  [s] ",
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ));
                s.push(Span::styled(
                    format!("{} {}", sw_sort_label(app.sw.sort_by), app.sw.sort_dir.arrow()),
                    Style::default().fg(Color::White),
                ));
            }
            if w >= 72 {
                s.push(Span::styled("  [v] ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)));
                s.push(Span::styled(
                    app.sw.view_preset.short_label(),
                    Style::default().fg(Color::Gray),
                ));
            }
            if w >= 92 {
                let insp = if app.sw.inspector_visible {
                    format!("{} {}%", app.sw.inspector_dock.label(), app.sw.inspector_pct)
                } else {
                    "Off".to_string()
                };
                s.push(Span::styled("  [i] ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)));
                s.push(Span::styled(
                    format!("Insp: {}", insp),
                    Style::default().fg(if app.sw.inspector_visible {
                        Color::Green
                    } else {
                        Color::DarkGray
                    }),
                ));
            }
            if !app.sw.search_query.is_empty() {
                s.push(Span::styled("  [/] ", Style::default().fg(Color::Yellow)));
                s.push(Span::styled(
                    format!("\"{}\"", truncate(&app.sw.search_query, 18)),
                    Style::default().fg(Color::Yellow),
                ));
            }
            s
        }
        ActiveTab::History => {
            let act = app
                .hist
                .event_type_filter
                .map(|e| e.as_str())
                .unwrap_or("All actions");
            let mut s = vec![
                Span::styled(" [f] ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
                Span::styled(
                    format!("{} · {}", act, app.hist.time_range.short_label()),
                    Style::default().fg(Color::White),
                ),
            ];
            if let Some(src) = app.hist.source_filter {
                s.push(Span::styled(
                    format!(" · {}", src.as_str()),
                    Style::default().fg(Color::Yellow),
                ));
            }
            if w >= 58 {
                s.push(Span::styled(
                    "  [s] ",
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ));
                s.push(Span::styled(
                    format!(
                        "{} {}",
                        hist_sort_label(app.hist.sort_by),
                        app.hist.sort_dir.arrow()
                    ),
                    Style::default().fg(Color::White),
                ));
            }
            if w >= 76 {
                s.push(Span::styled("  [v] ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)));
                s.push(Span::styled("Columns", Style::default().fg(Color::Gray)));
            }
            if !app.hist.search_query.is_empty() {
                s.push(Span::styled("  [/] ", Style::default().fg(Color::Yellow)));
                s.push(Span::styled(
                    format!("\"{}\"", truncate(&app.hist.search_query, 18)),
                    Style::default().fg(Color::Yellow),
                ));
            }
            s
        }
        ActiveTab::Snapshots => {
            let mut s = vec![
                Span::styled(" [f] ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
                Span::styled(
                    if app.snaps.diff_current {
                        "Compare: Selected -> Live"
                    } else {
                        "Compare: Previous -> Selected"
                    },
                    Style::default().fg(Color::White),
                ),
            ];
            if w >= 58 {
                s.push(Span::styled(
                    "  [s] ",
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ));
                s.push(Span::styled(
                    format!(
                        "{} {}",
                        app.snaps.sort_by.label(),
                        app.snaps.sort_dir.arrow()
                    ),
                    Style::default().fg(Color::White),
                ));
            }
            if !app.snaps.search_query.is_empty() {
                s.push(Span::styled("  [/] ", Style::default().fg(Color::Yellow)));
                s.push(Span::styled(
                    format!("\"{}\"", truncate(&app.snaps.search_query, 16)),
                    Style::default().fg(Color::Yellow),
                ));
            }
            s
        }
    };

    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn source_color(src: SourceKind) -> Color {
    match src {
        SourceKind::Pacman => Color::Cyan,
        SourceKind::Aur => Color::Magenta,
        SourceKind::Flatpak => Color::Blue,
        SourceKind::AppImage => Color::Green,
        SourceKind::Portable => Color::Yellow,
        SourceKind::Apt => Color::LightRed,
        SourceKind::Dnf => Color::LightBlue,
    }
}

fn event_color(et: EventType) -> Color {
    match et {
        EventType::Installed | EventType::Discovered => Color::Green,
        EventType::Upgraded | EventType::Reinstalled => Color::Cyan,
        EventType::Downgraded | EventType::Modified => Color::Yellow,
        EventType::Removed => Color::Red,
    }
}

// ---------------------------------------------------------------------------
// Tab 1: Software (Dynamic Column Layout + Collapsible Tree + Inspector)
// ---------------------------------------------------------------------------

const COL_GAP: &str = "  ";
const COL_GAP_W: usize = 2;

fn format_cell(text: &str, width: usize, right_align: bool) -> String {
    let trimmed = truncate(text, width);
    let len = trimmed.chars().count();
    let pad = width.saturating_sub(len);
    if right_align {
        format!("{}{}", " ".repeat(pad), trimmed)
    } else {
        format!("{}{}", trimmed, " ".repeat(pad))
    }
}

struct ActiveSwLayout {
    show_source: bool,
    name_w: usize,
    right_cols: Vec<(SoftwareColId, usize)>,
}

fn compute_software_layout(
    cols: &SoftwareColumns,
    inner_w: usize,
    max_indent: usize,
) -> ActiveSwLayout {
    // Keep 1 char right margin so the rightmost column doesn't press against the border
    let usable_w = inner_w.saturating_sub(1);
    let show_source = cols.source && usable_w >= 28;
    // Left prefix: indent + "▸ " (2) + optional ("SRC" (3) + "  " (2))
    let prefix_w = max_indent + 2 + if show_source { 3 + COL_GAP_W } else { 0 };
    let min_name_w = 18usize;

    // Group left-aligned text columns first, then right-aligned metric/date columns,
    // so text never collides with right-aligned values and columns scan cleanly left-to-right.
    let desired: Vec<SoftwareColId> = [
        SoftwareColId::Version,
        SoftwareColId::Category,
        SoftwareColId::Description,
        SoftwareColId::Opens,
        SoftwareColId::LastUsed,
        SoftwareColId::Runtime,
        SoftwareColId::Age,
        SoftwareColId::Installed,
        SoftwareColId::Updated,
        SoftwareColId::Size,
    ]
    .into_iter()
    .filter(|c| c.is_enabled(cols))
    .collect();

    let mut chosen: Vec<(SoftwareColId, usize)> = Vec::new();
    let mut used_right = 0usize;

    for col in desired {
        let col_w = col.width();
        let needed = COL_GAP_W + col_w;
        if prefix_w + min_name_w + used_right + needed <= usable_w {
            chosen.push((col, col_w));
            used_right += needed;
        }
    }

    let remaining = usable_w.saturating_sub(prefix_w + used_right);
    let has_desc = chosen.iter().any(|(c, _)| *c == SoftwareColId::Description);

    let name_w = if has_desc {
        let target_name = (remaining * 2 / 5).clamp(min_name_w, 28);
        let extra_for_desc = remaining.saturating_sub(target_name);
        for (c, w) in &mut chosen {
            if *c == SoftwareColId::Description {
                *w += extra_for_desc;
            }
        }
        target_name
    } else {
        remaining.max(10)
    };

    ActiveSwLayout {
        show_source,
        name_w,
        right_cols: chosen,
    }
}

fn draw_software_view(f: &mut Frame<'_>, app: &mut AppState<'_>, area: Rect) {
    if !app.sw.inspector_visible {
        draw_software_tree(f, app, area);
        return;
    }

    let insp_pct = app.sw.inspector_pct.clamp(20, 75);
    let list_pct = 100u16.saturating_sub(insp_pct);

    // If docked Left/Right on a very narrow terminal, fall back gracefully to Bottom so the list stays usable
    let effective_dock = if matches!(app.sw.inspector_dock, InspectorDock::Left | InspectorDock::Right)
        && area.width < 76
    {
        InspectorDock::Bottom
    } else {
        app.sw.inspector_dock
    };

    match effective_dock {
        InspectorDock::Right => {
            let chunks = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Percentage(list_pct),
                    Constraint::Percentage(insp_pct),
                ])
                .split(area);
            draw_software_tree(f, app, chunks[0]);
            draw_inspector_pane(f, app, chunks[1], false);
        }
        InspectorDock::Left => {
            let chunks = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Percentage(insp_pct),
                    Constraint::Percentage(list_pct),
                ])
                .split(area);
            draw_inspector_pane(f, app, chunks[0], false);
            draw_software_tree(f, app, chunks[1]);
        }
        InspectorDock::Bottom => {
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Percentage(list_pct),
                    Constraint::Percentage(insp_pct),
                ])
                .split(area);
            draw_software_tree(f, app, chunks[0]);
            draw_inspector_pane(f, app, chunks[1], false);
        }
        InspectorDock::Top => {
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Percentage(insp_pct),
                    Constraint::Percentage(list_pct),
                ])
                .split(area);
            draw_inspector_pane(f, app, chunks[0], false);
            draw_software_tree(f, app, chunks[1]);
        }
    }
}

fn draw_software_tree(f: &mut Frame<'_>, app: &mut AppState<'_>, area: Rect) {
    let focused = app.focus == FocusPane::List;
    let border_color = if focused { Color::Cyan } else { Color::DarkGray };

    let title = format!(
        " {} ({} items) ",
        app.sw.scope.label(),
        app.sw.software.len()
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            title,
            Style::default()
                .fg(if focused { Color::Cyan } else { Color::Gray })
                .add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(area);
    f.render_widget(block, area);

    if inner.height < 2 || inner.width < 10 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);

    let max_indent = if app.sw.group_mode == GroupMode::Flat {
        0
    } else {
        2
    };
    let inner_w = inner.width as usize;
    let layout = compute_software_layout(&app.sw.columns, inner_w, max_indent);

    // 1. Render crisp dynamic Column Header row (aligned 1:1 with data rows below)
    let mut header_spans = vec![Span::raw(" ".repeat(max_indent + 2))];
    if layout.show_source {
        header_spans.push(Span::styled(
            format_cell("SRC", 3, false),
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        ));
        header_spans.push(Span::raw(COL_GAP));
    }
    let name_hdr = if app.sw.sort_by == SortBy::Name {
        format!("NAME {}", app.sw.sort_dir.arrow())
    } else {
        "NAME".to_string()
    };
    header_spans.push(Span::styled(
        format_cell(&name_hdr, layout.name_w, false),
        Style::default()
            .fg(if app.sw.sort_by == SortBy::Name {
                Color::Cyan
            } else {
                Color::DarkGray
            })
            .add_modifier(Modifier::BOLD),
    ));

    for (col_id, col_w) in &layout.right_cols {
        let is_sorted = col_id.matches_sort(app.sw.sort_by);
        let hdr = if is_sorted {
            format!("{} {}", col_id.header(), app.sw.sort_dir.arrow())
        } else {
            col_id.header().to_string()
        };
        header_spans.push(Span::raw(COL_GAP));
        header_spans.push(Span::styled(
            format_cell(&hdr, *col_w, col_id.is_right_aligned()),
            Style::default()
                .fg(if is_sorted { Color::Cyan } else { Color::DarkGray })
                .add_modifier(Modifier::BOLD),
        ));
    }
    f.render_widget(Paragraph::new(Line::from(header_spans)), chunks[0]);

    // 2. Render Collapsible Tree rows aligned strictly to layout
    let now_ts = Utc::now().timestamp();
    let items: Vec<ListItem> = app
        .sw
        .tree_rows
        .iter()
        .map(|row| match row {
            TreeRow::Group {
                label,
                count,
                explicit_count,
                total_size,
                collapsed,
                ..
            } => {
                let arrow = if *collapsed { "▸" } else { "▾" };
                let meta = if inner_w >= 54 {
                    if *explicit_count > 0 && *explicit_count < *count {
                        format!(
                            " ({} · {} exp · {})",
                            count,
                            explicit_count,
                            format_bytes(*total_size)
                        )
                    } else {
                        format!(" ({} · {})", count, format_bytes(*total_size))
                    }
                } else {
                    format!(" ({})", count)
                };
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("{} ", arrow),
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        truncate(label, inner_w.saturating_sub(meta.len() + 4)),
                        Style::default()
                            .fg(Color::White)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(meta, Style::default().fg(Color::DarkGray)),
                ]))
            }
            TreeRow::Software {
                rec_idx,
                indent,
                expanded,
            } => {
                let rec = &app.sw.software[*rec_idx];
                let pad = " ".repeat(*indent);
                let arrow = if *expanded { "▾" } else { "▸" };

                let mut spans = vec![
                    Span::raw(pad),
                    Span::styled(
                        format!("{} ", arrow),
                        Style::default().fg(if *expanded {
                            Color::Cyan
                        } else {
                            Color::DarkGray
                        }),
                    ),
                ];

                if layout.show_source {
                    spans.push(Span::styled(
                        format_cell(rec.source.badge(), 3, false),
                        Style::default().fg(source_color(rec.source)),
                    ));
                    spans.push(Span::raw(COL_GAP));
                }

                let name_style = if rec.status == SoftwareStatus::Removed {
                    Style::default().fg(Color::DarkGray)
                } else if rec.install_reason == InstallReason::Explicit {
                    Style::default().fg(Color::White)
                } else {
                    Style::default().fg(Color::Gray)
                };

                spans.push(Span::styled(
                    format_cell(&rec.name, layout.name_w, false),
                    name_style,
                ));

                for (col_id, col_w) in &layout.right_cols {
                    let (val, style) = match col_id {
                        SoftwareColId::Source => (
                            rec.source.badge().to_string(),
                            Style::default().fg(source_color(rec.source)),
                        ),
                        SoftwareColId::Version => (
                            rec.current_version.as_deref().unwrap_or("-").to_string(),
                            Style::default().fg(Color::Gray),
                        ),
                        SoftwareColId::Description => {
                            let txt = rec
                                .notes
                                .as_deref()
                                .or(rec.description.as_deref())
                                .unwrap_or("");
                            let st = if rec.notes.is_some() {
                                Style::default().fg(Color::Yellow)
                            } else {
                                Style::default().fg(Color::DarkGray)
                            };
                            (txt.to_string(), st)
                        }
                        SoftwareColId::Age => (
                            format_age(rec.first_installed_at, now_ts),
                            Style::default().fg(Color::Cyan),
                        ),
                        SoftwareColId::Opens => (
                            rec.open_count.to_string(),
                            if rec.open_count > 0 {
                                Style::default().fg(Color::Green)
                            } else {
                                Style::default().fg(Color::DarkGray)
                            },
                        ),
                        SoftwareColId::LastUsed => (
                            format_ts_date(rec.last_used_at),
                            if rec.last_used_at.is_some() {
                                Style::default().fg(Color::Cyan)
                            } else {
                                Style::default().fg(Color::DarkGray)
                            },
                        ),
                        SoftwareColId::Runtime => (
                            format_duration(rec.total_runtime_secs),
                            if rec.total_runtime_secs > 0 {
                                Style::default().fg(Color::White)
                            } else {
                                Style::default().fg(Color::DarkGray)
                            },
                        ),
                        SoftwareColId::Installed => (
                            format_ts_date(rec.first_installed_at),
                            Style::default().fg(Color::DarkGray),
                        ),
                        SoftwareColId::Updated => (
                            format_ts_date(rec.last_updated_at),
                            Style::default().fg(Color::DarkGray),
                        ),
                        SoftwareColId::Size => (
                            format_bytes(rec.size_bytes.unwrap_or(0)),
                            Style::default().fg(Color::DarkGray),
                        ),
                        SoftwareColId::Category => (
                            rec.category.label().to_string(),
                            Style::default().fg(Color::DarkGray),
                        ),
                    };

                    spans.push(Span::raw(COL_GAP));
                    spans.push(Span::styled(
                        format_cell(&val, *col_w, col_id.is_right_aligned()),
                        style,
                    ));
                }

                ListItem::new(Line::from(spans))
            }
            TreeRow::DepChild {
                dep_name,
                dep_kind,
                dep_description,
                is_last,
                indent,
                ..
            } => {
                let pad = " ".repeat(*indent);
                let branch = if *is_last { "└─ " } else { "├─ " };
                let kind_tag = match dep_kind {
                    DepKind::Runtime => "dep",
                    DepKind::Optional => "opt",
                    DepKind::SharedLib => "lib",
                    DepKind::ConfigDir => "cfg",
                    DepKind::DataDir => "data",
                    DepKind::CacheDir => "cache",
                };
                let avail = inner_w.saturating_sub(*indent + 3 + kind_tag.len() + 4);
                let mut spans = vec![
                    Span::raw(pad),
                    Span::styled(branch, Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        format!("[{}] ", kind_tag),
                        Style::default().fg(Color::DarkGray),
                    ),
                ];
                if let Some(desc) = dep_description {
                    if avail >= 32 {
                        let name_part = truncate(dep_name, 20);
                        let desc_w = avail.saturating_sub(name_part.chars().count() + 3);
                        spans.push(Span::styled(name_part, Style::default().fg(Color::Gray)));
                        spans.push(Span::styled(
                            format!(" - {}", truncate(desc, desc_w)),
                            Style::default().fg(Color::DarkGray),
                        ));
                    } else {
                        spans.push(Span::styled(
                            truncate(dep_name, avail),
                            Style::default().fg(Color::Gray),
                        ));
                    }
                } else {
                    spans.push(Span::styled(
                        truncate(dep_name, avail),
                        Style::default().fg(Color::Gray),
                    ));
                }
                ListItem::new(Line::from(spans))
            }
        })
        .collect();

    let list = List::new(items).highlight_style(
        Style::default()
            .bg(Color::DarkGray)
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    );
    f.render_stateful_widget(list, chunks[1], &mut app.sw.tree_state);
}

fn draw_inspector_pane(f: &mut Frame<'_>, app: &AppState<'_>, area: Rect, full_screen: bool) {
    let focused = full_screen || app.focus == FocusPane::Inspector;
    let border_color = if focused { Color::Cyan } else { Color::DarkGray };
    let title = if full_screen {
        " Inspector (↑/↓ scroll · [n] note · [d] remove · [Esc] close) ".to_string()
    } else if focused {
        format!(
            " Inspector [{} {}% · ↑/↓ scroll · I move · +/- size · i hide · Tab list] ",
            app.sw.inspector_dock.label(),
            app.sw.inspector_pct
        )
    } else {
        format!(
            " Inspector [{} {}% · i hide · I move · +/- size · Tab scroll] ",
            app.sw.inspector_dock.label(),
            app.sw.inspector_pct
        )
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .title(Span::styled(
            title,
            Style::default().fg(if focused { Color::Cyan } else { Color::Gray }),
        ));

    let Some(ref d) = app.sw.detail else {
        f.render_widget(
            Paragraph::new("Select a software entry to see what it does, why it is installed, its stored data, dependencies, and version history.")
                .wrap(Wrap { trim: false })
                .style(Style::default().fg(Color::DarkGray))
                .block(block),
            area,
        );
        return;
    };

    let rec = &d.software;
    let mut lines: Vec<Line> = Vec::new();

    lines.push(Line::from(vec![
        Span::styled(
            rec.name.clone(),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            format!("[{}]", rec.source),
            Style::default().fg(source_color(rec.source)),
        ),
        Span::raw(" "),
        Span::styled(
            format!("[{}]", rec.category.label()),
            Style::default().fg(Color::Gray),
        ),
    ]));

    if let Some(ref desc) = rec.description {
        lines.push(Line::from(Span::styled(
            desc.clone(),
            Style::default().fg(Color::White),
        )));
    }

    lines.push(Line::from(""));
    lines.push(section_line("Why is this installed?"));
    match rec.install_reason {
        InstallReason::Explicit => {
            lines.push(Line::from(Span::styled(
                "  ✓ Installed explicitly by you",
                Style::default().fg(Color::Green),
            )));
        }
        InstallReason::Dependency => {
            if d.rdeps.is_empty() {
                lines.push(Line::from(Span::styled(
                    "  ! Dependency with no installed dependents (possible orphan)",
                    Style::default().fg(Color::Yellow),
                )));
            } else {
                let explicit_parents: Vec<&str> = d
                    .rdeps
                    .iter()
                    .filter(|r| r.install_reason == InstallReason::Explicit)
                    .map(|r| r.name.as_str())
                    .take(8)
                    .collect();
                let all_parents: Vec<&str> =
                    d.rdeps.iter().map(|r| r.name.as_str()).take(8).collect();
                let shown = if !explicit_parents.is_empty() {
                    explicit_parents.join(", ")
                } else {
                    all_parents.join(", ")
                };
                lines.push(Line::from(vec![
                    Span::styled(
                        "  ↳ Auto-installed dependency for: ",
                        Style::default().fg(Color::Yellow),
                    ),
                    Span::styled(shown, Style::default().fg(Color::White)),
                    if d.rdeps.len() > 8 {
                        Span::styled(
                            format!(" (+{} more)", d.rdeps.len() - 8),
                            Style::default().fg(Color::DarkGray),
                        )
                    } else {
                        Span::raw("")
                    },
                ]));
            }
        }
        InstallReason::Unknown => {
            lines.push(Line::from(Span::styled(
                "  • Tracked from history/scan",
                Style::default().fg(Color::Gray),
            )));
        }
    }

    if let Some(ref note) = rec.notes {
        lines.push(Line::from(vec![
            Span::styled("  Note: ", Style::default().fg(Color::Yellow)),
            Span::styled(note.clone(), Style::default().fg(Color::White)),
        ]));
    } else {
        lines.push(Line::from(Span::styled(
            "  Note: (press 'n' to write why you installed this)",
            Style::default().fg(Color::DarkGray),
        )));
    }

    lines.push(Line::from(""));
    lines.push(section_line("Overview"));
    lines.push(kv_line(
        "Version",
        rec.current_version.as_deref().unwrap_or("-"),
    ));
    lines.push(kv_line(
        "Installed",
        &format!(
            "{} ({})",
            format_ts(rec.first_installed_at),
            format_age(rec.first_installed_at, Utc::now().timestamp())
        ),
    ));
    lines.push(kv_line("Updated", &format_ts(rec.last_updated_at)));
    lines.push(kv_line("Size", &format_bytes(rec.size_bytes.unwrap_or(0))));
    lines.push(kv_line(
        "Usage",
        &format!(
            "{} opens · last {} · {}",
            rec.open_count,
            format_ts(rec.last_used_at),
            format_duration(rec.total_runtime_secs)
        ),
    ));
    if let Some(ref path) = rec.install_path {
        lines.push(kv_line("Path", path));
    }

    if !d.stored_data.is_empty() {
        let total_stored: u64 = d.stored_data.iter().map(|(_, _, sz)| *sz).sum();
        lines.push(Line::from(""));
        lines.push(section_line(&format!(
            "Stored Data, Config & Cache ({} · {})",
            d.stored_data.len(),
            format_bytes(total_stored as i64)
        )));
        for (p, kind, sz) in &d.stored_data {
            let tag = match kind {
                DepKind::ConfigDir => "cfg",
                DepKind::CacheDir => "cache",
                _ => "data",
            };
            lines.push(Line::from(vec![
                Span::styled(format!("  • [{}] ", tag), Style::default().fg(Color::DarkGray)),
                Span::styled(p.to_string_lossy().to_string(), Style::default().fg(Color::White)),
                Span::styled(
                    format!(" ({})", format_bytes(*sz as i64)),
                    Style::default().fg(Color::Yellow),
                ),
            ]));
        }
    }

    if !d.rdeps.is_empty() {
        lines.push(Line::from(""));
        lines.push(section_line(&format!("Required By ({})", d.rdeps.len())));
        for r in d.rdeps.iter().take(15) {
            lines.push(Line::from(vec![
                Span::raw("  • "),
                Span::styled(r.name.clone(), Style::default().fg(Color::White)),
                Span::styled(
                    format!(" [{}]", r.install_reason),
                    Style::default().fg(Color::DarkGray),
                ),
            ]));
        }
        if d.rdeps.len() > 15 {
            lines.push(Line::from(Span::styled(
                format!("  ... and {} more", d.rdeps.len() - 15),
                Style::default().fg(Color::DarkGray),
            )));
        }
    }

    let runtime_deps: Vec<_> = d
        .deps
        .iter()
        .filter(|x| x.dep_kind == DepKind::Runtime)
        .collect();
    let shared_libs: Vec<_> = d
        .deps
        .iter()
        .filter(|x| x.dep_kind == DepKind::SharedLib)
        .collect();

    if !runtime_deps.is_empty() {
        lines.push(Line::from(""));
        lines.push(section_line(&format!("Dependencies ({})", runtime_deps.len())));
        for dep in runtime_deps.iter().take(25) {
            let mut row_spans = vec![
                Span::raw("  • "),
                Span::styled(dep.dep_name.clone(), Style::default().fg(Color::White)),
            ];
            if let Some(ref desc) = dep.dep_description {
                row_spans.push(Span::styled(
                    format!(" - {}", desc),
                    Style::default().fg(Color::DarkGray),
                ));
            }
            lines.push(Line::from(row_spans));
        }
        if runtime_deps.len() > 25 {
            lines.push(Line::from(Span::styled(
                format!("  ... and {} more", runtime_deps.len() - 25),
                Style::default().fg(Color::DarkGray),
            )));
        }
    }

    if !shared_libs.is_empty() {
        lines.push(Line::from(""));
        lines.push(section_line(&format!(
            "ELF Shared Libraries ({})",
            shared_libs.len()
        )));
        let names: Vec<&str> = shared_libs.iter().map(|s| s.dep_name.as_str()).collect();
        lines.push(Line::from(Span::styled(
            format!("  {}", names.join(", ")),
            Style::default().fg(Color::Gray),
        )));
    }

    if !d.bins.is_empty() {
        lines.push(Line::from(""));
        lines.push(section_line(&format!("Executables ({})", d.bins.len())));
        let preview: Vec<&str> = d.bins.iter().take(10).map(|b| b.path.as_str()).collect();
        lines.push(Line::from(Span::styled(
            format!("  {}", preview.join(", ")),
            Style::default().fg(Color::Gray),
        )));
    }

    if !d.events.is_empty() {
        lines.push(Line::from(""));
        lines.push(section_line(&format!("Version History ({})", d.events.len())));
        for ev in &d.events {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {}  ", format_ts(Some(ev.timestamp))),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(
                    format!("{:<10} ", ev.event_type.as_str()),
                    Style::default().fg(event_color(ev.event_type)),
                ),
                Span::styled(format_version_delta(ev), Style::default().fg(Color::White)),
            ]));
        }
    }

    let p = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((app.sw.detail_scroll, 0))
        .block(block);
    f.render_widget(p, area);
}

// ---------------------------------------------------------------------------
// Tab 2: History (Isolated Filters, Sort, Custom Columns, Header Row)
// ---------------------------------------------------------------------------

fn draw_history_view(f: &mut Frame<'_>, app: &mut AppState<'_>, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan))
        .title(Span::styled(
            format!(
                " History Ledger ({} events · Enter to inspect) ",
                app.hist.events.len()
            ),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(area);
    f.render_widget(block, area);

    if inner.height < 2 || inner.width < 16 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);

    let usable_w = (inner.width as usize).saturating_sub(2);
    let c = &app.hist.columns;

    let show_ts = c.timestamp && usable_w >= 42;
    let ts_full = show_ts && usable_w >= 76;
    let ts_w = if ts_full { 16 } else if show_ts { 10 } else { 0 };
    let show_src = c.source && usable_w >= 34;
    let src_w = if show_src { 3 } else { 0 };
    let show_act = c.action && usable_w >= 44;
    let act_w = if show_act { 11 } else { 0 };
    let show_origin = c.origin && usable_w >= 100;
    let origin_w = if show_origin { 12 } else { 0 };
    let show_ver = c.version && usable_w >= 58;

    let mut fixed = 0usize;
    if show_ts {
        fixed += ts_w + COL_GAP_W;
    }
    if show_src {
        fixed += src_w + COL_GAP_W;
    }
    if show_act {
        fixed += act_w + COL_GAP_W;
    }
    if show_origin {
        fixed += COL_GAP_W + origin_w;
    }
    let flex = usable_w.saturating_sub(fixed);
    let (name_w, ver_w) = if show_ver {
        let nw = (flex * 45 / 100).clamp(16, 28);
        let vw = flex.saturating_sub(nw + COL_GAP_W).max(10);
        (nw, vw)
    } else {
        (flex.max(12), 0)
    };

    // Header Row (1 char left inset + consistent 2-space column gutters)
    let mut hdr = vec![Span::raw(" ")];
    let hdr_style = |sorted: bool| {
        Style::default()
            .fg(if sorted { Color::Cyan } else { Color::DarkGray })
            .add_modifier(Modifier::BOLD)
    };
    if show_ts {
        let s = app.hist.sort_by == EventSortBy::Timestamp;
        let t = if s {
            format!("TIMESTAMP {}", app.hist.sort_dir.arrow())
        } else {
            "TIMESTAMP".to_string()
        };
        hdr.push(Span::styled(format_cell(&t, ts_w, false), hdr_style(s)));
        hdr.push(Span::raw(COL_GAP));
    }
    if show_src {
        let s = app.hist.sort_by == EventSortBy::Source;
        let t = if s {
            format!("SR{}", app.hist.sort_dir.arrow())
        } else {
            "SRC".to_string()
        };
        hdr.push(Span::styled(format_cell(&t, src_w, false), hdr_style(s)));
        hdr.push(Span::raw(COL_GAP));
    }
    if show_act {
        let s = app.hist.sort_by == EventSortBy::Action;
        let t = if s {
            format!("ACTION {}", app.hist.sort_dir.arrow())
        } else {
            "ACTION".to_string()
        };
        hdr.push(Span::styled(format_cell(&t, act_w, false), hdr_style(s)));
        hdr.push(Span::raw(COL_GAP));
    }
    {
        let s = app.hist.sort_by == EventSortBy::Software;
        let t = if s {
            format!("SOFTWARE {}", app.hist.sort_dir.arrow())
        } else {
            "SOFTWARE".to_string()
        };
        hdr.push(Span::styled(format_cell(&t, name_w, false), hdr_style(s)));
    }
    if show_ver {
        hdr.push(Span::raw(COL_GAP));
        hdr.push(Span::styled(
            format_cell("VERSION CHANGE", ver_w, false),
            hdr_style(false),
        ));
    }
    if show_origin {
        hdr.push(Span::raw(COL_GAP));
        hdr.push(Span::styled(
            format_cell("ORIGIN", origin_w, true),
            hdr_style(false),
        ));
    }
    f.render_widget(Paragraph::new(Line::from(hdr)), chunks[0]);

    // Rows
    let items: Vec<ListItem> = app
        .hist
        .events
        .iter()
        .map(|ev| {
            let mut spans = vec![Span::raw(" ")];
            if show_ts {
                let ts = if ts_full {
                    format_ts(Some(ev.timestamp))
                } else {
                    format_ts_date(Some(ev.timestamp))
                };
                spans.push(Span::styled(
                    format_cell(&ts, ts_w, false),
                    Style::default().fg(Color::DarkGray),
                ));
                spans.push(Span::raw(COL_GAP));
            }
            if show_src {
                spans.push(Span::styled(
                    format_cell(ev.source.badge(), src_w, false),
                    Style::default().fg(source_color(ev.source)),
                ));
                spans.push(Span::raw(COL_GAP));
            }
            if show_act {
                spans.push(Span::styled(
                    format_cell(ev.event_type.as_str(), act_w, false),
                    Style::default().fg(event_color(ev.event_type)),
                ));
                spans.push(Span::raw(COL_GAP));
            }
            spans.push(Span::styled(
                format_cell(&ev.software_name, name_w, false),
                Style::default().fg(Color::White),
            ));
            if show_ver {
                let ver = format_version_delta(ev);
                spans.push(Span::raw(COL_GAP));
                spans.push(Span::styled(
                    format_cell(&ver, ver_w, false),
                    Style::default().fg(Color::Gray),
                ));
            }
            if show_origin {
                spans.push(Span::raw(COL_GAP));
                spans.push(Span::styled(
                    format_cell(ev.source_detail.as_deref().unwrap_or(""), origin_w, true),
                    Style::default().fg(Color::DarkGray),
                ));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();

    let list = List::new(items).highlight_style(
        Style::default()
            .bg(Color::DarkGray)
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    );
    f.render_stateful_widget(list, chunks[1], &mut app.hist.event_state);
}

// ---------------------------------------------------------------------------
// Tab 3: Snapshots (Isolated Sort, Search & Diff Pane)
// ---------------------------------------------------------------------------

fn draw_snapshots_view(f: &mut Frame<'_>, app: &mut AppState<'_>, area: Rect) {
    let diff_pct = app.snaps.diff_pct.clamp(25, 80);
    let list_pct = 100u16.saturating_sub(diff_pct);
    let chunks = if area.width >= 95 {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(list_pct),
                Constraint::Percentage(diff_pct),
            ])
            .split(area)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Percentage(list_pct),
                Constraint::Percentage(diff_pct),
            ])
            .split(area)
    };

    let list_focused = app.focus == FocusPane::List;
    let items: Vec<ListItem> = app
        .snaps
        .snapshots
        .iter()
        .map(|s| {
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("#{:<4} ", s.id),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{}  ", format_ts(Some(s.created_at))),
                    Style::default().fg(Color::Gray),
                ),
                Span::styled(
                    format!("{} pkgs  ", s.installed_count),
                    Style::default().fg(Color::White),
                ),
                Span::styled(
                    s.label.as_deref().unwrap_or("-"),
                    Style::default().fg(Color::DarkGray),
                ),
            ]))
        })
        .collect();

    let list = List::new(items)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(if list_focused {
                    Color::Cyan
                } else {
                    Color::DarkGray
                }))
                .title(format!(" Snapshots ({}) ", app.snaps.snapshots.len())),
        )
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        );
    f.render_stateful_widget(list, chunks[0], &mut app.snaps.snap_state);

    let mut lines = Vec::new();
    if let Some(ref d) = app.snaps.snap_diff {
        lines.push(Line::from(Span::styled(
            format!("{} -> {}", d.from_label, d.to_label),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(""));
        if d.added.is_empty() && d.removed.is_empty() && d.changed.is_empty() {
            lines.push(Line::from(Span::styled(
                "No differences between these states.",
                Style::default().fg(Color::DarkGray),
            )));
        } else {
            if !d.added.is_empty() {
                lines.push(Line::from(Span::styled(
                    format!("+ Added ({})", d.added.len()),
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD),
                )));
                for a in &d.added {
                    lines.push(Line::from(Span::styled(
                        format!(
                            "  + [{}] {} {}",
                            a.source.badge(),
                            a.name,
                            a.version.as_deref().unwrap_or("")
                        ),
                        Style::default().fg(Color::Green),
                    )));
                }
            }
            if !d.removed.is_empty() {
                lines.push(Line::from(Span::styled(
                    format!("- Removed ({})", d.removed.len()),
                    Style::default()
                        .fg(Color::Red)
                        .add_modifier(Modifier::BOLD),
                )));
                for r in &d.removed {
                    lines.push(Line::from(Span::styled(
                        format!(
                            "  - [{}] {} {}",
                            r.source.badge(),
                            r.name,
                            r.version.as_deref().unwrap_or("")
                        ),
                        Style::default().fg(Color::Red),
                    )));
                }
            }
            if !d.changed.is_empty() {
                lines.push(Line::from(Span::styled(
                    format!("~ Changed ({})", d.changed.len()),
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                )));
                for c in &d.changed {
                    lines.push(Line::from(Span::styled(
                        format!(
                            "  ~ [{}] {} ({} -> {})",
                            c.source.badge(),
                            c.name,
                            c.from_version.as_deref().unwrap_or("-"),
                            c.to_version.as_deref().unwrap_or("-")
                        ),
                        Style::default().fg(Color::Yellow),
                    )));
                }
            }
        }
    } else {
        lines.push(Line::from("No snapshots yet. Press 'S' to create one."));
    }

    let diff_box = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((app.snaps.diff_scroll, 0))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(if !list_focused {
                    Color::Cyan
                } else {
                    Color::DarkGray
                }))
                .title(if !list_focused {
                    " Diff [Focused: ↑/↓ scroll · Tab back] "
                } else {
                    " Diff (Tab to scroll · [f] compare mode) "
                }),
        );
    f.render_widget(diff_box, chunks[1]);
}

// ---------------------------------------------------------------------------
// Separated Modals: Filter (f), Sort (s), View & Columns (v), Remove (d)
// ---------------------------------------------------------------------------

fn draw_generic_modal(f: &mut Frame<'_>, app: &AppState<'_>, area: Rect) {
    let modal_w = (area.width.saturating_sub(4)).clamp(34, 58);
    let desired_h = (app.modal_items.len() as u16 + 3).max(8);
    let modal_h = desired_h.min(area.height.saturating_sub(2));
    let x = area.x + (area.width.saturating_sub(modal_w)) / 2;
    let y = area.y + (area.height.saturating_sub(modal_h)) / 2;
    let rect = Rect::new(x, y, modal_w, modal_h);

    f.render_widget(Clear, rect);

    let active_dir = match app.tab {
        ActiveTab::Software => app.sw.sort_dir,
        ActiveTab::History => app.hist.sort_dir,
        ActiveTab::Snapshots => app.snaps.sort_dir,
    };

    let items: Vec<ListItem> = app
        .modal_items
        .iter()
        .enumerate()
        .map(|(i, opt)| {
            let is_cur = i == app.modal_cursor;
            match opt {
                ModalItem::Heading(h) => ListItem::new(Line::from(Span::styled(
                    format!(" {}", h),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ))),
                ModalItem::SwScope(s) => render_radio_option(s.label(), app.sw.scope == *s, is_cur),
                ModalItem::SwGroup(g) => {
                    render_radio_option(g.label(), app.sw.group_mode == *g, is_cur)
                }
                ModalItem::SwSource(src, cnt) => {
                    let lbl = match src {
                        None => format!("All Sources ({})", cnt),
                        Some(s) => format!("{} ({})", s.as_str(), cnt),
                    };
                    render_radio_option(&lbl, app.sw.source_filter == *src, is_cur)
                }
                ModalItem::SwResetFilters | ModalItem::HistResetFilters => {
                    render_action_option("↺ Reset all filters for this tab", is_cur)
                }
                ModalItem::HistAction(a) => {
                    let lbl = a.map(|e| e.as_str()).unwrap_or("All actions");
                    render_radio_option(lbl, app.hist.event_type_filter == *a, is_cur)
                }
                ModalItem::HistTimeRange(tr) => {
                    render_radio_option(tr.label(), app.hist.time_range == *tr, is_cur)
                }
                ModalItem::HistSource(src, cnt) => {
                    let lbl = match src {
                        None => format!("All Sources ({})", cnt),
                        Some(s) => format!("{} ({})", s.as_str(), cnt),
                    };
                    render_radio_option(&lbl, app.hist.source_filter == *src, is_cur)
                }
                ModalItem::SnapDiffMode(cur) => {
                    let lbl = if *cur {
                        "Selected Snapshot -> Live System"
                    } else {
                        "Previous Snapshot -> Selected Snapshot"
                    };
                    render_radio_option(lbl, app.snaps.diff_current == *cur, is_cur)
                }
                ModalItem::SnapClearSearch => {
                    render_action_option("↺ Clear snapshot search filter", is_cur)
                }
                ModalItem::Direction(dir) => {
                    render_radio_option(dir.label(), active_dir == *dir, is_cur)
                }
                ModalItem::SwSort(sort) => {
                    let sel = app.sw.sort_by == *sort;
                    let lbl = if sel {
                        format!("{} {}", sw_sort_label(*sort), app.sw.sort_dir.arrow())
                    } else {
                        sw_sort_label(*sort).to_string()
                    };
                    render_radio_option(&lbl, sel, is_cur)
                }
                ModalItem::HistSort(sort) => {
                    let sel = app.hist.sort_by == *sort;
                    let lbl = if sel {
                        format!("{} {}", hist_sort_label(*sort), app.hist.sort_dir.arrow())
                    } else {
                        hist_sort_label(*sort).to_string()
                    };
                    render_radio_option(&lbl, sel, is_cur)
                }
                ModalItem::SnapSort(sort) => {
                    let sel = app.snaps.sort_by == *sort;
                    let lbl = if sel {
                        format!("{} {}", sort.label(), app.snaps.sort_dir.arrow())
                    } else {
                        sort.label().to_string()
                    };
                    render_radio_option(&lbl, sel, is_cur)
                }
                ModalItem::SwToggleInspector => render_check_option(
                    "Show Docked Inspector Panel (shortcut: i)",
                    app.sw.inspector_visible,
                    is_cur,
                ),
                ModalItem::SwInspectorDock(dock) => {
                    let lbl = format!("Dock Position: {} (shortcut: I)", dock.label());
                    render_radio_option(
                        &lbl,
                        app.sw.inspector_visible && app.sw.inspector_dock == *dock,
                        is_cur,
                    )
                }
                ModalItem::SwInspectorResize(delta) => {
                    let lbl = if *delta > 0 {
                        format!(
                            "Grow Inspector +5% (current: {}%, shortcut: +/>)",
                            app.sw.inspector_pct
                        )
                    } else {
                        format!(
                            "Shrink Inspector -5% (current: {}%, shortcut: -/<)",
                            app.sw.inspector_pct
                        )
                    };
                    render_action_option(&lbl, is_cur)
                }
                ModalItem::SwPreset(preset) => {
                    render_radio_option(preset.label(), app.sw.view_preset == *preset, is_cur)
                }
                ModalItem::SwColumn(col) => {
                    render_check_option(col.label(), col.is_enabled(&app.sw.columns), is_cur)
                }
                ModalItem::HistColumn(col) => {
                    render_check_option(col.label(), col.is_enabled(&app.hist.columns), is_cur)
                }
            }
        })
        .collect();

    let mut list_state = ListState::default();
    list_state.select(Some(app.modal_cursor));

    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan))
            .title(Span::styled(
                app.modal_title.clone(),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )),
    );

    f.render_stateful_widget(list, rect, &mut list_state);
}

fn render_radio_option(label: &str, selected: bool, is_cursor: bool) -> ListItem<'static> {
    let radio = if selected { "(•)" } else { "( )" };
    let style = if is_cursor {
        Style::default()
            .bg(Color::DarkGray)
            .fg(Color::White)
            .add_modifier(Modifier::BOLD)
    } else if selected {
        Style::default().fg(Color::Green)
    } else {
        Style::default().fg(Color::Gray)
    };
    ListItem::new(Line::from(Span::styled(
        format!("   {} {}", radio, label),
        style,
    )))
}

fn render_check_option(label: &str, checked: bool, is_cursor: bool) -> ListItem<'static> {
    let box_str = if checked { "[x]" } else { "[ ]" };
    let style = if is_cursor {
        Style::default()
            .bg(Color::DarkGray)
            .fg(Color::White)
            .add_modifier(Modifier::BOLD)
    } else if checked {
        Style::default().fg(Color::Green)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    ListItem::new(Line::from(Span::styled(
        format!("   {} {}", box_str, label),
        style,
    )))
}

fn render_action_option(label: &str, is_cursor: bool) -> ListItem<'static> {
    let style = if is_cursor {
        Style::default()
            .bg(Color::DarkGray)
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Yellow)
    };
    ListItem::new(Line::from(Span::styled(format!("   {}", label), style)))
}

fn draw_remove_modal(f: &mut Frame<'_>, app: &AppState<'_>, area: Rect) {
    let Some(ref plan) = app.remove_plan else {
        return;
    };

    let modal_w = (area.width.saturating_sub(4)).clamp(36, 74);
    let data_rows = plan.user_data.len().clamp(1, 8) as u16;
    let warn_rows = if plan.reverse_deps.is_empty() { 0 } else { 3 };
    let desired_h = 9 + warn_rows + data_rows;
    let modal_h = desired_h.min(area.height.saturating_sub(2)).max(9);
    let x = area.x + (area.width.saturating_sub(modal_w)) / 2;
    let y = area.y + (area.height.saturating_sub(modal_h)) / 2;
    let rect = Rect::new(x, y, modal_w, modal_h);

    f.render_widget(Clear, rect);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Red))
        .title(Span::styled(
            format!(" Remove {} ", plan.software.name),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ));
    let inner = block.inner(rect);
    f.render_widget(block, rect);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4 + warn_rows),
            Constraint::Min(2),
            Constraint::Length(2),
        ])
        .split(inner);

    let mut top_lines = vec![
        Line::from(vec![
            Span::styled("Target : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                plan.software.name.clone(),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    "  [{} · {} · {}]",
                    plan.software.source,
                    plan.software.current_version.as_deref().unwrap_or("-"),
                    format_bytes(plan.software.size_bytes.unwrap_or(0))
                ),
                Style::default().fg(Color::Gray),
            ),
        ]),
        Line::from(vec![
            Span::styled("Action : ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                truncate(
                    &plan.method.description(),
                    inner.width.saturating_sub(10) as usize,
                ),
                Style::default().fg(Color::Cyan),
            ),
        ]),
    ];

    if matches!(plan.software.source, SourceKind::Pacman | SourceKind::Aur) {
        top_lines.push(Line::from(Span::styled(
            "Safe mode: -Rns preserves shared dependencies used by other apps.",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        top_lines.push(Line::from(""));
    }

    if !plan.reverse_deps.is_empty() {
        let names: Vec<&str> = plan
            .reverse_deps
            .iter()
            .take(6)
            .map(|r| r.name.as_str())
            .collect();
        top_lines.push(Line::from(Span::styled(
            format!(
                "⚠ Required by {} package(s): {}{}",
                plan.reverse_deps.len(),
                names.join(", "),
                if plan.reverse_deps.len() > 6 {
                    " ..."
                } else {
                    ""
                }
            ),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )));
        top_lines.push(Line::from(Span::styled(
            "  The package manager will block removal if dependents would break.",
            Style::default().fg(Color::Yellow),
        )));
    }

    top_lines.push(Line::from(Span::styled(
        if plan.user_data.is_empty() {
            "Stored user data: none detected"
        } else {
            "Also delete stored user data? (Space toggle · 'a' all):"
        },
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));

    f.render_widget(Paragraph::new(top_lines).wrap(Wrap { trim: false }), chunks[0]);

    if !plan.user_data.is_empty() {
        let max_path_w = inner.width.saturating_sub(24) as usize;
        let items: Vec<ListItem> = plan
            .user_data
            .iter()
            .enumerate()
            .map(|(i, u)| {
                let check = if u.selected { "[x]" } else { "[ ]" };
                let tag = match u.kind {
                    DepKind::ConfigDir => "cfg  ",
                    DepKind::CacheDir => "cache",
                    _ => "data ",
                };
                let is_cur = i == app.remove_cursor;
                let style = if is_cur {
                    Style::default()
                        .bg(Color::DarkGray)
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD)
                } else if u.selected {
                    Style::default().fg(Color::Red)
                } else {
                    Style::default().fg(Color::Gray)
                };
                ListItem::new(Line::from(Span::styled(
                    format!(
                        " {} [{}] {} ({})",
                        check,
                        tag,
                        truncate(&u.path.to_string_lossy(), max_path_w),
                        format_bytes(u.size_bytes as i64)
                    ),
                    style,
                )))
            })
            .collect();
        let mut ls = ListState::default();
        ls.select(Some(app.remove_cursor));
        f.render_stateful_widget(List::new(items), chunks[1], &mut ls);
    }

    let selected_count = plan.user_data.iter().filter(|u| u.selected).count();
    let selected_bytes: u64 = plan
        .user_data
        .iter()
        .filter(|u| u.selected)
        .map(|u| u.size_bytes)
        .sum();
    let summary = if selected_count > 0 {
        format!(
            "Selected data to delete: {} path(s) ({})",
            selected_count,
            format_bytes(selected_bytes as i64)
        )
    } else {
        "Stored user data will be KEPT unless checked above.".to_string()
    };
    let footer_lines = vec![
        Line::from(Span::styled(summary, Style::default().fg(Color::DarkGray))),
        Line::from(vec![
            Span::styled(
                "[Enter] Confirm Remove",
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            ),
            Span::raw("   "),
            Span::styled("[Esc] Cancel", Style::default().fg(Color::Gray)),
        ]),
    ];
    f.render_widget(Paragraph::new(footer_lines), chunks[2]);
}

// ---------------------------------------------------------------------------
// Adaptive Footer & Helpers
// ---------------------------------------------------------------------------

fn draw_footer(f: &mut Frame<'_>, app: &AppState<'_>, area: Rect) {
    let w = area.width as usize;
    let line = match app.input_mode {
        InputMode::Search => {
            let tab_lbl = match app.tab {
                ActiveTab::Software => "Software",
                ActiveTab::History => "History",
                ActiveTab::Snapshots => "Snapshots",
            };
            Line::from(vec![
                Span::styled(
                    format!(" Search ({}): ", tab_lbl),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(app.input_buf.clone(), Style::default().fg(Color::White)),
                Span::styled("▏  (Enter apply · Esc clear)", Style::default().fg(Color::DarkGray)),
            ])
        }
        InputMode::EditNote => Line::from(vec![
            Span::styled(
                " Note: ",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(app.input_buf.clone(), Style::default().fg(Color::White)),
            Span::styled("▏  (Enter save · Esc cancel)", Style::default().fg(Color::DarkGray)),
        ]),
        InputMode::NewSnapshot => Line::from(vec![
            Span::styled(
                " Snapshot label: ",
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(app.input_buf.clone(), Style::default().fg(Color::White)),
            Span::styled("▏  (Enter create · Esc cancel)", Style::default().fg(Color::DarkGray)),
        ]),
        InputMode::FilterMenu => Line::from(Span::styled(
            " [↑/↓] move  [Enter/Space] apply  [Esc/f] close",
            Style::default().fg(Color::Gray),
        )),
        InputMode::SortMenu => Line::from(Span::styled(
            " [↑/↓] move  [Enter/Space] select (re-select flips ▲/▼)  [d] flip dir  [Esc/s] close",
            Style::default().fg(Color::Gray),
        )),
        InputMode::ViewMenu => Line::from(Span::styled(
            " [↑/↓] move  [Enter/Space] apply preset or toggle header  [Esc/v] close",
            Style::default().fg(Color::Gray),
        )),
        InputMode::RemoveConfirm => Line::from(Span::styled(
            " [Enter] confirm removal  [Space] toggle data dir  [a] toggle all data  [Esc] cancel",
            Style::default().fg(Color::Red),
        )),
        InputMode::FullInspector => Line::from(Span::styled(
            " [↑/↓] scroll  [n] edit note  [d] remove  [Esc/Backspace] back to list",
            Style::default().fg(Color::Gray),
        )),
        InputMode::Normal => {
            if !app.status_msg.is_empty() && !app.status_msg.starts_with("Tip:") {
                Line::from(Span::styled(
                    format!(
                        " {}  (any key to continue)",
                        truncate(&app.status_msg, w.saturating_sub(24))
                    ),
                    Style::default().fg(Color::Green),
                ))
            } else {
                let text = match app.tab {
                    ActiveTab::Software => {
                        if app.sw.inspector_visible {
                            if w >= 112 {
                                " [i] hide insp  [I] move insp  [+/-] resize  [Tab] scroll  [f] filter  [s] sort  [v] views  [d] remove  [q] quit"
                            } else if w >= 72 {
                                " [i] hide [I] move [+/-] size [Tab] scroll [f] flt [s] sort [q] quit"
                            } else {
                                " [i] hide [I] move [+/-] size [q] quit"
                            }
                        } else if w >= 116 {
                            " [f] filter  [s] sort  [v] views/cols  [/] search  [i] inspector  [Space/→] fold/deps  [Enter] details  [d] remove  [q] quit"
                        } else if w >= 76 {
                            " [f] filter  [s] sort  [v] views  [/] find  [i] insp  [Enter] info  [d] del  [q] quit"
                        } else {
                            " [f] flt [s] sort [v] view [i] insp [q] quit"
                        }
                    }
                    ActiveTab::History => {
                        if w >= 86 {
                            " [f] filter  [s] sort  [v] columns  [/] search  [Enter] inspect software  [r] sync  [q] quit"
                        } else {
                            " [f] flt [s] sort [v] cols [/] find [q] quit"
                        }
                    }
                    ActiveTab::Snapshots => {
                        if w >= 82 {
                            " [f] compare mode  [s] sort  [/] search  [Tab] scroll diff  [S] new snapshot  [q] quit"
                        } else {
                            " [f] mode [s] sort [Tab] scroll [S] snap [q] quit"
                        }
                    }
                };
                Line::from(Span::styled(text, Style::default().fg(Color::Gray)))
            }
        }
    };

    f.render_widget(Paragraph::new(line), area);
}

fn kv_line<'a>(k: &'a str, v: &str) -> Line<'a> {
    Line::from(vec![
        Span::styled(format!("  {:<10}: ", k), Style::default().fg(Color::DarkGray)),
        Span::styled(v.to_string(), Style::default().fg(Color::White)),
    ])
}

fn section_line(title: &str) -> Line<'static> {
    Line::from(Span::styled(
        title.to_string(),
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    ))
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn seed_test_db() -> Database {
        let mut db = Database::open_in_memory().unwrap();
        db.conn_mut()
            .execute_batch(
                "INSERT INTO software (id, name, source, category, status, install_reason, current_version, description, size_bytes, first_installed_at, last_updated_at, open_count, last_used_at, total_runtime_secs, last_seen_at)
                 VALUES
                   ('pacman:alsa-utils', 'alsa-utils', 'pacman', 'desktop_audio', 'installed', 'explicit', '1.2.16-1', 'Advanced Linux Sound Architecture - Utilities', 2400000, 1700000000, 1700000000, 12, 1710000000, 540, 1710000000),
                   ('pacman:alsa-firmware', 'alsa-firmware', 'pacman', 'system_drivers', 'installed', 'dependency', '1.2.4-4', 'Firmware binaries for loader programs in alsa-tools', 12000000, 1700000000, 1700000000, 0, NULL, 0, 1710000000),
                   ('appimage:Obsidian', 'Obsidian', 'appimage', 'apps', 'installed', 'explicit', '1.7.4', 'Knowledge base app', 150000000, 1705000000, 1709000000, 48, 1715000000, 36000, 1715000000);
                 INSERT INTO dependencies (software_id, dep_name, dep_kind)
                 VALUES ('pacman:alsa-utils', 'alsa-firmware', 'runtime');
                 INSERT INTO events (software_id, software_name, source, event_type, from_version, to_version, timestamp, source_detail, dedup_key)
                 VALUES
                   ('pacman:alsa-utils', 'alsa-utils', 'pacman', 'installed', NULL, '1.2.16-1', 1700000000, 'pacman.log', 'k1'),
                   ('appimage:Obsidian', 'Obsidian', 'appimage', 'discovered', NULL, '1.7.4', 1705000000, 'sync-scan', 'k2');",
            )
            .unwrap();
        db
    }

    #[test]
    fn renders_gracefully_across_terminal_sizes_and_modals() {
        let mut db = seed_test_db();
        let mut cfg = Config::default();
        let mut app = AppState::new(&mut db, &mut cfg, false).unwrap();

        // Test tiny, compact, medium, and wide terminal dimensions
        for (w, h) in [(24, 8), (40, 14), (80, 24), (100, 30), (140, 40)] {
            let backend = TestBackend::new(w, h);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal.draw(|f| draw_ui(f, &mut app)).unwrap();
        }

        // Open separated Filter (f), Sort (s), and View (v) modals on Software
        app.open_filter_modal();
        assert_eq!(app.input_mode, InputMode::FilterMenu);
        let mut terminal = Terminal::new(TestBackend::new(120, 36)).unwrap();
        terminal.draw(|f| draw_ui(f, &mut app)).unwrap();

        app.open_sort_modal();
        assert_eq!(app.input_mode, InputMode::SortMenu);
        terminal.draw(|f| draw_ui(f, &mut app)).unwrap();

        app.open_view_modal();
        assert_eq!(app.input_mode, InputMode::ViewMenu);
        terminal.draw(|f| draw_ui(f, &mut app)).unwrap();

        // Default Overview view should NOT show Description, and should show Age + Version + Size
        assert!(!app.sw.columns.description);
        assert!(app.sw.columns.age);
        assert!(app.sw.columns.version);
        assert!(app.sw.columns.size);

        // Switch to Age preset and render
        app.sw.view_preset = SoftwareViewPreset::Age;
        app.sw.columns = SoftwareColumns::from_preset(SoftwareViewPreset::Age);
        assert!(app.sw.columns.age && app.sw.columns.installed && app.sw.columns.updated);
        assert!(!app.sw.columns.description);
        terminal.draw(|f| draw_ui(f, &mut app)).unwrap();

        // Switch to Usage view preset + Sort by Opens Descending & Ascending
        app.input_mode = InputMode::Normal;
        app.sw.view_preset = SoftwareViewPreset::Usage;
        app.sw.columns = SoftwareColumns::from_preset(SoftwareViewPreset::Usage);
        app.sw.sort_by = SortBy::Opens;
        app.sw.sort_dir = SortDir::Desc;
        app.reload_software().unwrap();
        assert_eq!(app.sw.software[0].name, "Obsidian");
        terminal.draw(|f| draw_ui(f, &mut app)).unwrap();

        app.flip_active_sort_dir().unwrap();
        assert_eq!(app.sw.sort_dir, SortDir::Asc);
        assert_eq!(app.sw.software[0].name, "alsa-utils");

        // Switch to Family grouping + Everything scope -> alsa-* collapses cleanly
        app.sw.scope = SoftwareScope::Everything;
        app.sw.group_mode = GroupMode::Family;
        app.reload_software().unwrap();
        assert!(
            app.sw
                .tree_rows
                .iter()
                .any(|r| matches!(r, TreeRow::Group { label, .. } if label == "alsa-*"))
        );

        // RemoveConfirm modal rendering
        app.open_remove_modal().unwrap();
        assert_eq!(app.input_mode, InputMode::RemoveConfirm);
        for (w, h) in [(48, 18), (120, 36)] {
            let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
            t.draw(|f| draw_ui(f, &mut app)).unwrap();
        }
    }

    #[test]
    fn tab_filters_and_search_are_strictly_isolated() {
        let mut db = seed_test_db();
        let mut cfg = Config::default();
        let mut app = AppState::new(&mut db, &mut cfg, false).unwrap();

        // Apply filter & search on Tab 1 (Software)
        app.tab = ActiveTab::Software;
        app.sw.source_filter = Some(SourceKind::AppImage);
        app.set_active_search_query("Obsidian".to_string()).unwrap();
        assert_eq!(app.sw.software.len(), 1);

        // Tab 2 (History) must remain completely unaffected!
        assert_eq!(app.hist.source_filter, None);
        assert!(app.hist.search_query.is_empty());
        assert_eq!(app.hist.events.len(), 2);

        // Apply filter & sort on Tab 2 (History)
        app.tab = ActiveTab::History;
        app.hist.event_type_filter = Some(EventType::Installed);
        app.reload_history().unwrap();
        assert_eq!(app.hist.events.len(), 1);
        assert_eq!(app.hist.events[0].software_name, "alsa-utils");

        // Opening Filter on History shows ONLY History options (never Software Scope/Group!)
        app.open_filter_modal();
        assert!(app.modal_items.iter().all(|m| !matches!(
            m,
            ModalItem::SwScope(_) | ModalItem::SwGroup(_) | ModalItem::SwSource(_, _)
        )));
    }

    #[test]
    fn inspector_is_hidden_by_default_and_can_toggle_move_and_resize() {
        let mut db = seed_test_db();
        let mut cfg = Config::default();
        let mut app = AppState::new(&mut db, &mut cfg, false).unwrap();

        // Hidden by default so main table gets 100% space
        assert!(!app.sw.inspector_visible);

        // Toggle on, test all 4 dock positions + resizing across compact and wide screens
        app.sw.inspector_visible = true;
        for dock in [
            InspectorDock::Right,
            InspectorDock::Bottom,
            InspectorDock::Left,
            InspectorDock::Top,
        ] {
            app.sw.inspector_dock = dock;
            for pct in [20u16, 40, 70] {
                app.sw.inspector_pct = pct;
                for (w, h) in [(50, 18), (130, 38)] {
                    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
                    t.draw(|f| draw_ui(f, &mut app)).unwrap();
                }
            }
        }
    }

    #[test]
    fn tui_prefs_persist_in_config_roundtrip() {
        let mut db = seed_test_db();
        let mut cfg = Config::default();
        {
            let mut app = AppState::new(&mut db, &mut cfg, false).unwrap();
            app.sw.view_preset = SoftwareViewPreset::Usage;
            app.sw.columns = SoftwareColumns::from_preset(SoftwareViewPreset::Usage);
            app.sw.inspector_visible = true;
            app.sw.inspector_dock = InspectorDock::Bottom;
            app.sw.inspector_pct = 45;
            app.save_tui_prefs();
        }
        // Re-opening AppState with the saved Config restores exact layout & view
        let app2 = AppState::new(&mut db, &mut cfg, false).unwrap();
        assert_eq!(app2.sw.view_preset, SoftwareViewPreset::Usage);
        assert!(app2.sw.columns.opens);
        assert!(app2.sw.columns.last_used);
        assert!(app2.sw.inspector_visible);
        assert_eq!(app2.sw.inspector_dock, InspectorDock::Bottom);
        assert_eq!(app2.sw.inspector_pct, 45);
    }

    #[test]
    fn column_layout_respects_bounds_and_exact_cell_widths() {
        assert_eq!(format_cell("zed", 10, false), "zed       ");
        assert_eq!(format_cell("5M21D", 7, true), "  5M21D");
        assert_eq!(format_cell("very-long-package-name", 10, false).chars().count(), 10);

        let all_on = SoftwareColumns {
            source: true,
            version: true,
            description: true,
            age: true,
            opens: true,
            last_used: true,
            runtime: true,
            installed: true,
            updated: true,
            size: true,
            category: true,
        };

        for inner_w in [36usize, 50, 72, 95, 120, 160] {
            for max_indent in [0usize, 2] {
                let lay = compute_software_layout(&all_on, inner_w, max_indent);
                let mut total = max_indent + 2 + lay.name_w;
                if lay.show_source {
                    total += 3 + COL_GAP_W;
                }
                for (_, w) in &lay.right_cols {
                    total += COL_GAP_W + *w;
                }
                assert!(
                    total <= inner_w,
                    "overflow at inner_w={inner_w}, indent={max_indent}: total={total}"
                );
            }
        }
    }
}
