//! Structural book index (P07; LetsPlay/docs/campaign-continuity.md §4.6/§5.5).
//!
//! `talkdnd adventure index ...` builds and searches a title-level index of
//! a converted book (chapters, sections, maps, figures, statblocks) so the DM
//! never reads a whole book to find one section. The built index lives in the
//! book's own `index/structured.json` and holds titles, page numbers and
//! anchors only — never body text. It is derived from pdf2md's existing
//! output (`index.json` plus the paged Markdown) and is rebuilt only when
//! that source changes.

use crate::asset::BookManifest;
use crate::{adventure, library, progress, save, start, update};
use anyhow::{anyhow, bail, Context, Result};
use clap::Subcommand;
use combat_sim::fsutil::atomic_write;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// The built index, inside the book's `index/`.
const STRUCTURED: &str = "structured.json";
/// The only `structured.json` version this program writes and reads.
const VERSION: u32 = 1;
/// How far above the index folder the book's PDF is looked for.
const PDF_SEARCH_UP: usize = 2;

#[derive(Subcommand, Clone)]
pub enum Cmd {
    /// Build or refresh the index (unchanged sources are skipped)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Build {
        /// Book slug or title (default: this save's adventure)
        #[arg(long)]
        book: Option<String>,
    },
    /// Show the index: titles, pages, anchors (never body text)
    Show {
        /// Book slug or title
        book: String,
    },
    /// Search titles/section/figure/statblock labels only
    Search {
        /// Book slug or title
        book: String,
        /// Words or phrase to find
        query: Vec<String>,
    },
    /// List visual assets on a given PDF page of a verified book (metadata only)
    Assets {
        /// Book slug or title
        book: String,
        /// 1-based PDF page number
        #[arg(long)]
        page: u32,
    },
    /// Inspect one visual asset's structured description (DM only; adventure books fail-closed on ahead/unknown/ambiguous progress)
    ///
    /// 存档启用成长协议后，带 `--reason` 的冒险书超前查图审计会在写会话日志前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。规则书或无须写日志的只读查询不受阻断。
    Describe {
        /// Book slug or title
        book: String,
        /// Exact visual asset or image ID (e.g. p0042-m1)
        id: String,
        /// Required explicit DM acknowledgement
        #[arg(long)]
        dm: bool,
        /// Print the compact visual prompt entry from index/visual-prompts.json instead of the full structured JSON
        #[arg(long)]
        prompt: bool,
        /// Required auditable reason when inspecting an adventure asset ahead of progress or when progress/page mapping is unknown or ambiguous
        #[arg(long)]
        reason: Option<String>,
    },
}

/// `adventure index build|show|search|assets|describe` (P07, TASK-0060, Phase 6B).
pub fn run(root: &Path, save: Option<&Path>, cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Build { book } => {
            for d in index_dirs(root, save, book.as_deref())? {
                println!("{}", build_one(root, &d)?);
            }
        }
        Cmd::Show { book } => show(root, save, &book)?,
        Cmd::Search { book, query } => search(root, save, &book, &query.join(" "))?,
        Cmd::Assets { book, page } => assets(root, save, &book, page)?,
        Cmd::Describe {
            book,
            id,
            dm,
            prompt,
            reason,
        } => describe(root, save, &book, &id, dm, prompt, reason.as_deref())?,
    }
    Ok(())
}

// ---------------------------------------------------------------- structured

/// `index/structured.json`, version 1. Titles, pages and anchors only: no
/// body text, page images or extracted prose is ever stored here.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    #[serde(default)]
    pub version: u32,
    /// Book folder slug (`Adventures/<slug>` or `Rules/<edition>/<slug>`).
    #[serde(default)]
    pub book: String,
    #[serde(default)]
    pub source: Source,
    /// Every Markdown heading, in document order.
    #[serde(default)]
    pub headings: Vec<Heading>,
    #[serde(default)]
    pub chapters: Vec<Entry>,
    #[serde(default)]
    pub maps: Vec<Entry>,
    #[serde(default)]
    pub figures: Vec<Entry>,
    #[serde(default)]
    pub statblocks: Vec<Entry>,
    #[serde(default)]
    pub low_quality_pages: Vec<u32>,
}

/// Where the index came from: the book's PDF relative to its folder, with
/// its sha256 — or, when the PDF cannot be read, its mtime in seconds.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    #[serde(default)]
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtime: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_digest: Option<String>,
}

/// A Markdown heading with its PDF page.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heading {
    #[serde(default)]
    pub level: u32,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    pub anchor: String,
}

/// One labelled position in the book: a chapter, map, figure or statblock.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub page: u32,
    #[serde(default)]
    pub anchor: String,
}

fn entry(title: String, page: u32) -> Entry {
    Entry {
        title,
        page,
        anchor: format!("p{page}"),
    }
}

// ------------------------------------------------------------- locating books

/// Index folders of `--book` (a path or a book name), else of the save's
/// adventure. A book split into several PDFs yields every part, best match
/// first; an explicit name may also name a rulebook.
fn index_dirs(root: &Path, save: Option<&Path>, book: Option<&str>) -> Result<Vec<PathBuf>> {
    let want = match book {
        Some(b) => b.to_string(),
        None => {
            let s = save
                .ok_or_else(|| anyhow!("当前目录没有存档；请指定 --book <书名>，或先创建存档"))?;
            start::adventure_slug(s).ok_or_else(|| {
                anyhow!(
                    "本存档没有设置冒险；先用 `talkdnd chargen set adventure …`，或加 --book <书名>"
                )
            })?
        }
    };
    // A path to an index folder or to a book folder.
    for c in [PathBuf::from(&want), root.join(&want)] {
        if c.join("index.json").is_file() || c.join(STRUCTURED).is_file() {
            return Ok(vec![c]);
        }
        let dirs = library::book_indexes(&c);
        if !dirs.is_empty() {
            return Ok(dirs);
        }
        if c.join("book.manifest.json").is_file() && c.join("index").is_dir() {
            return Ok(vec![c.join("index")]);
        }
    }
    // A book name: this save's Adventures first, then both rulesets.
    let mut out = library::adventure_indexes(root, &want);
    if book.is_some() {
        let mut rules: Vec<(u8, usize, PathBuf)> = Vec::new();
        for (n, rs) in library::EDITIONS.iter().enumerate() {
            for (key, d) in library::category_indexes(&root.join("Rules").join(rs)) {
                if let Some(rank) = library::key_rank(&key, &want) {
                    rules.push((rank, n, d));
                }
            }
        }
        rules.sort();
        out.extend(rules.into_iter().map(|(_, _, d)| d));
    }
    // Also check managed bundled books by manifest id or folder slug (even if index.json is absent).
    if out.is_empty() {
        let managed = crate::asset::managed_book_dirs(root);
        let want_slug = library::slug(&want);
        for rel_dir in managed {
            let dir = root.join(&rel_dir);
            let dir_name = name_of(&dir);
            let idx_dir = dir.join("index");
            if idx_dir.is_dir()
                && (dir_name.eq_ignore_ascii_case(&want) || library::slug(&dir_name) == want_slug)
            {
                out.push(idx_dir);
            } else if idx_dir.is_dir() {
                if let Ok(Some(m)) = crate::asset::load_verified_book_manifest(root, &dir) {
                    if m.id.eq_ignore_ascii_case(&want) || library::slug(&m.id) == want_slug {
                        out.push(idx_dir);
                    }
                }
            }
        }
    }
    if out.is_empty() {
        bail!(
            "没有找到「{want}」的已转换书籍；把 PDF 放进 Adventures/ 或 Rules/<版本>/，再按 LetsPlay/docs/pdf2md.md 用 pdf2md 转换"
        );
    }
    Ok(out)
}

// ------------------------------------------------------------ managed checks

/// Strict validation of a managed book's `structured.json`:
/// - `version == 1` (rejects 0 or > 1)
/// - `source.content_digest` matches verified `manifest.content_digest`
/// - `book` matches the book folder slug or `manifest.id`
/// - every heading / chapter / map / figure / statblock has `page >= 1` (and `<= max_page` if known)
///   and exact anchor `p<page>`
/// - every `low_quality_pages` entry is `>= 1` (and `<= max_page` if known)
fn validate_managed_structured_index(
    idx: &Index,
    manifest: &BookManifest,
    dir: &Path,
) -> Result<()> {
    if idx.version != VERSION {
        bail!(
            "受管书 structured.json 版本必须为 {}（当前 {}）",
            VERSION,
            idx.version
        );
    }
    if idx.source.content_digest.as_deref() != Some(manifest.content_digest.as_str()) {
        bail!(
            "受管书 structured.json source.content_digest（{:?}）与已验证 book.manifest.json（{}）不一致",
            idx.source.content_digest,
            manifest.content_digest
        );
    }
    let expected_slug = book_key(dir);
    if idx.book != expected_slug && idx.book != manifest.id && idx.book != manifest.slug {
        bail!(
            "受管书 structured.json book（`{}`）与书目录（`{}` / `{}` / `{}`）不一致",
            idx.book,
            expected_slug,
            manifest.id,
            manifest.slug
        );
    }
    let max_page = match (
        max_page_from_dir(dir),
        (manifest.source_pages > 0).then_some(manifest.source_pages),
    ) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    let check_page_anchor = |kind: &str, page: u32, anchor: &str| -> Result<()> {
        if page == 0 {
            bail!("受管书 structured.json {kind} 页码必须 >= 1");
        }
        if let Some(mp) = max_page {
            if page > mp {
                bail!("受管书 structured.json {kind} 页码 {page} 超出本书最大页界 {mp}");
            }
        }
        let expected = format!("p{page}");
        if anchor != expected {
            bail!("受管书 structured.json {kind} 锚点 `{anchor}` 与页码 `{expected}` 不一致");
        }
        Ok(())
    };
    for h in &idx.headings {
        check_page_anchor("heading", h.page, &h.anchor)?;
    }
    for c in &idx.chapters {
        check_page_anchor("chapter", c.page, &c.anchor)?;
    }
    for m in &idx.maps {
        check_page_anchor("map", m.page, &m.anchor)?;
    }
    for f in &idx.figures {
        check_page_anchor("figure", f.page, &f.anchor)?;
    }
    for s in &idx.statblocks {
        check_page_anchor("statblock", s.page, &s.anchor)?;
    }
    for &p in &idx.low_quality_pages {
        if p == 0 {
            bail!("受管书 structured.json low_quality_pages 含非法页码 0");
        }
        if let Some(mp) = max_page {
            if p > mp {
                bail!("受管书 structured.json low_quality_pages 页码 {p} 超出最大页界 {mp}");
            }
        }
    }
    Ok(())
}

/// Determine the highest `<a id="pN">` page number in the book's paged Markdown, if present.
fn max_page_from_dir(dir: &Path) -> Option<u32> {
    let pages_path = pages_markdown(dir)?;
    let md = fs::read_to_string(&pages_path).ok()?;
    let mut max_p: u32 = 0;
    for line in md.lines() {
        if let Some(p) = parse_anchor_page(line) {
            if p > max_p {
                max_p = p;
            }
        }
    }
    (max_p > 0).then_some(max_p)
}

fn parse_anchor_page(line: &str) -> Option<u32> {
    let start = line.find("<a id=\"p")? + "<a id=\"p".len();
    let digits: String = line[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

// ------------------------------------------------------------------- building

/// Build one book's `structured.json`, or report that it is up to date.
fn build_one(root: &Path, dir: &Path) -> Result<String> {
    let book_dir = dir.parent().unwrap_or(dir);
    if crate::asset::is_bundled_book_dir(root, book_dir) {
        let manifest = crate::asset::load_verified_book_manifest(root, book_dir)
            .and_then(|opt| opt.ok_or_else(|| anyhow!("缺少 book.manifest.json")))
            .map_err(|e| {
                anyhow!(
                    "内置书索引为只读且校验失败（{e}）；请运行 `talkdnd asset verify` 或 `talkdnd asset install <id>` 修复"
                )
            })?;
        let out = dir.join(STRUCTURED);
        if !out.is_file() {
            bail!(
                "内置书缺少只读结构索引 {}；请运行 `talkdnd asset verify` 或 `talkdnd asset install <id>` 修复",
                rel(root, &out)
            );
        }
        let text = fs::read_to_string(&out).with_context(|| format!("read {}", out.display()))?;
        let old: Index = serde_json::from_str(&text).map_err(|e| {
            anyhow!(
                "内置书结构索引 {} 损坏（{e}）；请运行 `talkdnd asset verify` 或 `talkdnd asset install <id>` 修复",
                rel(root, &out)
            )
        })?;
        validate_managed_structured_index(&old, &manifest, dir)?;
        return Ok(format!(
            "内置书索引只读且已校验：{}（标题 {}、章节 {}、地图 {}、图 {}、数据卡 {}）",
            rel(root, &out),
            old.headings.len(),
            old.chapters.len(),
            old.maps.len(),
            old.figures.len(),
            old.statblocks.len(),
        ));
    }
    let fresh = derive(dir)?;
    let out = dir.join(STRUCTURED);
    if out.is_file() {
        let text = fs::read_to_string(&out).with_context(|| format!("read {}", out.display()))?;
        let old: Index = serde_json::from_str(&text).map_err(|e| {
            anyhow!(
                "{} 损坏（{e}）；请删除该文件后重新运行 `talkdnd adventure index build`",
                out.display()
            )
        })?;
        if old.version > VERSION {
            bail!(
                "{} 的版本是 {}，本程序只支持版本 {}；请升级 talkdnd",
                out.display(),
                old.version,
                VERSION
            );
        }
        if old == fresh {
            return Ok(format!("索引已跳过（来源未变）：{}", rel(root, &out)));
        }
    }
    let mut text = serde_json::to_string_pretty(&fresh)?;
    text.push('\n');
    atomic_write(&out, text.as_bytes())?;
    Ok(format!(
        "索引已重建：{}（标题 {}、章节 {}、地图 {}、图 {}、数据卡 {}、低质量页 {}）",
        rel(root, &out),
        fresh.headings.len(),
        fresh.chapters.len(),
        fresh.maps.len(),
        fresh.figures.len(),
        fresh.statblocks.len(),
        fresh.low_quality_pages.len(),
    ))
}

/// Pure deterministic derivation of `Index` from parsed `index.json` metadata.
/// Zero filesystem, PDF, `mtime`, or `index/manifest.json` dependencies.
pub fn derive_pure(
    book: String,
    idx: &serde_json::Value,
    fallback_chapters: Option<&[serde_json::Value]>,
    source: Source,
) -> Result<Index> {
    if !idx.is_object() {
        bail!("index.json 不是预期的 JSON 对象结构");
    }

    let mut headings: Vec<Heading> = Vec::new();
    for h in idx["headings"].as_array().into_iter().flatten() {
        let level = page_field(&h["level"]);
        let title = str_field(&h["text"]);
        let page = page_field(&h["page"]);
        if level == 0 || title.is_empty() || page == 0 {
            continue;
        }
        headings.push(Heading {
            level,
            title,
            page,
            anchor: format!("p{page}"),
        });
    }
    if headings.is_empty() {
        bail!(
            "index.json 里还没有标题；pdf2md 可能没转完，或整本需要 OCR（见 LetsPlay/docs/pdf2md.md）"
        );
    }

    let chapter_of = |v: &serde_json::Value| {
        let title = str_field(&v["title"]);
        let page = page_field(&v["page"]);
        (!title.is_empty() && page > 0).then_some(entry(title, page))
    };
    let mut chapters: Vec<Entry> = Vec::new();
    for c in idx["chapters"].as_array().into_iter().flatten() {
        if let Some(e) = chapter_of(c) {
            chapters.push(e);
        }
    }
    if chapters.is_empty() {
        if let Some(fb) = fallback_chapters {
            for c in fb {
                if let Some(e) = chapter_of(c) {
                    chapters.push(e);
                }
            }
        }
    }
    if chapters.is_empty() {
        for h in &headings {
            if looks_like_chapter(&h.title) {
                chapters.push(entry(h.title.clone(), h.page));
            }
        }
    }

    let mut maps: Vec<Entry> = Vec::new();
    for m in idx["maps"].as_array().into_iter().flatten() {
        let page = page_field(&m["page"]);
        if page == 0 {
            continue;
        }
        let mut title = str_field(&m["caption"]);
        if title.is_empty() {
            title = format!("Map p.{page}");
        }
        maps.push(entry(title, page));
    }

    let mut figures: Vec<Entry> = Vec::new();
    for f in idx["figures"].as_array().into_iter().flatten() {
        let page = page_field(&f["page"]);
        if page == 0 {
            continue;
        }
        figures.push(entry(format!("Figure p.{page}"), page));
    }

    let checks: Vec<(u32, String)> = idx["statblock_checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let page = page_field(&c["page"]);
            let name = str_field(&c["name"]);
            (page > 0 && !name.is_empty()).then_some((page, name))
        })
        .collect();
    let mut statblocks: Vec<Entry> = Vec::new();
    for s in idx["statblocks"].as_array().into_iter().flatten() {
        let page = page_field(s);
        if page == 0 {
            continue;
        }
        let title = checks
            .iter()
            .find(|(p, _)| *p == page)
            .map(|(_, n)| n.clone())
            .or_else(|| {
                headings
                    .iter()
                    .rev()
                    .find(|h| h.page <= page)
                    .map(|h| h.title.clone())
            })
            .unwrap_or_else(|| format!("Stat block p.{page}"));
        statblocks.push(entry(title, page));
    }

    let mut low: Vec<u32> = idx["low_quality_pages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_u64())
        .map(|p| p as u32)
        .filter(|p| *p > 0)
        .collect();
    low.sort_unstable();
    low.dedup();

    chapters.sort_by_key(|e| e.page);
    maps.sort_by_key(|e| e.page);
    figures.sort_by_key(|e| e.page);
    statblocks.sort_by_key(|e| e.page);

    Ok(Index {
        version: VERSION,
        book,
        source,
        headings,
        chapters,
        maps,
        figures,
        statblocks,
        low_quality_pages: low,
    })
}

/// The structured index of one book folder, derived from its pdf2md output.
/// Deterministic: identical inputs give an identical value.
fn derive(dir: &Path) -> Result<Index> {
    let idx_path = dir.join("index.json");
    if !idx_path.is_file() {
        bail!(
            "缺少 {}；这本书还没有 pdf2md 索引，先按 LetsPlay/docs/pdf2md.md 转换",
            idx_path.display()
        );
    }
    let text =
        fs::read_to_string(&idx_path).with_context(|| format!("read {}", idx_path.display()))?;
    let idx: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
        anyhow!(
            "{} 损坏（{e}）；请重新运行 pdf2md 转换，或删掉该书的 index/ 后重试",
            idx_path.display()
        )
    })?;
    let stem = library::index_stem(dir);
    let pages = pages_markdown(dir).ok_or_else(|| {
        anyhow!(
            "缺少 {}；这本书还没有 pdf2md 页码版，先按 LetsPlay/docs/pdf2md.md 转换",
            dir.join(format!("{stem}.pages.md")).display()
        )
    })?;

    let manifest_val = manifest_json(dir);
    let fallback_chapters = manifest_val
        .as_ref()
        .and_then(|m| m["intake"]["chapters"].as_array())
        .map(|v| v.as_slice());

    let name = pdf_name(dir, &idx);
    let source = match find_pdf(dir, &name) {
        Some(pdf) => match fs::read(&pdf) {
            Ok(bytes) => Source {
                path: name,
                sha256: Some(update::sha256_hex(&bytes)),
                mtime: None,
                content_digest: None,
            },
            Err(_) => Source {
                path: name,
                sha256: None,
                mtime: Some(mtime_secs(&pdf)),
                content_digest: None,
            },
        },
        None => Source {
            path: name,
            sha256: None,
            mtime: Some(mtime_secs(&pages)),
            content_digest: dir
                .parent()
                .and_then(|p| crate::asset::compute_content_digest(p).ok()),
        },
    };

    derive_pure(book_key(dir), &idx, fallback_chapters, source)
}

// --------------------------------------------------------------- show / search

/// Every resolved book's stored index, best match first.
fn load_all(root: &Path, save: Option<&Path>, book: &str) -> Result<Vec<(PathBuf, Index)>> {
    let dirs = index_dirs(root, save, Some(book))?;
    let mut out = Vec::new();
    for d in dirs {
        let book_dir = d.parent().unwrap_or(&d);
        let bundled = crate::asset::is_bundled_book_dir(root, book_dir);
        let verified_manifest = if bundled {
            Some(
                crate::asset::load_verified_book_manifest(root, book_dir)
                    .and_then(|opt| opt.ok_or_else(|| anyhow!("缺少 book.manifest.json")))
                    .map_err(|e| {
                        anyhow!(
                            "内置书资产校验失败（{e}）；请运行 `talkdnd asset verify` 或 `talkdnd asset install <id>` 修复"
                        )
                    })?,
            )
        } else {
            None
        };
        let p = d.join(STRUCTURED);
        if !p.is_file() {
            if bundled {
                bail!(
                    "内置书 {} 缺少结构索引；请运行 `talkdnd asset verify` 或 `talkdnd asset install <id>` 修复",
                    rel(root, &d)
                );
            }
            bail!(
                "{} 还没有结构索引；先运行 `talkdnd adventure index build --book {book}`",
                rel(root, &d)
            );
        }
        let text = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
        let idx: Index = serde_json::from_str(&text).map_err(|e| {
            if bundled {
                anyhow!(
                    "内置书结构索引 {} 损坏（{e}）；请运行 `talkdnd asset verify` 或 `talkdnd asset install <id>` 修复",
                    rel(root, &p)
                )
            } else {
                anyhow!(
                    "{} 损坏（{e}）；请删除该文件后重新运行 `talkdnd adventure index build`",
                    p.display()
                )
            }
        })?;
        if let Some(manifest) = verified_manifest.as_ref() {
            validate_managed_structured_index(&idx, manifest, &d)?;
        } else if idx.version > VERSION {
            bail!(
                "{} 的版本是 {}，本程序只支持版本 {}；请升级 talkdnd",
                p.display(),
                idx.version,
                VERSION
            );
        }
        out.push((d, idx));
    }
    Ok(out)
}

/// `adventure index show <book>`: titles, pages and anchors — never body.
fn show(root: &Path, save: Option<&Path>, book: &str) -> Result<()> {
    for (dir, idx) in load_all(root, save, book)? {
        println!(
            "索引：{}（只含标题、页码与锚点，不含正文）",
            rel(root, &dir.join(STRUCTURED))
        );
        println!("来源：{}（{}）", idx.source.path, source_desc(&idx.source));
        println!("章节（{}）：", idx.chapters.len());
        print_entries(&idx.chapters);
        println!("节（{}）：", idx.headings.len());
        for h in &idx.headings {
            println!(
                "  {}{} — p.{} #{}",
                "  ".repeat(h.level.saturating_sub(1) as usize),
                h.title,
                h.page,
                h.anchor
            );
        }
        println!("地图（{}）：", idx.maps.len());
        print_entries(&idx.maps);
        println!("图（{}）：", idx.figures.len());
        print_entries(&idx.figures);
        println!("数据卡（{}）：", idx.statblocks.len());
        print_entries(&idx.statblocks);
        let low: Vec<String> = idx
            .low_quality_pages
            .iter()
            .map(|p| p.to_string())
            .collect();
        println!(
            "低质量页（{}）：{}",
            low.len(),
            if low.is_empty() {
                "（无）".to_string()
            } else {
                low.join(", ")
            }
        );
    }
    Ok(())
}

fn print_entries(entries: &[Entry]) {
    if entries.is_empty() {
        println!("  （无）");
        return;
    }
    for e in entries {
        println!("  {} — p.{} #{}", e.title, e.page, e.anchor);
    }
}

/// `adventure index search <book> <query>`: titles, chapter, figure and
/// statblock labels only — never body text.
fn search(root: &Path, save: Option<&Path>, book: &str, query: &str) -> Result<()> {
    let q = adventure::normalize_for_search(query);
    if q.is_empty() {
        bail!("搜索词去掉标点后为空");
    }
    let books = load_all(root, save, book)?;
    let multi = books.len() > 1;
    let mut hits = 0usize;
    for (dir, idx) in &books {
        let part = if multi {
            format!("{}，", library::index_stem(dir))
        } else {
            String::new()
        };
        let sections: Vec<Entry> = idx
            .headings
            .iter()
            .map(|h| Entry {
                title: h.title.clone(),
                page: h.page,
                anchor: h.anchor.clone(),
            })
            .collect();
        let kinds: [(&str, &Vec<Entry>); 5] = [
            ("章", &idx.chapters),
            ("节", &sections),
            ("地图", &idx.maps),
            ("图", &idx.figures),
            ("数据卡", &idx.statblocks),
        ];
        for (kind, entries) in kinds {
            for e in entries {
                if adventure::normalize_for_search(&e.title).contains(&q) {
                    println!("  [{kind}]{part}{} — p.{} #{}", e.title, e.page, e.anchor);
                    hits += 1;
                }
            }
        }
    }
    if hits == 0 {
        println!(
            "没有找到标题含「{}」的条目；索引只匹配标题/章节/图示/数据卡标签，不搜正文",
            query.trim()
        );
    }
    Ok(())
}

// ------------------------------------------------------------ assets/describe

/// `adventure index assets <book> --page <N>`: list verified visual assets on PDF page `N`.
fn assets(root: &Path, save: Option<&Path>, book: &str, page: u32) -> Result<()> {
    if page == 0 {
        bail!("--page 必须为 >= 1 的 PDF 页码");
    }
    let dirs = index_dirs(root, save, Some(book))?;
    let mut found_any = false;
    for dir in dirs {
        let book_dir = dir.parent().unwrap_or(&dir);
        if !crate::asset::is_bundled_book_dir(root, book_dir) {
            bail!(
                "「{}」不是受管内置书，暂不支持 `adventure index assets`",
                rel(root, book_dir)
            );
        }
        let Some(manifest) = crate::asset::load_verified_book_manifest(root, book_dir)? else {
            bail!("「{}」缺少 book.manifest.json", rel(root, book_dir));
        };
        if manifest.schema_version == 2 {
            for a in &manifest.assets {
                let pages: BTreeSet<u32> = a.sources.iter().map(|s| s.page).collect();
                if pages.contains(&page) {
                    let player_tag = match &a.player {
                        Some(p) => format!("player:{} ({})", p.id, p.format),
                        None => "dm-only".to_string(),
                    };
                    let page_list: Vec<String> = pages.iter().map(|p| format!("p.{p}")).collect();
                    println!(
                        "{} [{}] {} ({})",
                        a.id,
                        a.kind,
                        player_tag,
                        page_list.join(",")
                    );
                    found_any = true;
                }
            }
        } else {
            for img in &manifest.images {
                if img.page == page {
                    println!("{} [v1-image] {} (p.{})", img.id, img.visibility, page);
                    found_any = true;
                }
            }
        }
    }
    if !found_any {
        println!("p.{page} 上没有登记的视觉资产");
    }
    Ok(())
}

/// Fail-closed progress check for adventure-book DM visual inspection.
///
/// Unlike `adventure::ahead_of_progress` (which is Fail-Open for unknown chapters),
/// visual asset lookup on adventure books is strictly **Fail-Closed**:
/// - Missing save -> Fail-Closed
/// - Unknown current track index -> Fail-Closed
/// - Page has 0 matching sections, or any matching section is DM-only / ahead / unknown chapter -> Fail-Closed
/// - Multiple sections on the same page with ambiguous chapter mapping -> Fail-Closed
fn check_adventure_pages_fail_closed(
    dir: &Path,
    save_opt: Option<&Path>,
    pages: &[u32],
) -> Result<(), String> {
    let Some(save_dir) = save_opt else {
        return Err("无存档上下文，无法确认冒险进度".to_string());
    };
    let p = progress::Progress::load(save_dir).map_err(|_| "无法读取存档进度 track".to_string())?;
    let track = progress::track(save_dir, &p);
    let Some(cur_idx) = adventure::current_track_index(save_dir) else {
        return Err("当前冒险进度未知（未匹配到进度轨道）".to_string());
    };
    let Some(md_path) = pages_markdown(dir) else {
        return Err("缺少页码版 Markdown，无法映射页锚到章节".to_string());
    };
    let md = fs::read_to_string(&md_path).map_err(|_| "无法读取页码版 Markdown".to_string())?;
    let secs = adventure::sections(&md);
    if secs.is_empty() {
        return Err("冒险书缺少标题结构，无法确认章节进度".to_string());
    }

    for &page in pages {
        let needle = format!("<a id=\"p{page}\">");
        let Some(page_start) = md.find(&needle) else {
            return Err(format!(
                "p.{page} 未在页码版 Markdown 中找到页锚（进度未知）"
            ));
        };
        let search_from = page_start + needle.len();
        let page_end = md[search_from..]
            .find("<a id=\"p")
            .map(|rel| search_from + rel)
            .unwrap_or(md.len());
        let overlapping: Vec<&adventure::Section> = secs
            .iter()
            .filter(|s| s.start_byte < page_end && s.end_byte > page_start)
            .collect();
        if overlapping.is_empty() {
            return Err(format!("p.{page} 未映射到任何已识别章节（进度未知）"));
        }
        // Exclude container parent headings when a more specific overlapping child section exists.
        let matching: Vec<&adventure::Section> = overlapping
            .iter()
            .copied()
            .filter(|s| {
                !overlapping.iter().any(|other| {
                    other.level > s.level
                        && other.start_byte >= s.start_byte
                        && other.end_byte <= s.end_byte
                })
            })
            .collect();
        // Check every overlapping leaf section; every one must resolve unambiguously to a known
        // chapter <= cur_idx and must not be DM-only.
        let mut resolved_chapters: BTreeSet<usize> = BTreeSet::new();
        for s in &matching {
            if adventure::dm_only(s) {
                return Err(format!("p.{page} 位于 DM-only 小节「{}」", s.heading));
            }
            if let Some(ahead) = adventure::ahead_of_progress(save_dir, s) {
                return Err(format!("p.{page} 属于超前章节「{ahead}」"));
            }
            // Explicit chapter resolution (Fail-Closed if unknown!)
            let hay = format!("{} {}", s.path.join(" / "), s.heading).to_lowercase();
            let mut matched_idx = None;
            for (i, step) in track.iter().enumerate() {
                if hay.contains(&step.name.to_lowercase()) {
                    matched_idx = Some(i);
                }
            }
            let Some(ch_idx) = matched_idx else {
                return Err(format!(
                    "p.{page} 所在小节「{}」无法明确归属到已知进度章节",
                    s.heading
                ));
            };
            if ch_idx > cur_idx {
                return Err(format!("p.{page} 属于超前章节「{}」", track[ch_idx].name));
            }
            resolved_chapters.insert(ch_idx);
        }
        if resolved_chapters.len() > 1 {
            return Err(format!("p.{page} 跨多个章节页锚，存在歧义"));
        }
    }
    Ok(())
}

/// `adventure index describe <book> <id> --dm [--prompt] [--reason <R>]`
fn describe(
    root: &Path,
    save_opt: Option<&Path>,
    book: &str,
    id: &str,
    dm: bool,
    prompt: bool,
    reason: Option<&str>,
) -> Result<()> {
    if !dm {
        bail!("`adventure index describe` 仅限 DM 使用，请显式传入 `--dm`");
    }
    let dirs = index_dirs(root, save_opt, Some(book))?;
    let reason = reason.map(str::trim).filter(|r| !r.is_empty());

    for dir in dirs {
        let book_dir = dir.parent().unwrap_or(&dir);
        if !crate::asset::is_bundled_book_dir(root, book_dir) {
            continue;
        }
        let Some(manifest) = crate::asset::load_verified_book_manifest(root, book_dir)? else {
            continue;
        };
        let is_rulebook = manifest.category == "rules"
            || manifest.category == "rulebook"
            || book_dir
                .strip_prefix(root)
                .ok()
                .is_some_and(|p| p.starts_with("Rules"));

        if manifest.schema_version == 2 {
            let Some(asset) = manifest.assets.iter().find(|a| a.id == id) else {
                continue;
            };
            let pages: Vec<u32> = asset
                .sources
                .iter()
                .map(|s| s.page)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();

            if !is_rulebook {
                if let Err(why) = check_adventure_pages_fail_closed(&dir, save_opt, &pages) {
                    let Some(r) = reason else {
                        bail!(
                            "冒险书视觉资产 `{id}` 查图被拦截（{why}）。确需查看时请显式传入 `--reason \"<原因>\"` 并记录 DM 审计"
                        );
                    };
                    if let Some(save_dir) = save_opt {
                        if let Some(log) = save::latest_log(save_dir) {
                            save::append(
                                &log,
                                &format!(
                                    "- [{}] DM 视觉查图：{} / {}（{}）；原因：{r}",
                                    chrono::Local::now().format("%H:%M"),
                                    manifest.id,
                                    id,
                                    why
                                ),
                            )?;
                        }
                    }
                }
            }

            let asset_path = book_dir.join(&asset.path);
            let raw_bytes =
                fs::read(&asset_path).with_context(|| format!("read {}", asset_path.display()))?;

            if prompt {
                if asset.kind != "visual_prompt" {
                    bail!(
                        "--prompt 仅适用于 visual_prompt 资产，当前 `{id}` 的类型为 `{}`",
                        asset.kind
                    );
                }
                let doc = crate::asset::visual::parse_and_validate_visual_prompts(&raw_bytes)?;
                let entry = doc
                    .entries
                    .iter()
                    .find(|e| e.asset_id == id)
                    .ok_or_else(|| anyhow!("visual-prompts.json 中未找到资产 `{id}`"))?;
                println!("{}", entry.reconstruction_prompt_en);
                return Ok(());
            }

            println!(
                "# {} / {} [{}] (pages: {})",
                manifest.id,
                asset.id,
                asset.kind,
                pages
                    .iter()
                    .map(|p| format!("p.{p}"))
                    .collect::<Vec<_>>()
                    .join(",")
            );
            match asset.kind.as_str() {
                "visual_prompt" => {
                    let doc = crate::asset::visual::parse_and_validate_visual_prompts(&raw_bytes)?;
                    let entry = doc
                        .entries
                        .iter()
                        .find(|e| e.asset_id == id)
                        .ok_or_else(|| anyhow!("visual-prompts.json 中未找到资产 `{id}`"))?;
                    println!("entity_id: {}", entry.entity_id);
                    println!("subject_type: {}", entry.subject_type);
                    println!("anatomy_and_scale: {}", entry.anatomy_and_scale);
                    println!("materials_and_colors: {}", entry.materials_and_colors);
                    println!("gear_and_pose: {}", entry.gear_and_pose);
                    println!("lighting_and_mood: {}", entry.lighting_and_mood);
                    println!("composition: {}", entry.composition);
                    println!("dm_narration_cn: {}", entry.dm_narration_cn);
                    if let Some(ref reason_str) = entry.cannot_replace_reason {
                        println!("cannot_replace_reason: {reason_str}");
                    }
                }
                "map-25d" => {
                    let doc = crate::asset::visual::parse_and_validate_map25d(&raw_bytes)?;
                    println!("title: {}", doc.title);
                    println!(
                        "scale: {} ft/grid, {} ticks/cell, north={}",
                        doc.grid_unit_ft, doc.ticks_per_cell, doc.north_dir
                    );
                    println!("levels ({}):", doc.levels.len());
                    for lvl in &doc.levels {
                        let sec = if lvl.secret { " [secret]" } else { "" };
                        println!(
                            "  - {} ({}, elev={}ft, {}x{} grid, rooms={}, portals={}){sec}",
                            lvl.id,
                            lvl.name,
                            lvl.elevation_ft,
                            lvl.cols,
                            lvl.rows,
                            lvl.rooms.len(),
                            lvl.portals.len()
                        );
                        for r in &lvl.rooms {
                            let rsec = if r.secret { " [secret]" } else { "" };
                            let notes = if r.dm_notes.is_empty() {
                                String::new()
                            } else {
                                format!(" — {}", r.dm_notes)
                            };
                            println!("      * {} ({}){rsec}{notes}", r.id, r.name);
                        }
                    }
                    if !doc.links.is_empty() {
                        println!("links ({}):", doc.links.len());
                        for lnk in &doc.links {
                            let sec = if lnk.secret { " [secret]" } else { "" };
                            println!(
                                "  - {} [{} {}] {}/{} -> {}/{}{sec}",
                                lnk.id,
                                lnk.kind,
                                lnk.direction,
                                lnk.from.level,
                                lnk.from.room,
                                lnk.to.level,
                                lnk.to.room
                            );
                        }
                    }
                }
                "topology" => {
                    let doc = crate::asset::visual::parse_and_validate_topology(&raw_bytes)?;
                    println!("projection: {}", doc.projection);
                    if !doc.dm_notes.is_empty() {
                        println!("dm_notes: {}", doc.dm_notes);
                    }
                    println!("nodes ({}):", doc.nodes.len());
                    for n in &doc.nodes {
                        let sec = if n.secret { " [secret]" } else { "" };
                        let ext = n
                            .external
                            .as_ref()
                            .map(|e| format!(" -> {}:{}", e.asset_id, e.node_id))
                            .unwrap_or_default();
                        println!("  - {} ({}){sec}{ext}", n.id, n.name);
                    }
                    println!("edges ({}):", doc.edges.len());
                    for e in &doc.edges {
                        let sec = if e.secret { " [secret]" } else { "" };
                        println!(
                            "  - {} [{} {}] {} -> {}{sec}",
                            e.id, e.kind, e.direction, e.from, e.to
                        );
                    }
                }
                "verbatim_handout" => {
                    let doc = crate::asset::visual::parse_and_validate_handout_text(&raw_bytes)?;
                    println!(
                        "language: {} | lines: {} | layout_required: {}",
                        doc.language, doc.line_count, doc.layout_required
                    );
                    for (idx, line) in doc.verbatim_text.iter().enumerate() {
                        println!("  {:>3}: {line}", idx + 1);
                    }
                    if !doc.dm_clue_mapping.is_empty() {
                        println!("dm_clue_mapping:");
                        for c in &doc.dm_clue_mapping {
                            println!("  - L{}-{}: {}", c.first, c.last, c.note);
                        }
                    }
                }
                other => bail!("未知的视觉资产类型 `{other}`"),
            }
            return Ok(());
        } else {
            let Some(img) = manifest.images.iter().find(|i| i.id == id) else {
                continue;
            };
            let pages: Vec<u32> = vec![img.page];
            if !is_rulebook {
                if let Err(why) = check_adventure_pages_fail_closed(&dir, save_opt, &pages) {
                    let Some(r) = reason else {
                        bail!(
                            "冒险书视觉资产 `{id}` 查图被拦截（{why}）。确需查看时请显式传入 `--reason \"<原因>\"` 并记录 DM 审计"
                        );
                    };
                    if let Some(save_dir) = save_opt {
                        if let Some(log) = save::latest_log(save_dir) {
                            save::append(
                                &log,
                                &format!(
                                    "- [{}] DM 视觉查图：{} / {}（{}）；原因：{r}",
                                    chrono::Local::now().format("%H:%M"),
                                    manifest.id,
                                    id,
                                    why
                                ),
                            )?;
                        }
                    }
                }
            }
            println!(
                "# {} / {} [v1-image] visibility={} page={:?} path={}",
                manifest.id, img.id, img.visibility, img.page, img.path
            );
            return Ok(());
        }
    }
    bail!("在「{book}」中未找到视觉资产 `{id}`")
}

// -------------------------------------------------------------------- helpers

/// A path as the player sees it: relative to the play root, `/`-separated.
fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string()
}

fn name_of_path(p: &str) -> String {
    Path::new(p)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string()
}

fn str_field(v: &serde_json::Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn page_field(v: &serde_json::Value) -> u32 {
    v.as_u64().unwrap_or(0) as u32
}

/// The book's folder slug: the folder holding `index/`, or for a legacy
/// `.md/<Stem>/` index the slug of its stem.
fn book_key(dir: &Path) -> String {
    let parent = dir.parent().unwrap_or(dir);
    if name_of(parent) == library::LEGACY_INDEX_DIR {
        library::slug(&library::index_stem(dir))
    } else {
        name_of(parent)
    }
}

/// The book's PDF file name: index.json's, else the manifest's, else the
/// index stem.
fn pdf_name(dir: &Path, idx: &serde_json::Value) -> String {
    let named = |v: &serde_json::Value| {
        v.get("pdf")
            .and_then(|x| x.as_str())
            .map(name_of_path)
            .filter(|n| !n.is_empty())
    };
    if let Some(n) = named(idx) {
        return n;
    }
    if let Some(m) = manifest_json(dir) {
        if let Some(n) = named(&m) {
            return n;
        }
    }
    format!("{}.pdf", library::index_stem(dir))
}

/// The PDF, looked for in the index folder and a couple of folders up (the
/// book folder, then the category folder for a not-yet-tidied book).
fn find_pdf(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut cur = dir.to_path_buf();
    for _ in 0..=PDF_SEARCH_UP {
        let p = cur.join(name);
        if p.is_file() {
            return Some(p);
        }
        let Some(parent) = cur.parent().filter(|p| !p.as_os_str().is_empty()) else {
            break;
        };
        cur = parent.to_path_buf();
    }
    None
}

fn manifest_json(dir: &Path) -> Option<serde_json::Value> {
    let text = fs::read_to_string(dir.join("manifest.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// The book's paged Markdown: `<Stem>.pages.md`, else the only other
/// `*.pages.md` in the folder. A page-less legacy `<Stem>.md` is not enough
/// for a page index.
fn pages_markdown(dir: &Path) -> Option<PathBuf> {
    let named = dir.join(format!("{}.pages.md", library::index_stem(dir)));
    if named.is_file() {
        return Some(named);
    }
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && name_of(p).ends_with(".pages.md"))
        .collect();
    found.sort();
    found.into_iter().next()
}

/// Modification time in whole seconds since the epoch (0 when unknown).
fn mtime_secs(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

/// The recorded source fingerprint, short enough for one line.
fn source_desc(s: &Source) -> String {
    match (&s.content_digest, &s.sha256, s.mtime) {
        (Some(d), _, _) => format!("content_digest {}…", d.get(..12).unwrap_or(d)),
        (None, Some(h), _) => format!("sha256 {}…", h.get(..12).unwrap_or(h)),
        (None, None, Some(m)) => format!("mtime {m}"),
        (None, None, None) => "无来源记录".to_string(),
    }
}

/// Conservative chapter test for books whose index.json has no chapter
/// list: leading chapter/part/appendix numbering, as `adventure section`
/// understands it.
fn looks_like_chapter(title: &str) -> bool {
    let t = title.trim().to_lowercase();
    let word = |w: &str| {
        t.strip_prefix(w).is_some_and(|r| {
            r.starts_with(|c: char| c.is_whitespace() || c.is_ascii_digit() || c == ':')
        })
    };
    word("chapter")
        || word("part")
        || word("appendix")
        || word("prologue")
        || word("epilogue")
        || (t.starts_with('第') && t.contains('章'))
}
