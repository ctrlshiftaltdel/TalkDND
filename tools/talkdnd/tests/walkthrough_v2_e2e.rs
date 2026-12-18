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
