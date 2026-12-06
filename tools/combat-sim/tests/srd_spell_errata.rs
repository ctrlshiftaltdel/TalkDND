//! Regression pins for the bundled SRD spell erratum fix (#495).
//!
//! Each pin names one error the audit found in the tracked pack/YAML data and
//! the shortest phrase that carries the official correction. The tests read
//! the committed files directly (so the pack layer is pinned) and load the
//! real rulesets (so the overlay layer that wins at runtime is pinned too).

use std::fs;

use combat_sim::content::schema::SpellSchool;
use combat_sim::content::{self, ContentSources};

const PACK_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2014/srd/srd-5.1-spells.pack.json"
);
const PACK_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2024/srd/srd-5.2.1-spells.pack.json"
);
const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);

struct Pin {
    id: &'static str,
    /// The old, wrong phrasing; absent from the corrected text.
    forbidden: Option<&'static str>,
    /// The shortest phrase that carries the correction.
    required: &'static str,
}

const PINS_2014: &[Pin] = &[
    Pin {
        id: "fire-shield",
        forbidden: Some("depending on the model"),
        required: "2d8 fire damage from a warm shield, or 2d8 cold damage from a cold shield",
    },
    Pin {
        id: "hold-monster",
        forbidden: Some("At the end of each round"),
        required:
            "At the end of each of its turns, the target can make another Wisdom saving throw",
    },
    Pin {
        id: "heroism",
        forbidden: None,
        required: "you can target one additional creature for each slot level above 1st",
    },
    Pin {
        id: "animal-friendship",
        forbidden: None,
        required: "you can affect one additional beast for each slot level above 1st",
    },
    Pin {
        id: "polymorph",
        forbidden: Some("A shapechanger automatically succeeds on this saving throw"),
        required: "The spell has no effect on a shapechanger or a creature with 0 hit points",
    },
    Pin {
        id: "dominate-beast",
        forbidden: Some("You attempt to beguile a creature that you can see"),
        required: "You attempt to beguile a beast that you can see",
    },
    Pin {
        id: "create-or-destroy-water",
        forbidden: None,
        required: "extinguishing exposed flames in the area",
    },
    Pin {
        id: "true-polymorph",
        forbidden: Some("the transformation becomes permanent"),
        required: "the transformation lasts until it is dispelled",
    },
    Pin {
        id: "spike-growth",
        forbidden: Some("can make a Wisdom (Perception) check"),
        required: "must make a Wisdom (Perception) check",
    },
    Pin {
        id: "weird",
        forbidden: Some("At the start of each of the frightened creature's turns"),
        required: "At the end of each of the frightened creature's turns",
    },
    Pin {
        id: "phantasmal-killer",
        forbidden: Some("At the start of each of the target's turns"),
        required: "At the end of each of the target's turns",
    },
];

const PINS_2024: &[Pin] = &[
    Pin {
        id: "control-weather",
        forbidden: None,
        required: "Wind Stage Condition 1 Calm 2 Moderate wind 3 Strong wind 4 Gale 5 Storm",
    },
    Pin {
        id: "control-water",
        forbidden: Some("conditions to take effect"),
        required: "which must be at least 50 feet square and 25 feet deep",
    },
    Pin {
        id: "confusion",
        forbidden: None,
        required: "7-8 The target doesn't move, and it takes the Attack action",
    },
    Pin {
        id: "prismatic-spray",
        forbidden: None,
        required: "3 Yellow. Failed Save: 12d6 Lightning damage",
    },
    Pin {
        id: "prismatic-wall",
        forbidden: None,
        required: "7 Violet. Failed Save: The target has the Blinded condition",
    },
    Pin {
        id: "scrying",
        forbidden: Some("Firsthand (met the target)    +0"),
        required: "Body part, lock of hair, or bit of nail -10",
    },
    Pin {
        id: "divine-word",
        forbidden: None,
        required: "31-40 The target has the Blinded and Deafened conditions for 10 minutes",
    },
    Pin {
        id: "creation",
        forbidden: None,
        required: "Precious metals 1 hour",
    },
    Pin {
        id: "augury",
        forbidden: None,
        required: "Weal Good",
    },
];

fn pack_manual(path: &str, id: &str) -> String {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let pack: serde_json::Value = serde_json::from_str(&text).expect("pack json");
    let ability = pack["content"]["abilities"]
        .as_array()
        .expect("abilities array")
        .iter()
        .find(|a| a["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("{id} missing from {path}"));
    ability["manual"].as_str().expect("manual text").to_string()
}

fn registry(manifest: &str) -> content::ContentRegistry {
    ContentSources {
        campaign: Some(manifest.into()),
        ..ContentSources::default()
    }
    .load()
    .expect("ruleset content should load")
}

fn assert_pins(path: &str, pins: &[Pin]) {
    for pin in pins {
        let manual = pack_manual(path, pin.id);
        assert!(
            manual.contains(pin.required),
            "{}: missing `{}`",
            pin.id,
            pin.required
        );
        if let Some(forbidden) = pin.forbidden {
            assert!(
                !manual.contains(forbidden),
                "{}: stale text `{forbidden}`",
                pin.id
            );
        }
    }
}

#[test]
fn pack_manuals_carry_the_official_errata() {
    assert_pins(PACK_2014, PINS_2014);
    assert_pins(PACK_2024, PINS_2024);
}

/// The SRD overlay YAML (`2014/srd/srd-spells.yaml`) wins over the pack by id,
/// so both layers must say the same corrected thing.
#[test]
fn effective_manuals_match_the_pack() {
    for (manifest, path, pins) in [
        (RULES_2014, PACK_2014, PINS_2014),
        (RULES_2024, PACK_2024, PINS_2024),
    ] {
        let registry = registry(manifest);
        for pin in pins {
            let expected = pack_manual(path, pin.id);
            let actual = registry
                .abilities
                .get(pin.id)
                .and_then(|a| a.manual.clone())
                .unwrap_or_else(|| panic!("{}: no effective manual", pin.id));
            assert_eq!(actual, expected, "{}: overlay drifted from pack", pin.id);
        }
    }
}

#[test]
fn corrected_schools_and_concentration_are_effective() {
    let y2014 = registry(RULES_2014);
    for (id, school) in [
        ("mass-cure-wounds", SpellSchool::Evocation),
        ("mass-heal", SpellSchool::Evocation),
        ("revivify", SpellSchool::Necromancy),
    ] {
        let ability = y2014.abilities.get(id).expect("spell ability");
        assert!(
            ability.tags.iter().any(|tag| tag == school.as_tag()),
            "{id}: tags missing {}",
            school.as_tag()
        );
        if let Some(spell) = ability.spell.as_ref() {
            assert_eq!(spell.school, Some(school), "{id}: spell school");
        }
    }

    let y2024 = registry(RULES_2024);
    let protection = y2024
        .abilities
        .get("protection-from-evil-and-good")
        .expect("protection ability");
    assert!(protection.concentration, "2024 protection must concentrate");
}
