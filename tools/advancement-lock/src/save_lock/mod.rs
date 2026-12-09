//! Cooperative advancement lock for one save slot — design v1.
//!
//! This module implements §2 of `docs/ADVANCEMENT-LOCK-DESIGN.md`: two fixed
//! files in `Saves/<slot>/`, one explicit initializer, one atomic state file,
//! one writable predicate and bounded lock acquisition. It lives in the shared
//! `advancement-lock` crate so `talkdnd` and `combat-sim` take the same SAVE
//! lock (decision #292, `ADV-P1-1b`). Ordinary writers use
//! [`AdvancementLock::check_ordinary_write`]; a D commit must still use
//! [`AdvancementLock::check_writable`]. This module does not implement the D
//! stage machine, does not change the save schema, and does not auto-init.
//!
//! ## The two fixed files
//!
//! * `.talkdnd.advancement.lock` — created **only** by [`init`] with
//!   `create_new`, locked through the same handle it was created with, given
//!   exactly one immutable header, and then never removed, renamed or
//!   rewritten. Its existence means "the protocol is initialized", never
//!   "the state is clean".
//! * `.talkdnd.advancement.state` — the only authority for whether a normal
//!   write may start. It is never truncated in place: every update writes a
//!   unique same-directory temporary file, `sync_all`s it, re-reads it, links
//!   it into place without overwriting and syncs the parent directory. A
//!   missing, zero-byte or checksum-invalid state is UNKNOWN and fails closed;
//!   it is never treated as a fresh initialization and never rebuilt.
//!
//! ## Save identity comes from the caller's root, not from a string
//!
//! [`init`] and [`open`] take the trusted repository `root` and the actual
//! `save_dir`; the library derives the recorded `save_path` itself (normalized
//! POSIX, relative to `root`) and refuses a save outside the root, a symlinked
//! component, `..`, `.` or an ambiguous textual form. A caller cannot claim a
//! path the save does not have.
//!
//! ## The writable predicate
//!
//! [`AdvancementLock::check_writable`] is the only "may start a normal write"
//! answer, and it re-reads the on-disk state first. It accepts `ready`,
//! `complete` with no pending intent and every publish finished, and `failed`
//! that provably stopped before any target write. `active` and `in_doubt`
//! always refuse. [`AdvancementLock::finish_complete`] refuses unless the
//! caller states that the candidate comparison, the log append and the
//! integrity update all completed and no intent is pending;
//! [`AdvancementLock::finish_failed`] refuses once anything was published or
//! intended. Partial or unclear work is only ever `in_doubt`.
//!
//! Every mutation re-reads the state file and validates it (existence, parse,
//! checksum, schema, `save_id`, derived `save_path`, lock identity) and
//! requires it to equal the revision this holder read. A deleted, zero-byte,
//! corrupt or replaced state fails closed before the temporary file is staged:
//! nothing is renamed, nothing is rebuilt. The read and the later link are two
//! syscalls, so a non-cooperating writer in between is still outside what this
//! protocol can promise.
//!
//! ## Bounded acquisition
//!
//! Acquisition is `try_lock` in a bounded loop ([`AcquireOptions`], five
//! seconds by default). A timeout fails closed: the waiter never deletes the
//! lock, never rewrites the header and never takes over. Only the platform's
//! "already locked" answer counts as contention; any other error fails closed.
//! [`init`] additionally proves that a second handle on the same file cannot
//! take the lock, so a filesystem whose lock API does not enforce exclusion is
//! refused. That self-check proves **this client's** lock API only: it does not
//! identify a network share, FUSE mount or sync folder, and this library has no
//! admission gate that could refuse one.
//!
//! ## Copying and moving a save
//!
//! v1 does **not** support advancement commits for a copied or moved save. The
//! state records the derived `save_path` and the identity of the lock file. A
//! save whose path changed is refused with [`ErrorKind::SavePathMismatch`]; a
//! save copied with the same relative path is normally refused with
//! [`ErrorKind::IdentityMismatch`]. A whole-disk image that preserves both the
//! relative path and the file identity **may not be detectable**, and nothing
//! here claims otherwise: a human must confirm. There is no `adopt`, no
//! rebinding and no automatic repair.
//!
//! ## Not promised
//!
//! Multi-file atomicity, elimination of TOCTOU, cooperation from old binaries,
//! external editors or sync clients, network-filesystem semantics, durable
//! directory entries on platforms without directory `fsync` (Windows), replay
//! detection for a self-consistent older state without an external anchor,
//! `resume`/`abort`, the D stage machine and the recovery work record. A
//! `PASS` in a test only proves the synthetic fixture, not that a real save is
//! safe.
//!
//! ## Platform notes
//!
//! * Unix (Linux, macOS): the lock file identity is `dev` + `ino`, so a
//!   replaced path is detected exactly. Directory `fsync` is attempted and its
//!   error is reported.
//! * Windows: the stable standard library exposes no file index, so the
//!   identity is a best-effort creation time, read from a handle on both sides
//!   of the comparison. Size and write time cannot be part of it: writing the
//!   immutable header changes them. A replacement or copy that also preserves
//!   the creation time may go unnoticed, so a same-relative-path copy is not
//!   claimed to be detectable there.
//! * Windows also has no directory `fsync`. [`init`] still publishes the state
//!   (a hard link cannot be undone), but it returns
//!   [`ErrorKind::StatePublishedNotDurable`] instead of `Ok`: the state may
//!   already be published, its durability is unknown, and it must not be
//!   repaired automatically. [`AdvancementLock::check_writable`] then refuses
//!   every commit on such a platform, so local advancement commits are **not
//!   supported** on Windows in v1. That capability is not a writable proof.
//! * Network shares, FUSE and sync folders are unsupported and unverified.
//!   Nothing in this build detects them.

use std::fs::{self, File};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The only protocol schema this build understands. Anything else fails closed.
pub const SCHEMA: u32 = 1;
/// Default bound for acquiring the lock.
pub const DEFAULT_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);
/// Shared wording for the copy/move limitation (also used in error messages).
pub const COPY_LIMITATION: &str = "v1 does not support advancement commits for a copied or moved save; \
restore the original path or wait for a later task. A whole-disk image that keeps the same relative \
path and file identity may not be detectable, so a human must confirm.";

const RETRY_INTERVAL: Duration = Duration::from_millis(20);

// ------------------------------------------------------------------ error ----

/// Why an operation was refused. Every variant is a fail-closed outcome; none
/// of them means "probably fine".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// `init` found the lock or the state (even zero-byte) already present.
    AlreadyInitialized,
    /// A normal operation found no lock file. Normal operation never creates it.
    NotInitialized,
    /// Another holder kept the lock for the whole deadline.
    LockTimeout,
    /// The platform or filesystem did not enforce an exclusive lock.
    LockUnsupported,
    /// The path no longer names the file this handle locked.
    PathReplaced,
    /// `save_id` or `lock_identity` does not match the current files.
    IdentityMismatch,
    /// `save_path` differs: a copied or moved save.
    SavePathMismatch,
    /// Missing, zero-byte, unparseable or checksum-invalid protocol data.
    CorruptState,
    /// The state exists but the writable predicate refuses it.
    UnwritableState,
    /// The state was published but its directory entry could not be synced, so
    /// its durability is unknown. Never repair this automatically.
    StatePublishedNotDurable,
    /// The pre-operation snapshot could not be created, synced or verified.
    EvidenceFailed,
    /// The caller asked for something the protocol does not allow.
    InvalidRequest,
    /// Any other I/O or encoding failure.
    Io,
}

impl ErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::AlreadyInitialized => "already_initialized",
            ErrorKind::NotInitialized => "not_initialized",
            ErrorKind::LockTimeout => "lock_timeout",
            ErrorKind::LockUnsupported => "lock_unsupported",
            ErrorKind::PathReplaced => "path_replaced",
            ErrorKind::IdentityMismatch => "identity_mismatch",
            ErrorKind::SavePathMismatch => "save_path_mismatch",
            ErrorKind::CorruptState => "corrupt_state",
            ErrorKind::UnwritableState => "unwritable_state",
            ErrorKind::StatePublishedNotDurable => "state_published_not_durable",
            ErrorKind::EvidenceFailed => "evidence_failed",
            ErrorKind::InvalidRequest => "invalid_request",
            ErrorKind::Io => "io",
        }
    }
}

#[derive(Debug)]
pub struct Error {
    kind: ErrorKind,
    detail: String,
}

impl Error {
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.kind.as_str(), self.detail)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

pub(super) fn err(kind: ErrorKind, detail: impl Into<String>) -> Error {
    Error {
        kind,
        detail: detail.into(),
    }
}

pub(super) fn ctx(
    kind: ErrorKind,
    what: impl std::fmt::Display,
    source: impl std::fmt::Display,
) -> Error {
    err(kind, format!("{what}: {source}"))
}

// ------------------------------------------------------------------ types ----

/// The five v1 states. The name never replaces the predicate conditions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ready,
    Active,
    Complete,
    Failed,
    InDoubt,
}

/// Where an operation stopped. `StoppedBeforeWrite` is what makes `failed`
/// distinguishable from `in_doubt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Init,
    Admit,
    Backup,
    Candidate,
    Publish,
    Logs,
    Done,
    StoppedBeforeWrite,
}

/// The immutable lock header. Written once, by `init`, through the locked
/// handle; never rewritten.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockHeader {
    pub schema: u32,
    pub save_id: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Published {
    pub path: String,
    pub before: String,
    pub after: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pending {
    pub path: String,
    pub before: String,
    pub after: String,
}

/// The single authoritative state document.
///
/// Every field is required and unknown fields are rejected, so a missing or
/// future field fails closed instead of being silently defaulted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateRecord {
    pub schema: u32,
    pub revision: u64,
    pub checksum: String,
    pub save_id: String,
    pub operation_id: String,
    pub state: State,
    pub stage: Stage,
    pub lock_identity: String,
    pub save_path: String,
    pub published: Vec<Published>,
    pub pending: Vec<Pending>,
    pub backup_dir: Option<String>,
    pub candidate_dir: Option<String>,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// A lock file's identity as the current platform can express it.
///
/// The encoded form is what the state stores, so a state written on one
/// platform never matches a lock file on another (a cross-platform copy is a
/// copy and must be refused).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockIdentity(String);

impl LockIdentity {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Parse and validate the encoded form. An unrecognized shape is rejected
    /// instead of being compared loosely.
    pub fn parse(raw: &str) -> Option<LockIdentity> {
        let mut parts = raw.split(':');
        let tag = parts.next()?;
        let expected = match tag {
            "unix" => 3,
            "windows" => 2,
            "generic" => 3,
            _ => return None,
        };
        let mut count = 1;
        for part in parts {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            count += 1;
        }
        if count != expected {
            return None;
        }
        Some(LockIdentity(raw.to_string()))
    }

    pub(super) fn of_file(file: &File) -> Result<LockIdentity> {
        let meta = file
            .metadata()
            .map_err(|e| ctx(ErrorKind::Io, "stat the advancement lock handle", e))?;
        identity_of(&meta)
    }

    pub(super) fn of_path(path: &Path) -> Result<LockIdentity> {
        // Derive the identity from a handle so both sides of every comparison
        // use the same platform query. A path-only query can report a different
        // value than the handle on Windows.
        let file = File::open(path).map_err(|e| {
            ctx(
                ErrorKind::PathReplaced,
                format!("open {}", path.display()),
                e,
            )
        })?;
        LockIdentity::of_file(&file)
    }
}

#[cfg(unix)]
pub(super) fn identity_of(meta: &fs::Metadata) -> Result<LockIdentity> {
    use std::os::unix::fs::MetadataExt;
    Ok(LockIdentity(format!("unix:{}:{}", meta.dev(), meta.ino())))
}

#[cfg(windows)]
pub(super) fn identity_of(meta: &fs::Metadata) -> Result<LockIdentity> {
    use std::os::windows::fs::MetadataExt;
    // The standard library still has no stable file index on Windows, so this
    // is a best-effort identity: the creation time only. Size and write time
    // change when the immutable header is written, so they cannot identify a
    // file. A replacement or copy that also preserves the creation time may go
    // unnoticed; the module and design documents say so.
    Ok(LockIdentity(format!("windows:{}", meta.creation_time())))
}

#[cfg(not(any(unix, windows)))]
pub(super) fn identity_of(_meta: &fs::Metadata) -> Result<LockIdentity> {
    Err(err(
        ErrorKind::LockUnsupported,
        "this platform has no lock-file identity this build can verify",
    ))
}

/// Bound and retry interval for taking the lock. Tests inject short values.
#[derive(Debug, Clone, Copy)]
pub struct AcquireOptions {
    pub timeout: Duration,
    pub retry: Duration,
}

impl Default for AcquireOptions {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_ACQUIRE_TIMEOUT,
            retry: RETRY_INTERVAL,
        }
    }
}

/// Synthetic-test injection points for [`init`]. Production callers leave both
/// `None`; the callbacks only run between the identity rechecks that §2.3
/// already requires, so they cannot skip one.
#[derive(Default)]
pub struct InitHooks<'a> {
    pub after_create: Option<&'a dyn Fn(&Path)>,
    pub before_publish: Option<&'a dyn Fn(&Path)>,
}

pub struct InitOptions<'a> {
    pub acquire: AcquireOptions,
    pub hooks: InitHooks<'a>,
}

impl<'a> InitOptions<'a> {
    pub fn new() -> Self {
        Self {
            acquire: AcquireOptions::default(),
            hooks: InitHooks::default(),
        }
    }
}

impl Default for InitOptions<'_> {
    fn default() -> Self {
        Self::new()
    }
}

pub struct OpenOptions {
    pub acquire: AcquireOptions,
}

impl OpenOptions {
    pub fn new() -> Self {
        Self {
            acquire: AcquireOptions::default(),
        }
    }
}

impl Default for OpenOptions {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug)]
pub struct InitOutcome {
    pub header: LockHeader,
    pub state: StateRecord,
}

/// What the caller must have verified before `complete` may be written.
#[derive(Debug, Clone, Copy, Default)]
pub struct CompletionEvidence {
    pub candidate_matches: bool,
    pub logs_recorded: bool,
    pub integrity_recorded: bool,
}

// -------------------------------------------------------------- utilities ----

pub use crate::{lock_path, state_path, LOCK_FILE, STATE_FILE};

pub(super) fn now() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// Compute a SHA-256 fingerprint for an on-disk preimage.
pub fn digest(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

pub(super) fn counter() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

pub(super) fn nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

/// A random-looking but not secret identifier. It only has to be unique for
/// one save; it is not a capability and it authenticates nothing.
pub(super) fn new_save_id(save_path: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"talkdnd-advancement-save-id-v1");
    hasher.update(save_path.as_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(nanos().to_le_bytes());
    hasher.update(counter().to_le_bytes());
    format!("{:x}", hasher.finalize())
}

mod guard;
mod io;
mod path;
mod protocol;

#[cfg(test)]
mod tests;

pub use guard::AdvancementLock;
pub use io::{dir_sync_supported, ensure_evidence_dir, reseal};
pub use protocol::{init, is_save_lock_held, open, verify_protocol_read_only};
