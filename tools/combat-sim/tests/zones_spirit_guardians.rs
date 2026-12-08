//! B2b-2: Spirit Guardians two-edition data, designated immunity and speed
//! halving on the real rule sets (`docs/SPELLCASTING.md` §11.1.2, §11.3,
//! §11.5, §11.6, §11.7; Z-1, Z-13, Z-19, Z-25, Z-26, Z-45, Z-50, Z-52).
//!
//! The content is the real `LetsPlay/Rules/combat` layer; the scene, caster
//! and foes are synthetic so positions are known cells.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::schema::{ConditionDef, Creature, Encounter, Scene, ZoneTag};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{self, MoveTarget, UseOptions, ZoneCastOptions};
use combat_sim::space::AreaShape;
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
    ContentSource::new("synthetic-spirit-guardians", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic spirit-guardians content should deserialize")
}

fn manifest(ruleset: &str) -> &'static str {
    match ruleset {
        "2014" => RULES_2014,
        "2024" => RULES_2024,
        other => panic!("unknown ruleset `{other}`"),
    }
}

fn load_ruleset(ruleset: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(manifest(ruleset).into()),
        ..ContentSources::default()
    }
    .load()
    .unwrap_or_else(|error| panic!("{ruleset}: real ruleset should load: {error}"))
}

fn registry(ruleset: &str, caster: (i32, i32), foe: (i32, i32)) -> ContentRegistry {
    let mut registry = load_ruleset(ruleset);

    // The real `slowed` condition is a flat speed penalty, not a halving; add a
    // synthetic flag-only condition so the dedup assertion exercises the same
    // `has_non_zone_speed_halved` path as a named condition.
    let slowed: ConditionDef = from_value(json!({"id": "test-slowed", "flags": ["speed_halved"]}));
    registry
        .conditions
        .insert(slowed.id.clone(), slowed, source());

    let scene: Scene = from_value(json!({
        "id": "guardian-grid",
        "name": "Guardian Grid",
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
        "id": "guardian-caster",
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
            "spell-slot-3": {"max": 2, "recharge": "long"},
            "spell-slot-4": {"max": 2, "recharge": "long"}
        },
        "actions": [{"ref": "spirit-guardians"}]
    }));
    registry
        .creatures
        .insert(caster_creature.id.clone(), caster_creature, source());
    let foe_creature: Creature = from_value(json!({
        "id": "guardian-foe",
        "name": "Foe",
        "kind": "monster",
        "side": "enemy",
        "ac": 12,
        "hp": 100,
        "speed": {"walk": 60},
        "init_bonus": 0,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
    }));
    registry
        .creatures
        .insert(foe_creature.id.clone(), foe_creature, source());

    let encounter: Encounter = from_value(json!({
        "id": "guardian-fight",
        "name": "Guardian Fight",
        "scene": "guardian-grid",
        "party_zone": "floor",
        "members": [
            {"creature": "guardian-caster", "name": "Caster", "zone": "floor",
             "pos": [caster.0, caster.1]},
            {"creature": "guardian-foe", "name": "Foe", "zone": "floor",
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
            encounter: "guardian-fight".into(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("spirit-guardians encounter builds");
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

fn cast(state: &mut EncounterState, slot: Option<i32>, exempt: &[&str]) -> Vec<String> {
    ready(state, "Caster");
    let mut rng = seeded_rng(7);
    let mut log = Vec::new();
    engine::use_ability(
        state,
        "Caster",
        "spirit-guardians",
        &UseOptions {
            slot_level: slot,
            zone: ZoneCastOptions {
                exempt: exempt.iter().map(|name| name.to_string()).collect(),
                ..ZoneCastOptions::default()
            },
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap_or_else(|error| panic!("cast spirit-guardians: {error}"));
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
        .filter(|line| line.contains("Foe WIS save:"))
        .count()
}

fn damage_lines(log: &[String]) -> Vec<&String> {
    log.iter()
        .filter(|line| line.contains("radiant ("))
        .collect()
}

fn assert_geometry(state: &EncounterState, edition: &str) {
    assert_eq!(state.zones.len(), 1, "one spirit-guardians zone");
    let zone = &state.zones[0];
    // 2014's geometry profile only carries five shapes; `area_cells` implements
    // Sphere and Emanation in one branch and a follow_caster origin excludes
    // the caster either way, so `sphere 15` is the 2014 data spelling of the
    // same self-centred 15 ft area.
    let shape = match edition {
        "2014" => AreaShape::Sphere,
        "2024" => AreaShape::Emanation,
        other => panic!("unknown edition `{other}`"),
    };
    assert_eq!(
        zone.geometry,
        ZoneGeometry::Area {
            shape,
            size_ft: 15,
            width_ft: None,
        },
        "{edition} spirit-guardians is a 15 ft self-centred area"
    );
    assert!(zone.follow_caster, "the area follows the caster");
    assert!(
        zone.tags.contains(&ZoneTag::SpeedHalved),
        "the zone halves speed"
    );
}

fn assert_no_trigger_error(log: &[String]) {
    assert!(
        !log.iter().any(|line| line.contains("ZONE TRIGGER ERROR")),
        "the trigger must settle, not be skipped: {log:?}"
    );
}

// ---------------------------------------------------------------------------
// Z-1: a self-centred emanation never settles a save for its own caster, and
// the edition trigger sets differ.
// ---------------------------------------------------------------------------

#[test]
fn z1_zone_created_follows_the_caster_and_spares_the_source() {
    for edition in ["2014", "2024"] {
        let mut state = state(edition, (0, 0), (1, 1));
        let log = cast(&mut state, None, &[]);
        assert_geometry(&state, edition);
        assert_eq!(
            state.zones[0].origin,
            ZoneOrigin::Caster {
                name: "Caster".into()
            }
        );
        assert!(
            !log.iter().any(|line| line.contains("Caster WIS save:")),
            "{edition} self-source zone must not hit the caster: {log:?}"
        );
        assert_eq!(
            state.zones[0].remaining_rounds,
            Some(100),
            "{edition} 10 minutes is 100 rounds"
        );
        assert!(state.zones[0].concentration, "{edition} concentration");
    }
}

#[test]
fn z1_turn_start_and_turn_end_triggers_differ_between_editions() {
    // 2014: on_turn_start at the foe's start, no on_turn_end.
    let mut y2014 = state("2014", (0, 0), (1, 1));
    let mut rng = seeded_rng(21);
    cast(&mut y2014, None, &[]);
    let log = next_turn(&mut y2014, &mut rng);
    assert_no_trigger_error(&log);
    assert_eq!(save_lines(&log), 1, "2014 on_turn_start: {log:?}");
    assert_eq!(damage_lines(&log).len(), 1, "2014 deals damage: {log:?}");
    let after_start = y2014.combatants[index(&y2014, "Foe")].hp;
    assert!(after_start < 100, "2014 on_turn_start deals damage");
    let log = next_turn(&mut y2014, &mut rng);
    assert_no_trigger_error(&log);
    assert_eq!(save_lines(&log), 0, "2014 has no on_turn_end: {log:?}");
    assert_eq!(y2014.combatants[index(&y2014, "Foe")].hp, after_start);

    // 2024: no on_turn_start, on_turn_end at the foe's end.
    let mut y2024 = state("2024", (0, 0), (1, 1));
    let mut rng = seeded_rng(21);
    cast(&mut y2024, None, &[]);
    let log = next_turn(&mut y2024, &mut rng);
    assert_no_trigger_error(&log);
    assert_eq!(save_lines(&log), 0, "2024 has no on_turn_start: {log:?}");
    assert_eq!(y2024.combatants[index(&y2024, "Foe")].hp, 100);
    let log = next_turn(&mut y2024, &mut rng);
    assert_no_trigger_error(&log);
    assert_eq!(save_lines(&log), 1, "2024 on_turn_end: {log:?}");
    assert_eq!(damage_lines(&log).len(), 1, "2024 deals damage: {log:?}");
    assert!(y2024.combatants[index(&y2024, "Foe")].hp < 100);
}

#[test]
fn z1_own_entry_fires_once_per_turn_and_rearms_on_a_later_turn() {
    for edition in ["2014", "2024"] {
        let mut state = state(edition, (0, 0), (5, 5));
        let mut rng = seeded_rng(31);
        cast(&mut state, None, &[]);

        // Walk in: one on_enter save.
        let log = move_to(&mut state, "Foe", 2, 2);
        assert_no_trigger_error(&log);
        assert_eq!(save_lines(&log), 1, "{edition} on_enter: {log:?}");
        assert_eq!(
            damage_lines(&log).len(),
            1,
            "{edition} on_enter damage: {log:?}"
        );

        // Step out and back in during the same turn: `fired` suppresses it.
        move_to(&mut state, "Foe", 5, 5);
        let log = move_to(&mut state, "Foe", 2, 2);
        assert_eq!(
            save_lines(&log),
            0,
            "{edition} must not re-trigger in the same turn: {log:?}"
        );

        // Leave, let a turn pass, and enter again: a fresh (round, turn) key.
        move_to(&mut state, "Foe", 5, 5);
        next_turn(&mut state, &mut rng);
        next_turn(&mut state, &mut rng);
        let log = move_to(&mut state, "Foe", 2, 2);
        assert_eq!(
            save_lines(&log),
            1,
            "{edition} re-arms on the next turn: {log:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Z-52 / DEC-B2-22: the caster carrying the emanation onto a creature only
// counts as that creature entering in 2024.
// ---------------------------------------------------------------------------

#[test]
fn z52_moved_into_zone_triggers_2024_but_not_2014() {
    for edition in ["2014", "2024"] {
        let mut state = state(edition, (0, 0), (5, 5));
        let mut rng = seeded_rng(41);
        cast(&mut state, None, &[]);
        assert_eq!(save_lines(&[]), 0);

        // The caster's next turn: move next to the foe so the emanation
        // sweeps onto its cell.
        next_turn(&mut state, &mut rng); // foe's turn start, still outside
        next_turn(&mut state, &mut rng); // caster's turn (round 2)
        let log = move_to(&mut state, "Caster", 3, 3);
        assert_no_trigger_error(&log);
        match edition {
            "2024" => assert_eq!(
                save_lines(&log),
                1,
                "2024 `enter_on_moved_into` settles on sweep: {log:?}"
            ),
            _ => assert_eq!(
                save_lines(&log),
                0,
                "2014 must not settle when the area is carried onto a creature: {log:?}"
            ),
        }

        // 2014 waits for the creature's own turn start; 2024 has no such hook.
        let log = next_turn(&mut state, &mut rng);
        assert_no_trigger_error(&log);
        match edition {
            "2014" => {
                assert_eq!(save_lines(&log), 1, "2014 on_turn_start: {log:?}");
                assert_eq!(
                    damage_lines(&log).len(),
                    1,
                    "2014 on_turn_start deals damage: {log:?}"
                );
            }
            _ => assert_eq!(save_lines(&log), 0, "2024 has no on_turn_start: {log:?}"),
        }
    }
}

// ---------------------------------------------------------------------------
// Z-13 / Z-26: the speed-halved tag caps a turn that starts inside and trims
// mid-turn entries, combining with a condition only once.
// ---------------------------------------------------------------------------

#[test]
fn z13_z26_speed_halved_start_mid_turn_and_condition_dedup() {
    let mut state = state("2024", (0, 0), (1, 1));
    let mut rng = seeded_rng(51);
    cast(&mut state, None, &[]);

    // Z-13: the foe starts its turn inside -> 60 becomes 30.
    next_turn(&mut state, &mut rng);
    assert_eq!(state.combatants[1].speed_left, 30, "start-of-turn halving");

    // A non-zone speed-halved condition combines to a single halving.
    engine::add_condition(
        &mut state,
        "Foe",
        "test-slowed",
        &engine::AddConditionOptions::default(),
        &mut rng,
        &mut Vec::new(),
    )
    .expect("slow the foe");
    next_turn(&mut state, &mut rng); // back to the caster
    next_turn(&mut state, &mut rng); // foe again
    assert_eq!(
        state.combatants[1].speed_left, 30,
        "condition + zone halving must halve only once"
    );

    // Z-26: start outside and enter mid-turn (15 ft move, then -30), then
    // leave again (15 ft move, then +30).
    state.combatants[1].conditions.clear();
    state.combatants[1].set_cell(5, 5, "floor");
    state.combatants[1].speed_left = 60;
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Foe",
        &MoveTarget::Cell(2, 2),
        false,
        &mut rng,
        &mut log,
    )
    .expect("foe walks in");
    assert_eq!(
        state.combatants[1].speed_left, 15,
        "mid-turn entry: {log:?}"
    );
    assert!(log
        .iter()
        .any(|line| line.contains("-30 ft remaining movement")));

    log.clear();
    engine::move_to(
        &mut state,
        "Foe",
        &MoveTarget::Cell(5, 5),
        false,
        &mut rng,
        &mut log,
    )
    .expect("foe walks out");
    assert_eq!(state.combatants[1].speed_left, 30, "mid-turn exit: {log:?}");
    assert!(log
        .iter()
        .any(|line| line.contains("+30 ft remaining movement")));
}

// ---------------------------------------------------------------------------
// Z-25: `--exempt` keeps a designated ally out of every save, every point of
// damage and the speed halving.
// ---------------------------------------------------------------------------

#[test]
fn z25_exempt_creature_never_saves_takes_no_damage_and_keeps_full_speed() {
    for edition in ["2014", "2024"] {
        let mut state = state(edition, (0, 0), (1, 1));
        let mut rng = seeded_rng(61);
        let log = cast(&mut state, None, &["Foe"]);
        assert_eq!(state.zones[0].immune, ["Foe"], "{edition} immune list");
        assert_eq!(
            save_lines(&log),
            0,
            "{edition} exempt foe never saves: {log:?}"
        );
        assert_eq!(state.combatants[index(&state, "Foe")].hp, 100);
        assert!(
            !log.iter().any(|line| line.contains("Foe")),
            "{edition} exempt foe must not appear in the cast log: {log:?}"
        );

        // The exempt foe starts its turn inside and stays at full speed.
        let log = next_turn(&mut state, &mut rng);
        assert_eq!(state.combatants[1].speed_left, 60, "{edition} full speed");
        assert_eq!(
            save_lines(&log),
            0,
            "{edition} exempt foe has no save: {log:?}"
        );
        assert_eq!(state.combatants[index(&state, "Foe")].hp, 100);
    }
}

// ---------------------------------------------------------------------------
// Upcast: a 4th-level slot replaces every 3d8 instance with 4d8.
// ---------------------------------------------------------------------------

#[test]
fn upcast_replaces_every_main_dice_instance() {
    // 2024 settles on_turn_end + on_enter.
    let mut y2024 = state("2024", (0, 0), (5, 5));
    let mut rng = seeded_rng(71);
    cast(&mut y2024, Some(4), &[]);
    let mut log = move_to(&mut y2024, "Foe", 2, 2);
    log.extend(next_turn(&mut y2024, &mut rng));
    log.extend(next_turn(&mut y2024, &mut rng));
    let damage = damage_lines(&log);
    assert_eq!(damage.len(), 2, "2024 two instances: {log:?}");
    for line in damage {
        assert!(line.contains("4d8("), "4th-level dice: {line}");
        assert!(!line.contains("3d8("), "base dice replaced: {line}");
    }

    // 2014 settles on_enter + on_turn_start.
    let mut y2014 = state("2014", (0, 0), (5, 5));
    let mut rng = seeded_rng(71);
    cast(&mut y2014, Some(4), &[]);
    let mut log = move_to(&mut y2014, "Foe", 2, 2);
    log.extend(next_turn(&mut y2014, &mut rng));
    let damage = damage_lines(&log);
    assert_eq!(damage.len(), 2, "2014 two instances: {log:?}");
    for line in damage {
        assert!(line.contains("4d8("), "4th-level dice: {line}");
    }
}

// ---------------------------------------------------------------------------
// Persistence and concentration: 100 rounds, and a broken concentration
// removes the zone.
// ---------------------------------------------------------------------------

#[test]
fn concentration_break_removes_the_zone() {
    let mut state = state("2024", (0, 0), (5, 5));
    let mut rng = seeded_rng(81);
    cast(&mut state, None, &[]);
    assert_eq!(state.zones[0].remaining_rounds, Some(100));

    let mut log = Vec::new();
    engine::damage(&mut state, "Caster", "100", None, false, &mut rng, &mut log)
        .expect("damage the caster");
    assert!(
        state.zones.is_empty(),
        "concentration break removes the zone: {log:?}"
    );
    assert!(
        log.iter().any(|line| line
            == "ZONE EXPIRED: spirit-guardians-1 (spirit-guardians) (concentration ended)"),
        "removal is logged: {log:?}"
    );
}

// ---------------------------------------------------------------------------
// Data layer: the two editions differ only in their trigger sets.
// ---------------------------------------------------------------------------

#[test]
fn data_layer_pins_both_edition_trigger_sets() {
    for (edition, source, shape, on_enter, on_turn_start, on_turn_end, moved_into) in [
        (
            "2014",
            "SRD 5.1 Spirit Guardians",
            AreaShape::Sphere,
            true,
            true,
            false,
            false,
        ),
        (
            "2024",
            "SRD 5.2.1 Spirit Guardians",
            AreaShape::Emanation,
            true,
            false,
            true,
            true,
        ),
    ] {
        let registry = load_ruleset(edition);
        let ability = registry
            .abilities
            .get("spirit-guardians")
            .unwrap_or_else(|| panic!("{edition} spirit-guardians"));
        assert_eq!(
            ability.area.as_ref().map(|area| (area.shape, area.radius)),
            Some((Some(shape), 15)),
            "{edition} area"
        );
        assert_eq!(
            ability
                .duration
                .as_ref()
                .and_then(|duration| duration.minutes),
            Some(10),
            "{edition} duration"
        );
        assert!(ability.effects.is_empty(), "{edition} effects");
        let zone = ability.zone.as_ref().expect("zone");
        assert!(zone.follow_caster, "{edition} follow_caster");
        assert_eq!(zone.tags, [ZoneTag::SpeedHalved], "{edition} tags");
        assert_eq!(
            !zone.triggers.on_enter.is_empty(),
            on_enter,
            "{edition} on_enter"
        );
        assert_eq!(
            !zone.triggers.on_turn_start.is_empty(),
            on_turn_start,
            "{edition} on_turn_start"
        );
        assert_eq!(
            !zone.triggers.on_turn_end.is_empty(),
            on_turn_end,
            "{edition} on_turn_end"
        );
        assert!(zone.triggers.on_appear.is_empty(), "{edition} on_appear");
        assert_eq!(
            zone.enter_on_moved_into, moved_into,
            "{edition} enter_on_moved_into"
        );
        assert_eq!(
            ability.source.as_deref(),
            Some(source),
            "{edition} handwritten source"
        );
        assert!(ability.todo.is_empty(), "{edition} todo");
        assert!(
            ability
                .manual
                .as_deref()
                .unwrap_or_default()
                .contains("necrotic"),
            "{edition} manual keeps the necrotic clause"
        );
    }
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
            "combat-sim-spirit-guardians-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn state_path(&self) -> PathBuf {
        self.dir.join("guardian.state.json")
    }

    fn write_state(&self, ruleset: &str) {
        state(ruleset, (0, 0), (5, 5))
            .save(self.state_path())
            .expect("save spirit-guardians state");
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

const MANUAL: &str =
    "If the caster is evil, the damage is necrotic instead of radiant; the DM settles that clause.";

#[test]
fn z50_real_2024_spirit_guardians_casts_without_confirm_manual() {
    let scratch = Scratch::new("gate");
    scratch.write_state("2024");
    let output = scratch.run(&["cast", "Caster", "spirit-guardians"]);
    assert_success(&output, "real spirit-guardians cast");
    let text = stdout(&output);
    assert!(text.contains("MANUAL:"), "manual reminder: {text}");
    assert!(
        !text.contains("MANUAL CONFIRMED:"),
        "automated zone is not gated: {text}"
    );
    assert!(
        text.contains("ZONE CREATED: spirit-guardians-1 (spirit-guardians)"),
        "{text}"
    );
}

#[test]
fn z19_z45_zone_projection_matches_spirit_guardians_data() {
    let scratch = Scratch::new("projection");
    scratch.write_state("2024");
    assert_success(
        &scratch.run(&["cast", "Caster", "spirit-guardians"]),
        "cast",
    );

    let list_text = stdout(&scratch.run(&["zone", "list"]));
    let line = list_text
        .lines()
        .find(|line| line.starts_with("Zone spirit-guardians-1:"))
        .unwrap_or_else(|| panic!("spirit-guardians row missing: {list_text}"));
    assert_eq!(
        line,
        format!(
            "Zone spirit-guardians-1: spirit-guardians (emanation 15 ft) at Caster — 100r [speed halved] | manual: {MANUAL}"
        )
    );

    let list_json = {
        let output = scratch.run(&["zone", "list", "--json"]);
        assert_success(&output, "zone list --json");
        let value: Value = serde_json::from_slice(&output.stdout).expect("zone list JSON");
        value
    };
    let zone = &list_json.as_array().expect("zones array")[0];
    assert_eq!(zone["id"], "spirit-guardians-1");
    assert_eq!(zone["ability"], "spirit-guardians");
    assert_eq!(zone["shape"], "emanation");
    assert_eq!(zone["size_ft"], 15);
    assert_eq!(zone["origin"], "Caster");
    assert_eq!(zone["remaining_rounds"], 100);
    assert_eq!(zone["tags"], json!(["speed_halved"]));
    assert_eq!(zone["manual"], MANUAL);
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
        .find(|zone| zone["ability"] == "spirit-guardians")
        .unwrap_or_else(|| panic!("status zones: {status_json}"));
    assert_eq!(zone["concentration"], true);
    assert_eq!(zone["remaining_rounds"], 100);
}
