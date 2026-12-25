//! Std-only replayable contract validator for `docs/schemas/bundled-assets-v2.schema.json`
//! and all synthetic fixtures under `docs/schemas/fixtures/bundled-assets-v2/`.
//!
//! Zero external dependencies (preserves `tools/talkdnd-dev` std-only invariant).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    fn as_obj(&self) -> Option<&BTreeMap<String, Json>> {
        match self {
            Json::Obj(m) => Some(m),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Int(n) => Some(*n),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
    allow_dups: bool,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str, allow_dups: bool) -> Self {
        Self {
            bytes: src.as_bytes(),
            pos: 0,
            allow_dups,
            depth: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b'\t' | b'\r' | b'\n' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self) -> Result<Json, String> {
        self.skip_ws();
        let b = self.peek().ok_or_else(|| "unexpected EOF".to_string())?;
        match b {
            b'{' => self.parse_obj(),
            b'[' => self.parse_arr(),
            b'"' => self.parse_str().map(Json::Str),
            b't' => self.expect_lit(b"true", Json::Bool(true)),
            b'f' => self.expect_lit(b"false", Json::Bool(false)),
            b'n' => self.expect_lit(b"null", Json::Null),
            b'-' | b'0'..=b'9' => self.parse_num(),
            _ => Err(format!("unexpected byte 0x{:02x} at {}", b, self.pos)),
        }
    }

    fn expect_lit(&mut self, lit: &[u8], val: Json) -> Result<Json, String> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(format!("invalid literal at {}", self.pos))
        }
    }

    fn parse_obj(&mut self) -> Result<Json, String> {
        self.depth += 1;
        if self.depth > 32 {
            return Err("max nesting depth 32 exceeded".to_string());
        }
        self.pos += 1; // '{'
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Json::Obj(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(format!("expected string key at {}", self.pos));
            }
            let key = self.parse_str()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at {}", self.pos));
            }
            self.pos += 1;
            let val = self.parse_value()?;
            if !self.allow_dups && map.contains_key(&key) {
                return Err(format!("Duplicate key: {key}"));
            }
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Json::Obj(map));
                }
                _ => return Err(format!("expected ',' or '}}' at {}", self.pos)),
            }
        }
    }

    fn parse_arr(&mut self) -> Result<Json, String> {
        self.depth += 1;
        if self.depth > 32 {
            return Err("max nesting depth 32 exceeded".to_string());
        }
        self.pos += 1; // '['
        let mut arr = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Json::Arr(arr));
        }
        loop {
            arr.push(self.parse_value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    self.depth -= 1;
                    return Ok(Json::Arr(arr));
                }
                _ => return Err(format!("expected ',' or ']' at {}", self.pos)),
            }
        }
    }

    fn parse_str(&mut self) -> Result<String, String> {
        self.pos += 1; // '"'
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self
                    .bytes
                    .get(self.pos)
                    .ok_or_else(|| "unterminated escape".to_string())?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                return Err("unpaired high surrogate".to_string());
                            }
                            self.pos += 2;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("invalid low surrogate".to_string());
                            }
                            let cp =
                                0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            let ch = char::from_u32(cp)
                                .ok_or_else(|| "invalid unicode scalar".to_string())?;
                            out.push(ch);
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return Err("unpaired low surrogate".to_string());
                        } else {
                            let ch = char::from_u32(code as u32)
                                .ok_or_else(|| "invalid unicode scalar".to_string())?;
                            out.push(ch);
                        }
                    }
                    _ => return Err(format!("invalid escape \\{}", esc as char)),
                }
            } else if b < 0x20 {
                return Err(format!("unescaped control byte 0x{:02x}", b));
            } else {
                let s = std::str::from_utf8(&self.bytes[self.pos..])
                    .map_err(|_| "invalid utf-8".to_string())?;
                let ch = s.chars().next().ok_or_else(|| "eof".to_string())?;
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err("unterminated string".to_string())
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| "truncated \\u escape".to_string())?;
        let s = std::str::from_utf8(slice).map_err(|_| "invalid hex".to_string())?;
        self.pos += 4;
        u16::from_str_radix(s, 16).map_err(|_| format!("invalid hex escape {s}"))
    }

    fn parse_num(&mut self) -> Result<Json, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("invalid number at {}", self.pos)),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("invalid fraction at {}", self.pos));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("invalid exponent at {}", self.pos));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).unwrap();
        if is_float {
            let f: f64 = s.parse().map_err(|_| format!("bad float {s}"))?;
            if !f.is_finite() {
                return Err("non-finite float".to_string());
            }
            Ok(Json::Float(f))
        } else {
            let n: i64 = s.parse().map_err(|_| format!("integer overflow {s}"))?;
            Ok(Json::Int(n))
        }
    }
}

fn parse_json(src: &str, allow_dups: bool) -> Result<Json, String> {
    let mut p = Parser::new(src, allow_dups);
    let v = p.parse_value()?;
    p.skip_ws();
    if p.pos != p.bytes.len() {
        return Err(format!("trailing data at byte {}", p.pos));
    }
    Ok(v)
}

// Pure-Rust FIPS 180-4 SHA-256 (std-only).
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

// Strict whole-string validators (NO trailing `\n` bypass).
fn is_valid_id(s: &str) -> bool {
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

fn is_valid_sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_safe_rel_path(s: &str) -> bool {
    if s.is_empty() || s == "book.manifest.json" {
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

fn is_no_newline(s: &str) -> bool {
    !s.contains('\n') && !s.contains('\r')
}

fn check_allowed_keys(
    obj: &BTreeMap<String, Json>,
    allowed: &[&str],
    required: &[&str],
    ctx: &str,
    errs: &mut Vec<String>,
) {
    for k in obj.keys() {
        if !allowed.contains(&k.as_str()) {
            errs.push(format!("{ctx}: unknown field '{k}'"));
        }
    }
    for req in required {
        if !obj.contains_key(*req) {
            errs.push(format!("{ctx}: missing required field '{req}'"));
        }
    }
}

fn validate_schema(doc: &Json) -> Vec<String> {
    let mut errs = Vec::new();
    let Some(obj) = doc.as_obj() else {
        errs.push("root must be object".to_string());
        return errs;
    };
    if let Some(kind) = obj.get("kind").and_then(Json::as_str) {
        match kind {
            "visual-prompts" => validate_visual_prompts_schema(obj, &mut errs),
            "map-25d" => validate_map25d_schema(obj, &mut errs),
            "map-topology" => validate_topology_schema(obj, &mut errs),
            "handout-text" => validate_handout_schema(obj, &mut errs),
            other => errs.push(format!("unknown kind '{other}'")),
        }
    } else if obj.contains_key("schema_version") {
        validate_manifest_schema(obj, &mut errs);
    } else {
        errs.push("document must have schema_version or kind".to_string());
    }
    errs
}

fn validate_manifest_schema(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    check_allowed_keys(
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
    if obj.get("schema_version").and_then(Json::as_i64) != Some(2) {
        errs.push("manifest.schema_version must be integer 2".to_string());
    }
    for k in ["id", "slug"] {
        if let Some(s) = obj.get(k).and_then(Json::as_str) {
            if !is_valid_id(s) {
                errs.push(format!("manifest.{k} invalid id '{s}'"));
            }
        } else if obj.contains_key(k) {
            errs.push(format!("manifest.{k} must be string"));
        }
    }
    if let Some(s) = obj.get("content_digest").and_then(Json::as_str) {
        if !is_valid_sha(s) {
            errs.push("manifest.content_digest invalid sha256".to_string());
        }
    }
    match obj.get("category").and_then(Json::as_str) {
        Some("rules") => {
            if !obj.contains_key("edition") || !obj.contains_key("book_kind") {
                errs.push("rules manifest requires edition and book_kind".to_string());
            }
            if obj.contains_key("combat_coverage") {
                errs.push("rules manifest forbids combat_coverage".to_string());
            }
            if !matches!(
                obj.get("edition").and_then(Json::as_str),
                Some("2014" | "2024")
            ) {
                errs.push("rules manifest invalid edition".to_string());
            }
            if !matches!(
                obj.get("book_kind").and_then(Json::as_str),
                Some("phb" | "dmg" | "mm")
            ) {
                errs.push("rules manifest invalid book_kind".to_string());
            }
        }
        Some("adventure") => {
            if !obj.contains_key("combat_coverage") {
                errs.push("adventure manifest requires combat_coverage".to_string());
            }
            if obj.contains_key("edition") || obj.contains_key("book_kind") {
                errs.push("adventure manifest forbids edition/book_kind".to_string());
            }
            if let Some(cc) = obj.get("combat_coverage").and_then(Json::as_obj) {
                check_allowed_keys(
                    cc,
                    &["status", "encounters", "editions", "gaps"],
                    &["status", "encounters", "editions", "gaps"],
                    "combat_coverage",
                    errs,
                );
                if let Some(eds) = cc.get("editions").and_then(Json::as_arr) {
                    if eds.len() > 2 {
                        errs.push("combat_coverage.editions maxItems 2".to_string());
                    }
                    let mut seen = BTreeSet::new();
                    for e in eds {
                        if let Some(es) = e.as_str() {
                            if !matches!(es, "2014" | "2024") || !seen.insert(es) {
                                errs.push("combat_coverage.editions invalid/dup".to_string());
                            }
                        } else {
                            errs.push("combat_coverage.editions must be string".to_string());
                        }
                    }
                }
            }
        }
        _ => errs.push("manifest.category must be rules or adventure".to_string()),
    }
    if let Some(files) = obj.get("files").and_then(Json::as_obj) {
        for (path, entry) in files {
            if !is_safe_rel_path(path) {
                errs.push(format!("manifest.files unsafe path '{path}'"));
            }
            if let Some(eo) = entry.as_obj() {
                check_allowed_keys(eo, &["sha256", "bytes"], &["sha256", "bytes"], path, errs);
                if let Some(sh) = eo.get("sha256").and_then(Json::as_str) {
                    if !is_valid_sha(sh) {
                        errs.push(format!("files[{path}].sha256 invalid"));
                    }
                }
                if eo.get("bytes").and_then(Json::as_i64).unwrap_or(-1) < 0 {
                    errs.push(format!("files[{path}].bytes must be >= 0"));
                }
            } else {
                errs.push(format!("files[{path}] must be object"));
            }
        }
    }
    if let Some(assets) = obj.get("assets").and_then(Json::as_arr) {
        for (i, a) in assets.iter().enumerate() {
            let ctx = format!("assets[{i}]");
            let Some(ao) = a.as_obj() else {
                errs.push(format!("{ctx} must be object"));
                continue;
            };
            check_allowed_keys(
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
            if let Some(id) = ao.get("id").and_then(Json::as_str) {
                if !is_valid_id(id) {
                    errs.push(format!("{ctx}.id invalid '{id}'"));
                }
            }
            if let Some(srcs) = ao.get("sources").and_then(Json::as_arr) {
                if srcs.is_empty() {
                    errs.push(format!("{ctx}.sources must be non-empty"));
                }
                for (si, s) in srcs.iter().enumerate() {
                    let sctx = format!("{ctx}.sources[{si}]");
                    if let Some(so) = s.as_obj() {
                        check_allowed_keys(
                            so,
                            &["page", "box", "legacy_id", "legacy_sha256"],
                            &["page", "box", "legacy_id", "legacy_sha256"],
                            &sctx,
                            errs,
                        );
                        let lid_null = matches!(so.get("legacy_id"), Some(Json::Null));
                        let lsha_null = matches!(so.get("legacy_sha256"), Some(Json::Null));
                        if lid_null != lsha_null {
                            errs.push(format!("{sctx}: legacy_id and legacy_sha256 must both be null or both non-null"));
                        }
                        if let Some(ls) = so.get("legacy_sha256").and_then(Json::as_str) {
                            if !is_valid_sha(ls) {
                                errs.push(format!("{sctx}.legacy_sha256 invalid"));
                            }
                        }
                        if let Some(lid) = so.get("legacy_id").and_then(Json::as_str) {
                            if !is_valid_id(lid) {
                                errs.push(format!("{sctx}.legacy_id invalid"));
                            }
                        }
                    }
                }
            }
            let kind = ao.get("kind").and_then(Json::as_str).unwrap_or("");
            let tier = ao.get("tier").and_then(Json::as_i64).unwrap_or(0);
            let img_ids_len = ao
                .get("image_ids")
                .and_then(Json::as_arr)
                .map_or(0, |x| x.len());
            let player = ao.get("player");
            // S-1 permit + asset bindings
            let p_fmt = match player {
                Some(Json::Null) => None,
                Some(Json::Obj(po)) => {
                    check_allowed_keys(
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
                        &format!("{ctx}.player"),
                        errs,
                    );
                    if let Some(pid) = po.get("id").and_then(Json::as_str) {
                        if !is_valid_id(pid) {
                            errs.push(format!("{ctx}.player.id invalid"));
                        }
                    }
                    for hk in ["input_sha256", "output_sha256"] {
                        if let Some(hs) = po.get(hk).and_then(Json::as_str) {
                            if !is_valid_sha(hs) {
                                errs.push(format!("{ctx}.player.{hk} invalid"));
                            }
                        }
                    }
                    let fmt = po.get("format").and_then(Json::as_str).unwrap_or("");
                    let ren = po.get("renderer").and_then(Json::as_str).unwrap_or("");
                    let img_id = po.get("image_id");
                    match fmt {
                        "webp" => {
                            if ren != "webp-clean-1" {
                                errs.push(format!(
                                    "{ctx}.player: webp requires renderer webp-clean-1"
                                ));
                            }
                            match img_id.and_then(Json::as_str) {
                                Some(s) if is_valid_id(s) => {}
                                _ => errs.push(format!(
                                    "{ctx}.player: webp requires valid string image_id"
                                )),
                            }
                        }
                        "svg" => {
                            if ren != "map-svg-1" {
                                errs.push(format!("{ctx}.player: svg requires renderer map-svg-1"));
                            }
                            if !matches!(img_id, Some(Json::Null)) {
                                errs.push(format!("{ctx}.player: svg requires image_id null"));
                            }
                        }
                        "txt" => {
                            if ren != "text-lf-1" {
                                errs.push(format!("{ctx}.player: txt requires renderer text-lf-1"));
                            }
                            if !matches!(img_id, Some(Json::Null)) {
                                errs.push(format!("{ctx}.player: txt requires image_id null"));
                            }
                        }
                        _ => errs.push(format!("{ctx}.player.format invalid '{fmt}'")),
                    }
                    Some(fmt)
                }
                _ => {
                    errs.push(format!("{ctx}.player must be null or object"));
                    None
                }
            };
            match kind {
                "visual_prompt" => {
                    if tier != 1 {
                        errs.push(format!("{ctx}: visual_prompt requires tier 1"));
                    }
                    if p_fmt.is_some() {
                        errs.push(format!("{ctx}: visual_prompt requires player null"));
                    }
                }
                "map-25d" => {
                    if tier != 2 || img_ids_len != 0 {
                        errs.push(format!(
                            "{ctx}: map-25d requires tier 2 and empty image_ids"
                        ));
                    }
                    if !matches!(p_fmt, None | Some("svg")) {
                        errs.push(format!("{ctx}: map-25d player format must be null or svg"));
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
                            "{ctx}: topology player format must be null or webp"
                        ));
                    }
                }
                "verbatim_handout" => {
                    if tier != 3 {
                        errs.push(format!("{ctx}: verbatim_handout requires tier 3"));
                    }
                    if !matches!(p_fmt, None | Some("txt" | "webp")) {
                        errs.push(format!(
                            "{ctx}: verbatim_handout player format must be null/txt/webp"
                        ));
                    }
                }
                _ => errs.push(format!("{ctx}.kind invalid '{kind}'")),
            }
        }
    }
    if let Some(imgs) = obj.get("images").and_then(Json::as_arr) {
        for (i, im) in imgs.iter().enumerate() {
            let ctx = format!("images[{i}]");
            if let Some(io) = im.as_obj() {
                check_allowed_keys(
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
            }
        }
    }
}

fn validate_visual_prompts_schema(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    check_allowed_keys(
        obj,
        &["schema_version", "kind", "book_id", "entries"],
        &["schema_version", "kind", "book_id", "entries"],
        "visual-prompts",
        errs,
    );
    if obj.get("schema_version").and_then(Json::as_i64) != Some(1) {
        errs.push("visual-prompts.schema_version must be 1".to_string());
    }
    if let Some(ps) = obj.get("entries").and_then(Json::as_arr) {
        for (i, p) in ps.iter().enumerate() {
            if let Some(po) = p.as_obj() {
                check_allowed_keys(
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
                    &format!("entries[{i}]"),
                    errs,
                );
            }
        }
    }
}

fn validate_map25d_schema(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    check_allowed_keys(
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
    if obj.get("schema_version").and_then(Json::as_i64) != Some(1) {
        errs.push("map-25d.schema_version must be 1".to_string());
    }
    if let Some(lvls) = obj.get("levels").and_then(Json::as_arr) {
        for (li, l) in lvls.iter().enumerate() {
            let Some(lo) = l.as_obj() else { continue };
            check_allowed_keys(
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
                &format!("levels[{li}]"),
                errs,
            );
            if let Some(rooms) = lo.get("rooms").and_then(Json::as_arr) {
                for (ri, r) in rooms.iter().enumerate() {
                    let Some(ro) = r.as_obj() else { continue };
                    check_allowed_keys(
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
                        &format!("levels[{li}].rooms[{ri}]"),
                        errs,
                    );
                    if let Some(rid) = ro.get("id").and_then(Json::as_str) {
                        if !is_valid_id(rid) || rid == "outside" {
                            errs.push(format!(
                                "levels[{li}].rooms[{ri}].id invalid or reserved 'outside'"
                            ));
                        }
                    }
                }
            }
            if let Some(portals) = lo.get("portals").and_then(Json::as_arr) {
                for (pi, p) in portals.iter().enumerate() {
                    let Some(po) = p.as_obj() else { continue };
                    check_allowed_keys(
                        po,
                        &[
                            "id", "secret", "from", "to", "wall_id", "rooms", "kind", "locked",
                            "alarmed", "label",
                        ],
                        &[
                            "id", "secret", "from", "to", "wall_id", "rooms", "kind", "locked",
                            "alarmed", "label",
                        ],
                        &format!("levels[{li}].portals[{pi}]"),
                        errs,
                    );
                    if po.get("kind").and_then(Json::as_str) == Some("secret_door")
                        && po.get("secret").and_then(Json::as_bool) != Some(true)
                    {
                        errs.push(format!("portal[{pi}]: secret_door requires secret=true"));
                    }
                    if let Some(rms) = po.get("rooms").and_then(Json::as_arr) {
                        if rms.len() != 2 || rms[0] == rms[1] {
                            errs.push(format!("portal[{pi}].rooms must have 2 unique items"));
                        }
                    }
                }
            }
            if let Some(feats) = lo.get("features").and_then(Json::as_arr) {
                for (fi, f) in feats.iter().enumerate() {
                    let Some(fo) = f.as_obj() else { continue };
                    check_allowed_keys(
                        fo,
                        &["id", "secret", "rect", "kind", "label"],
                        &["id", "secret", "rect", "kind", "label"],
                        &format!("levels[{li}].features[{fi}]"),
                        errs,
                    );
                    if matches!(
                        fo.get("kind").and_then(Json::as_str),
                        Some("trap" | "alarm")
                    ) && fo.get("secret").and_then(Json::as_bool) != Some(true)
                    {
                        errs.push(format!("feature[{fi}]: trap/alarm requires secret=true"));
                    }
                    if let Some(rect) = fo.get("rect").and_then(Json::as_arr) {
                        if rect.len() != 4
                            || rect[2].as_i64().unwrap_or(0) < 1
                            || rect[3].as_i64().unwrap_or(0) < 1
                        {
                            errs.push(format!("feature[{fi}].rect requires [x,y,w>=1,h>=1]"));
                        }
                    }
                }
            }
        }
    }
}

fn validate_topology_schema(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    check_allowed_keys(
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
    if obj.get("schema_version").and_then(Json::as_i64) != Some(1) {
        errs.push("map-topology.schema_version must be 1".to_string());
    }
}

fn validate_handout_schema(obj: &BTreeMap<String, Json>, errs: &mut Vec<String>) {
    check_allowed_keys(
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
    if obj.get("schema_version").and_then(Json::as_i64) != Some(1) {
        errs.push("handout-text.schema_version must be 1".to_string());
    }
    if let Some(lines) = obj.get("verbatim_text").and_then(Json::as_arr) {
        if lines.is_empty() || lines.len() > 10_000 {
            errs.push("verbatim_text len must be 1..=10000".to_string());
        }
        for (i, l) in lines.iter().enumerate() {
            if let Some(s) = l.as_str() {
                if !is_no_newline(s) {
                    errs.push(format!("verbatim_text[{i}] contains CR/LF"));
                }
            } else {
                errs.push(format!("verbatim_text[{i}] must be string"));
            }
        }
    }
    if let Some(sha) = obj.get("text_sha256").and_then(Json::as_str) {
        if !is_valid_sha(sha) {
            errs.push("handout-text.text_sha256 invalid".to_string());
        }
    }
}

fn point_on_segment(p: (i64, i64), a: (i64, i64), b: (i64, i64)) -> bool {
    let cross = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    if cross != 0 {
        return false;
    }
    let min_x = a.0.min(b.0);
    let max_x = a.0.max(b.0);
    let min_y = a.1.min(b.1);
    let max_y = a.1.max(b.1);
    p.0 >= min_x && p.0 <= max_x && p.1 >= min_y && p.1 <= max_y
}

fn pt(v: &Json) -> Option<(i64, i64)> {
    let a = v.as_arr()?;
    if a.len() == 2 {
        Some((a[0].as_i64()?, a[1].as_i64()?))
    } else {
        None
    }
}

fn validate_semantic(doc: &Json) -> Vec<String> {
    let mut errs = Vec::new();
    let Some(obj) = doc.as_obj() else { return errs };
    if !obj.contains_key("kind") && obj.contains_key("schema_version") {
        let files = obj.get("files").and_then(Json::as_obj);
        let assets = obj.get("assets").and_then(Json::as_arr);
        let images = obj.get("images").and_then(Json::as_arr);
        let mut img_by_id = BTreeMap::new();
        if let Some(imgs) = images {
            for im in imgs {
                if let Some(io) = im.as_obj() {
                    if let Some(id) = io.get("id").and_then(Json::as_str) {
                        img_by_id.insert(id, io);
                    }
                    if let (Some(f), Some(p)) = (files, io.get("path").and_then(Json::as_str)) {
                        if !f.contains_key(p) {
                            errs.push(format!("image path '{p}' missing from files"));
                        }
                    }
                }
            }
        }
        if let Some(as_arr) = assets {
            for a in as_arr {
                let Some(ao) = a.as_obj() else { continue };
                let aid = ao.get("id").and_then(Json::as_str).unwrap_or("");
                if let (Some(f), Some(p)) = (files, ao.get("path").and_then(Json::as_str)) {
                    if !f.contains_key(p) {
                        errs.push(format!("asset '{aid}' path '{p}' missing from files"));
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
                                errs.push(format!("image '{iid}' asset_id != '{aid}'"));
                            }
                        }
                        None => {
                            errs.push(format!("asset '{aid}' references unknown image '{iid}'"))
                        }
                    }
                }
                // Check same-asset ownership of webp permit image_id
                if let Some(po) = ao.get("player").and_then(Json::as_obj) {
                    if po.get("format").and_then(Json::as_str) == Some("webp") {
                        if let Some(pid) = po.get("image_id").and_then(Json::as_str) {
                            if !asset_img_ids.contains(pid) {
                                errs.push(format!(
                                    "asset '{aid}' webp permit image_id '{pid}' not in asset.image_ids"
                                ));
                            }
                            match img_by_id.get(pid) {
                                Some(io) => {
                                    if io.get("asset_id").and_then(Json::as_str) != Some(aid) {
                                        errs.push(format!(
                                            "asset '{aid}' webp permit image_id '{pid}' belongs to another asset"
                                        ));
                                    }
                                    if io.get("visibility").and_then(Json::as_str) != Some("player")
                                    {
                                        errs.push(format!(
                                            "asset '{aid}' webp permit image_id '{pid}' is not player visibility"
                                        ));
                                    }
                                }
                                None => errs.push(format!(
                                    "asset '{aid}' webp permit image_id '{pid}' missing from images[]"
                                )),
                            }
                        }
                    }
                }
            }
        }
    } else if let Some(kind) = obj.get("kind").and_then(Json::as_str) {
        match kind {
            "map-25d" => {
                let mut level_rooms: BTreeMap<&str, BTreeMap<&str, bool>> = BTreeMap::new();
                if let Some(lvls) = obj.get("levels").and_then(Json::as_arr) {
                    for l in lvls {
                        let Some(lo) = l.as_obj() else { continue };
                        let lid = lo.get("id").and_then(Json::as_str).unwrap_or("");
                        let mut rmap = BTreeMap::new();
                        let mut pub_xs = Vec::new();
                        let mut pub_ys = Vec::new();
                        if let Some(rooms) = lo.get("rooms").and_then(Json::as_arr) {
                            for r in rooms {
                                let Some(ro) = r.as_obj() else { continue };
                                let rid = ro.get("id").and_then(Json::as_str).unwrap_or("");
                                let sec = ro.get("secret").and_then(Json::as_bool).unwrap_or(false);
                                rmap.insert(rid, sec);
                                if !sec {
                                    if let Some(poly) = ro.get("polygon").and_then(Json::as_arr) {
                                        for v in poly {
                                            if let Some((x, y)) = pt(v) {
                                                pub_xs.push(x);
                                                pub_ys.push(y);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        type WallSeg = ((i64, i64), (i64, i64));
                        let mut walls: BTreeMap<&str, WallSeg> = BTreeMap::new();
                        if let Some(ws) = lo.get("walls").and_then(Json::as_arr) {
                            for w in ws {
                                let Some(wo) = w.as_obj() else { continue };
                                let wid = wo.get("id").and_then(Json::as_str).unwrap_or("");
                                let a = wo.get("from").and_then(pt);
                                let b = wo.get("to").and_then(pt);
                                if let (Some(a), Some(b)) = (a, b) {
                                    walls.insert(wid, (a, b));
                                    let sec =
                                        wo.get("secret").and_then(Json::as_bool).unwrap_or(false);
                                    if !sec && !pub_xs.is_empty() {
                                        let (min_x, max_x) = (
                                            *pub_xs.iter().min().unwrap(),
                                            *pub_xs.iter().max().unwrap(),
                                        );
                                        let (min_y, max_y) = (
                                            *pub_ys.iter().min().unwrap(),
                                            *pub_ys.iter().max().unwrap(),
                                        );
                                        for (px, py) in [a, b] {
                                            if px < min_x || px > max_x || py < min_y || py > max_y
                                            {
                                                errs.push(format!(
                                                    "Public wall '{wid}' extends outside public rooms bounds"
                                                ));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(ps) = lo.get("portals").and_then(Json::as_arr) {
                            for p in ps {
                                let Some(po) = p.as_obj() else { continue };
                                let pid = po.get("id").and_then(Json::as_str).unwrap_or("");
                                let wid = po.get("wall_id").and_then(Json::as_str).unwrap_or("");
                                let psec =
                                    po.get("secret").and_then(Json::as_bool).unwrap_or(false);
                                if let Some(&(wa, wb)) = walls.get(wid) {
                                    if let (Some(pa), Some(pb)) =
                                        (po.get("from").and_then(pt), po.get("to").and_then(pt))
                                    {
                                        if !point_on_segment(pa, wa, wb)
                                            || !point_on_segment(pb, wa, wb)
                                        {
                                            errs.push(format!(
                                                "Portal '{pid}' not collinear/contained on wall '{wid}'"
                                            ));
                                        }
                                    }
                                } else {
                                    errs.push(format!(
                                        "Portal '{pid}' references unknown wall '{wid}'"
                                    ));
                                }
                                if let Some(rms) = po.get("rooms").and_then(Json::as_arr) {
                                    for r in rms {
                                        if let Some(rs) = r.as_str() {
                                            if rs == "outside" {
                                                continue;
                                            }
                                            match rmap.get(rs) {
                                                None => errs.push(format!(
                                                    "Portal '{pid}' references unknown room '{rs}'"
                                                )),
                                                Some(&true) if !psec => errs.push(format!(
                                                    "Public portal '{pid}' connects to secret room '{rs}'"
                                                )),
                                                _ => {}
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        level_rooms.insert(lid, rmap);
                    }
                }
                if let Some(links) = obj.get("links").and_then(Json::as_arr) {
                    for lnk in links {
                        let Some(lo) = lnk.as_obj() else { continue };
                        let lid = lo.get("id").and_then(Json::as_str).unwrap_or("");
                        for side in ["from", "to"] {
                            if let Some(ep) = lo.get(side).and_then(Json::as_obj) {
                                let el = ep.get("level").and_then(Json::as_str).unwrap_or("");
                                let er = ep.get("room").and_then(Json::as_str).unwrap_or("");
                                if !level_rooms.get(el).is_some_and(|rm| rm.contains_key(er)) {
                                    errs.push(format!("Link '{lid}'.{side} unknown {el}/{er}"));
                                }
                            }
                        }
                    }
                }
            }
            "map-topology" => {
                let nodes: BTreeSet<&str> = obj
                    .get("nodes")
                    .and_then(Json::as_arr)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|n| n.as_obj()?.get("id")?.as_str())
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(edges) = obj.get("edges").and_then(Json::as_arr) {
                    for e in edges {
                        let Some(eo) = e.as_obj() else { continue };
                        for side in ["from", "to"] {
                            if let Some(s) = eo.get(side).and_then(Json::as_str) {
                                if !nodes.contains(s) {
                                    errs.push(format!("Topology edge {side}='{s}' not in nodes"));
                                }
                            }
                        }
                    }
                }
            }
            "handout-text" => {
                if let Some(lines) = obj.get("verbatim_text").and_then(Json::as_arr) {
                    let lc = obj.get("line_count").and_then(Json::as_i64).unwrap_or(-1);
                    if lc != lines.len() as i64 {
                        errs.push("handout line_count != verbatim_text.len()".to_string());
                    }
                    let joined: String = lines
                        .iter()
                        .filter_map(Json::as_str)
                        .collect::<Vec<_>>()
                        .join("\n")
                        + "\n";
                    let got = sha256_hex(joined.as_bytes());
                    if obj.get("text_sha256").and_then(Json::as_str) != Some(got.as_str()) {
                        errs.push("handout text_sha256 mismatch".to_string());
                    }
                    if let Some(clues) = obj.get("dm_clue_mapping").and_then(Json::as_arr) {
                        for c in clues {
                            if let Some(co) = c.as_obj() {
                                let first = co.get("first").and_then(Json::as_i64).unwrap_or(0);
                                let last = co.get("last").and_then(Json::as_i64).unwrap_or(0);
                                if first < 1 || first > last || last > lc {
                                    errs.push(format!(
                                        "handout clue range [{first}..{last}] invalid for line_count={lc}"
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    errs
}

fn frame(buf: &mut Vec<u8>, data: &[u8]) {
    buf.extend_from_slice(data.len().to_string().as_bytes());
    buf.push(b':');
    buf.extend_from_slice(data);
}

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
    let schema_val = parse_json(&schema_raw, false).expect("standalone schema must parse cleanly");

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
    let app_val = parse_json(app_json, false).expect("Appendix A JSON must parse cleanly");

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
    let fm = parse_json(&manifest_raw, false).unwrap();
    let fm_obj = fm.as_obj().unwrap();

    // 1. Valid fixtures
    let valid_list = fm_obj["valid"].as_arr().unwrap();
    assert_eq!(valid_list.len(), 6, "expected 6 valid fixtures");
    for item in valid_list {
        let rel = item.as_obj().unwrap()["file"].as_str().unwrap();
        let raw = fs::read_to_string(fix_dir.join(rel)).unwrap();
        let doc = parse_json(&raw, false).unwrap_or_else(|e| panic!("valid {rel} parse err: {e}"));
        let s_err = validate_schema(&doc);
        assert!(s_err.is_empty(), "valid {rel} schema errors: {s_err:?}");
        let sem_err = validate_semantic(&doc);
        assert!(
            sem_err.is_empty(),
            "valid {rel} semantic errors: {sem_err:?}"
        );
    }

    // 2. Cross-file bundle consistency
    let bundles = fm_obj["bundles"].as_arr().unwrap();
    assert_eq!(bundles.len(), 1, "expected 1 synthetic bundle");
    for b in bundles {
        let bo = b.as_obj().unwrap();
        let m_rel = bo["manifest"].as_str().unwrap();
        let m_raw = fs::read_to_string(fix_dir.join(m_rel)).unwrap();
        let m_doc = parse_json(&m_raw, false).unwrap();
        let m_obj = m_doc.as_obj().unwrap();
        let files = m_obj["files"].as_obj().unwrap();
        let book_id = m_obj["id"].as_str().unwrap();
        let asset_ver = m_obj["asset_version"].as_str().unwrap();

        let mut loaded: BTreeMap<String, Json> = BTreeMap::new();
        for (book_rel, fix_rel_v) in bo["files"].as_obj().unwrap() {
            let fix_rel = fix_rel_v.as_str().unwrap();
            let raw_bytes = fs::read(fix_dir.join(fix_rel)).unwrap();
            // Normalize CRLF defensively if git checkout didn't apply .gitattributes yet
            let lf_bytes: Vec<u8> = if raw_bytes.windows(2).any(|w| w == b"\r\n") {
                let s = String::from_utf8(raw_bytes).unwrap().replace("\r\n", "\n");
                s.into_bytes()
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
            loaded.insert(book_rel.clone(), parse_json(&s, false).unwrap());
        }

        // Check §2.3 Rule 1 content_digest (sorted index/*.pages.md + index/index.json)
        let mut cd_paths: Vec<&String> = files
            .keys()
            .filter(|k| {
                *k == "index/index.json"
                    || (k.starts_with("index/")
                        && !k["index/".len()..].contains('/')
                        && k.ends_with(".pages.md"))
            })
            .collect();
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
                frame(&mut buf, field.as_bytes());
            }
            for p in &in_paths {
                frame(&mut buf, p.as_bytes());
                let h = files[p].as_obj().unwrap()["sha256"].as_str().unwrap();
                frame(&mut buf, h.as_bytes());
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
        let expected_layer = io["reject_layer"].as_str().unwrap();
        let raw = fs::read_to_string(fix_dir.join(rel)).unwrap();
        match parse_json(&raw, false) {
            Err(_) => {
                assert_eq!(
                    expected_layer, "parser",
                    "invalid {rel} failed at parser but expected {expected_layer}"
                );
                // Single-factor check: lenient parse must pass schema + semantic!
                let lenient = parse_json(&raw, true)
                    .unwrap_or_else(|e| panic!("dup-key {rel} lenient parse failed: {e}"));
                let s_err = validate_schema(&lenient);
                let sem_err = validate_semantic(&lenient);
                assert!(
                    s_err.is_empty() && sem_err.is_empty(),
                    "dup-key {rel} is not single-factor: schema={s_err:?}, semantic={sem_err:?}"
                );
            }
            Ok(doc) => {
                let s_err = validate_schema(&doc);
                if !s_err.is_empty() {
                    assert_eq!(
                        expected_layer, "schema",
                        "invalid {rel} failed at schema ({s_err:?}) but expected {expected_layer}"
                    );
                } else {
                    let sem_err = validate_semantic(&doc);
                    assert!(
                        !sem_err.is_empty(),
                        "invalid {rel} unexpectedly PASSED all layers!"
                    );
                    assert_eq!(
                        expected_layer, "semantic",
                        "invalid {rel} failed at semantic ({sem_err:?}) but expected {expected_layer}"
                    );
                }
            }
        }
    }
}

#[test]
fn guards_against_trailing_newline_and_cross_asset_webp_borrowing() {
    // 1. Trailing '\n' must NEVER pass id / sha / safe path / verbatim_text checks
    assert!(!is_valid_id("p0010-a1\n"));
    assert!(!is_valid_sha(&format!("{}\n", "a".repeat(64))));
    assert!(!is_safe_rel_path("index/index.json\n"));
    assert!(!is_no_newline("hello\n"));

    // 2. Cross-asset webp permit image_id borrowing must be rejected at semantic layer
    let root = repo_root();
    let raw = fs::read_to_string(
        root.join("docs/schemas/fixtures/bundled-assets-v2/valid/manifest-rules-valid.json"),
    )
    .unwrap();
    let mut doc = parse_json(&raw, false).unwrap();
    // Mutate p0012-a2's player or add a second topology asset borrowing p0055-m1-player
    if let Json::Obj(ref mut m) = doc {
        if let Some(Json::Arr(ref mut assets)) = m.get_mut("assets") {
            let mut cloned = assets[3].clone(); // p0055-m1 (topology)
            if let Json::Obj(ref mut ao) = cloned {
                ao.insert("id".to_string(), Json::Str("p0056-m2".to_string()));
                ao.insert(
                    "image_ids".to_string(),
                    Json::Arr(vec![Json::Str("p0012-a2".to_string())]),
                );
                // Keep player.image_id = "p0055-m1-player" (belongs to p0055-m1!)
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
