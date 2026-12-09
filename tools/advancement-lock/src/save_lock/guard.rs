//! `AdvancementLock` RAII guard and D-protocol state transitions.

use super::io::{
    dir_sync_supported, ensure_evidence_dir, parse_record, read_header, recheck_path, stage_state,
    sync_dir,
};
use super::path::{recorded_existing_dir, validate_operation_id, validate_relative_target};
use super::protocol::{check_state_writable, forget_held, verify_record};
use super::{
    ctx, err, lock_path, now, state_path, CompletionEvidence, ErrorKind, LockHeader, LockIdentity,
    Pending, Published, Result, Stage, State, StateRecord, SCHEMA,
};
use serde::Serialize;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

/// A held advancement lock for one save slot.
///
/// The OS lock is released when this value is dropped or the process exits. The
/// lock file is never removed, so a crash leaves no stale lock to steal — and
/// no record of an unfinished operation either: `active` is what says that.
#[derive(Debug)]
pub struct AdvancementLock {
    pub(super) save_dir: PathBuf,
    pub(super) save_path: String,
    pub(super) file: File,
    pub(super) identity: LockIdentity,
    pub(super) header: LockHeader,
    pub(super) state: StateRecord,
    /// Set when a state link succeeded but its directory sync failed: the new
    /// content is visible while its durability is unknown, so this holder must
    /// not continue.
    pub(super) poisoned: bool,
}

impl Drop for AdvancementLock {
    fn drop(&mut self) {
        forget_held(&self.save_dir);
    }
}

impl AdvancementLock {
    pub fn header(&self) -> &LockHeader {
        &self.header
    }

    pub fn state(&self) -> &StateRecord {
        &self.state
    }

    pub fn save_dir(&self) -> &Path {
        &self.save_dir
    }

    /// The path derived from the caller's root, never a caller-supplied string.
    pub fn save_path(&self) -> &str {
        &self.save_path
    }

    /// The only "may start a normal write" answer. Re-reads the on-disk state
    /// first, so a state that changed after this holder opened it is refused,
    /// and refuses outright on a platform that cannot sync a directory.
    pub fn check_writable(&self) -> Result<()> {
        if self.poisoned {
            return Err(err(
                ErrorKind::UnwritableState,
                "a previous state publish was linked but may not be durable; reopen the lock instead of continuing",
            ));
        }
        if !dir_sync_supported() {
            return Err(err(
                ErrorKind::UnwritableState,
                "this platform cannot sync a directory, so no advancement commit is allowed here; that capability is not a writable proof",
            ));
        }
        self.recheck_lock()?;
        self.verify_disk_state()?;
        check_state_writable(&self.state)
    }

    /// May an adopted ordinary writer (not a D commit) start writing targets?
    ///
    /// This is the ADV-P1-1a predicate. It re-reads the on-disk state and
    /// refuses a missing, unreadable, contradictory, `active` or `in_doubt`
    /// state, same as [`Self::check_writable`], but it does **not** require
    /// directory sync: these writers are the existing non-commit commands,
    /// and `check_writable` would refuse every write on a platform that
    /// cannot fsync a directory (Windows). A D commit still has to use
    /// [`Self::check_writable`]. Opening and checking must not write.
    pub fn check_ordinary_write(&self) -> Result<()> {
        if self.poisoned {
            return Err(err(
                ErrorKind::UnwritableState,
                "a previous state publish was linked but may not be durable; reopen the lock instead of continuing",
            ));
        }
        self.recheck_lock()?;
        self.verify_disk_state()?;
        check_state_writable(&self.state)
    }

    /// Snapshot the previous state, then move to `active`/`admit`.
    ///
    /// `evidence_root` is the caller's trusted, already existing and synced
    /// directory; it is never created. `evidence_dir` must be strictly below it
    /// (normalized, no symlink, no `..`, no non-UTF-8 component, and both full
    /// paths must be valid UTF-8). Every attempt walks all levels from the root
    /// down and re-syncs every parent entry, including levels that already
    /// exist, so a retry repairs an earlier failure instead of skipping it.
    /// The snapshot is written, synced, read back and its directory synced
    /// before the state becomes `active`. A failure while **preparing that
    /// evidence** leaves the previous state untouched and never writes
    /// `active`; if the state rename itself succeeds and only the following
    /// directory sync fails, `active` may already be visible while its
    /// durability is unknown, which is reported as an error and must not be
    /// repaired automatically. The snapshot is control metadata, not a
    /// replacement for the D backup.
    /// The writable predicate runs first, so on a platform without directory
    /// sync the answer is `unwritable_state` before any evidence path is
    /// inspected.
    pub fn begin_operation(
        &mut self,
        operation_id: &str,
        evidence_root: &Path,
        evidence_dir: &Path,
    ) -> Result<()> {
        self.check_writable()?;
        validate_operation_id(operation_id)?;
        self.recheck_lock()?;
        self.write_prestate(operation_id, evidence_root, evidence_dir)?;

        let mut next = self.state.clone();
        next.operation_id = operation_id.to_string();
        next.state = State::Active;
        next.stage = Stage::Admit;
        next.published.clear();
        next.pending.clear();
        next.backup_dir = None;
        next.candidate_dir = None;
        next.last_error = None;
        self.store(next)
    }

    /// Record a verified user-data backup directory and advance to `backup`.
    ///
    /// The directory must already exist as a real (non-symlink) directory.
    /// This method does not create or copy files; the caller must have
    /// exclusive-created the directory, copied and verified the backup, and
    /// synced it first. Recording an existing path a second time is refused:
    /// a directory's presence is not proof the backup is complete. A redo in
    /// the same operation must use a new exclusive directory and clears any
    /// previously recorded candidate.
    pub fn record_backup(&mut self, backup_dir: &str) -> Result<()> {
        self.require_active("record a verified backup")?;
        if !self.state.published.is_empty() || !self.state.pending.is_empty() {
            return Err(err(
                ErrorKind::InvalidRequest,
                "a backup cannot be recorded after a publish intent; use in_doubt",
            ));
        }
        match self.state.stage {
            Stage::Admit | Stage::Backup | Stage::Candidate => {}
            other => {
                return Err(err(
                    ErrorKind::InvalidRequest,
                    format!("cannot record a backup from stage {other:?}"),
                ))
            }
        }
        let recorded = recorded_existing_dir(backup_dir, "backup_dir")?;
        if self.state.backup_dir.as_deref() == Some(recorded.as_str()) {
            return Err(err(
                ErrorKind::InvalidRequest,
                "this backup directory is already recorded; a directory existing is not proof the backup is complete, so a redo must use a new exclusive directory",
            ));
        }
        let mut next = self.state.clone();
        next.backup_dir = Some(recorded);
        next.candidate_dir = None;
        next.stage = Stage::Backup;
        next.last_error = None;
        self.store(next)
    }

    /// Record a verified unpublished candidate directory and advance to
    /// `candidate`.
    ///
    /// Requires a previously recorded verified `backup_dir`. The candidate
    /// directory must already exist as a real directory and must have been
    /// validated by the caller. An incomplete or failed candidate must not be
    /// passed here. Recording the same path twice is refused.
    pub fn record_candidate_verified(&mut self, candidate_dir: &str) -> Result<()> {
        self.require_active("record a verified candidate")?;
        if !self.state.published.is_empty() || !self.state.pending.is_empty() {
            return Err(err(
                ErrorKind::InvalidRequest,
                "a candidate cannot be recorded after a publish intent; use in_doubt",
            ));
        }
        if self.state.backup_dir.is_none() {
            return Err(err(
                ErrorKind::InvalidRequest,
                "a verified candidate requires a previously recorded verified backup",
            ));
        }
        match self.state.stage {
            Stage::Backup | Stage::Candidate => {}
            other => {
                return Err(err(
                    ErrorKind::InvalidRequest,
                    format!("cannot record a verified candidate from stage {other:?}"),
                ))
            }
        }
        let recorded = recorded_existing_dir(candidate_dir, "candidate_dir")?;
        if self.state.candidate_dir.as_deref() == Some(recorded.as_str()) {
            return Err(err(
                ErrorKind::InvalidRequest,
                "this candidate directory is already recorded; an incomplete or previously recorded candidate must not be marked verified again",
            ));
        }
        let mut next = self.state.clone();
        next.candidate_dir = Some(recorded);
        next.stage = Stage::Candidate;
        next.last_error = None;
        self.store(next)
    }

    /// Record a publish intent (`pending`) before touching a target file.
    pub fn record_intent(&mut self, path: &str, before: &str, after: &str) -> Result<()> {
        self.require_active("record a publish intent")?;
        validate_relative_target(path)?;
        if self.state.pending.iter().any(|p| p.path == path)
            || self.state.published.iter().any(|p| p.path == path)
        {
            return Err(err(
                ErrorKind::InvalidRequest,
                format!("{path:?} already has an intent or a published record in this operation"),
            ));
        }
        let mut next = self.state.clone();
        next.pending.push(Pending {
            path: path.to_string(),
            before: before.to_string(),
            after: after.to_string(),
        });
        next.stage = Stage::Publish;
        self.store(next)
    }

    /// Move a pending intent to `published`/`done` after the file was replaced
    /// and synced.
    pub fn record_published(&mut self, path: &str) -> Result<()> {
        self.require_active("record a published file")?;
        let mut next = self.state.clone();
        let index = next
            .pending
            .iter()
            .position(|p| p.path == path)
            .ok_or_else(|| {
                err(
                    ErrorKind::InvalidRequest,
                    format!("{path:?} has no pending intent in this operation"),
                )
            })?;
        let intent = next.pending.remove(index);
        next.published.push(Published {
            path: intent.path,
            before: intent.before,
            after: intent.after,
            done: true,
        });
        self.store(next)
    }

    /// Write the only successful terminal state. Refuses unless the caller
    /// reports the candidate comparison, the log append and the integrity
    /// update as done and no intent is pending; anything else is `in_doubt`.
    pub fn finish_complete(&mut self, evidence: &CompletionEvidence) -> Result<()> {
        self.require_active("write the complete state")?;
        if !evidence.candidate_matches || !evidence.logs_recorded || !evidence.integrity_recorded {
            return Err(err(
                ErrorKind::InvalidRequest,
                "complete needs the candidate comparison, the log append and the integrity update verified; use in_doubt otherwise",
            ));
        }
        if !self.state.pending.is_empty() {
            return Err(err(
                ErrorKind::InvalidRequest,
                "complete needs an empty pending list; use in_doubt otherwise",
            ));
        }
        let mut next = self.state.clone();
        next.state = State::Complete;
        next.stage = Stage::Done;
        next.last_error = None;
        self.store(next)
    }

    /// Record a stop that provably happened before any target write, which
    /// leaves the save reopenable with a new operation.
    pub fn finish_failed(&mut self, reason: &str) -> Result<()> {
        self.require_active("write the failed state")?;
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(err(
                ErrorKind::InvalidRequest,
                "failed needs a non-blank reason",
            ));
        }
        if !self.state.published.is_empty() || !self.state.pending.is_empty() {
            return Err(err(
                ErrorKind::InvalidRequest,
                "failed is only for a stop before any target write; use in_doubt",
            ));
        }
        let mut next = self.state.clone();
        next.state = State::Failed;
        next.stage = Stage::StoppedBeforeWrite;
        next.last_error = Some(reason.to_string());
        self.store(next)
    }

    /// Record partial publication or an unknown outcome. Only a human may
    /// recover from here; the tool offers no resume or abort.
    pub fn finish_in_doubt(&mut self, reason: &str) -> Result<()> {
        self.require_active("write the in_doubt state")?;
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(err(
                ErrorKind::InvalidRequest,
                "in_doubt needs a non-blank reason",
            ));
        }
        let mut next = self.state.clone();
        next.state = State::InDoubt;
        next.last_error = Some(reason.to_string());
        self.store(next)
    }

    /// After explicit recovery has verified every registered target matches
    /// the original preimage, clear the leftover operation so ordinary writes
    /// may proceed. Valid only from `active` or `in_doubt`. This does not
    /// weaken [`Self::finish_failed`], which still refuses a non-empty
    /// published/pending list.
    pub fn finish_recovered_rollback(&mut self, reason: &str) -> Result<()> {
        self.recheck_lock()?;
        self.verify_disk_state()?;
        match self.state.state {
            State::Active | State::InDoubt => {}
            other => {
                return Err(err(
                    ErrorKind::InvalidRequest,
                    format!(
                        "cannot finish a recovered rollback from state {other:?}; the leftover must be active or in_doubt"
                    ),
                ))
            }
        }
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(err(
                ErrorKind::InvalidRequest,
                "recovered rollback needs a non-blank reason",
            ));
        }
        let mut next = self.state.clone();
        next.state = State::Failed;
        next.stage = Stage::StoppedBeforeWrite;
        next.published.clear();
        next.pending.clear();
        next.last_error = Some(reason.to_string());
        self.store(next)
    }

    /// After explicit recovery has verified the candidate, logs, and
    /// integrity, record `complete`. Valid from `active` or `in_doubt`.
    /// Leftover pending intents are treated as resolved by that verification
    /// and are cleared. [`Self::finish_complete`] is unchanged and still
    /// requires an active operation with an empty pending list.
    pub fn finish_recovered_complete(&mut self, evidence: &CompletionEvidence) -> Result<()> {
        self.recheck_lock()?;
        self.verify_disk_state()?;
        match self.state.state {
            State::Active | State::InDoubt => {}
            other => {
                return Err(err(
                    ErrorKind::InvalidRequest,
                    format!(
                        "cannot finish a recovered complete from state {other:?}; the leftover must be active or in_doubt"
                    ),
                ))
            }
        }
        if !evidence.candidate_matches || !evidence.logs_recorded || !evidence.integrity_recorded {
            return Err(err(
                ErrorKind::InvalidRequest,
                "recovered complete needs the candidate comparison, the log append and the integrity update verified; use in_doubt otherwise",
            ));
        }
        let mut next = self.state.clone();
        next.pending.clear();
        for entry in &mut next.published {
            entry.done = true;
        }
        next.state = State::Complete;
        next.stage = Stage::Done;
        next.last_error = None;
        self.store(next)
    }

    /// Recheck "path → handle → identity" and that the immutable header is
    /// unchanged. Every mutation runs this first.
    fn recheck_lock(&self) -> Result<()> {
        recheck_path(&lock_path(&self.save_dir), &self.identity)?;
        let header = read_header(&self.file)?;
        if header != self.header {
            return Err(err(
                ErrorKind::PathReplaced,
                "the lock header changed while it was held; it is immutable and a change aborts the operation",
            ));
        }
        Ok(())
    }

    /// Re-read the state file once and require it to be the exact revision this
    /// holder read. Returns the validated raw bytes so the caller can build the
    /// pre-state snapshot from the same read instead of reading again.
    /// Missing, zero-byte, corrupt or replaced data fails closed; nothing is
    /// rebuilt or overwritten.
    fn verify_disk_state(&self) -> Result<Vec<u8>> {
        let path = state_path(&self.save_dir);
        let bytes = fs::read(&path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => err(
                ErrorKind::CorruptState,
                format!(
                    "{} disappeared while the lock was held; failing closed instead of rebuilding it",
                    path.display()
                ),
            ),
            _ => ctx(ErrorKind::Io, format!("read {}", path.display()), e),
        })?;
        let record = parse_record(&bytes)?;
        verify_record(&record, &self.header, &self.identity, &self.save_path)?;
        if record != self.state {
            return Err(err(
                ErrorKind::CorruptState,
                format!(
                    "the state on disk is revision {} but this holder read revision {}; failing closed instead of overwriting it",
                    record.revision, self.state.revision
                ),
            ));
        }
        Ok(bytes)
    }

    fn require_active(&self, what: &str) -> Result<()> {
        self.recheck_lock()?;
        if self.state.state != State::Active {
            return Err(err(
                ErrorKind::InvalidRequest,
                format!(
                    "cannot {what} from state {:?}; an operation must be active",
                    self.state.state
                ),
            ));
        }
        Ok(())
    }

    /// Stage, verify and publish a new state revision. Never truncates in place
    /// and never rebuilds a state it could not re-read first.
    fn store(&mut self, mut next: StateRecord) -> Result<()> {
        self.recheck_lock()?;
        if self.poisoned {
            return Err(err(
                ErrorKind::UnwritableState,
                "a previous state publish was linked but may not be durable; reopen the lock instead of continuing",
            ));
        }
        self.verify_disk_state()?;
        next.revision = self
            .state
            .revision
            .checked_add(1)
            .ok_or_else(|| err(ErrorKind::InvalidRequest, "the state revision overflowed"))?;
        next.updated_at = now();
        let (tmp, _) = stage_state(&self.save_dir, &mut next)?;
        let target = state_path(&self.save_dir);
        if let Err(e) = fs::rename(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(ctx(
                ErrorKind::Io,
                format!("rename {} -> {}", tmp.display(), target.display()),
                e,
            ));
        }
        // Readers already see the new revision, so adopt it here too.
        self.state = next;
        if let Err(e) = sync_dir(&self.save_dir) {
            self.poisoned = true;
            let kind = e.kind();
            return Err(err(
                kind,
                format!(
                    "the new state was renamed but the directory sync failed ({}); its durability is unknown and this holder must not continue",
                    e.detail()
                ),
            ));
        }
        Ok(())
    }

    /// `admit` pre-state evidence: the raw previous state plus the values a
    /// human needs after a failure. Written with `create_new`, synced, read
    /// back and its directory synced before `active` is written.
    ///
    /// The read-back and the later link are separate syscalls, so a
    /// non-cooperating writer between them is outside what this can promise.
    fn write_prestate(
        &self,
        operation_id: &str,
        evidence_root: &Path,
        evidence_dir: &Path,
    ) -> Result<()> {
        // One read: the bytes that were just validated are the bytes recorded,
        // so there is no second-read window between validation and the snapshot.
        let raw = self.verify_disk_state()?;
        let state_bytes = String::from_utf8(raw)
            .map_err(|e| ctx(ErrorKind::CorruptState, "the state is not valid UTF-8", e))?;
        let document = PrestateDocument {
            schema: SCHEMA,
            operation_id,
            captured_at: now(),
            state_revision: self.state.revision,
            state_checksum: self.state.checksum.clone(),
            state_bytes,
            lock_identity: self.identity.as_str().to_string(),
            save_path: self.state.save_path.clone(),
            prior_state: self.state.state,
            prior_stage: self.state.stage,
            prior_operation_id: self.state.operation_id.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&document)
            .map_err(|e| ctx(ErrorKind::Io, "encode the pre-state snapshot", e))?;

        ensure_evidence_dir(evidence_root, evidence_dir)?;
        let path = evidence_dir.join(format!("{operation_id}-prestate.json"));
        let written = (|| -> Result<()> {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|e| {
                    ctx(
                        ErrorKind::EvidenceFailed,
                        format!("create {}", path.display()),
                        e,
                    )
                })?;
            file.write_all(&bytes).map_err(|e| {
                ctx(
                    ErrorKind::EvidenceFailed,
                    format!("write {}", path.display()),
                    e,
                )
            })?;
            file.flush().map_err(|e| {
                ctx(
                    ErrorKind::EvidenceFailed,
                    format!("flush {}", path.display()),
                    e,
                )
            })?;
            file.sync_all().map_err(|e| {
                ctx(
                    ErrorKind::EvidenceFailed,
                    format!("sync {}", path.display()),
                    e,
                )
            })?;
            Ok(())
        })();
        written?;

        let readback = fs::read(&path).map_err(|e| {
            ctx(
                ErrorKind::EvidenceFailed,
                format!("read {}", path.display()),
                e,
            )
        })?;
        if readback != bytes {
            return Err(err(
                ErrorKind::EvidenceFailed,
                "the pre-state snapshot did not read back byte-identical",
            ));
        }
        // The file's directory entry must be durable before `active` is written.
        sync_dir(evidence_dir).map_err(|e| {
            err(
                ErrorKind::EvidenceFailed,
                format!(
                    "the pre-state directory {} could not be synced ({}); keeping the previous state and not writing active",
                    evidence_dir.display(),
                    e.detail()
                ),
            )
        })?;
        Ok(())
    }
}

/// The pre-operation snapshot document. Not a permanent history and not a
/// replacement for the D backup: it exists so a failure can be judged.
#[derive(Serialize)]
struct PrestateDocument<'a> {
    schema: u32,
    operation_id: &'a str,
    captured_at: String,
    state_revision: u64,
    state_checksum: String,
    state_bytes: String,
    lock_identity: String,
    save_path: String,
    prior_state: State,
    prior_stage: Stage,
    prior_operation_id: String,
}
