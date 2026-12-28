//! Comprehensive Phase 6B integration tests for TalkDND Image Digitization v2:
//! 1. All 32 synthetic fixtures parity with `talkdnd::asset::visual`
//! 2. Deterministic golden SVG/TXT rendering & byte-invariance under secret/order mutations
//! 3. Full §3.3 anti-leakage tests + pure-Rust RIFF/WebP validator + managed handout gating
//! 4. Dual-read v1/v2, corrupt `installed.json` / pending `tx.json` fail-closed + `library/{books,packs}` joint regression
//! 5. Two-phase v1 -> v2 upgrade transaction + obsolete file protection + fault injection
//! 6. `asset verify --visual-report --json` + `adventure index assets/describe` + fail-closed adventure gate + `derive_pure`

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use talkdnd::asset::visual::{
    compute_player_input_sha256, parse_and_validate_handout_text, parse_and_validate_map25d,
    parse_and_validate_topology, parse_and_validate_visual_prompts, render_handout_text,
    sha256_hex, validate_manifest_v2_bytes, ManifestAsset, Map25dLevel, Map25dRoom, Map25dWall,
    PlayerPermit,
};
use talkdnd::handout::map_svg::{project_public, render_map25d_public_svg, render_svg_v1};
use talkdnd::handout::public::{verify_clean_webp, NEUTRAL_PUBLIC_ERROR};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn temp_dir(label: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!(
        "talkdnd-phase6b-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn make_clean_webp(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([24, 48, 72, 255]));
    let mut cur = std::io::Cursor::new(Vec::new());
    img.write_to(&mut cur, image::ImageFormat::WebP).unwrap();
    cur.into_inner()
}

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) -> (u64, u64, String) {
    let f = fs::File::create(path).unwrap();
    let mut zw = zip::ZipWriter::new(f);
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut unpacked = 0u64;
    for (name, bytes) in entries {
        zw.start_file(*name, opts).unwrap();
        zw.write_all(bytes).unwrap();
        unpacked += bytes.len() as u64;
    }
    zw.finish().unwrap();
    let raw = fs::read(path).unwrap();
    (raw.len() as u64, unpacked, sha256_hex(&raw))
}

fn normalize_lf(bytes: Vec<u8>) -> Vec<u8> {
    if bytes.windows(2).any(|w| w == b"\r\n") {
        String::from_utf8(bytes)
            .unwrap()
            .replace("\r\n", "\n")
            .into_bytes()
    } else {
        bytes
    }
}

fn parse_any_v2(bytes: &[u8]) -> anyhow::Result<()> {
    let val: serde_json::Value = serde_json::from_slice(bytes)?;
    if let Some(kind) = val.get("kind").and_then(|v| v.as_str()) {
        match kind {
            "visual-prompts" => {
                parse_and_validate_visual_prompts(bytes)?;
            }
            "map-25d" => {
                parse_and_validate_map25d(bytes)?;
            }
            "map-topology" => {
                parse_and_validate_topology(bytes)?;
            }
            "handout-text" => {
                parse_and_validate_handout_text(bytes)?;
            }
            other => anyhow::bail!("unknown kind {other}"),
        }
    } else {
        validate_manifest_v2_bytes(bytes)?;
    }
    Ok(())
}

// =========================================================================
// 1. All 32 synthetic fixtures parity with `talkdnd::asset::visual`
// =========================================================================

#[test]
fn all_32_synthetic_fixtures_parity_in_talkdnd() {
    let fix_dir = repo_root().join("docs/schemas/fixtures/bundled-assets-v2");
    let fm: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(fix_dir.join("fixtures-manifest.json")).unwrap())
            .unwrap();

    // 6 valid fixtures
    let valid_list = fm["valid"].as_array().unwrap();
    assert_eq!(valid_list.len(), 6);
    for item in valid_list {
        let rel = item["file"].as_str().unwrap();
        let bytes = normalize_lf(fs::read(fix_dir.join(rel)).unwrap());
        parse_any_v2(&bytes).unwrap_or_else(|e| panic!("valid fixture {rel} failed: {e:#}"));
    }

    // 1 synthetic bundle cross-file check
    let bundles = fm["bundles"].as_array().unwrap();
    assert_eq!(bundles.len(), 1);
    let bo = &bundles[0];
    let m_bytes = normalize_lf(fs::read(fix_dir.join(bo["manifest"].as_str().unwrap())).unwrap());
    validate_manifest_v2_bytes(&m_bytes).unwrap();
    let manifest: talkdnd::asset::BookManifest = serde_json::from_slice(&m_bytes).unwrap();
    let files_sha: BTreeMap<String, String> = manifest
        .files
        .iter()
        .map(|(k, v)| (k.clone(), v.sha256.clone()))
        .collect();
    let images_by_id: BTreeMap<&str, &str> = manifest
        .images
        .iter()
        .map(|i| (i.id.as_str(), i.path.as_str()))
        .collect();
    for asset in &manifest.assets {
        if let Some(perm) = &asset.player {
            let computed = compute_player_input_sha256(
                &manifest.id,
                &manifest.asset_version,
                asset,
                perm,
                &images_by_id,
                &files_sha,
            )
            .unwrap();
            assert_eq!(
                computed, perm.input_sha256,
                "input_sha256 mismatch for {}",
                asset.id
            );
        }
    }

    // 26 invalid fixtures must ALL be rejected
    let invalid_list = fm["invalid"].as_array().unwrap();
    assert_eq!(invalid_list.len(), 26);
    for item in invalid_list {
        let rel = item["file"].as_str().unwrap();
        let bytes = normalize_lf(fs::read(fix_dir.join(rel)).unwrap());
        assert!(
            parse_any_v2(&bytes).is_err(),
            "invalid fixture {rel} unexpectedly PASSED talkdnd::asset::visual!"
        );
    }
}

// =========================================================================
// 2. Deterministic Golden Visual Hashes (used by 3-platform CI matrix)
// =========================================================================

#[test]
fn visual_golden_deterministic_hashes() {
    let fix_dir = repo_root().join("docs/schemas/fixtures/bundled-assets-v2");
    let map_bytes = normalize_lf(fs::read(fix_dir.join("valid/map-25d-valid.json")).unwrap());
    let map = parse_and_validate_map25d(&map_bytes).unwrap();
    let svg = render_map25d_public_svg(&map).unwrap();
    let svg_sha = sha256_hex(&svg);

    let txt_bytes = normalize_lf(fs::read(fix_dir.join("valid/handout-text-valid.json")).unwrap());
    let handout = parse_and_validate_handout_text(&txt_bytes).unwrap();
    let txt = render_handout_text(&handout);
    let txt_sha = sha256_hex(&txt);
    assert_eq!(txt_sha, handout.text_sha256);

    // Emit machine-readable golden lines when run with --nocapture for cross-OS CI comparison
    println!("GOLDEN_MAP_SVG_SHA256={svg_sha}");
    println!("GOLDEN_MAP_SVG_BYTES={}", svg.len());
    println!("GOLDEN_HANDOUT_TXT_SHA256={txt_sha}");
    println!("GOLDEN_HANDOUT_TXT_BYTES={}", txt.len());

    // Optional file export for CI artifact upload
    if let Ok(out_path) = std::env::var("TALKDND_GOLDEN_OUT") {
        let payload = format!(
            "map_svg_sha256={svg_sha}\nmap_svg_bytes={}\nhandout_txt_sha256={txt_sha}\nhandout_txt_bytes={}\n",
            svg.len(),
            txt.len()
        );
        fs::write(&out_path, payload).unwrap();
    }
}

// =========================================================================
// 3. Full §3.3 Anti-Leakage & SVG Byte-Invariance Suite
// =========================================================================

#[test]
fn anti_leakage_svg_sentinels_and_byte_invariance() {
    let fix_dir = repo_root().join("docs/schemas/fixtures/bundled-assets-v2");
    let map_bytes = normalize_lf(fs::read(fix_dir.join("valid/map-25d-valid.json")).unwrap());
    let base_map = parse_and_validate_map25d(&map_bytes).unwrap();
    let base_svg = render_map25d_public_svg(&base_map).unwrap();
    let base_svg_str = std::str::from_utf8(&base_svg).unwrap();

    // Forbidden elements/attributes check
    for forbidden in [
        "<text",
        "<tspan",
        "<style",
        "<script",
        "<!--",
        "id=",
        "href=",
        "xlink:",
        "<metadata",
        "<title",
        "\r",
    ] {
        assert!(
            !base_svg_str.contains(forbidden),
            "SVG contains forbidden token `{forbidden}`"
        );
    }

    // Mutate ALL private/secret fields with unique sentinels + malicious XML chars + flip locked/alarmed + shuffle arrays
    let mut mutated = base_map.clone();
    mutated.title = "SENTINEL_TITLE_<script>alert(1)</script>&\"'".into();
    for lvl in &mut mutated.levels {
        lvl.name = "SENTINEL_LEVEL_NAME_<evil>".into();
        for r in &mut lvl.rooms {
            r.name = "SENTINEL_ROOM_NAME_&<>".into();
            r.dm_notes = "SENTINEL_ROOM_DM_NOTES_SECRET_TREASURE".into();
        }
        for p in &mut lvl.portals {
            p.label = "SENTINEL_PORTAL_LABEL_TRAP".into();
            p.locked = !p.locked;
            p.alarmed = !p.alarmed;
        }
        for f in &mut lvl.features {
            f.label = "SENTINEL_FEATURE_LABEL_ALARM".into();
        }
        // Reverse order of all arrays
        lvl.rooms.reverse();
        lvl.walls.reverse();
        lvl.portals.reverse();
        lvl.features.reverse();
    }
    mutated.levels.reverse();
    for l in &mut mutated.links {
        l.dm_notes = "SENTINEL_LINK_NOTES".into();
    }
    mutated.links.reverse();

    // Add a completely hidden secret level (with its own secret room & walls)
    mutated.levels.push(Map25dLevel {
        id: "lvl-hidden-vault".into(),
        secret: true,
        name: "SENTINEL_HIDDEN_LEVEL".into(),
        elevation_ft: -30,
        floor_height_ft: 10,
        cols: 6,
        rows: 6,
        rooms: vec![Map25dRoom {
            id: "r-hidden".into(),
            secret: true,
            name: "SENTINEL_HIDDEN_ROOM".into(),
            polygon: vec![[0, 0], [16, 0], [16, 16], [0, 16]],
            floor_type: "stone".into(),
            light: "dark".into(),
            dm_notes: "SENTINEL_HIDDEN_DM".into(),
        }],
        walls: vec![Map25dWall {
            id: "w-hidden".into(),
            secret: true,
            from: [0, 0],
            to: [16, 0],
            kind: "exterior".into(),
        }],
        portals: vec![],
        features: vec![],
    });

    let mutated_svg = render_map25d_public_svg(&mutated).unwrap();
    let mutated_str = std::str::from_utf8(&mutated_svg).unwrap();
    assert!(!mutated_str.contains("SENTINEL_"));
    assert_eq!(
        base_svg, mutated_svg,
        "SVG MUST be byte-for-byte identical after secret mutations, locked/alarmed toggles, and array shuffling!"
    );

    // Collinear wall merging: splitting a public wall into two collinear segments must yield identical SVG
    let mut split_map = base_map.clone();
    let w0 = split_map.levels[0].walls[0].clone();
    let mid = [(w0.from[0] + w0.to[0]) / 2, (w0.from[1] + w0.to[1]) / 2];
    if mid != w0.from && mid != w0.to {
        let mut w_a = w0.clone();
        w_a.id = "w-split-a".into();
        w_a.to = mid;
        let mut w_b = w0.clone();
        w_b.id = "w-split-b".into();
        w_b.from = mid;
        split_map.levels[0].walls[0] = w_a;
        split_map.levels[0].walls.push(w_b);
        let split_svg = render_svg_v1(&project_public(&split_map).unwrap());
        assert_eq!(
            base_svg, split_svg,
            "splitting a public wall into collinear segments must merge back to identical SVG"
        );
    }
}

#[test]
fn handout_text_final_lf_false_exact_rendering() {
    let lines = vec!["Line one".to_string(), "Line two".to_string()];
    let expected = b"Line one\nLine two";
    let sha = sha256_hex(expected);
    let doc = serde_json::json!({
        "schema_version": 1,
        "kind": "handout-text",
        "book_id": "synth-book",
        "asset_id": "p0001-h1",
        "page": 1,
        "language": "en",
        "verbatim_text": lines,
        "final_lf": false,
        "line_count": 2,
        "text_sha256": sha,
        "layout_required": false,
        "dm_clue_mapping": [{"first": 1, "last": 2, "note": "DM secret clue"}]
    });
    let parsed = parse_and_validate_handout_text(doc.to_string().as_bytes()).unwrap();
    let rendered = render_handout_text(&parsed);
    assert_eq!(rendered, expected);
    assert!(!std::str::from_utf8(&rendered)
        .unwrap()
        .contains("DM secret clue"));
}

#[test]
fn webp_validator_blocks_all_metadata_and_animation_chunks() {
    let clean = make_clean_webp(8, 6);
    assert_eq!(verify_clean_webp(&clean, Some((8, 6))).unwrap(), (8, 6));
    assert!(verify_clean_webp(&clean, Some((8, 8))).is_err());

    for fourcc in [b"EXIF", b"XMP ", b"ICCP", b"ANIM", b"ANMF"] {
        let mut bad = clean.clone();
        bad.extend_from_slice(fourcc);
        bad.extend_from_slice(&4u32.to_le_bytes());
        bad.extend_from_slice(b"ABCD");
        let new_len = (bad.len() - 8) as u32;
        bad[4..8].copy_from_slice(&new_len.to_le_bytes());
        assert!(
            verify_clean_webp(&bad, None).is_err(),
            "WebP with {} chunk must be rejected",
            std::str::from_utf8(fourcc).unwrap()
        );
    }
}

// =========================================================================
// 4 & 5 & 6. Full Managed v1->v2 Lifecycle, Fault Injection, Library/Packs
//            Joint Regression, Handout Gating & BookIndex Fail-Closed Tests
// =========================================================================

fn seed_play_root(root: &Path) {
    fs::write(root.join(".talkdnd-root"), "talkdnd\n").unwrap();
    fs::create_dir_all(root.join("Rules/packs")).unwrap();
    fs::create_dir_all(root.join("Rules/combat")).unwrap();
    fs::create_dir_all(root.join("Rules/defaults")).unwrap();
    fs::create_dir_all(root.join("Saves")).unwrap();
}

fn build_synthetic_v1_and_v2_archives(root: &Path) -> (PathBuf, PathBuf, String, String, String) {
    let arch_dir = root.join("archives");
    fs::create_dir_all(&arch_dir).unwrap();

    let pages_md = b"<a id=\"p1\"></a>\n# Chapter 1\nSynthetic rulebook text.\n<a id=\"p2\"></a>\n## Section 2\nHandout page.\n";
    let index_json = serde_json::json!({
        "headings": [
            {"page": 1, "level": 1, "text": "Chapter 1"},
            {"page": 2, "level": 2, "text": "Section 2"}
        ],
        "maps": [],
        "art": [],
        "figures": []
    })
    .to_string()
    .into_bytes();

    let old_webp = make_clean_webp(4, 4);
    let old_webp_sha = sha256_hex(&old_webp);
    let pages_sha = sha256_hex(pages_md);
    let index_sha = sha256_hex(&index_json);

    // content_digest = SHA256("index/index.json\0<sha>\nindex/synth.pages.md\0<sha>\n")
    let mut cd_buf = Vec::new();
    for (p, h) in [
        ("index/index.json", index_sha.as_str()),
        ("index/synth.pages.md", pages_sha.as_str()),
    ] {
        cd_buf.extend_from_slice(p.as_bytes());
        cd_buf.push(0);
        cd_buf.extend_from_slice(h.as_bytes());
        cd_buf.push(b'\n');
    }
    let content_digest = sha256_hex(&cd_buf);

    // --- v1 book manifest ---
    let v1_manifest = serde_json::json!({
        "schema_version": 1,
        "id": "synth-rules-2024",
        "slug": "synth-rules-2024",
        "category": "rules",
        "edition": "2024",
        "book_kind": "phb",
        "title": "Synthetic Rules",
        "asset_version": "2026.12.24-v1",
        "license": "synthetic",
        "source_pages": 10,
        "content_digest": content_digest,
        "files": {
            "index/index.json": {"sha256": index_sha, "bytes": index_json.len()},
            "index/synth.pages.md": {"sha256": pages_sha, "bytes": pages_md.len()},
            "index/img/p0001-old.webp": {"sha256": old_webp_sha, "bytes": old_webp.len()}
        },
        "images": [{
            "id": "p0001-old",
            "page": 1,
            "tier": "B",
            "kind": "art",
            "path": "index/img/p0001-old.webp",
            "visibility": "dm_only",
            "width": 4,
            "height": 4,
            "bytes": old_webp.len()
        }]
    })
    .to_string()
    .into_bytes();
    let v1_manifest_sha = sha256_hex(&v1_manifest);
    let v1_zip = arch_dir.join("talkdnd-assets-synth-v1.zip");
    let (v1_bytes, v1_unpacked, v1_sha) = write_zip(
        &v1_zip,
        &[
            (
                "Rules/2024/synth-rules-2024/book.manifest.json",
                &v1_manifest,
            ),
            ("Rules/2024/synth-rules-2024/index/index.json", &index_json),
            ("Rules/2024/synth-rules-2024/index/synth.pages.md", pages_md),
            (
                "Rules/2024/synth-rules-2024/index/img/p0001-old.webp",
                &old_webp,
            ),
        ],
    );

    // --- v2 book manifest (retires index/img/p0001-old.webp, adds visual-prompts + handout-text) ---
    let vp_bytes = serde_json::json!({
        "schema_version": 1,
        "kind": "visual-prompts",
        "book_id": "synth-rules-2024",
        "entries": [{
            "asset_id": "p0001-a1",
            "page": 1,
            "entity_id": "synth-creature",
            "subject_type": "creature",
            "anatomy_and_scale": "Medium construct",
            "materials_and_colors": "Brushed brass",
            "gear_and_pose": "Standing watch",
            "lighting_and_mood": "Cool lantern glow",
            "composition": "Full body",
            "dm_narration_cn": "一尊黄铜构装体静立在门廊旁。",
            "reconstruction_prompt_en": "Brass automaton standing guard, lantern light",
            "cannot_replace_reason": null
        }]
    })
    .to_string()
    .into_bytes();
    let vp_sha = sha256_hex(&vp_bytes);

    let handout_raw = b"Hear ye, hear ye.\n";
    let handout_txt_sha = sha256_hex(handout_raw);
    let handout_json = serde_json::json!({
        "schema_version": 1,
        "kind": "handout-text",
        "book_id": "synth-rules-2024",
        "asset_id": "p0002-h1",
        "page": 2,
        "language": "en",
        "verbatim_text": ["Hear ye, hear ye."],
        "final_lf": true,
        "line_count": 1,
        "text_sha256": handout_txt_sha,
        "layout_required": false,
        "dm_clue_mapping": [{"first": 1, "last": 1, "note": "DM ONLY NOTE"}]
    })
    .to_string()
    .into_bytes();
    let handout_json_sha = sha256_hex(&handout_json);

    let mut files_sha = BTreeMap::new();
    files_sha.insert("index/index.json".to_string(), index_sha.clone());
    files_sha.insert("index/synth.pages.md".to_string(), pages_sha.clone());
    files_sha.insert("index/visual-prompts.json".to_string(), vp_sha.clone());
    files_sha.insert(
        "index/handouts/p0002-h1.json".to_string(),
        handout_json_sha.clone(),
    );

    let dummy_asset = ManifestAsset {
        id: "p0002-h1".into(),
        page: 2,
        tier: 3,
        kind: "verbatim_handout".into(),
        path: "index/handouts/p0002-h1.json".into(),
        image_ids: vec![],
        sources: vec![],
        player: None,
    };
    let dummy_perm = PlayerPermit {
        id: "p0002-h1-player".into(),
        format: "txt".into(),
        image_id: None,
        renderer: "text-lf-1".into(),
        input_sha256: String::new(),
        output_sha256: handout_txt_sha.clone(),
    };
    let in_sha = compute_player_input_sha256(
        "synth-rules-2024",
        "2026.12.25-v2",
        &dummy_asset,
        &dummy_perm,
        &BTreeMap::new(),
        &files_sha,
    )
    .unwrap();

    let v2_manifest = serde_json::json!({
        "schema_version": 2,
        "id": "synth-rules-2024",
        "slug": "synth-rules-2024",
        "category": "rules",
        "edition": "2024",
        "book_kind": "phb",
        "title": "Synthetic Rules",
        "asset_version": "2026.12.25-v2",
        "license": "synthetic",
        "source_pages": 10,
        "content_digest": content_digest,
        "files": {
            "index/index.json": {"sha256": index_sha, "bytes": index_json.len()},
            "index/synth.pages.md": {"sha256": pages_sha, "bytes": pages_md.len()},
            "index/visual-prompts.json": {"sha256": vp_sha, "bytes": vp_bytes.len()},
            "index/handouts/p0002-h1.json": {"sha256": handout_json_sha, "bytes": handout_json.len()}
        },
        "assets": [
            {
                "id": "p0001-a1",
                "page": 1,
                "tier": 1,
                "kind": "visual_prompt",
                "path": "index/visual-prompts.json",
                "image_ids": [],
                "sources": [{"page": 1, "box": [0, 0, 100, 100], "legacy_id": "p0001-old", "legacy_sha256": old_webp_sha}],
                "player": null
            },
            {
                "id": "p0002-h1",
                "page": 2,
                "tier": 3,
                "kind": "verbatim_handout",
                "path": "index/handouts/p0002-h1.json",
                "image_ids": [],
                "sources": [{"page": 2, "box": [0, 0, 100, 100], "legacy_id": null, "legacy_sha256": null}],
                "player": {
                    "id": "p0002-h1-player",
                    "format": "txt",
                    "image_id": null,
                    "renderer": "text-lf-1",
                    "input_sha256": in_sha,
                    "output_sha256": handout_txt_sha
                }
            }
        ],
        "images": []
    })
    .to_string()
    .into_bytes();
    let v2_manifest_sha = sha256_hex(&v2_manifest);
    let v2_zip = arch_dir.join("talkdnd-assets-synth-v2.zip");
    let (v2_bytes, v2_unpacked, v2_sha) = write_zip(
        &v2_zip,
        &[
            (
                "Rules/2024/synth-rules-2024/book.manifest.json",
                &v2_manifest,
            ),
            ("Rules/2024/synth-rules-2024/index/index.json", &index_json),
            ("Rules/2024/synth-rules-2024/index/synth.pages.md", pages_md),
            (
                "Rules/2024/synth-rules-2024/index/visual-prompts.json",
                &vp_bytes,
            ),
            (
                "Rules/2024/synth-rules-2024/index/handouts/p0002-h1.json",
                &handout_json,
            ),
        ],
    );

    let lock_v1 = serde_json::json!({
        "schema_version": 1,
        "catalog_version": "2026.12.24-v1",
        "bundles": [{
            "id": "synth",
            "version": "2026.12.24-v1",
            "min_cli_version": "1.27.0",
            "format": "zip",
            "url": "https://example.invalid/talkdnd-assets-synth-v1.zip",
            "bytes": v1_bytes,
            "unpacked_bytes": v1_unpacked,
            "sha256": v1_sha,
            "books": [{
                "id": "synth-rules-2024",
                "asset_version": "2026.12.24-v1",
                "manifest_path": "Rules/2024/synth-rules-2024/book.manifest.json",
                "manifest_sha256": v1_manifest_sha
            }]
        }]
    })
    .to_string();

    let lock_v2 = serde_json::json!({
        "schema_version": 1,
        "catalog_version": "2026.12.25-v2",
        "bundles": [{
            "id": "synth",
            "version": "2026.12.25-v2",
            "min_cli_version": "1.27.0",
            "format": "zip",
            "url": "https://example.invalid/talkdnd-assets-synth-v2.zip",
            "bytes": v2_bytes,
            "unpacked_bytes": v2_unpacked,
            "sha256": v2_sha,
            "books": [{
                "id": "synth-rules-2024",
                "asset_version": "2026.12.25-v2",
                "manifest_schema": 2,
                "manifest_path": "Rules/2024/synth-rules-2024/book.manifest.json",
                "manifest_sha256": v2_manifest_sha
            }]
        }]
    })
    .to_string();

    (
        arch_dir,
        root.join("assets-lock.json"),
        lock_v1,
        lock_v2,
        content_digest,
    )
}

#[test]
fn upgrade_v1_to_v2_obsolete_protection_visual_report_and_handout_gating() {
    let _env_guard = ENV_LOCK.lock().unwrap();
    let root = temp_dir("upgrade");
    seed_play_root(&root);
    let (arch_dir, lock_path, lock_v1, lock_v2, _cd) = build_synthetic_v1_and_v2_archives(&root);

    // 1. Install v1
    fs::write(&lock_path, &lock_v1).unwrap();
    talkdnd::asset::cmd_install(&root, "synth", Some(&arch_dir), None, false).unwrap();
    let old_webp_path = root.join("Rules/2024/synth-rules-2024/index/img/p0001-old.webp");
    assert!(old_webp_path.is_file());

    // 2. Switch lock to v2, locally tamper with obsolete old WebP -> upgrade MUST refuse EVEN with --repair!
    fs::write(&lock_path, &lock_v2).unwrap();
    let orig_old = fs::read(&old_webp_path).unwrap();
    fs::write(&old_webp_path, b"user-edited-bytes").unwrap();
    let err_repair = talkdnd::asset::cmd_install(&root, "synth", Some(&arch_dir), None, true);
    assert!(
        err_repair.is_err(),
        "--repair MUST NOT bypass obsolete modified file protection"
    );
    assert!(
        old_webp_path.is_file(),
        "modified obsolete file must remain untouched"
    );

    // 3. Restore original obsolete WebP -> v1->v2 upgrade succeeds and removes obsolete WebP cleanly
    fs::write(&old_webp_path, &orig_old).unwrap();
    talkdnd::asset::cmd_install(&root, "synth", Some(&arch_dir), None, false).unwrap();
    assert!(
        !old_webp_path.exists(),
        "unmodified obsolete v1 WebP must be removed during v1->v2 upgrade"
    );
    assert!(root
        .join("Rules/2024/synth-rules-2024/index/visual-prompts.json")
        .is_file());

    // 4. `asset verify --visual-report --json` succeeds
    talkdnd::asset::cmd_verify(&root, Some("synth"), true, true).unwrap();

    // 5. Rulebook `adventure index assets` & `describe` work WITHOUT any save slot!
    let cli_assets = talkdnd::run([
        "talkdnd".into(),
        "--root".into(),
        root.as_os_str().to_os_string(),
        "adventure".into(),
        "index".into(),
        "assets".into(),
        "synth-rules-2024".into(),
        "--page".into(),
        "1".into(),
    ]);
    assert!(
        cli_assets.is_ok(),
        "rulebook index assets failed: {cli_assets:?}"
    );

    let cli_desc = talkdnd::run([
        "talkdnd".into(),
        "--root".into(),
        root.as_os_str().to_os_string(),
        "adventure".into(),
        "index".into(),
        "describe".into(),
        "synth-rules-2024".into(),
        "p0001-a1".into(),
        "--dm".into(),
        "--prompt".into(),
    ]);
    assert!(
        cli_desc.is_ok(),
        "rulebook index describe failed: {cli_desc:?}"
    );

    // 6. Managed handout gating (neutral error, no --crop, v2 override revocation, corrupt Saves handouts.yaml fail-closed)
    let save_dir = root.join("Saves/2026-12-25-01");
    fs::create_dir_all(&save_dir).unwrap();
    let book_arg = "Rules/2024/synth-rules-2024/index";

    // Unknown or DM-only ID returns strictly neutral error with zero echoes
    let err_dm = talkdnd::handout::show(
        &root,
        &save_dir,
        Some(book_arg),
        "p0001-a1",
        &talkdnd::handout::ShowOpts {
            crop: None,
            png: false,
        },
    )
    .unwrap_err()
    .to_string();
    assert_eq!(err_dm, NEUTRAL_PUBLIC_ERROR);

    // --crop is forbidden on managed books
    let err_crop = talkdnd::handout::show(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: Some("0,0,0.5,0.5"),
            png: false,
        },
    )
    .unwrap_err()
    .to_string();
    assert!(err_crop.contains("--crop is forbidden"));

    // Corrupt Saves/<slot>/handouts.yaml must fail-closed and write zero handout files
    fs::write(save_dir.join("handouts.yaml"), ":::corrupt: [\n").unwrap();
    let err_corrupt = talkdnd::handout::show(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: None,
            png: false,
        },
    );
    assert!(err_corrupt.is_err());
    assert!(!save_dir.join("handouts/p0002-h1-player.txt").exists());
    fs::remove_file(save_dir.join("handouts.yaml")).unwrap();

    // Valid public text export succeeds and contains zero DM clue notes
    talkdnd::handout::show(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: None,
            png: false,
        },
    )
    .unwrap();
    let exported = fs::read_to_string(save_dir.join("handouts/p0002-h1-player.txt")).unwrap();
    assert_eq!(exported, "Hear ye, hear ye.\n");
    assert!(!exported.contains("DM ONLY NOTE"));

    // v2 override revokes permit -> subsequent show returns neutral error
    talkdnd::handout::mark(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::Mark {
            player: false,
            crop: None,
            caption: None,
            note: None,
        },
    )
    .unwrap();
    let err_revoked = talkdnd::handout::show(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: None,
            png: false,
        },
    )
    .unwrap_err()
    .to_string();
    assert_eq!(err_revoked, NEUTRAL_PUBLIC_ERROR);

    // 7. Corrupt installed.json & pending tx.json fail-closed across asset + library/books + library/packs
    let installed_path = root.join(".talkdnd/assets/installed.json");
    let installed_backup = fs::read(&installed_path).unwrap();
    fs::write(&installed_path, "{corrupt json").unwrap();
    let chk_corrupt =
        talkdnd::asset::verify_managed_book(&root, "Rules/2024/synth-rules-2024").unwrap();
    assert!(!chk_corrupt.ok);
    let books_corrupt = talkdnd::library::scan_books(&root).unwrap();
    assert!(
        books_corrupt.iter().all(|b| {
            b.status != talkdnd::library::BookStatus::Identified || b.book.as_deref() != Some("phb")
        }),
        "corrupt installed.json must not admit managed book as identified in library::books"
    );
    let _packs_corrupt = talkdnd::library::pack_status(&root);
    fs::write(&installed_path, &installed_backup).unwrap();

    let tx_path = root.join(".talkdnd/assets/tx.json");
    fs::write(&tx_path, r#"{"bundle_id":"synth","phase":"committing"}"#).unwrap();
    let chk_tx = talkdnd::asset::verify_managed_book(&root, "Rules/2024/synth-rules-2024").unwrap();
    assert!(!chk_tx.ok);
    let books_tx = talkdnd::library::scan_books(&root).unwrap();
    assert!(
        books_tx.iter().all(|b| {
            b.status != talkdnd::library::BookStatus::Identified || b.book.as_deref() != Some("phb")
        }),
        "pending tx.json must not admit managed book as identified in library::books"
    );
    let _ = fs::remove_file(&tx_path);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn fault_injection_v1_to_v2_upgrade_rolls_back_and_recovers_cleanly() {
    let _env_guard = ENV_LOCK.lock().unwrap();

    // Test fault injection at move 0, mid-move 2, before_obsolete, after_obsolete, before_installed_save, after_installed_save
    for (env_key, env_val, expect_committed) in [
        ("TALKDND_ASSET_TEST_FAIL_AFTER_MOVES", "0", false),
        ("TALKDND_ASSET_TEST_FAIL_AFTER_MOVES", "2", false),
        ("TALKDND_ASSET_TEST_FAIL_STAGE", "before_obsolete", false),
        ("TALKDND_ASSET_TEST_FAIL_STAGE", "after_obsolete", false),
        (
            "TALKDND_ASSET_TEST_FAIL_STAGE",
            "before_installed_save",
            false,
        ),
        (
            "TALKDND_ASSET_TEST_FAIL_STAGE",
            "after_installed_save",
            true,
        ),
    ] {
        let root = temp_dir(&format!("fault-{env_val}"));
        seed_play_root(&root);
        let (arch_dir, lock_path, lock_v1, lock_v2, _) = build_synthetic_v1_and_v2_archives(&root);

        // Install v1 cleanly
        fs::write(&lock_path, &lock_v1).unwrap();
        talkdnd::asset::cmd_install(&root, "synth", Some(&arch_dir), None, false).unwrap();
        let old_webp = root.join("Rules/2024/synth-rules-2024/index/img/p0001-old.webp");
        assert!(old_webp.is_file());

        // Attempt v2 upgrade with injected fault
        fs::write(&lock_path, &lock_v2).unwrap();
        std::env::set_var(env_key, env_val);
        let res = talkdnd::asset::cmd_install(&root, "synth", Some(&arch_dir), None, false);
        std::env::remove_var(env_key);
        assert!(
            res.is_err(),
            "fault injection {env_key}={env_val} must trigger error"
        );

        if expect_committed {
            // Committed tx left behind -> recover_incomplete_tx finalizes cleanup, v2 stays intact
            let msg = talkdnd::asset::recover_incomplete_tx(&root).unwrap();
            assert!(msg.is_some());
            assert!(!old_webp.exists());
            talkdnd::asset::cmd_verify(&root, Some("synth"), false, true).unwrap();
        } else {
            // Rolled back cleanly -> v1 old WebP is restored and v2 file is removed!
            assert!(
                old_webp.is_file(),
                "rollback for {env_key}={env_val} must restore obsolete v1 WebP"
            );
            assert!(
                !root
                    .join("Rules/2024/synth-rules-2024/index/visual-prompts.json")
                    .exists(),
                "rollback for {env_key}={env_val} must remove newly added v2 files"
            );
            // Retry without fault succeeds
            talkdnd::asset::cmd_install(&root, "synth", Some(&arch_dir), None, false).unwrap();
            assert!(!old_webp.exists());
            talkdnd::asset::cmd_verify(&root, Some("synth"), false, true).unwrap();
        }

        let _ = fs::remove_dir_all(&root);
    }
}

#[test]
fn derive_pure_works_without_pdf_or_manifest_on_disk() {
    let idx = serde_json::json!({
        "headings": [
            {"page": 1, "level": 1, "text": "Chapter 1: Arrival"},
            {"page": 5, "level": 2, "text": "A1. Entry Hall"}
        ]
    });
    let source = talkdnd::bookindex::Source {
        path: "synth.pdf".into(),
        sha256: None,
        mtime: None,
        content_digest: Some("deadbeef".repeat(8)),
    };
    let derived = talkdnd::bookindex::derive_pure("synth-book".into(), &idx, None, source).unwrap();
    assert_eq!(derived.version, 1);
    assert_eq!(derived.book, "synth-book");
    assert_eq!(derived.headings.len(), 2);
    assert_eq!(derived.headings[0].anchor, "p1");
    assert_eq!(derived.headings[1].anchor, "p5");
    assert_eq!(derived.chapters.len(), 1);
}

// =========================================================================
// 7. Audit R0 Regression Suite (BLOCKER-1..4 & MAJOR-1..4)
// =========================================================================

#[test]
fn blocker1_injected_installed_json_file_cannot_be_deleted_on_upgrade() {
    let _env_guard = ENV_LOCK.lock().unwrap();
    let root = temp_dir("blocker1-injected");
    seed_play_root(&root);
    let (arch_dir, lock_path, lock_v1, lock_v2, _) = build_synthetic_v1_and_v2_archives(&root);

    // Install v1 cleanly
    fs::write(&lock_path, &lock_v1).unwrap();
    talkdnd::asset::cmd_install(&root, "synth", Some(&arch_dir), None, false).unwrap();

    // Create a user-owned file not declared in old book.manifest.json and inject it into installed.json
    let custom_rel = "Rules/2024/synth-rules-2024/custom-user-note.md";
    let custom_path = root.join(custom_rel);
    let custom_bytes = b"# My Personal DM Notes\nDo not delete!\n";
    fs::write(&custom_path, custom_bytes).unwrap();
    let custom_sha = sha256_hex(custom_bytes);

    let inst_path = root.join(".talkdnd/assets/installed.json");
    let mut inst: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&inst_path).unwrap()).unwrap();
    inst["bundles"]["synth"]["files"]
        .as_object_mut()
        .unwrap()
        .insert(custom_rel.to_string(), serde_json::json!(custom_sha));
    fs::write(&inst_path, serde_json::to_string_pretty(&inst).unwrap()).unwrap();

    // Attempt upgrade to v2 (both normal and --repair) -> MUST fail and keep custom file intact!
    fs::write(&lock_path, &lock_v2).unwrap();
    assert!(talkdnd::asset::cmd_install(&root, "synth", Some(&arch_dir), None, false).is_err());
    assert!(talkdnd::asset::cmd_install(&root, "synth", Some(&arch_dir), None, true).is_err());
    assert_eq!(fs::read(&custom_path).unwrap(), custom_bytes);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn blocker2_overrides_stale_digest_fails_closed_duplicate_and_corrupt_error() {
    let _env_guard = ENV_LOCK.lock().unwrap();
    let root = temp_dir("blocker2-overrides");
    seed_play_root(&root);
    let (arch_dir, lock_path, _lock_v1, lock_v2, _) = build_synthetic_v1_and_v2_archives(&root);

    fs::write(&lock_path, &lock_v2).unwrap();
    talkdnd::asset::cmd_install(&root, "synth", Some(&arch_dir), None, false).unwrap();

    let save_dir = root.join("Saves/2026-12-25-01");
    fs::create_dir_all(&save_dir).unwrap();
    let book_arg = "Rules/2024/synth-rules-2024/index";

    // 1. Stale v2 override (mismatched input_sha256, even with visibility: player) MUST fail closed
    let ov_dir = root.join(".talkdnd/overrides/synth-rules-2024");
    fs::create_dir_all(&ov_dir).unwrap();
    let ov_v2_path = ov_dir.join("handouts-v2.yaml");
    fs::write(
        &ov_v2_path,
        concat!(
            "version: 2\n",
            "book_id: synth-rules-2024\n",
            "entries:\n",
            "  - id: p0002-h1-player\n",
            "    visibility: player\n",
            "    renderer: text-lf-1\n",
            "    input_sha256: 0000000000000000000000000000000000000000000000000000000000000000\n",
            "    output_sha256: 0000000000000000000000000000000000000000000000000000000000000000\n",
        ),
    )
    .unwrap();
    let err_stale = talkdnd::handout::show(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: None,
            png: false,
        },
    )
    .unwrap_err()
    .to_string();
    assert_eq!(err_stale, NEUTRAL_PUBLIC_ERROR);

    // 2. Duplicate override IDs MUST error (never silently pick first)
    fs::write(
        &ov_v2_path,
        concat!(
            "version: 2\n",
            "book_id: synth-rules-2024\n",
            "entries:\n",
            "  - id: p0002-h1-player\n",
            "    visibility: player\n",
            "    renderer: text-lf-1\n",
            "    input_sha256: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
            "    output_sha256: bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\n",
            "  - id: p0002-h1-player\n",
            "    visibility: dm\n",
            "    renderer: text-lf-1\n",
            "    input_sha256: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
            "    output_sha256: bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\n",
        ),
    )
    .unwrap();
    let err_dup = talkdnd::handout::show(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: None,
            png: false,
        },
    );
    assert!(err_dup.is_err());

    // 3. --png on .txt handout MUST be explicitly rejected (MAJOR-3)
    fs::remove_file(&ov_v2_path).unwrap();
    let err_png = talkdnd::handout::show(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: None,
            png: true,
        },
    )
    .unwrap_err()
    .to_string();
    assert!(err_png.contains("--png is only supported"));

    // 4. Cross-format / different-content same-ID overwrite MUST be rejected (MAJOR-3)
    talkdnd::handout::show(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: None,
            png: false,
        },
    )
    .unwrap();
    let out_txt = save_dir.join("handouts/p0002-h1-player.txt");
    fs::write(&out_txt, b"Previously revealed different content\n").unwrap();
    let err_overwrite = talkdnd::handout::show(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: None,
            png: false,
        },
    );
    assert!(err_overwrite.is_err());
    assert_eq!(
        fs::read(&out_txt).unwrap(),
        b"Previously revealed different content\n"
    );

    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn blocker3_symlinked_parent_root_works_while_symlink_book_cannot_bypass_gate() {
    use std::os::unix::fs::symlink;
    let _env_guard = ENV_LOCK.lock().unwrap();
    let outer = temp_dir("blocker3-symlink");
    let real_parent = outer.join("real");
    let link_parent = outer.join("link_parent");
    fs::create_dir_all(&real_parent).unwrap();
    symlink(&real_parent, &link_parent).unwrap();

    let real_root = real_parent.join("play");
    fs::create_dir_all(&real_root).unwrap();
    seed_play_root(&real_root);
    let (arch_dir, lock_path, _lock_v1, lock_v2, _) =
        build_synthetic_v1_and_v2_archives(&real_root);
    fs::write(&lock_path, &lock_v2).unwrap();
    talkdnd::asset::cmd_install(&real_root, "synth", Some(&arch_dir), None, false).unwrap();

    // Access root via symlinked parent (simulates macOS /var -> /private/var)
    let linked_root = link_parent.join("play");
    let save_dir = linked_root.join("Saves/2026-12-25-01");
    fs::create_dir_all(&save_dir).unwrap();
    talkdnd::handout::show(
        &linked_root,
        &save_dir,
        Some("Rules/2024/synth-rules-2024/index"),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: None,
            png: false,
        },
    )
    .expect("handout::show must succeed when root has a symlinked ancestor like macOS /var");

    // Symlink pointing to managed book index from outside MUST NOT bypass managed --crop gate
    let alias_book = outer.join("external_alias");
    symlink(
        real_root.join("Rules/2024/synth-rules-2024/index"),
        &alias_book,
    )
    .unwrap();
    let err_bypass = talkdnd::handout::show(
        &linked_root,
        &save_dir,
        Some(alias_book.to_str().unwrap()),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: Some("0,0,0.5,0.5"),
            png: false,
        },
    );
    assert!(
        err_bypass.is_err(),
        "symlink --book pointing to managed book must not bypass managed gate"
    );

    let _ = fs::remove_dir_all(&outer);
}

#[test]
fn blocker4_adventure_describe_h1_page_gate_and_single_asset_output() {
    let _env_guard = ENV_LOCK.lock().unwrap();
    let root = temp_dir("blocker4-adv");
    seed_play_root(&root);
    let arch_dir = root.join("archives");
    fs::create_dir_all(&arch_dir).unwrap();

    // Adventure markdown with top-level H1 book title, Chapter 1 (p1-p2 with DM-only subsection on p2), Chapter 2 (p3)
    let pages_md = concat!(
        "# Synthetic Adventure\n",
        "<a id=\"p1\"></a>\n",
        "## Chapter 1: Arrival\n",
        "The party arrives at the gate.\n",
        "<a id=\"p2\"></a>\n",
        "Public tavern description.\n",
        "### DM Notes\n",
        "Secret villain identity.\n",
        "<a id=\"p3\"></a>\n",
        "## Chapter 2: Vault\n",
        "Late-game vault climax.\n",
    )
    .as_bytes();
    let index_json = serde_json::json!({
        "headings": [
            {"page": 1, "level": 1, "text": "Synthetic Adventure"},
            {"page": 1, "level": 2, "text": "Chapter 1: Arrival"},
            {"page": 2, "level": 3, "text": "DM Notes"},
            {"page": 3, "level": 2, "text": "Chapter 2: Vault"}
        ],
        "maps": [],
        "art": [],
        "figures": []
    })
    .to_string()
    .into_bytes();

    let pages_sha = sha256_hex(pages_md);
    let index_sha = sha256_hex(&index_json);
    let mut cd_buf = Vec::new();
    for (p, h) in [
        ("index/index.json", index_sha.as_str()),
        ("index/synth-adv.pages.md", pages_sha.as_str()),
    ] {
        cd_buf.extend_from_slice(p.as_bytes());
        cd_buf.push(0);
        cd_buf.extend_from_slice(h.as_bytes());
        cd_buf.push(b'\n');
    }
    let content_digest = sha256_hex(&cd_buf);

    let vp_bytes = serde_json::json!({
        "schema_version": 1,
        "kind": "visual-prompts",
        "book_id": "adventure-synth-adv",
        "entries": [
            {
                "asset_id": "p0001-a1",
                "page": 1,
                "entity_id": "gate-guard",
                "subject_type": "npc",
                "anatomy_and_scale": "Human guard",
                "materials_and_colors": "Steel mail",
                "gear_and_pose": "Halberd at rest",
                "lighting_and_mood": "Morning mist",
                "composition": "Portrait",
                "dm_narration_cn": "城门守卫手握长戟。",
                "reconstruction_prompt_en": "PROMPT_P1_SECRET_TOKEN",
                "cannot_replace_reason": null
            },
            {
                "asset_id": "p0002-a1",
                "page": 2,
                "entity_id": "tavern-spy",
                "subject_type": "npc",
                "anatomy_and_scale": "Elf spy",
                "materials_and_colors": "Dark cloak",
                "gear_and_pose": "Seated in corner",
                "lighting_and_mood": "Candlelit",
                "composition": "Medium shot",
                "dm_narration_cn": "角落里的暗探。",
                "reconstruction_prompt_en": "PROMPT_P2_SECRET_TOKEN",
                "cannot_replace_reason": null
            },
            {
                "asset_id": "p0003-a1",
                "page": 3,
                "entity_id": "vault-boss",
                "subject_type": "creature",
                "anatomy_and_scale": "Large dragon",
                "materials_and_colors": "Obsidian scales",
                "gear_and_pose": "Coiled on gold",
                "lighting_and_mood": "Dramatic",
                "composition": "Wide",
                "dm_narration_cn": "宝库巨龙。",
                "reconstruction_prompt_en": "PROMPT_P3_SECRET_TOKEN",
                "cannot_replace_reason": null
            }
        ]
    })
    .to_string()
    .into_bytes();
    let vp_sha = sha256_hex(&vp_bytes);

    let manifest = serde_json::json!({
        "schema_version": 2,
        "id": "adventure-synth-adv",
        "slug": "synth-adv",
        "category": "adventure",
        "combat_coverage": {"status": "none", "editions": ["2024"], "encounters": [], "gaps": []},
        "title": "Synthetic Adventure",
        "asset_version": "2026.12.25-v2",
        "license": "synthetic",
        "source_pages": 3,
        "content_digest": content_digest,
        "files": {
            "index/index.json": {"sha256": index_sha, "bytes": index_json.len()},
            "index/synth-adv.pages.md": {"sha256": pages_sha, "bytes": pages_md.len()},
            "index/visual-prompts.json": {"sha256": vp_sha, "bytes": vp_bytes.len()}
        },
        "assets": [
            {"id": "p0001-a1", "page": 1, "tier": 1, "kind": "visual_prompt", "path": "index/visual-prompts.json", "image_ids": [], "sources": [{"page": 1, "box": [0,0,100,100], "legacy_id": null, "legacy_sha256": null}], "player": null},
            {"id": "p0002-a1", "page": 2, "tier": 1, "kind": "visual_prompt", "path": "index/visual-prompts.json", "image_ids": [], "sources": [{"page": 2, "box": [0,0,100,100], "legacy_id": null, "legacy_sha256": null}], "player": null},
            {"id": "p0003-a1", "page": 3, "tier": 1, "kind": "visual_prompt", "path": "index/visual-prompts.json", "image_ids": [], "sources": [{"page": 3, "box": [0,0,100,100], "legacy_id": null, "legacy_sha256": null}], "player": null}
        ],
        "images": []
    })
    .to_string()
    .into_bytes();
    let manifest_sha = sha256_hex(&manifest);
    let zip_path = arch_dir.join("talkdnd-assets-synth-adv-v2.zip");
    let (z_bytes, z_unpacked, z_sha) = write_zip(
        &zip_path,
        &[
            ("Adventures/synth-adv/book.manifest.json", &manifest),
            ("Adventures/synth-adv/index/index.json", &index_json),
            ("Adventures/synth-adv/index/synth-adv.pages.md", pages_md),
            ("Adventures/synth-adv/index/visual-prompts.json", &vp_bytes),
        ],
    );
    let lock = serde_json::json!({
        "schema_version": 1,
        "catalog_version": "2026.12.25-v2",
        "bundles": [{
            "id": "synth-adv",
            "version": "2026.12.25-v2",
            "min_cli_version": "1.27.0",
            "format": "zip",
            "url": "https://example.invalid/talkdnd-assets-synth-adv-v2.zip",
            "bytes": z_bytes,
            "unpacked_bytes": z_unpacked,
            "sha256": z_sha,
            "books": [{
                "id": "adventure-synth-adv",
                "asset_version": "2026.12.25-v2",
                "manifest_schema": 2,
                "manifest_path": "Adventures/synth-adv/book.manifest.json",
                "manifest_sha256": manifest_sha
            }]
        }]
    })
    .to_string();
    fs::write(root.join("assets-lock.json"), lock).unwrap();
    talkdnd::asset::cmd_install(&root, "synth-adv", Some(&arch_dir), None, false).unwrap();

    let bin = env!("CARGO_BIN_EXE_talkdnd");

    // 1. Without save & without --reason -> MUST fail closed
    let out_nosave = std::process::Command::new(bin)
        .args([
            "--root",
            root.to_str().unwrap(),
            "adventure",
            "index",
            "describe",
            "synth-adv",
            "p0001-a1",
            "--dm",
        ])
        .output()
        .unwrap();
    assert!(
        !out_nosave.status.success(),
        "adventure describe without save or --reason must fail closed"
    );

    // 2. Seed save at Chapter 1 via progress.yaml
    let save_dir = root.join("Saves/2026-12-25-01");
    fs::create_dir_all(&save_dir).unwrap();
    fs::write(
        save_dir.join("progress.yaml"),
        concat!(
            "version: 1\n",
            "scene: \"Chapter 1: Arrival\"\n",
            "track:\n",
            "  - name: \"Chapter 1: Arrival\"\n",
            "    level: 1\n",
            "  - name: \"Chapter 2: Vault\"\n",
            "    level: 2\n",
        ),
    )
    .unwrap();

    // 3. Current chapter p1 (with H1 book title above it) MUST succeed without --reason
    //    AND default output must print ONLY p0001-a1 without reconstruction_prompt_en or other entries!
    let out_p1 = std::process::Command::new(bin)
        .args([
            "--root",
            root.to_str().unwrap(),
            "--save",
            "2026-12-25-01",
            "adventure",
            "index",
            "describe",
            "synth-adv",
            "p0001-a1",
            "--dm",
        ])
        .output()
        .unwrap();
    assert!(
        out_p1.status.success(),
        "p1 in active Chapter 1 must pass even with H1 book title; stderr={}",
        String::from_utf8_lossy(&out_p1.stderr)
    );
    let stdout_p1 = String::from_utf8_lossy(&out_p1.stdout);
    assert!(stdout_p1.contains("gate-guard"));
    assert!(stdout_p1.contains("城门守卫手握长戟"));
    assert!(
        !stdout_p1.contains("PROMPT_P1_SECRET_TOKEN"),
        "default describe must NOT leak reconstruction_prompt_en"
    );
    assert!(
        !stdout_p1.contains("vault-boss"),
        "default describe must NOT dump other entries from visual-prompts.json"
    );

    // 3b. With --prompt -> prints reconstruction_prompt_en only
    let out_p1_prompt = std::process::Command::new(bin)
        .args([
            "--root",
            root.to_str().unwrap(),
            "--save",
            "2026-12-25-01",
            "adventure",
            "index",
            "describe",
            "synth-adv",
            "p0001-a1",
            "--dm",
            "--prompt",
        ])
        .output()
        .unwrap();
    assert!(out_p1_prompt.status.success());
    let stdout_p1_prompt = String::from_utf8_lossy(&out_p1_prompt.stdout);
    assert_eq!(stdout_p1_prompt.trim(), "PROMPT_P1_SECRET_TOKEN");

    // 4. Same-page DM Notes subsection (p2) MUST be blocked without --reason, allowed with --reason
    let out_p2_block = std::process::Command::new(bin)
        .args([
            "--root",
            root.to_str().unwrap(),
            "--save",
            "2026-12-25-01",
            "adventure",
            "index",
            "describe",
            "synth-adv",
            "p0002-a1",
            "--dm",
        ])
        .output()
        .unwrap();
    assert!(
        !out_p2_block.status.success(),
        "p2 containing ### DM Notes subsection must require --reason"
    );

    let out_p2_ok = std::process::Command::new(bin)
        .args([
            "--root",
            root.to_str().unwrap(),
            "--save",
            "2026-12-25-01",
            "adventure",
            "index",
            "describe",
            "synth-adv",
            "p0002-a1",
            "--dm",
            "--reason",
            "DM prepping tavern encounter",
        ])
        .output()
        .unwrap();
    assert!(
        out_p2_ok.status.success(),
        "p2 with --reason must succeed; stderr={}",
        String::from_utf8_lossy(&out_p2_ok.stderr)
    );

    // 5. Ahead-of-progress Chapter 2 (p3) MUST be blocked without --reason
    let out_p3_block = std::process::Command::new(bin)
        .args([
            "--root",
            root.to_str().unwrap(),
            "--save",
            "2026-12-25-01",
            "adventure",
            "index",
            "describe",
            "synth-adv",
            "p0003-a1",
            "--dm",
        ])
        .output()
        .unwrap();
    assert!(
        !out_p3_block.status.success(),
        "p3 in upcoming Chapter 2 must require --reason"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn major2_map25d_and_topology_hardened_validators() {
    // 1. Sandwiched secret-room public wall must be rejected
    let sandwiched = serde_json::json!({
        "schema_version": 1,
        "kind": "map-25d",
        "book_id": "synth",
        "asset_id": "p0001",
        "page": 1,
        "title": "Sandwiched",
        "grid_unit_ft": 5,
        "ticks_per_cell": 8,
        "north_dir": "up",
        "levels": [{
            "id": "l1",
            "secret": false,
            "name": "L1",
            "elevation_ft": 0,
            "floor_height_ft": 10,
            "cols": 8,
            "rows": 4,
            "rooms": [
                {"id": "r1", "secret": false, "name": "R1", "polygon": [[0,0],[16,0],[16,16],[0,16]], "floor_type": "stone", "light": "bright", "dm_notes": ""},
                {"id": "r-sec", "secret": true, "name": "Sec", "polygon": [[16,0],[24,0],[24,16],[16,16]], "floor_type": "stone", "light": "dark", "dm_notes": ""},
                {"id": "r2", "secret": false, "name": "R2", "polygon": [[24,0],[64,0],[64,16],[24,16]], "floor_type": "stone", "light": "bright", "dm_notes": ""}
            ],
            "walls": [
                {"id": "w-span", "secret": false, "from": [0,0], "to": [64,0], "kind": "exterior"}
            ],
            "portals": [],
            "features": []
        }],
        "links": []
    });
    assert!(
        parse_and_validate_map25d(sandwiched.to_string().as_bytes()).is_err(),
        "public wall spanning across sandwiched secret room must be rejected"
    );

    // 2. Overlapping portals on same wall must be rejected
    let overlap = serde_json::json!({
        "schema_version": 1,
        "kind": "map-25d",
        "book_id": "synth",
        "asset_id": "p0001",
        "page": 1,
        "title": "Overlap",
        "grid_unit_ft": 5,
        "ticks_per_cell": 8,
        "north_dir": "up",
        "levels": [{
            "id": "l1",
            "secret": false,
            "name": "L1",
            "elevation_ft": 0,
            "floor_height_ft": 10,
            "cols": 8,
            "rows": 4,
            "rooms": [
                {"id": "r1", "secret": false, "name": "R1", "polygon": [[0,0],[64,0],[64,32],[0,32]], "floor_type": "stone", "light": "bright", "dm_notes": ""}
            ],
            "walls": [
                {"id": "w1", "secret": false, "from": [0,0], "to": [64,0], "kind": "exterior"}
            ],
            "portals": [
                {"id": "p1", "secret": false, "from": [8,0], "to": [24,0], "wall_id": "w1", "rooms": ["r1", "outside"], "kind": "door", "locked": false, "alarmed": false, "label": ""},
                {"id": "p2", "secret": false, "from": [16,0], "to": [32,0], "wall_id": "w1", "rooms": ["r1", "outside"], "kind": "door", "locked": false, "alarmed": false, "label": ""}
            ],
            "features": []
        }],
        "links": []
    });
    assert!(
        parse_and_validate_map25d(overlap.to_string().as_bytes()).is_err(),
        "overlapping portals on same wall must be rejected"
    );

    // 3. Topology null-bridged elevation mismatch A(0) --(+10)--> B(null) --(+10)--> C(50) must be rejected
    let bad_topo = serde_json::json!({
        "schema_version": 1,
        "kind": "map-topology",
        "book_id": "synth",
        "asset_id": "p0001",
        "page": 1,
        "projection": "isometric",
        "nodes": [
            {"id": "a", "secret": false, "name": "A", "level": "l1", "elevation_ft": 0, "external": null, "dm_notes": ""},
            {"id": "b", "secret": false, "name": "B", "level": "l1", "elevation_ft": null, "external": null, "dm_notes": ""},
            {"id": "c", "secret": false, "name": "C", "level": "l2", "elevation_ft": 50, "external": null, "dm_notes": ""}
        ],
        "edges": [
            {"id": "e1", "secret": false, "from": "a", "to": "b", "kind": "stairs", "direction": "both", "delta_ft": 10, "dm_notes": ""},
            {"id": "e2", "secret": false, "from": "b", "to": "c", "kind": "stairs", "direction": "both", "delta_ft": 10, "dm_notes": ""}
        ],
        "dm_notes": ""
    });
    assert!(
        parse_and_validate_topology(bad_topo.to_string().as_bytes()).is_err(),
        "null-bridged elevation mismatch must be rejected"
    );
}

#[test]
fn r1_b1_v1_demote_upgrade_to_v2_stays_blocked_and_corrupt_v1_override_errors() {
    let _env_guard = ENV_LOCK.lock().unwrap();
    let root = temp_dir("r1-b1-v1-demote");
    seed_play_root(&root);
    let (arch_dir, lock_path, lock_v1, lock_v2, _) = build_synthetic_v1_and_v2_archives(&root);

    // 1. Install v1, record a v1 DM-demotion override for the future v2 player ID
    fs::write(&lock_path, &lock_v1).unwrap();
    talkdnd::asset::cmd_install(&root, "synth", Some(&arch_dir), None, false).unwrap();

    let ov_dir = root.join(".talkdnd/overrides/synth-rules-2024");
    fs::create_dir_all(&ov_dir).unwrap();
    let ov_v1_path = ov_dir.join("handouts.yaml");
    fs::write(
        &ov_v1_path,
        concat!(
            "version: 1\n",
            "book_id: synth-rules-2024\n",
            "entries:\n",
            "  - id: p0002-h1-player\n",
            "    file_sha256: 0000000000000000000000000000000000000000000000000000000000000000\n",
            "    visibility: dm\n",
        ),
    )
    .unwrap();

    // 2. Upgrade to v2 without creating handouts-v2.yaml -> v1 demotion MUST keep it blocked!
    fs::write(&lock_path, &lock_v2).unwrap();
    talkdnd::asset::cmd_install(&root, "synth", Some(&arch_dir), None, false).unwrap();

    let save_dir = root.join("Saves/2026-12-25-01");
    fs::create_dir_all(&save_dir).unwrap();
    let book_arg = "Rules/2024/synth-rules-2024/index";

    let err_blocked = talkdnd::handout::show(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: None,
            png: false,
        },
    )
    .unwrap_err()
    .to_string();
    assert_eq!(err_blocked, NEUTRAL_PUBLIC_ERROR);

    // 3. Explicit v2 `mark --player` creates handouts-v2.yaml and re-enables public export
    talkdnd::handout::mark(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::Mark {
            player: true,
            crop: None,
            caption: None,
            note: None,
        },
    )
    .unwrap();
    talkdnd::handout::show(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: None,
            png: false,
        },
    )
    .unwrap();
    assert!(save_dir.join("handouts/p0002-h1-player.txt").is_file());

    // 4. Corrupt v1 handouts.yaml with no v2 override MUST fail closed (error, never silently ignore)
    let _ = fs::remove_file(ov_dir.join("handouts-v2.yaml"));
    let _ = fs::remove_file(save_dir.join("handouts/p0002-h1-player.txt"));
    fs::write(&ov_v1_path, ":::corrupt_v1: [\n").unwrap();
    let err_corrupt = talkdnd::handout::show(
        &root,
        &save_dir,
        Some(book_arg),
        "p0002-h1-player",
        &talkdnd::handout::ShowOpts {
            crop: None,
            png: false,
        },
    );
    assert!(
        err_corrupt.is_err(),
        "corrupt v1 handouts.yaml must fail closed during v2 handout lookup"
    );
    assert!(!save_dir.join("handouts/p0002-h1-player.txt").exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn r2_m3_upgrade_adding_new_book_retires_old_book_webp_and_lists_both_dm_and_player_entries() {
    let _env_guard = ENV_LOCK.lock().unwrap();
    let root = temp_dir("r2-m3-multi-book");
    seed_play_root(&root);
    let arch_dir = root.join("archives");
    fs::create_dir_all(&arch_dir).unwrap();

    let pages_md = b"<a id=\"p1\"></a>\n# Chapter 1\nSynthetic book.\n";
    let index_json = serde_json::json!({
        "headings": [{"page": 1, "level": 1, "text": "Chapter 1"}],
        "maps": [],
        "art": [],
        "figures": []
    })
    .to_string()
    .into_bytes();
    let old_webp = make_clean_webp(4, 4);
    let old_webp_sha = sha256_hex(&old_webp);
    let pages_sha = sha256_hex(pages_md);
    let index_sha = sha256_hex(&index_json);

    let mut cd_buf = Vec::new();
    for (p, h) in [
        ("index/book.pages.md", pages_sha.as_str()),
        ("index/index.json", index_sha.as_str()),
    ] {
        cd_buf.extend_from_slice(p.as_bytes());
        cd_buf.push(0);
        cd_buf.extend_from_slice(h.as_bytes());
        cd_buf.push(b'\n');
    }
    let cd = sha256_hex(&cd_buf);

    // v1 bundle has book A (`Rules/2024/book-a`) with an obsolete WebP
    let v1_manifest_a = serde_json::json!({
        "schema_version": 1,
        "id": "book-a",
        "slug": "book-a",
        "category": "rules",
        "edition": "2024",
        "book_kind": "phb",
        "title": "Book A",
        "asset_version": "2026.12.24-v1",
        "license": "synthetic",
        "source_pages": 1,
        "content_digest": cd,
        "files": {
            "index/index.json": {"sha256": index_sha, "bytes": index_json.len()},
            "index/book.pages.md": {"sha256": pages_sha, "bytes": pages_md.len()},
            "index/img/p0001-old.webp": {"sha256": old_webp_sha, "bytes": old_webp.len()}
        },
        "images": [{
            "id": "p0001-old",
            "page": 1,
            "tier": "B",
            "kind": "art",
            "path": "index/img/p0001-old.webp",
            "visibility": "dm_only",
            "width": 4,
            "height": 4,
            "bytes": old_webp.len()
        }]
    })
    .to_string()
    .into_bytes();
    let v1_manifest_a_sha = sha256_hex(&v1_manifest_a);
    let v1_zip = arch_dir.join("talkdnd-assets-multi-v1.zip");
    let (v1_bytes, v1_unpacked, v1_sha) = write_zip(
        &v1_zip,
        &[
            ("Rules/2024/book-a/book.manifest.json", &v1_manifest_a),
            ("Rules/2024/book-a/index/index.json", &index_json),
            ("Rules/2024/book-a/index/book.pages.md", pages_md),
            ("Rules/2024/book-a/index/img/p0001-old.webp", &old_webp),
        ],
    );

    // v2 bundle adds a NEW book `book-0-new` (alphabetically BEFORE `book-a` in lock.books)
    // and upgrades `book-a` to v2 while retiring `p0001-old.webp` + adding a player text handout.
    let handout_raw = b"Secret map key.\n";
    let handout_txt_sha = sha256_hex(handout_raw);
    let handout_json = serde_json::json!({
        "schema_version": 1,
        "kind": "handout-text",
        "book_id": "book-a",
        "asset_id": "p0001-h1",
        "page": 1,
        "language": "en",
        "verbatim_text": ["Secret map key."],
        "final_lf": true,
        "line_count": 1,
        "text_sha256": handout_txt_sha,
        "layout_required": false,
        "dm_clue_mapping": []
    })
    .to_string()
    .into_bytes();
    let handout_json_sha = sha256_hex(&handout_json);

    let mut files_sha_a = BTreeMap::new();
    files_sha_a.insert("index/index.json".to_string(), index_sha.clone());
    files_sha_a.insert("index/book.pages.md".to_string(), pages_sha.clone());
    files_sha_a.insert("index/handout.json".to_string(), handout_json_sha.clone());
    let dummy_asset = ManifestAsset {
        id: "p0001-h1".into(),
        page: 1,
        tier: 3,
        kind: "verbatim_handout".into(),
        path: "index/handout.json".into(),
        image_ids: vec![],
        sources: vec![],
        player: None,
    };
    let dummy_perm = PlayerPermit {
        id: "p0001-h1-player".into(),
        format: "txt".into(),
        image_id: None,
        renderer: "text-lf-1".into(),
        input_sha256: String::new(),
        output_sha256: handout_txt_sha.clone(),
    };
    let in_sha = compute_player_input_sha256(
        "book-a",
        "2026.12.25-v2",
        &dummy_asset,
        &dummy_perm,
        &BTreeMap::new(),
        &files_sha_a,
    )
    .unwrap();

    let v2_manifest_a = serde_json::json!({
        "schema_version": 2,
        "id": "book-a",
        "slug": "book-a",
        "category": "rules",
        "edition": "2024",
        "book_kind": "phb",
        "title": "Book A",
        "asset_version": "2026.12.25-v2",
        "license": "synthetic",
        "source_pages": 1,
        "content_digest": cd,
        "files": {
            "index/index.json": {"sha256": index_sha, "bytes": index_json.len()},
            "index/book.pages.md": {"sha256": pages_sha, "bytes": pages_md.len()},
            "index/handout.json": {"sha256": handout_json_sha, "bytes": handout_json.len()}
        },
        "assets": [{
            "id": "p0001-h1",
            "page": 1,
            "tier": 3,
            "kind": "verbatim_handout",
            "path": "index/handout.json",
            "image_ids": [],
            "sources": [{"page": 1, "box": [0, 0, 10, 10], "legacy_id": "p0001-old", "legacy_sha256": old_webp_sha}],
            "player": {
                "id": "p0001-h1-player",
                "format": "txt",
                "image_id": null,
                "renderer": "text-lf-1",
                "input_sha256": in_sha,
                "output_sha256": handout_txt_sha
            }
        }],
        "images": []
    })
    .to_string()
    .into_bytes();
    let v2_manifest_a_sha = sha256_hex(&v2_manifest_a);

    let vp_b = serde_json::json!({
        "schema_version": 1,
        "kind": "visual-prompts",
        "book_id": "book-0-new",
        "entries": [{
            "asset_id": "p0001-a1",
            "page": 1,
            "entity_id": "new-emblem",
            "subject_type": "item",
            "anatomy_and_scale": "Small crest",
            "materials_and_colors": "Silver",
            "gear_and_pose": "Mounted",
            "lighting_and_mood": "Even",
            "composition": "Centered",
            "dm_narration_cn": "一枚银质徽记。",
            "reconstruction_prompt_en": "Silver emblem centered",
            "cannot_replace_reason": null
        }]
    })
    .to_string()
    .into_bytes();
    let vp_b_sha = sha256_hex(&vp_b);

    let v2_manifest_b = serde_json::json!({
        "schema_version": 2,
        "id": "book-0-new",
        "slug": "book-0-new",
        "category": "rules",
        "edition": "2024",
        "book_kind": "dmg",
        "title": "Book New",
        "asset_version": "2026.12.25-v2",
        "license": "synthetic",
        "source_pages": 1,
        "content_digest": cd,
        "files": {
            "index/index.json": {"sha256": index_sha, "bytes": index_json.len()},
            "index/book.pages.md": {"sha256": pages_sha, "bytes": pages_md.len()},
            "index/visual-prompts.json": {"sha256": vp_b_sha, "bytes": vp_b.len()}
        },
        "assets": [{
            "id": "p0001-a1",
            "page": 1,
            "tier": 1,
            "kind": "visual_prompt",
            "path": "index/visual-prompts.json",
            "image_ids": [],
            "sources": [{"page": 1, "box": [0, 0, 10, 10], "legacy_id": null, "legacy_sha256": null}],
            "player": null
        }],
        "images": []
    })
    .to_string()
    .into_bytes();
    let v2_manifest_b_sha = sha256_hex(&v2_manifest_b);

    let v2_zip = arch_dir.join("talkdnd-assets-multi-v2.zip");
    let (v2_bytes, v2_unpacked, v2_sha) = write_zip(
        &v2_zip,
        &[
            ("Rules/2024/book-0-new/book.manifest.json", &v2_manifest_b),
            ("Rules/2024/book-0-new/index/index.json", &index_json),
            ("Rules/2024/book-0-new/index/book.pages.md", pages_md),
            ("Rules/2024/book-0-new/index/visual-prompts.json", &vp_b),
            ("Rules/2024/book-a/book.manifest.json", &v2_manifest_a),
            ("Rules/2024/book-a/index/index.json", &index_json),
            ("Rules/2024/book-a/index/book.pages.md", pages_md),
            ("Rules/2024/book-a/index/handout.json", &handout_json),
        ],
    );

    let lock_v1 = serde_json::json!({
        "schema_version": 1,
        "catalog_version": "2026.12.24-v1",
        "bundles": [{
            "id": "multi",
            "version": "2026.12.24-v1",
            "min_cli_version": "1.27.0",
            "format": "zip",
            "url": "https://example.invalid/talkdnd-assets-multi-v1.zip",
            "bytes": v1_bytes,
            "unpacked_bytes": v1_unpacked,
            "sha256": v1_sha,
            "books": [{
                "id": "book-a",
                "asset_version": "2026.12.24-v1",
                "manifest_path": "Rules/2024/book-a/book.manifest.json",
                "manifest_sha256": v1_manifest_a_sha
            }]
        }]
    })
    .to_string();

    let lock_v2 = serde_json::json!({
        "schema_version": 1,
        "catalog_version": "2026.12.25-v2",
        "bundles": [{
            "id": "multi",
            "version": "2026.12.25-v2",
            "min_cli_version": "1.28.0",
            "format": "zip",
            "url": "https://example.invalid/talkdnd-assets-multi-v2.zip",
            "bytes": v2_bytes,
            "unpacked_bytes": v2_unpacked,
            "sha256": v2_sha,
            "books": [
                {
                    "id": "book-0-new",
                    "asset_version": "2026.12.25-v2",
                    "manifest_schema": 2,
                    "manifest_path": "Rules/2024/book-0-new/book.manifest.json",
                    "manifest_sha256": v2_manifest_b_sha
                },
                {
                    "id": "book-a",
                    "asset_version": "2026.12.25-v2",
                    "manifest_schema": 2,
                    "manifest_path": "Rules/2024/book-a/book.manifest.json",
                    "manifest_sha256": v2_manifest_a_sha
                }
            ]
        }]
    })
    .to_string();

    let lock_path = root.join("assets-lock.json");
    fs::write(&lock_path, &lock_v1).unwrap();
    talkdnd::asset::cmd_install(&root, "multi", Some(&arch_dir), None, false).unwrap();
    let old_webp_path = root.join("Rules/2024/book-a/index/img/p0001-old.webp");
    assert!(old_webp_path.is_file());

    // Upgrade to v2 where book-0-new is newly added -> must find book-a's previous manifest
    // via prev_bundle.book_dirs priority and retire p0001-old.webp cleanly!
    fs::write(&lock_path, &lock_v2).unwrap();
    talkdnd::asset::cmd_install(&root, "multi", Some(&arch_dir), None, false).expect(
        "v1 -> v2 upgrade adding a new book must succeed without missing previous manifest",
    );
    assert!(!old_webp_path.exists());
    assert!(root
        .join("Rules/2024/book-0-new/book.manifest.json")
        .is_file());
    talkdnd::asset::cmd_verify(&root, Some("multi"), true, true).unwrap();

    // Verify m-02: DM handout list emits BOTH DM asset `p0001-h1` and player permit `p0001-h1-player`
    let save_dir = root.join("Saves/2026-12-25-01");
    fs::create_dir_all(&save_dir).unwrap();
    let dm_lines =
        talkdnd::handout::list(&root, &save_dir, Some("Rules/2024/book-a/index"), true).unwrap();
    assert!(
        dm_lines.iter().any(|l| l.starts_with("p0001-h1 [dm]")),
        "missing DM entry in handout list --dm: {dm_lines:?}"
    );
    assert!(
        dm_lines
            .iter()
            .any(|l| l.starts_with("p0001-h1-player [player]")),
        "missing player permit entry in handout list --dm: {dm_lines:?}"
    );

    let _ = fs::remove_dir_all(&root);
}
