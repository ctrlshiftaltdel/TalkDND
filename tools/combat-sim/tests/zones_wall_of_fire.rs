//! B2b-5: Wall of Fire is a structured persistent wall in both editions, with a
//! chosen side and ring placement (`docs/SPELLCASTING.md` §11.1.5, §11.3,
//! §11.5, §11.6 Z-23 / Z-53–Z-57, §11.7 B2b-5, §11.8 DEC-B2-23..26,
//! §11.9 U-B2-13).
//!
//! The content is the real `LetsPlay/Rules/combat` layer; the scene, caster and
//! probes are synthetic so every cell is known.

use std::collections::BTreeSet;

use combat_sim::content::schema::{
    AbilityName, AreaSpec, Creature, Effect, Encounter, Scene, ZoneSide,
};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, MoveTarget, UseOptions, ZoneCastOptions};
use combat_sim::space::{AreaShape, CellPos, Facing, Footprint, Position, SpatialPose};
use combat_sim::state::{EncounterState, NewEncounter, ZoneGeometry, ZoneOrigin};
use serde_json::{json, Value};

const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);

const MANUAL: &str = "The wall is opaque and blocks sight (settled by the DM until wall line-of-sight geometry exists); a creature that enters the wall and also ends its turn inside in the same turn settles once (per-turn fired approximation), settled by the DM.";

fn source() -> ContentSource {
    ContentSource::new("synthetic-wall-of-fire", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic wall-of-fire content should deserialize")
}

fn manifest(ruleset: &str) -> &'static str {
    match ruleset {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
        other => panic!("unknown ruleset `{other}`"),
    }
}

fn load(ruleset: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(manifest(ruleset).into()),
        ..ContentSources::default()
    }
    .load()
    .unwrap_or_else(|error| panic!("{ruleset}: real ruleset should load: {error}"))
}

fn probe(x: i32, y: i32) -> String {
    format!("P_{x:02}_{y:02}")
}

/// Builds a grid encounter over the real wall-of-fire data. `probes` are
/// `(x, y)` cells; every probe is a separate combatant with a known name.
fn state(ruleset: &str, caster: (i32, i32), probes: &[(i32, i32)]) -> EncounterState {
    let mut registry = load(ruleset);

    let scene: Scene = from_value(json!({
        "id": "wall-of-fire-grid",
        "name": "Wall of Fire Grid",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec![".".repeat(40); 40]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    let caster_creature: Creature = from_value(json!({
        "id": "wall-of-fire-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 9,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 4,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 16, "wis": 12, "cha": 10},
        "spellcasting": {"ability": "int", "attack": 7, "dc": 15},
        "resources": {
            "spell-slot-3": {"max": 4, "recharge": "long"},
            "spell-slot-4": {"max": 6, "recharge": "long"},
            "spell-slot-5": {"max": 2, "recharge": "long"}
        },
        "actions": [{"ref": "wall-of-fire"}, {"ref": "fireball"}]
    }));
    registry
        .creatures
        .insert(caster_creature.id.clone(), caster_creature, source());

    let probe_creature: Creature = from_value(json!({
        "id": "wall-of-fire-probe",
        "name": "Probe",
        "kind": "monster",
        "side": "enemy",
        "ac": 12,
        "hp": 200,
        "speed": {"walk": 60},
        "init_bonus": 0,
        "prof": 2,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
    }));
    registry
        .creatures
        .insert(probe_creature.id.clone(), probe_creature, source());

    let mut members = vec![json!({
        "creature": "wall-of-fire-caster",
        "name": "Caster",
        "pos": [caster.0, caster.1]
    })];
    for &(x, y) in probes {
        members.push(json!({
            "creature": "wall-of-fire-probe",
            "name": probe(x, y),
            "pos": [x, y]
        }));
    }
    let encounter: Encounter = from_value(json!({
        "id": "wall-of-fire-fight",
        "name": "Wall of Fire Fight",
        "scene": "wall-of-fire-grid",
        "party_zone": "floor",
        "members": members
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "wall-of-fire-fight".into(),
            party: Vec::new(),
            party_zone: Some("floor".into()),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("wall-of-fire encounter builds");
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

fn ready(state: &mut EncounterState, name: &str) {
    let index = state.find_index(name).expect("combatant exists");
    state.combatants[index].action_used = false;
    state.combatants[index].bonus_action_used = false;
    state.combatants[index].speed_left = 60;
}

fn cast(
    state: &mut EncounterState,
    ability: &str,
    center: &str,
    slot: Option<i32>,
    zone: ZoneCastOptions,
) -> anyhow::Result<Vec<String>> {
    ready(state, "Caster");
    let mut rng = seeded_rng(11);
    let mut log = Vec::new();
    engine::use_ability(
        state,
        "Caster",
        ability,
        &UseOptions {
            targets: vec![center.to_string()],
            slot_level: slot,
            zone,
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )?;
    Ok(log)
}

fn move_to(state: &mut EncounterState, who: &str, x: i32, y: i32) -> Vec<String> {
    ready(state, who);
    let mut rng = seeded_rng(13);
    let mut log = Vec::new();
    engine::move_to(
        state,
        who,
        &MoveTarget::Cell(x, y),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap_or_else(|error| panic!("{who} moves to {x},{y}: {error}"));
    log
}

fn run_turns(state: &mut EncounterState, turns: usize) -> Vec<String> {
    let mut rng = seeded_rng(23);
    let mut log = Vec::new();
    for _ in 0..turns {
        engine::next_turn(state, &mut rng, &mut log).expect("next turn");
    }
    log
}

fn slot_current(state: &EncounterState, resource: &str) -> i32 {
    state.combatants[0]
        .resources
        .get(resource)
        .map(|resource| resource.current)
        .unwrap_or(0)
}

fn action_used(state: &EncounterState) -> bool {
    state.combatants[0].action_used
}

/// Names of the probes that took damage in `log`.
fn damage_names(log: &[String]) -> BTreeSet<String> {
    log.iter()
        .filter(|line| line.contains(" takes ") && line.contains(" damage ("))
        .filter_map(|line| line.split_whitespace().next())
        .filter(|word| word.starts_with("P_"))
        .map(str::to_string)
        .collect()
}

/// Names of the probes that rolled a DEX save in `log`.
fn save_names(log: &[String]) -> BTreeSet<String> {
    log.iter()
        .filter(|line| line.contains(" DEX save:"))
        .filter_map(|line| line.split_whitespace().next())
        .filter(|word| word.starts_with("P_"))
        .map(str::to_string)
        .collect()
}

fn assert_only_six_d8(log: &[String]) {
    let damage: Vec<&String> = log
        .iter()
        .filter(|line| line.contains(" damage ("))
        .collect();
    assert!(!damage.is_empty(), "expected a damage line: {log:?}");
    for line in damage {
        assert!(line.contains("6d8"), "5th-level wall must roll 6d8: {line}");
        assert!(!line.contains("5d8"), "base dice leaked: {line}");
    }
}

fn wall_geometry(state: &EncounterState) -> (i32, i32, bool) {
    match state.zones[0].geometry {
        ZoneGeometry::Wall {
            length_ft,
            height_ft,
            ring,
        } => (length_ft, height_ft, ring),
        ZoneGeometry::Area { .. } => panic!("line shape must become a wall"),
    }
}

fn fixed_origin(state: &EncounterState) -> (Position, Option<Facing>) {
    match &state.zones[0].origin {
        ZoneOrigin::Fixed { position, facing } => (position.clone(), *facing),
        ZoneOrigin::Caster { .. } => panic!("wall zones have a fixed origin"),
    }
}

// ---------------------------------------------------------------------------
// Z-23: appearance save, wall interior end of turn, chosen side, ring, upcast.
// ---------------------------------------------------------------------------

#[test]
fn z23_appearance_settles_one_dex_save_for_every_creature_in_the_wall() {
    for edition in ["2014", "2024"] {
        let probes = [(14, 10), (18, 10), (14, 8), (14, 12), (30, 30)];
        let mut state = state(edition, (14, 2), &probes);
        let log = cast(
            &mut state,
            "wall-of-fire",
            "14,10",
            None,
            ZoneCastOptions {
                side: Some(ZoneSide::Near),
                ..ZoneCastOptions::default()
            },
        )
        .unwrap_or_else(|error| panic!("{edition} wall casts: {error}"));

        let expected: BTreeSet<String> = [probe(14, 10), probe(18, 10)].into_iter().collect();
        assert_eq!(save_names(&log), expected, "{edition} on_appear: {log:?}");
        assert_eq!(damage_names(&log), expected, "{edition} on_appear damage");
        assert!(
            !save_names(&log).contains(&probe(14, 8)),
            "{edition}: the near band is outside the wall at cast time"
        );
        assert!(
            !damage_names(&log).contains(&probe(14, 12)),
            "{edition}: the far band is outside the wall at cast time"
        );
    }
}

#[test]
fn z23_entering_the_wall_settles_fire_without_a_save() {
    for edition in ["2014", "2024"] {
        let mut state = state(edition, (14, 2), &[(14, 8)]);
        let setup = cast(
            &mut state,
            "wall-of-fire",
            "14,10",
            None,
            ZoneCastOptions {
                side: Some(ZoneSide::Near),
                ..ZoneCastOptions::default()
            },
        )
        .unwrap_or_else(|error| panic!("{edition} wall casts: {error}"));
        assert!(
            damage_names(&setup).is_empty(),
            "{edition}: a creature outside the wall takes nothing at cast time"
        );

        let log = move_to(&mut state, &probe(14, 8), 14, 10);
        assert_eq!(
            damage_names(&log),
            [probe(14, 8)].into_iter().collect(),
            "{edition} on_enter: {log:?}"
        );
        assert!(
            save_names(&log).is_empty(),
            "{edition}: entering the wall has no save: {log:?}"
        );
    }
}

#[test]
fn z23_ending_the_turn_inside_the_wall_settles_fire_and_leaving_first_avoids_it() {
    for edition in ["2014", "2024"] {
        // Inside for the whole turn: the side trigger covers the wall interior.
        let mut inside = state(edition, (14, 2), &[(14, 10)]);
        cast(
            &mut inside,
            "wall-of-fire",
            "14,10",
            None,
            ZoneCastOptions {
                side: Some(ZoneSide::Near),
                ..ZoneCastOptions::default()
            },
        )
        .unwrap_or_else(|error| panic!("{edition} wall casts: {error}"));
        let hp_after_cast = inside.combatants[1].hp;
        let log = run_turns(&mut inside, 2);
        assert!(
            damage_names(&log).contains(&probe(14, 10)),
            "{edition}: ending the turn inside hurts: {log:?}"
        );
        assert!(
            save_names(&log).is_empty(),
            "{edition}: the turn-end tick has no save: {log:?}"
        );
        assert!(
            inside.combatants[1].hp < hp_after_cast,
            "{edition}: the tick actually removes HP"
        );

        // Starts inside, walks out before ending the turn: no tick. The data
        // has no `on_turn_start`, so the start of the turn settles nothing.
        let mut left = state(edition, (14, 2), &[(14, 10)]);
        cast(
            &mut left,
            "wall-of-fire",
            "14,10",
            None,
            ZoneCastOptions {
                side: Some(ZoneSide::Near),
                ..ZoneCastOptions::default()
            },
        )
        .unwrap_or_else(|error| panic!("{edition} wall casts: {error}"));
        let hp_after_cast = left.combatants[1].hp;
        let start = run_turns(&mut left, 1);
        assert!(
            damage_names(&start).is_empty(),
            "{edition}: no on_turn_start: {start:?}"
        );
        let moved = move_to(&mut left, &probe(14, 10), 14, 7);
        assert!(
            damage_names(&moved).is_empty(),
            "{edition}: leaving the wall settles nothing: {moved:?}"
        );
        let end = run_turns(&mut left, 1);
        assert!(
            damage_names(&end).is_empty(),
            "{edition}: outside the wall at end of turn: {end:?}"
        );
        assert_eq!(
            left.combatants[1].hp, hp_after_cast,
            "{edition}: the probe takes no further damage"
        );
    }
}

#[test]
fn z23_selected_side_settles_only_that_band_and_the_wall() {
    let probes = [(14, 8), (14, 7), (14, 12), (14, 10)];
    for edition in ["2014", "2024"] {
        let mut near = state(edition, (14, 2), &probes);
        cast(
            &mut near,
            "wall-of-fire",
            "14,10",
            None,
            ZoneCastOptions {
                side: Some(ZoneSide::Near),
                ..ZoneCastOptions::default()
            },
        )
        .unwrap_or_else(|error| panic!("{edition} near casts: {error}"));
        let log = run_turns(&mut near, 5);
        let hit = damage_names(&log);
        assert!(hit.contains(&probe(14, 8)), "{edition} near 10 ft: {log:?}");
        assert!(
            hit.contains(&probe(14, 10)),
            "{edition} inside wall: {log:?}"
        );
        assert!(
            !hit.contains(&probe(14, 12)),
            "{edition}: far side untouched: {log:?}"
        );
        assert!(
            !hit.contains(&probe(14, 7)),
            "{edition}: beyond 10 ft untouched: {log:?}"
        );
        let view = engine::zone_status(&near);
        assert_eq!(view[0].side, Some(ZoneSide::Near));
        assert!(!view[0].ring);
        assert_eq!(view[0].shape, "line");
        assert_eq!(view[0].size_ft, 60);

        let mut far = state(edition, (14, 2), &probes);
        cast(
            &mut far,
            "wall-of-fire",
            "14,10",
            None,
            ZoneCastOptions {
                side: Some(ZoneSide::Far),
                ..ZoneCastOptions::default()
            },
        )
        .unwrap_or_else(|error| panic!("{edition} far casts: {error}"));
        let log = run_turns(&mut far, 5);
        let hit = damage_names(&log);
        assert!(hit.contains(&probe(14, 12)), "{edition} far 10 ft: {log:?}");
        assert!(
            hit.contains(&probe(14, 10)),
            "{edition} inside wall: {log:?}"
        );
        assert!(
            !hit.contains(&probe(14, 8)),
            "{edition}: near side untouched: {log:?}"
        );
        let view = engine::zone_status(&far);
        assert_eq!(view[0].side, Some(ZoneSide::Far));
    }
}

#[test]
fn z23_ring_wall_puts_near_inside_and_far_outside() {
    // The data carries `ring_diameter_ft: 20`: the wall is the Chebyshev band
    // at 5-10 ft, its near band 0-5 ft inside, and its far band 15-20 ft
    // outside. The caster stands 50 ft south of the centre, outside every band,
    // so its own turn does not end the concentration.
    let probes = [(14, 10), (14, 11), (14, 12), (14, 14), (14, 16)];
    for edition in ["2014", "2024"] {
        let mut near = state(edition, (14, 0), &probes);
        cast(
            &mut near,
            "wall-of-fire",
            "14,10",
            None,
            ZoneCastOptions {
                side: Some(ZoneSide::Near),
                ring: true,
                ..ZoneCastOptions::default()
            },
        )
        .unwrap_or_else(|error| panic!("{edition} ring near casts: {error}"));
        assert_eq!(wall_geometry(&near), (20, 20, true));
        let log = run_turns(&mut near, 6);
        let hit = damage_names(&log);
        assert!(
            hit.contains(&probe(14, 10)),
            "{edition} ring inside: {log:?}"
        );
        assert!(
            hit.contains(&probe(14, 11)),
            "{edition} ring inside: {log:?}"
        );
        assert!(hit.contains(&probe(14, 12)), "{edition} ring wall: {log:?}");
        assert!(
            !hit.contains(&probe(14, 14)),
            "{edition}: ring outside untouched: {log:?}"
        );
        assert!(
            !hit.contains(&probe(14, 16)),
            "{edition}: 30 ft from the centre is outside: {log:?}"
        );
        let view = engine::zone_status(&near);
        assert!(view[0].ring, "{edition} zone list ring flag");
        assert_eq!(view[0].side, Some(ZoneSide::Near));

        let mut far = state(edition, (14, 0), &probes);
        cast(
            &mut far,
            "wall-of-fire",
            "14,10",
            None,
            ZoneCastOptions {
                side: Some(ZoneSide::Far),
                ring: true,
                ..ZoneCastOptions::default()
            },
        )
        .unwrap_or_else(|error| panic!("{edition} ring far casts: {error}"));
        let log = run_turns(&mut far, 6);
        let hit = damage_names(&log);
        assert!(
            hit.contains(&probe(14, 14)),
            "{edition} ring outside: {log:?}"
        );
        assert!(hit.contains(&probe(14, 12)), "{edition} ring wall: {log:?}");
        assert!(
            !hit.contains(&probe(14, 10)),
            "{edition}: ring inside untouched: {log:?}"
        );

        // Without `--ring` the same data is a straight wall.
        let mut straight = state(edition, (14, 2), &[]);
        cast(
            &mut straight,
            "wall-of-fire",
            "14,10",
            None,
            ZoneCastOptions {
                side: Some(ZoneSide::Near),
                ..ZoneCastOptions::default()
            },
        )
        .unwrap_or_else(|error| panic!("{edition} straight casts: {error}"));
        assert_eq!(wall_geometry(&straight), (60, 20, false));
        assert!(!engine::zone_status(&straight)[0].ring);
    }
}

#[test]
fn z23_upcast_replaces_appear_enter_and_side_dice() {
    for edition in ["2014", "2024"] {
        let mut state = state(edition, (14, 2), &[(14, 10), (14, 8)]);
        let appear = cast(
            &mut state,
            "wall-of-fire",
            "14,10",
            Some(5),
            ZoneCastOptions {
                side: Some(ZoneSide::Near),
                ..ZoneCastOptions::default()
            },
        )
        .unwrap_or_else(|error| panic!("{edition} 5th-level casts: {error}"));
        assert_only_six_d8(&appear);

        let enter = move_to(&mut state, &probe(14, 8), 16, 10);
        assert_eq!(
            damage_names(&enter),
            [probe(14, 8)].into_iter().collect(),
            "{edition} upgraded on_enter: {enter:?}"
        );
        assert_only_six_d8(&enter);

        let end = run_turns(&mut state, 4);
        assert!(
            damage_names(&end).contains(&probe(14, 10)),
            "{edition}: upgraded side tick: {end:?}"
        );
        assert_only_six_d8(&end);
    }
}

// ---------------------------------------------------------------------------
// Z-53 / Z-54 / Z-55: placement, facing and ring rejection.
// ---------------------------------------------------------------------------

#[test]
fn z53_straight_wall_is_centred_and_facing_rotates_the_axis() {
    let mut candidates: Vec<(i32, i32)> = (8..=21).map(|x| (x, 10)).collect();
    candidates.extend((4..=17).map(|y| (14, y)));

    let mut straight_state = state("2024", (14, 2), &candidates);
    let log = cast(
        &mut straight_state,
        "wall-of-fire",
        "14,10",
        None,
        ZoneCastOptions {
            side: Some(ZoneSide::Near),
            ..ZoneCastOptions::default()
        },
    )
    .expect("straight wall casts");
    assert_eq!(wall_geometry(&straight_state), (60, 20, false));
    let (origin, facing) = fixed_origin(&straight_state);
    assert_eq!(origin, Position::Cell { x: 14, y: 10 });
    assert_eq!(facing, Some(Facing::North), "default near normal -> caster");
    let straight: BTreeSet<String> = (9..=20).map(|x| probe(x, 10)).collect();
    assert_eq!(
        damage_names(&log),
        straight,
        "ceil(60/5) cells through the centre, centre included"
    );

    let mut rotated_state = state("2024", (14, 2), &candidates);
    let log = cast(
        &mut rotated_state,
        "wall-of-fire",
        "14,10",
        None,
        ZoneCastOptions {
            side: Some(ZoneSide::Near),
            facing: Some(Facing::East),
            ..ZoneCastOptions::default()
        },
    )
    .expect("facing casts");
    let (origin, facing) = fixed_origin(&rotated_state);
    assert_eq!(origin, Position::Cell { x: 14, y: 10 });
    assert_eq!(facing, Some(Facing::East));
    let turned: BTreeSet<String> = (5..=16).map(|y| probe(14, y)).collect();
    assert_eq!(damage_names(&log), turned);
    assert_ne!(straight, turned, "facing rotates the cell set");
    assert!(straight.contains(&probe(14, 10)));
    assert!(turned.contains(&probe(14, 10)));
}

#[test]
fn z54_facing_on_a_non_line_zone_is_refused_with_no_side_effects() {
    let mut state = state("2024", (14, 2), &[]);
    let before_slot = slot_current(&state, "spell-slot-3");
    let before_action = action_used(&state);
    let error = cast(
        &mut state,
        "fireball",
        "14,10",
        None,
        ZoneCastOptions {
            facing: Some(Facing::East),
            ..ZoneCastOptions::default()
        },
    )
    .expect_err("--facing on a sphere must fail");
    assert!(error.to_string().contains("line"), "{error}");
    assert!(state.zones.is_empty());
    assert_eq!(slot_current(&state, "spell-slot-3"), before_slot);
    assert_eq!(action_used(&state), before_action);
}

#[test]
fn z55_ring_on_a_non_line_zone_is_refused_with_no_side_effects() {
    let mut state = state("2024", (14, 2), &[]);
    let before_slot = slot_current(&state, "spell-slot-3");
    let before_action = action_used(&state);
    let error = cast(
        &mut state,
        "fireball",
        "14,10",
        None,
        ZoneCastOptions {
            ring: true,
            ..ZoneCastOptions::default()
        },
    )
    .expect_err("--ring on a sphere must fail");
    assert!(error.to_string().contains("line"), "{error}");
    assert!(state.zones.is_empty());
    assert_eq!(slot_current(&state, "spell-slot-3"), before_slot);
    assert_eq!(action_used(&state), before_action);
}

// ---------------------------------------------------------------------------
// Z-56: a side-triggered wall without a chosen side is refused.
// ---------------------------------------------------------------------------

#[test]
fn z56_missing_side_is_refused_before_the_slot_and_action() {
    for edition in ["2014", "2024"] {
        let mut state = state(edition, (14, 2), &[]);
        let before_slot = slot_current(&state, "spell-slot-4");
        let before_action = action_used(&state);
        let error = cast(
            &mut state,
            "wall-of-fire",
            "14,10",
            None,
            ZoneCastOptions::default(),
        )
        .expect_err("a side trigger without a side must fail");
        assert!(error.to_string().contains("--side"), "{edition}: {error}");
        assert!(state.zones.is_empty());
        assert_eq!(slot_current(&state, "spell-slot-4"), before_slot);
        assert_eq!(action_used(&state), before_action);
    }
}

// ---------------------------------------------------------------------------
// Data layer: two editions share one trigger set, `side` / `ring` left unset.
// ---------------------------------------------------------------------------

#[test]
fn wall_of_fire_data_is_a_two_edition_line_zone_with_unset_side_and_ring() {
    for (edition, source_label) in [
        ("2014", "SRD 5.1 Wall of Fire"),
        ("2024", "SRD 5.2.1 Wall of Fire"),
    ] {
        let registry = load(edition);
        let ability = registry
            .abilities
            .get("wall-of-fire")
            .unwrap_or_else(|| panic!("{edition} is missing wall-of-fire"));
        assert_eq!(ability.source.as_deref(), Some(source_label));
        assert!(ability.todo.is_empty(), "{edition} wall must drop todo");
        assert!(
            ability.effects.is_empty(),
            "{edition} wall settles nothing at cast time"
        );
        assert_eq!(ability.manual.as_deref(), Some(MANUAL));
        assert_eq!(
            ability.area,
            Some(AreaSpec {
                radius: 60,
                shape: Some(AreaShape::Line),
                width_ft: None,
            }),
            "{edition} wall is a 60 ft line"
        );

        let zone = ability.zone.as_ref().expect("wall carries a zone");
        assert_eq!(
            zone.area,
            AreaSpec {
                radius: 60,
                shape: Some(AreaShape::Line),
                width_ft: None,
            }
        );
        assert_eq!(zone.height_ft, Some(20), "{edition} is 20 ft high");
        assert_eq!(
            zone.ring_diameter_ft,
            Some(20),
            "{edition} --ring is a 20 ft ring"
        );
        assert!(!zone.ring, "{edition} defaults to a straight wall");
        assert!(zone.side.is_none(), "{edition} must not pick a side");
        assert!(
            zone.triggers.on_turn_end.is_empty(),
            "{edition} leaves the wall interior to the side trigger"
        );
        assert!(
            zone.triggers.on_turn_start.is_empty(),
            "{edition} has no on_turn_start"
        );
        assert!(zone.triggers.on_move.is_none());
        assert!(zone.triggers.on_leave.is_empty());

        let [Effect::Save(appear)] = zone.triggers.on_appear.as_slice() else {
            panic!("{edition} wall on_appear must be one save");
        };
        assert_eq!(appear.ability, AbilityName::Dex);
        assert_eq!(appear.dc.as_text(), "{spell_dc}");
        assert!(appear.half, "{edition} appear save halves on success");
        let [Effect::Damage(half)] = appear.on_fail.as_slice() else {
            panic!("{edition} appear on_fail must be one damage");
        };
        assert_eq!(half.dice.as_text(), "5d8");

        let [Effect::Damage(enter)] = zone.triggers.on_enter.as_slice() else {
            panic!("{edition} wall on_enter must be one bare damage");
        };
        assert_eq!(enter.dice.as_text(), "5d8");

        let side = zone
            .triggers
            .on_turn_end_side
            .as_ref()
            .expect("wall has an on_turn_end_side trigger");
        assert_eq!(side.within_ft, 10, "{edition} band width");
        let [Effect::Damage(tick)] = side.effects.as_slice() else {
            panic!("{edition} side effects must be one bare damage");
        };
        assert_eq!(tick.dice.as_text(), "5d8");

        let spell = ability.spell.as_ref().expect("wall has spell metadata");
        assert_eq!(spell.level, 4);
        assert_eq!(
            spell.classes.iter().map(String::as_str).collect::<Vec<_>>(),
            ["druid", "sorcerer", "wizard"]
        );
        assert_eq!(spell.range_text.as_deref(), Some("120 feet"));
        assert_eq!(spell.duration_text.as_deref(), Some("Up to 1 minute"));
        let upcast = spell.upcast.as_ref().expect("wall has an upcast table");
        let expected: Vec<(u8, String)> = (5..=9)
            .map(|level| (level, format!("{}d8", level + 1)))
            .collect();
        assert_eq!(
            upcast
                .dice_by_level
                .iter()
                .map(|(level, dice)| (*level, dice.clone()))
                .collect::<Vec<_>>(),
            expected,
            "{edition} upcast table"
        );
        let material = spell
            .components
            .material
            .as_ref()
            .expect("wall has a material component");
        match edition {
            "2014" => assert_eq!(material.text, "a small piece of phosphorus"),
            _ => assert_eq!(material.text, "a piece of charcoal"),
        }
    }
}
