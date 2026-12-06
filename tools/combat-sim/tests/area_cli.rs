//! CLI-level area checks: `cast` names an aim anchor (cone) or a centre
//! (point-centred sphere) and must hit that creature without hurting the
//! caster. Synthetic content only.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "combat-sim-area-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("lib")).expect("create scratch library");
        fs::write(dir.join("lib/fixture.yaml"), FIXTURE).expect("write fixture");
        Self { dir }
    }

    fn state(&self) -> PathBuf {
        self.dir.join("state.json")
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_combat-sim"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .arg("--lib")
            .arg(self.dir.join("lib"))
            .arg("--state")
            .arg(self.state())
            .args(args)
            .output()
            .expect("failed to run combat-sim")
    }

    fn quick(&self, distance: i32) {
        let output = self.run(&[
            "quick",
            "--foe",
            "repro-foe",
            "--party",
            "repro-caster",
            "--distance",
            &distance.to_string(),
        ]);
        assert_success(&output, "quick");
        let output = self.run(&["init", "--set", "Repro Caster=20", "--set", "Foe=10"]);
        assert_success(&output, "init");
    }

    fn hp(&self, name: &str) -> i32 {
        let output = self.run(&["status", "--json"]);
        assert_success(&output, "status --json");
        let value: Value = serde_json::from_slice(&output.stdout).expect("status JSON");
        value["combatants"]
            .as_array()
            .expect("combatants")
            .iter()
            .find(|combatant| combatant["name"] == name)
            .unwrap_or_else(|| panic!("combatant `{name}` missing"))["hp"]
            .as_i64()
            .expect("hp") as i32
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const FIXTURE: &str = r#"
abilities:
  - id: fireball
    name: Fireball
    tags: [spell]
    activation: action
    range: 150
    target: {type: zone}
    area: {shape: sphere, radius: 20}
    effects:
      - save: {ability: dex, dc: 13, half: true, on_fail: [{damage: {dice: "8d6", type: fire}}]}
  - id: burning-hands
    name: Burning Hands
    tags: [spell]
    activation: action
    range: 0
    target: {type: self}
    area: {shape: cone, radius: 15}
    effects:
      - save: {ability: dex, dc: 13, half: true, on_fail: [{damage: {dice: "3d6", type: fire}}]}
creatures:
  - id: repro-caster
    name: Repro Caster
    kind: pc
    side: party
    hp: 40
    ac: 14
    abilities: {str: 10, dex: 12, con: 14, int: 16, wis: 12, cha: 12}
    spellcasting: {ability: int, attack: 5, dc: 13}
    resources:
      spell-slot-1: {max: 4, recharge: long}
      spell-slot-3: {max: 2, recharge: long}
    actions:
      - {ref: fireball}
      - {ref: burning-hands}
  - id: repro-foe
    name: Foe
    kind: monster
    side: enemy
    hp: 50
    ac: 12
    abilities: {str: 10, dex: 10, con: 10, int: 10, wis: 10, cha: 10}
"#;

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
fn cli_fireball_hits_the_centre_creature_not_the_caster() {
    let scratch = Scratch::new("fireball");
    scratch.quick(30);
    let output = scratch.run(&["cast", "Repro Caster", "fireball", "Foe"]);
    assert_success(&output, "cast fireball");
    assert_eq!(
        scratch.hp("Repro Caster"),
        40,
        "caster is outside the sphere"
    );
    assert!(scratch.hp("Foe") < 50, "centre creature takes damage");
}

#[test]
fn cli_cone_hits_the_aimed_creature_not_the_caster() {
    let scratch = Scratch::new("cone");
    scratch.quick(10);
    let output = scratch.run(&["cast", "Repro Caster", "burning-hands", "Foe"]);
    assert_success(&output, "cast burning hands");
    let log = stdout(&output);
    assert!(log.contains("facing east"), "{log}");
    assert!(log.contains("hits Foe"), "{log}");
    assert!(log.contains("caster is excluded"), "{log}");
    assert_eq!(
        scratch.hp("Repro Caster"),
        40,
        "caster is not in his own cone"
    );
    assert!(scratch.hp("Foe") < 50, "aimed creature takes damage");
}

#[test]
fn cli_cone_without_an_anchor_exits_with_usage() {
    let scratch = Scratch::new("cone-no-anchor");
    scratch.quick(10);
    let output = scratch.run(&["cast", "Repro Caster", "burning-hands"]);
    assert!(!output.status.success(), "a cone needs an aim anchor");
    assert_eq!(output.status.code(), Some(1));
    let error = stderr(&output);
    assert!(error.contains("is a cone from the caster"), "{error}");
    assert!(error.contains("name a creature to aim at"), "{error}");
    assert!(
        error.contains("cast \"Repro Caster\" burning-hands"),
        "{error}"
    );
    assert_eq!(scratch.hp("Repro Caster"), 40);
    assert_eq!(scratch.hp("Foe"), 50);
}
