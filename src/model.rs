use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Pacman,
    Aur,
    Flatpak,
    AppImage,
    Portable,
    Apt,
    Dnf,
}

impl SourceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            SourceKind::Pacman => "pacman",
            SourceKind::Aur => "aur",
            SourceKind::Flatpak => "flatpak",
            SourceKind::AppImage => "appimage",
            SourceKind::Portable => "portable",
            SourceKind::Apt => "apt",
            SourceKind::Dnf => "dnf",
        }
    }

    pub fn badge(&self) -> &'static str {
        match self {
            SourceKind::Pacman => "PAC",
            SourceKind::Aur => "AUR",
            SourceKind::Flatpak => "FLP",
            SourceKind::AppImage => "APP",
            SourceKind::Portable => "BIN",
            SourceKind::Apt => "APT",
            SourceKind::Dnf => "DNF",
        }
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SourceKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pacman" | "pac" => Ok(SourceKind::Pacman),
            "aur" | "foreign" => Ok(SourceKind::Aur),
            "flatpak" | "flp" => Ok(SourceKind::Flatpak),
            "appimage" | "app" => Ok(SourceKind::AppImage),
            "portable" | "bin" | "binary" => Ok(SourceKind::Portable),
            "apt" | "dpkg" => Ok(SourceKind::Apt),
            "dnf" | "rpm" => Ok(SourceKind::Dnf),
            other => Err(format!("unknown source: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SoftwareStatus {
    Installed,
    Removed,
}

impl SoftwareStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            SoftwareStatus::Installed => "installed",
            SoftwareStatus::Removed => "removed",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "removed" => SoftwareStatus::Removed,
            _ => SoftwareStatus::Installed,
        }
    }
}

impl fmt::Display for SoftwareStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallReason {
    Explicit,
    Dependency,
    Unknown,
}

impl InstallReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            InstallReason::Explicit => "explicit",
            InstallReason::Dependency => "dependency",
            InstallReason::Unknown => "unknown",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "explicit" => InstallReason::Explicit,
            "dependency" => InstallReason::Dependency,
            _ => InstallReason::Unknown,
        }
    }
}

impl fmt::Display for InstallReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventType {
    Installed,
    Upgraded,
    Downgraded,
    Reinstalled,
    Removed,
    Discovered,
    Modified,
}

impl EventType {
    pub fn as_str(&self) -> &'static str {
        match self {
            EventType::Installed => "installed",
            EventType::Upgraded => "upgraded",
            EventType::Downgraded => "downgraded",
            EventType::Reinstalled => "reinstalled",
            EventType::Removed => "removed",
            EventType::Discovered => "discovered",
            EventType::Modified => "modified",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "installed" => EventType::Installed,
            "upgraded" => EventType::Upgraded,
            "downgraded" => EventType::Downgraded,
            "reinstalled" => EventType::Reinstalled,
            "removed" => EventType::Removed,
            "modified" => EventType::Modified,
            _ => EventType::Discovered,
        }
    }
}

impl fmt::Display for EventType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DepKind {
    Runtime,
    Optional,
    SharedLib,
    DataDir,
    ConfigDir,
    CacheDir,
}

impl DepKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            DepKind::Runtime => "runtime",
            DepKind::Optional => "optional",
            DepKind::SharedLib => "shared_lib",
            DepKind::DataDir => "data_dir",
            DepKind::ConfigDir => "config_dir",
            DepKind::CacheDir => "cache_dir",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "optional" => DepKind::Optional,
            "shared_lib" => DepKind::SharedLib,
            "data_dir" => DepKind::DataDir,
            "config_dir" => DepKind::ConfigDir,
            "cache_dir" => DepKind::CacheDir,
            _ => DepKind::Runtime,
        }
    }
}

impl fmt::Display for DepKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Apps,
    CliDev,
    DesktopAudio,
    SystemDrivers,
    Libraries,
    Other,
}

impl Category {
    pub fn as_str(&self) -> &'static str {
        match self {
            Category::Apps => "apps",
            Category::CliDev => "cli_dev",
            Category::DesktopAudio => "desktop_audio",
            Category::SystemDrivers => "system_drivers",
            Category::Libraries => "libraries",
            Category::Other => "other",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Category::Apps => "Apps (GUI)",
            Category::CliDev => "CLI & Dev Tools",
            Category::DesktopAudio => "Desktop & Audio",
            Category::SystemDrivers => "System & Drivers",
            Category::Libraries => "Libraries & Deps",
            Category::Other => "Other",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "apps" => Category::Apps,
            "cli_dev" => Category::CliDev,
            "desktop_audio" => Category::DesktopAudio,
            "system_drivers" => Category::SystemDrivers,
            "libraries" => Category::Libraries,
            _ => Category::Other,
        }
    }
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Automatically classifies a piece of software into a human-friendly category.
pub fn classify_category(
    name: &str,
    source: SourceKind,
    reason: InstallReason,
    description: Option<&str>,
    groups: &[String],
    has_desktop: bool,
    has_binaries: bool,
) -> Category {
    // Flatpaks and AppImages are almost always user-facing GUI apps
    if matches!(source, SourceKind::Flatpak | SourceKind::AppImage) || has_desktop {
        return Category::Apps;
    }

    let n = name.to_ascii_lowercase();
    let d = description.unwrap_or("").to_ascii_lowercase();
    let g_joined = groups
        .iter()
        .map(|g| g.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ");

    // Desktop, audio, fonts, display, input subsystems
    let is_desktop_audio = n.starts_with("alsa")
        || n.starts_with("pipewire")
        || n.starts_with("wireplumber")
        || n.starts_with("pulseaudio")
        || n.starts_with("jack")
        || n.starts_with("xorg")
        || n.starts_with("wayland")
        || n.starts_with("wl-")
        || n.starts_with("xdg-")
        || n.starts_with("gtk")
        || n.starts_with("qt5-")
        || n.starts_with("qt6-")
        || n.starts_with("kf5-")
        || n.starts_with("kf6-")
        || n.starts_with("gnome-")
        || n.starts_with("plasma-")
        || n.starts_with("ttf-")
        || n.starts_with("otf-")
        || n.starts_with("noto-fonts")
        || n.starts_with("adobe-source")
        || n.contains("font")
        || n.contains("theme")
        || n.contains("icon")
        || n.contains("cursor")
        || matches!(
            n.as_str(),
            "niri" | "sway" | "hyprland" | "i3-wm" | "seatd" | "sddm" | "gdm" | "ly" | "waybar"
                | "mako" | "dunst" | "rofi" | "wofi" | "fuzzel" | "noctalia" | "bluez"
                | "bluez-utils" | "cups"
        )
        || g_joined.contains("gnome")
        || g_joined.contains("plasma")
        || g_joined.contains("xorg")
        || g_joined.contains("pro-audio")
        || d.contains("wayland compositor")
        || d.contains("alsa")
        || d.contains("pipewire")
        || d.contains("font");

    if is_desktop_audio && reason == InstallReason::Explicit {
        return Category::DesktopAudio;
    }

    // System, kernel, drivers, firmware, networking, base OS
    let is_system_driver = n == "linux"
        || n.starts_with("linux-")
        || n.starts_with("nvidia")
        || n.starts_with("amd-")
        || n.starts_with("intel-")
        || n.starts_with("mesa")
        || n.starts_with("vulkan-")
        || n.starts_with("xf86-")
        || n.starts_with("systemd")
        || n.starts_with("mkinitcpio")
        || n.starts_with("grub")
        || n.starts_with("efibootmgr")
        || n.starts_with("networkmanager")
        || n.starts_with("iwd")
        || n.starts_with("dhcp")
        || n.starts_with("btrfs-")
        || n.starts_with("dosfstools")
        || n.starts_with("e2fsprogs")
        || n.starts_with("pacman")
        || n.starts_with("archlinux-")
        || n == "base"
        || n == "base-devel"
        || n == "sudo"
        || n == "polkit"
        || n == "dbus"
        || n.starts_with("dbus-")
        || n.contains("firmware")
        || n.contains("dkms")
        || n.contains("ucode")
        || g_joined.contains("base");

    if is_system_driver {
        return Category::SystemDrivers;
    }

    if is_desktop_audio {
        return Category::DesktopAudio;
    }

    // Libraries & auto-installed dependencies
    let looks_library = n.starts_with("lib")
        || n.starts_with("python-")
        || n.starts_with("perl-")
        || n.starts_with("ruby-")
        || n.starts_with("haskell-")
        || n.starts_with("gst-")
        || n.starts_with("gstreamer")
        || n.ends_with("-libs")
        || n.ends_with("-common")
        || n.ends_with("-data")
        || n.ends_with("-headers")
        || d.contains("library")
        || d.contains("bindings");

    if reason == InstallReason::Dependency && (looks_library || !has_binaries) {
        return Category::Libraries;
    }

    // Portable single-file binaries and explicit packages with CLI executables
    if source == SourceKind::Portable || has_binaries {
        if reason == InstallReason::Explicit || source == SourceKind::Portable {
            return Category::CliDev;
        }
    }

    if looks_library || reason == InstallReason::Dependency {
        return Category::Libraries;
    }

    if reason == InstallReason::Explicit {
        Category::CliDev
    } else {
        Category::Other
    }
}

/// Extracts the normalized base family key for a single software name.
/// Handles reverse-DNS namespaces (including names with hyphens like `ai.storyteller.artcraft-launcher`),
/// base packages paired with hyphenated siblings (`linux` + `linux-firmware`, `git` + `git-lfs`),
/// `lib32-` multilib prefixes, and versioned toolkit roots (`gtk3`/`gtk4`, `qt5`/`qt6`, `gstreamer`).
pub fn extract_family_prefix(name: &str) -> Option<String> {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }

    // 1. Reverse-DNS identifiers (e.g. `ai.storyteller.artcraft-launcher`, `org.mozilla.firefox`)
    let dot_parts: Vec<&str> = lower.split('.').collect();
    if dot_parts.len() >= 3
        && dot_parts[0].len() >= 2
        && dot_parts[0].chars().all(|c| c.is_ascii_alphabetic())
        && dot_parts[1].len() >= 2
        && dot_parts[1]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Some(format!("{}.{}", dot_parts[0], dot_parts[1]));
    }

    // 2. First hyphen-delimited token (also works for single-word base packages like `linux`, `git`, `cups`)
    let first = lower.split('-').next().unwrap_or(&lower);
    if first.len() < 2 {
        return None;
    }

    // 3. Normalize common toolkit/subsystem aliases so siblings always land together
    let normalized = match first {
        "gstreamer" | "gst" => "gst",
        "gtk2" | "gtk3" | "gtk4" | "gtkmm" | "gtkmm3" | "gtk" => "gtk",
        "qt5" | "qt6" | "qt" => "qt",
        "kf5" | "kf6" => "kde-frameworks",
        "fuse2" | "fuse3" | "fuse" => "fuse",
        "python2" | "python3" | "python" => "python",
        "perl" => "perl",
        "ruby" => "ruby",
        other => other,
    };

    Some(normalized.to_string())
}

const GENERIC_SUITE_SUFFIXES: &[&str] = &[
    "utils", "util", "tools", "tool", "progs", "prog", "libs", "lib", "fonts", "font", "theme",
    "themes", "icons", "icon", "server", "client", "common", "plugin", "plugins", "player",
    "viewer", "editor", "manager", "daemon", "helper", "bridge", "driver", "drivers", "script",
    "scripts", "shell", "browser", "desktop", "studio", "office", "reader", "writer", "maker",
    "build", "check", "print", "sound", "audio", "video", "image", "images", "media", "input",
    "proxy", "cache", "store", "panel", "board", "light", "color", "style", "frame", "cloud",
    "drive", "guard", "watch", "trace", "bench", "debug", "devel", "extra", "files", "codec",
    "codecs", "core", "base", "data", "info", "docs", "help", "pack", "term", "linux", "wayland",
    "xorg", "gnome", "plasma", "python", "launcher", "portal", "module", "firmware", "headers",
    "profiles", "runtime", "support", "engine", "system", "service", "control", "config",
    "settings", "monitor", "status", "finder", "search", "picker", "runner", "loader", "updater",
    "installer", "cleaner", "scanner", "parser", "render", "compiler", "linker", "tracker",
    "logger", "agent", "worker", "wrapper", "gateway", "router", "switch", "filter", "mixer",
    "encoder", "decoder", "capture", "record", "stream", "creator", "format", "linter", "tester",
    "builder", "bundler", "packer", "deploy", "remote", "local", "global", "shared", "static",
    "native", "binary", "portable", "bundle", "suite", "group", "stack", "layer", "space",
    "world", "works", "house", "press", "point", "table", "chart", "graph", "sheet", "notes",
    "share", "vault", "crypt", "shield", "armor", "block", "chain", "flash", "pulse", "wave",
    "spark", "flame", "night", "storm", "frost", "scale", "scope", "sense", "sight", "touch",
    "voice", "speak", "music", "photo", "paint", "sketch", "design", "model", "stage", "scene",
    "movie", "radio", "track", "trail", "audit", "probe", "stats", "meter", "gauge", "clock",
    "timer", "alarm", "index", "types", "paths", "bytes", "chars", "lines", "words", "names",
    "codes", "rules", "modes", "nodes", "boxes", "cards", "views", "pages", "items", "lists",
    "trees", "proto", "async", "micro", "multi", "super", "hyper", "inter", "trans",
];

fn short_suite_name(name: &str) -> String {
    let mut lo = name.trim().to_ascii_lowercase();
    let dp: Vec<&str> = lo.split('.').collect();
    if dp.len() >= 3
        && dp[0].len() >= 2
        && dp[0].chars().all(|c| c.is_ascii_alphabetic())
    {
        lo = dp.last().copied().unwrap_or(&lo).to_string();
    }
    for suf in [
        "-launcher",
        "-bin",
        "-git",
        "-debug",
        "-desktop",
        "-cli",
        "-appimage",
    ] {
        if let Some(stem) = lo.strip_suffix(suf) {
            if stem.len() >= 3 {
                lo = stem.to_string();
                break;
            }
        }
    }
    lo
}

/// Groups software indices into coherent collapsible families using a 3-pass automatic algorithm:
/// - Pass 1 counts base family keys across all items (so `linux` pairs with `linux-firmware`,
///   `git` with `git-lfs`, `ai.storyteller.artcraft-launcher` with `ai.storyteller.cadcraft`, etc.).
/// - Pass 2 absorbs `lib32-<family>-*` items into `<family>` when that family exists (e.g.
///   `lib32-nvidia-580xx-utils` joins `nvidia`, `lib32-alsa-lib` joins `alsa`).
/// - Pass 3 detects strong non-generic brand/suite suffixes shared by 3+ distinct apps (e.g. `*craft`
///   unifies `filmcraft`, `pdfcraft`, `photocraft`, `vectorcraft`, `solidcraft`, and `ai.storyteller.*`
///   into a single `craft` suite without false positives on generic suffixes like `utils`/`libs`).
/// Returns `(families_with_2_or_more, standalone_indices)`.
pub fn group_software_by_family(
    records: &[SoftwareRecord],
) -> (std::collections::BTreeMap<String, Vec<usize>>, Vec<usize>) {
    use std::collections::{BTreeMap, HashMap, HashSet};

    // Pass 1: compute initial candidate keys (for `lib32-foo-*`, inspect `foo` separately)
    let mut non_lib32_counts: HashMap<String, usize> = HashMap::new();
    let mut raw_keys: Vec<Option<String>> = Vec::with_capacity(records.len());

    for rec in records {
        let lower = rec.name.trim().to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("lib32-") {
            let sub = extract_family_prefix(rest);
            raw_keys.push(sub.map(|s| format!("__lib32__:{s}")));
        } else {
            let key = extract_family_prefix(&lower);
            if let Some(ref k) = key {
                *non_lib32_counts.entry(k.clone()).or_insert(0) += 1;
            }
            raw_keys.push(key);
        }
    }

    // Pass 2: resolve `lib32-*` into existing sibling family if present, else `lib32`
    let mut keys: Vec<Option<String>> = Vec::with_capacity(records.len());
    for key_opt in raw_keys {
        let resolved = match key_opt {
            Some(ref k) if k.starts_with("__lib32__:") => {
                let sub = &k["__lib32__:".len()..];
                if non_lib32_counts.get(sub).copied().unwrap_or(0) >= 1 {
                    Some(sub.to_string())
                } else {
                    Some("lib32".to_string())
                }
            }
            other => other,
        };
        keys.push(resolved);
    }

    // Pass 3: detect strong brand/suite suffixes shared by >= 3 distinct apps
    let short_names: Vec<String> = records.iter().map(|r| short_suite_name(&r.name)).collect();
    let mut suf_members: HashMap<String, HashSet<usize>> = HashMap::new();
    for (idx, sn) in short_names.iter().enumerate() {
        if sn.contains('-') || !sn.is_ascii() {
            continue;
        }
        for slen in 5..=7 {
            if sn.len() >= slen + 3 {
                let suf = &sn[sn.len() - slen..];
                if suf.chars().all(|c| c.is_ascii_alphabetic())
                    && !GENERIC_SUITE_SUFFIXES.contains(&suf)
                {
                    suf_members.entry(suf.to_string()).or_default().insert(idx);
                }
            }
        }
    }

    // Keep dominant suffixes (>= 3 distinct short names, and drop longer sub-suffixes like `dcraft` when `craft` covers more)
    let mut candidates: Vec<(String, HashSet<usize>, usize)> = suf_members
        .into_iter()
        .filter_map(|(suf, idxs)| {
            let distinct_stems: HashSet<&str> =
                idxs.iter().map(|&i| short_names[i].as_str()).collect();
            if distinct_stems.len() >= 3 {
                Some((suf, idxs, distinct_stems.len()))
            } else {
                None
            }
        })
        .collect();
    candidates.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.len().cmp(&b.0.len())));

    let mut winning_suffixes: Vec<(String, HashSet<usize>, usize)> = Vec::new();
    for (suf, idxs, distinct_cnt) in candidates {
        if winning_suffixes
            .iter()
            .any(|(w, _, w_cnt)| suf.ends_with(w.as_str()) && *w_cnt >= distinct_cnt)
        {
            continue;
        }
        winning_suffixes.push((suf, idxs, distinct_cnt));
    }

    if !winning_suffixes.is_empty() {
        let mut key_members: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, k) in keys.iter().enumerate() {
            if let Some(key) = k {
                key_members.entry(key.clone()).or_default().push(i);
            }
        }

        for (suf, suf_idxs, _) in &winning_suffixes {
            let prefix_dash = format!("{suf}-");
            // Unify any existing group whose majority matches this suite (e.g. `ai.storyteller`, `filmcraft`+`filmcraft-debug`)
            for (k, members) in &key_members {
                let hits = members
                    .iter()
                    .filter(|&&i| {
                        suf_idxs.contains(&i) || short_names[i].starts_with(&prefix_dash)
                    })
                    .count();
                if hits > 0 && hits * 2 >= members.len() {
                    let is_safe_merge = k.contains('.')
                        || members.len() <= 2
                        || hits == members.len();
                    if is_safe_merge {
                        for &i in members {
                            keys[i] = Some(suf.clone());
                        }
                    }
                }
            }
            // Pull standalone items matching the suffix or `<suf>-*`
            for &i in suf_idxs {
                let cur_len = keys[i]
                    .as_ref()
                    .and_then(|k| key_members.get(k))
                    .map(|v| v.len())
                    .unwrap_or(0);
                if cur_len < 2 || keys[i].as_deref().map(|k| k.contains('.')).unwrap_or(false) {
                    keys[i] = Some(suf.clone());
                }
            }
        }
    }

    let mut total_counts: HashMap<String, usize> = HashMap::new();
    for k in keys.iter().flatten() {
        *total_counts.entry(k.clone()).or_insert(0) += 1;
    }

    let mut families: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut standalone: Vec<usize> = Vec::new();

    for (idx, key_opt) in keys.into_iter().enumerate() {
        if let Some(key) = key_opt {
            if total_counts.get(&key).copied().unwrap_or(0) >= 2 {
                families.entry(key).or_default().push(idx);
                continue;
            }
        }
        standalone.push(idx);
    }

    (families, standalone)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DependencyEntry {
    pub dep_name: String,
    pub dep_kind: DepKind,
    pub version_constraint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BinaryEntry {
    pub path: String,
    pub bin_name: String,
}

#[derive(Debug, Clone)]
pub struct ScannedSoftware {
    pub id: String,
    pub name: String,
    pub source: SourceKind,
    pub category: Category,
    pub install_reason: InstallReason,
    pub version: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub size_bytes: Option<i64>,
    pub install_path: Option<String>,
    pub installed_at: Option<i64>,
    pub content_hash: Option<String>,
    pub dependencies: Vec<DependencyEntry>,
    pub binaries: Vec<BinaryEntry>,
}

#[derive(Debug, Clone)]
pub struct HistoricalEvent {
    pub software_id: String,
    pub name: String,
    pub source: SourceKind,
    pub event_type: EventType,
    pub from_version: Option<String>,
    pub to_version: Option<String>,
    pub timestamp: i64,
    pub source_detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoftwareRecord {
    pub id: String,
    pub name: String,
    pub source: SourceKind,
    pub category: Category,
    pub status: SoftwareStatus,
    pub install_reason: InstallReason,
    pub current_version: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub size_bytes: Option<i64>,
    pub install_path: Option<String>,
    pub content_hash: Option<String>,
    pub first_installed_at: Option<i64>,
    pub last_updated_at: Option<i64>,
    pub removed_at: Option<i64>,
    pub last_seen_at: i64,
    pub open_count: i64,
    pub last_used_at: Option<i64>,
    pub total_runtime_secs: i64,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventRecord {
    pub id: i64,
    pub software_id: String,
    pub software_name: String,
    pub source: SourceKind,
    pub event_type: EventType,
    pub from_version: Option<String>,
    pub to_version: Option<String>,
    pub timestamp: i64,
    pub source_detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyRecord {
    pub software_id: String,
    pub dep_name: String,
    pub dep_kind: DepKind,
    pub version_constraint: Option<String>,
    pub dep_description: Option<String>,
    pub dep_software_id: Option<String>,
    pub dep_installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReverseDepRecord {
    pub software_id: String,
    pub name: String,
    pub source: SourceKind,
    pub install_reason: InstallReason,
    pub dep_kind: DepKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotRecord {
    pub id: i64,
    pub label: Option<String>,
    pub created_at: i64,
    pub installed_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotItem {
    pub software_id: String,
    pub name: String,
    pub source: SourceKind,
    pub version: Option<String>,
    pub install_reason: InstallReason,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionChange {
    pub software_id: String,
    pub name: String,
    pub source: SourceKind,
    pub from_version: Option<String>,
    pub to_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotDiff {
    pub from_label: String,
    pub to_label: String,
    pub added: Vec<SnapshotItem>,
    pub removed: Vec<SnapshotItem>,
    pub changed: Vec<VersionChange>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatsSummary {
    pub installed_total: i64,
    pub explicit_total: i64,
    pub removed_total: i64,
    pub events_total: i64,
    pub snapshots_total: i64,
    pub total_size_bytes: i64,
    pub total_opens: i64,
    pub by_source: Vec<(SourceKind, i64)>,
}

pub fn make_software_id(source: SourceKind, name: &str) -> String {
    format!("{}:{}", source.as_str(), name)
}

pub fn format_bytes(bytes: i64) -> String {
    if bytes <= 0 {
        return "-".to_string();
    }
    const UNITS: &[&str] = &["B", "KiB", "MiB", "GiB", "TiB"];
    let mut val = bytes as f64;
    let mut idx = 0;
    while val >= 1024.0 && idx + 1 < UNITS.len() {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{} B", bytes)
    } else {
        format!("{:.1} {}", val, UNITS[idx])
    }
}

pub fn format_duration(secs: i64) -> String {
    if secs <= 0 {
        return "-".to_string();
    }
    let hours = secs / 3600;
    let mins = (secs % 3600) / 60;
    let rem = secs % 60;
    if hours > 0 {
        format!("{}h {:02}m", hours, mins)
    } else if mins > 0 {
        format!("{}m {:02}s", mins, rem)
    } else {
        format!("{}s", rem)
    }
}

/// Formats age (`now - installed_at`) using compact spaced denominations:
/// `0D`, `xD`, `xM`, `xM xD`, `xY`, `xY xM`, `xY xD`.
pub fn format_age(installed_at: Option<i64>, now_ts: i64) -> String {
    let Some(ts) = installed_at else {
        return "-".to_string();
    };
    let elapsed_secs = (now_ts - ts).max(0);
    let total_days = elapsed_secs / 86_400;

    if total_days < 30 {
        return format!("{}D", total_days);
    }

    if total_days < 365 {
        let months = total_days / 30;
        let days = total_days % 30;
        return if days == 0 {
            format!("{}M", months)
        } else {
            format!("{}M {}D", months, days)
        };
    }

    let years = total_days / 365;
    let rem = total_days % 365;
    let months = rem / 30;
    let days = rem % 30;

    if months > 0 {
        format!("{}Y {}M", years, months)
    } else if days > 0 {
        format!("{}Y {}D", years, days)
    } else {
        format!("{}Y", years)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_age_denominations_cleanly() {
        let now = 2_000_000_000i64;
        let day = 86_400i64;
        assert_eq!(format_age(None, now), "-");
        assert_eq!(format_age(Some(now - 3600), now), "0D");
        assert_eq!(format_age(Some(now - 5 * day), now), "5D");
        assert_eq!(format_age(Some(now - 90 * day), now), "3M");
        assert_eq!(format_age(Some(now - 171 * day), now), "5M 21D");
        assert_eq!(format_age(Some(now - 365 * day), now), "1Y");
        assert_eq!(format_age(Some(now - (365 + 12) * day), now), "1Y 12D");
        assert_eq!(format_age(Some(now - (365 + 125) * day), now), "1Y 4M");
    }

    fn dummy_rec(id: &str, name: &str, src: SourceKind) -> SoftwareRecord {
        SoftwareRecord {
            id: id.to_string(),
            name: name.to_string(),
            source: src,
            category: Category::Other,
            status: SoftwareStatus::Installed,
            install_reason: InstallReason::Explicit,
            current_version: None,
            description: None,
            url: None,
            size_bytes: None,
            install_path: None,
            content_hash: None,
            first_installed_at: None,
            last_updated_at: None,
            removed_at: None,
            last_seen_at: 0,
            open_count: 0,
            last_used_at: None,
            total_runtime_secs: 0,
            notes: None,
        }
    }

    #[test]
    fn groups_families_consistently_across_base_reverse_dns_lib32_and_toolkits() {
        let recs = vec![
            dummy_rec("aur:ai.storyteller.artcraft-launcher", "ai.storyteller.artcraft-launcher", SourceKind::Aur),
            dummy_rec("aur:ai.storyteller.cadcraft", "ai.storyteller.cadcraft", SourceKind::Aur),
            dummy_rec("aur:ai.storyteller.craft-anything", "ai.storyteller.craft-anything", SourceKind::Aur),
            dummy_rec("aur:ai.storyteller.deckcraft", "ai.storyteller.deckcraft", SourceKind::Aur),
            dummy_rec("appimage:filmcraft", "filmcraft", SourceKind::AppImage),
            dummy_rec("appimage:pdfcraft", "pdfcraft", SourceKind::AppImage),
            dummy_rec("appimage:photocraft", "photocraft", SourceKind::AppImage),
            dummy_rec("aur:io.tangencylabs.solidcraft", "io.tangencylabs.solidcraft", SourceKind::Aur),
            dummy_rec("pacman:linux", "linux", SourceKind::Pacman),
            dummy_rec("pacman:linux-firmware", "linux-firmware", SourceKind::Pacman),
            dummy_rec("pacman:git", "git", SourceKind::Pacman),
            dummy_rec("pacman:git-lfs", "git-lfs", SourceKind::Pacman),
            dummy_rec("pacman:alsa-utils", "alsa-utils", SourceKind::Pacman),
            dummy_rec("pacman:lib32-alsa-lib", "lib32-alsa-lib", SourceKind::Pacman),
            dummy_rec("aur:nvidia-580xx-dkms", "nvidia-580xx-dkms", SourceKind::Aur),
            dummy_rec("aur:lib32-nvidia-580xx-utils", "lib32-nvidia-580xx-utils", SourceKind::Aur),
            dummy_rec("pacman:gstreamer", "gstreamer", SourceKind::Pacman),
            dummy_rec("pacman:gst-plugins-good", "gst-plugins-good", SourceKind::Pacman),
            dummy_rec("pacman:gtk3", "gtk3", SourceKind::Pacman),
            dummy_rec("pacman:gtk4", "gtk4", SourceKind::Pacman),
            dummy_rec("pacman:gtk-layer-shell", "gtk-layer-shell", SourceKind::Pacman),
            dummy_rec("pacman:croc", "croc", SourceKind::Pacman),
            dummy_rec("portable:croc", "croc", SourceKind::Portable),
            dummy_rec("pacman:pciutils", "pciutils", SourceKind::Pacman),
            dummy_rec("pacman:coreutils", "coreutils", SourceKind::Pacman),
            dummy_rec("pacman:diffutils", "diffutils", SourceKind::Pacman),
            dummy_rec("pacman:firefox", "firefox", SourceKind::Pacman),
        ];

        let (families, standalone) = group_software_by_family(&recs);
        // All 8 craft apps (ai.storyteller.*, AppImages, and io.tangencylabs.solidcraft) unify into `craft`
        assert_eq!(families.get("craft").map(|v| v.len()), Some(8));
        assert_eq!(families.get("linux").map(|v| v.len()), Some(2));
        assert_eq!(families.get("git").map(|v| v.len()), Some(2));
        assert_eq!(families.get("alsa").map(|v| v.len()), Some(2));
        assert_eq!(families.get("nvidia").map(|v| v.len()), Some(2));
        assert_eq!(families.get("gst").map(|v| v.len()), Some(2));
        assert_eq!(families.get("gtk").map(|v| v.len()), Some(3));
        assert_eq!(families.get("croc").map(|v| v.len()), Some(2));
        // Generic `utils` suffix must NOT merge unrelated packages
        assert!(!families.contains_key("utils"));
        assert_eq!(standalone.len(), 4);
    }
}
