use crate::config::Config;
use crate::db::Database;
use crate::service;
use anyhow::{Context, Result, bail};
use chrono::Utc;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SHELL_BUILTINS: &[&str] = &[
    ".", "alias", "bg", "bind", "break", "builtin", "cd", "command", "continue", "declare",
    "dirs", "disown", "echo", "eval", "exec", "exit", "export", "false", "fg", "hash", "help",
    "history", "jobs", "kill", "local", "logout", "popd", "printf", "pushd", "pwd", "read",
    "return", "set", "shift", "source", "test", "times", "trap", "true", "type", "typeset",
    "ulimit", "umask", "unalias", "unset", "wait", "which",
];

const HOOK_START_MARKER: &str = "# >>> pkgtrail hook >>>";
const HOOK_END_MARKER: &str = "# <<< pkgtrail hook <<<";
pub const PACMAN_HOOK_PATH: &str = "/etc/pacman.d/hooks/pkgtrail.hook";

/// Extracts the actual executable token from a raw command string typed in a shell.
/// Skips leading env assignments (`FOO=1`) and common wrappers (`sudo`, `doas`, `env`, `time`, `nohup`).
pub fn extract_command_token(raw_cmd: &str) -> Option<String> {
    let wrappers = [
        "sudo", "doas", "env", "time", "nohup", "nice", "ionice", "exec", "command",
    ];
    for token in raw_cmd.split_whitespace() {
        if token.is_empty() {
            continue;
        }
        if token.starts_with('-') {
            continue;
        }
        if token.contains('=') && !token.starts_with('/') && !token.starts_with('.') {
            continue;
        }
        if wrappers.contains(&token) {
            continue;
        }
        if matches!(token, "|" | "||" | "&&" | ";" | "&") {
            return None;
        }
        return Some(token.trim_matches(['"', '\'']).to_string());
    }
    None
}

/// Records a single CLI invocation quickly into SQLite if it maps to tracked software.
/// Returns the matched `software_id` if recorded.
pub fn record_cli_exec(db: &mut Database, config: &Config, raw_cmd: &str) -> Result<Option<String>> {
    let Some(token) = extract_command_token(raw_cmd) else {
        return Ok(None);
    };
    let bin_name = Path::new(&token)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&token);

    if bin_name.is_empty() || SHELL_BUILTINS.contains(&bin_name) {
        return Ok(None);
    }
    let ignored: HashSet<&str> = config.ignore_binaries.iter().map(|s| s.as_str()).collect();
    if ignored.contains(bin_name) {
        return Ok(None);
    }

    let now_ts = Utc::now().timestamp();
    let matched_id = db.resolve_binary_for_exec(&token, bin_name)?;
    if let Some(ref sid) = matched_id {
        db.record_quick_open(sid, &token, now_ts)?;
    }
    Ok(matched_id)
}

pub fn render_shell_hook(shell: &str) -> Result<String> {
    let exe = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "pkgtrail".to_string());

    match shell.trim().to_ascii_lowercase().as_str() {
        "zsh" => Ok(format!(
            r#"# Add to ~/.zshrc:
#   eval "$(pkgtrail hook init zsh)"

_pkgtrail_preexec() {{
  local cmd="$1"
  [[ -z "$cmd" ]] && return
  ({exe} record-exec "$cmd" >/dev/null 2>&1 &)
}}

autoload -Uz add-zsh-hook
add-zsh-hook preexec _pkgtrail_preexec
"#
        )),
        "bash" => Ok(format!(
            r#"# Add to ~/.bashrc:
#   eval "$(pkgtrail hook init bash)"

_pkgtrail_last_cmd=""
_pkgtrail_debug_trap() {{
  local cmd="$BASH_COMMAND"
  [[ -z "$cmd" || "$cmd" == _pkgtrail_* || "$cmd" == "$PROMPT_COMMAND" ]] && return
  if [[ "$cmd" != "$_pkgtrail_last_cmd" ]]; then
    _pkgtrail_last_cmd="$cmd"
    ({exe} record-exec "$cmd" >/dev/null 2>&1 &)
  fi
}}

trap '_pkgtrail_debug_trap' DEBUG
"#
        )),
        "fish" => Ok(format!(
            r#"# Add to ~/.config/fish/config.fish:
#   pkgtrail hook init fish | source

function _pkgtrail_preexec --on-event fish_preexec
    set -l cmd $argv[1]
    if test -n "$cmd"
        {exe} record-exec "$cmd" >/dev/null 2>&1 &
        disown 2>/dev/null
    end
end
"#
        )),
        other => bail!("unsupported shell '{}': expected zsh, bash, or fish", other),
    }
}

pub fn render_pacman_hook() -> String {
    let exe = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "/usr/local/bin/pkgtrail".to_string());
    let user = std::env::var("USER").unwrap_or_else(|_| "YOUR_USER".to_string());

    format!(
        r#"[Trigger]
Operation = Install
Operation = Upgrade
Operation = Remove
Type = Package
Target = *

[Action]
Description = Syncing pkgtrail software ledger...
When = PostTransaction
Exec = /usr/bin/su - {user} -c "{exe} sync >/dev/null 2>&1"
"#
    )
}

pub fn shell_rc_path(shell: &str) -> Result<PathBuf> {
    let home = dirs::home_dir().context("could not resolve home directory")?;
    match shell.trim().to_ascii_lowercase().as_str() {
        "zsh" => Ok(home.join(".zshrc")),
        "bash" => Ok(home.join(".bashrc")),
        "fish" => Ok(home.join(".config/fish/config.fish")),
        other => bail!("unsupported shell '{}': expected zsh, bash, or fish", other),
    }
}

fn fenced_shell_snippet(shell: &str) -> Result<String> {
    let line = match shell.trim().to_ascii_lowercase().as_str() {
        "zsh" => r#"eval "$(pkgtrail hook init zsh)""#,
        "bash" => r#"eval "$(pkgtrail hook init bash)""#,
        "fish" => "pkgtrail hook init fish | source",
        other => bail!("unsupported shell '{}': expected zsh, bash, or fish", other),
    };
    Ok(format!("{HOOK_START_MARKER}\n{line}\n{HOOK_END_MARKER}\n"))
}

/// Inserts a cleanly fenced hook block into an RC file (idempotent).
pub fn insert_fenced_block(content: &str, block: &str) -> String {
    let cleaned = remove_fenced_block(content);
    if cleaned.is_empty() {
        block.to_string()
    } else if cleaned.ends_with('\n') {
        format!("{cleaned}\n{block}")
    } else {
        format!("{cleaned}\n\n{block}")
    }
}

/// Removes the fenced pkgtrail hook block (or a manual `pkgtrail hook init` line) cleanly.
pub fn remove_fenced_block(content: &str) -> String {
    let mut out = Vec::new();
    let mut inside = false;
    for line in content.lines() {
        if line.trim() == HOOK_START_MARKER {
            inside = true;
            continue;
        }
        if inside {
            if line.trim() == HOOK_END_MARKER {
                inside = false;
            }
            continue;
        }
        // Also strip manually pasted `pkgtrail hook init ...` lines cleanly
        if line.contains("pkgtrail hook init ") {
            continue;
        }
        out.push(line);
    }
    let mut joined = out.join("\n");
    while joined.ends_with("\n\n\n") {
        joined.pop();
    }
    if !joined.is_empty() && !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

pub fn has_shell_hook(rc_path: &Path) -> bool {
    let Ok(content) = fs::read_to_string(rc_path) else {
        return false;
    };
    content.contains(HOOK_START_MARKER) || content.contains("pkgtrail hook init ")
}

pub fn install_shell_hook(shell: &str) -> Result<PathBuf> {
    let rc_path = shell_rc_path(shell)?;
    if let Some(parent) = rc_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let existing = fs::read_to_string(&rc_path).unwrap_or_default();
    let snippet = fenced_shell_snippet(shell)?;
    let updated = insert_fenced_block(&existing, &snippet);
    fs::write(&rc_path, updated)
        .with_context(|| format!("failed to update {}", rc_path.display()))?;
    Ok(rc_path)
}

pub fn uninstall_shell_hook(shell: &str) -> Result<(PathBuf, bool)> {
    let rc_path = shell_rc_path(shell)?;
    if !rc_path.is_file() {
        return Ok((rc_path, false));
    }
    let existing = fs::read_to_string(&rc_path)?;
    if !has_shell_hook(&rc_path) {
        return Ok((rc_path, false));
    }
    let updated = remove_fenced_block(&existing);
    fs::write(&rc_path, updated)
        .with_context(|| format!("failed to update {}", rc_path.display()))?;
    Ok((rc_path, true))
}

pub fn install_pacman_hook() -> Result<PathBuf> {
    let target = PathBuf::from(PACMAN_HOOK_PATH);
    let content = render_pacman_hook();
    // Write to a temporary file and install with sudo into /etc/pacman.d/hooks/
    let tmp_path = std::env::temp_dir().join(format!("pkgtrail-hook-{}.tmp", std::process::id()));
    fs::write(&tmp_path, content)?;
    let status = Command::new("sudo")
        .args(["install", "-Dm644"])
        .arg(&tmp_path)
        .arg(&target)
        .status()
        .context("failed to run sudo install for pacman hook")?;
    let _ = fs::remove_file(&tmp_path);
    if !status.success() {
        bail!("failed to install pacman hook at {}", target.display());
    }
    Ok(target)
}

pub fn uninstall_pacman_hook() -> Result<bool> {
    let target = Path::new(PACMAN_HOOK_PATH);
    if !target.exists() {
        return Ok(false);
    }
    let status = Command::new("sudo")
        .args(["rm", "-f", PACMAN_HOOK_PATH])
        .status()
        .context("failed to run sudo rm for pacman hook")?;
    if !status.success() {
        bail!("failed to remove {}", PACMAN_HOOK_PATH);
    }
    Ok(true)
}

pub struct IntegrationStatus {
    pub daemon_installed: bool,
    pub daemon_active: bool,
    pub pacman_hook_installed: bool,
    pub shell_hooks: Vec<(String, PathBuf, bool)>,
}

pub fn check_integration_status() -> IntegrationStatus {
    let unit = service::unit_path();
    let daemon_installed = unit.is_file();
    let daemon_active = Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", "pkgtrail.service"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let pacman_hook_installed = Path::new(PACMAN_HOOK_PATH).is_file();

    let mut shell_hooks = Vec::new();
    for sh in ["zsh", "bash", "fish"] {
        if let Ok(p) = shell_rc_path(sh) {
            let active = has_shell_hook(&p);
            shell_hooks.push((sh.to_string(), p, active));
        }
    }

    IntegrationStatus {
        daemon_installed,
        daemon_active,
        pacman_hook_installed,
        shell_hooks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_command_token_past_wrappers_and_env_vars() {
        assert_eq!(
            extract_command_token("RUST_LOG=debug sudo -E rg foo bar").as_deref(),
            Some("rg")
        );
        assert_eq!(
            extract_command_token("/home/user/.local/bin/codex --help").as_deref(),
            Some("/home/user/.local/bin/codex")
        );
        assert_eq!(extract_command_token("   "), None);
    }

    #[test]
    fn records_cli_exec_and_increments_open_count() {
        let mut db = Database::open_in_memory().unwrap();
        let cfg = Config::default();

        db.conn_mut()
            .execute_batch(
                "INSERT INTO software (id, name, source, category, status, install_reason, last_seen_at)
                 VALUES ('pacman:ripgrep', 'ripgrep', 'pacman', 'cli_dev', 'installed', 'explicit', 1700000000);
                 INSERT INTO binaries (path, software_id, bin_name)
                 VALUES ('/usr/bin/rg', 'pacman:ripgrep', 'rg');",
            )
            .unwrap();

        let hit = record_cli_exec(&mut db, &cfg, "rg TODO src/").unwrap();
        assert_eq!(hit.as_deref(), Some("pacman:ripgrep"));

        let skip = record_cli_exec(&mut db, &cfg, "cd /tmp").unwrap();
        assert_eq!(skip, None);

        let rec = db.find_software("ripgrep").unwrap().pop().unwrap();
        assert_eq!(rec.open_count, 1);
        assert!(rec.last_used_at.is_some());
    }

    #[test]
    fn fenced_shell_hook_insert_and_remove_preserves_user_rc() {
        let orig = "export EDITOR=nvim\nalias ll='ls -la'\n";
        let snippet = fenced_shell_snippet("zsh").unwrap();
        let added = insert_fenced_block(orig, &snippet);
        assert!(added.contains(HOOK_START_MARKER));
        assert!(added.contains("export EDITOR=nvim"));

        // Idempotent re-insert doesn't duplicate
        let added_again = insert_fenced_block(&added, &snippet);
        assert_eq!(added_again.matches(HOOK_START_MARKER).count(), 1);

        // Removing restores original content cleanly
        let removed = remove_fenced_block(&added_again);
        assert!(!removed.contains(HOOK_START_MARKER));
        assert!(!removed.contains("pkgtrail hook init"));
        assert!(removed.contains("export EDITOR=nvim"));
        assert!(removed.contains("alias ll='ls -la'"));
    }
}
