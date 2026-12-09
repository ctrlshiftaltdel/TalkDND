//! Path syntax validation, canonical save-path derivation, and target-path checks.

use super::{ctx, err, Error, ErrorKind, Result};
use std::fs;
use std::path::{Component, Path};

/// Absolute-path spelling used to find the prefix. Windows spellings are
/// recognized from the encoded bytes so a Unix test host can exercise them:
/// there `Path::is_absolute` is false for `\\?\C:\...` and `Component::Prefix`
/// is never produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AbsoluteSyntax {
    Unix,
    Windows,
}

const fn host_absolute_syntax() -> AbsoluteSyntax {
    if cfg!(windows) {
        AbsoluteSyntax::Windows
    } else {
        AbsoluteSyntax::Unix
    }
}

/// Leading bytes that are the platform prefix plus one physical root separator.
///
/// `rooted_by_separator` is false only for a Windows prefix that is itself the
/// root (`\\server\share`, `\\.\COM1`): nothing after the prefix, and no extra
/// separator byte. An empty tail is then the root, not a trailing separator.
pub(super) struct AbsoluteHead {
    pub(super) len: usize,
    rooted_by_separator: bool,
}

pub(super) fn is_windows_sep(byte: u8) -> bool {
    byte == b'/' || byte == b'\\'
}

fn tail_is_separator(byte: u8, syntax: AbsoluteSyntax) -> bool {
    match syntax {
        AbsoluteSyntax::Unix => byte == b'/',
        // Verbatim tails keep both separators. The previous scan did too;
        // only the prefix is special.
        AbsoluteSyntax::Windows => is_windows_sep(byte),
    }
}

/// Reject a path that is not already in one normalized absolute form, and
/// reject `..` outright instead of resolving it.
///
/// The decision is made on the platform-encoded bytes
/// ([`std::ffi::OsStr::as_encoded_bytes`]), never on a lossy UTF-8 rendering: a
/// name that is not valid UTF-8 must not be able to masquerade as the
/// replacement-character spelling of another name.
///
/// A Windows absolute path starts with a prefix (`C:`, `\\server\share`,
/// `\\?\C:`, `\\?\UNC\server\share`, `\\.\device`) and, when the separator is
/// physically present, one root separator. Those leading bytes are skipped
/// before the empty / `.` / `..` scan. `fs::canonicalize` on Windows returns
/// `\\?\C:\...`; splitting that whole string treats the second backslash of
/// `\\?\` as a repeated separator. [`std::path::Path::components`] is not used
/// for the scan: it drops repeated and trailing separators, which are the
/// ambiguous spellings this check refuses. The skip length is the same number
/// of encoded bytes a `Component::Prefix` plus a physical `Component::RootDir`
/// consume.
pub(super) fn check_absolute(path: &Path, what: &str) -> Result<()> {
    if !path.is_absolute() {
        return Err(err(
            ErrorKind::InvalidRequest,
            format!("{what} {} must be an absolute path", path.display()),
        ));
    }
    check_absolute_bytes(
        path.as_os_str().as_encoded_bytes(),
        what,
        &path.display(),
        host_absolute_syntax(),
    )
}

pub(super) fn check_absolute_bytes(
    raw: &[u8],
    what: &str,
    display: &dyn std::fmt::Display,
    syntax: AbsoluteSyntax,
) -> Result<()> {
    let Some(head) = absolute_head(raw, syntax) else {
        return Err(err(
            ErrorKind::InvalidRequest,
            format!("{what} {display} must be an absolute path"),
        ));
    };
    let Some(tail) = raw.get(head.len..) else {
        return Err(err(
            ErrorKind::InvalidRequest,
            format!("{what} {display} must be an absolute path"),
        ));
    };
    if tail.is_empty() {
        if head.rooted_by_separator {
            return Err(repeated_or_trailing(what, display));
        }
        return Ok(());
    }
    for segment in tail.split(|byte| tail_is_separator(*byte, syntax)) {
        if segment.is_empty() {
            return Err(repeated_or_trailing(what, display));
        }
        if segment == b"." || segment == b".." {
            return Err(err(
                ErrorKind::InvalidRequest,
                format!(
                    "{what} {display} contains a relative segment; v1 refuses an ambiguous path instead of resolving it"
                ),
            ));
        }
    }
    Ok(())
}

fn repeated_or_trailing(what: &str, display: &dyn std::fmt::Display) -> Error {
    err(
        ErrorKind::InvalidRequest,
        format!(
            "{what} {display} has a repeated or trailing separator; that is an ambiguous second spelling"
        ),
    )
}

/// `None` when `raw` is not absolute in `syntax`.
pub(super) fn absolute_head(raw: &[u8], syntax: AbsoluteSyntax) -> Option<AbsoluteHead> {
    match syntax {
        AbsoluteSyntax::Unix => {
            if raw.first() == Some(&b'/') {
                Some(AbsoluteHead {
                    len: 1,
                    rooted_by_separator: true,
                })
            } else {
                None
            }
        }
        AbsoluteSyntax::Windows => windows_absolute_head(raw),
    }
}

struct WindowsPrefix {
    len: usize,
    /// `C:` is not a root by itself. Every other Windows prefix is.
    implicit_root: bool,
}

fn windows_absolute_head(raw: &[u8]) -> Option<AbsoluteHead> {
    let prefix = windows_prefix(raw)?;
    if prefix.len > raw.len() {
        return None;
    }
    let rest = &raw[prefix.len..];
    if rest.first().copied().is_some_and(is_windows_sep) {
        Some(AbsoluteHead {
            len: prefix.len + 1,
            rooted_by_separator: true,
        })
    } else if prefix.implicit_root {
        Some(AbsoluteHead {
            len: prefix.len,
            rooted_by_separator: false,
        })
    } else {
        None
    }
}

/// Prefix length, matching `std::path::Prefix::len` for the forms Rust treats
/// as prefixes. The match normalizes `/` to `\` the way the standard library
/// does, but a verbatim prefix is refused when those first four bytes contain
/// `/` (that spelling is not verbatim).
fn windows_prefix(raw: &[u8]) -> Option<WindowsPrefix> {
    if raw.len() >= 2 && is_windows_sep(raw[0]) && is_windows_sep(raw[1]) {
        return windows_unc_like_prefix(raw);
    }
    if matches!(raw, [drive, b':', ..] if drive.is_ascii_alphabetic()) {
        return Some(WindowsPrefix {
            len: 2,
            implicit_root: false,
        });
    }
    None
}

fn windows_unc_like_prefix(raw: &[u8]) -> Option<WindowsPrefix> {
    // `\\?\` (verbatim) only when the four marker bytes themselves use `\`.
    if raw.len() >= 4 && raw[2] == b'?' && is_windows_sep(raw[3]) && !raw[..4].contains(&b'/') {
        return Some(verbatim_prefix(raw));
    }
    if raw.len() >= 4 && raw[2] == b'.' && is_windows_sep(raw[3]) {
        let (name, _) = split_component(&raw[4..], false);
        return Some(WindowsPrefix {
            len: 4 + name.len(),
            implicit_root: true,
        });
    }
    let (server, after_server) = split_component(&raw[2..], false);
    let (share, _) = split_component(after_server, false);
    if server.is_empty() || share.is_empty() {
        return None;
    }
    Some(WindowsPrefix {
        len: unc_style_len(2, server.len(), share.len()),
        implicit_root: true,
    })
}

fn verbatim_prefix(raw: &[u8]) -> WindowsPrefix {
    let body = &raw[4..];
    if let Some(after_unc) = strip_unc_marker(body) {
        let (server, after_server) = split_component(after_unc, true);
        let (share, _) = split_component(after_server, true);
        return WindowsPrefix {
            len: unc_style_len(8, server.len(), share.len()),
            implicit_root: true,
        };
    }
    if verbatim_disk(body) {
        return WindowsPrefix {
            len: 6,
            implicit_root: true,
        };
    }
    let (name, _) = split_component(body, true);
    WindowsPrefix {
        len: 4 + name.len(),
        implicit_root: true,
    }
}

/// `UNC` plus a separator. `/` counts here because prefix matching normalizes
/// it; later verbatim components still split only on `\`.
fn strip_unc_marker(body: &[u8]) -> Option<&[u8]> {
    match body {
        [b'U', b'N', b'C', sep, rest @ ..] if is_windows_sep(*sep) => Some(rest),
        _ => None,
    }
}

/// `\\?\C:` exactly, or `\\?\C:\...`. A slash after the colon is not a
/// verbatim disk (`C:/...` is a general verbatim prefix instead).
fn verbatim_disk(body: &[u8]) -> bool {
    let third_is_backslash = match body.get(2) {
        Some(&byte) => byte == b'\\',
        None => true,
    };
    third_is_backslash && matches!(body, [drive, b':', ..] if drive.is_ascii_alphabetic())
}

/// Component and the bytes after it, including one separator when one was there.
/// `verbatim` splits only on `\`.
fn split_component(path: &[u8], verbatim: bool) -> (&[u8], &[u8]) {
    let is_sep = |byte: u8| {
        if verbatim {
            byte == b'\\'
        } else {
            is_windows_sep(byte)
        }
    };
    match path.iter().position(|&byte| is_sep(byte)) {
        Some(at) => (&path[..at], &path[at + 1..]),
        None => (path, &[]),
    }
}

/// `base` is `2` for `\\` or `8` for `\\?\UNC\`. The separator between server
/// and share counts only when the share is non-empty, matching `Prefix::len`.
fn unc_style_len(base: usize, server_len: usize, share_len: usize) -> usize {
    if share_len > 0 {
        base + server_len + 1 + share_len
    } else {
        base + server_len
    }
}

/// Derive the recorded save path from the trusted root and the actual save
/// directory. The caller never supplies the string.
///
/// Refuses a relative or non-normalized path, `..`, a save outside the root, a
/// symlinked component below the root, and a non-directory component.
pub(super) fn derive_save_path(root: &Path, save_dir: &Path) -> Result<String> {
    check_absolute(root, "root")?;
    check_absolute(save_dir, "save_dir")?;
    let relative = save_dir.strip_prefix(root).map_err(|_| {
        err(
            ErrorKind::InvalidRequest,
            format!(
                "save_dir {} is outside root {}; v1 only accepts a save below the repository root",
                save_dir.display(),
                root.display()
            ),
        )
    })?;
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => {
                // Recording must be lossless: a name that is not valid UTF-8 (or
                // that would need a separator to be written) has no unambiguous
                // POSIX spelling, so it is refused instead of being lossily
                // rewritten into a name that belongs to something else.
                let text = name.to_str().ok_or_else(|| {
                    err(
                        ErrorKind::InvalidRequest,
                        format!(
                            "save_dir {} has a component that is not valid UTF-8; v1 cannot record it losslessly",
                            save_dir.display()
                        ),
                    )
                })?;
                if text.contains('\\') {
                    return Err(err(
                        ErrorKind::InvalidRequest,
                        format!(
                            "save_dir {} has a component containing a backslash; the recorded POSIX path would be ambiguous",
                            save_dir.display()
                        ),
                    ));
                }
                parts.push(text.to_string());
            }
            Component::CurDir
            | Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => {
                return Err(err(
                    ErrorKind::InvalidRequest,
                    format!(
                        "save_dir {} is not a plain path below root {}",
                        save_dir.display(),
                        root.display()
                    ),
                ))
            }
        }
    }
    if parts.is_empty() {
        return Err(err(
            ErrorKind::InvalidRequest,
            format!(
                "save_dir {} is the root itself; a save slot must be below it",
                save_dir.display()
            ),
        ));
    }
    let mut current = root.to_path_buf();
    for part in &parts {
        current.push(part);
        let meta = fs::symlink_metadata(&current).map_err(|e| {
            ctx(
                ErrorKind::InvalidRequest,
                format!("inspect {}", current.display()),
                e,
            )
        })?;
        if meta.file_type().is_symlink() {
            return Err(err(
                ErrorKind::InvalidRequest,
                format!(
                    "{} is a symlink; v1 refuses to treat a linked path as a save identity",
                    current.display()
                ),
            ));
        }
        if !meta.is_dir() {
            return Err(err(
                ErrorKind::InvalidRequest,
                format!("{} is not a directory", current.display()),
            ));
        }
    }
    Ok(parts.join("/"))
}

pub(super) fn validate_operation_id(operation_id: &str) -> Result<()> {
    let bad = operation_id.is_empty()
        || operation_id.len() > 96
        || !operation_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if bad {
        return Err(err(
            ErrorKind::InvalidRequest,
            format!("operation_id {operation_id:?} must be 1-96 ASCII letters, digits, '-' or '_'"),
        ));
    }
    Ok(())
}

/// Validate an absolute directory path and record it with forward slashes.
///
/// The path must already exist, be a real directory (not a symlink), and be
/// lossless UTF-8. Backslashes are stored as `/` so double-quoted path fields
/// stay unambiguous on Windows.
pub(super) fn recorded_existing_dir(path: &str, what: &str) -> Result<String> {
    if path.is_empty() || path.trim() != path {
        return Err(err(
            ErrorKind::InvalidRequest,
            format!("{what} must be a non-blank absolute path"),
        ));
    }
    let as_path = Path::new(path);
    check_absolute(as_path, what)?;
    let text = as_path.to_str().ok_or_else(|| {
        err(
            ErrorKind::InvalidRequest,
            format!(
                "{what} {} is not valid UTF-8; v1 cannot record it losslessly",
                as_path.display()
            ),
        )
    })?;
    let meta = fs::symlink_metadata(as_path).map_err(|e| {
        ctx(
            ErrorKind::InvalidRequest,
            format!(
                "{what} {} must already exist as a real directory",
                as_path.display()
            ),
            e,
        )
    })?;
    if meta.file_type().is_symlink() {
        return Err(err(
            ErrorKind::InvalidRequest,
            format!(
                "{what} {} is a symlink; it must be a real directory",
                as_path.display()
            ),
        ));
    }
    if !meta.is_dir() {
        return Err(err(
            ErrorKind::InvalidRequest,
            format!("{what} {} is not a directory", as_path.display()),
        ));
    }
    Ok(text.replace("\\", "/"))
}

pub(super) fn validate_relative_target(path: &str) -> Result<()> {
    let bad = path.is_empty()
        || path.trim() != path
        || path.starts_with('/')
        || path.contains('\\')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..");
    if bad {
        return Err(err(
            ErrorKind::InvalidRequest,
            format!("target path {path:?} must be relative to the save slot"),
        ));
    }
    Ok(())
}
