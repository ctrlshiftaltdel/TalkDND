//! B2a-4c CLI contracts: `cast --ring` / `--side` / `--facing`
//! (`docs/SPELLCASTING.md` §11.5; Z-54, Z-55).
//!
//! Synthetic content only. CLI-level so every assertion lands on an observable
//! result: exit code, stdout/stderr or the on-disk state.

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
            "combat-sim-zone-wall-{label}-{}-{n}",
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

    fn quick(&self) {
        assert_success(
            &self.run(&[
                "quick",
                "--foe",
                "test-foe",
                "--party",
                "test-caster",
                "--distance",
                "10",
            ]),
            "quick",
        );
        assert_success(
            &self.run(&["init", "--set", "Caster=20", "--set", "Foe=10"]),
            "init",
        );
    }

    fn state_json(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(self.state()).expect("state file"))
            .expect("state JSON")
    }

    fn zones(&self) -> Vec<Value> {
        self.state_json()["zones"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    fn zone_list_json(&self) -> Vec<Value> {
        let output = self.run(&["zone", "list", "--json"]);
        assert_success(&output, "zone list --json");
        serde_json::from_slice(&output.stdout).expect("zone list JSON")
    }

    fn slot_current(&self) -> i64 {
        self.state_json()["combatants"]
            .as_array()
            .expect("combatants")
            .iter()
            .find(|combatant| combatant["name"] == "Caster")
            .expect("Caster")["resources"]["spell-slot-1"]["current"]
            .as_i64()
            .expect("slot current")
    }

    /// Advance to `name`'s next turn (never the current one).
    fn advance_to(&self, name: &str) {
        assert_success(&self.run(&["next"]), "next");
        for _ in 0..8 {
            let text = stdout(&self.run(&["status"]));
            if text.contains(&format!("{name}'s turn")) {
                return;
            }
            assert_success(&self.run(&["next"]), "next");
        }
        panic!("could not reach {name}'s turn");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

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

const FIXTURE: &str = r#"
abilities:
  - id: test-wall-cli
    name: Test Wall CLI
    tags: [spell]
    activation: free
    cost: {resource: spell-slot-1, amount: 1}
    slot_level: 1
    range: 60
    target: {type: zone}
    area: {shape: line, radius: 60}
    concentration: false
    duration: {minutes: 1}
    effects: []
    zone:
      area: {shape: line, radius: 60}
      ring_diameter_ft: 20
      height_ft: 20
      triggers: {}
    spell:
      level: 1
      school: conjuration
      casting_time: {amount: 1, unit: action}
      components: {verbal: true}
  - id: test-sphere-cli
    name: Test Sphere CLI
    tags: [spell]
    activation: free
    cost: {resource: spell-slot-1, amount: 1}
    slot_level: 1
    range: 60
    target: {type: zone}
    area: {shape: sphere, radius: 10}
    concentration: false
    duration: {minutes: 1}
    effects: []
    zone:
      area: {shape: sphere, radius: 10}
      triggers: {}
    spell:
      level: 1
      school: conjuration
      casting_time: {amount: 1, unit: action}
      components: {verbal: true}
creatures:
  - id: test-caster
    name: Caster
    kind: monster
    side: party
    hp: 40
    ac: 14
    abilities: {str: 10, dex: 12, con: 14, int: 16, wis: 12, cha: 12}
    spellcasting: {ability: int, attack: 5, dc: 13}
    resources:
      spell-slot-1: {max: 6, recharge: long}
    actions:
      - {ref: test-wall-cli}
      - {ref: test-sphere-cli}
  - id: test-foe
    name: Foe
    kind: monster
    side: enemy
    hp: 50
    ac: 12
    abilities: {str: 10, dex: 10, con: 10, int: 10, wis: 10, cha: 10}
"#;

#[test]
fn z54_z55_cli_flags_reach_the_zone_and_non_line_shapes_fail_cleanly() {
    let scratch = Scratch::new("flags");
    scratch.quick();

    // --facing and --side reach the created zone.
    assert_success(
        &scratch.run(&[
            "cast",
            "Caster",
            "test-wall-cli",
            "Foe",
            "--facing",
            "east",
            "--side",
            "near",
        ]),
        "cast --facing east --side near",
    );
    let zones = scratch.zones();
    assert_eq!(zones.len(), 1, "{zones:?}");
    assert_eq!(zones[0]["side"], "near", "{zones:?}");
    assert_eq!(zones[0]["origin"]["facing"], "east", "{zones:?}");

    // --ring turns the same line zone into a ring wall.
    scratch.advance_to("Caster");
    assert_success(
        &scratch.run(&["cast", "Caster", "test-wall-cli", "Foe", "--ring"]),
        "cast --ring",
    );
    let zones = scratch.zones();
    assert_eq!(zones.len(), 2, "{zones:?}");
    assert_eq!(zones[1]["geometry"]["ring"], true, "{zones:?}");
    assert_eq!(
        zones[1]["geometry"]["length_ft"], 20,
        "ring_diameter_ft is the ring diameter: {zones:?}"
    );
    let listed = scratch.zone_list_json();
    assert_eq!(
        listed[1]["size_ft"], 20,
        "zone list reports the ring diameter as size: {listed:?}"
    );
    assert_eq!(
        zones[0]["geometry"]["length_ft"], 60,
        "the straight wall still uses area.radius: {zones:?}"
    );

    // A non-line zone rejects --ring with zero side effects.
    scratch.advance_to("Caster");
    let before_slot = scratch.slot_current();
    let before_zones = scratch.zones().len();
    let output = scratch.run(&["cast", "Caster", "test-sphere-cli", "Foe", "--ring"]);
    assert!(!output.status.success(), "--ring on a sphere must fail");
    assert!(
        stderr(&output).contains("line") || stdout(&output).contains("line"),
        "stderr:\n{}\nstdout:\n{}",
        stderr(&output),
        stdout(&output)
    );
    assert_eq!(scratch.slot_current(), before_slot);
    assert_eq!(scratch.zones().len(), before_zones);
}
