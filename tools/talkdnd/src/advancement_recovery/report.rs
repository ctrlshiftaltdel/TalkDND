use super::apply::work_file;
use super::evidence::work_path;
use super::plan::RecoveryPlan;
use super::{FailedRecovery, FileProgress, RecoveryReport, RecoveryRequest, WorkRecord};
use crate::advancement_lock::{AdvancementLock, Stage, State};
use std::path::PathBuf;

#[derive(Default)]
pub(super) struct ReportDraft {
    pub(super) original_operation_id: Option<String>,
    pub(super) work_path: Option<PathBuf>,
    pub(super) snapshot_dir: Option<PathBuf>,
    pub(super) backup_dir: Option<PathBuf>,
    pub(super) candidate_dir: Option<PathBuf>,
    pub(super) evidence_established: bool,
    pub(super) inspect_only: bool,
    pub(super) determined: bool,
    pub(super) in_doubt: bool,
    pub(super) written_paths: Vec<String>,
    pub(super) already_done_paths: Vec<String>,
    pub(super) pending_paths: Vec<String>,
    pub(super) file_progress: Vec<FileProgress>,
    pub(super) scope_limited_paths: Vec<String>,
    pub(super) needs_human_merge: bool,
    pub(super) error: Option<String>,
}

impl ReportDraft {
    pub(super) fn with_error(mut self, error: String) -> Self {
        self.error = Some(error);
        self
    }
    pub(super) fn with_optional_error(mut self, error: Option<String>) -> Self {
        self.error = error;
        self
    }
    pub(super) fn in_doubt_merge(mut self) -> Self {
        self.in_doubt = true;
        self.needs_human_merge = true;
        self.determined = self.original_operation_id.is_some() || self.determined;
        self
    }
    pub(super) fn maybe_merge(self, merge: bool) -> Self {
        if merge {
            self.in_doubt_merge()
        } else {
            self
        }
    }
    pub(super) fn with_plan(mut self, plan: &RecoveryPlan, work: &WorkRecord) -> Self {
        self.scope_limited_paths = plan.scope_limited.clone();
        self.file_progress = plan
            .files
            .iter()
            .map(|f| {
                let rec = work_file(work, &f.rel);
                FileProgress {
                    path: f.rel.clone(),
                    intent: rec.is_some_and(|r| r.intent),
                    done: rec.is_some_and(|r| r.done),
                    class: f.class,
                }
            })
            .collect();
        self.pending_paths = self
            .file_progress
            .iter()
            .filter(|f| f.intent && !f.done)
            .map(|f| f.path.clone())
            .collect();
        self
    }
    pub(super) fn with_writes(mut self, written: Vec<String>, already_done: Vec<String>) -> Self {
        self.written_paths = written;
        self.already_done_paths = already_done;
        self
    }
}

pub(super) fn draft_from_work(
    req: &RecoveryRequest<'_>,
    work: &WorkRecord,
    _state: State,
    _stage: Stage,
    evidence: bool,
) -> ReportDraft {
    ReportDraft {
        original_operation_id: Some(work.original_operation_id.clone()),
        work_path: Some(work_path(req)),
        snapshot_dir: Some(PathBuf::from(&work.snapshot_dir)),
        backup_dir: work.backup_dir.as_ref().map(PathBuf::from),
        candidate_dir: work.candidate_dir.as_ref().map(PathBuf::from),
        evidence_established: evidence,
        determined: true,
        scope_limited_paths: work.scope_limited.clone(),
        ..ReportDraft::default()
    }
}

pub(super) fn report_held(
    lock: &AdvancementLock,
    req: &RecoveryRequest<'_>,
    mut draft: ReportDraft,
) -> RecoveryReport {
    if draft.inspect_only {
        draft.inspect_only = true;
    } else {
        draft.inspect_only = !req.confirm_choice || req.choice.is_none();
    }
    RecoveryReport {
        protocol_state: lock.state().state,
        stage: lock.state().stage,
        original_operation_id: draft.original_operation_id,
        recovery_id: req.recovery_id.to_string(),
        choice: req.choice,
        work_path: draft.work_path,
        snapshot_dir: draft.snapshot_dir,
        backup_dir: draft.backup_dir,
        candidate_dir: draft.candidate_dir,
        evidence_established: draft.evidence_established,
        inspect_only: draft.inspect_only,
        determined: draft.determined,
        in_doubt: draft.in_doubt || lock.state().state == State::InDoubt,
        written_paths: draft.written_paths,
        already_done_paths: draft.already_done_paths,
        pending_paths: draft.pending_paths,
        file_progress: draft.file_progress,
        scope_limited_paths: draft.scope_limited_paths,
        needs_human_merge: draft.needs_human_merge,
        error: draft.error,
    }
}

pub(super) fn stop_held(
    lock: &AdvancementLock,
    req: &RecoveryRequest<'_>,
    draft: ReportDraft,
) -> Box<FailedRecovery> {
    Box::new(FailedRecovery {
        report: report_held(lock, req, draft),
    })
}

pub(super) fn fail_without_lock(req: &RecoveryRequest<'_>, error: &str) -> Box<FailedRecovery> {
    Box::new(FailedRecovery {
        report: RecoveryReport {
            protocol_state: State::Ready,
            stage: Stage::Init,
            original_operation_id: None,
            recovery_id: req.recovery_id.to_string(),
            choice: req.choice,
            work_path: None,
            snapshot_dir: None,
            backup_dir: None,
            candidate_dir: None,
            evidence_established: false,
            inspect_only: !req.confirm_choice || req.choice.is_none(),
            determined: false,
            in_doubt: true,
            written_paths: Vec::new(),
            already_done_paths: Vec::new(),
            pending_paths: Vec::new(),
            file_progress: Vec::new(),
            scope_limited_paths: Vec::new(),
            needs_human_merge: true,
            error: Some(error.to_string()),
        },
    })
}

pub(super) fn nonempty(s: String) -> Option<String> {
    if s.trim().is_empty() {
        None
    } else {
        Some(s)
    }
}
