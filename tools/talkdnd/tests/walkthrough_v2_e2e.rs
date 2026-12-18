//! Phase J2.3 — v1.10–v1.23 Dual-Edition AI DM Walkthrough v2 E2E Tests.
//!
//! Exercises both `5e-srd` (2014) and `5.5e-srd` (2024) on an isolated temporary
//! Play Root (never touching tracked `LetsPlay/Saves/` or `acceptance_53eu`):
//! 1. `talkdnd new` + `start`
//! 2. Multiclass `level-up --class wizard --milestone`, `char damage`, mixed Hit Dice
//!    `rest short --die d10`, `rest long --food-and-water` (2014 half HD vs 2024 full HD)
//! 3. `settings optional-rules` -> `combat/options.yaml` sync
//! 4. Sandbox (`sandbox init`), Clocks (`clock add` / `clock tick`), Supplies (`supplies set` / `use`),
//!    World Time (`time enable` / `set --date` / `advance`), Travel (`travel plan`)
//! 5. SQLite `save.db` (`db rebuild` / `import-yaml` / `search` / `verify`)
//! 6. Checkpoints & integrity (`checkpoint snapshot` / `list`, `integrity status`)
//! 7. `combat_sim` campaign loading of J2.1 structured spells + Boss creature (`aboleth`),
//!    tactical AI (`AiStrategy::Utility` & `AiStrategy::Search`), and deterministic simulation.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use combat_sim::ai::{Ai, AiStrategy};
use combat_sim::content::ContentSources;
use combat_sim::dice;
use combat_sim::party::PartyState;
use combat_sim::state::{EncounterState, NewEncounter};

struct TempPlayRoot {
    path: PathBuf,
}

impl TempPlayRoot {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "talkdnd-walkthrough-v2-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(path.join("Saves")).expect("create temp Saves dir");
        let repo_letsplay = repo_root().join("LetsPlay");
        #[cfg(unix)]
        std::os::unix::fs::symlink(repo_letsplay.join("Rules"), path.join("Rules"))
            .expect("symlink Rules into temp Play Root");
        #[cfg(not(unix))]
        copy_dir_recursive(
            &repo_letsplay.join("Rules").join("combat"),
            &path.join("Rules").join("combat"),
        )
        .expect("copy Rules/combat into temp Play Root");
        fs::copy(repo_letsplay.join("AGENTS.md"), path.join("AGENTS.md"))
            .expect("copy AGENTS.md into temp Play Root");
        Self { path }
    }
}

#[cfg(not(unix))]
fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

impl Drop for TempPlayRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("tools dir")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn run_talkdnd(root: &Path, save: Option<&str>, args: &[&str]) -> String {
    let bin = env!("CARGO_BIN_EXE_talkdnd");
    let mut cmd = Command::new(bin);
    cmd.arg("--root").arg(root);
    if let Some(slot) = save {
        cmd.arg("--save").arg(slot);
    }
    cmd.args(args);
    let out = cmd.output().expect("spawn talkdnd");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        out.status.success(),
        "talkdnd {:?} failed (status {:?})\nstdout:\n{stdout}\nstderr:\n{stderr}",
        args,
        out.status.code()
    );
    stdout
}

fn write_party_and_encounter(save_dir: &Path, edition: &str) {
    let alden_md = r#"# Alden

- **等级**：fighter 3

```combat yaml
id: alden
name: Alden
kind: pc
side: party
level: 3
ac: 16
hp: 28
prof: 2
abilities: {str: 16, dex: 12, con: 14, int: 14, wis: 10, cha: 10}
saves: {str: 5, con: 4}
resources:
  hit-dice: {max: 3, recharge: long, die: 10}
notes: "fighter 3"
```
"#;
    fs::write(save_dir.join("Characters/alden.md"), alden_md).expect("write alden.md");

    let extra_2024 = if edition == "2024" {
        "\n  - {ref: starry-wisp}\n  - {ref: chromatic-orb}"
    } else {
        ""
    };
    let elara_md = format!(
        r#"# Elara

- **等级**：wizard 5

```combat yaml
id: elara
name: Elara
kind: pc
side: party
level: 5
ac: 14
hp: 32
prof: 3
abilities: {{str: 8, dex: 14, con: 14, int: 18, wis: 12, cha: 10}}
saves: {{int: 7, wis: 4}}
spellcasting: {{ability: int, dc: 15, attack: 7}}
resources:
  hit-dice: {{max: 5, recharge: long, die: 6}}
  spell-slot-1: {{max: 4, recharge: long}}
  spell-slot-2: {{max: 3, recharge: long}}
  spell-slot-3: {{max: 2, recharge: long}}
actions:
  - {{ref: fog-cloud}}
  - {{ref: flaming-sphere}}
  - {{ref: hideous-laughter}}
  - {{ref: blink}}
  - {{ref: remove-curse}}
  - {{ref: daylight}}{extra_2024}
notes: "wizard 5"
```
"#
    );
    fs::write(save_dir.join("Characters/elara.md"), elara_md).expect("write elara.md");

    // Update campaign.yaml generated by `talkdnd new` to register party and adventure encounters.
    let camp_path = save_dir.join("combat/campaign.yaml");
    let mut camp = fs::read_to_string(&camp_path).expect("read campaign.yaml");
    if camp.contains("party:") {
        camp = camp
            .lines()
            .map(|l| {
                if l.trim_start().starts_with("party:") {
                    "party: [alden, elara]".to_string()
                } else {
                    l.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
    } else {
        camp.push_str("\nparty: [alden, elara]\n");
    }
    if !camp.contains("adventures:") {
        camp.push_str("adventures:\n  - ./encounters\n");
    }
    fs::write(&camp_path, camp).expect("update campaign.yaml");

    let foe_id = if edition == "2024" {
        "goblin-warrior"
    } else {
        "goblin"
    };
    fs::create_dir_all(save_dir.join("combat/encounters")).expect("create encounters dir");
    let encounter_yaml = format!(
        r#"scenes:
  - id: watchtower-yard
    name: Watchtower Yard
    mode: zones
    light: bright
    zones:
      - id: near
      - id: far
    edges:
      - {{a: near, b: far, distance: 30}}
encounters:
  - id: scout-ambush
    name: Scout Ambush
    scene: watchtower-yard
    party_zone: near
    members:
      - {{creature: {foe_id}, count: 2, zone: far}}
  - id: aboleth-lair
    name: Aboleth Lair
    scene: watchtower-yard
    party_zone: near
    members:
      - {{creature: aboleth, count: 1, zone: far}}
"#
    );
    fs::write(
        save_dir.join("combat/encounters/walkthrough.yaml"),
        encounter_yaml,
    )
    .expect("write walkthrough.yaml");
}

fn run_walkthrough_for_edition(ruleset: &str, edition: &str) {
    let play_root = TempPlayRoot::new(edition);

    // 1. Create new save and run start
    let new_out = run_talkdnd(
        &play_root.path,
        None,
        &[
            "new",
            "--ruleset",
            ruleset,
            "--adventure",
            &format!("Walkthrough {edition}"),
            "--date",
            "2026-12-18",
            "--scope",
            "1",
            "--ratio",
            "15",
        ],
    );
    assert!(new_out.contains("Saves/2026-12-18-01"), "{new_out}");
    let save_slot = "2026-12-18-01";
    let save_dir = play_root.path.join("Saves").join(save_slot);

    write_party_and_encounter(&save_dir, edition);

    let start_out = run_talkdnd(&play_root.path, Some(save_slot), &["start"]);
    assert!(!start_out.trim().is_empty());

    // 2. Multiclass level-up + mixed Hit Dice short/long rests
    run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &[
            "level-up",
            "alden",
            "--hp",
            "avg",
            "--class",
            "wizard",
            "--milestone",
            "--reason",
            "arcane training",
        ],
    );
    run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &["char", "alden", "damage", "12"],
    );
    run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &[
            "char", "alden", "rest", "short", "--hd", "1", "--die", "d10",
        ],
    );

    // Drain both Hit Dice pools and verify edition-specific long rest recovery
    let ps_path = save_dir.join("combat/party-state.yaml");
    let mut ps = PartyState::load(&ps_path).expect("load party-state.yaml");
    let alden_ps = ps.members.get_mut("alden").expect("alden in party-state");
    assert_eq!(alden_ps.resources["hit-dice-d10"].current, 2);
    assert_eq!(alden_ps.resources["hit-dice-d6"].max, 1);
    alden_ps.resources.get_mut("hit-dice-d10").unwrap().current = 0;
    alden_ps.resources.get_mut("hit-dice-d6").unwrap().current = 0;
    ps.save(&ps_path).expect("save drained party-state");

    run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &["char", "alden", "rest", "long", "--food-and-water"],
    );
    let ps_after = PartyState::load(&ps_path).expect("reload party-state.yaml");
    let alden_after = &ps_after.members["alden"];
    if edition == "2014" {
        // Total 4 HD -> floor(4/2) = 2 regained (largest die d10 first).
        assert_eq!(alden_after.resources["hit-dice-d10"].current, 2);
        assert_eq!(alden_after.resources["hit-dice-d6"].current, 0);
    } else {
        // 2024 regains all Hit Dice.
        assert_eq!(alden_after.resources["hit-dice-d10"].current, 3);
        assert_eq!(alden_after.resources["hit-dice-d6"].current, 1);
    }

    // 3. Optional rules -> combat/options.yaml
    run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &[
            "settings",
            "optional-rules",
            "--flanking",
            "on",
            "--morale",
            "on",
            "--massive-damage",
            "on",
            "--spell-points",
            "on",
        ],
    );
    let options_yaml =
        fs::read_to_string(save_dir.join("combat/options.yaml")).expect("combat/options.yaml");
    assert!(options_yaml.contains("flanking"), "{options_yaml}");
    assert!(options_yaml.contains("morale"), "{options_yaml}");

    // 4. Sandbox, Clocks, Supplies, World Time, Travel
    run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &[
            "sandbox",
            "init",
            "--town",
            "Oakhaven",
            "--crisis",
            "Goblin Raids",
            "--poi",
            "Old Watchtower | 4 miles | Smoke seen",
        ],
    );
    run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &[
            "clock",
            "add",
            "Goblin Raid",
            "--faction",
            "Red Fang",
            "--segments",
            "4",
            "--cadence-days",
            "2",
        ],
    );
    run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &[
            "clock",
            "tick",
            "CLK-001",
            "--steps",
            "1",
            "--reason",
            "Scouts spotted",
        ],
    );
    run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &["supplies", "set", "--rations", "10", "--water", "10"],
    );
    run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &["supplies", "use", "--rations", "2"],
    );
    run_talkdnd(&play_root.path, Some(save_slot), &["time", "enable"]);
    run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &["time", "set", "--date", "Day 1, 08:00"],
    );
    run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &["time", "advance", "--hours", "4"],
    );
    let travel_out = run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &["travel", "plan", "--miles", "12", "--pace", "normal"],
    );
    assert!(!travel_out.trim().is_empty());

    // 5. SQLite save.db
    run_talkdnd(&play_root.path, Some(save_slot), &["db", "rebuild"]);
    run_talkdnd(&play_root.path, Some(save_slot), &["db", "import-yaml"]);
    let search_out = run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &["db", "search", "Oakhaven"],
    );
    assert!(search_out.contains("Oakhaven"), "{search_out}");
    run_talkdnd(&play_root.path, Some(save_slot), &["db", "verify"]);

    // 6. Checkpoint & integrity
    let reason = format!("walkthrough-{edition}");
    run_talkdnd(
        &play_root.path,
        Some(save_slot),
        &["checkpoint", "snapshot", "--reason", &reason],
    );
    let cp_list = run_talkdnd(&play_root.path, Some(save_slot), &["checkpoint", "list"]);
    assert!(cp_list.contains(&reason), "{cp_list}");
    run_talkdnd(&play_root.path, Some(save_slot), &["integrity", "status"]);

    // 7. combat_sim: verify J2.1 spells, Boss legendary actions, and tactical AI (Utility & Search)
    let registry = ContentSources {
        campaign: Some(save_dir.join("combat/campaign.yaml")),
        adventures: vec![save_dir.join("combat/encounters")],
        ..ContentSources::default()
    }
    .load()
    .expect("load walkthrough campaign in combat_sim");

    for spell_id in [
        "fog-cloud",
        "flaming-sphere",
        "hideous-laughter",
        "blink",
        "remove-curse",
        "daylight",
    ] {
        assert!(
            registry.abilities.get(spell_id).is_some(),
            "J2.1 spell `{spell_id}` missing in {edition} registry"
        );
    }
    if edition == "2024" {
        for spell_id in ["starry-wisp", "chromatic-orb"] {
            assert!(
                registry.abilities.get(spell_id).is_some(),
                "J2.1 2024 spell `{spell_id}` missing in 2024 registry"
            );
        }
    }

    // Tactical AI simulation (Utility & Search) on scout-ambush
    let enc_opts = NewEncounter {
        encounter: "scout-ambush".to_string(),
        party: vec!["alden".to_string(), "elara".to_string()],
        party_zone: None,
        adds: Vec::new(),
        in_lair: false,
    };
    let state = EncounterState::from_encounter(registry.clone(), &enc_opts)
        .expect("build scout-ambush encounter");
    for strategy in [AiStrategy::Utility, AiStrategy::Search] {
        let ai = Ai::prepare_with(&state, strategy);
        let mut rng = dice::seeded_rng(42);
        let mut log = Vec::new();
        let outcome = combat_sim::sim::play(state.clone(), &ai, &mut rng, 10, &mut log)
            .expect("tactical AI play should not error");
        assert!(outcome.rounds >= 1);
    }

    // Boss encounter with Legendary Actions
    let boss_opts = NewEncounter {
        encounter: "aboleth-lair".to_string(),
        party: vec!["alden".to_string(), "elara".to_string()],
        party_zone: None,
        adds: Vec::new(),
        in_lair: true,
    };
    let boss_state =
        EncounterState::from_encounter(registry, &boss_opts).expect("build aboleth-lair");
    let aboleth = boss_state
        .combatants
        .iter()
        .find(|c| c.creature.id == "aboleth")
        .expect("aboleth present in boss encounter");
    assert!(
        aboleth.creature.legendary_actions.is_some(),
        "aboleth should expose legendary actions in {edition}"
    );
}

#[test]
fn walkthrough_v2_e2e_2014() {
    run_walkthrough_for_edition("5e-srd", "2014");
}

#[test]
fn walkthrough_v2_e2e_2024() {
    run_walkthrough_for_edition("5.5e-srd", "2024");
}

fn combat_sim_binary() -> PathBuf {
    use std::sync::OnceLock;
    static BINARY: OnceLock<PathBuf> = OnceLock::new();
    BINARY.get_or_init(build_combat_sim).clone()
}

fn build_combat_sim() -> PathBuf {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .arg("build")
        .arg("--message-format=json")
        .arg("--manifest-path")
        .arg(repo_root().join("tools/combat-sim/Cargo.toml"))
        .output()
        .expect("spawn cargo build for combat-sim");
    assert!(
        output.status.success(),
        "combat-sim build failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut built = None;
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if message["reason"] == "compiler-artifact"
            && message["target"]["name"] == "combat-sim"
            && message["executable"].is_string()
        {
            built = message["executable"].as_str().map(PathBuf::from);
        }
    }
    let binary = built.expect("cargo must report the combat-sim executable it just built");
    assert!(binary.is_file(), "{}", binary.display());
    binary
}

fn run_combat_sim(
    campaign: &Path,
    state: &str,
    seed: u64,
    args: &[&str],
) -> (bool, String, String) {
    let mut cmd = Command::new(combat_sim_binary());
    cmd.arg("--campaign")
        .arg(campaign)
        .arg("--state")
        .arg(state)
        .arg("--seed")
        .arg(seed.to_string())
        .args(args);
    let out = cmd.output().expect("spawn combat-sim");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    (out.status.success(), stdout, stderr)
}

fn run_combat_sim_ok(campaign: &Path, state: &str, seed: u64, args: &[&str]) -> String {
    let (ok, stdout, stderr) = run_combat_sim(campaign, state, seed, args);
    assert!(
        ok,
        "combat-sim {:?} failed\nstdout:\n{stdout}\nstderr:\n{stderr}",
        args
    );
    stdout
}

fn combat_sim_status_json(campaign: &Path, state: &str) -> serde_json::Value {
    let out = run_combat_sim_ok(campaign, state, 42, &["--json", "status"]);
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("invalid status json: {e}\n{out}"))
}

fn combat_sim_zones_json(campaign: &Path, state: &str) -> Vec<serde_json::Value> {
    let out = run_combat_sim_ok(campaign, state, 42, &["zone", "list", "--json"]);
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("invalid zone list json: {e}\n{out}"))
}

fn advance_to_actor(campaign: &Path, state: &str, target_actor: &str) -> serde_json::Value {
    for _ in 0..12 {
        let status = combat_sim_status_json(campaign, state);
        if status["active"].as_str() == Some(target_actor) {
            return status;
        }
        run_combat_sim_ok(campaign, state, 42, &["next"]);
    }
    panic!("did not reach turn of `{target_actor}` within 12 steps");
}

fn combatant_entry<'a>(status: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    status["combatants"]
        .as_array()
        .expect("combatants array")
        .iter()
        .find(|c| c["name"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("combatant `{name}` missing in status: {status}"))
}

fn write_cli_linkage_fixture(save_dir: &Path) {
    let elara_md = r#"# Elara

- **等级**：wizard 5

```combat yaml
id: elara
name: Elara
kind: pc
side: party
level: 5
ac: 14
hp: 40
prof: 3
abilities: {str: 8, dex: 16, con: 14, int: 20, wis: 12, cha: 10}
saves: {int: 8, wis: 4}
spellcasting: {ability: int, dc: 20, attack: 9}
resources:
  hit-dice: {max: 5, recharge: long, die: 6}
  spell-slot-1: {max: 4, recharge: long}
  spell-slot-2: {max: 4, recharge: long}
  spell-slot-3: {max: 5, recharge: long}
actions:
  - {ref: darkness}
  - {ref: daylight}
  - {ref: flaming-sphere}
  - {ref: bestow-curse}
  - {ref: remove-curse}
  - {ref: counterspell}
notes: "wizard 5"
```
"#;
    fs::write(save_dir.join("Characters/elara.md"), elara_md).expect("write elara.md");

    let alden_md = r#"# Alden

- **等级**：fighter 5

```combat yaml
id: alden
name: Alden
kind: pc
side: party
level: 5
ac: 16
hp: 45
prof: 3
abilities: {str: 16, dex: 10, con: 14, int: 10, wis: 4, cha: 10}
saves: {str: 6, con: 5, wis: -3}
resources:
  hit-dice: {max: 5, recharge: long, die: 10}
notes: "fighter 5"
```
"#;
    fs::write(save_dir.join("Characters/alden.md"), alden_md).expect("write alden.md");

    let camp_path = save_dir.join("combat/campaign.yaml");
    let mut camp = fs::read_to_string(&camp_path).expect("read campaign.yaml");
    if camp.contains("party:") {
        camp = camp
            .lines()
            .map(|l| {
                if l.trim_start().starts_with("party:") {
                    "party: [elara, alden]".to_string()
                } else {
                    l.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
    } else {
        camp.push_str("\nparty: [elara, alden]\n");
    }
    if camp.contains("adventures:") {
        camp = camp
            .lines()
            .map(|l| {
                if l.trim_start().starts_with("adventures:") {
                    "adventures: [./encounters]".to_string()
                } else {
                    l.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
    } else {
        camp.push_str("adventures: [./encounters]\n");
    }
    fs::write(&camp_path, camp).expect("update campaign.yaml");

    fs::create_dir_all(save_dir.join("combat/encounters")).expect("create encounters dir");
    let encounter_yaml = r#"creatures:
  - id: cult-mage
    name: Cult Mage
    kind: npc
    side: enemy
    size: medium
    ac: 12
    hp: 80
    speed: {walk: 30}
    prof: 3
    abilities: {str: 8, dex: 8, con: 6, int: 18, wis: 4, cha: 10}
    saves: {dex: -1, con: -2, wis: -3}
    spellcasting: {ability: int, dc: 20, attack: 6}
    resources:
      spell-slot-1: {max: 4, recharge: long}
      spell-slot-2: {max: 4, recharge: long}
      spell-slot-3: {max: 5, recharge: long}
    actions:
      - {ref: darkness}
      - {ref: bestow-curse}
      - {ref: fireball}
scenes:
  - id: cli-arena
    name: CLI Arena
    mode: grid
    light: bright
    grid:
      cell: 5
      legend:
        "W": {wall: true}
        ".": {}
        "p": {zone: near}
        "e": {zone: far}
      rows:
        - "WWWWWWWWW"
        - "W..p....W"
        - "W..pe...W"
        - "W.......W"
        - "WWWWWWWWW"
encounters:
  - id: cli-linkage
    name: CLI Linkage
    scene: cli-arena
    party_zone: near
    members:
      - {creature: cult-mage, count: 1, zone: far}
"#;
    fs::write(
        save_dir.join("combat/encounters/cli-linkage.yaml"),
        encounter_yaml,
    )
    .expect("write cli-linkage.yaml");
}

/// Phase K2.2 — Real `combat-sim` CLI subprocess linkage across both editions:
/// 1. `darkness` dispelled by `daylight`
/// 2. `flaming-sphere` + same-turn `zone move` fail-closed + next-turn `zone move` ram
/// 3. `bestow-curse --option 4` + `remove-curse`
/// 4. `counterspell` reaction confirmation (`reaction <ID> pass` and `take`)
/// 5. Cross-step encounter resume via `--state` persisted across independent CLI invocations.
fn run_combat_sim_cli_linkage(ruleset: &str, edition: &str) {
    let play_root = TempPlayRoot::new(&format!("cli-{edition}"));
    let new_out = run_talkdnd(
        &play_root.path,
        None,
        &[
            "new",
            "--ruleset",
            ruleset,
            "--adventure",
            &format!("CLI Linkage {edition}"),
            "--date",
            "2026-12-18",
            "--scope",
            "1",
            "--ratio",
            "15",
        ],
    );
    assert!(new_out.contains("Saves/2026-12-18-01"), "{new_out}");
    let save_dir = play_root.path.join("Saves/2026-12-18-01");
    write_cli_linkage_fixture(&save_dir);
    let campaign = save_dir.join("combat/campaign.yaml");
    let state = "cli-linkage";

    run_combat_sim_ok(&campaign, state, 42, &["new", "--encounter", "cli-linkage"]);
    run_combat_sim_ok(&campaign, state, 42, &["init"]);

    // 1. Cult Mage casts `darkness` -> triggers Elara's Counterspell reaction window;
    //    Elara passes via a separate CLI invocation, then casts `daylight` to dispel `darkness`.
    advance_to_actor(&campaign, state, "Cult Mage");
    let dark_cast = run_combat_sim_ok(
        &campaign,
        state,
        42,
        &["cast", "Cult Mage", "darkness", "4,2"],
    );
    let status_pending = combat_sim_status_json(&campaign, state);
    if let Some(rx_id) = status_pending["pending_reaction"]["id"].as_str() {
        run_combat_sim_ok(&campaign, state, 42, &["reaction", rx_id, "pass"]);
    } else {
        assert!(
            dark_cast.to_lowercase().contains("darkness"),
            "expected darkness cast or pending reaction: {dark_cast}"
        );
    }
    let zones_after_dark = combat_sim_zones_json(&campaign, state);
    assert!(
        zones_after_dark
            .iter()
            .any(|z| z["ability"].as_str() == Some("darkness")),
        "darkness zone must be active in {edition}: {zones_after_dark:?}"
    );

    advance_to_actor(&campaign, state, "Elara");
    let day_out = run_combat_sim_ok(&campaign, state, 42, &["cast", "Elara", "daylight", "4,2"]);
    assert!(
        day_out.to_lowercase().contains("dispel") || day_out.to_lowercase().contains("daylight"),
        "daylight output: {day_out}"
    );
    let zones_after_day = combat_sim_zones_json(&campaign, state);
    assert!(
        !zones_after_day
            .iter()
            .any(|z| z["ability"].as_str() == Some("darkness")),
        "daylight must dispel overlapping darkness in {edition}: {zones_after_day:?}"
    );
    assert!(
        zones_after_day
            .iter()
            .any(|z| z["ability"].as_str() == Some("daylight")),
        "daylight zone must remain active in {edition}: {zones_after_day:?}"
    );

    // 2. Elara casts `flaming-sphere` adjacent to Cult Mage, same-turn `zone move` fails closed,
    //    then next-turn `zone move` rams Cult Mage.
    run_combat_sim_ok(&campaign, state, 42, &["next"]);
    advance_to_actor(&campaign, state, "Elara");
    run_combat_sim_ok(
        &campaign,
        state,
        42,
        &["cast", "Elara", "flaming-sphere", "6,2"],
    );
    let zones_sphere = combat_sim_zones_json(&campaign, state);
    let sphere_id = zones_sphere
        .iter()
        .find(|z| z["ability"].as_str() == Some("flaming-sphere"))
        .and_then(|z| z["id"].as_str())
        .expect("flaming-sphere zone id")
        .to_string();

    let (same_turn_ok, _, same_turn_err) =
        run_combat_sim(&campaign, state, 42, &["zone", "move", &sphere_id, "4,2"]);
    assert!(
        !same_turn_ok,
        "flaming-sphere zone move on casting turn must fail closed"
    );
    assert!(
        !same_turn_err.trim().is_empty(),
        "same-turn zone move failure must explain why"
    );

    run_combat_sim_ok(&campaign, state, 42, &["next"]);
    advance_to_actor(&campaign, state, "Elara");
    let hp_before_ram = combatant_entry(&combat_sim_status_json(&campaign, state), "Cult Mage")
        ["hp"]
        .as_i64()
        .expect("Cult Mage hp");
    let ram_out = run_combat_sim_ok(
        &campaign,
        state,
        42,
        &["zone", "move", &sphere_id, "Cult Mage"],
    );
    let hp_after_ram = combatant_entry(&combat_sim_status_json(&campaign, state), "Cult Mage")
        ["hp"]
        .as_i64()
        .expect("Cult Mage hp after ram");
    assert!(
        hp_after_ram < hp_before_ram,
        "flaming-sphere zone move ram must deal damage in {edition} (before={hp_before_ram}, after={hp_after_ram})\n{ram_out}"
    );

    // 3. Cult Mage casts `bestow-curse --option 4` on Alden -> Elara removes it with `remove-curse`
    //    (verifying ally targeting and linked companion `bestow-curse-rider` cleanup).
    advance_to_actor(&campaign, state, "Cult Mage");
    run_combat_sim_ok(
        &campaign,
        state,
        42,
        &[
            "cast",
            "Cult Mage",
            "bestow-curse",
            "Alden",
            "--option",
            "4",
        ],
    );
    let status_curse_pending = combat_sim_status_json(&campaign, state);
    if let Some(rx_id) = status_curse_pending["pending_reaction"]["id"].as_str() {
        run_combat_sim_ok(&campaign, state, 42, &["reaction", rx_id, "pass"]);
    }
    let status_cursed = combat_sim_status_json(&campaign, state);
    let alden_cursed = combatant_entry(&status_cursed, "Alden");
    assert!(
        alden_cursed["conditions"]
            .as_array()
            .expect("conditions array")
            .iter()
            .any(|c| c["id"].as_str().unwrap_or("").starts_with("bestow-curse")),
        "Alden must have bestow-curse condition in {edition}: {alden_cursed}"
    );
    let mage_with_rider = combatant_entry(&status_cursed, "Cult Mage");
    assert!(
        mage_with_rider["conditions"]
            .as_array()
            .expect("conditions array")
            .iter()
            .any(|c| c["id"].as_str() == Some("bestow-curse-rider")),
        "Cult Mage must hold linked bestow-curse-rider in {edition}: {mage_with_rider}"
    );

    advance_to_actor(&campaign, state, "Elara");
    run_combat_sim_ok(
        &campaign,
        state,
        42,
        &["cast", "Elara", "remove-curse", "Alden"],
    );
    let status_uncursed = combat_sim_status_json(&campaign, state);
    let alden_uncursed = combatant_entry(&status_uncursed, "Alden");
    assert!(
        !alden_uncursed["conditions"]
            .as_array()
            .expect("conditions array")
            .iter()
            .any(|c| c["id"].as_str().unwrap_or("").starts_with("bestow-curse")),
        "remove-curse must clear bestow-curse condition on Alden in {edition}: {alden_uncursed}"
    );
    let mage_after_uncurse = combatant_entry(&status_uncursed, "Cult Mage");
    assert!(
        !mage_after_uncurse["conditions"]
            .as_array()
            .expect("conditions array")
            .iter()
            .any(|c| c["id"].as_str() == Some("bestow-curse-rider")),
        "remove-curse must clear linked bestow-curse-rider on Cult Mage in {edition}: {mage_after_uncurse}"
    );

    // 4. Cult Mage casts `fireball` -> Elara's `counterspell` pauses encounter state across
    //    CLI invocations; mutating `next` fails closed while pending; `reaction <ID> take` counters it.
    advance_to_actor(&campaign, state, "Cult Mage");
    let before_fb = combat_sim_status_json(&campaign, state);
    let elara_hp_before = combatant_entry(&before_fb, "Elara")["hp"].as_i64().unwrap();
    let alden_hp_before = combatant_entry(&before_fb, "Alden")["hp"].as_i64().unwrap();
    let elara_slot3_before = combatant_entry(&before_fb, "Elara")["resources"]["spell-slot-3"]
        ["current"]
        .as_i64()
        .unwrap();
    let mage_slot3_before = combatant_entry(&before_fb, "Cult Mage")["resources"]["spell-slot-3"]
        ["current"]
        .as_i64()
        .unwrap();

    run_combat_sim_ok(
        &campaign,
        state,
        42,
        &["cast", "Cult Mage", "fireball", "3,2"],
    );
    let paused = combat_sim_status_json(&campaign, state);
    let rx_id = paused["pending_reaction"]["id"]
        .as_str()
        .expect("counterspell reaction must be pending in status --json")
        .to_string();

    // Mutating command while reaction is pending must fail closed.
    let (next_while_pending_ok, _, _) = run_combat_sim(&campaign, state, 42, &["next"]);
    assert!(
        !next_while_pending_ok,
        "next must be refused while a player reaction is pending"
    );

    // Resume in a fresh CLI invocation with `reaction <ID> take`.
    let rx_out = run_combat_sim_ok(&campaign, state, 42, &["reaction", &rx_id, "take"]);
    assert!(
        rx_out.to_lowercase().contains("counter"),
        "expected counterspell resolution in output: {rx_out}"
    );

    let after_cs = combat_sim_status_json(&campaign, state);
    assert!(
        after_cs["pending_reaction"].is_null(),
        "pending_reaction must be cleared after taking reaction: {after_cs}"
    );
    assert_eq!(
        combatant_entry(&after_cs, "Elara")["hp"].as_i64().unwrap(),
        elara_hp_before,
        "countered fireball must deal no damage to Elara"
    );
    assert_eq!(
        combatant_entry(&after_cs, "Alden")["hp"].as_i64().unwrap(),
        alden_hp_before,
        "countered fireball must deal no damage to Alden"
    );
    assert_eq!(
        combatant_entry(&after_cs, "Elara")["resources"]["spell-slot-3"]["current"]
            .as_i64()
            .unwrap(),
        elara_slot3_before - 1,
        "Elara must spend one 3rd-level slot on counterspell"
    );
    let mage_slot3_after = combatant_entry(&after_cs, "Cult Mage")["resources"]["spell-slot-3"]
        ["current"]
        .as_i64()
        .unwrap();
    if edition == "2024" {
        assert_eq!(
            mage_slot3_after, mage_slot3_before,
            "2024 Counterspell must refund the countered caster's spell slot"
        );
    } else {
        assert_eq!(
            mage_slot3_after,
            mage_slot3_before - 1,
            "2014 Counterspell must leave the countered caster's spell slot spent"
        );
    }
}

#[test]
fn walkthrough_v2_cli_spell_reaction_linkage_2014() {
    run_combat_sim_cli_linkage("5e-srd", "2014");
}

#[test]
fn walkthrough_v2_cli_spell_reaction_linkage_2024() {
    run_combat_sim_cli_linkage("5.5e-srd", "2024");
}
