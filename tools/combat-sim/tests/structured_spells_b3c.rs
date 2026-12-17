use combat_sim::content::schema::{
    Ability, AbilityName, Creature, Encounter, Scene, SpellSchool, ZoneTag,
};
use combat_sim::content::{check, Severity};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, apply_escape_zone, plan_escape_zone, MoveTarget, UseOptions};
use combat_sim::space::{AreaShape, CellPos, Footprint, Position, SpatialPose};
use combat_sim::state::{ActiveCondition, EncounterState, NewEncounter};
use serde_json::{json, Value};

const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);

fn source() -> ContentSource {
    ContentSource::new("synthetic-b3c", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic B3c content should deserialize")
}

fn load_real_edition(edition: &str) -> ContentRegistry {
    let manifest = match edition {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
        other => panic!("unknown edition `{other}`"),
    };
    ContentSources {
        campaign: Some(manifest.into()),
        ..ContentSources::default()
    }
    .load()
    .unwrap_or_else(|e| panic!("real {edition} content should load: {e:#}"))
}

type ActorSpec<'a> = (&'a str, &'a str, [i32; 2], i32, i32, i32);

fn build_grid_encounter(
    edition: &str,
    caster_pos: [i32; 2],
    actors: &[ActorSpec<'_>], // (name, side, pos, hp, str, dex)
) -> EncounterState {
    let mut registry = load_real_edition(edition);

    let scene: Scene = from_value(json!({
        "id": "b3c-arena",
        "name": "B3c Arena",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec![".".repeat(20); 16]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    let caster: Creature = from_value(json!({
        "id": "b3c-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 9,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "prof": 4,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 18, "wis": 18, "cha": 12},
        "spellcasting": {"ability": "int", "attack": 8, "dc": 16},
        "resources": {
            "spell-slot-3": {"max": 3, "recharge": "long"},
            "spell-slot-4": {"max": 3, "recharge": "long"},
            "spell-slot-5": {"max": 3, "recharge": "long"},
            "spell-slot-6": {"max": 2, "recharge": "long"}
        },
        "actions": [
            {"ref": "stinking-cloud"},
            {"ref": "sleet-storm"},
            {"ref": "black-tentacles"},
            {"ref": "cloudkill"},
            {"ref": "insect-plague"},
            {"ref": "ice-storm"},
            {"ref": "guardian-of-faith"}
        ]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let mut members = vec![json!({
        "creature": "b3c-caster",
        "name": "Caster",
        "pos": caster_pos
    })];
    for &(name, side, pos, hp, str_score, dex_score) in actors {
        let id = format!("b3c-{}", name.to_ascii_lowercase());
        let actor: Creature = from_value(json!({
            "id": id,
            "name": name,
            "kind": "monster",
            "side": side,
            "ac": 12,
            "hp": hp,
            "speed": {"walk": 30},
            "abilities": {
                "str": str_score,
                "dex": dex_score,
                "con": 6,
                "int": 10,
                "wis": 10,
                "cha": 10
            }
        }));
        registry.creatures.insert(actor.id.clone(), actor, source());
        members.push(json!({
            "creature": id,
            "name": name,
            "pos": pos
        }));
    }

    let encounter: Encounter = from_value(json!({
        "id": "b3c-fight",
        "name": "B3c Fight",
        "scene": "b3c-arena",
        "party_zone": "floor",
        "members": members
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "b3c-fight".into(),
            party: Vec::new(),
            party_zone: Some("floor".into()),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("build B3c encounter");
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    for combatant in &mut state.combatants {
        combatant.pose = match combatant.position() {
            Position::Cell { x, y } => Some(SpatialPose {
                cell: CellPos { x, y, z: 0 },
                footprint: Footprint::ONE,
                facing: None,
            }),
            Position::Zone { .. } => None,
        };
    }
    state
}

#[test]
fn b3c_data_shape_and_edition_differences() {
    for edition in ["2014", "2024"] {
        let reg = load_real_edition(edition);
        for id in [
            "stinking-cloud",
            "sleet-storm",
            "black-tentacles",
            "cloudkill",
            "insect-plague",
            "ice-storm",
            "guardian-of-faith",
        ] {
            let ability = reg
                .abilities
                .get(id)
                .unwrap_or_else(|| panic!("{edition} missing {id}"));
            assert!(ability.spell.is_some(), "{edition} {id} needs spell block");
            assert!(ability.zone.is_some(), "{edition} {id} needs zone block");
            assert!(ability.manual.is_some(), "{edition} {id} needs manual");
        }

        let sleet = reg.abilities.get("sleet-storm").unwrap();
        let sleet_area = &sleet.zone.as_ref().unwrap().area;
        assert_eq!(sleet_area.shape, Some(AreaShape::Cylinder));
        if edition == "2014" {
            assert_eq!(sleet_area.radius, 40);
            assert_eq!(sleet_area.width_ft, Some(20));
        } else {
            assert_eq!(sleet_area.radius, 20);
            assert_eq!(sleet_area.width_ft, Some(40));
        }

        let tentacles = reg.abilities.get("black-tentacles").unwrap();
        let tz = tentacles.zone.as_ref().unwrap();
        let esc = tz.escape.as_ref().unwrap();
        if edition == "2014" {
            assert!(tz.triggers.on_appear.is_empty());
            assert!(!tz.triggers.on_turn_start.is_empty());
            assert!(tz.triggers.on_turn_end.is_empty());
            assert_eq!(esc.ability, Some(AbilityName::Str));
            assert_eq!(esc.alt_ability, Some(AbilityName::Dex));
        } else {
            assert!(!tz.triggers.on_appear.is_empty());
            assert!(!tz.triggers.on_turn_end.is_empty());
            assert!(tz.triggers.on_turn_start.is_empty());
            assert_eq!(esc.skill.as_deref(), Some("athletics"));
        }

        let cloudkill = reg.abilities.get("cloudkill").unwrap();
        let cz = cloudkill.zone.as_ref().unwrap();
        assert_eq!(cz.auto_move_away_ft, Some(10));
        assert_eq!(cz.enter_on_moved_into, edition == "2024");

        let plague = reg.abilities.get("insect-plague").unwrap();
        let pz = plague.zone.as_ref().unwrap();
        assert!(pz.tags.contains(&ZoneTag::DifficultTerrain));
        assert!(pz.tags.contains(&ZoneTag::LightlyObscured));

        let ice = reg.abilities.get("ice-storm").unwrap();
        assert!(!ice.concentration);
        assert_eq!(
            ice.spell.as_ref().unwrap().school,
            Some(SpellSchool::Evocation)
        );
        let upcast = ice.spell.as_ref().unwrap().upcast.as_ref().unwrap();
        assert_eq!(
            upcast.dice_by_level.get(&5).map(String::as_str),
            Some(if edition == "2014" { "3d8" } else { "3d10" })
        );

        let gof = reg.abilities.get("guardian-of-faith").unwrap();
        assert!(!gof.concentration);
        let gz = gof.zone.as_ref().unwrap();
        assert!(gz.hostile_only);
        assert_eq!(gz.damage_pool, Some(60));
        assert_eq!(!gz.triggers.on_turn_start.is_empty(), edition == "2024");
    }
}

#[test]
fn cloudkill_auto_moves_10_ft_away_and_respects_edition_sweep() {
    for edition in ["2014", "2024"] {
        // Caster at (2,5), zone cast at (4,5) -> drifts +2 cells east to (6,5) on round 2.
        // Target at (10,5) is 30 ft from (4,5) (outside 20-ft sphere) and 20 ft from (6,5) (inside).
        let mut state =
            build_grid_encounter(edition, [2, 5], &[("Enemy", "enemy", [10, 5], 100, 10, 10)]);
        let mut rng = seeded_rng(42);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            "cloudkill",
            &UseOptions {
                targets: vec!["4,5".to_string()],
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("cast cloudkill");
        assert_eq!(state.zones.len(), 1);
        assert_eq!(state.combatants[1].hp, 100);

        engine::next_turn(&mut state, &mut rng, &mut log).expect("enemy turn");
        assert_eq!(state.combatants[1].hp, 100);
        engine::next_turn(&mut state, &mut rng, &mut log).expect("caster round 2");
        assert_eq!(state.round, 2);

        assert!(
            log.iter()
                .any(|l| l.contains("ZONE MOVED:") && l.contains("(6,5) (10 ft)")),
            "{edition} expected ZONE MOVED to (6,5), got: {log:?}"
        );
        if edition == "2014" {
            assert_eq!(state.combatants[1].hp, 100);
        } else {
            assert!(
                state.combatants[1].hp < 100,
                "2024 cloudkill sweep should damage Enemy"
            );
        }
    }
}

#[test]
fn guardian_of_faith_skips_allies_and_vanishes_at_60_damage_pool() {
    let mut state = build_grid_encounter(
        "2024",
        [2, 5],
        &[
            ("Ally", "party", [6, 5], 80, 10, 10),
            ("GoblinA", "enemy", [9, 5], 100, 10, 2),
            ("GoblinB", "enemy", [9, 6], 100, 10, 2),
            ("GoblinC", "enemy", [9, 7], 100, 10, 2),
        ],
    );
    let mut rng = seeded_rng(7);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "guardian-of-faith",
        &UseOptions {
            targets: vec!["6,5".to_string()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("cast guardian-of-faith");
    assert_eq!(state.zones.len(), 1);
    assert_eq!(state.zones[0].damage_pool_remaining, Some(60));

    // Ally starts turn inside the 10-ft sphere -> skipped because hostile_only.
    engine::next_turn(&mut state, &mut rng, &mut log).expect("ally turn");
    assert_eq!(state.combatants[1].hp, 80);
    assert_eq!(state.zones[0].damage_pool_remaining, Some(60));

    // Move GoblinA/B/C inside 10 ft of (6,5) and advance turns until 60-damage pool empties.
    let mut total_enemy_loss = 0;
    for (enemy_idx, (name, y)) in [
        (2usize, ("GoblinA", 5)),
        (3, ("GoblinB", 6)),
        (4, ("GoblinC", 7)),
    ] {
        if state.zones.is_empty() {
            break;
        }
        state.combatants[enemy_idx].speed_left = 30;
        let hp_before = state.combatants[enemy_idx].hp;
        engine::move_to(
            &mut state,
            name,
            &MoveTarget::Cell(7, y),
            false,
            &mut rng,
            &mut log,
        )
        .expect("move enemy in");
        total_enemy_loss += hp_before - state.combatants[enemy_idx].hp;
    }
    for _ in 0..15 {
        if state.zones.is_empty() {
            break;
        }
        engine::next_turn(&mut state, &mut rng, &mut log).expect("next turn");
    }
    assert!(
        state.zones.is_empty(),
        "guardian-of-faith should vanish once 60 damage is dealt; log: {log:?}"
    );
    assert!(
        log.iter()
            .any(|l| l.contains("ZONE EXPIRED:") && l.contains("damage pool exhausted")),
        "expected damage pool exhausted log, got: {log:?}"
    );
    assert!(total_enemy_loss > 0);
}

#[test]
fn ice_storm_upcasts_only_bludgeoning_and_expires_after_one_round() {
    for edition in ["2014", "2024"] {
        let mut state =
            build_grid_encounter(edition, [2, 5], &[("Target", "enemy", [6, 5], 100, 10, 2)]);
        let mut rng = seeded_rng(11);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            "ice-storm",
            &UseOptions {
                targets: vec!["6,5".to_string()],
                slot_level: Some(5),
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("cast upcast ice-storm");

        assert_eq!(state.zones.len(), 1);
        assert_eq!(state.zones[0].remaining_rounds, Some(1));
        assert!(state.combatants[1].hp < 100);
        let expected_bludgeoning = if edition == "2014" { "3d8" } else { "3d10" };
        assert!(
            log.iter().any(|l| l.contains(expected_bludgeoning)),
            "{edition} expected {expected_bludgeoning} in log: {log:?}"
        );
        assert!(
            log.iter().any(|l| l.contains("4d6")),
            "{edition} expected unscaled 4d6 cold in log: {log:?}"
        );

        engine::next_turn(&mut state, &mut rng, &mut log).expect("target turn");
        assert_eq!(state.zones.len(), 1);
        engine::next_turn(&mut state, &mut rng, &mut log).expect("caster round 2");
        assert!(
            state.zones.is_empty(),
            "ice-storm zone should expire on round 2"
        );
    }
}

#[test]
fn black_tentacles_2014_escape_picks_higher_of_str_or_dex() {
    let mut state = build_grid_encounter("2014", [2, 5], &[("Agile", "enemy", [6, 5], 80, 8, 18)]);
    let mut rng = seeded_rng(3);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "black-tentacles",
        &UseOptions {
            targets: vec!["6,5".to_string()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("cast 2014 black-tentacles");

    engine::next_turn(&mut state, &mut rng, &mut log).expect("agile turn");
    if !state.combatants[1]
        .conditions
        .iter()
        .any(|c| c.condition == "restrained")
    {
        state.combatants[1].conditions.push(ActiveCondition {
            condition: "restrained".into(),
            source: Some("Caster".into()),
            linked: None,
            created_by: Some("black-tentacles".into()),
            cast_level: Some(4),
            duration: None,
            ends_on: Vec::new(),
            save_ends: None,
            concentration: true,
            applied_round: 1,
            charges: None,
            notes: None,
        });
    }
    let zone_id = state.zones[0].id.clone();
    let plan = plan_escape_zone(&state, &zone_id, "Agile").expect("plan escape");
    assert_eq!(
        plan.escape_ability,
        Some(AbilityName::Dex),
        "2014 black-tentacles escape should pick DEX (+4) over STR (-1)"
    );
    apply_escape_zone(&mut state, &plan, &mut rng, &mut log).expect("apply escape");
}

#[test]
fn b3c_content_check_rejects_invalid_new_zone_fields() {
    let mut reg = load_real_edition("2024");
    let bad_abilities: Vec<Ability> = from_value(json!([
        {
            "id": "bad-auto-move-follow",
            "activation": "action",
            "target": {"type": "self"},
            "zone": {
                "area": {"shape": "sphere", "radius": 10},
                "follow_caster": true,
                "auto_move_away_ft": 10
            }
        },
        {
            "id": "bad-auto-move-step",
            "activation": "action",
            "target": {"type": "zone"},
            "zone": {
                "area": {"shape": "sphere", "radius": 10},
                "auto_move_away_ft": 7
            }
        },
        {
            "id": "bad-damage-pool",
            "activation": "action",
            "target": {"type": "zone"},
            "zone": {
                "area": {"shape": "sphere", "radius": 10},
                "damage_pool": 0
            }
        },
        {
            "id": "bad-alt-ability",
            "activation": "action",
            "target": {"type": "zone"},
            "zone": {
                "area": {"shape": "sphere", "radius": 10},
                "escape": {
                    "condition": "restrained",
                    "ability": "str",
                    "alt_ability": "str",
                    "activation": "action"
                }
            }
        }
    ]));
    for ab in bad_abilities {
        reg.abilities.insert(ab.id.clone(), ab, source());
    }
    let report = check(&reg);
    let errors: Vec<String> = report
        .issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .map(|i| i.message.clone())
        .collect();
    assert!(
        errors.iter().any(|e| e.contains("bad-auto-move-follow")),
        "missing follow_caster error: {errors:?}"
    );
    assert!(
        errors.iter().any(|e| e.contains("bad-auto-move-step")),
        "missing multiple-of-5 error: {errors:?}"
    );
    assert!(
        errors.iter().any(|e| e.contains("bad-damage-pool")),
        "missing damage_pool error: {errors:?}"
    );
    assert!(
        errors.iter().any(|e| e.contains("bad-alt-ability")),
        "missing alt_ability error: {errors:?}"
    );
}
