//! Engine tests: generic fixtures only, no campaign content.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use combat_sim::content::schema::Cover;
use combat_sim::content::schema::{AbilityName, Duration, DurationUntil};
use combat_sim::content::{ContentRegistry, ContentSources};
use combat_sim::dice::DiceRng;
use combat_sim::engine::{
    self, AddConditionOptions, AttackOptions, MoveTarget, RestKind, UseOptions,
};
use combat_sim::space::{Position, Space};
use combat_sim::state::{ActiveDuration, AddSpec, CombatOutcome, EncounterState, NewEncounter};

fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/engine")
        .join(relative)
}

fn registry() -> ContentRegistry {
    ContentSources {
        campaign: Some(fixture("manifest.yaml")),
        ..ContentSources::default()
    }
    .load()
    .expect("engine fixture campaign should load")
}

fn encounter_state(encounter: &str, party: &[&str], adds: &[(&str, &str)]) -> EncounterState {
    let options = NewEncounter {
        encounter: encounter.to_string(),
        party: party.iter().map(|name| name.to_string()).collect(),
        party_zone: None,
        adds: adds
            .iter()
            .map(|(id, zone)| AddSpec {
                creature: id.to_string(),
                count: 1,
                zone: Some(zone.to_string()),
            })
            .collect(),
        in_lair: false,
    };
    EncounterState::from_encounter(registry(), &options).expect("fixture encounter should build")
}

#[derive(Debug, Default)]
struct ScriptedRng {
    values: VecDeque<u32>,
    sides: Vec<u32>,
}

impl ScriptedRng {
    fn new(values: &[u32]) -> Self {
        Self {
            values: values.iter().copied().collect(),
            sides: Vec::new(),
        }
    }
}

impl DiceRng for ScriptedRng {
    fn roll_die(&mut self, sides: u32) -> u32 {
        self.sides.push(sides);
        self.values
            .pop_front()
            .unwrap_or_else(|| panic!("scripted RNG ran out while rolling d{sides}"))
    }
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn hp(state: &EncounterState, name: &str) -> i32 {
    state.combatants[index(state, name)].hp
}

#[test]
fn critical_hit_doubles_dice_not_modifier() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let mut rng = ScriptedRng::new(&[20, 3, 4]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Striker A",
        "Brute A",
        "test-sword",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();

    assert_eq!(hp(&state, "Brute A"), 40 - (3 + 4 + 2));
    assert!(
        log.iter().any(|line| line.contains("2d8(3,4)+2=9")),
        "{log:?}"
    );
    assert!(log.iter().any(|line| line.contains("HIT")), "{log:?}");
}

#[test]
fn natural_one_always_misses() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let mut rng = ScriptedRng::new(&[1]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Striker A",
        "Brute A",
        "test-sword",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();

    assert_eq!(hp(&state, "Brute A"), 40);
    assert!(log.iter().any(|line| line.contains("MISS")), "{log:?}");
}

#[test]
fn advantage_and_disadvantage_cancel() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let options = AddConditionOptions::default();
    engine::add_condition(
        &mut state,
        "Striker A",
        "hindered",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    engine::add_condition(
        &mut state,
        "Striker A",
        "empowered",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();

    let mut rng = ScriptedRng::new(&[15, 4]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Striker A",
        "Brute A",
        "test-sword",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();

    assert_eq!(
        rng.sides,
        vec![20, 8],
        "a cancelled roll must use one d20 and one damage die"
    );
    assert!(!log.iter().any(|line| line.contains("adv->")), "{log:?}");
    assert!(state.combatants[index(&state, "Striker A")]
        .conditions
        .iter()
        .all(|condition| condition.condition != "empowered"));
}

#[test]
fn two_disadvantages_and_one_advantage_cancel_to_normal() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let options = AddConditionOptions::default();
    engine::add_condition(
        &mut state,
        "Striker A",
        "empowered",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    for condition in ["harried-test", "pressed-test"] {
        engine::add_condition(
            &mut state,
            "Brute A",
            condition,
            &options,
            &mut ScriptedRng::new(&[]),
            &mut Vec::new(),
        )
        .unwrap();
    }

    let mut rng = ScriptedRng::new(&[15, 4]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Striker A",
        "Brute A",
        "test-sword",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();

    assert_eq!(
        rng.sides,
        vec![20, 8],
        "any advantage plus any disadvantage must roll a single d20"
    );
    assert!(!log.iter().any(|line| line.contains("dis->")), "{log:?}");
    assert!(!log.iter().any(|line| line.contains("adv->")), "{log:?}");
    assert_eq!(hp(&state, "Brute A"), 40 - 6);
}

#[test]
fn initiative_cancels_advantage_and_disadvantage_once() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let striker = index(&state, "Striker A");
    let brute = index(&state, "Brute A");
    let mut rng = ScriptedRng::new(&[12]);
    let mut log = Vec::new();
    engine::init_with_modes(
        &mut state,
        &[(brute, 1)],
        &[
            (striker, combat_sim::dice::RollMode::Advantage),
            (striker, combat_sim::dice::RollMode::Disadvantage),
            (striker, combat_sim::dice::RollMode::Disadvantage),
        ],
        &mut rng,
        &mut log,
    )
    .unwrap();

    assert_eq!(
        rng.sides,
        vec![20],
        "two disadvantages and one advantage cancel for initiative too"
    );
    assert_eq!(state.combatants[striker].initiative_total, Some(12 + 3));
}

#[test]
fn data_defined_on_hit_trigger_runs_once_per_turn() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let options = AddConditionOptions::default();
    engine::add_condition(
        &mut state,
        "Striker A",
        "empowered",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();

    let mut rng = ScriptedRng::new(&[10, 15, 4, 5]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Striker A",
        "Brute A",
        "test-sword",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(hp(&state, "Brute A"), 40 - 6 - 5);
    assert!(log.iter().any(|line| line.contains("1d6(5)")), "{log:?}");
    assert!(
        log.iter().any(|line| line.contains("5 slashing")),
        "{log:?}"
    );

    // Same turn: the once-per-turn trigger is spent, even if the action is reset.
    let striker = index(&state, "Striker A");
    state.combatants[striker].action_used = false;
    engine::add_condition(
        &mut state,
        "Striker A",
        "empowered",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    let mut rng = ScriptedRng::new(&[10, 15, 4]);
    engine::attack(
        &mut state,
        "Striker A",
        "Brute A",
        "test-sword",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(hp(&state, "Brute A"), 40 - 6 - 5 - 6);
}

#[test]
fn reaction_condition_turns_hit_into_miss_and_spends_resource() {
    let mut state = encounter_state("test-fight", &["warden-b"], &[]);
    let mut rng = ScriptedRng::new(&[13]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Brute A",
        "Warden B",
        "club",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();

    let warden = &state.combatants[index(&state, "Warden B")];
    assert_eq!(warden.hp, 20, "the hit must be converted to a miss");
    assert_eq!(warden.resources["ward"].current, 0);
    assert!(warden.has_condition(&state.content, "guarded"));
    assert!(
        log.iter().any(|line| line.contains("+5[guarded]")),
        "{log:?}"
    );
    assert!(log.iter().any(|line| line.contains("MISS")), "{log:?}");
}

#[test]
fn incoming_attack_condition_grants_advantage_and_auto_crit() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let options = AddConditionOptions::default();
    engine::add_condition(
        &mut state,
        "Brute A",
        "exposed",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();

    let mut rng = ScriptedRng::new(&[3, 17, 1, 2, 3, 4]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Striker A",
        "Brute A",
        "test-sword",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();

    assert!(
        log.iter().any(|line| line.contains("adv: exposed")),
        "{log:?}"
    );
    assert!(log.iter().any(|line| line.contains("2d8")), "{log:?}");
    assert!(log.iter().any(|line| line.contains("2d6")), "{log:?}");
    assert_eq!(hp(&state, "Brute A"), 40 - (1 + 2 + 2 + 3 + 4));
}

#[test]
fn consuming_modifier_removes_its_condition() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let options = AddConditionOptions::default();
    engine::add_condition(
        &mut state,
        "Striker A",
        "empowered",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();

    let mut rng = ScriptedRng::new(&[10, 15, 4, 5]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Striker A",
        "Brute A",
        "test-sword",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();

    assert!(
        !state.combatants[index(&state, "Striker A")].has_condition(&state.content, "empowered")
    );
}

#[test]
fn mastery_trigger_can_force_a_save_and_condition() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let mut rng = ScriptedRng::new(&[15, 2, 1]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Brute A",
        "Striker A",
        "club",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();

    assert!(state.combatants[index(&state, "Striker A")].has_condition(&state.content, "dazed"));
    assert!(log.iter().any(|line| line.contains("CON save")), "{log:?}");
}

#[test]
fn linked_condition_modifier_uses_the_linked_creature() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let options = AddConditionOptions {
        linked: Some("Striker A".to_string()),
        ..AddConditionOptions::default()
    };
    engine::add_condition(
        &mut state,
        "Brute A",
        "vexed-test",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();

    let mut rng = ScriptedRng::new(&[3, 17, 4, 5]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Striker A",
        "Brute A",
        "test-sword",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter().any(|line| line.contains("adv: vexed-test")),
        "{log:?}"
    );
    assert!(!state.combatants[index(&state, "Brute A")].has_condition(&state.content, "vexed-test"));
}

#[test]
fn mastery_predicate_damage_dealt_gates_its_condition() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let mut rng = ScriptedRng::new(&[15, 3]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Striker A",
        "Brute A",
        "slow-blade",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(state.combatants[index(&state, "Brute A")].has_condition(&state.content, "slowed-test"));
}

#[test]
fn mastery_save_dc_can_use_attack_modifier_and_proficiency() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let mut rng = ScriptedRng::new(&[15, 3, 1]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Striker A",
        "Brute A",
        "topple-blade",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(log.iter().any(|line| line.contains("vs DC 13")), "{log:?}");
    assert!(state.combatants[index(&state, "Brute A")].has_condition(&state.content, "dazed"));
}

#[test]
fn duplicate_party_names_get_numbered() {
    let state = encounter_state("test-fight", &["striker-a", "striker-a"], &[]);
    let names: Vec<&str> = state
        .combatants
        .iter()
        .map(|combatant| combatant.name.as_str())
        .collect();
    assert!(names.contains(&"Striker A 1"));
    assert!(names.contains(&"Striker A 2"));
}

#[test]
fn ends_on_and_save_ends_expire_conditions() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let options = AddConditionOptions::default();
    engine::add_condition(
        &mut state,
        "Brute A",
        "brittle-test",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    engine::damage(
        &mut state,
        "Brute A",
        "1",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(
        !state.combatants[index(&state, "Brute A")].has_condition(&state.content, "brittle-test")
    );

    let striker = index(&state, "Striker A");
    let brute = index(&state, "Brute A");
    engine::init(
        &mut state,
        &[(striker, 30), (brute, 1)],
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    let options = AddConditionOptions {
        rounds: Some(3),
        save_ends: Some((AbilityName::Con, 10)),
        ..AddConditionOptions::default()
    };
    engine::add_condition(
        &mut state,
        "Brute A",
        "lingering-test",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    let mut log = Vec::new();
    engine::next_turn(&mut state, &mut ScriptedRng::new(&[]), &mut log).unwrap();
    engine::next_turn(&mut state, &mut ScriptedRng::new(&[15]), &mut log).unwrap();
    assert!(!state.combatants[brute].has_condition(&state.content, "lingering-test"));
}

#[test]
fn static_and_condition_resistance_apply() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    engine::damage(
        &mut state,
        "Brute A",
        "10",
        Some("fire"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(hp(&state, "Brute A"), 35, "static resistance halves damage");

    engine::damage(
        &mut state,
        "Brute A",
        "10",
        Some("cold"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(hp(&state, "Brute A"), 15, "vulnerability doubles damage");

    let options = AddConditionOptions::default();
    engine::add_condition(
        &mut state,
        "Striker A",
        "insulated",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    engine::damage(
        &mut state,
        "Striker A",
        "10",
        Some("fire"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(
        hp(&state, "Striker A"),
        15,
        "condition resistance halves damage"
    );
}

#[test]
fn resistance_applies_once_per_damage_type() {
    for quiet in [false, true] {
        let mut state = encounter_state("test-fight", &["striker-a"], &[("resistant-r", "beta")]);
        let mut rng = ScriptedRng::new(&[10]);
        if quiet {
            engine::attack(
                &mut state,
                "Striker A",
                "Resistant R",
                "twin-cut",
                &AttackOptions::default(),
                &mut rng,
                &mut engine::NullSink,
            )
            .unwrap();
        } else {
            engine::attack(
                &mut state,
                "Striker A",
                "Resistant R",
                "twin-cut",
                &AttackOptions::default(),
                &mut rng,
                &mut Vec::new(),
            )
            .unwrap();
        }
        assert_eq!(
            hp(&state, "Resistant R"),
            19,
            "two 1-point slashing parts against resistance deal 1 (quiet: {quiet})"
        );
    }
}

#[test]
fn manual_heal_applies_healing_received() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    engine::damage(
        &mut state,
        "Striker A",
        "10",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    let options = AddConditionOptions::default();
    engine::add_condition(
        &mut state,
        "Striker A",
        "healing-penalty-test",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();

    let mut log = Vec::new();
    engine::heal(
        &mut state,
        "Striker A",
        "5",
        None,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();

    assert_eq!(hp(&state, "Striker A"), 13, "5 healing minus the 2 penalty");
    assert!(
        log.iter().any(|line| line.contains("healing-penalty-test")),
        "{log:?}"
    );
}

#[test]
fn death_saves_use_rules_dying_conditions() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    engine::damage(
        &mut state,
        "Striker A",
        "20",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(hp(&state, "Striker A"), 0);
    assert!(
        state.combatants[index(&state, "Striker A")].has_condition(&state.content, "downed-test")
    );

    engine::death_save(
        &mut state,
        "Striker A",
        &mut ScriptedRng::new(&[20]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(hp(&state, "Striker A"), 1);
    assert!(
        !state.combatants[index(&state, "Striker A")].has_condition(&state.content, "downed-test")
    );

    engine::damage(
        &mut state,
        "Striker A",
        "20",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    engine::death_save(
        &mut state,
        "Striker A",
        &mut ScriptedRng::new(&[1]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(
        state.combatants[index(&state, "Striker A")]
            .death_saves
            .failures,
        2
    );
    engine::death_save(
        &mut state,
        "Striker A",
        &mut ScriptedRng::new(&[2]),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(state.combatants[index(&state, "Striker A")].is_dead());
}

#[test]
fn damage_at_zero_hp_adds_one_death_save_failure() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    engine::damage(
        &mut state,
        "Striker A",
        "20",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(hp(&state, "Striker A"), 0);
    assert_eq!(
        state.combatants[index(&state, "Striker A")]
            .death_saves
            .failures,
        0
    );

    engine::damage(
        &mut state,
        "Striker A",
        "5",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    let striker = &state.combatants[index(&state, "Striker A")];
    assert_eq!(striker.death_saves.failures, 1);
    assert!(!striker.is_dead());
}

#[test]
fn critical_damage_at_zero_hp_adds_two_death_save_failures() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    engine::damage(
        &mut state,
        "Striker A",
        "20",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();

    engine::damage(
        &mut state,
        "Striker A",
        "5",
        Some("slashing"),
        true,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(
        state.combatants[index(&state, "Striker A")]
            .death_saves
            .failures,
        2
    );
}

#[test]
fn temporary_hp_absorbing_damage_prevents_death_save_failure() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    engine::damage(
        &mut state,
        "Striker A",
        "20",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    let striker = index(&state, "Striker A");
    state.combatants[striker].temp_hp = 10;

    engine::damage(
        &mut state,
        "Striker A",
        "5",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    let striker = &state.combatants[index(&state, "Striker A")];
    assert_eq!(striker.temp_hp, 5);
    assert_eq!(striker.death_saves.failures, 0);
}

#[test]
fn dropping_to_zero_hp_starts_dying_without_a_failure() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    engine::damage(
        &mut state,
        "Striker A",
        "20",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    let striker = &state.combatants[index(&state, "Striker A")];
    assert_eq!(striker.hp, 0);
    assert_eq!(striker.death_saves.failures, 0);
    assert!(striker.is_dying());
    assert!(
        striker.has_condition(&state.content, "downed-test"),
        "dying conditions still apply on the drop to 0"
    );
}

#[test]
fn massive_damage_at_zero_hp_kills_without_failures() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    engine::damage(
        &mut state,
        "Striker A",
        "20",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();

    engine::damage(
        &mut state,
        "Striker A",
        "20",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    let striker = &state.combatants[index(&state, "Striker A")];
    assert!(striker.is_dead());
    assert!(striker.death_saves.dead);
    assert_eq!(striker.death_saves.failures, 0);
}

#[test]
fn next_turn_skips_pc_killed_by_start_of_turn_death_save() {
    let mut state = encounter_state("test-fight", &["striker-a", "caster-c"], &[]);
    let striker = index(&state, "Striker A");
    let caster = index(&state, "Caster C");
    let brute = index(&state, "Brute A");
    engine::init(
        &mut state,
        &[(brute, 30), (striker, 20), (caster, 10)],
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    engine::damage(
        &mut state,
        "Striker A",
        "20",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    state.combatants[striker].death_saves.failures = 2;

    let mut log = Vec::new();
    // The d20 shows 2: a failed death save, which is the third failure.
    engine::next_turn(&mut state, &mut ScriptedRng::new(&[2]), &mut log).unwrap();

    assert!(state.combatants[striker].is_dead());
    assert_eq!(
        state.combatants[state.initiative[state.turn]].name,
        "Caster C"
    );
    assert_eq!(state.round, 1);
    assert!(
        log.iter().any(|line| line.contains("Striker A dies")),
        "{log:?}"
    );
    assert!(
        !log.iter().any(|line| line.contains("Striker A's turn")),
        "{log:?}"
    );
    assert!(
        log.iter().any(|line| line.contains("Caster C's turn")),
        "{log:?}"
    );
}

#[test]
fn concentration_breaks_on_damage_and_removes_created_conditions() {
    let mut state = encounter_state("test-fight", &["caster-c"], &[]);
    let options = UseOptions {
        targets: vec!["Brute A".to_string()],
        ..UseOptions::default()
    };
    engine::use_ability(
        &mut state,
        "Caster C",
        "focus-spell",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(state.concentration.contains_key("Caster C"));
    assert!(state.combatants[index(&state, "Caster C")].has_condition(&state.content, "focus-test"));
    assert!(state.combatants[index(&state, "Brute A")].has_condition(&state.content, "marked-test"));

    engine::damage(
        &mut state,
        "Caster C",
        "6",
        Some("fire"),
        false,
        &mut ScriptedRng::new(&[1]),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(!state.concentration.contains_key("Caster C"));
    assert!(
        !state.combatants[index(&state, "Caster C")].has_condition(&state.content, "focus-test")
    );
    assert!(
        !state.combatants[index(&state, "Brute A")].has_condition(&state.content, "marked-test")
    );
}

#[test]
fn incapacitating_a_concentrator_ends_concentration() {
    let mut state = encounter_state("test-fight", &["caster-c"], &[]);
    let options = UseOptions {
        targets: vec!["Brute A".to_string()],
        ..UseOptions::default()
    };
    engine::use_ability(
        &mut state,
        "Caster C",
        "focus-spell",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(state.concentration.contains_key("Caster C"));

    engine::add_condition(
        &mut state,
        "Caster C",
        "disabled-test",
        &AddConditionOptions::default(),
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(!state.concentration.contains_key("Caster C"));
    assert!(
        !state.combatants[index(&state, "Caster C")].has_condition(&state.content, "focus-test")
    );
}

#[test]
fn death_ends_concentration_and_drops_concentration_conditions() {
    let mut state = encounter_state("test-fight", &["caster-c"], &[]);
    let options = UseOptions {
        targets: vec!["Brute A".to_string()],
        ..UseOptions::default()
    };
    engine::use_ability(
        &mut state,
        "Caster C",
        "focus-spell",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(state.concentration.contains_key("Caster C"));
    assert!(state.combatants[index(&state, "Brute A")].has_condition(&state.content, "marked-test"));

    // The target dies: the condition granted by another's concentration is gone.
    engine::damage(
        &mut state,
        "Brute A",
        "40",
        None,
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(state.combatants[index(&state, "Brute A")].is_dead());
    assert!(
        !state.combatants[index(&state, "Brute A")].has_condition(&state.content, "marked-test")
    );

    // The caster dies from massive damage: its own concentration ends and the
    // conditions it granted are removed.
    engine::damage(
        &mut state,
        "Caster C",
        "45",
        None,
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert!(state.combatants[index(&state, "Caster C")].is_dead());
    assert!(!state.concentration.contains_key("Caster C"));
    assert!(
        !state.combatants[index(&state, "Brute A")].has_condition(&state.content, "marked-test")
    );
}

#[test]
fn dormant_creatures_are_excluded_until_activated() {
    let mut state = encounter_state("dormant-fight", &["striker-a"], &[]);
    engine::init(
        &mut state,
        &[],
        &mut ScriptedRng::new(&[10]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(state.initiative.len(), 1);
    assert_eq!(
        combat_outcome(&state),
        Some(CombatOutcome::Winner("party".to_string()))
    );
    assert!(engine::attack(
        &mut state,
        "Striker A",
        "Dormant D",
        "test-sword",
        &AttackOptions::default(),
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .is_err());

    engine::activate(
        &mut state,
        "dormant-d",
        &mut ScriptedRng::new(&[11]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(state.initiative.len(), 2);
    assert_eq!(combat_outcome(&state), None);

    let mut rng = ScriptedRng::new(&[15, 2]);
    engine::attack(
        &mut state,
        "Striker A",
        "Dormant D",
        "test-sword",
        &AttackOptions::default(),
        &mut rng,
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(hp(&state, "Dormant D"), 10 - (2 + 2));
}

fn combat_outcome(state: &EncounterState) -> Option<CombatOutcome> {
    engine::combat_outcome(state)
}

#[test]
fn resources_recharge_per_turn_round_short_long_and_rolled() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[("recharger-r", "gamma")]);
    let recharger = index(&state, "Recharger R");
    let striker = index(&state, "Striker A");
    let brute = index(&state, "Brute A");
    engine::init(
        &mut state,
        &[(recharger, 30), (striker, 1), (brute, 2)],
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    for resource in state.combatants[recharger].resources.values_mut() {
        resource.current = 0;
    }

    let mut rng = ScriptedRng::new(&[6]);
    let mut log = Vec::new();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap();

    let resources = &state.combatants[recharger].resources;
    assert_eq!(resources["turn-res"].current, 1);
    assert_eq!(resources["round-res"].current, 1);
    assert_eq!(resources["rolled-res"].current, 1, "rolled 5-6 restores");
    assert_eq!(resources["short-res"].current, 0);
    assert_eq!(resources["long-res"].current, 0);

    engine::rest(
        &mut state,
        RestKind::Short,
        Some("Recharger R"),
        None,
        &mut combat_sim::dice::seeded_rng(1),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(
        state.combatants[recharger].resources["short-res"].current,
        1
    );
    engine::rest(
        &mut state,
        RestKind::Long,
        Some("Recharger R"),
        None,
        &mut combat_sim::dice::seeded_rng(1),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(state.combatants[recharger].resources["long-res"].current, 1);
}

#[test]
fn state_json_round_trip_keeps_the_content_snapshot() {
    let mut state = encounter_state(
        "multi-side",
        &["striker-a", "caster-c"],
        &[("recharger-r", "gamma")],
    );
    engine::init(
        &mut state,
        &[],
        &mut ScriptedRng::new(&[10, 11, 12, 13, 14]),
        &mut Vec::new(),
    )
    .unwrap();
    state.log.push("round trip marker".to_string());

    let root = unique_temp_dir("roundtrip");
    let path = root.join("nested").join("state.state.json");
    state.save(&path).unwrap();
    let loaded = EncounterState::load(&path).unwrap();
    assert_eq!(loaded, state);
    assert!(!loaded.content.creatures.is_empty());
    assert!(loaded.content.creatures.get("striker-a").is_some());

    // The snapshot is enough to keep playing without a campaign manifest.
    let mut loaded = loaded;
    let mut rng = ScriptedRng::new(&[20, 1, 2, 3, 4]);
    let mut log = Vec::new();
    engine::attack(
        &mut loaded,
        "Striker A",
        "Brute A",
        "test-sword",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(!log.is_empty());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn custom_sides_are_all_hostile_and_exclude_dormant_members() {
    let mut state = encounter_state("multi-side", &["striker-a"], &[]);
    assert_eq!(combat_outcome(&state), None, "three active sides");

    engine::damage(
        &mut state,
        "Brute A",
        "100",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(combat_outcome(&state), None, "party and rampage remain");

    engine::damage(
        &mut state,
        "Rampage E",
        "100",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(
        combat_outcome(&state),
        Some(CombatOutcome::Winner("party".to_string()))
    );

    engine::damage(
        &mut state,
        "Striker A",
        "100",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(combat_outcome(&state), Some(CombatOutcome::Draw));
}

#[test]
fn duration_and_state_helpers_are_data_driven() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let options = AddConditionOptions {
        rounds: Some(2),
        ..AddConditionOptions::default()
    };
    engine::add_condition(
        &mut state,
        "Brute A",
        "hindered",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    let condition = &state.combatants[index(&state, "Brute A")].conditions[0];
    assert!(matches!(
        condition.duration,
        Some(combat_sim::state::ActiveDuration::Rounds { remaining: 2 })
    ));
    let _ = Duration {
        rounds: Some(1),
        until: None,
        minutes: None,
        permanent: None,
        ends_on: Vec::new(),
    };
}

#[test]
fn until_subject_ends_condition_at_the_subjects_next_turn() {
    let mut state = encounter_state("test-fight", &["striker-a", "caster-c"], &[]);
    let striker = index(&state, "Striker A");
    let caster = index(&state, "Caster C");
    let brute = index(&state, "Brute A");
    engine::init(
        &mut state,
        &[(striker, 30), (caster, 20), (brute, 10)],
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    let options = AddConditionOptions {
        until: Some(DurationUntil::EndOfTargetNextTurn),
        until_subject: Some("Caster C".to_string()),
        ..AddConditionOptions::default()
    };
    engine::add_condition(
        &mut state,
        "Striker A",
        "hindered",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    match &state.combatants[striker].conditions[0].duration {
        Some(ActiveDuration::Until {
            subject, end_round, ..
        }) => {
            assert_eq!(subject, "Caster C");
            assert_eq!(*end_round, 1);
        }
        other => panic!("expected an until duration, got {other:?}"),
    }

    let mut log = Vec::new();
    // Striker A ends its own turn first: the condition survives because the
    // subject is Caster C.
    engine::next_turn(&mut state, &mut ScriptedRng::new(&[]), &mut log).unwrap();
    assert_eq!(
        state.combatants[state.initiative[state.turn]].name,
        "Caster C"
    );
    assert!(state.combatants[striker].has_condition(&state.content, "hindered"));

    // Caster C ends its next turn: the condition expires now, before Striker A
    // gets another turn in this round.
    engine::next_turn(&mut state, &mut ScriptedRng::new(&[]), &mut log).unwrap();
    assert_eq!(
        state.combatants[state.initiative[state.turn]].name,
        "Brute A"
    );
    assert!(!state.combatants[striker].has_condition(&state.content, "hindered"));
    assert!(
        log.iter()
            .any(|line| line.contains("Striker A is no longer hindered")),
        "{log:?}"
    );
}

#[test]
fn zone_graph_distance_uses_path_edges_and_elevation() {
    let state = encounter_state("zone-empty", &["adept-a"], &[]);
    let space = state.space().expect("zone space");
    let alpha = Position::zone("alpha");
    let beta = Position::zone("beta");
    let gamma = Position::zone("gamma");
    let far = Position::zone("far");
    let high = Position::zone("high-ledge");

    assert_eq!(space.distance(&alpha, &gamma), Some(15));
    assert_eq!(space.distance(&alpha, &alpha), Some(0));
    assert_eq!(space.travel_distance(&beta, &far), Some(20));
    assert_eq!(
        space.distance(&beta, &far),
        Some(10),
        "difficult doubles movement only, not range"
    );
    assert_eq!(space.distance(&alpha, &high), Some(15));
    assert!(space.can_reach(&alpha, &beta, 5));
    assert!(
        !space.can_reach(&alpha, &high, 5),
        "a 10-ft-up ledge blocks 5-ft melee reach"
    );
}

#[test]
fn zone_cover_applies_to_ac_and_dex_saves_and_ignore_cover_skips_it() {
    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "delta")]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Adept A",
        "Sentinel T",
        "test-bow",
        &AttackOptions::default(),
        &mut ScriptedRng::new(&[15, 1]),
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter().any(|line| line.contains("AC 13+2(half cover)")),
        "{log:?}"
    );

    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "delta")]);
    let options = UseOptions {
        targets: vec!["Sentinel T".to_string()],
        ..UseOptions::default()
    };
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Adept A",
        "cover-save",
        &options,
        &mut ScriptedRng::new(&[12]),
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter().any(|line| line.contains("+2[half cover]")),
        "{log:?}"
    );

    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "delta")]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Adept A",
        "ignore-cover-save",
        &options,
        &mut ScriptedRng::new(&[12]),
        &mut log,
    )
    .unwrap();
    assert!(
        !log.iter().any(|line| line.contains("half cover")),
        "ignore_cover must skip the save bonus: {log:?}"
    );
}

#[test]
fn total_cover_rejects_targeting_but_same_zone_attacks_work() {
    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "vault")]);
    let mut log = Vec::new();
    let error = engine::attack(
        &mut state,
        "Adept A",
        "Sentinel T",
        "test-bow",
        &AttackOptions::default(),
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("total cover"), "{error:#}");

    let sentinel = index(&state, "Sentinel T");
    state.combatants[sentinel].set_zone("alpha");
    let adept_index = index(&state, "Adept A");
    state.combatants[adept_index].action_used = false;
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Adept A",
        "Sentinel T",
        "test-sword",
        &AttackOptions::default(),
        &mut ScriptedRng::new(&[15, 1]),
        &mut log,
    )
    .unwrap();
    assert!(log.iter().any(|line| line.contains("HIT")), "{log:?}");
}

#[test]
fn ignore_cover_allows_targeting_total_cover() {
    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "vault")]);
    let options = UseOptions {
        targets: vec!["Sentinel T".to_string()],
        ..UseOptions::default()
    };
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Adept A",
        "ignore-cover-save",
        &options,
        &mut ScriptedRng::new(&[12]),
        &mut log,
    )
    .unwrap();
    assert!(log.iter().any(|line| line.contains("DEX save")), "{log:?}");
}

#[test]
fn darkness_imposes_disadvantage_unless_the_attacker_has_darkvision() {
    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "dark-room")]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Adept A",
        "Sentinel T",
        "test-bow",
        &AttackOptions::default(),
        &mut ScriptedRng::new(&[15, 1]),
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter().any(|line| line.contains("dis: darkness")),
        "{log:?}"
    );

    let mut state = encounter_state(
        "zone-empty",
        &["dusk-scout"],
        &[("sentinel-t", "dark-room")],
    );
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Dusk Scout",
        "Sentinel T",
        "test-bow",
        &AttackOptions::default(),
        &mut ScriptedRng::new(&[15, 1]),
        &mut log,
    )
    .unwrap();
    assert!(
        !log.iter().any(|line| line.contains("dis: darkness")),
        "{log:?}"
    );
}

#[test]
fn climbing_up_rolls_and_down_needs_no_check() {
    let mut state = encounter_state("zone-empty", &["adept-a"], &[("dormant-d", "high-ledge")]);
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Zone("high-ledge".to_string()),
        false,
        &mut ScriptedRng::new(&[12, 10]),
        &mut log,
    )
    .unwrap();
    assert_eq!(
        state.combatants[index(&state, "Adept A")].zone,
        "high-ledge"
    );
    assert!(
        log.iter()
            .any(|line| line.contains("athletics check") && line.contains("PASS")),
        "{log:?}"
    );
    assert!(!state.combatants[index(&state, "Dormant D")].dormant);
    assert!(log.iter().any(|line| line.contains("activates")), "{log:?}");

    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Zone("alpha".to_string()),
        true,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert_eq!(state.combatants[index(&state, "Adept A")].zone, "alpha");
    assert!(
        !log.iter().any(|line| line.contains("athletics check")),
        "climbing down must not roll: {log:?}"
    );

    let mut state = encounter_state("zone-empty", &["adept-a"], &[("dormant-d", "high-ledge")]);
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Zone("high-ledge".to_string()),
        false,
        &mut ScriptedRng::new(&[5]),
        &mut log,
    )
    .unwrap();
    assert_eq!(state.combatants[index(&state, "Adept A")].zone, "alpha");
    assert!(log.iter().any(|line| line.contains("FAIL")), "{log:?}");
    assert!(
        log.iter().any(|line| line.contains("fails the climb")),
        "{log:?}"
    );
}

#[test]
fn locked_doors_stop_movement() {
    let mut state = encounter_state("zone-empty", &["adept-a"], &[]);
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Zone("locked-room".to_string()),
        false,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert_eq!(state.combatants[index(&state, "Adept A")].zone, "beta");
    assert!(
        log.iter().any(|line| line.contains("locked door")),
        "{log:?}"
    );
}

#[test]
fn leaving_a_zone_provokes_an_opportunity_attack() {
    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "alpha")]);
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Zone("beta".to_string()),
        false,
        &mut ScriptedRng::new(&[15, 3]),
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter()
            .any(|line| line.contains("makes an opportunity attack")),
        "{log:?}"
    );
    assert_eq!(hp(&state, "Adept A"), 15);
    assert_eq!(
        state.combatants[index(&state, "Sentinel T")].reaction_round,
        Some(state.round)
    );

    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "alpha")]);
    engine::add_condition(
        &mut state,
        "Adept A",
        "disengaged-test",
        &AddConditionOptions::default(),
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Zone("beta".to_string()),
        false,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(
        !log.iter().any(|line| line.contains("opportunity attack")),
        "{log:?}"
    );
    assert_eq!(hp(&state, "Adept A"), 20);

    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "alpha")]);
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Zone("beta".to_string()),
        true,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(
        !log.iter().any(|line| line.contains("opportunity attack")),
        "{log:?}"
    );

    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "alpha")]);
    engine::add_condition(
        &mut state,
        "Adept A",
        "no-oa-against-test",
        &AddConditionOptions::default(),
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap();
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Zone("beta".to_string()),
        false,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(
        !log.iter().any(|line| line.contains("opportunity attack")),
        "{log:?}"
    );
}

#[test]
fn enter_triggers_respect_once_and_side_filters() {
    let mut state = encounter_state("zone-empty", &["adept-a"], &[]);
    let mut log = Vec::new();
    for zone in ["beta", "alpha", "beta"] {
        engine::move_to(
            &mut state,
            "Adept A",
            &MoveTarget::Zone(zone.to_string()),
            true,
            &mut ScriptedRng::new(&[]),
            &mut log,
        )
        .unwrap();
    }
    assert_eq!(
        log.iter()
            .filter(|line| line.contains("beta entered"))
            .count(),
        1,
        "once triggers fire only once: {log:?}"
    );
    assert_eq!(
        log.iter()
            .filter(|line| line.contains("trap fired"))
            .count(),
        2,
        "enabled non-once triggers fire every entry: {log:?}"
    );

    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "beta")]);
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Sentinel T",
        &MoveTarget::Zone("delta".to_string()),
        true,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(
        !log.iter().any(|line| line.contains("party delta")),
        "enemy entry must not fire a party-only trigger: {log:?}"
    );
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Zone("delta".to_string()),
        true,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter().any(|line| line.contains("party delta")),
        "party entry must fire it: {log:?}"
    );
}

#[test]
fn zone_occupant_triggers_affect_everyone_in_the_zone() {
    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "gamma")]);
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Zone("gamma".to_string()),
        true,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(state.combatants[index(&state, "Adept A")].has_condition(&state.content, "dazed"));
    assert!(state.combatants[index(&state, "Sentinel T")].has_condition(&state.content, "dazed"));
}

#[test]
fn toggle_trigger_disables_an_enter_trigger() {
    let mut state = encounter_state("zone-empty", &["adept-a"], &[]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Adept A",
        "toggle-trap",
        &UseOptions::default(),
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter().any(|line| line.contains("now disabled")),
        "{log:?}"
    );
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Zone("beta".to_string()),
        true,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(!log.iter().any(|line| *line == "trap fired"), "{log:?}");
}

#[test]
fn forced_movement_fires_enter_triggers_without_opportunity_attacks() {
    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "beta")]);
    let options = UseOptions {
        targets: vec!["Sentinel T".to_string()],
        ..UseOptions::default()
    };
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Adept A",
        "shove-test",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter().any(|line| line.contains("forced entered")),
        "{log:?}"
    );
    assert!(
        !log.iter().any(|line| line.contains("opportunity attack")),
        "{log:?}"
    );
    assert_ne!(state.combatants[index(&state, "Sentinel T")].zone, "beta");
}

#[test]
fn area_targeting_hits_every_zone_in_radius() {
    let mut state = encounter_state("zone-empty", &["adept-a"], &[("sentinel-t", "beta")]);
    let options = UseOptions {
        targets: vec!["beta".to_string()],
        ..UseOptions::default()
    };
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Adept A",
        "zone-burst",
        &options,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(state.combatants[index(&state, "Sentinel T")].has_condition(&state.content, "dazed"));
    assert!(state.combatants[index(&state, "Adept A")].has_condition(&state.content, "dazed"));
}

#[test]
fn interact_runs_direct_effects_and_option_checks() {
    let mut state = encounter_state("zone-empty", &["adept-a"], &[]);
    let mut log = Vec::new();
    engine::interact(
        &mut state,
        "Adept A",
        "lever",
        None,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter().any(|line| line.contains("lever moves")),
        "{log:?}"
    );

    let mut log = Vec::new();
    engine::interact(
        &mut state,
        "Adept A",
        "console",
        Some(1),
        &mut ScriptedRng::new(&[15]),
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter()
            .any(|line| line.contains("arcana check") && line.contains("PASS")),
        "{log:?}"
    );
    assert!(
        log.iter().any(|line| line.contains("glyphs glow")),
        "{log:?}"
    );

    let mut log = Vec::new();
    engine::interact(
        &mut state,
        "Adept A",
        "console",
        Some(2),
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter().any(|line| line.contains("bell rings")),
        "{log:?}"
    );

    let error = engine::interact(
        &mut state,
        "Adept A",
        "console",
        None,
        &mut ScriptedRng::new(&[]),
        &mut Vec::new(),
    )
    .unwrap_err();
    assert!(
        format!("{error:#}").contains("requires --option"),
        "{error:#}"
    );

    let mut log = Vec::new();
    engine::interact(
        &mut state,
        "Adept A",
        "sigil",
        None,
        &mut ScriptedRng::new(&[2]),
        &mut log,
    )
    .unwrap();
    assert!(log.iter().any(|line| line.contains("rejects")), "{log:?}");
}

#[test]
fn grid_distance_and_line_of_sight_cover() {
    let state = encounter_state("grid-pos-fight", &["adept-a"], &[]);
    let space = state.space().expect("grid space");
    assert_eq!(
        space.distance(&Position::cell(1, 1), &Position::cell(3, 3)),
        Some(10),
        "diagonals are one 5-ft step"
    );

    let mut state2 = encounter_state("grid-fight", &["adept-a"], &[]);
    let adept = index(&state2, "Adept A");
    let sentinel = index(&state2, "Sentinel T 1");
    state2.combatants[adept].set_cell(1, 1, "open");
    state2.combatants[sentinel].set_cell(5, 1, "tables");
    let space = state2.space().unwrap();
    assert_eq!(
        space.cover(&Position::cell(1, 1), &Position::cell(5, 1)),
        Cover::Half
    );
    let mut log = Vec::new();
    engine::attack(
        &mut state2,
        "Adept A",
        "Sentinel T 1",
        "test-bow",
        &AttackOptions::default(),
        &mut ScriptedRng::new(&[15, 1]),
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter().any(|line| line.contains("AC 13+2(half cover)")),
        "{log:?}"
    );

    let mut state3 = encounter_state("grid-fight", &["adept-a"], &[]);
    let adept3 = index(&state3, "Adept A");
    let sentinel3 = index(&state3, "Sentinel T 1");
    state3.combatants[adept3].set_cell(1, 2, "open");
    state3.combatants[sentinel3].set_cell(5, 2, "open");
    let mut log = Vec::new();
    let error = engine::attack(
        &mut state3,
        "Adept A",
        "Sentinel T 1",
        "test-bow",
        &AttackOptions::default(),
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("total cover"), "{error:#}");

    let mut state4 = encounter_state("grid-fight", &["adept-a"], &[]);
    let adept4 = index(&state4, "Adept A");
    let sentinel4 = index(&state4, "Sentinel T 1");
    state4.combatants[adept4].set_cell(1, 4, "statue");
    state4.combatants[sentinel4].set_cell(7, 4, "open");
    let space = state4.space().unwrap();
    assert_eq!(
        space.cover(&Position::cell(1, 4), &Position::cell(7, 4)),
        Cover::ThreeQuarters
    );
    assert_eq!(
        space.cover(&Position::cell(2, 1), &Position::cell(3, 1)),
        Cover::None,
        "an adjacent target does not get its own cell's cover"
    );
}

#[test]
fn grid_elevation_adds_to_attack_distance_but_not_travel() {
    let registry = registry();
    let scene = registry.scenes.get("grid-elevation").expect("scene");
    let space = combat_sim::space::GridSpace::new(scene).expect("grid");
    let flat = Position::cell(1, 1);
    let raised = Position::cell(2, 1);
    assert_eq!(space.distance(&flat, &raised), Some(15));
    assert_eq!(space.travel_distance(&flat, &raised), Some(5));
    assert!(!space.can_reach(&flat, &raised, 10));
    assert!(space.can_reach(&flat, &raised, 15));
    assert_eq!(
        space.distance(&flat, &Position::cell(3, 1)),
        Some(20),
        "two steps plus the height difference"
    );
}

#[test]
fn grid_movement_routes_around_walls_difficult_cells_and_hostiles() {
    let mut state = encounter_state("grid-fight", &["adept-a"], &[]);
    let adept = index(&state, "Adept A");
    state.combatants[adept].set_cell(1, 2, "open");
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Cell(3, 2),
        true,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert_eq!(state.combatants[adept].cell(), Some([3, 2]));
    assert!(
        log.iter().all(|line| !line.contains("(2,2)")),
        "the wall cell is never entered: {log:?}"
    );
    assert!(state.combatants[adept].speed_left < 30);

    let mut state = encounter_state("grid-fight", &["adept-a"], &[]);
    let adept = index(&state, "Adept A");
    state.combatants[adept].set_cell(2, 3, "open");
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Cell(3, 3),
        true,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert_eq!(state.combatants[adept].speed_left, 20);

    let mut state = encounter_state("grid-fight", &["adept-a"], &[]);
    let adept = index(&state, "Adept A");
    state.combatants[adept].set_cell(1, 3, "open");
    let sentinel1 = index(&state, "Sentinel T 1");
    let sentinel2 = index(&state, "Sentinel T 2");
    state.combatants[sentinel1].set_cell(2, 3, "open");
    state.combatants[sentinel2].set_cell(6, 1, "tables");
    let space = state.space().unwrap();
    let route = space
        .move_route(
            &Position::cell(1, 3),
            &Position::cell(3, 3),
            &[Position::cell(2, 3)],
        )
        .unwrap();
    assert!(route
        .iter()
        .all(|step| step.position != Position::cell(2, 3)));
    assert!(route.iter().map(|step| step.cost).sum::<i32>() > 10);
}

#[test]
fn grid_encounters_place_by_zone_and_explicit_position() {
    let state = encounter_state("grid-fight", &["adept-a"], &[]);
    assert_eq!(
        state.combatants[index(&state, "Sentinel T 1")].cell(),
        Some([5, 1])
    );
    assert_eq!(
        state.combatants[index(&state, "Sentinel T 2")].cell(),
        Some([6, 1])
    );
    assert_eq!(
        state.combatants[index(&state, "Adept A")].cell(),
        Some([6, 3])
    );
    assert_eq!(state.combatants[index(&state, "Adept A")].zone, "door");

    let state = encounter_state("grid-pos-fight", &["adept-a"], &[]);
    assert_eq!(
        state.combatants[index(&state, "Sentinel T")].cell(),
        Some([2, 1])
    );
}

#[test]
fn grid_zone_placement_falls_back_to_the_nearest_free_cell() {
    let options = NewEncounter {
        encounter: "grid-fight".to_string(),
        party: vec!["adept-a".to_string()],
        party_zone: None,
        adds: vec![AddSpec {
            creature: "sentinel-t".to_string(),
            count: 1,
            zone: Some("tables".to_string()),
        }],
        in_lair: false,
    };
    let state = EncounterState::from_encounter(registry(), &options).unwrap();
    let cells: Vec<[i32; 2]> = state
        .combatants
        .iter()
        .filter(|combatant| combatant.creature.id == "sentinel-t")
        .filter_map(|combatant| combatant.cell())
        .collect();
    assert_eq!(cells.len(), 3);
    let unique: std::collections::BTreeSet<[i32; 2]> = cells.iter().copied().collect();
    assert_eq!(unique.len(), 3, "third member falls back to a free cell");
    assert!(
        state
            .log
            .iter()
            .any(|line| line.contains("has no free cell")),
        "{:?}",
        state.log
    );
}

#[test]
fn grid_zone_and_exact_destinations_work() {
    let mut state = encounter_state("grid-fight", &["adept-a"], &[]);
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Zone("statue".to_string()),
        true,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    let adept = index(&state, "Adept A");
    assert_eq!(state.combatants[adept].cell(), Some([1, 4]));
    assert_eq!(state.combatants[adept].zone, "statue");

    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Cell(2, 4),
        true,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert_eq!(state.combatants[adept].cell(), Some([2, 4]));
    assert_eq!(state.combatants[adept].zone, "open");
}

#[test]
fn grid_scene_text_reports_coordinates_and_zone_cells() {
    let state = encounter_state("grid-fight", &["adept-a"], &[]);
    let text = engine::scene_text(&state).join("\n");
    assert!(text.contains("Grid 5 ft per cell"), "{text}");
    assert!(text.contains("grid zone tables: (5,1) (6,1)"), "{text}");
    assert!(
        text.contains("Adept A party 20 HP at (6,3) [door]"),
        "{text}"
    );
}

#[test]
fn grid_state_round_trip_keeps_positions() {
    let mut state = encounter_state("grid-fight", &["adept-a"], &[]);
    let mut log = Vec::new();
    engine::move_to(
        &mut state,
        "Adept A",
        &MoveTarget::Cell(3, 2),
        true,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    let root = unique_temp_dir("grid-roundtrip");
    let path = root.join("grid.state.json");
    state.save(&path).unwrap();
    let loaded = EncounterState::load(&path).unwrap();
    assert_eq!(loaded, state);
    assert_eq!(
        loaded.combatants[index(&loaded, "Adept A")].cell(),
        Some([3, 2])
    );
    let _ = std::fs::remove_dir_all(&root);
}

fn unique_temp_dir(label: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before the Unix epoch")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "combat-sim-engine-{label}-{}-{nanos}-{count}",
        std::process::id()
    ))
}

fn give_hit_dice(state: &mut EncounterState, name: &str, die: u32, count: i32) {
    use combat_sim::content::schema::{Recharge, ResourceDef};
    let i = index(state, name);
    let mut creature = (*state.combatants[i].creature).clone();
    creature
        .resources
        .get_or_insert_with(Default::default)
        .insert(
            "hit-dice".into(),
            ResourceDef {
                max: count,
                recharge: Recharge::Long,
                short_rest_regain: None,
                notes: None,
                die: Some(die),
            },
        );
    state.combatants[i].creature = std::sync::Arc::new(creature);
    state.combatants[i].resources.insert(
        "hit-dice".into(),
        combat_sim::state::ResourceState {
            current: count,
            max: count,
            recharge: Recharge::Long,
            short_rest_regain: None,
        },
    );
}

#[test]
fn rests_spend_and_regain_hit_dice_by_edition() {
    let mut state = encounter_state("multi-side", &["striker-a"], &[]);
    let name = state.combatants[0].name.clone();
    give_hit_dice(&mut state, &name, 8, 4);
    let i = index(&state, &name);
    state.combatants[i].hp = 1;
    let con = state.combatants[i].ability_modifier(AbilityName::Con);
    let mut rng = ScriptedRng::new(&[5, 3]);
    engine::rest(
        &mut state,
        RestKind::Short,
        Some(&name),
        Some(2),
        &mut rng,
        &mut Vec::new(),
    )
    .unwrap();
    let expected = (1 + (5 + con).max(0) + (3 + con).max(0)).min(state.combatants[i].max_hp);
    assert_eq!(state.combatants[i].hp, expected);
    assert_eq!(state.combatants[i].resources["hit-dice"].current, 2);
    assert!(engine::rest(
        &mut state,
        RestKind::Short,
        Some(&name),
        Some(3),
        &mut rng,
        &mut Vec::new()
    )
    .is_err());
    state.combatants[i]
        .resources
        .get_mut("hit-dice")
        .unwrap()
        .current = 0;
    for (edition, expected) in [("2014", 2), ("2024", 4)] {
        let mut state = state.clone();
        std::sync::Arc::make_mut(&mut state.content).ruleset = edition.into();
        engine::rest(
            &mut state,
            RestKind::Long,
            Some(&name),
            None,
            &mut rng,
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(state.combatants[i].resources["hit-dice"].current, expected);
    }
}

#[test]
fn rest_all_skips_enemies_and_the_dead() {
    let mut state = encounter_state("multi-side", &["striker-a", "caster-c"], &[]);
    let party: Vec<usize> = (0..state.combatants.len())
        .filter(|&i| state.combatants[i].side.as_str() == "party")
        .collect();
    let enemy = (0..state.combatants.len())
        .find(|&i| state.combatants[i].side.as_str() != "party")
        .expect("fixture has a non-party combatant");
    assert!(party.len() >= 2);
    let (alive, dead) = (party[0], party[1]);
    for i in 0..state.combatants.len() {
        state.combatants[i].hp = 1;
    }
    state.combatants[dead].hp = 0;
    state.combatants[dead].dead = true;
    let mut rng = ScriptedRng::new(&[]);
    engine::rest(
        &mut state,
        RestKind::Long,
        Some("all"),
        None,
        &mut rng,
        &mut Vec::new(),
    )
    .unwrap();
    assert_eq!(state.combatants[alive].hp, state.combatants[alive].max_hp);
    assert_eq!(state.combatants[dead].hp, 0);
    assert!(state.combatants[dead].is_dead());
    assert_eq!(state.combatants[enemy].hp, 1);
}

#[test]
fn long_rest_ends_concentration() {
    let mut state = encounter_state("multi-side", &["striker-a"], &[]);
    let name = state.combatants[0].name.clone();
    state.concentration.insert(
        name.clone(),
        combat_sim::state::ConcentrationState {
            ability: None,
            round: 1,
            cast_level: None,
            immune_targets: Vec::new(),
        },
    );
    let mut rng = ScriptedRng::new(&[]);
    engine::rest(
        &mut state,
        RestKind::Long,
        Some(&name),
        None,
        &mut rng,
        &mut Vec::new(),
    )
    .unwrap();
    assert!(!state.concentration.contains_key(&name));
}

#[test]
fn great_weapon_fighting_rerolls_ones_and_twos_once() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    // to-hit 15; damage dice 1 -> 5, 2 -> 1 (kept even though it is low), 6 stays.
    let mut rng = ScriptedRng::new(&[15, 1, 5, 2, 1]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Striker A",
        "Brute A",
        "gwf-blade",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(hp(&state, "Brute A"), 40 - (5 + 1 + 2));
    assert!(
        log.iter().any(|line| line.contains("2d6(1→5,2→1)+2=8")),
        "{log:?}"
    );
}

#[test]
fn reroll_dice_expr_doubles_on_crit() {
    let expr: combat_sim::dice::DiceExpr = "1d12+3".parse().unwrap();
    let mut rng = ScriptedRng::new(&[2, 9, 7]);
    let r = expr.roll_rerolling(2, true, &mut rng);
    assert_eq!(r.total, 9 + 7 + 3);
    assert_eq!(r.dice, vec![9, 7]);
}

#[test]
fn great_weapon_fighting_2024_treats_low_dice_as_three() {
    let mut state = encounter_state("test-fight", &["striker-a"], &[]);
    let mut rng = ScriptedRng::new(&[15, 1, 6]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Striker A",
        "Brute A",
        "gwf-2024",
        &AttackOptions::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(hp(&state, "Brute A"), 40 - (3 + 6 + 2));
    assert!(log.iter().any(|l| l.contains("2d6(1→3,6)+2=11")), "{log:?}");
}
