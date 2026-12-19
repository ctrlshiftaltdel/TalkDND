//! Integration tests for Phase L1.2: `step-ai`, `batch`, and `turn-brief`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_combat-sim"))
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "combat-sim-l1-2-{}-{}-{}",
        name,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_fixture_lib(dir: &Path) {
    fs::write(
        dir.join("rules.yaml"),
        r#"
conditions:
  - id: prone
    name: Prone
    flags: [stand_up_half_speed]
  - id: shielded
    name: Shielded
    modifiers:
      - applies: ac
        effect: bonus
        value: 5
masteries:
  - id: vex
    name: Vex
    description: Gain Advantage on your next attack roll against this creature before the end of your next turn.
abilities:
  - id: shield
    name: Shield
    activation: reaction
    slot_level: 1
    cost:
      resource: slot_1
      amount: 1
    target:
      type: self
    triggers:
      - on: on_hit_taken
        reaction: true
        effects:
          - apply_condition:
              condition: shielded
              to: self
              duration:
                until: start_of_source_next_turn
  - id: spirit-guardians-mini
    name: Spirit Guardians Mini
    activation: action
    slot_level: 3
    concentration: true
    cost:
      resource: slot_3
      amount: 1
    duration:
      minutes: 10
    target:
      type: self
    zone:
      area:
        shape: emanation
        radius: 15
      follow_caster: true
      tags: [difficult_terrain]
      triggers: {}
"#,
    )
    .expect("write rules");

    fs::write(
        dir.join("scene.yaml"),
        r##"
scenes:
  - id: arena
    name: Arena
    mode: grid
    grid:
      cell: 5
      legend:
        ".": {}
      rows:
        - "........"
        - "........"
        - "........"
        - "........"
      zones:
        arena: "."
"##,
    )
    .expect("write scene");

    fs::write(
        dir.join("creatures.yaml"),
        r#"
creatures:
  - id: aria
    name: Aria
    kind: pc
    side: party
    ac: 14
    hp: 36
    speed: { walk: 30 }
    abilities: { str: 16, dex: 14, con: 14, int: 12, wis: 14, cha: 10 }
    extra_attacks: 1
    resources:
      slot_1: { max: 2, recharge: long }
      slot_3: { max: 1, recharge: long }
      heroic-inspiration: { max: 1, recharge: long }
    attacks:
      - id: rapier
        name: Rapier
        kind: melee
        to_hit: 6
        damage: [{ dice: 1d8+3, type: piercing }]
        mastery: vex
    actions:
      - ref: shield
      - ref: spirit-guardians-mini

  - id: squire
    name: Squire
    kind: npc
    side: party
    ac: 14
    hp: 18
    speed: { walk: 30 }
    abilities: { str: 14, dex: 12, con: 12, int: 10, wis: 10, cha: 10 }
    attacks:
      - id: spear
        name: Spear
        kind: melee
        to_hit: 4
        damage: [{ dice: 1d6+2, type: piercing }]

  - id: goblin
    name: Goblin
    kind: monster
    side: enemy
    ac: 12
    hp: 10
    speed: { walk: 30 }
    abilities: { str: 8, dex: 14, con: 10, int: 10, wis: 8, cha: 8 }
    attacks:
      - id: scimitar
        name: Scimitar
        kind: melee
        to_hit: 8
        damage: [{ dice: 1d6+2, type: slashing }]

encounters:
  - id: skirmish
    scene: arena
    party_zone: arena
    members:
      - creature: aria
        pos: [2, 1]
      - creature: squire
        pos: [1, 1]
      - creature: goblin
        count: 2
        pos: [3, 1]
"#,
    )
    .expect("write creatures");
}

fn run_cmd(args: &[&str]) -> std::process::Output {
    Command::new(bin())
        .args(args)
        .output()
        .expect("run combat-sim")
}

fn extract_reaction_id(output: &str) -> Option<String> {
    for token in output.split_whitespace() {
        if token.contains('-')
            && token.len() >= 18
            && token.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        {
            return Some(token.to_string());
        }
    }
    None
}

#[test]
fn step_ai_refuses_pc_turn_with_zero_mutation_and_steps_until_pc() {
    let dir = temp_dir("step-ai");
    write_fixture_lib(&dir);
    let state = dir.join("fight.state.json");
    let state_s = state.to_str().expect("state");
    let lib_s = dir.to_str().expect("lib");

    let out = run_cmd(&[
        "--lib",
        lib_s,
        "--state",
        state_s,
        "new",
        "--encounter",
        "skirmish",
    ]);
    assert!(
        out.status.success(),
        "new failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Put Aria (PC) first so step-ai MUST fail closed.
    let out = run_cmd(&[
        "--state",
        state_s,
        "--seed",
        "10",
        "init",
        "--set",
        "Aria=20",
        "--set",
        "Goblin 1=15",
        "--set",
        "Goblin 2=12",
        "--set",
        "Squire=10",
    ]);
    assert!(
        out.status.success(),
        "init failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let before_bytes = fs::read(&state).expect("read state before");
    let refused = run_cmd(&["--state", state_s, "--seed", "11", "step-ai"]);
    assert!(
        !refused.status.success(),
        "step-ai on PC turn must exit non-zero"
    );
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.contains("player character") && stderr.contains("never controls PCs"),
        "unexpected stderr: {stderr}"
    );
    assert_eq!(
        before_bytes,
        fs::read(&state).expect("read state after"),
        "failed step-ai must not mutate state"
    );

    // Also fail-closed when `--until-pc` is called on a PC's turn.
    let refused_until = run_cmd(&["--state", state_s, "--seed", "11", "step-ai", "--until-pc"]);
    assert!(!refused_until.status.success());
    assert_eq!(before_bytes, fs::read(&state).expect("read state after 2"));

    // Spend Aria's reaction so Goblin_1 doesn't open Shield during this test;
    // advance from Aria -> Goblin_1.
    let out = run_cmd(&[
        "--state",
        state_s,
        "condition",
        "add",
        "Aria",
        "prone",
        "--rounds",
        "1",
    ]);
    assert!(out.status.success());
    let out = run_cmd(&["--state", state_s, "--seed", "12", "next"]);
    assert!(out.status.success());

    // Disable Aria's Shield slot so step-ai --until-pc runs cleanly through
    // Goblin_1, Goblin_2, and Squire (NPC companion) and stops at Aria!
    let mut json_state: serde_json::Value =
        serde_json::from_slice(&fs::read(&state).expect("read")).expect("json");
    if let Some(combatants) = json_state
        .get_mut("combatants")
        .and_then(|c| c.as_array_mut())
    {
        for c in combatants {
            if c.get("name").and_then(|n| n.as_str()) == Some("Aria") {
                if let Some(slot1) = c.pointer_mut("/resources/slot_1/current") {
                    *slot1 = serde_json::json!(0);
                }
            }
        }
    }
    fs::write(&state, serde_json::to_vec_pretty(&json_state).expect("ser")).expect("write");

    let stepped = run_cmd(&["--state", state_s, "--seed", "13", "step-ai", "--until-pc"]);
    assert!(
        stepped.status.success(),
        "step-ai --until-pc failed: {}",
        String::from_utf8_lossy(&stepped.stderr)
    );

    // Must stop right on Aria's turn (Round 2)!
    let brief_out = run_cmd(&["--state", state_s, "--json", "turn-brief"]);
    assert!(brief_out.status.success());
    let brief: serde_json::Value = serde_json::from_slice(&brief_out.stdout).expect("brief json");
    assert_eq!(brief["who"], "Aria");
    assert_eq!(brief["round"], 2);
    assert_eq!(brief["is_current_turn"], true);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn step_ai_pauses_on_pc_reaction_and_resumes_cleanly() {
    let dir = temp_dir("step-ai-reaction");
    write_fixture_lib(&dir);
    let state = dir.join("fight.state.json");
    let state_s = state.to_str().expect("state");
    let lib_s = dir.to_str().expect("lib");

    assert!(run_cmd(&[
        "--lib",
        lib_s,
        "--state",
        state_s,
        "new",
        "--encounter",
        "skirmish"
    ])
    .status
    .success());

    // Goblin_1 goes first and is adjacent to Aria (who has Shield + slot_1).
    assert!(run_cmd(&[
        "--state",
        state_s,
        "--seed",
        "20",
        "init",
        "--set",
        "Goblin 1=20",
        "--set",
        "Aria=15",
        "--set",
        "Goblin 2=10",
        "--set",
        "Squire=5",
    ])
    .status
    .success());

    // Find a deterministic seed where Goblin_1 hits Aria and opens Shield reaction.
    let mut paused_id = None;
    for seed in 1..=30 {
        let seed_s = seed.to_string();
        let out = run_cmd(&["--state", state_s, "--seed", &seed_s, "step-ai"]);
        assert!(
            out.status.success(),
            "step-ai failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        if stdout.contains("Resolve with `reaction") {
            paused_id = extract_reaction_id(&stdout);
            assert!(
                paused_id.is_some(),
                "expected reaction ID in output:\n{stdout}"
            );
            break;
        }
        // Reset encounter if Goblin missed on that seed
        let _ = fs::remove_file(&state);
        assert!(run_cmd(&[
            "--lib",
            lib_s,
            "--state",
            state_s,
            "new",
            "--encounter",
            "skirmish"
        ])
        .status
        .success());
        assert!(run_cmd(&[
            "--state",
            state_s,
            "--seed",
            "20",
            "init",
            "--set",
            "Goblin 1=20",
            "--set",
            "Aria=15",
            "--set",
            "Goblin 2=10",
            "--set",
            "Squire=5",
        ])
        .status
        .success());
    }

    let rx_id = paused_id.expect("expected Goblin_1 to trigger Aria's Shield reaction");

    // Resume by taking Shield!
    let resume = run_cmd(&["--state", state_s, "reaction", &rx_id, "take"]);
    assert!(
        resume.status.success(),
        "reaction take failed: {}",
        String::from_utf8_lossy(&resume.stderr)
    );

    // After resuming, Goblin_1's turn completes and advances to Aria.
    let brief_out = run_cmd(&["--state", state_s, "--json", "turn-brief"]);
    assert!(brief_out.status.success());
    let brief: serde_json::Value = serde_json::from_slice(&brief_out.stdout).expect("brief json");
    assert_eq!(brief["who"], "Aria");
    assert!(brief["pending_reaction"].is_null());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn batch_validates_upfront_executes_sequence_and_pauses_on_reaction() {
    let dir = temp_dir("batch");
    write_fixture_lib(&dir);
    let state = dir.join("fight.state.json");
    let state_s = state.to_str().expect("state");
    let lib_s = dir.to_str().expect("lib");

    assert!(run_cmd(&[
        "--lib",
        lib_s,
        "--state",
        state_s,
        "new",
        "--encounter",
        "skirmish"
    ])
    .status
    .success());
    assert!(run_cmd(&[
        "--state",
        state_s,
        "--seed",
        "30",
        "init",
        "--set",
        "Aria=20",
        "--set",
        "Goblin 1=15",
        "--set",
        "Goblin 2=10",
        "--set",
        "Squire=5",
    ])
    .status
    .success());

    // 1) Syntax error / unknown command in step 2 -> fail closed BEFORE step 1 runs (zero bytes changed).
    let before = fs::read(&state).expect("read");
    let bad_syntax = run_cmd(&[
        "--state",
        state_s,
        "batch",
        "move Aria --to 2,2; totally-unknown-cmd foo",
    ]);
    assert!(!bad_syntax.status.success());
    assert_eq!(
        before,
        fs::read(&state).expect("read after bad syntax"),
        "bad batch syntax must not mutate state"
    );

    // 2) Disallowed nested batch -> fail closed BEFORE step 1 runs.
    let bad_nested = run_cmd(&[
        "--state",
        state_s,
        "batch",
        "move Aria --to 2,2; batch \"next\"",
    ]);
    assert!(!bad_nested.status.success());
    assert_eq!(
        before,
        fs::read(&state).expect("read after nested batch"),
        "nested batch must not mutate state"
    );

    // 3) Happy path batch: quoted combatant name -> attack Goblin 1 --one -> next.
    let ok = run_cmd(&[
        "--state",
        state_s,
        "--seed",
        "31",
        "batch",
        "attack Aria 'Goblin 1' rapier --one; next",
    ]);
    assert!(
        ok.status.success(),
        "batch happy path failed: {}",
        String::from_utf8_lossy(&ok.stderr)
    );

    // Now it's Goblin 1's turn. Test mid-batch runtime failure: step 1 succeeds, step 2 fails, step 3 skipped.
    let mid_fail = run_cmd(&[
        "--state",
        state_s,
        "--seed",
        "32",
        "batch",
        "move 'Goblin 1' --to 3,2 --no-oa; attack 'Goblin 1' Nobody scimitar; next",
    ]);
    assert!(!mid_fail.status.success());
    let stderr = String::from_utf8_lossy(&mid_fail.stderr);
    assert!(
        stderr.contains("batch stopped at step 2/3"),
        "expected step 2/3 error, got: {stderr}"
    );
    // Goblin 1 is still active (step 3 `next` did not run), and position changed to (3,2) (step 1 persisted).
    let brief_out = run_cmd(&["--state", state_s, "--json", "turn-brief"]);
    assert!(brief_out.status.success());
    let brief: serde_json::Value = serde_json::from_slice(&brief_out.stdout).expect("brief json");
    assert_eq!(brief["who"], "Goblin 1");
    assert_eq!(brief["position"], "(3,2)");

    // 4) Mid-batch PC reaction pause: Goblin 1 attacks Aria; next should NOT execute.
    let mut rx_id = None;
    for seed in 1..=30 {
        let seed_s = seed.to_string();
        let out = run_cmd(&[
            "--state",
            state_s,
            "--seed",
            &seed_s,
            "batch",
            "attack 'Goblin 1' Aria scimitar; next",
        ]);
        if !out.status.success() {
            continue;
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        if stdout.contains("[batch] paused at step 1/2")
            && stdout.contains("Resolve with `reaction")
        {
            rx_id = extract_reaction_id(&stdout);
            break;
        }
        // If missed and `next` ran, reset back to Goblin_1's turn for another seed.
        let _ = fs::remove_file(&state);
        assert!(run_cmd(&[
            "--lib",
            lib_s,
            "--state",
            state_s,
            "new",
            "--encounter",
            "skirmish"
        ])
        .status
        .success());
        assert!(run_cmd(&[
            "--state",
            state_s,
            "--seed",
            "30",
            "init",
            "--set",
            "Goblin 1=20",
            "--set",
            "Aria=15",
            "--set",
            "Goblin 2=10",
            "--set",
            "Squire=5",
        ])
        .status
        .success());
    }
    let rx_id = rx_id.expect("expected batch to pause on Aria's Shield reaction");
    // Resolve the paused reaction with pass; Goblin 1 is still on its turn because step 2 `next` was not run.
    let resume = run_cmd(&["--state", state_s, "reaction", &rx_id, "pass"]);
    assert!(
        resume.status.success(),
        "reaction pass failed: {}",
        String::from_utf8_lossy(&resume.stderr)
    );
    let brief_out = run_cmd(&["--state", state_s, "--json", "turn-brief"]);
    assert!(brief_out.status.success());
    let brief: serde_json::Value = serde_json::from_slice(&brief_out.stdout).expect("brief json");
    assert_eq!(brief["who"], "Goblin 1");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn turn_brief_reports_economy_extra_attack_concentration_mastery_zones_and_is_readonly() {
    let dir = temp_dir("turn-brief");
    write_fixture_lib(&dir);
    let state = dir.join("fight.state.json");
    let state_s = state.to_str().expect("state");
    let lib_s = dir.to_str().expect("lib");

    assert!(run_cmd(&[
        "--lib",
        lib_s,
        "--state",
        state_s,
        "new",
        "--encounter",
        "skirmish"
    ])
    .status
    .success());
    assert!(run_cmd(&[
        "--state",
        state_s,
        "--seed",
        "40",
        "init",
        "--set",
        "Aria=20",
        "--set",
        "Goblin 1=15",
        "--set",
        "Goblin 2=10",
        "--set",
        "Squire=5",
    ])
    .status
    .success());

    // Cast concentration zone spell (Spirit Guardians Mini), then advance to Round 2
    // and use 1 of 2 Extra Attacks with `--one`.
    assert!(run_cmd(&[
        "--state",
        state_s,
        "--seed",
        "41",
        "cast",
        "Aria",
        "spirit-guardians-mini"
    ])
    .status
    .success());
    // Advance full round back to Aria (Goblin 1 -> Goblin 2 -> Squire -> Aria)
    for _ in 0..4 {
        assert!(run_cmd(&["--state", state_s, "--seed", "42", "next"])
            .status
            .success());
    }
    assert!(run_cmd(&[
        "--state", state_s, "--seed", "43", "attack", "Aria", "Goblin 1", "rapier", "--one"
    ])
    .status
    .success());

    let before_bytes = fs::read(&state).expect("read before turn-brief");

    // Text output
    let text_out = run_cmd(&["--state", state_s, "turn-brief"]);
    assert!(
        text_out.status.success(),
        "turn-brief text failed: {}",
        String::from_utf8_lossy(&text_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&text_out.stdout);
    assert!(
        stdout.contains("Turn Brief — Aria [ACTIVE TURN"),
        "{stdout}"
    );
    assert!(stdout.contains("Attacks 1/2"), "{stdout}");
    assert!(
        stdout.contains("Concentration: spirit-guardians-mini"),
        "{stdout}"
    );
    assert!(stdout.contains("Heroic Inspiration: AVAILABLE"), "{stdout}");
    assert!(stdout.contains("Rapier [Vex]"), "{stdout}");
    assert!(stdout.contains("Active Zones:"), "{stdout}");
    assert!(stdout.contains("[owned]"), "{stdout}");

    // JSON output
    let json_out = run_cmd(&["--state", state_s, "--json", "turn-brief"]);
    assert!(json_out.status.success());
    let report: serde_json::Value = serde_json::from_slice(&json_out.stdout).expect("parse json");
    assert_eq!(report["who"], "Aria");
    assert_eq!(report["is_current_turn"], true);
    assert_eq!(report["economy"]["attack_action_total"], 2);
    assert_eq!(report["economy"]["attack_action_used"], 1);
    assert_eq!(report["economy"]["attack_action_remaining"], 1);
    assert_eq!(report["concentration"]["ability"], "spirit-guardians-mini");
    assert_eq!(report["heroic_inspiration"], true);
    assert_eq!(report["weapon_masteries"][0]["mastery_id"], "vex");
    assert_eq!(report["active_zones"][0]["owned"], true);

    // Named off-turn query (Goblin 1 is inside Aria's 15 ft emanation)
    let off_out = run_cmd(&["--state", state_s, "--json", "turn-brief", "Goblin 1"]);
    assert!(off_out.status.success());
    let off_report: serde_json::Value = serde_json::from_slice(&off_out.stdout).expect("off json");
    assert_eq!(off_report["who"], "Goblin 1");
    assert_eq!(off_report["is_current_turn"], false);
    assert_eq!(off_report["active_zones"][0]["inside"], true);
    assert_eq!(off_report["active_zones"][0]["owned"], false);

    // Read-only invariant
    assert_eq!(
        before_bytes,
        fs::read(&state).expect("read after turn-brief"),
        "turn-brief must be strictly read-only"
    );

    let _ = fs::remove_dir_all(&dir);
}
