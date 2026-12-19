//! Integration tests for Phase L1.3 standard combat actions:
//! dodge, disengage, dash, hide, help, search, study, prone, stand, stabilize, potion.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_combat-sim"))
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf()
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "combat-sim-l1-3-{}-{}-{}",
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

fn write_campaign(dir: &Path, ruleset: &str) -> PathBuf {
    let rules_root = repo_root().join("LetsPlay/Rules/combat");
    let lib_dir = dir.join("lib");
    fs::create_dir_all(&lib_dir).expect("create lib dir");

    fs::write(
        lib_dir.join("scene.yaml"),
        r##"
scenes:
  - id: training-yard
    name: Training Yard
    mode: grid
    light: bright
    grid:
      cell: 5
      legend:
        ".": {}
        "#": { wall: true, cover: total }
      rows:
        - "........"
        - "...#...."
        - "........"
        - "........"
      zones:
        yard: "."
  - id: foggy-yard
    name: Foggy Yard
    mode: grid
    light: bright
    obscured: heavy
    grid:
      cell: 5
      legend:
        ".": {}
      rows:
        - "........"
        - "........"
      zones:
        yard: "."
"##,
    )
    .expect("write scene");

    fs::write(
        lib_dir.join("creatures.yaml"),
        r#"
abilities:
  - id: verbal-ping
    name: Verbal Ping
    tags: [spell, cantrip, evocation]
    activation: action
    range: 60
    target: { type: creature, side: enemy }
    spell:
      level: 0
      school: evocation
      casting_time: { amount: 1, unit: action }
      components: { verbal: true }
      ritual: false
    effects:
      - note: "Verbal ping echoes across the yard."

creatures:
  - id: aria
    name: Aria
    kind: pc
    side: party
    ac: 15
    hp: 30
    speed: { walk: 30 }
    abilities: { str: 12, dex: 16, con: 14, int: 14, wis: 16, cha: 10 }
    skills:
      stealth: 8
      perception: 10
      medicine: 10
      arcana: 6
      athletics: 4
    resources:
      healers-kit: { max: 2, recharge: never }
      potion-of-healing: { max: 2, recharge: never }
      potion-of-greater-healing: { max: 1, recharge: never }
    attacks:
      - id: shortsword
        name: Shortsword
        kind: melee
        to_hit: 6
        damage: [{ dice: 1d6+3, type: piercing }]
    actions:
      - ref: verbal-ping

  - id: lyra
    name: Lyra
    kind: pc
    side: party
    ac: 14
    hp: 24
    speed: { walk: 25 }
    abilities: { str: 10, dex: 14, con: 12, int: 12, wis: 12, cha: 14 }
    skills:
      perception: 12
    attacks:
      - id: dagger
        name: Dagger
        kind: melee
        to_hit: 4
        damage: [{ dice: 1d4+2, type: piercing }]

  - id: goblin
    name: Goblin
    kind: monster
    side: enemy
    ac: 13
    hp: 15
    speed: { walk: 30 }
    senses: "darkvision 60 ft., passive Perception 12"
    abilities: { str: 8, dex: 14, con: 10, int: 10, wis: 10, cha: 8 }
    skills:
      stealth: 6
      perception: 2
    attacks:
      - id: scimitar
        name: Scimitar
        kind: melee
        to_hit: 4
        damage: [{ dice: 1d6+2, type: slashing }]

encounters:
  - id: bright-fight
    scene: training-yard
    party_zone: yard
    members:
      - creature: aria
        pos: [1, 1]
      - creature: lyra
        pos: [1, 2]
      - creature: goblin
        pos: [2, 1]
  - id: foggy-fight
    scene: foggy-yard
    party_zone: yard
    members:
      - creature: aria
        pos: [1, 0]
      - creature: goblin
        pos: [5, 0]
"#,
    )
    .expect("write creatures");

    let manifest = dir.join("campaign.yaml");
    let edition = if ruleset.starts_with("5.5e") || ruleset == "2024" {
        "2024"
    } else {
        "2014"
    };
    fs::write(
        &manifest,
        format!(
            "name: L1.3 Test ({edition})\nruleset: {ruleset}\nlibrary:\n  - {}\n  - {}\n",
            rules_root.display(),
            lib_dir.display()
        ),
    )
    .expect("write manifest");
    manifest
}

fn run_cmd(args: &[&str]) -> std::process::Output {
    Command::new(bin())
        .args(args)
        .output()
        .expect("run combat-sim")
}

fn read_state_json(state: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(state).expect("read state")).expect("parse state json")
}

fn find_combatant<'a>(json: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    json["combatants"]
        .as_array()
        .expect("combatants array")
        .iter()
        .find(|c| c["name"] == name)
        .expect("combatant present")
}

fn has_condition(combatant: &serde_json::Value, cond: &str) -> bool {
    combatant["conditions"]
        .as_array()
        .expect("conditions array")
        .iter()
        .any(|c| c["condition"] == cond)
}

#[test]
fn dodge_disengage_dash_prone_stand_and_crawling_work_with_fail_closed_guards() {
    let dir = temp_dir("core-actions");
    let manifest = write_campaign(&dir, "5.5e-srd");
    let state = dir.join("fight.state.json");
    let manifest_s = manifest.to_str().expect("manifest");
    let state_s = state.to_str().expect("state");

    let out = run_cmd(&[
        "--campaign",
        manifest_s,
        "--state",
        state_s,
        "new",
        "--encounter",
        "bright-fight",
    ]);
    assert!(
        out.status.success(),
        "new failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(run_cmd(&[
        "--campaign",
        manifest_s,
        "--state",
        state_s,
        "--seed",
        "10",
        "init",
        "--set",
        "Aria=20",
        "--set",
        "Lyra=15",
        "--set",
        "Goblin=10",
    ])
    .status
    .success());

    // 1) Dodge spends action and applies `dodging`; second action fails closed with zero mutation.
    let out = run_cmd(&[
        "--campaign",
        manifest_s,
        "--state",
        state_s,
        "dodge",
        "Aria",
    ]);
    assert!(
        out.status.success(),
        "dodge failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = read_state_json(&state);
    let aria = find_combatant(&json, "Aria");
    assert_eq!(aria["action_used"], true);
    assert!(has_condition(aria, "dodging"));

    let before = fs::read(&state).expect("before");
    let fail = run_cmd(&["--campaign", manifest_s, "--state", state_s, "dash", "Aria"]);
    assert!(!fail.status.success(), "dash after action used must fail");
    assert_eq!(before, fs::read(&state).expect("after"));

    // 2) `--bonus` Dash doubles remaining movement (30 -> 60 ft).
    let out = run_cmd(&[
        "--campaign",
        manifest_s,
        "--state",
        state_s,
        "dash",
        "Aria",
        "--bonus",
    ]);
    assert!(
        out.status.success(),
        "bonus dash failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json = read_state_json(&state);
    let aria = find_combatant(&json, "Aria");
    assert_eq!(aria["bonus_action_used"], true);
    assert_eq!(aria["speed_left"], 60);

    // 3) Applying `stunned` (Incapacitated) or `grappled` (SpeedZero) automatically clears `dodging`.
    assert!(run_cmd(&[
        "--campaign",
        manifest_s,
        "--state",
        state_s,
        "condition",
        "add",
        "Aria",
        "grappled",
        "--rounds",
        "1",
    ])
    .status
    .success());
    let json = read_state_json(&state);
    assert!(
        !has_condition(find_combatant(&json, "Aria"), "dodging"),
        "grappled (SpeedZero) must auto-clear dodging"
    );
    assert!(run_cmd(&[
        "--campaign",
        manifest_s,
        "--state",
        state_s,
        "condition",
        "remove",
        "Aria",
        "grappled",
    ])
    .status
    .success());

    // 4) Prone (free) -> crawling costs double (10 ft for 1 square = 5 ft move) -> Stand costs half speed (15 ft).
    assert!(
        run_cmd(&["--campaign", manifest_s, "--state", state_s, "drop", "Aria"])
            .status
            .success()
    );
    let json = read_state_json(&state);
    assert!(has_condition(find_combatant(&json, "Aria"), "prone"));
    assert_eq!(find_combatant(&json, "Aria")["speed_left"], 60);

    // Crawl 1 cell west (1,1 -> 0,1): normally 5 ft, prone crawling costs 10 ft (60 -> 50).
    let crawl = run_cmd(&[
        "--campaign",
        manifest_s,
        "--state",
        state_s,
        "move",
        "Aria",
        "--to",
        "0,1",
        "--no-oa",
    ]);
    assert!(
        crawl.status.success(),
        "crawl failed: {}",
        String::from_utf8_lossy(&crawl.stderr)
    );
    assert_eq!(
        find_combatant(&read_state_json(&state), "Aria")["speed_left"],
        50,
        "crawling 5 ft while prone must cost 10 ft"
    );

    // Stand up costs 15 ft (half of 30 ft): 50 -> 35.
    assert!(run_cmd(&[
        "--campaign",
        manifest_s,
        "--state",
        state_s,
        "stand",
        "Aria"
    ])
    .status
    .success());
    let json = read_state_json(&state);
    assert!(!has_condition(find_combatant(&json, "Aria"), "prone"));
    assert_eq!(find_combatant(&json, "Aria")["speed_left"], 35);

    // 5) Advance to Lyra (speed 25 -> stand cost rounds up to 15 ft), test batch + disengage + insufficient speed stand.
    assert!(
        run_cmd(&["--campaign", manifest_s, "--state", state_s, "next"])
            .status
            .success()
    );
    let batch_out = run_cmd(&[
        "--campaign",
        manifest_s,
        "--state",
        state_s,
        "batch",
        "disengage Lyra; drop Lyra; stand Lyra",
    ]);
    assert!(
        batch_out.status.success(),
        "batch standard actions failed: {}",
        String::from_utf8_lossy(&batch_out.stderr)
    );
    let json = read_state_json(&state);
    let lyra = find_combatant(&json, "Lyra");
    assert!(has_condition(lyra, "disengaged"));
    assert!(!has_condition(lyra, "prone"));
    assert_eq!(
        lyra["speed_left"], 10,
        "25 ft speed standing up should spend 15 ft leaving 10 ft"
    );

    // Dropping prone again with only 10 ft left cannot stand up (needs 15 ft) -> fail closed.
    assert!(
        run_cmd(&["--campaign", manifest_s, "--state", state_s, "drop", "Lyra"])
            .status
            .success()
    );
    let before = fs::read(&state).expect("before stand fail");
    let fail_stand = run_cmd(&[
        "--campaign",
        manifest_s,
        "--state",
        state_s,
        "stand",
        "Lyra",
    ]);
    assert!(!fail_stand.status.success());
    assert_eq!(before, fs::read(&state).expect("after stand fail"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hide_search_help_study_differ_between_2014_and_2024_and_verbal_spell_breaks_hide() {
    // --- 2014 ruleset ---
    let dir14 = temp_dir("rules-2014");
    let man14 = write_campaign(&dir14, "5e-srd");
    let st14 = dir14.join("fight.state.json");
    let man14_s = man14.to_str().expect("m14");
    let st14_s = st14.to_str().expect("s14");

    assert!(run_cmd(&[
        "--campaign",
        man14_s,
        "--state",
        st14_s,
        "new",
        "--encounter",
        "bright-fight",
    ])
    .status
    .success());
    assert!(run_cmd(&[
        "--campaign",
        man14_s,
        "--state",
        st14_s,
        "--seed",
        "20",
        "init",
        "--set",
        "Aria=20",
        "--set",
        "Lyra=15",
        "--set",
        "Goblin=10",
    ])
    .status
    .success());

    // 2014: Study is disabled (fail-closed, zero mutation).
    let before = fs::read(&st14).expect("before");
    let study14 = run_cmd(&[
        "--campaign",
        man14_s,
        "--state",
        st14_s,
        "study",
        "Aria",
        "--skill",
        "arcana",
    ]);
    assert!(!study14.status.success(), "2014 Study must fail closed");
    assert_eq!(before, fs::read(&st14).expect("after"));

    // 2014: Hide uses Contest vs Goblin Passive Perception (12) without concealment block.
    let hide14 = run_cmd(&[
        "--campaign",
        man14_s,
        "--state",
        st14_s,
        "hide",
        "Aria",
        "--stealth",
        "14",
    ]);
    assert!(
        hide14.status.success(),
        "2014 hide failed: {}",
        String::from_utf8_lossy(&hide14.stderr)
    );
    assert!(has_condition(
        find_combatant(&read_state_json(&st14), "Aria"),
        "hidden"
    ));

    // 2014: Help (check) does NOT require --skill proficiency.
    assert!(run_cmd(&["--campaign", man14_s, "--state", st14_s, "next"])
        .status
        .success());
    let help14 = run_cmd(&[
        "--campaign",
        man14_s,
        "--state",
        st14_s,
        "help",
        "Lyra",
        "Aria",
        "--kind",
        "check",
    ]);
    assert!(
        help14.status.success(),
        "2014 help check failed: {}",
        String::from_utf8_lossy(&help14.stderr)
    );
    assert!(has_condition(
        find_combatant(&read_state_json(&st14), "Aria"),
        "helped-check"
    ));

    // Goblin Search (Perception) can spot Aria when roll >= 14.
    assert!(run_cmd(&["--campaign", man14_s, "--state", st14_s, "next"])
        .status
        .success());
    // Use a seed where Goblin (Perception +2) rolls >= 12 (total >= 14) or verify search runs.
    let search_bad = run_cmd(&[
        "--campaign",
        man14_s,
        "--state",
        st14_s,
        "search",
        "Goblin",
        "--skill",
        "arcana",
    ]);
    assert!(!search_bad.status.success(), "arcana is not a Search skill");

    // --- 2024 ruleset ---
    let dir24 = temp_dir("rules-2024");
    let man24 = write_campaign(&dir24, "5.5e-srd");
    let st24 = dir24.join("fight.state.json");
    let man24_s = man24.to_str().expect("m24");
    let st24_s = st24.to_str().expect("s24");

    assert!(run_cmd(&[
        "--campaign",
        man24_s,
        "--state",
        st24_s,
        "new",
        "--encounter",
        "bright-fight",
    ])
    .status
    .success());
    assert!(run_cmd(&[
        "--campaign",
        man24_s,
        "--state",
        st24_s,
        "--seed",
        "21",
        "init",
        "--set",
        "Aria=20",
        "--set",
        "Lyra=15",
        "--set",
        "Goblin=10",
    ])
    .status
    .success());

    // 2024: Hide in plain sight fails closed without --force (zero mutation).
    let before24 = fs::read(&st24).expect("before24");
    let hide_plain = run_cmd(&[
        "--campaign",
        man24_s,
        "--state",
        st24_s,
        "hide",
        "Aria",
        "--stealth",
        "18",
    ]);
    assert!(
        !hide_plain.status.success(),
        "2024 hide in plain sight must fail closed"
    );
    assert_eq!(before24, fs::read(&st24).expect("after24"));

    // 2024: Hide with --force and Stealth 14 fails DC 15 (spends action, does not gain hidden).
    let hide_low = run_cmd(&[
        "--campaign",
        man24_s,
        "--state",
        st24_s,
        "hide",
        "Aria",
        "--stealth",
        "14",
        "--force",
    ]);
    assert!(hide_low.status.success());
    assert!(!has_condition(
        find_combatant(&read_state_json(&st24), "Aria"),
        "hidden"
    ));

    // 2024: Hide with --bonus --force --stealth 15 succeeds DC 15 -> gains `hidden`.
    let hide_ok = run_cmd(&[
        "--campaign",
        man24_s,
        "--state",
        st24_s,
        "hide",
        "Aria",
        "--stealth",
        "15",
        "--bonus",
        "--force",
    ]);
    assert!(
        hide_ok.status.success(),
        "2024 hide --force failed: {}",
        String::from_utf8_lossy(&hide_ok.stderr)
    );
    assert!(has_condition(
        find_combatant(&read_state_json(&st24), "Aria"),
        "hidden"
    ));

    // 2024: Help (check) without --skill or without proficiency fails closed; Help (attack) works on adjacent enemy.
    assert!(run_cmd(&["--campaign", man24_s, "--state", st24_s, "next"])
        .status
        .success());
    let before_lyra = fs::read(&st24).expect("before lyra");
    assert!(!run_cmd(&[
        "--campaign",
        man24_s,
        "--state",
        st24_s,
        "help",
        "Lyra",
        "Aria",
        "--kind",
        "check",
    ])
    .status
    .success());
    assert!(!run_cmd(&[
        "--campaign",
        man24_s,
        "--state",
        st24_s,
        "help",
        "Lyra",
        "Aria",
        "--kind",
        "check",
        "--skill",
        "arcana",
    ])
    .status
    .success());
    assert_eq!(before_lyra, fs::read(&st24).expect("after lyra fail"));

    // Lyra IS proficient in perception -> Help (check) succeeds!
    assert!(run_cmd(&[
        "--campaign",
        man24_s,
        "--state",
        st24_s,
        "help",
        "Lyra",
        "Aria",
        "--kind",
        "check",
        "--skill",
        "perception",
    ])
    .status
    .success());
    assert!(has_condition(
        find_combatant(&read_state_json(&st24), "Aria"),
        "helped-check"
    ));

    // Advance to Goblin -> Study works in 2024!
    assert!(run_cmd(&["--campaign", man24_s, "--state", st24_s, "next"])
        .status
        .success());
    let study24 = run_cmd(&[
        "--campaign",
        man24_s,
        "--state",
        st24_s,
        "--seed",
        "22",
        "study",
        "Goblin",
        "Aria",
        "--skill",
        "arcana",
    ]);
    assert!(
        study24.status.success(),
        "2024 study failed: {}",
        String::from_utf8_lossy(&study24.stderr)
    );

    // Advance back to Aria (Round 2): casting a verbal spell (`verbal-ping`) auto-clears `hidden`.
    assert!(run_cmd(&["--campaign", man24_s, "--state", st24_s, "next"])
        .status
        .success());
    assert!(has_condition(
        find_combatant(&read_state_json(&st24), "Aria"),
        "hidden"
    ));
    let cast_v = run_cmd(&[
        "--campaign",
        man24_s,
        "--state",
        st24_s,
        "cast",
        "Aria",
        "verbal-ping",
        "Goblin",
        "--confirm-manual",
    ]);
    assert!(
        cast_v.status.success(),
        "verbal cast failed: {}",
        String::from_utf8_lossy(&cast_v.stderr)
    );
    assert!(
        !has_condition(find_combatant(&read_state_json(&st24), "Aria"), "hidden"),
        "casting a Verbal spell must clear `hidden`"
    );

    // Also test 2024 Hide in Heavy Obscurement (no --force needed) + Search (Perception) revealing hidden hostile.
    let fog_st = dir24.join("fog.state.json");
    let fog_s = fog_st.to_str().expect("fog");
    assert!(run_cmd(&[
        "--campaign",
        man24_s,
        "--state",
        fog_s,
        "new",
        "--encounter",
        "foggy-fight",
    ])
    .status
    .success());
    assert!(run_cmd(&[
        "--campaign",
        man24_s,
        "--state",
        fog_s,
        "--seed",
        "25",
        "init",
        "--set",
        "Goblin=20",
        "--set",
        "Aria=10",
    ])
    .status
    .success());
    // Goblin hides in heavy obscurement without --force with Stealth 15.
    let g_hide = run_cmd(&[
        "--campaign",
        man24_s,
        "--state",
        fog_s,
        "hide",
        "Goblin",
        "--stealth",
        "15",
    ]);
    assert!(
        g_hide.status.success(),
        "2024 heavy obscurement hide failed: {}",
        String::from_utf8_lossy(&g_hide.stderr)
    );
    assert!(has_condition(
        find_combatant(&read_state_json(&fog_st), "Goblin"),
        "hidden"
    ));
    assert!(run_cmd(&["--campaign", man24_s, "--state", fog_s, "next"])
        .status
        .success());
    // Aria has Perception +10 -> even a roll of 5 beats Stealth DC 15.
    let mut revealed = false;
    for seed in 1..=10 {
        let seed_s = seed.to_string();
        let copy = dir24.join(format!("fog-try-{seed}.state.json"));
        fs::copy(&fog_st, &copy).expect("copy");
        let copy_s = copy.to_str().expect("copy_s");
        let out = run_cmd(&[
            "--campaign",
            man24_s,
            "--state",
            copy_s,
            "--seed",
            &seed_s,
            "search",
            "Aria",
            "--skill",
            "perception",
        ]);
        assert!(out.status.success());
        if !has_condition(find_combatant(&read_state_json(&copy), "Goblin"), "hidden") {
            revealed = true;
            break;
        }
    }
    assert!(
        revealed,
        "Search (Perception) should reveal hidden hostile when total >= stored stealth_dc"
    );

    let _ = fs::remove_dir_all(&dir14);
    let _ = fs::remove_dir_all(&dir24);
}

#[test]
fn stabilize_and_potion_honor_edition_action_economy_and_fail_closed() {
    for (edition_tag, ruleset, expect_bonus) in
        [("2014", "5e-srd", false), ("2024", "5.5e-srd", true)]
    {
        let dir = temp_dir(&format!("med-{edition_tag}"));
        let manifest = write_campaign(&dir, ruleset);
        let state = dir.join("fight.state.json");
        let manifest_s = manifest.to_str().expect("manifest");
        let state_s = state.to_str().expect("state");

        assert!(run_cmd(&[
            "--campaign",
            manifest_s,
            "--state",
            state_s,
            "new",
            "--encounter",
            "bright-fight",
        ])
        .status
        .success());
        assert!(run_cmd(&[
            "--campaign",
            manifest_s,
            "--state",
            state_s,
            "--seed",
            "30",
            "init",
            "--set",
            "Aria=20",
            "--set",
            "Lyra=15",
            "--set",
            "Goblin=10",
        ])
        .status
        .success());

        // Drop Lyra to 0 HP (dying, adjacent to Aria at (1,2) vs (1,1)).
        assert!(run_cmd(&[
            "--campaign",
            manifest_s,
            "--state",
            state_s,
            "damage",
            "Lyra",
            "24",
        ])
        .status
        .success());
        let json = read_state_json(&state);
        assert_eq!(find_combatant(&json, "Lyra")["hp"], 0);
        assert_eq!(
            find_combatant(&json, "Lyra")["death_saves"]["stable"],
            false
        );

        // Stabilizing a healthy creature fails closed.
        let before = fs::read(&state).expect("before");
        assert!(!run_cmd(&[
            "--campaign",
            manifest_s,
            "--state",
            state_s,
            "stabilize",
            "Aria",
            "Goblin",
            "--kit",
        ])
        .status
        .success());
        assert_eq!(before, fs::read(&state).expect("after"));

        // Stabilize Lyra with Healer's Kit (--kit): spends Action + 1 `healers-kit` charge, marks stable.
        let stab = run_cmd(&[
            "--campaign",
            manifest_s,
            "--state",
            state_s,
            "stabilize",
            "Aria",
            "Lyra",
            "--kit",
        ]);
        assert!(
            stab.status.success(),
            "{edition_tag} stabilize --kit failed: {}",
            String::from_utf8_lossy(&stab.stderr)
        );
        let json = read_state_json(&state);
        assert_eq!(find_combatant(&json, "Lyra")["death_saves"]["stable"], true);
        assert_eq!(
            find_combatant(&json, "Aria")["resources"]["healers-kit"]["current"],
            1
        );
        assert_eq!(find_combatant(&json, "Aria")["action_used"], true);

        // Administering a potion on the SAME turn:
        // - In 2014: potion costs Action -> fails closed because Action was spent on Stabilize!
        // - In 2024: potion costs Bonus Action -> succeeds and revives Lyra from 0 HP!
        let pot_same_turn = run_cmd(&[
            "--campaign",
            manifest_s,
            "--state",
            state_s,
            "--seed",
            "31",
            "potion",
            "Aria",
            "--target",
            "Lyra",
            "--item",
            "healing-potion",
        ]);
        if expect_bonus {
            assert!(
                pot_same_turn.status.success(),
                "2024 bonus-action potion should succeed after action stabilize: {}",
                String::from_utf8_lossy(&pot_same_turn.stderr)
            );
            let json = read_state_json(&state);
            assert!(
                find_combatant(&json, "Lyra")["hp"].as_i64().unwrap_or(0) > 0,
                "2024 potion should revive Lyra above 0 HP"
            );
            assert_eq!(find_combatant(&json, "Aria")["bonus_action_used"], true);
            assert_eq!(
                find_combatant(&json, "Aria")["resources"]["potion-of-healing"]["current"],
                1
            );
        } else {
            assert!(
                !pot_same_turn.status.success(),
                "2014 action potion must fail closed when Action is already spent"
            );
            // Advance a full round back to Aria, then administer potion with fresh Action.
            for _ in 0..3 {
                assert!(
                    run_cmd(&["--campaign", manifest_s, "--state", state_s, "next"])
                        .status
                        .success()
                );
            }
            let pot_next = run_cmd(&[
                "--campaign",
                manifest_s,
                "--state",
                state_s,
                "--seed",
                "32",
                "potion",
                "Aria",
                "--target",
                "Lyra",
                "--item",
                "healing-potion",
            ]);
            assert!(
                pot_next.status.success(),
                "2014 potion next turn failed: {}",
                String::from_utf8_lossy(&pot_next.stderr)
            );
            let json = read_state_json(&state);
            assert!(find_combatant(&json, "Lyra")["hp"].as_i64().unwrap_or(0) > 0);
            assert_eq!(find_combatant(&json, "Aria")["action_used"], true);
            assert_eq!(
                find_combatant(&json, "Aria")["resources"]["potion-of-healing"]["current"],
                1
            );
        }

        // Unknown potion tier fails closed with zero mutation.
        let before_unknown = fs::read(&state).expect("before unknown");
        assert!(!run_cmd(&[
            "--campaign",
            manifest_s,
            "--state",
            state_s,
            "potion",
            "Aria",
            "--item",
            "elixir-of-nope",
        ])
        .status
        .success());
        assert_eq!(before_unknown, fs::read(&state).expect("after unknown"));

        let _ = fs::remove_dir_all(&dir);
    }
}
