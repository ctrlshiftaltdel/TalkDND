//! `EncounterState` construction, combatant/zone queries, turn lifecycle, and JSON persistence.

use super::combatant::name_matches;
use super::placement::*;
use super::{
    active_duration, static_modifier_sources, ActiveCondition, AddSpec, CombatantState,
    EncounterOptions, EncounterState, LairRuntimeState, LookupError, MoraleRuntimeState, NameIndex,
    NewEncounter, SceneTriggerRuntime, STATE_SCHEMA_VERSION,
};
use anyhow::{anyhow, bail, Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use crate::content::schema::{ConditionDef, LairActionsSpec, Rules, SceneMode, SceneTrigger, Side};
use crate::content::ContentRegistry;
use crate::dice::{D20Roll, DiceRng, RollMode};
use crate::space::{GridMap, GridSpace, Space, SpaceCache, SpaceView, ZoneGraph};

impl EncounterState {
    /// Builds a state from an encounter id in `content`.
    pub fn from_encounter(content: ContentRegistry, options: &NewEncounter) -> Result<Self> {
        Self::from_encounter_shared(Arc::new(content), options)
    }

    /// Builds a state from an encounter using content shared with a simulation
    /// template. Clones of the state then only clone the `Arc`.
    pub fn from_encounter_shared(
        content: Arc<ContentRegistry>,
        options: &NewEncounter,
    ) -> Result<Self> {
        let encounter = content
            .encounters
            .get(&options.encounter)
            .cloned()
            .ok_or_else(|| anyhow!("unknown encounter `{}`", options.encounter))?;
        let scene = content
            .scenes
            .get(&encounter.scene)
            .cloned()
            .ok_or_else(|| {
                anyhow!(
                    "encounter `{}` references unknown scene `{}`",
                    encounter.id,
                    encounter.scene
                )
            })?;
        let grid = if scene.mode == SceneMode::Grid {
            Some(
                GridMap::parse(&scene)
                    .ok_or_else(|| anyhow!("scene `{}` has no usable grid", scene.id))?,
            )
        } else {
            None
        };
        let mut placement = Placement {
            mode: scene.mode,
            grid,
            occupied: BTreeSet::new(),
        };
        let party_zone = options
            .party_zone
            .clone()
            .or_else(|| encounter.party_zone.clone())
            .or_else(|| scene.zones.first().map(|zone| zone.id.clone()))
            .or_else(|| {
                placement
                    .grid
                    .as_ref()
                    .and_then(|grid| grid.zone_ids().into_iter().next())
            })
            .unwrap_or_default();
        if !placement.known_zone(&scene, &party_zone) {
            bail!(
                "unknown party zone `{party_zone}` (known zones: {})",
                zone_list(&scene, placement.grid.as_ref())
            );
        }

        let mut placement_log = Vec::new();
        let mut combatants = Vec::new();
        for member in &encounter.members {
            if member.count() == 0 {
                bail!("encounter member `{}` has count 0", member.creature);
            }
            let creature = content
                .resolve_creature(&member.creature)
                .with_context(|| format!("encounter member `{}`", member.creature))?;
            let request = member_request(scene.mode, member.pos, member.zone.clone(), &party_zone);
            if !placement.request_known(&scene, &request) {
                bail!(
                    "encounter member `{}` uses unknown zone `{}` (known zones: {})",
                    creature.display_name(),
                    request.describe(),
                    zone_list(&scene, placement.grid.as_ref())
                );
            }
            let side = member.side.clone().unwrap_or_else(|| creature.side());
            let dormant = member
                .dormant
                .unwrap_or_else(|| creature.dormant.unwrap_or(false));
            let ai = member.ai.clone().or_else(|| creature.ai.clone());
            let base_name = member
                .name
                .clone()
                .unwrap_or_else(|| creature.display_name().to_string());
            append_instances(
                &mut combatants,
                &mut placement,
                &scene,
                creature,
                &base_name,
                member.count(),
                &request,
                side,
                dormant,
                ai,
                options.in_lair,
                &mut placement_log,
                "encounter member",
            )?;
        }

        let mut party_creatures = Vec::new();
        for id in &options.party {
            let creature = content
                .resolve_creature(id)
                .with_context(|| format!("party member `{id}`"))?;
            party_creatures.push(creature);
        }
        let party_request = PlaceRequest::Zone(party_zone.clone());
        for creature in party_creatures {
            let base_name = creature.display_name().to_string();
            let ai = creature.ai.clone();
            append_instances(
                &mut combatants,
                &mut placement,
                &scene,
                creature,
                &base_name,
                1,
                &party_request,
                Side::new("party"),
                false,
                ai,
                options.in_lair,
                &mut placement_log,
                "party member",
            )?;
        }

        for add in &options.adds {
            let creature = content
                .resolve_creature(&add.creature)
                .with_context(|| format!("--add `{}`", add.creature))?;
            let zone = add.zone.clone().unwrap_or_else(|| party_zone.clone());
            let request = PlaceRequest::Zone(zone);
            if !placement.request_known(&scene, &request) {
                bail!(
                    "--add `{}` uses unknown zone `{}` (known zones: {})",
                    add.creature,
                    request.describe(),
                    zone_list(&scene, placement.grid.as_ref())
                );
            }
            let base_name = creature.display_name().to_string();
            let side = creature.side();
            let dormant = creature.dormant.unwrap_or(false);
            let ai = creature.ai.clone();
            append_instances(
                &mut combatants,
                &mut placement,
                &scene,
                creature,
                &base_name,
                add.count,
                &request,
                side,
                dormant,
                ai,
                options.in_lair,
                &mut placement_log,
                "--add",
            )?;
        }

        if combatants.is_empty() {
            bail!("encounter `{}` has no combatants", encounter.id);
        }
        uniquify_names(&mut combatants);

        let space_cache = Arc::new(SpaceCache::build(Some(&scene)));
        let name_index = Arc::new(NameIndex::build(&combatants));
        let static_modifier_sources = Arc::new(static_modifier_sources(&content, &combatants));
        let scene = Arc::new(scene);
        let lair_spec = encounter
            .lair_actions
            .clone()
            .or_else(|| scene.lair_actions.clone());
        let lair = lair_spec.map(|spec| LairRuntimeState {
            spec: Some(spec),
            last_action_id: None,
            triggered_round: None,
            pending_round: None,
            noticed_round: None,
        });
        let mut state = Self {
            schema_version: STATE_SCHEMA_VERSION,
            content,
            scene: Some(scene.clone()),
            encounter_name: Some(
                encounter
                    .name
                    .clone()
                    .unwrap_or_else(|| encounter.id.clone()),
            ),
            party_zone: Some(party_zone),
            combatants,
            initiative: Vec::new(),
            turn: 0,
            round: 0,
            log: placement_log,
            concentration: BTreeMap::new(),
            triggers: scene_trigger_runtime(&scene),
            outcome: None,
            party_state: None,
            spatial: None,
            extra: BTreeMap::new(),
            space_cache,
            name_index,
            static_modifier_sources,
            nonlethal_active: false,
            nonlethal_request: false,
            teleport_destination: None,
            no_legendary_resist_request: false,
            use_legendary_resist_request: false,
            ready_in_progress: false,
            pending_command: None,
            casting: None,
            registration: None,
            zones: Vec::new(),
            in_lair: options.in_lair,
            turn_token: 0,
            lair,
            encounter_options: EncounterOptions::default(),
            morale: MoraleRuntimeState::default(),
            removed_combatants: Vec::new(),
            reaction_replay: None,
        };
        state.refresh_initial_conditions()?;
        state.log.push(format!(
            "Created {} with {} combatants",
            state.encounter_name.as_deref().unwrap_or("encounter"),
            state.combatants.len()
        ));
        Ok(state)
    }

    /// Applies each creature's initial condition ids (after content is known).
    fn refresh_initial_conditions(&mut self) -> Result<()> {
        for index in 0..self.combatants.len() {
            self.apply_initial_conditions(index)?;
        }
        Ok(())
    }

    /// Applies one combatant's creature-defined initial conditions. Used when
    /// building an encounter and when adding a combatant to a live fight.
    fn apply_initial_conditions(&mut self, index: usize) -> Result<()> {
        let ids = self.combatants[index]
            .creature
            .conditions
            .clone()
            .unwrap_or_default();
        for id in ids {
            if self.combatants[index].is_immune_to_condition(&id) {
                continue;
            }
            let duration = self
                .content
                .conditions
                .get(&id)
                .and_then(|condition| condition.duration_default.clone());
            let name = self.combatants[index].name.clone();
            let round = self.round;
            self.combatants[index].conditions.push(ActiveCondition {
                condition: id,
                source: None,
                linked: None,
                duration: duration.map(|duration| active_duration(&duration, &name, round)),
                save_ends: None,
                ends_on: Vec::new(),
                created_by: None,
                cast_level: None,
                concentration: false,
                applied_round: round,
                charges: None,
                notes: None,
            });
        }
        Ok(())
    }

    /// Adds new combatants to an encounter that already exists (`add`).
    ///
    /// Existing combatants are never touched: their HP, resources, conditions,
    /// action counters, positions, initiative and the log lines so far stay
    /// exactly as they are. New combatants join awake and, once initiative has
    /// been rolled, enter the order by total (rolled per combatant, or the
    /// explicit `initiative` value). A combatant inserted at or before the
    /// current turn position does not act in the running round; it first acts
    /// when the order wraps around. With no initiative order yet the
    /// combatants are only added; `init` rolls for everyone later. Adding to
    /// an ended encounter (`outcome` set) is refused.
    ///
    /// Returns the indices of the new combatants.
    pub fn add_combatants(
        &mut self,
        adds: &[AddSpec],
        side: Option<&str>,
        initiative: Option<i32>,
        rng: &mut dyn DiceRng,
        log: &mut Vec<String>,
    ) -> Result<Vec<usize>> {
        if initiative.is_some() && self.initiative.is_empty() {
            bail!(
                "--initiative needs an initiative order; run `init` first (it rolls for every combatant, added ones included)"
            );
        }
        if let Some(outcome) = &self.outcome {
            bail!("the encounter has ended ({outcome}); adding combatants needs a new encounter");
        }
        let scene = self
            .scene
            .as_ref()
            .ok_or_else(|| anyhow!("state has no scene; cannot place new combatants"))?
            .clone();
        let mut placement = Placement {
            mode: scene.mode,
            grid: if scene.mode == SceneMode::Grid {
                Some(
                    GridMap::parse(&scene)
                        .ok_or_else(|| anyhow!("scene `{}` has no usable grid", scene.id))?,
                )
            } else {
                None
            },
            occupied: self
                .combatants
                .iter()
                .filter_map(|combatant| combatant.cell().map(|[x, y]| (x, y)))
                .collect(),
        };
        let side = match side {
            Some(text) => {
                let text = text.trim().to_ascii_lowercase();
                if text.is_empty()
                    || !text.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_'
                    })
                {
                    bail!("invalid side `{text}`: use one word like `party` or `enemy`");
                }
                Some(Side::new(text))
            }
            None => None,
        };

        let running = !self.initiative.is_empty();
        let mut new_indices = Vec::new();
        for add in adds {
            let creature = self
                .content
                .resolve_creature(&add.creature)
                .with_context(|| format!("add `{}`", add.creature))?;
            let creature_id = creature.id.clone();
            let zone = add
                .zone
                .clone()
                .unwrap_or_else(|| self.party_zone.clone().unwrap_or_default());
            let request = PlaceRequest::Zone(zone);
            if !placement.request_known(&scene, &request) {
                bail!(
                    "add `{}` uses unknown zone `{}` (known zones: {})",
                    add.creature,
                    request.describe(),
                    zone_list(&scene, placement.grid.as_ref())
                );
            }
            let base_name = creature.display_name().to_string();
            let side = side.clone().unwrap_or_else(|| creature.side());
            let ai = creature.ai.clone();
            let before = self.combatants.len();
            append_instances(
                &mut self.combatants,
                &mut placement,
                &scene,
                creature,
                &base_name,
                add.count,
                &request,
                side,
                false,
                ai,
                self.in_lair,
                log,
                "add",
            )?;
            for index in before..self.combatants.len() {
                self.apply_initial_conditions(index)?;
                log.push(format!(
                    "Added {} ({} {}) at {}",
                    self.combatants[index].name,
                    self.combatants[index].side.as_str(),
                    creature_id,
                    self.combatants[index].zone
                ));
                new_indices.push(index);
            }
        }

        if running {
            for &index in &new_indices {
                let (total, line) = match initiative {
                    Some(total) => (
                        total,
                        format!("Initiative {}: {total} (set)", self.combatants[index].name),
                    ),
                    None => {
                        let roll = D20Roll::roll(
                            self.combatants[index].creature.init_bonus(),
                            RollMode::Normal,
                            rng,
                        );
                        (
                            roll.total,
                            format!(
                                "Initiative {}: {} (rolled)",
                                self.combatants[index].name,
                                roll.text()
                            ),
                        )
                    }
                };
                self.combatants[index].initiative_total = Some(total);
                log.push(line);
                if self.insert_into_initiative(index) {
                    log.push(format!(
                        "{} joins before the current turn: no action in round {}",
                        self.combatants[index].name, self.round
                    ));
                }
            }
        }
        self.rebuild_caches();
        Ok(new_indices)
    }

    /// Inserts a combatant into the live initiative order, mirroring the
    /// engine's `activate` semantics: higher totals first, ties after the
    /// combatants already in the order. Returns whether the combatant was
    /// inserted at or before the current turn position and therefore waits
    /// until the order wraps around before its first turn.
    fn insert_into_initiative(&mut self, index: usize) -> bool {
        if self.initiative.is_empty() {
            self.initiative.push(index);
            return false;
        }
        let total = self.combatants[index].initiative_total.unwrap_or(0);
        let position = self
            .initiative
            .iter()
            .position(|candidate| {
                let other = self.combatants[*candidate].initiative_total.unwrap_or(0);
                total > other
            })
            .unwrap_or(self.initiative.len());
        self.initiative.insert(position, index);
        let waits = position <= self.turn;
        if waits {
            self.turn = self.turn.saturating_add(1);
        }
        if self.turn >= self.initiative.len() {
            self.turn = self.initiative.len().saturating_sub(1);
        }
        waits
    }

    pub fn space(&self) -> Option<SpaceView<'_>> {
        let scene = self.scene.as_ref()?;
        if let Some(view) = self.space_cache.view(scene) {
            return Some(view);
        }
        // A state deserialized outside `load` has no cache; build a temporary
        // one so correctness never depends on the cache being present.
        match scene.mode {
            SceneMode::Zones => Some(SpaceView::Zones(ZoneGraph::new(scene))),
            SceneMode::Grid => GridSpace::new(scene).map(SpaceView::Grid),
        }
    }

    /// Rebuilds the derived spatial and name indices from the current state.
    pub fn rebuild_caches(&mut self) {
        self.space_cache = Arc::new(SpaceCache::build(self.scene.as_deref()));
        self.name_index = Arc::new(NameIndex::build(&self.combatants));
        self.static_modifier_sources =
            Arc::new(static_modifier_sources(&self.content, &self.combatants));
    }

    /// Whether a combatant has passive modifiers that can affect any check.
    /// Conditions are dynamic and checked by the caller.
    pub fn has_static_modifier_sources(&self, index: usize) -> bool {
        self.static_modifier_sources
            .get(index)
            .copied()
            .unwrap_or_else(|| self.combatants[index].has_static_modifier_sources(&self.content))
    }

    /// Refreshes only the name index (combatants added or renamed).
    pub fn refresh_name_index(&mut self) {
        self.name_index = Arc::new(NameIndex::build(&self.combatants));
    }

    pub fn rules(&self) -> &Rules {
        &self.content.rules
    }

    /// Effective Lair Actions spec for this encounter (encounter override if
    /// present in `self.lair`, otherwise falling back to `Scene::lair_actions`).
    pub fn effective_lair_actions(&self) -> Option<&LairActionsSpec> {
        self.lair
            .as_ref()
            .and_then(|lair| lair.spec.as_ref())
            .or_else(|| {
                self.scene
                    .as_deref()
                    .and_then(|scene| scene.lair_actions.as_ref())
            })
    }

    pub fn condition_def(&self, id: &str) -> Option<&ConditionDef> {
        self.content.conditions.get(id)
    }

    pub fn find_index(&self, query: &str) -> Result<usize, LookupError> {
        let needle = query.trim();
        if needle.is_empty() {
            return Err(LookupError::NotFound {
                query: query.to_string(),
            });
        }
        let indexed = self.name_index.names.len() == self.combatants.len();
        let matches = |prefix: bool| -> Vec<usize> {
            if indexed {
                (0..self.combatants.len())
                    .filter(|index| name_matches(&self.name_index.names[*index], needle, prefix))
                    .collect()
            } else {
                self.combatants
                    .iter()
                    .enumerate()
                    .filter(|(_, combatant)| {
                        name_matches(&combatant.name.to_lowercase(), needle, prefix)
                    })
                    .map(|(index, _)| index)
                    .collect()
            }
        };
        let exact = matches(false);
        match exact.as_slice() {
            [index] => return Ok(*index),
            [] => {}
            _ => return Err(self.ambiguous(query, &exact)),
        }

        let prefix = matches(true);
        match prefix.as_slice() {
            [index] => Ok(*index),
            [] => Err(LookupError::NotFound {
                query: query.to_string(),
            }),
            _ => Err(self.ambiguous(query, &prefix)),
        }
    }

    pub fn get(&self, query: &str) -> Result<&CombatantState, LookupError> {
        let index = self.find_index(query)?;
        Ok(&self.combatants[index])
    }

    pub fn get_mut(&mut self, query: &str) -> Result<&mut CombatantState, LookupError> {
        let index = self.find_index(query)?;
        Ok(&mut self.combatants[index])
    }

    /// All instances matching an instance name, creature id, or tag. Used by
    /// `activate`.
    pub fn find_activatable(&self, query: &str) -> Vec<usize> {
        let needle = query.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        self.combatants
            .iter()
            .enumerate()
            .filter(|(_, combatant)| {
                combatant.name.eq_ignore_ascii_case(&needle)
                    || combatant.name.to_ascii_lowercase().starts_with(&needle)
                    || combatant.creature.id.eq_ignore_ascii_case(&needle)
                    || combatant
                        .creature
                        .id
                        .to_ascii_lowercase()
                        .starts_with(&needle)
                    || combatant.tags().iter().any(|tag| {
                        tag.eq_ignore_ascii_case(&needle)
                            || tag.to_ascii_lowercase().starts_with(&needle)
                    })
            })
            .map(|(index, _)| index)
            .collect()
    }

    fn ambiguous(&self, query: &str, indices: &[usize]) -> LookupError {
        let mut candidates: Vec<String> = indices
            .iter()
            .map(|&index| self.combatants[index].name.clone())
            .collect();
        candidates.dedup();
        LookupError::Ambiguous {
            query: query.to_string(),
            candidates,
        }
    }

    pub fn current_index(&self) -> Option<usize> {
        self.initiative.get(self.turn).copied()
    }

    pub fn current(&self) -> Option<&CombatantState> {
        self.current_index()
            .and_then(|index| self.combatants.get(index))
    }

    pub fn current_mut(&mut self) -> Option<&mut CombatantState> {
        let index = self.current_index()?;
        self.combatants.get_mut(index)
    }

    /// Resolves the scene trigger key used in [`Self::triggers`].
    pub fn trigger_key(index: usize, trigger: &SceneTrigger) -> String {
        trigger
            .id
            .clone()
            .unwrap_or_else(|| format!("trigger-{index}"))
    }

    pub fn trigger_enabled(&self, key: &str) -> bool {
        self.triggers
            .get(key)
            .map(|state| state.enabled)
            .unwrap_or(true)
    }

    pub fn set_trigger_enabled(&mut self, key: &str, enabled: bool) {
        if let Some(scene) = &mut self.scene {
            let scene = Arc::make_mut(scene);
            for (index, trigger) in scene.triggers.iter_mut().enumerate() {
                if Self::trigger_key(index, trigger) == key {
                    trigger.enabled = enabled;
                }
            }
        }
        let entry = self
            .triggers
            .entry(key.to_string())
            .or_insert(SceneTriggerRuntime {
                fired: false,
                enabled: true,
            });
        entry.enabled = enabled;
    }

    pub fn set_trigger_fired(&mut self, key: &str) {
        let entry = self
            .triggers
            .entry(key.to_string())
            .or_insert(SceneTriggerRuntime {
                fired: false,
                enabled: true,
            });
        entry.fired = true;
    }

    /// Update every linked rider after moving the mount.
    pub(crate) fn sync_riders(&mut self, mount: usize) {
        for rider in 0..self.combatants.len() {
            if self.combatants[rider].mount.as_ref().is_some_and(|link| {
                link.mount_name
                    .eq_ignore_ascii_case(&self.combatants[mount].name)
            }) {
                self.follow_mount(rider, mount);
            }
        }
    }

    // Share the location and flight state, never the other creature's size,
    // facing, movement budget or personal fall history. Preserve implicit
    // positions on legacy grids so mounting alone doesn't enable 3D rules.
    fn follow_mount(&mut self, rider: usize, mount: usize) {
        let source = &self.combatants[mount];
        let zone = source.zone.clone();
        let pos = source.pos.clone();
        // An implicit cell may be on a raised floor. Only materialize it
        // if the rider already has an explicit pose to preserve.
        let pose = source.pose.or_else(|| {
            self.combatants[rider].pose?;
            let mut pose = source.spatial_pose()?;
            pose.cell.z = self
                .space()?
                .elevation(&source.position())
                .saturating_add(source.vertical_state().altitude_ft);
            Some(pose)
        });
        let vertical = source.vertical;
        let target = &mut self.combatants[rider];
        target.zone = zone;
        target.pos = pos;
        let footprint = target.spatial_footprint();
        let facing = target.pose.and_then(|p| p.facing);
        target.pose = pose.map(|p| crate::space::SpatialPose {
            cell: p.cell,
            footprint,
            facing,
        });
        let fall_distance_ft = target.vertical_state().fall_distance_ft;
        target.vertical =
            (vertical.is_some() || fall_distance_ft != 0).then(|| crate::space::VerticalState {
                fall_distance_ft,
                ..vertical.unwrap_or_default()
            });
    }

    /// Paths in state files are not implicitly relative to the campaign.
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let text = fs::read_to_string(path)
            .with_context(|| format!("failed to read state file {}", path.display()))?;
        let mut state: Self = serde_json::from_str(&text)
            .with_context(|| format!("failed to parse state file {}", path.display()))?;
        let expected_schema = state.expected_schema_version();
        if state.schema_version != expected_schema {
            bail!(
                "state file {} uses schema version {}. This combat-sim supports version {} for this encounter status",
                path.display(),
                state.schema_version,
                expected_schema
            );
        }
        state
            .validate_spatial()
            .with_context(|| format!("invalid spatial data in state file {}", path.display()))?;
        if let Some(registration) = &state.registration {
            registration.validate()?;
            if registration.is_closed() && state.awaiting_reaction() {
                bail!("a closed encounter still contains a pending reaction");
            }
        }
        state.rebuild_caches();
        // Older files only synchronized the horizontal coordinates.
        for rider in 0..state.combatants.len() {
            if let Some(link) = &state.combatants[rider].mount {
                if let Some(mount) = state
                    .combatants
                    .iter()
                    .position(|c| c.name.eq_ignore_ascii_case(&link.mount_name))
                {
                    state.follow_mount(rider, mount);
                }
            }
        }
        Ok(state)
    }

    fn expected_schema_version(&self) -> u32 {
        let content = match (self.casting.is_some(), self.pending_command.is_some()) {
            (false, false) => STATE_SCHEMA_VERSION,
            (false, true) => crate::reactions::PENDING_SCHEMA_VERSION,
            (true, false) => 3,
            (true, true) => 4,
        };
        content + 4 * u32::from(self.registration.is_some())
    }

    pub(crate) fn refresh_schema_version(&mut self) {
        self.schema_version = self.expected_schema_version();
    }

    pub fn awaiting_reaction(&self) -> bool {
        self.pending_command.is_some()
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).with_context(|| {
                    format!("failed to create state directory {}", parent.display())
                })?;
            }
        }
        let json =
            serde_json::to_string_pretty(self).context("failed to serialize encounter state")?;
        // A save-owned state file (Saves/<slot>/combat/*.state.json) is part
        // of the integrity manifest: refresh the baseline after a successful
        // write so the tool's own writes are never reported as hand edits.
        // Scratch states outside a save are not tracked, and a failed write
        // must not advance the baseline.
        // The integrity lock only serializes that manifest update. It is not
        // content protection: encounter bytes are written first. On a
        // protocol-enabled save, content writes are constrained by the SAVE
        // lock held by the calling CLI, not by this lock.
        let save = crate::integrity::save_of_combat_file(path);
        let before = save.as_deref().map(crate::integrity::snapshot);
        crate::fsutil::atomic_write(path, json.as_bytes())
            .with_context(|| format!("failed to write state file {}", path.display()))?;
        if let (Some(save), Some(before)) = (save, before) {
            crate::integrity::after_write(&save, &before)?;
        }
        Ok(())
    }
}
