//! Pure-std bundled-assets-v2 schema & semantic validator (0 external dependencies).
//!
//! Maintains 100% parity with `tools/talkdnd/src/asset/visual.rs` across:
//! - Closed-object schema checks (`additionalProperties: false`)
//! - Strict integer typing, 16 MiB cap, depth <= 32, duplicate-key rejection
//! - `files[].bytes >= 1`, `assets[]`/`images[]`/`files` bidirectional closure, `sources.box`
//! - `map-25d` exact i64 integer geometry (CW winding, simple non-overlapping polygons,
//!   collinear bearing-wall portals, room boundary adjacency, public wall containment)
//! - `map-topology` endpoint & elevation-closure checks
//! - `handout-text` conditional `final_lf` + `text_sha256` + `dm_clue_mapping` range checks
//! - `talkdnd-player-1` length-prefixed `input_sha256` computation

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::json::{parse_strict_json_bytes, sha256_hex, Json};

pub const MAX_STRING_LEN: usize = 8192;
pub const MAX_COLLECTION_ITEMS: usize = 10_000;
pub const MAX_FILE_BYTES: i64 = 2_147_483_648;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectLayer {
    Parser,
    Schema,
    Semantic,
}

#[derive(Debug, Clone)]
pub struct ValidationFailure {
    pub layer: RejectLayer,
    pub errors: Vec<String>,
}

pub fn is_valid_id(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 80 {
        return false;
    }
    if !matches!(b[0], b'a'..=b'z' | b'0'..=b'9') {
        return false;
    }
    b[1..]
        .iter()
        .all(|c| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'-'))
}

pub fn is_valid_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn is_safe_rel_path(s: &str) -> bool {
    if s.is_empty() || s.len() > MAX_STRING_LEN || s == "book.manifest.json" {
        return false;
    }
    if s.starts_with('/') || s.ends_with('/') || s.contains("//") {
        return false;
    }
    if s.bytes().any(|c| c < 0x20 || c == b'\\' || c == b':') {
        return false;
    }
    s.split('/')
        .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

pub fn is_no_newline(s: &str) -> bool {
    !s.contains('\n') && !s.contains('\r')
}

pub fn frame_bytes(buf: &mut Vec<u8>, data: &[u8]) {
    buf.extend_from_slice(data.len().to_string().as_bytes());
    buf.push(b':');
    buf.extend_from_slice(data);
}

pub fn validate_any_v2_bytes(bytes: &[u8]) -> Result<(), ValidationFailure> {
    let doc = parse_strict_json_bytes(bytes).map_err(|e| ValidationFailure {
        layer: RejectLayer::Parser,
        errors: vec![e],
    })?;
    validate_any_v2_json(&doc)
}

pub fn validate_any_v2_json(doc: &Json) -> Result<(), ValidationFailure> {
    let s_err = validate_schema(doc);
    if !s_err.is_empty() {
        return Err(ValidationFailure {
            layer: RejectLayer::Schema,
            errors: s_err,
        });
    }
    let sem_err = validate_semantic(doc);
    if !sem_err.is_empty() {
        return Err(ValidationFailure {
            layer: RejectLayer::Semantic,
            errors: sem_err,
        });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Schema Validation
// ---------------------------------------------------------------------------

fn check_closed_keys(
    obj: &BTreeMap<String, Json>,
    allowed: &[&str],
    required: &[&str],
    ctx: &str,
    errs: &mut Vec<String>,
) {
    for k in obj.keys() {
        if !allowed.contains(&k.as_str()) {
            errs.push(format!("{ctx}: unknown field `{k}`"));
        }
    }
    for req in required {
        if !obj.contains_key(*req) {
            errs.push(format!("{ctx}: missing required field `{req}`"));
        }
    }
}

fn req_str<'a>(
    obj: &'a BTreeMap<String, Json>,
    key: &str,
    min_len: usize,
    ctx: &str,
    errs: &mut Vec<String>,
) -> &'a str {
    match obj.get(key).and_then(Json::as_str) {
        Some(s) if s.len() >= min_len && s.len() <= MAX_STRING_LEN => s,
        Some(_) => {
            errs.push(format!(
                "{ctx}.{key}: string length out of range [{min_len}..={MAX_STRING_LEN}]"
            ));
            ""
        }
        None => {
            if obj.contains_key(key) {
                errs.push(format!("{ctx}.{key}: expected string"));
            }
            ""
        }
    }
}

fn req_id<'a>(
    obj: &'a BTreeMap<String, Json>,
    key: &str,
    ctx: &str,
    errs: &mut Vec<String>,
) -> &'a str {
    let s = req_str(obj, key, 1, ctx, errs);
    if !s.is_empty() && !is_valid_id(s) {
        errs.push(format!("{ctx}.{key}: invalid id `{s}`"));
    }
    s
}

fn req_sha<'a>(
    obj: &'a BTreeMap<String, Json>,
    key: &str,
    ctx: &str,
    errs: &mut Vec<String>,
) -> &'a str {
    let s = req_str(obj, key, 64, ctx, errs);
    if !s.is_empty() && !is_valid_sha(s) {
        errs.push(format!("{ctx}.{key}: invalid sha256"));
    }
    s
}

fn req_int(
    obj: &BTreeMap<String, Json>,
    key: &str,
    min: i64,
    max: i64,
    ctx: &str,
    errs: &mut Vec<String>,
) -> Option<i64> {
    match obj.get(key) {
        Some(Json::Int(n)) if *n >= min && *n <= max => Some(*n),
        Some(Json::Int(n)) => {
            errs.push(format!("{ctx}.{key}: integer {n} out of [{min}..={max}]"));
            None
        }
        Some(_) => {
            errs.push(format!("{ctx}.{key}: expected strict integer"));
            None
        }
        None => None,
    }
}

fn req_bool(
    obj: &BTreeMap<String, Json>,
    key: &str,
    ctx: &str,
    errs: &mut Vec<String>,
) -> Option<bool> {
    match obj.get(key) {
        Some(Json::Bool(b)) => Some(*b),
        Some(_) => {
            errs.push(format!("{ctx}.{key}: expected boolean"));
            None
        }
        None => None,
    }
}

fn check_point(v: &Json, ctx: &str, errs: &mut Vec<String>) -> Option<[i64; 2]> {
    let Some(arr) = v.as_arr() else {
        errs.push(format!("{ctx}: expected [x, y] array"));
        return None;
    };
    if arr.len() != 2 {
        errs.push(format!("{ctx}: point must have 2 elements"));
        return None;
    }
    let (Some(x), Some(y)) = (arr[0].as_i64(), arr[1].as_i64()) else {
        errs.push(format!("{ctx}: point coordinates must be strict integers"));
        return None;
    };
    if !(0..=4096).contains(&x) || !(0..=4096).contains(&y) {
        errs.push(format!("{ctx}: point [{x}, {y}] out of [0..=4096]"));
        return None;
    }
    Some([x, y])
}

pub fn validate_schema(doc: &Json) -> Vec<String> {
    let mut errs = Vec::new();
    let Some(obj) = doc.as_obj() else {
        errs.push("root must be a JSON object".to_string());
        return errs;
    };
    if let Some(kind) = obj.get("kind").and_then(Json::as_str) {
        match kind {
            "visual-prompts" => validate_visual_prompts_schema(obj, &mut errs),
            "map-25d" => validate_map25d_schema(obj, &mut errs),
            "map-topology" => validate_topology_schema(obj, &mut errs),
            "handout-text" => validate_handout_schema(obj, &mut errs),
            other => errs.push(format!("unknown document kind `{other}`")),
        }
    } else if obj.contains_key("schema_version") {
        validate_manifest_v2_schema(obj, &mut errs);
    } else {
        errs.push("document must have `schema_version` or `kind`".to_string());
    }
    errs
}

fn validate_manifest_v2_schema(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    check_closed_keys(
        obj,
        &[
            "schema_version",
            "id",
            "slug",
            "category",
            "title",
            "asset_version",
            "license",
            "source_pages",
            "content_digest",
            "edition",
            "book_kind",
            "combat_coverage",
            "files",
            "assets",
            "images",
        ],
        &[
            "schema_version",
            "id",
            "slug",
            "category",
            "title",
            "asset_version",
            "license",
            "source_pages",
            "content_digest",
            "files",
            "assets",
            "images",
        ],
        "manifest",
        errs,
    );
    req_int(obj, "schema_version", 2, 2, "manifest", errs);
    req_id(obj, "id", "manifest", errs);
    req_id(obj, "slug", "manifest", errs);
    req_str(obj, "title", 1, "manifest", errs);
    req_str(obj, "asset_version", 1, "manifest", errs);
    req_str(obj, "license", 1, "manifest", errs);
    req_int(obj, "source_pages", 1, 100_000, "manifest", errs);
    req_sha(obj, "content_digest", "manifest", errs);

    match obj.get("category").and_then(Json::as_str) {
        Some("rules") => {
            if !obj.contains_key("edition") || !obj.contains_key("book_kind") {
                errs.push("manifest: category='rules' requires edition and book_kind".to_string());
            }
            if obj.contains_key("combat_coverage") {
                errs.push("manifest: category='rules' forbids combat_coverage".to_string());
            }
            if !matches!(
                obj.get("edition").and_then(Json::as_str),
                Some("2014" | "2024")
            ) {
                errs.push("manifest.edition must be '2014' or '2024'".to_string());
            }
            if !matches!(
                obj.get("book_kind").and_then(Json::as_str),
                Some("phb" | "dmg" | "mm")
            ) {
                errs.push("manifest.book_kind must be 'phb', 'dmg', or 'mm'".to_string());
            }
        }
        Some("adventure") => {
            if !obj.contains_key("combat_coverage") {
                errs.push("manifest: category='adventure' requires combat_coverage".to_string());
            }
            if obj.contains_key("edition") || obj.contains_key("book_kind") {
                errs.push(
                    "manifest: category='adventure' forbids edition and book_kind".to_string(),
                );
            }
            if let Some(cc) = obj.get("combat_coverage").and_then(Json::as_obj) {
                check_closed_keys(
                    cc,
                    &["status", "editions", "encounters", "gaps"],
                    &["status", "editions", "encounters", "gaps"],
                    "manifest.combat_coverage",
                    errs,
                );
                if !matches!(
                    cc.get("status").and_then(Json::as_str),
                    Some("none" | "partial" | "complete")
                ) {
                    errs.push(
                        "manifest.combat_coverage.status must be none|partial|complete".to_string(),
                    );
                }
                if let Some(eds) = cc.get("editions").and_then(Json::as_arr) {
                    if eds.len() > 2 {
                        errs.push("manifest.combat_coverage.editions maxItems 2".to_string());
                    }
                    let mut seen = BTreeSet::new();
                    for e in eds {
                        match e.as_str() {
                            Some(es @ ("2014" | "2024")) => {
                                if !seen.insert(es) {
                                    errs.push(
                                        "manifest.combat_coverage.editions duplicate".to_string(),
                                    );
                                }
                            }
                            _ => errs
                                .push("manifest.combat_coverage.editions invalid item".to_string()),
                        }
                    }
                } else if cc.contains_key("editions") {
                    errs.push("manifest.combat_coverage.editions must be array".to_string());
                }
                for list_k in ["encounters", "gaps"] {
                    if let Some(arr) = cc.get(list_k).and_then(Json::as_arr) {
                        if arr.len() > MAX_COLLECTION_ITEMS {
                            errs.push(format!("manifest.combat_coverage.{list_k} exceeds limit"));
                        }
                        for item in arr {
                            match item.as_str() {
                                Some(s) if !s.is_empty() && s.len() <= MAX_STRING_LEN => {}
                                _ => errs.push(format!(
                                    "manifest.combat_coverage.{list_k} invalid string item"
                                )),
                            }
                        }
                    } else if cc.contains_key(list_k) {
                        errs.push(format!("manifest.combat_coverage.{list_k} must be array"));
                    }
                }
            } else if obj.contains_key("combat_coverage") {
                errs.push("manifest.combat_coverage must be object".to_string());
            }
        }
        _ => errs.push("manifest.category must be 'rules' or 'adventure'".to_string()),
    }

    if let Some(files) = obj.get("files").and_then(Json::as_obj) {
        if files.is_empty() || files.len() > MAX_COLLECTION_ITEMS {
            errs.push("manifest.files must have 1..=10000 entries".to_string());
        }
        for (path, entry) in files {
            if !is_safe_rel_path(path) {
                errs.push(format!("manifest.files: unsafe path `{path}`"));
            }
            if let Some(eo) = entry.as_obj() {
                let ctx = format!("manifest.files[{path}]");
                check_closed_keys(eo, &["sha256", "bytes"], &["sha256", "bytes"], &ctx, errs);
                req_sha(eo, "sha256", &ctx, errs);
                req_int(eo, "bytes", 1, MAX_FILE_BYTES, &ctx, errs);
            } else {
                errs.push(format!("manifest.files[{path}] must be object"));
            }
        }
    } else if obj.contains_key("files") {
        errs.push("manifest.files must be object".to_string());
    }

    if let Some(assets) = obj.get("assets").and_then(Json::as_arr) {
        if assets.is_empty() || assets.len() > MAX_COLLECTION_ITEMS {
            errs.push("manifest.assets must have 1..=10000 items".to_string());
        }
        for (i, a) in assets.iter().enumerate() {
            let ctx = format!("manifest.assets[{i}]");
            let Some(ao) = a.as_obj() else {
                errs.push(format!("{ctx} must be object"));
                continue;
            };
            check_closed_keys(
                ao,
                &[
                    "id",
                    "page",
                    "tier",
                    "kind",
                    "path",
                    "image_ids",
                    "sources",
                    "player",
                ],
                &[
                    "id",
                    "page",
                    "tier",
                    "kind",
                    "path",
                    "image_ids",
                    "sources",
                    "player",
                ],
                &ctx,
                errs,
            );
            req_id(ao, "id", &ctx, errs);
            req_int(ao, "page", 1, 100_000, &ctx, errs);
            let tier = req_int(ao, "tier", 1, 3, &ctx, errs).unwrap_or(0);
            let kind = req_str(ao, "kind", 1, &ctx, errs);
            req_str(ao, "path", 1, &ctx, errs);

            let mut img_ids_len = 0usize;
            if let Some(iids) = ao.get("image_ids").and_then(Json::as_arr) {
                img_ids_len = iids.len();
                if iids.len() > MAX_COLLECTION_ITEMS {
                    errs.push(format!("{ctx}.image_ids exceeds limit"));
                }
                let mut seen = BTreeSet::new();
                for iid in iids {
                    match iid.as_str() {
                        Some(s) if is_valid_id(s) => {
                            if !seen.insert(s) {
                                errs.push(format!("{ctx}.image_ids duplicate `{s}`"));
                            }
                        }
                        _ => errs.push(format!("{ctx}.image_ids invalid id")),
                    }
                }
            } else if ao.contains_key("image_ids") {
                errs.push(format!("{ctx}.image_ids must be array"));
            }

            if let Some(srcs) = ao.get("sources").and_then(Json::as_arr) {
                if srcs.is_empty() || srcs.len() > MAX_COLLECTION_ITEMS {
                    errs.push(format!("{ctx}.sources must have 1..=10000 items"));
                }
                for (si, s) in srcs.iter().enumerate() {
                    let sctx = format!("{ctx}.sources[{si}]");
                    let Some(so) = s.as_obj() else {
                        errs.push(format!("{sctx} must be object"));
                        continue;
                    };
                    check_closed_keys(
                        so,
                        &["page", "box", "legacy_id", "legacy_sha256"],
                        &["page", "box", "legacy_id", "legacy_sha256"],
                        &sctx,
                        errs,
                    );
                    req_int(so, "page", 1, 100_000, &sctx, errs);
                    if let Some(bx) = so.get("box").and_then(Json::as_arr) {
                        if bx.len() != 4 {
                            errs.push(format!("{sctx}.box must have 4 integers"));
                        } else {
                            for coord in bx {
                                match coord.as_i64() {
                                    Some(v) if (0..=1_000_000).contains(&v) => {}
                                    _ => errs.push(format!(
                                        "{sctx}.box coordinate must be int in 0..=1000000"
                                    )),
                                }
                            }
                        }
                    } else if so.contains_key("box") {
                        errs.push(format!("{sctx}.box must be array"));
                    }
                    let lid_null = so.get("legacy_id").is_some_and(Json::is_null);
                    let lsha_null = so.get("legacy_sha256").is_some_and(Json::is_null);
                    if lid_null != lsha_null {
                        errs.push(format!(
                            "{sctx}: legacy_id and legacy_sha256 must both be null or both non-null"
                        ));
                    }
                    if !lid_null {
                        match so.get("legacy_id").and_then(Json::as_str) {
                            Some(lid) if is_valid_id(lid) => {}
                            _ => errs.push(format!("{sctx}.legacy_id must be valid id or null")),
                        }
                    }
                    if !lsha_null {
                        match so.get("legacy_sha256").and_then(Json::as_str) {
                            Some(ls) if is_valid_sha(ls) => {}
                            _ => errs
                                .push(format!("{sctx}.legacy_sha256 must be valid sha256 or null")),
                        }
                    }
                }
            } else if ao.contains_key("sources") {
                errs.push(format!("{ctx}.sources must be array"));
            }

            let p_fmt = match ao.get("player") {
                Some(Json::Null) => None,
                Some(Json::Obj(po)) => {
                    let pctx = format!("{ctx}.player");
                    check_closed_keys(
                        po,
                        &[
                            "id",
                            "format",
                            "image_id",
                            "renderer",
                            "input_sha256",
                            "output_sha256",
                        ],
                        &[
                            "id",
                            "format",
                            "image_id",
                            "renderer",
                            "input_sha256",
                            "output_sha256",
                        ],
                        &pctx,
                        errs,
                    );
                    req_id(po, "id", &pctx, errs);
                    req_id(po, "renderer", &pctx, errs);
                    req_sha(po, "input_sha256", &pctx, errs);
                    req_sha(po, "output_sha256", &pctx, errs);
                    let fmt = po.get("format").and_then(Json::as_str).unwrap_or("");
                    let ren = po.get("renderer").and_then(Json::as_str).unwrap_or("");
                    let img_id = po.get("image_id");
                    match fmt {
                        "webp" => {
                            if ren != "webp-clean-1" {
                                errs.push(format!("{pctx}: webp requires renderer 'webp-clean-1'"));
                            }
                            match img_id.and_then(Json::as_str) {
                                Some(s) if is_valid_id(s) => {}
                                _ => errs
                                    .push(format!("{pctx}: webp requires valid string image_id")),
                            }
                        }
                        "svg" => {
                            if ren != "map-svg-1" {
                                errs.push(format!("{pctx}: svg requires renderer 'map-svg-1'"));
                            }
                            if !img_id.is_some_and(Json::is_null) {
                                errs.push(format!("{pctx}: svg requires image_id: null"));
                            }
                        }
                        "txt" => {
                            if ren != "text-lf-1" {
                                errs.push(format!("{pctx}: txt requires renderer 'text-lf-1'"));
                            }
                            if !img_id.is_some_and(Json::is_null) {
                                errs.push(format!("{pctx}: txt requires image_id: null"));
                            }
                        }
                        _ => errs.push(format!("{pctx}.format invalid `{fmt}`")),
                    }
                    Some(fmt)
                }
                _ => {
                    if ao.contains_key("player") {
                        errs.push(format!("{ctx}.player must be null or object"));
                    }
                    None
                }
            };

            match kind {
                "visual_prompt" => {
                    if tier != 1 {
                        errs.push(format!("{ctx}: visual_prompt requires tier 1"));
                    }
                    if p_fmt.is_some() {
                        errs.push(format!("{ctx}: visual_prompt requires player: null"));
                    }
                }
                "map-25d" => {
                    if tier != 2 || img_ids_len != 0 {
                        errs.push(format!(
                            "{ctx}: map-25d requires tier 2 and empty image_ids"
                        ));
                    }
                    if !matches!(p_fmt, None | Some("svg")) {
                        errs.push(format!("{ctx}: map-25d player.format must be null or svg"));
                    }
                }
                "topology" => {
                    if tier != 3 || img_ids_len == 0 {
                        errs.push(format!(
                            "{ctx}: topology requires tier 3 and non-empty image_ids"
                        ));
                    }
                    if !matches!(p_fmt, None | Some("webp")) {
                        errs.push(format!(
                            "{ctx}: topology player.format must be null or webp"
                        ));
                    }
                }
                "verbatim_handout" => {
                    if tier != 3 {
                        errs.push(format!("{ctx}: verbatim_handout requires tier 3"));
                    }
                    if !matches!(p_fmt, None | Some("txt" | "webp")) {
                        errs.push(format!(
                            "{ctx}: verbatim_handout player.format must be null/txt/webp"
                        ));
                    }
                }
                _ => errs.push(format!("{ctx}.kind invalid `{kind}`")),
            }
        }
    } else if obj.contains_key("assets") {
        errs.push("manifest.assets must be array".to_string());
    }

    if let Some(imgs) = obj.get("images").and_then(Json::as_arr) {
        if imgs.len() > MAX_COLLECTION_ITEMS {
            errs.push("manifest.images exceeds 10000 items".to_string());
        }
        for (i, im) in imgs.iter().enumerate() {
            let ctx = format!("manifest.images[{i}]");
            let Some(io) = im.as_obj() else {
                errs.push(format!("{ctx} must be object"));
                continue;
            };
            check_closed_keys(
                io,
                &[
                    "id",
                    "asset_id",
                    "page",
                    "tier",
                    "kind",
                    "path",
                    "visibility",
                    "width",
                    "height",
                    "bytes",
                    "title",
                    "dm_path",
                    "player_path",
                    "native_player_path",
                ],
                &[
                    "id",
                    "asset_id",
                    "page",
                    "tier",
                    "kind",
                    "path",
                    "visibility",
                    "width",
                    "height",
                    "bytes",
                ],
                &ctx,
                errs,
            );
            req_id(io, "id", &ctx, errs);
            req_id(io, "asset_id", &ctx, errs);
            req_int(io, "page", 1, 100_000, &ctx, errs);
            if !matches!(io.get("tier").and_then(Json::as_str), Some("A" | "B")) {
                errs.push(format!("{ctx}.tier must be 'A' or 'B'"));
            }
            req_str(io, "kind", 1, &ctx, errs);
            req_str(io, "path", 1, &ctx, errs);
            if !matches!(
                io.get("visibility").and_then(Json::as_str),
                Some("player" | "dm_only")
            ) {
                errs.push(format!("{ctx}.visibility must be 'player' or 'dm_only'"));
            }
            req_int(io, "width", 1, 16384, &ctx, errs);
            req_int(io, "height", 1, 16384, &ctx, errs);
            req_int(io, "bytes", 1, MAX_FILE_BYTES, &ctx, errs);
            for opt_k in ["title", "dm_path", "player_path", "native_player_path"] {
                if io.contains_key(opt_k) {
                    req_str(io, opt_k, 1, &ctx, errs);
                }
            }
        }
    } else if obj.contains_key("images") {
        errs.push("manifest.images must be array".to_string());
    }
}

fn validate_visual_prompts_schema(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    check_closed_keys(
        obj,
        &["schema_version", "kind", "book_id", "entries"],
        &["schema_version", "kind", "book_id", "entries"],
        "visual-prompts",
        errs,
    );
    req_int(obj, "schema_version", 1, 1, "visual-prompts", errs);
    req_id(obj, "book_id", "visual-prompts", errs);
    if let Some(arr) = obj.get("entries").and_then(Json::as_arr) {
        if arr.is_empty() || arr.len() > MAX_COLLECTION_ITEMS {
            errs.push("visual-prompts.entries must have 1..=10000 items".to_string());
        }
        for (i, item) in arr.iter().enumerate() {
            let ctx = format!("visual-prompts.entries[{i}]");
            let Some(po) = item.as_obj() else {
                errs.push(format!("{ctx} must be object"));
                continue;
            };
            check_closed_keys(
                po,
                &[
                    "asset_id",
                    "page",
                    "entity_id",
                    "subject_type",
                    "anatomy_and_scale",
                    "materials_and_colors",
                    "gear_and_pose",
                    "lighting_and_mood",
                    "composition",
                    "dm_narration_cn",
                    "reconstruction_prompt_en",
                    "cannot_replace_reason",
                ],
                &[
                    "asset_id",
                    "page",
                    "entity_id",
                    "subject_type",
                    "anatomy_and_scale",
                    "materials_and_colors",
                    "gear_and_pose",
                    "lighting_and_mood",
                    "composition",
                    "dm_narration_cn",
                    "reconstruction_prompt_en",
                    "cannot_replace_reason",
                ],
                &ctx,
                errs,
            );
            req_id(po, "asset_id", &ctx, errs);
            req_int(po, "page", 1, 100_000, &ctx, errs);
            req_str(po, "entity_id", 1, &ctx, errs);
            if !matches!(
                po.get("subject_type").and_then(Json::as_str),
                Some("creature" | "npc" | "item" | "scene")
            ) {
                errs.push(format!(
                    "{ctx}.subject_type must be creature|npc|item|scene"
                ));
            }
            for k in [
                "anatomy_and_scale",
                "materials_and_colors",
                "gear_and_pose",
                "lighting_and_mood",
                "composition",
                "dm_narration_cn",
                "reconstruction_prompt_en",
            ] {
                req_str(po, k, 1, &ctx, errs);
            }
            match po.get("cannot_replace_reason") {
                Some(Json::Null) => {}
                Some(Json::Str(s)) if !s.is_empty() && s.len() <= MAX_STRING_LEN => {}
                _ => errs.push(format!(
                    "{ctx}.cannot_replace_reason must be null or non-empty string"
                )),
            }
        }
    } else if obj.contains_key("entries") {
        errs.push("visual-prompts.entries must be array".to_string());
    }
}

fn validate_map25d_schema(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    check_closed_keys(
        obj,
        &[
            "schema_version",
            "kind",
            "book_id",
            "asset_id",
            "page",
            "title",
            "grid_unit_ft",
            "ticks_per_cell",
            "north_dir",
            "levels",
            "links",
        ],
        &[
            "schema_version",
            "kind",
            "book_id",
            "asset_id",
            "page",
            "title",
            "grid_unit_ft",
            "ticks_per_cell",
            "north_dir",
            "levels",
            "links",
        ],
        "map-25d",
        errs,
    );
    req_int(obj, "schema_version", 1, 1, "map-25d", errs);
    req_id(obj, "book_id", "map-25d", errs);
    req_id(obj, "asset_id", "map-25d", errs);
    req_int(obj, "page", 1, 100_000, "map-25d", errs);
    req_str(obj, "title", 1, "map-25d", errs);
    req_int(obj, "grid_unit_ft", 1, 1000, "map-25d", errs);
    req_int(obj, "ticks_per_cell", 8, 8, "map-25d", errs);
    if !matches!(
        obj.get("north_dir").and_then(Json::as_str),
        Some("up" | "down" | "left" | "right")
    ) {
        errs.push("map-25d.north_dir must be up|down|left|right".to_string());
    }

    if let Some(lvls) = obj.get("levels").and_then(Json::as_arr) {
        if lvls.is_empty() || lvls.len() > 64 {
            errs.push("map-25d.levels must have 1..=64 items".to_string());
        }
        for (li, l) in lvls.iter().enumerate() {
            let lctx = format!("map-25d.levels[{li}]");
            let Some(lo) = l.as_obj() else {
                errs.push(format!("{lctx} must be object"));
                continue;
            };
            check_closed_keys(
                lo,
                &[
                    "id",
                    "secret",
                    "name",
                    "elevation_ft",
                    "floor_height_ft",
                    "cols",
                    "rows",
                    "rooms",
                    "walls",
                    "portals",
                    "features",
                ],
                &[
                    "id",
                    "secret",
                    "name",
                    "elevation_ft",
                    "floor_height_ft",
                    "cols",
                    "rows",
                    "rooms",
                    "walls",
                    "portals",
                    "features",
                ],
                &lctx,
                errs,
            );
            req_id(lo, "id", &lctx, errs);
            req_bool(lo, "secret", &lctx, errs);
            req_str(lo, "name", 1, &lctx, errs);
            req_int(lo, "elevation_ft", -100_000, 100_000, &lctx, errs);
            req_int(lo, "floor_height_ft", 1, 100_000, &lctx, errs);
            req_int(lo, "cols", 1, 512, &lctx, errs);
            req_int(lo, "rows", 1, 512, &lctx, errs);

            if let Some(rms) = lo.get("rooms").and_then(Json::as_arr) {
                if rms.is_empty() || rms.len() > MAX_COLLECTION_ITEMS {
                    errs.push(format!("{lctx}.rooms must have 1..=10000 items"));
                }
                for (ri, r) in rms.iter().enumerate() {
                    let rctx = format!("{lctx}.rooms[{ri}]");
                    let Some(ro) = r.as_obj() else {
                        errs.push(format!("{rctx} must be object"));
                        continue;
                    };
                    check_closed_keys(
                        ro,
                        &[
                            "id",
                            "secret",
                            "name",
                            "polygon",
                            "floor_type",
                            "light",
                            "dm_notes",
                        ],
                        &[
                            "id",
                            "secret",
                            "name",
                            "polygon",
                            "floor_type",
                            "light",
                            "dm_notes",
                        ],
                        &rctx,
                        errs,
                    );
                    let rid = req_id(ro, "id", &rctx, errs);
                    if rid == "outside" {
                        errs.push(format!("{rctx}.id forbids reserved 'outside'"));
                    }
                    req_bool(ro, "secret", &rctx, errs);
                    req_str(ro, "name", 1, &rctx, errs);
                    if !matches!(
                        ro.get("floor_type").and_then(Json::as_str),
                        Some("stone" | "wood" | "marble" | "other")
                    ) {
                        errs.push(format!("{rctx}.floor_type invalid"));
                    }
                    if !matches!(
                        ro.get("light").and_then(Json::as_str),
                        Some("bright" | "dim" | "dark" | "unknown")
                    ) {
                        errs.push(format!("{rctx}.light invalid"));
                    }
                    req_str(ro, "dm_notes", 0, &rctx, errs);
                    if let Some(poly) = ro.get("polygon").and_then(Json::as_arr) {
                        if poly.len() < 3 || poly.len() > 1024 {
                            errs.push(format!("{rctx}.polygon must have 3..=1024 points"));
                        }
                        for (vi, v) in poly.iter().enumerate() {
                            check_point(v, &format!("{rctx}.polygon[{vi}]"), errs);
                        }
                    } else if ro.contains_key("polygon") {
                        errs.push(format!("{rctx}.polygon must be array"));
                    }
                }
            } else if lo.contains_key("rooms") {
                errs.push(format!("{lctx}.rooms must be array"));
            }

            if let Some(ws) = lo.get("walls").and_then(Json::as_arr) {
                if ws.is_empty() || ws.len() > MAX_COLLECTION_ITEMS {
                    errs.push(format!("{lctx}.walls must have 1..=10000 items"));
                }
                for (wi, w) in ws.iter().enumerate() {
                    let wctx = format!("{lctx}.walls[{wi}]");
                    let Some(wo) = w.as_obj() else {
                        errs.push(format!("{wctx} must be object"));
                        continue;
                    };
                    check_closed_keys(
                        wo,
                        &["id", "secret", "from", "to", "kind"],
                        &["id", "secret", "from", "to", "kind"],
                        &wctx,
                        errs,
                    );
                    req_id(wo, "id", &wctx, errs);
                    req_bool(wo, "secret", &wctx, errs);
                    if let Some(v) = wo.get("from") {
                        check_point(v, &format!("{wctx}.from"), errs);
                    }
                    if let Some(v) = wo.get("to") {
                        check_point(v, &format!("{wctx}.to"), errs);
                    }
                    if !matches!(
                        wo.get("kind").and_then(Json::as_str),
                        Some("exterior" | "interior" | "pillar" | "railing")
                    ) {
                        errs.push(format!("{wctx}.kind invalid"));
                    }
                }
            } else if lo.contains_key("walls") {
                errs.push(format!("{lctx}.walls must be array"));
            }

            if let Some(ps) = lo.get("portals").and_then(Json::as_arr) {
                if ps.len() > MAX_COLLECTION_ITEMS {
                    errs.push(format!("{lctx}.portals exceeds limit"));
                }
                for (pi, p) in ps.iter().enumerate() {
                    let pctx = format!("{lctx}.portals[{pi}]");
                    let Some(po) = p.as_obj() else {
                        errs.push(format!("{pctx} must be object"));
                        continue;
                    };
                    check_closed_keys(
                        po,
                        &[
                            "id", "secret", "from", "to", "wall_id", "rooms", "kind", "locked",
                            "alarmed", "label",
                        ],
                        &[
                            "id", "secret", "from", "to", "wall_id", "rooms", "kind", "locked",
                            "alarmed", "label",
                        ],
                        &pctx,
                        errs,
                    );
                    req_id(po, "id", &pctx, errs);
                    let psec = req_bool(po, "secret", &pctx, errs).unwrap_or(false);
                    if let Some(v) = po.get("from") {
                        check_point(v, &format!("{pctx}.from"), errs);
                    }
                    if let Some(v) = po.get("to") {
                        check_point(v, &format!("{pctx}.to"), errs);
                    }
                    req_id(po, "wall_id", &pctx, errs);
                    if let Some(rms) = po.get("rooms").and_then(Json::as_arr) {
                        if rms.len() != 2 {
                            errs.push(format!("{pctx}.rooms must have 2 items"));
                        } else {
                            let a = rms[0].as_str().unwrap_or("");
                            let b = rms[1].as_str().unwrap_or("");
                            if !is_valid_id(a) || !is_valid_id(b) || a == b {
                                errs.push(format!("{pctx}.rooms must have 2 distinct valid ids"));
                            }
                        }
                    } else if po.contains_key("rooms") {
                        errs.push(format!("{pctx}.rooms must be array"));
                    }
                    let pkind = req_str(po, "kind", 1, &pctx, errs);
                    if !matches!(
                        pkind,
                        "door" | "double_door" | "archway" | "secret_door" | "vent"
                    ) {
                        errs.push(format!("{pctx}.kind invalid"));
                    }
                    if pkind == "secret_door" && !psec {
                        errs.push(format!("{pctx}: secret_door requires secret=true"));
                    }
                    req_bool(po, "locked", &pctx, errs);
                    req_bool(po, "alarmed", &pctx, errs);
                    req_str(po, "label", 0, &pctx, errs);
                }
            } else if lo.contains_key("portals") {
                errs.push(format!("{lctx}.portals must be array"));
            }

            if let Some(fs_arr) = lo.get("features").and_then(Json::as_arr) {
                if fs_arr.len() > MAX_COLLECTION_ITEMS {
                    errs.push(format!("{lctx}.features exceeds limit"));
                }
                for (fi, f) in fs_arr.iter().enumerate() {
                    let fctx = format!("{lctx}.features[{fi}]");
                    let Some(fo) = f.as_obj() else {
                        errs.push(format!("{fctx} must be object"));
                        continue;
                    };
                    check_closed_keys(
                        fo,
                        &["id", "secret", "rect", "kind", "label"],
                        &["id", "secret", "rect", "kind", "label"],
                        &fctx,
                        errs,
                    );
                    req_id(fo, "id", &fctx, errs);
                    let fsec = req_bool(fo, "secret", &fctx, errs).unwrap_or(false);
                    if let Some(r) = fo.get("rect").and_then(Json::as_arr) {
                        if r.len() != 4 {
                            errs.push(format!("{fctx}.rect must have 4 integers"));
                        } else {
                            match (r[0].as_i64(), r[1].as_i64(), r[2].as_i64(), r[3].as_i64()) {
                                (Some(x), Some(y), Some(w), Some(h))
                                    if (0..=4096).contains(&x)
                                        && (0..=4096).contains(&y)
                                        && (1..=4096).contains(&w)
                                        && (1..=4096).contains(&h) => {}
                                _ => errs.push(format!(
                                    "{fctx}.rect must be [0..=4096, 0..=4096, 1..=4096, 1..=4096]"
                                )),
                            }
                        }
                    } else if fo.contains_key("rect") {
                        errs.push(format!("{fctx}.rect must be array"));
                    }
                    let fkind = req_str(fo, "kind", 1, &fctx, errs);
                    if !matches!(
                        fkind,
                        "cover"
                            | "bar"
                            | "display_case"
                            | "light_source"
                            | "trap"
                            | "alarm"
                            | "skylight"
                            | "other"
                    ) {
                        errs.push(format!("{fctx}.kind invalid"));
                    }
                    if matches!(fkind, "trap" | "alarm") && !fsec {
                        errs.push(format!("{fctx}: trap/alarm requires secret=true"));
                    }
                    req_str(fo, "label", 0, &fctx, errs);
                }
            } else if lo.contains_key("features") {
                errs.push(format!("{lctx}.features must be array"));
            }
        }
    } else if obj.contains_key("levels") {
        errs.push("map-25d.levels must be array".to_string());
    }

    if let Some(lnks) = obj.get("links").and_then(Json::as_arr) {
        if lnks.len() > MAX_COLLECTION_ITEMS {
            errs.push("map-25d.links exceeds limit".to_string());
        }
        for (i, lnk) in lnks.iter().enumerate() {
            let ctx = format!("map-25d.links[{i}]");
            let Some(lo) = lnk.as_obj() else {
                errs.push(format!("{ctx} must be object"));
                continue;
            };
            check_closed_keys(
                lo,
                &[
                    "id",
                    "secret",
                    "from",
                    "to",
                    "kind",
                    "direction",
                    "dm_notes",
                ],
                &[
                    "id",
                    "secret",
                    "from",
                    "to",
                    "kind",
                    "direction",
                    "dm_notes",
                ],
                &ctx,
                errs,
            );
            req_id(lo, "id", &ctx, errs);
            req_bool(lo, "secret", &ctx, errs);
            for field in ["from", "to"] {
                let ectx = format!("{ctx}.{field}");
                if let Some(eo) = lo.get(field).and_then(Json::as_obj) {
                    check_closed_keys(
                        eo,
                        &["level", "room", "pos"],
                        &["level", "room", "pos"],
                        &ectx,
                        errs,
                    );
                    req_id(eo, "level", &ectx, errs);
                    req_id(eo, "room", &ectx, errs);
                    if let Some(v) = eo.get("pos") {
                        check_point(v, &format!("{ectx}.pos"), errs);
                    }
                } else if lo.contains_key(field) {
                    errs.push(format!("{ectx} must be object"));
                }
            }
            if !matches!(
                lo.get("kind").and_then(Json::as_str),
                Some("stairs" | "hatch" | "chute" | "ladder" | "shaft" | "vent")
            ) {
                errs.push(format!("{ctx}.kind invalid"));
            }
            if !matches!(
                lo.get("direction").and_then(Json::as_str),
                Some("both" | "forward")
            ) {
                errs.push(format!("{ctx}.direction invalid"));
            }
            req_str(lo, "dm_notes", 0, &ctx, errs);
        }
    } else if obj.contains_key("links") {
        errs.push("map-25d.links must be array".to_string());
    }
}

fn validate_topology_schema(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    check_closed_keys(
        obj,
        &[
            "schema_version",
            "kind",
            "book_id",
            "asset_id",
            "page",
            "projection",
            "nodes",
            "edges",
            "dm_notes",
        ],
        &[
            "schema_version",
            "kind",
            "book_id",
            "asset_id",
            "page",
            "projection",
            "nodes",
            "edges",
            "dm_notes",
        ],
        "map-topology",
        errs,
    );
    req_int(obj, "schema_version", 1, 1, "map-topology", errs);
    req_id(obj, "book_id", "map-topology", errs);
    req_id(obj, "asset_id", "map-topology", errs);
    req_int(obj, "page", 1, 100_000, "map-topology", errs);
    if !matches!(
        obj.get("projection").and_then(Json::as_str),
        Some("isometric" | "regional" | "grid" | "diagram" | "other")
    ) {
        errs.push("map-topology.projection invalid".to_string());
    }
    req_str(obj, "dm_notes", 0, "map-topology", errs);

    if let Some(ns) = obj.get("nodes").and_then(Json::as_arr) {
        if ns.is_empty() || ns.len() > MAX_COLLECTION_ITEMS {
            errs.push("map-topology.nodes must have 1..=10000 items".to_string());
        }
        for (i, n) in ns.iter().enumerate() {
            let ctx = format!("map-topology.nodes[{i}]");
            let Some(no) = n.as_obj() else {
                errs.push(format!("{ctx} must be object"));
                continue;
            };
            check_closed_keys(
                no,
                &[
                    "id",
                    "secret",
                    "name",
                    "level",
                    "elevation_ft",
                    "external",
                    "dm_notes",
                ],
                &[
                    "id",
                    "secret",
                    "name",
                    "level",
                    "elevation_ft",
                    "external",
                    "dm_notes",
                ],
                &ctx,
                errs,
            );
            req_id(no, "id", &ctx, errs);
            req_bool(no, "secret", &ctx, errs);
            req_str(no, "name", 1, &ctx, errs);
            match no.get("level") {
                Some(Json::Null) => {}
                Some(Json::Str(s)) if is_valid_id(s) => {}
                _ => errs.push(format!("{ctx}.level must be valid id or null")),
            }
            match no.get("elevation_ft") {
                Some(Json::Null) => {}
                Some(Json::Int(v)) if (-100_000..=100_000).contains(v) => {}
                _ => errs.push(format!("{ctx}.elevation_ft must be int or null")),
            }
            match no.get("external") {
                Some(Json::Null) => {}
                Some(Json::Obj(eo)) => {
                    let ectx = format!("{ctx}.external");
                    check_closed_keys(
                        eo,
                        &["asset_id", "node_id"],
                        &["asset_id", "node_id"],
                        &ectx,
                        errs,
                    );
                    req_id(eo, "asset_id", &ectx, errs);
                    req_id(eo, "node_id", &ectx, errs);
                }
                _ => errs.push(format!("{ctx}.external must be object or null")),
            }
            req_str(no, "dm_notes", 0, &ctx, errs);
        }
    } else if obj.contains_key("nodes") {
        errs.push("map-topology.nodes must be array".to_string());
    }

    if let Some(es) = obj.get("edges").and_then(Json::as_arr) {
        if es.len() > MAX_COLLECTION_ITEMS {
            errs.push("map-topology.edges exceeds limit".to_string());
        }
        for (i, e) in es.iter().enumerate() {
            let ctx = format!("map-topology.edges[{i}]");
            let Some(eo) = e.as_obj() else {
                errs.push(format!("{ctx} must be object"));
                continue;
            };
            check_closed_keys(
                eo,
                &[
                    "id",
                    "secret",
                    "from",
                    "to",
                    "kind",
                    "direction",
                    "delta_ft",
                    "dm_notes",
                ],
                &[
                    "id",
                    "secret",
                    "from",
                    "to",
                    "kind",
                    "direction",
                    "delta_ft",
                    "dm_notes",
                ],
                &ctx,
                errs,
            );
            req_id(eo, "id", &ctx, errs);
            req_bool(eo, "secret", &ctx, errs);
            req_id(eo, "from", &ctx, errs);
            req_id(eo, "to", &ctx, errs);
            if !matches!(
                eo.get("kind").and_then(Json::as_str),
                Some("passage" | "stairs" | "route" | "portal" | "relation" | "other")
            ) {
                errs.push(format!("{ctx}.kind invalid"));
            }
            if !matches!(
                eo.get("direction").and_then(Json::as_str),
                Some("both" | "forward")
            ) {
                errs.push(format!("{ctx}.direction invalid"));
            }
            match eo.get("delta_ft") {
                Some(Json::Null) => {}
                Some(Json::Int(v)) if (-100_000..=100_000).contains(v) => {}
                _ => errs.push(format!("{ctx}.delta_ft must be int or null")),
            }
            req_str(eo, "dm_notes", 0, &ctx, errs);
        }
    } else if obj.contains_key("edges") {
        errs.push("map-topology.edges must be array".to_string());
    }
}

fn validate_handout_schema(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    check_closed_keys(
        obj,
        &[
            "schema_version",
            "kind",
            "book_id",
            "asset_id",
            "page",
            "language",
            "verbatim_text",
            "final_lf",
            "line_count",
            "text_sha256",
            "layout_required",
            "dm_clue_mapping",
        ],
        &[
            "schema_version",
            "kind",
            "book_id",
            "asset_id",
            "page",
            "language",
            "verbatim_text",
            "final_lf",
            "line_count",
            "text_sha256",
            "layout_required",
            "dm_clue_mapping",
        ],
        "handout-text",
        errs,
    );
    req_int(obj, "schema_version", 1, 1, "handout-text", errs);
    req_id(obj, "book_id", "handout-text", errs);
    req_id(obj, "asset_id", "handout-text", errs);
    req_int(obj, "page", 1, 100_000, "handout-text", errs);
    req_str(obj, "language", 1, "handout-text", errs);
    req_bool(obj, "final_lf", "handout-text", errs);
    req_int(obj, "line_count", 1, 10_000, "handout-text", errs);
    req_sha(obj, "text_sha256", "handout-text", errs);
    req_bool(obj, "layout_required", "handout-text", errs);

    if let Some(lines) = obj.get("verbatim_text").and_then(Json::as_arr) {
        if lines.is_empty() || lines.len() > MAX_COLLECTION_ITEMS {
            errs.push("handout-text.verbatim_text must have 1..=10000 lines".to_string());
        }
        for (i, l) in lines.iter().enumerate() {
            match l.as_str() {
                Some(s) if s.len() <= MAX_STRING_LEN && is_no_newline(s) => {}
                _ => errs.push(format!(
                    "handout-text.verbatim_text[{i}] must be string without CR/LF"
                )),
            }
        }
    } else if obj.contains_key("verbatim_text") {
        errs.push("handout-text.verbatim_text must be array".to_string());
    }

    if let Some(clues) = obj.get("dm_clue_mapping").and_then(Json::as_arr) {
        if clues.len() > MAX_COLLECTION_ITEMS {
            errs.push("handout-text.dm_clue_mapping exceeds limit".to_string());
        }
        for (i, c) in clues.iter().enumerate() {
            let ctx = format!("handout-text.dm_clue_mapping[{i}]");
            let Some(co) = c.as_obj() else {
                errs.push(format!("{ctx} must be object"));
                continue;
            };
            check_closed_keys(
                co,
                &["first", "last", "note"],
                &["first", "last", "note"],
                &ctx,
                errs,
            );
            req_int(co, "first", 1, 10_000, &ctx, errs);
            req_int(co, "last", 1, 10_000, &ctx, errs);
            req_str(co, "note", 1, &ctx, errs);
        }
    } else if obj.contains_key("dm_clue_mapping") {
        errs.push("handout-text.dm_clue_mapping must be array".to_string());
    }
}

// ---------------------------------------------------------------------------
// Exact i64 Integer Geometry & Semantic Validation
// ---------------------------------------------------------------------------

fn pt(v: &Json) -> Option<[i64; 2]> {
    let a = v.as_arr()?;
    if a.len() == 2 {
        Some([a[0].as_i64()?, a[1].as_i64()?])
    } else {
        None
    }
}

fn cross2(a: [i64; 2], b: [i64; 2], c: [i64; 2]) -> i64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn point_on_segment(p: [i64; 2], a: [i64; 2], b: [i64; 2]) -> bool {
    if cross2(a, b, p) != 0 {
        return false;
    }
    p[0] >= a[0].min(b[0])
        && p[0] <= a[0].max(b[0])
        && p[1] >= a[1].min(b[1])
        && p[1] <= a[1].max(b[1])
}

fn segments_properly_intersect(a: [i64; 2], b: [i64; 2], c: [i64; 2], d: [i64; 2]) -> bool {
    let d1 = cross2(a, b, c);
    let d2 = cross2(a, b, d);
    let d3 = cross2(c, d, a);
    let d4 = cross2(c, d, b);
    ((d1 > 0 && d2 < 0) || (d1 < 0 && d2 > 0)) && ((d3 > 0 && d4 < 0) || (d3 < 0 && d4 > 0))
}

fn segments_overlap_collinear(a: [i64; 2], b: [i64; 2], c: [i64; 2], d: [i64; 2]) -> bool {
    if cross2(a, b, c) != 0 || cross2(a, b, d) != 0 {
        return false;
    }
    let (a0, a1) = if a <= b { (a, b) } else { (b, a) };
    let (c0, c1) = if c <= d { (c, d) } else { (d, c) };
    a0.max(c0) < a1.min(c1)
}

fn polygon_signed_area2(poly: &[[i64; 2]]) -> i64 {
    let n = poly.len();
    let mut sum = 0i64;
    for i in 0..n {
        let p = poly[i];
        let q = poly[(i + 1) % n];
        sum += p[0] * q[1] - q[0] * p[1];
    }
    sum
}

fn polygon_is_simple(poly: &[[i64; 2]]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    for i in 0..n {
        if poly[i] == poly[(i + 1) % n] {
            return false;
        }
    }
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        for j in (i + 1)..n {
            let c = poly[j];
            let d = poly[(j + 1) % n];
            let adjacent = j == i + 1 || (i == 0 && j == n - 1);
            if adjacent {
                if segments_overlap_collinear(a, b, c, d) {
                    return false;
                }
                continue;
            }
            if segments_properly_intersect(a, b, c, d)
                || point_on_segment(c, a, b)
                || point_on_segment(d, a, b)
                || point_on_segment(a, c, d)
                || point_on_segment(b, c, d)
            {
                return false;
            }
        }
    }
    true
}

fn point_strictly_inside_poly_2x(px2: i64, py2: i64, poly: &[[i64; 2]]) -> bool {
    let n = poly.len();
    for i in 0..n {
        let ax = poly[i][0] * 2;
        let ay = poly[i][1] * 2;
        let bx = poly[(i + 1) % n][0] * 2;
        let by = poly[(i + 1) % n][1] * 2;
        let cross = (bx - ax) * (py2 - ay) - (by - ay) * (px2 - ax);
        if cross == 0
            && px2 >= ax.min(bx)
            && px2 <= ax.max(bx)
            && py2 >= ay.min(by)
            && py2 <= ay.max(by)
        {
            return false;
        }
    }
    let mut inside = false;
    for i in 0..n {
        let ax = poly[i][0] * 2;
        let ay = poly[i][1] * 2;
        let bx = poly[(i + 1) % n][0] * 2;
        let by = poly[(i + 1) % n][1] * 2;
        if (ay > py2) != (by > py2) {
            let dy = by - ay;
            let lhs = (px2 - ax) * dy;
            let rhs = (py2 - ay) * (bx - ax);
            if if dy > 0 { lhs < rhs } else { lhs > rhs } {
                inside = !inside;
            }
        }
    }
    inside
}

fn gcd_i128(mut a: i128, mut b: i128) -> i128 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    if a == 0 {
        1
    } else {
        a
    }
}

fn reduce_frac(num: i128, den: i128) -> (i128, i128) {
    let (n, d) = if den < 0 { (-num, -den) } else { (num, den) };
    let g = gcd_i128(n, d);
    (n / g, d / g)
}

fn point_in_or_on_poly_scaled(px: i128, py: i128, scale: i128, poly: &[[i64; 2]]) -> bool {
    let n = poly.len();
    for i in 0..n {
        let ax0 = poly[i][0] as i128;
        let ay0 = poly[i][1] as i128;
        let bx0 = poly[(i + 1) % n][0] as i128;
        let by0 = poly[(i + 1) % n][1] as i128;
        let ex = bx0 - ax0;
        let ey = by0 - ay0;
        let ax = ax0 * scale;
        let ay = ay0 * scale;
        let bx = bx0 * scale;
        let by = by0 * scale;
        let cross = ex * (py - ay) - ey * (px - ax);
        if cross == 0
            && px >= ax.min(bx)
            && px <= ax.max(bx)
            && py >= ay.min(by)
            && py <= ay.max(by)
        {
            return true;
        }
    }
    let mut inside = false;
    for i in 0..n {
        let ax0 = poly[i][0] as i128;
        let ay0 = poly[i][1] as i128;
        let bx0 = poly[(i + 1) % n][0] as i128;
        let by0 = poly[(i + 1) % n][1] as i128;
        let ax = ax0 * scale;
        let ay = ay0 * scale;
        let by = by0 * scale;
        if (ay > py) != (by > py) {
            let ex = bx0 - ax0;
            let ey = by0 - ay0;
            let lhs = (px - ax) * ey;
            let rhs = (py - ay) * ex;
            let hit = if ey > 0 { lhs < rhs } else { lhs > rhs };
            if hit {
                inside = !inside;
            }
        }
    }
    inside
}

fn point_in_or_on_poly_2x(px2: i64, py2: i64, poly: &[[i64; 2]]) -> bool {
    point_in_or_on_poly_scaled(px2 as i128, py2 as i128, 2, poly)
}

fn segment_covered_by_public_rooms(a: [i64; 2], b: [i64; 2], pub_polys: &[&[[i64; 2]]]) -> bool {
    let ax = a[0] as i128;
    let ay = a[1] as i128;
    let bx = b[0] as i128;
    let by = b[1] as i128;
    let dx = bx - ax;
    let dy = by - ay;
    if !pub_polys
        .iter()
        .any(|poly| point_in_or_on_poly_scaled(ax, ay, 1, poly))
        || !pub_polys
            .iter()
            .any(|poly| point_in_or_on_poly_scaled(bx, by, 1, poly))
    {
        return false;
    }
    let mut splits: Vec<(i128, i128)> = vec![(0, 1), (1, 1)];
    for poly in pub_polys {
        let n = poly.len();
        for i in 0..n {
            let p = poly[i];
            let q = poly[(i + 1) % n];
            if point_on_segment(p, a, b) {
                let (num, den) = if dx != 0 {
                    ((p[0] as i128) - ax, dx)
                } else {
                    ((p[1] as i128) - ay, dy)
                };
                let (rn, rd) = reduce_frac(num, den);
                if rn >= 0 && rn <= rd {
                    splits.push((rn, rd));
                }
            }
            let px = p[0] as i128;
            let py = p[1] as i128;
            let ex = (q[0] as i128) - px;
            let ey = (q[1] as i128) - py;
            let denom = dx * ey - dy * ex;
            if denom != 0 {
                let t_num = (px - ax) * ey - (py - ay) * ex;
                let u_num = (px - ax) * dy - (py - ay) * dx;
                let (tn, un, dn) = if denom < 0 {
                    (-t_num, -u_num, -denom)
                } else {
                    (t_num, u_num, denom)
                };
                if tn >= 0 && tn <= dn && un >= 0 && un <= dn {
                    splits.push(reduce_frac(tn, dn));
                }
            }
        }
    }
    splits.sort_by(|&(n1, d1), &(n2, d2)| (n1 * d2).cmp(&(n2 * d1)));
    splits.dedup_by(|(n1, d1), (n2, d2)| *n1 * *d2 == *n2 * *d1);
    for win in splits.windows(2) {
        let (n1, d1) = win[0];
        let (n2, d2) = win[1];
        let (mn, md) = reduce_frac(n1 * d2 + n2 * d1, 2 * d1 * d2);
        let mx = ax * md + dx * mn;
        let my = ay * md + dy * mn;
        if !pub_polys
            .iter()
            .any(|poly| point_in_or_on_poly_scaled(mx, my, md, poly))
        {
            return false;
        }
    }
    true
}

fn polygons_overlap_interior(a: &[[i64; 2]], b: &[[i64; 2]]) -> bool {
    for i in 0..a.len() {
        let a0 = a[i];
        let a1 = a[(i + 1) % a.len()];
        for j in 0..b.len() {
            if segments_properly_intersect(a0, a1, b[j], b[(j + 1) % b.len()]) {
                return true;
            }
        }
    }
    for i in 0..a.len() {
        let p = a[i];
        let q = a[(i + 1) % a.len()];
        if point_strictly_inside_poly_2x(p[0] * 2, p[1] * 2, b)
            || point_strictly_inside_poly_2x(p[0] + q[0], p[1] + q[1], b)
        {
            return true;
        }
    }
    for i in 0..b.len() {
        let p = b[i];
        let q = b[(i + 1) % b.len()];
        if point_strictly_inside_poly_2x(p[0] * 2, p[1] * 2, a)
            || point_strictly_inside_poly_2x(p[0] + q[0], p[1] + q[1], a)
        {
            return true;
        }
    }
    if a.len() == b.len() {
        let sa: BTreeSet<[i64; 2]> = a.iter().copied().collect();
        let sb: BTreeSet<[i64; 2]> = b.iter().copied().collect();
        if sa == sb {
            return true;
        }
    }
    false
}

fn segment_on_poly_boundary(a: [i64; 2], b: [i64; 2], poly: &[[i64; 2]]) -> bool {
    let n = poly.len();
    for i in 0..n {
        let p = poly[i];
        let q = poly[(i + 1) % n];
        if point_on_segment(a, p, q) && point_on_segment(b, p, q) {
            return true;
        }
    }
    false
}

pub fn validate_semantic(doc: &Json) -> Vec<String> {
    let mut errs = Vec::new();
    let Some(obj) = doc.as_obj() else { return errs };
    if !obj.contains_key("kind") && obj.contains_key("schema_version") {
        validate_manifest_v2_semantic(obj, &mut errs);
    } else if let Some(kind) = obj.get("kind").and_then(Json::as_str) {
        match kind {
            "visual-prompts" => {
                let mut seen = BTreeSet::new();
                if let Some(entries) = obj.get("entries").and_then(Json::as_arr) {
                    for e in entries {
                        if let Some(aid) = e
                            .as_obj()
                            .and_then(|o| o.get("asset_id"))
                            .and_then(Json::as_str)
                        {
                            if !seen.insert(aid) {
                                errs.push(format!(
                                    "visual-prompts duplicate entry for asset_id `{aid}`"
                                ));
                            }
                        }
                    }
                }
            }
            "map-25d" => validate_map25d_semantic(obj, &mut errs),
            "map-topology" => validate_topology_semantic(obj, &mut errs),
            "handout-text" => validate_handout_semantic(obj, &mut errs),
            _ => {}
        }
    }
    errs
}

fn validate_manifest_v2_semantic(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    let source_pages = obj.get("source_pages").and_then(Json::as_i64).unwrap_or(0);
    let files = obj.get("files").and_then(Json::as_obj);
    let assets = obj.get("assets").and_then(Json::as_arr);
    let images = obj.get("images").and_then(Json::as_arr);

    let mut img_by_id: BTreeMap<&str, &BTreeMap<String, Json>> = BTreeMap::new();
    if let Some(imgs) = images {
        for im in imgs {
            let Some(io) = im.as_obj() else { continue };
            let iid = io.get("id").and_then(Json::as_str).unwrap_or("");
            if img_by_id.insert(iid, io).is_some() {
                errs.push(format!("duplicate image.id `{iid}`"));
            }
            let page = io.get("page").and_then(Json::as_i64).unwrap_or(0);
            if page > source_pages {
                errs.push(format!(
                    "image `{iid}` page {page} > source_pages {source_pages}"
                ));
            }
            if let (Some(f), Some(p)) = (files, io.get("path").and_then(Json::as_str)) {
                match f.get(p).and_then(Json::as_obj) {
                    None => errs.push(format!("image `{iid}` path `{p}` missing from files")),
                    Some(fe) => {
                        let fbytes = fe.get("bytes").and_then(Json::as_i64).unwrap_or(-1);
                        let ibytes = io.get("bytes").and_then(Json::as_i64).unwrap_or(-2);
                        if fbytes != ibytes {
                            errs.push(format!(
                                "image `{iid}` bytes ({ibytes}) != files[{p}].bytes ({fbytes})"
                            ));
                        }
                    }
                }
            }
            for opt_p in ["dm_path", "player_path", "native_player_path"] {
                if let (Some(f), Some(p)) = (files, io.get(opt_p).and_then(Json::as_str)) {
                    if !f.contains_key(p) {
                        errs.push(format!("image `{iid}` {opt_p} `{p}` missing from files"));
                    }
                }
            }
        }
    }

    let mut asset_ids = BTreeSet::new();
    let mut player_ids = BTreeSet::new();
    let mut asset_to_imgs: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();

    if let Some(as_arr) = assets {
        for a in as_arr {
            let Some(ao) = a.as_obj() else { continue };
            let aid = ao.get("id").and_then(Json::as_str).unwrap_or("");
            if !asset_ids.insert(aid) {
                errs.push(format!("duplicate asset.id `{aid}`"));
            }
            let page = ao.get("page").and_then(Json::as_i64).unwrap_or(0);
            if page > source_pages {
                errs.push(format!(
                    "asset `{aid}` page {page} > source_pages {source_pages}"
                ));
            }
            if let (Some(f), Some(p)) = (files, ao.get("path").and_then(Json::as_str)) {
                if !f.contains_key(p) {
                    errs.push(format!("asset `{aid}` path `{p}` missing from files"));
                }
            }
            if let Some(srcs) = ao.get("sources").and_then(Json::as_arr) {
                let mut seen_src = Vec::new();
                for (si, s) in srcs.iter().enumerate() {
                    if seen_src.contains(&s) {
                        errs.push(format!("asset `{aid}` duplicate source entry at [{si}]"));
                    } else {
                        seen_src.push(s);
                    }
                    if let Some(so) = s.as_obj() {
                        let spage = so.get("page").and_then(Json::as_i64).unwrap_or(0);
                        if spage > source_pages {
                            errs.push(format!(
                                "asset `{aid}`.sources[{si}].page {spage} > source_pages {source_pages}"
                            ));
                        }
                        if let Some(bx) = so.get("box").and_then(Json::as_arr) {
                            if bx.len() == 4 {
                                let x0 = bx[0].as_i64().unwrap_or(0);
                                let y0 = bx[1].as_i64().unwrap_or(0);
                                let x1 = bx[2].as_i64().unwrap_or(0);
                                let y1 = bx[3].as_i64().unwrap_or(0);
                                if x0 >= x1 || y0 >= y1 {
                                    errs.push(format!(
                                        "asset `{aid}`.sources[{si}].box must satisfy x0<x1 and y0<y1"
                                    ));
                                }
                            }
                        }
                    }
                }
            }

            let asset_img_ids: BTreeSet<&str> = ao
                .get("image_ids")
                .and_then(Json::as_arr)
                .map(|arr| arr.iter().filter_map(Json::as_str).collect())
                .unwrap_or_default();
            for iid in &asset_img_ids {
                match img_by_id.get(iid) {
                    Some(io) => {
                        if io.get("asset_id").and_then(Json::as_str) != Some(aid) {
                            errs.push(format!("image `{iid}` asset_id != `{aid}`"));
                        }
                    }
                    None => errs.push(format!("asset `{aid}` references unknown image `{iid}`")),
                }
            }
            asset_to_imgs.insert(aid, asset_img_ids.clone());

            if let Some(po) = ao.get("player").and_then(Json::as_obj) {
                let pid = po.get("id").and_then(Json::as_str).unwrap_or("");
                if !player_ids.insert(pid) {
                    errs.push(format!("duplicate player permit id `{pid}`"));
                }
                if po.get("format").and_then(Json::as_str) == Some("webp") {
                    if let Some(img_id) = po.get("image_id").and_then(Json::as_str) {
                        if !asset_img_ids.contains(img_id) {
                            errs.push(format!(
                                "asset `{aid}` webp permit image_id `{img_id}` not in asset.image_ids"
                            ));
                        }
                        match img_by_id.get(img_id) {
                            Some(io) => {
                                if io.get("asset_id").and_then(Json::as_str) != Some(aid) {
                                    errs.push(format!(
                                        "asset `{aid}` webp permit image_id `{img_id}` belongs to another asset"
                                    ));
                                }
                                if io.get("visibility").and_then(Json::as_str) != Some("player") {
                                    errs.push(format!(
                                        "asset `{aid}` webp permit image_id `{img_id}` is not visibility='player'"
                                    ));
                                }
                                if let (Some(f), Some(p)) =
                                    (files, io.get("path").and_then(Json::as_str))
                                {
                                    if let Some(fsha) = f
                                        .get(p)
                                        .and_then(Json::as_obj)
                                        .and_then(|fo| fo.get("sha256"))
                                        .and_then(Json::as_str)
                                    {
                                        if po.get("output_sha256").and_then(Json::as_str)
                                            != Some(fsha)
                                        {
                                            errs.push(format!(
                                                "asset `{aid}` webp permit output_sha256 != files[{p}].sha256"
                                            ));
                                        }
                                    }
                                }
                            }
                            None => errs.push(format!(
                                "asset `{aid}` webp permit image_id `{img_id}` missing from images[]"
                            )),
                        }
                    }
                }
            }
        }
    }

    if let Some(as_arr) = assets {
        for a in as_arr {
            let Some(ao) = a.as_obj() else { continue };
            let aid = ao.get("id").and_then(Json::as_str).unwrap_or("");
            if let Some(po) = ao.get("player").and_then(Json::as_obj) {
                let pid = po.get("id").and_then(Json::as_str).unwrap_or("");
                if asset_ids.contains(pid) {
                    let allowed_native = pid == aid
                        && po.get("format").and_then(Json::as_str) == Some("webp")
                        && po
                            .get("image_id")
                            .and_then(Json::as_str)
                            .and_then(|iid| img_by_id.get(iid))
                            .is_some_and(|io| io.contains_key("native_player_path"));
                    if !allowed_native {
                        errs.push(format!(
                            "asset `{aid}` player.id `{pid}` collides with an asset.id"
                        ));
                    }
                }
            }
        }
    }

    type AssetImageEntry<'a> = (&'a str, &'a BTreeMap<String, Json>);
    let mut img_by_asset_path: BTreeMap<(&str, &str), AssetImageEntry<'_>> = BTreeMap::new();
    let mut seen_img_paths: BTreeSet<&str> = BTreeSet::new();
    for (iid, io) in &img_by_id {
        let aid = io.get("asset_id").and_then(Json::as_str).unwrap_or("");
        let path = io.get("path").and_then(Json::as_str).unwrap_or("");
        if !path.is_empty() && !seen_img_paths.insert(path) {
            errs.push(format!("duplicate image path `{path}` (image `{iid}`)"));
        }
        img_by_asset_path.insert((aid, path), (*iid, *io));
    }

    for (iid, io) in &img_by_id {
        let aid = io.get("asset_id").and_then(Json::as_str).unwrap_or("");
        if asset_ids.contains(iid) && *iid != aid {
            errs.push(format!("image `{iid}` collides with another asset's id"));
        }
        match asset_to_imgs.get(aid) {
            None => errs.push(format!("image `{iid}` references unknown asset_id `{aid}`")),
            Some(set) if !set.contains(iid) => errs.push(format!(
                "image `{iid}` is not listed in asset `{aid}`.image_ids"
            )),
            _ => {}
        }
        let vis = io.get("visibility").and_then(Json::as_str).unwrap_or("");
        let path = io.get("path").and_then(Json::as_str).unwrap_or("");
        if let Some(pp) = io.get("player_path").and_then(Json::as_str) {
            if vis != "dm_only" {
                errs.push(format!(
                    "image `{iid}` has player_path but visibility is `{vis}` (expected dm_only)"
                ));
            }
            match img_by_asset_path.get(&(aid, pp)) {
                None => errs.push(format!(
                    "image `{iid}` player_path `{pp}` has no paired image in asset `{aid}`"
                )),
                Some((peer_id, peer)) => {
                    if peer.get("visibility").and_then(Json::as_str) != Some("player") {
                        errs.push(format!(
                            "image `{iid}` player_path peer `{peer_id}` must have visibility='player'"
                        ));
                    }
                    if peer.get("dm_path").and_then(Json::as_str) != Some(path) {
                        errs.push(format!(
                            "image `{iid}` player_path peer `{peer_id}` missing reciprocal dm_path `{path}`"
                        ));
                    }
                }
            }
        }
        if let Some(dp) = io.get("dm_path").and_then(Json::as_str) {
            if vis != "player" {
                errs.push(format!(
                    "image `{iid}` has dm_path but visibility is `{vis}` (expected player)"
                ));
            }
            match img_by_asset_path.get(&(aid, dp)) {
                None => errs.push(format!(
                    "image `{iid}` dm_path `{dp}` has no paired image in asset `{aid}`"
                )),
                Some((peer_id, peer)) => {
                    if peer.get("visibility").and_then(Json::as_str) != Some("dm_only") {
                        errs.push(format!(
                            "image `{iid}` dm_path peer `{peer_id}` must have visibility='dm_only'"
                        ));
                    }
                    if peer.get("player_path").and_then(Json::as_str) != Some(path) {
                        errs.push(format!(
                            "image `{iid}` dm_path peer `{peer_id}` missing reciprocal player_path `{path}`"
                        ));
                    }
                }
            }
        }
    }
}

fn validate_map25d_semantic(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    let tpc = obj
        .get("ticks_per_cell")
        .and_then(Json::as_i64)
        .unwrap_or(8);
    let mut level_ids = BTreeSet::new();
    type LevelMeta<'a> = (bool, i64, i64, BTreeMap<&'a str, (bool, Vec<[i64; 2]>)>);
    let mut level_meta: BTreeMap<&str, LevelMeta<'_>> = BTreeMap::new();

    if let Some(lvls) = obj.get("levels").and_then(Json::as_arr) {
        for l in lvls {
            let Some(lo) = l.as_obj() else { continue };
            let lid = lo.get("id").and_then(Json::as_str).unwrap_or("");
            if !level_ids.insert(lid) {
                errs.push(format!("map-25d duplicate level id `{lid}`"));
            }
            let lsec = lo.get("secret").and_then(Json::as_bool).unwrap_or(false);
            let max_x = lo.get("cols").and_then(Json::as_i64).unwrap_or(0) * tpc;
            let max_y = lo.get("rows").and_then(Json::as_i64).unwrap_or(0) * tpc;

            let mut room_polys: Vec<(&str, bool, Vec<[i64; 2]>)> = Vec::new();
            let mut room_sec: BTreeMap<&str, (bool, Vec<[i64; 2]>)> = BTreeMap::new();
            let mut room_idx: BTreeMap<&str, usize> = BTreeMap::new();

            if let Some(rms) = lo.get("rooms").and_then(Json::as_arr) {
                for r in rms {
                    let Some(ro) = r.as_obj() else { continue };
                    let rid = ro.get("id").and_then(Json::as_str).unwrap_or("");
                    let rsec = ro.get("secret").and_then(Json::as_bool).unwrap_or(false);
                    let poly: Vec<[i64; 2]> = ro
                        .get("polygon")
                        .and_then(Json::as_arr)
                        .map(|a| a.iter().filter_map(pt).collect())
                        .unwrap_or_default();
                    if room_sec.insert(rid, (rsec, poly.clone())).is_some() {
                        errs.push(format!("level `{lid}` duplicate room id `{rid}`"));
                    }
                    for &[x, y] in &poly {
                        if x < 0 || x > max_x || y < 0 || y > max_y {
                            errs.push(format!(
                                "level `{lid}` room `{rid}` vertex [{x},{y}] exceeds bounds [{max_x},{max_y}]"
                            ));
                        }
                    }
                    if !polygon_is_simple(&poly) {
                        errs.push(format!(
                            "level `{lid}` room `{rid}` polygon is self-intersecting or degenerate"
                        ));
                    } else if polygon_signed_area2(&poly) <= 0 {
                        errs.push(format!(
                            "level `{lid}` room `{rid}` polygon must be clockwise"
                        ));
                    }
                    room_idx.insert(rid, room_polys.len());
                    room_polys.push((rid, rsec, poly));
                }
            }

            for i in 0..room_polys.len() {
                for j in (i + 1)..room_polys.len() {
                    if polygons_overlap_interior(&room_polys[i].2, &room_polys[j].2) {
                        errs.push(format!(
                            "level `{lid}` rooms `{}` and `{}` overlap",
                            room_polys[i].0, room_polys[j].0
                        ));
                    }
                }
            }

            let pub_polys: Vec<&[[i64; 2]]> = room_polys
                .iter()
                .filter(|(_, sec, _)| !*sec)
                .map(|(_, _, p)| p.as_slice())
                .collect();

            let mut walls: BTreeMap<&str, ([i64; 2], [i64; 2])> = BTreeMap::new();
            if let Some(ws) = lo.get("walls").and_then(Json::as_arr) {
                for w in ws {
                    let Some(wo) = w.as_obj() else { continue };
                    let wid = wo.get("id").and_then(Json::as_str).unwrap_or("");
                    let wsec = wo.get("secret").and_then(Json::as_bool).unwrap_or(false);
                    if let (Some(a), Some(b)) =
                        (wo.get("from").and_then(pt), wo.get("to").and_then(pt))
                    {
                        if walls.insert(wid, (a, b)).is_some() {
                            errs.push(format!("level `{lid}` duplicate wall id `{wid}`"));
                        }
                        if a == b {
                            errs.push(format!("level `{lid}` wall `{wid}` has zero length"));
                        }
                        for [x, y] in [a, b] {
                            if x < 0 || x > max_x || y < 0 || y > max_y {
                                errs.push(format!(
                                    "level `{lid}` wall `{wid}` point [{x},{y}] exceeds bounds"
                                ));
                            }
                        }
                        if !lsec
                            && !wsec
                            && !pub_polys.is_empty()
                            && a != b
                            && !segment_covered_by_public_rooms(a, b, &pub_polys)
                        {
                            errs.push(format!(
                                "level `{lid}` public wall `{wid}` extends outside public rooms"
                            ));
                        }
                    }
                }
            }

            let mut portal_ids = BTreeSet::new();
            type WallPortalSpan<'a> = (&'a str, [i64; 2], [i64; 2]);
            let mut portals_by_wall: BTreeMap<&str, Vec<WallPortalSpan<'_>>> = BTreeMap::new();
            if let Some(ps) = lo.get("portals").and_then(Json::as_arr) {
                for p in ps {
                    let Some(po) = p.as_obj() else { continue };
                    let pid = po.get("id").and_then(Json::as_str).unwrap_or("");
                    if !portal_ids.insert(pid) {
                        errs.push(format!("level `{lid}` duplicate portal id `{pid}`"));
                    }
                    let psec = po.get("secret").and_then(Json::as_bool).unwrap_or(false);
                    let wid = po.get("wall_id").and_then(Json::as_str).unwrap_or("");
                    if let (Some(pa), Some(pb)) =
                        (po.get("from").and_then(pt), po.get("to").and_then(pt))
                    {
                        if pa == pb {
                            errs.push(format!("level `{lid}` portal `{pid}` has zero length"));
                        }
                        match walls.get(wid) {
                            None => errs.push(format!(
                                "level `{lid}` portal `{pid}` references unknown wall `{wid}`"
                            )),
                            Some(&(wa, wb)) => {
                                if !point_on_segment(pa, wa, wb) || !point_on_segment(pb, wa, wb) {
                                    errs.push(format!(
                                        "level `{lid}` portal `{pid}` not collinear/contained on wall `{wid}`"
                                    ));
                                } else if pa != pb {
                                    let list = portals_by_wall.entry(wid).or_default();
                                    for &(prev_id, prev_a, prev_b) in list.iter() {
                                        if segments_overlap_collinear(pa, pb, prev_a, prev_b) {
                                            errs.push(format!(
                                                "level `{lid}` portals `{prev_id}` and `{pid}` overlap on wall `{wid}`"
                                            ));
                                        }
                                    }
                                    list.push((pid, pa, pb));
                                }
                            }
                        }
                        if let Some(rms) = po.get("rooms").and_then(Json::as_arr) {
                            for r in rms {
                                let Some(r_id) = r.as_str() else { continue };
                                if r_id == "outside" {
                                    continue;
                                }
                                match room_idx.get(r_id) {
                                    None => errs.push(format!(
                                        "level `{lid}` portal `{pid}` references unknown room `{r_id}`"
                                    )),
                                    Some(&idx) => {
                                        let (_, rsec, ref poly) = room_polys[idx];
                                        if rsec && !psec {
                                            errs.push(format!(
                                                "level `{lid}` public portal `{pid}` connects to secret room `{r_id}`"
                                            ));
                                        }
                                        if !segment_on_poly_boundary(pa, pb, poly) {
                                            errs.push(format!(
                                                "level `{lid}` portal `{pid}` does not lie on boundary of adjacent room `{r_id}`"
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let mut feat_ids = BTreeSet::new();
            if let Some(fs_arr) = lo.get("features").and_then(Json::as_arr) {
                for f in fs_arr {
                    let Some(fo) = f.as_obj() else { continue };
                    let fid = fo.get("id").and_then(Json::as_str).unwrap_or("");
                    if !feat_ids.insert(fid) {
                        errs.push(format!("level `{lid}` duplicate feature id `{fid}`"));
                    }
                    if let Some(r) = fo.get("rect").and_then(Json::as_arr) {
                        if r.len() == 4 {
                            if let (Some(x), Some(y), Some(w), Some(h)) =
                                (r[0].as_i64(), r[1].as_i64(), r[2].as_i64(), r[3].as_i64())
                            {
                                if x + w > max_x || y + h > max_y {
                                    errs.push(format!(
                                        "level `{lid}` feature `{fid}` rect exceeds bounds"
                                    ));
                                }
                            }
                        }
                    }
                }
            }

            level_meta.insert(lid, (lsec, max_x, max_y, room_sec));
        }
    }

    let mut link_ids = BTreeSet::new();
    type LinkEndKey<'a> = (&'a str, &'a str, [i64; 2]);
    let mut seen_link_pairs: BTreeSet<(LinkEndKey<'_>, LinkEndKey<'_>)> = BTreeSet::new();
    if let Some(lnks) = obj.get("links").and_then(Json::as_arr) {
        for lnk in lnks {
            let Some(lo) = lnk.as_obj() else { continue };
            let lid = lo.get("id").and_then(Json::as_str).unwrap_or("");
            if !link_ids.insert(lid) {
                errs.push(format!("map-25d duplicate link id `{lid}`"));
            }
            let lsec_flag = lo.get("secret").and_then(Json::as_bool).unwrap_or(false);
            let mut ends: [Option<(&str, &str, [i64; 2])>; 2] = [None, None];
            for (idx, side) in ["from", "to"].iter().enumerate() {
                let Some(ep) = lo.get(*side).and_then(Json::as_obj) else {
                    continue;
                };
                let el = ep.get("level").and_then(Json::as_str).unwrap_or("");
                let er = ep.get("room").and_then(Json::as_str).unwrap_or("");
                let pos_opt = ep.get("pos").and_then(pt);
                if let Some(pos) = pos_opt {
                    ends[idx] = Some((el, er, pos));
                }
                match level_meta.get(el) {
                    None => errs.push(format!("link `{lid}`.{side} unknown level `{el}`")),
                    Some((lsec, max_x, max_y, rmap)) => {
                        if let Some([px, py]) = pos_opt {
                            if px > *max_x || py > *max_y {
                                errs.push(format!("link `{lid}`.{side} pos exceeds bounds"));
                            }
                        }
                        match rmap.get(er) {
                            None => errs
                                .push(format!("link `{lid}`.{side} unknown room `{er}` in `{el}`")),
                            Some((rsec, rpoly)) => {
                                if !lsec_flag && (*lsec || *rsec) {
                                    errs.push(format!(
                                        "public link `{lid}`.{side} points into secret `{el}/{er}`"
                                    ));
                                }
                                if let Some([px, py]) = pos_opt {
                                    if !rpoly.is_empty()
                                        && !point_in_or_on_poly_2x(px * 2, py * 2, rpoly)
                                    {
                                        errs.push(format!(
                                            "link `{lid}`.{side} pos [{px},{py}] is outside room `{er}`"
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let (Some(a), Some(b)) = (ends[0], ends[1]) {
                if a == b {
                    errs.push(format!("map-25d link `{lid}` is a self-link"));
                } else {
                    let canon = if a <= b { (a, b) } else { (b, a) };
                    if !seen_link_pairs.insert(canon) {
                        errs.push(format!(
                            "map-25d link `{lid}` duplicates or reverses an existing link"
                        ));
                    }
                }
            }
        }
    }
}

fn validate_topology_semantic(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    let mut node_elev: BTreeMap<&str, Option<i64>> = BTreeMap::new();
    if let Some(ns) = obj.get("nodes").and_then(Json::as_arr) {
        for n in ns {
            let Some(no) = n.as_obj() else { continue };
            let nid = no.get("id").and_then(Json::as_str).unwrap_or("");
            let elev = no.get("elevation_ft").and_then(Json::as_i64);
            if node_elev.insert(nid, elev).is_some() {
                errs.push(format!("map-topology duplicate node id `{nid}`"));
            }
        }
    }
    let mut edge_ids = BTreeSet::new();
    let mut adj: BTreeMap<&str, Vec<(&str, i64, &str)>> = BTreeMap::new();
    if let Some(es) = obj.get("edges").and_then(Json::as_arr) {
        for e in es {
            let Some(eo) = e.as_obj() else { continue };
            let eid = eo.get("id").and_then(Json::as_str).unwrap_or("");
            if !edge_ids.insert(eid) {
                errs.push(format!("map-topology duplicate edge id `{eid}`"));
            }
            let from = eo.get("from").and_then(Json::as_str).unwrap_or("");
            let to = eo.get("to").and_then(Json::as_str).unwrap_or("");
            let fn_ = node_elev.get(from);
            let tn_ = node_elev.get(to);
            if fn_.is_none() {
                errs.push(format!("topology edge `{eid}` from=`{from}` not in nodes"));
            }
            if tn_.is_none() {
                errs.push(format!("topology edge `{eid}` to=`{to}` not in nodes"));
            }
            if let (Some(&fe), Some(&te), Some(delta)) =
                (fn_, tn_, eo.get("delta_ft").and_then(Json::as_i64))
            {
                if let (Some(fe), Some(te)) = (fe, te) {
                    if te - fe != delta {
                        errs.push(format!(
                            "topology edge `{eid}` elevation mismatch: to({te}) - from({fe}) != delta_ft({delta})"
                        ));
                    }
                }
                adj.entry(from).or_default().push((to, delta, eid));
                adj.entry(to).or_default().push((from, -delta, eid));
            }
        }
    }

    let mut potential: BTreeMap<&str, i64> = BTreeMap::new();
    for (&start, &elev) in &node_elev {
        if potential.contains_key(start) || !adj.contains_key(start) {
            continue;
        }
        potential.insert(start, 0);
        let mut anchor: Option<i64> = elev;
        let mut q = VecDeque::new();
        q.push_back(start);
        while let Some(u) = q.pop_front() {
            let pu = potential[u];
            if let Some(neighbors) = adj.get(u) {
                for &(v, d, eid) in neighbors {
                    let expected = pu + d;
                    if let Some(&pv) = potential.get(v) {
                        if pv != expected {
                            errs.push(format!(
                                "topology elevation cycle mismatch at edge `{eid}` ({u}->{v})"
                            ));
                        }
                    } else {
                        potential.insert(v, expected);
                        q.push_back(v);
                        if let Some(&Some(ve)) = node_elev.get(v) {
                            let derived_anchor = ve - expected;
                            match anchor {
                                Some(anc) if anc != derived_anchor => {
                                    errs.push(format!(
                                        "topology elevation mismatch at node `{v}` via edge `{eid}`"
                                    ));
                                }
                                None => anchor = Some(derived_anchor),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
    }
}

fn validate_handout_semantic(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    let Some(lines) = obj.get("verbatim_text").and_then(Json::as_arr) else {
        return;
    };
    let lc = obj.get("line_count").and_then(Json::as_i64).unwrap_or(-1);
    if lc != lines.len() as i64 {
        errs.push("handout-text line_count != verbatim_text.len()".to_string());
    }
    let final_lf = obj.get("final_lf").and_then(Json::as_bool).unwrap_or(false);
    let mut joined = lines
        .iter()
        .filter_map(Json::as_str)
        .collect::<Vec<_>>()
        .join("\n");
    if final_lf {
        joined.push('\n');
    }
    let got = sha256_hex(joined.as_bytes());
    if obj.get("text_sha256").and_then(Json::as_str) != Some(got.as_str()) {
        errs.push("handout-text text_sha256 mismatch".to_string());
    }
    if let Some(clues) = obj.get("dm_clue_mapping").and_then(Json::as_arr) {
        for (i, c) in clues.iter().enumerate() {
            if let Some(co) = c.as_obj() {
                let first = co.get("first").and_then(Json::as_i64).unwrap_or(0);
                let last = co.get("last").and_then(Json::as_i64).unwrap_or(0);
                if first < 1 || first > last || last > lc {
                    errs.push(format!(
                        "handout-text dm_clue_mapping[{i}] range [{first}..={last}] invalid for line_count={lc}"
                    ));
                }
            }
        }
    }
}
