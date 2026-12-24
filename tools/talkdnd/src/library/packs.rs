//! Full-book content pack status, validation, campaign sync, and fail-closed gates.

use super::books::{book_label, load_books};
use super::discovery::{name_of, sorted_entries};
use super::tidy::rel;
use super::{BookRecord, BookStatus, BOOK_KINDS, EDITIONS, FULL_PACK_DIR};
use anyhow::{bail, Context, Result};
use combat_sim::content::loader::Ruleset;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

// ------------------------------------------------------------ full packs

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackState {
    Unlocked,
    MissingBook,
    MissingPack,
    WrongEdition,
    Ambiguous,
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackStatus {
    /// `full-<edition>-<book>`.
    pub id: String,
    pub edition: String,
    pub book: String,
    pub state: PackState,
    /// Player-facing reason. Names the missing book/edition; never book text.
    pub detail: String,
    /// Pack file relative to the play root, when one was found.
    #[serde(default)]
    pub file: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PackHeaderFile {
    pack: PackHeaderMeta,
}

#[derive(Debug, Deserialize)]
struct PackHeaderMeta {
    id: String,
    #[serde(default)]
    edition: String,
    #[serde(default)]
    distribution: combat_sim::content::Distribution,
    #[serde(default)]
    schema_version: u32,
}

fn pack_suffix(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".pack.json") || n.ends_with(".pack.yaml") || n.ends_with(".pack.yml")
}

fn pack_stem(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    for suffix in [".pack.json", ".pack.yaml", ".pack.yml"] {
        if lower.ends_with(suffix) {
            return name[..name.len() - suffix.len()].to_string();
        }
    }
    name.to_string()
}

fn walk_pack_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for p in sorted_entries(dir) {
        if p.is_dir() {
            walk_pack_files(&p, out);
        } else if p.is_file() && pack_suffix(&name_of(&p)) {
            out.push(p);
        }
    }
}

fn read_pack_header(path: &Path) -> Result<PackHeaderMeta> {
    let text = fs::read_to_string(path).with_context(|| format!("read pack {}", path.display()))?;
    let header = if name_of(path).to_ascii_lowercase().ends_with(".json") {
        serde_json::from_str::<PackHeaderFile>(&text)
            .with_context(|| format!("parse pack {}", path.display()))?
    } else {
        serde_norway::from_str::<PackHeaderFile>(&text)
            .with_context(|| format!("parse pack {}", path.display()))?
    };
    Ok(header.pack)
}

pub(crate) fn pack_value(path: &Path) -> Result<serde_json::Value> {
    let text = fs::read_to_string(path).with_context(|| format!("read pack {}", path.display()))?;
    if name_of(path).to_ascii_lowercase().ends_with(".json") {
        serde_json::from_str(&text).with_context(|| format!("parse pack {}", path.display()))
    } else {
        let value: serde_norway::Value = serde_norway::from_str(&text)
            .with_context(|| format!("parse pack {}", path.display()))?;
        serde_json::to_value(value).context("convert pack YAML to JSON")
    }
}

fn pack_statuses(root: &Path) -> Vec<PackStatus> {
    let records = load_books(root);
    let mut files = Vec::new();
    walk_pack_files(&root.join(FULL_PACK_DIR), &mut files);
    files.sort();
    let mut by_id: std::collections::BTreeMap<String, Vec<PathBuf>> = Default::default();
    for path in files {
        if let Ok(header) = read_pack_header(&path) {
            by_id.entry(header.id).or_default().push(path);
        } else {
            // Keep an unreadable pack visible under its file name so the
            // player can fix it; it can never unlock by name.
            by_id
                .entry(pack_stem(&name_of(&path)))
                .or_default()
                .push(path);
        }
    }

    let mut out = Vec::new();
    for edition in EDITIONS {
        for book in BOOK_KINDS {
            let id = format!("full-{edition}-{book}");
            let label = book_label(book);
            let found = by_id.get(&id);
            let mut status = PackStatus {
                id: id.clone(),
                edition: edition.to_string(),
                book: book.to_string(),
                state: PackState::MissingBook,
                detail: String::new(),
                file: None,
            };
            if let Some(paths) = found {
                status.file = paths.first().map(|p| rel(root, p));
                if paths.len() > 1 {
                    status.state = PackState::Invalid;
                    status.detail =
                        format!("重复的内容包 id（{} 个文件）；只保留一个", paths.len());
                    out.push(status);
                    continue;
                }
                let path = &paths[0];
                match read_pack_header(path) {
                    Ok(header) => {
                        if header.id != id
                            || header.edition != edition
                            || header.distribution != combat_sim::content::Distribution::Full
                            || header.schema_version != combat_sim::content::pack::SCHEMA_VERSION
                        {
                            status.state = PackState::Invalid;
                            status.detail = format!(
                                "内容包不是有效的 {edition} 完整书（id={}，edition={}，distribution={}，schema={}）",
                                header.id,
                                if header.edition.is_empty() {
                                    "missing"
                                } else {
                                    &header.edition
                                },
                                header.distribution.as_str(),
                                header.schema_version
                            );
                            out.push(status);
                            continue;
                        }
                        let valid = pack_value(path)
                            .and_then(|v| combat_sim::content::ContentPack::from_value(&v))
                            .map(|_| ());
                        if let Err(e) = valid {
                            status.state = PackState::Invalid;
                            status.detail = format!("内容包校验失败：{e}");
                            out.push(status);
                            continue;
                        }
                    }
                    Err(_) => {
                        status.state = PackState::Invalid;
                        status.detail = format!("内容包读不了：{}（应为 {id}）", rel(root, path));
                        out.push(status);
                        continue;
                    }
                }
            }

            // Live-verify managed bundled assets so stale books.yaml cache can
            // never keep a corrupted/removed managed pack unlocked.
            let mut bundled_err: Option<String> = None;
            let identified = records.iter().any(|r| {
                if r.method == "bundled_manifest" {
                    if r.edition.as_deref() == Some(edition) && r.book.as_deref() == Some(book) {
                        match crate::asset::verify_managed_book(root, &r.source) {
                            Some(check) if check.ok => return true,
                            Some(check) => {
                                bundled_err =
                                    Some(check.error.unwrap_or_else(|| {
                                        "managed asset verification failed".into()
                                    }));
                                return false;
                            }
                            None => return false,
                        }
                    }
                    return false;
                }
                r.status == BookStatus::Identified
                    && r.edition.as_deref() == Some(edition)
                    && r.book.as_deref() == Some(book)
            });
            if bundled_err.is_none() {
                if let Some(err_rec) = records.iter().find(|r| {
                    r.method == "bundled_error"
                        && r.source.starts_with(&format!("Rules/{edition}/"))
                }) {
                    bundled_err = Some(err_rec.evidence.clone());
                }
            }
            if let Some(err) = bundled_err {
                status.state = PackState::Invalid;
                status.detail = format!("内置资产校验失败（{err}）");
                out.push(status);
                continue;
            }
            if identified {
                if status.file.is_some() {
                    status.state = PackState::Unlocked;
                    status.detail = format!("{edition} {label}");
                } else {
                    status.state = PackState::MissingPack;
                    status.detail = format!(
                        "已识别 {edition} {label}，但缺少完整书内容包（放到 {FULL_PACK_DIR}/{id}.pack.json）"
                    );
                }
                out.push(status);
                continue;
            }

            let other_editions: Vec<&str> = records
                .iter()
                .filter(|r| {
                    r.status == BookStatus::Identified
                        && r.book.as_deref() == Some(book)
                        && r.edition.as_deref() != Some(edition)
                })
                .filter_map(|r| r.edition.as_deref())
                .collect();
            let ambiguous: Vec<&BookRecord> = records
                .iter()
                .filter(|r| {
                    r.status != BookStatus::Identified && r.candidates.iter().any(|c| c == &id)
                })
                .collect();
            if !other_editions.is_empty() {
                status.state = PackState::WrongEdition;
                status.detail = format!(
                    "只有 {} 的 {label}；{id} 需要 {edition} 版（运行 `talkdnd library scan` 查看）",
                    other_editions.join("、")
                );
            } else if !ambiguous.is_empty() {
                status.state = PackState::Ambiguous;
                let sources: Vec<&str> = ambiguous.iter().map(|r| r.source.as_str()).collect();
                status.detail = format!(
                    "识别不确定（{}）；运行 `talkdnd library choose <书> --edition {edition} --kind {book}`",
                    sources.join("、")
                );
            } else {
                status.state = PackState::MissingBook;
                let missing_index = records.iter().any(|r| r.status == BookStatus::MissingIndex);
                status.detail = if missing_index {
                    format!(
                        "缺少 {edition} {label} 的已识别 PDF（有的 PDF 还没有转换索引；运行 `talkdnd library scan`）"
                    )
                } else {
                    format!(
                        "缺少 {edition} {label} 的已识别 PDF（Rules/{edition}/；运行 `talkdnd library scan`）"
                    )
                };
            }
            out.push(status);
        }
    }
    out
}

/// Status of the six expected full packs: unlocked, missing book/edition,
/// missing pack, ambiguous, or invalid. SRD packs are always available and
/// are not listed here.
pub fn pack_status(root: &Path) -> Vec<PackStatus> {
    pack_statuses(root)
}

/// Rewrite the save's `library:` list so a FULL ruleset contains exactly the
/// full packs unlocked for its edition, plus every unmanaged entry it already
/// had. An SRD ruleset removes the managed full packs. Unmatched packs are
/// never added, and the next write also migrates an old ruleset value.
pub fn sync_campaign_packs(root: &Path, save: &Path) -> Result<Vec<String>> {
    crate::save::migrate_ruleset(save)?;
    let ruleset = crate::save::ruleset(save)?;
    let rs = ruleset.edition();
    let statuses = pack_status(root);
    let mut loaded = Vec::new();
    let mut files = Vec::new();
    if ruleset.is_full() {
        for status in &statuses {
            if status.edition == rs && status.state == PackState::Unlocked {
                if let Some(file) = &status.file {
                    loaded.push(format!("{} {}", status.edition, book_label(&status.book)));
                    files.push(root.join(file));
                }
            }
        }
    }
    let manifest = save.join("combat/campaign.yaml");
    let text = fs::read_to_string(&manifest).unwrap_or_default();
    if text.is_empty() {
        return Ok(loaded);
    }
    let base = manifest.parent().unwrap_or(save);
    let mut entries = Vec::new();
    let mut replaced = false;
    let mut out = String::with_capacity(text.len() + 64);
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if !replaced && trimmed.starts_with("library:") {
            replaced = true;
            let indent = &line[..line.len() - trimmed.len()];
            let rest = trimmed["library:".len()..].to_string();
            let (value, comment) = match rest.find('#') {
                Some(i) => (
                    rest[..i].to_string(),
                    Some(rest[i..].trim_end().to_string()),
                ),
                None => (rest, None),
            };
            for entry in parse_yaml_list(&value) {
                if !managed_pack_entry(&entry) {
                    entries.push(entry);
                }
            }
            for file in &files {
                entries.push(relative_from(base, file));
            }
            let mut new_line = format!("{indent}library: [{}]", entries.join(", "));
            if let Some(c) = comment {
                new_line.push(' ');
                new_line.push_str(&c);
            }
            out.push_str(&new_line);
            if line.ends_with('\n') {
                out.push('\n');
            }
        } else {
            out.push_str(line);
        }
    }
    if replaced && out != text {
        let has_manifest = combat_sim::integrity::path(save).is_file();
        let before = has_manifest.then(|| combat_sim::integrity::snapshot(save));
        combat_sim::fsutil::atomic_write(&manifest, out.as_bytes())?;
        if let Some(before) = before {
            crate::audit::after_command(save, &before)?;
        }
    }
    Ok(loaded)
}

fn parse_yaml_list(value: &str) -> Vec<String> {
    value
        .trim()
        .trim_matches(['[', ']'])
        .split(',')
        .map(|s| s.trim().trim_matches(['"', '\'']).to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Entries this command manages: a `full-*` pack under `Rules/packs/`.
/// Other pack entries (SRD/local) are the player's and must survive a sync.
fn managed_pack_entry(entry: &str) -> bool {
    let norm = entry.replace('\\', "/");
    if !norm.contains("Rules/packs/") {
        return false;
    }
    let base = norm.rsplit('/').next().unwrap_or("");
    pack_stem(base).starts_with("full-")
}

/// `base` to `target`, both under the play root, with `/` separators.
fn relative_from(base: &Path, target: &Path) -> String {
    let from: Vec<std::path::Component> = base.components().collect();
    let to: Vec<std::path::Component> = target.components().collect();
    let common = from
        .iter()
        .zip(to.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts: Vec<String> = Vec::new();
    for _ in common..from.len() {
        parts.push("..".into());
    }
    for c in &to[common..] {
        parts.push(c.as_os_str().to_string_lossy().to_string());
    }
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

/// A one-line digest: which full packs the save loads, or exactly which book
/// or pack is missing. Never book prose.
pub fn pack_digest_line(root: &Path, save: &Path) -> Result<String> {
    let ruleset = crate::save::ruleset(save)?;
    let rs = ruleset.edition();
    let statuses = pack_status(root);
    if ruleset.is_srd() {
        return Ok(format!(
            "仅 SRD（{} 只使用 SRD 层，不加载完整书内容包）",
            ruleset.display()
        ));
    }
    let loaded: Vec<&PackStatus> = statuses
        .iter()
        .filter(|s| s.edition == rs && s.state == PackState::Unlocked)
        .collect();
    if !loaded.is_empty() {
        return Ok(format!(
            "已解锁 {}（SRD 仍是基础层）",
            loaded
                .iter()
                .map(|s| format!("{} {}", s.edition, book_label(&s.book)))
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    let ambiguous = statuses
        .iter()
        .filter(|s| s.edition == rs && s.state == PackState::Ambiguous)
        .count();
    let missing: Vec<&PackStatus> = statuses
        .iter()
        .filter(|s| s.edition == rs && s.state == PackState::MissingPack)
        .collect();
    let missing_book: Vec<&PackStatus> = statuses
        .iter()
        .filter(|s| s.edition == rs && s.state == PackState::MissingBook)
        .collect();
    let invalid: Vec<&PackStatus> = statuses
        .iter()
        .filter(|s| s.edition == rs && s.state == PackState::Invalid)
        .collect();
    Ok(if ambiguous > 0 {
        format!(
            "未解锁（{} 需要至少一本完整书；{ambiguous} 本书无法确定，运行 `talkdnd library scan` 选择）",
            ruleset.display()
        )
    } else if !missing.is_empty() {
        format!(
            "未解锁（{} 已识别 {}，但缺少 {}；运行 `talkdnd library packs`）",
            ruleset.display(),
            missing
                .iter()
                .map(|s| format!("{} {}", s.edition, book_label(&s.book)))
                .collect::<Vec<_>>()
                .join("、"),
            missing
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>()
                .join("、")
        )
    } else if !invalid.is_empty() {
        format!(
            "未解锁（{} 的内容包无效：{}；运行 `talkdnd library packs`）",
            ruleset.display(),
            invalid
                .iter()
                .map(|s| s.id.as_str())
                .collect::<Vec<_>>()
                .join("、")
        )
    } else if !missing_book.is_empty() {
        format!(
            "未解锁（{} 未识别到 {} 的完整书 PDF；运行 `talkdnd library scan`）",
            ruleset.display(),
            missing_book
                .iter()
                .map(|s| book_label(&s.book))
                .collect::<Vec<_>>()
                .join("、")
        )
    } else {
        format!(
            "未解锁（{} 未识别到匹配的完整书 PDF；运行 `talkdnd library scan`）",
            ruleset.display()
        )
    })
}

/// FULL rulesets fail closed: at least one full pack for the save's edition
/// must be unlocked. The error names every missing book and how to add it.
pub fn require_full_packs(root: &Path, ruleset: Ruleset) -> Result<()> {
    if !ruleset.is_full() {
        return Ok(());
    }
    let edition = ruleset.edition();
    let statuses = pack_status(root);
    let unlocked = statuses
        .iter()
        .filter(|status| status.edition == edition && status.state == PackState::Unlocked)
        .count();
    if unlocked > 0 {
        return Ok(());
    }
    let mut details = String::new();
    for status in statuses.iter().filter(|status| status.edition == edition) {
        details.push_str(&format!(
            "\n  - {}：{}",
            book_label(&status.book),
            status.detail
        ));
    }
    let alternative = if edition == "2014" {
        "5e SRD"
    } else {
        "5.5e SRD"
    };
    bail!(
        "{} 需要至少一本已解锁的 {edition} 完整规则书（Player's Handbook / Dungeon Master's Guide / Monster Manual），当前一本都没有解锁。{details}\n把对应 PDF 放进 Rules/{edition}/<书名>/ 并运行 `talkdnd library scan`；完整书内容包放到 Rules/packs/full-{edition}-<phb|dmg|mm>.pack.json；`talkdnd library packs` 查看每本书的状态。也可以改用 {alternative}。",
        ruleset.display()
    )
}
