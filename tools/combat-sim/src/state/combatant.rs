//! Combatant runtime state, resources, active conditions, death saves, and encounter-add specs.

use super::placement::skill_ability;
use super::{is_zero_i32, is_zero_u32, ReadyState};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use crate::content::schema::{
    AbilityName, AiAssignment, Creature, CreatureKind, DurationUntil, EndsOn,
    LegendaryResistancePolicy, ResourceDef, SaveEndsAt, Side, Speed,
};
use crate::content::{ContentRegistry, ResolvedAbility};
use crate::space::{Footprint, Position, SpatialPose, VerticalState};

/// A combatant: the resolved creature plus mutable runtime state.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CombatantState {
    /// Resolved creature data, embedded so the state file is self-contained.
    pub creature: Arc<Creature>,
    /// Instance name, unique within the encounter.
    pub name: String,
    pub side: Side,
    pub max_hp: i32,
    /// Cumulative reduction to HP maximum (e.g. Harm). Additive: omitted when 0.
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub max_hp_reduction: i32,
    pub hp: i32,
    #[serde(default)]
    pub temp_hp: i32,
    pub zone: String,
    /// Exact position. `None` in older state files means the display zone alone.
    #[serde(default)]
    pub pos: Option<Position>,
    /// Explicit 3D pose. `None` means the legacy `pos` representation applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose: Option<SpatialPose>,
    /// Flight/altitude state. `None` means grounded at 0 ft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical: Option<VerticalState>,
    /// Footprint override for legacy positions. `None` derives from size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footprint: Option<Footprint>,
    #[serde(default)]
    pub conditions: Vec<ActiveCondition>,
    /// Exhaustion level 1-6. Zero means none. Additive: old states omit it
    /// and load with no exhaustion.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub exhaustion_level: u32,
    #[serde(default)]
    pub resources: BTreeMap<String, ResourceState>,
    #[serde(default)]
    pub death_saves: DeathSaves,
    #[serde(default)]
    pub action_used: bool,
    #[serde(default)]
    pub bonus_action_used: bool,
    /// Round in which the reaction was spent. Cleared at the start of this
    /// combatant's next turn, regardless of the current round number.
    #[serde(default)]
    pub reaction_round: Option<u32>,
    #[serde(default)]
    pub speed_left: i32,
    /// Once-per-turn/round keys mapped to the round in which they were used.
    #[serde(default)]
    pub once_used: BTreeMap<String, u32>,
    #[serde(default)]
    pub ai: Option<AiAssignment>,
    #[serde(default)]
    pub initiative_total: Option<i32>,
    #[serde(default)]
    pub dormant: bool,
    /// Whether an AI opening ability has already been considered on turn one.
    #[serde(default)]
    pub opening_used: bool,
    /// Dead flag used for creatures without a configured dead condition.
    #[serde(default)]
    pub dead: bool,
    /// Knocked out by a non-lethal melee blow (2024 "Knocking Out a Creature"):
    /// Unconscious and stable instead of dying/dead.
    #[serde(default)]
    pub knocked_out: bool,
    /// Structured Ready action. Additive: old states omit it and load with no
    /// ready, and the field is skipped when empty so old files stay stable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<ReadyState>,
    /// Turn token of the most recent turn after which this combatant used a
    /// Legendary Action. Additive: omitted in legacy states.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legendary_after_turn_token: Option<u64>,
    /// Extra actions granted for the current turn (e.g. Action Surge). Additive.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub extra_actions: u32,
    /// Ability tags excluded when spending an extra action (e.g. 2024 `magic`/`spell`). Additive.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_action_exclude_tags: Vec<String>,
    /// Extra unarmed strikes granted for the current turn (e.g. Flurry of Blows). Additive.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub extra_unarmed_strikes: u32,
    /// Consumable bonus dice currently held by this combatant (e.g. Bardic Inspiration). Additive.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bonus_dice: Vec<BonusDieState>,
    /// Active shapechange overlay (Wild Shape / Polymorph). Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<FormOverlay>,
    /// Summoner combatant name if this combatant was conjured. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summoner_id: Option<String>,
    /// Concentration ability id on the summoner that sustains this summon. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_concentration: Option<String>,
    /// Remaining rounds before a timed summon expires. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summon_remaining_rounds: Option<u32>,
    /// Mounted state linking rider to mount. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount: Option<MountLink>,
    /// Dynamic light source carried by this combatant. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_source: Option<AttachedLight>,
    /// Whether this combatant already used its free weapon draw/stow for the current attack/turn. Additive.
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub weapon_swapped: bool,
    /// Currently drawn weapon attack id. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_weapon: Option<String>,
    /// Optional carried weight in pounds (used only when `encounter_options.encumbrance` is enabled). Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_weight_lb: Option<f64>,
}

/// Shapechange mode for [`FormOverlay`].
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FormMode {
    WildShape,
    Polymorph,
}

/// Persisted base-form snapshot while a combatant is transformed.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct FormOverlay {
    pub mode: FormMode,
    pub form_id: String,
    pub edition: String,
    pub base_creature: Arc<Creature>,
    pub base_hp: i32,
    pub base_max_hp: i32,
    /// True when 2024 rules keep base HP and track form resilience via temp HP.
    #[serde(default)]
    pub keep_base_hp: bool,
}

/// Mounted link between a rider and a mount combatant.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct MountLink {
    pub mount_name: String,
    /// Controlled mounts share initiative and are restricted to Dash/Disengage/Dodge.
    pub controlled: bool,
}

/// Dynamic light source carried by a combatant (updates `can_see` as the carrier moves).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct AttachedLight {
    pub label: String,
    pub bright_ft: i32,
    pub dim_ft: i32,
}

/// A consumable bonus die granted by a feature (e.g. Bardic Inspiration).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct BonusDieState {
    pub id: String,
    pub die: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default)]
    pub remaining_rounds: u32,
}

impl CombatantState {
    pub fn display_name(&self) -> &str {
        &self.name
    }

    /// Exact position, falling back to the display zone for older state files.
    pub fn position(&self) -> Position {
        self.pos.clone().unwrap_or_else(|| Position::Zone {
            zone: self.zone.clone(),
        })
    }

    /// Borrowed position for hot spatial lookups. Only legacy state files
    /// without `pos` need to build a temporary zone position.
    pub fn position_ref(&self) -> Cow<'_, Position> {
        match &self.pos {
            Some(position) => Cow::Borrowed(position),
            None => Cow::Owned(Position::Zone {
                zone: self.zone.clone(),
            }),
        }
    }

    pub fn cell(&self) -> Option<[i32; 2]> {
        match &self.pos {
            Some(Position::Cell { x, y }) => Some([*x, *y]),
            _ => None,
        }
    }

    /// Explicit pose when present; otherwise derives a ground pose from a
    /// legacy 2D cell. Old zones return `None` and keep using zone queries.
    pub fn spatial_pose(&self) -> Option<SpatialPose> {
        if let Some(pose) = self.pose {
            return Some(pose);
        }
        let mut pose = SpatialPose::from_position(&self.position(), self.creature.size())?;
        if let Some(vertical) = self.vertical {
            pose.cell.z = vertical.altitude_ft;
        }
        if let Some(footprint) = self.footprint {
            pose.footprint = footprint;
        }
        Some(pose)
    }

    /// Stored vertical state, defaulting to grounded at 0 ft.
    pub fn vertical_state(&self) -> VerticalState {
        self.vertical.unwrap_or_default()
    }

    /// Explicit or size-derived footprint.
    pub fn spatial_footprint(&self) -> Footprint {
        self.pose
            .map(|pose| pose.footprint)
            .or(self.footprint)
            .unwrap_or_else(|| Footprint::for_size(self.creature.size()))
    }

    pub fn set_cell(&mut self, x: i32, y: i32, zone: impl Into<String>) {
        self.pos = Some(Position::Cell { x, y });
        if let Some(pose) = &mut self.pose {
            pose.cell.x = x;
            pose.cell.y = y;
        }
        self.zone = zone.into();
    }

    pub fn set_zone(&mut self, zone: impl Into<String>) {
        let zone = zone.into();
        self.pos = Some(Position::Zone { zone: zone.clone() });
        self.zone = zone;
    }

    pub fn creature_id(&self) -> &str {
        &self.creature.id
    }

    pub fn tags(&self) -> &[String] {
        self.creature.tags.as_deref().unwrap_or(&[])
    }

    pub fn kind(&self) -> CreatureKind {
        self.creature.kind()
    }

    pub fn is_pc(&self) -> bool {
        self.kind() == CreatureKind::Pc
    }

    /// PCs and party-side companion NPCs fall unconscious and make death saves.
    pub fn makes_death_saves(&self) -> bool {
        self.is_pc() || (self.kind() == CreatureKind::Npc && self.side.as_str() == "party")
    }

    pub fn is_dead(&self) -> bool {
        self.dead || self.death_saves.dead
    }

    /// Configured Legendary Resistance trigger policy for this combatant.
    pub fn legendary_resistance_policy(&self) -> LegendaryResistancePolicy {
        self.creature
            .legendary_resistance
            .as_ref()
            .map(|spec| spec.auto_use)
            .unwrap_or_default()
    }

    /// A member counts as active when it is awake, alive and not dormant.
    pub fn is_active(&self) -> bool {
        !self.dormant && self.hp > 0 && !self.is_dead()
    }

    pub fn is_dying(&self) -> bool {
        self.makes_death_saves() && self.hp <= 0 && !self.is_dead() && !self.death_saves.stable
    }

    /// Effective size category after applying active `ConditionDef.size_delta`
    /// modifiers (e.g. Enlarge/Reduce), clamped to `Tiny..=Gargantuan`.
    pub fn effective_size(&self, content: &ContentRegistry) -> crate::content::schema::Size {
        use crate::content::schema::Size;
        const ORDER: [Size; 6] = [
            Size::Tiny,
            Size::Small,
            Size::Medium,
            Size::Large,
            Size::Huge,
            Size::Gargantuan,
        ];
        let base_idx = ORDER
            .iter()
            .position(|&s| s == self.creature.size())
            .unwrap_or(2) as i32;
        let delta: i32 = self
            .conditions
            .iter()
            .filter_map(|active| content.conditions.get(&active.condition))
            .map(|def| i32::from(def.movement.size_delta))
            .sum();
        let idx = (base_idx + delta).clamp(0, (ORDER.len() - 1) as i32) as usize;
        ORDER[idx]
    }

    pub fn has_condition(&self, content: &ContentRegistry, condition: &str) -> bool {
        // Exhaustion is stored as an additive level field so old states load
        // without a schema bump; the level is the source of truth even if the
        // display marker was lost.
        if self.exhaustion_level > 0 {
            let exhaustion = content.rules.exhaustion.as_ref();
            let id = exhaustion
                .map(|rules| rules.condition_id())
                .unwrap_or("exhaustion");
            if id.eq_ignore_ascii_case(condition) {
                return true;
            }
        }
        if self.conditions.is_empty() {
            return false;
        }
        let mut stack: Vec<&str> = self
            .conditions
            .iter()
            .map(|active| active.condition.as_str())
            .collect();
        let mut seen: Vec<&str> = Vec::with_capacity(stack.len());
        while let Some(id) = stack.pop() {
            if seen.iter().any(|known| known.eq_ignore_ascii_case(id)) {
                continue;
            }
            if id.eq_ignore_ascii_case(condition) {
                return true;
            }
            seen.push(id);
            if let Some(def) = content.conditions.get(id) {
                stack.extend(def.implies.iter().map(String::as_str));
            }
        }
        false
    }

    /// Whether a passive ability on the creature declares modifiers.
    pub fn has_static_modifier_sources(&self, content: &ContentRegistry) -> bool {
        use crate::content::schema::AbilityEntry;
        let actions = self.creature.actions.as_deref().unwrap_or(&[]);
        let features = self.creature.features.as_deref().unwrap_or(&[]);
        for entry in actions.iter().chain(features.iter()) {
            let ability = match entry {
                AbilityEntry::Inline(ability) => ability,
                AbilityEntry::Ref(reference) => {
                    let Some(ability) = content.abilities.get(&reference.reference) else {
                        continue;
                    };
                    ability
                }
            };
            if ability.activation == crate::content::schema::Activation::Passive
                && !ability.modifiers.is_empty()
            {
                return true;
            }
        }
        false
    }

    pub fn is_immune_to_condition(&self, condition: &str) -> bool {
        self.creature
            .condition_immunities
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .any(|immune| immune.eq_ignore_ascii_case(condition))
    }

    pub fn ability_modifier(&self, ability: AbilityName) -> i32 {
        self.creature.ability_modifier(ability)
    }

    /// Saving throw bonus: explicit save value when present, otherwise the
    /// ability modifier.
    pub fn save_bonus(&self, ability: AbilityName) -> i32 {
        self.creature
            .saves
            .as_ref()
            .and_then(|saves| saves.get(ability.as_str()))
            .copied()
            .unwrap_or_else(|| self.creature.ability_modifier(ability))
    }

    /// Skill bonus: explicit skill value when present, otherwise the plain
    /// ability modifier for an ability name.
    pub fn skill_bonus(&self, skill: &str) -> i32 {
        self.creature
            .skills
            .as_ref()
            .and_then(|skills| {
                skills
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(skill))
                    .map(|(_, bonus)| *bonus)
            })
            .unwrap_or_else(|| {
                ability_from_text(skill)
                    .or_else(|| skill_ability(skill))
                    .map(|ability| self.creature.ability_modifier(ability))
                    .unwrap_or(0)
            })
    }

    /// Base walking speed before condition modifiers.
    pub fn base_speed(&self) -> i32 {
        let Speed { walk, .. } = self.creature.speed();
        walk.max(0)
    }

    /// The round argument is retained for existing callers. Availability
    /// follows this combatant's turns rather than the global round.
    pub fn has_reaction(&self, _round: u32) -> bool {
        !self.is_dead() && self.reaction_round.is_none()
    }

    pub fn resource(&self, id: &str) -> Option<&ResourceState> {
        self.resources.get(id)
    }

    pub fn resource_mut(&mut self, id: &str) -> Option<&mut ResourceState> {
        self.resources.get_mut(id)
    }

    /// Resolves an owned ability reference (`actions` then `features`).
    pub fn find_owned_ability(
        &self,
        content: &ContentRegistry,
        query: &str,
    ) -> Result<ResolvedAbility> {
        find_creature_ability(&self.creature, content, query)
    }

    /// All owned abilities, resolved with their entry params.
    pub fn owned_abilities(&self, content: &ContentRegistry) -> Result<Vec<ResolvedAbility>> {
        let mut entries = Vec::new();
        if let Some(actions) = &self.creature.actions {
            entries.extend(actions.iter());
        }
        if let Some(features) = &self.creature.features {
            entries.extend(features.iter());
        }
        entries
            .into_iter()
            .map(|entry| content.resolve_ability(entry))
            .collect()
    }

    pub fn find_attack(&self, query: &str) -> Result<&crate::content::schema::Attack> {
        let needle = query.trim().to_ascii_lowercase();
        let attacks = self.creature.attacks.as_deref().unwrap_or(&[]);
        if let Some(attack) = attacks.iter().find(|attack| {
            attack.id.eq_ignore_ascii_case(&needle)
                || attack.display_name().eq_ignore_ascii_case(&needle)
        }) {
            return Ok(attack);
        }
        let matches: Vec<&crate::content::schema::Attack> = attacks
            .iter()
            .filter(|attack| {
                attack.id.to_ascii_lowercase().starts_with(&needle)
                    || attack
                        .display_name()
                        .to_ascii_lowercase()
                        .starts_with(&needle)
            })
            .collect();
        match matches.as_slice() {
            [attack] => Ok(attack),
            [] => bail!("creature `{}` has no attack matching `{query}`", self.name),
            _ => bail!(
                "attack `{query}` is ambiguous on `{}`; matches: {}",
                self.name,
                matches
                    .iter()
                    .map(|attack| attack.id.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

pub(super) fn name_matches(lower_name: &str, needle: &str, prefix: bool) -> bool {
    if needle.is_ascii() {
        if prefix {
            lower_name
                .as_bytes()
                .get(..needle.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(needle.as_bytes()))
        } else {
            lower_name.len() == needle.len() && lower_name.eq_ignore_ascii_case(needle)
        }
    } else {
        let needle = needle.to_lowercase();
        if prefix {
            lower_name.starts_with(&needle)
        } else {
            lower_name == needle
        }
    }
}

pub fn find_creature_ability(
    creature: &Creature,
    content: &ContentRegistry,
    query: &str,
) -> Result<ResolvedAbility> {
    let entries = creature
        .actions
        .iter()
        .flatten()
        .chain(creature.features.iter().flatten());
    let mut matches = Vec::new();
    for entry in entries {
        let resolved = content.resolve_ability(entry)?;
        if ability_matches(&resolved, query) {
            matches.push(resolved);
        }
    }
    match matches.len() {
        1 => Ok(matches.remove(0)),
        0 => bail!(
            "creature `{}` has no ability matching `{query}`",
            creature.display_name()
        ),
        _ => bail!(
            "ability `{query}` is ambiguous on `{}`; matches: {}",
            creature.display_name(),
            matches
                .iter()
                .map(|resolved| resolved.ability.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn ability_matches(resolved: &ResolvedAbility, query: &str) -> bool {
    let needle = query.trim().to_ascii_lowercase();
    let id = &resolved.ability.id;
    let name = resolved.ability.display_name();
    id.eq_ignore_ascii_case(&needle)
        || name.eq_ignore_ascii_case(&needle)
        || id.to_ascii_lowercase().starts_with(&needle)
        || name.to_ascii_lowercase().starts_with(&needle)
}

pub fn ability_from_text(text: &str) -> Option<AbilityName> {
    match text.trim().to_ascii_lowercase().as_str() {
        "str" | "strength" => Some(AbilityName::Str),
        "dex" | "dexterity" => Some(AbilityName::Dex),
        "con" | "constitution" => Some(AbilityName::Con),
        "int" | "intelligence" => Some(AbilityName::Int),
        "wis" | "wisdom" => Some(AbilityName::Wis),
        "cha" | "charisma" => Some(AbilityName::Cha),
        _ => None,
    }
}

/// A named resource pool.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ResourceState {
    pub current: i32,
    pub max: i32,
    pub recharge: crate::content::schema::Recharge,
    #[serde(default)]
    pub short_rest_regain: Option<i32>,
}

impl ResourceState {
    pub fn from_def(def: &ResourceDef) -> Self {
        Self {
            current: def.max,
            max: def.max,
            recharge: def.recharge.clone(),
            short_rest_regain: def.short_rest_regain,
        }
    }

    pub fn is_full(&self) -> bool {
        self.current >= self.max
    }

    pub fn restore(&mut self, amount: i32) {
        self.current = (self.current + amount.max(0)).min(self.max);
    }

    pub(crate) fn restore_after_long_rest(&mut self, id: &str, edition: &str) {
        if id == "hit-dice" && edition != "2024" {
            self.restore((self.max / 2).max(1));
        } else {
            self.current = self.max;
        }
    }
}

/// Why a condition is currently active.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ActiveCondition {
    pub condition: String,
    #[serde(default)]
    pub source: Option<String>,
    /// Creature this instance is linked to (for `linked_*` predicates).
    #[serde(default)]
    pub linked: Option<String>,
    #[serde(default)]
    pub duration: Option<ActiveDuration>,
    #[serde(default)]
    pub save_ends: Option<ActiveSaveEnds>,
    #[serde(default)]
    pub ends_on: Vec<EndsOn>,
    /// Ability/attack id that created this instance.
    #[serde(default)]
    pub created_by: Option<String>,
    /// Effective spell slot level paid for this instance. Additive: absent for
    /// legacy states, cantrips, and non-spell abilities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cast_level: Option<u32>,
    #[serde(default)]
    pub concentration: bool,
    #[serde(default)]
    pub applied_round: u32,
    /// Optional remaining charges/duplicates on this condition instance (e.g. Mirror Image).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charges: Option<u32>,
    #[serde(default)]
    pub notes: Option<String>,
}

/// Runtime form of a content duration.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActiveDuration {
    /// Ends after `remaining` end-of-turn events of the affected creature.
    Rounds {
        remaining: u32,
    },
    /// Same as rounds, but measured in 10-round minutes.
    Minutes {
        remaining: u32,
    },
    Permanent,
    /// Ends at the named phase of `subject`'s next turn.
    Until {
        until: DurationUntil,
        subject: String,
        end_round: u32,
    },
}

impl ActiveDuration {
    pub fn describe(&self) -> String {
        match self {
            Self::Rounds { remaining } => format!("{remaining}r"),
            Self::Minutes { remaining } => format!("{}m", remaining.div_ceil(10)),
            Self::Permanent => "permanent".to_string(),
            Self::Until { until, subject, .. } => match until {
                DurationUntil::StartOfSourceNextTurn | DurationUntil::StartOfTargetNextTurn => {
                    format!("until {subject} starts next turn")
                }
                DurationUntil::EndOfSourceNextTurn | DurationUntil::EndOfTargetNextTurn => {
                    format!("until {subject} ends next turn")
                }
            },
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ActiveSaveEnds {
    pub ability: AbilityName,
    pub dc: i32,
    pub at: SaveEndsAt,
}

/// Death-saving-throw progress.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeathSaves {
    #[serde(default)]
    pub successes: u8,
    #[serde(default)]
    pub failures: u8,
    #[serde(default)]
    pub stable: bool,
    #[serde(default)]
    pub dead: bool,
}

/// Description of an `--add` member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddSpec {
    pub creature: String,
    pub count: u32,
    pub zone: Option<String>,
}

impl AddSpec {
    /// Parses `id`, `id:count`, `id@zone` or `id:count@zone`.
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        if text.is_empty() {
            bail!("empty --add value");
        }
        let (head, zone) = match text.rsplit_once('@') {
            Some((head, zone)) => {
                if head.is_empty() {
                    bail!("`{text}` has no creature id before `@`");
                }
                if zone.trim().is_empty() {
                    bail!("`{text}` has an empty zone after `@`");
                }
                (head, Some(zone.trim().to_string()))
            }
            None => (text, None),
        };
        let (creature, count) = match head.rsplit_once(':') {
            Some((creature, suffix))
                if !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit()) =>
            {
                let count: u32 = suffix
                    .parse()
                    .with_context(|| format!("invalid count `{suffix}` in `{text}`"))?;
                if count == 0 {
                    bail!("count must be at least 1 in `{text}`");
                }
                (creature, count)
            }
            _ => (head, 1),
        };
        if creature.is_empty() {
            bail!("`{text}` has no creature id");
        }
        Ok(Self {
            creature: creature.to_string(),
            count,
            zone,
        })
    }
}

/// Failure to resolve a combatant name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupError {
    NotFound {
        query: String,
    },
    Ambiguous {
        query: String,
        candidates: Vec<String>,
    },
}

impl fmt::Display for LookupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { query } => write!(f, "no combatant matches `{query}`"),
            Self::Ambiguous { query, candidates } => write!(
                f,
                "combatant name `{query}` is ambiguous; matches: {}",
                candidates.join(", ")
            ),
        }
    }
}

impl std::error::Error for LookupError {}

/// Options for `new --encounter`.
#[derive(Debug, Clone, Default)]
pub struct NewEncounter {
    pub encounter: String,
    pub party: Vec<String>,
    pub party_zone: Option<String>,
    pub adds: Vec<AddSpec>,
    pub in_lair: bool,
}
