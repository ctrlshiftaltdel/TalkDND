//! B2b-3: Web is a structured persistent area in both editions, with a
//! data-driven escape check, the unanchored collapse and light obscurement
//! (`docs/SPELLCASTING.md` §11.1.3, §11.3, §11.4, §11.5, §11.6 Z-12 / Z-14 /
//! Z-21, §11.7 B2b-3, §11.8 DEC-B2-8 / DEC-B2-12 / DEC-B2-15 / DEC-B2-16 /
//! DEC-B2-17).
//!
//! The content is the real `LetsPlay/Rules/combat` layer; the scene, caster and
//! foes are synthetic so every cell is known.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::schema::{
    Ability, AbilityName, Activation, AreaSpec, Creature, Effect, Encounter, Obscurement, Scene,
    TargetRef, TargetType, ZoneTag,
};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::{seeded_rng, DiceRng};
use combat_sim::engine::{
    self, AttackOptions, MoveTarget, UseOptions, Visibility, ZoneCastOptions,
};
use combat_sim::space::{
    AreaShape, CellPos, FlightState, Footprint, Position, SpatialPose, VerticalState,
};
use combat_sim::state::{EncounterState, NewEncounter};
use serde_json::{json, Value};

const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);

const DC_ALWAYS_FAILS: i32 = 30;

fn source() -> ContentSource {
    ContentSource::new("synthetic-web", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic web content should deserialize")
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

/// Builds a grid encounter over the real web data. `members` is
/// `(creature id, display name, (x, y))`; every fixture creature is always
/// registered so a test can add the watcher without changing the builder.
fn state(ruleset: &str, dc: i32, members: &[(&str, &str, (i32, i32))]) -> EncounterState {
    let mut registry = load(ruleset);

    let scene: Scene = from_value(json!({
        "id": "web-grid",
        "name": "Web Grid",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec!["........................"; 24]
        }
    }));
    registry.scenes.insert(scene.id.clone(), scene, source());

    let caster: Creature = from_value(json!({
        "id": "web-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 5,
        "ac": 14,
        "hp": 60,
        "speed": {"walk": 30},
        "init_bonus": 2,
        "prof": 3,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 16, "wis": 12, "cha": 10},
        "spellcasting": {"ability": "int", "attack": 6, "dc": dc},
        "resources": {"spell-slot-2": {"max": 4, "recharge": "long"}},
        "actions": [{"ref": "web"}, {"ref": "moonbeam"}, {"ref": "push-out"}]
    }));
    registry
        .creatures
        .insert(caster.id.clone(), caster, source());

    let foe: Creature = from_value(json!({
        "id": "web-foe",
        "name": "Foe",
        "kind": "monster",
        "side": "enemy",
        "ac": 12,
        "hp": 100,
        "speed": {"walk": 60},
        "init_bonus": 0,
        "prof": 2,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 8, "wis": 8, "cha": 8},
        "attacks": [
            {"id": "claw", "name": "Claw", "kind": "melee", "ability": "str",
             "to_hit": 3, "damage": [{"dice": "1d6+1", "type": "slashing"}], "reach": 5}
        ]
    }));
    registry.creatures.insert(foe.id.clone(), foe, source());

    let watcher: Creature = from_value(json!({
        "id": "web-watcher",
        "name": "Watcher",
        "kind": "pc",
        "side": "party",
        "ac": 14,
        "hp": 30,
        "speed": {"walk": 30},
        "init_bonus": 1,
        "prof": 2,
        "abilities": {"str": 14, "dex": 12, "con": 12, "int": 10, "wis": 12, "cha": 10},
        "attacks": [
            {"id": "sword", "name": "Sword", "kind": "melee", "ability": "str",
             "to_hit": 4, "damage": [{"dice": "1d8+2", "type": "slashing"}], "reach": 5}
        ]
    }));
    registry
        .creatures
        .insert(watcher.id.clone(), watcher, source());

    // A synthetic shove used to move a restrained creature out of the web:
    // restrained is speed zero, so only forced movement can leave under the
    // real rules. It exercises the same `on_leave` hook as walking out.
    let push: Ability = from_value(json!({
        "id": "push-out",
        "name": "Push Out",
        "tags": ["feature"],
        "activation": "action",
        "range": 60,
        "target": {"type": "creature", "count": 1},
        "effects": [{"forced_move": {"distance": 20, "direction": "away"}}]
    }));
    registry.abilities.insert(push.id.clone(), push, source());

    let members_json: Vec<Value> = members
        .iter()
        .map(|(creature, name, (x, y))| {
            json!({"creature": creature, "name": name, "zone": "floor", "pos": [x, y]})
        })
        .collect();
    let encounter: Encounter = from_value(json!({
        "id": "web-fight",
        "name": "Web Fight",
        "scene": "web-grid",
        "party_zone": "floor",
        "members": members_json
    }));
    registry
        .encounters
        .insert(encounter.id.clone(), encounter, source());

    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "web-fight".into(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("web encounter builds");
    state.initiative = (0..state.combatants.len()).collect();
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

fn cast_web(state: &mut EncounterState, center: &str, options: ZoneCastOptions) -> Vec<String> {
    ready(state, "Caster");
    let mut rng = seeded_rng(7);
    let mut log = Vec::new();
    engine::use_ability(
        state,
        "Caster",
        "web",
        &UseOptions {
            targets: vec![center.to_string()],
            zone: options,
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap_or_else(|error| panic!("cast web at {center}: {error}"));
    log
}

fn next_turn(state: &mut EncounterState, rng: &mut dyn DiceRng) -> Vec<String> {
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

fn has_condition(state: &EncounterState, name: &str, condition: &str) -> bool {
    state.combatants[index(state, name)]
        .conditions
        .iter()
        .any(|held| held.condition.eq_ignore_ascii_case(condition))
}

fn save_lines(log: &[String]) -> usize {
    log.iter()
        .filter(|line| line.contains("Foe DEX save:"))
        .count()
}

fn zone_id(state: &EncounterState) -> String {
    state.zones.first().expect("a zone is active").id.clone()
}

fn assert_json_eq(before: &EncounterState, after: &EncounterState) {
    assert_eq!(
        serde_json::to_string(before).expect("state serializes"),
        serde_json::to_string(after).expect("state serializes"),
        "a refused command must leave the state unchanged"
    );
}

/// Casts web at `7,5` (an east-facing 20 ft cube spanning x=7..10) and walks
/// Foe from `2,5` into it, so Foe fails the on_enter DEX save and is
/// restrained. The creation DC is high enough that the save cannot succeed.
fn restrained_foe(ruleset: &str) -> EncounterState {
    let mut state = state(
        ruleset,
        DC_ALWAYS_FAILS,
        &[("web-caster", "Caster", (0, 5)), ("web-foe", "Foe", (2, 5))],
    );
    let log = cast_web(&mut state, "7,5", ZoneCastOptions::default());
    assert_eq!(save_lines(&log), 0, "web has no on_appear save: {log:?}");
    assert!(!has_condition(&state, "Foe", "restrained"));

    let log = move_to(&mut state, "Foe", 7, 5);
    assert_eq!(
        save_lines(&log),
        1,
        "on_enter settles one DEX save: {log:?}"
    );
    assert!(
        has_condition(&state, "Foe", "restrained"),
        "a failed on_enter DEX save restrains: {log:?}"
    );
    state
}

// ---------------------------------------------------------------------------
// Z-21: on_enter and on_turn_start in both editions.
// ---------------------------------------------------------------------------

#[test]
fn z21_enter_save_restrains_once_per_turn_and_rearms_next_turn() {
    for edition in ["2014", "2024"] {
        let mut state = state(
            edition,
            DC_ALWAYS_FAILS,
            &[("web-caster", "Caster", (0, 5)), ("web-foe", "Foe", (2, 5))],
        );
        let mut rng = seeded_rng(21);
        cast_web(&mut state, "7,5", ZoneCastOptions::default());
        assert_eq!(
            state.zones[0].remaining_rounds,
            Some(600),
            "{edition} web lasts 1 hour"
        );

        // Walk in: one on_enter save, restrained.
        let log = move_to(&mut state, "Foe", 7, 5);
        assert_eq!(save_lines(&log), 1, "{edition} on_enter: {log:?}");
        assert!(has_condition(&state, "Foe", "restrained"));

        // `fired` is keyed by (round, turn): leaving and re-entering during the
        // same turn settles no second save. Clear the speed-zero condition the
        // way a DM would, so the creature can move again.
        let mut clear = Vec::new();
        engine::remove_condition(&mut state, "Foe", "restrained", &mut clear).expect("clear");
        move_to(&mut state, "Foe", 2, 5);
        let log = move_to(&mut state, "Foe", 7, 5);
        assert_eq!(
            save_lines(&log),
            0,
            "{edition} must not re-trigger on_enter in the same turn: {log:?}"
        );

        // The foe's own turn starts inside the web: a fresh turn key fires the
        // on_turn_start save and restrains again.
        let log = next_turn(&mut state, &mut rng);
        assert_eq!(save_lines(&log), 1, "{edition} on_turn_start: {log:?}");
        assert!(has_condition(&state, "Foe", "restrained"));
    }
}

// ---------------------------------------------------------------------------
// Z-21 / Z-40: leaving and every way the zone ends clears `restrained`.
// ---------------------------------------------------------------------------

#[test]
fn z21_leaving_the_web_clears_restrained() {
    for edition in ["2014", "2024"] {
        let mut state = restrained_foe(edition);
        assert!(has_condition(&state, "Foe", "restrained"));

        // Restrained is speed zero, so under the real rules only forced
        // movement can leave; that path fires the same `on_leave` hook as a
        // walk-out and is the accurate way to prove the condition clears.
        ready(&mut state, "Caster");
        let mut rng = seeded_rng(29);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            "push-out",
            &UseOptions {
                targets: vec!["Foe".into()],
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .unwrap_or_else(|error| panic!("{edition}: push Foe out: {error}"));

        assert!(
            !state.zones.is_empty(),
            "{edition}: the zone stays after the push: {log:?}"
        );
        assert!(
            !has_condition(&state, "Foe", "restrained"),
            "{edition}: on_leave clears restrained: {log:?}"
        );
    }
}

#[test]
fn z21_zone_expiry_concentration_break_and_removal_clear_restrained() {
    for edition in ["2014", "2024"] {
        // Duration expiry.
        let mut state = restrained_foe(edition);
        state.zones[0].remaining_rounds = Some(1);
        let mut rng = seeded_rng(23);
        next_turn(&mut state, &mut rng);
        let log = next_turn(&mut state, &mut rng);
        assert!(state.zones.is_empty(), "{edition}: {log:?}");
        assert!(
            log.iter()
                .any(|line| line.contains("ZONE EXPIRED: web-1 (web) (duration)")),
            "{edition}: {log:?}"
        );
        assert!(
            !has_condition(&state, "Foe", "restrained"),
            "{edition}: expiry fires on_leave"
        );

        // Concentration break.
        let mut state = restrained_foe(edition);
        let mut rng = seeded_rng(25);
        let mut log = Vec::new();
        engine::damage(&mut state, "Caster", "100", None, false, &mut rng, &mut log)
            .expect("damage caster");
        assert!(
            state.zones.iter().all(|zone| !zone.concentration),
            "{edition}: concentration zone is gone: {log:?}"
        );
        assert!(
            !has_condition(&state, "Foe", "restrained"),
            "{edition}: concentration break fires on_leave"
        );

        // `zone remove`.
        let mut state = restrained_foe(edition);
        let id = zone_id(&state);
        let mut log = Vec::new();
        engine::remove_zone(&mut state, &id, "removed", &mut log).expect("remove zone");
        assert!(state.zones.is_empty());
        assert!(
            !has_condition(&state, "Foe", "restrained"),
            "{edition}: zone removal fires on_leave"
        );
    }
}

// ---------------------------------------------------------------------------
// Z-21 / Z-48: the data-driven escape check (STR in 2014, STR (Athletics) in
// 2024), its action cost and its zero-side-effect refusals.
// ---------------------------------------------------------------------------

fn prepared_escape(ruleset: &str) -> EncounterState {
    let mut state = restrained_foe(ruleset);
    // Keep the escape check reachable while the entry save stays impossible.
    state.zones[0].dc = Some(15);
    ready(&mut state, "Foe");
    state
}

/// Finds a fixed seed that makes Foe's escape check pass or fail at DC 15.
fn escape_seed(ruleset: &str, want_success: bool) -> u64 {
    for seed in 0..64u64 {
        let mut state = prepared_escape(ruleset);
        let id = zone_id(&state);
        let plan = engine::plan_escape_zone(&state, &id, "Foe").expect("escape plans");
        let mut rng = seeded_rng(seed);
        let mut log = Vec::new();
        engine::apply_escape_zone(&mut state, &plan, &mut rng, &mut log).expect("escape");
        let success = log.iter().any(|line| line.contains("PASS"));
        assert!(
            log.iter()
                .any(|line| line.contains("PASS") || line.contains("FAIL")),
            "probe did not settle a check: {log:?}"
        );
        if success == want_success {
            return seed;
        }
    }
    panic!("no escape seed found for success={want_success} in {ruleset}");
}

#[test]
fn z21_escape_success_removes_and_failure_keeps_but_both_spend_the_action() {
    for edition in ["2014", "2024"] {
        let check_label = if edition == "2014" {
            "Foe str check:"
        } else {
            "Foe athletics check:"
        };

        let success_seed = escape_seed(edition, true);
        let mut state = prepared_escape(edition);
        let id = zone_id(&state);
        let plan = engine::plan_escape_zone(&state, &id, "Foe").expect("plan");
        let mut rng = seeded_rng(success_seed);
        let mut log = Vec::new();
        engine::apply_escape_zone(&mut state, &plan, &mut rng, &mut log).expect("escape");
        assert!(
            !has_condition(&state, "Foe", "restrained"),
            "{edition}: a successful escape removes restrained: {log:?}"
        );
        assert!(state.combatants[index(&state, "Foe")].action_used);
        assert!(
            log.iter()
                .any(|line| line.contains(check_label) && line.contains("PASS")),
            "{edition} keeps the data-driven label: {log:?}"
        );

        let fail_seed = escape_seed(edition, false);
        let mut state = prepared_escape(edition);
        let id = zone_id(&state);
        let plan = engine::plan_escape_zone(&state, &id, "Foe").expect("plan");
        let mut rng = seeded_rng(fail_seed);
        let mut log = Vec::new();
        engine::apply_escape_zone(&mut state, &plan, &mut rng, &mut log).expect("escape");
        assert!(
            has_condition(&state, "Foe", "restrained"),
            "{edition}: a failed escape keeps restrained: {log:?}"
        );
        assert!(state.combatants[index(&state, "Foe")].action_used);
        assert!(
            log.iter()
                .any(|line| line.contains(check_label) && line.contains("FAIL")),
            "{edition} keeps the data-driven label: {log:?}"
        );
    }
}

#[test]
fn z21_escape_refuses_missing_condition_escape_block_and_dc_without_side_effects() {
    // The creature does not carry the escape condition.
    for edition in ["2014", "2024"] {
        let mut state = state(
            edition,
            DC_ALWAYS_FAILS,
            &[("web-caster", "Caster", (0, 5)), ("web-foe", "Foe", (2, 5))],
        );
        cast_web(&mut state, "7,5", ZoneCastOptions::default());
        let id = zone_id(&state);
        let before = state.clone();
        let error = engine::plan_escape_zone(&state, &id, "Foe").expect_err("no condition");
        assert!(
            error.to_string().contains("does not have restrained"),
            "{edition}: {error}"
        );
        assert_json_eq(&before, &state);
    }

    // The zone ability has no `escape` block.
    for edition in ["2014", "2024"] {
        let mut state = state(
            edition,
            15,
            &[("web-caster", "Caster", (0, 5)), ("web-foe", "Foe", (2, 5))],
        );
        ready(&mut state, "Caster");
        let mut rng = seeded_rng(5);
        let mut log = Vec::new();
        engine::use_ability(
            &mut state,
            "Caster",
            "moonbeam",
            &UseOptions {
                targets: vec!["7,5".into()],
                ..UseOptions::default()
            },
            &mut rng,
            &mut log,
        )
        .expect("cast moonbeam");
        let id = zone_id(&state);
        let before = state.clone();
        let error = engine::plan_escape_zone(&state, &id, "Foe").expect_err("no escape block");
        assert!(
            error.to_string().contains("has no `zone.escape`"),
            "{edition}: {error}"
        );
        assert_json_eq(&before, &state);
    }

    // No DC recorded on the zone.
    for edition in ["2014", "2024"] {
        let mut state = restrained_foe(edition);
        state.zones[0].dc = None;
        ready(&mut state, "Foe");
        let id = zone_id(&state);
        let before = state.clone();
        let error = engine::plan_escape_zone(&state, &id, "Foe").expect_err("no DC");
        assert!(
            error.to_string().contains("has no DC recorded"),
            "{edition}: {error}"
        );
        assert_json_eq(&before, &state);
    }
}

// ---------------------------------------------------------------------------
// Z-21 / Z-47: `cast --unanchored` sets one round and collapses at the
// caster's next turn start, clearing its members through on_leave.
// ---------------------------------------------------------------------------

#[test]
fn z21_unanchored_web_collapses_at_the_casters_next_turn() {
    for edition in ["2014", "2024"] {
        let mut state = state(
            edition,
            DC_ALWAYS_FAILS,
            &[("web-caster", "Caster", (0, 5)), ("web-foe", "Foe", (2, 5))],
        );
        let mut rng = seeded_rng(27);
        let log = cast_web(
            &mut state,
            "7,5",
            ZoneCastOptions {
                unanchored: true,
                ..ZoneCastOptions::default()
            },
        );
        assert_eq!(state.zones.len(), 1, "{edition}: {log:?}");
        assert_eq!(state.zones[0].remaining_rounds, Some(1));
        assert!(!state.zones[0].anchored);
        assert!(
            log.iter()
                .any(|line| line
                    .contains("(unanchored: collapses at the start of Caster's next turn)")),
            "{edition}: {log:?}"
        );

        // Walk Foe in so it is a member carrying `restrained` when the zone
        // collapses.
        let log = move_to(&mut state, "Foe", 7, 5);
        assert_eq!(save_lines(&log), 1, "{edition}: {log:?}");
        assert!(has_condition(&state, "Foe", "restrained"));

        // Foe's turn start does not expire it (the caster is the source).
        let log = next_turn(&mut state, &mut rng);
        assert_eq!(state.zones.len(), 1, "{edition}: {log:?}");

        let log = next_turn(&mut state, &mut rng);
        assert!(state.zones.is_empty(), "{edition}: {log:?}");
        assert!(
            log.iter()
                .any(|line| line.contains("ZONE EXPIRED: web-1 (web) (collapsed: not anchored)")),
            "{edition}: {log:?}"
        );
        assert!(
            !has_condition(&state, "Foe", "restrained"),
            "{edition}: the collapse fires on_leave for the current member"
        );
    }
}

// ---------------------------------------------------------------------------
// Z-14: the web's `lightly_obscured` tag reaches obscurement, sight, status
// and does not change attack resolution.
// ---------------------------------------------------------------------------

fn view(state: &EncounterState, observer: &str, target: &str) -> engine::CanSee {
    engine::can_see(state, index(state, observer), index(state, target))
}

fn attack_log(state: &mut EncounterState, attacker: &str, target: &str) -> Vec<String> {
    let mut log = Vec::new();
    engine::attack(
        state,
        attacker,
        target,
        "sword",
        &AttackOptions::default(),
        &mut seeded_rng(31),
        &mut log,
    )
    .expect("attack should resolve");
    log
}

#[test]
fn z14_web_lightly_obscures_targets_inside_without_changing_attacks() {
    // Target inside the cube, watcher just outside the near face.
    let mut with_zone = state(
        "2024",
        15,
        &[
            ("web-caster", "Caster", (0, 5)),
            ("web-foe", "Foe", (5, 5)),
            ("web-watcher", "Watcher", (4, 5)),
        ],
    );
    cast_web(&mut with_zone, "5,5", ZoneCastOptions::default());

    let sight = view(&with_zone, "Watcher", "Foe");
    assert_eq!(sight.visibility, Visibility::LightlyObscured, "{sight:?}");
    assert_eq!(sight.obscurement, Obscurement::Light);
    assert_eq!(
        engine::obscurement_at(&with_zone, &Position::cell(5, 5)),
        Obscurement::Light
    );
    let lines = engine::status_lines(&with_zone);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Foe") && line.contains("| lightly obscured")),
        "{lines:?}"
    );

    // Light obscurement only affects perception: the attack log is the same as
    // without the zone.
    let obscured_attack = attack_log(&mut with_zone, "Watcher", "Foe");
    let mut clear = state(
        "2024",
        15,
        &[
            ("web-caster", "Caster", (0, 5)),
            ("web-foe", "Foe", (5, 5)),
            ("web-watcher", "Watcher", (4, 5)),
        ],
    );
    let clear_attack = attack_log(&mut clear, "Watcher", "Foe");
    assert_eq!(
        obscured_attack, clear_attack,
        "lightly obscured must not change attack resolution"
    );

    // Observer and target both inside: the target's position still supplies
    // the light obscurement, attacks stay unaffected.
    let mut both_inside = state(
        "2024",
        15,
        &[
            ("web-caster", "Caster", (0, 5)),
            ("web-foe", "Foe", (5, 5)),
            ("web-watcher", "Watcher", (6, 5)),
        ],
    );
    cast_web(&mut both_inside, "5,5", ZoneCastOptions::default());
    let sight = view(&both_inside, "Watcher", "Foe");
    assert_eq!(sight.visibility, Visibility::LightlyObscured, "{sight:?}");
    let inside_attack = attack_log(&mut both_inside, "Watcher", "Foe");
    let mut both_clear = state(
        "2024",
        15,
        &[
            ("web-caster", "Caster", (0, 5)),
            ("web-foe", "Foe", (5, 5)),
            ("web-watcher", "Watcher", (6, 5)),
        ],
    );
    let both_clear_attack = attack_log(&mut both_clear, "Watcher", "Foe");
    assert_eq!(inside_attack, both_clear_attack);
}

#[test]
fn z14_moving_out_of_the_web_restores_visibility() {
    let mut state = state(
        "2024",
        15,
        &[
            ("web-caster", "Caster", (0, 5)),
            ("web-foe", "Foe", (5, 5)),
            ("web-watcher", "Watcher", (4, 5)),
        ],
    );
    cast_web(&mut state, "5,5", ZoneCastOptions::default());
    assert_eq!(
        view(&state, "Watcher", "Foe").visibility,
        Visibility::LightlyObscured
    );

    move_to(&mut state, "Foe", 10, 5);
    let sight = view(&state, "Watcher", "Foe");
    assert_eq!(sight.visibility, Visibility::Clear, "{sight:?}");
    assert_eq!(
        engine::obscurement_at(&state, &Position::cell(10, 5)),
        Obscurement::None
    );
}

// ---------------------------------------------------------------------------
// Z-12: `difficult_terrain` doubles ground movement and leaves flyers alone.
// ---------------------------------------------------------------------------

#[test]
fn z12_web_difficult_terrain_doubles_ground_movement_not_flight() {
    let mut state = state(
        "2024",
        DC_ALWAYS_FAILS,
        &[
            ("web-caster", "Caster", (0, 5)),
            ("web-foe", "Runner", (6, 5)),
        ],
    );
    // The runner is exempt from the web's saves so it can traverse the whole
    // cube; the difficult terrain tag still applies.
    cast_web(
        &mut state,
        "7,5",
        ZoneCastOptions {
            exempt: vec!["Runner".into()],
            ..ZoneCastOptions::default()
        },
    );

    let runner = index(&state, "Runner");
    // Walk one cell at a time so the cost of each individual step is visible
    // (the path planner may fold a multi-cell move differently). Cells x=7..10
    // are inside the east-facing cube, so those four steps cost double.
    let mut costs = Vec::new();
    let mut x = 6;
    while x < 11 {
        ready(&mut state, "Runner");
        let before = state.combatants[runner].speed_left;
        let log = move_to(&mut state, "Runner", x + 1, 5);
        assert!(
            !log.iter().any(|line| line.contains("DEX save:")),
            "exempt runner skips the saves: {log:?}"
        );
        costs.push(before - state.combatants[runner].speed_left);
        x += 1;
    }
    assert_eq!(
        costs,
        [10, 10, 10, 10, 5],
        "four web cells cost 10 ft each, the cell outside costs 5 ft"
    );

    // A flyer above the same footprint spends the normal 5 ft per cell.
    state.combatants[runner].set_cell(6, 5, "floor");
    state.combatants[runner].vertical = Some(VerticalState {
        flight: FlightState::Flying,
        altitude_ft: 10,
        fall_distance_ft: 0,
    });
    state.combatants[runner].pose = Some(SpatialPose {
        cell: CellPos { x: 6, y: 5, z: 10 },
        footprint: Footprint::ONE,
        facing: None,
    });
    ready(&mut state, "Runner");
    let before = state.combatants[runner].speed_left;
    let log = move_to(&mut state, "Runner", 11, 5);
    assert_eq!(
        before - state.combatants[runner].speed_left,
        25,
        "5 cells (25 ft) flown over difficult terrain cost the normal amount: {log:?}"
    );
}

// ---------------------------------------------------------------------------
// Projection: both tags are visible, the escape block is not projected.
// ---------------------------------------------------------------------------

#[test]
fn zone_projection_lists_both_tags_and_no_escape_block() {
    let mut state = state(
        "2024",
        15,
        &[("web-caster", "Caster", (0, 5)), ("web-foe", "Foe", (7, 5))],
    );
    cast_web(&mut state, "7,5", ZoneCastOptions::default());

    let projection = engine::zone_status(&state);
    assert_eq!(projection.len(), 1);
    assert_eq!(
        projection[0].tags,
        [ZoneTag::DifficultTerrain, ZoneTag::LightlyObscured]
    );
    assert_eq!(projection[0].shape, "cube");
    assert_eq!(projection[0].size_ft, 20);
    let value = serde_json::to_value(&projection[0]).expect("zone status serializes");
    assert!(
        value.get("escape").is_none(),
        "the projection has a fixed field set: {value}"
    );
}

// ---------------------------------------------------------------------------
// Data layer: two editions, one trigger set, an edition-specific escape check.
// ---------------------------------------------------------------------------

#[test]
fn web_data_is_a_structured_area_with_an_edition_specific_escape() {
    let mut triggers = Vec::new();
    for edition in ["2014", "2024"] {
        let registry = load(edition);
        let ability = registry
            .abilities
            .get("web")
            .unwrap_or_else(|| panic!("{edition} is missing web"));
        assert!(
            ability.todo.is_empty(),
            "{edition} web must drop the todo list"
        );
        assert!(
            ability.manual.is_some(),
            "{edition} web keeps a manual line"
        );
        assert!(
            ability.effects.is_empty(),
            "{edition} web settles nothing at cast time"
        );
        assert_eq!(
            ability.target.as_ref().map(|target| target.target_type),
            Some(TargetType::Zone)
        );
        assert_eq!(
            ability.area,
            Some(AreaSpec {
                radius: 20,
                shape: Some(AreaShape::Cube),
                width_ft: None,
            }),
            "{edition} web is a 20 ft cube"
        );

        let zone = ability.zone.as_ref().expect("web carries a zone");
        assert_eq!(
            zone.area,
            AreaSpec {
                radius: 20,
                shape: Some(AreaShape::Cube),
                width_ft: None,
            }
        );
        assert_eq!(
            zone.tags,
            [ZoneTag::DifficultTerrain, ZoneTag::LightlyObscured],
            "{edition} web tags"
        );
        assert!(!zone.enter_on_moved_into, "{edition} web has no moved-into");
        assert!(zone.triggers.on_appear.is_empty(), "{edition} no on_appear");
        assert!(
            zone.triggers.on_turn_end.is_empty(),
            "{edition} no on_turn_end"
        );
        assert!(zone.triggers.on_move.is_none(), "{edition} no on_move");

        for (label, list) in [
            ("on_enter", &zone.triggers.on_enter),
            ("on_turn_start", &zone.triggers.on_turn_start),
        ] {
            let [Effect::Save(save)] = list.as_slice() else {
                panic!("{edition} web {label} must be one structured save");
            };
            assert_eq!(save.ability, AbilityName::Dex, "{edition} {label} ability");
            assert_eq!(save.dc.as_text(), "{spell_dc}", "{edition} {label} dc");
            assert!(!save.half, "{edition} {label} is not half damage");
            let [Effect::ApplyCondition(apply)] = save.on_fail.as_slice() else {
                panic!("{edition} web {label} on_fail must restrain");
            };
            assert_eq!(apply.condition, "restrained", "{edition} {label}");
            assert_eq!(apply.to, TargetRef::Target, "{edition} {label} target");
        }

        let [Effect::RemoveCondition(remove)] = zone.triggers.on_leave.as_slice() else {
            panic!("{edition} web on_leave must be a remove_condition");
        };
        assert_eq!(remove.condition, "restrained", "{edition} on_leave");
        assert_eq!(remove.from, TargetRef::Target, "{edition} on_leave target");

        let escape = zone.escape.as_ref().expect("web has an escape block");
        assert_eq!(escape.condition, "restrained");
        assert_eq!(escape.activation, Activation::Action);
        match edition {
            "2014" => {
                assert_eq!(
                    escape.ability,
                    Some(AbilityName::Str),
                    "2014 escapes with a STR check"
                );
                assert!(escape.skill.is_none(), "2014 has no skill");
            }
            _ => {
                assert_eq!(escape.skill.as_deref(), Some("athletics"), "2024 skill");
                assert!(escape.ability.is_none(), "2024 has no bare ability");
            }
        }

        triggers.push(zone.triggers.clone());
    }

    // The two editions differ only in the escape check, never in triggers.
    assert_eq!(
        triggers[0], triggers[1],
        "both editions must carry the same trigger set"
    );
}

// ---------------------------------------------------------------------------
// CLI sanity: the real web data is projectable through `zone list`.
// ---------------------------------------------------------------------------

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("combat-sim-web-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn state_path(&self) -> PathBuf {
        self.dir.join("web.state.json")
    }

    fn write_state(&self, ruleset: &str) {
        state(
            ruleset,
            15,
            &[("web-caster", "Caster", (0, 5)), ("web-foe", "Foe", (7, 5))],
        )
        .save(self.state_path())
        .expect("save web state");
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

#[test]
fn zone_list_shows_the_real_web_tags_and_hides_escape() {
    let scratch = Scratch::new("list");
    scratch.write_state("2024");
    assert_success(&scratch.run(&["cast", "Caster", "web", "7,5"]), "cast web");

    let text = stdout(&scratch.run(&["zone", "list"]));
    let line = text
        .lines()
        .find(|line| line.starts_with("Zone web-1:"))
        .unwrap_or_else(|| panic!("web row missing: {text}"));
    assert!(
        line.contains("[difficult terrain, lightly obscured]"),
        "both tags are projected: {line}"
    );
    assert!(
        !line.contains("escape"),
        "no escape field in the list: {line}"
    );

    let output = scratch.run(&["zone", "list", "--json"]);
    assert_success(&output, "zone list --json");
    let value: Value = serde_json::from_slice(&output.stdout).expect("zone list JSON");
    let zone = &value.as_array().expect("array")[0];
    assert_eq!(zone["shape"], "cube");
    assert_eq!(zone["size_ft"], 20);
    assert_eq!(
        zone["tags"],
        json!(["difficult_terrain", "lightly_obscured"])
    );
    assert!(zone.get("escape").is_none(), "{zone}");
}
