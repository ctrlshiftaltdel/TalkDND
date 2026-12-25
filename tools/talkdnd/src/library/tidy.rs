//! Library tidying, split-volume merging, move logging, and save-file path repointing.

use super::books::is_page_marker;
use super::discovery::{
    book_folders, category_indexes, index_stem, is_ext, is_index_dir, is_pdf, key_rank, name_of,
    slug, sorted_entries, stem_of, BOOK_SUBDIRS, MOVES_FILE, PDF2MD_LOCK, PDF2MD_LOCK_STALE_SECS,
    RULES_PROGRAM_DIRS,
};
use super::{EDITIONS, INDEX_DIR, LEGACY_INDEX_DIR};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- tidy

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
pub struct Move {
    /// Paths relative to the play folder, `/`-separated. A folder ends in `/`.
    pub from: String,
    pub to: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct MovesLog {
    #[serde(default)]
    moves: Vec<Move>,
}

#[derive(Debug, Default)]
pub struct TidyReport {
    pub dry_run: bool,
    pub moves: Vec<Move>,
    /// Redundant page-less reader editions removed (path, bytes).
    pub readers: Vec<(String, u64)>,
    pub warnings: Vec<String>,
    /// Skipped entirely (pdf2md busy).
    pub skipped: Option<String>,
}

impl TidyReport {
    pub fn is_empty(&self) -> bool {
        self.moves.is_empty()
            && self.readers.is_empty()
            && self.warnings.is_empty()
            && self.skipped.is_none()
    }

    pub fn reader_bytes(&self) -> u64 {
        self.readers.iter().map(|(_, b)| b).sum()
    }

    pub fn lines(&self) -> Vec<String> {
        let mut v = Vec::new();
        if let Some(s) = &self.skipped {
            v.push(format!("书库整理：跳过（{s}）"));
            return v;
        }
        let verb = if self.dry_run {
            "会移动"
        } else {
            "已移动"
        };
        for m in &self.moves {
            v.push(format!("书库整理：{verb} `{}` → `{}`", m.from, m.to));
        }
        if !self.readers.is_empty() {
            v.push(format!(
                "书库整理：{} {} 个多余的无页码阅读版（已有页码版 .pages.md），共 {} 字节",
                if self.dry_run {
                    "会删除"
                } else {
                    "已删除"
                },
                self.readers.len(),
                self.reader_bytes()
            ));
            for (p, b) in &self.readers {
                v.push(format!("  - `{p}`（{b} 字节）"));
            }
        }
        for w in &self.warnings {
            v.push(format!("书库整理：注意：{w}"));
        }
        if v.is_empty() {
            v.push("书库整理：Adventures/ 与 Rules/ 已符合一书一文件夹，无需改动".into());
        }
        v
    }
}

/// Result of folding split-volume folders into the full-book folder.
#[derive(Debug, Default)]
pub struct MergeReport {
    pub dry_run: bool,
    pub canonical: Option<String>,
    pub archived: Vec<Move>,
    pub combat: Vec<Move>,
    pub warnings: Vec<String>,
    pub skipped: Option<String>,
}

impl MergeReport {
    pub fn lines(&self) -> Vec<String> {
        let mut v = Vec::new();
        if let Some(s) = &self.skipped {
            v.push(format!("书库合并：跳过（{s}）"));
            return v;
        }
        let Some(canonical) = &self.canonical else {
            v.push("书库合并：没有找到整本文件夹；先把整合版 PDF 放进去再运行".into());
            return v;
        };
        v.push(format!("书库合并：整本文件夹 `{canonical}`"));
        if self.archived.is_empty() && self.combat.is_empty() && self.warnings.is_empty() {
            v.push("书库合并：没有分卷，无需合并".into());
            return v;
        }
        let verb = if self.dry_run {
            "会归档"
        } else {
            "已归档"
        };
        for m in &self.archived {
            v.push(format!("书库合并：{verb} `{}` → `{}`", m.from, m.to));
        }
        let verb = if self.dry_run {
            "会移动"
        } else {
            "已移动"
        };
        for m in &self.combat {
            v.push(format!("书库合并：{verb} `{}` → `{}`", m.from, m.to));
        }
        for w in &self.warnings {
            v.push(format!("书库合并：注意：{w}"));
        }
        v
    }
}

/// Fold `<slug>-a`, `<slug>-b`, `<slug>-2` ... into the full `<slug>`
/// folder. Part folders are moved, never deleted, into
/// `.talkdnd/book-backups/merge-<slug>/`; a part's `combat/` is moved into
/// the full folder only when that folder has none.
pub fn merge_parts(root: &Path, book: &str, dry_run: bool) -> Result<MergeReport> {
    let mut report = MergeReport {
        dry_run,
        ..Default::default()
    };
    if pdf2md_busy(root) {
        report.skipped =
            Some("pdf2md 正在后台转换；等它结束后再运行 `talkdnd library merge`".into());
        return Ok(report);
    }
    let want = slug(book);
    let adventure_root = root.join("Adventures");
    let mut full: Vec<(u8, PathBuf)> = Vec::new();
    let mut parts: Vec<PathBuf> = Vec::new();
    for d in book_folders(&adventure_root) {
        match key_rank(&name_of(&d), &want) {
            Some(rank @ (0 | 1)) => full.push((rank, d)),
            Some(2) => parts.push(d),
            _ => {}
        }
    }
    full.sort();
    let Some((_, canonical)) = full.into_iter().next() else {
        anyhow::bail!(
            "没有找到 `{want}` 的整本文件夹；先把整合版 PDF 放进 `Adventures/{want}/` 再运行"
        )
    };
    report.canonical = Some(rel_dir(root, &canonical));
    if parts.is_empty() {
        return Ok(report);
    }
    if !sorted_entries(&canonical).into_iter().any(|p| is_pdf(&p)) {
        anyhow::bail!(
            "`{}` 里没有 PDF；先放入整合版 PDF",
            rel_dir(root, &canonical)
        );
    }
    let backup = next_merge_backup(root, &want);
    let mut logical = Vec::new();
    for part in &parts {
        let part_combat = part.join("combat");
        let canonical_combat = canonical.join("combat");
        if part_combat.is_dir() {
            if canonical_combat.exists() {
                report.warnings.push(format!(
                    "`{}` 与整本都有 `combat/`；分卷留在备份，未合并战斗数据",
                    rel_dir(root, part)
                ));
            } else {
                let m = Move {
                    from: rel_dir(root, &part_combat),
                    to: rel_dir(root, &canonical_combat),
                };
                if !dry_run {
                    fs::rename(&part_combat, &canonical_combat)
                        .with_context(|| format!("move {} -> {}", m.from, m.to))?;
                }
                report.combat.push(m);
            }
        }
        let dst = backup.join(name_of(part));
        let m = Move {
            from: rel_dir(root, part),
            to: rel_dir(root, &dst),
        };
        if !dry_run {
            fs::create_dir_all(&backup).with_context(|| format!("create {}", backup.display()))?;
            fs::rename(part, &dst).with_context(|| format!("move {} -> {}", m.from, m.to))?;
        }
        report.archived.push(m);
        // A save that pointed at the part must now point at the surviving full
        // book, not at the backup.
        logical.push(Move {
            from: rel_dir(root, part),
            to: rel_dir(root, &canonical),
        });
    }
    if !dry_run {
        record_moves(root, &logical)?;
    }
    Ok(report)
}

fn next_merge_backup(root: &Path, want: &str) -> PathBuf {
    let base = root.join(".talkdnd/book-backups");
    let first = base.join(format!("merge-{want}"));
    if !first.exists() {
        return first;
    }
    let mut n = 2u32;
    loop {
        let p = base.join(format!("merge-{want}-{n}"));
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

/// Warn when a full-book folder and its split volumes both exist. A book that
/// only has parts is a legitimate multi-volume set, so it is not reported.
fn merge_warnings(adventure_root: &Path) -> Vec<String> {
    let folders = book_folders(adventure_root);
    let mut out = Vec::new();
    for d in &folders {
        let name = name_of(d);
        let mut parts: Vec<String> = folders
            .iter()
            .filter(|o| key_rank(&name_of(o), &name) == Some(2))
            .map(|o| format!("`Adventures/{}`", name_of(o)))
            .collect();
        if parts.is_empty() {
            continue;
        }
        parts.sort();
        out.push(format!(
            "同一本书既有整本也有分卷：`Adventures/{name}` 与 {}；确认整本完整后运行 `talkdnd library merge {name}`",
            parts.join("、")
        ));
    }
    out
}

pub(super) fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

pub(super) fn rel_dir(root: &Path, p: &Path) -> String {
    format!("{}/", rel(root, p).trim_end_matches('/'))
}

/// Is a pdf2md worker running right now (lock held and fresh)?
pub fn pdf2md_busy(root: &Path) -> bool {
    let lock = root.join(PDF2MD_LOCK);
    let Ok(meta) = fs::metadata(&lock) else {
        return false;
    };
    let text = fs::read_to_string(&lock).unwrap_or_default();
    let owner: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if owner.get("released").and_then(|v| v.as_bool()) == Some(true) {
        return false;
    }
    let fresh = meta
        .modified()
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age.as_secs() < PDF2MD_LOCK_STALE_SECS);
    if !fresh {
        return false;
    }
    if cfg!(target_os = "linux") {
        if let Some(pid) = owner.get("pid").and_then(|v| v.as_u64()) {
            return Path::new(&format!("/proc/{pid}")).exists();
        }
    }
    true
}

/// All PDFs under a category, skipping hidden folders and each book folder's
/// `index/` and `combat/`.
fn find_pdfs(dir: &Path, top: bool, out: &mut Vec<PathBuf>) {
    for p in sorted_entries(dir) {
        let name = name_of(&p);
        if p.is_dir() {
            if name.starts_with('.') || (!top && BOOK_SUBDIRS.contains(&name.as_str())) {
                continue;
            }
            if top && BOOK_SUBDIRS.contains(&name.as_str()) && is_index_dir(&p) {
                continue;
            }
            find_pdfs(&p, false, out);
        } else if is_pdf(&p) {
            out.push(p);
        }
    }
}

struct Tidy<'a> {
    root: &'a Path,
    dry_run: bool,
    report: TidyReport,
    /// Destinations already claimed in this run (dry-run has no disk effect).
    claimed: Vec<PathBuf>,
    /// Sources already moved in this run.
    gone: Vec<PathBuf>,
    /// Managed bundled asset directories excluded from tidy.
    managed: std::collections::BTreeSet<String>,
}

impl Tidy<'_> {
    fn exists(&self, p: &Path) -> bool {
        (p.exists() && !self.gone.iter().any(|g| p.starts_with(g)))
            || self.claimed.iter().any(|c| c == p)
    }

    fn mv(&mut self, from: &Path, to: &Path, dir: bool) -> Result<()> {
        let (f, t) = if dir {
            (rel_dir(self.root, from), rel_dir(self.root, to))
        } else {
            (rel(self.root, from), rel(self.root, to))
        };
        if !self.dry_run {
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("create {}", parent.display()))?;
            }
            fs::rename(from, to)
                .with_context(|| format!("move {} -> {}", from.display(), to.display()))?;
        }
        self.claimed.push(to.to_path_buf());
        self.gone.push(from.to_path_buf());
        self.report.moves.push(Move { from: f, to: t });
        Ok(())
    }

    fn warn(&mut self, w: String) {
        if !self.report.warnings.contains(&w) {
            self.report.warnings.push(w);
        }
    }

    /// Tidy one category folder (`Adventures/` or `Rules/<edition>/`).
    fn category(&mut self, cat: &Path) -> Result<()> {
        if !cat.is_dir() {
            return Ok(());
        }
        let mut pdfs = Vec::new();
        find_pdfs(cat, true, &mut pdfs);
        for pdf in pdfs {
            self.pdf(cat, &pdf)?;
        }
        // Leftover legacy indexes (PDF already in place, or missing).
        for book in book_folders(cat) {
            if self.gone.iter().any(|g| book.starts_with(g)) {
                continue;
            }
            if self.is_managed(&book) {
                continue;
            }
            let key = name_of(&book);
            for d in sorted_entries(&book.join(LEGACY_INDEX_DIR)) {
                if !is_index_dir(&d) {
                    continue;
                }
                let stem = index_stem(&d);
                let dest = if slug(&stem) == key {
                    book.join(INDEX_DIR)
                } else {
                    cat.join(slug(&stem)).join(INDEX_DIR)
                };
                self.index(&d, &dest)?;
            }
            self.cleanup_legacy(&book.join(LEGACY_INDEX_DIR));
        }
        for d in sorted_entries(&cat.join(LEGACY_INDEX_DIR)) {
            if !is_index_dir(&d) || self.gone.contains(&d) {
                continue;
            }
            let stem = index_stem(&d);
            let dest = cat.join(slug(&stem)).join(INDEX_DIR);
            if !self.exists(&cat.join(slug(&stem))) {
                self.warn(format!(
                    "`{}` 没有对应的 PDF；索引仍移到 `{}`，请把 `{stem}.pdf` 放进同一文件夹",
                    rel_dir(self.root, &d),
                    rel_dir(self.root, &dest)
                ));
            }
            self.index(&d, &dest)?;
        }
        self.cleanup_legacy(&cat.join(LEGACY_INDEX_DIR));
        // Loose Markdown is not part of the standard (PDF + generated index).
        for p in sorted_entries(cat) {
            let n = name_of(&p).to_lowercase();
            if p.is_file() && is_ext(&p, "md") && n != "readme.md" {
                self.warn(format!(
                    "`{}` 是手工放的 Markdown，不是标准格式（标准：PDF + pdf2md 生成的 `<slug>/index/`），程序不读取它；不需要可以删除，需要的话请放对应的 PDF",
                    rel(self.root, &p)
                ));
            }
        }
        Ok(())
    }

    fn is_managed(&self, dir: &Path) -> bool {
        let key = rel(self.root, dir).trim_end_matches('/').to_string();
        self.managed.contains(&key) || dir.join("book.manifest.json").is_file()
    }

    fn pdf(&mut self, cat: &Path, pdf: &Path) -> Result<()> {
        let stem = stem_of(pdf);
        let key = slug(&stem);
        let dest_dir = cat.join(&key);
        let parent = pdf.parent().unwrap_or(cat).to_path_buf();
        if self.is_managed(&parent) || self.is_managed(&dest_dir) {
            self.warn(format!(
                "`{}` 涉及受管内置资产目录 `{}`，书库整理已跳过，请勿把自备 PDF 放进受管目录",
                rel(self.root, pdf),
                rel_dir(self.root, &dest_dir)
            ));
            return Ok(());
        }
        if parent == dest_dir {
            return Ok(());
        }
        // A whole mis-named book folder (one PDF, maybe combat/): rename it.
        if parent != cat && parent.parent() == Some(cat) && !self.exists(&dest_dir) {
            let mut others = Vec::new();
            find_pdfs(&parent, true, &mut others);
            if others.len() == 1 {
                let had_index = is_index_dir(&parent.join(LEGACY_INDEX_DIR).join(&stem));
                self.mv(&parent, &dest_dir, true)?;
                if had_index {
                    let legacy = dest_dir.join(LEGACY_INDEX_DIR).join(&stem);
                    self.index(&legacy, &dest_dir.join(INDEX_DIR))?;
                    self.cleanup_legacy(&dest_dir.join(LEGACY_INDEX_DIR));
                }
                return Ok(());
            }
        }
        let target = dest_dir.join(name_of(pdf));
        if self.exists(&target) {
            self.warn(format!(
                "`{}` 已经有同名文件 `{}`；两份都保留、这份没有移动，请确认后手动处理",
                rel(self.root, pdf),
                rel(self.root, &target)
            ));
            return Ok(());
        }
        if dest_dir.is_dir() || self.exists(&dest_dir) {
            let mut have = Vec::new();
            if dest_dir.is_dir() {
                find_pdfs(&dest_dir, true, &mut have);
            }
            if let Some(other) = have.first() {
                self.warn(format!(
                    "`{}` 和 `{}` 得到同一个文件夹名 `{key}`；这份没有移动，请改名后再整理",
                    rel(self.root, pdf),
                    rel(self.root, other)
                ));
                return Ok(());
            }
        }
        self.mv(pdf, &target, false)?;
        let legacy = parent.join(LEGACY_INDEX_DIR).join(&stem);
        if is_index_dir(&legacy) {
            self.index(&legacy, &dest_dir.join(INDEX_DIR))?;
            self.cleanup_legacy(&parent.join(LEGACY_INDEX_DIR));
        } else if parent != cat {
            let idx = parent.join(INDEX_DIR);
            let mut left = Vec::new();
            find_pdfs(&parent, true, &mut left);
            left.retain(|p| !self.gone.contains(p));
            if is_index_dir(&idx) && index_stem(&idx) == stem && left.is_empty() {
                self.index(&idx, &dest_dir.join(INDEX_DIR))?;
            }
        }
        Ok(())
    }

    fn index(&mut self, from: &Path, to: &Path) -> Result<()> {
        if from == to {
            return Ok(());
        }
        if self.exists(to) {
            self.warn(format!(
                "`{}` 已有索引；`{}` 两份都保留、没有移动，请确认后手动处理",
                rel_dir(self.root, to),
                rel_dir(self.root, from)
            ));
            return Ok(());
        }
        self.mv(from, to, true)
    }

    /// Remove an empty legacy `.md/` folder (never one with files in it).
    fn cleanup_legacy(&mut self, d: &Path) {
        if !self.dry_run && d.is_dir() && fs::read_dir(d).is_ok_and(|mut r| r.next().is_none()) {
            let _ = fs::remove_dir(d);
        }
    }

    /// Delete page-less reader editions where the paged edition exists.
    fn readers(&mut self, cat: &Path) -> Result<()> {
        for (_, d) in category_indexes(cat) {
            if let Some(book_dir) = d.parent() {
                if self.is_managed(book_dir) {
                    continue;
                }
            }
            let stem = index_stem(&d);
            let reader = d.join(format!("{stem}.md"));
            let paged = d.join(format!("{stem}.pages.md"));
            if !reader.is_file() || !paged.is_file() {
                continue;
            }
            let text = fs::read_to_string(&paged).unwrap_or_default();
            if !text.lines().any(is_page_marker) {
                continue;
            }
            let bytes = fs::metadata(&reader).map(|m| m.len()).unwrap_or(0);
            if !self.dry_run {
                fs::remove_file(&reader).with_context(|| format!("remove {}", reader.display()))?;
                point_index_at_pages(&d, &stem)?;
            }
            self.report.readers.push((rel(self.root, &reader), bytes));
        }
        Ok(())
    }
}

/// After the reader edition is gone, point `index.md`'s "Read:" line and
/// `index.json`'s `book` at the paged edition (what pdf2md 0.6.0 writes).
fn point_index_at_pages(dir: &Path, stem: &str) -> Result<()> {
    let pages = format!("{stem}.pages.md");
    let index_md = dir.join("index.md");
    if let Ok(text) = fs::read_to_string(&index_md) {
        let old = format!(
            "Read: [{stem}.md](<{stem}.md>) (no page anchors). Page lookup: [{pages}](<{pages}>). "
        );
        if text.contains(&old) {
            let new = format!("Read: [{pages}](<{pages}>) (`<a id=\"pN\"></a>` = PDF page N). ");
            combat_sim::fsutil::atomic_write(&index_md, text.replace(&old, &new).as_bytes())?;
        }
    }
    let index_json = dir.join("index.json");
    if let Ok(text) = fs::read_to_string(&index_json) {
        if let Ok(serde_json::Value::Object(mut idx)) = serde_json::from_str(&text) {
            if idx.get("book").and_then(|b| b.as_str()) == Some(&format!("{stem}.md")) {
                idx.insert("book".into(), serde_json::Value::String(pages));
                let out = serde_json::to_string_pretty(&idx)?;
                combat_sim::fsutil::atomic_write(&index_json, out.as_bytes())?;
            }
        }
    }
    Ok(())
}

/// Bring `Adventures/` and `Rules/<edition>/` to one folder per book.
/// Idempotent; `dry_run` reports without touching any file.
pub fn tidy(root: &Path, dry_run: bool) -> Result<TidyReport> {
    let mut t = Tidy {
        root,
        dry_run,
        report: TidyReport {
            dry_run,
            ..Default::default()
        },
        claimed: Vec::new(),
        gone: Vec::new(),
        managed: crate::asset::managed_book_dirs(root),
    };
    if pdf2md_busy(root) {
        t.report.skipped =
            Some("pdf2md 正在后台转换；等它结束后再运行 `talkdnd library tidy`".into());
        return Ok(t.report);
    }
    t.category(&root.join("Adventures"))?;
    for w in merge_warnings(&root.join("Adventures")) {
        t.warn(w);
    }
    for ed in EDITIONS {
        t.category(&root.join("Rules").join(ed))?;
    }
    // Rulebooks whose edition is unknown are never moved.
    let rules = root.join("Rules");
    for p in sorted_entries(&rules) {
        let n = name_of(&p);
        if p.is_dir() {
            if n.starts_with('.')
                || EDITIONS.contains(&n.as_str())
                || RULES_PROGRAM_DIRS.contains(&n.as_str())
            {
                continue;
            }
            let mut pdfs = Vec::new();
            find_pdfs(&p, false, &mut pdfs);
            for pdf in pdfs {
                t.warn(unknown_edition(root, &pdf));
            }
        } else if is_pdf(&p) {
            t.warn(unknown_edition(root, &p));
        }
    }
    t.readers(&root.join("Adventures"))?;
    for ed in EDITIONS {
        t.readers(&root.join("Rules").join(ed))?;
    }
    if !dry_run && !t.report.moves.is_empty() {
        record_moves(root, &t.report.moves)?;
    }
    Ok(t.report)
}

fn unknown_edition(root: &Path, pdf: &Path) -> String {
    format!(
        "`{}` 看不出是哪一版规则书，没有移动；请手动放进 `Rules/2014/` 或 `Rules/2024/`，再运行 `talkdnd library tidy`",
        rel(root, pdf)
    )
}

fn record_moves(root: &Path, moves: &[Move]) -> Result<()> {
    let mut log = load_moves(root);
    for m in moves {
        if !log.contains(m) {
            log.push(m.clone());
        }
    }
    let text = format!(
        "# TalkDND library moves (written by `talkdnd library tidy`; local, never commit).\n# Saves that still point at an old path are repointed on `talkdnd start`.\n{}",
        serde_norway::to_string(&MovesLog { moves: log })?
    );
    combat_sim::fsutil::atomic_write(root.join(MOVES_FILE), text.as_bytes())
}

pub fn load_moves(root: &Path) -> Vec<Move> {
    fs::read_to_string(root.join(MOVES_FILE))
        .ok()
        .and_then(|t| serde_norway::from_str::<MovesLog>(&t).ok())
        .map(|l| l.moves)
        .unwrap_or_default()
}

// ---------------------------------------------------------------- saves

/// Rewrite one text: every recorded move (`from` -> `to`), then any
/// remaining legacy index path `<book>/.md/<Stem>/` -> `<book>/index/`.
pub fn repoint_text(text: &str, moves: &[Move]) -> String {
    let mut out = text.to_string();
    // Longest source first so a folder move does not pre-empt a file move.
    let mut ms: Vec<&Move> = moves.iter().collect();
    ms.sort_by_key(|m| std::cmp::Reverse(m.from.len()));
    for m in ms {
        if m.from.ends_with('/') {
            out = out.replace(&m.from, &m.to);
            let bare_from = m.from.trim_end_matches('/');
            let bare_to = m.to.trim_end_matches('/');
            out = replace_token(&out, bare_from, bare_to);
        } else {
            out = replace_token(&out, &m.from, &m.to);
        }
    }
    legacy_index_paths(&out)
}

/// Replace `from` only where it is not followed by a name character.
fn replace_token(text: &str, from: &str, to: &str) -> String {
    if from.is_empty() || !text.contains(from) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(from) {
        let after = &rest[i + from.len()..];
        let next = after.chars().next();
        out.push_str(&rest[..i]);
        if next.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_' || c == '.') {
            out.push_str(from);
        } else {
            out.push_str(to);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// `Adventures/<slug>/.md/<Stem>/x` -> `Adventures/<slug>/index/x` (and the
/// same under `Rules/<edition>/`), for paths written before the move log.
fn legacy_index_paths(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let needle = "/.md/";
    while let Some(i) = rest.find(needle) {
        let head = &rest[..i];
        let after = &rest[i + needle.len()..];
        // The segment before must be a book folder: <cat>/<slug>.
        let seg_start = head.rfind('/').map(|j| j + 1).unwrap_or(0);
        let book = &head[seg_start..];
        let cat_head = &head[..seg_start.saturating_sub(1)];
        let in_category = cat_head.ends_with("Adventures")
            || EDITIONS
                .iter()
                .any(|e| cat_head.ends_with(&format!("Rules/{e}")));
        let book_ok = !book.is_empty()
            && book
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if let (true, true, Some(end)) = (in_category, book_ok, after.find('/')) {
            out.push_str(head);
            out.push('/');
            out.push_str(INDEX_DIR);
            out.push('/');
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[..i + needle.len()]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Save files that may hold book paths: YAML/JSON/Markdown, except the
/// session logs (history), the regenerated digest and machine caches.
pub fn save_text_files(save: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, top: bool, out: &mut Vec<PathBuf>) {
        for p in sorted_entries(dir) {
            let n = name_of(&p);
            if p.is_dir() {
                if n.starts_with('.') || (top && (n == "Sessions" || n == "_backups")) {
                    continue;
                }
                walk(&p, false, out);
            } else if p.is_file()
                && (is_ext(&p, "yaml")
                    || is_ext(&p, "yml")
                    || is_ext(&p, "json")
                    || is_ext(&p, "md"))
                && !(top && n == "digest.md")
            {
                out.push(p);
            }
        }
    }
    let mut v = Vec::new();
    walk(save, true, &mut v);
    v
}

/// Files of `save` whose book paths would change: (path, new text).
pub fn plan_repoint(root: &Path, save: &Path) -> Vec<(PathBuf, String)> {
    let moves = load_moves(root);
    let mut v = Vec::new();
    for f in save_text_files(save) {
        let Ok(text) = fs::read_to_string(&f) else {
            continue;
        };
        if !text.contains("Adventures") && !text.contains("Rules") {
            continue;
        }
        let new = repoint_text(&text, &moves);
        if new != text {
            v.push((f, new));
        }
    }
    v
}
