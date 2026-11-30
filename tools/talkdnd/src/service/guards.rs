//! SAVE write protection for the public `start` entry.
//!
//! `talkdnd:start` is an adopted writer: the registry requires it to hold the
//! SAVE lock before it writes user data (`save-meta.yaml`, `sheets/*.yaml`,
//! `combat/campaign.yaml`, `digest.md`, `.cache/`, session logs). The CLI
//! preflight used to take that lock and then call into the digest; the public
//! service entry now takes it itself, with the same order and the same
//! refusals:
//!
//! 1. transition gate (`check_save` / `check_target`) on the save and on the
//!    session log start may touch;
//! 2. SAVE lock for every protocol-enabled save among those targets, proving
//!    it is writable for an ordinary (non-commit) writer.
//!
//! A refusal is a typed error raised before the first target write. The CLI
//! routes `start` here before its own preflight, so the lock is never taken
//! twice.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use ::advancement_lock as gate;

use super::DomainError;

/// Writer-registry entry for the digest command.
const ENTRY: &str = "talkdnd:start";

/// Held SAVE locks for one digest. Dropped when the digest finished.
pub(crate) struct StartGuards {
    _save_locks: Vec<gate::AdvancementLock>,
}

impl StartGuards {
    /// Whether at least one SAVE lock is held (adds the "may have written"
    /// context to a failure).
    pub fn holds_save_lock(&self) -> bool {
        !self._save_locks.is_empty()
    }
}

/// Acquire the start protections, or return a typed refusal before any write.
pub(crate) fn acquire_start(root: &Path, save: &Path) -> Result<StartGuards, DomainError> {
    // 1. Transition gate: the selected save and the session log start appends.
    gate::check_save(Some(save), ENTRY).map_err(|error| DomainError::GateRefused {
        detail: error.to_string(),
    })?;
    let targets = start_targets(save);
    for target in &targets {
        gate::check_target(target, ENTRY).map_err(|error| DomainError::GateRefused {
            detail: error.to_string(),
        })?;
    }

    // 2. SAVE lock(s) in the same stable path order the CLI used. The save
    //    itself goes in un-canonicalised first, like the CLI preflight, so the
    //    repository-root check sees the same path form.
    let mut dirs = Vec::new();
    if gate::has_protocol(save) {
        dirs.push(save.to_path_buf());
    }
    for target in &targets {
        match gate::enclosing_protocol_dir(target) {
            Ok(Some(dir)) => dirs.push(dir),
            Ok(None) => {}
            Err(error) => {
                return Err(DomainError::SaveLockUnavailable {
                    detail: format!("{error:#}"),
                    lock_timeout: false,
                })
            }
        }
    }
    let mut unique = Vec::new();
    let mut seen = BTreeSet::new();
    for dir in dirs {
        let key = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if seen.insert(key) {
            unique.push(dir);
        }
    }
    unique.sort();
    let mut locks = Vec::with_capacity(unique.len());
    for dir in unique {
        locks.push(hold_ordinary_save_lock(root, &dir, ENTRY)?);
    }
    Ok(StartGuards { _save_locks: locks })
}

/// Every path `start` could write, matching the registry row plus the session
/// log rule: the save folder covers `save-meta.yaml`, sheets, the campaign,
/// `digest.md` and `.cache/`; the latest session log may be appended.
fn start_targets(save: &Path) -> Vec<PathBuf> {
    let mut targets = vec![save.to_path_buf()];
    if let Some(log) = crate::save::latest_log(save) {
        targets.push(log);
    }
    targets
}

/// Take the SAVE lock for one save and prove it is writable for an ordinary
/// (non-commit) writer.
pub(crate) fn hold_ordinary_save_lock(
    root: &Path,
    save_dir: &Path,
    entry: &'static str,
) -> Result<gate::AdvancementLock, DomainError> {
    let command = gate::writer(entry)
        .map(|writer| writer.command)
        .unwrap_or(entry);
    let lock = gate::open(root, save_dir, &gate::OpenOptions::new())
        .map_err(|error| save_lock_unavailable(save_dir, command, error))?;
    lock.check_ordinary_write()
        .map_err(|error| save_lock_unavailable(save_dir, command, error))?;
    Ok(lock)
}

/// Typed refusal when an adopted writer cannot take the SAVE lock.
pub(crate) fn save_lock_unavailable(
    save_dir: &Path,
    command: &str,
    error: gate::Error,
) -> DomainError {
    let reason = match error.kind() {
        gate::ErrorKind::NotInitialized => {
            "SAVE 锁文件缺失（存档已有协议文件，但这不是一次初始化）。这是接入期的保守处理，不自动初始化"
        }
        gate::ErrorKind::CorruptState
            if error.detail().contains("is missing while the lock exists") =>
        {
            "SAVE state 缺失。这是接入期的保守处理，不自动初始化"
        }
        gate::ErrorKind::UnwritableState if error.detail().contains("(active)") => {
            "SAVE state 为 active（先前操作未完成）"
        }
        gate::ErrorKind::UnwritableState if error.detail().contains("(in_doubt)") => {
            "SAVE state 为 in_doubt（先前操作结果不明）"
        }
        gate::ErrorKind::UnwritableState => "SAVE state 不可写",
        gate::ErrorKind::LockTimeout => "SAVE 锁被其他持有者占用",
        gate::ErrorKind::CorruptState => "SAVE state 不可用或损坏",
        _ => "无法取得 SAVE 锁",
    };
    DomainError::SaveLockUnavailable {
        detail: format!(
            "存档已启用成长协议（{}）：{command} 无法取得 SAVE 锁（{reason}；{error}）。已拒绝执行，未写入任何目标文件。不要把协议文件当成普通文件删改。",
            save_dir.display()
        ),
        lock_timeout: error.kind() == gate::ErrorKind::LockTimeout,
    }
}
