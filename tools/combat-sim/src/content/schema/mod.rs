//! Content data model for campaign-driven combat data.
//!
//! Everything here is pure data: no campaign, monster, spell, condition or
//! mastery names are baked into code. Fixed structs reject unknown fields so a
//! typo in a content file is reported instead of silently ignored; free-form
//! maps (`abilities`, `saves`, resources, ability params, ...) stay open.
//!
//! [`Effect`] and [`Predicate`] use hand-written deserializers because
//! `serde_norway` (like `serde_yaml`) refuses plain-map externally tagged
//! enums: the content writes `{damage: {...}}`, not `!Damage {...}`.

use std::fmt;
use std::path::PathBuf;

use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::space::{AreaShape, SpatialProfile, TerrainVolume};

// ---------------------------------------------------------------------------
// Shared value types
// ---------------------------------------------------------------------------

/// A side in combat. Open on purpose: campaigns may use `party`, `enemy`,
/// `rampage`, `neutral`, ... and every side is hostile to every other side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Side(pub String);

impl Side {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for Side {
    fn default() -> Self {
        Self::new("enemy")
    }
}

/// Player character or monster. Unknown kinds are tolerated for forward
/// compatibility; the engine treats them like monsters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CreatureKind {
    Pc,
    /// Companion NPC built like a character: makes death saves on the party side.
    Npc,
    #[default]
    Monster,
    #[serde(other)]
    Unknown,
}

/// 5e creature size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Tiny,
    Small,
    #[default]
    Medium,
    Large,
    Huge,
    Gargantuan,
    #[serde(other)]
    Unknown,
}

/// The six ability scores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbilityName {
    Str,
    Dex,
    Con,
    Int,
    Wis,
    Cha,
}

impl AbilityName {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Str => "str",
            Self::Dex => "dex",
            Self::Con => "con",
            Self::Int => "int",
            Self::Wis => "wis",
            Self::Cha => "cha",
        }
    }
}

/// A damage type. Open-ended: `weapon` is a special placeholder replaced by
/// the triggering attack's damage type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DamageType(pub String);

impl DamageType {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// How an attack resolves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttackKind {
    #[default]
    Melee,
    Ranged,
    MeleeOrRanged,
}

/// A 2024 weapon property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttackProperty {
    Finesse,
    Light,
    Thrown,
    Ranged,
    Versatile,
    Heavy,
    #[serde(rename = "two-handed")]
    TwoHanded,
    Reach,
    Loading,
    Ammunition,
    Special,
    #[serde(other)]
    Unknown,
}

/// When an ability can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activation {
    #[default]
    Action,
    Bonus,
    Reaction,
    Passive,
    Free,
    Legendary,
    Lair,
}

/// Whether a limited-use resource resets.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Recharge {
    Turn,
    Round,
    Short,
    #[default]
    Long,
    Never,
    /// `recharge N`
    Single(u32),
    /// `recharge N-M`
    Range {
        min: u32,
        max: u32,
    },
}

impl fmt::Display for Recharge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Turn => f.write_str("turn"),
            Self::Round => f.write_str("round"),
            Self::Short => f.write_str("short"),
            Self::Long => f.write_str("long"),
            Self::Never => f.write_str("never"),
            Self::Single(value) => write!(f, "recharge {value}"),
            Self::Range { min, max } => write!(f, "recharge {min}-{max}"),
        }
    }
}

impl Serialize for Recharge {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Recharge {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct RechargeVisitor;

        impl Visitor<'_> for RechargeVisitor {
            type Value = Recharge;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(
                    "`turn`, `round`, `short`, `long`, `never`, `recharge N` or `recharge N-M`",
                )
            }

            fn visit_str<E>(self, value: &str) -> Result<Recharge, E>
            where
                E: de::Error,
            {
                let text = value.trim().to_ascii_lowercase();
                match text.as_str() {
                    "turn" => return Ok(Recharge::Turn),
                    "round" => return Ok(Recharge::Round),
                    "short" => return Ok(Recharge::Short),
                    "long" => return Ok(Recharge::Long),
                    "never" => return Ok(Recharge::Never),
                    _ => {}
                }
                let Some(rest) = text.strip_prefix("recharge") else {
                    return Err(E::custom(format!(
                        "invalid recharge value `{value}`; expected turn, round, short, long, never, `recharge N` or `recharge N-M`"
                    )));
                };
                let rest = rest.trim();
                if rest.is_empty() {
                    return Err(E::custom(
                        "recharge value is missing a number after `recharge`",
                    ));
                }
                if let Some((min, max)) = rest.split_once('-') {
                    let min = parse_recharge_number::<E>(min.trim())?;
                    let max = parse_recharge_number::<E>(max.trim())?;
                    if min > max {
                        return Err(E::custom(format!(
                            "recharge range `{value}` starts above its maximum"
                        )));
                    }
                    return Ok(Recharge::Range { min, max });
                }
                Ok(Recharge::Single(parse_recharge_number::<E>(rest)?))
            }
        }

        deserializer.deserialize_str(RechargeVisitor)
    }
}

fn parse_recharge_number<E: de::Error>(text: &str) -> Result<u32, E> {
    text.parse::<u32>()
        .map_err(|_| E::custom(format!("invalid recharge number `{text}`")))
}

/// A boolean predicate leaf. YAML writers often leave `{flag:}` empty as a
/// shorthand for true, so `true`, `false` and null (=> true) are all accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Flag(pub bool);

impl Default for Flag {
    fn default() -> Self {
        Self(true)
    }
}

impl Flag {
    pub fn get(self) -> bool {
        self.0
    }
}

impl<'de> Deserialize<'de> for Flag {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct FlagVisitor;

        impl<'de> Visitor<'de> for FlagVisitor {
            type Value = Flag;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a boolean, or null for true")
            }

            fn visit_bool<E>(self, value: bool) -> Result<Flag, E> {
                Ok(Flag(value))
            }

            fn visit_unit<E>(self) -> Result<Flag, E> {
                Ok(Flag(true))
            }

            fn visit_none<E>(self) -> Result<Flag, E> {
                Ok(Flag(true))
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Flag, D::Error>
            where
                D: Deserializer<'de>,
            {
                bool::deserialize(deserializer).map(Flag)
            }
        }

        deserializer.deserialize_option(FlagVisitor)
    }
}

/// A number or a dice/expression string. Expressions are resolved lazily with
/// [`crate::content::expr`] once a context is known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ExprValue {
    Number(i64),
    Text(String),
}

impl ExprValue {
    pub fn as_text(&self) -> String {
        match self {
            Self::Number(value) => value.to_string(),
            Self::Text(value) => value.clone(),
        }
    }
}

impl From<i64> for ExprValue {
    fn from(value: i64) -> Self {
        Self::Number(value)
    }
}

impl From<&str> for ExprValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_string())
    }
}

impl From<String> for ExprValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

// ---------------------------------------------------------------------------
// Content file / manifest
// ---------------------------------------------------------------------------

/// A general domain entity (item, class, species, background, feat, rule
/// section or table). Combat-specific entities keep their typed structs; this
/// one is for non-combat content that feeds the Agent/search layer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainEntity {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub page: Option<i32>,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub refs: Vec<String>,
    /// Open structured payload for future rule/engine use.
    #[serde(default)]
    pub data: Option<serde_json::Value>,
    #[serde(default)]
    pub manual: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub todo: Vec<String>,
}

/// A content document: a container map or (handled by the loader) a single
/// item. Every list is optional so a file may contain only one kind.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentFile {
    #[serde(default)]
    pub conditions: Option<Vec<ConditionDef>>,
    #[serde(default)]
    pub masteries: Option<Vec<MasteryDef>>,
    #[serde(default)]
    pub abilities: Option<Vec<Ability>>,
    #[serde(default)]
    pub creatures: Option<Vec<Creature>>,
    #[serde(default)]
    pub ai_templates: Option<Vec<AiTemplate>>,
    #[serde(default)]
    pub scenes: Option<Vec<Scene>>,
    #[serde(default)]
    pub encounters: Option<Vec<Encounter>>,
    #[serde(default)]
    pub items: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub classes: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub subclasses: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub species: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub backgrounds: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub feats: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub rule_sections: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub tables: Option<Vec<DomainEntity>>,
    #[serde(default)]
    pub rules: Option<Rules>,
}

/// Campaign manifest (`--campaign`). Paths are resolved relative to the
/// manifest file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CampaignManifest {
    pub name: String,
    #[serde(default)]
    pub library: Vec<PathBuf>,
    #[serde(default)]
    pub adventures: Vec<PathBuf>,
    #[serde(default)]
    pub characters: Vec<PathBuf>,
    #[serde(default)]
    pub state_dir: Option<PathBuf>,
    /// Default party creature ids for `new` / `simulate` when `--party` is omitted.
    #[serde(default)]
    pub party: Vec<String>,
    /// Rules edition: `2014` (5e) or `2024` (5.5e). Default `2024`. Selects the
    /// `<lib>/<ruleset>/` layer next to `<lib>/common/` in layered libraries.
    #[serde(default)]
    pub ruleset: Option<String>,
}

mod ability;
mod creature;
mod effect;
mod rules;
mod scene;

pub use ability::*;
pub use creature::*;
pub use effect::*;
pub use rules::*;
pub use scene::*;
