use super::{FileClass, RecoveryRequest};
use crate::advancement_backup_metadata::Inventory;
use crate::advancement_commit::{
    digest_bytes, is_root_excluded, list_dir_files, log_contains_marker, op_marker, posix_rel,
    read_or_empty, registered_replace_targets,
};
use crate::advancement_lock;
use anyhow::{anyhow, bail, Context, Result};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) struct PlannedFile {
    pub(super) rel: String,
    pub(super) kind: RecoverKind,
    pub(super) current: Vec<u8>,
    pub(super) preimage: Vec<u8>,
    pub(super) target: Vec<u8>,
    pub(super) class: FileClass,
    /// True only when rollback must delete this path instead of writing empty
    /// bytes. Presence comes from the verified backup, not from bytes: a
    /// missing preimage and an existing empty file are different things.
    pub(super) remove_on_rollback: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RecoverKind {
    Replace,
    Log,
    Integrity,
}

pub(super) struct RecoveryPlan {
    pub(super) files: Vec<PlannedFile>,
    pub(super) scope_limited: Vec<String>,
    pub(super) conflicts: Vec<String>,
    /// The verified ext4 inventory from the original backup, when that
    /// operation captured one. Recovery applies it through the same staged
    /// temp file + verify-before-rename path as the original publish.
    pub(super) verified_metadata: Option<Inventory>,
}

pub(super) fn recovery_plan(
    req: &RecoveryRequest<'_>,
    leftover: &advancement_lock::StateRecord,
    backup: Option<&Path>,
    candidate: Option<&Path>,
) -> Result<RecoveryPlan> {
    let backup = backup.ok_or_else(|| anyhow!("缺少原操作备份位置，无法取得前像，停止"))?;
    // An ext4-inventory-backed operation restores its verified metadata with
    // the bytes. An older backup has no such inventory and keeps the legacy
    // replace semantics exactly as before. The verified call decodes the
    // manifest once; its result is the inventory used below, so there is no
    // second, unverified read.
    let verified_metadata = crate::advancement_commit::verify_recovery_backup(
        backup,
        req.save_dir,
        &leftover.operation_id,
    )
    .map_err(|err| anyhow!("重新验收原操作备份 {}：{err:#}", backup.display()))?;

    // Registered replace targets are defined from the candidate if present,
    // otherwise from the backup (rollback still has to cover every registered
    // publish target, including synthetic extras).
    let source = candidate.filter(|p| p.is_dir()).unwrap_or(backup);
    let mut replace = registered_replace_targets(source, &req.extra_targets)?;
    // Also include registered extras that exist only on the live save / backup
    // so a missing candidate copy cannot silently drop them from comparison.
    for rel in &req.extra_targets {
        if rel.contains('\\') || rel.is_empty() {
            bail!("扩展目标路径必须是 POSIX 相对路径：{rel}");
        }
        if !replace.iter().any(|t| t == rel) {
            replace.push(rel.clone());
        }
    }

    let mut files = Vec::new();
    for rel in replace {
        files.push(plan_file(
            req.save_dir,
            backup,
            candidate,
            leftover,
            &rel,
            RecoverKind::Replace,
        )?);
    }
    for rel in registered_log_targets(req.save_dir, backup, candidate)? {
        files.push(plan_file(
            req.save_dir,
            backup,
            candidate,
            leftover,
            &rel,
            RecoverKind::Log,
        )?);
    }
    files.push(plan_file(
        req.save_dir,
        backup,
        candidate,
        leftover,
        "integrity.yaml",
        RecoverKind::Integrity,
    )?);

    let registered: Vec<String> = files.iter().map(|f| f.rel.clone()).collect();
    let scope_limited = unregistered_user_files(req.save_dir, &registered)?;

    let mut conflicts = Vec::new();
    for f in &files {
        match f.class {
            FileClass::Neither => {
                conflicts.push(format!("{} 的当前内容既非前像也非目标，不自动覆盖", f.rel))
            }
            FileClass::LaterLogAppends => conflicts.push(format!(
                "{} 已有后续日志追加，不删除后续日志，不自动覆盖",
                f.rel
            )),
            FileClass::MissingEvidence => {
                conflicts.push(format!("{} 缺少前像或目标证据，无法判定", f.rel))
            }
            FileClass::MatchesPreimage | FileClass::MatchesTarget | FileClass::MatchesBoth => {}
        }
    }
    if !scope_limited.is_empty() {
        // Report, do not silently ignore; not a conflict by itself.
    }
    Ok(RecoveryPlan {
        files,
        scope_limited,
        conflicts,
        verified_metadata,
    })
}

fn plan_file(
    save: &Path,
    backup: &Path,
    candidate: Option<&Path>,
    leftover: &advancement_lock::StateRecord,
    rel: &str,
    kind: RecoverKind,
) -> Result<PlannedFile> {
    let (current, current_present, current_regular) = read_rel_presence(save, rel)?;
    let preimage = read_rel(backup, rel)?;
    let preimage_present = path_exists(backup, rel)?;
    let target = match kind {
        RecoverKind::Log => log_target(&preimage, &leftover.operation_id, &current),
        RecoverKind::Integrity | RecoverKind::Replace => match candidate {
            Some(dir) => read_rel(dir, rel)?,
            None => Vec::new(),
        },
    };
    let target_present = match (kind, candidate) {
        (RecoverKind::Replace, Some(dir)) => path_is_regular_file(dir, rel)?,
        _ => false,
    };
    let mut class = classify(kind, &current, &preimage, &target, candidate.is_some());
    let sidecar = kind == RecoverKind::Replace && is_advancement_sidecar(rel);
    let remove_on_rollback = sidecar
        && !preimage_present
        && target_present
        && !target.is_empty()
        && current_present
        && current_regular
        && current == target
        && operation_created_target(leftover, rel, &preimage, &target);
    if sidecar && !preimage_present && current_present && !remove_on_rollback {
        // Bytes alone cannot tell "was absent" from "was empty": the verified
        // backup says this sidecar had no preimage, so an existing file is
        // unproven until every removal-proof gate above passes. Writing the
        // empty preimage over it would overwrite bytes the operation cannot
        // be shown to have created, so this is a conflict, not MatchesTarget.
        class = FileClass::Neither;
    }
    Ok(PlannedFile {
        rel: rel.to_string(),
        kind,
        current,
        preimage,
        target,
        class,
        remove_on_rollback,
    })
}

/// A strictly recognized advancement sidecar: `advancement/<id>.yaml`, one
/// normal path component, no nested directories or backslashes.
fn is_advancement_sidecar(rel: &str) -> bool {
    let Some(name) = rel.strip_prefix("advancement/") else {
        return false;
    };
    name.len() > ".yaml".len()
        && name.ends_with(".yaml")
        && !name.contains('/')
        && !name.contains('\\')
        && name != ".yaml"
}

/// Presence of the preimage path, whatever its type: absence must be a real
/// `NotFound`, never the result of treating a non-regular entry as missing.
fn path_exists(root: &Path, rel: &str) -> Result<bool> {
    let path = root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    match fs::symlink_metadata(&path) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err).with_context(|| format!("stat {}", path.display())),
    }
}

fn path_is_regular_file(root: &Path, rel: &str) -> Result<bool> {
    let path = root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    match fs::symlink_metadata(&path) {
        Ok(meta) => Ok(meta.file_type().is_file()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err).with_context(|| format!("stat {}", path.display())),
    }
}

fn read_rel_presence(root: &Path, rel: &str) -> Result<(Vec<u8>, bool, bool)> {
    let path = root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_file() => Ok((
            fs::read(&path).with_context(|| format!("read {}", path.display()))?,
            true,
            true,
        )),
        Ok(_) => Ok((Vec::new(), true, false)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok((Vec::new(), false, false)),
        Err(err) => Err(err).with_context(|| format!("stat {}", path.display())),
    }
}

/// The original operation's own state must prove it wrote this exact target
/// over this exact preimage before rollback may un-create the path.
fn operation_created_target(
    leftover: &advancement_lock::StateRecord,
    rel: &str,
    preimage: &[u8],
    target: &[u8],
) -> bool {
    let before = digest_bytes(preimage);
    let after = digest_bytes(target);
    if leftover.pending.iter().any(|pending| pending.path == rel) {
        return false;
    }
    leftover.published.iter().any(|entry| {
        entry.path == rel && entry.done && entry.before == before && entry.after == after
    })
}

fn log_target(preimage: &[u8], operation_id: &str, current: &[u8]) -> Vec<u8> {
    let marker = op_marker(operation_id);
    if log_contains_marker(preimage, &marker) {
        return preimage.to_vec();
    }
    // If the live file already has exactly preimage + the original marker
    // (the intended target), use that. Otherwise the intended target is
    // preimage plus one marker line.
    let mut target = preimage.to_vec();
    if !target.is_empty() && !target.ends_with(b"\n") {
        // Tail anomaly is classified later; do not invent a clean target.
        return current.to_vec();
    }
    target.extend_from_slice(format!("{marker} advancement applied\n").as_bytes());
    target
}

pub(super) fn classify(
    kind: RecoverKind,
    current: &[u8],
    preimage: &[u8],
    target: &[u8],
    have_candidate: bool,
) -> FileClass {
    if kind == RecoverKind::Replace && !have_candidate && current != preimage {
        // Rollback can still proceed when current == preimage; otherwise we
        // cannot name a target and must not guess.
        if current == preimage {
            return FileClass::MatchesPreimage;
        }
        return FileClass::MissingEvidence;
    }
    if kind == RecoverKind::Integrity && !have_candidate && current != preimage {
        if current == preimage {
            return FileClass::MatchesPreimage;
        }
        return FileClass::MissingEvidence;
    }
    if current == preimage && current == target {
        return FileClass::MatchesBoth;
    }
    if current == preimage {
        return FileClass::MatchesPreimage;
    }
    if current == target {
        return FileClass::MatchesTarget;
    }
    if kind == RecoverKind::Log
        && (current.starts_with(preimage) || current.starts_with(target))
        && current.len() > preimage.len()
        && current.len() > target.len()
    {
        return FileClass::LaterLogAppends;
    }
    if kind == RecoverKind::Log && !current.is_empty() && !current.ends_with(b"\n") {
        // Same rule as publish: a trailing-log anomaly cannot prove whether
        // the operation was appended. Do not replay or truncate.
        return FileClass::LaterLogAppends;
    }
    FileClass::Neither
}

fn registered_log_targets(
    save: &Path,
    backup: &Path,
    candidate: Option<&Path>,
) -> Result<Vec<String>> {
    let mut logs = vec!["rolls.log".to_string()];
    let mut seen = logs.clone();
    for root in [Some(save), Some(backup), candidate] {
        let Some(root) = root else { continue };
        for rel in list_dir_files(root, "Sessions", "md")? {
            if !seen.iter().any(|t| t == &rel) {
                seen.push(rel.clone());
                logs.push(rel);
            }
        }
    }
    Ok(logs)
}

fn unregistered_user_files(save: &Path, registered: &[String]) -> Result<Vec<String>> {
    let mut all = BTreeMap::new();
    collect_user_paths(save, save, true, &mut all)?;
    let mut extra = Vec::new();
    for path in all.keys() {
        if !registered.iter().any(|r| r == path) {
            extra.push(path.clone());
        }
    }
    extra.sort();
    Ok(extra)
}

fn collect_user_paths(
    dir: &Path,
    root: &Path,
    at_root: bool,
    out: &mut BTreeMap<String, ()>,
) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if at_root && is_root_excluded(&name) {
            continue;
        }
        if at_root {
            if let Some(text) = name.to_str() {
                if text == "_backups" {
                    continue;
                }
            }
        }
        let path = entry.path();
        let ft = entry.file_type()?;
        if ft.is_dir() {
            collect_user_paths(&path, root, false, out)?;
        } else if ft.is_file() {
            out.insert(posix_rel(root, &path)?, ());
        }
    }
    Ok(())
}

pub(super) fn read_rel(root: &Path, rel: &str) -> Result<Vec<u8>> {
    read_or_empty(&root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR)))
}

pub(super) fn locations(
    leftover: &advancement_lock::StateRecord,
) -> (Option<PathBuf>, Option<PathBuf>) {
    (
        leftover.backup_dir.as_ref().map(PathBuf::from),
        leftover.candidate_dir.as_ref().map(PathBuf::from),
    )
}
