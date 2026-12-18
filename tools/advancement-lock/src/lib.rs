//! Shared advancement-protocol control files, the cross-CLI transition gate,
//! and the SAVE lock primitive.
//!
//! The advancement protocol (see `docs/ADVANCEMENT-LOCK-DESIGN.md`) owns two
//! fixed control files inside one save slot:
//!
//! * `.talkdnd.advancement.lock` — the stable lock file / initialisation mark;
//! * `.talkdnd.advancement.state` — the only authoritative protocol state.
//!
//! This crate is the single home for those names, for the **transition gate**
//! that `talkdnd` and `combat-sim` share (decision #292, `ADV-P1-1pre`), and
//! for the SAVE lock primitive itself (`ADV-P1-1b`). Neither binary may grow
//! its own copy of the semantics: a save that has either control file has
//! adopted the protocol, and every save-writing entry that has not adopted it
//! must fail closed instead of writing. Adopted writers acquire the SAVE lock
//! from this crate (`open` + `check_ordinary_write`) before writing.
//!
//! The transition gate (`has_protocol`, `check_save`, the writer registry)
//! still only answers presence and classifies entries; it does not acquire the
//! lock. The D commit flow and auto-init are not implemented here. Ordinary
//! writers must not call [`check_writable`], which requires directory sync and
//! would refuse every ordinary write on Windows.
//!
//! Fail-closed rules for the gate:
//!
//! * presence is decided with `symlink_metadata`, so a dangling or otherwise
//!   unreadable control file still counts as present;
//! * any metadata error other than "not found" counts as present;
//! * nothing in the gate creates a control file. A save without one keeps its
//!   existing behaviour.

// No module in this crate needs raw pointers or FFI. Anything that does has
// to arrive with an explicit, reviewed exception instead of appearing quietly.
#![forbid(unsafe_code)]
// Panic paths are audited: a `unwrap()` that can fire outside tests turns a
// single CLI command into an aborted process, and in the planned long-lived
// service into a dead server. `expect` with a stated invariant stays allowed.
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

use std::fmt;
use std::fs;
use std::io::ErrorKind as IoErrorKind;
use std::path::{Path, PathBuf};

/// Fixed lock file name inside one save slot.
pub const LOCK_FILE: &str = ".talkdnd.advancement.lock";
/// Fixed state file name inside one save slot.
pub const STATE_FILE: &str = ".talkdnd.advancement.state";

/// One line every affected command shows in `--help`, and the wording the
/// player-facing documentation repeats.
pub const REFUSAL_HELP: &str =
    "存档启用成长协议（.talkdnd.advancement.lock / .talkdnd.advancement.state）后，尚未接入成长协议的写命令以退出码 1 拒绝执行且不写任何目标文件。已接入的 talkdnd 与 combat-sim 写命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时同样以退出码 1 拒绝且不写任何目标文件（接入期对缺失 state 的保守处理，不自动初始化）。`combat-sim` 的 content import / pack build|release 仅在 `--out` 指向已启用协议的存档内时取 SAVE 锁；`--out` 在存档外时按存档外写入允许；`pack build|release --dry-run` 只读。只读命令与 `guard`/`secret list` 的缓存写入仍可用，不取 SAVE 锁。`start` 的用户数据/迁移写入取 SAVE 锁；其 digest/缓存仍是控制元数据，不单独取 SAVE 锁，但锁不可用时整条命令拒绝，也不写 digest/缓存。没有协议文件的存档保持既有行为。";

/// `--help` wording for a group-A command that only writes (no read-only form).
pub const ADOPTED_WRITE_HELP: &str =
    "存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。";

/// `--help` wording for a group-A family that has both write and read-only forms.
pub const ADOPTED_WRITE_MIXED_HELP: &str =
    "存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。";

/// `--help` wording for a content command whose `--out` may land inside a save.
pub const ADOPTED_OUT_HELP: &str =
    "存档启用成长协议后，当 --out 指向已启用协议的存档内时，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。--out 在任何存档之外时按存档外写入允许。没有协议文件的存档保持既有行为，不自动初始化。";

/// `--help` wording for `content pack build|release`, which also have `--dry-run`.
pub const ADOPTED_OUT_MIXED_HELP: &str =
    "存档启用成长协议后，当 --out 指向已启用协议的存档内时，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；--dry-run 只读仍可用；--out 在任何存档之外时按存档外写入允许。没有协议文件的存档保持既有行为，不自动初始化。";

/// The lock file path inside `save_dir`.
pub fn lock_path(save_dir: &Path) -> PathBuf {
    save_dir.join(LOCK_FILE)
}

/// The state file path inside `save_dir`.
pub fn state_path(save_dir: &Path) -> PathBuf {
    save_dir.join(STATE_FILE)
}

/// Marker file at the top of a play folder (shipped in the release).
pub const ROOT_MARKER: &str = ".talkdnd-root";

/// A play folder: has the marker, or the classic `AGENTS.md` + `Saves/` pair.
///
/// Both CLIs use this so `combat-sim` can call [`open`] without depending on
/// `talkdnd`.
pub fn is_play_root(path: &Path) -> bool {
    path.join(ROOT_MARKER).is_file()
        || (path.join("AGENTS.md").is_file() && path.join("Saves").is_dir())
}

/// The play folder that contains `save_dir`, if one can be found by walking
/// ancestors. The returned path is the ancestor as it appears in `save_dir`
/// (absolute, not canonicalized), so [`open`] can derive the recorded
/// `save_path` without introducing `.` / `..`.
pub fn play_root_for_save(save_dir: &Path) -> Option<PathBuf> {
    let absolute = if save_dir.is_absolute() {
        save_dir.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(save_dir)
    };
    for dir in absolute.ancestors() {
        if is_play_root(dir) {
            return Some(dir.to_path_buf());
        }
    }
    None
}

/// Make `path` absolute by prefixing the current directory. Does not resolve
/// `.` / `..` or follow symlinks: the SAVE lock refuses those spellings.
pub fn absolute_path(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

fn present(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(_) => true,
        Err(err) if err.kind() == IoErrorKind::NotFound => false,
        // Unreadable metadata is not proof of absence: fail closed.
        Err(_) => true,
    }
}

/// True when the save has either advancement control file.
///
/// The check never creates, opens for writing, locks or parses anything.
pub fn has_protocol(save_dir: &Path) -> bool {
    present(&lock_path(save_dir)) || present(&state_path(save_dir))
}

/// The control files that are present, in a stable order (for messages).
pub fn protocol_files(save_dir: &Path) -> Vec<&'static str> {
    let mut files = Vec::new();
    if present(&lock_path(save_dir)) {
        files.push(LOCK_FILE);
    }
    if present(&state_path(save_dir)) {
        files.push(STATE_FILE);
    }
    files
}

/// A write target whose absolute location could not be established reliably.
///
/// The gate fails closed on these instead of guessing: a target it cannot
/// resolve could belong to a save that has adopted the protocol.
#[derive(Debug, Clone)]
pub struct Unresolved {
    /// The target as the caller passed it.
    pub target: PathBuf,
    /// Why it could not be resolved.
    pub reason: String,
}

impl fmt::Display for Unresolved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "写目标 {} 无法可靠解析为绝对路径（{}）：已拒绝执行，未写入任何目标文件。\
请改用绝对路径，并确认路径上的目录存在且可访问。",
            self.target.display(),
            self.reason
        )
    }
}

impl std::error::Error for Unresolved {}

/// A gate outcome: either a protocol refusal or an unresolvable target.
///
/// Both mean "do not write"; both reach the CLI as exit code 1.
#[derive(Debug, Clone)]
pub enum GateError {
    /// A save that has adopted the protocol owns the target.
    Refused(Refused),
    /// The target's absolute location could not be established.
    Unresolved(Unresolved),
}

impl From<Unresolved> for GateError {
    fn from(value: Unresolved) -> Self {
        GateError::Unresolved(value)
    }
}

impl fmt::Display for GateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GateError::Refused(err) => err.fmt(f),
            GateError::Unresolved(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for GateError {}

/// Absolute, symlink-resolved form of a write target's **directory entry**.
///
/// Relative targets are anchored at the process working directory, which is
/// exactly how both CLIs open them. The parent is canonicalized (so symlinks
/// and `..` are resolved the way the operating system will resolve them); the
/// final component is appended literally, because an atomic rename replaces
/// that directory entry and does not follow a final symlink. Anything that
/// cannot be resolved — an unreadable ancestor, a symlink loop, no final
/// component, no working directory — is an [`Unresolved`] error, and the gate
/// refuses the write.
pub fn resolve_target(target: &Path) -> Result<PathBuf, Unresolved> {
    let anchored = anchor(target)?;
    let Some(name) = anchored.file_name() else {
        return Err(Unresolved {
            target: target.to_path_buf(),
            reason: "the path has no final component".to_string(),
        });
    };
    let parent = anchored.parent().unwrap_or(anchored.as_path());
    Ok(canonical_existing(parent, target)?.join(name))
}

/// The two ways a write can land, for one target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteTargets {
    /// The directory entry that an atomic rename replaces (the final component
    /// is not followed).
    pub entry: PathBuf,
    /// The path an append or copy follows when the final component already
    /// exists as a symlink. Equal to `entry` when it does not.
    pub followed: PathBuf,
}

/// Resolve both the directory-entry path and the followed path of a target.
///
/// An atomic rename replaces the entry, while an append or copy follows a
/// final symlink; a save that adopted the protocol is reached through either
/// one, so both must be checked.
pub fn resolve_write_targets(target: &Path) -> Result<WriteTargets, Unresolved> {
    let entry = resolve_target(target)?;
    let followed = match fs::symlink_metadata(&entry) {
        Ok(meta) if meta.file_type().is_symlink() => follow_symlink_chain(&entry, target)?,
        Ok(_) => entry.clone(),
        Err(err) if err.kind() == IoErrorKind::NotFound => entry.clone(),
        Err(err) => {
            return Err(Unresolved {
                target: target.to_path_buf(),
                reason: format!("cannot inspect {}: {err}", entry.display()),
            })
        }
    };
    Ok(WriteTargets { entry, followed })
}

/// Follow a final symlink — and any further symlink hops — to the path an
/// append or copy would land on.
///
/// `start` is the directory-entry path of a symlink. Each dangling hop is
/// resolved the same way [`resolve_target`] would resolve it, so a missing
/// landing file still names a path; a hop that is itself a symlink is
/// followed. Loops and unreadable hops fail closed.
fn follow_symlink_chain(start: &Path, original: &Path) -> Result<PathBuf, Unresolved> {
    let mut current = start.to_path_buf();
    let mut seen = std::collections::HashSet::new();
    loop {
        if !seen.insert(current.clone()) {
            return Err(Unresolved {
                target: original.to_path_buf(),
                reason: format!("symlink loop at {}", current.display()),
            });
        }
        if seen.len() > 256 {
            return Err(Unresolved {
                target: original.to_path_buf(),
                reason: format!("too many symlink hops at {}", current.display()),
            });
        }
        let link = fs::read_link(&current).map_err(|err| Unresolved {
            target: original.to_path_buf(),
            reason: format!("cannot read link {}: {err}", current.display()),
        })?;
        let destination = if link.is_absolute() {
            link
        } else {
            current.parent().unwrap_or_else(|| Path::new("")).join(link)
        };
        match fs::canonicalize(&destination) {
            Ok(path) => return Ok(path),
            Err(err) if err.kind() == IoErrorKind::NotFound => {
                let next = resolve_target(&destination)?;
                match fs::symlink_metadata(&next) {
                    Ok(meta) if meta.file_type().is_symlink() => {
                        current = next;
                    }
                    Ok(_) => {
                        return fs::canonicalize(&next).map_err(|err| Unresolved {
                            target: original.to_path_buf(),
                            reason: format!("cannot resolve {}: {err}", next.display()),
                        });
                    }
                    Err(err) if err.kind() == IoErrorKind::NotFound => return Ok(next),
                    Err(err) => {
                        return Err(Unresolved {
                            target: original.to_path_buf(),
                            reason: format!("cannot inspect {}: {err}", next.display()),
                        });
                    }
                }
            }
            Err(err) => {
                return Err(Unresolved {
                    target: original.to_path_buf(),
                    reason: format!("cannot resolve {}: {err}", destination.display()),
                });
            }
        }
    }
}

fn anchor(target: &Path) -> Result<PathBuf, Unresolved> {
    if target.is_absolute() {
        return Ok(target.to_path_buf());
    }
    let cwd = std::env::current_dir().map_err(|err| Unresolved {
        target: target.to_path_buf(),
        reason: format!("cannot read the current directory: {err}"),
    })?;
    Ok(cwd.join(target))
}

/// Canonicalize the deepest existing ancestor of `path` and append the rest.
fn canonical_existing(path: &Path, original: &Path) -> Result<PathBuf, Unresolved> {
    let mut probe = path;
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        match fs::symlink_metadata(probe) {
            Ok(_) => break,
            Err(err) if err.kind() == IoErrorKind::NotFound => {
                let Some(name) = probe.file_name() else {
                    return Err(Unresolved {
                        target: original.to_path_buf(),
                        reason: format!("no existing ancestor for {}", probe.display()),
                    });
                };
                tail.push(name.to_os_string());
                let Some(parent) = probe.parent() else {
                    return Err(Unresolved {
                        target: original.to_path_buf(),
                        reason: format!("no existing ancestor for {}", probe.display()),
                    });
                };
                probe = parent;
            }
            Err(err) => {
                return Err(Unresolved {
                    target: original.to_path_buf(),
                    reason: format!("cannot inspect {}: {err}", probe.display()),
                })
            }
        }
    }
    let mut resolved = fs::canonicalize(probe).map_err(|err| Unresolved {
        target: original.to_path_buf(),
        reason: format!("cannot resolve {}: {err}", probe.display()),
    })?;
    for name in tail.iter().rev() {
        resolved.push(name);
    }
    Ok(resolved)
}

/// Walk up from a resolved path and return the nearest directory holding a
/// control file.
fn nearest_protocol(path: &Path) -> Option<PathBuf> {
    let mut dir = if path.is_dir() {
        Some(path)
    } else {
        path.parent()
    };
    while let Some(current) = dir {
        if has_protocol(current) {
            return Some(current.to_path_buf());
        }
        dir = current.parent();
    }
    None
}

/// Walk up from a write target and return the nearest directory holding a
/// control file.
///
/// Both the directory entry and the followed path are checked: a final symlink
/// inside a save is reached by an atomic rename even when it points outside,
/// and a symlink outside pointing into a save is reached by an append or copy.
/// This is how `combat-sim` finds the save for `--state`, `--out`, the
/// campaign's `state_dir`, a loaded state's `party_state` and `rolls.log`, and
/// how `talkdnd` checks a `--book` folder that may live in another save.
pub fn enclosing_protocol_dir(target: &Path) -> Result<Option<PathBuf>, Unresolved> {
    let targets = resolve_write_targets(target)?;
    for candidate in [&targets.entry, &targets.followed] {
        if let Some(dir) = nearest_protocol(candidate) {
            return Ok(Some(dir));
        }
    }
    Ok(None)
}

// ------------------------------------------------------------------- class ----

mod registry;
pub use registry::{class_of, writer, Class, Cli, Writer, WRITERS};

/// Why a save-writing entry was refused.
#[derive(Debug, Clone)]
pub struct Refused {
    /// Registry id of the refused entry.
    pub entry: &'static str,
    /// CLI form of the refused entry.
    pub command: &'static str,
    /// Save directory whose control files triggered the refusal.
    pub save_dir: PathBuf,
    /// Control files that are present.
    pub files: Vec<&'static str>,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let files = if self.files.is_empty() {
            format!("{LOCK_FILE} / {STATE_FILE}")
        } else {
            self.files.join(" / ")
        };
        write!(
            f,
            "存档已启用成长协议（{files}）：{} 尚未接入成长协议，已拒绝执行，未写入任何目标文件。\
请升级到已接入该入口的版本，或等待该入口接入后再执行（ADV-P1-1a–1e）；\
不要把协议文件当成普通文件删改。",
            self.command
        )
    }
}

impl std::error::Error for Refused {}

/// Consult the gate for one resolved-or-resolvable write target.
///
/// Returns `Ok(())` when the entry is allowed under the protocol (read-only,
/// control metadata, new save, or adopted SAVE-lock writers) or when no
/// enclosing directory has a control file. Returns [`GateError::Refused`] when a save that adopted the protocol
/// owns the target, and [`GateError::Unresolved`] when the target's absolute
/// location cannot be established. Both reach the CLI as exit code 1 and write
/// nothing.
pub fn check_target(target: &Path, entry: &str) -> Result<(), GateError> {
    let writer =
        writer(entry).unwrap_or_else(|| panic!("transition gate: unknown writer entry `{entry}`"));
    if writer.class.allowed_under_protocol() {
        return Ok(());
    }
    match enclosing_protocol_dir(target)? {
        Some(save_dir) => Err(GateError::Refused(Refused {
            entry: writer.entry,
            command: writer.command,
            save_dir: save_dir.clone(),
            files: protocol_files(&save_dir),
        })),
        None => Ok(()),
    }
}

/// Consult the gate when the save directory may be unknown.
pub fn check_save(save_dir: Option<&Path>, entry: &str) -> Result<(), GateError> {
    match save_dir {
        Some(dir) => check_target(dir, entry),
        None => Ok(()),
    }
}

/// Consult the gate for several write targets; the first refusal or
/// unresolvable target stops the command.
pub fn check_targets<'a, I>(targets: I, entry: &str) -> Result<(), GateError>
where
    I: IntoIterator<Item = &'a Path>,
{
    for target in targets {
        check_target(target, entry)?;
    }
    Ok(())
}

// ----------------------------------------------------------------- SAVE lock ----

/// The v1 SAVE lock primitive: [`init`], [`open`],
/// [`AdvancementLock::check_ordinary_write`] and
/// [`AdvancementLock::check_writable`].
pub mod save_lock;
pub use save_lock::{
    dir_sync_supported, ensure_evidence_dir, init, is_save_lock_held, open, reseal, AcquireOptions,
    AdvancementLock, CompletionEvidence, Error, ErrorKind, InitHooks, InitOptions, InitOutcome,
    LockHeader, LockIdentity, OpenOptions, Pending, Published, Stage, State, StateRecord,
    COPY_LIMITATION, DEFAULT_ACQUIRE_TIMEOUT, SCHEMA,
};

#[cfg(test)]
mod tests;
