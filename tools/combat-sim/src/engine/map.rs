//! Tactical text minimap and player-facing fog of war (`combat-sim map`).
//!
//! Purely read-only: never mutates `EncounterState` or writes any files.
//! Supports both `SceneMode::Grid` (ASCII tactical grid with terrain, cover,
//! objects, persistent zones, multi-cell footprints, and elevation) and
//! `SceneMode::Zones` (ToTM band graph).

use super::*;
use crate::content::schema::ZoneTag;
use crate::player::PlayerMask;
use crate::state::{ActiveZone, ZoneOrigin};

/// Options for [`render_map`].
#[derive(Debug, Clone, Default)]
pub struct MapOptions {
    pub player: bool,
    pub radius: Option<i32>,
    pub center: Option<String>,
}

/// Machine-readable and text-renderable tactical map projection.
#[derive(Debug, Clone, Serialize)]
pub struct MapReport {
    pub mode: String,
    pub scene_id: String,
    pub scene_name: String,
    pub round: u32,
    pub player_view: bool,
    pub light: String,
    pub obscured: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid: Option<GridMapProjection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub totm: Option<TotmMapProjection>,
    pub combatants: Vec<MapCombatantEntry>,
    pub zones: Vec<MapZoneEntry>,
    pub objects: Vec<MapObjectEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GridMapProjection {
    pub cell_ft: i32,
    pub full_width: i32,
    pub full_height: i32,
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
    pub rows: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TotmMapProjection {
    pub edges: Vec<TotmEdgeEntry>,
    pub bands: Vec<TotmBandEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TotmEdgeEntry {
    pub a: String,
    pub b: String,
    pub distance_ft: i32,
    pub difficult: bool,
    pub one_way: bool,
    pub locked: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TotmBandEntry {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub obscured: Option<String>,
    pub cover: String,
    pub elevation_ft: i32,
    pub combatants: Vec<String>,
    pub zones: Vec<String>,
    pub objects: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MapCombatantEntry {
    pub token: String,
    pub name: String,
    pub side: String,
    pub unidentified: bool,
    pub position: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell: Option<[i32; 2]>,
    pub footprint: [u32; 2],
    pub altitude_ft: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hp: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_hp: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_hp: Option<i32>,
    pub active_turn: bool,
    pub dormant: bool,
    pub conditions: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MapZoneEntry {
    pub token: String,
    pub id: String,
    pub ability: String,
    pub shape: String,
    pub size_ft: i32,
    pub origin: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining_rounds: Option<u32>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MapObjectEntry {
    pub token: String,
    pub id: String,
    pub name: String,
    pub zone: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell: Option<[i32; 2]>,
}

/// Builds a tactical map report for the current encounter state.
pub fn render_map(
    state: &EncounterState,
    mask: &PlayerMask,
    options: &MapOptions,
) -> Result<MapReport> {
    if let Some(radius) = options.radius {
        if radius < 0 {
            bail!("--radius must be >= 0 (got {radius})");
        }
    }
    let Some(scene) = state.scene.as_deref() else {
        bail!("encounter has no scene to map");
    };
    let Some(space) = state.space() else {
        bail!("scene `{}` has no valid spatial layout", scene.id);
    };

    let visible_indices = visible_combatants(state, options.player);
    let active_idx = active_index(state);
    let replacements = if options.player {
        mask.replacements(state)
    } else {
        Vec::new()
    };

    let mut party_n = 0usize;
    let mut enemy_n = 0usize;
    let mut masked_n = 0usize;
    let mut other_n = 0usize;

    let mut combatant_entries = Vec::with_capacity(visible_indices.len());
    let mut token_by_index: BTreeMap<usize, String> = BTreeMap::new();

    for &idx in &visible_indices {
        let combatant = &state.combatants[idx];
        let masked_name = if options.player {
            mask.name_for(combatant)
        } else {
            None
        };
        let unidentified = masked_name.is_some();
        let token = if unidentified {
            masked_n += 1;
            format!("M{masked_n}")
        } else if combatant.side.as_str() == "party" {
            party_n += 1;
            format!("P{party_n}")
        } else if combatant.side.as_str() == "enemy" {
            enemy_n += 1;
            format!("E{enemy_n}")
        } else {
            other_n += 1;
            format!("N{other_n}")
        };
        token_by_index.insert(idx, token.clone());

        let display_name = masked_name.unwrap_or_else(|| combatant.name.clone());
        let cell = combatant.cell();
        let position = match cell {
            Some([x, y]) => format!("({x},{y})"),
            None => combatant.zone.clone(),
        };
        let footprint = effective_footprint(state, combatant);
        let altitude_ft = combatant.vertical_state().altitude_ft;
        let show_hp = !options.player || combatant.side.as_str() == "party";
        let conditions: Vec<String> = combatant
            .conditions
            .iter()
            .map(|c| c.condition.clone())
            .collect();

        combatant_entries.push(MapCombatantEntry {
            token,
            name: display_name,
            side: combatant.side.as_str().to_string(),
            unidentified,
            position,
            cell,
            footprint: [footprint.width, footprint.depth],
            altitude_ft,
            hp: show_hp.then_some(combatant.hp),
            max_hp: show_hp.then_some(combatant.max_hp),
            temp_hp: show_hp.then_some(combatant.temp_hp).filter(|&t| t > 0),
            active_turn: active_idx == Some(idx),
            dormant: combatant.dormant,
            conditions,
        });
    }

    let mut sorted_zones: Vec<&ActiveZone> = state.zones.iter().collect();
    sorted_zones.sort_by(|a, b| a.id.cmp(&b.id));
    let mut zone_entries = Vec::with_capacity(sorted_zones.len());
    for (z_idx, zone) in sorted_zones.iter().enumerate() {
        let token = format!("Z{}", z_idx + 1);
        let (shape, size_ft) = match &zone.geometry {
            crate::state::ZoneGeometry::Area { shape, size_ft, .. } => {
                (format!("{shape:?}").to_ascii_lowercase(), *size_ft)
            }
            crate::state::ZoneGeometry::Wall {
                length_ft, ring, ..
            } => (
                if *ring {
                    "ring-wall".to_string()
                } else {
                    "wall".to_string()
                },
                *length_ft,
            ),
        };
        let raw_origin = match &zone.origin {
            ZoneOrigin::Caster { name } => {
                if options.player {
                    mask.line(name, &replacements)
                } else {
                    name.clone()
                }
            }
            ZoneOrigin::Fixed { position, .. } => match position {
                Position::Cell { x, y } => format!("({x},{y})"),
                Position::Zone { zone } => zone.clone(),
            },
        };
        let tags: Vec<String> = zone
            .tags
            .iter()
            .map(|t| zone_tag_name(*t).to_string())
            .collect();
        zone_entries.push(MapZoneEntry {
            token,
            id: zone.id.clone(),
            ability: zone.ability.clone(),
            shape,
            size_ft,
            origin: raw_origin,
            remaining_rounds: zone.remaining_rounds,
            tags,
        });
    }

    let mut object_entries = Vec::with_capacity(scene.objects.len());
    for (o_idx, obj) in scene.objects.iter().enumerate() {
        let token = format!("O{}", o_idx + 1);
        object_entries.push(MapObjectEntry {
            token,
            id: obj.id.clone(),
            name: obj.name.clone().unwrap_or_else(|| obj.id.clone()),
            zone: obj.zone.clone(),
            cell: None,
        });
    }

    let light = light_name(scene.light.unwrap_or(Light::Bright)).to_string();
    let obscured = obscurement_name(scene.obscured.unwrap_or_default()).to_string();

    match space {
        SpaceView::Grid(grid_space) => {
            let grid = grid_space.map();
            let (min_x, max_x, min_y, max_y) = resolve_grid_viewport(
                state,
                grid,
                &visible_indices,
                options.player,
                options.center.as_deref(),
                options.radius,
            )?;

            // Map active zone cells -> first zone token covering that cell.
            let mut zone_cell_token: BTreeMap<(i32, i32), String> = BTreeMap::new();
            for (z_idx, zone) in sorted_zones.iter().enumerate() {
                let token = format!("Z{}", z_idx + 1);
                if let Ok(cells) = super::zones::zone_grid_cells(state, zone) {
                    for cell in cells {
                        if grid.in_bounds(cell.0, cell.1) {
                            zone_cell_token.entry(cell).or_insert_with(|| token.clone());
                        }
                    }
                }
            }

            // Place objects on the first open cell of their zone (if any).
            let mut object_cell_token: BTreeMap<(i32, i32), String> = BTreeMap::new();
            for obj_entry in &mut object_entries {
                if let Some((x, y)) = grid
                    .cells_in_zone(&obj_entry.zone)
                    .into_iter()
                    .find(|&(x, y)| !grid.is_wall(x, y) && !object_cell_token.contains_key(&(x, y)))
                {
                    obj_entry.cell = Some([x, y]);
                    object_cell_token.insert((x, y), obj_entry.token.clone());
                }
            }

            // Map combatant footprints -> token. Active combatant draws last so it wins overlaps.
            let mut combatant_cell_token: BTreeMap<(i32, i32), String> = BTreeMap::new();
            let mut draw_order = visible_indices.clone();
            if let Some(active) = active_idx {
                if let Some(pos) = draw_order.iter().position(|&i| i == active) {
                    let item = draw_order.remove(pos);
                    draw_order.push(item);
                }
            }
            for idx in draw_order {
                let combatant = &state.combatants[idx];
                let Some([ax, ay]) = combatant.cell() else {
                    continue;
                };
                let Some(token) = token_by_index.get(&idx) else {
                    continue;
                };
                let fp = effective_footprint(state, combatant);
                for dy in 0..fp.depth {
                    for dx in 0..fp.width {
                        let cx = ax + dx as i32;
                        let cy = ay + dy as i32;
                        if grid.in_bounds(cx, cy) {
                            combatant_cell_token.insert((cx, cy), token.clone());
                        }
                    }
                }
            }

            let mut rows = Vec::with_capacity((max_y - min_y + 1) as usize);
            for y in min_y..=max_y {
                let mut cells = Vec::with_capacity((max_x - min_x + 1) as usize);
                for x in min_x..=max_x {
                    let sym = if let Some(tok) = combatant_cell_token.get(&(x, y)) {
                        pad2(tok)
                    } else if let Some(tok) = zone_cell_token.get(&(x, y)) {
                        pad2(tok)
                    } else if let Some(tok) = object_cell_token.get(&(x, y)) {
                        pad2(tok)
                    } else if grid.is_wall(x, y) {
                        "##".to_string()
                    } else if let Some(cell) = grid.cell_at(x, y) {
                        match cell.cover {
                            Cover::ThreeQuarters | Cover::Total => "**".to_string(),
                            Cover::Half => "++".to_string(),
                            Cover::None => {
                                if cell.difficult {
                                    "~~".to_string()
                                } else {
                                    "..".to_string()
                                }
                            }
                        }
                    } else {
                        "..".to_string()
                    };
                    cells.push(sym);
                }
                rows.push(cells.join(" "));
            }

            Ok(MapReport {
                mode: "grid".to_string(),
                scene_id: scene.id.clone(),
                scene_name: scene.display_name().to_string(),
                round: state.round,
                player_view: options.player,
                light,
                obscured,
                grid: Some(GridMapProjection {
                    cell_ft: grid.cell,
                    full_width: grid.width,
                    full_height: grid.height,
                    min_x,
                    max_x,
                    min_y,
                    max_y,
                    rows,
                }),
                totm: None,
                combatants: combatant_entries,
                zones: zone_entries,
                objects: object_entries,
            })
        }
        SpaceView::Zones(_) => {
            if let Some(center_spec) = options.center.as_deref() {
                validate_totm_center(state, &visible_indices, options.player, center_spec)?;
            }
            let edges: Vec<TotmEdgeEntry> = scene
                .edges
                .iter()
                .map(|edge| TotmEdgeEntry {
                    a: edge.a.clone(),
                    b: edge.b.clone(),
                    distance_ft: edge.distance,
                    difficult: edge.difficult,
                    one_way: edge.one_way,
                    locked: edge.door.as_ref().is_some_and(|d| d.locked),
                })
                .collect();

            let mut bands = Vec::with_capacity(scene.zones.len());
            for zone_def in &scene.zones {
                let band_combatants: Vec<String> = visible_indices
                    .iter()
                    .filter(|&&idx| state.combatants[idx].zone == zone_def.id)
                    .filter_map(|idx| token_by_index.get(idx).cloned())
                    .collect();

                let band_zones: Vec<String> = sorted_zones
                    .iter()
                    .enumerate()
                    .filter(|(_, active_zone)| {
                        super::zones::position_in_zone_with_origin(
                            state,
                            active_zone,
                            &Position::Zone {
                                zone: zone_def.id.clone(),
                            },
                            0,
                            None,
                            None,
                        )
                        .unwrap_or(false)
                    })
                    .map(|(z_idx, _)| format!("Z{}", z_idx + 1))
                    .collect();

                let band_objects: Vec<String> = object_entries
                    .iter()
                    .filter(|o| o.zone == zone_def.id)
                    .map(|o| o.token.clone())
                    .collect();

                bands.push(TotmBandEntry {
                    id: zone_def.id.clone(),
                    name: zone_def.name.clone().unwrap_or_else(|| zone_def.id.clone()),
                    light: zone_def.light.map(|l| light_name(l).to_string()),
                    obscured: zone_def.obscured.map(|o| obscurement_name(o).to_string()),
                    cover: cover_name(zone_def.cover).to_string(),
                    elevation_ft: zone_def.elevation.unwrap_or(0),
                    combatants: band_combatants,
                    zones: band_zones,
                    objects: band_objects,
                });
            }

            Ok(MapReport {
                mode: "totm".to_string(),
                scene_id: scene.id.clone(),
                scene_name: scene.display_name().to_string(),
                round: state.round,
                player_view: options.player,
                light,
                obscured,
                grid: None,
                totm: Some(TotmMapProjection { edges, bands }),
                combatants: combatant_entries,
                zones: zone_entries,
                objects: object_entries,
            })
        }
    }
}

impl MapReport {
    /// Renders the tactical map as compact monospace text lines.
    pub fn render_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let view_tag = if self.player_view { " [player]" } else { "" };

        if let Some(grid) = &self.grid {
            lines.push(format!(
                "Map: {} (grid {}x{}, {}ft/cell, round {}, light: {}, obscured: {}){}",
                self.scene_name,
                grid.full_width,
                grid.full_height,
                grid.cell_ft,
                self.round,
                self.light,
                self.obscured,
                view_tag
            ));
            let col_header: Vec<String> = (grid.min_x..=grid.max_x)
                .map(|x| format!("{x:>2}"))
                .collect();
            lines.push(format!("    {}", col_header.join(" ")));
            for (offset, row) in grid.rows.iter().enumerate() {
                let y = grid.min_y + offset as i32;
                lines.push(format!("{y:>2}  {row}"));
            }
        } else if let Some(totm) = &self.totm {
            lines.push(format!(
                "Map: {} (ToTM, round {}, light: {}, obscured: {}){}",
                self.scene_name, self.round, self.light, self.obscured, view_tag
            ));
            if !totm.edges.is_empty() {
                let links: Vec<String> = totm
                    .edges
                    .iter()
                    .map(|e| {
                        let arrow = if e.one_way { "-->" } else { "<->" };
                        let mut flags = Vec::new();
                        if e.difficult {
                            flags.push("difficult");
                        }
                        if e.locked {
                            flags.push("locked");
                        }
                        if flags.is_empty() {
                            format!("{} {}{}ft {}", e.a, arrow, e.distance_ft, e.b)
                        } else {
                            format!(
                                "{} {}{}ft({}) {}",
                                e.a,
                                arrow,
                                e.distance_ft,
                                flags.join(","),
                                e.b
                            )
                        }
                    })
                    .collect();
                lines.push(format!("Bands: {}", links.join(" | ")));
            }
            for band in &totm.bands {
                let mut meta = Vec::new();
                if let Some(light) = &band.light {
                    meta.push(format!("light:{light}"));
                }
                if let Some(obs) = &band.obscured {
                    if obs != "none" {
                        meta.push(format!("obscured:{obs}"));
                    }
                }
                if band.cover != "none" {
                    meta.push(format!("cover:{}", band.cover));
                }
                if band.elevation_ft != 0 {
                    meta.push(format!("elev:{}ft", band.elevation_ft));
                }
                let header = if meta.is_empty() {
                    format!("[{}]", band.id)
                } else {
                    format!("[{}] ({})", band.id, meta.join(", "))
                };
                let mut occupants = Vec::new();
                if !band.combatants.is_empty() {
                    occupants.push(band.combatants.join(", "));
                }
                if !band.zones.is_empty() {
                    occupants.push(format!("zones: {}", band.zones.join(", ")));
                }
                if !band.objects.is_empty() {
                    occupants.push(format!("objects: {}", band.objects.join(", ")));
                }
                if occupants.is_empty() {
                    lines.push(format!("  {header}: (empty)"));
                } else {
                    lines.push(format!("  {header}: {}", occupants.join(" | ")));
                }
            }
        }

        if !self.combatants.is_empty() {
            lines.push("Combatants:".to_string());
            for entry in &self.combatants {
                let active_mark = if entry.active_turn { "*" } else { " " };
                let mut parts = vec![format!(
                    "{active_mark}{}  {}  {}",
                    pad2(&entry.token),
                    entry.name,
                    entry.position
                )];
                if entry.altitude_ft > 0 {
                    parts.push(format!("@{}ft", entry.altitude_ft));
                }
                if entry.footprint[0] > 1 || entry.footprint[1] > 1 {
                    parts.push(format!("{}x{}", entry.footprint[0], entry.footprint[1]));
                }
                if let (Some(hp), Some(max_hp)) = (entry.hp, entry.max_hp) {
                    if let Some(temp) = entry.temp_hp {
                        parts.push(format!("HP {hp}/{max_hp} (+{temp})"));
                    } else {
                        parts.push(format!("HP {hp}/{max_hp}"));
                    }
                }
                if entry.dormant {
                    parts.push("[dormant]".to_string());
                }
                if !entry.conditions.is_empty() {
                    parts.push(format!("[{}]", entry.conditions.join(", ")));
                }
                lines.push(format!("  {}", parts.join("  ")));
            }
        }

        if !self.zones.is_empty() {
            lines.push("Zones:".to_string());
            for z in &self.zones {
                let mut detail = format!("{} {}ft at {}", z.shape, z.size_ft, z.origin);
                if let Some(r) = z.remaining_rounds {
                    detail.push_str(&format!(", {r}r"));
                }
                if !z.tags.is_empty() {
                    detail.push_str(&format!(", tags: {}", z.tags.join(", ")));
                }
                lines.push(format!("  {}  {} ({detail})", pad2(&z.token), z.ability));
            }
        }

        if !self.objects.is_empty() {
            lines.push("Objects:".to_string());
            for o in &self.objects {
                let loc = match o.cell {
                    Some([x, y]) => format!("({x},{y}) zone:{}", o.zone),
                    None => format!("zone:{}", o.zone),
                };
                lines.push(format!("  {}  {} ({loc})", pad2(&o.token), o.name));
            }
        }

        if self.grid.is_some() {
            lines.push(
                "Legend: ## wall  ++ half-cover  ** 3/4-cover  ~~ difficult  .. open  O# object  Z# active-zone"
                    .to_string(),
            );
        }

        lines
    }
}

fn visible_combatants(state: &EncounterState, player: bool) -> Vec<usize> {
    if !player {
        return (0..state.combatants.len()).collect();
    }
    let mut observers: Vec<usize> = state
        .combatants
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_pc() && c.is_active())
        .map(|(i, _)| i)
        .collect();
    if observers.is_empty() {
        observers = state
            .combatants
            .iter()
            .enumerate()
            .filter(|(_, c)| c.side.as_str() == "party" && c.is_active())
            .map(|(i, _)| i)
            .collect();
    }

    (0..state.combatants.len())
        .filter(|&idx| {
            let target = &state.combatants[idx];
            if target.dormant {
                return false;
            }
            if target.side.as_str() == "party" {
                return true;
            }
            observers.iter().any(|&obs| {
                let view = can_see(state, obs, idx);
                matches!(
                    view.visibility,
                    Visibility::Clear | Visibility::LightlyObscured
                ) || locates_by_tremorsense(state, obs, idx)
            })
        })
        .collect()
}

fn resolve_grid_viewport(
    state: &EncounterState,
    grid: &GridMap,
    visible_indices: &[usize],
    player: bool,
    center_spec: Option<&str>,
    radius: Option<i32>,
) -> Result<(i32, i32, i32, i32)> {
    let explicit_center = match center_spec {
        Some(spec) => Some(parse_grid_center(
            state,
            grid,
            visible_indices,
            player,
            spec,
        )?),
        None => None,
    };

    let Some(radius) = radius else {
        return Ok((0, grid.width - 1, 0, grid.height - 1));
    };

    let (cx, cy) = explicit_center
        .or_else(|| {
            active_index(state)
                .filter(|idx| !player || visible_indices.contains(idx))
                .and_then(|idx| state.combatants[idx].cell())
                .map(|[x, y]| (x, y))
        })
        .or_else(|| {
            visible_indices
                .iter()
                .find(|&&idx| state.combatants[idx].side.as_str() == "party")
                .and_then(|&idx| state.combatants[idx].cell())
                .map(|[x, y]| (x, y))
        })
        .unwrap_or((grid.width / 2, grid.height / 2));

    let min_x = (cx - radius).max(0);
    let max_x = (cx + radius).min(grid.width - 1);
    let min_y = (cy - radius).max(0);
    let max_y = (cy + radius).min(grid.height - 1);
    Ok((min_x, max_x, min_y, max_y))
}

fn parse_grid_center(
    state: &EncounterState,
    grid: &GridMap,
    visible_indices: &[usize],
    player: bool,
    spec: &str,
) -> Result<(i32, i32)> {
    let trimmed = spec.trim();
    if let Some((xs, ys)) = trimmed.split_once(',') {
        let x: i32 = xs
            .trim()
            .parse()
            .with_context(|| format!("invalid --center x coordinate in `{spec}`"))?;
        let y: i32 = ys
            .trim()
            .parse()
            .with_context(|| format!("invalid --center y coordinate in `{spec}`"))?;
        if !grid.in_bounds(x, y) {
            bail!(
                "--center ({x},{y}) is outside the {}x{} grid",
                grid.width,
                grid.height
            );
        }
        return Ok((x, y));
    }
    let idx = state
        .find_index(trimmed)
        .map_err(|err| anyhow!("invalid --center `{spec}`: {err}"))?;
    if player && !visible_indices.contains(&idx) {
        bail!("--center `{spec}` is not visible to the party");
    }
    let Some([x, y]) = state.combatants[idx].cell() else {
        bail!("--center `{spec}` has no grid cell");
    };
    Ok((x, y))
}

fn validate_totm_center(
    state: &EncounterState,
    visible_indices: &[usize],
    player: bool,
    spec: &str,
) -> Result<()> {
    let trimmed = spec.trim();
    if trimmed.contains(',') {
        bail!("--center `{spec}` coordinates are only valid in grid scenes");
    }
    let idx = state
        .find_index(trimmed)
        .map_err(|err| anyhow!("invalid --center `{spec}`: {err}"))?;
    if player && !visible_indices.contains(&idx) {
        bail!("--center `{spec}` is not visible to the party");
    }
    Ok(())
}

fn effective_footprint(state: &EncounterState, combatant: &CombatantState) -> Footprint {
    if let Some(pose) = combatant.pose {
        return pose.footprint;
    }
    if let Some(fp) = combatant.footprint {
        return fp;
    }
    Footprint::for_size(combatant.effective_size(&state.content))
}

fn active_index(state: &EncounterState) -> Option<usize> {
    if state.round == 0 {
        None
    } else {
        state.initiative.get(state.turn).copied()
    }
}

fn pad2(token: &str) -> String {
    if token.chars().count() >= 2 {
        token.to_string()
    } else {
        format!("{token} ")
    }
}

fn light_name(light: Light) -> &'static str {
    match light {
        Light::Bright => "bright",
        Light::Dim => "dim",
        Light::Dark => "dark",
    }
}

fn obscurement_name(obs: Obscurement) -> &'static str {
    match obs {
        Obscurement::None => "none",
        Obscurement::Light => "light",
        Obscurement::Heavy => "heavy",
    }
}

fn cover_name(cover: Cover) -> &'static str {
    match cover {
        Cover::None => "none",
        Cover::Half => "half",
        Cover::ThreeQuarters => "3/4",
        Cover::Total => "total",
    }
}

fn zone_tag_name(tag: ZoneTag) -> &'static str {
    match tag {
        ZoneTag::DifficultTerrain => "difficult_terrain",
        ZoneTag::SpeedHalved => "speed_halved",
        ZoneTag::LightlyObscured => "lightly_obscured",
        ZoneTag::HeavilyObscured => "heavily_obscured",
        ZoneTag::Opaque => "opaque",
        ZoneTag::BlocksMovement => "blocks_movement",
        ZoneTag::MagicalDarkness => "magical_darkness",
        ZoneTag::Silenced => "silenced",
        ZoneTag::BrightLight => "bright_light",
    }
}
