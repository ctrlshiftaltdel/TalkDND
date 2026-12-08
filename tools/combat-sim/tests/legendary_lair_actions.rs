//! Phase C / PR-C2 integration & contract tests for Legendary Actions & Lair Actions.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::ai::Ai;
use combat_sim::content::check::check;
use combat_sim::content::schema::{
    Activation, Creature, LairActionsSpec, LegendaryActionsSpec, Recharge, Scene,
};
use combat_sim::content::ContentSources;
use combat_sim::dice::{seeded_rng, DiceRng};
use combat_sim::engine::{self, AddConditionOptions, UseOptions};
use combat_sim::service::{self, Context, StatusRequest};
use combat_sim::sim;
use combat_sim::state::{
    EncounterState, NewEncounter, LEGENDARY_ACTIONS_RESOURCE, LEGENDARY_RESISTANCE_RESOURCE,
    STATE_SCHEMA_VERSION,
};
use serde_json::Value;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let n = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("combat-sim-c2-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn write(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.dir.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(&path, text).expect("write fixture file");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

struct FixedRng {
    rolls: VecDeque<u32>,
}

impl FixedRng {
    fn new(rolls: &[u32]) -> Self {
        Self {
            rolls: rolls.iter().copied().collect(),
        }
    }
}

impl DiceRng for FixedRng {
    fn roll_die(&mut self, sides: u32) -> u32 {
        self.rolls.pop_front().unwrap_or(1).clamp(1, sides.max(1))
    }
}

const C2_CONTENT_YAML: &str = r#"
rules:
  dying_conditions: [unconscious]
  dead_monster_condition: dead

conditions:
  - id: stunned
    name: Stunned
    flags: [incapacitated]
  - id: unconscious
    name: Unconscious
    flags: [incapacitated]
  - id: dead
    name: Dead
  - id: warding-ac
    name: Warding AC
    modifiers:
      - applies: ac
        effect: bonus
        value: 5
  - id: scorched
    name: Scorched

abilities:
  - id: warding
    name: Warding
    activation: reaction
    cost: { resource: ward, amount: 1 }
    target: { type: self }
    triggers:
      - on: on_hit_taken
        reaction: true
        when: { would_miss_with_ac_bonus: 5 }
        effects:
          - apply_condition:
              condition: warding-ac
              to: self
              duration: { until: start_of_source_next_turn }
          - note: "Warding raises AC by 5"

  - id: tail-strike
    name: Tail Strike
    activation: legendary
    cost: { resource: legendary_actions, amount: 1 }
    range: 60
    target: { type: creature, count: 1 }
    effects:
      - attack:
          kind: melee
          to_hit: 3
          damage: [{ dice: "6", type: bludgeoning }]

  - id: wing-buffet
    name: Wing Buffet
    activation: legendary
    cost: { resource: legendary_actions, amount: 2 }
    range: 60
    target: { type: creature, count: 1 }
    effects:
      - save:
          ability: dex
          dc: 18
          half: true
          on_fail:
            - damage: { dice: "14", type: bludgeoning }
          on_success:
            - note: "Braces against the wing buffet"

  - id: cataclysm-roar
    name: Cataclysm Roar
    activation: legendary
    cost: { resource: legendary_actions, amount: 3 }
    range: 60
    target: { type: creature, count: 1 }
    effects:
      - damage: { dice: "18", type: thunder }

  - id: magma-eruption
    name: Magma Eruption
    activation: lair
    target: { type: zone }
    effects:
      - save:
          ability: dex
          dc: 15
          on_fail:
            - damage: { dice: "10", type: fire }
            - apply_condition: { condition: scorched, to: target }
          on_success:
            - note: "Evades the magma"

  - id: tremor-pulse
    name: Tremor Pulse
    activation: lair
    target: { type: creature, count: 1 }
    effects:
      - save:
          ability: con
          dc: 15
          on_fail:
            - damage: { dice: "8", type: bludgeoning }
          on_success:
            - note: "Keeps footing"

  - id: encounter-geyser
    name: Encounter Geyser
    activation: lair
    target: { type: creature, count: 1 }
    effects:
      - damage: { dice: "7", type: fire }

creatures:
  - id: warden-pc
    name: Warden PC
    kind: pc
    side: party
    ac: 14
    hp: 60
    abilities: { str: 14, dex: 12, con: 14, int: 14, wis: 12, cha: 10 }
    resources:
      ward: { max: 2, recharge: long }
    features:
      - { ref: warding }
    attacks:
      - id: blade
        name: Blade
        kind: melee
        to_hit: 6
        reach: 5
        damage: [{ dice: "6", type: slashing }]

  - id: ally-pc
    name: Ally PC
    kind: pc
    side: party
    ac: 14
    hp: 50
    abilities: { str: 12, dex: 14, con: 12, int: 10, wis: 12, cha: 10 }
    attacks:
      - id: spear
        name: Spear
        kind: melee
        to_hit: 5
        reach: 5
        damage: [{ dice: "5", type: piercing }]

  - id: boss-2014
    name: Wyrm 2014
    kind: monster
    side: enemy
    size: huge
    creature_type: dragon
    ac: 18
    hp: 200
    abilities: { str: 20, dex: 10, con: 18, int: 14, wis: 12, cha: 16 }
    legendary_resistance:
      max: 3
      lair_bonus: 0
    legendary_actions:
      max: 3
      lair_bonus: 0
    actions:
      - { ref: tail-strike }
      - { ref: wing-buffet }
      - { ref: cataclysm-roar }
    attacks:
      - id: claw
        name: Claw
        kind: melee
        to_hit: 8
        reach: 10
        damage: [{ dice: "8", type: slashing }]

  - id: boss-2024
    name: Wyrm 2024
    kind: monster
    side: enemy
    size: huge
    creature_type: dragon
    ac: 19
    hp: 220
    abilities: { str: 20, dex: 10, con: 18, int: 14, wis: 12, cha: 16 }
    resources:
      breath: { max: 1, recharge: short }
    legendary_resistance:
      max: 3
      lair_bonus: 1
    legendary_actions:
      max: 3
      lair_bonus: 1
    actions:
      - { ref: tail-strike }
      - { ref: wing-buffet }
    attacks:
      - id: claw
        name: Claw
        kind: melee
        to_hit: 8
        reach: 10
        damage: [{ dice: "8", type: slashing }]

  - id: boss-2024-child
    name: Wyrm Heir
    base: boss-2024
    hp: 190

scenes:
  - id: volcanic-lair
    name: Volcanic Lair
    mode: zones
    zones:
      - id: center
        name: Center
    lair_actions:
      initiative_count: 20
      owner: boss-2014
      no_consecutive_repeat: true
      actions:
        - { ref: magma-eruption }
        - { ref: tremor-pulse }

  - id: plain-arena
    name: Plain Arena
    mode: zones
    zones:
      - id: center
        name: Center

encounters:
  - id: lair-fight-2014
    name: Lair Fight 2014
    scene: volcanic-lair
    party_zone: center
    members:
      - creature: boss-2014
        zone: center

  - id: lair-fight-2024
    name: Lair Fight 2024
    scene: plain-arena
    party_zone: center
    members:
      - creature: boss-2024
        zone: center
    lair_actions:
      initiative_count: 20
      owner: Wyrm 2024
      no_consecutive_repeat: true
      actions:
        - { ref: magma-eruption }
        - { ref: tremor-pulse }

  - id: override-lair
    name: Override Lair
    scene: volcanic-lair
    party_zone: center
    members:
      - creature: boss-2014
        zone: center
    lair_actions:
      initiative_count: 20
      owner: boss-2014
      no_consecutive_repeat: false
      actions:
        - { ref: encounter-geyser }
"#;

fn write_campaign(scratch: &Scratch) -> (PathBuf, ContentSources) {
    scratch.write("content/c2.yaml", C2_CONTENT_YAML);
    let manifest = scratch.write(
        "campaign.yaml",
        "name: c2-test\nlibrary:\n  - content\nparty:\n  - warden-pc\n  - ally-pc\n",
    );
    let sources = ContentSources {
        campaign: Some(manifest.clone()),
        ..ContentSources::default()
    };
    (manifest, sources)
}

fn build_state(
    sources: &ContentSources,
    encounter: &str,
    party: &[&str],
    in_lair: bool,
) -> EncounterState {
    let registry = sources.load().expect("load C2 fixture");
    EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: encounter.to_string(),
            party: party.iter().map(|s| s.to_string()).collect(),
            party_zone: None,
            adds: Vec::new(),
            in_lair,
        },
    )
    .expect("build C2 encounter")
}

fn run_cli(state: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_combat-sim"))
        .arg("--state")
        .arg(state)
        .args(args)
        .output()
        .expect("run combat-sim")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_ok(output: &Output, label: &str) {
    assert!(
        output.status.success(),
        "{label} failed:\nstdout:\n{}\nstderr:\n{}",
        stdout(output),
        stderr(output)
    );
}

#[test]
fn schema_validation_inheritance_and_state_backward_compat() {
    // 1. Activation variants serialize/deserialize cleanly.
    let leg: Activation = serde_json::from_str("\"legendary\"").unwrap();
    let lair: Activation = serde_json::from_str("\"lair\"").unwrap();
    assert_eq!(leg, Activation::Legendary);
    assert_eq!(lair, Activation::Lair);
    assert_eq!(serde_json::to_string(&leg).unwrap(), "\"legendary\"");
    assert_eq!(serde_json::to_string(&lair).unwrap(), "\"lair\"");

    // 2. Creature defaults & deny_unknown_fields on LegendaryActionsSpec.
    let c: Creature = serde_norway::from_str("id: dragon\nlegendary_actions:\n  max: 3\n")
        .expect("default lair_bonus=0");
    assert_eq!(
        c.legendary_actions,
        Some(LegendaryActionsSpec {
            max: 3,
            lair_bonus: 0,
        })
    );
    let plain: Creature = serde_norway::from_str("id: plain\n").unwrap();
    let plain_json = serde_json::to_value(&plain).unwrap();
    assert!(plain_json.get("legendary_actions").is_none());

    assert!(serde_norway::from_str::<Creature>(
        "id: bad\nlegendary_actions:\n  max: 3\n  extra: 1\n"
    )
    .is_err());

    // 3. LairActionsSpec defaults on Scene (initiative_count=20, no_consecutive_repeat=true).
    let scene: Scene = serde_norway::from_str("id: s1\nlair_actions:\n  actions: []\n")
        .expect("scene lair_actions defaults");
    assert_eq!(
        scene.lair_actions,
        Some(LairActionsSpec {
            initiative_count: 20,
            owner: None,
            no_consecutive_repeat: true,
            actions: Vec::new(),
        })
    );
    let plain_scene: Scene = serde_norway::from_str("id: s0\n").unwrap();
    assert!(serde_json::to_value(&plain_scene)
        .unwrap()
        .get("lair_actions")
        .is_none());

    // 4. Valid fixture checks with 0 errors and base: inheritance works.
    let scratch = Scratch::new("schema");
    let (_, sources) = write_campaign(&scratch);
    let registry = sources.load().expect("load C2");
    let report = check(&registry);
    assert_eq!(report.error_count(), 0, "errors: {:?}", report.issues);
    let child = registry.resolve_creature("boss-2024-child").unwrap();
    assert_eq!(
        child.legendary_actions,
        Some(LegendaryActionsSpec {
            max: 3,
            lair_bonus: 1,
        })
    );

    // 5. Validation catches max==0, conflicting manual resource, and bad legendary ability cost.
    let bad_scratch = Scratch::new("bad-check");
    bad_scratch.write(
        "content/bad.yaml",
        r#"
abilities:
  - id: bad-leg-no-cost
    activation: legendary
    effects: [{ note: "oops" }]
  - id: bad-leg-wrong-res
    activation: legendary
    cost: { resource: breath, amount: 1 }
    effects: [{ note: "oops" }]
creatures:
  - id: zero-la
    hp: 10
    legendary_actions: { max: 0 }
  - id: conflict-la
    hp: 10
    resources:
      legendary_actions: { max: 3, recharge: turn }
    legendary_actions: { max: 3 }
"#,
    );
    let bad_sources = ContentSources {
        libraries: vec![bad_scratch.dir.join("content")],
        ..ContentSources::default()
    };
    let bad_reg = bad_sources.load().expect("loads for check");
    let bad_report = check(&bad_reg);
    let msgs: Vec<&str> = bad_report
        .issues
        .iter()
        .map(|i| i.message.as_str())
        .collect();
    assert!(
        msgs.iter().any(|m| m.contains("legendary_actions.max")),
        "missing max==0 error: {msgs:?}"
    );
    assert!(
        msgs.iter()
            .any(|m| m.contains("manual `legendary_actions`")),
        "missing conflict error: {msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| m.contains("bad-leg-no-cost")),
        "missing no-cost error: {msgs:?}"
    );
    assert!(
        msgs.iter().any(|m| m.contains("bad-leg-wrong-res")),
        "missing wrong-resource error: {msgs:?}"
    );

    // 6. Legacy state.json backward compatibility (STATE_SCHEMA_VERSION = 1).
    let state = build_state(&sources, "lair-fight-2014", &["warden-pc"], false);
    assert_eq!(state.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(STATE_SCHEMA_VERSION, 1);
    let mut json = serde_json::to_value(&state).unwrap();
    assert!(json.get("turn_token").is_none());
    // Strip all C2 fields to emulate a v1.10.0 state.json.
    json.as_object_mut().unwrap().remove("lair");
    if let Some(scene_val) = json.get_mut("scene").and_then(Value::as_object_mut) {
        scene_val.remove("lair_actions");
    }
    for c in json["combatants"].as_array_mut().unwrap() {
        c.as_object_mut()
            .unwrap()
            .remove("legendary_after_turn_token");
        if let Some(cr) = c.get_mut("creature").and_then(Value::as_object_mut) {
            cr.remove("legendary_actions");
        }
    }
    let legacy_path = scratch.dir.join("legacy.state.json");
    fs::write(&legacy_path, serde_json::to_string_pretty(&json).unwrap()).unwrap();
    let loaded = EncounterState::load(&legacy_path).expect("legacy state loads cleanly");
    assert_eq!(loaded.schema_version, 1);
    assert_eq!(loaded.turn_token, 0);
    assert!(loaded.lair.is_none());
    assert!(loaded
        .combatants
        .iter()
        .all(|c| c.legendary_after_turn_token.is_none()));
}

#[test]
fn legendary_actions_2014_vs_2024_init_multi_cost_and_start_turn_reset() {
    let scratch = Scratch::new("la-init");
    let (_, sources) = write_campaign(&scratch);

    // 2014 (lair_bonus: 0) -> 3/3 even with in_lair=true.
    let s2014 = build_state(&sources, "lair-fight-2014", &["warden-pc"], true);
    let pool_2014 = s2014
        .get("Wyrm 2014")
        .unwrap()
        .resources
        .get(LEGENDARY_ACTIONS_RESOURCE)
        .expect("LA pool");
    assert_eq!((pool_2014.current, pool_2014.max), (3, 3));
    assert_eq!(pool_2014.recharge, Recharge::Turn);

    // 2024 (lair_bonus: 1) -> 3/3 outside lair, 4/4 in lair.
    let s2024_out = build_state(&sources, "lair-fight-2024", &["warden-pc"], false);
    let pool_out = s2024_out
        .get("Wyrm 2024")
        .unwrap()
        .resources
        .get(LEGENDARY_ACTIONS_RESOURCE)
        .unwrap();
    assert_eq!((pool_out.current, pool_out.max), (3, 3));

    let mut s2024_in = build_state(&sources, "lair-fight-2024", &["warden-pc", "ally-pc"], true);
    let boss_idx = s2024_in.find_index("Wyrm 2024").unwrap();
    let warden_idx = s2024_in.find_index("Warden PC").unwrap();
    let ally_idx = s2024_in.find_index("Ally PC").unwrap();
    assert_eq!(
        s2024_in.combatants[boss_idx]
            .resources
            .get(LEGENDARY_ACTIONS_RESOURCE)
            .unwrap()
            .max,
        4
    );

    // Initiative: Warden(25), Ally(15), Wyrm 2024(10).
    let mut rng = FixedRng::new(&[10, 10, 10]);
    let mut log = Vec::new();
    engine::init(
        &mut s2024_in,
        &[(warden_idx, 25), (ally_idx, 15), (boss_idx, 10)],
        &mut rng,
        &mut log,
    )
    .expect("init");

    // End Warden's turn -> Ally's turn; hint lists Wyrm 2024 (4/4).
    let mut log = Vec::new();
    engine::next_turn(&mut s2024_in, &mut rng, &mut log).expect("next to Ally");
    assert!(
        log.iter()
            .any(|l| l
                .contains("Legendary actions available after Warden PC's turn: Wyrm 2024 (4/4)")),
        "expected LA hint:\n{}",
        log.join("\n")
    );

    // Spend 2 points on wing-buffet (4 -> 2).
    let mut rng = FixedRng::new(&[2]); // Ally fails DEX save -> 14 bludgeoning
    let mut log = Vec::new();
    engine::use_legendary_action(
        &mut s2024_in,
        "Wyrm 2024",
        "wing-buffet",
        &UseOptions {
            targets: vec!["Ally PC".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("2-point wing-buffet");
    assert_eq!(
        s2024_in.combatants[boss_idx]
            .resources
            .get(LEGENDARY_ACTIONS_RESOURCE)
            .unwrap()
            .current,
        2
    );
    assert_eq!(
        s2024_in.combatants[boss_idx].legendary_after_turn_token,
        Some(s2024_in.turn_token)
    );

    // Trying a second legendary action before the next turn ends is refused.
    let err = engine::use_legendary_action(
        &mut s2024_in,
        "Wyrm 2024",
        "tail-strike",
        &UseOptions {
            targets: vec!["Ally PC".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    );
    assert!(err
        .unwrap_err()
        .to_string()
        .contains("already used a legendary action after this turn"));

    // Advance to Wyrm 2024's turn -> start_turn resets LA to 4/4 and clears token.
    let mut log = Vec::new();
    engine::next_turn(&mut s2024_in, &mut rng, &mut log).expect("next to Wyrm 2024");
    assert_eq!(s2024_in.current_index(), Some(boss_idx));
    assert_eq!(
        s2024_in.combatants[boss_idx]
            .resources
            .get(LEGENDARY_ACTIONS_RESOURCE)
            .unwrap()
            .current,
        4,
        "start_turn must reset legendary_actions to lair max (4)"
    );
    assert_eq!(
        s2024_in.combatants[boss_idx].legendary_after_turn_token, None,
        "start_turn must clear legendary_after_turn_token"
    );
}

#[test]
fn legendary_action_guards_own_turn_incapacitated_dead_and_point_budget() {
    let scratch = Scratch::new("la-guards");
    let (_, sources) = write_campaign(&scratch);
    let mut state = build_state(
        &sources,
        "lair-fight-2014",
        &["warden-pc", "ally-pc"],
        false,
    );
    let boss_idx = state.find_index("Wyrm 2014").unwrap();
    let warden_idx = state.find_index("Warden PC").unwrap();
    let ally_idx = state.find_index("Ally PC").unwrap();

    let mut rng = FixedRng::new(&[10]);
    let mut log = Vec::new();
    engine::init(
        &mut state,
        &[(boss_idx, 25), (warden_idx, 18), (ally_idx, 12)],
        &mut rng,
        &mut log,
    )
    .expect("init");

    // 1. Own-turn call refused.
    let err = engine::use_legendary_action(
        &mut state,
        "Wyrm 2014",
        "tail-strike",
        &UseOptions {
            targets: vec!["Warden PC".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    );
    assert!(err.unwrap_err().to_string().contains("on its own turn"));

    // 2. Normal `use_ability` refuses Activation::Legendary.
    let err = engine::use_ability(
        &mut state,
        "Wyrm 2014",
        "tail-strike",
        &UseOptions {
            targets: vec!["Warden PC".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    );
    assert!(err
        .unwrap_err()
        .to_string()
        .contains("is a legendary action"));

    // Advance to Warden's turn.
    engine::next_turn(&mut state, &mut rng, &mut log).expect("next to Warden");

    // 3. Multi-cost budget: spend 2 pts (3 -> 1), then next turn 2-pt ability fails, 1-pt succeeds (1 -> 0).
    let mut rng = FixedRng::new(&[2]);
    engine::use_legendary_action(
        &mut state,
        "Wyrm 2014",
        "wing-buffet",
        &UseOptions {
            targets: vec!["Warden PC".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("2-pt wing-buffet");
    assert_eq!(
        state.combatants[boss_idx]
            .resources
            .get(LEGENDARY_ACTIONS_RESOURCE)
            .unwrap()
            .current,
        1
    );

    engine::next_turn(&mut state, &mut rng, &mut log).expect("next to Ally");
    let err = engine::use_legendary_action(
        &mut state,
        "Wyrm 2014",
        "wing-buffet",
        &UseOptions {
            targets: vec!["Ally PC".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    );
    assert!(err.unwrap_err().to_string().contains("cannot afford"));
    // Failed call must NOT set token or spend points.
    assert_ne!(
        state.combatants[boss_idx].legendary_after_turn_token,
        Some(state.turn_token)
    );

    let mut rng = FixedRng::new(&[18]);
    engine::use_legendary_action(
        &mut state,
        "Wyrm 2014",
        "tail-strike",
        &UseOptions {
            targets: vec!["Ally PC".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("1-pt tail-strike");
    assert_eq!(
        state.combatants[boss_idx]
            .resources
            .get(LEGENDARY_ACTIONS_RESOURCE)
            .unwrap()
            .current,
        0
    );

    // 4. Incapacitated boss cannot use legendary actions and is omitted from end_turn hint.
    state.combatants[boss_idx]
        .resources
        .get_mut(LEGENDARY_ACTIONS_RESOURCE)
        .unwrap()
        .current = 3;
    state.combatants[boss_idx].legendary_after_turn_token = None;
    engine::add_condition(
        &mut state,
        "Wyrm 2014",
        "stunned",
        &AddConditionOptions::default(),
        &mut rng,
        &mut log,
    )
    .expect("stun boss");
    let err = engine::use_legendary_action(
        &mut state,
        "Wyrm 2014",
        "tail-strike",
        &UseOptions {
            targets: vec!["Ally PC".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    );
    assert!(err.unwrap_err().to_string().contains("incapacitated"));

    // 5. Dead boss cannot use legendary actions.
    state.combatants[boss_idx].conditions.clear();
    state.combatants[boss_idx].dead = true;
    state.combatants[boss_idx].hp = 0;
    let err = engine::use_legendary_action(
        &mut state,
        "Wyrm 2014",
        "tail-strike",
        &UseOptions {
            targets: vec!["Ally PC".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    );
    assert!(err.unwrap_err().to_string().contains("dead"));
}

#[test]
fn legendary_action_preserves_player_reaction_window_and_replay() {
    let scratch = Scratch::new("la-reaction");
    let (manifest, _) = write_campaign(&scratch);
    let manifest_str = manifest.to_str().unwrap();
    let state_path = scratch.dir.join("react.state.json");

    let out = run_cli(
        &state_path,
        &[
            "--campaign",
            manifest_str,
            "new",
            "--encounter",
            "lair-fight-2014",
        ],
    );
    assert_ok(&out, "new");

    // Warden PC goes first (20), Wyrm 2014 second (10) -> currently Warden PC's turn (off-turn for Wyrm).
    let out = run_cli(
        &state_path,
        &[
            "init",
            "--set",
            "Warden PC=20",
            "--set",
            "Ally PC=15",
            "--set",
            "Wyrm 2014=10",
        ],
    );
    assert_ok(&out, "init");

    // Tail Strike has to_hit +3 vs Warden PC AC 14 (AC 19 with Warding +5).
    // Find a seed whose first d20 is in 11..=15 so 11+3=14 hits AC 14 and 15+3=18 misses AC 19.
    let seed = (1..5000u64)
        .find(|s| (11..=15).contains(&seeded_rng(*s).roll_die(20)))
        .expect("find reaction window seed");
    let seed_str = seed.to_string();
    let hp_before = EncounterState::load(&state_path)
        .unwrap()
        .get("Warden PC")
        .unwrap()
        .hp;

    // 1. `combat-sim legendary` pauses on Warden PC's Warding reaction window!
    let pause = run_cli(
        &state_path,
        &[
            "--seed",
            &seed_str,
            "legendary",
            "Wyrm 2014",
            "tail-strike",
            "Warden PC",
        ],
    );
    assert_ok(&pause, "legendary pauses for reaction");
    let pause_text = stdout(&pause);
    assert!(
        pause_text.contains("Warden PC can use Warding"),
        "expected Warding reaction prompt:\n{pause_text}"
    );

    // Extract reaction ID from prompt (`Resolve with \`reaction <id> take\``).
    let reaction_id = pause_text
        .split("`reaction ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .expect("extract reaction id")
        .to_string();

    // While paused, Wyrm 2014's legendary_actions must remain unspent (3/3).
    let pending_state = EncounterState::load(&state_path).unwrap();
    assert!(pending_state.awaiting_reaction());
    assert_eq!(
        pending_state
            .get("Wyrm 2014")
            .unwrap()
            .resources
            .get(LEGENDARY_ACTIONS_RESOURCE)
            .unwrap()
            .current,
        3
    );

    // 2. Answering `reaction <id> take` replays `Command::Legendary` with Warding active -> MISS!
    let resume = run_cli(&state_path, &["reaction", &reaction_id, "take"]);
    assert_ok(&resume, "reaction take replays legendary");
    let resume_text = stdout(&resume);
    assert!(
        resume_text.contains("Warding raises AC by 5") && resume_text.contains("MISS"),
        "expected Warding to turn hit into MISS:\n{resume_text}"
    );

    let after = EncounterState::load(&state_path).unwrap();
    assert!(!after.awaiting_reaction());
    assert_eq!(
        after.get("Warden PC").unwrap().hp,
        hp_before,
        "Warding reaction must prevent legendary strike damage"
    );
    assert_eq!(
        after
            .get("Wyrm 2014")
            .unwrap()
            .resources
            .get(LEGENDARY_ACTIONS_RESOURCE)
            .unwrap()
            .current,
        2,
        "replayed legendary action must spend 1 legendary action point"
    );
    assert_eq!(
        after.get("Wyrm 2014").unwrap().legendary_after_turn_token,
        Some(after.turn_token)
    );
}

#[test]
fn lair_action_init20_crossings_no_repeat_once_per_round_and_owner_gate() {
    let scratch = Scratch::new("lair-nodes");
    let (_, sources) = write_campaign(&scratch);

    // --- Case 1: Normal crossing across 20 (losing ties: 25 -> 20 no, 20 -> 15 YES) ---
    let mut state = build_state(&sources, "lair-fight-2014", &["warden-pc", "ally-pc"], true);
    let warden = state.find_index("Warden PC").unwrap();
    let boss = state.find_index("Wyrm 2014").unwrap();
    let ally = state.find_index("Ally PC").unwrap();
    let mut rng = FixedRng::new(&[10]);
    let mut log = Vec::new();
    engine::init(
        &mut state,
        &[(warden, 25), (boss, 20), (ally, 15)],
        &mut rng,
        &mut log,
    )
    .expect("init case 1");
    assert!(!log.iter().any(|l| l.contains("Lair action ready")));

    // 25 -> 20: tie goes to combatant, lair loses ties -> NO notice yet.
    let mut log = Vec::new();
    engine::next_turn(&mut state, &mut rng, &mut log).expect("25 -> 20");
    assert!(
        !log.iter().any(|l| l.contains("Lair action ready")),
        "lair loses ties on 20:\n{}",
        log.join("\n")
    );

    // 20 -> 15: crosses below 20 -> YES!
    let mut log = Vec::new();
    engine::next_turn(&mut state, &mut rng, &mut log).expect("20 -> 15");
    assert!(
        log.iter()
            .any(|l| l.contains("Lair action ready (initiative 20, round 1)")),
        "expected lair ready notice:\n{}",
        log.join("\n")
    );

    // Execute magma-eruption in round 1.
    let mut rng = FixedRng::new(&[2, 2, 2]);
    let mut log = Vec::new();
    engine::use_lair_action(
        &mut state,
        "magma-eruption",
        &UseOptions {
            targets: vec!["center".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("round 1 magma-eruption");
    assert_eq!(state.lair.as_ref().unwrap().triggered_round, Some(1));
    assert_eq!(
        state.lair.as_ref().unwrap().last_action_id.as_deref(),
        Some("magma-eruption")
    );

    // Second lair action in round 1 is refused.
    let err = engine::use_lair_action(
        &mut state,
        "tremor-pulse",
        &UseOptions {
            targets: vec!["Warden PC".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    );
    assert!(err
        .unwrap_err()
        .to_string()
        .contains("already been used in round 1"));

    // Advance to round 2 crossing (15 -> 25 -> 20 -> 15).
    engine::next_turn(&mut state, &mut rng, &mut Vec::new()).unwrap(); // round 2, Warden(25)
    engine::next_turn(&mut state, &mut rng, &mut Vec::new()).unwrap(); // round 2, Boss(20)
    let mut log = Vec::new();
    engine::next_turn(&mut state, &mut rng, &mut log).unwrap(); // round 2, Ally(15)
    let ready_line = log
        .iter()
        .find(|l| l.contains("Lair action ready (initiative 20, round 2)"))
        .expect("round 2 lair ready notice");
    assert!(
        !ready_line.contains("magma-eruption") && ready_line.contains("tremor-pulse"),
        "round 2 notice should exclude repeated magma-eruption: {ready_line}"
    );

    // Repeating magma-eruption in round 2 fails (`no_consecutive_repeat: true`).
    let err = engine::use_lair_action(
        &mut state,
        "magma-eruption",
        &UseOptions {
            targets: vec!["center".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    );
    assert!(err
        .unwrap_err()
        .to_string()
        .contains("two consecutive rounds"));

    // Choosing tremor-pulse in round 2 succeeds.
    let mut rng = FixedRng::new(&[2]);
    engine::use_lair_action(
        &mut state,
        "tremor-pulse",
        &UseOptions {
            targets: vec!["Warden PC".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("round 2 tremor-pulse");
    assert_eq!(state.lair.as_ref().unwrap().triggered_round, Some(2));
    assert_eq!(
        state.lair.as_ref().unwrap().last_action_id.as_deref(),
        Some("tremor-pulse")
    );

    // --- Case 2: All combatants > 20 -> triggers at round end ---
    let mut high = build_state(&sources, "lair-fight-2014", &["warden-pc"], true);
    let w = high.find_index("Warden PC").unwrap();
    let b = high.find_index("Wyrm 2014").unwrap();
    let mut log = Vec::new();
    engine::init(&mut high, &[(w, 25), (b, 22)], &mut rng, &mut log).unwrap();
    assert!(!log.iter().any(|l| l.contains("Lair action ready")));
    let mut log = Vec::new();
    engine::next_turn(&mut high, &mut rng, &mut log).unwrap(); // 25 -> 22
    assert!(!log.iter().any(|l| l.contains("Lair action ready")));
    let mut log = Vec::new();
    engine::next_turn(&mut high, &mut rng, &mut log).unwrap(); // wraps round 1 -> round 2
    assert!(
        log.iter()
            .any(|l| l.contains("Lair action ready (initiative 20, round 1)")),
        "all > 20 must trigger at end of round 1:\n{}",
        log.join("\n")
    );
    // Firing lair action consumes pending round 1 (not round 2!).
    engine::use_lair_action(
        &mut high,
        "tremor-pulse",
        &UseOptions {
            targets: vec!["Warden PC".into()],
            ..UseOptions::default()
        },
        &mut FixedRng::new(&[2]),
        &mut Vec::new(),
    )
    .expect("consume pending round 1 lair");
    assert_eq!(high.lair.as_ref().unwrap().triggered_round, Some(1));

    // --- Case 3: All combatants < 20 -> triggers at round start ---
    let mut low = build_state(&sources, "lair-fight-2014", &["warden-pc"], true);
    let w = low.find_index("Warden PC").unwrap();
    let b = low.find_index("Wyrm 2014").unwrap();
    let mut log = Vec::new();
    engine::init(&mut low, &[(w, 15), (b, 10)], &mut rng, &mut log).unwrap();
    assert!(
        log.iter()
            .any(|l| l.contains("Lair action ready (initiative 20, round 1)")),
        "all < 20 must trigger at start of round 1:\n{}",
        log.join("\n")
    );
    engine::use_lair_action(
        &mut low,
        "tremor-pulse",
        &UseOptions {
            targets: vec!["Warden PC".into()],
            ..UseOptions::default()
        },
        &mut FixedRng::new(&[2]),
        &mut Vec::new(),
    )
    .expect("round 1 all < 20 lair");

    // --- Case 4: Dead or incapacitated owner skips lair notice and blocks `lair` ---
    engine::add_condition(
        &mut low,
        "Wyrm 2014",
        "stunned",
        &AddConditionOptions::default(),
        &mut rng,
        &mut Vec::new(),
    )
    .unwrap();
    engine::next_turn(&mut low, &mut rng, &mut Vec::new()).unwrap(); // 15 -> 10
    let mut log = Vec::new();
    engine::next_turn(&mut low, &mut rng, &mut log).unwrap(); // round 2 start (all < 20)
    assert!(
        !log.iter().any(|l| l.contains("Lair action ready")),
        "incapacitated owner must suppress lair notice:\n{}",
        log.join("\n")
    );
    let err = engine::use_lair_action(
        &mut low,
        "magma-eruption",
        &UseOptions {
            targets: vec!["center".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut Vec::new(),
    );
    assert!(err
        .unwrap_err()
        .to_string()
        .contains("dead or incapacitated"));

    // --- Case 5: Encounter `lair_actions` overrides `Scene::lair_actions` ---
    let mut ov = build_state(&sources, "override-lair", &["warden-pc"], true);
    let w = ov.find_index("Warden PC").unwrap();
    let b = ov.find_index("Wyrm 2014").unwrap();
    engine::init(&mut ov, &[(w, 15), (b, 10)], &mut rng, &mut Vec::new()).unwrap();
    engine::use_lair_action(
        &mut ov,
        "encounter-geyser",
        &UseOptions {
            targets: vec!["Warden PC".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut Vec::new(),
    )
    .expect("encounter override lair action succeeds");
    // Repeat allowed because override sets `no_consecutive_repeat: false`.
    engine::next_turn(&mut ov, &mut rng, &mut Vec::new()).unwrap();
    engine::next_turn(&mut ov, &mut rng, &mut Vec::new()).unwrap();
    engine::use_lair_action(
        &mut ov,
        "encounter-geyser",
        &UseOptions {
            targets: vec!["Warden PC".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut Vec::new(),
    )
    .expect("repeat allowed when no_consecutive_repeat: false");
}

#[test]
fn cli_end_to_end_legendary_lair_status_dm_vs_player_and_simulation() {
    let scratch = Scratch::new("cli-c2");
    let (manifest, sources) = write_campaign(&scratch);
    let manifest_str = manifest.to_str().unwrap();
    let state_path = scratch.dir.join("c2.state.json");

    // 1. Create 2024 in-lair encounter -> LA: 4/4, LR: 4/4.
    let out = run_cli(
        &state_path,
        &[
            "--campaign",
            manifest_str,
            "new",
            "--encounter",
            "lair-fight-2024",
            "--in-lair",
        ],
    );
    assert_ok(&out, "new --in-lair");

    let dm_status = run_cli(&state_path, &["status"]);
    assert_ok(&dm_status, "DM status");
    let dm_text = stdout(&dm_status);
    assert!(
        dm_text.contains("LA: 4/4") && dm_text.contains("LR: 4/4"),
        "DM status must show LA: 4/4 and LR: 4/4:\n{dm_text}"
    );
    assert!(
        !dm_text.contains("legendary_actions") && !dm_text.contains("legendary_resistance"),
        "DM status must use compact LA:/LR: labels:\n{dm_text}"
    );

    let player_status = run_cli(&state_path, &["--player", "status"]);
    assert_ok(&player_status, "player status");
    let player_text = stdout(&player_status);
    assert!(
        !player_text.contains("LA:")
            && !player_text.contains("LR:")
            && !player_text.contains("legendary_actions")
            && !player_text.contains("legendary_resistance"),
        "player status must hide LA and LR:\n{player_text}"
    );

    // Player JSON status strips both legendary_actions and legendary_resistance.
    let player_ctx = Context {
        sources: sources.clone(),
        state: Some(state_path.clone()),
        save: None,
        seed: None,
        player: true,
    };
    let player_json = service::status(
        &player_ctx,
        StatusRequest {
            json: true,
            hide_dc: false,
        },
    )
    .expect("player JSON status")
    .json
    .unwrap();
    for combatant in player_json["combatants"].as_array().unwrap() {
        let resources = combatant["resources"].as_object().unwrap();
        assert!(!resources.contains_key(LEGENDARY_ACTIONS_RESOURCE));
        assert!(!resources.contains_key(LEGENDARY_RESISTANCE_RESOURCE));
    }

    // 2. Roll initiative and run `lair --pos center` + `legendary` via CLI.
    let out = run_cli(
        &state_path,
        &[
            "init",
            "--set",
            "Warden PC=15",
            "--set",
            "Ally PC=12",
            "--set",
            "Wyrm 2024=10",
        ],
    );
    assert_ok(&out, "init all < 20");
    assert!(stdout(&out).contains("Lair action ready (initiative 20, round 1)"));

    let out = run_cli(
        &state_path,
        &["--seed", "1", "lair", "magma-eruption", "--pos", "center"],
    );
    assert_ok(&out, "lair --pos center");
    assert!(stdout(&out).contains("Lair action (initiative 20, round 1): Magma Eruption"));

    let out = run_cli(
        &state_path,
        &[
            "--seed",
            "1",
            "legendary",
            "Wyrm 2024",
            "wing-buffet",
            "Ally PC",
            "--no-legendary-resist",
        ],
    );
    assert_ok(&out, "legendary wing-buffet");

    let dm_after = stdout(&run_cli(&state_path, &["status"]));
    assert!(
        dm_after.contains("LA: 2/4"),
        "LA should drop 4->2:\n{dm_after}"
    );

    // 3. Automated simulation (`sim::play`) triggers lair & legendary actions across rounds.
    let sim_state = build_state(&sources, "lair-fight-2014", &["warden-pc", "ally-pc"], true);
    let ai = Ai::prepare(&sim_state);
    let mut sim_rng = seeded_rng(42);
    let mut sim_log = Vec::new();
    let _outcome = sim::play(sim_state, &ai, &mut sim_rng, 3, &mut sim_log).expect("sim play");
    assert!(
        sim_log
            .iter()
            .any(|l| l.contains("Lair action (initiative 20")),
        "automated simulation must execute lair actions:\n{}",
        sim_log.join("\n")
    );
}
