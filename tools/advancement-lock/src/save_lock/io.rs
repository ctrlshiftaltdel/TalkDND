//! State-file serialization, staging/publishing, fsync, and OS file-lock primitives.

use super::path::check_absolute;
use super::{
    counter, ctx, digest, err, nanos, state_path, AcquireOptions, ErrorKind, LockHeader,
    LockIdentity, Result, StateRecord, STATE_FILE,
};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

// ------------------------------------------------------------- state file ----

/// Serialize `record` with its checksum cleared, then fill the checksum in.
/// Verification runs the same normalization, so formatting alone never makes a
/// state invalid while any content change does.
pub fn reseal(record: &mut StateRecord) -> Result<()> {
    record.checksum.clear();
    let body = serde_json::to_vec_pretty(&*record)
        .map_err(|e| ctx(ErrorKind::Io, "encode the advancement state", e))?;
    record.checksum = digest(&body);
    Ok(())
}

pub(super) fn verify_checksum(record: &StateRecord) -> Result<()> {
    let stored = record.checksum.clone();
    let mut copy = record.clone();
    reseal(&mut copy)?;
    if copy.checksum != stored {
        return Err(err(
            ErrorKind::CorruptState,
            "the state checksum does not match its body; treating the state as unknown",
        ));
    }
    Ok(())
}

pub(super) fn parse_record(bytes: &[u8]) -> Result<StateRecord> {
    if bytes.is_empty() {
        return Err(err(
            ErrorKind::CorruptState,
            "the state file is zero bytes; this is unknown, never a first initialization",
        ));
    }
    serde_json::from_slice(bytes)
        .map_err(|e| ctx(ErrorKind::CorruptState, "parse the advancement state", e))
}

pub(super) fn parse_header(bytes: &[u8]) -> Result<LockHeader> {
    if bytes.is_empty() {
        return Err(err(
            ErrorKind::CorruptState,
            "the advancement lock has no header; a human must handle this outside the protocol",
        ));
    }
    serde_json::from_slice(bytes)
        .map_err(|e| ctx(ErrorKind::CorruptState, "parse the lock header", e))
}

pub(super) fn read_header(file: &File) -> Result<LockHeader> {
    let mut handle = file;
    handle
        .seek(SeekFrom::Start(0))
        .map_err(|e| ctx(ErrorKind::Io, "seek the advancement lock", e))?;
    let mut bytes = Vec::new();
    handle
        .read_to_end(&mut bytes)
        .map_err(|e| ctx(ErrorKind::Io, "read the advancement lock", e))?;
    parse_header(&bytes)
}

pub(super) fn temp_state_path(save_dir: &Path) -> PathBuf {
    save_dir.join(format!(
        "{STATE_FILE}.tmp-{}-{}-{}",
        std::process::id(),
        nanos(),
        counter()
    ))
}

/// Write and sync a temporary state file, then read it back and verify it.
/// Returns the temporary path; the caller decides whether to publish it.
pub(super) fn stage_state(save_dir: &Path, record: &mut StateRecord) -> Result<(PathBuf, Vec<u8>)> {
    reseal(record)?;
    let bytes = serde_json::to_vec_pretty(&*record)
        .map_err(|e| ctx(ErrorKind::Io, "encode the advancement state", e))?;
    let tmp = temp_state_path(save_dir);
    let staged = (|| -> Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| ctx(ErrorKind::Io, format!("create {}", tmp.display()), e))?;
        file.write_all(&bytes)
            .map_err(|e| ctx(ErrorKind::Io, format!("write {}", tmp.display()), e))?;
        file.flush()
            .map_err(|e| ctx(ErrorKind::Io, format!("flush {}", tmp.display()), e))?;
        file.sync_all()
            .map_err(|e| ctx(ErrorKind::Io, format!("sync {}", tmp.display()), e))?;
        Ok(())
    })();
    if let Err(e) = staged {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    let readback =
        fs::read(&tmp).map_err(|e| ctx(ErrorKind::Io, format!("read {}", tmp.display()), e))?;
    if readback != bytes {
        let _ = fs::remove_file(&tmp);
        return Err(err(
            ErrorKind::Io,
            "the staged state did not read back byte-identical",
        ));
    }
    Ok((tmp, bytes))
}

/// Publish the staged state for the first time **without overwriting**.
///
/// A hard link fails when the target exists, so a state created by another
/// process between the precheck and this call is never replaced. A filesystem
/// without hard links fails closed. If the directory entry cannot be synced
/// afterwards, the state may already be published: that is reported as
/// [`ErrorKind::StatePublishedNotDurable`] and never repaired automatically.
pub(super) fn publish_state(save_dir: &Path, tmp: &Path) -> Result<()> {
    let target = state_path(save_dir);
    match fs::hard_link(tmp, &target) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(err(
                ErrorKind::AlreadyInitialized,
                format!(
                    "{} appeared before this init published; refusing to overwrite it",
                    target.display()
                ),
            ))
        }
        Err(e) => {
            return Err(ctx(
                ErrorKind::Io,
                format!(
                    "link {} -> {} (this platform or filesystem cannot publish the state without overwriting it)",
                    tmp.display(),
                    target.display()
                ),
                e,
            ))
        }
    }
    if let Err(e) = fs::remove_file(tmp) {
        // Harmless: a leftover temp file is never read as the state.
        eprintln!(
            "advancement lock: could not remove the staged temp {} ({e}); it is ignored",
            tmp.display()
        );
    }
    match sync_dir(save_dir) {
        Ok(()) => Ok(()),
        Err(e) => Err(err(
            ErrorKind::StatePublishedNotDurable,
            format!(
                "{} may already be published, but its directory entry could not be synced ({}); its durability is unknown, this is not a success, and the protocol must not be repaired automatically",
                target.display(),
                e.detail()
            ),
        )),
    }
}

/// Whether this platform can sync a directory at all. It is a capability fact,
/// not a writable proof: even on a platform that can, the predicate still has
/// to pass.
pub fn dir_sync_supported() -> bool {
    cfg!(unix)
}

#[cfg(unix)]
pub(super) fn sync_dir(dir: &Path) -> Result<()> {
    let handle =
        File::open(dir).map_err(|e| ctx(ErrorKind::Io, format!("open {}", dir.display()), e))?;
    handle
        .sync_all()
        .map_err(|e| ctx(ErrorKind::Io, format!("sync {}", dir.display()), e))
}

#[cfg(not(unix))]
pub(super) fn sync_dir(dir: &Path) -> Result<()> {
    // There is no portable directory fsync. Returning success here would claim
    // a durability this platform cannot provide, so it fails closed instead.
    Err(err(
        ErrorKind::EvidenceFailed,
        format!(
            "this platform cannot sync the directory {}; directory durability is unverified, so no commit is allowed",
            dir.display()
        ),
    ))
}

/// The validated levels of `dir` below `root`, without touching the disk.
///
/// Refuses a non-normalized or relative path, `..`, `.`, a directory outside
/// the root, a non-UTF-8 component, and an empty relative path.
pub(super) fn relative_levels(
    root: &Path,
    dir: &Path,
    root_name: &str,
    dir_name: &str,
) -> Result<Vec<OsString>> {
    // Validate the *whole* paths losslessly, not only the components below the
    // root: a non-UTF-8 root would otherwise hide a non-UTF-8 `dir` behind
    // UTF-8 child names.
    for (path, name) in [(root, root_name), (dir, dir_name)] {
        if path.to_str().is_none() {
            return Err(err(
                ErrorKind::InvalidRequest,
                format!(
                    "{name} {} is not valid UTF-8; v1 cannot handle it losslessly",
                    path.display()
                ),
            ));
        }
    }
    check_absolute(root, root_name)?;
    check_absolute(dir, dir_name)?;
    let relative = dir.strip_prefix(root).map_err(|_| {
        err(
            ErrorKind::InvalidRequest,
            format!(
                "{dir_name} {} is outside {root_name} {}; it must be below it",
                dir.display(),
                root.display()
            ),
        )
    })?;
    let mut levels = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => {
                if name.to_str().is_none() {
                    return Err(err(
                        ErrorKind::InvalidRequest,
                        format!(
                            "{dir_name} {} has a component that is not valid UTF-8; v1 cannot handle it losslessly",
                            dir.display()
                        ),
                    ));
                }
                levels.push(name.to_os_string());
            }
            Component::CurDir
            | Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => {
                return Err(err(
                    ErrorKind::InvalidRequest,
                    format!(
                        "{dir_name} {} is not a plain path below {root_name} {}",
                        dir.display(),
                        root.display()
                    ),
                ))
            }
        }
    }
    if levels.is_empty() {
        return Err(err(
            ErrorKind::InvalidRequest,
            format!(
                "{dir_name} {} must be strictly below {root_name} {}",
                dir.display(),
                root.display()
            ),
        ));
    }
    Ok(levels)
}

/// Prepare `dir` below the trusted, already existing `root`, and make every
/// directory entry involved durable.
///
/// Every attempt walks **all** levels from `root` down to `dir`: a missing level
/// is created, and the parent entry of **every** level is synced whether that
/// level was just created or already existed. That is what makes a retry repair
/// an earlier failure instead of skipping the level that failed first. The root
/// itself must exist, be a real directory and be syncable; it is never created.
/// Any failure is [`ErrorKind::EvidenceFailed`] and nothing is written to the
/// state.
pub fn ensure_evidence_dir(root: &Path, dir: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(root).map_err(|e| {
        ctx(
            ErrorKind::EvidenceFailed,
            format!(
                "the evidence root {} must already exist; it is never created automatically",
                root.display()
            ),
            e,
        )
    })?;
    if meta.file_type().is_symlink() {
        return Err(err(
            ErrorKind::EvidenceFailed,
            format!(
                "the evidence root {} is a symlink; it must be a real directory",
                root.display()
            ),
        ));
    }
    if !meta.is_dir() {
        return Err(err(
            ErrorKind::EvidenceFailed,
            format!("the evidence root {} is not a directory", root.display()),
        ));
    }
    let levels = relative_levels(root, dir, "the evidence root", "the evidence directory")?;
    // The root must be syncable before anything is created below it.
    sync_dir(root).map_err(|e| {
        err(
            ErrorKind::EvidenceFailed,
            format!(
                "the evidence root {} cannot be synced ({}); nothing was created",
                root.display(),
                e.detail()
            ),
        )
    })?;

    let mut current = root.to_path_buf();
    for level in &levels {
        current.push(level);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(err(
                        ErrorKind::EvidenceFailed,
                        format!(
                            "{} is a symlink; the evidence path must be real directories",
                            current.display()
                        ),
                    ));
                }
                if !meta.is_dir() {
                    return Err(err(
                        ErrorKind::EvidenceFailed,
                        format!("{} is not a directory", current.display()),
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current).map_err(|e| {
                    ctx(
                        ErrorKind::EvidenceFailed,
                        format!("create {}", current.display()),
                        e,
                    )
                })?;
            }
            Err(e) => {
                return Err(ctx(
                    ErrorKind::EvidenceFailed,
                    format!("inspect {}", current.display()),
                    e,
                ))
            }
        }
        // Synced on every attempt, so an entry left behind by an earlier
        // failure is repaired rather than assumed.
        sync_parent_of(&current)?;
    }
    // The directory that will hold the pre-state file itself.
    sync_dir(dir).map_err(|e| {
        err(
            ErrorKind::EvidenceFailed,
            format!(
                "the evidence directory {} could not be synced ({}); stopping without writing active",
                dir.display(),
                e.detail()
            ),
        )
    })?;
    Ok(())
}

/// Sync the directory that contains `level`, so `level`'s entry is durable.
pub(super) fn sync_parent_of(level: &Path) -> Result<()> {
    let Some(parent) = level.parent() else {
        return Ok(());
    };
    sync_dir(parent).map_err(|e| {
        err(
            ErrorKind::EvidenceFailed,
            format!(
                "the directory entry of {} could not be synced ({}); stopping without writing active",
                level.display(),
                e.detail()
            ),
        )
    })
}

// ---------------------------------------------------------------- acquire ----

pub(super) fn acquire(file: &File, opts: &AcquireOptions) -> Result<()> {
    let deadline = Instant::now().checked_add(opts.timeout);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(()),
            Err(std::fs::TryLockError::WouldBlock) => {
                let expired = deadline.is_none_or(|deadline| Instant::now() >= deadline);
                if expired {
                    return Err(err(
                        ErrorKind::LockTimeout,
                        format!(
                            "another holder kept the advancement lock for {} ms; this operation does not delete, rewrite or take over the lock",
                            opts.timeout.as_millis()
                        ),
                    ));
                }
                let remaining = deadline
                    .map(|deadline| deadline.saturating_duration_since(Instant::now()))
                    .unwrap_or(Duration::ZERO);
                let pause = if opts.retry.is_zero() {
                    Duration::from_millis(1)
                } else {
                    opts.retry
                };
                std::thread::sleep(pause.min(remaining));
            }
            Err(std::fs::TryLockError::Error(e)) => {
                return Err(ctx(
                    ErrorKind::LockUnsupported,
                    "take the exclusive advancement lock",
                    e,
                ))
            }
        }
    }
}

pub(super) fn recheck_path(path: &Path, expected: &LockIdentity) -> Result<()> {
    let current = LockIdentity::of_path(path)?;
    if &current != expected {
        return Err(err(
            ErrorKind::PathReplaced,
            format!(
                "{} no longer names the locked file (expected {}, found {}); aborting before any write",
                path.display(),
                expected.as_str(),
                current.as_str()
            ),
        ));
    }
    Ok(())
}

pub(super) fn self_check_second_handle(path: &Path, expected: &LockIdentity) -> Result<()> {
    let second = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| ctx(ErrorKind::Io, format!("reopen {}", path.display()), e))?;
    let second_identity = LockIdentity::of_file(&second)?;
    if &second_identity != expected {
        return Err(err(
            ErrorKind::PathReplaced,
            "a second handle opened the path but not the locked file",
        ));
    }
    match second.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => Ok(()),
        Ok(()) => {
            let _ = second.unlock();
            Err(err(
                ErrorKind::LockUnsupported,
                "this platform or filesystem let a second handle take an exclusive lock on the same file; the advancement lock cannot be trusted here",
            ))
        }
        Err(std::fs::TryLockError::Error(e)) => Err(ctx(
            ErrorKind::LockUnsupported,
            "self-check a second exclusive lock",
            e,
        )),
    }
}

// ------------------------------------------------------------------- init ----
