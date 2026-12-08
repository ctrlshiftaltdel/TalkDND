//! Smoke test against the real TalkDND campaign when it is present.
//!
//! The test is intentionally skipped (not failed) when the save directory is
//! absent, so the repository remains self-contained.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use combat_sim::ai::Ai;
use combat_sim::content::schema::{
    Ability, AbilityName, Activation, AreaSpec, Creature, Direction, Effect, TargetType,
};
use combat_sim::content::{self, ContentSources, ItemKind};
use combat_sim::dice;
use combat_sim::dice::DiceRng;
use combat_sim::engine::{self, NullSink, UnarmedOptions};
use combat_sim::sim;
use combat_sim::space::AreaShape;
use combat_sim::state::{EncounterState, NewEncounter};

const MANIFEST: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Saves/2026-10-19-01/combat/campaign.yaml"
);
const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);
const PACK_2024_MONSTERS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2024/srd/srd-5.2.1-monsters.pack.json"
);
const PACK_2024_SPELLS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../LetsPlay/Rules/combat/2024/srd/srd-5.2.1-spells.pack.json"
);
const PARTY: &[&str] = &["will", "rina", "milo", "sera"];

fn pack_burrow(notes: &str) -> i32 {
    notes
        .split("burrow speed ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|feet| feet.parse().ok())
        .unwrap_or(0)
}

fn pack_cr(notes: &str) -> Option<String> {
    let rest = notes.split("CR ").nth(1)?;
    let token = rest
        .split(|c: char| !(c.is_ascii_digit() || c == '/'))
        .next()?;
    Creature::is_valid_cr(token).then(|| token.to_string())
}

fn pack_xp(notes: &str) -> Option<u32> {
    let rest = notes.split("(XP ").nth(1)?;
    let digits = rest.split(|c: char| !c.is_ascii_digit()).next()?;
    digits.parse().ok()
}

fn load_ruleset(manifest: &str) -> content::ContentRegistry {
    let sources = ContentSources {
        campaign: Some(manifest.into()),
        ..ContentSources::default()
    };
    sources.load().expect("SRD content should load")
}

fn area<'a>(registry: &'a content::ContentRegistry, id: &str) -> &'a content::schema::AreaSpec {
    registry
        .abilities
        .get(id)
        .unwrap_or_else(|| panic!("missing ability `{id}`"))
        .area
        .as_ref()
        .unwrap_or_else(|| panic!("ability `{id}` has no area"))
}

#[test]
fn srd_2014_structures_hover_and_burrow() {
    let registry = load_ruleset(RULES_2014);
    let hover: Vec<&str> = registry
        .creatures
        .iter()
        .filter(|(_, creature)| creature.speed().hover)
        .map(|(id, _)| id)
        .collect();
    let burrow: Vec<&str> = registry
        .creatures
        .iter()
        .filter(|(_, creature)| creature.speed().burrow > 0)
        .map(|(id, _)| id)
        .collect();
    assert_eq!(hover.len(), 7, "hover ids: {hover:?}");
    assert_eq!(burrow.len(), 21, "burrow ids: {burrow:?}");
    assert!(registry.creatures.get("specter").unwrap().speed().hover);
    assert_eq!(registry.creatures.get("xorn").unwrap().speed().burrow, 20);
    assert_eq!(
        registry
            .creatures
            .get("purple-worm")
            .unwrap()
            .speed()
            .burrow,
        30
    );
}

#[test]
fn srd_2024_spatial_overlay_structures_hover_and_burrow() {
    let registry = load_ruleset(RULES_2024);
    let spatial: Vec<&str> = registry
        .creatures
        .iter()
        .filter(|(_, creature)| creature.speed().hover || creature.speed().burrow > 0)
        .map(|(id, _)| id)
        .collect();
    assert_eq!(spatial.len(), 38, "spatial ids: {spatial:?}");
    assert!(registry.creatures.get("specter").unwrap().speed().hover);
    assert!(
        registry
            .creatures
            .get("air-elemental")
            .unwrap()
            .speed()
            .hover
    );
    assert_eq!(
        registry
            .creatures
            .get("purple-worm")
            .unwrap()
            .speed()
            .burrow,
        50
    );
    assert_eq!(registry.creatures.get("xorn").unwrap().speed().burrow, 20);
}

#[test]
fn srd_area_shapes_cover_the_frozen_shape_set() {
    let y2014 = load_ruleset(RULES_2014);
    let shapes: HashSet<AreaShape> = y2014
        .abilities
        .iter()
        .filter_map(|(_, ability)| ability.area.as_ref().and_then(|area| area.shape))
        .collect();
    for shape in [
        AreaShape::Sphere,
        AreaShape::Cone,
        AreaShape::Cube,
        AreaShape::Cylinder,
        AreaShape::Line,
    ] {
        assert!(shapes.contains(&shape), "2014 lacks {shape:?}");
    }
    let fireball = area(&y2014, "fireball");
    assert_eq!(fireball.shape, Some(AreaShape::Sphere));
    assert_eq!(fireball.radius, 20);
    assert_eq!(fireball.width_ft, None);
    let burning_hands = area(&y2014, "burning-hands");
    assert_eq!(burning_hands.shape, Some(AreaShape::Cone));
    assert_eq!(burning_hands.radius, 15);
    let thunderwave = area(&y2014, "thunderwave");
    assert_eq!(thunderwave.shape, Some(AreaShape::Cube));
    assert_eq!(thunderwave.radius, 15);
    let moonbeam = area(&y2014, "moonbeam");
    assert_eq!(moonbeam.shape, Some(AreaShape::Cylinder));
    assert_eq!(moonbeam.radius, 5);
    assert_eq!(moonbeam.width_ft, Some(40));
    let lightning = area(&y2014, "lightning-bolt");
    assert_eq!(lightning.shape, Some(AreaShape::Line));
    assert_eq!(lightning.radius, 100);
    assert_eq!(lightning.width_ft, Some(5));
    let spike_growth = area(&y2014, "spike-growth");
    assert_eq!(spike_growth.shape, Some(AreaShape::Sphere));
    assert_eq!(spike_growth.radius, 20);
    assert_eq!(spike_growth.width_ft, None);

    let y2024 = load_ruleset(RULES_2024);
    let shapes: HashSet<AreaShape> = y2024
        .abilities
        .iter()
        .filter_map(|(_, ability)| ability.area.as_ref().and_then(|area| area.shape))
        .collect();
    for shape in [
        AreaShape::Sphere,
        AreaShape::Cone,
        AreaShape::Cube,
        AreaShape::Cylinder,
        AreaShape::Line,
        AreaShape::Emanation,
    ] {
        assert!(shapes.contains(&shape), "2024 lacks {shape:?}");
    }
    let emanation = area(&y2024, "spirit-guardians");
    assert_eq!(emanation.shape, Some(AreaShape::Emanation));
    assert_eq!(emanation.radius, 15);
    assert_eq!(emanation.width_ft, None);
    let spike_growth = area(&y2024, "spike-growth");
    assert_eq!(spike_growth.shape, Some(AreaShape::Sphere));
    assert_eq!(spike_growth.radius, 20);
    assert_eq!(spike_growth.width_ft, None);
}

#[test]
fn srd_2024_spatial_monster_overlay_matches_the_pack() {
    let registry = load_ruleset(RULES_2024);
    let pack: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(PACK_2024_MONSTERS).expect("pack readable"))
            .expect("pack json");
    let mut checked = 0;
    for entry in pack["content"]["creatures"]
        .as_array()
        .expect("creatures array")
    {
        let notes = entry["notes"].as_str().unwrap_or("");
        let hover = notes.contains("hover");
        let burrow = pack_burrow(notes);
        if !hover && burrow == 0 {
            continue;
        }
        let id = entry["id"].as_str().expect("creature id");
        let actual = registry
            .creatures
            .get(id)
            .unwrap_or_else(|| panic!("missing overlay creature `{id}`"));
        let mut expected: Creature =
            serde_json::from_value(entry.clone()).expect("pack creature parses");
        let mut speed = expected.speed.clone().unwrap_or_default();
        speed.hover = hover;
        speed.burrow = burrow;
        expected.speed = Some(speed);
        // C3 backfills read-only `cr` and `xp` metadata onto SRD creatures at
        // load time without modifying the on-disk `.pack.json` hashes.
        expected.cr = pack_cr(notes);
        expected.xp = pack_xp(notes);
        assert!(expected.cr.is_some(), "pack notes for `{id}` missing CR");
        assert!(expected.xp.is_some(), "pack notes for `{id}` missing XP");
        assert_eq!(actual, &expected, "overlay mismatch for `{id}`");
        checked += 1;
    }
    assert_eq!(checked, 38);
}

#[test]
fn srd_2024_area_overlays_match_the_pack() {
    let registry = load_ruleset(RULES_2024);
    let pack: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(PACK_2024_SPELLS).expect("pack readable"))
            .expect("pack json");
    let expected_areas = [
        (
            "burning-hands",
            AreaSpec {
                radius: 15,
                shape: Some(AreaShape::Cone),
                width_ft: None,
            },
        ),
        (
            "fireball",
            AreaSpec {
                radius: 20,
                shape: Some(AreaShape::Sphere),
                width_ft: None,
            },
        ),
        (
            "lightning-bolt",
            AreaSpec {
                radius: 100,
                shape: Some(AreaShape::Line),
                width_ft: Some(5),
            },
        ),
        (
            "moonbeam",
            AreaSpec {
                radius: 5,
                shape: Some(AreaShape::Cylinder),
                width_ft: Some(40),
            },
        ),
        (
            "spirit-guardians",
            AreaSpec {
                radius: 15,
                shape: Some(AreaShape::Emanation),
                width_ft: None,
            },
        ),
        (
            "thunderwave",
            AreaSpec {
                radius: 15,
                shape: Some(AreaShape::Cube),
                width_ft: None,
            },
        ),
    ];
    for (id, area) in expected_areas {
        let entry = pack["content"]["abilities"]
            .as_array()
            .expect("abilities array")
            .iter()
            .find(|entry| entry["id"].as_str() == Some(id))
            .unwrap_or_else(|| panic!("missing pack spell `{id}`"));
        // The overlay contract: the pack entry plus the frozen area. The
        // registry view is compared field by field against that baseline so
        // no other field (name, tags, activation, cost, slot_level, range,
        // target, concentration, duration, triggers, modifiers, ai, manual,
        // source, notes, description) can drift from the pack unnoticed.
        let mut expected: Ability =
            serde_json::from_value(entry.clone()).expect("pack spell parses");
        assert_eq!(expected.id, id, "pack spell id");
        expected.area = Some(area);
        let mut actual: Ability = registry
            .abilities
            .get(id)
            .unwrap_or_else(|| panic!("missing overlay spell `{id}`"))
            .clone();

        // TASK-0127 added `spell` metadata to every handwritten spell entry
        // (asserted in detail by spell_data.rs). Its presence is asserted
        // separately and it is normalized on both sides so the comparison
        // below keeps guarding every other field.
        assert!(
            actual.spell.is_some(),
            "`{id}` must keep its spell metadata"
        );
        actual.spell = None;
        expected.spell = None;

        // TASK-0127 also re-expressed the four one-shot saves as one
        // structured save instead of the pack's manual note: a Dexterity or
        // Constitution save with `half` whose failed save deals the SRD
        // damage (thunderwave also pushes). Assert that exact shape, then
        // normalize both sides. The two concentration spells keep the pack's
        // manual note; their effects stay compared verbatim below.
        match id {
            "burning-hands" => assert_save_half(&actual, AbilityName::Dex, "3d6", "fire", None),
            "fireball" => assert_save_half(&actual, AbilityName::Dex, "8d6", "fire", None),
            "lightning-bolt" => {
                assert_save_half(&actual, AbilityName::Dex, "8d6", "lightning", None)
            }
            "thunderwave" => {
                assert_save_half(&actual, AbilityName::Con, "2d8", "thunder", Some(10))
            }
            // The concentration spells additionally recorded their
            // persistent-area upcast limitation in `todo`; assert it, then
            // normalize both sides.
            // B2b-1: Moonbeam is now a structured point-centred persistent
            // area. Assert the new shape first, then normalize the fields that
            // intentionally diverge from the pack's manual note.
            "moonbeam" => {
                const MANUAL: &str = "A creature that is shape-shifted reverts to its true form if it fails the save; the DM settles that clause.";
                assert_eq!(
                    actual.area,
                    Some(AreaSpec {
                        radius: 5,
                        shape: Some(AreaShape::Cylinder),
                        width_ft: Some(40),
                    }),
                    "moonbeam area"
                );
                assert_eq!(
                    actual.target.as_ref().map(|target| target.target_type),
                    Some(TargetType::Zone),
                    "moonbeam must be a point-centred area"
                );
                let duration = actual.duration.as_ref().expect("moonbeam duration");
                assert_eq!(duration.minutes, Some(1));
                assert_eq!(duration.rounds, None);
                assert_eq!(duration.until, None);
                assert_eq!(duration.permanent, None);
                assert_eq!(duration.ends_on, [], "moonbeam duration ends_on");
                assert!(actual.effects.is_empty(), "moonbeam effects");
                let zone = actual.zone.as_ref().expect("moonbeam zone");
                assert_eq!(
                    zone.area,
                    AreaSpec {
                        radius: 5,
                        shape: Some(AreaShape::Cylinder),
                        width_ft: Some(40),
                    },
                    "moonbeam zone area"
                );
                assert!(!zone.follow_caster, "moonbeam zone follow_caster");
                assert!(zone.tags.is_empty(), "moonbeam zone tags");
                assert!(zone.side.is_none(), "moonbeam zone side");
                assert!(zone.height_ft.is_none(), "moonbeam zone height_ft");
                assert!(!zone.ring, "moonbeam zone ring");
                assert!(zone.enter_on_moved_into, "moonbeam enter_on_moved_into");
                let movement = zone.movement.as_ref().expect("moonbeam zone move");
                assert_eq!(movement.activation, Activation::Action);
                assert_eq!(movement.max_ft, 60);
                let triggers = &zone.triggers;
                for (label, list) in [
                    ("on_appear", &triggers.on_appear),
                    ("on_enter", &triggers.on_enter),
                    ("on_turn_end", &triggers.on_turn_end),
                ] {
                    let [Effect::Save(save)] = list.as_slice() else {
                        panic!("moonbeam {label} must be one structured save");
                    };
                    assert_eq!(save.ability, AbilityName::Con, "moonbeam {label} ability");
                    assert_eq!(save.dc.as_text(), "{spell_dc}", "moonbeam {label} dc");
                    assert!(save.half, "moonbeam {label} half");
                    let [Effect::Damage(damage)] = save.on_fail.as_slice() else {
                        panic!("moonbeam {label} on_fail must be damage");
                    };
                    assert_eq!(damage.dice.as_text(), "2d10", "moonbeam {label} dice");
                    assert_eq!(damage.damage_type.as_str(), "radiant");
                }
                assert!(triggers.on_turn_start.is_empty());
                assert!(triggers.on_leave.is_empty());
                assert!(triggers.on_move.is_none());
                assert!(actual.todo.is_empty(), "moonbeam todo");
                assert_eq!(actual.manual.as_deref(), Some(MANUAL), "moonbeam manual");
                actual.target = None;
                expected.target = None;
                actual.duration = None;
                expected.duration = None;
                actual.effects.clear();
                expected.effects.clear();
                actual.zone = None;
                expected.zone = None;
                actual.manual = None;
                expected.manual = None;
            }
            // B2b-2: Spirit Guardians is now a structured 15 ft self-centred
            // persistent area. Assert the new shape first, then normalize the
            // fields that intentionally diverge from the pack's manual note.
            "spirit-guardians" => {
                const MANUAL: &str = "If the caster is evil, the damage is necrotic instead of radiant; the DM settles that clause.";
                assert_eq!(
                    actual.area,
                    Some(AreaSpec {
                        radius: 15,
                        shape: Some(AreaShape::Emanation),
                        width_ft: None,
                    }),
                    "spirit-guardians area"
                );
                assert_eq!(
                    actual.target.as_ref().map(|target| target.target_type),
                    Some(TargetType::SelfTarget),
                    "spirit-guardians is self-centred"
                );
                let duration = actual.duration.as_ref().expect("spirit-guardians duration");
                assert_eq!(duration.minutes, Some(10));
                assert_eq!(duration.rounds, None);
                assert_eq!(duration.until, None);
                assert_eq!(duration.permanent, None);
                assert_eq!(duration.ends_on, [], "spirit-guardians duration ends_on");
                assert!(actual.effects.is_empty(), "spirit-guardians effects");
                let zone = actual.zone.as_ref().expect("spirit-guardians zone");
                assert_eq!(
                    zone.area,
                    AreaSpec {
                        radius: 15,
                        shape: Some(AreaShape::Emanation),
                        width_ft: None,
                    },
                    "spirit-guardians zone area"
                );
                assert!(zone.follow_caster, "spirit-guardians zone follow_caster");
                assert_eq!(
                    zone.tags,
                    [combat_sim::content::schema::ZoneTag::SpeedHalved],
                    "spirit-guardians zone tags"
                );
                assert!(zone.side.is_none(), "spirit-guardians zone side");
                assert!(zone.height_ft.is_none(), "spirit-guardians zone height_ft");
                assert!(!zone.ring, "spirit-guardians zone ring");
                assert!(
                    zone.enter_on_moved_into,
                    "spirit-guardians enter_on_moved_into"
                );
                assert!(zone.movement.is_none(), "spirit-guardians has no zone move");
                let triggers = &zone.triggers;
                for (label, list) in [
                    ("on_enter", &triggers.on_enter),
                    ("on_turn_end", &triggers.on_turn_end),
                ] {
                    let [Effect::Save(save)] = list.as_slice() else {
                        panic!("spirit-guardians {label} must be one structured save");
                    };
                    assert_eq!(
                        save.ability,
                        AbilityName::Wis,
                        "spirit-guardians {label} ability"
                    );
                    assert_eq!(
                        save.dc.as_text(),
                        "{spell_dc}",
                        "spirit-guardians {label} dc"
                    );
                    assert!(save.half, "spirit-guardians {label} half");
                    let [Effect::Damage(damage)] = save.on_fail.as_slice() else {
                        panic!("spirit-guardians {label} on_fail must be damage");
                    };
                    assert_eq!(
                        damage.dice.as_text(),
                        "3d8",
                        "spirit-guardians {label} dice"
                    );
                    assert_eq!(damage.damage_type.as_str(), "radiant");
                }
                assert!(triggers.on_appear.is_empty());
                assert!(triggers.on_turn_start.is_empty());
                assert!(triggers.on_leave.is_empty());
                assert!(triggers.on_move.is_none());
                assert!(actual.todo.is_empty(), "spirit-guardians todo");
                assert_eq!(
                    actual.manual.as_deref(),
                    Some(MANUAL),
                    "spirit-guardians manual"
                );
                actual.area = None;
                expected.area = None;
                actual.target = None;
                expected.target = None;
                actual.duration = None;
                expected.duration = None;
                actual.effects.clear();
                expected.effects.clear();
                actual.zone = None;
                expected.zone = None;
                actual.manual = None;
                expected.manual = None;
            }
            _ => unreachable!("unexpected overlay spell `{id}`"),
        }
        if matches!(
            id,
            "burning-hands" | "fireball" | "lightning-bolt" | "thunderwave"
        ) {
            actual.effects.clear();
            expected.effects.clear();
        }

        // Anchored areas are centred on a point within range in the SRD text,
        // not on the caster: the hand-written overlay narrows `target` to a
        // zone. Assert that and normalize the pack baseline.
        if matches!(
            id,
            "fireball" | "web" | "faerie-fire" | "shatter" | "acid-splash"
        ) {
            assert_eq!(
                actual.target.as_ref().map(|target| target.target_type),
                Some(TargetType::Zone),
                "`{id}` must be a point-centred area"
            );
            expected.target = actual.target.clone();
        }

        // #373 gives every SRD pack spell a read-only `spell_catalog`; the
        // hand-written overlay stays free of it (overlay priority unchanged).
        // Assert the catalog's basic shape before normalizing both sides so
        // the equality check below still guards every other field.
        let catalog = expected
            .spell_catalog
            .as_ref()
            .unwrap_or_else(|| panic!("`{id}` pack spell lost its spell catalog"));
        assert_eq!(
            catalog.level as i32,
            expected.slot_level.unwrap_or(0),
            "`{id}` catalog level disagrees with slot_level"
        );
        assert!(catalog.school.is_some(), "`{id}` catalog school missing");
        assert!(
            catalog.range_text.is_some(),
            "`{id}` catalog range text missing"
        );
        assert!(
            catalog.duration_text.is_some(),
            "`{id}` catalog duration text missing"
        );
        assert!(
            actual.spell_catalog.is_none(),
            "`{id}` hand-written overlay must not inherit the pack catalog"
        );
        expected.spell_catalog = None;

        assert_eq!(actual, expected, "overlay mismatch for `{id}`");
    }
}

/// Assert the structured one-shot save shape of a TASK-0127 AoE spell: a
/// single save effect with the given ability and the shared `{spell_dc}`
/// placeholder, half damage on a success, and an `on_fail` that opens with
/// the given damage (plus one optional push away).
fn assert_save_half(
    ability: &Ability,
    save_ability: AbilityName,
    dice: &str,
    damage_type: &str,
    push_ft: Option<i32>,
) {
    let [Effect::Save(save)] = ability.effects.as_slice() else {
        panic!("`{}` must be one structured save", ability.id);
    };
    assert_eq!(save.ability, save_ability, "`{}` save ability", ability.id);
    assert_eq!(save.dc.as_text(), "{spell_dc}", "`{}` save dc", ability.id);
    assert!(
        save.half,
        "`{}` must take half damage on a success",
        ability.id
    );
    assert!(!save.ignore_cover, "`{}` ignore_cover", ability.id);
    let mut on_fail = save.on_fail.iter();
    let Effect::Damage(damage) = on_fail
        .next()
        .unwrap_or_else(|| panic!("`{}` on_fail must open with damage", ability.id))
    else {
        panic!("`{}` on_fail must open with damage", ability.id);
    };
    assert_eq!(damage.dice.as_text(), dice, "`{}` damage", ability.id);
    assert_eq!(
        damage.damage_type.as_str(),
        damage_type,
        "`{}` damage type",
        ability.id
    );
    if let Some(distance) = push_ft {
        assert!(
            matches!(
                on_fail.next(),
                Some(Effect::ForcedMove(push))
                    if push.distance == distance && push.direction == Direction::Away
            ),
            "`{}` must push {distance} ft away",
            ability.id
        );
    }
    assert_eq!(
        on_fail.next(),
        None,
        "`{}` on_fail has unexpected extras",
        ability.id
    );
    assert!(
        save.on_success.is_empty(),
        "`{}` half damage is modelled by `half`, not on_success",
        ability.id
    );
}

#[test]
fn real_content_checks_clean_for_both_rulesets() {
    for manifest in [RULES_2014, RULES_2024] {
        let registry = load_ruleset(manifest);
        let report = content::check(&registry);
        assert!(
            !report.has_errors(),
            "{manifest}: {} errors",
            report.error_count()
        );
    }
}

#[test]
fn handwritten_creature_ids_keep_their_semantics() {
    let y2014 = load_ruleset(RULES_2014);
    let guard = y2014.creatures.get("guard").expect("2014 guard");
    assert_eq!(guard.ac(), 16);
    assert_eq!(guard.speed().walk, 30);
    let source = y2014
        .source_of(ItemKind::Creature, "guard")
        .expect("2014 guard source")
        .to_string()
        .replace('\\', "/");
    assert!(
        source.ends_with("LetsPlay/Rules/combat/2014/monsters/guard.yaml"),
        "unexpected source: {source}"
    );

    let y2024 = load_ruleset(RULES_2024);
    let guard = y2024.creatures.get("guard").expect("2024 guard");
    assert_eq!(guard.ac(), 16);
    assert_eq!(guard.speed().walk, 30);
    let source = y2024
        .source_of(ItemKind::Creature, "guard")
        .expect("2024 guard source")
        .to_string()
        .replace('\\', "/");
    assert!(
        source.ends_with("LetsPlay/Rules/combat/2024/monsters/guard.yaml"),
        "unexpected source: {source}"
    );
}

#[test]
fn real_campaign_loads_checks_and_simulates_once() {
    if !Path::new(MANIFEST).exists() {
        eprintln!(
            "skipping real_campaign_loads_checks_and_simulates_once: \
             LetsPlay/Saves/2026-10-19-01/combat/campaign.yaml is absent"
        );
        return;
    }
    let sources = ContentSources {
        campaign: Some(MANIFEST.into()),
        ..ContentSources::default()
    };
    let registry = sources.load().expect("real campaign content should load");
    let report = content::check(&registry);
    assert!(
        !report.has_errors(),
        "real content check reported {} errors",
        report.error_count()
    );
    let content = Arc::new(registry);
    let mut encounters: Vec<String> = content.encounters.ids().map(ToString::to_string).collect();
    encounters.sort();
    assert!(!encounters.is_empty(), "real campaign has no encounters");
    for encounter in encounters {
        let options = NewEncounter {
            encounter: encounter.clone(),
            party: PARTY.iter().map(ToString::to_string).collect(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        };
        let state = EncounterState::from_encounter_shared(content.clone(), &options)
            .unwrap_or_else(|error| panic!("failed to build `{encounter}`: {error:#}"));
        let ai = Ai::prepare(&state);
        let mut rng = dice::seeded_rng(20261019);
        sim::play(state, &ai, &mut rng, 100, &mut NullSink)
            .unwrap_or_else(|error| panic!("simulation of `{encounter}` failed: {error:#}"));
    }
}

/// One scripted attack roll; any further roll means a damage die was consumed.
struct OneRollRng {
    value: u32,
    rolls: usize,
}

impl OneRollRng {
    fn new(value: u32) -> Self {
        Self { value, rolls: 0 }
    }
}

impl DiceRng for OneRollRng {
    fn roll_die(&mut self, sides: u32) -> u32 {
        assert_eq!(
            self.rolls, 0,
            "an unarmed strike of 1 + STR must not roll a damage die"
        );
        self.rolls += 1;
        assert!(
            self.value <= sides,
            "scripted value {} does not fit on d{sides}",
            self.value
        );
        self.value
    }
}

/// Guards the committed SRD data: SRD 5.1 and SRD 5.2.1 both say an unarmed
/// strike deals `1 + Strength modifier`, so a hit rolls only the attack d20.
#[test]
fn srd_unarmed_strike_is_one_plus_strength_in_both_editions() {
    const SCENE_LIB: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/srd-unarmed");
    for (edition, manifest) in [("2014", RULES_2014), ("2024", RULES_2024)] {
        let registry = load_ruleset(manifest);
        let damage = registry
            .rules
            .combat_actions
            .as_ref()
            .and_then(|actions| actions.unarmed_strike.as_ref())
            .and_then(|rule| rule.damage.as_ref())
            .unwrap_or_else(|| panic!("{edition} merged rules lost unarmed strike damage"))
            .as_text();
        assert_eq!(damage, "1+{str}", "{edition} merged unarmed damage");

        let sources = ContentSources {
            campaign: Some(manifest.into()),
            libraries: vec![SCENE_LIB.into()],
            ..ContentSources::default()
        };
        let content = Arc::new(
            sources
                .load()
                .expect("SRD content plus the unarmed regression scene should load"),
        );
        let mut state = EncounterState::from_encounter_shared(
            content,
            &NewEncounter {
                encounter: "srd-unarmed-duel".to_string(),
                party: vec!["guard".to_string()],
                party_zone: None,
                adds: Vec::new(),
                in_lair: false,
            },
        )
        .expect("the SRD unarmed duel should build");
        let mimic = state.find_index("Mimic").expect("mimic present");
        let before = state.combatants[mimic].hp;
        let mut log = Vec::new();
        engine::attack_unarmed(
            &mut state,
            "Guard",
            "Mimic",
            &UnarmedOptions::default(),
            &mut OneRollRng::new(15),
            &mut log,
        )
        .expect("the unarmed strike should resolve");
        // Guard STR 13 is +1, so a hit deals exactly 1 + 1 = 2.
        assert_eq!(before - state.combatants[mimic].hp, 2, "{edition}: {log:?}");
        assert!(
            log.iter().any(|line| line.contains("2 bludgeoning (2)")),
            "{edition}: {log:?}"
        );
    }
}
