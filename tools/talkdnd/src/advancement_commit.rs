//! D-protocol orchestrator: `admit` → `backup` → `candidate` → `publish`
//! → `logs` → `complete`.
//!
//! [`run_to_verified_candidate`] still stops at a verified unpublished
//! candidate and does not publish. [`run_to_complete`] publishes registered
//! targets (intent, preimage recheck, temp + rename + sync, done), appends
//! logs, updates the integrity manifest under the ADV-P1-3 bounded inner
//! lock, and writes `complete` only after candidate comparison, logs, and
//! integrity are done with no pending intent.
//!
//! On the schema-11 ext4 route (`Request::ext4_metadata`) the staged temp
//! file is created exclusively with owner-only permissions and the verified
//! backup entry for that path is applied and re-read *before* the rename.
//! Permissions, owner/group, ACL/xattr and the recoverable atime/mtime must
//! match; a failure stops the publish with the live target untouched. `ctime`
//! is audit-only and no Linux creation time is claimed. A target the verified
//! preimage did not contain (a new sidecar) gets no invented owner or ACL.
//! Requests without `ext4_metadata` keep the previous replace helper.
//!
//! Admit reuses [`AdvancementLock::begin_operation`] (and its pre-state
//! snapshot). The D path uses [`AdvancementLock::check_writable`], never
//! [`AdvancementLock::check_ordinary_write`].
//!
//! The inner integrity lock is acquired only through
//! [`acquire_inner_integrity_lock`]. This does not make the whole commit
//! path bounded: the old `integrity::lock()` API remains unbounded. There
//! is still no player commit CLI; the schema 11 identity migration
//! (`migrate::ensure_with_bindings`) is the first production caller, and it
//! registers its sidecars and `save-meta.yaml` through
//! [`Request::extra_targets`]. Explicit recovery is a separate library API
//! in [`crate::advancement_recovery`].

use crate::advancement_backup_metadata::Inventory;
pub use crate::advancement_identity::{
    prepare_first_enrollment, EnrollmentApproval, EnrollmentCandidate, EnrollmentRequest,
};
use crate::advancement_lock::{
    self, open, AdvancementLock, CompletionEvidence, Error as LockError, OpenOptions, Stage, State,
};
use crate::charsheet::CharFile;
use crate::migrate::CURRENT_SCHEMA;
use crate::progress::Progress;
use anyhow::{anyhow, bail, Context, Result};
use combat_sim::integrity::Manifest;
use combat_sim::party::PartyState;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Component, Path, PathBuf};

mod backup;
mod candidate;
mod fs_ops;
mod publish;

pub(crate) use backup::verify_recovery_backup;
use backup::{apply_overlays, build_backup, collect_backup_entries, copy_verified_preimage};
pub use backup::{copy_user_data, digest_bytes, BackupEntry};
use candidate::build_candidate;
pub(crate) use fs_ops::replace_file_atomically_verified;
pub use fs_ops::{
    append_log_line, collect_all_files, device_key, devices_match, exclusive_create_dir,
    is_root_excluded, posix_rel, protected_target_bytes, read_or_empty, replace_file_atomically,
    sync_dir, sync_tree, targets_unchanged, write_synced, DeviceKey,
};
use fs_ops::{instance_dir_name, require_existing_parent, require_outside, require_same_device};
pub use publish::{
    binding_preview_id, binding_preview_id_with_preimages, list_dir_files, log_contains_marker,
    op_marker, registered_replace_targets, run_to_complete,
};

/// Root-only control files that must not enter the user-data backup (OD-7).
const CONTROL_FILES: [&str; 4] = [
    ".talkdnd.lock",
    ".talkdnd.integrity.lock",
    advancement_lock::LOCK_FILE,
    advancement_lock::STATE_FILE,
];

/// Root-only cache / derived files (#292 / ADV-P1-1e). Nested same names are
/// user data.
const CACHE_FILES: [&str; 2] = ["digest.md", "secret-terms.cache.json"];
pub(crate) const BACKUP_MANIFEST: &str = "d-backup.manifest.json";

/// Injected failures for AC-5. Ordinary error paths are not power-loss tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    BackupCopy,
    BackupManifest,
    BackupSync,
    CandidateBuild,
    CandidateValidate,
    IntentWrite,
    PublishWrite,
    PublishSync,
    LogAppend,
    IntegrityUpdate,
}

/// Where the orchestrator stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptStage {
    Admit,
    Backup,
    Candidate,
    Publish,
    Logs,
    Complete,
}

/// Materials a human needs after a stop. This block does not implement
/// recovery or auto-resume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryMaterials {
    pub interrupt_stage: InterruptStage,
    pub prestate: Option<PathBuf>,
    pub backup_dir: Option<PathBuf>,
    pub backup_verified: bool,
    pub candidate_dir: Option<PathBuf>,
    pub candidate_verified: bool,
    pub note: String,
}

/// Outcome of a run that stopped before publish. `published` is always false.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub protocol_state: State,
    pub stage: Stage,
    pub candidate_verified: bool,
    pub published: bool,
    pub backup_dir: Option<PathBuf>,
    pub candidate_dir: Option<PathBuf>,
    pub recovery: RecoveryMaterials,
    pub error: Option<String>,
    pub published_paths: Vec<String>,
    pub pending_paths: Vec<String>,
    pub logs_recorded: bool,
    pub integrity_recorded: bool,
    /// After a rename, a non-cooperative write in the recheck→rename window
    /// cannot be ruled out. This is a report, not a claim that one was
    /// detected. Digests are in [`Report::observed_preimage`] and
    /// [`Report::observed_target`]; injected bytes are never included.
    pub overwrite_cannot_be_ruled_out: bool,
    pub observed_preimage: Vec<(String, String)>,
    pub observed_target: Vec<(String, String)>,
}

impl Report {
    pub fn is_verified_unpublished(&self) -> bool {
        self.candidate_verified && !self.published && self.error.is_none()
    }
}

/// A failed run still carries the report so tests can inspect interrupt
/// location, leftover materials, and that no targets were published.
#[derive(Debug)]
pub struct FailedRun {
    pub report: Report,
}

impl std::fmt::Display for FailedRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.report.error {
            Some(err) => write!(f, "{err}"),
            None => write!(f, "the D commit stopped before publish"),
        }
    }
}

impl std::error::Error for FailedRun {}

/// Parameters for one admit → backup → candidate attempt.
pub struct Request<'a> {
    pub root: &'a Path,
    pub save_dir: &'a Path,
    pub operation_id: &'a str,
    pub evidence_root: &'a Path,
    pub evidence_dir: &'a Path,
    pub backup_parent: &'a Path,
    pub candidate_parent: &'a Path,
    pub overlays: BTreeMap<String, Vec<u8>>,
    pub fault: Option<Fault>,
    /// Registered synthetic or future extension targets (POSIX relative
    /// paths). They follow the same intent / preimage / publish / done
    /// protocol. This block does not invent sidecar fields or paths.
    pub extra_targets: Vec<String>,
    /// Required by [`run_to_complete`]. A mismatch is reported only as
    /// "绑定变化，原因未知" with no category list. [`run_to_verified_candidate`]
    /// ignores this field.
    pub preview_id: Option<String>,
    /// When non-empty, included in backup/candidate directory names so a
    /// repeated submit with the same `operation_id` can use a new exclusive
    /// directory. Empty keeps the ADV-P1-2 names.
    pub instance_tag: &'a str,
    pub hooks: PublishHooks<'a>,
    pub inner_lock: crate::advancement_inner_lock::InnerLockOptions,
    /// Capture, verify and restore Linux ext4 ACL/xattr metadata in the
    /// backup inventory. Set only after #344 admission passed: the ext4
    /// inventory fail-closes on any xattr that cannot be read back, which is
    /// exactly the migration contract (unrecoverable metadata stops the run
    /// before a target is written).
    pub ext4_metadata: bool,
}

/// Hook after a specific target's intent or recheck.
pub type PublishTargetHook<'a> = dyn Fn(&str, &Path) + 'a;
/// Hook before any target is published.
pub type PublishStartHook<'a> = dyn Fn(&Path) + 'a;
/// Hook producing the publish candidate in-lock (ADV-P1-10 submit). Runs
/// while the D protocol holds the SAVE lock, after the admit gates pass and
/// before any protocol record moves. The closure re-runs the complete
/// read-only chain against the now-locked save and returns the overlays
/// that become the candidate; an error refuses the run with zero writes.
pub type InLockCandidateHook<'a> =
    dyn Fn(&Path) -> std::result::Result<BTreeMap<String, Vec<u8>>, String> + 'a;

/// Test, fault-injection and in-lock re-verification hooks for publish.
/// Production callers leave the injection fields `None`.
#[derive(Default)]
pub struct PublishHooks<'a> {
    /// After preview_id has been accepted, before the first intent.
    pub before_any_publish: Option<&'a PublishStartHook<'a>>,
    /// After `record_intent` succeeds for this POSIX relative path.
    pub after_intent: Option<&'a PublishTargetHook<'a>>,
    /// After the preimage recheck, immediately before temp write / append.
    /// T7b injects here; the product must not print injected bytes.
    pub after_recheck_before_publish: Option<&'a PublishTargetHook<'a>>,
    /// In-lock candidate production: the returned overlays replace
    /// [`Request::overlays`] for the backup/candidate build. When `None`,
    /// the request's own overlays are used unchanged.
    pub in_lock_candidate: Option<&'a InLockCandidateHook<'a>>,
}

/// Run the D state machine through a verified candidate and stop. Never
/// publishes, never auto-resumes an `active` operation.
pub fn run_to_verified_candidate(req: &Request<'_>) -> std::result::Result<Report, Box<FailedRun>> {
    run_inner(req).map(|(_, report)| report)
}

/// Bounded inner integrity-lock acquire for the new advancement path
/// (ADV-P1-3 / OD-9). [`run_to_complete`] uses this at the integrity
/// stage. [`run_to_verified_candidate`] does not call this function.
/// After this wiring, the whole commit path is still not promised bounded
/// (the old integrity `lock()` remains unbounded).
///
/// The acquire fails closed on timeout, writes no targets, and does not
/// change SAVE or advancement state. A retry must call this again; each
/// call recomputes a fresh budget from `opts`. This is not a bound on a
/// whole commit path.
pub fn acquire_inner_integrity_lock(
    save_dir: &Path,
    opts: &crate::advancement_inner_lock::InnerLockOptions,
) -> std::result::Result<
    crate::advancement_inner_lock::HeldInnerLock,
    crate::advancement_inner_lock::InnerLockError,
> {
    crate::advancement_inner_lock::acquire_integrity(save_dir, opts)
}

fn run_inner(req: &Request<'_>) -> std::result::Result<(AdvancementLock, Report), Box<FailedRun>> {
    let prestate = req
        .evidence_dir
        .join(format!("{}-prestate.json", req.operation_id));

    let mut lock = match open_writable(req) {
        Ok(lock) => lock,
        Err(err) => {
            return Err(fail(Failure {
                interrupt: InterruptStage::Admit,
                protocol_state: State::Ready,
                stage: Stage::Init,
                backup_dir: None,
                candidate_dir: None,
                backup_verified: false,
                candidate_verified: false,
                error: format!(
                    "admit 失败：{err}。未写 active，未写任何目标文件。恢复所需材料：若操作前快照已创建则见 {}。",
                    prestate.display()
                ),
                prestate: prestate_if_exists(&prestate),
            }));
        }
    };

    if let Err(err) = combat_sim::encounter_lifecycle::require_between_encounters(req.save_dir) {
        return Err(fail(Failure {
            interrupt: InterruptStage::Admit,
            protocol_state: lock.state().state,
            stage: lock.state().stage,
            backup_dir: None,
            candidate_dir: None,
            backup_verified: false,
            candidate_verified: false,
            error: format!("当前只允许预览：{err:#}。未写任何目标文件。"),
            prestate: None,
        }));
    }

    // In-lock candidate production (ADV-P1-10): with the SAVE lock held,
    // the caller re-runs the complete read-only chain and rebuilds the
    // candidate, so every change that landed after the caller's own
    // pre-validation reads is caught here before any protocol record or
    // target moves. The D-protected-file digest check at publish stays.
    let overlays = match req.hooks.in_lock_candidate {
        Some(hook) => match hook(req.save_dir) {
            Ok(overlays) => overlays,
            Err(err) => {
                return Err(fail(Failure {
                    interrupt: InterruptStage::Admit,
                    protocol_state: lock.state().state,
                    stage: lock.state().stage,
                    backup_dir: None,
                    candidate_dir: None,
                    backup_verified: false,
                    candidate_verified: false,
                    error: format!("锁内重验失败：{err}。未写 active，未写任何目标文件。"),
                    prestate: None,
                }));
            }
        },
        None => req.overlays.clone(),
    };

    if let Err(err) = lock.begin_operation(req.operation_id, req.evidence_root, req.evidence_dir) {
        let state = lock.state().state;
        let stage = lock.state().stage;
        drop(lock);
        return Err(fail(Failure {
                interrupt: InterruptStage::Admit,
                protocol_state: state,
                stage,
                backup_dir: None,
                candidate_dir: None,
                backup_verified: false,
                candidate_verified: false,
                error: format!(
                "admit 失败：{}。未写 active（或 active 的持久性未知），未写任何目标文件。恢复所需材料：操作前快照（若已创建）{}。",
                err,
                prestate.display()
            ),
                prestate: prestate_if_exists(&prestate),
            }));
    }

    let backup = match build_backup(&mut lock, req) {
        Ok(path) => path,
        Err(err) => {
            return Err(stop_failed(
                &mut lock,
                InterruptStage::Backup,
                err,
                None,
                false,
                prestate_if_exists(&prestate),
            ));
        }
    };

    let candidate = match build_candidate(&mut lock, req, &backup, &overlays) {
        Ok(path) => path,
        Err(err) => {
            return Err(stop_failed(
                &mut lock,
                InterruptStage::Candidate,
                err,
                Some(backup.clone()),
                true,
                prestate_if_exists(&prestate),
            ));
        }
    };

    let report = Report {
        protocol_state: lock.state().state,
        stage: lock.state().stage,
        candidate_verified: true,
        published: false,
        backup_dir: Some(backup.clone()),
        candidate_dir: Some(candidate.clone()),
        recovery: RecoveryMaterials {
            interrupt_stage: InterruptStage::Candidate,
            prestate: prestate_if_exists(&prestate),
            backup_dir: Some(backup),
            backup_verified: true,
            candidate_dir: Some(candidate),
            candidate_verified: true,
            note: "候选已验证、未发布。本块不发布任何目标文件，也不自动续跑。".to_string(),
        },
        error: None,
        published_paths: Vec::new(),
        pending_paths: Vec::new(),
        logs_recorded: false,
        integrity_recorded: false,
        overwrite_cannot_be_ruled_out: false,
        observed_preimage: Vec::new(),
        observed_target: Vec::new(),
    };
    Ok((lock, report))
}

fn open_writable(req: &Request<'_>) -> Result<AdvancementLock> {
    let mut opts = OpenOptions::new();
    opts.acquire = advancement_lock::AcquireOptions {
        timeout: advancement_lock::DEFAULT_ACQUIRE_TIMEOUT,
        retry: std::time::Duration::from_millis(20),
    };
    let lock = open(req.root, req.save_dir, &opts).map_err(lock_err)?;
    lock.check_writable().map_err(lock_err)?;
    Ok(lock)
}

fn lock_err(err: LockError) -> anyhow::Error {
    anyhow!("{err}")
}

fn prestate_if_exists(path: &Path) -> Option<PathBuf> {
    path.exists().then(|| path.to_path_buf())
}

struct Failure {
    interrupt: InterruptStage,
    protocol_state: State,
    stage: Stage,
    backup_dir: Option<PathBuf>,
    candidate_dir: Option<PathBuf>,
    backup_verified: bool,
    candidate_verified: bool,
    error: String,
    prestate: Option<PathBuf>,
}

fn fail(failure: Failure) -> Box<FailedRun> {
    Box::new(FailedRun {
        report: Report {
            protocol_state: failure.protocol_state,
            stage: failure.stage,
            candidate_verified: failure.candidate_verified,
            published: false,
            backup_dir: failure.backup_dir.clone(),
            candidate_dir: failure.candidate_dir.clone(),
            recovery: RecoveryMaterials {
                interrupt_stage: failure.interrupt,
                prestate: failure.prestate,
                backup_dir: failure.backup_dir,
                backup_verified: failure.backup_verified,
                candidate_dir: failure.candidate_dir,
                candidate_verified: failure.candidate_verified,
                note: failure.error.clone(),
            },
            error: Some(failure.error),
            published_paths: Vec::new(),
            pending_paths: Vec::new(),
            logs_recorded: false,
            integrity_recorded: false,
            overwrite_cannot_be_ruled_out: false,
            observed_preimage: Vec::new(),
            observed_target: Vec::new(),
        },
    })
}

fn format_error(err: &anyhow::Error) -> String {
    let mut parts = Vec::new();
    for (i, cause) in err.chain().enumerate() {
        let piece = cause.to_string();
        if i == 0 || !parts.iter().any(|p: &String| p.contains(&piece)) {
            parts.push(piece);
        }
    }
    parts.join("：")
}

fn stop_failed(
    lock: &mut AdvancementLock,
    interrupt: InterruptStage,
    err: anyhow::Error,
    backup_dir: Option<PathBuf>,
    backup_verified: bool,
    prestate: Option<PathBuf>,
) -> Box<FailedRun> {
    let candidate_dir = None;
    let reason = format!(
        "{} 阶段停止：{}。未发布任何目标文件。恢复所需材料：操作前快照{}{}{}。本块不自动续跑或重放。",
        match interrupt {
            InterruptStage::Admit => "admit",
            InterruptStage::Backup => "backup",
            InterruptStage::Candidate => "candidate",
            InterruptStage::Publish => "publish",
            InterruptStage::Logs => "logs",
            InterruptStage::Complete => "complete",
        },
        format_error(&err),
        prestate
            .as_ref()
            .map(|p| format!(" {}", p.display()))
            .unwrap_or_else(|| "（无）".to_string()),
        backup_dir
            .as_ref()
            .map(|p| format!("；{}备份 {}", if backup_verified { "已验证" } else { "不完整" }, p.display()))
            .unwrap_or_else(|| "；无已验证备份".to_string()),
        "；候选未标记为已验证"
    );
    let finish = lock.finish_failed(&reason);
    let protocol_state = lock.state().state;
    let stage = lock.state().stage;
    let error = match finish {
        Ok(()) => reason,
        Err(finish_err) => format!(
            "{reason}（另外，写入 failed 状态失败：{finish_err}；当前协议状态可能仍为 active）"
        ),
    };
    fail(Failure {
        interrupt,
        protocol_state,
        stage,
        backup_dir,
        candidate_dir,
        backup_verified,
        candidate_verified: false,
        error,
        prestate,
    })
}
