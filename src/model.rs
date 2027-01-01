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

/// Derives a package family prefix for collapsing sibling packages (e.g. `alsa-firmware` -> `alsa`).
pub fn extract_family_prefix(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    // Skip reverse-DNS names like org.mozilla.firefox or ai.storyteller.*
    if lower.contains('.') && !lower.contains('-') {
        return lower.split('.').take(2).collect::<Vec<_>>().join(".").into();
    }
    let parts: Vec<&str> = lower.split('-').collect();
    if parts.len() < 2 {
        return None;
    }
    // Group lib32-alsa-lib under `lib32`, python-numpy under `python`, alsa-utils under `alsa`
    let first = parts[0];
    if first.len() >= 2 {
        Some(first.to_string())
    } else {
        None
    }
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
}
