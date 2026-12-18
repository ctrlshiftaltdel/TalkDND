//! Explicit recovery for an unfinished D-protocol operation (ADV-P1-5).
//!
//! Before any target write, recovery establishes work evidence and a
//! protected snapshot of the current tree, then waits for an explicit human
//! choice (`回滚到前像` / `继续到目标`). It never auto-resumes or replays.
//! A choice stored in an existing work record is evidence, not authorization
//! to continue: re-entry without a freshly confirmed choice only inspects.
//!
//! This is a library API. There is no player recovery CLI, no schema 11,
//! and no sidecar path. Passing synthetic tests is not a safety proof for
//! real saves; #264 is still unsolved. Recoverability after evidence is
//! cleaned is not guaranteed.

mod apply;
mod evidence;
mod plan;
mod report;

use apply::{apply_recovery, maybe_mark_in_doubt, open_held, ApplyStop};
use evidence::{establish_evidence, load_work, save_work_atomic, snapshot_dir, work_path};
use plan::{locations, recovery_plan};
use report::{draft_from_work, fail_without_lock, nonempty, report_held, stop_held, ReportDraft};

use crate::advancement_inner_lock::InnerLockOptions;
use crate::advancement_lock::{Pending, Published, Stage, State};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub(super) const WORK_SCHEMA: u32 = 1;

/// Human choice required before any recovery target write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryChoice {
    /// 回滚到前像
    RollbackToPreimage,
    /// 继续到目标
    ContinueToTarget,
}

impl RecoveryChoice {
    pub fn as_label(self) -> &'static str {
        match self {
            RecoveryChoice::RollbackToPreimage => "回滚到前像",
            RecoveryChoice::ContinueToTarget => "继续到目标",
        }
    }
}

/// Synthetic faults for T9a. These are injected error paths, not power-loss
/// or real process-kill tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryFault {
    WorkCreate,
    WorkWrite,
    WorkSync,
    WorkReread,
    WorkDirSync,
    SnapshotCreate,
    SnapshotWrite,
    SnapshotSync,
    SnapshotReread,
    SnapshotDirSync,
}

/// Parameters for one explicit recovery attempt or inspection.
pub struct RecoveryRequest<'a> {
    pub root: &'a Path,
    pub save_dir: &'a Path,
    pub recovery_id: &'a str,
    pub evidence_root: &'a Path,
    pub evidence_dir: &'a Path,
    /// Explicit human choice. Required to establish new work evidence and
    /// to perform target writes. Inspection may leave this `None`.
    pub choice: Option<RecoveryChoice>,
    /// Fresh confirmation of the choice for this call. A stored work-record
    /// choice is not treated as confirmation. Target writes require both a
    /// choice and `confirm_choice == true`.
    pub confirm_choice: bool,
    /// Registered synthetic or future extension targets (POSIX relative
    /// paths). They are included in file-by-file comparison. This block
    /// does not invent sidecar fields or paths.
    pub extra_targets: Vec<String>,
    pub fault: Option<RecoveryFault>,
    pub hooks: RecoveryHooks<'a>,
    pub inner_lock: InnerLockOptions,
}

/// Hook after work evidence exists, or after a file intent/done is recorded.
pub type RecoveryHook<'a> = dyn Fn(&str, &Path) -> std::result::Result<(), String> + 'a;
pub type RecoveryEvidenceHook<'a> = dyn Fn(&Path) -> std::result::Result<(), String> + 'a;

/// Test and fault-injection hooks. Production callers leave every field `None`.
#[derive(Default)]
pub struct RecoveryHooks<'a> {
    /// After work record and protected snapshot are established, before any
    /// target write.
    pub after_evidence: Option<&'a RecoveryEvidenceHook<'a>>,
    /// After the work record has recorded intent for this POSIX path, before
    /// the file is written.
    pub after_intent: Option<&'a RecoveryHook<'a>>,
    /// After the file was written (or skipped as already applied) and done
    /// was recorded.
    pub after_done: Option<&'a RecoveryHook<'a>>,
}

/// Outcome of an inspect or recover call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryReport {
    pub protocol_state: State,
    pub stage: Stage,
    pub original_operation_id: Option<String>,
    pub recovery_id: String,
    pub choice: Option<RecoveryChoice>,
    pub work_path: Option<PathBuf>,
    pub snapshot_dir: Option<PathBuf>,
    pub backup_dir: Option<PathBuf>,
    pub candidate_dir: Option<PathBuf>,
    /// True when work evidence (record + snapshot) exists and verified.
    pub evidence_established: bool,
    /// True when this call was inspection-only (no confirmed choice).
    pub inspect_only: bool,
    pub determined: bool,
    pub in_doubt: bool,
    pub written_paths: Vec<String>,
    pub already_done_paths: Vec<String>,
    pub pending_paths: Vec<String>,
    /// Registered-target progress reconstructed from the work record.
    pub file_progress: Vec<FileProgress>,
    /// Save files outside the registered recovery target set. Reported so
    /// they are not silently ignored; they are never overwritten.
    pub scope_limited_paths: Vec<String>,
    pub needs_human_merge: bool,
    pub error: Option<String>,
}

/// Per-file recovery progress taken from the work record and live tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileProgress {
    pub path: String,
    pub intent: bool,
    pub done: bool,
    pub class: FileClass,
}

/// How the live file compares to the preimage and the chosen/available target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileClass {
    MatchesPreimage,
    MatchesTarget,
    MatchesBoth,
    LaterLogAppends,
    Neither,
    MissingEvidence,
}

/// A stopped recovery still carries the report so tests can inspect
/// evidence, progress, and that targets were not written when required.
#[derive(Debug)]
pub struct FailedRecovery {
    pub report: RecoveryReport,
}

impl std::fmt::Display for FailedRecovery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.report.error {
            Some(err) => write!(f, "{err}"),
            None => write!(f, "explicit recovery stopped"),
        }
    }
}

impl std::error::Error for FailedRecovery {}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WorkRecord {
    pub(super) schema: u32,
    pub(super) recovery_id: String,
    pub(super) original_operation_id: String,
    pub(super) original_state_bytes: String,
    pub(super) original_revision: u64,
    pub(super) original_checksum: String,
    pub(super) original_state: State,
    pub(super) original_stage: Stage,
    pub(super) original_pending: Vec<Pending>,
    pub(super) original_published: Vec<Published>,
    pub(super) backup_dir: Option<String>,
    pub(super) candidate_dir: Option<String>,
    pub(super) choice: RecoveryChoice,
    pub(super) created_at: String,
    pub(super) snapshot_dir: String,
    pub(super) files: Vec<WorkFile>,
    pub(super) scope_limited: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WorkFile {
    pub(super) path: String,
    pub(super) intent: bool,
    pub(super) done: bool,
    pub(super) before_digest: Option<String>,
    pub(super) after_digest: Option<String>,
}

/// Inspect leftover state and, if present, existing work evidence. Never
/// writes targets and never creates work evidence.
pub fn inspect_recovery(req: &RecoveryRequest<'_>) -> RecoveryReport {
    let mut inspect = RecoveryRequest {
        confirm_choice: false,
        choice: None,
        fault: None,
        hooks: RecoveryHooks::default(),
        extra_targets: req.extra_targets.clone(),
        root: req.root,
        save_dir: req.save_dir,
        recovery_id: req.recovery_id,
        evidence_root: req.evidence_root,
        evidence_dir: req.evidence_dir,
        inner_lock: req.inner_lock.clone(),
    };
    // Drop hooks so inspect cannot be used to sneak writes.
    inspect.hooks = RecoveryHooks::default();
    match recover(&inspect) {
        Ok(report) => report,
        Err(err) => err.report,
    }
}

/// Establish work evidence (when a confirmed choice is supplied and none
/// exists yet), protect the current tree, then — only with a freshly
/// confirmed human choice — recover file by file. Re-entry without
/// `confirm_choice` only determines the original operation and progress.
pub fn recover(
    req: &RecoveryRequest<'_>,
) -> std::result::Result<RecoveryReport, Box<FailedRecovery>> {
    if req.recovery_id.trim().is_empty() {
        return Err(fail_without_lock(
            req,
            "recovery_id 不能为空；未建立工作证据，未写任何目标",
        ));
    }

    let mut lock = match open_held(req) {
        Ok(lock) => lock,
        Err(err) => {
            return Err(fail_without_lock(
                req,
                &format!("打开恢复锁失败：{err}。未写任何目标。身份不明或锁不可用时只允许人工处理"),
            ));
        }
    };

    let leftover = lock.state().clone();
    let work_path = work_path(req);
    let snapshot_dir = snapshot_dir(req);

    let inspect_only = !req.confirm_choice || req.choice.is_none();

    // Unknown / unusable leftover identity is already handled by open().
    let can_determine_op = !leftover.operation_id.trim().is_empty()
        && matches!(leftover.state, State::Active | State::InDoubt)
        || work_path.is_file();

    let existing = if work_path.is_file() {
        match load_work(&work_path) {
            Ok(work) => Some(work),
            Err(err) => {
                let error = format!(
                    "工作记录无法判定（{err}）。保留现有证据，进入 in_doubt，只允许人工处理，不自动续跑或重放，未写任何目标"
                );
                let in_doubt_err = maybe_mark_in_doubt(&mut lock, &error);
                let error = match in_doubt_err {
                    Ok(()) => error,
                    Err(extra) => format!("{error}（另外，写入 in_doubt 失败：{extra}）"),
                };
                return Err(stop_held(
                    &lock,
                    req,
                    ReportDraft {
                        original_operation_id: nonempty(leftover.operation_id.clone()),
                        work_path: Some(work_path),
                        snapshot_dir: snapshot_dir.is_dir().then_some(snapshot_dir),
                        backup_dir: leftover.backup_dir.as_ref().map(PathBuf::from),
                        candidate_dir: leftover.candidate_dir.as_ref().map(PathBuf::from),
                        evidence_established: false,
                        inspect_only,
                        determined: false,
                        in_doubt: true,
                        needs_human_merge: true,
                        error: Some(error),
                        ..ReportDraft::default()
                    },
                ));
            }
        }
    } else {
        None
    };

    if existing.is_none() && !matches!(leftover.state, State::Active | State::InDoubt) {
        // Already resolved or never started: do not write targets.
        let error = format!(
            "没有未完成的成长操作可恢复（当前协议状态为 {:?}）。未写任何目标。证据被清理后的可恢复性不作保证",
            leftover.state
        );
        return Ok(report_held(
            &lock,
            req,
            ReportDraft {
                original_operation_id: nonempty(leftover.operation_id.clone()),
                backup_dir: leftover.backup_dir.as_ref().map(PathBuf::from),
                candidate_dir: leftover.candidate_dir.as_ref().map(PathBuf::from),
                inspect_only,
                determined: true,
                error: Some(error),
                ..ReportDraft::default()
            },
        ));
    }

    if existing.is_none() && leftover.operation_id.trim().is_empty() {
        let error =
            "无法判定原操作（state 中缺少 operation_id）。停止，只允许人工处理，未写任何目标"
                .to_string();
        let _ = maybe_mark_in_doubt(&mut lock, &error);
        return Err(stop_held(
            &lock,
            req,
            ReportDraft {
                inspect_only,
                determined: false,
                in_doubt: true,
                needs_human_merge: true,
                error: Some(error),
                backup_dir: leftover.backup_dir.as_ref().map(PathBuf::from),
                candidate_dir: leftover.candidate_dir.as_ref().map(PathBuf::from),
                ..ReportDraft::default()
            },
        ));
    }

    let work = if let Some(work) = existing {
        work
    } else if inspect_only {
        // No work evidence yet, and no confirmed choice: inspect leftover only.
        let (backup, candidate) = locations(&leftover);
        let plan = match recovery_plan(req, &leftover, backup.as_deref(), candidate.as_deref()) {
            Ok(plan) => plan,
            Err(err) => {
                let error = format!("{err}。未建立工作证据，未写任何目标");
                return Err(stop_held(
                    &lock,
                    req,
                    ReportDraft {
                        original_operation_id: nonempty(leftover.operation_id.clone()),
                        backup_dir: backup,
                        candidate_dir: candidate,
                        inspect_only: true,
                        determined: false,
                        in_doubt: true,
                        needs_human_merge: true,
                        error: Some(error),
                        ..ReportDraft::default()
                    },
                ));
            }
        };
        return Ok(report_held(
            &lock,
            req,
            ReportDraft {
                original_operation_id: nonempty(leftover.operation_id.clone()),
                backup_dir: backup,
                candidate_dir: candidate,
                inspect_only: true,
                determined: can_determine_op,
                scope_limited_paths: plan.scope_limited.clone(),
                file_progress: plan
                    .files
                    .iter()
                    .map(|f| FileProgress {
                        path: f.rel.clone(),
                        intent: false,
                        done: false,
                        class: f.class,
                    })
                    .collect(),
                error: if plan.conflicts.is_empty() {
                    Some(
                        "仅检查：尚未建立恢复工作证据，也没有经确认的人工选择，未写任何目标".into(),
                    )
                } else {
                    Some(format!(
                        "仅检查：发现需要人工合并的冲突（{}）。未写任何目标，未删除后续日志",
                        plan.conflicts.join("；")
                    ))
                },
                needs_human_merge: !plan.conflicts.is_empty(),
                ..ReportDraft::default()
            },
        ));
    } else {
        // Confirmed choice and no work evidence yet: establish evidence first.
        let choice = req
            .choice
            .expect("confirm_choice with a choice is required to create evidence");
        match establish_evidence(req, &lock, &leftover, choice) {
            Ok(work) => work,
            Err(err) => {
                let error = format!(
                    "恢复工作证据创建失败：{err}。停止，不做任何目标写入；原未完成 state、备份位置与 intent 保持"
                );
                return Err(stop_held(
                    &lock,
                    req,
                    ReportDraft {
                        original_operation_id: nonempty(leftover.operation_id.clone()),
                        backup_dir: leftover.backup_dir.as_ref().map(PathBuf::from),
                        candidate_dir: leftover.candidate_dir.as_ref().map(PathBuf::from),
                        work_path: work_path.is_file().then_some(work_path),
                        snapshot_dir: snapshot_dir.is_dir().then_some(snapshot_dir),
                        evidence_established: false,
                        inspect_only: false,
                        determined: true,
                        error: Some(error),
                        ..ReportDraft::default()
                    },
                ));
            }
        }
    };

    if let Some(hook) = req.hooks.after_evidence {
        if let Err(msg) = hook(req.save_dir) {
            return Err(stop_held(
                &lock,
                req,
                draft_from_work(req, &work, leftover.state, leftover.stage, true).with_error(
                    format!("工作证据已建立后中断：{msg}。未写任何目标，不自动续跑"),
                ),
            ));
        }
    }

    let (backup, candidate) = (
        work.backup_dir.as_ref().map(PathBuf::from),
        work.candidate_dir.as_ref().map(PathBuf::from),
    );
    let plan = match recovery_plan(req, &leftover, backup.as_deref(), candidate.as_deref()) {
        Ok(plan) => plan,
        Err(err) => {
            let error =
                format!("{err}。保留工作证据与受保护快照，停止，只允许人工处理，未写任何目标");
            let _ = maybe_mark_in_doubt(&mut lock, &error);
            return Err(stop_held(
                &lock,
                req,
                draft_from_work(req, &work, lock.state().state, lock.state().stage, true)
                    .with_error(error)
                    .in_doubt_merge(),
            ));
        }
    };

    if inspect_only {
        return Ok(report_held(
            &lock,
            req,
            draft_from_work(req, &work, leftover.state, leftover.stage, true)
                .with_plan(&plan, &work)
                .with_error(
                    "仅检查：已凭工作记录与受保护快照判定原操作与恢复进度。没有经确认的人工选择，不自动续跑或重放，未写任何目标"
                        .into(),
                ),
        ));
    }

    let choice = req
        .choice
        .expect("confirmed choice is required for target writes");
    if choice != work.choice && work.files.iter().any(|f| f.intent || f.done) {
        let error = format!(
            "本次确认的选择（{}）与已开始的恢复工作记录选择（{}）不一致。停止，保留两份证据并要求人工合并，未写任何目标",
            choice.as_label(),
            work.choice.as_label()
        );
        let _ = maybe_mark_in_doubt(&mut lock, &error);
        return Err(stop_held(
            &lock,
            req,
            draft_from_work(req, &work, lock.state().state, lock.state().stage, true)
                .with_plan(&plan, &work)
                .with_error(error)
                .in_doubt_merge(),
        ));
    }

    if !plan.conflicts.is_empty() {
        let error = format!(
            "当前内容既非前像也非目标，或日志已有后续追加，或无法判定：{}。保留工作证据与受保护快照，要求人工合并，不删除后续日志，未覆盖冲突文件",
            plan.conflicts.join("；")
        );
        let _ = maybe_mark_in_doubt(&mut lock, &error);
        return Err(stop_held(
            &lock,
            req,
            draft_from_work(req, &work, lock.state().state, lock.state().stage, true)
                .with_plan(&plan, &work)
                .with_error(error)
                .in_doubt_merge(),
        ));
    }

    let mut work = work;
    if choice != work.choice {
        work.choice = choice;
        if let Err(err) = save_work_atomic(req, &work) {
            let error = format!("更新工作记录中的人工选择失败：{err}。未写任何目标");
            return Err(stop_held(
                &lock,
                req,
                draft_from_work(req, &work, leftover.state, leftover.stage, true).with_error(error),
            ));
        }
    }

    match apply_recovery(req, &mut lock, &mut work, &plan, choice) {
        Ok(outcome) => Ok(report_held(
            &lock,
            req,
            draft_from_work(req, &work, lock.state().state, lock.state().stage, true)
                .with_plan(&plan, &work)
                .with_writes(outcome.written, outcome.already_done)
                .with_optional_error(outcome.note),
        )),
        Err(ApplyStop::Hook { message, written, already_done }) => {
            Err(stop_held(
                &lock,
                req,
                draft_from_work(req, &work, lock.state().state, lock.state().stage, true)
                    .with_plan(&plan, &work)
                    .with_writes(written, already_done)
                    .with_error(format!(
                        "恢复在文件进度点中断：{message}。凭工作记录与快照可判定原操作与进度，不自动续跑或重放"
                    )),
            ))
        }
        Err(ApplyStop::Failed { error, written, already_done, merge }) => {
            if merge {
                let _ = maybe_mark_in_doubt(&mut lock, &error);
            }
            Err(stop_held(
                &lock,
                req,
                draft_from_work(req, &work, lock.state().state, lock.state().stage, true)
                    .with_plan(&plan, &work)
                    .with_writes(written, already_done)
                    .with_error(error)
                    .maybe_merge(merge),
            ))
        }
    }
}
