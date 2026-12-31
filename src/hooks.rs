use crate::config::Config;
use crate::db::Database;
use anyhow::{Result, bail};
use chrono::Utc;
use std::collections::HashSet;
use std::path::Path;

const SHELL_BUILTINS: &[&str] = &[
    ".", "alias", "bg", "bind", "break", "builtin", "cd", "command", "continue", "declare",
    "dirs", "disown", "echo", "eval", "exec", "exit", "export", "false", "fg", "hash", "help",
    "history", "jobs", "kill", "local", "logout", "popd", "printf", "pushd", "pwd", "read",
    "return", "set", "shift", "source", "test", "times", "trap", "true", "type", "typeset",
    "ulimit", "umask", "unalias", "unset", "wait", "which",
];

/// Extracts the actual executable token from a raw command string typed in a shell.
/// Skips leading env assignments (`FOO=1`) and common wrappers (`sudo`, `doas`, `env`, `time`, `nohup`).
pub fn extract_command_token(raw_cmd: &str) -> Option<String> {
    let wrappers = ["sudo", "doas", "env", "time", "nohup", "nice", "ionice", "exec", "command"];
    for token in raw_cmd.split_whitespace() {
        if token.is_empty() {
            continue;
        }
        // Skip leading flags (e.g. `sudo -E`) or environment assignments (`RUST_LOG=info`)
        if token.starts_with('-') {
            continue;
        }
        if token.contains('=') && !token.starts_with('/') && !token.starts_with('.') {
            continue;
        }
        if wrappers.contains(&token) {
            continue;
        }
        // Stop at shell control operators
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
        r#"# Save to /etc/pacman.d/hooks/pkgtrail.hook:
#   pkgtrail hook pacman | sudo tee /etc/pacman.d/hooks/pkgtrail.hook >/dev/null

[Trigger]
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

        // Builtin is ignored
        let skip = record_cli_exec(&mut db, &cfg, "cd /tmp").unwrap();
        assert_eq!(skip, None);

        let rec = db.find_software("ripgrep").unwrap().pop().unwrap();
        assert_eq!(rec.open_count, 1);
        assert!(rec.last_used_at.is_some());
    }
}
