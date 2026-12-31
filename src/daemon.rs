use crate::config::Config;
use crate::db::{BinaryIndex, Database};
use crate::sync;
use anyhow::Result;
use chrono::Utc;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
struct ActiveSession {
    session_id: i64,
    last_flushed_ts: i64,
}

#[derive(Debug, Clone)]
struct RunningHit {
    software_id: String,
    pid: i64,
    executable: String,
}

fn current_uid() -> Option<u32> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            return rest.split_whitespace().next()?.parse::<u32>().ok();
        }
    }
    None
}

fn read_proc_env_var(pid_dir: &Path, key: &str) -> Option<String> {
    let bytes = fs::read(pid_dir.join("environ")).ok()?;
    let prefix = format!("{}=", key);
    for slice in bytes.split(|&b| b == 0) {
        if let Ok(entry) = std::str::from_utf8(slice) {
            if let Some(val) = entry.strip_prefix(&prefix) {
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

fn read_proc_cmdline(pid_dir: &Path) -> Vec<String> {
    let Ok(bytes) = fs::read(pid_dir.join("cmdline")) else {
        return Vec::new();
    };
    bytes
        .split(|&b| b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).to_string())
        .collect()
}

fn resolve_process(
    pid_dir: &Path,
    pid: i64,
    index: &BinaryIndex,
    ignored: &HashSet<String>,
) -> Option<RunningHit> {
    let exe_link = fs::read_link(pid_dir.join("exe")).ok();
    let exe_str = exe_link
        .as_ref()
        .map(|p| p.to_string_lossy().trim_end_matches(" (deleted)").to_string());

    // 1. Flatpak detection via FLATPAK_ID env var
    if let Some(fp_id) = read_proc_env_var(pid_dir, "FLATPAK_ID") {
        if let Some(sid) = index.by_flatpak_id.get(&fp_id) {
            return Some(RunningHit {
                software_id: sid.clone(),
                pid,
                executable: format!("flatpak:{}", fp_id),
            });
        }
    }

    // 2. AppImage detection via APPIMAGE env var (handles FUSE /tmp/.mount_* transparently)
    if let Some(appimg) = read_proc_env_var(pid_dir, "APPIMAGE") {
        if let Some(sid) = index
            .by_appimage_path
            .get(&appimg)
            .or_else(|| index.by_path.get(&appimg))
        {
            return Some(RunningHit {
                software_id: sid.clone(),
                pid,
                executable: appimg,
            });
        }
    }

    // 3. Script / portable binary launched via interpreter (check cmdline args against tracked paths first)
    let cmdline = read_proc_cmdline(pid_dir);
    for arg in cmdline.iter().take(3) {
        if arg.starts_with('/') {
            if let Some(sid) = index.by_path.get(arg) {
                return Some(RunningHit {
                    software_id: sid.clone(),
                    pid,
                    executable: arg.clone(),
                });
            }
        }
    }

    // 4. Direct /proc/<pid>/exe path match
    if let Some(ref exe) = exe_str {
        if let Some(bin_name) = Path::new(exe).file_name().and_then(|s| s.to_str()) {
            if ignored.contains(bin_name) {
                return None;
            }
        }
        if let Some(sid) = index.by_path.get(exe) {
            return Some(RunningHit {
                software_id: sid.clone(),
                pid,
                executable: exe.clone(),
            });
        }
        // Fallback: unique basename match (useful for symlinked /usr/sbin or relocated paths)
        if let Some(bin_name) = Path::new(exe).file_name().and_then(|s| s.to_str()) {
            if let Some(candidates) = index.by_bin_name.get(bin_name) {
                if candidates.len() == 1 {
                    return Some(RunningHit {
                        software_id: candidates[0].clone(),
                        pid,
                        executable: exe.clone(),
                    });
                }
            }
        }
    }

    None
}

fn scan_user_processes(
    my_uid: Option<u32>,
    my_pid: i64,
    index: &BinaryIndex,
    ignored: &HashSet<String>,
) -> HashMap<String, RunningHit> {
    let mut found: HashMap<String, RunningHit> = HashMap::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return found;
    };

    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        let Ok(pid) = name_str.parse::<i64>() else {
            continue;
        };
        if pid == my_pid {
            continue;
        }
        let path = entry.path();
        if let Some(uid) = my_uid {
            if let Ok(meta) = fs::metadata(&path) {
                if meta.uid() != uid {
                    continue;
                }
            } else {
                continue;
            }
        }
        if let Some(hit) = resolve_process(&path, pid, index, ignored) {
            found.entry(hit.software_id.clone()).or_insert(hit);
        }
    }
    found
}

fn setup_fs_watcher(config: &Config, dirty: Arc<AtomicBool>) -> Option<RecommendedWatcher> {
    let flag = dirty.clone();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
        if res.is_ok() {
            flag.store(true, Ordering::Relaxed);
        }
    })
    .ok()?;

    let mut watch_paths = Vec::new();
    let pacman_log = Path::new("/var/log/pacman.log");
    if pacman_log.exists() {
        watch_paths.push((pacman_log.to_path_buf(), RecursiveMode::NonRecursive));
    }
    let dpkg_log = Path::new("/var/log/dpkg.log");
    if dpkg_log.exists() {
        watch_paths.push((dpkg_log.to_path_buf(), RecursiveMode::NonRecursive));
    }
    for dir in &config.watch_dirs {
        if dir.is_dir() {
            watch_paths.push((dir.clone(), RecursiveMode::NonRecursive));
        }
    }
    if let Some(data) = dirs::data_local_dir() {
        let fp_dir = data.join("flatpak/exports/bin");
        if fp_dir.is_dir() {
            watch_paths.push((fp_dir, RecursiveMode::NonRecursive));
        }
    }

    for (p, mode) in watch_paths {
        let _ = watcher.watch(&p, mode);
    }

    Some(watcher)
}

pub fn run_daemon(db: &mut Database, config: &Config, interval_ms: u64, once: bool) -> Result<()> {
    // Perform an initial sync so the binary index is up-to-date
    let _ = sync::run_sync(db, config);
    let mut index = db.load_binary_index()?;
    let my_uid = current_uid();
    let my_pid = std::process::id() as i64;
    let ignored: HashSet<String> = config.ignore_binaries.iter().cloned().collect();

    let dirty = Arc::new(AtomicBool::new(false));
    let _watcher = if once {
        None
    } else {
        setup_fs_watcher(config, dirty.clone())
    };

    let mut active: HashMap<String, ActiveSession> = HashMap::new();
    let mut last_sync_check = Instant::now();
    let poll_dur = Duration::from_millis(interval_ms.max(250));

    eprintln!(
        "pkgtrail daemon started (uid={:?}, interval={}ms, indexed_paths={})",
        my_uid,
        interval_ms,
        index.by_path.len()
    );

    loop {
        let now_ts = Utc::now().timestamp();

        // Check if filesystem watcher signaled a package/portable change (debounced 3s)
        if dirty.load(Ordering::Relaxed) && last_sync_check.elapsed() >= Duration::from_secs(3) {
            dirty.store(false, Ordering::Relaxed);
            last_sync_check = Instant::now();
            if let Ok(rep) = sync::run_sync(db, config) {
                if rep.newly_tracked > 0 || rep.updated_entries > 0 || rep.marked_removed > 0 {
                    eprintln!(
                        "pkgtrail daemon auto-sync: +{} new, ~{} updated, -{} removed",
                        rep.newly_tracked, rep.updated_entries, rep.marked_removed
                    );
                }
                if let Ok(reloaded) = db.load_binary_index() {
                    index = reloaded;
                }
            }
        }

        let running = scan_user_processes(my_uid, my_pid, &index, &ignored);

        // Start sessions for newly observed software
        for (sid, hit) in &running {
            if let Some(sess) = active.get_mut(sid) {
                let delta = now_ts - sess.last_flushed_ts;
                if delta >= 30 {
                    let _ = db.record_usage_delta(sess.session_id, sid, None, delta, now_ts);
                    sess.last_flushed_ts = now_ts;
                }
            } else if let Ok(session_id) =
                db.record_usage_start(sid, hit.pid, &hit.executable, now_ts)
            {
                active.insert(
                    sid.clone(),
                    ActiveSession {
                        session_id,
                        last_flushed_ts: now_ts,
                    },
                );
            }
        }

        // End sessions for software no longer running
        let ended: Vec<String> = active
            .keys()
            .filter(|sid| !running.contains_key(*sid))
            .cloned()
            .collect();
        for sid in ended {
            if let Some(sess) = active.remove(&sid) {
                let delta = (now_ts - sess.last_flushed_ts).max(0);
                let _ = db.record_usage_delta(sess.session_id, &sid, Some(now_ts), delta, now_ts);
            }
        }

        if once {
            eprintln!("Single pass complete: {} tracked apps active.", running.len());
            break;
        }

        thread::sleep(poll_dur);
    }

    Ok(())
}
