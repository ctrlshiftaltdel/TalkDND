//! Verifiable write protection for the public service write paths.
//!
//! Before this module, the CLI adapter held the transition gate, the SAVE
//! lock, the campaign-clock lock and the per-encounter lock, and the public
//! service functions wrote without them. Now the same sequence lives here and
//! the public entry points (`attack`, `cast`, `reaction`, and `roll` when it
//! persists) acquire it themselves:
//!
//! 1. transition gate: a save that adopted the advancement protocol refuses
//!    writers that are not classified as adopted;
//! 2. SAVE lock on every protocol-enabled save the invocation may write,
//!    in sorted path order, proving it is writable for an ordinary writer;
//! 3. campaign-clock consistency and lock (state-write commands only);
//! 4. the per-encounter lock file.
//!
//! Acquisition order and drop order match the CLI preflight that preceded this
//! module, so lock ordering, refusal text and exit codes stay identical. The
//! CLI routes these commands here *before* its own preflight, so no lock is
//! taken twice. Any failure is a typed [`DomainError`] raised before the first
//! target write.

use std::fs;
use std::path::{Path, PathBuf};

use ::advancement_lock as gate;

use super::context::same_dir;
use super::errors::DomainError;

/// What one command may write and which locks protect it.
#[derive(Debug, Clone)]
pub(crate) struct Protection {
    /// Writer-registry entry of this invocation.
    pub entry: &'static str,
    /// Every path the invocation could write (same list the gate/SAVE scan).
    pub targets: Vec<PathBuf>,
    /// Whether the campaign clock is involved (state-write commands).
    pub clock_used: bool,
    /// Refuse while an active long-casting handoff exists (replace/party
    /// writers only; the core play loop never sets this).
    pub handoff_blocks: bool,
    /// The encounter state file to lock, if this command writes it.
    pub encounter: Option<EncounterLock>,
    /// Save folder owning the campaign clock, derived from the state path.
    pub local_clock: Option<PathBuf>,
    /// Resolved save folder (`--save`, `TALKDND_SAVE`, or the campaign's).
    pub save: Option<PathBuf>,
}

/// One encounter lock request.
#[derive(Debug, Clone)]
pub(crate) struct EncounterLock {
    pub path: PathBuf,
    /// Creating/replacing the encounter may create the parent directory.
    pub replacing: bool,
}

/// Held locks. Dropped in declaration order: encounter, clock, then SAVE —
/// the reverse of the order they were acquired in, as before.
pub(crate) struct Guards {
    _encounter: Option<fs::File>,
    _clock: Option<fs::File>,
    save_locks: Vec<gate::AdvancementLock>,
}

impl Guards {
    /// Whether at least one SAVE lock is held (used to add the "a later step
    /// may have written" context to a failure).
    pub fn save_locks_held(&self) -> bool {
        !self.save_locks.is_empty()
    }
}

/// Acquire the protections described by `protection`, in the original order.
pub(crate) fn acquire(protection: &Protection) -> Result<Guards, DomainError> {
    let class = gate::class_of(protection.entry);

    // 1. Transition gate (adopted writers pass and take the SAVE lock instead).
    if !class.allowed_under_protocol() {
        for target in &protection.targets {
            gate::check_target(target, protection.entry).map_err(|error| {
                DomainError::GateRefused {
                    detail: error.to_string(),
                }
            })?;
        }
    }

    // 2. SAVE lock(s) for adopted writers.
    let save_locks = if class == gate::Class::AdoptedWrite {
        hold_save_locks(&protection.targets, protection.entry)?
    } else {
        Vec::new()
    };

    // 3. Campaign clock: same save, then lock, then the handoff refusal.
    if protection.clock_used {
        if let (Some(owner), Some(requested)) = (
            protection.local_clock.as_deref(),
            protection.save.as_deref(),
        ) {
            if !same_dir(owner, requested) {
                return Err(DomainError::ClockConflict {
                    detail: "the encounter and the campaign clock must belong to the same save"
                        .to_string(),
                });
            }
        }
    }
    let clock = if protection.clock_used {
        protection
            .save
            .as_deref()
            .map(crate::campaign_time::lock_if_present)
            .transpose()
            .map_err(|error| DomainError::ClockConflict {
                detail: format!("{error:#}"),
            })?
            .flatten()
    } else {
        None
    };
    if clock.is_some() && protection.handoff_blocks {
        let save = protection.save.as_deref().expect("clock has a save");
        let world = crate::campaign_time::WorldTime::load(save).map_err(|error| {
            DomainError::ClockConflict {
                detail: format!("{error:#}"),
            }
        })?;
        if world
            .clock
            .as_ref()
            .is_some_and(|clock| clock.casting.handoff.is_some())
        {
            return Err(DomainError::ClockConflict {
                detail: "reconcile the active campaign clock before resetting the encounter or writing party state".to_string(),
            });
        }
    }

    // 4. Per-encounter lock.
    let encounter = match &protection.encounter {
        Some(lock) => Some(
            crate::service::state::lock_encounter(&lock.path, lock.replacing).map_err(|error| {
                DomainError::EncounterLock {
                    detail: format!("{error:#}"),
                }
            })?,
        ),
        None => None,
    };

    Ok(Guards {
        _encounter: encounter,
        _clock: clock,
        save_locks,
    })
}

/// Acquire the SAVE lock on every protocol-enabled save these targets belong
/// to, in a stable path order. Fail-closed: nothing has been written yet.
pub(crate) fn hold_save_locks(
    targets: &[PathBuf],
    entry: &'static str,
) -> Result<Vec<gate::AdvancementLock>, DomainError> {
    let mut dirs = Vec::new();
    for target in targets {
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
        locks.push(hold_ordinary_save_lock(&dir, entry)?);
    }
    Ok(locks)
}

/// Take the SAVE lock for one save and prove it is writable for an ordinary
/// (non-commit) writer.
pub(crate) fn hold_ordinary_save_lock(
    save_dir: &Path,
    entry: &'static str,
) -> Result<gate::AdvancementLock, DomainError> {
    let command = gate::writer(entry).map(|w| w.command).unwrap_or(entry);
    let save_dir = gate::absolute_path(save_dir);
    let Some(root) = gate::play_root_for_save(&save_dir) else {
        return Err(save_lock_text(
            &save_dir,
            command,
            "无法确定该存档所属的 play folder（需要 .talkdnd-root 或 AGENTS.md + Saves/）。这是接入期的保守处理，不自动初始化",
        ));
    };
    let lock = gate::open(&root, &save_dir, &gate::OpenOptions::new())
        .map_err(|error| save_lock_unavailable(&save_dir, command, error))?;
    lock.check_ordinary_write()
        .map_err(|error| save_lock_unavailable(&save_dir, command, error))?;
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

fn save_lock_text(save_dir: &Path, command: &str, reason: &str) -> DomainError {
    DomainError::SaveLockUnavailable {
        detail: format!(
            "存档已启用成长协议（{}）：{command} 无法取得 SAVE 锁（{reason}）。已拒绝执行，未写入任何目标文件。不要把协议文件当成普通文件删改。",
            save_dir.display()
        ),
        lock_timeout: false,
    }
}

/// The `party_state` recorded in an existing state file, if any.
///
/// Read-only: the gate runs before dispatch and never writes. A missing or
/// unreadable state file has no party state to protect; the command reports
/// its own error before writing anything.
pub(crate) fn loaded_party_state(state_path: &Path) -> Option<PathBuf> {
    crate::state::EncounterState::load(state_path)
        .ok()?
        .party_state
}
