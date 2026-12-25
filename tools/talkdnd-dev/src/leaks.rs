//! Tracked-path leak check. Same rules as the former `scripts/check_leaks.sh`.
//! A hit is decided from the path and, for prose, the byte size. File contents
//! are never read.

use std::path::Path;

use crate::{git, git_failure};

/// 300 KiB. The shell used `wc -c` and `-gt`, so this size itself is allowed.
pub const PROSE_BYTE_LIMIT: u64 = 307200;

const BOOK_EXTS: &[&str] = &["pdf", "epub", "docx"];
const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "tif", "tiff", "bmp"];
const IMAGE_DIRS: &[&str] = &[
    "LetsPlay/Rules",
    "LetsPlay/Adventures",
    "LetsPlay/Saves",
    "Rules",
    "Adventures",
    "Saves",
];
const PRIVATE_ALLOW: &[&str] = &[
    "LetsPlay/Rules/2014/README.md",
    "LetsPlay/Rules/2024/README.md",
    "Rules/2014/README.md",
    "Rules/2024/README.md",
    "LetsPlay/Adventures/README.md",
    "Adventures/README.md",
    "LetsPlay/Saves/README.md",
    "Saves/README.md",
    ".local/README.md",
];
const PRIVATE_DIRS: &[&str] = &[
    "LetsPlay/Rules/2014",
    "LetsPlay/Rules/2024",
    "Rules/2014",
    "Rules/2024",
    "LetsPlay/Adventures",
    "Adventures",
    "LetsPlay/Saves",
    "Saves",
    ".local",
];

pub fn scan(root: &Path) -> Result<Vec<String>, String> {
    let mut hits = Vec::new();
    for rel in git_ls_files(root)? {
        if is_leak(root, &rel) {
            hits.push(rel);
        }
    }
    Ok(hits)
}

pub fn is_leak(root: &Path, rel: &str) -> bool {
    if rel == "LetsPlay/assets-lock.json" {
        return false;
    }
    book_container(rel)
        || book_image(rel)
        || private_tree(rel)
        || full_pack(rel)
        || disallowed_packs_entry(rel)
        || disallowed_assets_entry(rel)
        || non_srd_monster(rel)
        || secret_basename(rel)
        || disallowed_rules_markdown(rel)
        || oversized_prose(root, rel)
        || generated_tree(rel)
}

/// pdf2md output (`<book>/index/`, legacy `.md/`), its state (`.pdf2md/`) and
/// Python environments (`.venv/`).
pub fn generated_tree(path: &str) -> bool {
    let segments: Vec<&str> = path.split('/').collect();
    segments
        .iter()
        .any(|segment| matches!(*segment, ".md" | ".pdf2md" | ".venv"))
        || segments
            .windows(2)
            .any(|w| w[0] == "index" && pdf2md_output(w[1]))
}

/// A file or folder pdf2md writes inside a book's `index/`.
fn pdf2md_output(name: &str) -> bool {
    name.ends_with(".pages.md")
        || matches!(
            name,
            "manifest.json"
                | "index.json"
                | "headings.json"
                | "audit.json"
                | "handouts.yaml"
                | "proofread-report.md"
                | "pages"
                | "img"
                | "fixes"
                | "review"
                | "backups"
        )
}

fn git_ls_files(root: &Path) -> Result<Vec<String>, String> {
    let output = git()
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z"])
        .output()
        .map_err(|err| format!("git ls-files: {err}"))?;
    if !output.status.success() {
        return Err(git_failure(&output.stderr, "git ls-files failed"));
    }
    let mut files = Vec::new();
    for chunk in output.stdout.split(|byte| *byte == 0) {
        if chunk.is_empty() {
            continue;
        }
        let rel = String::from_utf8(chunk.to_vec())
            .map_err(|_| "git ls-files returned a non-utf8 path".to_string())?;
        files.push(rel);
    }
    Ok(files)
}

fn book_container(path: &str) -> bool {
    BOOK_EXTS
        .iter()
        .any(|ext| ends_with_lower_or_upper(path, ext))
}

fn book_image(path: &str) -> bool {
    let base = basename(path);
    IMAGE_EXTS
        .iter()
        .any(|ext| ends_with_lower_or_upper(base, ext))
        && IMAGE_DIRS.iter().any(|dir| is_under(path, dir))
}

fn private_tree(path: &str) -> bool {
    if PRIVATE_ALLOW.contains(&path) {
        return false;
    }
    PRIVATE_DIRS.iter().any(|dir| is_under(path, dir))
}

fn full_pack(path: &str) -> bool {
    let base = basename(path).to_ascii_lowercase();
    base.starts_with("full-") && base.ends_with(".pack.json")
}

fn disallowed_packs_entry(path: &str) -> bool {
    if !(is_under(path, "LetsPlay/Rules/packs") || is_under(path, "Rules/packs")) {
        return false;
    }
    if path == "LetsPlay/Rules/packs/README.md" || path == "Rules/packs/README.md" {
        return false;
    }
    let base = basename(path);
    let direct_child = path
        .strip_prefix("LetsPlay/Rules/packs/")
        .or_else(|| path.strip_prefix("Rules/packs/"))
        .is_some_and(|rest| !rest.contains('/'));
    !(direct_child && base.starts_with("srd-") && base.ends_with(".pack.json"))
}

fn disallowed_assets_entry(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("assets/") else {
        return false;
    };
    if rest == "README.md" {
        return false;
    }
    let direct_child = !rest.contains('/');
    !(direct_child
        && rest.starts_with("talkdnd-assets-")
        && rest.ends_with(".zip")
        && rest.len() > "talkdnd-assets-.zip".len())
}

fn non_srd_monster(path: &str) -> bool {
    matches!(
        path,
        "LetsPlay/Rules/combat/2014/monsters/allosaurus.yaml"
            | "Rules/combat/2014/monsters/allosaurus.yaml"
    )
}

fn secret_basename(path: &str) -> bool {
    matches!(
        basename(path),
        "dm-secrets.md"
            | "dm-plan.md"
            | "secret-terms.yaml"
            | "secret-terms.cache.json"
            | "scarecrow.yaml"
    )
}

fn disallowed_rules_markdown(path: &str) -> bool {
    // Bash `LetsPlay/Rules/*.md` and `Rules/*.md`: `*` matches slashes, and the
    // pattern is anchored to the whole path. `rulings*.md` is the basename:
    // shipped defaults live in `LetsPlay/Rules/defaults/`, older checkouts had
    // them at `LetsPlay/Rules/`, and user copies at `Rules/` are gitignored.
    let under_rules =
        (is_under(path, "LetsPlay/Rules") || is_under(path, "Rules")) && path.ends_with(".md");
    if !under_rules {
        return false;
    }
    let base = basename(path);
    !(base == "README.md" || is_rulings_md(base))
}

fn is_rulings_md(base: &str) -> bool {
    match base.strip_prefix("rulings") {
        Some(rest) => rest.ends_with(".md"),
        None => false,
    }
}

fn oversized_prose(root: &Path, rel: &str) -> bool {
    if !is_prose_suffix(rel) {
        return false;
    }
    // `metadata` follows symlinks, matching `[ -f ]` plus `wc -c`.
    match std::fs::metadata(root.join(rel)) {
        Ok(meta) if meta.is_file() => meta.len() > PROSE_BYTE_LIMIT,
        _ => false,
    }
}

fn is_prose_suffix(path: &str) -> bool {
    path.ends_with(".md")
        || path.ends_with(".txt")
        || path.ends_with(".MD")
        || path.ends_with(".TXT")
}

fn basename(path: &str) -> &str {
    path.rsplit_once('/').map(|(_, base)| base).unwrap_or(path)
}

/// Bash `dir/*`, where `*` also matches slashes and may be empty.
fn is_under(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Shell `*.pdf|*.PDF` (and the same for the other extensions): all-lower or
/// all-upper only. Mixed case such as `.Pdf` is not a match.
fn ends_with_lower_or_upper(value: &str, ext: &str) -> bool {
    let value = value.as_bytes();
    let ext = ext.as_bytes();
    if value.len() < ext.len() + 1 {
        return false;
    }
    let dot = value.len() - ext.len() - 1;
    if value[dot] != b'.' {
        return false;
    }
    let tail = &value[dot + 1..];
    if !tail.eq_ignore_ascii_case(ext) {
        return false;
    }
    tail.iter().all(|byte| byte.is_ascii_lowercase())
        || tail.iter().all(|byte| byte.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_assets_lock_and_blocks_licensed_payloads() {
        let root = Path::new(".");
        assert!(!is_leak(root, "LetsPlay/assets-lock.json"));
        assert!(is_leak(
            root,
            "LetsPlay/Rules/packs/full-2014-phb.pack.json"
        ));
        assert!(is_leak(
            root,
            "LetsPlay/Rules/2014/players-handbook-2014/index/phb.pages.md"
        ));
    }

    #[test]
    fn assets_directory_whitelist_guard() {
        let root = Path::new(".");
        assert!(!is_leak(root, "assets/talkdnd-assets-core-v1.zip"));
        assert!(!is_leak(root, "assets/README.md"));
        assert!(is_leak(root, "assets/book.pdf"));
        assert!(is_leak(root, "assets/sub/talkdnd-assets-core-v1.zip"));
        assert!(is_leak(root, "assets/other.zip"));
        assert!(is_leak(root, "assets/notes.md"));
        assert!(is_leak(root, "assets/map.png"));
    }
}
