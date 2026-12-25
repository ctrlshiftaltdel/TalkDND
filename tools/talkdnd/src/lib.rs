//! TalkDND play helper. Mechanical, non-LLM steps for the AI DM:
//! resume digest, new save skeleton, character creation, random companions,
//! checkpoints and log entries. All dice go through combat-sim's engine.
//!
//! The only `unsafe` in this crate lives in the private metadata platform
//! adapter (`advancement_backup_metadata/platform.rs`), which re-allows the lint
//! for itself; every other module stays free of raw pointers and FFI.
#![deny(unsafe_code)]

pub mod advancement_admission;
mod advancement_backup_metadata;
pub mod advancement_commit;
mod advancement_derivation;
mod advancement_identity;
pub mod advancement_inner_lock;
pub mod advancement_lock;
mod advancement_preview;
pub mod advancement_recovery;
mod advancement_selection;
pub mod advancement_sidecar;
pub mod advancement_submit;
pub mod advancement_validation;
pub mod adventure;
pub mod asset;
pub mod audit;
pub mod bastion;
pub mod bookindex;
pub mod challenge;
pub mod chargen;
pub mod charsheet;
pub mod chase;
pub mod check;
pub mod checkpoint;
pub mod classdata;
pub mod clocks;
pub mod data;
pub mod diff;
pub mod director;
pub mod entity;
pub mod graph;
pub mod handout;
pub mod identify;
pub mod identity_diag;
pub mod knowledge;
pub mod known;
pub mod library;
pub mod memory;
pub mod migrate;
pub mod npc;
pub mod options;
pub mod oracle;
pub mod original;
pub mod progress;
pub mod reveal;
pub mod rolls;
pub mod sandbox;
pub mod save;
pub mod savedb;
pub mod secret;
pub mod service;
pub mod settings;
pub mod start;
pub mod supplies;
pub mod travel;
pub mod treasure;
pub mod update;
pub mod worldtime;

mod cli_defs;
mod cli_dispatch;
mod cli_gate;
mod cli_helpers;

use anyhow::{Context, Result};
use clap::Parser;
use combat_sim::dice::{seeded_rng, step_rng, DiceRng};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

// The local `advancement_lock` module re-exports the shared SAVE lock
// primitive. The shared crate of the same name also owns the control-file
// names and the transition gate both CLIs consult. Alias the crate so the
// two never get confused. rustfmt must not drop the leading `::`.
#[rustfmt::skip]
use ::advancement_lock as gate;

use cli_defs::{AdvancementCmd, Cli, Cmd};
use cli_dispatch::dispatch;
use cli_gate::{extra_write_targets, gate_entry};

pub fn run<I: IntoIterator<Item = OsString>>(args: I) -> Result<()> {
    // The clap command tree is large in debug builds and the Windows main
    // thread has a 1 MiB stack. Parse and dispatch on a thread with headroom so
    // every subcommand starts reliably on every platform.
    let args: Vec<OsString> = args.into_iter().collect();
    let handle = std::thread::Builder::new()
        .name("talkdnd-cli".to_string())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || run_cli(args))
        .context("start talkdnd CLI thread")?;
    match handle.join() {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

fn run_cli(args: Vec<OsString>) -> Result<()> {
    let cli = Cli::parse_from(args);
    let root = save::find_root(cli.root.as_deref())?;
    let stage = if combat_sim::playtest::enabled() {
        playtest_stage(&cli.cmd)
    } else {
        None
    };
    let mut created = None;
    let started = stage.map(|_| std::time::Instant::now());
    let result = run_game(&root, &cli, &mut created);
    if let (Some(stage), Some(started)) = (stage, started) {
        let elapsed = started.elapsed();
        let selected = if stage == combat_sim::playtest::Stage::NewGame {
            created
        } else {
            save::resolve_slot(&root, cli.save.as_deref()).ok()
        };
        let ruleset = selected
            .as_deref()
            .and_then(combat_sim::playtest::ruleset_for_save);
        combat_sim::playtest::observe(
            &root,
            stage,
            combat_sim::playtest::classify(&result, false),
            ruleset,
            elapsed,
        );
    }
    result
}

fn playtest_stage(cmd: &Cmd) -> Option<combat_sim::playtest::Stage> {
    use combat_sim::playtest::Stage;
    match cmd {
        Cmd::New { .. } => Some(Stage::NewGame),
        Cmd::Start { .. } => Some(Stage::Resume),
        Cmd::Checkpoint {
            cmd: Some(checkpoint::Cmd::Snapshot { .. }),
            ..
        } => Some(Stage::CheckpointSnapshot),
        Cmd::Checkpoint {
            cmd: Some(checkpoint::Cmd::Restore { .. }),
            ..
        } => Some(Stage::CheckpointRestore),
        _ => None,
    }
}

fn run_game(root: &Path, cli: &Cli, created: &mut Option<PathBuf>) -> Result<()> {
    // `start` writes user data as an adopted writer: the public service entry
    // takes the SAVE protection itself, so it runs before this CLI preflight
    // and the lock is never acquired twice.
    if let Cmd::Start { no_pdf2md } = &cli.cmd {
        let save = save::resolve_slot(root, cli.save.as_deref())?;
        let response = service::start_with_effects(
            root,
            &save,
            service::StartRequest {
                pdf2md: !*no_pdf2md,
            },
            &mut start::ProcessEffects::from_env(),
        )
        .map_err(service_start_error)?;
        print!("{}", response.digest);
        return Ok(());
    }
    // ADV-P1-1pre transition gate: a save that has adopted the advancement
    // protocol refuses every writer that has not been wired to it. This runs
    // before dispatch, so a refused command touches nothing.
    let gate_entry = gate_entry(cli);
    let gate_save = save::resolve_slot(root, cli.save.as_deref()).ok();
    gate::check_save(gate_save.as_deref(), gate_entry)?;
    // A command may also write outside the selected save: `--book` can point at
    // a folder that belongs to another save, so every such target is checked.
    if let Some(save) = gate_save.as_deref() {
        for target in extra_write_targets(root, cli, save) {
            gate::check_target(&target, gate_entry)?;
        }
    }
    let gate_class = gate::class_of(gate_entry);
    // A confirmed schema-10 identity migration is the D protocol's commit: it
    // opens SAVE itself after its own admission/preflight. Holding the ordinary
    // wrapper SAVE here would make the D `open` take a second descriptor on the
    // same lock and block until timeout, so this one path leaves SAVE to D. The
    // transition gate above still checked the writer class and save state; the
    // D `check_writable` re-checks the state before any write.
    let identity_migrate = match &cli.cmd {
        Cmd::Migrate {
            dry_run: false,
            confirm_binding,
        } if !confirm_binding.is_empty() => gate_save.as_deref().is_some_and(
            |s| matches!(migrate::detect(s), Ok(schema) if schema == migrate::CHAIN_SCHEMA),
        ),
        _ => false,
    };
    // ADV-P1-10: the advancement submit/recover entries are owned by the D
    // protocol the same way — it opens SAVE itself after its own admission
    // and protocol preflight. Holding the ordinary wrapper SAVE here would
    // make the D `open` take a second descriptor on the same lock and block
    // until timeout. The transition gate above still checked the writer
    // class; the D `check_writable` re-checks the state before any write.
    let d_commit = matches!(
        &cli.cmd,
        Cmd::Advancement {
            cmd: AdvancementCmd::Submit { .. } | AdvancementCmd::Recover { .. }
        }
    );
    // ADV-P1-1a / 1c / 1d: adopted writers take the SAVE lock before any
    // target write. The lock is held through dispatch and the post-command
    // audit (`audit::after_command`) and dropped only after that returns.
    // Group D (`log`, `check`, `integrity status` / `accept`) uses this same
    // hold; do not drop it earlier and do not open a second time. No auto-init.
    let save_locks = if gate_class == gate::Class::AdoptedWrite && !(identity_migrate || d_commit) {
        hold_adopted_save_locks(root, cli, gate_save.as_deref(), gate_entry)?
    } else {
        Vec::new()
    };
    let clock_lock = if !(identity_migrate || d_commit)
        && matches!(
            gate_class,
            gate::Class::AdoptedWrite | gate::Class::UnadoptedWrite
        )
        && matches!(
            cli.cmd,
            Cmd::Time { .. }
                | Cmd::Travel { .. }
                | Cmd::Char { .. }
                | Cmd::Chargen { .. }
                | Cmd::Companion { .. }
                | Cmd::Npc { .. }
                | Cmd::LevelUp { .. }
                | Cmd::Checkpoint {
                    cmd: Some(checkpoint::Cmd::Snapshot { .. } | checkpoint::Cmd::Restore { .. }),
                    ..
                }
                | Cmd::Migrate { dry_run: false, .. }
        ) {
        gate_save
            .as_deref()
            .map(combat_sim::campaign_time::lock_if_present)
            .transpose()?
            .flatten()
    } else {
        None
    };
    // The confirmed identity path runs these same refusal checks read-only and
    // leaves SAVE ordering to the D commit, which takes SAVE before it writes.
    if clock_lock.is_some() || identity_migrate {
        let world = worldtime::load(gate_save.as_deref().expect("clock has a save"))?;
        if let Some(clock) = &world.clock {
            let restores = matches!(
                cli.cmd,
                Cmd::Checkpoint {
                    cmd: Some(checkpoint::Cmd::Restore { .. }),
                    ..
                } | Cmd::Migrate { dry_run: false, .. }
            );
            if restores
                && clock
                    .casting
                    .casts
                    .values()
                    .any(|cast| cast.status == combat_sim::long_cast::CastStatus::Casting)
            {
                return Err(combat_sim::playtest::classified_error(
                    combat_sim::playtest::Outcome::Refused,
                    "finish or interrupt active long castings before restoring or migrating the save"
                        .to_string(),
                ));
            }
            if clock.casting.handoff.is_some()
                && matches!(
                    cli.cmd,
                    Cmd::Char { .. }
                        | Cmd::Chargen { .. }
                        | Cmd::Companion { .. }
                        | Cmd::Npc { .. }
                        | Cmd::LevelUp { .. }
                        | Cmd::Checkpoint {
                            cmd: Some(checkpoint::Cmd::Restore { .. }),
                            ..
                        }
                        | Cmd::Migrate { dry_run: false, .. }
                )
            {
                return Err(combat_sim::playtest::classified_error(
                    combat_sim::playtest::Outcome::Refused,
                    "reconcile the encounter clock before changing party or save data outside combat"
                        .to_string(),
                ));
            }
        }
    }
    let mut os = step_rng();
    let mut seeded = cli.seed.map(seeded_rng);
    let rng: &mut dyn DiceRng = match seeded.as_mut() {
        Some(r) => r,
        None => &mut os,
    };
    let tracked = match (gate_class, &cli.cmd) {
        // The same command classification applies to all saves. The outer
        // audit would write user data even on a clean save with an old date.
        (gate::Class::ReadOnly | gate::Class::ControlMetadata, _) => None,
        (
            _,
            Cmd::Start { .. }
            | Cmd::New { .. }
            | Cmd::Migrate { .. }
            | Cmd::Integrity { .. }
            | Cmd::Options { .. }
            | Cmd::Data { .. }
            | Cmd::Knowledge { .. }
            | Cmd::Asset { .. }
            | Cmd::Library { .. }
            // The D commit publishes integrity.yaml itself; an outer audit
            // pass would double-book the same operation.
            | Cmd::Advancement {
                cmd: AdvancementCmd::Submit { .. } | AdvancementCmd::Recover { .. },
            },
        ) => None,
        _ => save::resolve_slot(root, cli.save.as_deref()).ok(),
    };
    let before = tracked.as_deref().map(combat_sim::integrity::snapshot);
    let result = dispatch(root, cli, rng, created);
    // Complete integrity auditing for the primary write before refreshing the
    // optional SQLite shadow index (`save.db`), so an index error never leaves
    // an already-applied primary write looking like an out-of-band edit.
    let result = if let (Some(s), Some(before)) = (tracked.as_deref(), before.as_ref()) {
        if s.is_dir() {
            match result {
                Ok(()) => audit::after_command(s, before),
                Err(err) => Err(err),
            }
        } else {
            result
        }
    } else {
        result
    };
    // Keep an existing `save.db` fresh after ledger/log writes while SAVE lock
    // is still held; never creates `save.db` on YAML-only saves.
    let result = if result.is_ok() {
        if let Some(s) = tracked.as_deref().filter(|p| p.is_dir()) {
            if matches!(
                cli.cmd,
                Cmd::Entity { .. }
                    | Cmd::Relation { .. }
                    | Cmd::Memory { .. }
                    | Cmd::Reveal { .. }
                    | Cmd::Original { .. }
                    | Cmd::Sandbox { .. }
                    | Cmd::Clock { .. }
                    | Cmd::Log { .. }
                    | Cmd::Time { .. }
                    | Cmd::Travel { .. }
                    | Cmd::Scene { .. }
                    | Cmd::Checkpoint { .. }
            ) {
                savedb::refresh_if_present(s).map(|_| ()).with_context(|| {
                    format!(
                        "主存档写入与完整性审计均已生效（请勿重试原命令，避免重复写入）；但可选 SQLite 索引 `{}` 刷新失败，请单独运行 `talkdnd db rebuild` 重建索引",
                        savedb::DB_FILE
                    )
                })
            } else {
                Ok(())
            }
        } else {
            Ok(())
        }
    } else {
        result
    };
    // Audit the save `new` actually created: inferring the newest slot would
    // pick a later-dated save that was never touched by this command.
    let result = if result.is_ok() {
        if let Some(dir) = created.as_deref() {
            audit::audit(dir).map(|_| ())
        } else {
            result
        }
    } else {
        result
    };
    // The SAVE lock is still held here. If the command (or its audit) failed
    // after the lock was taken, targets may already have been written: the
    // existing multi-file writes are not a transaction.
    let result = if result.is_err() && !save_locks.is_empty() {
        result.context("SAVE 锁已取得后命令失败，目标文件可能已被写入（本命令的多步写入不是事务）")
    } else {
        result
    };
    drop(save_locks);
    result
}

/// Acquire the SAVE lock on every protocol-enabled save this adopted entry
/// might write, in a stable path order, and prove each one is writable for
/// an ordinary (non-commit) writer. Failure is fail-closed: nothing has
/// been written yet.
fn hold_adopted_save_locks(
    root: &Path,
    cli: &Cli,
    selected: Option<&Path>,
    entry: &'static str,
) -> Result<Vec<advancement_lock::AdvancementLock>> {
    let mut dirs = Vec::new();
    if let Some(save) = selected {
        if gate::has_protocol(save) {
            dirs.push(save.to_path_buf());
        }
        for target in extra_write_targets(root, cli, save) {
            match gate::enclosing_protocol_dir(&target) {
                Ok(Some(dir)) => dirs.push(dir),
                Ok(None) => {}
                Err(err) => return Err(err.into()),
            }
        }
    }
    let mut unique = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for dir in dirs {
        let key = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if seen.insert(key) {
            unique.push(dir);
        }
    }
    unique.sort();
    let mut locks = Vec::with_capacity(unique.len());
    for dir in unique {
        locks.push(hold_ordinary_save_lock(root, &dir, entry)?);
    }
    Ok(locks)
}

fn hold_ordinary_save_lock(
    root: &Path,
    save_dir: &Path,
    entry: &'static str,
) -> Result<advancement_lock::AdvancementLock> {
    crate::service::guards::hold_ordinary_save_lock(root, save_dir, entry)
        .map_err(service_start_error)
}

/// Convert a typed service refusal back to the CLI's anyhow error, keeping the
/// `LockUnavailable` playtest outcome for lock timeouts.
pub(crate) fn service_start_error(error: crate::service::DomainError) -> anyhow::Error {
    match error {
        crate::service::DomainError::SaveLockUnavailable {
            detail,
            lock_timeout: true,
        } => combat_sim::playtest::classified_error(
            combat_sim::playtest::Outcome::LockUnavailable,
            detail,
        ),
        other => anyhow::anyhow!("{}", other.message()),
    }
}

pub(crate) fn print_audit(s: &Path) -> Result<()> {
    // `audit` requires SAVE already held on a protocol save, then takes the
    // integrity lock. Callers (`check` with no arguments, `integrity status`)
    // are AdoptedWrite, so `run` is still holding SAVE here.
    let r = audit::audit(s)?;
    if r.created {
        println!(
            "integrity: no manifest yet — created a baseline from the current files (old save)"
        );
    }
    if r.clean() {
        println!("integrity: OK — files match the last tool writes; value changes are all logged");
    } else {
        for l in r.lines() {
            println!("warning: {l}");
        }
    }
    Ok(())
}
