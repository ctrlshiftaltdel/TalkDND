//! Book folder discovery, slugification, index lookup, and page-marker stripping.

use super::books::is_page_marker;
use super::{INDEX_DIR, LEGACY_INDEX_DIR};
use std::fs;
use std::path::{Path, PathBuf};

/// Program data under `Rules/` that is not a book.
pub const RULES_PROGRAM_DIRS: [&str; 3] = ["chargen", "combat", "defaults"];
/// Book-folder content that is not a book file.
pub(super) const BOOK_SUBDIRS: [&str; 2] = [INDEX_DIR, "combat"];
/// Every move tidy made, so saves can be repointed (local state, never committed).
pub const MOVES_FILE: &str = ".talkdnd/library-moves.yaml";
pub(super) const PDF2MD_LOCK: &str = ".pdf2md/worker.lock";
pub(super) const PDF2MD_LOCK_STALE_SECS: u64 = 600;

/// Folder name for a book: the PDF file name without `.pdf`, lowercased ASCII
/// letters and digits, apostrophes dropped (`King's` -> `kings`), every other
/// run of characters turned into one hyphen, no leading/trailing hyphen.
/// A name with no ASCII letters or digits becomes `book-<8 hex>` (FNV-1a of
/// the name) so different books still get different folders.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if matches!(ch, '\'' | '\u{2019}') {
            continue;
        }
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        let mut h: u32 = 0x811c9dc5;
        for b in name.trim().bytes() {
            h ^= b as u32;
            h = h.wrapping_mul(0x01000193);
        }
        format!("book-{h:08x}")
    } else {
        out
    }
}

pub(super) fn is_ext(p: &Path, ext: &str) -> bool {
    p.extension()
        .is_some_and(|x| x.to_string_lossy().eq_ignore_ascii_case(ext))
}

pub fn is_pdf(p: &Path) -> bool {
    p.is_file() && is_ext(p, "pdf")
}

pub(super) fn stem_of(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

pub(super) fn name_of(p: &Path) -> String {
    p.file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

pub(super) fn sorted_entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// A pdf2md output folder (new `index/` or legacy `.md/<Stem>/`).
pub fn is_index_dir(d: &Path) -> bool {
    d.is_dir()
        && (d.join("manifest.json").is_file()
            || d.join("index.json").is_file()
            || paged_files(d).next().is_some()
            // pdf2md < 0.4 wrote only `.md/<Stem>/<Stem>.md`.
            || d.join(format!("{}.md", name_of(d))).is_file())
}

fn paged_files(d: &Path) -> impl Iterator<Item = PathBuf> {
    sorted_entries(d)
        .into_iter()
        .filter(|p| p.is_file() && name_of(p).ends_with(".pages.md"))
}

/// Book stem of an index folder: the manifest's PDF name, else the paged
/// Markdown's name, else the legacy folder name.
pub fn index_stem(d: &Path) -> String {
    if let Ok(text) = fs::read_to_string(d.join("manifest.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(pdf) = v.get("pdf").and_then(|x| x.as_str()) {
                return stem_of(Path::new(pdf));
            }
        }
    }
    if let Some(p) = paged_files(d).next() {
        return name_of(&p).trim_end_matches(".pages.md").to_string();
    }
    let n = name_of(d);
    if n == INDEX_DIR {
        d.parent().map(name_of).unwrap_or(n)
    } else {
        n
    }
}

/// The one Markdown edition of a converted book: `<Stem>.pages.md` (PDF page
/// anchors). Falls back to a legacy page-less `<Stem>.md` only when no paged
/// edition exists (an index from a pdf2md older than 0.4).
pub fn paged_markdown(d: &Path) -> Option<PathBuf> {
    let stem = index_stem(d);
    let named = d.join(format!("{stem}.pages.md"));
    if named.is_file() {
        return Some(named);
    }
    if let Some(p) = paged_files(d).next() {
        return Some(p);
    }
    let reader = d.join(format!("{stem}.md"));
    reader.is_file().then_some(reader)
}

/// Paged Markdown without the page markers (what the reader edition used to
/// contain), for parsers that do not care about page numbers.
pub fn strip_page_markers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.split_inclusive('\n') {
        if is_page_marker(line) {
            continue;
        }
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
    }
    out
}

/// Read a book's Markdown for parsing (page markers removed).
pub fn read_text(p: &Path) -> std::io::Result<String> {
    fs::read_to_string(p).map(|t| strip_page_markers(&t))
}

/// Index folders of one book folder: `index/`, then legacy `.md/*/`.
pub fn book_indexes(book: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let idx = book.join(INDEX_DIR);
    if is_index_dir(&idx) {
        v.push(idx);
    }
    for d in sorted_entries(&book.join(LEGACY_INDEX_DIR)) {
        if is_index_dir(&d) {
            v.push(d);
        }
    }
    v
}

/// Book folders directly under a category folder (`Adventures/`,
/// `Rules/<edition>/`): every visible sub-folder.
pub fn book_folders(category: &Path) -> Vec<PathBuf> {
    sorted_entries(category)
        .into_iter()
        .filter(|p| p.is_dir() && !name_of(p).starts_with('.'))
        .collect()
}

/// (book key, index folder) for a whole category, new and legacy layouts.
/// The key is the book folder name, or for a legacy index next to a loose
/// PDF, the slug of its stem.
pub fn category_indexes(category: &Path) -> Vec<(String, PathBuf)> {
    let mut v = Vec::new();
    for book in book_folders(category) {
        let key = name_of(&book);
        for d in book_indexes(&book) {
            v.push((key.clone(), d));
        }
    }
    for d in sorted_entries(&category.join(LEGACY_INDEX_DIR)) {
        if is_index_dir(&d) {
            v.push((slug(&name_of(&d)), d));
        }
    }
    v
}

/// Index folders of one ruleset's books (`Rules/<rs>/<slug>/index/`).
pub fn rule_indexes(root: &Path, rs: &str) -> Vec<PathBuf> {
    category_indexes(&root.join("Rules").join(rs))
        .into_iter()
        .map(|(_, d)| d)
        .collect()
}

/// Paged Markdown of every converted rulebook of a ruleset.
pub fn rule_books(root: &Path, rs: &str) -> Vec<PathBuf> {
    rule_indexes(root, rs)
        .iter()
        .filter_map(|d| paged_markdown(d))
        .collect()
}

/// How well a book key matches the adventure the save asked for:
/// 0 exact, 1 equal without a leading `the-`, 2 a part (`<want>-a`,
/// `<want>-2`, `<want>-part-2`, `<want>-vol-1`).
pub fn key_rank(key: &str, want: &str) -> Option<u8> {
    let key = slug(key);
    let want = slug(want);
    if key == want {
        return Some(0);
    }
    let bare = |s: &str| s.strip_prefix("the-").unwrap_or(s).to_string();
    let (k, w) = (bare(&key), bare(&want));
    if k == w {
        return Some(1);
    }
    let rest = k.strip_prefix(&format!("{w}-"))?;
    let part = rest
        .strip_prefix("part-")
        .or_else(|| rest.strip_prefix("vol-"))
        .or_else(|| rest.strip_prefix("book-"))
        .unwrap_or(rest);
    let single_letter = part.len() == 1 && part.chars().all(|c| c.is_ascii_lowercase());
    let digits = !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    (single_letter || digits).then_some(2)
}

/// Index folders of the adventure `want` (a save's adventure slug or a title),
/// best match first; a book split into several PDFs yields every part.
pub fn adventure_indexes(root: &Path, want: &str) -> Vec<PathBuf> {
    let mut v: Vec<(u8, String, PathBuf)> = category_indexes(&root.join("Adventures"))
        .into_iter()
        .filter_map(|(k, d)| key_rank(&k, want).map(|r| (r, k, d)))
        .collect();
    v.sort();
    v.into_iter().map(|(_, _, d)| d).collect()
}

/// Book folders of the adventure `want`, best match first.
pub fn adventure_folders(root: &Path, want: &str) -> Vec<PathBuf> {
    let mut v: Vec<(u8, PathBuf)> = book_folders(&root.join("Adventures"))
        .into_iter()
        .filter_map(|d| key_rank(&name_of(&d), want).map(|r| (r, d)))
        .collect();
    v.sort();
    v.into_iter().map(|(_, d)| d).collect()
}

/// Folder name for a save's adventure: an existing book folder that is the
/// same book (exact slug, or differing only by a leading `the-`), else the
/// slug of the title. Keeps a save's `combat/` next to the tidied PDF.
pub fn adventure_folder_name(root: &Path, title: &str) -> String {
    let want = crate::chargen::slug(title);
    book_folders(&root.join("Adventures"))
        .into_iter()
        .map(|d| name_of(&d))
        .filter_map(|n| key_rank(&n, &want).filter(|r| *r <= 1).map(|r| (r, n)))
        .min()
        .map(|(_, n)| n)
        .unwrap_or(want)
}

/// PDFs that belong to the adventure `want` (in its folders, or still loose).
pub fn adventure_pdfs(root: &Path, want: &str) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for d in adventure_folders(root, want) {
        v.extend(sorted_entries(&d).into_iter().filter(|p| is_pdf(p)));
    }
    for p in sorted_entries(&root.join("Adventures")) {
        if is_pdf(&p) && key_rank(&stem_of(&p), want).is_some() {
            v.push(p);
        }
    }
    v
}
