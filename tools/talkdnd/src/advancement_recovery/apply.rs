use super::evidence::save_work_atomic;
use super::plan::{classify, read_rel, PlannedFile, RecoverKind, RecoveryPlan};
use super::{FileClass, RecoveryChoice, RecoveryRequest, WorkFile, WorkRecord};
use crate::advancement_backup_metadata::Inventory;
use crate::advancement_commit::{
    acquire_inner_integrity_lock, append_log_line, digest_bytes, read_or_empty,
    replace_file_atomically, replace_file_atomically_verified, sync_dir, Fault,
};
use crate::advancement_lock::{
    open, AdvancementLock, CompletionEvidence, ErrorKind, OpenOptions, State,
};
use anyhow::{anyhow, Result};
use std::fs;
use std::path::PathBuf;

pub(super) struct ApplyOutcome {
    pub(super) written: Vec<String>,
    pub(super) already_done: Vec<String>,
    pub(super) note: Option<String>,
}

pub(super) enum ApplyStop {
    Hook {
        message: String,
        written: Vec<String>,
        already_done: Vec<String>,
    },
    Failed {
        error: String,
        written: Vec<String>,
        already_done: Vec<String>,
        merge: bool,
    },
}

pub(super) fn apply_recovery(
    req: &RecoveryRequest<'_>,
    lock: &mut AdvancementLock,
    work: &mut WorkRecord,
    plan: &RecoveryPlan,
    choice: RecoveryChoice,
) -> std::result::Result<ApplyOutcome, ApplyStop> {
    let mut written = Vec::new();
    let mut already_done = Vec::new();

    for file in &plan.files {
        if file.kind == RecoverKind::Integrity {
            // Integrity is handled after replace + log files so a continue
            // can recompute it from the recovered tree.
            continue;
        }
        match apply_one(
            req,
            work,
            file,
            choice,
            &mut written,
            &mut already_done,
            plan.verified_metadata.as_ref(),
        ) {
            Ok(()) => {}
            Err(err) => return Err(err),
        }
    }

    match apply_integrity(
        req,
        work,
        plan,
        choice,
        &mut written,
        &mut already_done,
        plan.verified_metadata.as_ref(),
    ) {
        Ok(()) => {}
        Err(err) => return Err(err),
    }

    let terminal = match finish_terminal(lock, plan, work, choice) {
        Ok(note) => note,
        Err(err) => {
            return Err(ApplyStop::Failed {
                error: format!("{err}。文件已按选择处理，但终态写入失败；请人工检查"),
                written,
                already_done,
                merge: true,
            });
        }
    };

    let note = if !plan.scope_limited.is_empty() {
        Some(format!(
            "{}。范围限制：以下存档文件不在已注册恢复目标内，未覆盖、未静默忽略：{}",
            terminal.unwrap_or_else(|| "恢复完成".into()),
            plan.scope_limited.join(", ")
        ))
    } else {
        terminal
    };
    Ok(ApplyOutcome {
        written,
        already_done,
        note,
    })
}

fn apply_one(
    req: &RecoveryRequest<'_>,
    work: &mut WorkRecord,
    file: &PlannedFile,
    choice: RecoveryChoice,
    written: &mut Vec<String>,
    already_done: &mut Vec<String>,
    verified_metadata: Option<&Inventory>,
) -> std::result::Result<(), ApplyStop> {
    if work_file(work, &file.rel).is_some_and(|f| f.done) {
        already_done.push(file.rel.clone());
        return Ok(());
    }

    if choice == RecoveryChoice::RollbackToPreimage && file.remove_on_rollback {
        return remove_created_sidecar(req, work, file, written, already_done);
    }

    let desired = match choice {
        RecoveryChoice::RollbackToPreimage => file.preimage.as_slice(),
        RecoveryChoice::ContinueToTarget => file.target.as_slice(),
    };
    let already_matches = file.current == desired;

    if already_matches {
        // Record done without rewriting (AC-5). Still go through intent/done
        // in the work record so re-entry can see progress.
        if let Err(err) = record_work_intent(req, work, file, desired) {
            return Err(ApplyStop::Failed {
                error: format!("{err}"),
                written: written.clone(),
                already_done: already_done.clone(),
                merge: false,
            });
        }
        if let Some(hook) = req.hooks.after_intent {
            if let Err(msg) = hook(&file.rel, req.save_dir) {
                return Err(ApplyStop::Hook {
                    message: msg,
                    written: written.clone(),
                    already_done: already_done.clone(),
                });
            }
        }
        if let Err(err) = record_work_done(req, work, &file.rel) {
            return Err(ApplyStop::Failed {
                error: format!("{err}"),
                written: written.clone(),
                already_done: already_done.clone(),
                merge: false,
            });
        }
        already_done.push(file.rel.clone());
        if let Some(hook) = req.hooks.after_done {
            if let Err(msg) = hook(&file.rel, req.save_dir) {
                return Err(ApplyStop::Hook {
                    message: msg,
                    written: written.clone(),
                    already_done: already_done.clone(),
                });
            }
        }
        return Ok(());
    }

    // Current must be the other side (preimage or target). Conflicts were
    // already rejected in the plan.
    if let Err(err) = record_work_intent(req, work, file, desired) {
        return Err(ApplyStop::Failed {
            error: format!("{err}"),
            written: written.clone(),
            already_done: already_done.clone(),
            merge: false,
        });
    }
    if let Some(hook) = req.hooks.after_intent {
        if let Err(msg) = hook(&file.rel, req.save_dir) {
            return Err(ApplyStop::Hook {
                message: msg,
                written: written.clone(),
                already_done: already_done.clone(),
            });
        }
    }

    let dest = req
        .save_dir
        .join(file.rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    let live = read_or_empty(&dest).unwrap_or_default();
    if live != file.current {
        return Err(ApplyStop::Failed {
            error: format!(
                "恢复复核不符：{} 在 intent 之后已变化，停止且不覆盖，要求人工合并",
                file.rel
            ),
            written: written.clone(),
            already_done: already_done.clone(),
            merge: true,
        });
    }

    let write_err = match file.kind {
        RecoverKind::Log
            if choice == RecoveryChoice::ContinueToTarget
                && live == file.preimage
                && desired.starts_with(&live) =>
        {
            append_log_line(&dest, &desired[live.len()..], None::<Fault>).err()
        }
        _ => match verified_metadata {
            Some(inventory) => {
                replace_file_atomically_verified(&dest, desired, None, inventory, &file.rel).err()
            }
            None => replace_file_atomically(&dest, desired, None).err(),
        },
    };
    if let Some(err) = write_err {
        return Err(ApplyStop::Failed {
            error: format!("恢复写入 {} 失败：{err}。停止，不自动重试", file.rel),
            written: written.clone(),
            already_done: already_done.clone(),
            merge: true,
        });
    }

    if let Err(err) = record_work_done(req, work, &file.rel) {
        return Err(ApplyStop::Failed {
            error: format!("{err}"),
            written: written.clone(),
            already_done: already_done.clone(),
            merge: true,
        });
    }
    written.push(file.rel.clone());
    if let Some(hook) = req.hooks.after_done {
        if let Err(msg) = hook(&file.rel, req.save_dir) {
            return Err(ApplyStop::Hook {
                message: msg,
                written: written.clone(),
                already_done: already_done.clone(),
            });
        }
    }
    Ok(())
}

/// Roll back a sidecar the interrupted operation created: the verified
/// backup has no such path, so restore absence (delete the file) rather than
/// writing an empty file. Only reached for a present regular file whose live
/// bytes still equal the operation's recorded target; every mismatch stops
/// without deleting anything.
fn remove_created_sidecar(
    req: &RecoveryRequest<'_>,
    work: &mut WorkRecord,
    file: &PlannedFile,
    written: &mut Vec<String>,
    already_done: &mut Vec<String>,
) -> std::result::Result<(), ApplyStop> {
    let dest = req
        .save_dir
        .join(file.rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    let fail = |error: String, merge: bool| ApplyStop::Failed {
        error,
        written: written.clone(),
        already_done: already_done.clone(),
        merge,
    };

    match fs::symlink_metadata(&dest) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            // Absence is the desired rollback state; record progress again
            // (idempotent re-entry) without recreating the file.
            if let Err(err) = record_work_intent(req, work, file, &file.preimage) {
                return Err(fail(format!("{err}"), false));
            }
            if let Some(hook) = req.hooks.after_intent {
                if let Err(msg) = hook(&file.rel, req.save_dir) {
                    return Err(ApplyStop::Hook {
                        message: msg,
                        written: written.clone(),
                        already_done: already_done.clone(),
                    });
                }
            }
            if let Err(err) = record_work_done(req, work, &file.rel) {
                return Err(fail(format!("{err}"), false));
            }
            already_done.push(file.rel.clone());
            if let Some(hook) = req.hooks.after_done {
                if let Err(msg) = hook(&file.rel, req.save_dir) {
                    return Err(ApplyStop::Hook {
                        message: msg,
                        written: written.clone(),
                        already_done: already_done.clone(),
                    });
                }
            }
            return Ok(());
        }
        Err(err) => {
            return Err(fail(
                format!("恢复复核 {} 失败：{err}。停止且不删除", file.rel),
                true,
            ))
        }
    }

    // Persist the intent first, then let the after-intent hook run. The
    // type and byte checks are deliberately last: the hook (or anything
    // else) may replace the entry after the plan was made, and only a file
    // that still is the same regular target may be deleted.
    if let Err(err) = record_work_intent(req, work, file, &file.preimage) {
        return Err(fail(format!("{err}"), false));
    }
    if let Some(hook) = req.hooks.after_intent {
        if let Err(msg) = hook(&file.rel, req.save_dir) {
            return Err(ApplyStop::Hook {
                message: msg,
                written: written.clone(),
                already_done: already_done.clone(),
            });
        }
    }

    let meta = match fs::symlink_metadata(&dest) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            // Someone else restored absence; that is the rollback result, so
            // record it without recreating the file.
            if let Err(err) = record_work_done(req, work, &file.rel) {
                return Err(fail(format!("{err}"), false));
            }
            already_done.push(file.rel.clone());
            if let Some(hook) = req.hooks.after_done {
                if let Err(msg) = hook(&file.rel, req.save_dir) {
                    return Err(ApplyStop::Hook {
                        message: msg,
                        written: written.clone(),
                        already_done: already_done.clone(),
                    });
                }
            }
            return Ok(());
        }
        Err(err) => {
            return Err(fail(
                format!("恢复复核 {} 失败：{err}。停止且不删除", file.rel),
                true,
            ))
        }
    };
    if !meta.file_type().is_file() {
        return Err(fail(
            format!(
                "恢复复核不符：{} 不再是普通文件，拒绝删除，要求人工合并",
                file.rel
            ),
            true,
        ));
    }
    let live = match fs::read(&dest) {
        Ok(bytes) => bytes,
        Err(err) => {
            return Err(fail(
                format!("恢复复核读取 {} 失败：{err}。停止且不删除", file.rel),
                true,
            ))
        }
    };
    if live != file.target {
        return Err(fail(
            format!(
                "恢复复核不符：{} 在意图之后已变化，停止且不删除，要求人工合并",
                file.rel
            ),
            true,
        ));
    }
    if let Err(err) = fs::remove_file(&dest) {
        return Err(fail(
            format!("删除 {} 失败：{err}。停止，不自动重试", file.rel),
            true,
        ));
    }
    // Only the sidecar itself is removed; no sibling or directory cleanup.
    if let Some(parent) = dest.parent() {
        if let Err(err) = sync_dir(parent) {
            return Err(fail(format!("同步 {} 所在目录失败：{err}", file.rel), true));
        }
    }
    if let Err(err) = record_work_done(req, work, &file.rel) {
        return Err(fail(format!("{err}"), true));
    }
    written.push(file.rel.clone());
    if let Some(hook) = req.hooks.after_done {
        if let Err(msg) = hook(&file.rel, req.save_dir) {
            return Err(ApplyStop::Hook {
                message: msg,
                written: written.clone(),
                already_done: already_done.clone(),
            });
        }
    }
    Ok(())
}

fn apply_integrity(
    req: &RecoveryRequest<'_>,
    work: &mut WorkRecord,
    plan: &RecoveryPlan,
    choice: RecoveryChoice,
    written: &mut Vec<String>,
    already_done: &mut Vec<String>,
    verified_metadata: Option<&Inventory>,
) -> std::result::Result<(), ApplyStop> {
    let Some(file) = plan.files.iter().find(|f| f.kind == RecoverKind::Integrity) else {
        return Ok(());
    };
    if work_file(work, &file.rel).is_some_and(|entry| entry.done) {
        already_done.push(file.rel.clone());
        return Ok(());
    }
    let stop = |error: String| ApplyStop::Failed {
        error,
        written: written.clone(),
        already_done: already_done.clone(),
        merge: true,
    };
    let _held = acquire_inner_integrity_lock(req.save_dir, &req.inner_lock)
        .map_err(|err| stop(format!("{err}。完整性更新停止")))?;
    let current = read_rel(req.save_dir, &file.rel).map_err(|err| stop(format!("{err}")))?;
    if current != file.current {
        return Err(stop(
            "integrity.yaml 在恢复计划生成后已变化，停止且不覆盖，要求人工合并".into(),
        ));
    }
    let mut file = PlannedFile {
        rel: file.rel.clone(),
        kind: file.kind,
        current,
        preimage: file.preimage.clone(),
        target: file.target.clone(),
        class: file.class,
        remove_on_rollback: file.remove_on_rollback,
    };
    if choice == RecoveryChoice::ContinueToTarget {
        file.target = compute_integrity_target(req, work).map_err(|err| stop(format!("{err}")))?;
        file.class = classify(
            RecoverKind::Integrity,
            &file.current,
            &file.preimage,
            &file.target,
            true,
        );
        if matches!(file.class, FileClass::Neither | FileClass::LaterLogAppends) {
            return Err(stop(
                "integrity.yaml 的当前内容既非前像也非继续目标，要求人工合并，未覆盖".into(),
            ));
        }
    }
    apply_one(
        req,
        work,
        &file,
        choice,
        written,
        already_done,
        verified_metadata,
    )
}

fn compute_integrity_target(req: &RecoveryRequest<'_>, work: &WorkRecord) -> Result<Vec<u8>> {
    let backup = work
        .backup_dir
        .as_ref()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("继续到目标需要原备份以计算完整性前像"))?;
    // `before` is the original preimage tree (the D backup), same as
    // ADV-P1-4's snapshot taken before publish. `now` is the live tree
    // after replace and log files have been recovered. Dirty / accepted
    // marks on the live manifest are preserved.
    let snapshot_before = combat_sim::integrity::snapshot(&backup);
    let now = combat_sim::integrity::snapshot(req.save_dir);
    let planned = combat_sim::integrity::planned_after_write(req.save_dir, &snapshot_before, &now)?;
    combat_sim::integrity::render(&planned).map_err(|e| anyhow!("{e}"))
}

fn finish_terminal(
    lock: &mut AdvancementLock,
    plan: &RecoveryPlan,
    work: &WorkRecord,
    choice: RecoveryChoice,
) -> Result<Option<String>> {
    let all_done = work.files.iter().all(|f| f.done)
        || plan
            .files
            .iter()
            .all(|f| work_file(work, &f.rel).is_some_and(|w| w.done));
    if !all_done {
        return Ok(Some(
            "恢复尚未对全部注册目标记为 done；不写 complete，不自动续跑".into(),
        ));
    }
    match choice {
        RecoveryChoice::RollbackToPreimage => {
            lock.finish_recovered_rollback(&format!(
                "显式恢复 {}：已回滚到前像（原操作 {}）",
                work.recovery_id, work.original_operation_id
            ))
            .map_err(|e| anyhow!("{e}"))?;
            Ok(Some(
                "显式恢复完成：已回滚到前像。#264 未解决前不声称恢复安全".into(),
            ))
        }
        RecoveryChoice::ContinueToTarget => {
            lock.finish_recovered_complete(&CompletionEvidence {
                candidate_matches: true,
                logs_recorded: true,
                integrity_recorded: true,
            })
            .map_err(|e| anyhow!("{e}"))?;
            Ok(Some(
                "显式恢复完成：已继续到目标。#264 未解决前不声称恢复安全".into(),
            ))
        }
    }
}

fn record_work_intent(
    req: &RecoveryRequest<'_>,
    work: &mut WorkRecord,
    file: &PlannedFile,
    desired: &[u8],
) -> Result<()> {
    let entry = work_file_mut(work, &file.rel);
    entry.intent = true;
    entry.before_digest = Some(digest_bytes(&file.current));
    entry.after_digest = Some(digest_bytes(desired));
    save_work_atomic(req, work)
}

fn record_work_done(req: &RecoveryRequest<'_>, work: &mut WorkRecord, rel: &str) -> Result<()> {
    let entry = work_file_mut(work, rel);
    entry.done = true;
    save_work_atomic(req, work)
}

pub(super) fn work_file<'a>(work: &'a WorkRecord, rel: &str) -> Option<&'a WorkFile> {
    work.files.iter().find(|f| f.path == rel)
}

fn work_file_mut<'a>(work: &'a mut WorkRecord, rel: &str) -> &'a mut WorkFile {
    if let Some(index) = work.files.iter().position(|f| f.path == rel) {
        return &mut work.files[index];
    }
    work.files.push(WorkFile {
        path: rel.to_string(),
        intent: false,
        done: false,
        before_digest: None,
        after_digest: None,
    });
    work.files.last_mut().expect("just pushed")
}

// ---------------------------------------------------------------- lock / report ----

pub(super) fn open_held(req: &RecoveryRequest<'_>) -> Result<AdvancementLock> {
    let mut opts = OpenOptions::new();
    opts.acquire = crate::advancement_lock::AcquireOptions {
        timeout: std::time::Duration::from_secs(5),
        retry: std::time::Duration::from_millis(20),
    };
    open(req.root, req.save_dir, &opts).map_err(|err| {
        anyhow!(
            "{} ({})",
            err,
            match err.kind() {
                ErrorKind::IdentityMismatch => "身份不符",
                ErrorKind::PathReplaced => "路径被替换",
                ErrorKind::CorruptState => "state 损坏或身份不明",
                _ => err.kind().as_str(),
            }
        )
    })
}

pub(super) fn maybe_mark_in_doubt(lock: &mut AdvancementLock, reason: &str) -> Result<()> {
    match lock.state().state {
        State::Active => lock.finish_in_doubt(reason).map_err(|e| anyhow!("{e}")),
        State::InDoubt => Ok(()),
        _ => Ok(()),
    }
}
