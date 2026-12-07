//! B2a-4b CLI contracts: `zone move`, `zone escape` and `cast --unanchored`
//! (`docs/SPELLCASTING.md` §11.5; Z-6, Z-7, Z-46, Z-47, Z-48, Z-51).
//!
//! Synthetic content only. CLI-level so every assertion lands on an observable
//! result: exit code, stdout, stderr or the on-disk state bytes.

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
            "combat-sim-zone-control-{label}-{}-{n}",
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

    fn json(&self, args: &[&str]) -> Value {
        let output = self.run(args);
        assert_success(&output, &args.join(" "));
        serde_json::from_slice(&output.stdout).expect("JSON output")
    }

    fn state_json(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(self.state()).expect("state file"))
            .expect("state JSON")
    }

    fn write_state(&self, state: &Value) {
        fs::write(
            self.state(),
            serde_json::to_string_pretty(state).expect("serialize state"),
        )
        .expect("write state");
    }

    fn log_lines(&self) -> Vec<String> {
        let value = self.state_json();
        value["log"]
            .as_array()
            .expect("state log")
            .iter()
            .map(|line| line.as_str().expect("log line").to_string())
            .collect()
    }

    /// Advance to `name`'s *next* turn (never the current one).
    fn advance_to(&self, name: &str) {
        assert_success(&self.run(&["next"]), "next");
        let round_trip = 64;
        let mut last = String::new();
        for _ in 0..round_trip {
            let text = stdout(&self.run(&["status"]));
            if text.contains(&format!("{name}'s turn")) {
                return;
            }
            last = text;
            assert_success(&self.run(&["next"]), "next");
        }
        panic!("could not reach {name}'s turn; last status:\n{last}");
    }

    fn zone_id(&self, ability: &str) -> String {
        let zones = self.json(&["zone", "list", "--json"]);
        zones
            .as_array()
            .expect("zones array")
            .iter()
            .find(|zone| zone["ability"] == ability)
            .unwrap_or_else(|| panic!("no zone for {ability}: {zones}"))["id"]
            .as_str()
            .expect("zone id")
            .to_string()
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
  - id: test-field
    name: Test Field
    tags: [spell]
    activation: free
    cost: {resource: spell-slot-1, amount: 1}
    slot_level: 1
    range: 60
    target: {type: zone}
    area: {shape: sphere, radius: 5}
    concentration: false
    duration: {minutes: 10}
    effects: []
    zone:
      area: {shape: sphere, radius: 5}
      move: {activation: action, max_ft: 60}
      escape: {condition: test-snared, skill: athletics, activation: action}
      triggers:
        on_enter:
          - apply_condition: {condition: test-snared}
        on_leave:
          - remove_condition: {condition: test-snared}
    spell:
      level: 1
      school: conjuration
      casting_time: {amount: 1, unit: action}
      components: {verbal: true}
  - id: test-enter-field
    name: Test Field Enter
    tags: [spell]
    activation: free
    cost: {resource: spell-slot-1, amount: 1}
    slot_level: 1
    range: 60
    target: {type: zone}
    area: {shape: sphere, radius: 5}
    concentration: false
    duration: {minutes: 10}
    effects: []
    zone:
      area: {shape: sphere, radius: 5}
      enter_on_moved_into: true
      move: {activation: action, max_ft: 60}
      triggers:
        on_enter:
          - apply_condition: {condition: test-snared}
        on_leave:
          - remove_condition: {condition: test-snared}
    spell:
      level: 1
      school: conjuration
      casting_time: {amount: 1, unit: action}
      components: {verbal: true}
  - id: test-aura
    name: Test Aura
    tags: [spell]
    activation: free
    cost: {resource: spell-slot-1, amount: 1}
    slot_level: 1
    range: 0
    target: {type: self}
    area: {shape: emanation, radius: 10}
    concentration: false
    duration: {minutes: 10}
    effects: []
    zone:
      area: {shape: emanation, radius: 10}
      follow_caster: true
      triggers: {}
    spell:
      level: 1
      school: conjuration
      casting_time: {amount: 1, unit: action}
      components: {verbal: true}
  - id: test-unmovable
    name: Test Unmovable
    tags: [spell]
    activation: free
    cost: {resource: spell-slot-1, amount: 1}
    slot_level: 1
    range: 60
    target: {type: zone}
    area: {shape: sphere, radius: 5}
    concentration: false
    duration: {minutes: 10}
    effects: []
    zone:
      area: {shape: sphere, radius: 5}
      triggers: {}
    spell:
      level: 1
      school: conjuration
      casting_time: {amount: 1, unit: action}
      components: {verbal: true}
  - id: test-bolt
    name: Test Bolt
    tags: [spell]
    activation: action
    cost: {resource: spell-slot-1, amount: 1}
    slot_level: 1
    range: 0
    target: {type: self}
    concentration: false
    effects:
      - damage: {dice: "1d6", type: fire}
    spell:
      level: 1
      school: evocation
      casting_time: {amount: 1, unit: action}
      components: {verbal: true}
conditions:
  - id: test-snared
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
      - {ref: test-field}
      - {ref: test-enter-field}
      - {ref: test-aura}
      - {ref: test-unmovable}
      - {ref: test-bolt}
  - id: test-foe
    name: Foe
    kind: monster
    side: enemy
    hp: 50
    ac: 12
    abilities: {str: 10, dex: 10, con: 10, int: 10, wis: 10, cha: 10}
    skills: {athletics: 5}
"#;

fn zone_field<'a>(state: &'a Value, ability: &str) -> &'a Value {
    state["zones"]
        .as_array()
        .expect("zones")
        .iter()
        .find(|zone| zone["ability"] == ability)
        .unwrap_or_else(|| panic!("no zone {ability}: {state}"))
}

fn combatant<'a>(state: &'a Value, name: &str) -> &'a Value {
    state["combatants"]
        .as_array()
        .expect("combatants")
        .iter()
        .find(|combatant| combatant["name"] == name)
        .unwrap_or_else(|| panic!("no combatant {name}: {state}"))
}

fn has_condition(state: &Value, name: &str, condition: &str) -> bool {
    combatant(state, name)["conditions"]
        .as_array()
        .expect("conditions")
        .iter()
        .any(|entry| entry["condition"] == condition)
}

fn spell_slot(state: &Value) -> i64 {
    combatant(state, "Caster")["resources"]["spell-slot-1"]["current"]
        .as_i64()
        .expect("slot current")
}

/// Mutable access to one combatant's condition list by name.
fn set_action_available(state: &mut Value, name: &str) {
    let combatant = state["combatants"]
        .as_array_mut()
        .expect("combatants")
        .iter_mut()
        .find(|combatant| combatant["name"] == name)
        .unwrap_or_else(|| panic!("no combatant {name}"));
    combatant["action_used"] = Value::Bool(false);
    combatant["bonus_action_used"] = Value::Bool(false);
}

// ---------------------------------------------------------------------------
// Z-6 / Z-7: the positive path and the distance limit.
// ---------------------------------------------------------------------------

#[test]
fn z6_zone_move_pays_activation_moves_origin_and_sweeps() {
    let scratch = Scratch::new("z6");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Caster", "test-enter-field", "8,5"]),
        "cast",
    );
    let id = scratch.zone_id("test-enter-field");
    scratch.advance_to("Caster");
    // Round 2: Caster moves the zone onto Foe and pays one action.
    assert_success(&scratch.run(&["zone", "move", &id, "2,0"]), "zone move");

    let state = scratch.state_json();
    let origin = &zone_field(&state, "test-enter-field")["origin"];
    assert_eq!(origin["kind"], "fixed", "{origin}");
    assert_eq!(origin["position"]["x"], 2, "{origin}");
    assert_eq!(origin["position"]["y"], 0, "{origin}");
    assert_eq!(combatant(&state, "Caster")["action_used"], true);
    assert!(
        has_condition(&state, "Foe", "test-snared"),
        "enter_on_moved_into sweeps Foe: {state}"
    );
    let log = scratch.log_lines();
    assert!(
        log.iter()
            .any(|line| line == &format!("ZONE MOVED: {id} (test-enter-field) to 2,0 (30 ft)")),
        "move is logged with the distance: {log:?}"
    );

    // Z-6 on_leave: the next turn moves the zone away and Foe leaves.
    scratch.advance_to("Caster");
    assert_success(&scratch.run(&["zone", "move", &id, "8,5"]), "move away");
    let state = scratch.state_json();
    assert!(
        !has_condition(&state, "Foe", "test-snared"),
        "leaving the zone triggers on_leave: {state}"
    );
}

#[test]
fn z7_z46_over_distance_is_refused_without_side_effects() {
    let scratch = Scratch::new("z7");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Caster", "test-field", "8,5"]),
        "cast",
    );
    let id = scratch.zone_id("test-field");
    scratch.advance_to("Caster");
    let before = fs::read(scratch.state()).expect("state bytes");

    let output = scratch.run(&["zone", "move", &id, "80,80"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let error = stderr(&output);
    assert!(error.contains("can move at most 60 ft"), "{error}");
    assert!(error.contains("ft away"), "{error}");
    assert_eq!(
        fs::read(scratch.state()).expect("state bytes"),
        before,
        "an over-distance move writes nothing"
    );
    assert!(!stdout(&output).contains("ZONE MOVED"));
}

// ---------------------------------------------------------------------------
// Z-46: every rejection keeps the state byte-identical.
// ---------------------------------------------------------------------------

fn refuse_move(scratch: &Scratch, id: &str, destination: &str, extra: &[&str], needle: &str) {
    let before = fs::read(scratch.state()).expect("state bytes");
    let mut args = vec!["zone", "move", id, destination];
    args.extend_from_slice(extra);
    let output = scratch.run(&args);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains(needle),
        "expected `{needle}` in {}\nstdout:\n{}",
        stderr(&output),
        stdout(&output)
    );
    assert!(!stdout(&output).contains("ZONE MOVED"));
    assert_eq!(
        fs::read(scratch.state()).expect("state bytes"),
        before,
        "a refused move writes nothing"
    );
}

#[test]
fn z46_move_refuses_followed_unmovable_sourceless_and_same_destination() {
    // Followed emanation: it moves with its source.
    let scratch = Scratch::new("z46-follow");
    scratch.quick();
    assert_success(&scratch.run(&["cast", "Caster", "test-aura"]), "cast aura");
    let id = scratch.zone_id("test-aura");
    refuse_move(&scratch, &id, "5,5", &[], "follows its source");

    // No `zone.move` on the ability.
    let scratch = Scratch::new("z46-unmovable");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Caster", "test-unmovable", "8,5"]),
        "cast unmovable",
    );
    let id = scratch.zone_id("test-unmovable");
    refuse_move(&scratch, &id, "5,5", &[], "has no `zone.move`");

    // No source at all: point the DM at `zone remove`.
    let scratch = Scratch::new("z46-source");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Caster", "test-field", "8,5"]),
        "cast",
    );
    let id = scratch.zone_id("test-field");
    let mut state = scratch.state_json();
    for zone in state["zones"].as_array_mut().expect("zones") {
        zone["source"] = Value::Null;
    }
    scratch.write_state(&state);
    refuse_move(&scratch, &id, "5,5", &[], "has no source");

    // Same destination as the current origin.
    let scratch = Scratch::new("z46-same");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Caster", "test-field", "8,5"]),
        "cast",
    );
    let id = scratch.zone_id("test-field");
    scratch.advance_to("Caster");
    refuse_move(&scratch, &id, "8,5", &[], "is already at 8,5");
}

#[test]
fn z46_move_turn_gate_force_warns_and_spends_an_action_once() {
    let scratch = Scratch::new("z46-turn");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Caster", "test-field", "8,5"]),
        "cast",
    );
    let id = scratch.zone_id("test-field");
    scratch.advance_to("Caster");
    assert_success(&scratch.run(&["next"]), "next"); // Foe's turn
    let before = fs::read(scratch.state()).expect("state bytes");
    let output = scratch.run(&["zone", "move", &id, "6,5"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("cannot move zone"),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        fs::read(scratch.state()).expect("state bytes"),
        before,
        "an out-of-turn move writes nothing"
    );

    // `--force` only waives the turn gate and logs a WARNING.
    assert_success(
        &scratch.run(&["zone", "move", &id, "6,5", "--force"]),
        "forced move",
    );
    let log = scratch.log_lines();
    assert!(
        log.iter()
            .any(|line| line.contains("WARNING: Caster acts out of turn")),
        "{log:?}"
    );
    assert!(
        log.iter().any(|line| line.contains("ZONE MOVED")),
        "{log:?}"
    );

    // The forced move already spent Caster's action; a second move this turn
    // is refused with zero side effects.
    let before = fs::read(scratch.state()).expect("state bytes");
    let output = scratch.run(&["zone", "move", &id, "6,4", "--force"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("already used an action"),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        fs::read(scratch.state()).expect("state bytes"),
        before,
        "an unaffordable move writes nothing"
    );
}

// ---------------------------------------------------------------------------
// Z-51: no move on the creation round, not even with `--force`.
// ---------------------------------------------------------------------------

#[test]
fn z51_zone_move_is_refused_on_the_creation_round() {
    let scratch = Scratch::new("z51");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Caster", "test-field", "8,5"]),
        "cast",
    );
    let id = scratch.zone_id("test-field");
    refuse_move(
        &scratch,
        &id,
        "6,5",
        &[],
        &format!("`{id}` was created this round; move it on a later turn of Caster"),
    );
    refuse_move(&scratch, &id, "6,5", &["--force"], "was created this round");

    // The next turn of the source succeeds.
    scratch.advance_to("Caster");
    assert_success(
        &scratch.run(&["zone", "move", &id, "6,5"]),
        "next turn move",
    );
    assert!(scratch
        .log_lines()
        .iter()
        .any(|line| line.contains("ZONE MOVED")));
}

// ---------------------------------------------------------------------------
// Z-47: `cast --unanchored`.
// ---------------------------------------------------------------------------

#[test]
fn z47_unanchored_cast_has_one_round_and_collapses_next_turn() {
    let scratch = Scratch::new("z47");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Caster", "test-field", "8,5", "--unanchored"]),
        "unanchored cast",
    );
    let id = scratch.zone_id("test-field");
    let state = scratch.state_json();
    let zone = zone_field(&state, "test-field");
    assert_eq!(zone["anchored"], false, "{zone}");
    assert_eq!(zone["remaining_rounds"], 1, "{zone}");
    let log = scratch.log_lines();
    assert!(
        log.iter().any(|line| line.contains(
            "(unanchored: collapses at the start of Caster's next turn)"
        )),
        "{log:?}"
    );

    // The caster's next turn starts: the zone is gone with the collapsed reason.
    scratch.advance_to("Caster");
    let state = scratch.state_json();
    assert!(
        state["zones"]
            .as_array()
            .map(|zones| zones.is_empty())
            .unwrap_or(true),
        "the unanchored zone collapsed: {state}"
    );
    let log = scratch.log_lines();
    assert!(
        log.iter()
            .any(|line| line
                == &format!("ZONE EXPIRED: {id} (test-field) (collapsed: not anchored)")),
        "{log:?}"
    );
}

#[test]
fn z47_unanchored_is_only_for_zones_and_spends_nothing_on_refusal() {
    let scratch = Scratch::new("z47-refuse");
    scratch.quick();
    let before = scratch.state_json();
    let slots = spell_slot(&before);
    let output = scratch.run(&["cast", "Caster", "test-bolt", "--unanchored"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("`--unanchored` is only valid for zone abilities"),
        "{}",
        stderr(&output)
    );
    let after = scratch.state_json();
    assert_eq!(spell_slot(&after), slots, "a refused cast spends no slot");
    assert_eq!(combatant(&after, "Caster")["action_used"], false);

    // The same cast without the flag is anchored with the full duration.
    assert_success(
        &scratch.run(&["cast", "Caster", "test-field", "8,5"]),
        "plain cast",
    );
    let state = scratch.state_json();
    let zone = zone_field(&state, "test-field");
    assert_eq!(zone["anchored"], true, "{zone}");
    assert_eq!(zone["remaining_rounds"], 100, "{zone}");
}

// ---------------------------------------------------------------------------
// Z-48: `zone escape`.
// ---------------------------------------------------------------------------

/// Find a seed where Foe's Athletics check succeeds or fails against DC 13.
fn escape_seed(scratch: &Scratch, id: &str, want_success: bool) -> u64 {
    for seed in 0..40u64 {
        // Each probe needs a fresh action and the condition in place; the
        // escape itself may have removed it on a success.
        let mut state = scratch.state_json();
        set_action_available(&mut state, "Foe");
        scratch.write_state(&state);
        assert_success(
            &scratch.run(&["condition", "add", "Foe", "test-snared"]),
            "probe condition",
        );
        let output = scratch.run(&[
            "--seed",
            &seed.to_string(),
            "zone",
            "escape",
            id,
            "Foe",
            "--force",
        ]);
        let text = stdout(&output) + &stderr(&output);
        let success = text.contains("PASS");
        assert!(
            text.contains("PASS") || text.contains("FAIL"),
            "probe did not settle a check: {text}"
        );
        if want_success == success {
            let mut state = scratch.state_json();
            set_action_available(&mut state, "Foe");
            scratch.write_state(&state);
            let _ = scratch.run(&["condition", "remove", "Foe", "test-snared"]);
            return seed;
        }
    }
    panic!("no escape seed found for success={want_success}");
}

#[test]
fn z48_escape_settles_success_and_failure_and_pays_the_action() {
    let scratch = Scratch::new("z48");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Caster", "test-field", "8,5"]),
        "cast",
    );
    let id = scratch.zone_id("test-field");

    let success_seed = escape_seed(&scratch, &id, true);
    assert_success(
        &scratch.run(&["condition", "add", "Foe", "test-snared"]),
        "add condition",
    );
    assert_success(&scratch.run(&["next"]), "to Foe");
    assert_success(
        &scratch.run(&[
            "--seed",
            &success_seed.to_string(),
            "zone",
            "escape",
            &id,
            "Foe",
        ]),
        "successful escape",
    );
    let state = scratch.state_json();
    assert!(
        !has_condition(&state, "Foe", "test-snared"),
        "a successful escape removes the condition: {state}"
    );
    assert_eq!(combatant(&state, "Foe")["action_used"], true);
    let log = scratch.log_lines();
    assert!(
        log.iter()
            .any(|line| line.contains("Foe athletics check:") && line.contains("PASS")),
        "{log:?}"
    );

    // Failure keeps the condition but still spends the action.
    let fail_seed = escape_seed(&scratch, &id, false);
    assert_success(
        &scratch.run(&["condition", "add", "Foe", "test-snared"]),
        "add condition",
    );
    let mut state = scratch.state_json();
    set_action_available(&mut state, "Foe");
    scratch.write_state(&state);
    assert_success(
        &scratch.run(&[
            "--seed",
            &fail_seed.to_string(),
            "zone",
            "escape",
            &id,
            "Foe",
            "--force",
        ]),
        "failed escape",
    );
    let state = scratch.state_json();
    assert!(
        has_condition(&state, "Foe", "test-snared"),
        "a failed escape keeps the condition: {state}"
    );
    assert_eq!(combatant(&state, "Foe")["action_used"], true);
}

#[test]
fn z48_escape_refuses_missing_condition_escape_block_and_dc() {
    // The creature does not carry the escape condition.
    let scratch = Scratch::new("z48-condition");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Caster", "test-field", "8,5"]),
        "cast",
    );
    let id = scratch.zone_id("test-field");
    let before = fs::read(scratch.state()).expect("state bytes");
    let output = scratch.run(&["zone", "escape", &id, "Foe"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("does not have test-snared"),
        "{}",
        stderr(&output)
    );
    assert_eq!(fs::read(scratch.state()).expect("bytes"), before);

    // The ability has no `escape` block.
    let scratch = Scratch::new("z48-noescape");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Caster", "test-unmovable", "8,5"]),
        "cast",
    );
    let id = scratch.zone_id("test-unmovable");
    assert_success(
        &scratch.run(&["condition", "add", "Foe", "test-snared"]),
        "add condition",
    );
    let before = fs::read(scratch.state()).expect("state bytes");
    let output = scratch.run(&["zone", "escape", &id, "Foe"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("has no `zone.escape`"),
        "{}",
        stderr(&output)
    );
    assert_eq!(fs::read(scratch.state()).expect("bytes"), before);

    // No DC recorded on the zone.
    let scratch = Scratch::new("z48-nodc");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Caster", "test-field", "8,5"]),
        "cast",
    );
    let id = scratch.zone_id("test-field");
    assert_success(
        &scratch.run(&["condition", "add", "Foe", "test-snared"]),
        "add condition",
    );
    let mut state = scratch.state_json();
    for zone in state["zones"].as_array_mut().expect("zones") {
        zone["dc"] = Value::Null;
    }
    scratch.write_state(&state);
    let before = fs::read(scratch.state()).expect("state bytes");
    let output = scratch.run(&["zone", "escape", &id, "Foe"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("has no DC recorded"),
        "{}",
        stderr(&output)
    );
    assert_eq!(fs::read(scratch.state()).expect("bytes"), before);
}

/// Z-48: the escape check replays byte-identically from the same state and
/// `--seed` (the `Effect::Check` + `dc_override` path, not `z20`'s zone
/// triggers).
#[test]
fn z48_same_seed_replays_the_escape_byte_identically() {
    let scratch = Scratch::new("z48-replay");
    scratch.quick();
    // Put the zone on Foe's cell so it is a member before the roll.
    assert_success(
        &scratch.run(&["cast", "Caster", "test-field", "2,0"]),
        "cast",
    );
    let id = scratch.zone_id("test-field");
    let seed = escape_seed(&scratch, &id, true);

    // Deterministic starting point: Foe in the zone, carrying the condition,
    // Foe's turn, both actions available.
    assert_success(
        &scratch.run(&["condition", "add", "Foe", "test-snared"]),
        "add condition",
    );
    assert_success(&scratch.run(&["next"]), "to Foe");
    let state0 = fs::read(scratch.state()).expect("state bytes");

    let seed_text = seed.to_string();
    let run_once = || {
        fs::write(scratch.state(), &state0).expect("restore state0");
        let output = scratch.run(&["--seed", &seed_text, "zone", "escape", &id, "Foe"]);
        let after = fs::read(scratch.state()).expect("state bytes after");
        (output, after)
    };
    let (first, after_first) = run_once();
    let (second, after_second) = run_once();

    assert_success(&first, "first escape");
    assert_success(&second, "second escape");
    assert_eq!(
        first.status.code(),
        second.status.code(),
        "exit codes agree"
    );
    assert_eq!(stdout(&first), stdout(&second), "stdout is identical");
    assert_eq!(stderr(&first), stderr(&second), "stderr is identical");
    assert!(
        stdout(&first).contains("PASS"),
        "the fixed seed succeeds: {}",
        stdout(&first)
    );
    assert_eq!(after_first, after_second, "final state bytes are identical");

    let first_state: Value = serde_json::from_slice(&after_first).expect("first state JSON");
    let final_state: Value = serde_json::from_slice(&after_second).expect("final state JSON");
    assert_eq!(
        first_state["log"], final_state["log"],
        "the log sequence is byte-identical"
    );
    assert!(
        final_state["log"]
            .as_array()
            .expect("log")
            .iter()
            .any(|line| line.as_str().is_some_and(|line| {
                line.contains("Foe athletics check:") && line.contains("PASS")
            })),
        "the replay settled the same check: {}",
        final_state["log"]
    );
    assert!(
        !has_condition(&final_state, "Foe", "test-snared"),
        "the successful escape removed the condition: {final_state}"
    );
    assert_eq!(combatant(&final_state, "Foe")["action_used"], true);
}
