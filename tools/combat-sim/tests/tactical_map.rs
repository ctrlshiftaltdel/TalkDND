use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_combat-sim"))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("tools/")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn rules_lib() -> PathBuf {
    repo_root().join("LetsPlay/Rules/combat")
}

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "combat-sim-map-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_nanos()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn run_sim(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(bin()).args(args).output().expect("run");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn write_grid_fixture(dir: &Path) -> (PathBuf, PathBuf) {
    let adv = dir.join("adventure");
    fs::create_dir_all(&adv).expect("adv");

    fs::write(
        adv.join("creatures.yaml"),
        r#"creatures:
  - id: hero
    name: Hero
    kind: pc
    side: party
    size: medium
    hp: 30
    ac: 16
    speed: { walk: 30 }
    abilities: { str: 16, dex: 14, con: 14, int: 14, wis: 12, cha: 10 }
    spellcasting: { ability: int, dc: 13, attack: 5 }
    resources:
      spell-slot-1: { max: 2, recharge: long }
    senses: "passive Perception 11"
    attacks:
      - id: sword
        name: Longsword
        kind: melee
        to_hit: 5
        damage: [{ dice: "1d8+3", type: slashing }]
    actions:
      - ref: grease

  - id: scout
    name: Scout
    kind: pc
    side: party
    size: medium
    hp: 24
    ac: 15
    speed: { walk: 30 }
    abilities: { str: 10, dex: 16, con: 12, int: 10, wis: 14, cha: 10 }
    senses: "darkvision 60 ft., blindsight 10 ft., passive Perception 14"
    attacks:
      - id: bow
        name: Shortbow
        kind: ranged
        to_hit: 5
        range: [80, 320]
        damage: [{ dice: "1d6+3", type: piercing }]

  - id: ogre-boss
    name: Ogre Boss
    kind: monster
    side: enemy
    size: large
    creature_type: giant
    hp: 59
    ac: 11
    speed: { walk: 40, fly: 40 }
    abilities: { str: 19, dex: 8, con: 16, int: 5, wis: 7, cha: 7 }
    attacks:
      - id: club
        name: Greatclub
        kind: melee
        to_hit: 6
        damage: [{ dice: "2d8+4", type: bludgeoning }]

  - id: goblin-sneak
    name: Goblin Sneak
    kind: monster
    side: enemy
    size: small
    creature_type: humanoid
    appearance: "一只戴红帽的矮小绿皮"
    hp: 12
    ac: 15
    speed: { walk: 30 }
    abilities: { str: 8, dex: 14, con: 10, int: 10, wis: 8, cha: 8 }
    attacks:
      - id: dagger
        name: Dagger
        kind: melee
        to_hit: 4
        damage: [{ dice: "1d4+2", type: piercing }]
"#,
    )
    .expect("creatures");

    fs::write(
        adv.join("scenes.yaml"),
        r##"scenes:
  - id: cavern
    name: Misty Cavern
    mode: grid
    light: bright
    grid:
      cell: 5
      legend:
        ".": {}
        "#": { wall: true }
        "+": { cover: half }
        "*": { cover: three_quarters }
        "~": { difficult: true }
        "L": { zone: lever_spot }
      rows:
        - ".........."
        - "..+..#...."
        - "..*..#..L."
        - ".....~...."
        - ".........."
    objects:
      - id: gate-lever
        name: Gate Lever
        zone: lever_spot
"##,
    )
    .expect("scenes");

    fs::write(
        adv.join("encounters.yaml"),
        r#"encounters:
  - id: cavern-fight
    scene: cavern
    members:
      - { creature: hero, pos: [1, 2], side: party }
      - { creature: ogre-boss, pos: [6, 0], side: enemy }
      - { creature: goblin-sneak, pos: [3, 2], side: enemy }
"#,
    )
    .expect("encounters");

    let state = dir.join("cavern.state.json");
    (adv, state)
}

#[test]
fn grid_map_renders_terrain_objects_footprint_altitude_viewport_and_json() {
    let dir = temp_dir("grid");
    let (adv, state) = write_grid_fixture(&dir);
    let lib = rules_lib();

    let (ok, _, err) = run_sim(&[
        "--lib",
        lib.to_str().unwrap(),
        "--rules",
        "2024",
        "--adventure",
        adv.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
        "new",
        "--encounter",
        "cavern-fight",
    ]);
    assert!(ok, "new failed: {err}");

    // Raise the Large Ogre Boss to 20 ft altitude.
    let (ok, _, err) = run_sim(&["--state", state.to_str().unwrap(), "fly", "Ogre Boss", "20"]);
    assert!(ok, "fly failed: {err}");

    // Cast grease at (7,3) to verify persistent zone Z1 rendering on the map.
    let (ok, _, err) = run_sim(&[
        "--state",
        state.to_str().unwrap(),
        "cast",
        "Hero",
        "grease",
        "7,3",
        "--force",
    ]);
    assert!(ok, "cast grease failed: {err}");

    let before_bytes = fs::read(&state).expect("read state");

    // Full DM text map.
    let (ok, out, err) = run_sim(&["--state", state.to_str().unwrap(), "map"]);
    assert!(ok, "map failed: {err}");
    assert!(out.contains("Map: Misty Cavern (grid 10x5"), "{out}");
    assert!(out.contains("##"), "wall missing:\n{out}");
    assert!(out.contains("++"), "half cover missing:\n{out}");
    assert!(out.contains("**"), "3/4 cover missing:\n{out}");
    assert!(out.contains("~~"), "difficult terrain missing:\n{out}");
    assert!(out.contains("O1"), "scene object missing:\n{out}");
    assert!(out.contains("Z1"), "active zone missing:\n{out}");
    assert!(out.contains("P1"), "PC token missing:\n{out}");
    assert!(out.contains("E1"), "enemy token missing:\n{out}");
    assert!(out.contains("@20ft"), "altitude missing:\n{out}");
    assert!(out.contains("2x2"), "Large footprint missing:\n{out}");
    assert!(out.contains("HP 59/59"), "DM HP missing:\n{out}");

    // Viewport with --center and --radius + --json.
    let (ok, json_out, err) = run_sim(&[
        "--state",
        state.to_str().unwrap(),
        "--json",
        "map",
        "--center",
        "Hero",
        "--radius",
        "2",
    ]);
    assert!(ok, "map --json failed: {err}");
    let v: Value = serde_json::from_str(&json_out).expect("valid json");
    assert_eq!(v["mode"], "grid");
    assert_eq!(v["player_view"], false);
    assert_eq!(v["grid"]["min_x"], 0);
    assert_eq!(v["grid"]["max_x"], 3);
    assert_eq!(v["grid"]["min_y"], 0);
    assert_eq!(v["grid"]["max_y"], 4);

    // Fail-closed invalid inputs leave state untouched.
    let (ok_neg, _, _) = run_sim(&["--state", state.to_str().unwrap(), "map", "--radius", "-1"]);
    assert!(!ok_neg, "negative radius must fail");

    let (ok_oob, _, _) = run_sim(&[
        "--state",
        state.to_str().unwrap(),
        "map",
        "--center",
        "99,99",
    ]);
    assert!(!ok_oob, "out of bounds center must fail");

    let after_bytes = fs::read(&state).expect("read state after");
    assert_eq!(before_bytes, after_bytes, "map must be strictly read-only");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn player_map_enforces_fog_of_war_anonymization_and_sense_bypass() {
    let dir = temp_dir("fog");
    let (adv, state) = write_grid_fixture(&dir);
    let save = dir.join("save");
    fs::create_dir_all(&save).expect("save");
    let lib = rules_lib();

    // Goblin Sneak is behind clear sightline (3,2) from Hero (1,2), while
    // Ogre Boss (6,0) is behind the wall at x=5 (rows 1..=2); move Ogre Boss
    // behind the wall at (7,2) so total cover blocks Hero's line of sight!
    let (ok, _, err) = run_sim(&[
        "--lib",
        lib.to_str().unwrap(),
        "--rules",
        "2024",
        "--adventure",
        adv.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
        "new",
        "--encounter",
        "cavern-fight",
    ]);
    assert!(ok, "new failed: {err}");

    let (ok, _, err) = run_sim(&[
        "--state",
        state.to_str().unwrap(),
        "move",
        "Ogre Boss",
        "--to",
        "7,2",
        "--no-oa",
    ]);
    assert!(ok, "move ogre failed: {err}");

    for flag in [vec![], vec!["--json"]] {
        let mut args = vec![
            "--state",
            state.to_str().unwrap(),
            "--save",
            save.to_str().unwrap(),
            "--player",
            "turn-brief",
        ];
        args.extend(flag);
        let (ok, out, err) = run_sim(&args);
        assert!(!ok && err.contains("DM-only"), "{out} {err}");
        assert!(out.is_empty() && !err.contains("Ogre Boss") && !err.contains("Goblin Sneak"));
    }

    // Player map: Goblin Sneak is visible -> anonymized as M1 with appearance,
    // no real name/HP; Ogre Boss behind wall -> completely hidden!
    let (ok, out, err) = run_sim(&[
        "--state",
        state.to_str().unwrap(),
        "--save",
        save.to_str().unwrap(),
        "--player",
        "map",
    ]);
    assert!(ok, "player map failed: {err}");
    assert!(
        out.contains("M1"),
        "unidentified visible foe must use M1:\n{out}"
    );
    assert!(
        out.contains("一只戴红帽的矮小绿皮"),
        "appearance description missing:\n{out}"
    );
    assert!(!out.contains("Goblin Sneak"), "real name leaked:\n{out}");
    assert!(!out.contains("12/12"), "enemy HP leaked:\n{out}");
    assert!(
        !out.contains("Ogre Boss"),
        "hidden enemy behind wall leaked:\n{out}"
    );
    assert!(!out.contains("59/59"), "hidden enemy HP leaked:\n{out}");
    assert!(
        !out.contains("M2"),
        "unseen enemy should not get token:\n{out}"
    );

    // --center targeting an unseen enemy must fail closed in --player mode.
    let (ok_oracle, _, _) = run_sim(&[
        "--state",
        state.to_str().unwrap(),
        "--save",
        save.to_str().unwrap(),
        "--player",
        "map",
        "--center",
        "Ogre Boss",
    ]);
    assert!(!ok_oracle, "--center must not act as fog-of-war oracle");

    // Make Goblin Sneak invisible -> hidden from Hero (no blindsight/truesight).
    let (ok, _, err) = run_sim(&[
        "--state",
        state.to_str().unwrap(),
        "condition",
        "add",
        "Goblin Sneak",
        "invisible",
    ]);
    assert!(ok, "add invisible failed: {err}");

    let (ok, json_out, err) = run_sim(&[
        "--state",
        state.to_str().unwrap(),
        "--save",
        save.to_str().unwrap(),
        "--player",
        "--json",
        "map",
    ]);
    assert!(ok, "player json map failed: {err}");
    let v: Value = serde_json::from_str(&json_out).expect("json");
    assert_eq!(
        v["combatants"].as_array().unwrap().len(),
        1,
        "only Hero should be visible: {v}"
    );
    assert_eq!(v["combatants"][0]["name"], "Hero");

    // Identify Goblin Sneak in identified.yaml, remove invisible, verify real name appears without HP.
    fs::write(
        save.join("identified.yaml"),
        "version: 1\nentries:\n  - { name: \"Goblin Sneak\", identified: true }\n",
    )
    .expect("identified.yaml");
    let (ok, _, err) = run_sim(&[
        "--state",
        state.to_str().unwrap(),
        "condition",
        "remove",
        "Goblin Sneak",
        "invisible",
    ]);
    assert!(ok, "remove invisible failed: {err}");

    let (ok, json_out, err) = run_sim(&[
        "--state",
        state.to_str().unwrap(),
        "--save",
        save.to_str().unwrap(),
        "--player",
        "--json",
        "map",
    ]);
    assert!(ok, "identified player json map failed: {err}");
    let v: Value = serde_json::from_str(&json_out).expect("json");
    let foe = v["combatants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Goblin Sneak")
        .expect("identified foe present");
    assert_eq!(foe["token"], "E1");
    assert!(
        foe.get("hp").is_none(),
        "player view must omit enemy exact HP"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn totm_map_renders_bands_and_respects_darkness_and_darkvision() {
    let dir = temp_dir("totm");
    let (adv, _) = write_grid_fixture(&dir);
    let state = dir.join("totm.state.json");
    let lib = rules_lib();

    // Quick ToTM encounter in darkness: Hero has normal vision (cannot see foe),
    // Scout has darkvision 60 ft (can see foe at 30 ft).
    let (ok, _, err) = run_sim(&[
        "--lib",
        lib.to_str().unwrap(),
        "--rules",
        "2024",
        "--adventure",
        adv.to_str().unwrap(),
        "--state",
        state.to_str().unwrap(),
        "quick",
        "--mode",
        "totm",
        "--light",
        "dark",
        "--party",
        "hero",
        "--foe",
        "goblin-sneak@near",
    ]);
    assert!(ok, "quick totm failed: {err}");

    // Player map with only Hero in darkness: Goblin Sneak is heavily obscured (darkness) -> hidden!
    let (ok, out, err) = run_sim(&["--state", state.to_str().unwrap(), "--player", "map"]);
    assert!(ok, "totm player map failed: {err}");
    assert!(out.contains("ToTM"), "{out}");
    assert!(out.contains("[engaged]"), "{out}");
    assert!(out.contains("[near]"), "{out}");
    assert!(out.contains("[far]"), "{out}");
    assert!(
        !out.contains("M1"),
        "foe in darkness must be hidden from normal vision:\n{out}"
    );

    // Now quick ToTM in darkness with Scout (darkvision 60 ft) -> foe IS visible as M1!
    let state2 = dir.join("totm_dv.state.json");
    let (ok, _, err) = run_sim(&[
        "--lib",
        lib.to_str().unwrap(),
        "--rules",
        "2024",
        "--adventure",
        adv.to_str().unwrap(),
        "--state",
        state2.to_str().unwrap(),
        "quick",
        "--mode",
        "totm",
        "--light",
        "dark",
        "--party",
        "scout",
        "--foe",
        "goblin-sneak@near",
    ]);
    assert!(ok, "quick totm dv failed: {err}");

    let (ok, out2, err) = run_sim(&["--state", state2.to_str().unwrap(), "--player", "map"]);
    assert!(ok, "totm dv player map failed: {err}");
    assert!(
        out2.contains("M1"),
        "darkvision PC must see foe in darkness:\n{out2}"
    );
    assert!(out2.contains("一只戴红帽的矮小绿皮"), "{out2}");
    assert!(!out2.contains("Goblin Sneak"), "{out2}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn explicit_rules_persist_for_new_and_quick_with_layered_library() {
    let dir = temp_dir("edition");
    let (adv, path) = write_grid_fixture(&dir);
    let lib = rules_lib();
    for command in [
        vec!["new", "--encounter", "cavern-fight"],
        vec!["quick", "--party", "hero", "--foe", "goblin-sneak"],
    ] {
        let path = path.with_file_name(format!("{}.yaml", command[0]));
        let mut args = vec![
            "--lib",
            lib.to_str().unwrap(),
            "--adventure",
            adv.to_str().unwrap(),
            "--state",
            path.to_str().unwrap(),
            "--rules",
            "2014",
        ];
        args.extend(command);
        let (ok, out, err) = run_sim(&args);
        assert!(ok, "{out} {err}");
        let state = combat_sim::state::EncounterState::load(&path).unwrap();
        assert_eq!(state.content.ruleset, "2014");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn balance_distinguishes_defeat_from_party_death() {
    let dir = temp_dir("balance");
    let (adv, _) = write_grid_fixture(&dir);
    let lib = rules_lib();
    let (ok, out, err) = run_sim(&[
        "--lib",
        lib.to_str().unwrap(),
        "--adventure",
        adv.to_str().unwrap(),
        "--rules",
        "2024",
        "--seed",
        "9",
        "balance",
        "--party",
        "hero",
        "--foe",
        "ogre-boss:2",
        "--runs",
        "12",
        "--json",
    ]);
    assert!(ok, "{out} {err}");
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        report["tpk_pct"], report["party_members"][0]["dead_pct"],
        "{out}"
    );
    assert!(
        report["enemy_win_pct"].as_f64().unwrap() > report["tpk_pct"].as_f64().unwrap(),
        "{out}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn combat_manual_form_summon_light_and_swap_examples_run() {
    let dir = temp_dir("manual");
    let (adv, path) = write_grid_fixture(&dir);
    let lib = rules_lib();
    let base = [
        "--lib",
        lib.to_str().unwrap(),
        "--adventure",
        adv.to_str().unwrap(),
        "--state",
        path.to_str().unwrap(),
    ];
    for command in [
        "new --encounter cavern-fight",
        "form Hero goblin-sneak --mode wild-shape --temp-hp 8",
        "form Hero --revert",
        "light Hero --label torch --bright 20 --dim 20",
        "light Hero --off",
        "swap Hero sword",
        "summon Hero goblin-sneak --cell 4,1 --concentration summon-beast",
    ] {
        let mut args = base.to_vec();
        args.extend(command.split_whitespace());
        let (ok, out, err) = run_sim(&args);
        assert!(ok, "{command}: {out} {err}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn explicit_rules_apply_to_simulate_and_content_pack_list() {
    let dir = temp_dir("rules-sim-pack");
    let (adv, _) = write_grid_fixture(&dir);
    let lib = rules_lib();
    let (ok, out, err) = run_sim(&[
        "--lib",
        lib.to_str().unwrap(),
        "--adventure",
        adv.to_str().unwrap(),
        "--rules",
        "2014",
        "--seed",
        "5",
        "simulate",
        "--encounter",
        "cavern-fight",
        "--party",
        "hero",
        "--runs",
        "1",
        "--json",
    ]);
    assert!(ok, "{out} {err}");

    let (ok, out, err) = run_sim(&[
        "--lib",
        lib.to_str().unwrap(),
        "--rules",
        "2014",
        "content",
        "pack",
        "list",
    ]);
    assert!(ok, "{out} {err}");
    assert!(out.contains("2014") && !out.contains("2024"), "{out}");
    let _ = fs::remove_dir_all(&dir);
}
