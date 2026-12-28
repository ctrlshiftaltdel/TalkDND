//! Handouts: book images, maps, and verbatim texts shown to the players.
//!
//! For managed/bundled books (v1 + v2), public exports are strictly gated by
//! `handout::public` and `handout::map_svg` before any legacy file copy path:
//! - Only exact public IDs are accepted; unknown/DM-only IDs return a neutral error.
//! - `--crop` and `--caption` cannot promote DM-only originals on managed books.
//! - Unmanaged self-imported books preserve the local `index/handouts.yaml` flow.

pub mod map_svg;
pub mod public;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use crate::{chargen, reveal, save};
use combat_sim::fsutil::atomic_write;

pub const REGISTRY: &str = "handouts.yaml";
const SHOWN: &str = "handouts.yaml";

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Registry {
    #[serde(default)]
    pub book: String,
    #[serde(default)]
    pub entries: Vec<Entry>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Entry {
    pub id: String,
    /// Image path relative to the book folder (`img/p0012-00.webp`).
    #[serde(default)]
    pub img: String,
    #[serde(default)]
    pub page: u32,
    /// map, figure (whole page) or art.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub caption: String,
    /// Nearest heading (chapter / area) for the page.
    #[serde(default)]
    pub area: String,
    /// `dm` (default, never shown) or `player`.
    #[serde(default = "dm")]
    pub visibility: String,
    /// Player-safe region `x,y,w,h` (fractions 0-1 or pixels). Unmanaged books only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<String>,
    /// DM's reason or checklist note for the marking.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The last conversion no longer has this image; the entry and its DM
    /// markings are kept so a reconversion does not lose them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
}

fn dm() -> String {
    "dm".into()
}

impl Entry {
    pub fn player(&self) -> bool {
        self.visibility == "player"
    }
    fn title(&self) -> String {
        if !self.caption.is_empty() {
            self.caption.clone()
        } else if !self.area.is_empty() {
            format!("{}（p.{}）", self.area, self.page)
        } else {
            format!("p.{} {}", self.page, self.kind)
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Shown {
    #[serde(default)]
    shown: Vec<ShownItem>,
}

#[derive(Serialize, Deserialize, Clone)]
struct ShownItem {
    id: String,
    caption: String,
    file: String,
    date: String,
}

// ---------- locating the adventure's converted books ----------

/// Reject symlink components strictly under `base` (avoids tripping on OS system symlinks
/// like macOS `/var -> /private/var` above `root`). For paths outside `base`, still rejects
/// if `target` itself (or its parent book dir when `target` is `index`) is a symlink.
fn reject_symlink_components_under(base: &Path, target: &Path) -> Result<()> {
    if let Ok(rel) = target.strip_prefix(base) {
        let mut cur = base.to_path_buf();
        for comp in rel.components() {
            cur.push(comp);
            if let Ok(meta) = fs::symlink_metadata(&cur) {
                if meta.file_type().is_symlink() {
                    bail!("symlink component not allowed in book path");
                }
            }
        }
        return Ok(());
    }
    if let Ok(canon_base) = fs::canonicalize(base) {
        if let Ok(rel) = target.strip_prefix(&canon_base) {
            let mut cur = canon_base;
            for comp in rel.components() {
                cur.push(comp);
                if let Ok(meta) = fs::symlink_metadata(&cur) {
                    if meta.file_type().is_symlink() {
                        bail!("symlink component not allowed in book path");
                    }
                }
            }
            return Ok(());
        }
    }
    if let Ok(meta) = fs::symlink_metadata(target) {
        if meta.file_type().is_symlink() {
            bail!("symlink component not allowed in book path");
        }
    }
    if target.file_name().and_then(|s| s.to_str()) == Some("index") {
        if let Some(parent) = target.parent() {
            if let Ok(meta) = fs::symlink_metadata(parent) {
                if meta.file_type().is_symlink() {
                    bail!("symlink component not allowed in book path");
                }
            }
        }
    }
    Ok(())
}

/// Canonicalize a book index directory and check whether its parent book dir is managed.
fn canonical_book_dir_for_index(root: &Path, index_dir: &Path) -> Result<(PathBuf, bool)> {
    reject_symlink_components_under(root, index_dir)?;
    let canon_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let canon_idx = fs::canonicalize(index_dir).unwrap_or_else(|_| index_dir.to_path_buf());
    let book_dir = canon_idx.parent().unwrap_or(&canon_idx).to_path_buf();
    let is_managed = crate::asset::is_bundled_book_dir(&canon_root, &book_dir)
        || crate::asset::is_bundled_book_dir(root, index_dir.parent().unwrap_or(index_dir));
    Ok((book_dir, is_managed))
}

/// Converted book folders of the save's adventure, or of `--book`
/// (a path, or a book / adventure name).
pub fn book_dirs(root: &Path, save: &Path, book: Option<&str>) -> Result<Vec<PathBuf>> {
    let want = match book {
        Some(b) => {
            let p = PathBuf::from(b);
            for c in [p.clone(), root.join(&p)] {
                if c.exists() {
                    reject_symlink_components_under(root, &c)?;
                }
                if c.join("index.json").is_file() {
                    return Ok(vec![c]);
                }
                let idx: Vec<PathBuf> = crate::library::book_indexes(&c)
                    .into_iter()
                    .filter(|d| d.join("index.json").is_file())
                    .collect();
                if !idx.is_empty() {
                    return Ok(idx);
                }
            }
            b.to_string()
        }
        None => crate::start::adventure_slug(save).context(
            "the save has no adventure; set it (`talkdnd chargen set adventure …`) or pass --book",
        )?,
    };
    let out: Vec<PathBuf> = crate::library::adventure_indexes(root, &want)
        .into_iter()
        .filter(|d| d.join("index.json").is_file())
        .collect();
    if out.is_empty() {
        bail!("no converted book for `{want}` under Adventures/ (run pdf2md first, or pass --book <folder>)");
    }
    Ok(out)
}

// ---------- building the registry (unmanaged self-imported books only) ----------

fn s(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn page_of(v: &serde_json::Value) -> u32 {
    s(&v["page"]).parse().unwrap_or(0)
}

fn id_of(img: &str) -> String {
    Path::new(img)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string()
}

/// Captions that say the map is the players' version (unmanaged self-imported books only).
fn player_caption(c: &str) -> bool {
    let l = c.to_lowercase();
    (l.contains("player") || c.contains("玩家")) && !l.contains("dm") && !c.contains("城主")
}

/// Build or refresh an unmanaged book's registry from its index; DM edits (visibility,
/// captions, crops, notes) are kept.
pub fn build(dir: &Path) -> Result<(Registry, usize)> {
    // Refuse running build on any directory containing book.manifest.json
    if dir
        .parent()
        .is_some_and(|p| p.join("book.manifest.json").is_file())
    {
        bail!("cannot run unmanaged `handout build` on a managed bundled book");
    }
    let idx: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.join("index.json")).context("index.json")?)?;
    let mut heads: Vec<(u32, String)> = idx["headings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|h| h["level"].as_u64().unwrap_or(9) <= 3)
        .map(|h| (page_of(h), s(&h["text"])))
        .collect();
    heads.sort_by_key(|h| h.0);
    let area = |p: u32| {
        heads
            .iter()
            .rev()
            .find(|h| h.0 <= p)
            .map(|h| h.1.clone())
            .unwrap_or_default()
    };
    let mut found: Vec<Entry> = Vec::new();
    let mut add = |img: String, page: u32, kind: &str, caption: String| {
        if img.is_empty() || found.iter().any(|e| e.img == img) {
            return;
        }
        let visibility = if kind == "map" && player_caption(&caption) {
            "player"
        } else {
            "dm"
        };
        found.push(Entry {
            id: id_of(&img),
            img,
            page,
            kind: kind.into(),
            caption,
            area: area(page),
            visibility: visibility.into(),
            ..Default::default()
        });
    };
    for m in idx["maps"].as_array().into_iter().flatten() {
        add(s(&m["img"]), page_of(m), "map", s(&m["caption"]));
    }
    for a in idx["art"].as_array().into_iter().flatten() {
        add(s(&a["img"]), page_of(a), "art", String::new());
    }
    for f in idx["figures"].as_array().into_iter().flatten() {
        add(s(&f["img"]), page_of(f), "figure", String::new());
    }
    let mut extra: Vec<String> = fs::read_dir(dir.join("img"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".webp") || n.ends_with(".png") || n.ends_with(".jpg"))
        .collect();
    extra.sort();
    for n in extra {
        let page = n
            .trim_start_matches('p')
            .split(['-', '.'])
            .next()
            .and_then(|x| x.parse().ok())
            .unwrap_or(0);
        add(format!("img/{n}"), page, "figure", String::new());
    }
    let old = load(dir).unwrap_or_default();
    let present: Vec<String> = found.iter().map(|e| e.img.clone()).collect();
    let mut reg = Registry {
        book: dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string(),
        entries: Vec::new(),
    };
    let mut new = 0;
    for mut e in found {
        if let Some(o) = old.entries.iter().find(|o| o.img == e.img) {
            e.id = o.id.clone();
            e.visibility = o.visibility.clone();
            e.crop = o.crop.clone();
            e.note = o.note.clone();
            if !o.caption.is_empty() {
                e.caption = o.caption.clone();
            }
        } else {
            new += 1;
        }
        reg.entries.push(e);
    }
    for o in old.entries {
        if !present.contains(&o.img) {
            let mut e = o;
            e.missing = true;
            reg.entries.push(e);
        }
    }
    reg.entries
        .sort_by(|a, b| (a.page, &a.id).cmp(&(b.page, &b.id)));
    store(dir, &reg)?;
    Ok((reg, new))
}

pub fn load(dir: &Path) -> Result<Registry> {
    let p = dir.join(REGISTRY);
    if !p.is_file() {
        return Ok(Registry::default());
    }
    serde_norway::from_str(&fs::read_to_string(&p)?)
        .with_context(|| format!("invalid {}", p.display()))
}

/// Load the effective handout registry for an index directory, preferring the
/// verified managed manifest view (v1 or v2) over raw `index/handouts.yaml`.
pub fn load_effective(root: &Path, dir: &Path) -> Result<Registry> {
    if let Some((reg, _, _)) = bundled_registry(root, dir)? {
        return Ok(reg);
    }
    load(dir)
}

fn store(dir: &Path, r: &Registry) -> Result<()> {
    let text = format!(
        "# TalkDND handout registry (local, from the converted book; never commit).\n# visibility: dm (default, never shown) | player. Change with `talkdnd handout mark`.\n{}",
        serde_norway::to_string(r)?
    );
    atomic_write(dir.join(REGISTRY), text.as_bytes())?;
    Ok(())
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub(crate) struct OverridesFile {
    #[serde(default = "overrides_version")]
    pub(crate) version: u32,
    #[serde(default)]
    pub(crate) book_id: String,
    #[serde(default)]
    pub(crate) entries: Vec<HandoutOverride>,
}

fn overrides_version() -> u32 {
    1
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub(crate) struct HandoutOverride {
    pub(crate) id: String,
    pub(crate) file_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) visibility: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) crop: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) caption: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) note: String,
}

fn overrides_path(root: &Path, book_id: &str) -> PathBuf {
    crate::asset::overrides_dir_for_book(root, book_id).join(REGISTRY)
}

pub(crate) fn load_overrides(root: &Path, book_id: &str) -> Result<OverridesFile> {
    let p = overrides_path(root, book_id);
    if !p.is_file() {
        return Ok(OverridesFile {
            version: 1,
            book_id: book_id.to_string(),
            entries: Vec::new(),
        });
    }
    let ov: OverridesFile = serde_norway::from_str(&fs::read_to_string(&p)?)
        .with_context(|| format!("invalid {}", p.display()))?;
    let mut seen = std::collections::BTreeSet::new();
    for e in &ov.entries {
        if !seen.insert(e.id.as_str()) {
            bail!("{} contains duplicate override id `{}`", p.display(), e.id);
        }
        if let Some(vis) = e.visibility.as_deref() {
            if !matches!(vis, "dm" | "player") {
                bail!("{} invalid visibility `{vis}`", p.display());
            }
        }
    }
    Ok(ov)
}

fn save_overrides(root: &Path, book_id: &str, ov: &OverridesFile) -> Result<()> {
    let p = overrides_path(root, book_id);
    let text = format!(
        "# TalkDND bundled-book handout overrides (local, revoke/re-enable player permits only).\n{}",
        serde_norway::to_string(ov)?
    );
    atomic_write(&p, text.as_bytes())?;
    Ok(())
}

/// Build an effective in-memory DM-view registry for a managed bundled book (v1 or v2).
/// Never writes into the managed book directory and never promotes DM-only items via crop/caption.
fn bundled_registry(
    root: &Path,
    index_dir: &Path,
) -> Result<Option<(Registry, crate::asset::BookManifest, PathBuf)>> {
    let (book_dir, is_managed) = canonical_book_dir_for_index(root, index_dir)?;
    if !is_managed {
        return Ok(None);
    }
    let canon_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let Some(manifest) = crate::asset::load_verified_book_manifest(&canon_root, &book_dir)? else {
        return Ok(None);
    };

    if manifest.schema_version == 2 {
        public::verify_v2_handouts_yaml(&book_dir, &manifest)?;
        let ov = public::load_v2_overrides(root, &manifest.id)?;
        let ov_v1 = load_overrides(root, &manifest.id)?;
        let mut entries = Vec::new();
        for a in &manifest.assets {
            let push_entry =
                |entries: &mut Vec<Entry>, id: String, visibility: &str, kind_label: String| {
                    entries.push(Entry {
                        id,
                        img: a.path.clone(),
                        page: a.page,
                        kind: kind_label,
                        caption: String::new(),
                        area: String::new(),
                        visibility: visibility.to_string(),
                        crop: None,
                        note: String::new(),
                        missing: false,
                    });
                };

            let permit_demoted = |perm: &crate::asset::visual::PlayerPermit| -> bool {
                if let Some(o) = ov.entries.iter().find(|o| o.id == perm.id) {
                    let exact_match = o.renderer == perm.renderer
                        && o.input_sha256 == perm.input_sha256
                        && o.output_sha256 == perm.output_sha256;
                    o.visibility == "dm" || !exact_match
                } else {
                    ov_v1
                        .entries
                        .iter()
                        .any(|o| o.id == perm.id && o.visibility.is_some())
                }
            };

            if let Some(perm) = a.player.as_ref().filter(|p| p.id == a.id) {
                let vis = if permit_demoted(perm) { "dm" } else { "player" };
                push_entry(
                    &mut entries,
                    perm.id.clone(),
                    vis,
                    format!("{}/{}", a.kind, perm.format),
                );
                continue;
            }

            push_entry(&mut entries, a.id.clone(), "dm", a.kind.clone());

            if let Some(perm) = &a.player {
                let vis = if permit_demoted(perm) { "dm" } else { "player" };
                push_entry(
                    &mut entries,
                    perm.id.clone(),
                    vis,
                    format!("{}/{}", a.kind, perm.format),
                );
            }
        }
        entries.sort_by(|a, b| (a.page, &a.id).cmp(&(b.page, &b.id)));
        return Ok(Some((
            Registry {
                book: manifest.slug.clone(),
                entries,
            },
            manifest,
            book_dir,
        )));
    }

    // v1 managed book: strictly revoke-only override; DM-only cannot be promoted via crop/caption.
    let ov = load_overrides(root, &manifest.id)?;
    let mut entries = Vec::with_capacity(manifest.images.len());
    for img in &manifest.images {
        let rel_from_index = img
            .path
            .strip_prefix("index/")
            .unwrap_or(&img.path)
            .to_string();
        let file_sha = manifest
            .files
            .get(&img.path)
            .map(|f| f.sha256.as_str())
            .unwrap_or("");
        let base_vis = if img.visibility == "player" {
            "player"
        } else {
            "dm"
        };
        let mut visibility = base_vis.to_string();
        if let Some(o) = ov.entries.iter().find(|o| o.id == img.id) {
            let exact_match = !file_sha.is_empty() && o.file_sha256.eq_ignore_ascii_case(file_sha);
            if o.visibility.as_deref() != Some("player") || !exact_match {
                visibility = "dm".to_string();
            }
        }
        entries.push(Entry {
            id: img.id.clone(),
            img: rel_from_index,
            page: img.page,
            kind: img.kind.clone().unwrap_or_else(|| "figure".to_string()),
            caption: img.title.clone().unwrap_or_default(),
            area: String::new(),
            visibility,
            crop: None,
            note: String::new(),
            missing: false,
        });
    }
    entries.sort_by(|a, b| (a.page, &a.id).cmp(&(b.page, &b.id)));
    Ok(Some((
        Registry {
            book: manifest.slug.clone(),
            entries,
        },
        manifest,
        book_dir,
    )))
}

fn registries(root: &Path, dirs: &[PathBuf]) -> Result<Vec<(PathBuf, Registry)>> {
    let mut out = Vec::new();
    for d in dirs {
        if let Some((r, _, _)) = bundled_registry(root, d)? {
            out.push((d.clone(), r));
            continue;
        }
        let r = if d.join(REGISTRY).is_file() {
            load(d)?
        } else {
            build(d)?.0
        };
        out.push((d.clone(), r));
    }
    Ok(out)
}

fn find<'a>(regs: &'a [(PathBuf, Registry)], q: &str) -> Result<(&'a PathBuf, &'a Entry)> {
    let all: Vec<(&PathBuf, &Entry)> = regs
        .iter()
        .flat_map(|(d, r)| r.entries.iter().map(move |e| (d, e)))
        .collect();
    let exact: Vec<_> = all.iter().filter(|(_, e)| e.id == q).collect();
    if exact.len() == 1 {
        return Ok(*exact[0]);
    }
    let ql = q.to_lowercase();
    let hits: Vec<_> = all
        .iter()
        .filter(|(_, e)| {
            e.caption.to_lowercase().contains(&ql)
                || e.area.to_lowercase().contains(&ql)
                || e.note.to_lowercase().contains(&ql)
        })
        .collect();
    match hits.len() {
        0 => bail!("no handout matches `{q}` (`talkdnd handout list --dm`)"),
        1 => Ok(*hits[0]),
        _ => {
            let player: Vec<_> = hits.iter().filter(|(_, e)| e.player()).collect();
            if player.len() == 1 {
                return Ok(**player[0]);
            }
            let ids: Vec<String> = hits
                .iter()
                .take(12)
                .map(|(_, e)| format!("{} [{}] {}", e.id, e.visibility, e.title()))
                .collect();
            bail!(
                "`{q}` matches {} handouts; use an id:\n  {}",
                hits.len(),
                ids.join("\n  ")
            )
        }
    }
}

// ---------- crop ----------

/// Parse `x,y,w,h`: all <= 1 means fractions of the image, else pixels.
/// Explicitly rejects NaN, Infinity, and negative values.
pub fn crop_rect(spec: &str, w: u32, h: u32) -> Result<(u32, u32, u32, u32)> {
    let v: Vec<f64> = spec
        .split(',')
        .map(|x| x.trim().parse::<f64>())
        .collect::<Result<_, _>>()
        .context("--crop x,y,w,h (fractions 0-1 or pixels)")?;
    if v.len() != 4 || v.iter().any(|x| !x.is_finite() || *x < 0.0) {
        bail!("--crop needs four finite non-negative numbers x,y,w,h");
    }
    let frac = v.iter().all(|x| *x <= 1.0);
    let (x, y, cw, ch) = if frac {
        (
            v[0] * w as f64,
            v[1] * h as f64,
            v[2] * w as f64,
            v[3] * h as f64,
        )
    } else {
        (v[0], v[1], v[2], v[3])
    };
    if !x.is_finite() || !y.is_finite() || !cw.is_finite() || !ch.is_finite() {
        bail!("--crop computed non-finite bounds");
    }
    let (x, y) = (x.round() as u32, y.round() as u32);
    let cw = (cw.round() as u32).min(w.saturating_sub(x));
    let ch = (ch.round() as u32).min(h.saturating_sub(y));
    if cw == 0 || ch == 0 {
        bail!("--crop region is outside the {w}x{h} image");
    }
    Ok((x, y, cw, ch))
}

// ---------- commands ----------

pub struct ShowOpts<'a> {
    pub crop: Option<&'a str>,
    pub png: bool,
}

fn image_of(dir: &Path, e: &Entry) -> Result<PathBuf> {
    let src = dir.join(&e.img);
    if e.missing || e.img.is_empty() || !src.is_file() {
        bail!(
            "handout {} has no image in this conversion ({}); reconvert the book (`pdf2md run`) and run `talkdnd handout build`",
            e.id,
            src.display()
        );
    }
    Ok(src)
}

fn load_shown_strict(save: &Path) -> Result<Shown> {
    let sp = save.join(SHOWN);
    if !sp.is_file() {
        return Ok(Shown::default());
    }
    let raw = fs::read_to_string(&sp).with_context(|| format!("read {}", sp.display()))?;
    serde_norway::from_str(&raw).with_context(|| format!("corrupted {}", sp.display()))
}

/// Transactional write of exported handout bytes + `Saves/<slot>/handouts.yaml` + reveal ledger
/// + session log. Rolls back file, shown list, and reveals.yaml on any failure.
fn commit_show_transaction(
    root: &Path,
    save: &Path,
    id: &str,
    title: &str,
    dest: &Path,
    bytes: &[u8],
) -> Result<Vec<String>> {
    // 1. Pre-check existing Saves/<slot>/handouts.yaml (fail-closed if corrupt!)
    let sp = save.join(SHOWN);
    let prev_shown_bytes = if sp.is_file() {
        Some(fs::read(&sp).with_context(|| format!("read {}", sp.display()))?)
    } else {
        None
    };
    let mut shown = load_shown_strict(save)?;

    let rel = dest
        .strip_prefix(root)
        .unwrap_or(dest)
        .to_string_lossy()
        .replace('\\', "/");

    // Reject cross-book / cross-format silent overwrite of an already-shown handout id
    if let Some(existing) = shown.shown.iter().find(|x| x.id == id) {
        if existing.file != rel {
            bail!(
                "handout `{id}` was already shown from `{}`; refusing to overwrite with `{rel}`",
                existing.file
            );
        }
    }

    // Snapshot previous destination file & reveals.yaml before mutation
    let prev_dest_bytes = if dest.is_file() {
        Some(fs::read(dest).with_context(|| format!("read existing {}", dest.display()))?)
    } else {
        None
    };
    if let Some(old) = &prev_dest_bytes {
        if old.as_slice() != bytes {
            bail!(
                "handout `{id}` already exists at `{rel}` with different content; refusing to overwrite revealed handout"
            );
        }
    }
    let rev_p = save.join("reveals.yaml");
    let prev_rev_bytes = if rev_p.is_file() {
        Some(fs::read(&rev_p).with_context(|| format!("read {}", rev_p.display()))?)
    } else {
        None
    };

    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    atomic_write(dest, bytes).with_context(|| format!("write {}", dest.display()))?;

    shown.shown.retain(|x| x.id != id);
    shown.shown.push(ShownItem {
        id: id.to_string(),
        caption: title.to_string(),
        file: rel.clone(),
        date: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
    });
    let shown_text = format!(
        "# TalkDND handouts shown to the players (`talkdnd handout show`).\n{}",
        serde_norway::to_string(&shown)?
    );

    let rollback = || {
        match &prev_dest_bytes {
            Some(old) => {
                let _ = atomic_write(dest, old);
            }
            None => {
                let _ = fs::remove_file(dest);
            }
        }
        match &prev_shown_bytes {
            Some(old) => {
                let _ = atomic_write(&sp, old);
            }
            None => {
                let _ = fs::remove_file(&sp);
            }
        }
        match &prev_rev_bytes {
            Some(old) => {
                let _ = atomic_write(&rev_p, old);
            }
            None => {
                let _ = fs::remove_file(&rev_p);
            }
        }
    };

    if let Err(err) = atomic_write(&sp, shown_text.as_bytes()) {
        rollback();
        return Err(err).context("write Saves/<slot>/handouts.yaml");
    }

    let mut lines = Vec::new();
    match reveal::add(
        save,
        &format!("资料：{title}"),
        &format!("handout {id}"),
        &[format!("handout:{id}")],
    ) {
        Ok(l) => lines.push(l),
        Err(err) => {
            let msg = err.to_string();
            // Only treat exact duplicate reveal error as re-show; real write/parse errors roll back!
            if msg.contains("already revealed as #") {
                if let Some(log) = save::latest_log(save) {
                    if let Err(log_err) = save::append(
                        &log,
                        &format!(
                            "- [{}] 再次展示资料 {id}：{title}",
                            chrono::Local::now().format("%H:%M"),
                        ),
                    ) {
                        rollback();
                        return Err(log_err).context("append session log");
                    }
                }
            } else {
                rollback();
                return Err(err).context("record reveal for handout");
            }
        }
    }

    lines.push(format!("handout {id}: {title}"));
    lines.push(format!("file: {}", dest.display()));
    if dest.extension().and_then(|e| e.to_str()) == Some("txt") {
        lines.push(format!("markdown: [{title}](<{rel}>)"));
    } else {
        lines.push(format!("markdown: ![{title}](<{rel}>)"));
    }
    Ok(lines)
}

/// Export a player-safe handout to the save and record it. Returns output lines.
pub fn show(
    root: &Path,
    save: &Path,
    book: Option<&str>,
    q: &str,
    o: &ShowOpts,
) -> Result<Vec<String>> {
    let dirs = book_dirs(root, save, book)?;

    // Check if any matched book is a managed bundled book; if ALL are managed, strictly
    // route through `public::resolve_public_decision` BEFORE any legacy `image_of`/`fs::copy`.
    let mut managed_books: Vec<(PathBuf, crate::asset::BookManifest)> = Vec::new();
    let mut unmanaged_dirs: Vec<PathBuf> = Vec::new();
    for d in &dirs {
        if let Some((_, manifest, book_dir)) = bundled_registry(root, d)? {
            managed_books.push((book_dir, manifest));
        } else {
            unmanaged_dirs.push(d.clone());
        }
    }

    if !managed_books.is_empty() && unmanaged_dirs.is_empty() {
        if o.crop.is_some() {
            bail!("--crop is forbidden on managed books");
        }
        if !chargen::valid_id(q) {
            bail!("{}", public::NEUTRAL_PUBLIC_ERROR);
        }
        let mut approved: Option<public::PublicDecision> = None;
        for (book_dir, manifest) in &managed_books {
            let dec = public::resolve_public_decision(root, book_dir, manifest, q)?;
            if dec != public::PublicDecision::DmOnly {
                if approved.is_some() {
                    bail!("{}", public::NEUTRAL_PUBLIC_ERROR);
                }
                approved = Some(dec);
            }
        }
        let Some(decision) = approved else {
            bail!("{}", public::NEUTRAL_PUBLIC_ERROR);
        };
        let (bytes, ext) = public::materialize_public_bytes(&decision)?;
        if o.png && ext != "webp" {
            bail!("--png is only supported for webp handouts (this handout is .{ext})");
        }
        let out_dir = save.join("handouts");
        let dest = if o.png && ext == "webp" {
            let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::WebP)
                .context("decode approved webp")?;
            let mut png_bytes = std::io::Cursor::new(Vec::new());
            img.write_to(&mut png_bytes, image::ImageFormat::Png)
                .context("encode png")?;
            let d = out_dir.join(format!("{q}.png"));
            return commit_show_transaction(root, save, q, q, &d, &png_bytes.into_inner());
        } else {
            out_dir.join(format!("{q}.{ext}"))
        };
        // Public output uses neutral ID only — zero DM titles, captions, or notes.
        return commit_show_transaction(root, save, q, q, &dest, &bytes);
    }

    // Legacy flow strictly for unmanaged self-imported books
    let regs = registries(root, &unmanaged_dirs)?;
    let (dir, e) = find(&regs, q)?;
    if !chargen::valid_id(&e.id) {
        bail!(
            "handout id `{}` is not a safe file name; fix {} (`talkdnd handout build`)",
            e.id,
            dir.join(REGISTRY).display()
        );
    }
    let src = image_of(dir, e)?;
    if !e.player() {
        bail!(
            "handout {} is DM-only and is never shown. Look at it yourself (`{}`); if it really has no secret doors, traps, monster or treasure keys or unrevealed names, mark it (`talkdnd handout mark {} --player [--crop x,y,w,h]`), otherwise describe it in words",
            e.id,
            src.display(),
            e.id
        );
    }
    let crop = match (&e.crop, o.crop) {
        (Some(_), Some(_)) => bail!(
            "handout {} is player-safe only as its registered crop ({}); drop --crop",
            e.id,
            e.crop.as_deref().unwrap_or("")
        ),
        (Some(c), None) => Some(c.as_str()),
        (None, c) => c,
    };
    let out_dir = save.join("handouts");
    let ext = src
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let suffix = if crop.is_some() { "-crop" } else { "" };
    let (dest, bytes) = if crop.is_some() || o.png {
        let img = image::open(&src).with_context(|| format!("decode {}", src.display()))?;
        let img = match crop {
            Some(c) => {
                let (x, y, w, h) = crop_rect(c, img.width(), img.height())?;
                img.crop_imm(x, y, w, h)
            }
            None => img,
        };
        let mut png_buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png_buf, image::ImageFormat::Png)
            .context("encode png")?;
        (
            out_dir.join(format!("{}{suffix}.png", e.id)),
            png_buf.into_inner(),
        )
    } else {
        (
            out_dir.join(format!("{}.{ext}", e.id)),
            fs::read(&src).with_context(|| format!("read {}", src.display()))?,
        )
    };
    let title = e.title();
    commit_show_transaction(root, save, &e.id, &title, &dest, &bytes)
}

/// Handouts already shown to the players (id, caption, date, file).
pub fn shown_lines(save: &Path) -> Vec<String> {
    match load_shown_strict(save) {
        Ok(shown) => shown
            .shown
            .iter()
            .map(|x| format!("{} {}（{}）→ {}", x.id, x.caption, x.date, x.file))
            .collect(),
        Err(err) => vec![format!("警告：handouts.yaml 无法读取（{err}）")],
    }
}

pub fn list(root: &Path, save: &Path, book: Option<&str>, dm: bool) -> Result<Vec<String>> {
    if !dm {
        let shown = load_shown_strict(save)?;
        if shown.shown.is_empty() {
            return Ok(vec!["no handouts shown yet".into()]);
        }
        return Ok(shown
            .shown
            .iter()
            .map(|x| format!("{} {}（{}）→ {}", x.id, x.caption, x.date, x.file))
            .collect());
    }
    let dirs = book_dirs(root, save, book)?;
    let mut out = Vec::new();
    for (d, r) in registries(root, &dirs)? {
        let book_dir = d.parent().unwrap_or(&d);
        let header_path = if crate::asset::is_bundled_book_dir(root, book_dir) {
            book_dir.join("book.manifest.json").display().to_string()
        } else {
            d.join(REGISTRY).display().to_string()
        };
        out.push(format!("# {}（{}）", r.book, header_path));
        for e in &r.entries {
            out.push(format!(
                "{} [{}] p.{} {} {}{}{}{}",
                e.id,
                e.visibility,
                e.page,
                e.kind,
                e.title(),
                if e.missing { " (missing)" } else { "" },
                e.crop
                    .as_deref()
                    .map(|c| format!(" crop={c}"))
                    .unwrap_or_default(),
                if e.note.is_empty() {
                    String::new()
                } else {
                    format!(" — {}", e.note)
                }
            ));
        }
    }
    Ok(out)
}

pub fn rebuild(root: &Path, save: &Path, book: Option<&str>) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for d in book_dirs(root, save, book)? {
        if let Some((r, manifest, _)) = bundled_registry(root, &d)? {
            let p = r.entries.iter().filter(|e| e.player()).count();
            let ov_p = if manifest.schema_version == 2 {
                public::v2_overrides_path(root, &manifest.id)
            } else {
                overrides_path(root, &manifest.id)
            };
            out.push(format!(
                "{}: {} entries (bundled manifest v{} verified), {} player-safe, {} DM-only (overrides: {})",
                r.book,
                r.entries.len(),
                manifest.schema_version,
                p,
                r.entries.len() - p,
                ov_p.display()
            ));
            continue;
        }
        let (r, new) = build(&d)?;
        let missing = r.entries.iter().filter(|e| e.missing).count();
        let p = r
            .entries
            .iter()
            .filter(|e| e.player() && !e.missing)
            .count();
        out.push(format!(
            "{}: {} images ({} new), {} player-safe, {} DM-only, {} missing → {}",
            r.book,
            r.entries.len(),
            new,
            p,
            r.entries.len() - p - missing,
            missing,
            d.join(REGISTRY).display()
        ));
        if missing > 0 {
            out.push(format!(
                "warning: {missing} handout image(s) are gone from this conversion; the entries and their markings are kept (shown as `(missing)`)"
            ));
        }
    }
    Ok(out)
}

pub struct Mark<'a> {
    pub player: bool,
    pub crop: Option<&'a str>,
    pub caption: Option<&'a str>,
    pub note: Option<&'a str>,
}

pub fn mark(root: &Path, save: &Path, book: Option<&str>, id: &str, m: &Mark) -> Result<String> {
    let dirs = book_dirs(root, save, book)?;
    let regs = registries(root, &dirs)?;
    let dir = if let Some((d, _)) = regs
        .iter()
        .find(|(_, r)| r.entries.iter().any(|e| e.id == id))
    {
        d.clone()
    } else {
        let mut all_managed = !dirs.is_empty();
        for d in &dirs {
            if bundled_registry(root, d)?.is_none() {
                all_managed = false;
                break;
            }
        }
        if all_managed {
            bail!("use the exact id (`talkdnd handout list --dm`), not `{id}`");
        }
        find(&regs, id)?.0.clone()
    };
    if let Some((_, manifest, _)) = bundled_registry(root, &dir)? {
        // Managed books (v1 + v2): forbid --crop, --caption, and --note from altering public output
        // or promoting DM-only images.
        if m.crop.is_some() {
            bail!(
                "managed book `{}` forbids `--crop` promotion; DM-only images cannot be promoted via crop",
                manifest.id
            );
        }
        if m.caption.is_some() || m.note.is_some() {
            bail!(
                "managed book `{}` forbids custom `--caption`/`--note` on managed handouts",
                manifest.id
            );
        }

        if manifest.schema_version == 2 {
            let asset = manifest
                .assets
                .iter()
                .find(|a| a.player.as_ref().is_some_and(|p| p.id == id))
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "handout `{id}` has no player permit in v2 manifest `{}`; DM-only assets cannot be promoted",
                        manifest.id
                    )
                })?;
            let Some(perm) = asset.player.as_ref() else {
                bail!("handout `{id}` missing player permit");
            };
            let vis = if m.player { "player" } else { "dm" }.to_string();
            let mut ov = public::load_v2_overrides(root, &manifest.id)?;
            ov.entries.retain(|o| o.id != perm.id);
            ov.entries.push(public::V2HandoutOverride {
                id: perm.id.clone(),
                renderer: perm.renderer.clone(),
                input_sha256: perm.input_sha256.clone(),
                output_sha256: perm.output_sha256.clone(),
                visibility: vis.clone(),
            });
            public::save_v2_overrides(root, &manifest.id, &ov)?;
            let ov_path = public::v2_overrides_path(root, &manifest.id);
            let ov_rel = ov_path
                .strip_prefix(root)
                .unwrap_or(&ov_path)
                .to_string_lossy()
                .replace('\\', "/");
            return Ok(format!("handout {id} → {vis}（v2 本地覆盖：{ov_rel}）"));
        }

        // v1 managed book: only manifest-declared `visibility == "player"` images may be toggled
        let img = manifest
            .images
            .iter()
            .find(|i| i.id == id)
            .with_context(|| {
                format!("use the exact id (`talkdnd handout list --dm`), not `{id}`")
            })?;
        if img.visibility != "player" {
            bail!(
                "handout `{id}` is DM-only in managed book `{}`; managed DM-only images cannot be promoted to player",
                manifest.id
            );
        }
        let file_sha = manifest
            .files
            .get(&img.path)
            .map(|f| f.sha256.clone())
            .ok_or_else(|| anyhow::anyhow!("image `{id}` missing sha256 in book.manifest.json"))?;
        let mut ov = load_overrides(root, &manifest.id)?;
        let vis = if m.player { "player" } else { "dm" }.to_string();
        ov.entries.retain(|o| o.id != id);
        ov.entries.push(HandoutOverride {
            id: id.to_string(),
            file_sha256: file_sha,
            visibility: Some(vis.clone()),
            crop: None,
            caption: None,
            note: String::new(),
        });
        save_overrides(root, &manifest.id, &ov)?;
        let ov_path = overrides_path(root, &manifest.id);
        let ov_rel = ov_path
            .strip_prefix(root)
            .unwrap_or(&ov_path)
            .to_string_lossy()
            .replace('\\', "/");
        return Ok(format!("handout {id} → {vis}（本地覆盖：{ov_rel}）"));
    }

    // Unmanaged self-imported book flow
    let mut r = load(&dir)?;
    let e =
        r.entries.iter_mut().find(|e| e.id == id).with_context(|| {
            format!("use the exact id (`talkdnd handout list --dm`), not `{id}`")
        })?;
    if let Some(c) = m.crop {
        if c.is_empty() {
            e.crop = None;
        } else {
            crop_rect(c, 10_000, 10_000)?;
            e.crop = Some(c.to_string());
        }
    }
    e.visibility = if m.player { "player" } else { "dm" }.into();
    if let Some(c) = m.caption {
        e.caption = c.to_string();
    }
    if let Some(n) = m.note {
        e.note = n.to_string();
    }
    let line = format!(
        "handout {} → {}{}：{}",
        e.id,
        e.visibility,
        e.crop
            .as_deref()
            .map(|c| format!(" crop={c}"))
            .unwrap_or_default(),
        e.title()
    );
    store(&dir, &r)?;
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_fraction_and_pixels() {
        assert_eq!(crop_rect("0,0,0.5,0.5", 200, 100).unwrap(), (0, 0, 100, 50));
        assert_eq!(
            crop_rect("10,10,500,20", 200, 100).unwrap(),
            (10, 10, 190, 20)
        );
        assert!(crop_rect("300,0,10,10", 200, 100).is_err());
        assert!(crop_rect("1,2,3", 200, 100).is_err());
        assert!(crop_rect("NaN,0,0.5,0.5", 200, 100).is_err());
        assert!(crop_rect("0,inf,0.5,0.5", 200, 100).is_err());
        assert!(crop_rect("-0.1,0,0.5,0.5", 200, 100).is_err());
    }

    #[test]
    fn player_caption_rule() {
        assert!(player_caption("MAP 2.1: Village (Player Version)"));
        assert!(!player_caption("MAP 2.1: Village"));
        assert!(!player_caption("Player and DM map"));
    }

    #[test]
    fn build_keeps_entries_whose_image_vanished() {
        let d = std::env::temp_dir().join(format!("handout-missing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("img")).unwrap();
        fs::write(d.join("img/p0010-00.webp"), b"img").unwrap();
        fs::write(
            d.join("index.json"),
            serde_json::json!({
                "headings": [{"page": 1, "level": 1, "text": "Chapter 1"}],
                "maps": [{"img": "img/p0010-00.webp", "page": 10, "caption": "Map 1: The Vault"}],
                "art": [],
                "figures": []
            })
            .to_string(),
        )
        .unwrap();
        let (mut reg, _) = build(&d).unwrap();
        assert_eq!(reg.entries.len(), 1);
        reg.entries[0].visibility = "player".into();
        reg.entries[0].crop = Some("0,0,1,1".into());
        reg.entries[0].note = "players need this".into();
        store(&d, &reg).unwrap();

        fs::remove_file(d.join("img/p0010-00.webp")).unwrap();
        fs::write(
            d.join("index.json"),
            serde_json::json!({"headings": [], "maps": [], "art": [], "figures": []}).to_string(),
        )
        .unwrap();
        build(&d).unwrap();

        let reg = load(&d).unwrap();
        let e = reg
            .entries
            .iter()
            .find(|e| e.id == "p0010-00")
            .expect("entry kept");
        assert!(e.missing, "{e:?}");
        assert_eq!(e.visibility, "player");
        assert_eq!(e.crop.as_deref(), Some("0,0,1,1"));
        assert_eq!(e.note, "players need this");
        assert_eq!(e.img, "img/p0010-00.webp");
        let err = image_of(&d, e).unwrap_err().to_string();
        assert!(err.contains("no image"), "{err}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn load_accepts_v2_entries_without_img_and_image_of_fails_closed() {
        let d = std::env::temp_dir().join(format!("handout-v2-no-img-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join(REGISTRY),
            "book: candlekeep-mysteries\nentries:\n  - id: p0012-00\n    page: 12\n    kind: visual_prompt\n    visibility: dm\n",
        )
        .unwrap();
        let reg = load(&d).unwrap();
        assert_eq!(reg.entries.len(), 1);
        assert_eq!(reg.entries[0].id, "p0012-00");
        assert!(reg.entries[0].img.is_empty());
        let err = image_of(&d, &reg.entries[0]).unwrap_err().to_string();
        assert!(err.contains("no image"), "{err}");
        let _ = fs::remove_dir_all(&d);
    }
}
