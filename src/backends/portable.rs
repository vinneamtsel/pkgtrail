use crate::backends::{SourceBackend, extract_elf_shared_libs, is_appimage};
use crate::model::*;
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub struct PortableBackend {
    pub watch_dirs: Vec<PathBuf>,
}

impl PortableBackend {
    pub fn new(watch_dirs: Vec<PathBuf>) -> Self {
        Self { watch_dirs }
    }

    /// Computes a fast SHA-256 fingerprint: full file for <= 4 MiB, or size + head/mid/tail chunks
    /// (512 KiB each) for large AppImages/bundles so sync stays sub-second even on gigabytes of apps.
    fn file_sha256_short(path: &Path) -> Option<String> {
        const FULL_HASH_LIMIT: u64 = 4 * 1024 * 1024;
        const CHUNK_SIZE: usize = 512 * 1024;

        let mut file = fs::File::open(path).ok()?;
        let len = file.metadata().ok()?.len();
        let mut hasher = Sha256::new();
        hasher.update(len.to_le_bytes());

        if len <= FULL_HASH_LIMIT {
            let mut buf = [0u8; 64 * 1024];
            loop {
                let n = file.read(&mut buf).ok()?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
        } else {
            let mut buf = vec![0u8; CHUNK_SIZE];
            let offsets = [
                0u64,
                (len / 2).saturating_sub((CHUNK_SIZE / 2) as u64),
                len.saturating_sub(CHUNK_SIZE as u64),
            ];
            for off in offsets {
                if file.seek(SeekFrom::Start(off)).is_ok() {
                    if let Ok(n) = file.read(&mut buf) {
                        hasher.update(&buf[..n]);
                    }
                }
            }
        }

        let digest = hasher.finalize();
        let hex: String = digest.iter().take(6).map(|b| format!("{:02x}", b)).collect();
        Some(hex)
    }

    fn clean_appimage_name(filename: &str) -> String {
        let stripped = filename
            .strip_suffix(".AppImage")
            .or_else(|| filename.strip_suffix(".appimage"))
            .unwrap_or(filename);
        // Strip common trailing version/arch suffixes like Obsidian-1.7.4-x86_64 -> Obsidian
        let lower = stripped.to_ascii_lowercase();
        let mut name_parts = Vec::new();
        for part in stripped.split(['-', '_']) {
            if part.is_empty() {
                continue;
            }
            let first = part.chars().next().unwrap_or(' ');
            let p_low = part.to_ascii_lowercase();
            let looks_version = first.is_ascii_digit()
                || (p_low.starts_with('v')
                    && part.chars().nth(1).map(|c| c.is_ascii_digit()).unwrap_or(false));
            let looks_arch = matches!(
                p_low.as_str(),
                "x86_64" | "amd64" | "x64" | "arm64" | "aarch64" | "linux" | "gnu"
            );
            if (looks_version || looks_arch) && !name_parts.is_empty() {
                break;
            }
            name_parts.push(part);
        }
        if name_parts.is_empty() {
            lower
        } else {
            name_parts.join("-")
        }
    }

    fn extract_version_hint(filename: &str) -> Option<String> {
        let stripped = filename
            .strip_suffix(".AppImage")
            .or_else(|| filename.strip_suffix(".appimage"))
            .unwrap_or(filename);
        for part in stripped.split(['-', '_']) {
            let trimmed = part.trim_start_matches('v');
            if trimmed.contains('.') && trimmed.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                return Some(trimmed.to_string());
            }
        }
        None
    }

    fn scan_dir(
        dir: &Path,
        depth: usize,
        seen_paths: &mut HashSet<PathBuf>,
        out: &mut Vec<ScannedSoftware>,
    ) {
        if depth > 2 || !dir.is_dir() {
            return;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };

        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(sym_meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if sym_meta.is_dir() {
                Self::scan_dir(&path, depth + 1, seen_paths, out);
                continue;
            }

            let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());

            // Skip symlinks pointing directly into /usr/bin or /usr/lib (already tracked by system pkg manager)
            if sym_meta.file_type().is_symlink() {
                let target_str = canonical.to_string_lossy();
                if target_str.starts_with("/usr/bin/")
                    || target_str.starts_with("/usr/lib/")
                    || target_str.starts_with("/usr/sbin/")
                {
                    continue;
                }
            }

            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }

            let is_exec = (meta.permissions().mode() & 0o111) != 0;
            let appimage = is_appimage(&path);
            if !is_exec && !appimage {
                continue;
            }

            if !seen_paths.insert(canonical.clone()) {
                continue;
            }

            let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if file_name.starts_with('.') {
                continue;
            }

            let (source, name) = if appimage {
                (SourceKind::AppImage, Self::clean_appimage_name(file_name))
            } else {
                (SourceKind::Portable, file_name.to_string())
            };

            let hash = Self::file_sha256_short(&canonical);
            let version = Self::extract_version_hint(file_name)
                .or_else(|| hash.as_ref().map(|h| format!("sha:{}", h)));

            let installed_at = meta
                .created()
                .ok()
                .or_else(|| meta.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64);

            let mut dependencies = extract_elf_shared_libs(&canonical);
            dependencies.extend(crate::backends::discover_stored_data_live(
                &name,
                Some(&path.to_string_lossy()),
            ));

            let mut binaries = vec![BinaryEntry {
                path: path.to_string_lossy().to_string(),
                bin_name: file_name.to_string(),
            }];
            if canonical != path {
                binaries.push(BinaryEntry {
                    path: canonical.to_string_lossy().to_string(),
                    bin_name: canonical
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(file_name)
                        .to_string(),
                });
            }

            let description = Some(if appimage {
                format!("Portable AppImage at {}", path.display())
            } else {
                format!("Portable executable at {}", path.display())
            });

            let category = if appimage {
                Category::Apps
            } else {
                Category::CliDev
            };

            out.push(ScannedSoftware {
                id: make_software_id(source, &name),
                name,
                source,
                category,
                install_reason: InstallReason::Explicit,
                version,
                description,
                url: None,
                size_bytes: Some(meta.len() as i64),
                install_path: Some(path.to_string_lossy().to_string()),
                installed_at,
                content_hash: hash,
                dependencies,
                binaries,
            });
        }
    }
}

impl SourceBackend for PortableBackend {
    fn name(&self) -> &'static str {
        "portable"
    }

    fn managed_sources(&self) -> &'static [SourceKind] {
        &[SourceKind::AppImage, SourceKind::Portable]
    }

    fn is_available(&self) -> bool {
        true
    }

    fn scan_installed(&self) -> Result<Vec<ScannedSoftware>> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for dir in &self.watch_dirs {
            Self::scan_dir(dir, 0, &mut seen, &mut out);
        }
        Ok(out)
    }

    fn read_history(&self) -> Result<Vec<HistoricalEvent>> {
        // Portable binaries have no central system log; history is tracked via pkgtrail's own sync & watcher.
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_appimage_names_and_extracts_versions() {
        assert_eq!(
            PortableBackend::clean_appimage_name("Obsidian-1.7.4-x86_64.AppImage"),
            "Obsidian"
        );
        assert_eq!(
            PortableBackend::extract_version_hint("Obsidian-1.7.4-x86_64.AppImage").as_deref(),
            Some("1.7.4")
        );
        assert_eq!(
            PortableBackend::clean_appimage_name("Cursor-0.45.11-x86_64.AppImage"),
            "Cursor"
        );
    }
}
