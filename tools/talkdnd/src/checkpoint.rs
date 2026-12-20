//! Checkpoints (P01; LetsPlay/docs/campaign-continuity.md §5.1).
//!
//! `talkdnd checkpoint <text>` (text as arguments or on stdin) appends a
//! `## 存档点` section to the newest session log — the original behavior,
//! kept here so that lib.rs only registers and forwards.
//! `checkpoint snapshot|list|show|restore` manage whole-save checkpoint
//! snapshots: `checkpoints/<id>/manifest.yaml` (sha256 per covered
//! file) plus data copies of the covered files. Snapshot keeps the newest 10
//! and reports deletions; restore backs the whole save up first, replaces the
//! covered files atomically (temp file + rename), deletes covered files that
//! appeared after the snapshot, migrates when the checkpoint schema is older,
//! logs the restore and re-baselines the integrity manifest. A failed
//! commit rolls back by mirroring the pre-restore backup over the save —
//! copying the backup back *and* removing save entries the backup does not
//! have — and only reports "回滚到恢复前状态" once the whole tree matches.
//! The pre-restore backup is always a new directory: the name is
//! `{slot}-{stamp}-restore-{id}` (one-second stamp), and when that directory
//! already exists the next suffix (`-2`, `-3`, …) is used. The copy goes
//! only into a directory this call just created, so an earlier or partial
//! backup is never treated as this restore's tree.
//! A failure *after* the commit (schema migration, restore log append,
//! integrity re-baseline) is not rolled back automatically: the error names
//! the stage, the checkpoint, the pre-restore whole-save backup and the fact
//! that the save may already have changed.
//! Snapshot and restore are serialized per slot with `Saves/<slot>/.talkdnd.lock`;
//! restore's final integrity re-baseline (and the migration it may run) then
//! takes the per-save integrity manifest lock `.talkdnd.integrity.lock`
//! inside it — always checkpoint lock first, integrity lock second, never
//! the reverse.

use crate::{advancement_lock, audit, migrate, save};
use anyhow::{bail, Context, Result};
use clap::Subcommand;
use combat_sim::fsutil::atomic_write;
use combat_sim::{campaign_time, integrity};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Checkpoint directory inside a save.
pub const DIR: &str = "checkpoints";
const MANIFEST: &str = "manifest.yaml";
const LEGACY_VERSION: u32 = 1;
const CLOCK_VERSION: u32 = 2;
/// Checkpoints kept after every snapshot; older ones are deleted and reported.
const KEEP: usize = 10;
const LOCK: &str = ".talkdnd.lock";
const BACKUP_DIR: &str = "_backups";
/// Top-level files covered by a checkpoint (each one when it exists).
const COVERED_FILES: [&str; 16] = [
    "progress.yaml",
    "reveals.yaml",
    "save-meta.yaml",
    "original.yaml",
    "identified.yaml",
    "canon.md",
    "house-rules.md",
    "sandbox.yaml",
    "clocks.yaml",
    "supplies.yaml",
    "bastion.yaml",
    "chase.yaml",
    "challenges.yaml",
    "entities.yaml",
    "relations.yaml",
    "memory.yaml",
];
/// Directories covered by a checkpoint, recursively.
const COVERED_DIRS: [&str; 4] = ["Characters", "NPCs", "sheets", "combat"];

/// Runtime control files: locks and protocol state. At the save root they are
/// never part of a user-data backup (a copy would clone a lock identity), and
/// a mirror rollback must never delete them. Nested entries with the same
/// name are ordinary user data and are not excluded.
const CONTROL_FILES: [&str; 6] = [
    LOCK,
    integrity::LOCK,
    advancement_lock::LOCK_FILE,
    advancement_lock::STATE_FILE,
    crate::savedb::DB_WAL_FILE,
    crate::savedb::DB_SHM_FILE,
];

/// Cache / derived files at the save root (decision #292): atomic-written
/// control metadata, never part of a user-data backup, and a mirror rollback
/// must never delete them. Nested files with the same name are ordinary user
/// data.
const CACHE_FILES: [&str; 2] = ["digest.md", "secret-terms.cache.json"];

fn is_control_file(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|n| CONTROL_FILES.contains(&n))
}

fn is_cache_file(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|n| CACHE_FILES.contains(&n))
}

#[derive(Subcommand, Clone)]
pub enum Cmd {
    /// New checkpoint: snapshot the whole save and write a manifest
    ///
    /// 存档启用成长协议后，本命令以退出码 1 拒绝且不写任何目标文件。
    Snapshot {
        /// Why this checkpoint is taken (logged)
        #[arg(long)]
        reason: Option<String>,
        /// Single-line JSON to stdout (the manifest content)
        #[arg(long)]
        json: bool,
    },
    /// List checkpoints: id, created, reason, log anchor, usable
    List {
        /// Single-line JSON to stdout
        #[arg(long)]
        json: bool,
    },
    /// Show one checkpoint: manifest fields, file count, total bytes
    Show {
        /// Checkpoint id
        id: String,
        /// Single-line JSON to stdout
        #[arg(long)]
        json: bool,
    },
    /// Restore a checkpoint (the whole save is backed up first); needs --yes
    ///
    /// 存档启用成长协议后，本命令以退出码 1 拒绝且不写任何目标文件。
    Restore {
        /// Checkpoint id
        id: String,
        /// Confirm the restore (required)
        #[arg(long)]
        yes: bool,
        /// Single-line JSON to stdout
        #[arg(long)]
        json: bool,
    },
}

/// `checkpoints/<id>/manifest.yaml`, with the clock included in version 2.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    pub version: u32,
    pub id: String,
    pub created: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub schema: u32,
    pub log_file: String,
    pub log_lines: usize,
    /// Relative path -> `sha256:<hex>` for every covered data copy.
    pub files: BTreeMap<String, String>,
    /// Monotonic creation sequence so same-second checkpoints preserve true
    /// creation order regardless of reason slugs or numeric suffixes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
}

/// One checkpoint as reported by `list` / `show` (never fatal for the others).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub id: String,
    pub created: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub schema: u32,
    pub log_file: String,
    pub log_lines: usize,
    pub files: usize,
    pub bytes: u64,
    pub usable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// `checkpoint snapshot|list|show|restore` (P01, TASK-0059).
pub fn run(root: &Path, save: &Path, cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Snapshot { reason, json } => snapshot(root, save, reason, json),
        Cmd::List { json } => list(save, json),
        Cmd::Show { id, json } => show(save, &id, json),
        Cmd::Restore { id, yes, json } => restore(root, save, &id, yes, json),
    }
}

/// `checkpoint <text>` (arguments or stdin): append a `## 存档点` section to
/// the newest session log. Behavior unchanged from before the checkpoint
/// command group split; it lives here so lib.rs stays forwarding-only.
pub fn append(root: &Path, save: &Path, text: Vec<String>) -> Result<()> {
    let mut body = text.join(" ");
    if body.trim().is_empty() {
        std::io::stdin().read_to_string(&mut body)?;
    }
    if body.trim().is_empty() {
        bail!("checkpoint text is empty (pass it as arguments or on stdin)");
    }
    let log = save::log_path(save)?;
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M");
    save::append(&log, &format!("\n## 存档点（{now}）\n\n{}\n", body.trim()))?;
    println!("checkpoint appended to {}", rel(root, &log));
    Ok(())
}

/// Hold the per-slot checkpoint lock (`.talkdnd.lock`). The SAVE lock must
/// already be held when the save has adopted the protocol (AC-1).
pub(crate) fn hold_lock(save: &Path) -> Result<Lock> {
    Lock::acquire(save)
}

// ---------------------------------------------------------------- snapshot

fn snapshot(root: &Path, save: &Path, reason: Option<String>, json: bool) -> Result<()> {
    snapshot_inner(root, save, reason, json, None)
}

fn snapshot_inner(
    root: &Path,
    save: &Path,
    reason: Option<String>,
    json: bool,
    stamp_override: Option<&str>,
) -> Result<()> {
    let _lock = Lock::acquire(save)?;
    let world = campaign_time::WorldTime::load(save)?;
    if world
        .clock
        .as_ref()
        .is_some_and(|clock| clock.casting.handoff.is_some())
    {
        bail!("结束遭遇计时交接后再创建检查点");
    }
    let Some(log) = save::latest_log(save) else {
        bail!("没有会话日志（Sessions/）；先 `talkdnd new` 建一个存档，再打检查点");
    };
    let log_file = file_name(&log);
    let log_lines = fs::read_to_string(&log)
        .map(|t| t.lines().count())
        .unwrap_or(0);
    let schema = migrate::detect(save)?;
    crate::savedb::checkpoint_if_present(save)?;
    let files = covered_hashes(save)?;
    let seq = next_seq(save);
    let base = match stamp_override {
        Some(s) => s.to_string(),
        None => stamp_compact(),
    };
    let id = new_id_with_stamp(save, &base, reason.as_deref(), seq);
    let cp_root = save.join(DIR);
    fs::create_dir_all(&cp_root).with_context(|| format!("create {}", cp_root.display()))?;
    let dir = checkpoint_dir(save, &id);
    fs::create_dir(&dir).with_context(|| format!("create {}", dir.display()))?;
    for rel_path in files.keys() {
        let dst = dir.join(rel_path);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(save.join(rel_path), &dst)
            .with_context(|| format!("copy {rel_path} into the checkpoint"))?;
    }
    let manifest = Manifest {
        version: if files.contains_key(campaign_time::FILE) {
            CLOCK_VERSION
        } else {
            LEGACY_VERSION
        },
        id: id.clone(),
        created: stamp(),
        seq: Some(seq),
        reason,
        schema,
        log_file,
        log_lines,
        files,
    };
    let manifest_path = dir.join(MANIFEST);
    atomic_write(
        &manifest_path,
        serde_norway::to_string(&manifest)?.as_bytes(),
    )
    .with_context(|| format!("write {}", manifest_path.display()))?;
    let deleted = retain(save);
    if json {
        println!("{}", serde_json::to_string(&manifest)?);
    } else {
        println!(
            "checkpoint {id} 已创建：{} 个文件 → {}",
            manifest.files.len(),
            rel(root, &dir)
        );
        if deleted.is_empty() {
            println!(
                "保留策略：共 {} 个检查点（上限 {KEEP}）",
                checkpoint_ids(save).len()
            );
        } else {
            println!(
                "保留策略：删除 {} 个更早的检查点：{}",
                deleted.len(),
                deleted.join(", ")
            );
        }
    }
    Ok(())
}

/// Keep only the newest `KEEP` checkpoints; returns the deleted ids.
fn retain(save: &Path) -> Vec<String> {
    let mut ids = checkpoint_ids(save);
    let mut deleted = Vec::new();
    while ids.len() > KEEP {
        let id = ids.remove(0);
        let _ = fs::remove_dir_all(checkpoint_dir(save, &id));
        deleted.push(id);
    }
    deleted
}

// -------------------------------------------------------------- list / show

fn list(save: &Path, json: bool) -> Result<()> {
    let all = entries(save);
    if json {
        println!("{}", serde_json::to_string(&all)?);
        return Ok(());
    }
    if all.is_empty() {
        println!("（还没有检查点；`talkdnd checkpoint snapshot [--reason ...]` 建一个）");
        return Ok(());
    }
    for e in &all {
        let reason = e.reason.as_deref().unwrap_or("-");
        let status = match &e.problem {
            Some(p) => format!("不可用（{p}）"),
            None => "可用".to_string(),
        };
        println!(
            "{}  {}  {}  日志 {}@{}  {}",
            e.id, e.created, reason, e.log_file, e.log_lines, status
        );
    }
    Ok(())
}

fn show(save: &Path, id: &str, json: bool) -> Result<()> {
    if bad_id(id) {
        bail!("检查点 id `{id}` 不合法");
    }
    if !checkpoint_dir(save, id).is_dir() {
        bail!("检查点 {id} 不存在；`checkpoint list` 看全部");
    }
    let e = entry(save, id);
    if json {
        println!("{}", serde_json::to_string(&e)?);
    } else {
        println!("检查点 {}", e.id);
        println!("- 创建：{}", e.created);
        println!("- 原因：{}", e.reason.as_deref().unwrap_or("-"));
        println!("- 快照时 schema：{}", e.schema);
        println!("- 日志锚点：{}@{}", e.log_file, e.log_lines);
        println!("- 文件：{} 个，{} 字节", e.files, e.bytes);
        match &e.problem {
            Some(p) => println!("- 状态：不可用（{p}）"),
            None => println!("- 状态：可用（{} 个副本 sha256 与清单一致）", e.files),
        }
    }
    if let Some(problem) = &e.problem {
        bail!("检查点 {id} 不可用（{problem}）");
    }
    Ok(())
}

// ---------------------------------------------------------------- restore

fn restore(root: &Path, save: &Path, id: &str, yes: bool, json: bool) -> Result<()> {
    restore_inner(root, save, id, yes, json, None, None, None, None)
}

/// Test-only fault injection for `restore` (production always passes
/// `None`): `fail_rename_at` makes the n-th commit rename (0-based,
/// commit order) fail with a synthetic error after real staging,
/// `fail_rollback` makes the whole-save rollback fail the same way, and
/// `fail_migration`, `fail_log_append` / `fail_rebaseline` make the
/// respective post-commit stage fail after the covered files are committed.
/// This keeps the partial-commit, rollback-failure and post-commit failure
/// paths deterministically testable on every platform — no permission tricks,
/// and deliberately no production switch.
#[doc(hidden)]
#[derive(Debug, Default, Clone, Copy)]
pub struct RestoreFault {
    pub fail_rename_at: Option<usize>,
    pub fail_rollback: bool,
    /// Fail the post-commit schema migration instead of running it.
    pub fail_migration: bool,
    /// Fail the post-commit restore log append instead of running it.
    pub fail_log_append: bool,
    /// Fail the post-commit integrity re-baseline instead of running it.
    pub fail_rebaseline: bool,
}

/// Test-only entry: `restore` with injected faults (`--yes`, plain output).
#[doc(hidden)]
pub fn restore_injecting(root: &Path, save: &Path, id: &str, fault: RestoreFault) -> Result<()> {
    restore_inner(root, save, id, true, false, Some(fault), None, None, None)
}

/// Test-only entry: `restore` with a closure injected inside the final
/// integrity manifest re-baseline (`--yes`, plain output): the hook runs in
/// `restore_rebaseline` right after the integrity manifest lock is taken and
/// just before the manifest is read, so it plays a concurrent manifest
/// writer committing at exactly the point the lock has made impossible to
/// interleave with. The hook must not re-acquire that lock (it would wait on
/// itself); it should assert the lock is held instead. Production always
/// passes `None`. See the regression test
/// `restore_rebaseline_keeps_a_concurrent_writers_fingerprints` in
/// `tests/checkpoint.rs`.
#[doc(hidden)]
pub fn restore_injecting_manifest_hook(
    root: &Path,
    save: &Path,
    id: &str,
    manifest_hook: &dyn Fn(),
) -> Result<()> {
    restore_inner(
        root,
        save,
        id,
        true,
        false,
        None,
        Some(manifest_hook),
        None,
        None,
    )
}

/// Test-only entry: `restore` with a hook that runs right after the
/// pre-restore whole-save backup and before anything is staged, plus an
/// injected commit fault. It lets a test play a concurrent tool process that
/// creates and locks `.talkdnd.integrity.lock` during a restore — the window
/// in which a rollback mirrors the backup over the save. Production always
/// passes `None`. See `rollback_keeps_the_integrity_lock_a_concurrent_writer_holds`
/// in `tests/checkpoint.rs`.
#[doc(hidden)]
pub fn restore_injecting_after_backup(
    root: &Path,
    save: &Path,
    id: &str,
    fault: RestoreFault,
    after_backup: &dyn Fn(),
) -> Result<()> {
    restore_inner(
        root,
        save,
        id,
        true,
        false,
        Some(fault),
        None,
        Some(after_backup),
        None,
    )
}

/// Test-only entry: `restore` with the compact backup timestamp forced
/// (`--yes`, plain output). Production `restore` passes `None` and uses
/// `stamp_compact()`. Forcing one stamp makes a same-second backup-name
/// collision deterministic instead of a race against the clock. `fault` is
/// `None` for an otherwise real restore. No player-facing switch.
#[doc(hidden)]
pub fn restore_injecting_backup_stamp(
    root: &Path,
    save: &Path,
    id: &str,
    fault: Option<RestoreFault>,
    backup_stamp: &str,
) -> Result<()> {
    restore_inner(
        root,
        save,
        id,
        true,
        false,
        fault,
        None,
        None,
        Some(backup_stamp),
    )
}

#[allow(clippy::too_many_arguments)] // test-only hooks push it past the limit
fn restore_inner(
    root: &Path,
    save: &Path,
    id: &str,
    yes: bool,
    json: bool,
    fault: Option<RestoreFault>,
    manifest_hook: Option<&dyn Fn()>,
    after_backup: Option<&dyn Fn()>,
    backup_stamp: Option<&str>,
) -> Result<()> {
    let fault = fault.unwrap_or_default();
    if !yes {
        return Err(combat_sim::playtest::classified_error(
            combat_sim::playtest::Outcome::Refused,
            format!("恢复会替换存档里覆盖范围的文件；确认请加 --yes（会先把整份存档备份到 Saves/{BACKUP_DIR}/）"),
        ));
    }
    let _lock = Lock::acquire(save)?;
    let dir = resolve(save, id)?;
    if let Some(problem) = &entry(save, id).problem {
        return Err(combat_sim::playtest::classified_error(
            combat_sim::playtest::Outcome::Refused,
            format!("检查点 {id} 不可用（{problem}）；已拒绝恢复"),
        ));
    }
    let cm = manifest(save, id)?;
    let world = campaign_time::WorldTime::load(save)?;
    if cm.version < CLOCK_VERSION
        && world
            .clock
            .as_ref()
            .is_some_and(|clock| !clock.casting.is_empty())
    {
        return Err(combat_sim::playtest::classified_error(
            combat_sim::playtest::Outcome::Refused,
            "该旧检查点缺少长施法时钟，无法与法术资源一起恢复".to_string(),
        ));
    }
    let current = migrate::detect(save)?;
    if cm.schema > current {
        return Err(combat_sim::playtest::classified_error(
            combat_sim::playtest::Outcome::Refused,
            format!(
                "检查点 {id} 的 schema {} 比当前存档（schema {current}）新；请更新 talkdnd 后再恢复",
                cm.schema
            ),
        ));
    }

    // 1. Whole-save backup before anything changes.
    let slot = save
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "save".to_string());
    let stamp = match backup_stamp {
        Some(stamp) => stamp.to_string(),
        None => stamp_compact(),
    };
    let parent = root.join("Saves").join(BACKUP_DIR);
    fs::create_dir_all(&parent)
        .with_context(|| "恢复已中止：当前存档未改动；无法创建备份目录 Saves/_backups")?;
    // A new empty directory, never an existing one: `copy_tree` does not
    // remove entries already at the destination, so filling a directory left
    // by an earlier restore would keep files this save no longer has.
    let backup = allocate_restore_backup(&parent, &slot, &stamp, id)
        .with_context(|| "恢复已中止：当前存档未改动；无法分配独立的整份备份")?;
    crate::savedb::checkpoint_if_present(save).with_context(|| {
        format!(
            "恢复已中止：当前存档未改动；无法在备份前刷新 {}",
            crate::savedb::DB_FILE
        )
    })?;
    copy_tree(save, &backup).with_context(|| {
        format!(
            "恢复已中止：当前存档未改动；无法完整备份到 {}",
            rel(root, &backup)
        )
    })?;
    if let Some(hook) = after_backup {
        hook();
    }

    // 2. Stage every replacement next to its target; nothing is touched yet.
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut stage_err = None;
    for rel_path in cm.files.keys() {
        let dst = save.join(rel_path);
        if let Some(parent) = dst.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                stage_err = Some(anyhow::Error::new(err));
                break;
            }
        }
        let tmp = temp_sibling(&dst);
        match fs::copy(dir.join(rel_path), &tmp) {
            Ok(_) => staged.push((tmp, dst)),
            Err(err) => {
                let _ = fs::remove_file(&tmp);
                stage_err = Some(anyhow::Error::new(err));
                break;
            }
        }
    }
    if let Some(err) = stage_err {
        // Remove the staged temp files and whatever staging created
        // (typically directories for covered paths that did not exist
        // pre-restore); failures are reported, never swallowed.
        let mut leftovers = remove_staged(root, &staged, 0);
        leftovers.extend(remove_extras(&backup, save, root));
        if leftovers.is_empty() {
            return Err(err.context(format!(
                "恢复已中止：当前存档未改动（恢复前整份备份在 {}）",
                rel(root, &backup)
            )));
        }
        return Err(err.context(format!(
            "恢复已中止：覆盖文件未改动，但 {} 个临时文件或目录残留：{}（恢复前整份备份在 {}）",
            leftovers.len(),
            leftovers.join("、"),
            rel(root, &backup)
        )));
    }

    // 3. Commit: rename each staged file into place (atomic replacement).
    let mut replaced = 0usize;
    let mut commit_err = None;
    let mut i = 0;
    while i < staged.len() {
        let (tmp, dst) = &staged[i];
        let attempt = match fault.fail_rename_at {
            Some(n) if n == i => Err(std::io::Error::other("injected commit failure")),
            _ => fs::rename(tmp, dst),
        };
        match attempt {
            Ok(()) => replaced += 1,
            Err(err) => {
                commit_err = Some(anyhow::Error::new(err));
                break;
            }
        }
        i += 1;
    }
    // 4. Deletion is part of the same commit as replacement. A partial
    // restore must never be recorded as the new integrity baseline.
    let mut deleted = Vec::new();
    if commit_err.is_none() {
        let prune = || -> Result<Vec<String>> {
            let mut removed = Vec::new();
            for (rel_path, path) in covered_files(save)? {
                if !cm.files.contains_key(&rel_path) {
                    fs::remove_file(&path)
                        .with_context(|| format!("删除快照后新增文件 {rel_path} 失败"))?;
                    removed.push(rel_path);
                }
            }
            Ok(removed)
        };
        match prune() {
            Ok(removed) => deleted = removed,
            Err(err) => commit_err = Some(err),
        }
    }
    if let Some(err) = commit_err {
        // Remove the not-yet-committed temp files; failures are reported so
        // the message never claims a state it did not verify.
        let leftovers = remove_staged(root, &staged, i);
        // Rollback = mirror the backup over the save: copy it back, then
        // remove the entries the commit re-created (or staging made) that
        // the pre-restore backup does not contain. Only when the whole
        // tree matches again may the message claim a full rollback.
        let rollback = if fault.fail_rollback {
            Err(anyhow::anyhow!("injected rollback failure"))
        } else {
            copy_tree(&backup, save).and_then(|()| {
                let extras = remove_extras(&backup, save, root);
                if extras.is_empty() {
                    Ok(())
                } else {
                    Err(anyhow::anyhow!(
                        "无法删除备份之外的残留：{}",
                        extras.join("、")
                    ))
                }
            })
        };
        match rollback {
            Ok(()) => {
                let detail = if leftovers.is_empty() {
                    format!("已从 {} 回滚到恢复前状态", rel(root, &backup))
                } else {
                    // Temp files could not be removed, so we cannot claim
                    // the whole tree is back to its pre-restore state.
                    format!(
                        "覆盖文件已从 {} 回滚，但 {} 个临时文件残留：{}",
                        rel(root, &backup),
                        leftovers.len(),
                        leftovers.join("、")
                    )
                };
                return Err(anyhow::anyhow!(format!("恢复失败：{err}；{detail}")));
            }
            Err(rb) => {
                let mut msg = format!(
                    "恢复失败：{err}；回滚失败（{rb:#}），当前存档可能不完整。恢复前整份备份在 {}，请手动检查或用备份恢复",
                    rel(root, &backup)
                );
                if !leftovers.is_empty() {
                    msg += &format!(
                        "；另有 {} 个临时文件残留：{}",
                        leftovers.len(),
                        leftovers.join("、")
                    );
                }
                return Err(combat_sim::playtest::classified_error(
                    combat_sim::playtest::Outcome::RollbackFailed,
                    msg,
                ));
            }
        }
    }

    // 5. Older checkpoint schema: restore first, then the normal migration.
    let mut migration: Option<String> = None;
    if cm.schema < current {
        if fault.fail_migration {
            return Err(post_commit_failure(
                root,
                id,
                &backup,
                "提交后的 schema 迁移",
                anyhow::anyhow!("injected migration failure"),
            ));
        }
        let report = migrate::ensure(save, root, false)
            .map_err(|err| post_commit_failure(root, id, &backup, "提交后的 schema 迁移", err))?;
        migration = Some(report.lines().join("；"));
    }

    // 6. Log the restore (append-only) and re-baseline integrity + audit.
    if let Some(log) = save::latest_log(save) {
        if fault.fail_log_append {
            return Err(post_commit_failure(
                root,
                id,
                &backup,
                "提交后的恢复日志追加",
                anyhow::anyhow!("injected log append failure"),
            ));
        }
        save::append(
            &log,
            &format!(
                "- [{}] 恢复检查点 {id}（备份 {}）",
                chrono::Local::now().format("%H:%M"),
                rel(root, &backup)
            ),
        )
        .map_err(|err| post_commit_failure(root, id, &backup, "提交后的恢复日志追加", err))?;
    }
    let rebaseline = if fault.fail_rebaseline {
        Err(anyhow::anyhow!("injected rebaseline failure"))
    } else {
        restore_rebaseline(save, manifest_hook)
    };
    rebaseline
        .map_err(|err| post_commit_failure(root, id, &backup, "提交后的完整性清单重定基", err))?;

    if json {
        let v = serde_json::json!({
            "id": id,
            "backup": rel(root, &backup),
            "replaced": replaced,
            "deleted": deleted,
            "migrated": migration.is_some(),
        });
        println!("{}", serde_json::to_string(&v)?);
    } else {
        println!("恢复检查点 {id}（快照时 schema {}）", cm.schema);
        println!("备份当前存档 → {}", rel(root, &backup));
        println!("替换 {} 个覆盖范围文件", replaced);
        if !deleted.is_empty() {
            println!(
                "删除快照之后新增的 {} 个文件：{}",
                deleted.len(),
                deleted.join(", ")
            );
        }
        if let Some(note) = &migration {
            println!("迁移：{note}");
        }
        println!(
            "已在会话日志记录恢复；integrity 清单与对账基准已更新，`talkdnd check` 应无未解释变化"
        );
    }
    Ok(())
}

/// Error for a failure after the covered files were committed. At this
/// point the save already holds the checkpoint copies (and the migration or
/// log write may have gone partway), so the message names the checkpoint, the
/// stage, the pre-restore whole-save backup and the fact that no automatic
/// rollback happened. The backup is the reliable recovery point: rolling a
/// partial migration or log append back is not provably safe.
fn post_commit_failure(
    root: &Path,
    id: &str,
    backup: &Path,
    stage: &str,
    err: anyhow::Error,
) -> anyhow::Error {
    anyhow::anyhow!(
        "恢复失败：检查点 {id} 的覆盖文件已替换，但{stage}失败（{err:#}）；当前存档可能已被替换或改变，未自动回滚。恢复前整份备份在 {}，可用它手动恢复",
        rel(root, backup)
    )
}

/// Re-baseline the integrity manifest after a restore: fingerprints are set
/// to the current save state and the reconciliation baseline to the current
/// values, so `talkdnd check` is clean right after a restore. The whole
/// read-modify-write runs under the save's integrity manifest lock, and the
/// manifest is read inside the lock, so a concurrent tool process's
/// committed update is picked up by the in-lock load instead of being
/// overwritten by a manifest that was read before it committed
/// (issue #154). Lock order: the caller already holds the checkpoint lock
/// (`.talkdnd.lock`); the integrity lock is always taken after it, never
/// the reverse, and nothing inside (load, snapshot, `audit::current`,
/// store) acquires a lock, so the two never nest.
///
/// `fault` is a test-only hook (production always passes `None`): it runs
/// once the lock is held and just before the manifest is read, so a test can
/// commit a competing writer's update at the point the lock has made
/// impossible to interleave with the read (mirrors
/// `carry_dirty_flags_guarded`). The hook must not re-acquire the lock the
/// caller now holds — it would wait on itself.
fn restore_rebaseline(save: &Path, fault: Option<&dyn Fn()>) -> Result<()> {
    let _lock = integrity::lock(save)?;
    if let Some(f) = fault {
        f();
    }
    let mut im = integrity::load(save)?.unwrap_or_else(|| integrity::baseline(save));
    im.files = integrity::snapshot(save);
    im.baseline = Some(serde_norway::to_value(audit::current(save))?);
    integrity::store(save, &im)
}

// ------------------------------------------------------------------ access

/// Checkpoint directory inside a save (no validation).
pub fn checkpoint_dir(save: &Path, id: &str) -> PathBuf {
    save.join(DIR).join(id)
}

/// Validated checkpoint directory for `id` (refuses traversal, must exist).
pub fn resolve(save: &Path, id: &str) -> Result<PathBuf> {
    if bad_id(id) {
        bail!("检查点 id `{id}` 不合法");
    }
    let dir = checkpoint_dir(save, id);
    if !dir.is_dir() {
        bail!("检查点 {id} 不存在；`talkdnd checkpoint list` 看全部");
    }
    Ok(dir)
}

/// `manifest.yaml` of `id`; an error when it is missing or unparsable.
pub fn manifest(save: &Path, id: &str) -> Result<Manifest> {
    let p = checkpoint_dir(save, id).join(MANIFEST);
    if !p.is_file() {
        bail!("检查点 {id} 不存在（没有 {MANIFEST}）");
    }
    let text = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
    let m: Manifest =
        serde_norway::from_str(&text).with_context(|| format!("invalid {}", p.display()))?;
    for rel in m.files.keys() {
        if unsafe_rel(rel) {
            bail!("检查点 {id} 的清单里有不安全的路径：{rel}");
        }
    }
    Ok(m)
}

/// A manifest path must stay inside the save (no traversal, no absolute).
fn unsafe_rel(rel: &str) -> bool {
    rel.is_empty()
        || rel.starts_with('/')
        || rel.starts_with('\\')
        || rel.contains(':')
        || rel.split('/').any(|p| p == "..")
}

/// Every checkpoint, newest last; unusable ones are marked, never skipped.
pub fn entries(save: &Path) -> Vec<Entry> {
    checkpoint_ids(save)
        .into_iter()
        .map(|id| entry(save, &id))
        .collect()
}

/// Read-only checkpoint audit for `talkdnd check` (contract §3.4): one line
/// per checkpoint whose manifest is missing or damaged or whose copies fail
/// verification — the same `problem` that `list`/`show` display and
/// `restore` refuses on. Never fatal, never writes.
pub fn audit_checkpoints(save: &Path) -> Vec<String> {
    checkpoint_ids(save)
        .into_iter()
        .filter_map(|id| {
            let problem = entry(save, &id).problem?;
            Some(format!("检查点 {id} 不可用：{problem}"))
        })
        .collect()
}

/// The newest checkpoint (usable or not).
pub fn latest(save: &Path) -> Option<Entry> {
    checkpoint_ids(save).pop().map(|id| entry(save, &id))
}

/// The newest usable checkpoint (for `start`'s "较上次的变化").
pub fn latest_usable(save: &Path) -> Option<Entry> {
    checkpoint_ids(save)
        .into_iter()
        .rev()
        .map(|id| entry(save, &id))
        .find(|e| e.usable)
}

/// Manifest + verified copies for one checkpoint; never fails.
pub fn entry(save: &Path, id: &str) -> Entry {
    let dir = checkpoint_dir(save, id);
    let mut e = Entry {
        id: id.to_string(),
        ..Default::default()
    };
    let p = dir.join(MANIFEST);
    if !p.is_file() {
        e.problem = Some(format!("{MANIFEST} 缺失"));
        return e;
    }
    let Ok(text) = fs::read_to_string(&p) else {
        e.problem = Some(format!("{MANIFEST} 读不了"));
        return e;
    };
    let Ok(m) = serde_norway::from_str::<Manifest>(&text) else {
        e.problem = Some(format!("{MANIFEST} 解析失败（截断或损坏）"));
        return e;
    };
    e.created = m.created.clone();
    e.reason = m.reason.clone();
    e.schema = m.schema;
    e.log_file = m.log_file.clone();
    e.log_lines = m.log_lines;
    e.files = m.files.len();
    if m.version > CLOCK_VERSION {
        e.problem = Some(format!(
            "manifest version {} 不支持（本程序支持 {CLOCK_VERSION}）",
            m.version
        ));
        return e;
    }
    if (m.version == CLOCK_VERSION) != m.files.contains_key(campaign_time::FILE) {
        e.problem = Some("检查点的版本与世界时钟副本不一致".to_string());
        return e;
    }
    let mut bytes = 0u64;
    for (rel_path, want) in &m.files {
        if unsafe_rel(rel_path) {
            e.problem = Some(format!("清单里有不安全的路径：{rel_path}"));
            return e;
        }
        match fs::read(dir.join(rel_path)) {
            Ok(b) => {
                bytes += b.len() as u64;
                if hash(&b) != *want {
                    e.problem = Some(format!(
                        "文件 {rel_path} 的 sha256 与清单不符（副本被改动）"
                    ));
                    return e;
                }
            }
            Err(_) => {
                e.problem = Some(format!("文件 {rel_path} 缺失"));
                return e;
            }
        }
    }
    e.bytes = bytes;
    e.usable = true;
    e
}

fn timestamp_prefix(id: &str) -> Option<&str> {
    let bytes = id.as_bytes();
    if bytes.len() >= 15
        && bytes[..8].iter().all(u8::is_ascii_digit)
        && bytes[8] == b'-'
        && bytes[9..15].iter().all(u8::is_ascii_digit)
    {
        Some(&id[..15])
    } else {
        None
    }
}

fn manifest_seq(save: &Path, id: &str) -> Option<u64> {
    let p = checkpoint_dir(save, id).join(MANIFEST);
    let text = fs::read_to_string(p).ok()?;
    let m: Manifest = serde_norway::from_str(&text).ok()?;
    m.seq
}

fn next_seq(save: &Path) -> u64 {
    let Ok(rd) = fs::read_dir(save.join(DIR)) else {
        return 1;
    };
    let max_seq = rd
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| !bad_id(n))
        .filter_map(|id| manifest_seq(save, &id))
        .max()
        .unwrap_or(0);
    max_seq.saturating_add(1)
}

fn split_legacy_numeric_suffix(id: &str) -> (&str, u64) {
    let min_base = timestamp_prefix(id).map(|p| p.len()).unwrap_or(0);
    if let Some((base, tail)) = id.rsplit_once('-') {
        if base.len() >= min_base && !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(n) = tail.parse::<u64>() {
                return (base, n);
            }
        }
    }
    (id, 1)
}

#[derive(Eq, PartialEq, Ord, PartialOrd)]
enum CheckpointOrderKey {
    Legacy {
        missing_ts: bool,
        ts: String,
        base: String,
        num: u64,
        id: String,
    },
    Sequenced {
        seq: u64,
        ts: String,
        id: String,
    },
}

fn checkpoint_ids(save: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(save.join(DIR)) else {
        return Vec::new();
    };
    let mut v: Vec<(CheckpointOrderKey, String)> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| !bad_id(n))
        .map(|id| {
            let ts_opt = timestamp_prefix(&id).map(str::to_string);
            let key = match manifest_seq(save, &id) {
                Some(seq) => CheckpointOrderKey::Sequenced {
                    seq,
                    ts: ts_opt.unwrap_or_default(),
                    id: id.clone(),
                },
                None => {
                    let (base, num) = split_legacy_numeric_suffix(&id);
                    CheckpointOrderKey::Legacy {
                        missing_ts: ts_opt.is_none(),
                        ts: ts_opt.unwrap_or_default(),
                        base: base.to_string(),
                        num,
                        id: id.clone(),
                    }
                }
            };
            (key, id)
        })
        .collect();
    v.sort();
    v.into_iter().map(|(_, id)| id).collect()
}

fn bad_id(id: &str) -> bool {
    id.is_empty()
        || id == "."
        || id == ".."
        || id.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|', '\0'])
}

// ------------------------------------------------------------ covered files

/// The checkpoint copy set: relative path -> absolute path (sorted).
fn covered_files(save: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    for (name, directory) in COVERED_FILES
        .iter()
        .map(|n| (n, false))
        .chain(COVERED_DIRS.iter().map(|n| (n, true)))
    {
        let path = save.join(name);
        let meta = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            result => result.with_context(|| format!("检查 {}", path.display()))?,
        };
        if directory && meta.is_dir() {
            collect(&path, name, &mut out)?;
        } else if !directory && meta.is_file() {
            out.push((name.to_string(), path));
        } else {
            bail!("检查点文件类型不符：{}", path.display());
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn collect(dir: &Path, rel_base: &str, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("读取目录 {}", dir.display()))? {
        let entry = entry.with_context(|| format!("枚举目录 {}", dir.display()))?;
        let path = entry.path();
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("检查点文件名不是 UTF-8：{}", path.display()))?;
        let rel_path = format!("{rel_base}/{name}");
        let kind = entry
            .file_type()
            .with_context(|| format!("检查 {rel_path}"))?;
        if kind.is_dir() {
            collect(&path, &rel_path, out)?;
        } else if kind.is_file() {
            out.push((rel_path, path));
        } else {
            bail!("检查点不支持特殊文件：{rel_path}");
        }
    }
    Ok(())
}

fn covered_hashes(save: &Path) -> Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    for (rel_path, p) in covered_files(save)? {
        let bytes = fs::read(&p).with_context(|| format!("read {}", p.display()))?;
        files.insert(rel_path, hash(&bytes));
    }
    if campaign_time::WorldTime::load(save)?.clock.is_some() {
        let bytes = fs::read(save.join(campaign_time::FILE))?;
        files.insert(campaign_time::FILE.to_string(), hash(&bytes));
    }
    Ok(files)
}

/// `sha256:<hex>` over the file bytes.
pub fn hash(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

// ------------------------------------------------------------------ helpers

fn new_id_with_stamp(save: &Path, base: &str, reason: Option<&str>, seq: u64) -> String {
    let first = match reason.map(slug).filter(|s| !s.is_empty()) {
        Some(s) => format!("{base}-{s}"),
        None => base.to_string(),
    };
    let mut max_n = 0u64;
    let mut overflowed = false;
    if let Ok(rd) = fs::read_dir(save.join(DIR)) {
        let prefix = format!("{first}-");
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == first {
                max_n = max_n.max(1);
            } else if let Some(rest) = name.strip_prefix(&prefix) {
                if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                    match rest.parse::<u64>() {
                        Ok(n) => max_n = max_n.max(n),
                        Err(_) => overflowed = true,
                    }
                }
            }
        }
    }
    if !overflowed {
        if max_n == 0 && !checkpoint_dir(save, &first).exists() {
            return first;
        }
        let mut next = max_n.checked_add(1);
        while let Some(n) = next {
            let cand = format!("{first}-{n}");
            if !checkpoint_dir(save, &cand).exists() {
                return cand;
            }
            next = n.checked_add(1);
        }
    }
    let fallback = format!("{first}-s{seq}");
    if !checkpoint_dir(save, &fallback).exists() {
        return fallback;
    }
    let mut k = 2u64;
    loop {
        let cand = format!("{fallback}-{k}");
        if !checkpoint_dir(save, &cand).exists() {
            return cand;
        }
        k = k.saturating_add(1);
    }
}

/// ASCII lowercase letters/digits/hyphens digest of a reason (max 24 chars).
fn slug(reason: &str) -> String {
    let mut s = String::new();
    for c in reason.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.is_empty() && !s.ends_with('-') {
            s.push('-');
        }
    }
    let cut: String = s.trim_matches('-').chars().take(24).collect();
    cut.trim_matches('-').to_string()
}

fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

fn stamp_compact() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string()
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Remove staged temp files from index `from`; returns human-readable
/// leftovers (`path（error）`) so callers can report what could not be
/// cleaned instead of claiming the save is untouched.
fn remove_staged(root: &Path, staged: &[(PathBuf, PathBuf)], from: usize) -> Vec<String> {
    staged
        .iter()
        .skip(from)
        .filter_map(|(tmp, _)| {
            fs::remove_file(tmp)
                .err()
                .map(|e| format!("{}（{e}）", rel(root, tmp)))
        })
        .collect()
}

fn temp_sibling(dst: &Path) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut name = dst
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(format!(".tmp-{}-{nanos}", std::process::id()));
    dst.with_file_name(name)
}

/// Directory for this restore's whole-save backup. The unsuffixed name is
/// `{slot}-{stamp}-restore-{id}`. The stamp is one second, so a second
/// restore of the same checkpoint in the same second collides. `copy_tree`
/// only adds and overwrites; it does not delete entries already at `dest`.
/// Reusing a directory would therefore keep files from the earlier backup,
/// and a mirror rollback would put them back into the save. An existing or
/// partly written directory is skipped (`-2`, `-3`, …), the same
/// disambiguation checkpoint ids and migration backups use, and this
/// function returns only a directory it has just created empty.
fn allocate_restore_backup(parent: &Path, slot: &str, stamp: &str, id: &str) -> Result<PathBuf> {
    let base = format!("{slot}-{stamp}-restore-{id}");
    let mut n = 1u32;
    loop {
        let name = if n == 1 {
            base.clone()
        } else {
            format!("{base}-{n}")
        };
        let dest = parent.join(&name);
        match fs::create_dir(&dest) {
            Ok(()) => return Ok(dest),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                n += 1;
                if n > 10_000 {
                    bail!("备份目录 {base} 的数字后缀已用尽");
                }
            }
            Err(err) => {
                return Err(anyhow::Error::new(err))
                    .with_context(|| format!("create {}", dest.display()));
            }
        }
    }
}

/// Recursive copy (backups and rollback); skips the runtime control files
/// (see [`CONTROL_FILES`]) and cache/derived files (see [`CACHE_FILES`])
/// **at the save root only** — a nested file that merely shares one of those
/// names is user data — and `.cache` directories. Existing user backups
/// (`checkpoints/`) are user data and are copied. Refuses any other entry it
/// cannot reproduce (symlink, socket, …) instead of silently producing an
/// incomplete backup that a mirror rollback would later treat as the whole
/// pre-restore tree. Callers that need a faithful backup must pass a
/// destination this process just created empty: entries already under `dest`
/// are left in place.
fn copy_tree(src: &Path, dest: &Path) -> Result<()> {
    copy_tree_at(src, dest, true)
}

fn copy_tree_at(src: &Path, dest: &Path, at_root: bool) -> Result<()> {
    fs::create_dir_all(dest).with_context(|| format!("create {}", dest.display()))?;
    for entry in fs::read_dir(src).with_context(|| format!("read {}", src.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        if at_root && (is_control_file(&name) || is_cache_file(&name)) {
            continue;
        }
        let from = entry.path();
        let to = dest.join(&name);
        let ft = entry.file_type()?;
        if ft.is_dir() {
            if name == ".cache" {
                continue;
            }
            copy_tree_at(&from, &to, false)?;
        } else if ft.is_file() {
            fs::copy(&from, &to)
                .with_context(|| format!("copy {} to {}", from.display(), to.display()))?;
        } else {
            bail!(
                "无法复制 {}：不是普通文件或目录（符号链接和特殊文件无法纳入整份备份）",
                from.display()
            );
        }
    }
    Ok(())
}

/// The removing half of a mirror rollback: delete every entry under `dest`
/// that has no counterpart under `src`, so the tree matches `src` exactly
/// after `copy_tree(src, dest)`. The runtime control files (see
/// [`CONTROL_FILES`]) and cache/derived files (see [`CACHE_FILES`]) are
/// skipped **at the save root only** (a nested file with the same name is
/// user data) and `.cache` directories are deliberately outside the backup
/// scope; none of them is ever touched. Returns human-readable leftovers
/// (`path（error）`) for entries that could not be removed — the caller must
/// report them instead of claiming a verified rollback.
fn remove_extras(src: &Path, dest: &Path, root: &Path) -> Vec<String> {
    fn walk(src: &Path, dest: &Path, root: &Path, at_root: bool, out: &mut Vec<String>) {
        let Ok(rd) = fs::read_dir(dest) else {
            out.push(format!("{}（读不了）", rel(root, dest)));
            return;
        };
        // A per-entry iteration error means this walk cannot prove the tree
        // matches the backup: report it instead of dropping the entry and
        // letting the caller claim a verified rollback.
        let mut entries: Vec<std::fs::DirEntry> = Vec::new();
        for entry in rd {
            match entry {
                Ok(entry) => entries.push(entry),
                Err(err) => out.push(format!("{}（目录项读取失败：{err}）", rel(root, dest))),
            }
        }
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name();
            if (at_root && (is_control_file(&name) || is_cache_file(&name))) || name == ".cache" {
                continue;
            }
            let path = entry.path();
            let Ok(ft) = entry.file_type() else {
                out.push(format!("{}（类型读不了）", rel(root, &path)));
                continue;
            };
            let src_path = src.join(&name);
            if !src_path.exists() {
                let res = if ft.is_dir() {
                    fs::remove_dir_all(&path)
                } else {
                    fs::remove_file(&path)
                };
                if let Err(err) = res {
                    out.push(format!("{}（{err}）", rel(root, &path)));
                }
                continue;
            }
            if ft.is_dir() {
                walk(&src_path, &path, root, false, out);
            }
        }
    }
    let mut leftovers = Vec::new();
    walk(src, dest, root, true, &mut leftovers);
    leftovers
}

// --------------------------------------------------------------------- lock

/// Stable identity of the lock file, re-readable from the path after the fact.
/// Unix: device + inode. Windows: `creation_time` — the stable, re-readable
/// metadata identifier available in stable `std` (`volume_serial_number` and
/// `file_index` are still unstable, `windows_by_handle`). Size and write time
/// are deliberately not part of it: writing the PID into the fresh file
/// changes them, and they are not unique. `creation_time` alone is not unique
/// either: Windows file system tunneling restores it when a file is deleted
/// and re-created under the same name within 15 seconds, so `Drop` also
/// compares the bytes this acquire wrote (see `Lock::token_matches`).
#[cfg(unix)]
type FileIdentity = (u64, u64);
#[cfg(windows)]
type FileIdentity = u64;
#[cfg(not(any(unix, windows)))]
type FileIdentity = (u64, u64);

#[cfg(unix)]
fn identity(meta: &fs::Metadata) -> Option<FileIdentity> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

#[cfg(windows)]
fn identity(meta: &fs::Metadata) -> Option<FileIdentity> {
    use std::os::windows::fs::MetadataExt;
    // Known limit: a same-length rewrite of the lock file keeps
    // `creation_time`, so this cannot detect every replacement.
    Some(meta.creation_time())
}

#[cfg(not(any(unix, windows)))]
fn identity(_meta: &fs::Metadata) -> Option<FileIdentity> {
    None
}

/// Per-slot mutex for snapshot/restore. The file is created with
/// `create_new` and only removed on drop when the path still names the file
/// this handle created; an existing lock is never deleted or taken over.
/// A unique token for one successful acquire: PID, wall-clock nanoseconds, a
/// monotonic in-process counter and a randomly keyed hash. A bare PID is not
/// unique — the same process can acquire again after its file was replaced —
/// and Windows tunneling keeps `creation_time` across a delete-and-recreate,
/// so the bytes written into the lock file are the tie-breaker there.
fn instance_token() -> Vec<u8> {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    // `RandomState` is seeded from the OS, so the digest is not predictable
    // from the other fields.
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(nanos);
    hasher.write_u32(std::process::id());
    hasher.write_u64(seq);
    let random = hasher.finish();
    format!("{} {nanos} {seq} {random:016x}\n", std::process::id()).into_bytes()
}

#[derive(Debug)]
pub(crate) struct Lock {
    path: PathBuf,
    /// Held for the whole hold, so the identity belongs to the file this
    /// process created rather than to a path that may have been re-bound.
    file: Option<fs::File>,
    identity: FileIdentity,
    /// The exact bytes this acquire wrote into the fresh file (a per-acquire
    /// token, not just the PID). On Windows the delete-and-recreate tunneling
    /// window keeps `creation_time`, so the token is the tie-breaker; on Unix
    /// the identity is decisive.
    token: Vec<u8>,
}

impl Lock {
    fn acquire(save: &Path) -> Result<Lock> {
        // AC-1: on a protocol-enabled save, SAVE must already be held. This
        // is an in-process order guard, not a claim that `.talkdnd.lock` is
        // an OS lock or content protection (#264 / AC-4).
        if ::advancement_lock::has_protocol(save) && !::advancement_lock::is_save_lock_held(save) {
            bail!(
                "协议违规：在取得 SAVE 锁之前获取了 checkpoint .talkdnd.lock；总序必须是 SAVE → checkpoint → integrity。未写入任何目标文件"
            );
        }
        Self::acquire_with(
            save,
            |f| f.metadata().ok().as_ref().and_then(identity),
            |f, bytes| f.write_all(bytes),
        )
    }

    /// [`Lock::acquire`] with the identity read and the token write
    /// injectable, so both failure branches can be tested: a file's metadata
    /// read and a small write never fail in practice.
    fn acquire_with(
        save: &Path,
        read_identity: impl Fn(&fs::File) -> Option<FileIdentity>,
        write_token: impl Fn(&mut fs::File, &[u8]) -> std::io::Result<()>,
    ) -> Result<Lock> {
        let path = save.join(LOCK);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                let token = instance_token();
                if let Err(err) = write_token(&mut f, &token) {
                    // Never unlink by path here: by now the path may name a
                    // replacement file, and this acquire cannot prove
                    // otherwise. Leave the file for a human.
                    drop(f);
                    return Err(anyhow::Error::new(err).context(format!(
                        "无法写入锁文件 {}；本次操作已放弃，锁文件可能残留。请确认没有仍在运行的 checkpoint/恢复写者，再由人工检查并处理该锁文件",
                        path.display()
                    )));
                }
                let Some(identity) = read_identity(&f) else {
                    drop(f);
                    bail!(
                        "无法读取锁文件 {} 的身份标识；本次操作已放弃，锁文件可能残留。请确认没有仍在运行的 checkpoint/恢复写者，再由人工检查并处理该锁文件",
                        path.display()
                    );
                };
                Ok(Lock {
                    path,
                    file: Some(f),
                    identity,
                    token,
                })
            }
            // Never take over, however old the file is: a live snapshot or
            // restore may legitimately run for longer than any age heuristic,
            // and a crashed one needs a human to confirm no writer is alive.
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Err(
                combat_sim::playtest::classified_error(
                    combat_sim::playtest::Outcome::LockUnavailable,
                    format!(
                        "另一个 checkpoint 操作正在进行（锁 {} 已存在）；本工具不会删除、接管或改动已有锁文件。请先确认没有仍在运行的 checkpoint/恢复写者，再由人工检查并在确认安全后移除该锁文件",
                        path.display()
                    ),
                )
            ),
            Err(err) => Err(anyhow::Error::new(err))
                .with_context(|| format!("open lock {}", path.display())),
        }
    }

    /// Whether the path still names the file this handle created. On Unix
    /// `dev`+`ino` decides. On Windows `creation_time` can be tunneled across
    /// a delete-and-recreate, so the full per-acquire token must match too; a
    /// read failure counts as "not ours" (never delete on doubt). A copied
    /// token is not detectable, and a replacement between this check and the
    /// unlink is not either.
    fn token_matches(&self) -> bool {
        #[cfg(windows)]
        {
            fs::read(&self.path).is_ok_and(|bytes| bytes == self.token)
        }
        #[cfg(not(windows))]
        {
            let _ = &self.token;
            true
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // Only remove the file this handle created. If the path was deleted
        // and re-created (or replaced) while held, it belongs to someone else
        // and deleting it would let a third writer in.
        let same = fs::metadata(&self.path)
            .ok()
            .as_ref()
            .and_then(identity)
            .is_some_and(|current| current == self.identity)
            && self.token_matches();
        if !same {
            return;
        }
        // Close the handle before unlinking (conservative: Windows may allow
        // deleting an open file, so the OS is not the guard here). The
        // identity was just re-checked against the path; a replacement between
        // that check and the unlink is not detectable with portable APIs, so
        // the window is unavoidable, only smaller than before.
        drop(self.file.take());
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("talkdnd-cp-lock-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_held_lock_blocks_a_second_acquire_until_it_is_released() {
        let save = scratch("held");
        let held = Lock::acquire(&save).unwrap();
        let err = Lock::acquire(&save).unwrap_err();
        assert!(err.to_string().contains("锁"), "{err}");
        drop(held);
        assert!(!save.join(LOCK).exists());
        let again = Lock::acquire(&save).unwrap();
        drop(again);
        assert!(!save.join(LOCK).exists());
        let _ = fs::remove_dir_all(&save);
    }

    #[test]
    fn a_lock_with_an_old_mtime_is_not_taken_over() {
        let save = scratch("old-mtime");
        let path = save.join(LOCK);
        fs::write(&path, "12345\n").unwrap();
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        // Well past the old 600-second takeover window.
        file.set_modified(SystemTime::now() - Duration::from_secs(3_600))
            .unwrap();
        drop(file);
        let before = fs::read(&path).unwrap();
        let err = Lock::acquire(&save).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("锁"), "{msg}");
        assert!(
            msg.contains("人工"),
            "the refusal must send the operator to manual handling: {msg}"
        );
        assert_eq!(fs::read(&path).unwrap(), before, "the lock file changed");
        // Releasing by hand is the only way back in.
        fs::remove_file(&path).unwrap();
        let again = Lock::acquire(&save).unwrap();
        drop(again);
        let _ = fs::remove_dir_all(&save);
    }

    /// A lock file deleted and re-created while held belongs to the new
    /// writer; the old holder's `Drop` must leave it alone. The Windows
    /// equivalent is `drop_keeps_a_replacement_lock_file_on_windows`.
    #[cfg(unix)]
    #[test]
    fn drop_keeps_a_lock_file_that_was_replaced_after_acquire() {
        let save = scratch("replaced");
        let path = save.join(LOCK);
        let held = Lock::acquire(&save).unwrap();
        fs::remove_file(&path).unwrap();
        fs::write(&path, "someone else\n").unwrap();
        drop(held);
        assert!(path.exists(), "the old holder deleted the new lock file");
        assert_eq!(fs::read_to_string(&path).unwrap(), "someone else\n");
        let _ = fs::remove_dir_all(&save);
    }

    /// Every successful acquire must get its own token. A bare PID is not
    /// unique: the same process can acquire again after its file was replaced,
    /// and Windows tunneling keeps `creation_time` across that replacement, so
    /// the first holder's `Drop` would match identity *and* bytes and delete
    /// the second lock. The Windows-only same-process case is
    /// `a_second_acquire_in_the_same_process_keeps_its_lock`.
    #[test]
    fn every_acquire_gets_a_unique_token() {
        let save = scratch("token-unique");
        let path = save.join(LOCK);
        let first = Lock::acquire(&save).unwrap();
        let first_token = first.token.clone();
        // Replace the path so a second acquire can succeed (the same-process
        // re-acquire the Windows tunneling case is about).
        fs::remove_file(&path).unwrap();
        let second = Lock::acquire(&save).unwrap();
        assert_ne!(
            first_token, second.token,
            "two acquires in one process must not share a token"
        );
        drop(second);
        drop(first);
        let _ = fs::remove_dir_all(&save);
    }

    /// A failed token write must not unlink by path: the acquire leaves the
    /// file for a human, exactly like an unreadable identity.
    #[test]
    fn a_failed_token_write_leaves_the_file_for_manual_handling() {
        let save = scratch("write-fail");
        let err = Lock::acquire_with(
            &save,
            |f| f.metadata().ok().as_ref().and_then(identity),
            |_, _| {
                Err(std::io::Error::new(
                    std::io::ErrorKind::WriteZero,
                    "injected short write",
                ))
            },
        )
        .unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("人工"),
            "the failure must send the operator to manual handling: {msg}"
        );
        let path = save.join(LOCK);
        assert!(
            path.exists(),
            "the failed acquire must not unlink the lock file by path"
        );
        let _ = fs::remove_dir_all(&save);
    }

    /// Windows default sharing (`FILE_SHARE_DELETE`) allows unlinking an open
    /// file, so the old holder cannot rely on the OS refusing. It cannot rely
    /// on `creation_time` alone either: file system tunneling restores it when
    /// a file is deleted and re-created under the same name within 15 seconds,
    /// so `Drop` also compares the full instance token. NTFS on CI allows the
    /// unlink, so a refusal is a real failure here, not a skipped branch.
    #[cfg(windows)]
    #[test]
    fn drop_keeps_a_replacement_lock_file_on_windows() {
        let save = scratch("replaced-win");
        let path = save.join(LOCK);
        let held = Lock::acquire(&save).unwrap();
        fs::remove_file(&path).expect("NTFS must allow unlinking the held lock");
        fs::write(&path, "someone else\n").unwrap();
        drop(held);
        assert!(path.exists(), "the old holder deleted the new lock file");
        assert_eq!(fs::read_to_string(&path).unwrap(), "someone else\n");
        let _ = fs::remove_dir_all(&save);
    }

    /// The same process re-acquiring after a delete must keep its lock when
    /// the first holder drops: the token is per acquire, not the PID.
    #[cfg(windows)]
    #[test]
    fn a_second_acquire_in_the_same_process_keeps_its_lock() {
        let save = scratch("reacquire-win");
        let path = save.join(LOCK);
        let first = Lock::acquire(&save).unwrap();
        fs::remove_file(&path).expect("NTFS must allow unlinking the held lock");
        let second = Lock::acquire(&save).unwrap();
        let second_bytes = fs::read(&path).unwrap();
        drop(first);
        assert!(
            path.exists(),
            "the first holder deleted the second acquire's lock"
        );
        assert_eq!(
            fs::read(&path).unwrap(),
            second_bytes,
            "the second acquire's token changed"
        );
        drop(second);
        assert!(!path.exists(), "a released lock must be removed");
        let _ = fs::remove_dir_all(&save);
    }

    /// When the identity cannot be read, the acquire fails without unlinking
    /// the path: by then the path may already name a replacement file.
    #[test]
    fn an_unreadable_lock_identity_leaves_the_file_for_manual_handling() {
        let save = scratch("identity");
        let err = Lock::acquire_with(&save, |_| None, |f, bytes| f.write_all(bytes)).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("人工"),
            "the failure must send the operator to manual handling: {msg}"
        );
        let path = save.join(LOCK);
        assert!(
            path.exists(),
            "the failed acquire must not unlink the lock file by path"
        );
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains(&std::process::id().to_string()),
            "the file is the one this acquire created"
        );
        let _ = fs::remove_dir_all(&save);
    }

    #[test]
    fn acquiring_the_checkpoint_lock_before_save_on_a_protocol_save_is_a_violation() {
        let root = std::env::temp_dir().join(format!(
            "talkdnd-p1c-order-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&root);
        let save = root.join("Saves").join("slot");
        fs::create_dir_all(&save).unwrap();
        match crate::advancement_lock::init(
            &root,
            &save,
            &crate::advancement_lock::InitOptions::new(),
        ) {
            Ok(_) => {}
            Err(err)
                if err.kind() == crate::advancement_lock::ErrorKind::StatePublishedNotDurable => {}
            Err(err) => panic!("init protocol: {err}"),
        }
        let err = Lock::acquire(&save).unwrap_err();
        let text = err.to_string();
        assert!(text.contains("协议违规"), "{text}");
        assert!(text.contains("SAVE"), "{text}");
        assert!(text.contains("未写入任何目标文件"), "{text}");

        let save_lock = crate::advancement_lock::open(
            &root,
            &save,
            &crate::advancement_lock::OpenOptions::new(),
        )
        .unwrap();
        save_lock.check_ordinary_write().unwrap();
        let held = Lock::acquire(&save).unwrap();
        drop(held);
        drop(save_lock);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn snapshot_numeric_suffix_overflow_never_panics_or_overwrites() {
        let root = scratch("suffix-overflow");
        let save = root.join("Saves").join("slot");
        fs::create_dir_all(save.join("Sessions")).unwrap();
        fs::write(save.join("Sessions/s1.md"), "# Session 1\n").unwrap();
        fs::write(save.join("progress.yaml"), "version: 1\n").unwrap();
        let stamp = "20300601-120000";

        let seed_zero_id = format!("{stamp}-0");
        let seed_u32_max_id = format!("{stamp}-4294967295");
        let seed_zero_manifest = format!(
            "version: 1\nid: {seed_zero_id}\ncreated: \"2030-06-01 12:00\"\nreason: \"0\"\nschema: 10\nlog_file: s1.md\nlog_lines: 1\nfiles: {{}}\nseq: 1\n"
        );
        let seed_u32_max_manifest = format!(
            "version: 1\nid: {seed_u32_max_id}\ncreated: \"2030-06-01 12:00\"\nreason: \"4294967295\"\nschema: 10\nlog_file: s1.md\nlog_lines: 1\nfiles: {{}}\nseq: 2\n"
        );

        let zero_dir = checkpoint_dir(&save, &seed_zero_id);
        let u32_max_dir = checkpoint_dir(&save, &seed_u32_max_id);
        fs::create_dir_all(&zero_dir).unwrap();
        fs::create_dir_all(&u32_max_dir).unwrap();
        fs::write(zero_dir.join(MANIFEST), &seed_zero_manifest).unwrap();
        fs::write(u32_max_dir.join(MANIFEST), &seed_u32_max_manifest).unwrap();

        // No-reason snapshot in the same second must not panic on u32::MAX + 1 or overwrite -0.
        snapshot_inner(&root, &save, None, false, Some(stamp)).unwrap();

        let latest_after_u32 = latest(&save).unwrap();
        assert_eq!(latest_after_u32.id, format!("{stamp}-4294967296"));
        assert_eq!(
            fs::read_to_string(zero_dir.join(MANIFEST)).unwrap(),
            seed_zero_manifest,
            "-0 checkpoint manifest must remain untouched"
        );
        assert_eq!(
            fs::read_to_string(u32_max_dir.join(MANIFEST)).unwrap(),
            seed_u32_max_manifest,
            "-4294967295 checkpoint manifest must remain untouched"
        );

        // Pre-seed u64::MAX suffix in the same second and take another no-reason snapshot.
        let seed_u64_max_id = format!("{stamp}-{}", u64::MAX);
        let seed_u64_max_manifest = format!(
            "version: 1\nid: {seed_u64_max_id}\ncreated: \"2030-06-01 12:00\"\nreason: \"{}\"\nschema: 10\nlog_file: s1.md\nlog_lines: 1\nfiles: {{}}\nseq: 4\n",
            u64::MAX
        );
        let u64_max_dir = checkpoint_dir(&save, &seed_u64_max_id);
        fs::create_dir_all(&u64_max_dir).unwrap();
        fs::write(u64_max_dir.join(MANIFEST), &seed_u64_max_manifest).unwrap();

        snapshot_inner(&root, &save, None, false, Some(stamp)).unwrap();

        let latest_after_u64 = latest(&save).unwrap();
        assert_eq!(latest_after_u64.id, format!("{stamp}-s5"));
        assert_eq!(
            fs::read_to_string(u64_max_dir.join(MANIFEST)).unwrap(),
            seed_u64_max_manifest,
            "-u64::MAX checkpoint manifest must remain untouched"
        );
        assert_eq!(
            fs::read_to_string(zero_dir.join(MANIFEST)).unwrap(),
            seed_zero_manifest,
            "-0 checkpoint manifest must still remain untouched"
        );

        let _ = fs::remove_dir_all(&root);
    }
}
