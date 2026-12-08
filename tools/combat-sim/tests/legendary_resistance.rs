//! Phase C / PR-C1 integration & contract tests for Legendary Resistance.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::check::check;
use combat_sim::content::schema::{
    Creature, LegendaryResistancePolicy, LegendaryResistanceSpec, Recharge,
};
use combat_sim::content::ContentSources;
use combat_sim::dice::{DiceRng, RollMode};
use combat_sim::engine::{self, RestKind, SaveOptions, UseOptions};
use combat_sim::service::{self, CastRequest, Context, StatusRequest};
use combat_sim::state::{
    AddSpec, EncounterState, NewEncounter, LEGENDARY_RESISTANCE_RESOURCE, STATE_SCHEMA_VERSION,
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
            std::env::temp_dir().join(format!("combat-sim-lr-{label}-{}-{n}", std::process::id()));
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

/// Deterministic RNG that yields fixed die results in order (falls back to 1).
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

const LR_TEST_CONTENT_YAML: &str = r#"
rules:
  dying_conditions: [unconscious]
  dead_monster_condition: dead

conditions:
  - id: paralyzed
    name: Paralyzed
    modifiers:
      - applies: save
        filter: { ability: [str, dex] }
        effect: auto_fail
  - id: unconscious
    name: Unconscious
  - id: dead
    name: Dead
  - id: hexed
    name: Hexed

abilities:
  - id: fire-blast
    name: Fire Blast
    activation: action
    tags: [spell]
    range: 60
    target: { type: creature, count: 1 }
    effects:
      - save:
          ability: dex
          dc: 18
          half: true
          on_fail:
            - damage:
                dice: "20"
                type: fire
            - apply_condition:
                condition: hexed
                to: target
          on_success:
            - note: "Target resists the blast"
  - id: mind-freeze
    name: Mind Freeze
    activation: action
    tags: [spell]
    range: 60
    target: { type: creature, count: 1 }
    effects:
      - save:
          ability: wis
          dc: 16
          on_fail:
            - apply_condition:
                condition: paralyzed
                to: target
          on_success:
            - note: "Mind Freeze resisted"
  - id: shock-wave
    name: Shock Wave
    activation: action
    range: 60
    target: { type: creature, count: 1 }
    effects:
      - save:
          ability: con
          dc: 17
          on_fail:
            - damage:
                dice: "12"
                type: thunder
          on_success:
            - note: "Shock Wave resisted"

creatures:
  - id: caster-hero
    name: Hero Caster
    kind: pc
    side: party
    ac: 14
    hp: 40
    abilities: { str: 10, dex: 12, con: 12, int: 18, wis: 14, cha: 10 }
    actions:
      - { ref: fire-blast }
      - { ref: mind-freeze }
      - { ref: shock-wave }
    attacks:
      - id: venom-bolt
        name: Venom Bolt
        kind: ranged
        to_hit: 20
        range: [60, 120]
        damage: [{ dice: "2", type: piercing }]
        on_hit:
          - save:
              ability: con
              dc: 18
              on_fail:
                - apply_condition:
                    condition: hexed
                    to: target
  - id: boss-2014
    name: Wyrm Alpha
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
      auto_use: auto_on_fail
  - id: boss-2024
    name: Wyrm Beta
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
      auto_use: auto_on_fail
  - id: boss-manual
    name: Lich Manual
    kind: monster
    side: enemy
    size: medium
    creature_type: undead
    ac: 17
    hp: 150
    abilities: { str: 10, dex: 10, con: 14, int: 20, wis: 14, cha: 14 }
    legendary_resistance:
      max: 2
      lair_bonus: 1
      auto_use: manual
  - id: boss-child
    name: Wyrm Child
    base: boss-2024
    hp: 180
  - id: hero-with-lr
    name: Chosen Hero
    kind: pc
    side: party
    ac: 16
    hp: 30
    abilities: { str: 14, dex: 12, con: 14, int: 10, wis: 10, cha: 12 }
    legendary_resistance:
      max: 2

scenes:
  - id: arena
    name: Lair Arena
    mode: zones
    zones:
      - id: center
        name: Center

encounters:
  - id: fight-2014
    name: Fight 2014
    scene: arena
    party_zone: center
    members:
      - creature: boss-2014
        zone: center
  - id: fight-2024
    name: Fight 2024
    scene: arena
    party_zone: center
    members:
      - creature: boss-2024
        zone: center
  - id: fight-manual
    name: Fight Manual
    scene: arena
    party_zone: center
    members:
      - creature: boss-manual
        zone: center
  - id: fight-hero-lr
    name: Fight Hero LR
    scene: arena
    party_zone: center
    members:
      - creature: boss-2014
        zone: center
"#;

fn write_campaign(scratch: &Scratch) -> (PathBuf, ContentSources) {
    let lib_file = scratch.write("content/lr.yaml", LR_TEST_CONTENT_YAML);
    let manifest = scratch.write(
        "campaign.yaml",
        "name: lr-test\nlibrary:\n  - content\nparty:\n  - caster-hero\n",
    );
    let _ = lib_file;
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
    let registry = sources.load().expect("load LR fixture");
    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: encounter.to_string(),
            party: party.iter().map(|s| s.to_string()).collect(),
            party_zone: None,
            adds: Vec::new(),
            in_lair,
        },
    )
    .expect("build encounter");
    state.round = 1;
    state.initiative = (0..state.combatants.len()).collect();
    state.turn = 0;
    state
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
fn schema_defaults_inheritance_validation_and_backward_compat() {
    // 1. Defaults: lair_bonus = 0, auto_use = AutoOnFail; Creature without LR omits field on serialize.
    let minimal: Creature =
        serde_norway::from_str("id: plain\nname: Plain\nhp: 10\n").expect("plain creature");
    assert_eq!(minimal.legendary_resistance, None);
    let serialized = serde_json::to_value(&minimal).expect("serialize plain creature");
    assert!(
        serialized.get("legendary_resistance").is_none(),
        "Creature without legendary_resistance must omit the key: {serialized}"
    );

    let with_defaults: Creature =
        serde_norway::from_str("id: boss\nname: Boss\nhp: 100\nlegendary_resistance:\n  max: 3\n")
            .expect("boss with default LR spec");
    assert_eq!(
        with_defaults.legendary_resistance,
        Some(LegendaryResistanceSpec {
            max: 3,
            lair_bonus: 0,
            auto_use: LegendaryResistancePolicy::AutoOnFail,
        })
    );

    // 2. Reject unknown fields inside LegendaryResistanceSpec (`deny_unknown_fields`).
    let unknown_field = serde_norway::from_str::<Creature>(
        "id: bad\nlegendary_resistance:\n  max: 3\n  mystery: true\n",
    );
    assert!(
        unknown_field.is_err(),
        "unknown field in legendary_resistance must be rejected"
    );

    // 3. Base inheritance carries legendary_resistance and content check accepts valid fixture.
    let scratch = Scratch::new("schema");
    let (_, sources) = write_campaign(&scratch);
    let registry = sources.load().expect("load campaign");
    let report = check(&registry);
    assert_eq!(
        report.error_count(),
        0,
        "fixture check errors: {:?}",
        report.issues
    );
    let child = registry
        .resolve_creature("boss-child")
        .expect("resolve boss-child");
    assert_eq!(
        child.legendary_resistance,
        Some(LegendaryResistanceSpec {
            max: 3,
            lair_bonus: 1,
            auto_use: LegendaryResistancePolicy::AutoOnFail,
        })
    );

    // 4. Content check rejects max=0, lair_bonus=0.
    let bad_scratch = Scratch::new("bad-spec");
    bad_scratch.write(
        "content/bad.yaml",
        "creatures:\n  - id: zero-lr\n    hp: 10\n    legendary_resistance:\n      max: 0\n",
    );
    let bad_sources = ContentSources {
        libraries: vec![bad_scratch.dir.join("content")],
        ..ContentSources::default()
    };
    let bad_registry = bad_sources.load().expect("loads for check");
    let bad_report = check(&bad_registry);
    assert!(
        bad_report.error_count() > 0,
        "max=0, lair_bonus=0 should produce a check error"
    );

    // 5. Legacy state.json backward compatibility (STATE_SCHEMA_VERSION = 1, no `in_lair`).
    let state = build_state(&sources, "fight-2014", &["caster-hero"], false);
    assert_eq!(state.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(STATE_SCHEMA_VERSION, 1);
    let mut json = serde_json::to_value(&state).expect("serialize state");
    assert!(
        json.get("in_lair").is_none(),
        "in_lair: false must be skipped on serialization"
    );
    // Simulate a pre-C1 state.json with no `in_lair` and no `legendary_resistance` on creatures.
    if let Some(combatants) = json.get_mut("combatants").and_then(Value::as_array_mut) {
        for c in combatants {
            if let Some(creature) = c.get_mut("creature").and_then(Value::as_object_mut) {
                creature.remove("legendary_resistance");
            }
        }
    }
    let state_path = scratch.dir.join("legacy.state.json");
    fs::write(&state_path, serde_json::to_string_pretty(&json).unwrap()).unwrap();
    let reloaded = EncounterState::load(&state_path).expect("legacy state loads");
    assert_eq!(reloaded.schema_version, 1);
    assert!(!reloaded.in_lair);

    // 6. Legacy pending CastRequest JSON without LR override flags still parses.
    let legacy_cast = serde_json::json!({
        "who": "Hero Caster",
        "ability": "fire-blast",
        "targets": ["Wyrm Alpha"]
    });
    let parsed: CastRequest = serde_json::from_value(legacy_cast).expect("legacy CastRequest");
    assert!(!parsed.no_legendary_resist);
    assert!(!parsed.use_legendary_resist);
}

#[test]
fn init_2014_vs_2024_in_lair_add_combatants_and_rest_recharge() {
    let scratch = Scratch::new("lair-init");
    let (_, sources) = write_campaign(&scratch);

    // 2014-style spec (lair_bonus: 0): always 3 even with in_lair=true.
    let s2014_normal = build_state(&sources, "fight-2014", &["caster-hero"], false);
    let s2014_lair = build_state(&sources, "fight-2014", &["caster-hero"], true);
    assert!(!s2014_normal.in_lair);
    assert!(s2014_lair.in_lair);
    for state in [&s2014_normal, &s2014_lair] {
        let boss = state.get("Wyrm Alpha").expect("boss");
        let lr = boss
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .expect("LR resource");
        assert_eq!(lr.current, 3);
        assert_eq!(lr.max, 3);
        assert_eq!(lr.recharge, Recharge::Long);
    }

    // 2024-style spec (lair_bonus: 1): 3 outside lair, 4 inside lair.
    let s2024_normal = build_state(&sources, "fight-2024", &["caster-hero"], false);
    let boss_normal = s2024_normal.get("Wyrm Beta").expect("boss");
    let lr_normal = boss_normal
        .resources
        .get(LEGENDARY_RESISTANCE_RESOURCE)
        .expect("LR resource");
    assert_eq!((lr_normal.current, lr_normal.max), (3, 3));

    let mut s2024_lair = build_state(&sources, "fight-2024", &["caster-hero"], true);
    {
        let boss_lair = s2024_lair.get("Wyrm Beta").expect("boss");
        let lr_lair = boss_lair
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .expect("LR resource");
        assert_eq!((lr_lair.current, lr_lair.max), (4, 4));
        assert_eq!(lr_lair.recharge, Recharge::Long);
    }

    // Mid-fight add_combatants inherits encounter `in_lair`.
    let mut add_log = Vec::new();
    let mut rng = FixedRng::new(&[10]);
    let added = s2024_lair
        .add_combatants(
            &[AddSpec::parse("boss-child").unwrap()],
            None,
            None,
            &mut rng,
            &mut add_log,
        )
        .expect("add boss-child");
    assert_eq!(added.len(), 1);
    let child_lr = s2024_lair.combatants[added[0]]
        .resources
        .get(LEGENDARY_RESISTANCE_RESOURCE)
        .expect("child LR");
    assert_eq!((child_lr.current, child_lr.max), (4, 4));

    // Spend 2 uses, verify short rest does NOT restore LR, long rest restores to 4/4.
    let boss_idx = s2024_lair.find_index("Wyrm Beta").unwrap();
    s2024_lair.combatants[boss_idx]
        .resources
        .get_mut(LEGENDARY_RESISTANCE_RESOURCE)
        .unwrap()
        .current = 2;

    let mut rest_log = Vec::new();
    engine::rest(
        &mut s2024_lair,
        RestKind::Short,
        Some("Wyrm Beta"),
        None,
        &mut rng,
        &mut rest_log,
    )
    .expect("short rest");
    assert_eq!(
        s2024_lair.combatants[boss_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        2,
        "short rest must not restore Legendary Resistance"
    );

    engine::rest(
        &mut s2024_lair,
        RestKind::Long,
        Some("Wyrm Beta"),
        None,
        &mut rng,
        &mut rest_log,
    )
    .expect("long rest");
    assert_eq!(
        s2024_lair.combatants[boss_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        4,
        "long rest must restore Legendary Resistance to full lair max (4)"
    );
}

#[test]
fn auto_use_on_spell_ability_and_cli_save_exact_log_and_exhaustion() {
    let scratch = Scratch::new("auto-use");
    let (_, sources) = write_campaign(&scratch);
    let mut state = build_state(&sources, "fight-2014", &["caster-hero"], false);
    let boss_idx = state.find_index("Wyrm Alpha").unwrap();
    let caster_idx = state.find_index("Hero Caster").unwrap();
    let initial_hp = state.combatants[boss_idx].hp;

    // 1. Failed spell save (Fire Blast: DC 18 DEX, half damage on pass, hexed only on fail).
    // Roll 2 -> fails DC 18 -> LR triggers -> 2/3 remaining, half damage (10), NOT hexed, on_success note logged.
    let mut rng = FixedRng::new(&[2]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Hero Caster",
        "fire-blast",
        &UseOptions {
            targets: vec!["Wyrm Alpha".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("fire-blast resolves");

    assert!(
        log.iter().any(|l| {
            l == "Wyrm Alpha uses Legendary Resistance to succeed on the DEX save (DC 18; 2/3 remaining)"
        }),
        "expected exact LR log line, got:\n{}",
        log.join("\n")
    );
    assert!(
        log.iter().any(|l| l.contains("Target resists the blast")),
        "on_success effect must run when LR converts fail->pass:\n{}",
        log.join("\n")
    );
    assert_eq!(
        state.combatants[boss_idx].hp,
        initial_hp - 10,
        "half damage (10) must apply instead of full damage (20)"
    );
    assert!(
        !state.combatants[boss_idx].has_condition(&state.content, "hexed"),
        "on_fail condition must NOT apply when LR converts fail->pass"
    );
    assert_eq!(
        state.combatants[boss_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        2
    );

    // 2. Natural pass does NOT spend LR.
    state.combatants[caster_idx].action_used = false;
    let mut rng = FixedRng::new(&[19]); // 19 + 0 >= 18 PASS
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Hero Caster",
        "fire-blast",
        &UseOptions {
            targets: vec!["Wyrm Alpha".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("fire-blast natural pass");
    assert!(
        !log.iter().any(|l| l.contains("Legendary Resistance")),
        "natural pass must not trigger LR:\n{}",
        log.join("\n")
    );
    assert_eq!(
        state.combatants[boss_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        2
    );

    // 3. Non-spell ability save (Shock Wave: DC 17 CON, boss CON +4 -> roll 2 = 6 FAIL -> LR -> 1/3 remaining).
    state.combatants[caster_idx].action_used = false;
    let hp_before = state.combatants[boss_idx].hp;
    let mut rng = FixedRng::new(&[2]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Hero Caster",
        "shock-wave",
        &UseOptions {
            targets: vec!["Wyrm Alpha".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("shock-wave");
    assert!(
        log.iter().any(|l| {
            l == "Wyrm Alpha uses Legendary Resistance to succeed on the CON save (DC 17; 1/3 remaining)"
        }),
        "expected 1/3 LR log line, got:\n{}",
        log.join("\n")
    );
    assert_eq!(state.combatants[boss_idx].hp, hp_before);

    // 4. CLI `save` engine path consumes the final use -> 0/3 remaining.
    let mut rng = FixedRng::new(&[3]);
    let mut log = Vec::new();
    engine::save(
        &mut state,
        "Wyrm Alpha",
        "wis",
        20,
        RollMode::Normal,
        &mut rng,
        &mut log,
    )
    .expect("cli save");
    assert!(
        log.iter().any(|l| {
            l == "Wyrm Alpha uses Legendary Resistance to succeed on the WIS save (DC 20; 0/3 remaining)"
        }),
        "expected 0/3 LR log line, got:\n{}",
        log.join("\n")
    );
    assert_eq!(
        state.combatants[boss_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        0
    );

    // 5. Exhaustion at 0: next failed save applies on_fail normally and stays at 0.
    state.combatants[caster_idx].action_used = false;
    let mut rng = FixedRng::new(&[1]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Hero Caster",
        "mind-freeze",
        &UseOptions {
            targets: vec!["Wyrm Alpha".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("mind-freeze after exhaustion");
    assert!(
        !log.iter().any(|l| l.contains("Legendary Resistance")),
        "exhausted LR must not trigger:\n{}",
        log.join("\n")
    );
    assert!(
        state.combatants[boss_idx].has_condition(&state.content, "paralyzed"),
        "on_fail paralyzed must apply once LR is exhausted"
    );
    assert_eq!(
        state.combatants[boss_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        0
    );

    // 6. Auto-fail from condition (paralyzed -> DEX auto_fail) CAN trigger LR when uses exist.
    state.combatants[boss_idx]
        .resources
        .get_mut(LEGENDARY_RESISTANCE_RESOURCE)
        .unwrap()
        .current = 1;
    state.combatants[caster_idx].action_used = false;
    let mut rng = FixedRng::new(&[1]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Hero Caster",
        "fire-blast",
        &UseOptions {
            targets: vec!["Wyrm Alpha".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("auto-fail intercepted by LR");
    assert!(
        log.iter().any(|l| {
            l == "Wyrm Alpha uses Legendary Resistance to succeed on the DEX save (DC 18; 0/3 remaining)"
        }),
        "auto-fail from condition should still be interceptable by LR:\n{}",
        log.join("\n")
    );
    assert!(!state.combatants[boss_idx].has_condition(&state.content, "hexed"));
}

#[test]
fn policy_flags_no_legendary_resist_and_manual_use_legendary_resist() {
    let scratch = Scratch::new("policy-flags");
    let (_, sources) = write_campaign(&scratch);

    // A. AutoOnFail suppressed by no_legendary_resist (both spell and CLI save).
    let mut state = build_state(&sources, "fight-2014", &["caster-hero"], false);
    let boss_idx = state.find_index("Wyrm Alpha").unwrap();

    let mut rng = FixedRng::new(&[2]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut state,
        "Hero Caster",
        "mind-freeze",
        &UseOptions {
            targets: vec!["Wyrm Alpha".into()],
            no_legendary_resist: true,
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("suppressed spell");
    assert!(!log.iter().any(|l| l.contains("Legendary Resistance")));
    assert!(state.combatants[boss_idx].has_condition(&state.content, "paralyzed"));
    assert_eq!(
        state.combatants[boss_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        3
    );

    // Scoped flag must NOT leak into a subsequent call on the same state!
    let mut rng = FixedRng::new(&[2]);
    let mut log = Vec::new();
    engine::save_with_options(
        &mut state,
        "Wyrm Alpha",
        "wis",
        20,
        &SaveOptions {
            no_legendary_resist: true,
            ..SaveOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("suppressed save");
    assert!(!log.iter().any(|l| l.contains("Legendary Resistance")));
    assert_eq!(
        state.combatants[boss_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        3
    );

    // Both flags together must fail cleanly before mutating anything.
    let err = engine::save_with_options(
        &mut state,
        "Wyrm Alpha",
        "wis",
        20,
        &SaveOptions {
            no_legendary_resist: true,
            use_legendary_resist: true,
            ..SaveOptions::default()
        },
        &mut rng,
        &mut log,
    );
    assert!(err.is_err());

    // B. Manual policy: does NOT auto-trigger, DOES trigger with use_legendary_resist.
    let mut manual_state = build_state(&sources, "fight-manual", &["caster-hero"], false);
    let lich_idx = manual_state.find_index("Lich Manual").unwrap();
    let manual_caster_idx = manual_state.find_index("Hero Caster").unwrap();
    assert_eq!(
        manual_state.combatants[lich_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        2
    );

    // Without flag -> fails and keeps 2/2.
    let mut rng = FixedRng::new(&[2]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut manual_state,
        "Hero Caster",
        "mind-freeze",
        &UseOptions {
            targets: vec!["Lich Manual".into()],
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("manual without flag");
    assert!(!log.iter().any(|l| l.contains("Legendary Resistance")));
    assert!(manual_state.combatants[lich_idx].has_condition(&manual_state.content, "paralyzed"));
    assert_eq!(
        manual_state.combatants[lich_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        2
    );

    // With use_legendary_resist=true on a natural PASS -> does NOT spend LR.
    manual_state.combatants[lich_idx].conditions.clear();
    manual_state.combatants[manual_caster_idx].action_used = false;
    let mut rng = FixedRng::new(&[20]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut manual_state,
        "Hero Caster",
        "mind-freeze",
        &UseOptions {
            targets: vec!["Lich Manual".into()],
            use_legendary_resist: true,
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("manual with flag on natural pass");
    assert!(!log.iter().any(|l| l.contains("Legendary Resistance")));
    assert_eq!(
        manual_state.combatants[lich_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        2
    );

    // With use_legendary_resist=true on a FAIL -> spends 1 (1/2 remaining) and converts to pass.
    manual_state.combatants[manual_caster_idx].action_used = false;
    let mut rng = FixedRng::new(&[2]);
    let mut log = Vec::new();
    engine::use_ability(
        &mut manual_state,
        "Hero Caster",
        "mind-freeze",
        &UseOptions {
            targets: vec!["Lich Manual".into()],
            use_legendary_resist: true,
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("manual with flag on fail");
    assert!(
        log.iter().any(|l| {
            l == "Lich Manual uses Legendary Resistance to succeed on the WIS save (DC 16; 1/2 remaining)"
        }),
        "expected manual LR log, got:\n{}",
        log.join("\n")
    );
    assert!(!manual_state.combatants[lich_idx].has_condition(&manual_state.content, "paralyzed"));
    assert_eq!(
        manual_state.combatants[lich_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        1
    );

    // Creature attack with `on_hit` save via `use_entry` respects `--use-legendary-resist` too.
    manual_state.combatants[manual_caster_idx].action_used = false;
    let mut rng = FixedRng::new(&[15, 2]); // attack roll 15+20 hit, CON save roll 2+2=4 fail vs DC 18
    let mut log = Vec::new();
    engine::use_entry(
        &mut manual_state,
        "Hero Caster",
        "venom-bolt",
        &["Lich Manual".into()],
        &UseOptions {
            use_legendary_resist: true,
            ..UseOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("venom-bolt use_entry");
    assert!(
        log.iter().any(|l| {
            l == "Lich Manual uses Legendary Resistance to succeed on the CON save (DC 18; 0/2 remaining)"
        }),
        "use_entry attack on_hit save should respect use_legendary_resist:\n{}",
        log.join("\n")
    );
    assert!(!manual_state.combatants[lich_idx].has_condition(&manual_state.content, "hexed"));
}

#[test]
fn dead_death_save_and_voluntary_fail_never_trigger_lr() {
    let scratch = Scratch::new("non-trigger");
    let (_, sources) = write_campaign(&scratch);

    // 1. Dead creature does NOT trigger LR on failed save (even with use_legendary_resist=true).
    let mut state = build_state(&sources, "fight-2014", &["caster-hero"], false);
    let boss_idx = state.find_index("Wyrm Alpha").unwrap();
    state.combatants[boss_idx].dead = true;
    state.combatants[boss_idx].hp = 0;

    let mut rng = FixedRng::new(&[2]);
    let mut log = Vec::new();
    engine::save_with_options(
        &mut state,
        "Wyrm Alpha",
        "dex",
        20,
        &SaveOptions {
            use_legendary_resist: true,
            ..SaveOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("dead save");
    assert!(!log.iter().any(|l| l.contains("Legendary Resistance")));
    assert_eq!(
        state.combatants[boss_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        3
    );

    // 2. Voluntary fail does NOT trigger LR (even with AutoOnFail and use_legendary_resist=true).
    state.combatants[boss_idx].dead = false;
    state.combatants[boss_idx].hp = 100;
    let mut log = Vec::new();
    engine::save_with_options(
        &mut state,
        "Wyrm Alpha",
        "wis",
        15,
        &SaveOptions {
            use_legendary_resist: true,
            voluntary_fail: true,
            ..SaveOptions::default()
        },
        &mut rng,
        &mut log,
    )
    .expect("voluntary fail");
    assert!(!log.iter().any(|l| l.contains("Legendary Resistance")));
    assert_eq!(
        state.combatants[boss_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        3
    );

    // 3. Death save on a dying PC with Legendary Resistance does NOT trigger LR.
    let mut hero_state = build_state(&sources, "fight-hero-lr", &["hero-with-lr"], false);
    let hero_idx = hero_state.find_index("Chosen Hero").unwrap();
    hero_state.combatants[hero_idx].hp = 0;
    let mut rng = FixedRng::new(&[4]); // fails DC 10 death save
    let mut log = Vec::new();
    engine::death_save(&mut hero_state, "Chosen Hero", &mut rng, &mut log).expect("death save");
    assert!(!log.iter().any(|l| l.contains("Legendary Resistance")));
    assert_eq!(hero_state.combatants[hero_idx].death_saves.failures, 1);
    assert_eq!(
        hero_state.combatants[hero_idx]
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        2
    );
}

#[test]
fn status_dm_vs_player_visibility_text_and_json() {
    let scratch = Scratch::new("status-vis");
    let (_, sources) = write_campaign(&scratch);

    // Boss with ONLY LR (Wyrm Alpha) and boss with another resource + LR (Wyrm Beta).
    let state = build_state(&sources, "fight-2014", &["caster-hero"], false);
    let dm_lines = engine::status_lines(&state);
    let dm_boss = dm_lines
        .iter()
        .skip(1)
        .find(|line| line.contains("Wyrm Alpha"))
        .expect("DM boss line");
    assert!(
        dm_boss.contains("resources: LR: 3/3"),
        "DM status must show LR: 3/3, got: {dm_boss}"
    );
    assert!(
        !dm_boss.contains("legendary_resistance"),
        "DM status should format LR cleanly, got: {dm_boss}"
    );

    let player_lines = engine::status_lines_for_view(&state, true);
    let player_boss = player_lines
        .iter()
        .skip(1)
        .find(|line| line.contains("Wyrm Alpha"))
        .expect("player boss line");
    assert!(
        !player_boss.contains("LR:") && !player_boss.contains("legendary_resistance"),
        "player view must omit LR, got: {player_boss}"
    );
    assert!(
        player_boss.contains("resources: none"),
        "when LR is the only resource, player view shows none, got: {player_boss}"
    );

    // Service layer text + JSON for Wyrm Beta (has `breath` + `legendary_resistance`, in_lair=true -> 4/4).
    let state_2024 = build_state(&sources, "fight-2024", &["caster-hero"], true);
    let state_path = scratch.dir.join("vis.state.json");
    state_2024.save(&state_path).expect("save vis state");

    let dm_ctx = Context {
        sources: sources.clone(),
        state: Some(state_path.clone()),
        save: None,
        seed: None,
        player: false,
    };
    let player_ctx = Context {
        player: true,
        ..dm_ctx.clone()
    };

    let dm_text = service::status(&dm_ctx, StatusRequest::default())
        .expect("DM text status")
        .lines
        .join("\n");
    assert!(dm_text.contains("breath 1/1, LR: 4/4"), "{dm_text}");

    let player_text = service::status(&player_ctx, StatusRequest::default())
        .expect("player text status")
        .lines
        .join("\n");
    assert!(player_text.contains("breath 1/1"), "{player_text}");
    assert!(
        !player_text.contains("LR:") && !player_text.contains("legendary_resistance"),
        "player text status leaked LR:\n{player_text}"
    );

    let dm_json = service::status(
        &dm_ctx,
        StatusRequest {
            json: true,
            hide_dc: false,
        },
    )
    .expect("DM JSON status")
    .json
    .unwrap();
    let dm_boss_res = dm_json["combatants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Wyrm Beta")
        .unwrap()["resources"]
        .as_object()
        .unwrap();
    assert_eq!(dm_boss_res["legendary_resistance"]["current"], 4);
    assert_eq!(dm_boss_res["legendary_resistance"]["max"], 4);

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
        assert!(
            !resources.contains_key(LEGENDARY_RESISTANCE_RESOURCE),
            "player JSON status must strip legendary_resistance: {combatant}"
        );
    }
}

#[test]
fn cli_end_to_end_in_lair_save_cast_use_and_status() {
    let scratch = Scratch::new("cli-e2e");
    let (manifest, _) = write_campaign(&scratch);
    let manifest_str = manifest.to_str().unwrap();
    let state_path = scratch.dir.join("e2e.state.json");

    // 1. `new --in-lair` initializes 2024 boss with 4/4 LR.
    let out = run_cli(
        &state_path,
        &[
            "--campaign",
            manifest_str,
            "new",
            "--encounter",
            "fight-2024",
            "--in-lair",
        ],
    );
    assert_ok(&out, "new --in-lair");

    let dm_status = run_cli(&state_path, &["status"]);
    assert_ok(&dm_status, "status DM");
    assert!(
        stdout(&dm_status).contains("LR: 4/4"),
        "DM status should show LR: 4/4:\n{}",
        stdout(&dm_status)
    );

    let player_status = run_cli(&state_path, &["--player", "status"]);
    assert_ok(&player_status, "status --player");
    assert!(
        !stdout(&player_status).contains("LR:")
            && !stdout(&player_status).contains("legendary_resistance"),
        "player status must hide LR:\n{}",
        stdout(&player_status)
    );

    // 2. `save --no-legendary-resist` against DC 50 fails without spending LR.
    let out = run_cli(
        &state_path,
        &[
            "--seed",
            "1",
            "save",
            "Wyrm Beta",
            "dex",
            "50",
            "--no-legendary-resist",
        ],
    );
    assert_ok(&out, "save --no-legendary-resist");
    assert!(!stdout(&out).contains("Legendary Resistance"));

    // 3. `save` (default AutoOnFail) against DC 50 spends LR -> 3/4 remaining.
    let out = run_cli(
        &state_path,
        &["--seed", "1", "save", "Wyrm Beta", "dex", "50"],
    );
    assert_ok(&out, "save auto LR");
    assert!(
        stdout(&out).contains(
            "Wyrm Beta uses Legendary Resistance to succeed on the DEX save (DC 50; 3/4 remaining)"
        ),
        "unexpected save output:\n{}",
        stdout(&out)
    );

    // 4. Init with Hero Caster first, then `cast --no-legendary-resist` and `use`.
    let out = run_cli(
        &state_path,
        &["init", "--set", "Hero Caster=20", "--set", "Wyrm Beta=10"],
    );
    assert_ok(&out, "init");

    // Pick a seed where Wyrm Beta fails DC 16 WIS save (bonus +1 -> d20 <= 14).
    let fail_seed = (1..200u64)
        .find(|s| combat_sim::dice::seeded_rng(*s).roll_die(20) <= 10)
        .expect("find low roll seed");
    let fail_seed_str = fail_seed.to_string();

    let out = run_cli(
        &state_path,
        &[
            "--seed",
            &fail_seed_str,
            "cast",
            "Hero Caster",
            "mind-freeze",
            "Wyrm Beta",
            "--no-legendary-resist",
        ],
    );
    assert_ok(&out, "cast --no-legendary-resist");
    assert!(!stdout(&out).contains("Legendary Resistance"));
    let loaded = EncounterState::load(&state_path).unwrap();
    assert!(loaded
        .get("Wyrm Beta")
        .unwrap()
        .has_condition(&loaded.content, "paralyzed"));
    assert_eq!(
        loaded
            .get("Wyrm Beta")
            .unwrap()
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .current,
        3
    );

    // Advance back to Hero Caster's turn and test `use` with Manual boss (`--use-legendary-resist`).
    let manual_state_path = scratch.dir.join("manual.state.json");
    let out = run_cli(
        &manual_state_path,
        &[
            "--campaign",
            manifest_str,
            "new",
            "--encounter",
            "fight-manual",
            "--in-lair",
        ],
    );
    assert_ok(&out, "new manual --in-lair");
    let out = run_cli(
        &manual_state_path,
        &["init", "--set", "Hero Caster=20", "--set", "Lich Manual=10"],
    );
    assert_ok(&out, "init manual");
    let out = run_cli(
        &manual_state_path,
        &[
            "--seed",
            &fail_seed_str,
            "use",
            "Hero Caster",
            "shock-wave",
            "Lich Manual",
            "--use-legendary-resist",
        ],
    );
    assert_ok(&out, "use --use-legendary-resist");
    assert!(
        stdout(&out).contains(
            "Lich Manual uses Legendary Resistance to succeed on the CON save (DC 17; 2/3 remaining)"
        ),
        "unexpected use output:\n{}",
        stdout(&out)
    );

    // 5. Conflicting CLI flags are rejected by clap.
    let bad = run_cli(
        &manual_state_path,
        &[
            "save",
            "Lich Manual",
            "wis",
            "20",
            "--no-legendary-resist",
            "--use-legendary-resist",
        ],
    );
    assert!(
        !bad.status.success(),
        "conflicting flags must be rejected by CLI"
    );

    // 6. `quick --in-lair` initializes 2024 lair bonus (4/4).
    let quick_state_path = scratch.dir.join("quick.state.json");
    let out = run_cli(
        &quick_state_path,
        &[
            "--campaign",
            manifest_str,
            "quick",
            "--foe",
            "boss-2024",
            "--in-lair",
        ],
    );
    assert_ok(&out, "quick --in-lair");
    let quick_loaded = EncounterState::load(&quick_state_path).unwrap();
    assert!(quick_loaded.in_lair);
    assert_eq!(
        quick_loaded
            .get("Wyrm Beta")
            .unwrap()
            .resources
            .get(LEGENDARY_RESISTANCE_RESOURCE)
            .unwrap()
            .max,
        4
    );

    // 7. `simulate --encounter ... --in-lair --runs 1` runs cleanly.
    let sim_out = Command::new(env!("CARGO_BIN_EXE_combat-sim"))
        .args([
            "--campaign",
            manifest_str,
            "--seed",
            "42",
            "simulate",
            "--encounter",
            "fight-2024",
            "--in-lair",
            "--runs",
            "1",
            "--max-rounds",
            "2",
        ])
        .output()
        .expect("run simulate --in-lair");
    assert_ok(&sim_out, "simulate --in-lair");
}
