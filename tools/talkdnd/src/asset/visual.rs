//! Visual Digitization v2 contract parser, strict JSON visitor, and semantic validator.
//!
//! Enforces `docs/schemas/bundled-assets-v2.schema.json` (Appendix A) and §2.3
//! semantic invariants:
//! - Hard 16 MiB input limit and nesting depth <= 32
//! - Custom `serde` Visitor rejecting duplicate keys at top-level and all nested objects
//! - Strict integer typing (rejects floats, exponents, NaN/Inf where integers are required)
//! - Closed-object validation (`additionalProperties: false`)
//! - Full bidirectional closure across `files`, `assets`, and `images`
//! - `map-25d` integer geometry (CW winding, non-self-intersecting, non-overlapping rooms,
//!   collinear bearing-wall portals, room adjacency, public wall containment)
//! - `map-topology` endpoint, cross-asset `external`, and elevation-closure validation
//! - `handout-text` conditional `final_lf` rendering, `text_sha256`, and clue-range checks
//! - `talkdnd-player-1` length-prefixed `input_sha256` computation

use anyhow::{anyhow, bail, Result};
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

pub const MAX_VISUAL_JSON_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_JSON_DEPTH: usize = 32;
pub const MAX_STRING_LEN: usize = 8192;
pub const MAX_COLLECTION_ITEMS: usize = 10_000;
pub const MAX_FILE_BYTES: u64 = 2_147_483_648;

// ---------------------------------------------------------------------------
// Strict JSON AST + Custom Serde Visitor (rejects duplicate keys, depth > 32,
// preserves Int vs Float)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum StrictJson {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Arr(Vec<StrictJson>),
    Obj(BTreeMap<String, StrictJson>),
}

impl StrictJson {
    pub fn as_obj(&self) -> Option<&BTreeMap<String, StrictJson>> {
        match self {
            Self::Obj(m) => Some(m),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[StrictJson]> {
        match self {
            Self::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }
}

struct StrictSeed {
    depth: usize,
    allow_duplicate_keys: bool,
}

impl<'de> DeserializeSeed<'de> for StrictSeed {
    type Value = StrictJson;

    fn deserialize<D>(self, deserializer: D) -> std::result::Result<Self::Value, D::Error>
    where
        D: de::Deserializer<'de>,
    {
        deserializer.deserialize_any(StrictVisitor {
            depth: self.depth,
            allow_duplicate_keys: self.allow_duplicate_keys,
        })
    }
}

struct StrictVisitor {
    depth: usize,
    allow_duplicate_keys: bool,
}

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = StrictJson;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a valid strict JSON value")
    }

    fn visit_unit<E>(self) -> std::result::Result<Self::Value, E> {
        Ok(StrictJson::Null)
    }

    fn visit_bool<E>(self, v: bool) -> std::result::Result<Self::Value, E> {
        Ok(StrictJson::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> std::result::Result<Self::Value, E> {
        Ok(StrictJson::Int(v))
    }

    fn visit_u64<E>(self, v: u64) -> std::result::Result<Self::Value, E>
    where
        E: de::Error,
    {
        let n = i64::try_from(v).map_err(|_| E::custom("integer overflow"))?;
        Ok(StrictJson::Int(n))
    }

    fn visit_f64<E>(self, v: f64) -> std::result::Result<Self::Value, E>
    where
        E: de::Error,
    {
        if !v.is_finite() {
            return Err(E::custom("non-finite float"));
        }
        Ok(StrictJson::Float(v))
    }

    fn visit_str<E>(self, v: &str) -> std::result::Result<Self::Value, E> {
        Ok(StrictJson::Str(v.to_string()))
    }

    fn visit_string<E>(self, v: String) -> std::result::Result<Self::Value, E> {
        Ok(StrictJson::Str(v))
    }

    fn visit_seq<A>(self, mut seq: A) -> std::result::Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let next_depth = self.depth + 1;
        if next_depth > MAX_JSON_DEPTH {
            return Err(de::Error::custom(format!(
                "JSON nesting depth exceeds maximum {MAX_JSON_DEPTH}"
            )));
        }
        let mut out = Vec::new();
        while let Some(elem) = seq.next_element_seed(StrictSeed {
            depth: next_depth,
            allow_duplicate_keys: self.allow_duplicate_keys,
        })? {
            out.push(elem);
        }
        Ok(StrictJson::Arr(out))
    }

    fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let next_depth = self.depth + 1;
        if next_depth > MAX_JSON_DEPTH {
            return Err(de::Error::custom(format!(
                "JSON nesting depth exceeds maximum {MAX_JSON_DEPTH}"
            )));
        }
        let mut out = BTreeMap::new();
        while let Some(key) = map.next_key::<String>()? {
            let val = map.next_value_seed(StrictSeed {
                depth: next_depth,
                allow_duplicate_keys: self.allow_duplicate_keys,
            })?;
            if !self.allow_duplicate_keys && out.contains_key(&key) {
                return Err(de::Error::custom(format!("duplicate JSON key `{key}`")));
            }
            out.insert(key, val);
        }
        Ok(StrictJson::Obj(out))
    }
}

/// Parse JSON bytes with 16 MiB cap, depth <= 32, duplicate-key rejection, and
/// trailing-data rejection.
pub fn parse_strict_json_bytes(bytes: &[u8]) -> Result<StrictJson> {
    if bytes.len() > MAX_VISUAL_JSON_BYTES {
        bail!(
            "JSON payload size {} exceeds maximum {} bytes",
            bytes.len(),
            MAX_VISUAL_JSON_BYTES
        );
    }
    let text = std::str::from_utf8(bytes).map_err(|_| anyhow!("JSON is not valid UTF-8"))?;
    parse_strict_json_str(text)
}

pub fn parse_strict_json_str(text: &str) -> Result<StrictJson> {
    if text.len() > MAX_VISUAL_JSON_BYTES {
        bail!(
            "JSON payload size {} exceeds maximum {} bytes",
            text.len(),
            MAX_VISUAL_JSON_BYTES
        );
    }
    let mut de = serde_json::Deserializer::from_str(text);
    let val = StrictSeed {
        depth: 0,
        allow_duplicate_keys: false,
    }
    .deserialize(&mut de)
    .map_err(|e| anyhow!("strict JSON parse failed: {e}"))?;
    de.end()
        .map_err(|e| anyhow!("trailing data after JSON value: {e}"))?;
    Ok(val)
}

// ---------------------------------------------------------------------------
// Domain Types (v2 Manifest Extensions + 4 Visual JSON Kinds)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetSource {
    pub page: u32,
    pub r#box: [u32; 4],
    pub legacy_id: Option<String>,
    pub legacy_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerPermit {
    pub id: String,
    pub format: String,
    pub image_id: Option<String>,
    pub renderer: String,
    pub input_sha256: String,
    pub output_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestAsset {
    pub id: String,
    pub page: u32,
    pub tier: u8,
    pub kind: String,
    pub path: String,
    pub image_ids: Vec<String>,
    pub sources: Vec<AssetSource>,
    pub player: Option<PlayerPermit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisualPromptsDoc {
    pub schema_version: u32,
    pub kind: String,
    pub book_id: String,
    pub entries: Vec<VisualPromptEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisualPromptEntry {
    pub asset_id: String,
    pub page: u32,
    pub entity_id: String,
    pub subject_type: String,
    pub anatomy_and_scale: String,
    pub materials_and_colors: String,
    pub gear_and_pose: String,
    pub lighting_and_mood: String,
    pub composition: String,
    pub dm_narration_cn: String,
    pub reconstruction_prompt_en: String,
    pub cannot_replace_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Map25dDoc {
    pub schema_version: u32,
    pub kind: String,
    pub book_id: String,
    pub asset_id: String,
    pub page: u32,
    pub title: String,
    pub grid_unit_ft: u32,
    pub ticks_per_cell: u32,
    pub north_dir: String,
    pub levels: Vec<Map25dLevel>,
    pub links: Vec<Map25dLink>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Map25dLevel {
    pub id: String,
    pub secret: bool,
    pub name: String,
    pub elevation_ft: i32,
    pub floor_height_ft: u32,
    pub cols: u32,
    pub rows: u32,
    pub rooms: Vec<Map25dRoom>,
    pub walls: Vec<Map25dWall>,
    pub portals: Vec<Map25dPortal>,
    pub features: Vec<Map25dFeature>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Map25dRoom {
    pub id: String,
    pub secret: bool,
    pub name: String,
    pub polygon: Vec<[i32; 2]>,
    pub floor_type: String,
    pub light: String,
    pub dm_notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Map25dWall {
    pub id: String,
    pub secret: bool,
    pub from: [i32; 2],
    pub to: [i32; 2],
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Map25dPortal {
    pub id: String,
    pub secret: bool,
    pub from: [i32; 2],
    pub to: [i32; 2],
    pub wall_id: String,
    pub rooms: [String; 2],
    pub kind: String,
    pub locked: bool,
    pub alarmed: bool,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Map25dFeature {
    pub id: String,
    pub secret: bool,
    pub rect: [i32; 4],
    pub kind: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Map25dLink {
    pub id: String,
    pub secret: bool,
    pub from: Map25dLinkEnd,
    pub to: Map25dLinkEnd,
    pub kind: String,
    pub direction: String,
    pub dm_notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Map25dLinkEnd {
    pub level: String,
    pub room: String,
    pub pos: [i32; 2],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapTopologyDoc {
    pub schema_version: u32,
    pub kind: String,
    pub book_id: String,
    pub asset_id: String,
    pub page: u32,
    pub projection: String,
    pub nodes: Vec<TopologyNode>,
    pub edges: Vec<TopologyEdge>,
    pub dm_notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyNode {
    pub id: String,
    pub secret: bool,
    pub name: String,
    pub level: Option<String>,
    pub elevation_ft: Option<i32>,
    pub external: Option<ExternalRef>,
    pub dm_notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalRef {
    pub asset_id: String,
    pub node_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopologyEdge {
    pub id: String,
    pub secret: bool,
    pub from: String,
    pub to: String,
    pub kind: String,
    pub direction: String,
    pub delta_ft: Option<i32>,
    pub dm_notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoutTextDoc {
    pub schema_version: u32,
    pub kind: String,
    pub book_id: String,
    pub asset_id: String,
    pub page: u32,
    pub language: String,
    pub verbatim_text: Vec<String>,
    pub final_lf: bool,
    pub line_count: u32,
    pub text_sha256: String,
    pub layout_required: bool,
    pub dm_clue_mapping: Vec<ClueMapping>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClueMapping {
    pub first: u32,
    pub last: u32,
    pub note: String,
}

/// Which validation layer rejected a document (for cross-checker parity tests).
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

// ---------------------------------------------------------------------------
// Primitive Validators (whole-string, no trailing `\n` bypass)
// ---------------------------------------------------------------------------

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

pub fn is_valid_sha256(s: &str) -> bool {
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

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

/// Render `handout-text` verbatim lines into canonical UTF-8 LF bytes.
/// Appends a trailing `\n` iff `doc.final_lf == true`.
pub fn render_handout_text(doc: &HandoutTextDoc) -> Vec<u8> {
    let mut out = doc.verbatim_text.join("\n");
    if doc.final_lf {
        out.push('\n');
    }
    out.into_bytes()
}

/// Compute `talkdnd-player-1` `input_sha256` with length-prefixed framing.
pub fn compute_player_input_sha256(
    book_id: &str,
    asset_version: &str,
    asset: &ManifestAsset,
    permit: &PlayerPermit,
    images_by_id: &BTreeMap<&str, &str>,
    files_sha: &BTreeMap<String, String>,
) -> Result<String> {
    let mut in_paths = BTreeSet::new();
    in_paths.insert(asset.path.clone());
    for iid in &asset.image_ids {
        let img_path = images_by_id
            .get(iid.as_str())
            .ok_or_else(|| anyhow!("asset `{}` references unknown image `{iid}`", asset.id))?;
        in_paths.insert((*img_path).to_string());
    }
    let mut buf = Vec::new();
    for field in [
        "talkdnd-player-1",
        book_id,
        asset_version,
        asset.id.as_str(),
        permit.id.as_str(),
        permit.format.as_str(),
        permit.renderer.as_str(),
        permit.image_id.as_deref().unwrap_or(""),
    ] {
        frame_bytes(&mut buf, field.as_bytes());
    }
    for p in &in_paths {
        let sha = files_sha
            .get(p)
            .ok_or_else(|| anyhow!("input path `{p}` missing from manifest.files"))?;
        frame_bytes(&mut buf, p.as_bytes());
        frame_bytes(&mut buf, sha.as_bytes());
    }
    Ok(sha256_hex(&buf))
}

fn frame_bytes(buf: &mut Vec<u8>, data: &[u8]) {
    buf.extend_from_slice(data.len().to_string().as_bytes());
    buf.push(b':');
    buf.extend_from_slice(data);
}

// ---------------------------------------------------------------------------
// Object Extraction Helpers
// ---------------------------------------------------------------------------

fn check_closed_keys(
    obj: &BTreeMap<String, StrictJson>,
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
    obj: &'a BTreeMap<String, StrictJson>,
    key: &str,
    min_len: usize,
    ctx: &str,
    errs: &mut Vec<String>,
) -> &'a str {
    match obj.get(key).and_then(StrictJson::as_str) {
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
    obj: &'a BTreeMap<String, StrictJson>,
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
    obj: &'a BTreeMap<String, StrictJson>,
    key: &str,
    ctx: &str,
    errs: &mut Vec<String>,
) -> &'a str {
    let s = req_str(obj, key, 64, ctx, errs);
    if !s.is_empty() && !is_valid_sha256(s) {
        errs.push(format!("{ctx}.{key}: invalid sha256"));
    }
    s
}

fn req_int(
    obj: &BTreeMap<String, StrictJson>,
    key: &str,
    min: i64,
    max: i64,
    ctx: &str,
    errs: &mut Vec<String>,
) -> Option<i64> {
    match obj.get(key) {
        Some(StrictJson::Int(n)) if *n >= min && *n <= max => Some(*n),
        Some(StrictJson::Int(n)) => {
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
    obj: &BTreeMap<String, StrictJson>,
    key: &str,
    ctx: &str,
    errs: &mut Vec<String>,
) -> Option<bool> {
    match obj.get(key) {
        Some(StrictJson::Bool(b)) => Some(*b),
        Some(_) => {
            errs.push(format!("{ctx}.{key}: expected boolean"));
            None
        }
        None => None,
    }
}

fn parse_point(v: &StrictJson, ctx: &str, errs: &mut Vec<String>) -> Option<[i32; 2]> {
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
    Some([x as i32, y as i32])
}

// ---------------------------------------------------------------------------
// Schema + Semantic Validation for All 5 Document Types
// ---------------------------------------------------------------------------

/// Validate any single v2 contract JSON document (manifest, visual-prompts,
/// map-25d, map-topology, or handout-text), reporting exact rejection layer.
pub fn validate_any_v2_bytes(bytes: &[u8]) -> std::result::Result<(), ValidationFailure> {
    let doc = parse_strict_json_bytes(bytes).map_err(|e| ValidationFailure {
        layer: RejectLayer::Parser,
        errors: vec![e.to_string()],
    })?;
    let Some(obj) = doc.as_obj() else {
        return Err(ValidationFailure {
            layer: RejectLayer::Schema,
            errors: vec!["root must be a JSON object".to_string()],
        });
    };
    if let Some(kind) = obj.get("kind").and_then(StrictJson::as_str) {
        match kind {
            "visual-prompts" => {
                let parsed =
                    parse_visual_prompts_schema(obj).map_err(|errors| ValidationFailure {
                        layer: RejectLayer::Schema,
                        errors,
                    })?;
                validate_visual_prompts_semantic(&parsed).map_err(|errors| ValidationFailure {
                    layer: RejectLayer::Semantic,
                    errors,
                })?;
                Ok(())
            }
            "map-25d" => {
                let parsed = parse_map25d_schema(obj).map_err(|errors| ValidationFailure {
                    layer: RejectLayer::Schema,
                    errors,
                })?;
                validate_map25d_semantic(&parsed).map_err(|errors| ValidationFailure {
                    layer: RejectLayer::Semantic,
                    errors,
                })?;
                Ok(())
            }
            "map-topology" => {
                let parsed = parse_topology_schema(obj).map_err(|errors| ValidationFailure {
                    layer: RejectLayer::Schema,
                    errors,
                })?;
                validate_topology_semantic(&parsed).map_err(|errors| ValidationFailure {
                    layer: RejectLayer::Semantic,
                    errors,
                })?;
                Ok(())
            }
            "handout-text" => {
                let parsed =
                    parse_handout_text_schema(obj).map_err(|errors| ValidationFailure {
                        layer: RejectLayer::Schema,
                        errors,
                    })?;
                validate_handout_text_semantic(&parsed).map_err(|errors| ValidationFailure {
                    layer: RejectLayer::Semantic,
                    errors,
                })?;
                Ok(())
            }
            other => Err(ValidationFailure {
                layer: RejectLayer::Schema,
                errors: vec![format!("unknown document kind `{other}`")],
            }),
        }
    } else if obj.contains_key("schema_version") {
        validate_manifest_v2_schema(obj).map_err(|errors| ValidationFailure {
            layer: RejectLayer::Schema,
            errors,
        })?;
        validate_manifest_v2_semantic(obj).map_err(|errors| ValidationFailure {
            layer: RejectLayer::Semantic,
            errors,
        })?;
        Ok(())
    } else {
        Err(ValidationFailure {
            layer: RejectLayer::Schema,
            errors: vec!["document must have `schema_version` or `kind`".to_string()],
        })
    }
}

/// Parse and validate `visual-prompts.json` bytes.
pub fn parse_and_validate_visual_prompts(bytes: &[u8]) -> Result<VisualPromptsDoc> {
    let doc = parse_strict_json_bytes(bytes)?;
    let obj = doc
        .as_obj()
        .ok_or_else(|| anyhow!("visual-prompts root must be object"))?;
    let parsed = parse_visual_prompts_schema(obj)
        .map_err(|e| anyhow!("visual-prompts schema error: {}", e.join("; ")))?;
    validate_visual_prompts_semantic(&parsed)
        .map_err(|e| anyhow!("visual-prompts semantic error: {}", e.join("; ")))?;
    Ok(parsed)
}

/// Parse and validate `map-25d.json` bytes.
pub fn parse_and_validate_map25d(bytes: &[u8]) -> Result<Map25dDoc> {
    let doc = parse_strict_json_bytes(bytes)?;
    let obj = doc
        .as_obj()
        .ok_or_else(|| anyhow!("map-25d root must be object"))?;
    let parsed =
        parse_map25d_schema(obj).map_err(|e| anyhow!("map-25d schema error: {}", e.join("; ")))?;
    validate_map25d_semantic(&parsed)
        .map_err(|e| anyhow!("map-25d semantic error: {}", e.join("; ")))?;
    Ok(parsed)
}

/// Parse and validate `map-topology.json` bytes.
pub fn parse_and_validate_topology(bytes: &[u8]) -> Result<MapTopologyDoc> {
    let doc = parse_strict_json_bytes(bytes)?;
    let obj = doc
        .as_obj()
        .ok_or_else(|| anyhow!("map-topology root must be object"))?;
    let parsed = parse_topology_schema(obj)
        .map_err(|e| anyhow!("map-topology schema error: {}", e.join("; ")))?;
    validate_topology_semantic(&parsed)
        .map_err(|e| anyhow!("map-topology semantic error: {}", e.join("; ")))?;
    Ok(parsed)
}

/// Parse and validate `handout-text.json` bytes.
pub fn parse_and_validate_handout_text(bytes: &[u8]) -> Result<HandoutTextDoc> {
    let doc = parse_strict_json_bytes(bytes)?;
    let obj = doc
        .as_obj()
        .ok_or_else(|| anyhow!("handout-text root must be object"))?;
    let parsed = parse_handout_text_schema(obj)
        .map_err(|e| anyhow!("handout-text schema error: {}", e.join("; ")))?;
    validate_handout_text_semantic(&parsed)
        .map_err(|e| anyhow!("handout-text semantic error: {}", e.join("; ")))?;
    Ok(parsed)
}

/// Validate a v2 `book.manifest.json` byte slice (parser + schema + manifest-level semantic).
pub fn validate_manifest_v2_bytes(bytes: &[u8]) -> Result<()> {
    let doc = parse_strict_json_bytes(bytes)?;
    let obj = doc
        .as_obj()
        .ok_or_else(|| anyhow!("manifest root must be object"))?;
    validate_manifest_v2_schema(obj)
        .map_err(|e| anyhow!("manifest v2 schema error: {}", e.join("; ")))?;
    validate_manifest_v2_semantic(obj)
        .map_err(|e| anyhow!("manifest v2 semantic error: {}", e.join("; ")))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Manifest v2 Schema & Semantic Validation
// ---------------------------------------------------------------------------

pub fn validate_manifest_v2_schema(
    obj: &BTreeMap<String, StrictJson>,
) -> std::result::Result<(), Vec<String>> {
    let mut errs = Vec::new();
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
        &mut errs,
    );
    if req_int(obj, "schema_version", 2, 2, "manifest", &mut errs).is_none()
        && obj.contains_key("schema_version")
    {
        // error already pushed
    }
    req_id(obj, "id", "manifest", &mut errs);
    req_id(obj, "slug", "manifest", &mut errs);
    req_str(obj, "title", 1, "manifest", &mut errs);
    req_str(obj, "asset_version", 1, "manifest", &mut errs);
    req_str(obj, "license", 1, "manifest", &mut errs);
    req_int(obj, "source_pages", 1, 100_000, "manifest", &mut errs);
    req_sha(obj, "content_digest", "manifest", &mut errs);

    match obj.get("category").and_then(StrictJson::as_str) {
        Some("rules") => {
            if !obj.contains_key("edition") || !obj.contains_key("book_kind") {
                errs.push("manifest: category='rules' requires edition and book_kind".to_string());
            }
            if obj.contains_key("combat_coverage") {
                errs.push("manifest: category='rules' forbids combat_coverage".to_string());
            }
            if !matches!(
                obj.get("edition").and_then(StrictJson::as_str),
                Some("2014" | "2024")
            ) {
                errs.push("manifest.edition must be '2014' or '2024'".to_string());
            }
            if !matches!(
                obj.get("book_kind").and_then(StrictJson::as_str),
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
            if let Some(cc) = obj.get("combat_coverage").and_then(StrictJson::as_obj) {
                check_closed_keys(
                    cc,
                    &["status", "editions", "encounters", "gaps"],
                    &["status", "editions", "encounters", "gaps"],
                    "manifest.combat_coverage",
                    &mut errs,
                );
                if !matches!(
                    cc.get("status").and_then(StrictJson::as_str),
                    Some("none" | "partial" | "complete")
                ) {
                    errs.push(
                        "manifest.combat_coverage.status must be none|partial|complete".to_string(),
                    );
                }
                if let Some(eds) = cc.get("editions").and_then(StrictJson::as_arr) {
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
                    if let Some(arr) = cc.get(list_k).and_then(StrictJson::as_arr) {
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

    // files
    if let Some(files) = obj.get("files").and_then(StrictJson::as_obj) {
        if files.is_empty() || files.len() > MAX_COLLECTION_ITEMS {
            errs.push("manifest.files must have 1..=10000 entries".to_string());
        }
        for (path, entry) in files {
            if !is_safe_rel_path(path) {
                errs.push(format!("manifest.files: unsafe path `{path}`"));
            }
            if let Some(eo) = entry.as_obj() {
                let ctx = format!("manifest.files[{path}]");
                check_closed_keys(
                    eo,
                    &["sha256", "bytes"],
                    &["sha256", "bytes"],
                    &ctx,
                    &mut errs,
                );
                req_sha(eo, "sha256", &ctx, &mut errs);
                req_int(eo, "bytes", 1, MAX_FILE_BYTES as i64, &ctx, &mut errs);
            } else {
                errs.push(format!("manifest.files[{path}] must be object"));
            }
        }
    } else if obj.contains_key("files") {
        errs.push("manifest.files must be object".to_string());
    }

    // assets
    if let Some(assets) = obj.get("assets").and_then(StrictJson::as_arr) {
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
                &mut errs,
            );
            req_id(ao, "id", &ctx, &mut errs);
            req_int(ao, "page", 1, 100_000, &ctx, &mut errs);
            let tier = req_int(ao, "tier", 1, 3, &ctx, &mut errs).unwrap_or(0);
            let kind = req_str(ao, "kind", 1, &ctx, &mut errs);
            req_str(ao, "path", 1, &ctx, &mut errs);

            let mut img_ids_len = 0usize;
            if let Some(iids) = ao.get("image_ids").and_then(StrictJson::as_arr) {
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

            if let Some(srcs) = ao.get("sources").and_then(StrictJson::as_arr) {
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
                        &mut errs,
                    );
                    req_int(so, "page", 1, 100_000, &sctx, &mut errs);
                    if let Some(bx) = so.get("box").and_then(StrictJson::as_arr) {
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
                    let lid_null = so.get("legacy_id").is_some_and(StrictJson::is_null);
                    let lsha_null = so.get("legacy_sha256").is_some_and(StrictJson::is_null);
                    if lid_null != lsha_null {
                        errs.push(format!(
                            "{sctx}: legacy_id and legacy_sha256 must both be null or both non-null"
                        ));
                    }
                    if !lid_null {
                        match so.get("legacy_id").and_then(StrictJson::as_str) {
                            Some(lid) if is_valid_id(lid) => {}
                            _ => errs.push(format!("{sctx}.legacy_id must be valid id or null")),
                        }
                    }
                    if !lsha_null {
                        match so.get("legacy_sha256").and_then(StrictJson::as_str) {
                            Some(ls) if is_valid_sha256(ls) => {}
                            _ => errs
                                .push(format!("{sctx}.legacy_sha256 must be valid sha256 or null")),
                        }
                    }
                }
            } else if ao.contains_key("sources") {
                errs.push(format!("{ctx}.sources must be array"));
            }

            let p_fmt = match ao.get("player") {
                Some(StrictJson::Null) => None,
                Some(StrictJson::Obj(po)) => {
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
                        &mut errs,
                    );
                    req_id(po, "id", &pctx, &mut errs);
                    req_id(po, "renderer", &pctx, &mut errs);
                    req_sha(po, "input_sha256", &pctx, &mut errs);
                    req_sha(po, "output_sha256", &pctx, &mut errs);
                    let fmt = po.get("format").and_then(StrictJson::as_str).unwrap_or("");
                    let ren = po
                        .get("renderer")
                        .and_then(StrictJson::as_str)
                        .unwrap_or("");
                    let img_id = po.get("image_id");
                    match fmt {
                        "webp" => {
                            if ren != "webp-clean-1" {
                                errs.push(format!("{pctx}: webp requires renderer 'webp-clean-1'"));
                            }
                            match img_id.and_then(StrictJson::as_str) {
                                Some(s) if is_valid_id(s) => {}
                                _ => errs
                                    .push(format!("{pctx}: webp requires valid string image_id")),
                            }
                        }
                        "svg" => {
                            if ren != "map-svg-1" {
                                errs.push(format!("{pctx}: svg requires renderer 'map-svg-1'"));
                            }
                            if !img_id.is_some_and(StrictJson::is_null) {
                                errs.push(format!("{pctx}: svg requires image_id: null"));
                            }
                        }
                        "txt" => {
                            if ren != "text-lf-1" {
                                errs.push(format!("{pctx}: txt requires renderer 'text-lf-1'"));
                            }
                            if !img_id.is_some_and(StrictJson::is_null) {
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

    // images
    if let Some(imgs) = obj.get("images").and_then(StrictJson::as_arr) {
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
                &mut errs,
            );
            req_id(io, "id", &ctx, &mut errs);
            req_id(io, "asset_id", &ctx, &mut errs);
            req_int(io, "page", 1, 100_000, &ctx, &mut errs);
            if !matches!(io.get("tier").and_then(StrictJson::as_str), Some("A" | "B")) {
                errs.push(format!("{ctx}.tier must be 'A' or 'B'"));
            }
            req_str(io, "kind", 1, &ctx, &mut errs);
            req_str(io, "path", 1, &ctx, &mut errs);
            if !matches!(
                io.get("visibility").and_then(StrictJson::as_str),
                Some("player" | "dm_only")
            ) {
                errs.push(format!("{ctx}.visibility must be 'player' or 'dm_only'"));
            }
            req_int(io, "width", 1, 16384, &ctx, &mut errs);
            req_int(io, "height", 1, 16384, &ctx, &mut errs);
            req_int(io, "bytes", 1, MAX_FILE_BYTES as i64, &ctx, &mut errs);
            for opt_k in ["title", "dm_path", "player_path", "native_player_path"] {
                if io.contains_key(opt_k) {
                    req_str(io, opt_k, 1, &ctx, &mut errs);
                }
            }
        }
    } else if obj.contains_key("images") {
        errs.push("manifest.images must be array".to_string());
    }

    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

pub fn validate_manifest_v2_semantic(
    obj: &BTreeMap<String, StrictJson>,
) -> std::result::Result<(), Vec<String>> {
    let mut errs = Vec::new();
    let source_pages = obj
        .get("source_pages")
        .and_then(StrictJson::as_i64)
        .unwrap_or(0);
    let files = obj.get("files").and_then(StrictJson::as_obj);
    let assets = obj.get("assets").and_then(StrictJson::as_arr);
    let images = obj.get("images").and_then(StrictJson::as_arr);

    let mut img_by_id: BTreeMap<&str, &BTreeMap<String, StrictJson>> = BTreeMap::new();
    if let Some(imgs) = images {
        for im in imgs {
            let Some(io) = im.as_obj() else { continue };
            let iid = io.get("id").and_then(StrictJson::as_str).unwrap_or("");
            if !img_by_id.insert(iid, io).is_none() {
                errs.push(format!("duplicate image.id `{iid}`"));
            }
            let page = io.get("page").and_then(StrictJson::as_i64).unwrap_or(0);
            if page > source_pages {
                errs.push(format!(
                    "image `{iid}` page {page} > source_pages {source_pages}"
                ));
            }
            if let (Some(f), Some(p)) = (files, io.get("path").and_then(StrictJson::as_str)) {
                match f.get(p).and_then(StrictJson::as_obj) {
                    None => errs.push(format!("image `{iid}` path `{p}` missing from files")),
                    Some(fe) => {
                        let fbytes = fe.get("bytes").and_then(StrictJson::as_i64).unwrap_or(-1);
                        let ibytes = io.get("bytes").and_then(StrictJson::as_i64).unwrap_or(-2);
                        if fbytes != ibytes {
                            errs.push(format!(
                                "image `{iid}` bytes ({ibytes}) != files[{p}].bytes ({fbytes})"
                            ));
                        }
                    }
                }
            }
            for opt_p in ["dm_path", "player_path", "native_player_path"] {
                if let (Some(f), Some(p)) = (files, io.get(opt_p).and_then(StrictJson::as_str)) {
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
            let aid = ao.get("id").and_then(StrictJson::as_str).unwrap_or("");
            if !asset_ids.insert(aid) {
                errs.push(format!("duplicate asset.id `{aid}`"));
            }
            let page = ao.get("page").and_then(StrictJson::as_i64).unwrap_or(0);
            if page > source_pages {
                errs.push(format!(
                    "asset `{aid}` page {page} > source_pages {source_pages}"
                ));
            }
            if let (Some(f), Some(p)) = (files, ao.get("path").and_then(StrictJson::as_str)) {
                if !f.contains_key(p) {
                    errs.push(format!("asset `{aid}` path `{p}` missing from files"));
                }
            }
            // sources.box strictly increasing & unique
            if let Some(srcs) = ao.get("sources").and_then(StrictJson::as_arr) {
                let mut seen_src = Vec::new();
                for (si, s) in srcs.iter().enumerate() {
                    if seen_src.contains(&s) {
                        errs.push(format!("asset `{aid}` duplicate source entry at [{si}]"));
                    } else {
                        seen_src.push(s);
                    }
                    if let Some(so) = s.as_obj() {
                        let spage = so.get("page").and_then(StrictJson::as_i64).unwrap_or(0);
                        if spage > source_pages {
                            errs.push(format!(
                                "asset `{aid}`.sources[{si}].page {spage} > source_pages {source_pages}"
                            ));
                        }
                        if let Some(bx) = so.get("box").and_then(StrictJson::as_arr) {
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
                .and_then(StrictJson::as_arr)
                .map(|arr| arr.iter().filter_map(StrictJson::as_str).collect())
                .unwrap_or_default();
            for iid in &asset_img_ids {
                match img_by_id.get(iid) {
                    Some(io) => {
                        if io.get("asset_id").and_then(StrictJson::as_str) != Some(aid) {
                            errs.push(format!("image `{iid}` asset_id != `{aid}`"));
                        }
                    }
                    None => errs.push(format!("asset `{aid}` references unknown image `{iid}`")),
                }
            }
            asset_to_imgs.insert(aid, asset_img_ids.clone());

            if let Some(po) = ao.get("player").and_then(StrictJson::as_obj) {
                let pid = po.get("id").and_then(StrictJson::as_str).unwrap_or("");
                if !player_ids.insert(pid) {
                    errs.push(format!("duplicate player permit id `{pid}`"));
                }
                if po.get("format").and_then(StrictJson::as_str) == Some("webp") {
                    if let Some(img_id) = po.get("image_id").and_then(StrictJson::as_str) {
                        if !asset_img_ids.contains(img_id) {
                            errs.push(format!(
                                "asset `{aid}` webp permit image_id `{img_id}` not in asset.image_ids"
                            ));
                        }
                        match img_by_id.get(img_id) {
                            Some(io) => {
                                if io.get("asset_id").and_then(StrictJson::as_str) != Some(aid) {
                                    errs.push(format!(
                                        "asset `{aid}` webp permit image_id `{img_id}` belongs to another asset"
                                    ));
                                }
                                if io.get("visibility").and_then(StrictJson::as_str)
                                    != Some("player")
                                {
                                    errs.push(format!(
                                        "asset `{aid}` webp permit image_id `{img_id}` is not visibility='player'"
                                    ));
                                }
                                if let (Some(f), Some(p)) =
                                    (files, io.get("path").and_then(StrictJson::as_str))
                                {
                                    if let Some(fsha) = f
                                        .get(p)
                                        .and_then(StrictJson::as_obj)
                                        .and_then(|fo| fo.get("sha256"))
                                        .and_then(StrictJson::as_str)
                                    {
                                        if po.get("output_sha256").and_then(StrictJson::as_str)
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

    // Cross-namespace ID collisions (player.id vs asset.id) and bidirectional dm_path/player_path pairing
    if let Some(as_arr) = assets {
        for a in as_arr {
            let Some(ao) = a.as_obj() else { continue };
            let aid = ao.get("id").and_then(StrictJson::as_str).unwrap_or("");
            if let Some(po) = ao.get("player").and_then(StrictJson::as_obj) {
                let pid = po.get("id").and_then(StrictJson::as_str).unwrap_or("");
                if asset_ids.contains(pid) {
                    let allowed_native = pid == aid
                        && po.get("format").and_then(StrictJson::as_str) == Some("webp")
                        && po
                            .get("image_id")
                            .and_then(StrictJson::as_str)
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

    type AssetImageEntry<'a> = (&'a str, &'a BTreeMap<String, StrictJson>);
    let mut img_by_asset_path: BTreeMap<(&str, &str), AssetImageEntry<'_>> = BTreeMap::new();
    let mut seen_img_paths: BTreeSet<&str> = BTreeSet::new();
    for (iid, io) in &img_by_id {
        let aid = io
            .get("asset_id")
            .and_then(StrictJson::as_str)
            .unwrap_or("");
        let path = io.get("path").and_then(StrictJson::as_str).unwrap_or("");
        if !path.is_empty() && !seen_img_paths.insert(path) {
            errs.push(format!("duplicate image path `{path}` (image `{iid}`)"));
        }
        img_by_asset_path.insert((aid, path), (*iid, *io));
    }

    // Reverse closure: every image must belong to a declared asset whose image_ids contains it,
    // must not collide with another asset's id, and must preserve bidirectional dm_path/player_path pairing.
    for (iid, io) in &img_by_id {
        let aid = io
            .get("asset_id")
            .and_then(StrictJson::as_str)
            .unwrap_or("");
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
        let vis = io
            .get("visibility")
            .and_then(StrictJson::as_str)
            .unwrap_or("");
        let path = io.get("path").and_then(StrictJson::as_str).unwrap_or("");
        if let Some(pp) = io.get("player_path").and_then(StrictJson::as_str) {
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
                    if peer.get("visibility").and_then(StrictJson::as_str) != Some("player") {
                        errs.push(format!(
                            "image `{iid}` player_path peer `{peer_id}` must have visibility='player'"
                        ));
                    }
                    if peer.get("dm_path").and_then(StrictJson::as_str) != Some(path) {
                        errs.push(format!(
                            "image `{iid}` player_path peer `{peer_id}` missing reciprocal dm_path `{path}`"
                        ));
                    }
                }
            }
        }
        if let Some(dp) = io.get("dm_path").and_then(StrictJson::as_str) {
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
                    if peer.get("visibility").and_then(StrictJson::as_str) != Some("dm_only") {
                        errs.push(format!(
                            "image `{iid}` dm_path peer `{peer_id}` must have visibility='dm_only'"
                        ));
                    }
                    if peer.get("player_path").and_then(StrictJson::as_str) != Some(path) {
                        errs.push(format!(
                            "image `{iid}` dm_path peer `{peer_id}` missing reciprocal player_path `{path}`"
                        ));
                    }
                }
            }
        }
    }

    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

// ---------------------------------------------------------------------------
// visual-prompts Schema & Semantic
// ---------------------------------------------------------------------------

fn parse_visual_prompts_schema(
    obj: &BTreeMap<String, StrictJson>,
) -> std::result::Result<VisualPromptsDoc, Vec<String>> {
    let mut errs = Vec::new();
    check_closed_keys(
        obj,
        &["schema_version", "kind", "book_id", "entries"],
        &["schema_version", "kind", "book_id", "entries"],
        "visual-prompts",
        &mut errs,
    );
    let sv = req_int(obj, "schema_version", 1, 1, "visual-prompts", &mut errs).unwrap_or(0) as u32;
    let kind = req_str(obj, "kind", 1, "visual-prompts", &mut errs);
    if kind != "visual-prompts" {
        errs.push("visual-prompts.kind must be 'visual-prompts'".to_string());
    }
    let book_id = req_id(obj, "book_id", "visual-prompts", &mut errs).to_string();

    let mut entries = Vec::new();
    if let Some(arr) = obj.get("entries").and_then(StrictJson::as_arr) {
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
                &mut errs,
            );
            let asset_id = req_id(po, "asset_id", &ctx, &mut errs).to_string();
            let page = req_int(po, "page", 1, 100_000, &ctx, &mut errs).unwrap_or(0) as u32;
            let entity_id = req_str(po, "entity_id", 1, &ctx, &mut errs).to_string();
            let subject_type = req_str(po, "subject_type", 1, &ctx, &mut errs).to_string();
            if !matches!(subject_type.as_str(), "creature" | "npc" | "item" | "scene") {
                errs.push(format!(
                    "{ctx}.subject_type must be creature|npc|item|scene"
                ));
            }
            let anatomy_and_scale =
                req_str(po, "anatomy_and_scale", 1, &ctx, &mut errs).to_string();
            let materials_and_colors =
                req_str(po, "materials_and_colors", 1, &ctx, &mut errs).to_string();
            let gear_and_pose = req_str(po, "gear_and_pose", 1, &ctx, &mut errs).to_string();
            let lighting_and_mood =
                req_str(po, "lighting_and_mood", 1, &ctx, &mut errs).to_string();
            let composition = req_str(po, "composition", 1, &ctx, &mut errs).to_string();
            let dm_narration_cn = req_str(po, "dm_narration_cn", 1, &ctx, &mut errs).to_string();
            let reconstruction_prompt_en =
                req_str(po, "reconstruction_prompt_en", 1, &ctx, &mut errs).to_string();
            let cannot_replace_reason = match po.get("cannot_replace_reason") {
                Some(StrictJson::Null) => None,
                Some(StrictJson::Str(s)) if !s.is_empty() && s.len() <= MAX_STRING_LEN => {
                    Some(s.clone())
                }
                _ => {
                    errs.push(format!(
                        "{ctx}.cannot_replace_reason must be null or non-empty string"
                    ));
                    None
                }
            };
            entries.push(VisualPromptEntry {
                asset_id,
                page,
                entity_id,
                subject_type,
                anatomy_and_scale,
                materials_and_colors,
                gear_and_pose,
                lighting_and_mood,
                composition,
                dm_narration_cn,
                reconstruction_prompt_en,
                cannot_replace_reason,
            });
        }
    } else if obj.contains_key("entries") {
        errs.push("visual-prompts.entries must be array".to_string());
    }

    if errs.is_empty() {
        Ok(VisualPromptsDoc {
            schema_version: sv,
            kind: kind.to_string(),
            book_id,
            entries,
        })
    } else {
        Err(errs)
    }
}

fn validate_visual_prompts_semantic(
    doc: &VisualPromptsDoc,
) -> std::result::Result<(), Vec<String>> {
    let mut errs = Vec::new();
    let mut seen = BTreeSet::new();
    for e in &doc.entries {
        if !seen.insert(e.asset_id.as_str()) {
            errs.push(format!(
                "visual-prompts duplicate entry for asset_id `{}`",
                e.asset_id
            ));
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

// ---------------------------------------------------------------------------
// map-25d Schema & Integer Geometry Semantic Validation
// ---------------------------------------------------------------------------

fn parse_map25d_schema(
    obj: &BTreeMap<String, StrictJson>,
) -> std::result::Result<Map25dDoc, Vec<String>> {
    let mut errs = Vec::new();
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
        &mut errs,
    );
    let sv = req_int(obj, "schema_version", 1, 1, "map-25d", &mut errs).unwrap_or(0) as u32;
    let kind = req_str(obj, "kind", 1, "map-25d", &mut errs);
    if kind != "map-25d" {
        errs.push("map-25d.kind must be 'map-25d'".to_string());
    }
    let book_id = req_id(obj, "book_id", "map-25d", &mut errs).to_string();
    let asset_id = req_id(obj, "asset_id", "map-25d", &mut errs).to_string();
    let page = req_int(obj, "page", 1, 100_000, "map-25d", &mut errs).unwrap_or(0) as u32;
    let title = req_str(obj, "title", 1, "map-25d", &mut errs).to_string();
    let grid_unit_ft =
        req_int(obj, "grid_unit_ft", 1, 1000, "map-25d", &mut errs).unwrap_or(0) as u32;
    let ticks_per_cell =
        req_int(obj, "ticks_per_cell", 8, 8, "map-25d", &mut errs).unwrap_or(0) as u32;
    let north_dir = req_str(obj, "north_dir", 1, "map-25d", &mut errs).to_string();
    if !matches!(north_dir.as_str(), "up" | "down" | "left" | "right") {
        errs.push("map-25d.north_dir must be up|down|left|right".to_string());
    }

    let mut levels = Vec::new();
    if let Some(lvls) = obj.get("levels").and_then(StrictJson::as_arr) {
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
                &mut errs,
            );
            let lid = req_id(lo, "id", &lctx, &mut errs).to_string();
            let lsec = req_bool(lo, "secret", &lctx, &mut errs).unwrap_or(false);
            let lname = req_str(lo, "name", 1, &lctx, &mut errs).to_string();
            let elevation_ft = req_int(lo, "elevation_ft", -100_000, 100_000, &lctx, &mut errs)
                .unwrap_or(0) as i32;
            let floor_height_ft =
                req_int(lo, "floor_height_ft", 1, 100_000, &lctx, &mut errs).unwrap_or(1) as u32;
            let cols = req_int(lo, "cols", 1, 512, &lctx, &mut errs).unwrap_or(1) as u32;
            let rows = req_int(lo, "rows", 1, 512, &lctx, &mut errs).unwrap_or(1) as u32;

            let mut rooms = Vec::new();
            if let Some(rms) = lo.get("rooms").and_then(StrictJson::as_arr) {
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
                        &mut errs,
                    );
                    let rid = req_id(ro, "id", &rctx, &mut errs).to_string();
                    if rid == "outside" {
                        errs.push(format!("{rctx}.id forbids reserved 'outside'"));
                    }
                    let rsec = req_bool(ro, "secret", &rctx, &mut errs).unwrap_or(false);
                    let rname = req_str(ro, "name", 1, &rctx, &mut errs).to_string();
                    let floor_type = req_str(ro, "floor_type", 1, &rctx, &mut errs).to_string();
                    if !matches!(floor_type.as_str(), "stone" | "wood" | "marble" | "other") {
                        errs.push(format!("{rctx}.floor_type invalid"));
                    }
                    let light = req_str(ro, "light", 1, &rctx, &mut errs).to_string();
                    if !matches!(light.as_str(), "bright" | "dim" | "dark" | "unknown") {
                        errs.push(format!("{rctx}.light invalid"));
                    }
                    let dm_notes = req_str(ro, "dm_notes", 0, &rctx, &mut errs).to_string();
                    let mut polygon = Vec::new();
                    if let Some(poly) = ro.get("polygon").and_then(StrictJson::as_arr) {
                        if poly.len() < 3 || poly.len() > 1024 {
                            errs.push(format!("{rctx}.polygon must have 3..=1024 points"));
                        }
                        for (vi, v) in poly.iter().enumerate() {
                            if let Some(pt) =
                                parse_point(v, &format!("{rctx}.polygon[{vi}]"), &mut errs)
                            {
                                polygon.push(pt);
                            }
                        }
                    } else if ro.contains_key("polygon") {
                        errs.push(format!("{rctx}.polygon must be array"));
                    }
                    rooms.push(Map25dRoom {
                        id: rid,
                        secret: rsec,
                        name: rname,
                        polygon,
                        floor_type,
                        light,
                        dm_notes,
                    });
                }
            } else if lo.contains_key("rooms") {
                errs.push(format!("{lctx}.rooms must be array"));
            }

            let mut walls = Vec::new();
            if let Some(ws) = lo.get("walls").and_then(StrictJson::as_arr) {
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
                        &mut errs,
                    );
                    let wid = req_id(wo, "id", &wctx, &mut errs).to_string();
                    let wsec = req_bool(wo, "secret", &wctx, &mut errs).unwrap_or(false);
                    let from = wo
                        .get("from")
                        .and_then(|v| parse_point(v, &format!("{wctx}.from"), &mut errs))
                        .unwrap_or([0, 0]);
                    let to = wo
                        .get("to")
                        .and_then(|v| parse_point(v, &format!("{wctx}.to"), &mut errs))
                        .unwrap_or([0, 0]);
                    let wkind = req_str(wo, "kind", 1, &wctx, &mut errs).to_string();
                    if !matches!(
                        wkind.as_str(),
                        "exterior" | "interior" | "pillar" | "railing"
                    ) {
                        errs.push(format!("{wctx}.kind invalid"));
                    }
                    walls.push(Map25dWall {
                        id: wid,
                        secret: wsec,
                        from,
                        to,
                        kind: wkind,
                    });
                }
            } else if lo.contains_key("walls") {
                errs.push(format!("{lctx}.walls must be array"));
            }

            let mut portals = Vec::new();
            if let Some(ps) = lo.get("portals").and_then(StrictJson::as_arr) {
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
                        &mut errs,
                    );
                    let pid = req_id(po, "id", &pctx, &mut errs).to_string();
                    let psec = req_bool(po, "secret", &pctx, &mut errs).unwrap_or(false);
                    let from = po
                        .get("from")
                        .and_then(|v| parse_point(v, &format!("{pctx}.from"), &mut errs))
                        .unwrap_or([0, 0]);
                    let to = po
                        .get("to")
                        .and_then(|v| parse_point(v, &format!("{pctx}.to"), &mut errs))
                        .unwrap_or([0, 0]);
                    let wall_id = req_id(po, "wall_id", &pctx, &mut errs).to_string();
                    let mut prms = [String::new(), String::new()];
                    if let Some(rms) = po.get("rooms").and_then(StrictJson::as_arr) {
                        if rms.len() != 2 {
                            errs.push(format!("{pctx}.rooms must have 2 items"));
                        } else {
                            let a = rms[0].as_str().unwrap_or("");
                            let b = rms[1].as_str().unwrap_or("");
                            if !is_valid_id(a) || !is_valid_id(b) || a == b {
                                errs.push(format!("{pctx}.rooms must have 2 distinct valid ids"));
                            }
                            prms = [a.to_string(), b.to_string()];
                        }
                    } else if po.contains_key("rooms") {
                        errs.push(format!("{pctx}.rooms must be array"));
                    }
                    let pkind = req_str(po, "kind", 1, &pctx, &mut errs).to_string();
                    if !matches!(
                        pkind.as_str(),
                        "door" | "double_door" | "archway" | "secret_door" | "vent"
                    ) {
                        errs.push(format!("{pctx}.kind invalid"));
                    }
                    if pkind == "secret_door" && !psec {
                        errs.push(format!("{pctx}: secret_door requires secret=true"));
                    }
                    let locked = req_bool(po, "locked", &pctx, &mut errs).unwrap_or(false);
                    let alarmed = req_bool(po, "alarmed", &pctx, &mut errs).unwrap_or(false);
                    let label = req_str(po, "label", 0, &pctx, &mut errs).to_string();
                    portals.push(Map25dPortal {
                        id: pid,
                        secret: psec,
                        from,
                        to,
                        wall_id,
                        rooms: prms,
                        kind: pkind,
                        locked,
                        alarmed,
                        label,
                    });
                }
            } else if lo.contains_key("portals") {
                errs.push(format!("{lctx}.portals must be array"));
            }

            let mut features = Vec::new();
            if let Some(fs_arr) = lo.get("features").and_then(StrictJson::as_arr) {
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
                        &mut errs,
                    );
                    let fid = req_id(fo, "id", &fctx, &mut errs).to_string();
                    let fsec = req_bool(fo, "secret", &fctx, &mut errs).unwrap_or(false);
                    let mut rect = [0i32; 4];
                    if let Some(r) = fo.get("rect").and_then(StrictJson::as_arr) {
                        if r.len() != 4 {
                            errs.push(format!("{fctx}.rect must have 4 integers"));
                        } else {
                            let x = r[0].as_i64();
                            let y = r[1].as_i64();
                            let w = r[2].as_i64();
                            let h = r[3].as_i64();
                            match (x, y, w, h) {
                                (Some(x), Some(y), Some(w), Some(h))
                                    if (0..=4096).contains(&x)
                                        && (0..=4096).contains(&y)
                                        && (1..=4096).contains(&w)
                                        && (1..=4096).contains(&h) =>
                                {
                                    rect = [x as i32, y as i32, w as i32, h as i32];
                                }
                                _ => errs.push(format!(
                                    "{fctx}.rect must be [0..=4096, 0..=4096, 1..=4096, 1..=4096]"
                                )),
                            }
                        }
                    } else if fo.contains_key("rect") {
                        errs.push(format!("{fctx}.rect must be array"));
                    }
                    let fkind = req_str(fo, "kind", 1, &fctx, &mut errs).to_string();
                    if !matches!(
                        fkind.as_str(),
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
                    if matches!(fkind.as_str(), "trap" | "alarm") && !fsec {
                        errs.push(format!("{fctx}: trap/alarm requires secret=true"));
                    }
                    let label = req_str(fo, "label", 0, &fctx, &mut errs).to_string();
                    features.push(Map25dFeature {
                        id: fid,
                        secret: fsec,
                        rect,
                        kind: fkind,
                        label,
                    });
                }
            } else if lo.contains_key("features") {
                errs.push(format!("{lctx}.features must be array"));
            }

            levels.push(Map25dLevel {
                id: lid,
                secret: lsec,
                name: lname,
                elevation_ft,
                floor_height_ft,
                cols,
                rows,
                rooms,
                walls,
                portals,
                features,
            });
        }
    } else if obj.contains_key("levels") {
        errs.push("map-25d.levels must be array".to_string());
    }

    let mut links = Vec::new();
    if let Some(lnks) = obj.get("links").and_then(StrictJson::as_arr) {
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
                &mut errs,
            );
            let id = req_id(lo, "id", &ctx, &mut errs).to_string();
            let secret = req_bool(lo, "secret", &ctx, &mut errs).unwrap_or(false);
            let mut parse_end = |field: &str| -> Map25dLinkEnd {
                let ectx = format!("{ctx}.{field}");
                if let Some(eo) = lo.get(field).and_then(StrictJson::as_obj) {
                    check_closed_keys(
                        eo,
                        &["level", "room", "pos"],
                        &["level", "room", "pos"],
                        &ectx,
                        &mut errs,
                    );
                    let level = req_id(eo, "level", &ectx, &mut errs).to_string();
                    let room = req_id(eo, "room", &ectx, &mut errs).to_string();
                    let pos = eo
                        .get("pos")
                        .and_then(|v| parse_point(v, &format!("{ectx}.pos"), &mut errs))
                        .unwrap_or([0, 0]);
                    Map25dLinkEnd { level, room, pos }
                } else {
                    if lo.contains_key(field) {
                        errs.push(format!("{ectx} must be object"));
                    }
                    Map25dLinkEnd {
                        level: String::new(),
                        room: String::new(),
                        pos: [0, 0],
                    }
                }
            };
            let from = parse_end("from");
            let to = parse_end("to");
            let lkind = req_str(lo, "kind", 1, &ctx, &mut errs).to_string();
            if !matches!(
                lkind.as_str(),
                "stairs" | "hatch" | "chute" | "ladder" | "shaft" | "vent"
            ) {
                errs.push(format!("{ctx}.kind invalid"));
            }
            let direction = req_str(lo, "direction", 1, &ctx, &mut errs).to_string();
            if !matches!(direction.as_str(), "both" | "forward") {
                errs.push(format!("{ctx}.direction invalid"));
            }
            let dm_notes = req_str(lo, "dm_notes", 0, &ctx, &mut errs).to_string();
            links.push(Map25dLink {
                id,
                secret,
                from,
                to,
                kind: lkind,
                direction,
                dm_notes,
            });
        }
    } else if obj.contains_key("links") {
        errs.push("map-25d.links must be array".to_string());
    }

    if errs.is_empty() {
        Ok(Map25dDoc {
            schema_version: sv,
            kind: kind.to_string(),
            book_id,
            asset_id,
            page,
            title,
            grid_unit_ft,
            ticks_per_cell,
            north_dir,
            levels,
            links,
        })
    } else {
        Err(errs)
    }
}

// Integer geometry helpers (exact i64 arithmetic, zero floating point)

fn cross2(a: [i32; 2], b: [i32; 2], c: [i32; 2]) -> i64 {
    let abx = (b[0] as i64) - (a[0] as i64);
    let aby = (b[1] as i64) - (a[1] as i64);
    let acx = (c[0] as i64) - (a[0] as i64);
    let acy = (c[1] as i64) - (a[1] as i64);
    abx * acy - aby * acx
}

pub fn point_on_segment_i32(p: [i32; 2], a: [i32; 2], b: [i32; 2]) -> bool {
    if cross2(a, b, p) != 0 {
        return false;
    }
    let min_x = a[0].min(b[0]);
    let max_x = a[0].max(b[0]);
    let min_y = a[1].min(b[1]);
    let max_y = a[1].max(b[1]);
    p[0] >= min_x && p[0] <= max_x && p[1] >= min_y && p[1] <= max_y
}

fn segments_properly_intersect(a: [i32; 2], b: [i32; 2], c: [i32; 2], d: [i32; 2]) -> bool {
    let d1 = cross2(a, b, c);
    let d2 = cross2(a, b, d);
    let d3 = cross2(c, d, a);
    let d4 = cross2(c, d, b);
    ((d1 > 0 && d2 < 0) || (d1 < 0 && d2 > 0)) && ((d3 > 0 && d4 < 0) || (d3 < 0 && d4 > 0))
}

fn segments_overlap_collinear(a: [i32; 2], b: [i32; 2], c: [i32; 2], d: [i32; 2]) -> bool {
    if cross2(a, b, c) != 0 || cross2(a, b, d) != 0 {
        return false;
    }
    let (a0, a1) = if a <= b { (a, b) } else { (b, a) };
    let (c0, c1) = if c <= d { (c, d) } else { (d, c) };
    let start = a0.max(c0);
    let end = a1.min(c1);
    start < end
}

/// Signed double area in screen coords (+x right, +y down). Positive = clockwise.
fn polygon_signed_area2(poly: &[[i32; 2]]) -> i64 {
    let n = poly.len();
    let mut sum = 0i64;
    for i in 0..n {
        let p = poly[i];
        let q = poly[(i + 1) % n];
        sum += (p[0] as i64) * (q[1] as i64) - (q[0] as i64) * (p[1] as i64);
    }
    sum
}

fn polygon_is_simple(poly: &[[i32; 2]]) -> bool {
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
                // Adjacent edges share one endpoint; reject 180-degree foldback
                if segments_overlap_collinear(a, b, c, d) {
                    return false;
                }
                continue;
            }
            if segments_properly_intersect(a, b, c, d)
                || point_on_segment_i32(c, a, b)
                || point_on_segment_i32(d, a, b)
                || point_on_segment_i32(a, c, d)
                || point_on_segment_i32(b, c, d)
            {
                return false;
            }
        }
    }
    true
}

/// Point strictly inside simple polygon using exact integer ray-casting (scaled by 2
/// so half-integer midpoints can also be tested).
fn point_strictly_inside_poly_2x(px2: i64, py2: i64, poly: &[[i32; 2]]) -> bool {
    let n = poly.len();
    // First reject if on any edge
    for i in 0..n {
        let ax = (poly[i][0] as i64) * 2;
        let ay = (poly[i][1] as i64) * 2;
        let bx = (poly[(i + 1) % n][0] as i64) * 2;
        let by = (poly[(i + 1) % n][1] as i64) * 2;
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
        let ax = (poly[i][0] as i64) * 2;
        let ay = (poly[i][1] as i64) * 2;
        let bx = (poly[(i + 1) % n][0] as i64) * 2;
        let by = (poly[(i + 1) % n][1] as i64) * 2;
        if (ay > py2) != (by > py2) {
            // Check px2 < ax + (py2 - ay) * (bx - ax) / (by - ay)
            let dy = by - ay;
            let lhs = (px2 - ax) * dy;
            let rhs = (py2 - ay) * (bx - ax);
            let hit = if dy > 0 { lhs < rhs } else { lhs > rhs };
            if hit {
                inside = !inside;
            }
        }
    }
    inside
}

fn polygons_overlap_interior(a: &[[i32; 2]], b: &[[i32; 2]]) -> bool {
    // 1. Any edge of A properly intersects an edge of B
    for i in 0..a.len() {
        let a0 = a[i];
        let a1 = a[(i + 1) % a.len()];
        for j in 0..b.len() {
            let b0 = b[j];
            let b1 = b[(j + 1) % b.len()];
            if segments_properly_intersect(a0, a1, b0, b1) {
                return true;
            }
        }
    }
    // 2. Any vertex or edge midpoint of A is strictly inside B (or vice versa)
    for i in 0..a.len() {
        let p = a[i];
        if point_strictly_inside_poly_2x((p[0] as i64) * 2, (p[1] as i64) * 2, b) {
            return true;
        }
        let q = a[(i + 1) % a.len()];
        if point_strictly_inside_poly_2x(
            (p[0] as i64) + (q[0] as i64),
            (p[1] as i64) + (q[1] as i64),
            b,
        ) {
            return true;
        }
    }
    for i in 0..b.len() {
        let p = b[i];
        if point_strictly_inside_poly_2x((p[0] as i64) * 2, (p[1] as i64) * 2, a) {
            return true;
        }
        let q = b[(i + 1) % b.len()];
        if point_strictly_inside_poly_2x(
            (p[0] as i64) + (q[0] as i64),
            (p[1] as i64) + (q[1] as i64),
            a,
        ) {
            return true;
        }
    }
    // 3. Identical vertex sets (same polygon duplicated)
    if a.len() == b.len() {
        let sa: BTreeSet<[i32; 2]> = a.iter().copied().collect();
        let sb: BTreeSet<[i32; 2]> = b.iter().copied().collect();
        if sa == sb {
            return true;
        }
    }
    false
}

fn segment_on_poly_boundary(a: [i32; 2], b: [i32; 2], poly: &[[i32; 2]]) -> bool {
    let n = poly.len();
    for i in 0..n {
        let p = poly[i];
        let q = poly[(i + 1) % n];
        if point_on_segment_i32(a, p, q) && point_on_segment_i32(b, p, q) {
            return true;
        }
    }
    false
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

fn point_in_or_on_poly_scaled(px: i128, py: i128, scale: i128, poly: &[[i32; 2]]) -> bool {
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

fn point_in_or_on_poly_2x(px2: i64, py2: i64, poly: &[[i32; 2]]) -> bool {
    point_in_or_on_poly_scaled(px2 as i128, py2 as i128, 2, poly)
}

/// Exact rational-parameter check that every point along segment `a -> b` lies in/on
/// the union of `pub_polys` (catches walls spanning across sandwiched secret rooms).
fn segment_covered_by_public_rooms(a: [i32; 2], b: [i32; 2], pub_polys: &[&[[i32; 2]]]) -> bool {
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
            if point_on_segment_i32(p, a, b) {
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

fn validate_map25d_semantic(doc: &Map25dDoc) -> std::result::Result<(), Vec<String>> {
    let mut errs = Vec::new();
    let mut level_ids = BTreeSet::new();
    type LevelMeta<'a> = (bool, i32, i32, BTreeMap<&'a str, (bool, &'a [[i32; 2]])>);
    let mut level_meta: BTreeMap<&str, LevelMeta<'_>> = BTreeMap::new();

    for lvl in &doc.levels {
        if !level_ids.insert(lvl.id.as_str()) {
            errs.push(format!("map-25d duplicate level id `{}`", lvl.id));
        }
        let max_x = (lvl.cols * doc.ticks_per_cell) as i32;
        let max_y = (lvl.rows * doc.ticks_per_cell) as i32;

        let mut room_map: BTreeMap<&str, &Map25dRoom> = BTreeMap::new();
        let mut room_sec: BTreeMap<&str, (bool, &[[i32; 2]])> = BTreeMap::new();
        let mut pub_polys: Vec<&[[i32; 2]]> = Vec::new();

        for r in &lvl.rooms {
            if room_map.insert(r.id.as_str(), r).is_some() {
                errs.push(format!("level `{}` duplicate room id `{}`", lvl.id, r.id));
            }
            room_sec.insert(r.id.as_str(), (r.secret, r.polygon.as_slice()));
            for &[x, y] in &r.polygon {
                if x < 0 || x > max_x || y < 0 || y > max_y {
                    errs.push(format!(
                        "level `{}` room `{}` vertex [{x},{y}] exceeds bounds [{max_x},{max_y}]",
                        lvl.id, r.id
                    ));
                }
            }
            if !polygon_is_simple(&r.polygon) {
                errs.push(format!(
                    "level `{}` room `{}` polygon is self-intersecting or degenerate",
                    lvl.id, r.id
                ));
            } else if polygon_signed_area2(&r.polygon) <= 0 {
                errs.push(format!(
                    "level `{}` room `{}` polygon must be clockwise (positive screen-space area)",
                    lvl.id, r.id
                ));
            }
            if !r.secret {
                pub_polys.push(&r.polygon);
            }
        }

        // Pairwise room non-overlap check
        for i in 0..lvl.rooms.len() {
            for j in (i + 1)..lvl.rooms.len() {
                if polygons_overlap_interior(&lvl.rooms[i].polygon, &lvl.rooms[j].polygon) {
                    errs.push(format!(
                        "level `{}` rooms `{}` and `{}` overlap",
                        lvl.id, lvl.rooms[i].id, lvl.rooms[j].id
                    ));
                }
            }
        }

        // Walls
        let mut walls_by_id: BTreeMap<&str, &Map25dWall> = BTreeMap::new();
        for w in &lvl.walls {
            if walls_by_id.insert(w.id.as_str(), w).is_some() {
                errs.push(format!("level `{}` duplicate wall id `{}`", lvl.id, w.id));
            }
            if w.from == w.to {
                errs.push(format!(
                    "level `{}` wall `{}` has zero length",
                    lvl.id, w.id
                ));
            }
            for [x, y] in [w.from, w.to] {
                if x < 0 || x > max_x || y < 0 || y > max_y {
                    errs.push(format!(
                        "level `{}` wall `{}` point [{x},{y}] exceeds bounds [{max_x},{max_y}]",
                        lvl.id, w.id
                    ));
                }
            }
            // Anti-spoiler wall check: on a public level with public rooms, every sub-segment of
            // a public wall must remain covered by public rooms (catches sandwiched secret rooms).
            if !lvl.secret
                && !w.secret
                && !pub_polys.is_empty()
                && w.from != w.to
                && !segment_covered_by_public_rooms(w.from, w.to, &pub_polys)
            {
                errs.push(format!(
                    "level `{}` public wall `{}` extends outside public rooms",
                    lvl.id, w.id
                ));
            }
        }

        // Portals
        let mut portal_ids = BTreeSet::new();
        type WallPortalSpan<'a> = (&'a str, [i32; 2], [i32; 2]);
        let mut portals_by_wall: BTreeMap<&str, Vec<WallPortalSpan<'_>>> = BTreeMap::new();
        for p in &lvl.portals {
            if !portal_ids.insert(p.id.as_str()) {
                errs.push(format!("level `{}` duplicate portal id `{}`", lvl.id, p.id));
            }
            if p.from == p.to {
                errs.push(format!(
                    "level `{}` portal `{}` has zero length",
                    lvl.id, p.id
                ));
            }
            match walls_by_id.get(p.wall_id.as_str()) {
                None => errs.push(format!(
                    "level `{}` portal `{}` references unknown wall `{}`",
                    lvl.id, p.id, p.wall_id
                )),
                Some(w) => {
                    if !point_on_segment_i32(p.from, w.from, w.to)
                        || !point_on_segment_i32(p.to, w.from, w.to)
                    {
                        errs.push(format!(
                            "level `{}` portal `{}` is not collinear/contained on wall `{}`",
                            lvl.id, p.id, p.wall_id
                        ));
                    } else if p.from != p.to {
                        let list = portals_by_wall.entry(p.wall_id.as_str()).or_default();
                        for &(prev_id, prev_a, prev_b) in list.iter() {
                            if segments_overlap_collinear(p.from, p.to, prev_a, prev_b) {
                                errs.push(format!(
                                    "level `{}` portals `{prev_id}` and `{}` overlap on wall `{}`",
                                    lvl.id, p.id, p.wall_id
                                ));
                            }
                        }
                        list.push((p.id.as_str(), p.from, p.to));
                    }
                }
            }
            for r_id in &p.rooms {
                if r_id == "outside" {
                    continue;
                }
                match room_map.get(r_id.as_str()) {
                    None => errs.push(format!(
                        "level `{}` portal `{}` references unknown room `{r_id}`",
                        lvl.id, p.id
                    )),
                    Some(room) => {
                        if room.secret && !p.secret {
                            errs.push(format!(
                                "level `{}` public portal `{}` connects to secret room `{r_id}`",
                                lvl.id, p.id
                            ));
                        }
                        if !segment_on_poly_boundary(p.from, p.to, &room.polygon) {
                            errs.push(format!(
                                "level `{}` portal `{}` does not lie on boundary of adjacent room `{r_id}`",
                                lvl.id, p.id
                            ));
                        }
                    }
                }
            }
        }

        // Features
        let mut feat_ids = BTreeSet::new();
        for f in &lvl.features {
            if !feat_ids.insert(f.id.as_str()) {
                errs.push(format!(
                    "level `{}` duplicate feature id `{}`",
                    lvl.id, f.id
                ));
            }
            let [x, y, w, h] = f.rect;
            if x + w > max_x || y + h > max_y {
                errs.push(format!(
                    "level `{}` feature `{}` rect exceeds bounds [{max_x},{max_y}]",
                    lvl.id, f.id
                ));
            }
        }

        level_meta.insert(lvl.id.as_str(), (lvl.secret, max_x, max_y, room_sec));
    }

    // Links
    let mut link_ids = BTreeSet::new();
    type LinkEndKey<'a> = (&'a str, &'a str, [i32; 2]);
    let mut seen_link_pairs: BTreeSet<(LinkEndKey<'_>, LinkEndKey<'_>)> = BTreeSet::new();
    for lnk in &doc.links {
        if !link_ids.insert(lnk.id.as_str()) {
            errs.push(format!("map-25d duplicate link id `{}`", lnk.id));
        }
        let end_a = (
            lnk.from.level.as_str(),
            lnk.from.room.as_str(),
            lnk.from.pos,
        );
        let end_b = (lnk.to.level.as_str(), lnk.to.room.as_str(), lnk.to.pos);
        if end_a == end_b {
            errs.push(format!("map-25d link `{}` is a self-link", lnk.id));
        } else {
            let canon = if end_a <= end_b {
                (end_a, end_b)
            } else {
                (end_b, end_a)
            };
            if !seen_link_pairs.insert(canon) {
                errs.push(format!(
                    "map-25d link `{}` duplicates or reverses an existing link",
                    lnk.id
                ));
            }
        }
        for (side, ep) in [("from", &lnk.from), ("to", &lnk.to)] {
            match level_meta.get(ep.level.as_str()) {
                None => errs.push(format!(
                    "link `{}`.{side} references unknown level `{}`",
                    lnk.id, ep.level
                )),
                Some((lsec, max_x, max_y, rmap)) => {
                    if ep.pos[0] > *max_x || ep.pos[1] > *max_y {
                        errs.push(format!(
                            "link `{}`.{side} pos exceeds level `{}` bounds",
                            lnk.id, ep.level
                        ));
                    }
                    match rmap.get(ep.room.as_str()) {
                        None => errs.push(format!(
                            "link `{}`.{side} references unknown room `{}` in level `{}`",
                            lnk.id, ep.room, ep.level
                        )),
                        Some(&(rsec, rpoly)) => {
                            if !lnk.secret && (*lsec || rsec) {
                                errs.push(format!(
                                    "public link `{}`.{side} points into secret level/room `{}/{}`",
                                    lnk.id, ep.level, ep.room
                                ));
                            }
                            if !rpoly.is_empty()
                                && !point_in_or_on_poly_2x(
                                    (ep.pos[0] as i64) * 2,
                                    (ep.pos[1] as i64) * 2,
                                    rpoly,
                                )
                            {
                                errs.push(format!(
                                    "link `{}`.{side} pos [{},{}] is outside room `{}`",
                                    lnk.id, ep.pos[0], ep.pos[1], ep.room
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

// ---------------------------------------------------------------------------
// map-topology Schema & Semantic (Endpoints, Elevation Closure)
// ---------------------------------------------------------------------------

fn parse_topology_schema(
    obj: &BTreeMap<String, StrictJson>,
) -> std::result::Result<MapTopologyDoc, Vec<String>> {
    let mut errs = Vec::new();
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
        &mut errs,
    );
    let sv = req_int(obj, "schema_version", 1, 1, "map-topology", &mut errs).unwrap_or(0) as u32;
    let kind = req_str(obj, "kind", 1, "map-topology", &mut errs);
    if kind != "map-topology" {
        errs.push("map-topology.kind must be 'map-topology'".to_string());
    }
    let book_id = req_id(obj, "book_id", "map-topology", &mut errs).to_string();
    let asset_id = req_id(obj, "asset_id", "map-topology", &mut errs).to_string();
    let page = req_int(obj, "page", 1, 100_000, "map-topology", &mut errs).unwrap_or(0) as u32;
    let projection = req_str(obj, "projection", 1, "map-topology", &mut errs).to_string();
    if !matches!(
        projection.as_str(),
        "isometric" | "regional" | "grid" | "diagram" | "other"
    ) {
        errs.push("map-topology.projection invalid".to_string());
    }
    let dm_notes = req_str(obj, "dm_notes", 0, "map-topology", &mut errs).to_string();

    let mut nodes = Vec::new();
    if let Some(ns) = obj.get("nodes").and_then(StrictJson::as_arr) {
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
                &mut errs,
            );
            let id = req_id(no, "id", &ctx, &mut errs).to_string();
            let secret = req_bool(no, "secret", &ctx, &mut errs).unwrap_or(false);
            let name = req_str(no, "name", 1, &ctx, &mut errs).to_string();
            let level = match no.get("level") {
                Some(StrictJson::Null) => None,
                Some(StrictJson::Str(s)) if is_valid_id(s) => Some(s.clone()),
                _ => {
                    errs.push(format!("{ctx}.level must be valid id or null"));
                    None
                }
            };
            let elevation_ft = match no.get("elevation_ft") {
                Some(StrictJson::Null) => None,
                Some(StrictJson::Int(v)) if (-100_000..=100_000).contains(v) => Some(*v as i32),
                _ => {
                    errs.push(format!("{ctx}.elevation_ft must be int or null"));
                    None
                }
            };
            let external = match no.get("external") {
                Some(StrictJson::Null) => None,
                Some(StrictJson::Obj(eo)) => {
                    let ectx = format!("{ctx}.external");
                    check_closed_keys(
                        eo,
                        &["asset_id", "node_id"],
                        &["asset_id", "node_id"],
                        &ectx,
                        &mut errs,
                    );
                    let ea = req_id(eo, "asset_id", &ectx, &mut errs).to_string();
                    let en = req_id(eo, "node_id", &ectx, &mut errs).to_string();
                    Some(ExternalRef {
                        asset_id: ea,
                        node_id: en,
                    })
                }
                _ => {
                    errs.push(format!("{ctx}.external must be object or null"));
                    None
                }
            };
            let n_notes = req_str(no, "dm_notes", 0, &ctx, &mut errs).to_string();
            nodes.push(TopologyNode {
                id,
                secret,
                name,
                level,
                elevation_ft,
                external,
                dm_notes: n_notes,
            });
        }
    } else if obj.contains_key("nodes") {
        errs.push("map-topology.nodes must be array".to_string());
    }

    let mut edges = Vec::new();
    if let Some(es) = obj.get("edges").and_then(StrictJson::as_arr) {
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
                &mut errs,
            );
            let id = req_id(eo, "id", &ctx, &mut errs).to_string();
            let secret = req_bool(eo, "secret", &ctx, &mut errs).unwrap_or(false);
            let from = req_id(eo, "from", &ctx, &mut errs).to_string();
            let to = req_id(eo, "to", &ctx, &mut errs).to_string();
            let ekind = req_str(eo, "kind", 1, &ctx, &mut errs).to_string();
            if !matches!(
                ekind.as_str(),
                "passage" | "stairs" | "route" | "portal" | "relation" | "other"
            ) {
                errs.push(format!("{ctx}.kind invalid"));
            }
            let direction = req_str(eo, "direction", 1, &ctx, &mut errs).to_string();
            if !matches!(direction.as_str(), "both" | "forward") {
                errs.push(format!("{ctx}.direction invalid"));
            }
            let delta_ft = match eo.get("delta_ft") {
                Some(StrictJson::Null) => None,
                Some(StrictJson::Int(v)) if (-100_000..=100_000).contains(v) => Some(*v as i32),
                _ => {
                    errs.push(format!("{ctx}.delta_ft must be int or null"));
                    None
                }
            };
            let e_notes = req_str(eo, "dm_notes", 0, &ctx, &mut errs).to_string();
            edges.push(TopologyEdge {
                id,
                secret,
                from,
                to,
                kind: ekind,
                direction,
                delta_ft,
                dm_notes: e_notes,
            });
        }
    } else if obj.contains_key("edges") {
        errs.push("map-topology.edges must be array".to_string());
    }

    if errs.is_empty() {
        Ok(MapTopologyDoc {
            schema_version: sv,
            kind: kind.to_string(),
            book_id,
            asset_id,
            page,
            projection,
            nodes,
            edges,
            dm_notes,
        })
    } else {
        Err(errs)
    }
}

fn validate_topology_semantic(doc: &MapTopologyDoc) -> std::result::Result<(), Vec<String>> {
    let mut errs = Vec::new();
    let mut node_map: BTreeMap<&str, &TopologyNode> = BTreeMap::new();
    for n in &doc.nodes {
        if node_map.insert(n.id.as_str(), n).is_some() {
            errs.push(format!("map-topology duplicate node id `{}`", n.id));
        }
    }
    let mut edge_ids = BTreeSet::new();
    let mut adj: BTreeMap<&str, Vec<(&str, i64, &str)>> = BTreeMap::new();
    for e in &doc.edges {
        if !edge_ids.insert(e.id.as_str()) {
            errs.push(format!("map-topology duplicate edge id `{}`", e.id));
        }
        let from_n = node_map.get(e.from.as_str());
        let to_n = node_map.get(e.to.as_str());
        if from_n.is_none() {
            errs.push(format!(
                "topology edge `{}` from=`{}` not in nodes",
                e.id, e.from
            ));
        }
        if to_n.is_none() {
            errs.push(format!(
                "topology edge `{}` to=`{}` not in nodes",
                e.id, e.to
            ));
        }
        if let (Some(fn_), Some(tn_), Some(delta)) = (from_n, to_n, e.delta_ft) {
            if let (Some(fe), Some(te)) = (fn_.elevation_ft, tn_.elevation_ft) {
                if (te as i64) - (fe as i64) != (delta as i64) {
                    errs.push(format!(
                        "topology edge `{}` elevation mismatch: to({te}) - from({fe}) != delta_ft({delta})",
                        e.id
                    ));
                }
            }
            adj.entry(e.from.as_str()).or_default().push((
                e.to.as_str(),
                delta as i64,
                e.id.as_str(),
            ));
            adj.entry(e.to.as_str()).or_default().push((
                e.from.as_str(),
                -(delta as i64),
                e.id.as_str(),
            ));
        }
    }

    // Cycle & absolute elevation closure check across connected components of known-delta edges
    let mut potential: BTreeMap<&str, i64> = BTreeMap::new();
    for n in &doc.nodes {
        let start = n.id.as_str();
        if potential.contains_key(start) || !adj.contains_key(start) {
            continue;
        }
        potential.insert(start, 0);
        let mut anchor: Option<i64> = n.elevation_ft.map(|e| e as i64);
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
                        if let Some(ve) = node_map.get(v).and_then(|vn| vn.elevation_ft) {
                            let derived_anchor = (ve as i64) - expected;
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

    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

// ---------------------------------------------------------------------------
// handout-text Schema & Semantic
// ---------------------------------------------------------------------------

fn parse_handout_text_schema(
    obj: &BTreeMap<String, StrictJson>,
) -> std::result::Result<HandoutTextDoc, Vec<String>> {
    let mut errs = Vec::new();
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
        &mut errs,
    );
    let sv = req_int(obj, "schema_version", 1, 1, "handout-text", &mut errs).unwrap_or(0) as u32;
    let kind = req_str(obj, "kind", 1, "handout-text", &mut errs);
    if kind != "handout-text" {
        errs.push("handout-text.kind must be 'handout-text'".to_string());
    }
    let book_id = req_id(obj, "book_id", "handout-text", &mut errs).to_string();
    let asset_id = req_id(obj, "asset_id", "handout-text", &mut errs).to_string();
    let page = req_int(obj, "page", 1, 100_000, "handout-text", &mut errs).unwrap_or(0) as u32;
    let language = req_str(obj, "language", 1, "handout-text", &mut errs).to_string();
    let final_lf = req_bool(obj, "final_lf", "handout-text", &mut errs).unwrap_or(false);
    let line_count =
        req_int(obj, "line_count", 1, 10_000, "handout-text", &mut errs).unwrap_or(0) as u32;
    let text_sha256 = req_sha(obj, "text_sha256", "handout-text", &mut errs).to_string();
    let layout_required =
        req_bool(obj, "layout_required", "handout-text", &mut errs).unwrap_or(false);

    let mut verbatim_text = Vec::new();
    if let Some(lines) = obj.get("verbatim_text").and_then(StrictJson::as_arr) {
        if lines.is_empty() || lines.len() > MAX_COLLECTION_ITEMS {
            errs.push("handout-text.verbatim_text must have 1..=10000 lines".to_string());
        }
        for (i, l) in lines.iter().enumerate() {
            match l.as_str() {
                Some(s) if s.len() <= MAX_STRING_LEN && is_no_newline(s) => {
                    verbatim_text.push(s.to_string());
                }
                _ => errs.push(format!(
                    "handout-text.verbatim_text[{i}] must be string without CR/LF"
                )),
            }
        }
    } else if obj.contains_key("verbatim_text") {
        errs.push("handout-text.verbatim_text must be array".to_string());
    }

    let mut dm_clue_mapping = Vec::new();
    if let Some(clues) = obj.get("dm_clue_mapping").and_then(StrictJson::as_arr) {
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
                &mut errs,
            );
            let first = req_int(co, "first", 1, 10_000, &ctx, &mut errs).unwrap_or(0) as u32;
            let last = req_int(co, "last", 1, 10_000, &ctx, &mut errs).unwrap_or(0) as u32;
            let note = req_str(co, "note", 1, &ctx, &mut errs).to_string();
            dm_clue_mapping.push(ClueMapping { first, last, note });
        }
    } else if obj.contains_key("dm_clue_mapping") {
        errs.push("handout-text.dm_clue_mapping must be array".to_string());
    }

    if errs.is_empty() {
        Ok(HandoutTextDoc {
            schema_version: sv,
            kind: kind.to_string(),
            book_id,
            asset_id,
            page,
            language,
            verbatim_text,
            final_lf,
            line_count,
            text_sha256,
            layout_required,
            dm_clue_mapping,
        })
    } else {
        Err(errs)
    }
}

fn validate_handout_text_semantic(doc: &HandoutTextDoc) -> std::result::Result<(), Vec<String>> {
    let mut errs = Vec::new();
    if doc.line_count as usize != doc.verbatim_text.len() {
        errs.push(format!(
            "handout-text line_count ({}) != verbatim_text.len() ({})",
            doc.line_count,
            doc.verbatim_text.len()
        ));
    }
    let rendered = render_handout_text(doc);
    let actual_sha = sha256_hex(&rendered);
    if actual_sha != doc.text_sha256 {
        errs.push(format!(
            "handout-text text_sha256 mismatch (expected {}, computed {actual_sha})",
            doc.text_sha256
        ));
    }
    for (i, c) in doc.dm_clue_mapping.iter().enumerate() {
        if c.first < 1 || c.first > c.last || c.last > doc.line_count {
            errs.push(format!(
                "handout-text dm_clue_mapping[{i}] range [{}..={}] invalid for line_count={}",
                c.first, c.last, doc.line_count
            ));
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_json_rejects_dup_keys_depth_and_float_for_int() {
        assert!(parse_strict_json_str(r#"{"a":1,"a":2}"#).is_err());
        assert!(parse_strict_json_str(r#"{"a":{"b":1,"b":2}}"#).is_err());
        let deep = format!("{}1{}", "[".repeat(33), "]".repeat(33));
        assert!(parse_strict_json_str(&deep).is_err());
        let ok_deep = format!("{}1{}", "[".repeat(32), "]".repeat(32));
        assert!(parse_strict_json_str(&ok_deep).is_ok());

        let v = parse_strict_json_str(r#"{"n":1.0,"e":1e2,"i":42}"#).unwrap();
        let obj = v.as_obj().unwrap();
        assert!(obj["n"].as_i64().is_none());
        assert!(obj["e"].as_i64().is_none());
        assert_eq!(obj["i"].as_i64(), Some(42));
    }

    #[test]
    fn handout_text_respects_final_lf_false() {
        let lines = vec!["Alpha".to_string(), "Beta".to_string()];
        let no_lf_sha = sha256_hex(b"Alpha\nBeta");
        let doc = HandoutTextDoc {
            schema_version: 1,
            kind: "handout-text".to_string(),
            book_id: "b1".to_string(),
            asset_id: "p0001-h1".to_string(),
            page: 1,
            language: "en".to_string(),
            verbatim_text: lines,
            final_lf: false,
            line_count: 2,
            text_sha256: no_lf_sha,
            layout_required: false,
            dm_clue_mapping: vec![],
        };
        assert_eq!(render_handout_text(&doc), b"Alpha\nBeta");
        assert!(validate_handout_text_semantic(&doc).is_ok());
    }
}
