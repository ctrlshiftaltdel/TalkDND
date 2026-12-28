//! Std-only replayable contract validator for `docs/schemas/bundled-assets-v2.schema.json`
//! and all synthetic fixtures under `docs/schemas/fixtures/bundled-assets-v2/`.
//!
//! Uses `talkdnd_dev::bundle::{json, visual}` directly (0 external dependencies).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use talkdnd_dev::bundle::json::{parse_json_with_mode, parse_strict_json_str, sha256_hex, Json};
use talkdnd_dev::bundle::visual::{
    frame_bytes, is_no_newline, is_safe_rel_path, is_valid_id, is_valid_sha, validate_any_v2_json,
    validate_schema, validate_semantic, RejectLayer,
};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn appendix_a_matches_standalone_schema() {
    let root = repo_root();
    let schema_raw =
        fs::read_to_string(root.join("docs/schemas/bundled-assets-v2.schema.json")).unwrap();
    let schema_val =
        parse_strict_json_str(&schema_raw).expect("standalone schema must parse cleanly");

    let plan_raw = fs::read_to_string(root.join("docs/IMAGE-DIGITIZATION-V2-PLAN.md")).unwrap();
    let marker = "## 附录 A";
    let start = plan_raw.find(marker).expect("Appendix A heading missing");
    let after = &plan_raw[start..];
    let fence = "```json";
    let fstart = after.find(fence).expect("Appendix A ```json block missing") + fence.len();
    let rest = &after[fstart..];
    let fend = rest
        .find("\n```")
        .expect("Appendix A closing fence missing");
    let app_json = rest[..fend].trim();
    let app_val = parse_strict_json_str(app_json).expect("Appendix A JSON must parse cleanly");

    assert_eq!(
        schema_val, app_val,
        "Appendix A JSON Schema differs from docs/schemas/bundled-assets-v2.schema.json"
    );
}

#[test]
fn synthetic_fixtures_and_bundle_contract() {
    let root = repo_root();
    let fix_dir = root.join("docs/schemas/fixtures/bundled-assets-v2");
    let manifest_raw = fs::read_to_string(fix_dir.join("fixtures-manifest.json")).unwrap();
    let fm = parse_strict_json_str(&manifest_raw).unwrap();
    let fm_obj = fm.as_obj().unwrap();

    // 1. Valid fixtures (6/6)
    let valid_list = fm_obj["valid"].as_arr().unwrap();
    assert_eq!(valid_list.len(), 6, "expected 6 valid fixtures");
    for item in valid_list {
        let rel = item.as_obj().unwrap()["file"].as_str().unwrap();
        let raw = fs::read_to_string(fix_dir.join(rel)).unwrap();
        let doc =
            parse_strict_json_str(&raw).unwrap_or_else(|e| panic!("valid {rel} parse err: {e}"));
        if let Err(fail) = validate_any_v2_json(&doc) {
            panic!("valid {rel} failed at {:?}: {:?}", fail.layer, fail.errors);
        }
    }

    // 2. Cross-file bundle consistency
    let bundles = fm_obj["bundles"].as_arr().unwrap();
    assert_eq!(bundles.len(), 1, "expected 1 synthetic bundle");
    for b in bundles {
        let bo = b.as_obj().unwrap();
        let m_rel = bo["manifest"].as_str().unwrap();
        let m_raw = fs::read_to_string(fix_dir.join(m_rel)).unwrap();
        let m_doc = parse_strict_json_str(&m_raw).unwrap();
        let m_obj = m_doc.as_obj().unwrap();
        let files = m_obj["files"].as_obj().unwrap();
        let book_id = m_obj["id"].as_str().unwrap();
        let asset_ver = m_obj["asset_version"].as_str().unwrap();

        let mut loaded: BTreeMap<String, Json> = BTreeMap::new();
        for (book_rel, fix_rel_v) in bo["files"].as_obj().unwrap() {
            let fix_rel = fix_rel_v.as_str().unwrap();
            let raw_bytes = fs::read(fix_dir.join(fix_rel)).unwrap();
            let lf_bytes: Vec<u8> = if raw_bytes.windows(2).any(|w| w == b"\r\n") {
                String::from_utf8(raw_bytes)
                    .unwrap()
                    .replace("\r\n", "\n")
                    .into_bytes()
            } else {
                raw_bytes
            };
            let entry = files[book_rel].as_obj().unwrap();
            assert_eq!(
                entry["bytes"].as_i64().unwrap(),
                lf_bytes.len() as i64,
                "bundle file size mismatch for {book_rel}"
            );
            assert_eq!(
                entry["sha256"].as_str().unwrap(),
                sha256_hex(&lf_bytes),
                "bundle file sha256 mismatch for {book_rel}"
            );
            let s = String::from_utf8(lf_bytes).unwrap();
            loaded.insert(book_rel.clone(), parse_strict_json_str(&s).unwrap());
        }

        // Check §2.3 Rule 1 content_digest (v2 requires exactly 1 index/*.pages.md + index/index.json)
        let pages_files: Vec<&String> = files
            .keys()
            .filter(|k| {
                k.starts_with("index/")
                    && !k["index/".len()..].contains('/')
                    && k.ends_with(".pages.md")
            })
            .collect();
        assert_eq!(pages_files.len(), 1, "v2 requires exactly 1 .pages.md file");
        let mut cd_paths = pages_files;
        cd_paths.push(files.get_key_value("index/index.json").unwrap().0);
        cd_paths.sort();
        let mut cd_buf = Vec::new();
        for p in cd_paths {
            let h = files[p].as_obj().unwrap()["sha256"].as_str().unwrap();
            cd_buf.extend_from_slice(p.as_bytes());
            cd_buf.push(0x00);
            cd_buf.extend_from_slice(h.as_bytes());
            cd_buf.push(0x0a);
        }
        assert_eq!(
            m_obj["content_digest"].as_str().unwrap(),
            sha256_hex(&cd_buf),
            "manifest.content_digest must match §2.3 Rule 1 digest"
        );

        // Check §2.3 Rule 4 player.input_sha256 & output_sha256
        let img_by_id: BTreeMap<&str, &BTreeMap<String, Json>> = m_obj["images"]
            .as_arr()
            .unwrap()
            .iter()
            .map(|im| {
                let io = im.as_obj().unwrap();
                (io["id"].as_str().unwrap(), io)
            })
            .collect();
        for a in m_obj["assets"].as_arr().unwrap() {
            let ao = a.as_obj().unwrap();
            let Some(po) = ao["player"].as_obj() else {
                continue;
            };
            let mut in_paths = BTreeSet::new();
            in_paths.insert(ao["path"].as_str().unwrap().to_string());
            for iid in ao["image_ids"].as_arr().unwrap() {
                let p = img_by_id[iid.as_str().unwrap()]["path"].as_str().unwrap();
                in_paths.insert(p.to_string());
            }
            let mut buf = Vec::new();
            for field in [
                "talkdnd-player-1",
                book_id,
                asset_ver,
                ao["id"].as_str().unwrap(),
                po["id"].as_str().unwrap(),
                po["format"].as_str().unwrap(),
                po["renderer"].as_str().unwrap(),
                po["image_id"].as_str().unwrap_or(""),
            ] {
                frame_bytes(&mut buf, field.as_bytes());
            }
            for p in &in_paths {
                frame_bytes(&mut buf, p.as_bytes());
                let h = files[p].as_obj().unwrap()["sha256"].as_str().unwrap();
                frame_bytes(&mut buf, h.as_bytes());
            }
            assert_eq!(
                po["input_sha256"].as_str().unwrap(),
                sha256_hex(&buf),
                "input_sha256 mismatch for asset {}",
                ao["id"].as_str().unwrap()
            );
            if po["format"].as_str() == Some("txt") {
                let hdoc = &loaded[ao["path"].as_str().unwrap()];
                assert_eq!(
                    po["output_sha256"].as_str().unwrap(),
                    hdoc.as_obj().unwrap()["text_sha256"].as_str().unwrap()
                );
            } else if po["format"].as_str() == Some("webp") {
                let ppath = img_by_id[po["image_id"].as_str().unwrap()]["path"]
                    .as_str()
                    .unwrap();
                assert_eq!(
                    po["output_sha256"].as_str().unwrap(),
                    files[ppath].as_obj().unwrap()["sha256"].as_str().unwrap()
                );
            }
        }
    }

    // 3. Invalid fixtures (26/26)
    let invalid_list = fm_obj["invalid"].as_arr().unwrap();
    assert_eq!(invalid_list.len(), 26, "expected 26 invalid fixtures");
    for item in invalid_list {
        let io = item.as_obj().unwrap();
        let rel = io["file"].as_str().unwrap();
        let expected_layer = match io["reject_layer"].as_str().unwrap() {
            "parser" => RejectLayer::Parser,
            "schema" => RejectLayer::Schema,
            "semantic" => RejectLayer::Semantic,
            other => panic!("unexpected reject_layer {other}"),
        };
        let raw = fs::read_to_string(fix_dir.join(rel)).unwrap();
        match parse_strict_json_str(&raw) {
            Err(_) => {
                assert_eq!(
                    expected_layer,
                    RejectLayer::Parser,
                    "invalid {rel} failed at parser but expected {expected_layer:?}"
                );
                let lenient = parse_json_with_mode(&raw, true)
                    .unwrap_or_else(|e| panic!("dup-key {rel} lenient parse failed: {e}"));
                let s_err = validate_schema(&lenient);
                let sem_err = validate_semantic(&lenient);
                assert!(
                    s_err.is_empty() && sem_err.is_empty(),
                    "dup-key {rel} is not single-factor: schema={s_err:?}, semantic={sem_err:?}"
                );
            }
            Ok(doc) => match validate_any_v2_json(&doc) {
                Ok(()) => panic!("invalid {rel} unexpectedly PASSED all layers!"),
                Err(fail) => {
                    assert_eq!(
                        fail.layer, expected_layer,
                        "invalid {rel} failed at {:?} ({:?}) but expected {:?}",
                        fail.layer, fail.errors, expected_layer
                    );
                }
            },
        }
    }
}

#[test]
fn guards_against_trailing_newline_and_cross_asset_webp_borrowing() {
    assert!(!is_valid_id("p0010-a1\n"));
    assert!(!is_valid_sha(&format!("{}\n", "a".repeat(64))));
    assert!(!is_safe_rel_path("index/index.json\n"));
    assert!(!is_no_newline("hello\n"));

    let root = repo_root();
    let raw = fs::read_to_string(
        root.join("docs/schemas/fixtures/bundled-assets-v2/valid/manifest-rules-valid.json"),
    )
    .unwrap();
    let mut doc = parse_strict_json_str(&raw).unwrap();
    if let Json::Obj(ref mut m) = doc {
        if let Some(Json::Arr(ref mut assets)) = m.get_mut("assets") {
            let mut cloned = assets[3].clone();
            if let Json::Obj(ref mut ao) = cloned {
                ao.insert("id".to_string(), Json::Str("p0056-m2".to_string()));
                ao.insert(
                    "image_ids".to_string(),
                    Json::Arr(vec![Json::Str("p0012-a2".to_string())]),
                );
            }
            assets.push(cloned);
        }
    }
    let sem_err = validate_semantic(&doc);
    assert!(
        sem_err.iter().any(|e| e.contains("not in asset.image_ids")
            || e.contains("belongs to another asset")),
        "expected cross-asset webp image_id ownership error, got: {sem_err:?}"
    );
}
