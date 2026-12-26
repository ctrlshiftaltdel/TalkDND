//! Strongly-typed public handout gatekeeper for managed books (v1 + v2).
//!
//! Enforces §3.3 anti-spoiler invariants:
//! - Managed books NEVER allow `--crop` or `--caption` to promote a DM-only original image.
//! - Public lookup accepts exact public IDs only; failures return a neutral error with zero
//!   candidates, paths, titles, or DM notes echoed.
//! - Pure-Rust RIFF/WebP chunk validator rejects EXIF/XMP/ICCP/ANIM/ANMF chunks, VP8X metadata
//!   flags, length mismatches, and trailing payloads before decoding dimensions.
//! - Supports v2 `index/handouts.yaml` (`version: 2`) exact parity verification and
//!   `.talkdnd/overrides/<book-id>/handouts-v2.yaml` keyed by
//!   `(book_id, id, input_sha256, output_sha256, renderer)` (revoke/re-enable only; never promotes
//!   DM-only assets).

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::asset::visual::{
    compute_player_input_sha256, parse_and_validate_handout_text, parse_and_validate_map25d,
    render_handout_text, sha256_hex,
};
use crate::asset::BookManifest;
use crate::handout::map_svg::render_map25d_public_svg;
use combat_sim::fsutil::atomic_write;

pub const V2_OVERRIDES_FILE: &str = "handouts-v2.yaml";
pub const NEUTRAL_PUBLIC_ERROR: &str = "handout is unavailable for players";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublicDecision {
    DmOnly,
    ApprovedRaster {
        id: String,
        image_path: PathBuf,
        output_sha256: String,
        width: Option<u32>,
        height: Option<u32>,
    },
    ApprovedMap {
        id: String,
        map_path: PathBuf,
        source_sha256: String,
        input_sha256: String,
        output_sha256: String,
    },
    ApprovedText {
        id: String,
        text_path: PathBuf,
        source_sha256: String,
        input_sha256: String,
        output_sha256: String,
    },
}

// ---------------------------------------------------------------------------
// Pure-Rust RIFF / WebP Container & Metadata Validator
// ---------------------------------------------------------------------------

/// Validate that `bytes` is a clean static WebP container with zero metadata/animation chunks
/// (`EXIF`, `XMP `, `ICCP`, `ANIM`, `ANMF`), exact RIFF length, no trailing bytes, and decodes
/// to `expected_dims` (if provided). Returns `(width, height)`.
pub fn verify_clean_webp(bytes: &[u8], expected_dims: Option<(u32, u32)>) -> Result<(u32, u32)> {
    if bytes.len() < 12 {
        bail!("WebP too short ({} bytes)", bytes.len());
    }
    if &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        bail!("invalid WebP RIFF/WEBP header");
    }
    let riff_size = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    if riff_size + 8 != bytes.len() {
        bail!(
            "WebP RIFF size mismatch (header declares {}, actual {})",
            riff_size + 8,
            bytes.len()
        );
    }

    let mut off = 12usize;
    let mut saw_image_chunk = false;
    while off < bytes.len() {
        if off + 8 > bytes.len() {
            bail!("WebP truncated chunk header at offset {off}");
        }
        let fourcc = &bytes[off..off + 4];
        let chunk_size = u32::from_le_bytes([
            bytes[off + 4],
            bytes[off + 5],
            bytes[off + 6],
            bytes[off + 7],
        ]) as usize;
        let payload_start = off + 8;
        let padded_size = chunk_size
            .checked_add(chunk_size & 1)
            .ok_or_else(|| anyhow!("WebP chunk size overflow"))?;
        let next_off = payload_start
            .checked_add(padded_size)
            .ok_or_else(|| anyhow!("WebP chunk offset overflow"))?;
        if next_off > bytes.len() {
            bail!("WebP chunk exceeds file length at offset {off}");
        }
        let payload = &bytes[payload_start..payload_start + chunk_size];

        match fourcc {
            b"VP8 " | b"VP8L" => {
                saw_image_chunk = true;
            }
            b"ALPH" => {}
            b"VP8X" => {
                if chunk_size != 10 {
                    bail!("WebP VP8X chunk must be 10 bytes (got {chunk_size})");
                }
                let flags = payload[0];
                // Bit 5 (0x20)=ICCP, Bit 3 (0x08)=EXIF, Bit 2 (0x04)=XMP, Bit 1 (0x02)=ANIM
                if (flags & 0b0010_1110) != 0 {
                    bail!(
                        "WebP VP8X declares forbidden metadata or animation flag (0x{flags:02x})"
                    );
                }
            }
            b"EXIF" | b"XMP " | b"ICCP" | b"ANIM" | b"ANMF" => {
                bail!(
                    "WebP contains forbidden chunk `{}`",
                    String::from_utf8_lossy(fourcc)
                );
            }
            _ => {
                bail!(
                    "WebP contains disallowed/unknown chunk `{}`",
                    String::from_utf8_lossy(fourcc)
                );
            }
        }
        off = next_off;
    }
    if !saw_image_chunk {
        bail!("WebP missing VP8/VP8L image bitstream chunk");
    }

    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::WebP)
        .context("WebP pixel decode failed")?;
    let dims = (img.width(), img.height());
    if let Some(exp) = expected_dims {
        if dims != exp {
            bail!(
                "WebP dimensions {}x{} do not match declared {}x{}",
                dims.0,
                dims.1,
                exp.0,
                exp.1
            );
        }
    }
    Ok(dims)
}

// ---------------------------------------------------------------------------
// v2 `index/handouts.yaml` & `.talkdnd/overrides/<book-id>/handouts-v2.yaml`
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct V2HandoutsRegistry {
    pub version: u32,
    pub book: String,
    #[serde(default)]
    pub entries: Vec<V2HandoutEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct V2HandoutEntry {
    pub id: String,
    pub asset_id: String,
    pub page: u32,
    pub kind: String,
    pub visibility: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub img: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct V2OverridesFile {
    pub version: u32,
    pub book_id: String,
    #[serde(default)]
    pub entries: Vec<V2HandoutOverride>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct V2HandoutOverride {
    pub id: String,
    pub renderer: String,
    pub input_sha256: String,
    pub output_sha256: String,
    pub visibility: String,
}

pub fn v2_overrides_path(root: &Path, book_id: &str) -> PathBuf {
    crate::asset::overrides_dir_for_book(root, book_id).join(V2_OVERRIDES_FILE)
}

pub fn load_v2_overrides(root: &Path, book_id: &str) -> Result<V2OverridesFile> {
    let p = v2_overrides_path(root, book_id);
    if !p.is_file() {
        return Ok(V2OverridesFile {
            version: 2,
            book_id: book_id.to_string(),
            entries: Vec::new(),
        });
    }
    let ov: V2OverridesFile = serde_norway::from_str(&fs::read_to_string(&p)?)
        .with_context(|| format!("invalid {}", p.display()))?;
    if ov.version != 2 {
        bail!("{} must have version: 2", p.display());
    }
    if ov.book_id != book_id {
        bail!(
            "{} book_id `{}` != expected `{book_id}`",
            p.display(),
            ov.book_id
        );
    }
    let mut seen_ids = BTreeSet::new();
    for e in &ov.entries {
        if !seen_ids.insert(e.id.as_str()) {
            bail!("{} contains duplicate override id `{}`", p.display(), e.id);
        }
        if !matches!(e.visibility.as_str(), "dm" | "player") {
            bail!("{} invalid visibility `{}`", p.display(), e.visibility);
        }
    }
    Ok(ov)
}

pub fn save_v2_overrides(root: &Path, book_id: &str, ov: &V2OverridesFile) -> Result<()> {
    let p = v2_overrides_path(root, book_id);
    let text = format!(
        "# TalkDND v2 bundled-book handout overrides (revoke/re-enable manifest permits only).\n{}",
        serde_norway::to_string(ov)?
    );
    atomic_write(&p, text.as_bytes())?;
    Ok(())
}

/// Derive the exact expected `index/handouts.yaml` (`version: 2`) entries from a verified
/// v2 `BookManifest` per §3.3:
/// - Native standalone player assets (`player.id == asset.id`) produce a single public entry.
/// - Other assets produce a `dm` entry for `asset.id` (with relative `img` only when a DM raster
///   exists) plus, when `asset.player` is present, a separate `player` entry for `player.id`
///   (with relative `img` only when `player.format == "webp"`).
pub fn expected_v2_handouts_entries(manifest: &BookManifest) -> Result<Vec<V2HandoutEntry>> {
    let images_by_id: BTreeMap<&str, &crate::asset::ManifestImage> =
        manifest.images.iter().map(|i| (i.id.as_str(), i)).collect();
    let rel_to_index =
        |path: &str| -> String { path.strip_prefix("index/").unwrap_or(path).to_string() };

    let mut out = Vec::new();
    for a in &manifest.assets {
        if let Some(perm) = a.player.as_ref().filter(|p| p.id == a.id) {
            let img = if perm.format == "webp" {
                let img_id = perm
                    .image_id
                    .as_deref()
                    .ok_or_else(|| anyhow!("webp permit `{}` missing image_id", perm.id))?;
                let im = images_by_id.get(img_id).ok_or_else(|| {
                    anyhow!("webp permit `{}` unknown image_id `{img_id}`", perm.id)
                })?;
                Some(rel_to_index(&im.path))
            } else {
                None
            };
            out.push(V2HandoutEntry {
                id: perm.id.clone(),
                asset_id: a.id.clone(),
                page: a.page,
                kind: a.kind.clone(),
                visibility: "player".to_string(),
                img,
            });
            continue;
        }

        let dm_img = a
            .image_ids
            .iter()
            .filter_map(|iid| images_by_id.get(iid.as_str()))
            .find(|im| im.visibility == "dm_only")
            .map(|im| rel_to_index(&im.path));
        out.push(V2HandoutEntry {
            id: a.id.clone(),
            asset_id: a.id.clone(),
            page: a.page,
            kind: a.kind.clone(),
            visibility: "dm".to_string(),
            img: dm_img,
        });

        if let Some(perm) = &a.player {
            let player_img = if perm.format == "webp" {
                let img_id = perm
                    .image_id
                    .as_deref()
                    .ok_or_else(|| anyhow!("webp permit `{}` missing image_id", perm.id))?;
                let im = images_by_id.get(img_id).ok_or_else(|| {
                    anyhow!("webp permit `{}` unknown image_id `{img_id}`", perm.id)
                })?;
                Some(rel_to_index(&im.path))
            } else {
                None
            };
            out.push(V2HandoutEntry {
                id: perm.id.clone(),
                asset_id: a.id.clone(),
                page: a.page,
                kind: a.kind.clone(),
                visibility: "player".to_string(),
                img: player_img,
            });
        }
    }
    Ok(out)
}

/// Verify that `index/handouts.yaml` (when present in a v2 book) conforms to §3.3 (`version: 2`,
/// `book: <slug>`, no free notes/captions) and matches `expected_v2_handouts_entries(manifest)`
/// 1-to-1.
pub fn verify_v2_handouts_yaml(book_dir: &Path, manifest: &BookManifest) -> Result<()> {
    let p = book_dir.join("index/handouts.yaml");
    if !p.is_file() {
        return Ok(());
    }
    let reg: V2HandoutsRegistry = serde_norway::from_str(&fs::read_to_string(&p)?)
        .with_context(|| format!("invalid v2 {}", p.display()))?;
    if reg.version != 2 {
        bail!("{} must have version: 2 (got {})", p.display(), reg.version);
    }
    if reg.book != manifest.slug {
        bail!(
            "{} book `{}` != manifest.slug `{}`",
            p.display(),
            reg.book,
            manifest.slug
        );
    }
    let expected_list = expected_v2_handouts_entries(manifest)?;
    let mut expected: BTreeMap<String, V2HandoutEntry> = BTreeMap::new();
    for e in expected_list {
        expected.insert(e.id.clone(), e);
    }
    if reg.entries.len() != expected.len() {
        bail!(
            "{} entry count ({}) != manifest expected entries ({})",
            p.display(),
            reg.entries.len(),
            expected.len()
        );
    }
    for e in &reg.entries {
        if !matches!(e.visibility.as_str(), "dm" | "player") {
            bail!(
                "{} entry `{}` has invalid visibility `{}`",
                p.display(),
                e.id,
                e.visibility
            );
        }
        let Some(exp) = expected.remove(&e.id) else {
            bail!("{} unknown or duplicate entry id `{}`", p.display(), e.id);
        };
        if *e != exp {
            bail!(
                "{} entry `{}` does not match manifest-derived entry",
                p.display(),
                e.id
            );
        }
    }
    Ok(())
}

/// Resolve an exact public ID for a verified managed book (v1 or v2) into a strongly-typed
/// `PublicDecision`. Never fuzzy-matches, never echoes DM metadata.
pub fn resolve_public_decision(
    root: &Path,
    book_dir: &Path,
    manifest: &BookManifest,
    public_id: &str,
) -> Result<PublicDecision> {
    if manifest.schema_version == 2 {
        verify_v2_handouts_yaml(book_dir, manifest)?;
        let ov = load_v2_overrides(root, &manifest.id)?;
        let Some(asset) = manifest
            .assets
            .iter()
            .find(|a| a.player.as_ref().is_some_and(|p| p.id == public_id))
        else {
            return Ok(PublicDecision::DmOnly);
        };
        let Some(perm) = asset.player.as_ref() else {
            return Ok(PublicDecision::DmOnly);
        };
        // Check v2 override (fail-closed): match by id first; if demoted to `dm` OR
        // if renderer/input_sha256/output_sha256 is stale/mismatched, block export.
        if let Some(o) = ov.entries.iter().find(|o| o.id == perm.id) {
            let exact_match = o.renderer == perm.renderer
                && o.input_sha256 == perm.input_sha256
                && o.output_sha256 == perm.output_sha256;
            if o.visibility == "dm" || !exact_match {
                return Ok(PublicDecision::DmOnly);
            }
        } else {
            // R1-B1 (v1 -> v2 upgrade fail-closed): if handouts-v2.yaml has no entry for
            // this permit, inspect the preserved v1 handouts.yaml. Any v1 override with
            // explicit visibility (demotion or legacy approval) blocks export until the DM
            // explicitly re-approves in v2 via `handout mark --player`.
            let ov_v1 = crate::handout::load_overrides(root, &manifest.id)?;
            if ov_v1
                .entries
                .iter()
                .any(|o| o.id == perm.id && o.visibility.is_some())
            {
                return Ok(PublicDecision::DmOnly);
            }
        }
        // Verify input_sha256 binding against manifest.files
        let images_by_id: BTreeMap<&str, &str> = manifest
            .images
            .iter()
            .map(|i| (i.id.as_str(), i.path.as_str()))
            .collect();
        let files_sha: BTreeMap<String, String> = manifest
            .files
            .iter()
            .map(|(k, v)| (k.clone(), v.sha256.clone()))
            .collect();
        let computed_in = compute_player_input_sha256(
            &manifest.id,
            &manifest.asset_version,
            asset,
            perm,
            &images_by_id,
            &files_sha,
        )?;
        if computed_in != perm.input_sha256 {
            bail!(
                "player permit `{}` input_sha256 mismatch (tampered manifest or inputs)",
                perm.id
            );
        }
        let source_sha256 = manifest
            .files
            .get(&asset.path)
            .map(|f| f.sha256.clone())
            .ok_or_else(|| anyhow!("asset `{}` path missing from manifest.files", asset.id))?;

        match perm.format.as_str() {
            "webp" => {
                let img_id = perm
                    .image_id
                    .as_deref()
                    .ok_or_else(|| anyhow!("webp permit missing image_id"))?;
                let img = manifest
                    .images
                    .iter()
                    .find(|i| i.id == img_id && i.visibility == "player")
                    .ok_or_else(|| anyhow!("webp permit image_id not player-visible"))?;
                Ok(PublicDecision::ApprovedRaster {
                    id: perm.id.clone(),
                    image_path: book_dir.join(&img.path),
                    output_sha256: perm.output_sha256.clone(),
                    width: img.width,
                    height: img.height,
                })
            }
            "svg" => Ok(PublicDecision::ApprovedMap {
                id: perm.id.clone(),
                map_path: book_dir.join(&asset.path),
                source_sha256,
                input_sha256: perm.input_sha256.clone(),
                output_sha256: perm.output_sha256.clone(),
            }),
            "txt" => Ok(PublicDecision::ApprovedText {
                id: perm.id.clone(),
                text_path: book_dir.join(&asset.path),
                source_sha256,
                input_sha256: perm.input_sha256.clone(),
                output_sha256: perm.output_sha256.clone(),
            }),
            _ => Ok(PublicDecision::DmOnly),
        }
    } else {
        // v1 managed book: ONLY images declared `visibility == "player"` in verified manifest
        // are allowed. DM-only originals can NEVER be promoted via `--crop` or overrides.
        let Some(img) = manifest
            .images
            .iter()
            .find(|i| i.id == public_id && i.visibility == "player")
        else {
            return Ok(PublicDecision::DmOnly);
        };
        let file_sha = manifest
            .files
            .get(&img.path)
            .map(|f| f.sha256.clone())
            .ok_or_else(|| anyhow!("v1 image `{public_id}` missing from manifest.files"))?;
        // Fail-closed v1 override check: propagate corrupt override file errors, and block if
        // an entry for this id is marked `dm` or has a stale/mismatched file_sha256.
        let ov = crate::handout::load_overrides(root, &manifest.id)?;
        if let Some(o) = ov.entries.iter().find(|o| o.id == public_id) {
            let exact_match = o.file_sha256.eq_ignore_ascii_case(&file_sha);
            if o.visibility.as_deref() != Some("player") || !exact_match {
                return Ok(PublicDecision::DmOnly);
            }
        }
        Ok(PublicDecision::ApprovedRaster {
            id: img.id.clone(),
            image_path: book_dir.join(&img.path),
            output_sha256: file_sha,
            width: img.width,
            height: img.height,
        })
    }
}

/// Produce verified player-safe export bytes + file extension for an approved decision.
/// Fails closed if source/output SHA-256 or container/whitelist verification fails.
pub fn materialize_public_bytes(decision: &PublicDecision) -> Result<(Vec<u8>, &'static str)> {
    match decision {
        PublicDecision::DmOnly => bail!("{NEUTRAL_PUBLIC_ERROR}"),
        PublicDecision::ApprovedRaster {
            image_path,
            output_sha256,
            width,
            height,
            ..
        } => {
            let bytes = fs::read(image_path).context("read approved raster")?;
            let actual = sha256_hex(&bytes);
            if !actual.eq_ignore_ascii_case(output_sha256) {
                bail!("approved raster sha256 mismatch");
            }
            let expected = match (width, height) {
                (Some(w), Some(h)) => Some((*w, *h)),
                _ => None,
            };
            verify_clean_webp(&bytes, expected)?;
            Ok((bytes, "webp"))
        }
        PublicDecision::ApprovedMap {
            map_path,
            source_sha256,
            output_sha256,
            ..
        } => {
            let bytes = fs::read(map_path).context("read map-25d json")?;
            let actual_src = sha256_hex(&bytes);
            if !actual_src.eq_ignore_ascii_case(source_sha256) {
                bail!("map-25d source file sha256 mismatch");
            }
            let doc = parse_and_validate_map25d(&bytes)?;
            let svg = render_map25d_public_svg(&doc)?;
            let actual = sha256_hex(&svg);
            if !actual.eq_ignore_ascii_case(output_sha256) {
                bail!(
                    "rendered map SVG sha256 ({actual}) does not match permit output_sha256 ({output_sha256})"
                );
            }
            Ok((svg, "svg"))
        }
        PublicDecision::ApprovedText {
            text_path,
            source_sha256,
            output_sha256,
            ..
        } => {
            let bytes = fs::read(text_path).context("read handout-text json")?;
            let actual_src = sha256_hex(&bytes);
            if !actual_src.eq_ignore_ascii_case(source_sha256) {
                bail!("handout-text source file sha256 mismatch");
            }
            let doc = parse_and_validate_handout_text(&bytes)?;
            let txt = render_handout_text(&doc);
            let actual = sha256_hex(&txt);
            if !actual.eq_ignore_ascii_case(output_sha256) {
                bail!(
                    "rendered handout text sha256 ({actual}) does not match permit output_sha256 ({output_sha256})"
                );
            }
            Ok((txt, "txt"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_minimal_lossless_webp() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([10, 20, 30, 255]));
        let mut cursor = std::io::Cursor::new(Vec::new());
        img.write_to(&mut cursor, image::ImageFormat::WebP).unwrap();
        cursor.into_inner()
    }

    #[test]
    fn clean_webp_validator_accepts_clean_and_rejects_metadata_or_trailing() {
        let clean = make_minimal_lossless_webp();
        assert_eq!(verify_clean_webp(&clean, Some((4, 4))).unwrap(), (4, 4));
        assert!(verify_clean_webp(&clean, Some((8, 8))).is_err());

        // Trailing bytes must fail
        let mut trailing = clean.clone();
        trailing.extend_from_slice(b"EXTRA");
        assert!(verify_clean_webp(&trailing, None).is_err());

        // Appending an EXIF chunk with updated RIFF length must fail
        let mut with_exif = clean.clone();
        with_exif.extend_from_slice(b"EXIF");
        with_exif.extend_from_slice(&4u32.to_le_bytes());
        with_exif.extend_from_slice(b"DATA");
        let new_riff = (with_exif.len() - 8) as u32;
        with_exif[4..8].copy_from_slice(&new_riff.to_le_bytes());
        assert!(verify_clean_webp(&with_exif, None).is_err());

        // Appending an XMP chunk must fail
        let mut with_xmp = clean.clone();
        with_xmp.extend_from_slice(b"XMP ");
        with_xmp.extend_from_slice(&4u32.to_le_bytes());
        with_xmp.extend_from_slice(b"<x/>");
        let new_riff = (with_xmp.len() - 8) as u32;
        with_xmp[4..8].copy_from_slice(&new_riff.to_le_bytes());
        assert!(verify_clean_webp(&with_xmp, None).is_err());
    }

    #[test]
    fn v2_handouts_registry_matches_plan_section_3_3_and_rejects_drift() {
        let dir = std::env::temp_dir().join(format!(
            "talkdnd-v2-handouts-reg-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("index")).unwrap();

        let manifest: BookManifest = serde_json::from_str(
            r#"{
              "schema_version": 2,
              "id": "demo-v2",
              "slug": "demo-v2",
              "category": "adventure",
              "title": "Demo v2",
              "asset_version": "2026.12.25-v2",
              "license": "synthetic",
              "source_pages": 10,
              "content_digest": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
              "files": {},
              "assets": [
                {
                  "id": "p0001-a1",
                  "page": 1,
                  "tier": 1,
                  "kind": "visual_prompt",
                  "path": "index/visual-prompts.json",
                  "image_ids": [],
                  "sources": [{"page": 1, "box": [0, 0, 10, 10], "legacy_id": null, "legacy_sha256": null}],
                  "player": null
                },
                {
                  "id": "p0002-m1",
                  "page": 2,
                  "tier": 2,
                  "kind": "map-25d",
                  "path": "index/maps/p0002-m1/map-25d.json",
                  "image_ids": [],
                  "sources": [{"page": 2, "box": [0, 0, 10, 10], "legacy_id": null, "legacy_sha256": null}],
                  "player": {
                    "id": "p0002-m1-player",
                    "format": "svg",
                    "renderer": "map-svg-1",
                    "input_sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                    "output_sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
                  }
                },
                {
                  "id": "p0002-t1",
                  "page": 2,
                  "tier": 3,
                  "kind": "topology",
                  "path": "index/maps/p0002-t1/map-topology.json",
                  "image_ids": ["p0002-dm"],
                  "sources": [{"page": 2, "box": [0, 0, 10, 10], "legacy_id": null, "legacy_sha256": null}],
                  "player": null
                },
                {
                  "id": "p0003-player",
                  "page": 3,
                  "tier": 3,
                  "kind": "topology",
                  "path": "index/maps/p0003-player/map-topology.json",
                  "image_ids": ["p0003-player-img"],
                  "sources": [{"page": 3, "box": [0, 0, 10, 10], "legacy_id": null, "legacy_sha256": null}],
                  "player": {
                    "id": "p0003-player",
                    "format": "webp",
                    "renderer": "webp-clean-1",
                    "image_id": "p0003-player-img",
                    "input_sha256": "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
                    "output_sha256": "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"
                  }
                }
              ],
              "images": [
                {
                  "id": "p0002-dm",
                  "asset_id": "p0002-t1",
                  "page": 2,
                  "tier": "B",
                  "kind": "map",
                  "path": "index/img/p0002-dm.webp",
                  "visibility": "dm_only",
                  "width": 64,
                  "height": 64,
                  "bytes": 100
                },
                {
                  "id": "p0003-player-img",
                  "asset_id": "p0003-player",
                  "page": 3,
                  "tier": "A",
                  "kind": "map",
                  "path": "index/img/p0003-player.webp",
                  "visibility": "player",
                  "width": 64,
                  "height": 64,
                  "bytes": 100
                }
              ]
            }"#,
        )
        .unwrap();

        let expected = expected_v2_handouts_entries(&manifest).unwrap();
        assert_eq!(expected.len(), 5);
        assert_eq!(expected[0].id, "p0001-a1");
        assert_eq!(expected[0].visibility, "dm");
        assert_eq!(expected[0].img, None);
        assert_eq!(expected[1].id, "p0002-m1");
        assert_eq!(expected[1].visibility, "dm");
        assert_eq!(expected[1].img, None);
        assert_eq!(expected[2].id, "p0002-m1-player");
        assert_eq!(expected[2].visibility, "player");
        assert_eq!(expected[2].img, None);
        assert_eq!(expected[3].id, "p0002-t1");
        assert_eq!(expected[3].visibility, "dm");
        assert_eq!(expected[3].img.as_deref(), Some("img/p0002-dm.webp"));
        assert_eq!(expected[4].id, "p0003-player");
        assert_eq!(expected[4].visibility, "player");
        assert_eq!(expected[4].img.as_deref(), Some("img/p0003-player.webp"));

        let reg = V2HandoutsRegistry {
            version: 2,
            book: "demo-v2".to_string(),
            entries: expected.clone(),
        };
        fs::write(
            dir.join("index/handouts.yaml"),
            serde_norway::to_string(&reg).unwrap(),
        )
        .unwrap();
        verify_v2_handouts_yaml(&dir, &manifest).unwrap();

        // Unknown field (free-text notes) must be rejected by deny_unknown_fields
        fs::write(
            dir.join("index/handouts.yaml"),
            "version: 2\nbook: demo-v2\nentries:\n  - id: p0001-a1\n    asset_id: p0001-a1\n    page: 1\n    kind: visual_prompt\n    visibility: dm\n    notes: secret\n",
        )
        .unwrap();
        assert!(verify_v2_handouts_yaml(&dir, &manifest).is_err());

        // Wrong book slug must be rejected
        let bad_book = V2HandoutsRegistry {
            version: 2,
            book: "other-book".to_string(),
            entries: expected,
        };
        fs::write(
            dir.join("index/handouts.yaml"),
            serde_norway::to_string(&bad_book).unwrap(),
        )
        .unwrap();
        assert!(verify_v2_handouts_yaml(&dir, &manifest).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
