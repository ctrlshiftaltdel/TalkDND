//! Rulebook front-matter identification and local book registry.

use super::discovery::{book_folders, book_indexes, is_pdf, paged_markdown, sorted_entries};
use super::tidy::rel_dir;
use super::{BookRecord, BookStatus, BOOK_KINDS, EDITIONS};
use anyhow::{bail, Context, Result};
use combat_sim::content::loader::Ruleset;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

const FRONT_PAGES: u32 = 16;
/// Hard cap on bytes read from a converted book (front matter only).
const FRONT_BYTES: usize = 2 * 1024 * 1024;
const BOOKS_FILE: &str = ".talkdnd/books.yaml";
const BOOKS_VERSION: u32 = 1;

/// A short, player-facing name. Never a book's text.
pub fn book_label(kind: &str) -> &'static str {
    match kind {
        "phb" => "Player's Handbook",
        "dmg" => "Dungeon Master's Guide",
        "mm" => "Monster Manual",
        _ => "未知书型",
    }
}

pub fn book_kind(value: &str) -> Option<&'static str> {
    let mut v = String::new();
    for c in value.trim().to_lowercase().chars() {
        if matches!(c, '\'' | '\u{2019}') {
            continue;
        }
        if c.is_ascii_alphanumeric() {
            v.push(c);
        } else if !v.ends_with('-') {
            v.push('-');
        }
    }
    let v = v.trim_matches('-');
    if v == "phb" || v == "players-handbook" || v == "player-handbook" {
        Some("phb")
    } else if v == "dmg" || v == "dungeon-masters-guide" || v == "dungeon-master-guide" {
        Some("dmg")
    } else if v == "mm" || v == "monster-manual" {
        Some("mm")
    } else {
        None
    }
}

/// A pdf2md page marker's page number (`<a id="p12"></a>`,
/// `<!-- PDF p.12 -->`).
fn page_marker_number(line: &str) -> Option<u32> {
    let t = line.trim();
    let num = |s: &str| {
        (!s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            .then(|| s.parse::<u32>().ok())
            .flatten()
    };
    if let Some(rest) = t
        .strip_prefix("<a id=\"p")
        .and_then(|r| r.strip_suffix("\"></a>"))
    {
        return num(rest);
    }
    if let Some(rest) = t
        .strip_prefix("<!-- PDF p.")
        .and_then(|r| r.strip_suffix(" -->"))
    {
        return num(rest);
    }
    None
}

/// Is this line a pdf2md page marker (`<a id="p12"></a>` / `<!-- PDF p.12 -->`)?
pub fn is_page_marker(line: &str) -> bool {
    page_marker_number(line).is_some()
}

/// Front matter read for identification: page-weighted text and title-level
/// headings. It is dropped after classification and never written anywhere.
#[derive(Debug, Default)]
struct FrontMatter {
    pages: Vec<(u32, String)>,
    headings: Vec<String>,
}

fn front_headings(dir: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(dir.join("index.json")) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in v["headings"].as_array().into_iter().flatten() {
        if let Some(t) = item["text"].as_str() {
            if !t.trim().is_empty() {
                out.push(t.to_string());
            }
        }
    }
    for item in v["chapters"].as_array().into_iter().flatten() {
        if let Some(t) = item["title"].as_str() {
            if !t.trim().is_empty() {
                out.push(t.to_string());
            }
        }
    }
    for item in v["intake"]["toc"].as_array().into_iter().flatten() {
        if let Some(t) = item["title"].as_str() {
            if !t.trim().is_empty() {
                out.push(t.to_string());
            }
        }
    }
    out
}

/// Read only the first [`FRONT_PAGES`] pages (or [`FRONT_BYTES`]) of a
/// converted book. No PDF is opened and no hash is computed.
fn front_matter(dir: &Path) -> Result<Option<FrontMatter>> {
    let Some(path) = paged_markdown(dir) else {
        return Ok(None);
    };
    let file =
        fs::File::open(&path).with_context(|| format!("read converted book {}", path.display()))?;
    let mut reader = std::io::BufReader::new(file);
    let mut pages: Vec<(u32, String)> = Vec::new();
    let mut current = 1u32;
    let mut page_text = String::new();
    let mut bytes = 0usize;
    let mut line = String::new();
    loop {
        line.clear();
        let n = std::io::BufRead::read_line(&mut reader, &mut line)?;
        if n == 0 {
            break;
        }
        bytes += n;
        if let Some(page) = page_marker_number(&line) {
            if !page_text.trim().is_empty() {
                pages.push((current, std::mem::take(&mut page_text)));
            }
            current = page;
            if page > FRONT_PAGES {
                break;
            }
            continue;
        }
        if current <= FRONT_PAGES {
            page_text.push_str(&line);
        }
        if bytes >= FRONT_BYTES {
            break;
        }
    }
    if !page_text.trim().is_empty() {
        pages.push((current, page_text));
    }
    pages.retain(|(page, _)| *page <= FRONT_PAGES);
    Ok(Some(FrontMatter {
        pages,
        headings: front_headings(dir),
    }))
}

/// lowercase, apostrophes removed, every other run of non-alphanumerics
/// collapsed to one space. `Player's Handbook` -> `players handbook`.
fn normalize_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = true;
    for ch in text.chars() {
        if matches!(ch, '\'' | '\u{2019}' | '`' | '\u{00b4}') {
            continue;
        }
        if ch.is_alphanumeric() {
            for c in ch.to_lowercase() {
                out.push(c);
            }
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    out.trim().to_string()
}

fn page_weight(page: u32) -> i32 {
    match page {
        1 => 20,
        2 => 16,
        3 => 12,
        4 => 10,
        5..=8 => 5,
        _ => 2,
    }
}

fn title_hits(text: &str, pattern: &str) -> bool {
    let compact = |s: &str| -> String { s.chars().filter(|c| !c.is_whitespace()).collect() };
    text.contains(pattern) || compact(text).contains(&compact(pattern))
}

/// Content features only: title phrases, copyright/publication year and
/// title-level headings. Folder and file names are never passed in.
#[derive(Debug, Default)]
struct Signals {
    books: [i32; 3],
    editions: [i32; 2],
    srd: i32,
}

fn signals(front: &FrontMatter) -> Signals {
    let mut s = Signals::default();
    for (page, text) in &front.pages {
        let norm = normalize_text(text);
        let weight = page_weight(*page);
        for (i, patterns) in [
            &["players handbook", "player handbook"][..],
            &["dungeon masters guide", "dungeon master guide"][..],
            &["monster manual"][..],
        ]
        .iter()
        .enumerate()
        {
            if patterns.iter().any(|p| title_hits(&norm, p)) {
                s.books[i] += weight;
            }
        }
        if *page <= 4 && title_hits(&norm, "system reference document") {
            s.srd += weight;
        }
        for token in norm.split_whitespace() {
            if token == "2014" {
                s.editions[0] += weight;
            } else if token == "2024" || token == "2025" {
                s.editions[1] += weight;
            }
        }
    }
    for heading in &front.headings {
        let norm = normalize_text(heading);
        for (i, patterns) in [
            &["players handbook", "player handbook"][..],
            &["dungeon masters guide", "dungeon master guide"][..],
            &["monster manual"][..],
        ]
        .iter()
        .enumerate()
        {
            if patterns.iter().any(|p| title_hits(&norm, p)) {
                s.books[i] += 1;
            }
        }
    }
    s
}

fn book_ids() -> [&'static str; 3] {
    BOOK_KINDS
}

fn candidates(editions: &[&str], books: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for e in editions {
        for b in books {
            out.push(format!("full-{e}-{b}"));
        }
    }
    out
}

/// Classify a book from its content signature. The rule is deliberately
/// conservative: a missing/conflicting signal yields `Ambiguous`/`Unknown`,
/// never a guess.
fn classify(
    front: &FrontMatter,
) -> (
    BookStatus,
    Option<String>,
    Option<String>,
    Vec<String>,
    String,
) {
    let s = signals(front);
    let top = s
        .books
        .iter()
        .enumerate()
        .max_by_key(|(_, score)| **score)
        .map(|(i, _)| i)
        .unwrap_or(0);
    let top_score = s.books[top];
    let second_score = s
        .books
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != top)
        .map(|(_, score)| *score)
        .max()
        .unwrap_or(0);
    let book_choice = (top_score >= 18 && top_score >= second_score + 8).then_some(book_ids()[top]);

    let (e0, e1) = (s.editions[0], s.editions[1]);
    let edition_choice = if e0 >= 12 && e0 >= e1 + 8 {
        Some(EDITIONS[0])
    } else if e1 >= 12 && e1 >= e0 + 8 {
        Some(EDITIONS[1])
    } else {
        None
    };

    let matched_books: Vec<&str> = s
        .books
        .iter()
        .enumerate()
        .filter(|(_, score)| **score > 0)
        .map(|(i, _)| book_ids()[i])
        .collect();
    let matched_editions: Vec<&str> = s
        .editions
        .iter()
        .enumerate()
        .filter(|(_, score)| **score > 0)
        .map(|(i, _)| EDITIONS[i])
        .collect();

    if s.srd >= 18 && s.srd > top_score {
        return (
            BookStatus::SrdOnly,
            None,
            None,
            Vec::new(),
            format!(
                "pages={}, title=system-reference-document",
                front.pages.len()
            ),
        );
    }

    let page_count = front
        .pages
        .iter()
        .map(|(page, _)| *page)
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let evidence = format!(
        "pages={page_count}, title={}, year={}",
        if matched_books.is_empty() {
            "none".to_string()
        } else {
            matched_books.join(",")
        },
        if matched_editions.is_empty() {
            "none".to_string()
        } else {
            matched_editions.join(",")
        }
    );

    match (book_choice, edition_choice) {
        (Some(book), Some(edition)) => (
            BookStatus::Identified,
            Some(edition.to_string()),
            Some(book.to_string()),
            Vec::new(),
            evidence,
        ),
        (Some(book), None) => {
            let editions = if matched_editions.is_empty() {
                EDITIONS.to_vec()
            } else {
                matched_editions
            };
            (
                BookStatus::Ambiguous,
                None,
                Some(book.to_string()),
                candidates(&editions, &[book]),
                evidence,
            )
        }
        (None, Some(edition)) => {
            let books = if matched_books.is_empty() {
                book_ids().to_vec()
            } else {
                matched_books
            };
            (
                BookStatus::Ambiguous,
                Some(edition.to_string()),
                None,
                candidates(&[edition], &books),
                evidence,
            )
        }
        (None, None) => {
            let editions = if matched_editions.is_empty() {
                EDITIONS.to_vec()
            } else {
                matched_editions
            };
            let books = if matched_books.is_empty() {
                book_ids().to_vec()
            } else {
                matched_books
            };
            (
                BookStatus::Unknown,
                None,
                None,
                candidates(&editions, &books),
                evidence,
            )
        }
    }
}

fn index_stamp(dir: &Path) -> String {
    let Some(p) = paged_markdown(dir) else {
        return String::new();
    };
    let meta = fs::metadata(&p);
    let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{mtime}:{len}")
}

fn has_pdf(folder: &Path) -> bool {
    sorted_entries(folder).into_iter().any(|p| is_pdf(&p))
}

/// Scan `Rules/2014/` and `Rules/2024/` and identify each converted book from
/// its first pages (or verified `book.manifest.json` for bundled assets).
/// The folder and file names are never used as evidence.
pub fn scan_books(root: &Path) -> Result<Vec<BookRecord>> {
    let mut out = Vec::new();
    let mut seen_managed = std::collections::BTreeSet::new();
    for layer in EDITIONS {
        let category = root.join("Rules").join(layer);
        for folder in book_folders(&category) {
            let folder_rel = rel_dir(root, &folder);
            let folder_key = folder_rel.trim_end_matches('/').to_string();
            if let Some(check) = crate::asset::verify_managed_book(root, &folder_key) {
                seen_managed.insert(folder_key);
                if check.ok {
                    if let Some(manifest) = check.manifest {
                        let edition = manifest.edition.clone().or_else(|| Some(layer.to_string()));
                        let book = manifest.book_kind.clone();
                        let stamp = format!(
                            "bundled:{}:{}",
                            manifest.asset_version, check.locked.manifest_sha256
                        );
                        out.push(BookRecord {
                            edition,
                            book,
                            status: BookStatus::Identified,
                            source: folder_rel,
                            method: "bundled_manifest".into(),
                            evidence: format!(
                                "bundle={} asset_version={} book_id={}",
                                check.bundle_id, manifest.asset_version, manifest.id
                            ),
                            stamp,
                            candidates: Vec::new(),
                        });
                        continue;
                    }
                }
                out.push(BookRecord {
                    edition: None,
                    book: None,
                    status: BookStatus::Unknown,
                    source: folder_rel,
                    method: "bundled_error".into(),
                    evidence: check
                        .error
                        .unwrap_or_else(|| "managed_asset_verification_failed".into()),
                    stamp: String::new(),
                    candidates: Vec::new(),
                });
                continue;
            }

            let indexes = book_indexes(&folder);
            let pdf = has_pdf(&folder);
            if indexes.is_empty() {
                if pdf {
                    out.push(BookRecord {
                        edition: None,
                        book: None,
                        status: BookStatus::MissingIndex,
                        source: folder_rel,
                        method: "content".into(),
                        evidence: "pdf_without_index".into(),
                        stamp: String::new(),
                        candidates: Vec::new(),
                    });
                }
                continue;
            }
            if !pdf {
                for dir in indexes {
                    out.push(BookRecord {
                        edition: None,
                        book: None,
                        status: BookStatus::MissingIndex,
                        source: rel_dir(root, &dir),
                        method: "content".into(),
                        evidence: "index_without_pdf".into(),
                        stamp: index_stamp(&dir),
                        candidates: Vec::new(),
                    });
                }
                continue;
            }
            for dir in indexes {
                let source = rel_dir(root, &dir);
                let stamp = index_stamp(&dir);
                let front = match front_matter(&dir) {
                    Ok(Some(f)) if !f.pages.is_empty() => f,
                    Ok(_) => {
                        out.push(BookRecord {
                            edition: None,
                            book: None,
                            status: BookStatus::MissingIndex,
                            source,
                            method: "content".into(),
                            evidence: "no_paged_markdown".into(),
                            stamp,
                            candidates: Vec::new(),
                        });
                        continue;
                    }
                    Err(_) => {
                        out.push(BookRecord {
                            edition: None,
                            book: None,
                            status: BookStatus::Unknown,
                            source,
                            method: "content".into(),
                            evidence: "unreadable_front_matter".into(),
                            stamp,
                            candidates: Vec::new(),
                        });
                        continue;
                    }
                };
                let (status, edition, book, candidates, evidence) = classify(&front);
                out.push(BookRecord {
                    edition,
                    book,
                    status,
                    source,
                    method: "content".into(),
                    evidence,
                    stamp,
                    candidates,
                });
            }
        }
    }
    for dir in crate::asset::managed_book_dirs(root) {
        if seen_managed.contains(&dir) {
            continue;
        }
        if !EDITIONS
            .iter()
            .any(|e| dir.starts_with(&format!("Rules/{e}/")))
        {
            continue;
        }
        if let Some(check) = crate::asset::verify_managed_book(root, &dir) {
            if !check.ok {
                out.push(BookRecord {
                    edition: None,
                    book: None,
                    status: BookStatus::Unknown,
                    source: format!("{dir}/"),
                    method: "bundled_error".into(),
                    evidence: check
                        .error
                        .unwrap_or_else(|| "managed_asset_missing".into()),
                    stamp: String::new(),
                    candidates: Vec::new(),
                });
            }
        }
    }
    out.sort_by(|a, b| a.source.cmp(&b.source));
    Ok(out)
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct BookRegistry {
    #[serde(default = "books_version")]
    version: u32,
    #[serde(default)]
    books: Vec<BookRecord>,
}

fn books_version() -> u32 {
    BOOKS_VERSION
}

/// The last scan's records (audit: source, method, evidence, pack state).
pub fn load_books(root: &Path) -> Vec<BookRecord> {
    fs::read_to_string(root.join(BOOKS_FILE))
        .ok()
        .and_then(|t| serde_norway::from_str::<BookRegistry>(&t).ok())
        .map(|r| r.books)
        .unwrap_or_default()
}

fn save_books(root: &Path, books: &[BookRecord]) -> Result<()> {
    let text = format!(
        "# TalkDND book identification (local, never commit). Contents are book\n# type/edition/status only; never book text or absolute paths.\n{}",
        serde_norway::to_string(&BookRegistry {
            version: BOOKS_VERSION,
            books: books.to_vec(),
        })?
    );
    combat_sim::fsutil::atomic_write(root.join(BOOKS_FILE), text.as_bytes())
}

/// Scan and register, keeping a player's manual choice while the converted
/// source is unchanged. Idempotent: an unchanged scan writes nothing.
pub fn scan_and_register(root: &Path) -> Result<Vec<BookRecord>> {
    let old = load_books(root);
    let mut fresh = scan_books(root)?;
    for record in &mut fresh {
        if record.method == "bundled_error" || record.method == "bundled_manifest" {
            continue;
        }
        if matches!(record.status, BookStatus::Ambiguous | BookStatus::Unknown) {
            if let Some(manual) = old.iter().find(|o| {
                o.method == "manual"
                    && o.source == record.source
                    && !o.stamp.is_empty()
                    && o.stamp == record.stamp
            }) {
                *record = manual.clone();
            }
        }
    }
    if old != fresh {
        save_books(root, &fresh)?;
    }
    Ok(fresh)
}

/// Record the player's explicit choice for an ambiguous/unknown converted
/// book. The source stamp is kept, so a later reconversion asks again.
pub fn choose_book(root: &Path, query: &str, edition: &str, kind: &str) -> Result<BookRecord> {
    let edition = Ruleset::parse(edition)
        .map(|ruleset| ruleset.edition())
        .map_err(|_| {
            anyhow::anyhow!(
                "无效的规则版本「{edition}」；可选 {} 或 2014 / 2024",
                Ruleset::VALUES.join(" / ")
            )
        })?;
    let kind = book_kind(kind)
        .ok_or_else(|| anyhow::anyhow!("无效的书型「{kind}」；可选 {}", BOOK_KINDS.join(" / ")))?;
    let mut records = scan_and_register(root)?;
    let needle = query.trim().trim_end_matches('/');
    if needle.is_empty() {
        bail!("请指定要识别的书：书库文件夹或 library scan 显示的 source");
    }
    let hits: Vec<usize> = records
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            let source = r.source.trim_end_matches('/');
            source == needle
                || source.ends_with(&format!("/{needle}"))
                || source.contains(&format!("/{needle}/"))
        })
        .map(|(i, _)| i)
        .collect();
    if hits.is_empty() {
        bail!(
            "没有找到「{query}」的转换索引；先运行 `talkdnd library scan`（目标：{edition} {}）",
            book_label(kind)
        );
    }
    if hits.len() > 1 {
        let sources: Vec<String> = hits.iter().map(|i| records[*i].source.clone()).collect();
        bail!(
            "「{query}」对应多份索引：{}；请用 library scan 显示的完整 source（目标：{edition} {}）",
            sources.join("、"),
            book_label(kind)
        );
    }
    let i = hits[0];
    if records[i].method == "bundled_manifest" || records[i].method == "bundled_error" {
        bail!(
            "{} 是内置受管资产，不能用 library choose 手动解锁；请运行 `talkdnd asset verify` 或 `talkdnd asset install <id>`",
            records[i].source
        );
    }
    if records[i].status == BookStatus::SrdOnly {
        bail!("{} 是 SRD 索引，不能当作完整书解锁", records[i].source);
    }
    if records[i].status == BookStatus::MissingIndex {
        bail!(
            "{} 缺少 PDF 或转换索引，不能手动解锁；先放入 PDF 并按 pdf2md 转换",
            records[i].source
        );
    }
    records[i].edition = Some(edition.to_string());
    records[i].book = Some(kind.to_string());
    records[i].status = BookStatus::Identified;
    records[i].method = "manual".into();
    records[i].evidence = "manual_choice".into();
    records[i].candidates.clear();
    let chosen = records[i].clone();
    save_books(root, &records)?;
    Ok(chosen)
}
