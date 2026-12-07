//! B2a-4a CLI projection: `zone list`, `zone remove` and the `status` zone
//! rows (`docs/SPELLCASTING.md` §11.5; Z-19, Z-44, Z-45).
//!
//! Synthetic content only. CLI-level so the checks observe exit codes, stdout,
//! stderr and the on-disk state bytes.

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
            "combat-sim-zone-cli-{label}-{}-{n}",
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
        let output = self.run(&[
            "quick",
            "--foe",
            "test-foe",
            "--party",
            "test-masked-caster",
            "--distance",
            "10",
        ]);
        assert_success(&output, "quick");
        let output = self.run(&["init", "--set", "Masked Caster=20", "--set", "Foe=10"]);
        assert_success(&output, "init");
    }

    fn json(&self, args: &[&str]) -> Value {
        let output = self.run(args);
        assert_success(&output, &args.join(" "));
        serde_json::from_slice(&output.stdout).expect("JSON output")
    }

    fn log_lines(&self) -> Vec<String> {
        let text = fs::read_to_string(self.state()).expect("state file");
        let value: Value = serde_json::from_str(&text).expect("state JSON");
        value["log"]
            .as_array()
            .expect("state log")
            .iter()
            .map(|line| line.as_str().expect("log line").to_string())
            .collect()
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
  - id: test-zone-alpha
    name: Test Zone Alpha
    tags: [spell]
    activation: free
    range: 0
    target: {type: self}
    area: {shape: emanation, radius: 15}
    concentration: false
    duration: {minutes: 1}
    effects: []
    zone:
      area: {shape: emanation, radius: 15}
      follow_caster: true
      tags: [speed_halved, difficult_terrain]
      triggers: {}
  - id: test-zone-beta
    name: Test Zone Beta
    tags: [spell]
    activation: free
    range: 0
    target: {type: self}
    area: {shape: emanation, radius: 10}
    concentration: false
    duration: {minutes: 1}
    effects: []
    zone:
      area: {shape: emanation, radius: 10}
      follow_caster: true
      triggers: {}
  - id: test-conc-zone
    name: Test Conc Zone
    tags: [spell]
    activation: action
    cost: {resource: spell-slot-1, amount: 1}
    slot_level: 1
    range: 60
    target: {type: zone}
    area: {shape: sphere, radius: 10}
    concentration: true
    duration: {minutes: 1}
    effects: []
    zone:
      area: {shape: sphere, radius: 10}
      triggers:
        on_leave:
          - remove_condition: {condition: test-snared}
    spell:
      level: 1
      school: conjuration
      casting_time: {amount: 1, unit: action}
      components: {verbal: true}
conditions:
  - id: test-snared
creatures:
  - id: test-masked-caster
    name: Masked Caster
    kind: monster
    side: party
    hp: 40
    ac: 14
    abilities: {str: 10, dex: 12, con: 14, int: 16, wis: 12, cha: 12}
    spellcasting: {ability: int, attack: 5, dc: 13}
    resources:
      spell-slot-1: {max: 2, recharge: long}
    actions:
      - {ref: test-zone-alpha}
      - {ref: test-zone-beta}
      - {ref: test-conc-zone}
  - id: test-foe
    name: Foe
    kind: monster
    side: enemy
    hp: 50
    ac: 12
    abilities: {str: 10, dex: 10, con: 10, int: 10, wis: 10, cha: 10}
"#;

fn zone_text_lines(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| line.starts_with("Zone "))
        .map(str::to_string)
        .collect()
}

#[test]
fn z19_status_text_and_json_zones_agree() {
    let scratch = Scratch::new("z19");
    scratch.quick();
    let output = scratch.run(&["cast", "Masked Caster", "test-zone-alpha"]);
    assert_success(&output, "cast");

    let status = scratch.json(&["status", "--json"]);
    let zones = status["zones"].as_array().expect("zones array");
    assert_eq!(zones.len(), 1, "{status}");
    let zone = &zones[0];
    assert_eq!(zone["ability"], "test-zone-alpha");
    assert_eq!(zone["shape"], "emanation");
    assert_eq!(zone["size_ft"], 15);
    assert_eq!(zone["remaining_rounds"], 10);

    let text = stdout(&scratch.run(&["status"]));
    let lines = zone_text_lines(&text);
    assert_eq!(lines.len(), 1, "{text}");
    assert!(lines[0].contains("test-zone-alpha"), "{}", lines[0]);
    assert!(lines[0].contains("(emanation 15 ft)"), "{}", lines[0]);
    assert!(lines[0].contains("— 10r"), "{}", lines[0]);

    // An encounter without zones omits the JSON key and prints no text row.
    let empty = Scratch::new("z19-empty");
    empty.quick();
    let status = empty.json(&["status", "--json"]);
    assert!(status.get("zones").is_none(), "{status}");
    let text = stdout(&empty.run(&["status"]));
    assert!(zone_text_lines(&text).is_empty(), "{text}");
}

#[test]
fn z45_zone_list_and_status_share_one_projection() {
    let scratch = Scratch::new("z45");
    scratch.quick();
    // Insertion order is beta then alpha; both views must sort by id.
    assert_success(
        &scratch.run(&["cast", "Masked Caster", "test-zone-beta"]),
        "cast beta",
    );
    assert_success(
        &scratch.run(&["cast", "Masked Caster", "test-zone-alpha"]),
        "cast alpha",
    );

    let list_json = scratch.json(&["zone", "list", "--json"]);
    let status_json = scratch.json(&["status", "--json"]);
    assert_eq!(
        list_json, status_json["zones"],
        "zone list --json and status --json zones are the same array"
    );
    let ids: Vec<&str> = list_json
        .as_array()
        .unwrap()
        .iter()
        .map(|zone| zone["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 2);
    assert!(ids[0].starts_with("test-zone-alpha-"), "{ids:?}");
    assert!(ids[1].starts_with("test-zone-beta-"), "{ids:?}");
    assert!(
        ids.windows(2).all(|pair| pair[0] < pair[1]),
        "ids are sorted: {ids:?}"
    );

    let list_text = zone_text_lines(&stdout(&scratch.run(&["zone", "list"])));
    let status_text = zone_text_lines(&stdout(&scratch.run(&["status"])));
    assert_eq!(list_text.len(), 2, "{list_text:?}");
    assert_eq!(
        list_text, status_text,
        "status and zone list print identical rows"
    );
    assert!(
        list_text[0].contains("[speed halved, difficult terrain]"),
        "{}",
        list_text[0]
    );
    assert!(
        list_json.as_array().unwrap()[0]["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tag| tag == "speed_halved"),
        "{list_json}"
    );
    for line in &list_text {
        assert!(!line.contains("DC "), "zone rows never print a DC: {line}");
    }

    // Empty encounter: no rows, `[]`, and no `zones` key.
    let empty = Scratch::new("z45-empty");
    empty.quick();
    assert!(zone_text_lines(&stdout(&empty.run(&["zone", "list"]))).is_empty());
    assert_eq!(stdout(&empty.run(&["zone", "list", "--json"])).trim(), "[]");
    assert!(empty.json(&["status", "--json"]).get("zones").is_none());
}

#[test]
fn z45_multiline_manual_stays_one_text_row_and_json_verbatim() {
    let scratch = Scratch::new("z45-manual");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Masked Caster", "test-zone-alpha"]),
        "cast",
    );
    let mut state: Value =
        serde_json::from_str(&fs::read_to_string(scratch.state()).expect("state")).expect("JSON");
    let manual = "line one\n  line two\tline three";
    state["zones"][0]["manual"] = Value::String(manual.to_string());
    fs::write(
        scratch.state(),
        serde_json::to_string_pretty(&state).expect("serialize state"),
    )
    .expect("write state");

    let list_text = stdout(&scratch.run(&["zone", "list"]));
    let list_lines = zone_text_lines(&list_text);
    assert_eq!(list_lines.len(), 1, "no extra physical row: {list_text}");
    assert!(
        list_lines[0].contains("| manual: line one line two line three"),
        "the clause is folded: {}",
        list_lines[0]
    );
    assert_eq!(
        list_text
            .lines()
            .filter(|line| line.contains("line two"))
            .count(),
        1,
        "the second physical line does not leak: {list_text}"
    );

    let status_text = stdout(&scratch.run(&["status"]));
    let status_lines = zone_text_lines(&status_text);
    assert_eq!(status_lines, list_lines, "status and zone list agree");

    let list_json = scratch.json(&["zone", "list", "--json"]);
    assert_eq!(list_json[0]["manual"], manual, "JSON keeps the newlines");
    let status_json = scratch.json(&["status", "--json"]);
    assert_eq!(status_json["zones"][0]["manual"], manual);
}

#[test]
fn z45_player_masks_zone_origin_with_the_combatant_alias() {
    let scratch = Scratch::new("z45-player");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Masked Caster", "test-zone-alpha"]),
        "cast caster-origin zone",
    );
    assert_success(
        &scratch.run(&["cast", "Masked Caster", "test-conc-zone", "Foe"]),
        "cast fixed-origin zone",
    );

    // The fixed zone really is positional, so its origin must stay verbatim.
    let dm = scratch.json(&["status", "--json"]);
    let fixed_origin = dm["zones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|zone| zone["ability"] == "test-conc-zone")
        .expect("fixed zone")["origin"]
        .as_str()
        .expect("fixed origin")
        .to_string();
    assert!(fixed_origin.starts_with('('), "{dm}");

    let status = scratch.json(&["status", "--json", "--player"]);
    let combatant = &status["combatants"][0];
    let alias = combatant["name"].as_str().expect("masked combatant name");
    assert_ne!(alias, "Masked Caster", "{status}");
    let zones = status["zones"].as_array().expect("zones");
    for zone in zones {
        if zone["ability"] == "test-conc-zone" {
            assert_eq!(
                zone["origin"], fixed_origin,
                "a fixed origin is never masked"
            );
        } else {
            assert_eq!(
                zone["origin"], alias,
                "zone origin uses the same alias as combatants[].name"
            );
        }
    }
    let list = scratch.json(&["zone", "list", "--json", "--player"]);
    for zone in list.as_array().unwrap() {
        if zone["ability"] == "test-conc-zone" {
            assert_eq!(zone["origin"], fixed_origin, "{list}");
        } else {
            assert_eq!(zone["origin"], alias, "{list}");
        }
    }
    let text = stdout(&scratch.run(&["zone", "list", "--player"]));
    assert!(!text.contains("Masked Caster"), "{text}");
    assert!(text.contains(alias), "{text}");
    assert!(text.contains(&fixed_origin), "{text}");
}

#[test]
fn z44_zone_remove_unknown_id_refuses_without_writing() {
    let scratch = Scratch::new("z44-unknown");
    scratch.quick();
    let before = fs::read(scratch.state()).expect("state bytes");

    let output = scratch.run(&["zone", "remove", "test-missing-1"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let error = stderr(&output);
    assert!(
        error.contains("unknown zone `test-missing-1`; run `zone list`"),
        "{error}"
    );
    assert_eq!(
        fs::read(scratch.state()).expect("state bytes"),
        before,
        "a refused removal writes nothing"
    );
}

#[test]
fn z44_zone_remove_fires_on_leave_and_ends_concentration() {
    let scratch = Scratch::new("z44-remove");
    scratch.quick();
    assert_success(
        &scratch.run(&["cast", "Masked Caster", "test-zone-alpha"]),
        "cast alpha",
    );
    assert_success(
        &scratch.run(&["cast", "Masked Caster", "test-conc-zone", "Foe"]),
        "cast concentration zone",
    );
    assert_success(
        &scratch.run(&["condition", "add", "Foe", "test-snared"]),
        "condition add",
    );

    let zones = scratch.json(&["zone", "list", "--json"]);
    let alpha = zones
        .as_array()
        .unwrap()
        .iter()
        .find(|zone| zone["ability"] == "test-zone-alpha")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let conc = zones
        .as_array()
        .unwrap()
        .iter()
        .find(|zone| zone["ability"] == "test-conc-zone")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Removing the non-concentration zone leaves concentration alone.
    assert_success(&scratch.run(&["zone", "remove", &alpha]), "remove alpha");
    let status = scratch.json(&["status", "--json"]);
    assert_eq!(status["zones"].as_array().unwrap().len(), 1, "{status}");
    assert!(caster_concentrating(&status), "{status}");
    assert!(foe_has_condition(&status, "test-snared"), "{status}");

    // Removing the concentration zone ends the source's concentration and
    // fires the current member's `on_leave`.
    assert_success(&scratch.run(&["zone", "remove", &conc]), "remove conc");
    let status = scratch.json(&["status", "--json"]);
    assert!(
        status.get("zones").is_none(),
        "no zone left, so the key is omitted: {status}"
    );
    assert!(!caster_concentrating(&status), "{status}");
    assert!(!foe_has_condition(&status, "test-snared"), "{status}");

    let log = scratch.log_lines();
    assert!(
        log.iter()
            .any(|line| line == &format!("ZONE EXPIRED: {alpha} (test-zone-alpha) (removed)")),
        "{log:?}"
    );
    assert!(
        log.iter()
            .any(|line| line == &format!("ZONE EXPIRED: {conc} (test-conc-zone) (removed)")),
        "{log:?}"
    );
}

fn caster_concentrating(status: &Value) -> bool {
    status["combatants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|combatant| combatant["side"] == "party")
        .expect("party combatant")["concentrating"]
        .as_bool()
        .unwrap()
}

fn foe_has_condition(status: &Value, condition: &str) -> bool {
    status["combatants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|combatant| combatant["side"] == "enemy")
        .expect("enemy combatant")["conditions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["id"] == condition)
}
