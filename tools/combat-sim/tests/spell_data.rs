//! TASK-0127 (v1.6 T5): data-level tests for the handwritten `spells.yaml`
//! files.
//!
//! Covers the handwritten `spell` metadata blocks, the upcast and
//! cantrip dice tables, the effect coverage-matrix structured samples and the
//! 2014/2024 edition differences. The engine has no edition branch: every
//! difference asserted here lives in the data files (docs/SPELLCASTING.md
//! 2.6/5.6/5.7). Values are transcribed from the SRD texts, not invented.

use combat_sim::content::schema::{Ability, CastingUnit, Effect, SpellMeta, SpellSchool};
use combat_sim::content::{self, ContentSources};

const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);

fn load(manifest: &str) -> content::ContentRegistry {
    let sources = ContentSources {
        campaign: Some(manifest.into()),
        ..ContentSources::default()
    };
    sources.load().expect("ruleset content should load")
}

fn ability<'a>(registry: &'a content::ContentRegistry, id: &str) -> &'a Ability {
    registry
        .abilities
        .get(id)
        .unwrap_or_else(|| panic!("missing handwritten spell `{id}`"))
}

fn spell<'a>(registry: &'a content::ContentRegistry, id: &str) -> &'a SpellMeta {
    ability(registry, id)
        .spell
        .as_ref()
        .unwrap_or_else(|| panic!("spell `{id}` has no `spell` metadata"))
}

/// One material component expectation: (text, cost_gp, consumed).
type Material<'e> = Option<(&'e str, Option<u32>, bool)>;

struct Expectation {
    id: &'static str,
    level: u8,
    school: SpellSchool,
    unit: CastingUnit,
    verbal: bool,
    somatic: bool,
    material: Material<'static>,
    ritual: bool,
    classes: &'static [&'static str],
    range_text: &'static str,
    duration_text: &'static str,
}

fn assert_expectation(registry: &content::ContentRegistry, expected: &Expectation) {
    let meta = spell(registry, expected.id);
    assert_eq!(meta.level, expected.level, "{}: level", expected.id);
    assert_eq!(
        meta.school,
        Some(expected.school),
        "{}: school",
        expected.id
    );
    assert_eq!(
        meta.casting_time.amount,
        Some(1),
        "{}: casting_time amount",
        expected.id
    );
    assert_eq!(
        meta.casting_time.unit, expected.unit,
        "{}: casting_time unit",
        expected.id
    );
    assert_eq!(
        meta.components.verbal, expected.verbal,
        "{}: verbal",
        expected.id
    );
    assert_eq!(
        meta.components.somatic, expected.somatic,
        "{}: somatic",
        expected.id
    );
    match (expected.material, &meta.components.material) {
        (None, None) => {}
        (Some((text, cost, consumed)), Some(material)) => {
            assert_eq!(material.text, text, "{}: material text", expected.id);
            assert_eq!(material.cost_gp, cost, "{}: material cost", expected.id);
            assert_eq!(
                material.consumed, consumed,
                "{}: material consumed",
                expected.id
            );
        }
        (expected_material, actual_material) => panic!(
            "{}: material mismatch, expected {expected_material:?}, got {:?}",
            expected.id,
            actual_material
                .as_ref()
                .map(|m| (&m.text, m.cost_gp, m.consumed))
        ),
    }
    assert_eq!(meta.ritual, expected.ritual, "{}: ritual", expected.id);
    assert_eq!(meta.classes, expected.classes, "{}: classes", expected.id);
    assert_eq!(
        meta.range_text.as_deref(),
        Some(expected.range_text),
        "{}: range_text",
        expected.id
    );
    assert_eq!(
        meta.duration_text.as_deref(),
        Some(expected.duration_text),
        "{}: duration_text",
        expected.id
    );
}

const EVOCATION: SpellSchool = SpellSchool::Evocation;
const ABJURATION: SpellSchool = SpellSchool::Abjuration;
const ENCHANTMENT: SpellSchool = SpellSchool::Enchantment;
const DIVINATION: SpellSchool = SpellSchool::Divination;
const CONJURATION: SpellSchool = SpellSchool::Conjuration;
const ILLUSION: SpellSchool = SpellSchool::Illusion;
const TRANSMUTATION: SpellSchool = SpellSchool::Transmutation;
const NECROMANCY: SpellSchool = SpellSchool::Necromancy;

const ACTION: CastingUnit = CastingUnit::Action;
const BONUS_ACTION: CastingUnit = CastingUnit::BonusAction;
const REACTION: CastingUnit = CastingUnit::Reaction;
const MINUTE: CastingUnit = CastingUnit::Minute;

const CLERIC_2014: &[&str] = &["bard", "cleric", "druid", "paladin", "ranger"];
const CLERIC_2024_DETECT: &[&str] = &[
    "bard", "cleric", "druid", "paladin", "ranger", "sorcerer", "warlock", "wizard",
];
const SORCERER_WIZARD: &[&str] = &["sorcerer", "wizard"];
const CLERIC_PALADIN: &[&str] = &["cleric", "paladin"];
const BARD_SORCERER_WIZARD: &[&str] = &["bard", "sorcerer", "wizard"];
const BARD_SORCERER_WARLOCK_WIZARD: &[&str] = &["bard", "sorcerer", "warlock", "wizard"];
const CLERIC_ONLY: &[&str] = &["cleric"];
const BARD_CLERIC_DRUID: &[&str] = &["bard", "cleric", "druid"];
const CLERIC_DRUID: &[&str] = &["cleric", "druid"];
const BARD_CLERIC_DRUID_SORCERER_WIZARD: &[&str] =
    &["bard", "cleric", "druid", "sorcerer", "wizard"];
const CLERIC_DRUID_RANGER_SORCERER_WIZARD: &[&str] =
    &["cleric", "druid", "ranger", "sorcerer", "wizard"];
const DRUID_SORCERER_WIZARD: &[&str] = &["druid", "sorcerer", "wizard"];
const CLERIC_DRUID_SORCERER_WIZARD: &[&str] = &["cleric", "druid", "sorcerer", "wizard"];
const BARD_DRUID_SORCERER_WIZARD: &[&str] = &["bard", "druid", "sorcerer", "wizard"];
const DRUID_ONLY: &[&str] = &["druid"];

const EXPECTED_2014: &[Expectation] = &[
    Expectation {
        id: "fire-bolt",
        level: 0,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "120 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "shocking-grasp",
        level: 0,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "sacred-flame",
        level: 0,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "magic-missile",
        level: 1,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "120 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "shield",
        level: 1,
        school: ABJURATION,
        unit: REACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "1 round",
    },
    Expectation {
        id: "cure-wounds",
        level: 1,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_2014,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "bless",
        level: 1,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A sprinkling of holy water.", None, false)),
        ritual: false,
        classes: CLERIC_PALADIN,
        range_text: "30 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "sanctuary",
        level: 1,
        school: ABJURATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A small silver mirror.", None, false)),
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "30 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "sleep",
        level: 1,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "A pinch of fine sand, rose petals, or a cricket.",
            None,
            false,
        )),
        ritual: false,
        classes: BARD_SORCERER_WIZARD,
        range_text: "90 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "detect-magic",
        level: 1,
        school: DIVINATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: true,
        classes: &[
            "bard", "cleric", "druid", "paladin", "ranger", "sorcerer", "wizard",
        ],
        range_text: "Self",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "mage-hand",
        level: 0,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "30 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "minor-illusion",
        level: 0,
        school: ILLUSION,
        unit: ACTION,
        verbal: false,
        somatic: true,
        material: Some(("A bit of fleece.", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "30 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "guidance",
        level: 0,
        school: DIVINATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_DRUID,
        range_text: "Touch",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "mending",
        level: 0,
        school: TRANSMUTATION,
        unit: MINUTE,
        verbal: true,
        somatic: true,
        material: Some(("Two lodestones.", None, false)),
        ritual: false,
        classes: BARD_CLERIC_DRUID_SORCERER_WIZARD,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "healing-word",
        level: 1,
        school: EVOCATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: BARD_CLERIC_DRUID,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "command",
        level: 1,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: CLERIC_PALADIN,
        range_text: "60 feet",
        duration_text: "1 round",
    },
    Expectation {
        id: "mage-armor",
        level: 1,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A piece of cured leather.", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Touch",
        duration_text: "8 hours",
    },
    Expectation {
        id: "counterspell",
        level: 3,
        school: ABJURATION,
        unit: CastingUnit::Reaction,
        verbal: false,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "burning-hands",
        level: 1,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "thunderwave",
        level: 1,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: BARD_DRUID_SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "fireball",
        level: 3,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A tiny ball of bat guano and sulfur.", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "150 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "lightning-bolt",
        level: 3,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "A bit of fur and a rod of amber, crystal, or glass.",
            None,
            false,
        )),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "eldritch-blast",
        level: 0,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["warlock"],
        range_text: "120 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "ray-of-frost",
        level: 0,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "chill-touch",
        level: 0,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "120 feet",
        duration_text: "1 round",
    },
    Expectation {
        id: "vicious-mockery",
        level: 0,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: &["bard"],
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "poison-spray",
        level: 0,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["druid", "sorcerer", "warlock", "wizard"],
        range_text: "10 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "produce-flame",
        level: 0,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "Self",
        duration_text: "10 minutes",
    },
    Expectation {
        id: "acid-splash",
        level: 0,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "guiding-bolt",
        level: 1,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "120 feet",
        duration_text: "1 round",
    },
    Expectation {
        id: "inflict-wounds",
        level: 1,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "bane",
        level: 1,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A drop of blood.", None, false)),
        ritual: false,
        classes: &["bard", "cleric"],
        range_text: "30 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "faerie-fire",
        level: 1,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "60 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "shield-of-faith",
        level: 1,
        school: ABJURATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "A small parchment with a bit of holy text written on it.",
            None,
            false,
        )),
        ritual: false,
        classes: CLERIC_PALADIN,
        range_text: "60 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "hellish-rebuke",
        level: 1,
        school: EVOCATION,
        unit: REACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["warlock"],
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "false-life",
        level: 1,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "A small amount of alcohol or distilled spirits.",
            None,
            false,
        )),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "1 hour",
    },
    Expectation {
        id: "divine-favor",
        level: 1,
        school: EVOCATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["paladin"],
        range_text: "Self",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "shatter",
        level: 2,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A burst of mica.", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "scorching-ray",
        level: 2,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "120 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "acid-arrow",
        level: 2,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("Powdered rhubarb leaf and an adder's stomach.", None, false)),
        ritual: false,
        classes: &["wizard"],
        range_text: "90 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "hold-person",
        level: 2,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A small, straight piece of iron.", None, false)),
        ritual: false,
        classes: &["bard", "cleric", "druid", "sorcerer", "warlock", "wizard"],
        range_text: "60 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "web",
        level: 2,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A bit of spiderweb.", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "Up to 1 hour",
    },
    Expectation {
        id: "aid",
        level: 2,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A tiny strip of white cloth.", None, false)),
        ritual: false,
        classes: CLERIC_PALADIN,
        range_text: "30 feet",
        duration_text: "8 hours",
    },
    Expectation {
        id: "misty-step",
        level: 2,
        school: CONJURATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "Self",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "spiritual-weapon",
        level: 2,
        school: EVOCATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "60 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "mass-healing-word",
        level: 3,
        school: EVOCATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "revivify",
        level: 3,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "Diamonds worth 300gp, which the spell consumes.",
            Some(300),
            true,
        )),
        ritual: false,
        classes: CLERIC_PALADIN,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "moonbeam",
        level: 2,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "several seeds of any moonseed plant and a piece of opalescent feldspar",
            None,
            false,
        )),
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "120 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "spirit-guardians",
        level: 3,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a holy symbol", None, false)),
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "Self",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "spike-growth",
        level: 2,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "seven sharp thorns or seven small twigs, each sharpened to a point",
            None,
            false,
        )),
        ritual: false,
        classes: &["druid", "ranger"],
        range_text: "150 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "wall-of-fire",
        level: 4,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a small piece of phosphorus", None, false)),
        ritual: false,
        classes: &["druid", "sorcerer", "wizard"],
        range_text: "120 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "cone-of-cold",
        level: 5,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A small crystal or glass cone.", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "greater-invisibility",
        level: 4,
        school: ILLUSION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: BARD_SORCERER_WIZARD,
        range_text: "Touch",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "protection-from-energy",
        level: 3,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_DRUID_RANGER_SORCERER_WIZARD,
        range_text: "Touch",
        duration_text: "Up to 1 hour",
    },
    Expectation {
        id: "hold-monster",
        level: 5,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A small piece of iron.", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "90 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "dispel-magic",
        level: 3,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &[
            "bard", "cleric", "druid", "paladin", "sorcerer", "warlock", "wizard",
        ],
        range_text: "120 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "fear",
        level: 3,
        school: ILLUSION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A white feather or the heart of a hen.", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "Self",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "hypnotic-pattern",
        level: 3,
        school: ILLUSION,
        unit: ACTION,
        verbal: false,
        somatic: true,
        material: Some((
            "A glowing stick of incense or a crystal vial filled with phosphorescent material.",
            None,
            false,
        )),
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "120 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "blight",
        level: 4,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["druid", "sorcerer", "warlock", "wizard"],
        range_text: "30 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "slow",
        level: 3,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A drop of molasses.", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "120 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "mass-cure-wounds",
        level: 5,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: BARD_CLERIC_DRUID,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "flame-strike",
        level: 5,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("Pinch of sulfur.", None, false)),
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "stoneskin",
        level: 4,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "Diamond dust worth 100 gp, which the spell consumes.",
            Some(100),
            true,
        )),
        ritual: false,
        classes: &["druid", "ranger", "sorcerer", "wizard"],
        range_text: "Touch",
        duration_text: "Up to 1 hour",
    },
    Expectation {
        id: "vampiric-touch",
        level: 3,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["warlock", "wizard"],
        range_text: "Self",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "greater-restoration",
        level: 5,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "Diamond dust worth at least 100gp, which the spell consumes.",
            Some(100),
            true,
        )),
        ritual: false,
        classes: BARD_CLERIC_DRUID,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "stinking-cloud",
        level: 3,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a rotten egg or several skunk cabbage leaves", None, false)),
        ritual: false,
        classes: &["bard", "sorcerer", "wizard"],
        range_text: "90 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "sleet-storm",
        level: 3,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a pinch of dust and a few drops of water", None, false)),
        ritual: false,
        classes: &["druid", "sorcerer", "wizard"],
        range_text: "150 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "black-tentacles",
        level: 4,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "a piece of tentacle from a giant octopus or a giant squid",
            None,
            false,
        )),
        ritual: false,
        classes: &["wizard"],
        range_text: "90 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "cloudkill",
        level: 5,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["sorcerer", "wizard"],
        range_text: "120 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "insect-plague",
        level: 5,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "a few grains of sugar, some kernels of grain, and a smear of fat",
            None,
            false,
        )),
        ritual: false,
        classes: &["cleric", "druid", "sorcerer"],
        range_text: "300 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "ice-storm",
        level: 4,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a pinch of dust and a few drops of water", None, false)),
        ritual: false,
        classes: &["druid", "sorcerer", "wizard"],
        range_text: "300 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "guardian-of-faith",
        level: 4,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: &["cleric"],
        range_text: "30 feet",
        duration_text: "8 hours",
    },
    Expectation {
        id: "plant-growth",
        level: 3,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["bard", "druid", "ranger"],
        range_text: "150 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "wind-wall",
        level: 3,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A tiny fan and a feather of exotic origin.", None, false)),
        ritual: false,
        classes: &["druid", "ranger"],
        range_text: "120 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "wall-of-force",
        level: 5,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "A pinch of powder made by crushing a clear gemstone.",
            None,
            false,
        )),
        ritual: false,
        classes: &["wizard"],
        range_text: "120 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "wall-of-stone",
        level: 5,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A small block of granite.", None, false)),
        ritual: false,
        classes: DRUID_SORCERER_WIZARD,
        range_text: "120 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "antilife-shell",
        level: 5,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "Self",
        duration_text: "Up to 1 hour",
    },
    // B4a: L6-9 instant spells.
    Expectation {
        id: "circle-of-death",
        level: 6,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "The powder of a crushed black pearl worth at least 500 gp.",
            Some(500),
            false,
        )),
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "150 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "disintegrate",
        level: 6,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A lodestone and a pinch of dust.", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "freezing-sphere",
        level: 6,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A small crystal sphere.", None, false)),
        ritual: false,
        classes: &["wizard"],
        range_text: "300 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "heal",
        level: 6,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_DRUID,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "finger-of-death",
        level: 7,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "fire-storm",
        level: 7,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["cleric", "druid", "sorcerer"],
        range_text: "150 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "sunburst",
        level: 8,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("Fire and a piece of sunstone.", None, false)),
        ritual: false,
        classes: &["druid", "sorcerer", "wizard"],
        range_text: "150 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "meteor-swarm",
        level: 9,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "1 mile",
        duration_text: "Instantaneous",
    },
    // B4b: L6-9 persistent zone and wall spells.
    Expectation {
        id: "blade-barrier",
        level: 6,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "90 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "wall-of-ice",
        level: 6,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A small piece of quartz.", None, false)),
        ritual: false,
        classes: &["wizard"],
        range_text: "120 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "wall-of-thorns",
        level: 6,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A handful of thorns.", None, false)),
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "120 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "incendiary-cloud",
        level: 8,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "150 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "harm",
        level: 6,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "divine-word",
        level: 7,
        school: EVOCATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "30 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "regenerate",
        level: 7,
        school: TRANSMUTATION,
        unit: MINUTE,
        verbal: true,
        somatic: true,
        material: Some(("A prayer wheel and holy water.", None, false)),
        ritual: false,
        classes: BARD_CLERIC_DRUID,
        range_text: "Touch",
        duration_text: "1 hour",
    },
    Expectation {
        id: "power-word-stun",
        level: 8,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "power-word-kill",
        level: 9,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "chain-lightning",
        level: 6,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "A bit of fur; a piece of amber, glass, or a crystal rod; and three silver pins.",
            None,
            false,
        )),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "150 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "delayed-blast-fireball",
        level: 7,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A tiny ball of bat guano and sulfur.", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "150 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "sunbeam",
        level: 6,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A magnifying glass.", None, false)),
        ritual: false,
        classes: DRUID_SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "eyebite",
        level: 6,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "Self",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "call-lightning",
        level: 3,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "120 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "blur",
        level: 2,
        school: ILLUSION,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "invisibility",
        level: 2,
        school: ILLUSION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("An eyelash encased in gum arabic.", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "Touch",
        duration_text: "Up to 1 hour",
    },
    Expectation {
        id: "longstrider",
        level: 1,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A pinch of dirt.", None, false)),
        ritual: false,
        classes: &["bard", "druid", "ranger", "wizard"],
        range_text: "Touch",
        duration_text: "1 hour",
    },
    Expectation {
        id: "blindness-deafness",
        level: 2,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: &["bard", "cleric", "sorcerer", "wizard"],
        range_text: "30 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "heroism",
        level: 1,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["bard", "paladin"],
        range_text: "Touch",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "entangle",
        level: 1,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "90 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "grease",
        level: 1,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A bit of pork rind or butter.", None, false)),
        ritual: false,
        classes: &["wizard"],
        range_text: "60 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "barkskin",
        level: 2,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A handful of oak bark.", None, false)),
        ritual: false,
        classes: &["druid", "ranger"],
        range_text: "Touch",
        duration_text: "Up to 1 hour",
    },
    Expectation {
        id: "beacon-of-hope",
        level: 3,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "30 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "death-ward",
        level: 4,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_PALADIN,
        range_text: "Touch",
        duration_text: "8 hours",
    },
    Expectation {
        id: "fire-shield",
        level: 4,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A little phosphorus or a firefly.", None, false)),
        ritual: false,
        classes: &["wizard"],
        range_text: "Self",
        duration_text: "10 minutes",
    },
    Expectation {
        id: "freedom-of-movement",
        level: 4,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "A leather strap, bound around the arm or a similar appendage.",
            None,
            false,
        )),
        ritual: false,
        classes: &["bard", "cleric", "druid", "ranger"],
        range_text: "Touch",
        duration_text: "1 hour",
    },
    Expectation {
        id: "magic-weapon",
        level: 2,
        school: TRANSMUTATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["paladin", "wizard"],
        range_text: "Touch",
        duration_text: "Up to 1 hour",
    },
    Expectation {
        id: "ray-of-enfeeblement",
        level: 2,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["warlock", "wizard"],
        range_text: "60 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "haste",
        level: 3,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A shaving of licorice root.", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "30 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "protection-from-evil-and-good",
        level: 1,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "Holy water or powdered silver and iron, which the spell consumes.",
            None,
            true,
        )),
        ritual: false,
        classes: &["cleric", "paladin", "warlock", "wizard"],
        range_text: "Touch",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "hunters-mark",
        level: 1,
        school: DIVINATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: &["ranger"],
        range_text: "90 feet",
        duration_text: "Up to 1 hour",
    },
    Expectation {
        id: "enhance-ability",
        level: 2,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("Fur or a feather from a beast.", None, false)),
        ritual: false,
        classes: &["bard", "cleric", "druid", "sorcerer"],
        range_text: "Touch",
        duration_text: "Up to 1 hour",
    },
    Expectation {
        id: "pass-without-trace",
        level: 2,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "Ashes from a burned leaf of mistletoe and a sprig of spruce.",
            None,
            false,
        )),
        ritual: false,
        classes: &["druid", "ranger"],
        range_text: "Self",
        duration_text: "Up to 1 hour",
    },
    Expectation {
        id: "lesser-restoration",
        level: 2,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_2014,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "darkness",
        level: 2,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: Some(("Bat fur and a drop of pitch or piece of coal.", None, false)),
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "60 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "silence",
        level: 2,
        school: ILLUSION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: true,
        classes: &["bard", "cleric", "ranger"],
        range_text: "120 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "fly",
        level: 3,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A wing feather from any bird.", None, false)),
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "Touch",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "dimension-door",
        level: 4,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "500 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "expeditious-retreat",
        level: 1,
        school: TRANSMUTATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "Self",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "jump",
        level: 1,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A grasshopper's hind leg.", None, false)),
        ritual: false,
        classes: &["druid", "ranger", "sorcerer", "wizard"],
        range_text: "Touch",
        duration_text: "1 minute",
    },
    Expectation {
        id: "spare-the-dying",
        level: 0,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "enlarge-reduce",
        level: 2,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A pinch iron powder.", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "30 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "mirror-image",
        level: 2,
        school: ILLUSION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "Self",
        duration_text: "1 minute",
    },
    Expectation {
        id: "feather-fall",
        level: 1,
        school: TRANSMUTATION,
        unit: REACTION,
        verbal: true,
        somatic: false,
        material: Some(("A small feather or a piece of down.", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "spider-climb",
        level: 2,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A drop of bitumen and a spider.", None, false)),
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "Touch",
        duration_text: "Up to 1 hour",
    },
    Expectation {
        id: "warding-bond",
        level: 2,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "A pair of platinum rings worth at least 50gp each, which you and the target must wear for the duration.",
            Some(50),
            false,
        )),
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "Touch",
        duration_text: "1 hour",
    },
    Expectation {
        id: "banishment",
        level: 4,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("An item distasteful to the target.", None, false)),
        ritual: false,
        classes: &["cleric", "paladin", "sorcerer", "warlock", "wizard"],
        range_text: "60 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "globe-of-invulnerability",
        level: 6,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "A glass or crystal bead that shatters when the spell ends.",
            None,
            false,
        )),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "shillelagh",
        level: 0,
        school: TRANSMUTATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "Mistletoe, a shamrock leaf, and a club or quarterstaff.",
            None,
            false,
        )),
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "Touch",
        duration_text: "1 minute",
    },
    Expectation {
        id: "heat-metal",
        level: 2,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A piece of iron and a flame.", None, false)),
        ritual: false,
        classes: &["bard", "druid"],
        range_text: "60 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "bestow-curse",
        level: 3,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["bard", "cleric", "wizard"],
        range_text: "Touch",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "confusion",
        level: 4,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("Three walnut shells.", None, false)),
        ritual: false,
        classes: BARD_DRUID_SORCERER_WIZARD,
        range_text: "90 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "resilient-sphere",
        level: 4,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "A hemispherical piece of clear crystal and a matching hemispherical piece of gum arabic.",
            None,
            false,
        )),
        ritual: false,
        classes: &["wizard"],
        range_text: "30 feet",
        duration_text: "Up to 1 minute",
    },
];

const EXPECTED_2024: &[Expectation] = &[
    Expectation {
        id: "mending",
        level: 0,
        school: TRANSMUTATION,
        unit: MINUTE,
        verbal: true,
        somatic: true,
        material: Some(("two lodestones", None, false)),
        ritual: false,
        classes: BARD_CLERIC_DRUID_SORCERER_WIZARD,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "fire-bolt",
        level: 0,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "120 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "shocking-grasp",
        level: 0,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "sacred-flame",
        level: 0,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "magic-missile",
        level: 1,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "120 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "shield",
        level: 1,
        school: ABJURATION,
        unit: REACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "1 round",
    },
    Expectation {
        id: "cure-wounds",
        level: 1,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_2014,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "bless",
        level: 1,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a Holy Symbol worth 5+ GP", Some(5), false)),
        ritual: false,
        classes: CLERIC_PALADIN,
        range_text: "30 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "sanctuary",
        level: 1,
        school: ABJURATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a shard of glass from a mirror", None, false)),
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "30 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "sleep",
        level: 1,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a pinch of sand or rose petals", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "detect-magic",
        level: 1,
        school: DIVINATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: true,
        classes: CLERIC_2024_DETECT,
        range_text: "Self",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "mage-hand",
        level: 0,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "30 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "minor-illusion",
        level: 0,
        school: ILLUSION,
        unit: ACTION,
        verbal: false,
        somatic: true,
        material: Some(("a bit of fleece", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "30 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "burning-hands",
        level: 1,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "fireball",
        level: 3,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a ball of bat guano and sulfur", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "150 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "lightning-bolt",
        level: 3,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a bit of fur and a crystal rod", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "moonbeam",
        level: 2,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a moonseed leaf", None, false)),
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "120 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "spirit-guardians",
        level: 3,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a prayer scroll", None, false)),
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "Self",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "spike-growth",
        level: 2,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("seven thorns", None, false)),
        ritual: false,
        classes: &["druid", "ranger"],
        range_text: "150 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "wall-of-fire",
        level: 4,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a piece of charcoal", None, false)),
        ritual: false,
        classes: &["druid", "sorcerer", "wizard"],
        range_text: "120 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "cone-of-cold",
        level: 5,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a small crystal or glass cone", None, false)),
        ritual: false,
        classes: DRUID_SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "greater-invisibility",
        level: 4,
        school: ILLUSION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: BARD_SORCERER_WIZARD,
        range_text: "Touch",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "protection-from-energy",
        level: 3,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_DRUID_RANGER_SORCERER_WIZARD,
        range_text: "Touch",
        duration_text: "up to 1 hour",
    },
    Expectation {
        id: "hold-monster",
        level: 5,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a straight piece of iron", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "90 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "thunderwave",
        level: 1,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: BARD_DRUID_SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "counterspell",
        level: 3,
        school: ABJURATION,
        unit: CastingUnit::Reaction,
        verbal: false,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "healing-word",
        level: 1,
        school: ABJURATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: BARD_CLERIC_DRUID,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "guidance",
        level: 0,
        school: DIVINATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_DRUID,
        range_text: "Touch",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "command",
        level: 1,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: &["bard", "cleric", "paladin"],
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "mage-armor",
        level: 1,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a piece of cured leather", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Touch",
        duration_text: "8 hours",
    },
    Expectation {
        id: "eldritch-blast",
        level: 0,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["warlock"],
        range_text: "120 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "ray-of-frost",
        level: 0,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "chill-touch",
        level: 0,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "vicious-mockery",
        level: 0,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: &["bard"],
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "poison-spray",
        level: 0,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["druid", "sorcerer", "warlock", "wizard"],
        range_text: "30 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "produce-flame",
        level: 0,
        school: CONJURATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "Self",
        duration_text: "10 minutes",
    },
    Expectation {
        id: "acid-splash",
        level: 0,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "guiding-bolt",
        level: 1,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "120 feet",
        duration_text: "1 round",
    },
    Expectation {
        id: "inflict-wounds",
        level: 1,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "bane",
        level: 1,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a drop of blood", None, false)),
        ritual: false,
        classes: &["bard", "cleric", "warlock"],
        range_text: "30 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "faerie-fire",
        level: 1,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: &["bard", "druid"],
        range_text: "60 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "shield-of-faith",
        level: 1,
        school: ABJURATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a prayer scroll", None, false)),
        ritual: false,
        classes: CLERIC_PALADIN,
        range_text: "60 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "hellish-rebuke",
        level: 1,
        school: EVOCATION,
        unit: REACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["warlock"],
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "ray-of-sickness",
        level: 1,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "false-life",
        level: 1,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a drop of alcohol", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "divine-favor",
        level: 1,
        school: TRANSMUTATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["paladin"],
        range_text: "Self",
        duration_text: "1 minute",
    },
    Expectation {
        id: "shatter",
        level: 2,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a chip of mica", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "scorching-ray",
        level: 2,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "120 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "acid-arrow",
        level: 2,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("powdered rhubarb leaf", None, false)),
        ritual: false,
        classes: &["wizard"],
        range_text: "90 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "hold-person",
        level: 2,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a straight piece of iron", None, false)),
        ritual: false,
        classes: &["bard", "cleric", "druid", "sorcerer", "warlock", "wizard"],
        range_text: "60 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "web",
        level: 2,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a bit of spiderweb", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "Up to 1 hour",
    },
    Expectation {
        id: "aid",
        level: 2,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a strip of white cloth", None, false)),
        ritual: false,
        classes: CLERIC_2014,
        range_text: "30 feet",
        duration_text: "8 hours",
    },
    Expectation {
        id: "misty-step",
        level: 2,
        school: CONJURATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "Self",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "spiritual-weapon",
        level: 2,
        school: EVOCATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "60 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "mass-healing-word",
        level: 3,
        school: ABJURATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: &["bard", "cleric"],
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "revivify",
        level: 3,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "a diamond worth 300+ GP, which the spell consumes",
            Some(300),
            true,
        )),
        ritual: false,
        classes: &["cleric", "druid", "paladin", "ranger"],
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "dispel-magic",
        level: 3,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &[
            "bard", "cleric", "druid", "paladin", "ranger", "sorcerer", "warlock", "wizard",
        ],
        range_text: "120 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "fear",
        level: 3,
        school: ILLUSION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a white feather", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "Self",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "hypnotic-pattern",
        level: 3,
        school: ILLUSION,
        unit: ACTION,
        verbal: false,
        somatic: true,
        material: Some(("a pinch of confetti", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "120 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "blight",
        level: 4,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["druid", "sorcerer", "warlock", "wizard"],
        range_text: "30 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "slow",
        level: 3,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a drop of molasses", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WIZARD,
        range_text: "120 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "mass-cure-wounds",
        level: 5,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: BARD_CLERIC_DRUID,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "flame-strike",
        level: 5,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a pinch of sulfur", None, false)),
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "stoneskin",
        level: 4,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "diamond dust worth 100+ GP, which the spell consumes",
            Some(100),
            true,
        )),
        ritual: false,
        classes: &["druid", "ranger", "sorcerer", "wizard"],
        range_text: "Touch",
        duration_text: "up to 1 hour",
    },
    Expectation {
        id: "vampiric-touch",
        level: 3,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "Self",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "greater-restoration",
        level: 5,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "diamond dust worth 100+ GP, which the spell consumes",
            Some(100),
            true,
        )),
        ritual: false,
        classes: CLERIC_2014,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "stinking-cloud",
        level: 3,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a rotten egg", None, false)),
        ritual: false,
        classes: &["bard", "sorcerer", "wizard"],
        range_text: "90 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "sleet-storm",
        level: 3,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a miniature umbrella", None, false)),
        ritual: false,
        classes: &["druid", "sorcerer", "wizard"],
        range_text: "150 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "black-tentacles",
        level: 4,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a tentacle", None, false)),
        ritual: false,
        classes: &["wizard"],
        range_text: "90 feet",
        duration_text: "Up to 1 minute",
    },
    Expectation {
        id: "cloudkill",
        level: 5,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["sorcerer", "wizard"],
        range_text: "120 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "insect-plague",
        level: 5,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a locust", None, false)),
        ritual: false,
        classes: &["cleric", "druid", "sorcerer"],
        range_text: "300 feet",
        duration_text: "Up to 10 minutes",
    },
    Expectation {
        id: "ice-storm",
        level: 4,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a mitten", None, false)),
        ritual: false,
        classes: &["druid", "sorcerer", "wizard"],
        range_text: "300 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "guardian-of-faith",
        level: 4,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: &["cleric"],
        range_text: "30 feet",
        duration_text: "8 hours",
    },
    Expectation {
        id: "plant-growth",
        level: 3,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["bard", "druid", "ranger"],
        range_text: "150 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "wind-wall",
        level: 3,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a fan and a feather", None, false)),
        ritual: false,
        classes: &["druid", "ranger"],
        range_text: "120 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "wall-of-force",
        level: 5,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a shard of glass", None, false)),
        ritual: false,
        classes: &["wizard"],
        range_text: "120 feet",
        duration_text: "up to 10 minutes",
    },
    Expectation {
        id: "wall-of-stone",
        level: 5,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a cube of granite", None, false)),
        ritual: false,
        classes: DRUID_SORCERER_WIZARD,
        range_text: "120 feet",
        duration_text: "up to 10 minutes",
    },
    Expectation {
        id: "antilife-shell",
        level: 5,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "Self",
        duration_text: "up to 1 hour",
    },
    // B4a: L6-9 instant spells.
    Expectation {
        id: "circle-of-death",
        level: 6,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "the powder of a crushed black pearl worth 500+ GP",
            Some(500),
            false,
        )),
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "150 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "disintegrate",
        level: 6,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a lodestone and dust", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "freezing-sphere",
        level: 6,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a miniature crystal sphere", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "300 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "heal",
        level: 6,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_DRUID,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "finger-of-death",
        level: 7,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "fire-storm",
        level: 7,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["cleric", "druid", "sorcerer"],
        range_text: "150 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "sunburst",
        level: 8,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a piece of sunstone", None, false)),
        ritual: false,
        classes: &["cleric", "druid", "sorcerer", "wizard"],
        range_text: "150 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "meteor-swarm",
        level: 9,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "1 mile",
        duration_text: "Instantaneous",
    },
    // B4b: L6-9 persistent zone and wall spells.
    Expectation {
        id: "blade-barrier",
        level: 6,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "90 feet",
        duration_text: "up to 10 minutes",
    },
    Expectation {
        id: "wall-of-ice",
        level: 6,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a piece of quartz", None, false)),
        ritual: false,
        classes: &["wizard"],
        range_text: "120 feet",
        duration_text: "up to 10 minutes",
    },
    Expectation {
        id: "wall-of-thorns",
        level: 6,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a handful of thorns", None, false)),
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "120 feet",
        duration_text: "up to 10 minutes",
    },
    Expectation {
        id: "incendiary-cloud",
        level: 8,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: DRUID_SORCERER_WIZARD,
        range_text: "150 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "harm",
        level: 6,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "divine-word",
        level: 7,
        school: EVOCATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "30 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "regenerate",
        level: 7,
        school: TRANSMUTATION,
        unit: MINUTE,
        verbal: true,
        somatic: true,
        material: Some(("a prayer wheel", None, false)),
        ritual: false,
        classes: BARD_CLERIC_DRUID,
        range_text: "Touch",
        duration_text: "1 hour",
    },
    Expectation {
        id: "power-word-stun",
        level: 8,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "power-word-kill",
        level: 9,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "60 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "chain-lightning",
        level: 6,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("three silver pins", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "150 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "delayed-blast-fireball",
        level: 7,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a ball of bat guano and sulfur", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "150 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "sunbeam",
        level: 6,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a magnifying glass", None, false)),
        ritual: false,
        classes: CLERIC_DRUID_SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "eyebite",
        level: 6,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "Self",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "call-lightning",
        level: 3,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "120 feet",
        duration_text: "up to 10 minutes",
    },
    Expectation {
        id: "blur",
        level: 2,
        school: ILLUSION,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "invisibility",
        level: 2,
        school: ILLUSION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("An eyelash encased in gum arabic.", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "Touch",
        duration_text: "up to 1 hour",
    },
    Expectation {
        id: "longstrider",
        level: 1,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("A pinch of dirt.", None, false)),
        ritual: false,
        classes: &["bard", "druid", "ranger", "wizard"],
        range_text: "Touch",
        duration_text: "1 hour",
    },
    Expectation {
        id: "blindness-deafness",
        level: 2,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: &["bard", "cleric", "sorcerer", "wizard"],
        range_text: "120 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "heroism",
        level: 1,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["bard", "paladin"],
        range_text: "Touch",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "entangle",
        level: 1,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["druid", "ranger"],
        range_text: "90 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "grease",
        level: 1,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a bit of pork rind or butter", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "barkskin",
        level: 2,
        school: TRANSMUTATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a handful of bark", None, false)),
        ritual: false,
        classes: &["druid", "ranger"],
        range_text: "Touch",
        duration_text: "1 hour",
    },
    Expectation {
        id: "beacon-of-hope",
        level: 3,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_ONLY,
        range_text: "30 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "death-ward",
        level: 4,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_PALADIN,
        range_text: "Touch",
        duration_text: "8 hours",
    },
    Expectation {
        id: "fire-shield",
        level: 4,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a bit of phosphorus or a firefly", None, false)),
        ritual: false,
        classes: DRUID_SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "10 minutes",
    },
    Expectation {
        id: "freedom-of-movement",
        level: 4,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a leather strap", None, false)),
        ritual: false,
        classes: &["bard", "cleric", "druid", "ranger"],
        range_text: "Touch",
        duration_text: "1 hour",
    },
    Expectation {
        id: "magic-weapon",
        level: 2,
        school: TRANSMUTATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["paladin", "ranger", "sorcerer", "wizard"],
        range_text: "Touch",
        duration_text: "1 hour",
    },
    Expectation {
        id: "ray-of-enfeeblement",
        level: 2,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["warlock", "wizard"],
        range_text: "60 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "haste",
        level: 3,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a shaving of licorice root", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "30 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "protection-from-evil-and-good",
        level: 1,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "a flask of Holy Water worth 25+, GP, which the spell consumes",
            None,
            true,
        )),
        ritual: false,
        classes: &["cleric", "druid", "paladin", "warlock", "wizard"],
        range_text: "Touch",
        duration_text: "Concentration up to 10 minutes",
    },
    Expectation {
        id: "hunters-mark",
        level: 1,
        school: DIVINATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: &["ranger"],
        range_text: "90 feet",
        duration_text: "up to 1 hour",
    },
    Expectation {
        id: "enhance-ability",
        level: 2,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("fur or a feather", None, false)),
        ritual: false,
        classes: &["bard", "cleric", "druid", "ranger", "sorcerer", "wizard"],
        range_text: "Touch",
        duration_text: "up to 1 hour",
    },
    Expectation {
        id: "pass-without-trace",
        level: 2,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("ashes from burned mistletoe", None, false)),
        ritual: false,
        classes: &["druid", "ranger"],
        range_text: "Self",
        duration_text: "up to 1 hour",
    },
    Expectation {
        id: "lesser-restoration",
        level: 2,
        school: ABJURATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_2014,
        range_text: "Touch",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "darkness",
        level: 2,
        school: EVOCATION,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: Some(("bat fur and a piece of coal", None, false)),
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "60 feet",
        duration_text: "up to 10 minutes",
    },
    Expectation {
        id: "silence",
        level: 2,
        school: ILLUSION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: true,
        classes: &["bard", "cleric", "ranger"],
        range_text: "120 feet",
        duration_text: "up to 10 minutes",
    },
    Expectation {
        id: "fly",
        level: 3,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a feather", None, false)),
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "Touch",
        duration_text: "up to 10 minutes",
    },
    Expectation {
        id: "dimension-door",
        level: 4,
        school: CONJURATION,
        unit: ACTION,
        verbal: true,
        somatic: false,
        material: None,
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "500 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "expeditious-retreat",
        level: 1,
        school: TRANSMUTATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "Self",
        duration_text: "up to 10 minutes",
    },
    Expectation {
        id: "jump",
        level: 1,
        school: TRANSMUTATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a grasshopper's hind leg", None, false)),
        ritual: false,
        classes: &["druid", "ranger", "sorcerer", "wizard"],
        range_text: "Touch",
        duration_text: "1 minute",
    },
    Expectation {
        id: "spare-the-dying",
        level: 0,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: CLERIC_DRUID,
        range_text: "15 feet",
        duration_text: "Instantaneous",
    },
    Expectation {
        id: "enlarge-reduce",
        level: 2,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a pinch of powdered iron", None, false)),
        ritual: false,
        classes: BARD_DRUID_SORCERER_WIZARD,
        range_text: "30 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "mirror-image",
        level: 2,
        school: ILLUSION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: BARD_SORCERER_WARLOCK_WIZARD,
        range_text: "Self",
        duration_text: "1 minute",
    },
    Expectation {
        id: "feather-fall",
        level: 1,
        school: TRANSMUTATION,
        unit: REACTION,
        verbal: true,
        somatic: false,
        material: Some(("a small feather or piece of down", None, false)),
        ritual: false,
        classes: BARD_SORCERER_WIZARD,
        range_text: "60 feet",
        duration_text: "1 minute",
    },
    Expectation {
        id: "spider-climb",
        level: 2,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a drop of bitumen and a spider", None, false)),
        ritual: false,
        classes: &["sorcerer", "warlock", "wizard"],
        range_text: "Touch",
        duration_text: "up to 1 hour",
    },
    Expectation {
        id: "warding-bond",
        level: 2,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some((
            "a pair of platinum rings worth 50+ GP each, which you and the target must wear for the duration",
            Some(50),
            false,
        )),
        ritual: false,
        classes: CLERIC_PALADIN,
        range_text: "Touch",
        duration_text: "1 hour",
    },
    Expectation {
        id: "banishment",
        level: 4,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a pentacle", None, false)),
        ritual: false,
        classes: &["cleric", "paladin", "sorcerer", "warlock", "wizard"],
        range_text: "30 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "globe-of-invulnerability",
        level: 6,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a glass bead", None, false)),
        ritual: false,
        classes: SORCERER_WIZARD,
        range_text: "Self",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "shillelagh",
        level: 0,
        school: TRANSMUTATION,
        unit: BONUS_ACTION,
        verbal: true,
        somatic: true,
        material: Some(("mistletoe", None, false)),
        ritual: false,
        classes: DRUID_ONLY,
        range_text: "Self",
        duration_text: "1 minute",
    },
    Expectation {
        id: "heat-metal",
        level: 2,
        school: TRANSMUTATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a piece of iron and a flame", None, false)),
        ritual: false,
        classes: &["bard", "druid"],
        range_text: "60 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "bestow-curse",
        level: 3,
        school: NECROMANCY,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: None,
        ritual: false,
        classes: &["bard", "cleric", "wizard"],
        range_text: "Touch",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "confusion",
        level: 4,
        school: ENCHANTMENT,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("three nut shells", None, false)),
        ritual: false,
        classes: BARD_DRUID_SORCERER_WIZARD,
        range_text: "90 feet",
        duration_text: "up to 1 minute",
    },
    Expectation {
        id: "resilient-sphere",
        level: 4,
        school: ABJURATION,
        unit: ACTION,
        verbal: true,
        somatic: true,
        material: Some(("a glass sphere", None, false)),
        ritual: false,
        classes: &["wizard"],
        range_text: "30 feet",
        duration_text: "up to 1 minute",
    },
];

#[test]
fn every_handwritten_spell_carries_the_srd_metadata() {
    let y2014 = load(RULES_2014);
    for expected in EXPECTED_2014 {
        assert_expectation(&y2014, expected);
    }
    let y2024 = load(RULES_2024);
    for expected in EXPECTED_2024 {
        assert_expectation(&y2024, expected);
    }
}

#[test]
fn metadata_set_is_exactly_the_handwritten_spells() {
    // 2014: the two TASK-0170 pack samples are shadowed by the legacy
    // `srd-spells.yaml` overlay, so the runtime layer carries settlement
    // metadata only on the handwritten entries and no catalog block.
    let y2014 = load(RULES_2014);
    let mut with_meta: Vec<&str> = y2014
        .abilities
        .ids()
        .filter(|id| {
            y2014
                .abilities
                .get(id)
                .and_then(|a| a.spell.as_ref())
                .is_some()
        })
        .collect();
    with_meta.sort();
    let mut expected: Vec<&str> = EXPECTED_2014.iter().map(|e| e.id).collect();
    expected.sort();
    assert_eq!(with_meta, expected, "2014 metadata set");
    let id = "dispel-magic";
    let ability = y2014.abilities.get(id).expect("2014 handwritten spell");
    assert!(
        ability.spell.is_some() && ability.spell_catalog.is_none(),
        "2014 `{id}` now resolves from handwritten `spells.yaml` with `spell` metadata (D-17)"
    );
    assert!(matches!(ability.effects[0], Effect::DispelMagic(_)));
    let source14 = y2014
        .source_of(combat_sim::content::ItemKind::Ability, id)
        .unwrap_or_else(|| panic!("{id} source"));
    assert!(
        source14.path.ends_with("2014/spells.yaml") || source14.path.ends_with("2014\\spells.yaml"),
        "2014 `{id}` should come from 2014/spells.yaml: {}",
        source14.path.display()
    );

    // 2024: the settlement `spell` block belongs to the handwritten entries
    // only. #373 gives every tracked SRD pack spell a read-only
    // `spell_catalog` instead, so the engine keeps the old casting path.
    let y2024 = load(RULES_2024);
    let mut with_meta: Vec<&str> = y2024
        .abilities
        .ids()
        .filter(|id| {
            y2024
                .abilities
                .get(id)
                .and_then(|a| a.spell.as_ref())
                .is_some()
        })
        .collect();
    with_meta.sort();
    let mut expected: Vec<&str> = EXPECTED_2024.iter().map(|e| e.id).collect();
    expected.sort();
    assert_eq!(with_meta, expected, "2024 settlement metadata set");

    let mut with_catalog: Vec<&str> = y2024
        .abilities
        .ids()
        .filter(|id| {
            y2024
                .abilities
                .get(id)
                .and_then(|a| a.spell_catalog.as_ref())
                .is_some()
        })
        .collect();
    with_catalog.sort();
    // The runtime catalog set is exactly the tracked pack ids minus the ids
    // the hand-written overlay wins. Every catalogued entry must still stay
    // out of the settlement path (`spell` absent).
    let pack_text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../LetsPlay/Rules/combat/2024/srd/srd-5.2.1-spells.pack.json"
    ))
    .expect("read 2024 spell pack");
    let pack: serde_json::Value = serde_json::from_str(&pack_text).expect("parse pack");
    let pack_ids: Vec<&str> = pack["content"]["abilities"]
        .as_array()
        .expect("abilities array")
        .iter()
        .map(|entry| entry["id"].as_str().expect("ability id"))
        .collect();
    let mut expected_catalog: Vec<&str> = pack_ids
        .iter()
        .copied()
        .filter(|id| !EXPECTED_2024.iter().any(|entry| entry.id == *id))
        .collect();
    expected_catalog.sort_unstable();
    assert_eq!(with_catalog, expected_catalog, "2024 catalog metadata set");
    assert!(
        with_catalog.len() + EXPECTED_2024.len() >= 300,
        "2024 catalog + handwritten spells must cover the SRD pack, got {} + {}",
        with_catalog.len(),
        EXPECTED_2024.len()
    );
    for id in &with_catalog {
        let ability = y2024.abilities.get(id).expect("catalog ability");
        assert!(
            ability.spell.is_none(),
            "`{id}` catalog entry must not enter the settlement path"
        );
    }
    let id = "dispel-magic";
    let ability24 = y2024.abilities.get(id).expect("2024 handwritten spell");
    assert!(
        ability24.spell.is_some() && ability24.spell_catalog.is_none(),
        "2024 `{id}` now resolves from handwritten `spells.yaml` with `spell` metadata (D-17)"
    );
    assert!(matches!(ability24.effects[0], Effect::DispelMagic(_)));
    let source24 = y2024
        .source_of(combat_sim::content::ItemKind::Ability, id)
        .unwrap_or_else(|| panic!("{id} source"));
    assert!(
        source24.path.ends_with("2024/spells.yaml") || source24.path.ends_with("2024\\spells.yaml"),
        "2024 `{id}` should come from 2024/spells.yaml: {}",
        source24.path.display()
    );
    let pack_sample = "alarm";
    let sample_src = y2024
        .source_of(combat_sim::content::ItemKind::Ability, pack_sample)
        .unwrap_or_else(|| panic!("{pack_sample} source"));
    assert!(
        sample_src.path.ends_with("srd-5.2.1-spells.pack.json"),
        "{pack_sample} comes from the tracked pack: {}",
        sample_src.path.display()
    );
}

#[test]
fn counterspell_triggers_differ_by_edition() {
    let y2014 = load(RULES_2014);
    let cs14 = ability(&y2014, "counterspell");
    assert_eq!(cs14.triggers.len(), 1);
    let t14 = &cs14.triggers[0];
    assert_eq!(
        t14.on,
        combat_sim::content::schema::TriggerWhen::OnSpellCast
    );
    assert!(t14.reaction);
    let Effect::InterruptSpell(i14) = &t14.effects[0] else {
        panic!("2014 counterspell must use interrupt_spell");
    };
    assert_eq!(i14.auto_max_level, Some(3));
    assert!(i14.scale_with_slot);
    assert!(i14.check.is_some() && i14.save.is_none());
    assert!(!i14.cancel.refund_slot);

    let y2024 = load(RULES_2024);
    let cs24 = ability(&y2024, "counterspell");
    assert_eq!(cs24.triggers.len(), 1);
    let t24 = &cs24.triggers[0];
    assert_eq!(
        t24.on,
        combat_sim::content::schema::TriggerWhen::OnSpellCast
    );
    assert!(t24.reaction);
    let Effect::InterruptSpell(i24) = &t24.effects[0] else {
        panic!("2024 counterspell must use interrupt_spell");
    };
    assert_eq!(i24.auto_max_level, None);
    assert!(!i24.scale_with_slot);
    assert!(i24.save.is_some() && i24.check.is_none());
    assert!(i24.cancel.refund_slot && i24.cancel.clear_turn_marker);
}

fn assert_table(
    actual: &std::collections::BTreeMap<u8, String>,
    expected: &[(u8, &str)],
    what: &str,
) {
    let expected: std::collections::BTreeMap<u8, String> = expected
        .iter()
        .map(|(level, dice)| (*level, dice.to_string()))
        .collect();
    assert_eq!(actual, &expected, "{what}");
}

#[test]
fn upcast_tables_cover_every_slot_level() {
    let y2014 = load(RULES_2014);
    let y2024 = load(RULES_2024);

    // 2014 Cure Wounds: +1d8 per slot above 1st.
    let upcast = spell(&y2014, "cure-wounds").upcast.as_ref().unwrap();
    assert_table(
        &upcast.dice_by_level,
        &[
            (2, "2d8+{spell_mod}"),
            (3, "3d8+{spell_mod}"),
            (4, "4d8+{spell_mod}"),
            (5, "5d8+{spell_mod}"),
            (6, "6d8+{spell_mod}"),
            (7, "7d8+{spell_mod}"),
            (8, "8d8+{spell_mod}"),
            (9, "9d8+{spell_mod}"),
        ],
        "2014 cure-wounds",
    );
    // 2014 Healing Word: +1d4 per slot above 1st.
    let upcast = spell(&y2014, "healing-word").upcast.as_ref().unwrap();
    assert_table(
        &upcast.dice_by_level,
        &[
            (2, "2d4+{spell_mod}"),
            (3, "3d4+{spell_mod}"),
            (4, "4d4+{spell_mod}"),
            (5, "5d4+{spell_mod}"),
            (6, "6d4+{spell_mod}"),
            (7, "7d4+{spell_mod}"),
            (8, "8d4+{spell_mod}"),
            (9, "9d4+{spell_mod}"),
        ],
        "2014 healing-word",
    );

    // 2024 Cure Wounds: +2d8 per slot above 1 (2d8 at 1st, 4d8 at 2nd, ...).
    let upcast = spell(&y2024, "cure-wounds").upcast.as_ref().unwrap();
    assert_table(
        &upcast.dice_by_level,
        &[
            (2, "4d8+{spell_mod}"),
            (3, "6d8+{spell_mod}"),
            (4, "8d8+{spell_mod}"),
            (5, "10d8+{spell_mod}"),
            (6, "12d8+{spell_mod}"),
            (7, "14d8+{spell_mod}"),
            (8, "16d8+{spell_mod}"),
            (9, "18d8+{spell_mod}"),
        ],
        "2024 cure-wounds",
    );
    // 2024 one-shot saves: +1 die step per slot above base.
    assert_table(
        &spell(&y2024, "burning-hands")
            .upcast
            .as_ref()
            .unwrap()
            .dice_by_level,
        &[
            (2, "4d6"),
            (3, "5d6"),
            (4, "6d6"),
            (5, "7d6"),
            (6, "8d6"),
            (7, "9d6"),
            (8, "10d6"),
            (9, "11d6"),
        ],
        "2024 burning-hands",
    );
    for id in ["fireball", "lightning-bolt"] {
        assert_table(
            &spell(&y2024, id).upcast.as_ref().unwrap().dice_by_level,
            &[
                (4, "9d6"),
                (5, "10d6"),
                (6, "11d6"),
                (7, "12d6"),
                (8, "13d6"),
                (9, "14d6"),
            ],
            id,
        );
    }
    assert_table(
        &spell(&y2024, "thunderwave")
            .upcast
            .as_ref()
            .unwrap()
            .dice_by_level,
        &[
            (2, "3d8"),
            (3, "4d8"),
            (4, "5d8"),
            (5, "6d8"),
            (6, "7d8"),
            (7, "8d8"),
            (8, "9d8"),
            (9, "10d8"),
        ],
        "2024 thunderwave",
    );

    // B2b-1: Moonbeam's persistent-area upcast table is a main-dice table in
    // both editions (+1d10 per slot above 2), so it is pinned like Fireball.
    for (registry, label) in [(&y2014, "2014"), (&y2024, "2024")] {
        assert_table(
            &spell(registry, "moonbeam")
                .upcast
                .as_ref()
                .unwrap()
                .dice_by_level,
            &[
                (3, "3d10"),
                (4, "4d10"),
                (5, "5d10"),
                (6, "6d10"),
                (7, "7d10"),
                (8, "8d10"),
                (9, "9d10"),
            ],
            &format!("{label} moonbeam"),
        );
    }

    // B2b-2: Spirit Guardians upcasts +1d8 per slot above 3 in both editions.
    for (registry, label) in [(&y2014, "2014"), (&y2024, "2024")] {
        assert_table(
            &spell(registry, "spirit-guardians")
                .upcast
                .as_ref()
                .unwrap()
                .dice_by_level,
            &[
                (4, "4d8"),
                (5, "5d8"),
                (6, "6d8"),
                (7, "7d8"),
                (8, "8d8"),
                (9, "9d8"),
            ],
            &format!("{label} spirit-guardians"),
        );
    }

    // B4a: L6-9 instant spells with a main-dice table. The edition difference
    // lives only in the data (2014 Circle of Death rolls d6, 2024 d8).
    for (registry, label) in [(&y2014, "2014"), (&y2024, "2024")] {
        let circle_dice = if label == "2014" {
            [(7, "10d6"), (8, "12d6"), (9, "14d6")]
        } else {
            [(7, "10d8"), (8, "12d8"), (9, "14d8")]
        };
        assert_table(
            &spell(registry, "circle-of-death")
                .upcast
                .as_ref()
                .unwrap()
                .dice_by_level,
            &circle_dice,
            &format!("{label} circle-of-death"),
        );
        assert_table(
            &spell(registry, "disintegrate")
                .upcast
                .as_ref()
                .unwrap()
                .dice_by_level,
            &[(7, "13d6+40"), (8, "16d6+40"), (9, "19d6+40")],
            &format!("{label} disintegrate"),
        );
        assert_table(
            &spell(registry, "freezing-sphere")
                .upcast
                .as_ref()
                .unwrap()
                .dice_by_level,
            &[(7, "11d6"), (8, "12d6"), (9, "13d6")],
            &format!("{label} freezing-sphere"),
        );
        assert_table(
            &spell(registry, "heal")
                .upcast
                .as_ref()
                .unwrap()
                .dice_by_level,
            &[(7, "80"), (8, "90"), (9, "100")],
            &format!("{label} heal"),
        );
        // The pack has no "At higher levels" paragraph for these four, so the
        // handwritten layer writes no table and `--slot` stays manual.
        for id in ["finger-of-death", "fire-storm", "sunburst", "meteor-swarm"] {
            assert!(
                spell(registry, id).upcast.is_none(),
                "{label} `{id}` must not carry an upcast table"
            );
        }
    }

    // B4b: L6-9 persistent zones. Only the appear damage scales for Wall of
    // Ice and every 7d8 list for Wall of Thorns; Blade Barrier and Incendiary
    // Cloud have no "At higher levels" paragraph in the pack.
    for (registry, label) in [(&y2014, "2014"), (&y2024, "2024")] {
        assert_table(
            &spell(registry, "wall-of-ice")
                .upcast
                .as_ref()
                .unwrap()
                .dice_by_level,
            &[(7, "12d6"), (8, "14d6"), (9, "16d6")],
            &format!("{label} wall-of-ice"),
        );
        assert_table(
            &spell(registry, "wall-of-thorns")
                .upcast
                .as_ref()
                .unwrap()
                .dice_by_level,
            &[(7, "8d8"), (8, "9d8"), (9, "10d8")],
            &format!("{label} wall-of-thorns"),
        );
        for id in [
            "blade-barrier",
            "incendiary-cloud",
            "harm",
            "divine-word",
            "regenerate",
            "power-word-stun",
            "power-word-kill",
            "sunbeam",
            "eyebite",
        ] {
            assert!(
                spell(registry, id).upcast.is_none(),
                "{label} `{id}` must not carry an upcast table"
            );
        }
        assert_eq!(
            spell(registry, "delayed-blast-fireball")
                .upcast
                .as_ref()
                .expect("delayed-blast-fireball upcast")
                .dice_by_level,
            [(8, "13d6".to_string()), (9, "14d6".to_string())]
                .into_iter()
                .collect(),
            "{label} delayed-blast-fireball upcast"
        );
        let chain_upcast = spell(registry, "chain-lightning")
            .upcast
            .as_ref()
            .expect("chain-lightning upcast");
        assert!(chain_upcast.dice_unchanged);
        assert_eq!(chain_upcast.extra_targets_per_level, Some(1));

        assert_table(
            &spell(registry, "call-lightning")
                .upcast
                .as_ref()
                .unwrap()
                .dice_by_level,
            &[
                (4, "4d10"),
                (5, "5d10"),
                (6, "6d10"),
                (7, "7d10"),
                (8, "8d10"),
                (9, "9d10"),
            ],
            &format!("{label} call-lightning"),
        );

        assert_table(
            &spell(registry, "acid-arrow")
                .upcast
                .as_ref()
                .unwrap()
                .dice_by_level,
            &[
                (3, "5d4"),
                (4, "6d4"),
                (5, "7d4"),
                (6, "8d4"),
                (7, "9d4"),
                (8, "10d4"),
                (9, "11d4"),
            ],
            &format!("{label} acid-arrow"),
        );

        for id in [
            "bless",
            "bane",
            "command",
            "hold-person",
            "hold-monster",
            "magic-missile",
            "scorching-ray",
        ] {
            let upcast = spell(registry, id)
                .upcast
                .as_ref()
                .unwrap_or_else(|| panic!("{label} `{id}` upcast"));
            assert!(
                upcast.dice_unchanged,
                "{label} `{id}` must set dice_unchanged"
            );
            assert_eq!(
                upcast.extra_targets_per_level,
                Some(1),
                "{label} `{id}` must set extra_targets_per_level = 1"
            );
        }
    }

    // Wave B7: False Life upcasts +5 temporary HP per slot level above 1 in both editions.
    assert_table(
        &spell(&y2014, "false-life")
            .upcast
            .as_ref()
            .unwrap()
            .dice_by_level,
        &[
            (2, "1d4+9"),
            (3, "1d4+14"),
            (4, "1d4+19"),
            (5, "1d4+24"),
            (6, "1d4+29"),
            (7, "1d4+34"),
            (8, "1d4+39"),
            (9, "1d4+44"),
        ],
        "2014 false-life",
    );
    assert_table(
        &spell(&y2024, "false-life")
            .upcast
            .as_ref()
            .unwrap()
            .dice_by_level,
        &[
            (2, "2d4+9"),
            (3, "2d4+14"),
            (4, "2d4+19"),
            (5, "2d4+24"),
            (6, "2d4+29"),
            (7, "2d4+34"),
            (8, "2d4+39"),
            (9, "2d4+44"),
        ],
        "2024 false-life",
    );

    // Upcast that is not a main-damage/heal dice table or extra_targets_per_level
    // stays unmodelled: an upcast block without the slot's key fails closed in
    // cast --slot, so pools and persistent areas keep manual handling.
    for (registry, ids) in [
        (&y2014, &["sleep", "mage-armor", "shield", "sanctuary"][..]),
        (&y2024, &["sleep", "sanctuary", "shield"][..]),
    ] {
        for id in ids {
            assert!(
                spell(registry, id).upcast.is_none(),
                "{id} must not carry an upcast block without a dice table"
            );
        }
    }
}

#[test]
fn cantrip_scaling_covers_levels_5_11_17() {
    let y2014 = load(RULES_2014);
    let y2024 = load(RULES_2024);
    for (registry, prefix) in [(&y2014, "2014"), (&y2024, "2024")] {
        assert_table(
            &spell(registry, "fire-bolt")
                .cantrip_scaling
                .as_ref()
                .unwrap()
                .dice_by_character_level,
            &[(5, "2d10"), (11, "3d10"), (17, "4d10")],
            "{prefix} fire-bolt",
        );
        assert_table(
            &spell(registry, "shocking-grasp")
                .cantrip_scaling
                .as_ref()
                .unwrap()
                .dice_by_character_level,
            &[(5, "2d8"), (11, "3d8"), (17, "4d8")],
            "{prefix} shocking-grasp",
        );
        assert_table(
            &spell(registry, "sacred-flame")
                .cantrip_scaling
                .as_ref()
                .unwrap()
                .dice_by_character_level,
            &[(5, "2d8"), (11, "3d8"), (17, "4d8")],
            "{prefix} sacred-flame",
        );
        let eb_attacks = &spell(registry, "eldritch-blast")
            .cantrip_scaling
            .as_ref()
            .expect("eldritch-blast cantrip_scaling")
            .attacks_by_character_level;
        assert_eq!(
            eb_attacks.get(&5),
            Some(&2),
            "{prefix} eldritch-blast level 5"
        );
        assert_eq!(
            eb_attacks.get(&11),
            Some(&3),
            "{prefix} eldritch-blast level 11"
        );
        assert_eq!(
            eb_attacks.get(&17),
            Some(&4),
            "{prefix} eldritch-blast level 17"
        );
        for id in ["mage-hand", "minor-illusion", "guidance", "mending"] {
            // The tracked pack also supplies these ids (e.g. 2024 guidance)
            // without metadata; only handwritten entries are asserted here.
            let Some(entry) = registry.abilities.get(id) else {
                continue;
            };
            if entry.spell.is_none() {
                continue;
            }
            assert!(
                spell(registry, id).cantrip_scaling.is_none(),
                "{prefix} {id} has no damage to scale"
            );
        }
    }
}

#[test]
fn coverage_matrix_has_structured_samples() {
    // attack
    let y2014 = load(RULES_2014);
    let y2024 = load(RULES_2024);
    for registry in [&y2014, &y2024] {
        let Effect::Attack(attack) = &ability(registry, "fire-bolt").effects[0] else {
            panic!("fire-bolt must be an attack sample");
        };
        assert_eq!(attack.damage[0].dice.as_text(), "1d10");
        // auto damage
        let Effect::Damage(missile) = &ability(registry, "magic-missile").effects[0] else {
            panic!("magic-missile must be an auto-damage sample");
        };
        assert_eq!(missile.repeat, 3);
        // heal
        let Effect::Heal(heal) = &ability(registry, "cure-wounds").effects[0] else {
            panic!("cure-wounds must be a heal sample");
        };
        assert!(heal
            .dice
            .as_ref()
            .expect("cure-wounds dice")
            .as_text()
            .ends_with("d8+{spell_mod}"));
        // condition
        let Effect::ApplyCondition(blessed) = &ability(registry, "bless").effects[0] else {
            panic!("bless must be a condition sample");
        };
        assert_eq!(blessed.condition, "blessed");
        // note + manual stays manual
        assert!(matches!(
            ability(registry, "detect-magic").effects[0],
            Effect::Note(_)
        ));
    }
    // save + half damage (2024 only: the 2014 set has no save-half spell)
    let Effect::Save(fireball) = &ability(&y2024, "fireball").effects[0] else {
        panic!("2024 fireball must be a save-half sample");
    };
    assert!(fireball.half);
    let Effect::Damage(fireball_damage) = &fireball.on_fail[0] else {
        panic!("fireball on_fail must open with damage");
    };
    assert_eq!(fireball_damage.dice.as_text(), "8d6");
    // forced move rides on the failed save
    let Effect::Save(thunderwave) = &ability(&y2024, "thunderwave").effects[0] else {
        panic!("2024 thunderwave must be a save sample");
    };
    assert!(thunderwave.on_fail.iter().any(|effect| matches!(
        effect,
        Effect::ForcedMove(push) if push.distance == 10 && matches!(push.direction, combat_sim::content::schema::Direction::Away)
    )));
    // 2024 sleep keeps its structured condition-on-failed-save
    let Effect::Save(sleep) = &ability(&y2024, "sleep").effects[0] else {
        panic!("2024 sleep must be a save sample");
    };
    assert!(sleep.on_fail.iter().any(|effect| matches!(
        effect,
        Effect::ApplyCondition(condition) if condition.condition == "incapacitated"
    )));

    // B2b-1: Moonbeam is a structured persistent area in both editions; the
    // edition difference lives entirely in the zone trigger set.
    for (registry, label, on_appear, on_turn_start, on_turn_end) in [
        (&y2014, "2014", false, true, false),
        (&y2024, "2024", true, false, true),
    ] {
        let moonbeam = ability(registry, "moonbeam");
        assert!(moonbeam.effects.is_empty(), "{label} moonbeam effects");
        assert!(moonbeam.todo.is_empty(), "{label} moonbeam todo");
        let zone = moonbeam
            .zone
            .as_ref()
            .unwrap_or_else(|| panic!("{label} moonbeam zone"));
        assert_eq!(zone.area.radius, 5, "{label} moonbeam radius");
        assert_eq!(zone.area.width_ft, Some(40), "{label} moonbeam height");
        assert_eq!(
            !zone.triggers.on_appear.is_empty(),
            on_appear,
            "{label} moonbeam on_appear"
        );
        assert!(
            !zone.triggers.on_enter.is_empty(),
            "{label} moonbeam on_enter"
        );
        assert_eq!(
            !zone.triggers.on_turn_start.is_empty(),
            on_turn_start,
            "{label} moonbeam on_turn_start"
        );
        assert_eq!(
            !zone.triggers.on_turn_end.is_empty(),
            on_turn_end,
            "{label} moonbeam on_turn_end"
        );
        assert_eq!(
            zone.movement.as_ref().map(|movement| movement.max_ft),
            Some(60),
            "{label} moonbeam zone move"
        );
    }
    assert!(
        ability(&y2024, "moonbeam")
            .zone
            .as_ref()
            .unwrap()
            .enter_on_moved_into,
        "2024 moonbeam treats a swept origin as entering"
    );
    assert!(
        !ability(&y2014, "moonbeam")
            .zone
            .as_ref()
            .unwrap()
            .enter_on_moved_into,
        "2014 moonbeam has no enter_on_moved_into"
    );
    assert!(ability(&y2014, "moonbeam")
        .manual
        .as_deref()
        .unwrap_or_default()
        .contains("disadvantage"));
    assert!(ability(&y2024, "moonbeam")
        .manual
        .as_deref()
        .unwrap_or_default()
        .contains("shape-shifted"));

    assert!(matches!(
        ability(&y2014, "sleep").effects[0],
        Effect::Note(_)
    ));
}

#[test]
fn edition_differences_live_in_data_not_the_engine() {
    let y2014 = load(RULES_2014);
    let y2024 = load(RULES_2024);
    assert_eq!(y2014.ruleset, "2014");
    assert_eq!(y2024.ruleset, "2024");

    // Cure Wounds: 1d8+mod (evocation) vs 2d8+mod (abjuration); the 2024
    // upcast doubles the dice per slot instead of adding one.
    let Effect::Heal(heal_2014) = &ability(&y2014, "cure-wounds").effects[0] else {
        panic!("2014 cure-wounds must heal");
    };
    let Effect::Heal(heal_2024) = &ability(&y2024, "cure-wounds").effects[0] else {
        panic!("2024 cure-wounds must heal");
    };
    assert_eq!(
        heal_2014
            .dice
            .as_ref()
            .expect("2014 cure-wounds dice")
            .as_text(),
        "1d8+{spell_mod}"
    );
    assert_eq!(
        heal_2024
            .dice
            .as_ref()
            .expect("2024 cure-wounds dice")
            .as_text(),
        "2d8+{spell_mod}"
    );
    assert_eq!(
        spell(&y2014, "cure-wounds").school,
        Some(SpellSchool::Evocation)
    );
    assert_eq!(
        spell(&y2024, "cure-wounds").school,
        Some(SpellSchool::Abjuration)
    );
    assert_eq!(
        spell(&y2014, "cure-wounds")
            .upcast
            .as_ref()
            .unwrap()
            .dice_by_level[&2],
        "2d8+{spell_mod}"
    );
    assert_eq!(
        spell(&y2024, "cure-wounds")
            .upcast
            .as_ref()
            .unwrap()
            .dice_by_level[&2],
        "4d8+{spell_mod}"
    );

    // Sleep: 2014 is a manual HP pool (no save), 2024 is a structured WIS
    // save that applies a condition.
    assert!(matches!(
        ability(&y2014, "sleep").effects[0],
        Effect::Note(_)
    ));
    let Effect::Save(sleep_2024) = &ability(&y2024, "sleep").effects[0] else {
        panic!("2024 sleep must save");
    };
    assert!(matches!(
        sleep_2024.ability,
        combat_sim::content::schema::AbilityName::Wis
    ));

    // Detect Magic class list: 2024 adds Warlock.
    assert!(!spell(&y2014, "detect-magic")
        .classes
        .contains(&"warlock".to_string()));
    assert!(spell(&y2024, "detect-magic")
        .classes
        .contains(&"warlock".to_string()));

    // Bless material: holy water (2014, free) vs a priced holy symbol (2024).
    let material_2014 = spell(&y2014, "bless").components.material.as_ref().unwrap();
    let material_2024 = spell(&y2024, "bless").components.material.as_ref().unwrap();
    assert_eq!(material_2014.text, "A sprinkling of holy water.");
    assert_eq!(material_2014.cost_gp, None);
    assert_eq!(material_2024.text, "a Holy Symbol worth 5+ GP");
    assert_eq!(material_2024.cost_gp, Some(5));
}

#[test]
fn dispel_magic_resolves_identically_across_editions() {
    let y2014 = load(RULES_2014);
    let y2024 = load(RULES_2024);
    let d14 = ability(&y2014, "dispel-magic");
    let d24 = ability(&y2024, "dispel-magic");
    assert_eq!(d14.effects, d24.effects);
    assert!(
        d14.spell
            .as_ref()
            .unwrap()
            .upcast
            .as_ref()
            .unwrap()
            .dice_unchanged
    );
    assert!(
        d24.spell
            .as_ref()
            .unwrap()
            .upcast
            .as_ref()
            .unwrap()
            .dice_unchanged
    );
}

#[test]
fn wave_b8_structured_spells_and_edition_differences() {
    use combat_sim::content::schema::EndsOn;

    let y2014 = load(RULES_2014);
    let y2024 = load(RULES_2024);

    // Blindness/Deafness: 30 ft in 2014 vs 120 ft in 2024; non-concentration.
    let bd14 = ability(&y2014, "blindness-deafness");
    let bd24 = ability(&y2024, "blindness-deafness");
    assert_eq!(bd14.range, Some(30));
    assert_eq!(bd24.range, Some(120));
    assert!(!bd14.concentration);
    assert!(!bd24.concentration);
    assert_eq!(
        spell(&y2014, "blindness-deafness")
            .upcast
            .as_ref()
            .unwrap()
            .extra_targets_per_level,
        Some(1)
    );
    assert_eq!(
        spell(&y2024, "blindness-deafness")
            .upcast
            .as_ref()
            .unwrap()
            .extra_targets_per_level,
        Some(1)
    );

    // Invisibility: 2014 ends_on [own_attack, own_spell] vs 2024 [own_attack, own_spell, deals_damage].
    let Effect::ApplyCondition(inv14) = &ability(&y2014, "invisibility").effects[0] else {
        panic!("2014 invisibility must apply invisible");
    };
    let Effect::ApplyCondition(inv24) = &ability(&y2024, "invisibility").effects[0] else {
        panic!("2024 invisibility must apply invisible");
    };
    assert_eq!(inv14.ends_on, vec![EndsOn::OwnAttack, EndsOn::OwnSpell]);
    assert_eq!(
        inv24.ends_on,
        vec![EndsOn::OwnAttack, EndsOn::OwnSpell, EndsOn::DealsDamage]
    );
    assert_eq!(
        spell(&y2014, "invisibility")
            .upcast
            .as_ref()
            .unwrap()
            .extra_targets_per_level,
        Some(1)
    );
    assert_eq!(
        spell(&y2024, "invisibility")
            .upcast
            .as_ref()
            .unwrap()
            .extra_targets_per_level,
        Some(1)
    );

    // Longstrider: non-concentration, +1 target/slot.
    for reg in [&y2014, &y2024] {
        let ls = ability(reg, "longstrider");
        assert!(!ls.concentration);
        assert_eq!(
            spell(reg, "longstrider")
                .upcast
                .as_ref()
                .unwrap()
                .extra_targets_per_level,
            Some(1)
        );
    }

    // Heroism: concentration, +1 target/slot; helper condition grants frightened immunity.
    for reg in [&y2014, &y2024] {
        let hero = ability(reg, "heroism");
        assert!(hero.concentration);
        assert_eq!(
            spell(reg, "heroism")
                .upcast
                .as_ref()
                .unwrap()
                .extra_targets_per_level,
            Some(1)
        );
        let cond = reg
            .conditions
            .get("heroism")
            .expect("heroism condition must exist");
        assert_eq!(cond.immune_conditions, vec!["frightened".to_string()]);
    }

    // Blur: concentration, Self, applies blurred.
    for reg in [&y2014, &y2024] {
        let blur = ability(reg, "blur");
        assert!(blur.concentration);
        assert_eq!(blur.range, Some(0));
        assert!(reg.conditions.get("blurred").is_some());
    }
}

#[test]
fn wave_b9_structured_spells_and_edition_differences() {
    use combat_sim::content::schema::Activation;

    let y2014 = load(RULES_2014);
    let y2024 = load(RULES_2024);

    // Entangle: 2014 includes caster (exclude_caster=false) vs 2024 exclude_caster=true.
    let e14 = ability(&y2014, "entangle");
    let e24 = ability(&y2024, "entangle");
    assert!(e14.concentration && e24.concentration);
    assert!(!e14.zone.as_ref().unwrap().exclude_caster);
    assert!(e24.zone.as_ref().unwrap().exclude_caster);

    // Grease: non-concentration 10-ft cube difficult terrain in both editions.
    for reg in [&y2014, &y2024] {
        let g = ability(reg, "grease");
        assert!(!g.concentration);
        let z = g.zone.as_ref().unwrap();
        assert!(!z.triggers.on_appear.is_empty());
        assert!(!z.triggers.on_enter.is_empty());
        assert!(!z.triggers.on_turn_end.is_empty());
    }

    // Barkskin: 2014 action+concentration+barkskin-16 vs 2024 bonus+non-concentration+barkskin-17.
    let b14 = ability(&y2014, "barkskin");
    let b24 = ability(&y2024, "barkskin");
    assert_eq!(b14.activation, Activation::Action);
    assert!(b14.concentration);
    assert_eq!(b24.activation, Activation::Bonus);
    assert!(!b24.concentration);

    // Beacon of Hope & Death Ward helper conditions exist.
    for reg in [&y2014, &y2024] {
        assert!(ability(reg, "beacon-of-hope").concentration);
        assert!(!ability(reg, "death-ward").concentration);
        assert!(reg.conditions.get("beacon-of-hope").is_some());
        assert!(
            reg.conditions
                .get("death-ward")
                .unwrap()
                .prevent_drop_to_zero
        );
    }
}

#[test]
fn wave_b10_structured_spells_and_edition_differences() {
    let y2014 = load(RULES_2014);
    let y2024 = load(RULES_2024);

    assert!(EXPECTED_2014.len() >= 114);
    assert!(EXPECTED_2024.len() >= 115);

    for reg in [&y2014, &y2024] {
        let fs = ability(reg, "fire-shield");
        assert!(!fs.concentration);
        assert!(matches!(fs.effects[0], Effect::Choice(_)));
        assert!(reg.conditions.get("fire-shield-warm").is_some());
        assert!(reg.conditions.get("fire-shield-chill").is_some());
    }

    assert!(spell(&y2014, "freedom-of-movement").upcast.is_none());
    assert_eq!(
        spell(&y2024, "freedom-of-movement")
            .upcast
            .as_ref()
            .unwrap()
            .extra_targets_per_level,
        Some(1)
    );
    let fom_cond = y2024.conditions.get("freedom-of-movement").unwrap();
    assert!(fom_cond.ignore_difficult_terrain);
    assert_eq!(
        fom_cond.immune_conditions,
        vec!["paralyzed".to_string(), "restrained".to_string()]
    );

    assert!(ability(&y2014, "magic-weapon").concentration);
    assert!(!ability(&y2024, "magic-weapon").concentration);
    assert!(
        spell(&y2014, "magic-weapon")
            .upcast
            .as_ref()
            .unwrap()
            .dice_unchanged
    );
    assert!(
        spell(&y2024, "magic-weapon")
            .upcast
            .as_ref()
            .unwrap()
            .dice_unchanged
    );

    assert!(matches!(
        ability(&y2014, "ray-of-enfeeblement").effects[0],
        Effect::Attack(_)
    ));
    assert!(matches!(
        ability(&y2024, "ray-of-enfeeblement").effects[0],
        Effect::Save(_)
    ));

    let hasted = y2024.conditions.get("hasted").unwrap();
    assert!(hasted.speed_doubled);
    assert_eq!(
        hasted.on_remove_condition.as_deref(),
        Some("haste-lethargic")
    );
}

#[test]
fn wave_b11_structured_spells_and_edition_differences() {
    let y2014 = load(RULES_2014);
    let y2024 = load(RULES_2024);

    assert_eq!(EXPECTED_2014.len(), 138);
    assert_eq!(EXPECTED_2024.len(), 139);

    // Misty Step uses Effect::Teleport in both editions.
    for reg in [&y2014, &y2024] {
        assert!(matches!(
            ability(reg, "misty-step").effects[0],
            Effect::Teleport(_)
        ));
    }

    // Protection from Evil and Good: 2014 lacks druid, 2024 adds druid.
    assert!(!spell(&y2014, "protection-from-evil-and-good")
        .classes
        .contains(&"druid".to_string()));
    assert!(spell(&y2024, "protection-from-evil-and-good")
        .classes
        .contains(&"druid".to_string()));

    // Enhance Ability: 2014 has 6 choices (incl. Bear's Endurance), 2024 has 5 choices.
    let Effect::Choice(ea14) = &ability(&y2014, "enhance-ability").effects[0] else {
        panic!("2014 enhance-ability must be Choice");
    };
    let Effect::Choice(ea24) = &ability(&y2024, "enhance-ability").effects[0] else {
        panic!("2024 enhance-ability must be Choice");
    };
    assert_eq!(ea14.len(), 6);
    assert_eq!(ea24.len(), 5);

    // Hunter's Mark & Pass without Trace helper conditions exist.
    for reg in [&y2014, &y2024] {
        assert!(ability(reg, "hunters-mark").sustained_action.is_some());
        assert!(
            ability(reg, "pass-without-trace")
                .zone
                .as_ref()
                .unwrap()
                .ally_only
        );
        assert!(reg.conditions.get("pass-without-trace").is_some());
    }
}

#[test]
fn wave_b12_structured_spells_and_edition_differences() {
    use combat_sim::content::schema::{Activation, ZoneTag};

    let y2014 = load(RULES_2014);
    let y2024 = load(RULES_2024);

    assert_eq!(EXPECTED_2014.len(), 138);
    assert_eq!(EXPECTED_2024.len(), 139);

    // Lesser Restoration: 2014 Action (5 options) vs 2024 Bonus Action (4 options).
    assert_eq!(
        ability(&y2014, "lesser-restoration").activation,
        Activation::Action
    );
    assert_eq!(
        ability(&y2024, "lesser-restoration").activation,
        Activation::Bonus
    );
    let Effect::Choice(lr14) = &ability(&y2014, "lesser-restoration").effects[0] else {
        panic!("2014 lesser-restoration must be Choice");
    };
    let Effect::Choice(lr24) = &ability(&y2024, "lesser-restoration").effects[0] else {
        panic!("2024 lesser-restoration must be Choice");
    };
    assert_eq!(lr14.len(), 5);
    assert_eq!(lr24.len(), 4);

    // Darkness & Silence zone tags + Silence ritual flag.
    for reg in [&y2014, &y2024] {
        assert!(ability(reg, "darkness")
            .zone
            .as_ref()
            .unwrap()
            .tags
            .contains(&ZoneTag::MagicalDarkness));
        assert!(ability(reg, "silence")
            .zone
            .as_ref()
            .unwrap()
            .tags
            .contains(&ZoneTag::Silenced));
        assert!(spell(reg, "silence").ritual);
        assert!(reg.conditions.get("silenced").unwrap().blocks_verbal_spells);
    }

    // Fly: 2014 flying-spell (no hover) vs 2024 flying-spell-hover (hover).
    let f14 = y2014.conditions.get("flying-spell").unwrap();
    let f24 = y2024.conditions.get("flying-spell-hover").unwrap();
    assert_eq!(f14.fly_speed_ft, Some(60));
    assert!(!f14.hover);
    assert_eq!(f24.fly_speed_ft, Some(60));
    assert!(f24.hover);

    // Dimension Door: blind teleport with 4d6 force mishap damage in both editions.
    for reg in [&y2014, &y2024] {
        let Effect::Teleport(tp) = &ability(reg, "dimension-door").effects[0] else {
            panic!("dimension-door must be Effect::Teleport");
        };
        assert_eq!(tp.range, 500);
        assert!(!tp.require_sight);
        assert!(tp.mishap_damage.is_some());
    }
}

#[test]
fn wave_b13_structured_spells_and_edition_differences() {
    use combat_sim::content::schema::{Activation, MirrorDuplicatesMode};

    let y2014 = load(RULES_2014);
    let y2024 = load(RULES_2024);

    assert_eq!(EXPECTED_2014.len(), 138);
    assert_eq!(EXPECTED_2024.len(), 139);

    // Jump: 2014 Action (no upcast) vs 2024 Bonus Action (+1 target/level upcast).
    assert_eq!(ability(&y2014, "jump").activation, Activation::Action);
    assert_eq!(ability(&y2024, "jump").activation, Activation::Bonus);
    assert!(spell(&y2014, "jump").upcast.is_none());
    assert_eq!(
        spell(&y2024, "jump")
            .upcast
            .as_ref()
            .and_then(|u| u.extra_targets_per_level),
        Some(1)
    );

    // Spare the Dying: 2014 Touch + undead/construct exclusion vs 2024 15-ft + range scaling.
    assert_eq!(ability(&y2014, "spare-the-dying").range, Some(5));
    assert_eq!(ability(&y2024, "spare-the-dying").range, Some(15));
    let Effect::Stabilize(s14) = &ability(&y2014, "spare-the-dying").effects[0] else {
        panic!("2014 spare-the-dying must be Stabilize");
    };
    let Effect::Stabilize(s24) = &ability(&y2024, "spare-the-dying").effects[0] else {
        panic!("2024 spare-the-dying must be Stabilize");
    };
    assert_eq!(s14.exclude_creature_types, vec!["undead", "construct"]);
    assert!(s24.exclude_creature_types.is_empty());
    assert_eq!(
        spell(&y2024, "spare-the-dying")
            .cantrip_scaling
            .as_ref()
            .unwrap()
            .range_by_character_level
            .get(&17),
        Some(&120)
    );

    // Enlarge/Reduce conditions: size_delta +1 / -1.
    assert_eq!(y2014.conditions.get("enlarged").unwrap().size_delta, 1);
    assert_eq!(y2014.conditions.get("reduced").unwrap().size_delta, -1);

    // Mirror Image: 2014 PreRollD20 vs 2024 OnHitD6.
    assert!(matches!(
        y2014
            .conditions
            .get("mirror-image-2014")
            .unwrap()
            .mirror_duplicates
            .as_ref()
            .unwrap()
            .mode,
        MirrorDuplicatesMode::PreRollD20 { .. }
    ));
    assert!(matches!(
        y2024
            .conditions
            .get("mirror-image-2024")
            .unwrap()
            .mirror_duplicates
            .as_ref()
            .unwrap()
            .mode,
        MirrorDuplicatesMode::OnHitD6 { min_die: 3 }
    ));
}

#[test]
fn wave_b14_structured_spells_and_edition_differences() {
    let y2014 = load(RULES_2014);
    let y2024 = load(RULES_2024);

    assert_eq!(EXPECTED_2014.len(), 138);
    assert_eq!(EXPECTED_2024.len(), 139);

    // Spider Climb: 2014 single target vs 2024 +1 target per slot level above 2.
    assert!(spell(&y2014, "spider-climb").upcast.is_none());
    assert_eq!(
        spell(&y2024, "spider-climb")
            .upcast
            .as_ref()
            .and_then(|u| u.extra_targets_per_level),
        Some(1)
    );

    // Warding Bond: 2014 [cleric] vs 2024 [cleric, paladin]; 50 gp material cost.
    assert_eq!(spell(&y2014, "warding-bond").classes, vec!["cleric"]);
    assert_eq!(
        spell(&y2024, "warding-bond").classes,
        vec!["cleric", "paladin"]
    );
    assert!(
        y2014
            .conditions
            .get("warding-bond")
            .unwrap()
            .share_damage_with_source
    );

    // Banishment: 2014 60-ft range vs 2024 30-ft range; banished is untargetable.
    assert_eq!(ability(&y2014, "banishment").range, Some(60));
    assert_eq!(ability(&y2024, "banishment").range, Some(30));
    assert!(y2014.conditions.get("banished").unwrap().untargetable);

    // Globe of Invulnerability: blocks spells up to level 5 and scales with slot.
    for reg in [&y2014, &y2024] {
        let z = ability(reg, "globe-of-invulnerability")
            .zone
            .as_ref()
            .unwrap();
        assert_eq!(z.blocks_spells_up_to_level, Some(5));
        assert!(z.blocks_spells_scale_with_slot);
    }
}

#[test]
fn wave_b15_structured_spells_and_edition_differences() {
    use combat_sim::content::schema::ConditionFlag;

    let y2014 = load(RULES_2014);
    let y2024 = load(RULES_2024);

    assert_eq!(EXPECTED_2014.len(), 138);
    assert_eq!(EXPECTED_2024.len(), 139);

    // Shillelagh: 2014 Touch no cantrip scaling vs 2024 Self + scaling 1d10/1d12/2d6 + Force choice.
    assert!(spell(&y2014, "shillelagh").cantrip_scaling.is_none());
    assert_eq!(
        spell(&y2024, "shillelagh")
            .cantrip_scaling
            .as_ref()
            .unwrap()
            .dice_by_character_level
            .get(&17)
            .map(String::as_str),
        Some("2d6")
    );

    // Bestow Curse: drops concentration at slot 5+ in both editions.
    for reg in [&y2014, &y2024] {
        assert_eq!(
            ability(reg, "bestow-curse").no_concentration_at_slot,
            Some(5)
        );
        assert_eq!(
            spell(reg, "confusion")
                .upcast
                .as_ref()
                .and_then(|u| u.extra_radius_ft_per_level),
            Some(5)
        );
    }

    // Confusion: 2014 blocks reactions only; 2024 blocks reactions and bonus actions.
    assert!(!y2014
        .conditions
        .get("confused-2014")
        .unwrap()
        .flags
        .contains(&ConditionFlag::NoBonusActions));
    assert!(y2024
        .conditions
        .get("confused-2024")
        .unwrap()
        .flags
        .contains(&ConditionFlag::NoBonusActions));

    // Resilient Sphere: 2014 Evocation vs 2024 Abjuration; untargetable + cannot_target_others.
    assert_eq!(spell(&y2014, "resilient-sphere").school, Some(EVOCATION));
    assert_eq!(spell(&y2024, "resilient-sphere").school, Some(ABJURATION));
    let rs = y2014.conditions.get("resilient-sphere").unwrap();
    assert!(rs.untargetable && rs.cannot_target_others);
}
