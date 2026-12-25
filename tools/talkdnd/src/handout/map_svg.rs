//! Pure-Rust deterministic spoiler-free public projection and SVG renderer (`map-svg-1`).
//!
//! Security & determinism invariants (§3.3):
//! - `PublicGeometry` contains ZERO free-text strings (no names, labels, IDs, or dm_notes).
//! - All secret levels, rooms, walls, portals, features, and links are stripped before rendering.
//! - Collinear adjacent walls of the same kind are merged so secret-door wall splits leave no trace.
//! - `locked` and `alarmed` flags never affect public door rendering.
//! - Public `vent` portals do NOT cut wall openings; walls stay continuous and a textless vent
//!   symbol is drawn over the wall.
//! - Canvas bounds are cropped strictly to public geometry; level ordering depends only on
//!   `(elevation_ft, public_geom_lex)`.
//! - Output uses fixed 32 px/cell (4 px/tick), 16 px margin, 32 px level gap, LF endings,
//!   fixed attribute order, and whitelisted tags only (`svg/g/rect/line/polygon/circle/path`).

use anyhow::{bail, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::asset::visual::{point_on_segment_i32, Map25dDoc, Map25dLevel};

const PX_PER_TICK: i32 = 4;
const MARGIN_PX: i32 = 16;
const LEVEL_GAP_PX: i32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PublicFloorKind {
    Stone,
    Wood,
    Marble,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PublicWallKind {
    Exterior,
    Interior,
    Pillar,
    Railing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PublicPortalKind {
    Door,
    DoubleDoor,
    Archway,
    Vent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PublicFeatureKind {
    Cover,
    Bar,
    DisplayCase,
    LightSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PublicLinkKind {
    Stairs,
    Hatch,
    Chute,
    Ladder,
    Shaft,
    Vent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PublicNorthDir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PublicRoom {
    pub polygon: Vec<[i32; 2]>,
    pub floor: PublicFloorKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PublicWall {
    pub from: [i32; 2],
    pub to: [i32; 2],
    pub kind: PublicWallKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PublicPortal {
    pub from: [i32; 2],
    pub to: [i32; 2],
    pub kind: PublicPortalKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PublicFeature {
    pub rect: [i32; 4],
    pub kind: PublicFeatureKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PublicLink {
    pub pos: [i32; 2],
    pub kind: PublicLinkKind,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PublicLevel {
    pub elevation_ft: i32,
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
    pub rooms: Vec<PublicRoom>,
    pub walls: Vec<PublicWall>,
    pub portals: Vec<PublicPortal>,
    pub features: Vec<PublicFeature>,
    pub links: Vec<PublicLink>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicGeometry {
    pub ticks_per_cell: u32,
    pub north_dir: PublicNorthDir,
    pub levels: Vec<PublicLevel>,
}

fn canonicalize_polygon(poly: &[[i32; 2]]) -> Vec<[i32; 2]> {
    if poly.is_empty() {
        return Vec::new();
    }
    let mut best_idx = 0;
    for (i, pt) in poly.iter().enumerate().skip(1) {
        if pt < &poly[best_idx] {
            best_idx = i;
        }
    }
    let mut out = Vec::with_capacity(poly.len());
    out.extend_from_slice(&poly[best_idx..]);
    out.extend_from_slice(&poly[..best_idx]);
    out
}

fn norm_seg(a: [i32; 2], b: [i32; 2]) -> ([i32; 2], [i32; 2]) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

fn gcd_i64(mut a: i64, mut b: i64) -> i64 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.max(1)
}

/// Canonical implicit line equation `(A, B, C)` for `Ax + By + C = 0`.
fn line_key(p: [i32; 2], q: [i32; 2]) -> (i64, i64, i64) {
    let mut a = (q[1] as i64) - (p[1] as i64);
    let mut b = (p[0] as i64) - (q[0] as i64);
    let mut c = (q[0] as i64) * (p[1] as i64) - (p[0] as i64) * (q[1] as i64);
    let g = gcd_i64(gcd_i64(a, b), c);
    a /= g;
    b /= g;
    c /= g;
    if a < 0 || (a == 0 && b < 0) {
        a = -a;
        b = -b;
        c = -c;
    }
    (a, b, c)
}

fn merge_collinear_walls(walls: Vec<PublicWall>) -> Vec<PublicWall> {
    type WallLineKey = (PublicWallKind, (i64, i64, i64));
    type WallSeg = ([i32; 2], [i32; 2]);
    let mut groups: BTreeMap<WallLineKey, Vec<WallSeg>> = BTreeMap::new();
    for w in walls {
        let (a, b) = norm_seg(w.from, w.to);
        if a == b {
            continue;
        }
        groups
            .entry((w.kind, line_key(a, b)))
            .or_default()
            .push((a, b));
    }
    let mut merged = Vec::new();
    for ((kind, _), mut segs) in groups {
        segs.sort();
        let mut cur: Option<([i32; 2], [i32; 2])> = None;
        for (a, b) in segs {
            match cur {
                None => cur = Some((a, b)),
                Some((ca, cb)) => {
                    if a <= cb {
                        cur = Some((ca, cb.max(b)));
                    } else {
                        merged.push(PublicWall {
                            from: ca,
                            to: cb,
                            kind,
                        });
                        cur = Some((a, b));
                    }
                }
            }
        }
        if let Some((ca, cb)) = cur {
            merged.push(PublicWall {
                from: ca,
                to: cb,
                kind,
            });
        }
    }
    merged.sort();
    merged
}

/// Subtract an opening segment `(oa, ob)` from a wall segment `(wa, wb)` if collinear & overlapping.
fn subtract_opening(
    wa: [i32; 2],
    wb: [i32; 2],
    oa: [i32; 2],
    ob: [i32; 2],
) -> Vec<([i32; 2], [i32; 2])> {
    let (wa, wb) = norm_seg(wa, wb);
    let (oa, ob) = norm_seg(oa, ob);
    if line_key(wa, wb) != line_key(oa, ob) {
        return vec![(wa, wb)];
    }
    let start = wa.max(oa);
    let end = wb.min(ob);
    if start >= end {
        return vec![(wa, wb)];
    }
    let mut out = Vec::new();
    if wa < start {
        out.push((wa, start));
    }
    if end < wb {
        out.push((end, wb));
    }
    out
}

fn project_level(lvl: &Map25dLevel, public_links_on_level: Vec<PublicLink>) -> Option<PublicLevel> {
    if lvl.secret {
        return None;
    }
    let mut public_room_ids: BTreeSet<&str> = BTreeSet::new();
    let mut rooms: Vec<PublicRoom> = Vec::new();
    for r in &lvl.rooms {
        if r.secret {
            continue;
        }
        public_room_ids.insert(r.id.as_str());
        let floor = match r.floor_type.as_str() {
            "stone" => PublicFloorKind::Stone,
            "wood" => PublicFloorKind::Wood,
            "marble" => PublicFloorKind::Marble,
            _ => PublicFloorKind::Other,
        };
        rooms.push(PublicRoom {
            polygon: canonicalize_polygon(&r.polygon),
            floor,
        });
    }
    if rooms.is_empty() {
        return None;
    }
    rooms.sort();

    // Collect public walls and merge collinear segments to erase secret-door splits.
    let mut raw_walls: Vec<PublicWall> = Vec::new();
    for w in &lvl.walls {
        if w.secret {
            continue;
        }
        let kind = match w.kind.as_str() {
            "exterior" => PublicWallKind::Exterior,
            "interior" => PublicWallKind::Interior,
            "pillar" => PublicWallKind::Pillar,
            "railing" => PublicWallKind::Railing,
            _ => continue,
        };
        let (from, to) = norm_seg(w.from, w.to);
        if from != to {
            raw_walls.push(PublicWall { from, to, kind });
        }
    }
    let merged_walls = merge_collinear_walls(raw_walls);

    // Collect public portals (secret=false, both sides public or "outside").
    let mut portals: Vec<PublicPortal> = Vec::new();
    let mut openings: Vec<([i32; 2], [i32; 2])> = Vec::new();
    for p in &lvl.portals {
        if p.secret {
            continue;
        }
        let both_public = p
            .rooms
            .iter()
            .all(|rid| rid == "outside" || public_room_ids.contains(rid.as_str()));
        if !both_public {
            continue;
        }
        let kind = match p.kind.as_str() {
            "door" => PublicPortalKind::Door,
            "double_door" => PublicPortalKind::DoubleDoor,
            "archway" => PublicPortalKind::Archway,
            "vent" => PublicPortalKind::Vent,
            _ => continue,
        };
        let (from, to) = norm_seg(p.from, p.to);
        if from == to {
            continue;
        }
        // Only door / double_door / archway cut wall openings; vent keeps wall continuous.
        if matches!(
            kind,
            PublicPortalKind::Door | PublicPortalKind::DoubleDoor | PublicPortalKind::Archway
        ) {
            // Confirm opening sits on at least one merged public wall before cutting.
            if merged_walls.iter().any(|w| {
                point_on_segment_i32(from, w.from, w.to) && point_on_segment_i32(to, w.from, w.to)
            }) {
                openings.push((from, to));
            }
        }
        portals.push(PublicPortal { from, to, kind });
    }
    portals.sort();
    portals.dedup();

    // Carve public door/archway openings out of merged walls.
    let mut final_walls: Vec<PublicWall> = Vec::new();
    for w in merged_walls {
        let mut pieces = vec![(w.from, w.to)];
        for &(oa, ob) in &openings {
            let mut next_pieces = Vec::new();
            for (pa, pb) in pieces {
                next_pieces.extend(subtract_opening(pa, pb, oa, ob));
            }
            pieces = next_pieces;
        }
        for (pa, pb) in pieces {
            final_walls.push(PublicWall {
                from: pa,
                to: pb,
                kind: w.kind,
            });
        }
    }
    final_walls.sort();

    // Public features: strict whitelist of kind + secret == false.
    let mut features: Vec<PublicFeature> = Vec::new();
    for f in &lvl.features {
        if f.secret {
            continue;
        }
        let kind = match f.kind.as_str() {
            "cover" => PublicFeatureKind::Cover,
            "bar" => PublicFeatureKind::Bar,
            "display_case" => PublicFeatureKind::DisplayCase,
            "light_source" => PublicFeatureKind::LightSource,
            _ => continue,
        };
        features.push(PublicFeature { rect: f.rect, kind });
    }
    features.sort();
    features.dedup();

    let mut links = public_links_on_level;
    links.sort();
    links.dedup();

    // Compute tight bounding box strictly from public geometry.
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    let mut extend = |x: i32, y: i32| {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    };
    for r in &rooms {
        for &[x, y] in &r.polygon {
            extend(x, y);
        }
    }
    for w in &final_walls {
        extend(w.from[0], w.from[1]);
        extend(w.to[0], w.to[1]);
    }
    for p in &portals {
        extend(p.from[0], p.from[1]);
        extend(p.to[0], p.to[1]);
    }
    for f in &features {
        extend(f.rect[0], f.rect[1]);
        extend(f.rect[0] + f.rect[2], f.rect[1] + f.rect[3]);
    }
    for l in &links {
        extend(l.pos[0], l.pos[1]);
    }

    Some(PublicLevel {
        elevation_ft: lvl.elevation_ft,
        min_x,
        min_y,
        max_x,
        max_y,
        rooms,
        walls: final_walls,
        portals,
        features,
        links,
    })
}

/// Project a validated `Map25dDoc` into a spoiler-free `PublicGeometry`.
pub fn project_public(doc: &Map25dDoc) -> Result<PublicGeometry> {
    let north_dir = match doc.north_dir.as_str() {
        "up" => PublicNorthDir::Up,
        "down" => PublicNorthDir::Down,
        "left" => PublicNorthDir::Left,
        "right" => PublicNorthDir::Right,
        other => bail!("invalid north_dir `{other}`"),
    };

    // Index public levels and public rooms so we can safely filter links.
    let mut pub_rooms_by_level: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for lvl in &doc.levels {
        if lvl.secret {
            continue;
        }
        let set: BTreeSet<&str> = lvl
            .rooms
            .iter()
            .filter(|r| !r.secret)
            .map(|r| r.id.as_str())
            .collect();
        if !set.is_empty() {
            pub_rooms_by_level.insert(lvl.id.as_str(), set);
        }
    }

    let mut links_by_level: BTreeMap<&str, Vec<PublicLink>> = BTreeMap::new();
    for lnk in &doc.links {
        if lnk.secret {
            continue;
        }
        let from_ok = pub_rooms_by_level
            .get(lnk.from.level.as_str())
            .is_some_and(|rs| rs.contains(lnk.from.room.as_str()));
        let to_ok = pub_rooms_by_level
            .get(lnk.to.level.as_str())
            .is_some_and(|rs| rs.contains(lnk.to.room.as_str()));
        if !from_ok || !to_ok {
            continue;
        }
        let kind = match lnk.kind.as_str() {
            "stairs" => PublicLinkKind::Stairs,
            "hatch" => PublicLinkKind::Hatch,
            "chute" => PublicLinkKind::Chute,
            "ladder" => PublicLinkKind::Ladder,
            "shaft" => PublicLinkKind::Shaft,
            "vent" => PublicLinkKind::Vent,
            _ => continue,
        };
        links_by_level
            .entry(lnk.from.level.as_str())
            .or_default()
            .push(PublicLink {
                pos: lnk.from.pos,
                kind,
            });
        links_by_level
            .entry(lnk.to.level.as_str())
            .or_default()
            .push(PublicLink {
                pos: lnk.to.pos,
                kind,
            });
    }

    let mut levels = Vec::new();
    for lvl in &doc.levels {
        let lvl_links = links_by_level.remove(lvl.id.as_str()).unwrap_or_default();
        if let Some(pl) = project_level(lvl, lvl_links) {
            levels.push(pl);
        }
    }
    if levels.is_empty() {
        bail!("map-25d has no public levels/rooms to project");
    }
    // Sort strictly by `(elevation_ft, public_geom_lex)` — never by level id or name.
    levels.sort();
    Ok(PublicGeometry {
        ticks_per_cell: doc.ticks_per_cell,
        north_dir,
        levels,
    })
}

/// Render `PublicGeometry` into deterministic, byte-identical SVG (`map-svg-1`).
pub fn render_svg_v1(geom: &PublicGeometry) -> Vec<u8> {
    let tpc = (geom.ticks_per_cell as i32).max(1);
    let mut max_w = 0i32;
    let mut total_h = MARGIN_PX;
    let mut level_origins: Vec<(i32, i32, i32, i32)> = Vec::with_capacity(geom.levels.len());

    for (idx, lvl) in geom.levels.iter().enumerate() {
        let lw = (lvl.max_x - lvl.min_x) * PX_PER_TICK;
        let lh = (lvl.max_y - lvl.min_y) * PX_PER_TICK;
        max_w = max_w.max(lw);
        if idx > 0 {
            total_h += LEVEL_GAP_PX;
        }
        level_origins.push((MARGIN_PX, total_h, lw, lh));
        total_h += lh;
    }
    total_h += MARGIN_PX;
    let total_w = (max_w + MARGIN_PX * 2).max(64);
    let total_h = total_h.max(64);

    let mut s = String::new();
    let _ = writeln!(
        s,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{total_w}\" height=\"{total_h}\" viewBox=\"0 0 {total_w} {total_h}\">"
    );
    let _ = writeln!(
        s,
        "  <rect x=\"0\" y=\"0\" width=\"{total_w}\" height=\"{total_h}\" fill=\"#f5f1e6\"/>"
    );

    for (lvl, &(ox, oy, lw, lh)) in geom.levels.iter().zip(&level_origins) {
        let tx = |x: i32| ox + (x - lvl.min_x) * PX_PER_TICK;
        let ty = |y: i32| oy + (y - lvl.min_y) * PX_PER_TICK;

        let _ = writeln!(s, "  <g>");
        // Level backdrop
        let _ = writeln!(
            s,
            "    <rect x=\"{ox}\" y=\"{oy}\" width=\"{lw}\" height=\"{lh}\" fill=\"#fbf8f0\" stroke=\"#d8d1c0\" stroke-width=\"1\"/>"
        );

        // Rooms
        for r in &lvl.rooms {
            let fill = match r.floor {
                PublicFloorKind::Stone => "#e6e2d8",
                PublicFloorKind::Wood => "#eadbc4",
                PublicFloorKind::Marble => "#f2f0ec",
                PublicFloorKind::Other => "#e9e6dc",
            };
            let pts: Vec<String> = r
                .polygon
                .iter()
                .map(|&[x, y]| format!("{},{}", tx(x), ty(y)))
                .collect();
            let _ = writeln!(
                s,
                "    <polygon points=\"{}\" fill=\"{fill}\" stroke=\"none\"/>",
                pts.join(" ")
            );
        }

        // Grid lines aligned to ticks_per_cell
        let gx_start = ((lvl.min_x + tpc - 1) / tpc) * tpc;
        let mut gx = gx_start;
        while gx <= lvl.max_x {
            let px = tx(gx);
            let _ = writeln!(
                s,
                "    <line x1=\"{px}\" y1=\"{oy}\" x2=\"{px}\" y2=\"{}\" stroke=\"#d4cec0\" stroke-width=\"1\" stroke-opacity=\"0.55\"/>",
                oy + lh
            );
            gx += tpc;
        }
        let gy_start = ((lvl.min_y + tpc - 1) / tpc) * tpc;
        let mut gy = gy_start;
        while gy <= lvl.max_y {
            let py = ty(gy);
            let _ = writeln!(
                s,
                "    <line x1=\"{ox}\" y1=\"{py}\" x2=\"{}\" y2=\"{py}\" stroke=\"#d4cec0\" stroke-width=\"1\" stroke-opacity=\"0.55\"/>",
                ox + lw
            );
            gy += tpc;
        }

        // Features
        for f in &lvl.features {
            let fx = tx(f.rect[0]);
            let fy = ty(f.rect[1]);
            let fw = f.rect[2] * PX_PER_TICK;
            let fh = f.rect[3] * PX_PER_TICK;
            match f.kind {
                PublicFeatureKind::Cover => {
                    let _ = writeln!(
                        s,
                        "    <rect x=\"{fx}\" y=\"{fy}\" width=\"{fw}\" height=\"{fh}\" fill=\"#c8bfa8\" stroke=\"#5c5448\" stroke-width=\"1\"/>"
                    );
                }
                PublicFeatureKind::Bar => {
                    let _ = writeln!(
                        s,
                        "    <rect x=\"{fx}\" y=\"{fy}\" width=\"{fw}\" height=\"{fh}\" fill=\"#b8956a\" stroke=\"#5c4328\" stroke-width=\"1\"/>"
                    );
                }
                PublicFeatureKind::DisplayCase => {
                    let _ = writeln!(
                        s,
                        "    <rect x=\"{fx}\" y=\"{fy}\" width=\"{fw}\" height=\"{fh}\" fill=\"#d9e6ea\" stroke=\"#4f6d78\" stroke-width=\"1\"/>"
                    );
                }
                PublicFeatureKind::LightSource => {
                    let cx = fx + fw / 2;
                    let cy = fy + fh / 2;
                    let rad = (fw.min(fh) / 2).max(3);
                    let _ = writeln!(
                        s,
                        "    <circle cx=\"{cx}\" cy=\"{cy}\" r=\"{rad}\" fill=\"#f4d27a\" stroke=\"#a67c22\" stroke-width=\"1\"/>"
                    );
                }
            }
        }

        // Walls
        for w in &lvl.walls {
            let x1 = tx(w.from[0]);
            let y1 = ty(w.from[1]);
            let x2 = tx(w.to[0]);
            let y2 = ty(w.to[1]);
            match w.kind {
                PublicWallKind::Exterior => {
                    let _ = writeln!(
                        s,
                        "    <line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" stroke=\"#22201c\" stroke-width=\"4\" stroke-linecap=\"square\"/>"
                    );
                }
                PublicWallKind::Interior => {
                    let _ = writeln!(
                        s,
                        "    <line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" stroke=\"#2f2c27\" stroke-width=\"3\" stroke-linecap=\"square\"/>"
                    );
                }
                PublicWallKind::Pillar => {
                    let _ = writeln!(
                        s,
                        "    <line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" stroke=\"#3e3a33\" stroke-width=\"5\" stroke-linecap=\"round\"/>"
                    );
                }
                PublicWallKind::Railing => {
                    let _ = writeln!(
                        s,
                        "    <line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" stroke=\"#5a544a\" stroke-width=\"2\" stroke-dasharray=\"4 3\"/>"
                    );
                }
            }
        }

        // Portals (locked/alarmed never affect output)
        for p in &lvl.portals {
            let x1 = tx(p.from[0]);
            let y1 = ty(p.from[1]);
            let x2 = tx(p.to[0]);
            let y2 = ty(p.to[1]);
            match p.kind {
                PublicPortalKind::Door => {
                    let _ = writeln!(
                        s,
                        "    <line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" stroke=\"#7a4f2b\" stroke-width=\"3\"/>"
                    );
                }
                PublicPortalKind::DoubleDoor => {
                    let mx = (x1 + x2) / 2;
                    let my = (y1 + y2) / 2;
                    let _ = writeln!(
                        s,
                        "    <line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" stroke=\"#7a4f2b\" stroke-width=\"3\"/>"
                    );
                    let _ = writeln!(
                        s,
                        "    <circle cx=\"{mx}\" cy=\"{my}\" r=\"2\" fill=\"#7a4f2b\"/>"
                    );
                }
                PublicPortalKind::Archway => {
                    let _ = writeln!(
                        s,
                        "    <line x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\" stroke=\"#8c8475\" stroke-width=\"2\" stroke-dasharray=\"3 3\"/>"
                    );
                }
                PublicPortalKind::Vent => {
                    // Textless vent grating over continuous wall.
                    let mx = (x1 + x2) / 2;
                    let my = (y1 + y2) / 2;
                    let _ = writeln!(
                        s,
                        "    <rect x=\"{}\" y=\"{}\" width=\"8\" height=\"8\" fill=\"#fbf8f0\" stroke=\"#4f6d78\" stroke-width=\"1\"/>",
                        mx - 4,
                        my - 4
                    );
                    let _ = writeln!(
                        s,
                        "    <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#4f6d78\" stroke-width=\"1\"/>",
                        mx - 3,
                        my - 1,
                        mx + 3,
                        my - 1
                    );
                    let _ = writeln!(
                        s,
                        "    <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#4f6d78\" stroke-width=\"1\"/>",
                        mx - 3,
                        my + 2,
                        mx + 3,
                        my + 2
                    );
                }
            }
        }

        // Vertical link markers (textless geometric icons)
        for l in &lvl.links {
            let cx = tx(l.pos[0]);
            let cy = ty(l.pos[1]);
            match l.kind {
                PublicLinkKind::Stairs => {
                    let _ = writeln!(
                        s,
                        "    <rect x=\"{}\" y=\"{}\" width=\"12\" height=\"12\" fill=\"#f5f1e6\" stroke=\"#3e3a33\" stroke-width=\"1\"/>",
                        cx - 6,
                        cy - 6
                    );
                    for step in [-3, 0, 3] {
                        let _ = writeln!(
                            s,
                            "    <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#3e3a33\" stroke-width=\"1\"/>",
                            cx - 5,
                            cy + step,
                            cx + 5,
                            cy + step
                        );
                    }
                }
                PublicLinkKind::Ladder => {
                    let _ = writeln!(
                        s,
                        "    <circle cx=\"{cx}\" cy=\"{cy}\" r=\"5\" fill=\"#f5f1e6\" stroke=\"#5c4328\" stroke-width=\"1\"/>"
                    );
                    let _ = writeln!(
                        s,
                        "    <line x1=\"{}\" y1=\"{cy}\" x2=\"{}\" y2=\"{cy}\" stroke=\"#5c4328\" stroke-width=\"1\"/>",
                        cx - 3,
                        cx + 3
                    );
                }
                PublicLinkKind::Hatch
                | PublicLinkKind::Chute
                | PublicLinkKind::Shaft
                | PublicLinkKind::Vent => {
                    let _ = writeln!(
                        s,
                        "    <rect x=\"{}\" y=\"{}\" width=\"10\" height=\"10\" fill=\"#e8e2d5\" stroke=\"#4f6d78\" stroke-width=\"1\"/>",
                        cx - 5,
                        cy - 5
                    );
                }
            }
        }

        let _ = writeln!(s, "  </g>");
    }

    // Textless compass indicator in top-right margin
    let nx = total_w - 10;
    let ny = 10;
    let arrow = match geom.north_dir {
        PublicNorthDir::Up => format!(
            "{nx},{} {},{} {},{}",
            ny - 5,
            nx + 4,
            ny + 4,
            nx - 4,
            ny + 4
        ),
        PublicNorthDir::Down => format!(
            "{nx},{} {},{} {},{}",
            ny + 5,
            nx + 4,
            ny - 4,
            nx - 4,
            ny - 4
        ),
        PublicNorthDir::Left => format!(
            "{},{ny} {},{} {},{}",
            nx - 5,
            nx + 4,
            ny - 4,
            nx + 4,
            ny + 4
        ),
        PublicNorthDir::Right => format!(
            "{},{ny} {},{} {},{}",
            nx + 5,
            nx - 4,
            ny - 4,
            nx - 4,
            ny + 4
        ),
    };
    let _ = writeln!(s, "  <g>");
    let _ = writeln!(
        s,
        "    <polygon points=\"{arrow}\" fill=\"#3e3a33\" stroke=\"none\"/>"
    );
    let _ = writeln!(s, "  </g>");
    let _ = writeln!(s, "</svg>");

    s.into_bytes()
}

/// Strict SVG whitelist check verifying zero forbidden tags, attributes, comments, or text nodes.
pub fn verify_svg_whitelist(svg: &[u8]) -> Result<()> {
    let text = std::str::from_utf8(svg).map_err(|_| anyhow::anyhow!("SVG is not valid UTF-8"))?;
    if text.contains('\r') {
        bail!("SVG contains CR byte");
    }
    if text.contains("<!--") || text.contains("<!") || text.contains("<?") {
        bail!("SVG contains forbidden XML comment/DOCTYPE/PI");
    }
    const ALLOWED_TAGS: &[&str] = &["svg", "g", "rect", "line", "polygon", "circle", "path"];
    const FORBIDDEN_ATTRS: &[&str] = &[
        "id=", "style=", "href=", "xlink:", "onload=", "onclick=", "data-",
    ];
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut saw_svg = false;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let end = text[i..]
                .find('>')
                .ok_or_else(|| anyhow::anyhow!("unclosed SVG tag"))?
                + i;
            let inner = text[i + 1..end].trim();
            let inner_no_close = inner.strip_prefix('/').unwrap_or(inner);
            let tag = inner_no_close
                .split(|c: char| c.is_ascii_whitespace() || c == '/')
                .next()
                .unwrap_or("");
            if !ALLOWED_TAGS.contains(&tag) {
                bail!("SVG contains disallowed tag `<{tag}>`");
            }
            if tag == "svg" {
                saw_svg = true;
            }
            let lower = inner.to_ascii_lowercase();
            for bad in FORBIDDEN_ATTRS {
                if lower.contains(bad) {
                    bail!("SVG contains forbidden attribute `{bad}`");
                }
            }
            i = end + 1;
        } else {
            if !bytes[i].is_ascii_whitespace() {
                bail!("SVG contains non-whitespace text node content");
            }
            i += 1;
        }
    }
    if !saw_svg {
        bail!("SVG missing root <svg> element");
    }
    Ok(())
}

/// Convenience: project + render + whitelist-verify in one call.
pub fn render_map25d_public_svg(doc: &Map25dDoc) -> Result<Vec<u8>> {
    let geom = project_public(doc)?;
    let svg = render_svg_v1(&geom);
    verify_svg_whitelist(&svg)?;
    Ok(svg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset::visual::parse_and_validate_map25d;

    fn sample_map() -> Map25dDoc {
        let json = r#"{
            "schema_version": 1,
            "kind": "map-25d",
            "book_id": "test-book",
            "asset_id": "p0042-m1",
            "page": 42,
            "title": "SENTINEL_TITLE_SECRET",
            "grid_unit_ft": 5,
            "ticks_per_cell": 8,
            "north_dir": "up",
            "levels": [
                {
                    "id": "l1",
                    "secret": false,
                    "name": "SENTINEL_LEVEL_NAME",
                    "elevation_ft": 0,
                    "floor_height_ft": 10,
                    "cols": 8,
                    "rows": 4,
                    "rooms": [
                        {
                            "id": "r1",
                            "secret": false,
                            "name": "SENTINEL_ROOM_PUBLIC",
                            "polygon": [[0,0],[32,0],[32,32],[0,32]],
                            "floor_type": "stone",
                            "light": "bright",
                            "dm_notes": "SENTINEL_DM_NOTE_R1"
                        },
                        {
                            "id": "v9",
                            "secret": true,
                            "name": "SENTINEL_SECRET_VAULT",
                            "polygon": [[32,0],[64,0],[64,32],[32,32]],
                            "floor_type": "marble",
                            "light": "dark",
                            "dm_notes": "SENTINEL_SECRET_TREASURE"
                        }
                    ],
                    "walls": [
                        {"id": "w1", "secret": false, "from": [0,0], "to": [32,0], "kind": "exterior"},
                        {"id": "w2", "secret": false, "from": [32,0], "to": [32,16], "kind": "exterior"},
                        {"id": "w3", "secret": false, "from": [32,16], "to": [32,32], "kind": "exterior"},
                        {"id": "w4", "secret": false, "from": [0,32], "to": [32,32], "kind": "exterior"},
                        {"id": "w5", "secret": false, "from": [0,0], "to": [0,32], "kind": "exterior"},
                        {"id": "w-sec", "secret": true, "from": [32,0], "to": [64,0], "kind": "exterior"}
                    ],
                    "portals": [
                        {
                            "id": "d1",
                            "secret": false,
                            "from": [12,32],
                            "to": [20,32],
                            "wall_id": "w4",
                            "rooms": ["r1", "outside"],
                            "kind": "door",
                            "locked": true,
                            "alarmed": true,
                            "label": "SENTINEL_DOOR_LABEL"
                        },
                        {
                            "id": "sd1",
                            "secret": true,
                            "from": [32,8],
                            "to": [32,16],
                            "wall_id": "w2",
                            "rooms": ["r1", "v9"],
                            "kind": "secret_door",
                            "locked": true,
                            "alarmed": true,
                            "label": "SENTINEL_SECRET_DOOR"
                        }
                    ],
                    "features": [
                        {
                            "id": "f1",
                            "secret": false,
                            "rect": [4,4,8,4],
                            "kind": "display_case",
                            "label": "SENTINEL_FEATURE_LABEL"
                        },
                        {
                            "id": "t1",
                            "secret": true,
                            "rect": [16,16,8,8],
                            "kind": "trap",
                            "label": "SENTINEL_TRAP_LABEL"
                        }
                    ]
                },
                {
                    "id": "l-secret",
                    "secret": true,
                    "name": "SENTINEL_HIDDEN_FLOOR",
                    "elevation_ft": -20,
                    "floor_height_ft": 10,
                    "cols": 4,
                    "rows": 4,
                    "rooms": [
                        {
                            "id": "r-hidden",
                            "secret": true,
                            "name": "SENTINEL_HIDDEN_ROOM",
                            "polygon": [[0,0],[32,0],[32,32],[0,32]],
                            "floor_type": "stone",
                            "light": "dark",
                            "dm_notes": "SENTINEL_HIDDEN_DM"
                        }
                    ],
                    "walls": [
                        {"id": "wh1", "secret": true, "from": [0,0], "to": [32,0], "kind": "exterior"}
                    ],
                    "portals": [],
                    "features": []
                }
            ],
            "links": [
                {
                    "id": "lnk-sec",
                    "secret": true,
                    "from": {"level": "l1", "room": "r1", "pos": [8,8]},
                    "to": {"level": "l-secret", "room": "r-hidden", "pos": [8,8]},
                    "kind": "hatch",
                    "direction": "both",
                    "dm_notes": "SENTINEL_LINK_NOTE"
                }
            ]
        }"#;
        parse_and_validate_map25d(json.as_bytes()).unwrap()
    }

    #[test]
    fn anti_leak_and_secret_invariance() {
        let base = sample_map();
        let svg_base = render_map25d_public_svg(&base).unwrap();
        let text = std::str::from_utf8(&svg_base).unwrap();

        // Zero sentinel strings anywhere in SVG
        assert!(!text.contains("SENTINEL"), "SVG leaked sentinel string");
        assert!(!text.contains("v9"));
        assert!(!text.contains("<text"));
        assert!(!text.contains("id="));

        // 1. Mutating locked/alarmed/labels/dm_notes/secret rooms/secret levels/secret doors
        //    must produce byte-for-byte identical SVG!
        let mut mutated = base.clone();
        mutated.title = "DIFFERENT_TITLE".into();
        mutated.levels[0].name = "DIFFERENT_LVL".into();
        mutated.levels[0].rooms[0].name = "DIFFERENT_ROOM".into();
        mutated.levels[0].rooms[0].dm_notes = "DIFFERENT_NOTES".into();
        mutated.levels[0].portals[0].locked = false;
        mutated.levels[0].portals[0].alarmed = false;
        mutated.levels[0].portals[0].label = "DIFFERENT_DOOR".into();
        // Remove secret room, secret wall, secret door, secret trap, secret level, secret link
        mutated.levels[0].rooms.retain(|r| !r.secret);
        mutated.levels[0].walls.retain(|w| !w.secret);
        // Also merge w2+w3 into a single wall to prove wall split at secret door left zero trace
        mutated.levels[0]
            .walls
            .retain(|w| w.id != "w2" && w.id != "w3");
        mutated.levels[0]
            .walls
            .push(crate::asset::visual::Map25dWall {
                id: "w23-merged".into(),
                secret: false,
                from: [32, 0],
                to: [32, 32],
                kind: "exterior".into(),
            });
        mutated.levels[0].portals.retain(|p| !p.secret);
        mutated.levels[0].features.retain(|f| !f.secret);
        mutated.levels.retain(|l| !l.secret);
        mutated.links.retain(|l| !l.secret);

        let svg_mutated = render_map25d_public_svg(&mutated).unwrap();
        assert_eq!(
            svg_base, svg_mutated,
            "SVG must be byte-identical regardless of secret elements, wall splits, or locked/alarmed flags"
        );

        // 2. Reversing input array order must produce byte-for-byte identical SVG!
        let mut reordered = base.clone();
        reordered.levels.reverse();
        for l in &mut reordered.levels {
            l.rooms.reverse();
            l.walls.reverse();
            l.portals.reverse();
            l.features.reverse();
        }
        let svg_reordered = render_map25d_public_svg(&reordered).unwrap();
        assert_eq!(
            svg_base, svg_reordered,
            "SVG must be byte-identical regardless of JSON input order"
        );
    }

    #[test]
    fn public_vent_keeps_wall_continuous() {
        let mut doc = sample_map();
        // Add a public vent on w1 between r1 and outside
        doc.levels[0]
            .portals
            .push(crate::asset::visual::Map25dPortal {
                id: "v1".into(),
                secret: false,
                from: [8, 0],
                to: [16, 0],
                wall_id: "w1".into(),
                rooms: ["r1".into(), "outside".into()],
                kind: "vent".into(),
                locked: false,
                alarmed: false,
                label: "SENTINEL_VENT".into(),
            });
        let geom = project_public(&doc).unwrap();
        // w1 [0,0]->[32,0] must remain continuous (not split at [8,0]..[16,0])
        assert!(geom.levels[0].walls.iter().any(|w| {
            w.from == [0, 0] && w.to == [32, 0] && w.kind == PublicWallKind::Exterior
        }));
        let svg = render_svg_v1(&geom);
        verify_svg_whitelist(&svg).unwrap();
        assert!(!std::str::from_utf8(&svg).unwrap().contains("SENTINEL_VENT"));
    }
}
