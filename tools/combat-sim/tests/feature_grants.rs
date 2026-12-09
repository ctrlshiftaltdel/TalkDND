//! Proof that the committed class Extra Attack data works in the engine.
//!
//! Both editions' `features.yaml` declare the passive abilities
//! `extra-attack` / `two-extra-attacks` / `three-extra-attacks` with
//! `extra_attacks: 1 / 2 / 3`. The synthetic creatures in
//! `tests/fixtures/extra-attack` reference them by id; the engine must take
//! the maximum across passive features, so two refs to the same ability (two
//! classes) still yield one Extra Attack.

use std::path::PathBuf;
use std::sync::Arc;

use combat_sim::content::ContentSources;
use combat_sim::dice::DiceRng;
use combat_sim::engine::{self, AttackOptions};
use combat_sim::state::{EncounterState, NewEncounter};

const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/extra-attack")
}

/// Always hits AC 10 (d20 -> 15) and deals minimum damage, so the number of
/// attack log lines depends only on the Extra Attack budget.
struct HitRng;

impl DiceRng for HitRng {
    fn roll_die(&mut self, sides: u32) -> u32 {
        if sides == 20 {
            15
        } else {
            1
        }
    }
}

fn attack_count(manifest: &str, creature: &str, name: &str) -> usize {
    let content = Arc::new(
        ContentSources {
            campaign: Some(manifest.into()),
            libraries: vec![fixture()],
            ..ContentSources::default()
        }
        .load()
        .expect("real ruleset plus the extra-attack fixture should load"),
    );
    let mut state = EncounterState::from_encounter_shared(
        content,
        &NewEncounter {
            encounter: "grant-duel".to_string(),
            party: vec![creature.to_string()],
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("the grant duel should build");
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        name,
        "Dummy",
        "longsword",
        &AttackOptions::default(),
        &mut HitRng,
        &mut log,
    )
    .expect("the Attack action should resolve");
    log.iter()
        .filter(|line| line.contains("attacks Dummy with Long Sword"))
        .count()
}

#[test]
fn extra_attack_data_yields_two_three_and_four_attacks_in_both_editions() {
    for (edition, manifest) in [("2014", RULES_2014), ("2024", RULES_2024)] {
        assert_eq!(
            attack_count(manifest, "grant-fighter", "Grant Fighter"),
            2,
            "{edition}: extra-attack grants two attacks"
        );
        assert_eq!(
            attack_count(manifest, "grant-fighter-twice", "Grant Fighter Twice"),
            2,
            "{edition}: the same passive ability referenced twice does not stack"
        );
        assert_eq!(
            attack_count(manifest, "grant-fighter-eleven", "Grant Fighter Eleven"),
            3,
            "{edition}: two-extra-attacks together with extra-attack takes the maximum"
        );
        assert_eq!(
            attack_count(manifest, "grant-fighter-twenty", "Grant Fighter Twenty"),
            4,
            "{edition}: three-extra-attacks together with lower refs takes the maximum"
        );
    }
}
