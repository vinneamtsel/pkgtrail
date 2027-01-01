mod backends;
mod cli;
mod commands;
mod config;
mod daemon;
mod db;
mod hooks;
mod model;
mod remove;
mod service;
mod sync;
mod tui;
mod wizard;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Commands};
use config::Config;
use db::Database;
use std::io::IsTerminal;

fn main() -> Result<()> {
    let args = Cli::parse();
    let mut cfg = Config::load()?;
    let db_path = args.db.unwrap_or_else(Config::default_db_path);
    let is_brand_new = !cfg.initialized
        && !Config::config_path().exists()
        && !db_path.exists()
        && std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal();
    let mut database = Database::open(&db_path)?;

    match args.command {
        Some(Commands::Init) => {
            wizard::run_setup_wizard(&mut database, &mut cfg)?;
            Ok(())
        }
        None | Some(Commands::Tui) => {
            if is_brand_new {
                let _ = wizard::run_setup_wizard(&mut database, &mut cfg)?;
            }
            tui::run_tui(&mut database, &mut cfg)
        }
        Some(Commands::Sync) => commands::cmd_sync(&mut database, &cfg, args.json),
        Some(Commands::List {
            source,
            explicit,
            all,
            search,
            sort,
            limit,
        }) => commands::cmd_list(
            &database,
            source,
            explicit,
            all,
            search,
            sort.into(),
            limit,
            args.json,
        ),
        Some(Commands::Info { name }) => commands::cmd_info(&database, &name, args.json),
        Some(Commands::Log {
            name,
            source,
            event_type,
            since,
            limit,
        }) => commands::cmd_log(
            &database,
            name,
            source,
            event_type,
            since,
            limit,
            args.json,
        ),
        Some(Commands::Why { name }) => commands::cmd_why(&database, &name, args.json),
        Some(Commands::Deps { name }) => commands::cmd_deps(&database, &name, args.json),
        Some(Commands::Unused {
            days,
            never,
            include_deps,
            limit,
        }) => commands::cmd_unused(&database, days, never, include_deps, limit, args.json),
        Some(Commands::Note { name, text }) => commands::cmd_note(&database, &name, text),
        Some(Commands::Remove {
            name,
            purge_data,
            yes,
        }) => commands::cmd_remove(&mut database, &cfg, &name, purge_data, yes),
        Some(Commands::Leftovers { clean, yes }) => {
            commands::cmd_leftovers(&database, clean, yes, args.json)
        }
        Some(Commands::Hook { action }) => commands::cmd_hook(action),
        Some(Commands::RecordExec { command }) => {
            commands::cmd_record_exec(&mut database, &cfg, &command)
        }
        Some(Commands::Snapshot { label }) => {
            commands::cmd_snapshot(&mut database, label, args.json)
        }
        Some(Commands::Snapshots) => commands::cmd_snapshots(&database, args.json),
        Some(Commands::Diff { from, to }) => commands::cmd_diff(&database, from, to, args.json),
        Some(Commands::Export { format, all }) => commands::cmd_export(&database, format, all),
        Some(Commands::Stats) => commands::cmd_stats(&database, args.json),
        Some(Commands::WatchDir { action }) => commands::cmd_watch_dir(&mut cfg, action),
        Some(Commands::Daemon { interval, once }) => {
            let ms = interval.unwrap_or(cfg.poll_interval_ms);
            daemon::run_daemon(&mut database, &cfg, ms, once)
        }
        Some(Commands::Service { action }) => commands::cmd_service(action),
    }
}
