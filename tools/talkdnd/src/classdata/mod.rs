//! Class progression, weapons, and the attacks/features/resources they produce.
//!
//! Tracked data (`data/*.yaml`, embedded at build time) covers SRD 5.1 and SRD 5.2 only.
//! Non-SRD content comes from local, gitignored files in `Rules/chargen/local/*.yaml`
//! (written by `talkdnd data import` or by hand) and is merged over the SRD data at runtime.

use anyhow::{bail, Context, Result};
use combat_sim::content::loader::Ruleset;
use combat_sim::fsutil::atomic_write;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const WEAPONS: &str = include_str!("../../data/weapons.yaml");
const CLASSES_2014: &str = include_str!("../../data/classes-2014.yaml");
const CLASSES_2024: &str = include_str!("../../data/classes-2024.yaml");
const ADVENTURES_YAML: &str = include_str!("../../data/adventures.yaml");

/// Local data folder, relative to the LetsPlay root.
pub const LOCAL_DIR: &str = "Rules/chargen/local";
/// Version of the local-book importer. `import_stale` re-runs older imports.
pub const IMPORTER_VERSION: u32 = 2;

/// `[level, name, summary]`
pub type Feature = (i32, String, String);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WeaponOverride {
    #[serde(default)]
    pub dice: Option<String>,
    #[serde(default)]
    pub v: Option<String>,
    #[serde(default)]
    pub properties: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Weapon {
    pub id: String,
    pub name: String,
    pub category: String,
    #[serde(default)]
    pub ranged: bool,
    pub dice: String,
    #[serde(default)]
    pub v: Option<String>,
    #[serde(rename = "type")]
    pub dtype: String,
    #[serde(default)]
    pub properties: Vec<String>,
    #[serde(default)]
    pub range: Option<[i32; 2]>,
    #[serde(default)]
    pub mastery: Option<String>,
    #[serde(default)]
    pub r2024: Option<WeaponOverride>,
}

impl Weapon {
    pub fn for_ruleset(&self, rs: &str) -> Weapon {
        let mut w = self.clone();
        if rs == "2024" {
            if let Some(o) = &self.r2024 {
                if let Some(d) = &o.dice {
                    w.dice = d.clone();
                }
                if o.v.is_some() {
                    w.v = o.v.clone();
                }
                if let Some(p) = &o.properties {
                    w.properties = p.clone();
                }
            }
        } else {
            w.mastery = None;
        }
        w
    }
    pub fn has(&self, p: &str) -> bool {
        self.properties.iter().any(|x| x == p)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Count {
    Table(Vec<i32>),
    Formula(String),
    #[default]
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Res {
    pub id: String,
    pub name: String,
    pub recharge: String,
    #[serde(default)]
    pub from: Option<i32>,
    #[serde(default)]
    pub by_level: Option<Vec<i32>>,
    #[serde(default)]
    pub formula: Option<String>,
    #[serde(default)]
    pub short_regain: Option<i32>,
    #[serde(default)]
    pub short_from: Option<i32>,
    #[serde(default)]
    pub notes: Option<String>,
}

/// A combat ref a class grants at a class level (written into the sheet
/// combat block's `actions:` / `features:` lists). Data mistakes fail closed:
/// `level < 1`, an empty `ref`, an unknown `list` or an unknown param template.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CombatFeature {
    /// Class level (or subclass level for [`Sub`]) that grants the ref.
    #[serde(default)]
    pub level: i32,
    /// Combat ability id (`features.yaml` in the same edition).
    #[serde(default, rename = "ref")]
    pub reference: String,
    /// `actions` or `features` (passive abilities go under `features`).
    #[serde(default)]
    pub list: String,
    /// Optional `params` for the ref. Values may use the template
    /// `{sneak_attack_dice}`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Sub {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub features: Vec<Feature>,
    /// Combat refs granted at subclass levels: `(level, ref, list)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub combat_features: Vec<CombatFeature>,
    /// Armor proficiencies granted by this subclass (e.g. 2014 Life: heavy).
    #[serde(default)]
    pub armor_proficiency: Vec<String>,
    /// Subclass spell grants (v1.6 T2; semantics per docs/SPELLCASTING.md
    /// §3.9). The grant type follows each subclass's own text: Life/Devotion/
    /// Land (2014) and the 2024 domain/patron lists are `always_prepared`,
    /// the 2014 Fiend list is `class_list`, feature-granted choices are
    /// `any_class` / `multi_list`. Never flattened to one type.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spells: Vec<SpellGrant>,
}

/// One spell granted outside the base class list — either a fixed spell
/// (`always_prepared` / `class_list`) or a choice grant
/// (`any_class` / `multi_list`, where the player picks `count` spells).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpellGrant {
    /// Fixed grant: the spell id (matches the combat content id). Choice
    /// grants have no fixed id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Fixed grant: spell level (0 = cantrip).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    /// Grant semantics: `always_prepared` (fixed list, auto-prepared, not
    /// counted), `class_list` (joins the class list as a choice),
    /// `any_class` (choice from any class list) or `multi_list` (choice
    /// limited to `from`).
    pub grant: String,
    /// Class level when the spell is granted.
    #[serde(default)]
    pub from_level: i32,
    /// How many spells may be chosen from this grant (choice grants).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i32>,
    /// Whether chosen spells count against the known/prepared limits.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub counts: bool,
    /// `multi_list`: the source class tables.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub from: Vec<String>,
    /// Circle of the Land: the terrain these spells belong to (the player
    /// picks one terrain; T3 commands resolve it, migration leaves them out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<String>,
}

/// Copying a spell into a spellbook (SRD numbers; `talkdnd char … scribe`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Scribe {
    /// Hours per spell level.
    pub hours_per_level: i32,
    /// Gold cost per spell level (gp).
    pub cost_gp_per_level: i32,
}

/// Multiclassing ability score prerequisites (RAW SRD 5.1 / 5.2.1).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MulticlassPrereq {
    /// Every listed ability must meet its minimum (e.g. Paladin: str 13 AND cha 13).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub all: BTreeMap<String, i32>,
    /// At least one listed ability must meet its minimum (e.g. Fighter: str 13 OR dex 13).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub any: BTreeMap<String, i32>,
}

impl MulticlassPrereq {
    /// Verify that `abilities` (lowercase 3-letter keys: str/dex/con/int/wis/cha)
    /// satisfies this class's multiclassing prerequisite. Returns a human-readable
    /// failure description when unmet.
    pub fn check(&self, abilities: &BTreeMap<String, i32>) -> std::result::Result<(), String> {
        let mut missing = Vec::new();
        for (ab, req) in &self.all {
            let have = abilities.get(ab).copied().unwrap_or(10);
            if have < *req {
                missing.push(format!("{} {} (需要 ≥ {req})", ab.to_uppercase(), have));
            }
        }
        if !self.any.is_empty() {
            let ok = self
                .any
                .iter()
                .any(|(ab, req)| abilities.get(ab).copied().unwrap_or(10) >= *req);
            if !ok {
                let opts: Vec<String> = self
                    .any
                    .iter()
                    .map(|(ab, req)| {
                        let have = abilities.get(ab).copied().unwrap_or(10);
                        format!("{} {} (需要 ≥ {req})", ab.to_uppercase(), have)
                    })
                    .collect();
                missing.push(format!("任一满足: {}", opts.join(" 或 ")));
            }
        }
        if missing.is_empty() {
            Ok(())
        } else {
            Err(missing.join("；"))
        }
    }
}

/// Proficiencies gained when taking level 1 of a class via multiclassing.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MulticlassProficiencies {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub armor: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weapons: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub skills_choose: usize,
}

fn is_zero_usize(v: &usize) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClassDef {
    /// Needed only for classes not in the built-in SRD list.
    #[serde(default)]
    pub hit_die: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiclass_prereq: Option<MulticlassPrereq>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiclass_proficiencies: Option<MulticlassProficiencies>,
    #[serde(default)]
    pub caster: Option<String>,
    #[serde(default)]
    pub spell_ability: Option<String>,
    #[serde(default)]
    pub weapons: Vec<String>,
    #[serde(default)]
    pub mastery: Option<Vec<i32>>,
    #[serde(default)]
    pub asi: Option<Vec<i32>>,
    #[serde(default)]
    pub cantrips: Option<Vec<i32>>,
    #[serde(default)]
    pub known: Option<Vec<i32>>,
    #[serde(default)]
    pub prepared: Count,
    #[serde(default)]
    pub martial_arts: Option<Vec<i32>>,
    #[serde(default)]
    pub subclass_level: Option<i32>,
    #[serde(default)]
    pub features: Vec<Feature>,
    /// Combat refs this class grants at class levels: `(class level, ref, list)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub combat_features: Vec<CombatFeature>,
    #[serde(default)]
    pub resources: Vec<Res>,
    #[serde(default)]
    pub subclasses: BTreeMap<String, Sub>,
    // ---- v1.6 spell lists (docs/SPELLCASTING.md §3; T2) ----
    /// Base class spell list, id → level (0 = cantrip). SRD spells only;
    /// generated from the upstream 5e-database `spells[].classes` (see the
    /// TASK-0123 PR for source and date).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub spells: BTreeMap<String, u8>,
    /// 2014 class-level ritual casting: none|known|prepared|book. 2024 is
    /// edition-level (`rules.spellcasting.ritual`) and does not set this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ritual: Option<String>,
    /// 2024 wizard Ritual Adept: book spells can be ritual-cast unprepared.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ritual_adept: bool,
    /// The class keeps a spellbook (wizard); the sheet's list mode is
    /// `spellbook` and `book` holds the prepared-from source.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub book: bool,
    /// Copying a spell into the book (SRD numbers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scribe: Option<Scribe>,
    /// Mystic Arcanum (warlock): `arcanum-6..9` resources unlock at levels
    /// 11/13/15/17 (same in both editions, verified against the packs).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub arcanum: bool,
    /// When cantrips can be replaced: `level_up` or `long_rest` (2024
    /// data; T3 enforces it). 2014 has no cantrip replacement in the SRD.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cantrip_replace: Option<String>,
    /// Class-level feature grants (Magical Secrets): choices outside the
    /// base list, granted by a class feature rather than a subclass.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features_grants: Vec<SpellGrant>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DataFile {
    /// Importer that generated this file (`IMPORTER_VERSION`); 0 = unknown/old.
    #[serde(default)]
    pub importer_version: u32,
    /// "2014", "2024" or "any".
    #[serde(default)]
    pub ruleset: Option<String>,
    #[serde(default)]
    pub classes: BTreeMap<String, ClassDef>,
    #[serde(default)]
    pub weapons: Vec<Weapon>,
    /// Backgrounds from the player's own books (local imports only).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub backgrounds: BTreeMap<String, crate::options::BackgroundDef>,
}

/// Suggested starting level range for an adventure (facts only).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Adventure {
    pub start_level_min: i32,
    pub start_level_max: i32,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct AdventuresData {
    #[serde(default)]
    adventures: BTreeMap<String, Adventure>,
}

/// Adventure start-level facts for a slug, from embedded `data/adventures.yaml`.
static ADVENTURES_CACHE: std::sync::OnceLock<BTreeMap<String, Adventure>> =
    std::sync::OnceLock::new();

/// Adventure start-level facts for a slug, from embedded `data/adventures.yaml`.
pub fn adventure(id: &str) -> Option<&'static Adventure> {
    let map = ADVENTURES_CACHE.get_or_init(|| {
        let data: AdventuresData =
            serde_norway::from_str(ADVENTURES_YAML).expect("embedded adventure data");
        data.adventures
    });
    map.get(id)
}

#[derive(Debug, Clone, Default)]
pub struct Book {
    pub rs: String,
    pub classes: BTreeMap<String, ClassDef>,
    pub weapons: Vec<Weapon>,
    pub backgrounds: BTreeMap<String, crate::options::BackgroundDef>,
    pub local_files: Vec<PathBuf>,
    /// Ids that came from local files (not SRD).
    pub local_ids: Vec<String>,
}

pub(super) fn at(v: &[i32], lvl: i32) -> i32 {
    let i = (lvl.clamp(1, 20) - 1) as usize;
    v.get(i).or(v.last()).copied().unwrap_or(0)
}

impl Book {
    /// SRD data only.
    pub fn srd(rs: &str) -> Book {
        let classes: DataFile = serde_norway::from_str(if rs == "2014" {
            CLASSES_2014
        } else {
            CLASSES_2024
        })
        .expect("embedded class data");
        let weapons: DataFile = serde_norway::from_str(WEAPONS).expect("embedded weapon data");
        Book {
            rs: rs.to_string(),
            classes: classes.classes,
            weapons: weapons.weapons,
            ..Default::default()
        }
    }

    /// SRD data plus `<root>/Rules/chargen/local/*.yaml` for this ruleset.
    pub fn load(rs: &str, root: Option<&Path>) -> Result<Book> {
        let mut b = Book::srd(rs);
        let Some(root) = root else { return Ok(b) };
        let dir = root.join(LOCAL_DIR);
        let Ok(rd) = fs::read_dir(&dir) else {
            return Ok(b);
        };
        let mut files: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "yaml" || x == "yml"))
            .collect();
        files.sort();
        for f in files {
            let df: DataFile = serde_norway::from_str(&fs::read_to_string(&f)?)
                .with_context(|| format!("{} is not valid local chargen data", f.display()))?;
            let r = df.ruleset.as_deref().unwrap_or("any");
            let r = if r == "any" {
                "any"
            } else {
                Ruleset::parse(r)
                    .map(|ruleset| ruleset.edition())
                    .unwrap_or(r)
            };
            if r != "any" && r != rs {
                continue;
            }
            b.merge(df);
            b.local_files.push(f);
        }
        Ok(b)
    }

    pub fn merge(&mut self, df: DataFile) {
        for (id, c) in df.classes {
            match self.classes.get_mut(&id) {
                Some(have) => {
                    for (sid, s) in c.subclasses {
                        self.local_ids.push(format!("{id}/{sid}"));
                        let e = have.subclasses.entry(sid).or_default();
                        if s.name.is_some() {
                            e.name = s.name;
                        }
                        if !s.armor_proficiency.is_empty() {
                            e.armor_proficiency = s.armor_proficiency;
                        }
                        e.features.extend(s.features);
                        e.combat_features.extend(s.combat_features);
                        e.spells.extend(s.spells);
                    }
                    if c.multiclass_prereq.is_some() {
                        have.multiclass_prereq = c.multiclass_prereq;
                    }
                    if c.multiclass_proficiencies.is_some() {
                        have.multiclass_proficiencies = c.multiclass_proficiencies;
                    }
                    have.features.extend(c.features);
                    have.combat_features.extend(c.combat_features);
                    have.resources.extend(c.resources);
                    have.spells.extend(c.spells);
                    have.features_grants.extend(c.features_grants);
                }
                None => {
                    self.local_ids.push(id.clone());
                    for sid in c.subclasses.keys() {
                        self.local_ids.push(format!("{id}/{sid}"));
                    }
                    self.classes.insert(id, c);
                }
            }
        }
        for (id, b) in df.backgrounds {
            self.local_ids.push(format!("background/{id}"));
            self.backgrounds.insert(id, b);
        }
        for w in df.weapons {
            self.local_ids.push(w.id.clone());
            self.weapons.retain(|x| x.id != w.id);
            self.weapons.push(w);
        }
    }

    pub fn class(&self, id: &str) -> Option<&ClassDef> {
        self.classes.get(id)
    }
}

/// The only param template the class data may use (before the class level is
/// known): Sneak Attack scales `((level + 1) / 2)` d6 at the granting class's
/// level.
const SNEAK_ATTACK_DICE_TEMPLATE: &str = "sneak_attack_dice";

fn sneak_attack_dice(level: i32) -> i32 {
    ((level.clamp(1, 20) + 1) / 2).max(1)
}

/// Substitute `{sneak_attack_dice}` in one param value; unknown or unterminated
/// templates are data mistakes and fail closed.
fn resolve_template(value: &str, level: i32, reference: &str, param: &str) -> Result<String> {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            bail!("combat feature `{reference}` param `{param}` has an unterminated `{{` template");
        };
        let name = &after[..end];
        if name != SNEAK_ATTACK_DICE_TEMPLATE {
            bail!(
                "combat feature `{reference}` param `{param}` uses unknown template `{{{name}}}`"
            );
        }
        out.push_str(&format!("{}d6", sneak_attack_dice(level)));
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Resolve one class-data grant at a class level: `(is_action, params)`. Fails
/// closed on data mistakes (`level < 1`, an empty ref, an unknown list or an
/// unknown template).
fn resolve_combat_feature(
    grant: &CombatFeature,
    level: i32,
) -> Result<(bool, BTreeMap<String, String>)> {
    if grant.level < 1 {
        bail!(
            "combat feature `{}` has level {} (must be >= 1)",
            grant.reference,
            grant.level
        );
    }
    if grant.reference.trim().is_empty() {
        bail!("combat feature at level {} has an empty `ref`", grant.level);
    }
    let is_action = match grant.list.as_str() {
        "actions" => true,
        "features" => false,
        other => bail!(
            "combat feature `{}` has unknown list `{other}` (expected `actions` or `features`)",
            grant.reference
        ),
    };
    let mut params = BTreeMap::new();
    for (key, value) in &grant.params {
        params.insert(
            key.clone(),
            resolve_template(value, level, &grant.reference, key)?,
        );
    }
    Ok((is_action, params))
}

/// The flow-style `params` value written into the sheet (`{dice: "1d6"}`).
fn params_yaml(params: &BTreeMap<String, String>) -> Option<String> {
    if params.is_empty() {
        return None;
    }
    let inner = params
        .iter()
        .map(|(key, value)| {
            let value = value.replace('\\', "\\\\").replace('"', "\\\"");
            format!("{key}: \"{value}\"")
        })
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("{{{inner}}}"))
}

/// The `dice` of a program-written Sneak Attack ref: `Nd6` for `N` in 1..=10.
fn program_sneak_dice(value: &str) -> bool {
    value
        .strip_suffix("d6")
        .and_then(|n| n.parse::<i32>().ok())
        .is_some_and(|n| (1..=10).contains(&n))
}

fn find_ref(block: &serde_norway::Value, id: &str) -> Option<(&'static str, usize)> {
    for list in ["actions", "features"] {
        if let Some(serde_norway::Value::Sequence(entries)) = block.get(list) {
            if let Some(index) = entries
                .iter()
                .position(|entry| entry.get("ref").and_then(|v| v.as_str()) == Some(id))
            {
                return Some((list, index));
            }
        }
    }
    None
}

fn append_ref(
    block: &mut serde_norway::Value,
    list: &str,
    reference: &str,
    params: Option<&str>,
) -> Result<()> {
    let serde_norway::Value::Mapping(map) = block else {
        bail!("the combat block is not a mapping");
    };
    let key = serde_norway::Value::String(list.to_string());
    let mut entry = serde_norway::Mapping::new();
    entry.insert(
        serde_norway::Value::String("ref".into()),
        serde_norway::Value::String(reference.to_string()),
    );
    if let Some(params) = params {
        let value: serde_norway::Value = serde_norway::from_str(params)
            .with_context(|| format!("combat ref `{reference}` params are invalid"))?;
        entry.insert(serde_norway::Value::String("params".into()), value);
    }
    let entry = serde_norway::Value::Mapping(entry);
    match map.get_mut(&key) {
        Some(serde_norway::Value::Sequence(entries)) => entries.push(entry),
        Some(_) => bail!("combat block `{list}` is not a list"),
        None => {
            map.insert(key, serde_norway::Value::Sequence(vec![entry]));
        }
    }
    Ok(())
}

/// Rewrite a program-written `Nd6` Sneak Attack dice value; keep every other
/// value verbatim and report it.
fn sync_sneak_dice(
    block: &mut serde_norway::Value,
    list: &str,
    index: usize,
    reference: &str,
    desired: &str,
    lines: &mut Vec<String>,
) -> Result<()> {
    let Some(serde_norway::Value::Sequence(entries)) = block.get_mut(list) else {
        bail!("combat block `{list}` is not a list");
    };
    let Some(entry) = entries.get_mut(index) else {
        bail!("combat block `{list}` entry {index} vanished");
    };
    let current = entry
        .get("params")
        .and_then(|params| params.get("dice"))
        .and_then(|dice| dice.as_str())
        .map(str::to_string);
    match current {
        Some(current) if current == desired => {}
        Some(current) if program_sneak_dice(&current) => {
            let Some(serde_norway::Value::Mapping(params)) = entry.get_mut("params") else {
                bail!("combat ref `{reference}` params are not a mapping");
            };
            params.insert(
                serde_norway::Value::String("dice".into()),
                serde_norway::Value::String(desired.to_string()),
            );
            lines.push(format!(
                "combat block: {reference} dice {current} → {desired}"
            ));
        }
        Some(current) => lines.push(format!(
            "combat block: {reference} dice {current} kept (hand-edited; class grants {desired})"
        )),
        None => {
            let serde_norway::Value::Mapping(entry) = entry else {
                bail!("combat ref `{reference}` is not a mapping");
            };
            let params = match entry
                .entry(serde_norway::Value::String("params".into()))
                .or_insert_with(|| serde_norway::Value::Mapping(serde_norway::Mapping::new()))
            {
                serde_norway::Value::Mapping(params) => params,
                _ => bail!("combat ref `{reference}` params are not a mapping"),
            };
            params.insert(
                serde_norway::Value::String("dice".into()),
                serde_norway::Value::String(desired.to_string()),
            );
            lines.push(format!("combat block: {reference} dice added ({desired})"));
        }
    }
    Ok(())
}

/// Idempotently add the class-granted combat refs to a sheet combat block.
/// Returns one human-readable line per change (empty = nothing to do).
///
/// Add-only: a ref that already exists in `actions` or `features` is never
/// duplicated, moved or removed; a missing/empty list is created. Hand-written
/// params are kept — only a program-written `Nd6` Sneak Attack dice value is
/// refreshed to the class level's value.
pub fn sync_combat_feature_refs(
    block: &mut serde_norway::Value,
    book: &Book,
    ruleset: &str,
    classes: &[crate::charsheet::ClassEntry],
) -> Result<Vec<String>> {
    if classes.is_empty() {
        return Ok(Vec::new());
    }
    if !matches!(block, serde_norway::Value::Mapping(_)) {
        bail!("{ruleset} combat block is not a mapping");
    }
    let mut lines = Vec::new();
    for entry in classes {
        if entry.level < 1 {
            continue;
        }
        let Some(class) = book.class(&entry.id) else {
            continue;
        };
        let mut grants: Vec<&CombatFeature> = class
            .combat_features
            .iter()
            .filter(|grant| grant.level <= entry.level)
            .collect();
        if let Some(sub) = entry
            .subclass
            .as_deref()
            .and_then(|sub| class.subclasses.get(sub))
        {
            grants.extend(
                sub.combat_features
                    .iter()
                    .filter(|grant| grant.level <= entry.level),
            );
        }
        for grant in grants {
            let (is_action, params) = resolve_combat_feature(grant, entry.level)?;
            let target_list = if is_action { "actions" } else { "features" };
            if let Some((found_list, index)) = find_ref(block, &grant.reference) {
                if found_list != target_list {
                    lines.push(format!(
                        "combat block: {} is in {found_list} (kept; class grants it as {target_list})",
                        grant.reference
                    ));
                } else if grant.reference == "sneak-attack" {
                    if let Some(desired) = params.get("dice") {
                        sync_sneak_dice(
                            block,
                            found_list,
                            index,
                            &grant.reference,
                            desired,
                            &mut lines,
                        )?;
                    }
                }
                continue;
            }
            let params = params_yaml(&params);
            append_ref(block, target_list, &grant.reference, params.as_deref())?;
            lines.push(format!(
                "combat block: added {target_list} ref {} ({} {})",
                grant.reference, entry.id, entry.level
            ));
        }
    }
    Ok(lines)
}

/// Normalize a feat name recorded on a character sheet into a canonical slug
/// (e.g. `"War Caster"` -> `"war-caster"`, `"Resilient (CON)"` -> `"resilient"`,
/// `"feat-alert"` -> `"alert"`).
fn normalize_feat_slug(raw: &str) -> String {
    let trimmed = raw.trim();
    let base = trimmed
        .split(['(', '（'])
        .next()
        .unwrap_or(trimmed)
        .trim()
        .to_ascii_lowercase();
    let base = base.strip_prefix("feat-").unwrap_or(&base);
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in base.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    slug.trim_end_matches('-').to_string()
}

/// Ensure a resource entry exists in `block["resources"]` without overwriting
/// an existing (possibly hand-edited) entry.
fn ensure_resource(
    block: &mut serde_norway::Value,
    id: &str,
    max: i32,
    recharge: &str,
) -> Result<bool> {
    let serde_norway::Value::Mapping(map) = block else {
        bail!("the combat block is not a mapping");
    };
    let res_key = serde_norway::Value::String("resources".into());
    let resources = match map
        .entry(res_key)
        .or_insert_with(|| serde_norway::Value::Mapping(serde_norway::Mapping::new()))
    {
        serde_norway::Value::Mapping(m) => m,
        _ => bail!("combat block `resources` is not a mapping"),
    };
    let id_key = serde_norway::Value::String(id.to_string());
    if resources.contains_key(&id_key) {
        return Ok(false);
    }
    let mut spec = serde_norway::Mapping::new();
    spec.insert(
        serde_norway::Value::String("max".into()),
        serde_norway::Value::Number(serde_norway::Number::from(max)),
    );
    spec.insert(
        serde_norway::Value::String("recharge".into()),
        serde_norway::Value::String(recharge.to_string()),
    );
    resources.insert(id_key, serde_norway::Value::Mapping(spec));
    Ok(true)
}

/// Idempotently add Top-15 feat combat refs (and `luck-points` resource for
/// Lucky) to a sheet combat block based on `cf.feats` and `ruleset`.
///
/// Add-only: existing refs and resources are never duplicated, moved, or
/// overwritten.
pub fn sync_feat_combat_refs(
    block: &mut serde_norway::Value,
    ruleset: &str,
    feats: &[String],
    prof: i32,
) -> Result<Vec<String>> {
    if feats.is_empty() {
        return Ok(Vec::new());
    }
    if !matches!(block, serde_norway::Value::Mapping(_)) {
        bail!("{ruleset} combat block is not a mapping");
    }
    let is_2024 = ruleset == "2024";
    let mut lines = Vec::new();
    for raw in feats {
        let slug = normalize_feat_slug(raw);
        let refs: Vec<(&'static str, &'static str)> = match slug.as_str() {
            "alert" => vec![("feat-alert", "features")],
            "tough" => vec![("feat-tough", "features")],
            "lucky" => vec![("feat-lucky", "actions")],
            "savage-attacker" => vec![("feat-savage-attacker", "features")],
            "tavern-brawler" => vec![("feat-tavern-brawler", "features")],
            "war-caster" => vec![("feat-war-caster", "features")],
            "great-weapon-master" | "gwm" => {
                if is_2024 {
                    vec![("feat-great-weapon-master", "features")]
                } else {
                    vec![("feat-great-weapon-master", "actions")]
                }
            }
            "sharpshooter" => {
                if is_2024 {
                    vec![("feat-sharpshooter", "features")]
                } else {
                    vec![
                        ("feat-sharpshooter", "features"),
                        ("feat-sharpshooter-power-shot", "actions"),
                    ]
                }
            }
            "sentinel" => vec![("feat-sentinel", "features")],
            "polearm-master" | "pam" => vec![("feat-polearm-master", "features")],
            "resilient" => vec![("feat-resilient", "features")],
            "mobile" if !is_2024 => vec![("feat-mobile", "features")],
            "speedy" if is_2024 => vec![("feat-speedy", "features")],
            "musician" if is_2024 => vec![("feat-musician", "features")],
            "heavy-armor-master" | "ham" => vec![("feat-heavy-armor-master", "features")],
            "spell-sniper" => vec![("feat-spell-sniper", "features")],
            _ => Vec::new(),
        };
        for (reference, target_list) in refs {
            if let Some((found_list, _)) = find_ref(block, reference) {
                if found_list != target_list {
                    lines.push(format!(
                        "combat block: {reference} is in {found_list} (kept; feat grants it as {target_list})"
                    ));
                }
                continue;
            }
            append_ref(block, target_list, reference, None)?;
            lines.push(format!(
                "combat block: added {target_list} ref {reference} (feat {slug})"
            ));
        }
        if slug == "lucky" {
            let max = if is_2024 { prof.max(2) } else { 3 };
            if ensure_resource(block, "luck-points", max, "long_rest")? {
                lines.push(format!(
                    "combat block: added resource luck-points (max {max}, recharge long_rest)"
                ));
            }
        }
    }
    Ok(lines)
}

/// The sheet list mode for a class: `spellbook` (wizard), else `known`
/// (2014 Bard/Ranger/Sorcerer/Warlock) or `prepared` (everything else),
/// mirroring docs/SPELLCASTING.md §3.2. `None` for non-casters.
pub fn spell_mode(cd: &ClassDef) -> Option<String> {
    if cd.book {
        Some("spellbook".into())
    } else if cd.known.is_some() {
        Some("known".into())
    } else if !matches!(cd.prepared, Count::None) {
        Some("prepared".into())
    } else {
        None
    }
}

/// Every spell id the class may take with its level (0 = cantrip): the base
/// table, the class-level feature grants (e.g. 2014 Magical Secrets), the
/// grants of the character's **selected** subclass (`None` or an unknown id
/// contributes no subclass grants), and — for choice grants — the source
/// class tables (`any_class`: every class in the book; `multi_list`: only
/// the listed ones). Only grants with `from_level <= level` enter the set;
/// the base table is unfiltered (ring availability stays with the slot
/// logic). Migration adopt and the T3 commands use this as the "known
/// universe" for precise matching (docs/SPELLCASTING.md §3.9).
pub fn spell_universe(
    book: &Book,
    cd: &ClassDef,
    subclass: Option<&str>,
    level: i32,
    terrain: Option<&str>,
) -> BTreeMap<String, u8> {
    fn add_choice(m: &mut BTreeMap<String, u8>, book: &Book, from: &[String]) {
        let classes: Box<dyn Iterator<Item = &ClassDef>> = if from.is_empty() {
            Box::new(book.classes.values())
        } else {
            Box::new(from.iter().filter_map(|c| book.class(c)))
        };
        for other in classes {
            for (id, lvl) in &other.spells {
                m.entry(id.clone()).or_insert(*lvl);
            }
        }
    }
    let mut m = cd.spells.clone();
    for g in cd.features_grants.iter().chain(
        subclass
            .and_then(|s| cd.subclasses.get(s))
            .into_iter()
            .flat_map(|s| s.spells.iter()),
    ) {
        // A grant arrives at its class level: before `from_level` the
        // spell is not in the universe yet (§3.9; the base table and the
        // slot rings are separate gates).
        if g.from_level > level {
            continue;
        }
        // Terrain-grouped grants (2014/2024 Land): only the chosen terrain's
        // spells enter the universe; without a chosen terrain none do (the
        // player is told to pick one first, §3.9).
        if let Some(t) = &g.terrain {
            if Some(t.as_str()) != terrain {
                continue;
            }
        }
        match (&g.id, g.from.as_slice()) {
            (Some(id), _) => {
                m.entry(id.clone()).or_insert(g.level.unwrap_or(0));
            }
            (None, src) => add_choice(&mut m, book, src),
        }
    }
    m
}

/// Fixed always-prepared spell ids of the selected subclass unlocked at
/// `level` (§3.9): grants with `grant = always_prepared`, `from_level <=
/// level` and, when the grant carries a terrain, a terrain matching the
/// chosen one (grants without a terrain always count). Data order; callers
/// de-duplicate against the lists they seed.
pub fn always_prepared_grants(
    cd: &ClassDef,
    subclass: Option<&str>,
    level: i32,
    terrain: Option<&str>,
) -> Vec<String> {
    subclass
        .and_then(|s| cd.subclasses.get(s))
        .into_iter()
        .flat_map(|s| s.spells.iter())
        .filter(|g| g.grant == "always_prepared" && g.from_level <= level)
        .filter(|g| g.terrain.as_deref().is_none_or(|t| Some(t) == terrain))
        .filter_map(|g| g.id.clone())
        .collect()
}

/// The ids of a subclass's terrain-grouped `always_prepared` grants unlocked
/// at `level`, across every terrain: switching terrain (`spells terrain`)
/// removes exactly these ids from `always_prepared` — the previous terrain's
/// seeded grants — while grants without a terrain stay.
pub fn terrain_granted_ids(cd: &ClassDef, subclass: Option<&str>, level: i32) -> Vec<String> {
    subclass
        .and_then(|s| cd.subclasses.get(s))
        .into_iter()
        .flat_map(|s| s.spells.iter())
        .filter(|g| g.grant == "always_prepared" && g.from_level <= level && g.terrain.is_some())
        .filter_map(|g| g.id.clone())
        .collect()
}

/// The distinct terrains of a subclass's spell grants (2014 Land: arctic…,
/// 2024 Land: arid…), sorted; empty when the class or the selected subclass
/// has no terrain-grouped grants.
pub fn subclass_terrains(cd: &ClassDef, subclass: Option<&str>) -> Vec<String> {
    let set: std::collections::BTreeSet<String> = subclass
        .and_then(|s| cd.subclasses.get(s))
        .into_iter()
        .flat_map(|s| s.spells.iter())
        .filter_map(|g| g.terrain.clone())
        .collect();
    set.into_iter().collect()
}

/// The exact command(s) a DM agent should run when local data is missing.
pub fn import_hint(root: Option<&Path>, rs: &str) -> String {
    let have_md = root
        .map(|r| md_files(&r.join("Rules").join(rs)).is_empty())
        .map(|empty| !empty)
        .unwrap_or(false);
    if have_md {
        format!("run `talkdnd data import --ruleset {rs}`, then `talkdnd chargen sheet` again (see docs/chargen.md「本地规则书数据」)")
    } else {
        format!("no converted Markdown for Rules/{rs} yet (Rules/{rs}/<slug>/index/<书名>.pages.md): run `uv run --project tools/pdf2md python -m pdf2md run --book \"Players Handbook\" --budget 300`, then `talkdnd data import --ruleset {rs}`; until then keep SRD data and fill the gap by hand (see docs/chargen.md「本地规则书数据」)")
    }
}

/// Full-rulebook Markdown for a ruleset: the paged Markdown of every
/// converted book under `Rules/<rs>/<slug>/index/` (legacy `.md/<book>/`
/// still read), without the SRD. `<a id="pN"></a>` anchors = PDF page N.
pub fn rulebooks(rules: &Path) -> Vec<PathBuf> {
    let mut v = md_files(rules);
    v.retain(|p| {
        !p.file_name()
            .is_some_and(|n| n.to_string_lossy().contains("SRD"))
    });
    v
}

/// Whether the local import is missing, made by an older importer, or older
/// than the converted books.
pub fn import_stale(root: &Path, rs: &str) -> bool {
    let md = md_files(&root.join("Rules").join(rs));
    if md.is_empty() {
        return false;
    }
    let out = root.join(LOCAL_DIR).join(format!("imported-{rs}.yaml"));
    let Ok(text) = fs::read_to_string(&out) else {
        return true;
    };
    let Ok(old) = serde_norway::from_str::<DataFile>(&text) else {
        return true;
    };
    if old.importer_version < IMPORTER_VERSION {
        return true;
    }
    let Ok(t_out) = fs::metadata(&out).and_then(|m| m.modified()) else {
        return true;
    };
    md.iter().any(|f| {
        fs::metadata(f)
            .and_then(|m| m.modified())
            .is_ok_and(|t| t > t_out)
    })
}

/// Build `Rules/chargen/local/imported-<rs>.yaml` from the player's books.
/// A worse re-import (fewer subclasses + backgrounds) keeps the old file as
/// `.bak` and warns; the new file is still written atomically.
pub fn run_import(root: &Path, rs: &str) -> Result<(PathBuf, usize, usize)> {
    let md = md_files(&root.join("Rules").join(rs));
    if md.is_empty() {
        anyhow::bail!("{}", import_hint(Some(root), rs));
    }
    let srd = Book::srd(rs);
    let mut df = import_markdown(rs, &srd, &md)?;
    df.importer_version = IMPORTER_VERSION;
    let dir = root.join(LOCAL_DIR);
    fs::create_dir_all(&dir)?;
    let out = dir.join(format!("imported-{rs}.yaml"));
    let subs = df
        .classes
        .values()
        .map(|c| c.subclasses.len())
        .sum::<usize>();
    let bgs = df.backgrounds.len();
    let new_count = subs + bgs;
    if let Ok(text) = fs::read_to_string(&out) {
        if let Ok(old) = serde_norway::from_str::<DataFile>(&text) {
            let old_count = old
                .classes
                .values()
                .map(|c| c.subclasses.len())
                .sum::<usize>()
                + old.backgrounds.len();
            if new_count < old_count {
                let backup = dir.join(format!("imported-{rs}.yaml.bak"));
                fs::copy(&out, &backup).with_context(|| format!("backup {}", out.display()))?;
                eprintln!(
                    "warning: 这次导入只有 {new_count} 项（子职+背景），旧文件有 {old_count} 项；旧文件已保留为 {}",
                    backup.display()
                );
            }
        }
    }
    let head = format!("# Generated by `talkdnd data import --ruleset {rs}` from your own books. LOCAL ONLY: never commit.\n# Names, item lists and levels only; check them against the book. Hand edits belong in another file (e.g. manual-{rs}.yaml), this one is overwritten.\n");
    atomic_write(&out, (head + &serde_norway::to_string(&df)?).as_bytes())?;
    Ok((out, subs, bgs))
}

/// Converted books of one ruleset folder (`Rules/<rs>/`): the paged
/// Markdown in each `<slug>/index/` (or a legacy `.md/<book>/`).
pub fn md_files(rules: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = crate::library::category_indexes(rules)
        .iter()
        .filter_map(|(_, d)| crate::library::paged_markdown(d))
        .collect();
    v.sort();
    v.dedup();
    v
}

mod generate;
mod import;

#[cfg(test)]
mod tests;

pub use generate::{
    dmg, generate, multiclass_slots, pact, proficient, slots, slots_for_ecl, weapons_in, AttackOut,
    Generated, ResOut,
};
pub use import::{import_backgrounds, import_markdown};
