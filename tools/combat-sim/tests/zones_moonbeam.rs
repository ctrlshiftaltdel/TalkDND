//! B2b-1: Moonbeam two-edition data, shape and trigger differences on the
//! real rule sets (`docs/SPELLCASTING.md` §11.1.1, §11.3, §11.5, §11.6,
//! §11.7; Z-6, Z-7, Z-8, Z-19, Z-24, Z-25, Z-45, Z-50, Z-51, Z-52).
//!
//! The content is the real `LetsPlay/Rules/combat` layer; the scene, caster
//! and foe are synthetic so positions are known cells.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::schema::{Creature, Encounter, Scene};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, MoveTarget, UseOptions, ZoneCastOptions};
use combat_sim::space::{AreaShape, Position};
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

fn source() -> ContentSource {
    ContentSource::new("synthetic-moonbeam", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic moonbeam content should deserialize")
}

fn manifest(ruleset: &str) -> &'static str {
    match ruleset {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
        other => panic!("unknown ruleset `{other}`"),
    }
}

fn registry(ruleset: &str, caster: (i32, i32), foe: (i32, i32)) -> ContentRegistry {
    let mut registry = ContentSources {
        campaign: Some(manifest(ruleset).into()),
        ..ContentSources::default()
    }
    .load()
    .unwrap_or_else(|error| panic!("{ruleset}: real ruleset should load: {error}"));

    let scene: Scene = from_value(json!({
        "id": "moon-grid",
        "name": "Moon Grid",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec!["...................."; 20]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    let caster_creature: Creature = from_value(json!({
        "id": "moon-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 3,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 10, "wis": 16, "cha": 10},
        "spellcasting": {"ability": "wis", "attack": 6, "dc": 15},
        "resources": {
            "spell-slot-2": {"max": 3, "recharge": "long"},
            "spell-slot-3": {"max": 2, "recharge": "long"}
        },
        "actions": [{"ref": "moonbeam"}]
    }));
    registry
        .creatures
        .insert(caster_creature.id.clone(), caster_creature, source());
    let foe_creature: Creature = from_value(json!({
        "id": "moon-foe",
        "name": "Foe",
        "kind": "monster",
        "side": "enemy",
        "ac": 12,
        "hp": 100,
        "speed": {"walk": 30},
        "init_bonus": 0,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
    }));
    registry
        .creatures
        .insert(foe_creature.id.clone(), foe_creature, source());

    let encounter: Encounter = from_value(json!({
        "id": "moon-fight",
        "name": "Moon Fight",
        "scene": "moon-grid",
        "party_zone": "floor",
        "members": [
            {"creature": "moon-caster", "name": "Caster", "zone": "floor",
             "pos": [caster.0, caster.1]},
            {"creature": "moon-foe", "name": "Foe", "zone": "floor",
             "pos": [foe.0, foe.1]}
        ]
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());
    registry
}

fn state(ruleset: &str, caster: (i32, i32), foe: (i32, i32)) -> EncounterState {
    let registry = registry(ruleset, caster, foe);
    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "moon-fight".into(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("moonbeam encounter builds");
    state.initiative = vec![0, 1];
    state.round = 1;
    state.turn = 0;
    state
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn ready(state: &mut EncounterState, name: &str) {
    let actor = index(state, name);
    state.combatants[actor].action_used = false;
    state.combatants[actor].bonus_action_used = false;
    state.combatants[actor].speed_left = 60;
}

fn cast(state: &mut EncounterState, center: &str, slot: Option<i32>) -> Vec<String> {
    ready(state, "Caster");
    let mut rng = seeded_rng(7);
    let mut log = Vec::new();
    engine::use_ability(
        state,
        "Caster",
        "moonbeam",
        &UseOptions {
            targets: vec![center.to_string()],
            slot_level: slot,
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap_or_else(|error| panic!("cast moonbeam at {center}: {error}"));
    log
}

fn next_turn(state: &mut EncounterState, rng: &mut dyn combat_sim::dice::DiceRng) -> Vec<String> {
    let mut log = Vec::new();
    engine::next_turn(state, rng, &mut log).expect("next turn");
    log
}

fn move_to(state: &mut EncounterState, who: &str, x: i32, y: i32) -> Vec<String> {
    ready(state, who);
    let mut rng = seeded_rng(11);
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

fn save_lines(log: &[String]) -> usize {
    log.iter()
        .filter(|line| line.contains("Foe CON save:"))
        .count()
}

fn damage_lines(log: &[String]) -> Vec<&String> {
    log.iter()
        .filter(|line| line.contains("radiant ("))
        .collect()
}

fn assert_geometry(state: &EncounterState) {
    assert_eq!(state.zones.len(), 1, "one moonbeam zone");
    assert_eq!(
        state.zones[0].geometry,
        ZoneGeometry::Area {
            shape: AreaShape::Cylinder,
            size_ft: 5,
            width_ft: Some(40),
        },
        "moonbeam must be a 5 ft radius, 40 ft high cylinder"
    );
}

// ---------------------------------------------------------------------------
// Z-24: the two editions use different trigger sets through the same engine.
// ---------------------------------------------------------------------------

#[test]
fn z24_appear_start_end_triggers_differ_between_editions() {
    // 2024: on_appear at cast, no on_turn_start, on_turn_end at the foe's end.
    let mut y2024 = state("2024", (0, 0), (5, 5));
    let mut rng = seeded_rng(21);
    let log = cast(&mut y2024, "5,5", None);
    assert_geometry(&y2024);
    assert_eq!(save_lines(&log), 1, "2024 settles on_appear: {log:?}");
    let foe = index(&y2024, "Foe");
    let after_appear = y2024.combatants[foe].hp;
    assert!(after_appear < 100, "2024 on_appear deals damage: {log:?}");

    let log = next_turn(&mut y2024, &mut rng);
    assert_eq!(save_lines(&log), 0, "2024 has no on_turn_start: {log:?}");
    assert_eq!(y2024.combatants[foe].hp, after_appear);

    let log = next_turn(&mut y2024, &mut rng);
    assert_eq!(save_lines(&log), 1, "2024 settles on_turn_end: {log:?}");
    assert!(y2024.combatants[foe].hp < after_appear);

    // 2014: no on_appear, on_turn_start fires, on_turn_end does not.
    let mut y2014 = state("2014", (0, 0), (5, 5));
    let mut rng = seeded_rng(21);
    let log = cast(&mut y2014, "5,5", None);
    assert_geometry(&y2014);
    assert_eq!(save_lines(&log), 0, "2014 has no on_appear: {log:?}");
    let foe = index(&y2014, "Foe");
    assert_eq!(y2014.combatants[foe].hp, 100);

    let log = next_turn(&mut y2014, &mut rng);
    assert_eq!(save_lines(&log), 1, "2014 settles on_turn_start: {log:?}");
    let after_start = y2014.combatants[foe].hp;
    assert!(after_start < 100);

    let log = next_turn(&mut y2014, &mut rng);
    assert_eq!(save_lines(&log), 0, "2014 has no on_turn_end: {log:?}");
    assert_eq!(y2014.combatants[foe].hp, after_start);
}

#[test]
fn z24_enter_fires_once_per_turn_and_rearms_on_a_later_turn() {
    for edition in ["2014", "2024"] {
        let mut state = state(edition, (0, 0), (5, 5));
        let mut rng = seeded_rng(31);
        cast(&mut state, "10,10", None);

        // Walk in: one on_enter save.
        let log = move_to(&mut state, "Foe", 10, 10);
        assert_eq!(save_lines(&log), 1, "{edition} on_enter: {log:?}");

        // Step out and back in during the same turn: `fired` suppresses it.
        move_to(&mut state, "Foe", 15, 15);
        let log = move_to(&mut state, "Foe", 10, 10);
        assert_eq!(
            save_lines(&log),
            0,
            "{edition} must not re-trigger in the same turn: {log:?}"
        );

        // Leave, let a turn pass, and enter again: a fresh (round, turn) key.
        move_to(&mut state, "Foe", 15, 15);
        let log = next_turn(&mut state, &mut rng);
        assert_eq!(save_lines(&log), 0, "{edition}: {log:?}");
        let log = next_turn(&mut state, &mut rng);
        assert_eq!(save_lines(&log), 0, "{edition}: {log:?}");
        let log = move_to(&mut state, "Foe", 10, 10);
        assert_eq!(
            save_lines(&log),
            1,
            "{edition} re-arms on the next turn: {log:?}"
        );
    }
}

#[test]
fn z24_moved_into_zone_triggers_2024_but_not_2014() {
    for edition in ["2014", "2024"] {
        let mut state = state(edition, (0, 0), (5, 5));
        let mut rng = seeded_rng(41);
        cast(&mut state, "0,10", None);
        let zone_id = state.zones[0].id.clone();

        // Advance to the caster's next turn so `zone move` is legal.
        next_turn(&mut state, &mut rng);
        next_turn(&mut state, &mut rng);
        ready(&mut state, "Caster");
        let plan = engine::plan_move_zone(&state, &zone_id, "5,5").expect("plan zone move");
        let mut log = Vec::new();
        engine::apply_move_zone(&mut state, &plan, &mut rng, &mut log).expect("apply zone move");

        match edition {
            "2024" => assert_eq!(
                save_lines(&log),
                1,
                "2024 `enter_on_moved_into` settles on_enter: {log:?}"
            ),
            _ => assert_eq!(
                save_lines(&log),
                0,
                "2014 must not settle when the zone is moved onto a creature: {log:?}"
            ),
        }

        // 2014 waits for the creature's own turn start; 2024 already settled.
        let log = next_turn(&mut state, &mut rng);
        match edition {
            "2014" => assert_eq!(save_lines(&log), 1, "2014 on_turn_start: {log:?}"),
            _ => assert_eq!(save_lines(&log), 0, "2024 has no on_turn_start: {log:?}"),
        }
    }
}

// ---------------------------------------------------------------------------
// Z-6 / Z-7 / Z-51: `zone move` distance, logging and the creation-round gate.
// ---------------------------------------------------------------------------

#[test]
fn z6_zone_move_pays_the_action_logs_and_updates_the_origin() {
    let mut state = state("2024", (0, 0), (5, 5));
    let mut rng = seeded_rng(51);
    cast(&mut state, "10,10", None);
    let zone_id = state.zones[0].id.clone();
    assert_eq!(zone_id, "moonbeam-1");

    next_turn(&mut state, &mut rng);
    next_turn(&mut state, &mut rng);
    ready(&mut state, "Caster");
    let plan = engine::plan_move_zone(&state, &zone_id, "16,10").expect("30 ft move plans");
    assert_eq!(plan.distance_ft, 30);
    let mut log = Vec::new();
    engine::apply_move_zone(&mut state, &plan, &mut rng, &mut log).expect("30 ft move");

    assert!(state.combatants[0].action_used, "the move paid the action");
    assert_eq!(
        state.zones[0].origin,
        ZoneOrigin::Fixed {
            position: Position::Cell { x: 16, y: 10 },
            facing: None,
        }
    );
    assert!(
        log.iter()
            .any(|line| line == "ZONE MOVED: moonbeam-1 (moonbeam) to 16,10 (30 ft)"),
        "move is logged with distance: {log:?}"
    );
}

#[test]
fn z7_z51_zone_move_rejects_over_distance_and_the_creation_round_without_side_effects() {
    let mut state = state("2024", (0, 0), (5, 5));
    let mut rng = seeded_rng(53);
    cast(&mut state, "10,10", None);
    let zone_id = state.zones[0].id.clone();
    let origin = state.zones[0].origin.clone();
    let before_hp = state.combatants[index(&state, "Foe")].hp;

    // Z-51: the casting round may not move the zone, even though the action was
    // already spent by the cast.
    let error = engine::plan_move_zone(&state, &zone_id, "16,10")
        .expect_err("the creation round is refused");
    assert!(
        error.to_string().contains("was created this round"),
        "{error}"
    );
    assert_eq!(state.zones[0].origin, origin);
    assert_eq!(state.combatants[index(&state, "Foe")].hp, before_hp);

    // Z-7: over 60 ft is refused with no side effects.
    next_turn(&mut state, &mut rng);
    next_turn(&mut state, &mut rng);
    ready(&mut state, "Caster");
    let error = engine::plan_move_zone(&state, &zone_id, "30,10").expect_err("70 ft is too far");
    assert!(
        error.to_string().contains("can move at most 60 ft"),
        "{error}"
    );
    assert_eq!(
        state.zones[0].origin, origin,
        "a refused move keeps the origin"
    );
    assert!(
        !state.combatants[0].action_used,
        "a refused move spends no action"
    );
}

// ---------------------------------------------------------------------------
// Z-24: the upcast table replaces every main damage instance.
// ---------------------------------------------------------------------------

#[test]
fn z24_upcast_replaces_all_main_dice_instances() {
    // 2024: on_appear, then on_turn_end, then on_enter.
    let mut y2024 = state("2024", (0, 0), (5, 5));
    let mut rng = seeded_rng(61);
    let mut log = cast(&mut y2024, "5,5", Some(3));
    log.extend(next_turn(&mut y2024, &mut rng));
    log.extend(next_turn(&mut y2024, &mut rng));
    // Leave and re-enter on the caster's next turn for a fresh fired key.
    log.extend(move_to(&mut y2024, "Foe", 15, 15));
    log.extend(next_turn(&mut y2024, &mut rng));
    log.extend(next_turn(&mut y2024, &mut rng));
    log.extend(move_to(&mut y2024, "Foe", 5, 5));
    let damage = damage_lines(&log);
    assert_eq!(
        damage.len(),
        3,
        "2024 settles three damage instances: {log:?}"
    );
    for line in damage {
        assert!(line.contains("3d10("), "3rd-level dice: {line}");
    }

    // 2014: on_enter and on_turn_start.
    let mut y2014 = state("2014", (0, 0), (5, 5));
    let mut rng = seeded_rng(61);
    cast(&mut y2014, "15,15", Some(3));
    let mut log = move_to(&mut y2014, "Foe", 15, 15);
    log.extend(next_turn(&mut y2014, &mut rng));
    let damage = damage_lines(&log);
    assert_eq!(
        damage.len(),
        2,
        "2014 settles two damage instances: {log:?}"
    );
    for line in damage {
        assert!(line.contains("3d10("), "3rd-level dice: {line}");
        assert!(!line.contains("2d10("), "base dice replaced: {line}");
    }
}

// ---------------------------------------------------------------------------
// Z-8: one-minute duration expires on the caster's tenth turn.
// ---------------------------------------------------------------------------

#[test]
fn z8_one_minute_zone_expires_on_the_casters_tenth_turn() {
    let mut state = state("2024", (0, 0), (5, 5));
    let mut rng = seeded_rng(71);
    cast(&mut state, "15,15", None);
    assert_eq!(state.zones[0].remaining_rounds, Some(10));

    // Nine full rounds put the count at 1 without removing the zone.
    for _ in 0..9 {
        next_turn(&mut state, &mut rng);
        next_turn(&mut state, &mut rng);
    }
    assert_eq!(state.zones.len(), 1, "zone persists before the tenth start");
    assert_eq!(state.zones[0].remaining_rounds, Some(1));

    let log = {
        next_turn(&mut state, &mut rng);
        next_turn(&mut state, &mut rng)
    };
    assert!(state.zones.is_empty(), "zone expires: {log:?}");
    assert!(
        log.iter()
            .any(|line| line == "ZONE EXPIRED: moonbeam-1 (moonbeam) (duration)"),
        "expiry is logged: {log:?}"
    );
    assert!(
        !state.concentration.contains_key("Caster"),
        "zone expiry ends concentration"
    );
    assert!(
        !state.combatants[0]
            .conditions
            .iter()
            .any(|held| held.condition == "concentrating"),
        "the concentrating condition is gone"
    );
}

// ---------------------------------------------------------------------------
// Z-25: `--exempt` keeps a creature inside the zone out of every save.
// ---------------------------------------------------------------------------

#[test]
fn z25_exempt_creature_inside_the_zone_takes_no_save_and_no_damage() {
    let mut state = state("2024", (0, 0), (5, 5));
    ready(&mut state, "Caster");
    let mut rng = seeded_rng(81);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Caster",
        "moonbeam",
        &UseOptions {
            targets: vec!["5,5".into()],
            zone: ZoneCastOptions {
                exempt: vec!["Foe".into()],
                ..ZoneCastOptions::default()
            },
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("cast with --exempt");
    assert_eq!(state.zones[0].immune, ["Foe"]);
    assert_eq!(save_lines(&log), 0, "exempt foe never saves: {log:?}");
    assert_eq!(state.combatants[index(&state, "Foe")].hp, 100);

    let log = next_turn(&mut state, &mut rng);
    assert_eq!(
        save_lines(&log),
        0,
        "exempt foe has no turn-end save: {log:?}"
    );
}

// ---------------------------------------------------------------------------
// Z-19 / Z-45 / Z-50: CLI projection and the manual-settlement gate.
// ---------------------------------------------------------------------------

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "combat-sim-moonbeam-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn state_path(&self) -> PathBuf {
        self.dir.join("moon.state.json")
    }

    fn write_state(&self, ruleset: &str) {
        state(ruleset, (0, 0), (5, 5))
            .save(self.state_path())
            .expect("save moonbeam state");
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_combat-sim"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .arg("--state")
            .arg(self.state_path())
            .args(args)
            .output()
            .expect("failed to run combat-sim")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_success(output: &Output, context: &str) {
    assert!(
        output.status.success(),
        "{context} failed\nstdout:\n{}\nstderr:\n{}",
        stdout(output),
        stderr(output)
    );
}

const MANUAL_2024: &str =
    "A creature that is shape-shifted reverts to its true form if it fails the save; the DM settles that clause.";

#[test]
fn z50_real_2024_moonbeam_casts_without_confirm_manual() {
    let scratch = Scratch::new("gate");
    scratch.write_state("2024");
    let output = scratch.run(&["cast", "Caster", "moonbeam", "5,5"]);
    assert_success(&output, "real moonbeam cast");
    let text = stdout(&output);
    assert!(text.contains("MANUAL:"), "manual reminder: {text}");
    assert!(
        !text.contains("MANUAL CONFIRMED:"),
        "automated zone is not gated: {text}"
    );
    assert!(
        text.contains("ZONE CREATED: moonbeam-1 (moonbeam)"),
        "{text}"
    );
}

#[test]
fn z19_z45_zone_projection_matches_moonbeam_data() {
    let scratch = Scratch::new("projection");
    scratch.write_state("2024");
    assert_success(&scratch.run(&["cast", "Caster", "moonbeam", "5,5"]), "cast");

    let list_text = stdout(&scratch.run(&["zone", "list"]));
    let line = list_text
        .lines()
        .find(|line| line.starts_with("Zone moonbeam-1:"))
        .unwrap_or_else(|| panic!("moonbeam row missing: {list_text}"));
    assert_eq!(
        line,
        format!("Zone moonbeam-1: moonbeam (cylinder 5 ft) at (5,5) — 10r | manual: {MANUAL_2024}")
    );
    assert_eq!(
        list_text
            .lines()
            .filter(|line| line.contains("moonbeam"))
            .count(),
        1,
        "a single row: {list_text}"
    );

    let list_json = {
        let output = scratch.run(&["zone", "list", "--json"]);
        assert_success(&output, "zone list --json");
        let value: Value = serde_json::from_slice(&output.stdout).expect("zone list JSON");
        value
    };
    let zone = &list_json.as_array().expect("zones array")[0];
    assert_eq!(zone["id"], "moonbeam-1");
    assert_eq!(zone["ability"], "moonbeam");
    assert_eq!(zone["shape"], "cylinder");
    assert_eq!(zone["size_ft"], 5);
    assert_eq!(zone["remaining_rounds"], 10);
    assert_eq!(zone["manual"], MANUAL_2024);
    assert_eq!(zone["concentration"], true);

    let status_json = {
        let output = scratch.run(&["status", "--json"]);
        assert_success(&output, "status --json");
        let value: Value = serde_json::from_slice(&output.stdout).expect("status JSON");
        value
    };
    let zones = status_json["zones"].as_array().expect("status zones");
    let zone = zones
        .iter()
        .find(|zone| zone["ability"] == "moonbeam")
        .unwrap_or_else(|| panic!("status zones: {status_json}"));
    assert_eq!(zone["concentration"], true);
    assert_eq!(zone["remaining_rounds"], 10);
}
