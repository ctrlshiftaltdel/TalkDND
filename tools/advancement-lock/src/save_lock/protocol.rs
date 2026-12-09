//! Advancement protocol initialization, lock opening, read-only verification, and hold tracking.

use super::guard::AdvancementLock;
use super::io::{
    acquire, parse_record, publish_state, read_header, recheck_path, self_check_second_handle,
    stage_state, verify_checksum,
};
use super::path::derive_save_path;
use super::{
    ctx, err, lock_path, new_save_id, now, state_path, ErrorKind, InitOptions, InitOutcome,
    LockHeader, LockIdentity, OpenOptions, Result, Stage, State, StateRecord, COPY_LIMITATION,
    SCHEMA,
};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Explicit initialization: the only way the two fixed files are ever created.
///
/// Refuses when either file exists (including zero-byte). Creates the lock with
/// `create_new`, locks that same handle, proves a second handle cannot lock it,
/// checks the path still names the locked file, writes the one immutable
/// header, stages and verifies `state=ready`, rechecks the path and only then
/// publishes the state with a hard link that cannot overwrite an existing one.
pub fn init(root: &Path, save_dir: &Path, opts: &InitOptions<'_>) -> Result<InitOutcome> {
    let save_path = derive_save_path(root, save_dir)?;
    let lock_file = lock_path(save_dir);
    let state_file = state_path(save_dir);

    for path in [&lock_file, &state_file] {
        match fs::symlink_metadata(path) {
            Ok(_) => {
                return Err(err(
                    ErrorKind::AlreadyInitialized,
                    format!(
                    "{} already exists; init never takes over, rewrites or removes protocol files",
                    path.display()
                ),
                ))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(ctx(ErrorKind::Io, format!("inspect {}", path.display()), e)),
        }
    }

    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&lock_file)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => err(
                ErrorKind::AlreadyInitialized,
                format!(
                    "{} was created by another initializer; init never takes over",
                    lock_file.display()
                ),
            ),
            _ => ctx(ErrorKind::Io, format!("create {}", lock_file.display()), e),
        })?;
    acquire(&file, &opts.acquire)?;

    if let Some(hook) = opts.hooks.after_create {
        hook(&lock_file);
    }

    let identity = LockIdentity::of_file(&file)?;
    recheck_path(&lock_file, &identity)?;
    self_check_second_handle(&lock_file, &identity)?;
    recheck_path(&lock_file, &identity)?;

    let created_at = now();
    let header = LockHeader {
        schema: SCHEMA,
        save_id: new_save_id(&save_path),
        created_at: created_at.clone(),
    };
    let header_bytes = serde_json::to_vec_pretty(&header)
        .map_err(|e| ctx(ErrorKind::Io, "encode the lock header", e))?;
    // The one and only write to the lock file, through the locked handle.
    {
        let mut handle = &file;
        handle
            .write_all(&header_bytes)
            .map_err(|e| ctx(ErrorKind::Io, format!("write {}", lock_file.display()), e))?;
        handle
            .flush()
            .map_err(|e| ctx(ErrorKind::Io, format!("flush {}", lock_file.display()), e))?;
    }
    file.sync_all()
        .map_err(|e| ctx(ErrorKind::Io, format!("sync {}", lock_file.display()), e))?;

    let mut record = StateRecord {
        schema: SCHEMA,
        revision: 1,
        checksum: String::new(),
        save_id: header.save_id.clone(),
        operation_id: String::new(),
        state: State::Ready,
        stage: Stage::Init,
        lock_identity: identity.as_str().to_string(),
        save_path: save_path.clone(),
        published: Vec::new(),
        pending: Vec::new(),
        backup_dir: None,
        candidate_dir: None,
        last_error: None,
        created_at: created_at.clone(),
        updated_at: created_at,
    };
    let (tmp, _) = stage_state(save_dir, &mut record)?;

    if let Some(hook) = opts.hooks.before_publish {
        hook(&lock_file);
    }

    if let Err(e) = recheck_path(&lock_file, &identity) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = publish_state(save_dir, &tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }

    Ok(InitOutcome {
        header,
        state: record,
    })
}

// ------------------------------------------------------------------- open ----

thread_local! {
    static HELD_SAVES: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Stable key for "does this process currently hold the SAVE lock on this save?"
///
/// Canonicalize when possible so a Windows `\\?\` path and its ordinary
/// spelling compare as the same hold. This is only an in-process order
/// guard, not a second lock.
pub(super) fn hold_key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| crate::absolute_path(path))
}

pub(super) fn remember_held(save_dir: &Path) {
    let key = hold_key(save_dir);
    HELD_SAVES.with(|held| held.borrow_mut().push(key));
}

pub(super) fn forget_held(save_dir: &Path) {
    let key = hold_key(save_dir);
    HELD_SAVES.with(|held| {
        let mut held = held.borrow_mut();
        if let Some(index) = held.iter().rposition(|path| path == &key) {
            held.remove(index);
        }
    });
}

/// Whether this process currently holds a v1 SAVE lock on `save_dir`.
///
/// Used by checkpoint / migrate, the integrity audit, and log appends to
/// refuse the reverse lock order on a protocol-enabled save. This is an
/// in-process guard, not a second lock and not content protection.
pub fn is_save_lock_held(save_dir: &Path) -> bool {
    let key = hold_key(save_dir);
    HELD_SAVES.with(|held| held.borrow().iter().any(|path| path == &key))
}

/// Take the lock for a normal operation and validate the protocol.
///
/// Opens the lock without `create`, takes the OS lock on that same handle,
/// rechecks the path identity, opens the state without `create`, validates
/// schema, checksum, `save_id`, the derived `save_path`, lock identity and the
/// `ready` invariants, and walks the whole directory. Any failure is a
/// fail-closed error; nothing is repaired.
pub fn open(root: &Path, save_dir: &Path, opts: &OpenOptions) -> Result<AdvancementLock> {
    let save_path = derive_save_path(root, save_dir)?;
    let lock_file = lock_path(save_dir);
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock_file)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => err(
                ErrorKind::NotInitialized,
                format!(
                    "{} does not exist; run init explicitly. Normal operation never creates protocol files",
                    lock_file.display()
                ),
            ),
            _ => ctx(ErrorKind::Io, format!("open {}", lock_file.display()), e),
        })?;
    acquire(&file, &opts.acquire)?;

    let identity = LockIdentity::of_file(&file)?;
    recheck_path(&lock_file, &identity)?;
    let header = read_header(&file)?;
    if header.schema != SCHEMA {
        return Err(err(
            ErrorKind::CorruptState,
            format!(
                "the lock header schema is {} but this build understands {SCHEMA}",
                header.schema
            ),
        ));
    }

    let state_file = state_path(save_dir);
    let bytes = fs::read(&state_file).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => err(
            ErrorKind::CorruptState,
            format!(
                "{} is missing while the lock exists; this is unknown, never a first initialization",
                state_file.display()
            ),
        ),
        _ => ctx(ErrorKind::Io, format!("read {}", state_file.display()), e),
    })?;
    let record = parse_record(&bytes)?;
    verify_record(&record, &header, &identity, &save_path)?;
    enumerate(save_dir)?;

    remember_held(save_dir);
    Ok(AdvancementLock {
        save_dir: save_dir.to_path_buf(),
        save_path,
        file,
        identity,
        header,
        state: record,
        poisoned: false,
    })
}

/// The pure state-variant writable rules, shared by a held commit
/// ([`AdvancementLock::check_writable`], which adds the holder checks) and
/// the read-only protocol verifier below.
pub(super) fn check_state_writable(state: &StateRecord) -> Result<()> {
    match state.state {
        State::Ready => Ok(()),
        State::Complete
            if state.pending.is_empty() && state.published.iter().all(|entry| entry.done) =>
        {
            Ok(())
        }
        State::Complete => Err(err(
            ErrorKind::UnwritableState,
            "complete with a pending intent or an unfinished publish is a contradiction; treat it as in_doubt",
        )),
        State::Failed
            if state.published.is_empty()
                && state.pending.is_empty()
                && state.stage == Stage::StoppedBeforeWrite =>
        {
            Ok(())
        }
        State::Failed => Err(err(
            ErrorKind::UnwritableState,
            "failed records published or intended work; treat it as in_doubt",
        )),
        State::Active => Err(err(
            ErrorKind::UnwritableState,
            "a previous operation never finished (active); a human must recover from the D backup",
        )),
        State::InDoubt => Err(err(
            ErrorKind::UnwritableState,
            "the previous operation published partially or is unknown (in_doubt); a human must recover from the D backup",
        )),
    }
}

/// Verify the protocol for a non-locking observer (the read-only preview).
///
/// Applies the same authoritative rules a commit applies when it opens the
/// protocol — the derived save path, the lock file's identity against the
/// recorded one, the strict lock header and its schema, the state record's
/// schema/revision/required fields, the checksum under [`reseal`]'s
/// normalization, the `ready` invariant, the `save_id` match and the
/// writable state-variant rules — but it never acquires the OS lock, never
/// writes and never repairs anything. An observation is not a commit
/// authorization (§2.7): a commit still re-verifies under the SAVE lock.
pub fn verify_protocol_read_only(root: &Path, save_dir: &Path) -> Result<()> {
    let save_path = derive_save_path(root, save_dir)?;
    let lock_file = lock_path(save_dir);
    let file = fs::File::open(&lock_file).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => err(
            ErrorKind::NotInitialized,
            format!(
                "{} does not exist; the protocol is not initialized for this save",
                lock_file.display()
            ),
        ),
        _ => ctx(ErrorKind::Io, format!("open {}", lock_file.display()), e),
    })?;
    let identity = LockIdentity::of_file(&file)?;
    let header = read_header(&file)?;
    if header.schema != SCHEMA {
        return Err(err(
            ErrorKind::CorruptState,
            format!(
                "the lock header schema is {} but this build understands {SCHEMA}",
                header.schema
            ),
        ));
    }
    let state_file = state_path(save_dir);
    let bytes = fs::read(&state_file).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => err(
            ErrorKind::CorruptState,
            format!(
                "{} is missing while the lock exists; this is unknown, never a first initialization",
                state_file.display()
            ),
        ),
        _ => ctx(ErrorKind::Io, format!("read {}", state_file.display()), e),
    })?;
    let record = parse_record(&bytes)?;
    verify_record(&record, &header, &identity, &save_path)?;
    check_state_writable(&record)
}

/// Walk every entry of `dir` and propagate an error from any of them. Reading
/// only the iterator would not prove the directory can be listed.
pub(super) fn enumerate(dir: &Path) -> Result<()> {
    let entries = fs::read_dir(dir).map_err(|e| {
        ctx(
            ErrorKind::CorruptState,
            format!("enumerate {}", dir.display()),
            e,
        )
    })?;
    for entry in entries {
        entry.map_err(|e| {
            ctx(
                ErrorKind::CorruptState,
                format!("read a directory entry of {}", dir.display()),
                e,
            )
        })?;
    }
    Ok(())
}

pub(super) fn verify_record(
    record: &StateRecord,
    header: &LockHeader,
    identity: &LockIdentity,
    save_path: &str,
) -> Result<()> {
    if record.schema != SCHEMA {
        return Err(err(
            ErrorKind::CorruptState,
            format!(
                "the state schema is {} but this build understands {SCHEMA}",
                record.schema
            ),
        ));
    }
    if record.revision == 0 {
        return Err(err(ErrorKind::CorruptState, "the state revision is 0"));
    }
    if record.save_id.is_empty()
        || record.lock_identity.is_empty()
        || record.save_path.is_empty()
        || record.created_at.is_empty()
        || record.updated_at.is_empty()
    {
        return Err(err(
            ErrorKind::CorruptState,
            "the state is missing a required identity field",
        ));
    }
    verify_checksum(record)?;
    if record.state == State::Ready
        && (record.stage != Stage::Init
            || !record.pending.is_empty()
            || !record.published.is_empty())
    {
        return Err(err(
            ErrorKind::CorruptState,
            "a ready state must have stage init and no pending or published entries; a self-consistent checksum does not make a contradiction valid",
        ));
    }
    if record.save_id != header.save_id {
        return Err(err(
            ErrorKind::IdentityMismatch,
            "the state save_id does not match the lock header",
        ));
    }
    if record.save_path != save_path {
        return Err(err(
            ErrorKind::SavePathMismatch,
            format!(
                "the state records save_path {:?} but this save is {:?}. {}",
                record.save_path, save_path, COPY_LIMITATION
            ),
        ));
    }
    let stored = LockIdentity::parse(&record.lock_identity).ok_or_else(|| {
        err(
            ErrorKind::CorruptState,
            "the recorded lock_identity has an unknown shape",
        )
    })?;
    if &stored != identity {
        return Err(err(
            ErrorKind::IdentityMismatch,
            "the current lock file is not the lock that wrote this state; this only proves it is a different file, not which copy is newer",
        ));
    }
    Ok(())
}

// ------------------------------------------------------------------- lock ----
