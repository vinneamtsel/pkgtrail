pub mod apt;
pub mod dnf;
pub mod flatpak;
pub mod pacman;
pub mod portable;

use crate::config::Config;
use crate::model::{DepKind, DependencyEntry, HistoricalEvent, ScannedSoftware, SourceKind};
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub trait SourceBackend: Send + Sync {
    fn name(&self) -> &'static str;
    fn managed_sources(&self) -> &'static [SourceKind];
    fn is_available(&self) -> bool;
    fn scan_installed(&self) -> Result<Vec<ScannedSoftware>>;
    fn read_history(&self) -> Result<Vec<HistoricalEvent>>;
}

pub fn build_backends(config: &Config) -> Vec<Box<dyn SourceBackend>> {
    vec![
        Box::new(pacman::PacmanBackend::default()),
        Box::new(flatpak::FlatpakBackend),
        Box::new(portable::PortableBackend::new(config.watch_dirs.clone())),
        Box::new(apt::AptBackend::default()),
        Box::new(dnf::DnfBackend::default()),
    ]
}

/// Inspects an ELF binary safely (without executing it) and extracts `DT_NEEDED` shared libraries.
/// Caps file reads to 32 MiB so huge self-extracting bundles / AppImages never stall or spike RAM.
pub fn extract_elf_shared_libs(path: &Path) -> Vec<DependencyEntry> {
    const MAX_ELF_READ_BYTES: u64 = 32 * 1024 * 1024;
    let Ok(meta) = fs::metadata(path) else {
        return Vec::new();
    };
    if meta.len() < 64 || meta.len() > MAX_ELF_READ_BYTES {
        return Vec::new();
    }
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    if bytes.len() < 4 || &bytes[0..4] != b"\x7fELF" {
        return Vec::new();
    }
    match goblin::elf::Elf::parse(&bytes) {
        Ok(elf) => elf
            .libraries
            .into_iter()
            .map(|lib| DependencyEntry {
                dep_name: lib.to_string(),
                dep_kind: DepKind::SharedLib,
                version_constraint: None,
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// Checks if a file looks like an AppImage (extension or ELF magic bytes `AI\x01`/`AI\x02` at offset 8).
pub fn is_appimage(path: &Path) -> bool {
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        if ext.eq_ignore_ascii_case("appimage") {
            return true;
        }
    }
    if let Ok(mut file) = fs::File::open(path) {
        use std::io::Read;
        let mut header = [0u8; 16];
        if file.read_exact(&mut header).is_ok() {
            if &header[0..4] == b"\x7fELF"
                && &header[8..10] == b"AI"
                && (header[10] == 1 || header[10] == 2)
            {
                return true;
            }
        }
    }
    false
}

/// Pre-indexed directory listing of user XDG roots (config, data, cache, state, home dotfiles)
/// so scanning 1,000+ packages during `sync` stays O(1) per lookup instead of hitting the filesystem repeatedly.
struct UserDataIndex {
    config_entries: HashMap<String, PathBuf>,
    data_entries: HashMap<String, PathBuf>,
    cache_entries: HashMap<String, PathBuf>,
    state_entries: HashMap<String, PathBuf>,
    home_dotfiles: HashMap<String, PathBuf>,
    desktop_entries: Vec<(String, PathBuf)>,
}

impl UserDataIndex {
    fn build() -> Self {
        let mut idx = Self {
            config_entries: HashMap::new(),
            data_entries: HashMap::new(),
            cache_entries: HashMap::new(),
            state_entries: HashMap::new(),
            home_dotfiles: HashMap::new(),
            desktop_entries: Vec::new(),
        };

        if let Some(cfg) = dirs::config_dir() {
            Self::index_dir(&cfg, &mut idx.config_entries);
        }
        if let Some(data) = dirs::data_local_dir() {
            Self::index_dir(&data, &mut idx.data_entries);
            let apps_dir = data.join("applications");
            if let Ok(entries) = fs::read_dir(apps_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("desktop") {
                        if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                            idx.desktop_entries.push((stem.to_ascii_lowercase(), p));
                        }
                    }
                }
            }
        }
        if let Some(cache) = dirs::cache_dir() {
            Self::index_dir(&cache, &mut idx.cache_entries);
        }
        if let Some(state) = dirs::state_dir() {
            Self::index_dir(&state, &mut idx.state_entries);
        } else if let Some(home) = dirs::home_dir() {
            Self::index_dir(&home.join(".local/state"), &mut idx.state_entries);
        }
        if let Some(home) = dirs::home_dir() {
            if let Ok(entries) = fs::read_dir(home) {
                for entry in entries.flatten() {
                    let fname = entry.file_name();
                    let Some(s) = fname.to_str() else {
                        continue;
                    };
                    if let Some(stripped) = s.strip_prefix('.') {
                        if !stripped.is_empty() && stripped != "." {
                            idx.home_dotfiles
                                .insert(stripped.to_ascii_lowercase(), entry.path());
                        }
                    }
                }
            }
        }

        idx
    }

    fn index_dir(dir: &Path, map: &mut HashMap<String, PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                map.insert(name.to_ascii_lowercase(), entry.path());
            }
        }
    }
}

fn user_data_index() -> &'static UserDataIndex {
    static IDX: OnceLock<UserDataIndex> = OnceLock::new();
    IDX.get_or_init(UserDataIndex::build)
}

const GENERIC_BLOCKLIST: &[&str] = &[
    "bin",
    "lib",
    "usr",
    "etc",
    "var",
    "tmp",
    "opt",
    "home",
    "root",
    "boot",
    "dev",
    "proc",
    "sys",
    "share",
    "config",
    "cache",
    "local",
    "state",
    "applications",
    "systemd",
    "dbus",
    "dconf",
    "fontconfig",
    "fonts",
    "icons",
    "themes",
    "pulse",
    "pipewire",
    "xorg",
    "wayland",
    "gtk-2.0",
    "gtk-3.0",
    "gtk-4.0",
    "qt5",
    "qt6",
    "base",
    "core",
    "linux",
    "glibc",
    "gcc",
    "sh",
    "bash",
    "zsh",
    "fish",
    "ssh",
    "gnupg",
    "pki",
    "Trash",
    "trash",
];

/// Generates safe normalized candidate directory names for matching stored user data.
pub fn data_name_candidates(name: &str) -> Vec<String> {
    let mut cands = Vec::new();
    let mut push = |s: &str| {
        let low = s.trim().to_ascii_lowercase();
        if low.len() < 2 {
            return;
        }
        if GENERIC_BLOCKLIST.iter().any(|b| b.eq_ignore_ascii_case(&low)) {
            return;
        }
        if !cands.contains(&low) {
            cands.push(low);
        }
    };

    let low = name.trim().to_ascii_lowercase();
    push(&low);

    // Reverse-DNS names like `ai.storyteller.artcraft-launcher` or `org.mozilla.firefox`
    if low.contains('.') {
        if let Some(last) = low.rsplit('.').next() {
            push(last);
        }
    }

    // Strip common packaging suffixes: `-bin`, `-git`, `-appimage`, `-desktop`, `-nightly`, `-beta`
    let suffixes = [
        "-bin",
        "-git",
        "-appimage",
        "-nightly",
        "-beta",
        "-desktop",
        "-cli",
        "-linux",
        "-x86_64",
    ];
    let mut current = low.clone();
    for _ in 0..2 {
        let mut stripped_any = false;
        for suf in suffixes {
            if let Some(base) = current.strip_suffix(suf) {
                if base.len() >= 3 {
                    push(base);
                    current = base.to_string();
                    stripped_any = true;
                    break;
                }
            }
        }
        if !stripped_any {
            break;
        }
    }

    cands
}

/// Discovers stored user config, data, cache, state, dotfile, and user `.desktop` paths for a package/app.
/// Uses a cached directory index when called during `sync` for speed.
pub fn discover_xdg_dirs(name: &str) -> Vec<DependencyEntry> {
    discover_stored_data_with_index(name, None, user_data_index())
}

/// Live (uncached) stored data discovery for a specific app (used by `info` and `remove` so newly created
/// folders appear immediately without requiring a restart).
pub fn discover_stored_data_live(name: &str, install_path: Option<&str>) -> Vec<DependencyEntry> {
    let idx = UserDataIndex::build();
    discover_stored_data_with_index(name, install_path, &idx)
}

fn discover_stored_data_with_index(
    name: &str,
    install_path: Option<&str>,
    idx: &UserDataIndex,
) -> Vec<DependencyEntry> {
    let cands = data_name_candidates(name);
    let mut deps = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    let mut add = |p: PathBuf, kind: DepKind| {
        if p.exists() && seen.insert(p.clone()) {
            deps.push(DependencyEntry {
                dep_name: p.to_string_lossy().to_string(),
                dep_kind: kind,
                version_constraint: None,
            });
        }
    };

    for cand in &cands {
        if let Some(p) = idx.config_entries.get(cand) {
            add(p.clone(), DepKind::ConfigDir);
        }
        if let Some(p) = idx.data_entries.get(cand) {
            add(p.clone(), DepKind::DataDir);
        }
        if let Some(p) = idx.cache_entries.get(cand) {
            add(p.clone(), DepKind::CacheDir);
        }
        if let Some(p) = idx.state_entries.get(cand) {
            add(p.clone(), DepKind::DataDir);
        }
        // Only match home dotdirs (`~/.<name>`) for names >= 3 chars to avoid false hits
        if cand.len() >= 3 {
            if let Some(p) = idx.home_dotfiles.get(cand) {
                add(p.clone(), DepKind::DataDir);
            }
        }
        // Match user-created .desktop launchers in ~/.local/share/applications/
        if cand.len() >= 3 {
            for (stem, dp) in &idx.desktop_entries {
                if stem == cand || stem.ends_with(&format!(".{}", cand)) {
                    add(dp.clone(), DepKind::DataDir);
                }
            }
        }
    }

    // If install_path is a symlink inside user home pointing into a dedicated per-app bundle dir
    // (e.g. ~/.local/opt/<app>/..., ~/.local/share/<app>/..., ~/.<app>/...), record that app data dir too.
    if let Some(ip) = install_path {
        if let Some(bundle) = detect_symlink_app_bundle(Path::new(ip), &cands) {
            add(bundle, DepKind::DataDir);
        }
    }

    deps
}

/// Detects if a portable symlink (like `~/.local/bin/codex -> ~/.codex/packages/.../codex`)
/// lives inside an app-owned directory under `$HOME`. Never returns shared container roots.
fn detect_symlink_app_bundle(link_path: &Path, cands: &[String]) -> Option<PathBuf> {
    let meta = fs::symlink_metadata(link_path).ok()?;
    if !meta.file_type().is_symlink() {
        return None;
    }
    let target = fs::canonicalize(link_path).ok()?;
    let home = dirs::home_dir()?;
    let rel = target.strip_prefix(&home).ok()?;
    let comps: Vec<String> = rel
        .components()
        .filter_map(|c| c.as_os_str().to_str().map(|s| s.to_string()))
        .collect();
    if comps.is_empty() {
        return None;
    }

    // Case 1: ~/.<app>/...
    if let Some(dot_name) = comps[0].strip_prefix('.') {
        let low = dot_name.to_ascii_lowercase();
        if cands.iter().any(|c| c == &low) {
            return Some(home.join(&comps[0]));
        }
    }

    // Case 2: ~/.local/opt/<app>/... or ~/.local/share/<app>/...
    if comps.len() >= 3 && comps[0] == ".local" && (comps[1] == "opt" || comps[1] == "share") {
        let sub_low = comps[2].to_ascii_lowercase();
        if cands.iter().any(|c| sub_low == *c || sub_low.starts_with(&format!("{}-", c))) {
            return Some(home.join(&comps[0]).join(&comps[1]).join(&comps[2]));
        }
        // Case 3: ~/.local/share/uv/tools/<tool>/...
        if comps.len() >= 5 && comps[1] == "share" && comps[2] == "uv" && comps[3] == "tools" {
            let tool_low = comps[4].to_ascii_lowercase();
            if cands.iter().any(|c| tool_low == *c) {
                return Some(
                    home.join(&comps[0])
                        .join(&comps[1])
                        .join(&comps[2])
                        .join(&comps[3])
                        .join(&comps[4]),
                );
            }
        }
    }

    None
}

/// Computes the disk size of a file or directory with a safety entry cap so huge directories stay snappy.
pub fn compute_path_size(path: &Path) -> u64 {
    const MAX_ENTRIES: usize = 8_000;
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return meta.len();
    }
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }

    let mut total = 0u64;
    let mut visited = 0usize;
    let mut stack = vec![path.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > MAX_ENTRIES {
                return total;
            }
            let p = entry.path();
            let Ok(m) = fs::symlink_metadata(&p) else {
                continue;
            };
            if m.file_type().is_symlink() {
                continue;
            }
            if m.is_file() {
                total = total.saturating_add(m.len());
            } else if m.is_dir() {
                stack.push(p);
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_smart_data_candidates() {
        let c1 = data_name_candidates("ai.storyteller.artcraft-launcher");
        assert!(c1.contains(&"artcraft-launcher".to_string()));

        let c2 = data_name_candidates("opencode-desktop-bin");
        assert!(c2.contains(&"opencode-desktop".to_string()));
        assert!(c2.contains(&"opencode".to_string()));

        let c3 = data_name_candidates("Cursor");
        assert!(c3.contains(&"cursor".to_string()));
    }
}
