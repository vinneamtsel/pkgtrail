use crate::backends::{compute_path_size, discover_stored_data_live};
use crate::cli::{ExportFormat, HookAction, ServiceAction, WatchDirAction, parse_event_type_arg};
use crate::config::Config;
use crate::db::{Database, EventFilter, ListFilter, SortBy};
use crate::hooks;
use crate::model::*;
use crate::remove;
use crate::service;
use crate::sync;
use anyhow::{Result, bail};
use chrono::{DateTime, Local, Utc};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub fn format_ts(ts: Option<i64>) -> String {
    let Some(t) = ts else {
        return "-".to_string();
    };
    DateTime::<Utc>::from_timestamp(t, 0)
        .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "-".to_string())
}

pub fn format_ts_date(ts: Option<i64>) -> String {
    let Some(t) = ts else {
        return "-".to_string();
    };
    DateTime::<Utc>::from_timestamp(t, 0)
        .map(|dt| dt.with_timezone(&Local).format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "-".to_string())
}

pub fn parse_since_duration(raw: &str) -> Result<i64> {
    let s = raw.trim().to_ascii_lowercase();
    let (num_str, unit) = if let Some(v) = s.strip_suffix('d') {
        (v, 86_400i64)
    } else if let Some(v) = s.strip_suffix('h') {
        (v, 3_600i64)
    } else if let Some(v) = s.strip_suffix('w') {
        (v, 7 * 86_400i64)
    } else if let Some(v) = s.strip_suffix('m') {
        (v, 60i64)
    } else {
        bail!("invalid --since duration '{}': use e.g. 24h, 7d, 4w", raw);
    };
    let n: i64 = num_str.parse()?;
    Ok(Utc::now().timestamp() - (n * unit))
}

pub fn cmd_sync(db: &mut Database, config: &Config, json: bool) -> Result<()> {
    let report = sync::run_sync(db, config)?;
    if json {
        #[derive(Serialize)]
        struct JsonReport {
            backends: Vec<String>,
            scanned_installed: usize,
            newly_tracked: usize,
            updated_entries: usize,
            marked_removed: usize,
            events_added: usize,
            snapshot_created: Option<i64>,
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&JsonReport {
                backends: report.backends_run,
                scanned_installed: report.scanned_installed,
                newly_tracked: report.newly_tracked,
                updated_entries: report.updated_entries,
                marked_removed: report.marked_removed,
                events_added: report.events_added,
                snapshot_created: report.snapshot_created,
            })?
        );
        return Ok(());
    }

    println!("Synced backends: {}", report.backends_run.join(", "));
    println!(
        "  Installed scanned : {}\n  Newly tracked     : {}\n  Updated entries   : {}\n  Marked removed    : {}\n  Ledger events +   : {}",
        report.scanned_installed,
        report.newly_tracked,
        report.updated_entries,
        report.marked_removed,
        report.events_added,
    );
    if let Some(snap_id) = report.snapshot_created {
        println!("  Snapshot created  : #{} (auto-sync)", snap_id);
    }
    Ok(())
}

pub fn cmd_list(
    db: &Database,
    source: Option<SourceKind>,
    explicit: bool,
    all: bool,
    search: Option<String>,
    sort: SortBy,
    limit: usize,
    json: bool,
) -> Result<()> {
    let filter = ListFilter {
        source,
        include_removed: all,
        explicit_only: explicit,
        search,
        sort,
        sort_dir: None,
    };
    let mut rows = db.list_software(&filter)?;
    let total = rows.len();
    if limit > 0 && rows.len() > limit {
        rows.truncate(limit);
    }

    if json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }

    println!(
        "{:<5} {:<28} {:<18} {:<6} {:<10} {:<10} {:<10}",
        "SRC", "NAME", "VERSION", "OPENS", "LAST USED", "INSTALLED", "SIZE"
    );
    println!("{}", "-".repeat(94));

    for r in &rows {
        let name_col = if r.status == SoftwareStatus::Removed {
            format!("{} (removed)", r.name)
        } else {
            r.name.clone()
        };
        let ver = r.current_version.as_deref().unwrap_or("-");
        println!(
            "{:<5} {:<28} {:<18} {:<6} {:<10} {:<10} {:<10}",
            r.source.badge(),
            truncate(&name_col, 28),
            truncate(ver, 18),
            r.open_count,
            format_ts_date(r.last_used_at),
            format_ts_date(r.first_installed_at),
            format_bytes(r.size_bytes.unwrap_or(0)),
        );
    }
    if total > rows.len() {
        println!("\nShowing {} of {} matches (use --limit 0 for all).", rows.len(), total);
    } else {
        println!("\n{} software entries.", total);
    }
    Ok(())
}

fn resolve_single_software(db: &Database, query: &str) -> Result<SoftwareRecord> {
    let matches = db.find_software(query)?;
    if matches.is_empty() {
        bail!("no tracked software matched '{}'. Try `pkgtrail sync` first.", query);
    }
    if matches.len() == 1 {
        return Ok(matches.into_iter().next().unwrap());
    }
    // Prefer exact id or exact name match
    if let Some(exact) = matches
        .iter()
        .find(|m| m.id == query || m.name.eq_ignore_ascii_case(query))
    {
        return Ok(exact.clone());
    }
    let choices: Vec<String> = matches.iter().take(8).map(|m| m.id.clone()).collect();
    bail!(
        "ambiguous query '{}'. Matches: {}",
        query,
        choices.join(", ")
    );
}

pub fn cmd_info(db: &Database, name: &str, json: bool) -> Result<()> {
    let rec = resolve_single_software(db, name)?;
    let events = db.list_events(&EventFilter {
        software_id: Some(rec.id.clone()),
        limit: 50,
        ..Default::default()
    })?;
    let deps = db.get_dependencies(&rec.id)?;
    let rdeps = db.get_reverse_dependencies(&rec.name)?;
    let bins = db.get_binaries(&rec.id)?;

    if json {
        #[derive(Serialize)]
        struct Dossier<'a> {
            software: &'a SoftwareRecord,
            binaries: &'a [BinaryEntry],
            dependencies: &'a [DependencyRecord],
            required_by: &'a [ReverseDepRecord],
            history: &'a [EventRecord],
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&Dossier {
                software: &rec,
                binaries: &bins,
                dependencies: &deps,
                required_by: &rdeps,
                history: &events,
            })?
        );
        return Ok(());
    }

    println!("{}  [{} | {} | {}]", rec.name, rec.source, rec.category.label(), rec.status);
    println!("ID              : {}", rec.id);
    println!(
        "Version         : {}",
        rec.current_version.as_deref().unwrap_or("-")
    );
    println!("Install reason  : {}", rec.install_reason);
    if let Some(ref desc) = rec.description {
        println!("Description     : {}", desc);
    }
    if let Some(ref url) = rec.url {
        println!("URL             : {}", url);
    }
    if let Some(ref path) = rec.install_path {
        println!("Path            : {}", path);
    }
    println!(
        "Size            : {}",
        format_bytes(rec.size_bytes.unwrap_or(0))
    );
    println!(
        "First installed : {} ({})",
        format_ts(rec.first_installed_at),
        format_age(rec.first_installed_at, Utc::now().timestamp())
    );
    println!("Last updated    : {}", format_ts(rec.last_updated_at));
    if rec.removed_at.is_some() {
        println!("Removed at      : {}", format_ts(rec.removed_at));
    }
    println!(
        "Usage           : {} opens | last used {} | runtime {}",
        rec.open_count,
        format_ts(rec.last_used_at),
        format_duration(rec.total_runtime_secs)
    );
    if let Some(ref note) = rec.notes {
        println!("Note            : {}", note);
    }

    if !bins.is_empty() {
        let preview: Vec<&str> = bins.iter().take(6).map(|b| b.path.as_str()).collect();
        println!(
            "\nBinaries ({}): {}{}",
            bins.len(),
            preview.join(", "),
            if bins.len() > 6 { " ..." } else { "" }
        );
    }

    let runtime: Vec<_> = deps.iter().filter(|d| d.dep_kind == DepKind::Runtime).collect();
    let shared: Vec<_> = deps.iter().filter(|d| d.dep_kind == DepKind::SharedLib).collect();
    let data: Vec<_> = deps
        .iter()
        .filter(|d| {
            matches!(
                d.dep_kind,
                DepKind::ConfigDir | DepKind::DataDir | DepKind::CacheDir
            )
        })
        .collect();

    if !runtime.is_empty() {
        let names: Vec<String> = runtime.iter().take(12).map(|d| d.dep_name.clone()).collect();
        println!(
            "Dependencies ({}): {}{}",
            runtime.len(),
            names.join(", "),
            if runtime.len() > 12 { " ..." } else { "" }
        );
    }
    if !shared.is_empty() {
        let names: Vec<String> = shared.iter().take(10).map(|d| d.dep_name.clone()).collect();
        println!(
            "Shared libs ({}): {}{}",
            shared.len(),
            names.join(", "),
            if shared.len() > 10 { " ..." } else { "" }
        );
    }
    if !data.is_empty() {
        println!("Stored Data / Config / Cache:");
        for d in &data {
            let sz = compute_path_size(Path::new(&d.dep_name));
            println!(
                "  - [{}] {} ({})",
                d.dep_kind,
                d.dep_name,
                format_bytes(sz as i64)
            );
        }
    }
    if !rdeps.is_empty() {
        let names: Vec<String> = rdeps.iter().take(12).map(|r| r.name.clone()).collect();
        println!(
            "Required by ({}): {}{}",
            rdeps.len(),
            names.join(", "),
            if rdeps.len() > 12 { " ..." } else { "" }
        );
    }

    if !events.is_empty() {
        println!("\nHistory (most recent {}):", events.len().min(15));
        for ev in events.iter().take(15) {
            println!("  {}  {:<11} {}", format_ts(Some(ev.timestamp)), ev.event_type, format_version_delta(ev));
        }
    }
    Ok(())
}

pub fn format_version_delta(ev: &EventRecord) -> String {
    match (&ev.from_version, &ev.to_version) {
        (Some(f), Some(t)) => format!("{} -> {}", f, t),
        (None, Some(t)) => t.clone(),
        (Some(f), None) => format!("(was {})", f),
        (None, None) => "-".to_string(),
    }
}

pub fn cmd_log(
    db: &Database,
    name: Option<String>,
    source: Option<SourceKind>,
    event_type: Option<String>,
    since: Option<String>,
    limit: usize,
    json: bool,
) -> Result<()> {
    let since_ts = match since {
        Some(ref s) => Some(parse_since_duration(s)?),
        None => None,
    };
    let parsed_type = match event_type {
        Some(ref et) => match parse_event_type_arg(et) {
            Some(v) => Some(v),
            None => bail!("unknown event type '{}'", et),
        },
        None => None,
    };

    let events = db.list_events(&EventFilter {
        software_id: None,
        software_query: name,
        source,
        event_type: parsed_type,
        since: since_ts,
        limit,
        ..Default::default()
    })?;

    if json {
        println!("{}", serde_json::to_string_pretty(&events)?);
        return Ok(());
    }

    if events.is_empty() {
        println!("No matching history events.");
        return Ok(());
    }

    println!(
        "{:<16} {:<5} {:<11} {:<26} {}",
        "TIMESTAMP", "SRC", "ACTION", "SOFTWARE", "VERSION"
    );
    println!("{}", "-".repeat(92));
    for ev in &events {
        println!(
            "{:<16} {:<5} {:<11} {:<26} {}",
            format_ts(Some(ev.timestamp)),
            ev.source.badge(),
            ev.event_type.as_str(),
            truncate(&ev.software_name, 26),
            format_version_delta(ev),
        );
    }
    Ok(())
}

pub fn cmd_why(db: &Database, name: &str, json: bool) -> Result<()> {
    let rec = resolve_single_software(db, name)?;

    // BFS up reverse dependency graph to find explicit root packages
    let mut visited = HashSet::new();
    visited.insert(rec.name.to_ascii_lowercase());
    let mut chains: Vec<Vec<String>> = Vec::new();
    let mut queue: Vec<(String, Vec<String>)> = vec![(rec.name.clone(), vec![rec.name.clone()])];

    while let Some((curr, path)) = queue.pop() {
        if path.len() > 6 || chains.len() >= 25 {
            break;
        }
        let rdeps = db.get_reverse_dependencies(&curr)?;
        for rd in rdeps {
            if chains.len() >= 25 {
                break;
            }
            if rd.dep_kind != DepKind::Runtime {
                continue;
            }
            let mut next_path = path.clone();
            next_path.push(rd.name.clone());
            if rd.install_reason == InstallReason::Explicit {
                chains.push(next_path);
            } else if visited.insert(rd.name.to_ascii_lowercase()) {
                queue.push((rd.name.clone(), next_path));
            }
        }
    }

    let direct_rdeps = db.get_reverse_dependencies(&rec.name)?;

    if json {
        #[derive(Serialize)]
        struct WhyResult<'a> {
            software: &'a SoftwareRecord,
            direct_dependents: &'a [ReverseDepRecord],
            explicit_chains: &'a [Vec<String>],
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&WhyResult {
                software: &rec,
                direct_dependents: &direct_rdeps,
                explicit_chains: &chains,
            })?
        );
        return Ok(());
    }

    println!("Why is '{}' ({}) installed?", rec.name, rec.source);
    println!("  Install reason  : {}", rec.install_reason);
    println!("  First installed : {}", format_ts(rec.first_installed_at));
    if let Some(ref note) = rec.notes {
        println!("  Your note       : {}", note);
    }

    if rec.install_reason == InstallReason::Explicit {
        println!("  -> Installed explicitly by you.");
    }

    if !direct_rdeps.is_empty() {
        println!("\nDirectly required by ({}):", direct_rdeps.len());
        for rd in direct_rdeps.iter().take(20) {
            println!(
                "  - {} [{} | {} | {}]",
                rd.name, rd.source, rd.install_reason, rd.dep_kind
            );
        }
    } else if rec.install_reason == InstallReason::Dependency {
        println!("\nNo currently installed package declares '{}' as a dependency (possible orphan!).", rec.name);
    }

    if !chains.is_empty() {
        println!("\nExplicit root dependency chains (up to 10):");
        for chain in chains.iter().take(10) {
            let rev: Vec<&str> = chain.iter().rev().map(|s| s.as_str()).collect();
            println!("  {}", rev.join(" -> "));
        }
    }
    Ok(())
}

pub fn cmd_deps(db: &Database, name: &str, json: bool) -> Result<()> {
    let rec = resolve_single_software(db, name)?;
    let deps = db.get_dependencies(&rec.id)?;

    if json {
        println!("{}", serde_json::to_string_pretty(&deps)?);
        return Ok(());
    }

    println!("Dependencies for {} ({}):", rec.name, rec.id);
    if deps.is_empty() {
        println!("  (none recorded)");
        return Ok(());
    }

    for kind in [
        DepKind::Runtime,
        DepKind::Optional,
        DepKind::SharedLib,
        DepKind::ConfigDir,
        DepKind::DataDir,
        DepKind::CacheDir,
    ] {
        let group: Vec<_> = deps.iter().filter(|d| d.dep_kind == kind).collect();
        if group.is_empty() {
            continue;
        }
        println!("\n[{}] ({}):", kind, group.len());
        for d in group {
            if matches!(kind, DepKind::ConfigDir | DepKind::DataDir | DepKind::CacheDir) {
                let sz = compute_path_size(Path::new(&d.dep_name));
                println!("  - {} ({})", d.dep_name, format_bytes(sz as i64));
                continue;
            }
            let ver = d
                .version_constraint
                .as_deref()
                .map(|v| format!(" {v}"))
                .unwrap_or_default();
            match &d.dep_description {
                Some(desc) => println!("  - {}{} - {}", d.dep_name, ver, desc),
                None => println!("  - {}{}", d.dep_name, ver),
            }
        }
    }
    Ok(())
}

pub fn cmd_unused(
    db: &Database,
    days: i64,
    never: bool,
    include_deps: bool,
    limit: usize,
    json: bool,
) -> Result<()> {
    let now_ts = Utc::now().timestamp();
    let mut rows = db.list_unused(days, never, !include_deps, now_ts)?;
    let total = rows.len();
    let total_size: i64 = rows.iter().filter_map(|r| r.size_bytes).sum();
    if limit > 0 && rows.len() > limit {
        rows.truncate(limit);
    }

    if json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }

    println!(
        "{:<5} {:<28} {:<10} {:<12} {:<12} {:<6}",
        "SRC", "NAME", "SIZE", "INSTALLED", "LAST USED", "OPENS"
    );
    println!("{}", "-".repeat(78));
    for r in &rows {
        println!(
            "{:<5} {:<28} {:<10} {:<12} {:<12} {:<6}",
            r.source.badge(),
            truncate(&r.name, 28),
            format_bytes(r.size_bytes.unwrap_or(0)),
            format_ts_date(r.first_installed_at),
            format_ts_date(r.last_used_at),
            r.open_count,
        );
    }
    println!(
        "\n{} unused candidates (total size: {}). Tip: run `pkgtrail service install` to track opens continuously.",
        total,
        format_bytes(total_size)
    );
    Ok(())
}

pub fn cmd_note(db: &Database, name: &str, text: Option<String>) -> Result<()> {
    let rec = resolve_single_software(db, name)?;
    db.set_note(&rec.id, text.as_deref())?;
    match text.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) => println!("Saved note on {}: \"{}\"", rec.id, t),
        None => println!("Cleared note on {}", rec.id),
    }
    Ok(())
}

fn prompt_yes_no(question: &str) -> Result<bool> {
    print!("{} [y/N]: ", question);
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let ans = input.trim().to_ascii_lowercase();
    Ok(ans == "y" || ans == "yes")
}

pub fn cmd_remove(
    db: &mut Database,
    config: &Config,
    name: &str,
    purge_data: bool,
    yes: bool,
) -> Result<()> {
    let rec = resolve_single_software(db, name)?;
    if rec.status == SoftwareStatus::Removed {
        bail!("'{}' is already marked as removed.", rec.name);
    }

    let plan = remove::build_removal_plan(db, &rec)?;

    println!(
        "Remove '{}' [{} | {} | {}]",
        rec.name,
        rec.source,
        rec.current_version.as_deref().unwrap_or("-"),
        format_bytes(rec.size_bytes.unwrap_or(0))
    );
    println!("  Method: {}", plan.method.description());

    if !plan.reverse_deps.is_empty() {
        let names: Vec<&str> = plan
            .reverse_deps
            .iter()
            .take(10)
            .map(|r| r.name.as_str())
            .collect();
        println!(
            "  WARNING: {} installed package(s) depend on '{}': {}{}",
            plan.reverse_deps.len(),
            rec.name,
            names.join(", "),
            if plan.reverse_deps.len() > 10 { " ..." } else { "" }
        );
    }

    if !plan.user_data.is_empty() {
        let total_data: u64 = plan.user_data.iter().map(|u| u.size_bytes).sum();
        println!(
            "\nDetected stored user data ({} items, {}):",
            plan.user_data.len(),
            format_bytes(total_data as i64)
        );
        for item in &plan.user_data {
            println!(
                "  - [{}] {} ({})",
                item.kind,
                item.path.display(),
                format_bytes(item.size_bytes as i64)
            );
        }
    }

    if !yes && !prompt_yes_no(&format!("Proceed to remove '{}'?", rec.name))? {
        println!("Cancelled.");
        return Ok(());
    }

    let freed_bin = remove::execute_uninstall(&plan)?;
    println!("Uninstalled '{}' ({}).", rec.name, format_bytes(freed_bin as i64));

    if !plan.user_data.is_empty() {
        let should_delete_data = if purge_data {
            true
        } else {
            prompt_yes_no(&format!(
                "Also delete {} stored data path(s) for '{}'?",
                plan.user_data.len(),
                rec.name
            ))?
        };
        if should_delete_data {
            let paths: Vec<_> = plan.user_data.iter().map(|u| u.path.clone()).collect();
            let outcome = remove::delete_user_data_paths(&paths);
            println!(
                "Deleted {} stored data path(s), freed {}.",
                outcome.data_deleted.len(),
                format_bytes(outcome.bytes_freed as i64)
            );
            for err in outcome.errors {
                eprintln!("  warning: {}", err);
            }
        }
    }

    // Re-sync so pkgtrail's ledger & snapshot reflect the removal immediately
    let _ = sync::run_sync(db, config);
    Ok(())
}

pub fn cmd_leftovers(db: &Database, clean: bool, yes: bool, json: bool) -> Result<()> {
    #[derive(Serialize)]
    struct LeftoverItem {
        software_id: String,
        software_name: String,
        source: SourceKind,
        removed_at: Option<i64>,
        path: String,
        kind: DepKind,
        size_bytes: u64,
    }

    let Some(home) = dirs::home_dir() else {
        bail!("could not determine home directory");
    };

    let all_rows = db.list_software(&ListFilter {
        include_removed: true,
        ..Default::default()
    })?;
    let removed_rows: Vec<SoftwareRecord> = all_rows
        .into_iter()
        .filter(|r| r.status == SoftwareStatus::Removed)
        .collect();

    let active_paths = db.installed_data_paths()?;
    let installed_names: HashSet<String> = db
        .list_software(&ListFilter::default())?
        .into_iter()
        .map(|r| r.name.to_ascii_lowercase())
        .collect();

    let mut seen_paths: HashSet<PathBuf> = HashSet::new();
    let mut leftovers: Vec<LeftoverItem> = Vec::new();

    for rec in &removed_rows {
        if installed_names.contains(&rec.name.to_ascii_lowercase()) {
            continue;
        }
        for dep in discover_stored_data_live(&rec.name, rec.install_path.as_deref()) {
            if !matches!(
                dep.dep_kind,
                DepKind::ConfigDir | DepKind::DataDir | DepKind::CacheDir
            ) {
                continue;
            }
            if active_paths.contains(&dep.dep_name) {
                continue;
            }
            let p = PathBuf::from(&dep.dep_name);
            if !remove::is_safe_user_data_path(&p, &home) || !seen_paths.insert(p.clone()) {
                continue;
            }
            let size_bytes = compute_path_size(&p);
            leftovers.push(LeftoverItem {
                software_id: rec.id.clone(),
                software_name: rec.name.clone(),
                source: rec.source,
                removed_at: rec.removed_at,
                path: dep.dep_name,
                kind: dep.dep_kind,
                size_bytes,
            });
        }
    }

    leftovers.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes).then(a.path.cmp(&b.path)));

    if json {
        println!("{}", serde_json::to_string_pretty(&leftovers)?);
        return Ok(());
    }

    if leftovers.is_empty() {
        println!("No leftover user data directories found for removed software.");
        return Ok(());
    }

    let total_bytes: u64 = leftovers.iter().map(|l| l.size_bytes).sum();
    println!(
        "{:<22} {:<11} {:<7} {:<10} {}",
        "REMOVED SOFTWARE", "REMOVED", "KIND", "SIZE", "PATH"
    );
    println!("{}", "-".repeat(92));
    for item in &leftovers {
        let kind_lbl = match item.kind {
            DepKind::ConfigDir => "cfg",
            DepKind::CacheDir => "cache",
            _ => "data",
        };
        println!(
            "{:<22} {:<11} {:<7} {:<10} {}",
            truncate(&item.software_name, 22),
            format_ts_date(item.removed_at),
            kind_lbl,
            format_bytes(item.size_bytes as i64),
            item.path
        );
    }
    println!(
        "\n{} leftover path(s) found ({} reclaimable).",
        leftovers.len(),
        format_bytes(total_bytes as i64)
    );

    if clean {
        let confirmed = yes
            || prompt_yes_no(&format!(
                "Delete all {} leftover path(s) ({})?",
                leftovers.len(),
                format_bytes(total_bytes as i64)
            ))?;
        if confirmed {
            let paths: Vec<PathBuf> = leftovers.iter().map(|l| PathBuf::from(&l.path)).collect();
            let outcome = remove::delete_user_data_paths(&paths);
            println!(
                "Deleted {} leftover path(s), freed {}.",
                outcome.data_deleted.len(),
                format_bytes(outcome.bytes_freed as i64)
            );
            for err in outcome.errors {
                eprintln!("  warning: {}", err);
            }
        } else {
            println!("Cancelled.");
        }
    } else {
        println!("Run `pkgtrail leftovers --clean` to remove them interactively.");
    }

    Ok(())
}

pub fn cmd_hook(action: HookAction) -> Result<()> {
    match action {
        HookAction::Status => {
            let st = hooks::check_integration_status();
            println!("pkgtrail background integrations:");
            let daemon_lbl = if st.daemon_active {
                "installed & running"
            } else if st.daemon_installed {
                "installed (stopped)"
            } else {
                "not installed"
            };
            println!(
                "  User daemon   : {} ({})",
                daemon_lbl,
                service::unit_path().display()
            );
            println!(
                "  Pacman hook   : {} ({})",
                if st.pacman_hook_installed {
                    "installed"
                } else {
                    "not installed"
                },
                hooks::PACMAN_HOOK_PATH
            );
            for (sh, path, active) in &st.shell_hooks {
                println!(
                    "  Shell ({:<4})  : {} ({})",
                    sh,
                    if *active { "installed" } else { "not installed" },
                    path.display()
                );
            }
            println!("\nTip: run `pkgtrail hook uninstall all` to disable and remove every hook and the daemon.");
        }
        HookAction::Install { target } => match target.trim().to_ascii_lowercase().as_str() {
            "zsh" | "bash" | "fish" => {
                let path = hooks::install_shell_hook(&target)?;
                println!(
                    "Installed {} hook in {}. Restart your shell or source it to activate.",
                    target,
                    path.display()
                );
            }
            "pacman" => {
                let path = hooks::install_pacman_hook()?;
                println!("Installed pacman ALPM hook at {}.", path.display());
            }
            other => bail!("unknown target '{}': expected zsh, bash, fish, or pacman", other),
        },
        HookAction::Uninstall { target } => match target.trim().to_ascii_lowercase().as_str() {
            "zsh" | "bash" | "fish" => {
                let (path, removed) = hooks::uninstall_shell_hook(&target)?;
                if removed {
                    println!(
                        "Removed {} hook from {}. Restart your shell for changes to take effect.",
                        target,
                        path.display()
                    );
                } else {
                    println!("No {} hook found in {}.", target, path.display());
                }
            }
            "pacman" => {
                if hooks::uninstall_pacman_hook()? {
                    println!("Removed pacman hook at {}.", hooks::PACMAN_HOOK_PATH);
                } else {
                    println!("Pacman hook is not installed.");
                }
            }
            "daemon" | "service" => {
                service::uninstall_service()?;
                println!("Stopped and removed pkgtrail user systemd daemon.");
            }
            "all" => {
                let mut removed_any = false;
                for sh in ["zsh", "bash", "fish"] {
                    if let Ok((path, true)) = hooks::uninstall_shell_hook(sh) {
                        println!("  Removed {} hook from {}", sh, path.display());
                        removed_any = true;
                    }
                }
                if hooks::uninstall_pacman_hook()? {
                    println!("  Removed pacman hook at {}", hooks::PACMAN_HOOK_PATH);
                    removed_any = true;
                }
                let unit = service::unit_path();
                if unit.exists() {
                    service::uninstall_service()?;
                    println!("  Stopped and removed user daemon ({})", unit.display());
                    removed_any = true;
                }
                if removed_any {
                    println!("\nAll pkgtrail hooks and background services have been removed.");
                    println!("You can still use `pkgtrail sync` manually anytime (0% background overhead).");
                } else {
                    println!("No pkgtrail hooks or background services were installed.");
                }
            }
            other => bail!(
                "unknown target '{}': expected zsh, bash, fish, pacman, daemon, or all",
                other
            ),
        },
        HookAction::Init { shell } => {
            print!("{}", hooks::render_shell_hook(&shell)?);
        }
        HookAction::Pacman => {
            print!("{}", hooks::render_pacman_hook());
        }
    }
    Ok(())
}

pub fn cmd_record_exec(db: &mut Database, config: &Config, command: &str) -> Result<()> {
    let _ = hooks::record_cli_exec(db, config, command)?;
    Ok(())
}

pub fn cmd_snapshot(db: &mut Database, label: Option<String>, json: bool) -> Result<()> {
    let snap = db.create_snapshot(label.as_deref(), Utc::now().timestamp())?;
    if json {
        println!("{}", serde_json::to_string_pretty(&snap)?);
    } else {
        println!(
            "Created snapshot #{} ({}) with {} installed software entries.",
            snap.id,
            snap.label.as_deref().unwrap_or("unlabeled"),
            snap.installed_count
        );
    }
    Ok(())
}

pub fn cmd_snapshots(db: &Database, json: bool) -> Result<()> {
    let snaps = db.list_snapshots()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&snaps)?);
        return Ok(());
    }
    if snaps.is_empty() {
        println!("No snapshots yet. Run `pkgtrail sync` or `pkgtrail snapshot`.");
        return Ok(());
    }
    println!("{:<6} {:<18} {:<18} {}", "GEN", "CREATED", "INSTALLED", "LABEL");
    println!("{}", "-".repeat(64));
    for s in snaps {
        println!(
            "#{:<5} {:<18} {:<18} {}",
            s.id,
            format_ts(Some(s.created_at)),
            s.installed_count,
            s.label.as_deref().unwrap_or("-"),
        );
    }
    Ok(())
}

pub fn cmd_diff(db: &Database, from: Option<i64>, to: Option<i64>, json: bool) -> Result<()> {
    let snaps = db.list_snapshots()?;
    if snaps.is_empty() {
        bail!("no snapshots recorded yet. Run `pkgtrail sync` first.");
    }
    let from_id = match from {
        Some(id) => id,
        None => {
            if to.is_none() && snaps.len() >= 2 {
                snaps[1].id
            } else {
                snaps[0].id
            }
        }
    };
    let diff = db.diff_snapshots(from_id, to)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&diff)?);
        return Ok(());
    }

    println!("Diff {} -> {}", diff.from_label, diff.to_label);
    if diff.added.is_empty() && diff.removed.is_empty() && diff.changed.is_empty() {
        println!("No differences.");
        return Ok(());
    }
    if !diff.added.is_empty() {
        println!("\n+ Added ({}):", diff.added.len());
        for a in &diff.added {
            println!(
                "  + [{}] {} {}",
                a.source.badge(),
                a.name,
                a.version.as_deref().unwrap_or("")
            );
        }
    }
    if !diff.removed.is_empty() {
        println!("\n- Removed ({}):", diff.removed.len());
        for r in &diff.removed {
            println!(
                "  - [{}] {} {}",
                r.source.badge(),
                r.name,
                r.version.as_deref().unwrap_or("")
            );
        }
    }
    if !diff.changed.is_empty() {
        println!("\n~ Version changed ({}):", diff.changed.len());
        for c in &diff.changed {
            println!(
                "  ~ [{}] {} ({} -> {})",
                c.source.badge(),
                c.name,
                c.from_version.as_deref().unwrap_or("-"),
                c.to_version.as_deref().unwrap_or("-")
            );
        }
    }
    Ok(())
}

pub fn cmd_export(db: &Database, format: ExportFormat, all: bool) -> Result<()> {
    let rows = db.list_software(&ListFilter {
        include_removed: false,
        explicit_only: !all,
        sort: SortBy::Name,
        ..Default::default()
    })?;

    #[derive(Serialize)]
    struct ManifestEntry {
        name: String,
        version: Option<String>,
        path: Option<String>,
        note: Option<String>,
    }

    #[derive(Serialize)]
    struct Manifest {
        generated_at: String,
        total: usize,
        sources: BTreeMap<String, Vec<ManifestEntry>>,
    }

    let mut grouped: BTreeMap<String, Vec<ManifestEntry>> = BTreeMap::new();
    for r in &rows {
        grouped
            .entry(r.source.as_str().to_string())
            .or_default()
            .push(ManifestEntry {
                name: r.name.clone(),
                version: r.current_version.clone(),
                path: if matches!(r.source, SourceKind::AppImage | SourceKind::Portable) {
                    r.install_path.clone()
                } else {
                    None
                },
                note: r.notes.clone(),
            });
    }

    let manifest = Manifest {
        generated_at: Utc::now().to_rfc3339(),
        total: rows.len(),
        sources: grouped,
    };

    match format {
        ExportFormat::Toml => println!("{}", toml::to_string_pretty(&manifest)?),
        ExportFormat::Json => println!("{}", serde_json::to_string_pretty(&manifest)?),
    }
    Ok(())
}

pub fn cmd_stats(db: &Database, json: bool) -> Result<()> {
    let stats = db.get_stats()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&stats)?);
        return Ok(());
    }
    println!("pkgtrail summary");
    println!("  Installed software : {} ({} explicit)", stats.installed_total, stats.explicit_total);
    println!("  Historical removed : {}", stats.removed_total);
    println!("  Ledger events      : {}", stats.events_total);
    println!("  Snapshots          : {}", stats.snapshots_total);
    println!("  Tracked disk size  : {}", format_bytes(stats.total_size_bytes));
    println!("  Recorded app opens : {}", stats.total_opens);
    if !stats.by_source.is_empty() {
        println!("\nBy source:");
        for (src, cnt) in &stats.by_source {
            println!("  {:<10} {}", src.as_str(), cnt);
        }
    }
    Ok(())
}

pub fn cmd_watch_dir(config: &mut Config, action: WatchDirAction) -> Result<()> {
    match action {
        WatchDirAction::List => {
            println!("Watched directories for portable executables & AppImages:");
            for d in &config.watch_dirs {
                let status = if d.exists() { "exists" } else { "not created" };
                println!("  - {} ({})", d.display(), status);
            }
        }
        WatchDirAction::Add { path } => {
            if config.add_watch_dir(&path) {
                let cfg_path = config.save()?;
                println!("Added {} (saved to {})", path.display(), cfg_path.display());
            } else {
                println!("Already watching {}", path.display());
            }
        }
        WatchDirAction::Remove { path } => {
            if config.remove_watch_dir(&path) {
                let cfg_path = config.save()?;
                println!("Removed {} (saved to {})", path.display(), cfg_path.display());
            } else {
                println!("Directory not in watch list: {}", path.display());
            }
        }
    }
    Ok(())
}

pub fn cmd_service(action: ServiceAction) -> Result<()> {
    match action {
        ServiceAction::Install { interval } => {
            let path = service::install_service(interval)?;
            println!("Installed and started user service at {}", path.display());
        }
        ServiceAction::Status => {
            println!("{}", service::service_status()?);
        }
        ServiceAction::Uninstall => {
            service::uninstall_service()?;
            println!("Stopped and removed pkgtrail user systemd service.");
        }
    }
    Ok(())
}

pub fn truncate(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    if max_chars <= 1 {
        return "…".to_string();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}
