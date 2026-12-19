//! Creature, speed, legendary/lair action, resource, and weapon attack schemas.

use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A creature. Fields are optional where `base:` inheritance can fill them in;
/// use the accessor defaults (`ac()`, `max_hp()`, `speed()`, ...) after
/// [`crate::content::ContentRegistry::resolve_creature`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Creature {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub kind: Option<CreatureKind>,
    #[serde(default)]
    pub side: Option<Side>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub size: Option<Size>,
    #[serde(default)]
    pub creature_type: Option<String>,
    #[serde(default)]
    pub level: Option<i32>,
    /// Challenge Rating metadata (`"0"`, `"1/8"`, `"1/4"`, `"1/2"`, or `"1"`..=`"30"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cr: Option<String>,
    /// Experience Points metadata (used by encounter budget tools).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xp: Option<u32>,
    #[serde(default)]
    pub ac: Option<i32>,
    /// Maximum hit points.
    #[serde(default)]
    pub hp: Option<i32>,
    #[serde(default)]
    pub hp_current: Option<i32>,
    /// Total equipment weight in pounds for the optional encumbrance rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_weight_lb: Option<f64>,
    #[serde(default)]
    pub speed: Option<Speed>,
    #[serde(default)]
    pub init_bonus: Option<i32>,
    #[serde(default)]
    pub prof: Option<i32>,
    #[serde(default)]
    pub abilities: Option<BTreeMap<String, i32>>,
    #[serde(default)]
    pub saves: Option<BTreeMap<String, i32>>,
    #[serde(default)]
    pub skills: Option<BTreeMap<String, i32>>,
    #[serde(default)]
    pub spellcasting: Option<Spellcasting>,
    #[serde(default)]
    pub resistances: Option<Vec<String>>,
    #[serde(default)]
    pub immunities: Option<Vec<String>>,
    #[serde(default)]
    pub vulnerabilities: Option<Vec<String>>,
    #[serde(default)]
    pub condition_immunities: Option<Vec<String>>,
    #[serde(default)]
    pub senses: Option<String>,
    #[serde(default)]
    pub resources: Option<BTreeMap<String, ResourceDef>>,
    /// Legendary Resistance specification (optional; data-driven across editions).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legendary_resistance: Option<LegendaryResistanceSpec>,
    /// Legendary Actions pool specification (optional; data-driven across editions).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legendary_actions: Option<LegendaryActionsSpec>,
    #[serde(default)]
    pub attacks: Option<Vec<Attack>>,
    #[serde(default)]
    pub actions: Option<Vec<AbilityEntry>>,
    #[serde(default)]
    pub features: Option<Vec<AbilityEntry>>,
    #[serde(default)]
    pub multiattack: Option<Vec<String>>,
    /// Additional attacks granted when taking the Attack action (Extra Attack).
    /// Zero/absent keeps the legacy one-attack behavior.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_attacks: Option<u32>,
    /// Initial condition ids.
    #[serde(default)]
    pub conditions: Option<Vec<String>>,
    #[serde(default)]
    pub dormant: Option<bool>,
    #[serde(default)]
    pub ai: Option<AiAssignment>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    /// Optional so a base child that omits `todo` inherits the parent's list.
    #[serde(default)]
    pub todo: Option<Vec<String>>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Player-facing description used until the party identifies the creature
    /// (`talkdnd identify --appearance` can override it in the save).
    #[serde(default)]
    pub appearance: Option<String>,
}

impl Creature {
    pub(crate) fn merge_from(&mut self, child: Creature) {
        macro_rules! replace {
            ($field:ident) => {
                if child.$field.is_some() {
                    self.$field = child.$field;
                }
            };
        }
        replace!(name);
        replace!(kind);
        replace!(side);
        replace!(tags);
        replace!(size);
        replace!(creature_type);
        replace!(level);
        replace!(cr);
        replace!(xp);
        replace!(ac);
        replace!(hp);
        replace!(hp_current);
        replace!(carried_weight_lb);
        replace!(speed);
        replace!(init_bonus);
        replace!(prof);
        merge_map(&mut self.abilities, child.abilities);
        merge_map(&mut self.saves, child.saves);
        merge_map(&mut self.skills, child.skills);
        replace!(spellcasting);
        replace!(resistances);
        replace!(immunities);
        replace!(vulnerabilities);
        replace!(condition_immunities);
        replace!(senses);
        merge_map(&mut self.resources, child.resources);
        replace!(legendary_resistance);
        replace!(legendary_actions);
        replace!(attacks);
        replace!(actions);
        replace!(features);
        replace!(multiattack);
        replace!(extra_attacks);
        replace!(conditions);
        replace!(dormant);
        replace!(ai);
        replace!(manual);
        replace!(notes);
        replace!(todo);
        replace!(source);
        replace!(description);
        replace!(appearance);
        self.id = child.id;
        self.base = child.base;
    }

    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    pub fn kind(&self) -> CreatureKind {
        self.kind.unwrap_or_default()
    }

    pub fn side(&self) -> Side {
        self.side.clone().unwrap_or_default()
    }

    pub fn size(&self) -> Size {
        self.size.unwrap_or_default()
    }

    pub fn ac(&self) -> i32 {
        self.ac.unwrap_or(10)
    }

    pub fn max_hp(&self) -> i32 {
        self.hp.unwrap_or(1)
    }

    pub fn current_hp(&self) -> i32 {
        self.hp_current.unwrap_or_else(|| self.max_hp())
    }

    pub fn speed(&self) -> Speed {
        self.speed.clone().unwrap_or_default()
    }

    pub fn init_bonus(&self) -> i32 {
        self.init_bonus.unwrap_or(0)
    }

    pub fn proficiency_bonus(&self) -> i32 {
        self.prof.unwrap_or(2)
    }

    pub fn level(&self) -> i32 {
        self.level.unwrap_or(1)
    }

    /// Returns whether `cr` is a valid D&D 5e Challenge Rating string:
    /// `"0"`, `"1/8"`, `"1/4"`, `"1/2"`, or an integer `"1"`..=`"30"`.
    pub fn is_valid_cr(cr: &str) -> bool {
        if matches!(cr, "0" | "1/8" | "1/4" | "1/2") {
            return true;
        }
        if cr.starts_with('0') || !cr.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        cr.parse::<u32>().is_ok_and(|n| (1..=30).contains(&n))
    }

    /// Ability modifier for a score; defaults to 10 (modifier 0) when absent.
    pub fn ability_modifier(&self, ability: AbilityName) -> i32 {
        let score = self
            .abilities
            .as_ref()
            .and_then(|abilities| abilities.get(ability.as_str()))
            .copied()
            .unwrap_or(10);
        (score - 10).div_euclid(2)
    }
}

/// Merges a free-form child map over a base map (child entries win).
fn merge_map<V>(base: &mut Option<BTreeMap<String, V>>, child: Option<BTreeMap<String, V>>) {
    if let Some(child) = child {
        base.get_or_insert_with(BTreeMap::new).extend(child);
    }
}

/// Walking, climbing, flying and swimming speeds in feet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speed {
    #[serde(default = "default_walk_speed")]
    pub walk: i32,
    #[serde(default)]
    pub climb: i32,
    #[serde(default)]
    pub fly: i32,
    #[serde(default)]
    pub swim: i32,
    /// Whether this creature can hover (keeps altitude without spending speed).
    #[serde(default, skip_serializing_if = "is_false")]
    pub hover: bool,
    /// Burrow speed in feet; 0 means no burrow speed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub burrow: i32,
}

pub(super) fn is_false(value: &bool) -> bool {
    !*value
}

pub(super) fn is_zero(value: &i32) -> bool {
    *value == 0
}

pub(super) fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

/// Trigger policy for Legendary Resistance on a failed saving throw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegendaryResistancePolicy {
    /// Automatically spend Legendary Resistance when failing a save unless
    /// suppressed with `--no-legendary-resist`.
    #[default]
    AutoOnFail,
    /// Only spend Legendary Resistance when explicitly requested via
    /// `--use-legendary-resist`.
    Manual,
}

impl LegendaryResistancePolicy {
    fn is_default(&self) -> bool {
        matches!(self, Self::AutoOnFail)
    }
}

/// Legendary Resistance specification on a [`Creature`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegendaryResistanceSpec {
    /// Base daily uses (for example, `3`).
    pub max: u32,
    /// Additional uses while fighting in the creature's lair (for example,
    /// `1` in 2024; defaults to `0`).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub lair_bonus: u32,
    /// Trigger policy: automatic on failure or explicit manual use.
    #[serde(default, skip_serializing_if = "LegendaryResistancePolicy::is_default")]
    pub auto_use: LegendaryResistancePolicy,
}

/// Legendary Actions pool specification on a [`Creature`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegendaryActionsSpec {
    /// Base legendary action points/uses per round (for example, `3`).
    pub max: u32,
    /// Additional points/uses while fighting in the creature's lair (for
    /// example, `1` in 2024; defaults to `0`).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub lair_bonus: u32,
}

fn default_lair_initiative() -> i32 {
    20
}

fn is_default_lair_initiative(value: &i32) -> bool {
    *value == default_lair_initiative()
}

pub(super) fn is_true(value: &bool) -> bool {
    *value
}

/// Lair Actions specification on a [`Scene`] or [`Encounter`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LairActionsSpec {
    /// Initiative count on which the lair acts (losing ties; defaults to `20`).
    #[serde(
        default = "default_lair_initiative",
        skip_serializing_if = "is_default_lair_initiative"
    )]
    pub initiative_count: i32,
    /// Optional owning Boss instance name or creature id; if set and the owner
    /// is dead or incapacitated, the lair action does not trigger.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// Disallow selecting the same lair action two rounds in a row (defaults to `true`).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub no_consecutive_repeat: bool,
    /// Lair action abilities (references or inline abilities).
    #[serde(default)]
    pub actions: Vec<AbilityEntry>,
}

fn default_walk_speed() -> i32 {
    30
}

impl Default for Speed {
    fn default() -> Self {
        Self {
            walk: default_walk_speed(),
            climb: 0,
            fly: 0,
            swim: 0,
            hover: false,
            burrow: 0,
        }
    }
}

/// Spellcasting numbers for `{spell_*}` expressions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spellcasting {
    pub ability: AbilityName,
    #[serde(default)]
    pub attack: Option<i32>,
    #[serde(default)]
    pub dc: Option<i32>,
}

/// A named resource pool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceDef {
    pub max: i32,
    pub recharge: Recharge,
    #[serde(default)]
    pub short_rest_regain: Option<i32>,
    #[serde(default)]
    pub notes: Option<String>,
    /// Die size for a `hit-dice` pool (d6..d12); spent on short rests.
    #[serde(default)]
    pub die: Option<u32>,
}

/// A weapon or natural attack on a creature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attack {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    pub kind: AttackKind,
    #[serde(default)]
    pub ability: Option<AbilityName>,
    #[serde(default)]
    pub to_hit: Option<ExprValue>,
    #[serde(default)]
    pub damage: Vec<DamagePart>,
    #[serde(default)]
    pub reach: Option<i32>,
    /// Normal and long range in feet.
    #[serde(default)]
    pub range: Option<[i32; 2]>,
    #[serde(default)]
    pub properties: Vec<AttackProperty>,
    #[serde(default)]
    pub mastery: Option<String>,
    /// Reroll damage dice showing this value or lower once, keeping the new
    /// roll (Great Weapon Fighting: 2).
    #[serde(default)]
    pub reroll_damage_below: Option<u32>,
    /// Treat damage dice below this value as this value (2024 Great Weapon
    /// Fighting: 3).
    #[serde(default)]
    pub damage_die_min: Option<u32>,
    #[serde(default)]
    pub on_hit: Vec<Effect>,
    #[serde(default)]
    pub cost: Option<AbilityCost>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

impl Attack {
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }
}

/// One damage component.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DamagePart {
    pub dice: ExprValue,
    #[serde(rename = "type")]
    pub damage_type: DamageType,
}
