//! Encounter member placement, combatant instantiation, and state path/condition helpers.

use super::*;
use crate::content::schema::{AiAssignment, Creature, Recharge, SceneMode};

/// Where an encounter member should be placed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PlaceRequest {
    Zone(String),
    Cell(i32, i32),
}

impl PlaceRequest {
    pub(super) fn describe(&self) -> String {
        match self {
            Self::Zone(zone) => zone.clone(),
            Self::Cell(x, y) => format!("({x},{y})"),
        }
    }
}

pub(super) fn member_request(
    mode: SceneMode,
    pos: Option<[i32; 2]>,
    zone: Option<String>,
    party_zone: &str,
) -> PlaceRequest {
    match (mode, pos) {
        (SceneMode::Grid, Some([x, y])) => PlaceRequest::Cell(x, y),
        _ => PlaceRequest::Zone(zone.unwrap_or_else(|| party_zone.to_string())),
    }
}

pub(super) struct Placement {
    pub(super) mode: SceneMode,
    pub(super) grid: Option<GridMap>,
    pub(super) occupied: BTreeSet<(i32, i32)>,
}

impl Placement {
    pub(super) fn known_zone(&self, scene: &Scene, zone: &str) -> bool {
        scene.zones.iter().any(|known| known.id == zone)
            || self
                .grid
                .as_ref()
                .is_some_and(|grid| grid.zone_ids().iter().any(|known| known == zone))
    }

    pub(super) fn request_known(&self, scene: &Scene, request: &PlaceRequest) -> bool {
        match request {
            PlaceRequest::Zone(zone) => self.known_zone(scene, zone),
            PlaceRequest::Cell(x, y) => self
                .grid
                .as_ref()
                .is_some_and(|grid| grid.in_bounds(*x, *y) && !grid.is_wall(*x, *y)),
        }
    }

    pub(super) fn place(
        &mut self,
        scene: &Scene,
        request: &PlaceRequest,
        log: &mut Vec<String>,
        label: &str,
    ) -> Result<(String, Position)> {
        match self.mode {
            SceneMode::Zones => {
                let PlaceRequest::Zone(zone) = request else {
                    bail!(
                        "scene `{}` uses zones, so grid positions are not valid",
                        scene.id
                    );
                };
                Ok((zone.clone(), Position::Zone { zone: zone.clone() }))
            }
            SceneMode::Grid => {
                let grid = self
                    .grid
                    .as_ref()
                    .ok_or_else(|| anyhow!("scene `{}` has no grid", scene.id))?;
                let requested = match request {
                    PlaceRequest::Cell(x, y) => {
                        if grid.is_wall(*x, *y) {
                            bail!("cell ({x},{y}) is a wall or outside the grid");
                        }
                        Some((*x, *y))
                    }
                    PlaceRequest::Zone(_) => None,
                };
                let anchor = match request {
                    PlaceRequest::Zone(zone) => grid.cells_in_zone(zone).first().copied(),
                    PlaceRequest::Cell(x, y) => Some((*x, *y)),
                };
                let cell = match requested {
                    Some(cell) if !self.occupied.contains(&cell) => cell,
                    Some(cell) => {
                        let fallback = self.nearest_free(grid, cell)?;
                        log.push(format!(
                            "{label} requested ({},{}) but the cell is occupied; placed at ({},{})",
                            cell.0, cell.1, fallback.0, fallback.1
                        ));
                        fallback
                    }
                    None => match anchor {
                        Some(anchor) => {
                            let in_zone: Vec<(i32, i32)> = match request {
                                PlaceRequest::Zone(zone) => grid.cells_in_zone(zone),
                                PlaceRequest::Cell(..) => Vec::new(),
                            };
                            match in_zone
                                .into_iter()
                                .find(|cell| !self.occupied.contains(cell))
                            {
                                Some(cell) => cell,
                                None => {
                                    let fallback = self.nearest_free(grid, anchor)?;
                                    log.push(format!(
                                        "{label} zone `{}` has no free cell; placed at ({},{})",
                                        request.describe(),
                                        fallback.0,
                                        fallback.1
                                    ));
                                    fallback
                                }
                            }
                        }
                        None => {
                            let fallback =
                                self.nearest_free(grid, (grid.width / 2, grid.height / 2))?;
                            log.push(format!(
                                "{label} zone `{}` has no cell; placed at ({},{})",
                                request.describe(),
                                fallback.0,
                                fallback.1
                            ));
                            fallback
                        }
                    },
                };
                self.occupied.insert(cell);
                Ok((
                    grid.display_zone(cell.0, cell.1),
                    Position::Cell {
                        x: cell.0,
                        y: cell.1,
                    },
                ))
            }
        }
    }

    fn nearest_free(&self, grid: &GridMap, anchor: (i32, i32)) -> Result<(i32, i32)> {
        let mut free: Vec<(i32, (i32, i32))> = grid
            .open_cells()
            .into_iter()
            .filter(|cell| !self.occupied.contains(cell))
            .map(|cell| {
                (
                    (cell.0 - anchor.0).abs().max((cell.1 - anchor.1).abs()),
                    cell,
                )
            })
            .collect();
        free.sort_unstable();
        free.first()
            .map(|(_, cell)| *cell)
            .ok_or_else(|| anyhow!("the grid has no free cell"))
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn append_instances(
    combatants: &mut Vec<CombatantState>,
    placement: &mut Placement,
    scene: &Scene,
    creature: Creature,
    base_name: &str,
    count: u32,
    request: &PlaceRequest,
    side: Side,
    dormant: bool,
    ai: Option<AiAssignment>,
    in_lair: bool,
    log: &mut Vec<String>,
    label: &str,
) -> Result<()> {
    let count = count.max(1);
    let existing: BTreeSet<String> = combatants
        .iter()
        .map(|combatant| combatant.name.to_ascii_lowercase())
        .collect();
    for index in 1..=count {
        let name = if count > 1 {
            format!("{base_name} {index}")
        } else {
            unique_name(base_name, &existing)
        };
        let (zone, pos) = placement.place(scene, request, log, label)?;
        let mut runtime =
            combatant_from_creature(&creature, name, side.clone(), &zone, pos, dormant, in_lair);
        runtime.ai = ai.clone();
        combatants.push(runtime);
    }
    Ok(())
}

pub(super) fn uniquify_names(combatants: &mut [CombatantState]) {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, combatant) in combatants.iter().enumerate() {
        groups
            .entry(name_stem(&combatant.name))
            .or_default()
            .push(index);
    }
    for indices in groups.into_values().filter(|indices| indices.len() > 1) {
        let base = name_stem(&combatants[indices[0]].name);
        let display = base
            .split_whitespace()
            .map(|word| {
                let mut chars = word.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        for (offset, index) in indices.into_iter().enumerate() {
            combatants[index].name = format!("{display} {}", offset + 1);
        }
    }
}

fn name_stem(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    if let Some((prefix, suffix)) = lower.rsplit_once(' ') {
        if !prefix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit()) {
            return prefix.to_string();
        }
    }
    lower
}

fn unique_name(base: &str, existing: &BTreeSet<String>) -> String {
    if !existing.contains(&base.to_ascii_lowercase()) {
        return base.to_string();
    }
    let mut index = 2;
    loop {
        let candidate = format!("{base} {index}");
        if !existing.contains(&candidate.to_ascii_lowercase()) {
            return candidate;
        }
        index += 1;
    }
}

pub(super) fn combatant_from_creature(
    creature: &Creature,
    name: String,
    side: Side,
    zone: &str,
    pos: Position,
    dormant: bool,
    in_lair: bool,
) -> CombatantState {
    let max_hp = creature.max_hp().max(1);
    let hp = creature.current_hp().clamp(0, max_hp);
    let mut resources: BTreeMap<String, ResourceState> = creature
        .resources
        .as_ref()
        .map(|resources| {
            resources
                .iter()
                .map(|(id, def)| (id.clone(), ResourceState::from_def(def)))
                .collect()
        })
        .unwrap_or_default();
    if let Some(spec) = &creature.legendary_resistance {
        let total = spec
            .max
            .saturating_add(if in_lair { spec.lair_bonus } else { 0 });
        let max = i32::try_from(total).unwrap_or(i32::MAX);
        resources.insert(
            LEGENDARY_RESISTANCE_RESOURCE.to_string(),
            ResourceState {
                current: max,
                max,
                recharge: Recharge::Long,
                short_rest_regain: None,
            },
        );
    }
    if let Some(spec) = &creature.legendary_actions {
        let total = spec
            .max
            .saturating_add(if in_lair { spec.lair_bonus } else { 0 });
        let max = i32::try_from(total).unwrap_or(i32::MAX);
        resources.insert(
            LEGENDARY_ACTIONS_RESOURCE.to_string(),
            ResourceState {
                current: max,
                max,
                recharge: Recharge::Turn,
                short_rest_regain: None,
            },
        );
    }
    CombatantState {
        creature: Arc::new(creature.clone()),
        name,
        side,
        max_hp,
        max_hp_reduction: 0,
        hp,
        temp_hp: 0,
        zone: zone.to_string(),
        pos: Some(pos),
        pose: None,
        vertical: None,
        footprint: None,
        conditions: Vec::new(),
        exhaustion_level: 0,
        resources,
        death_saves: DeathSaves::default(),
        action_used: false,
        bonus_action_used: false,
        reaction_round: None,
        speed_left: creature.speed().walk.max(0),
        once_used: BTreeMap::new(),
        ai: creature.ai.clone(),
        initiative_total: None,
        dormant,
        opening_used: false,
        dead: false,
        knocked_out: false,
        ready: None,
        legendary_after_turn_token: None,
        extra_actions: 0,
        extra_action_exclude_tags: Vec::new(),
        extra_unarmed_strikes: 0,
        bonus_dice: Vec::new(),
        form: None,
        summoner_id: None,
        linked_concentration: None,
        summon_remaining_rounds: None,
        mount: None,
        light_source: None,
        weapon_swapped: false,
        active_weapon: None,
        carried_weight_lb: creature.carried_weight_lb,
    }
}

pub(super) fn scene_trigger_runtime(scene: &Scene) -> BTreeMap<String, SceneTriggerRuntime> {
    scene
        .triggers
        .iter()
        .enumerate()
        .map(|(index, trigger)| {
            (
                EncounterState::trigger_key(index, trigger),
                SceneTriggerRuntime {
                    fired: false,
                    enabled: trigger.enabled,
                },
            )
        })
        .collect()
}

pub(super) fn zone_list(scene: &Scene, grid: Option<&GridMap>) -> String {
    let mut zones: Vec<String> = scene.zones.iter().map(|zone| zone.id.clone()).collect();
    if let Some(grid) = grid {
        for zone in grid.zone_ids() {
            if !zones.contains(&zone) {
                zones.push(zone);
            }
        }
    }
    zones.join(", ")
}

/// Condition ids active on a creature, including recursively implied ones.
pub fn active_condition_ids(content: &ContentRegistry, combatant: &CombatantState) -> Vec<String> {
    if combatant.conditions.is_empty() {
        return Vec::new();
    }
    let mut ids: Vec<String> = Vec::new();
    let mut stack: Vec<String> = combatant
        .conditions
        .iter()
        .map(|condition| condition.condition.clone())
        .collect();
    while let Some(id) = stack.pop() {
        if ids
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&id))
        {
            continue;
        }
        if let Some(def) = content.conditions.get(&id) {
            stack.extend(def.implies.iter().cloned());
        }
        ids.push(id);
    }
    ids
}

/// Resolves a `--state` argument.
///
/// `None` maps to [`DEFAULT_STATE_FILE`]. A value containing a path separator
/// is literal. A bare name is placed in the manifest `state_dir` when one is
/// known, otherwise in the current directory; `.state.json` is appended unless
/// already present.
pub fn resolve_state_path(requested: Option<&Path>, state_dir: Option<&Path>) -> PathBuf {
    let Some(requested) = requested else {
        return PathBuf::from(DEFAULT_STATE_FILE);
    };
    let text = requested.to_string_lossy();
    if text.is_empty() {
        return PathBuf::from(DEFAULT_STATE_FILE);
    }
    if text.contains('/') || text.contains('\\') {
        return requested.to_path_buf();
    }
    let mut file = text.into_owned();
    if !file.ends_with(STATE_SUFFIX) {
        file.push_str(STATE_SUFFIX);
    }
    match state_dir {
        Some(dir) => dir.join(file),
        None => PathBuf::from(format!("./{file}")),
    }
}

/// Governing ability of a standard 5e skill (core rules), used when a creature
/// has no explicit bonus for that skill.
pub(crate) fn skill_ability(skill: &str) -> Option<AbilityName> {
    let key = skill.to_ascii_lowercase().replace([' ', '-'], "_");
    let text = match key.as_str() {
        "athletics" => "str",
        "acrobatics" | "sleight_of_hand" | "stealth" => "dex",
        "arcana" | "history" | "investigation" | "nature" | "religion" => "int",
        "animal_handling" | "insight" | "medicine" | "perception" | "survival" => "wis",
        "deception" | "intimidation" | "performance" | "persuasion" => "cha",
        _ => return None,
    };
    ability_from_text(text)
}
