//! B2a-2c: the manual-settlement gate only asks whether the engine settles
//! anything (`docs/SPELLCASTING.md` §11.5, DEC-B2-20; Z-50).
//!
//! The gate is evaluated only when `manual_confirmation` is `Some(..)`; CLI
//! invocations pass `Some(false)` without `--confirm-manual`, while the
//! `None` library path bypasses it. Every assertion here therefore goes
//! through the service (`confirm_manual: Some(false)`) or a CLI process.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::schema::{Ability, Creature, Effect, Encounter, Scene};
use combat_sim::content::{ContentRegistry, ContentSource, ContentSources};
use combat_sim::service::{self, CastRequest, Context};
use combat_sim::state::{EncounterState, NewEncounter};
use serde_json::{json, Value};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "combat-sim-manual-gate-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn write(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.dir.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create fixture parent");
        }
        fs::write(&path, text).expect("write fixture");
        path
    }

    fn manifest(&self) -> PathBuf {
        self.dir.join("campaign.yaml")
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

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic manual-gate content should deserialize")
}

fn run_cli(state: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_combat-sim"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .arg("--state")
        .arg(state)
        .args(args)
        .output()
        .expect("failed to run combat-sim")
}

fn any_line(lines: &[String], needle: &str) -> bool {
    lines.iter().any(|line| line.contains(needle))
}

// ---------------------------------------------------------------------------
// Synthetic matrix (Z-50)
// ---------------------------------------------------------------------------

fn spell_block(level: u8) -> Value {
    json!({
        "level": level,
        "school": "conjuration",
        "casting_time": {"amount": 1, "unit": "action"},
        "components": {"verbal": true}
    })
}

fn zone_save() -> Value {
    json!({
        "save": {
            "ability": "wis",
            "dc": "{spell_dc}",
            "half": true,
            "on_fail": [{"damage": {"dice": "2d6", "type": "radiant"}}]
        }
    })
}

fn zone_manual_ability(id: &str, effects: Value) -> Value {
    let area = json!({"shape": "emanation", "radius": 15});
    json!({
        "id": id,
        "name": id,
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": "spell-slot-1", "amount": 1},
        "slot_level": 1,
        "range": 0,
        "target": {"type": "self"},
        "area": area,
        "concentration": false,
        "duration": {"minutes": 1},
        "effects": effects,
        "zone": {
            "area": area,
            "follow_caster": true,
            "triggers": {
                "on_enter": [zone_save()],
                "on_turn_start": [zone_save()]
            }
        },
        "manual": "Zone clause the engine does not settle.",
        "spell": {
            "level": 1,
            "school": "conjuration",
            "casting_time": {"amount": 1, "unit": "action"},
            "components": {"verbal": true},
            "upcast": {"text": "higher", "dice_by_level": {"2": "3d6"}}
        }
    })
}

/// A zone spell whose only settling automation is one trigger list, so each
/// clause of `has_automated_effects` is observable on its own.
fn single_trigger_ability(id: &str, triggers: Value) -> Value {
    let area = json!({"shape": "sphere", "radius": 10});
    json!({
        "id": id,
        "name": id,
        "tags": ["spell"],
        "activation": "action",
        "cost": {"resource": "spell-slot-1", "amount": 1},
        "slot_level": 1,
        "range": 60,
        "target": {"type": "zone"},
        "area": area,
        "concentration": false,
        "duration": {"minutes": 1},
        "effects": [],
        "zone": {
            "area": area,
            "triggers": triggers
        },
        "manual": "Zone clause the engine does not settle.",
        "spell": spell_block(1)
    })
}

fn synthetic_content() -> Value {
    json!({
        "abilities": [
            zone_manual_ability("test-zone-manual", json!([])),
            zone_manual_ability("test-zone-note-manual", json!([{"note": "test zone note"}])),
            single_trigger_ability(
                "test-zone-appear-only",
                json!({"on_appear": [zone_save()]})
            ),
            single_trigger_ability(
                "test-zone-enter-only",
                json!({"on_enter": [zone_save()]})
            ),
            single_trigger_ability(
                "test-zone-move-only",
                json!({"on_move": {"per_feet": 5, "effects": [zone_save()]}})
            ),
            single_trigger_ability(
                "test-zone-turn-start-only",
                json!({"on_turn_start": [zone_save()]})
            ),
            single_trigger_ability(
                "test-zone-turn-end-only",
                json!({"on_turn_end": [zone_save()]})
            ),
            {
                "id": "test-note-only",
                "name": "test-note-only",
                "tags": ["spell"],
                "activation": "action",
                "cost": {"resource": "spell-slot-1", "amount": 1},
                "slot_level": 1,
                "target": {"type": "self"},
                "effects": [{"note": "test note only"}],
                "spell": spell_block(1)
            },
            {
                "id": "test-empty-manual",
                "name": "test-empty-manual",
                "tags": ["spell"],
                "activation": "action",
                "cost": {"resource": "spell-slot-1", "amount": 1},
                "slot_level": 1,
                "target": {"type": "self"},
                "effects": [],
                "manual": "Nothing here is automated.",
                "spell": spell_block(1)
            },
            {
                "id": "test-upcast-unmodelled",
                "name": "test-upcast-unmodelled",
                "tags": ["spell"],
                "activation": "action",
                "cost": {"resource": "spell-slot-1", "amount": 1},
                "slot_level": 1,
                "range": 30,
                "target": {"type": "creature", "side": "enemy", "count": 1},
                "effects": [{"damage": {"dice": "1d8", "type": "force"}}],
                "spell": spell_block(1)
            },
            {
                "id": "test-auto-manual",
                "name": "test-auto-manual",
                "tags": ["spell"],
                "activation": "action",
                "cost": {"resource": "spell-slot-1", "amount": 1},
                "slot_level": 1,
                "range": 60,
                "target": {"type": "creature", "side": "enemy", "count": 1},
                "effects": [{"damage": {"dice": "2d6", "type": "fire"}}],
                "manual": "Objects in the area may catch fire.",
                "spell": spell_block(1)
            },
            {
                "id": "test-creature-manual",
                "name": "test-creature-manual",
                "activation": "action",
                "target": {"type": "self"},
                "effects": [],
                "manual": "A non-spell ability with a DM clause."
            }
        ],
        "scenes": [{
            "id": "gate-grid",
            "name": "Gate Grid",
            "mode": "grid",
            "zones": [{"id": "floor"}],
            "grid": {
                "cell": 5,
                "legend": {".": {}},
                "rows": [
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "....................",
                    "...................."
                ]
            }
        }],
        "creatures": [
            {
                "id": "caster",
                "name": "Caster",
                "kind": "pc",
                "side": "party",
                "level": 5,
                "ac": 14,
                "hp": 40,
                "speed": {"walk": 30},
                "init_bonus": 5,
                "prof": 3,
                "abilities": {"str": 10, "dex": 12, "con": 14, "int": 16, "wis": 16, "cha": 10},
                "spellcasting": {"ability": "int", "attack": 7, "dc": 15},
                "resources": {
                    "spell-slot-1": {"max": 4, "recharge": "long"},
                    "spell-slot-2": {"max": 3, "recharge": "long"}
                },
                "actions": [
                    {"ref": "test-zone-manual"},
                    {"ref": "test-zone-note-manual"},
                    {"ref": "test-zone-appear-only"},
                    {"ref": "test-zone-enter-only"},
                    {"ref": "test-zone-move-only"},
                    {"ref": "test-zone-turn-start-only"},
                    {"ref": "test-zone-turn-end-only"},
                    {"ref": "test-note-only"},
                    {"ref": "test-empty-manual"},
                    {"ref": "test-upcast-unmodelled"},
                    {"ref": "test-auto-manual"},
                    {"ref": "test-creature-manual"}
                ]
            },
            {
                "id": "goblin",
                "name": "Goblin",
                "kind": "monster",
                "side": "enemy",
                "ac": 13,
                "hp": 30,
                "speed": {"walk": 30},
                "init_bonus": 2,
                "abilities": {"str": 10, "dex": 12, "con": 10, "int": 10, "wis": 10, "cha": 10}
            }
        ],
        "encounters": [{
            "id": "gate-fight",
            "name": "Gate Fight",
            "scene": "gate-grid",
            "party_zone": "floor",
            "members": [
                {"creature": "caster", "name": "Caster", "pos": [5, 5]},
                {"creature": "goblin", "name": "Goblin", "pos": [8, 5]}
            ]
        }]
    })
}

fn synthetic_sources(scratch: &Scratch) -> ContentSources {
    scratch.write(
        "campaign.yaml",
        "name: Manual Gate Fixtures\nruleset: \"5e-srd\"\nlibrary: [library]\nstate_dir: save/combat\n",
    );
    scratch.write(
        "library/all.json",
        &serde_json::to_string_pretty(&synthetic_content()).expect("serialize synthetic content"),
    );
    ContentSources {
        campaign: Some(scratch.manifest()),
        ..ContentSources::default()
    }
}

fn synthetic_state(scratch: &Scratch, sources: &ContentSources) -> PathBuf {
    let registry = sources.load().expect("synthetic content loads");
    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "gate-fight".to_string(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("synthetic encounter builds");
    let caster = state.find_index("Caster").expect("Caster");
    let goblin = state.find_index("Goblin").expect("Goblin");
    state.round = 1;
    state.initiative = vec![caster, goblin];
    state.turn = 0;
    let path = scratch.dir.join("save/combat/gate.state.json");
    fs::create_dir_all(path.parent().unwrap()).expect("create state dir");
    state.save(&path).expect("save synthetic state");
    path
}

fn synthetic_fixture(label: &str) -> (Scratch, PathBuf, Context) {
    let scratch = Scratch::new(label);
    let sources = synthetic_sources(&scratch);
    let path = synthetic_state(&scratch, &sources);
    let ctx = Context {
        sources,
        state: Some(path.clone()),
        save: Some(scratch.dir.join("save")),
        seed: Some(11),
        player: false,
    };
    (scratch, path, ctx)
}

fn cast_request(
    ability: &str,
    targets: &[&str],
    slot: Option<i32>,
    confirm_manual: Option<bool>,
) -> CastRequest {
    CastRequest {
        who: "Caster".to_string(),
        ability: ability.to_string(),
        targets: targets.iter().map(|target| target.to_string()).collect(),
        option: None,
        slot,
        amount: None,
        metamagic: None,
        material: None,
        ignore_components: false,
        confirm_manual,
        adv: false,
        dis: false,
        no_reactions: false,
        nonlethal: false,
        force: false,
        exempt: Vec::new(),
        unanchored: false,
        ring: false,
        side: None,
        facing: None,
        no_legendary_resist: false,
        use_legendary_resist: false,
        sustain: false,
        scroll: false,
    }
}

fn load_state(path: &Path) -> EncounterState {
    EncounterState::load(path).expect("load encounter state")
}

#[test]
fn z50_zone_with_automated_triggers_and_manual_casts_without_confirmation() {
    for ability in ["test-zone-manual", "test-zone-note-manual"] {
        let (scratch, path, ctx) = synthetic_fixture(ability);
        let response = service::cast(&ctx, cast_request(ability, &[], None, Some(false)))
            .unwrap_or_else(|error| panic!("{ability}: {error}"));

        assert!(
            any_line(&response.lines, "MANUAL:"),
            "{ability} keeps the manual reminder: {:?}",
            response.lines
        );
        assert!(
            !any_line(&response.lines, "MANUAL CONFIRMED:"),
            "{ability} was not gated: {:?}",
            response.lines
        );
        let state = load_state(&path);
        assert_eq!(
            state.zones[0].manual.as_deref(),
            Some("Zone clause the engine does not settle."),
            "{ability} carries its manual text into the zone"
        );
        drop(scratch);
    }
}

#[test]
fn z50_each_zone_trigger_list_counts_as_automation() {
    for ability in [
        "test-zone-appear-only",
        "test-zone-enter-only",
        "test-zone-move-only",
        "test-zone-turn-start-only",
        "test-zone-turn-end-only",
    ] {
        let (scratch, _path, ctx) = synthetic_fixture(ability);
        let response = service::cast(&ctx, cast_request(ability, &["Goblin"], None, Some(false)))
            .unwrap_or_else(|error| panic!("{ability}: {error}"));
        assert!(
            any_line(&response.lines, "MANUAL:"),
            "{ability} keeps the manual reminder: {:?}",
            response.lines
        );
        assert!(
            !any_line(&response.lines, "MANUAL CONFIRMED:"),
            "{ability} was not gated: {:?}",
            response.lines
        );
        drop(scratch);
    }
}

#[test]
fn z50_spells_with_nothing_automated_still_need_confirmation() {
    for (ability, manual_text) in [
        ("test-note-only", None),
        ("test-empty-manual", Some("Nothing here is automated.")),
    ] {
        let (scratch, path, ctx) = synthetic_fixture(ability);
        let before = fs::read(&path).expect("read state bytes");
        let error = service::cast(&ctx, cast_request(ability, &[], None, Some(false)))
            .expect_err("a spell with nothing automated is still gated");
        let error_text = error.to_string();
        assert!(
            error_text.contains("needs manual settlement"),
            "{error_text}"
        );
        assert!(error_text.contains("--confirm-manual"), "{error_text}");
        assert_eq!(
            fs::read(&path).expect("read state bytes"),
            before,
            "{ability} rejection leaves the state file untouched"
        );

        let response = service::cast(&ctx, cast_request(ability, &[], None, Some(true)))
            .unwrap_or_else(|error| panic!("{ability} confirmed: {error}"));
        assert!(
            any_line(&response.lines, "MANUAL CONFIRMED:"),
            "{ability} confirmed cast says so: {:?}",
            response.lines
        );
        if let Some(text) = manual_text {
            assert!(
                any_line(&response.lines, &format!("MANUAL: {text}")),
                "{ability} logs its manual text: {:?}",
                response.lines
            );
        }
        drop(scratch);
    }
}

#[test]
fn z50_upcast_without_a_dice_table_still_needs_confirmation() {
    let (scratch, path, ctx) = synthetic_fixture("upcast");
    let before = fs::read(&path).expect("read state bytes");
    let error = service::cast(
        &ctx,
        cast_request("test-upcast-unmodelled", &["Goblin"], Some(2), Some(false)),
    )
    .expect_err("an upcast without dice is still gated");
    assert!(
        error.to_string().contains("needs manual settlement"),
        "{error}"
    );
    assert_eq!(
        fs::read(&path).expect("read state bytes"),
        before,
        "the rejection leaves the state file untouched"
    );

    let response = service::cast(
        &ctx,
        cast_request("test-upcast-unmodelled", &["Goblin"], Some(2), Some(true)),
    )
    .expect("confirmed upcast resolves");
    assert!(
        any_line(&response.lines, "MANUAL CONFIRMED:"),
        "{:?}",
        response.lines
    );
    drop(scratch);
}

#[test]
fn z50_automated_instant_damage_with_manual_casts_without_confirmation() {
    let (scratch, _path, ctx) = synthetic_fixture("auto-manual");
    let response = service::cast(
        &ctx,
        cast_request("test-auto-manual", &["Goblin"], None, Some(false)),
    )
    .expect("automated damage + manual text is not gated");
    assert!(any_line(&response.lines, "MANUAL:"), "{:?}", response.lines);
    assert!(
        !any_line(&response.lines, "MANUAL CONFIRMED:"),
        "{:?}",
        response.lines
    );
    drop(scratch);
}

#[test]
fn z50_non_spell_ability_with_manual_is_not_gated() {
    let (scratch, _path, ctx) = synthetic_fixture("creature-manual");
    let response = service::cast(
        &ctx,
        cast_request("test-creature-manual", &[], None, Some(false)),
    )
    .expect("a non-spell ability never goes through this gate");
    assert!(
        !any_line(&response.lines, "MANUAL CONFIRMED:"),
        "{:?}",
        response.lines
    );
    drop(scratch);
}

#[test]
fn z50_cli_without_the_flag_behaves_like_some_false() {
    let (scratch, path, _ctx) = synthetic_fixture("cli-cast");
    let accepted = run_cli(&path, &["cast", "Caster", "test-auto-manual", "Goblin"]);
    assert!(
        accepted.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout(&accepted),
        stderr(&accepted)
    );
    assert!(
        stdout(&accepted).contains("MANUAL:"),
        "{}",
        stdout(&accepted)
    );
    assert!(
        !stdout(&accepted).contains("MANUAL CONFIRMED:"),
        "{}",
        stdout(&accepted)
    );
    drop(scratch);

    let (scratch, path, _ctx) = synthetic_fixture("cli-cast-refused");
    let before = fs::read(&path).expect("read state bytes");
    let refused = run_cli(&path, &["cast", "Caster", "test-note-only"]);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("needs manual settlement"),
        "{}",
        stderr(&refused)
    );
    assert!(
        stderr(&refused).contains("--confirm-manual"),
        "{}",
        stderr(&refused)
    );
    assert_eq!(
        fs::read(&path).expect("read state bytes"),
        before,
        "the CLI refusal writes nothing"
    );
    let confirmed = run_cli(
        &path,
        &["cast", "Caster", "test-note-only", "--confirm-manual"],
    );
    assert!(
        confirmed.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout(&confirmed),
        stderr(&confirmed)
    );
    assert!(
        stdout(&confirmed).contains("MANUAL CONFIRMED:"),
        "{}",
        stdout(&confirmed)
    );
    drop(scratch);
}

#[test]
fn z50_ready_ability_uses_the_automated_effect_rule() {
    for (label, ability, extra) in [
        ("ready-zone", "test-zone-manual", Vec::new()),
        ("ready-auto", "test-auto-manual", vec!["--target", "Goblin"]),
    ] {
        let (scratch, path, _ctx) = synthetic_fixture(label);
        let mut args = vec![
            "ready",
            "Caster",
            "--trigger",
            "the door opens",
            "--ability",
            ability,
        ];
        args.extend(extra);
        let output = run_cli(&path, &args);
        assert!(
            output.status.success(),
            "{ability} ready failed\nstdout:\n{}\nstderr:\n{}",
            stdout(&output),
            stderr(&output)
        );
        assert!(!stdout(&output).contains("MANUAL CONFIRMED:"));
        drop(scratch);
    }

    let (scratch, path, _ctx) = synthetic_fixture("ready-refused");
    let before = fs::read(&path).expect("read state bytes");
    let refused = run_cli(
        &path,
        &[
            "ready",
            "Caster",
            "--trigger",
            "the door opens",
            "--ability",
            "test-note-only",
        ],
    );
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("needs manual settlement"),
        "{}",
        stderr(&refused)
    );
    assert_eq!(
        fs::read(&path).expect("read state bytes"),
        before,
        "a refused ready writes nothing"
    );
    drop(scratch);
}

// ---------------------------------------------------------------------------
// Real content (Z-50, second half)
// ---------------------------------------------------------------------------

fn real_manifest(ruleset: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/fixtures/rulesets/real-{ruleset}.yaml"))
}

fn real_source() -> ContentSource {
    ContentSource::new("synthetic-manual-gate", None)
}

fn real_registry(ruleset: &str) -> ContentRegistry {
    ContentSources {
        campaign: Some(real_manifest(ruleset)),
        ..ContentSources::default()
    }
    .load()
    .expect("load real ruleset")
}

/// One real-rule caster with the given spell prepared, on a grid scene so a
/// point-centred or self-origin area can aim at the foe.
fn real_state(ruleset: &str, spell_id: &str) -> EncounterState {
    let mut reg = real_registry(ruleset);
    let scene: Scene = from_value(json!({
        "id": "gate-grid-real",
        "name": "Gate Grid Real",
        "mode": "grid",
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": [
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "....................",
                "...................."
            ]
        }
    }));
    reg.scenes.insert(scene.id.clone(), scene, real_source());

    let resources: Value = json!({
        "spell-slot-1": {"max": 4, "recharge": "long"},
        "spell-slot-2": {"max": 4, "recharge": "long"},
        "spell-slot-3": {"max": 4, "recharge": "long"},
        "spell-slot-4": {"max": 4, "recharge": "long"},
        "spell-slot-5": {"max": 4, "recharge": "long"},
        "spell-slot-6": {"max": 4, "recharge": "long"},
        "spell-slot-7": {"max": 4, "recharge": "long"},
        "spell-slot-8": {"max": 4, "recharge": "long"},
        "spell-slot-9": {"max": 4, "recharge": "long"}
    });
    let caster: Creature = from_value(json!({
        "id": "gate-caster",
        "name": "Caster",
        "kind": "pc",
        "side": "party",
        "level": 17,
        "ac": 14,
        "hp": 80,
        "speed": {"walk": 30},
        "init_bonus": 5,
        "prof": 4,
        "abilities": {"str": 10, "dex": 12, "con": 14, "int": 12, "wis": 18, "cha": 12},
        "spellcasting": {"ability": "wis", "attack": 8, "dc": 16},
        "resources": resources,
        "actions": [{"ref": spell_id}]
    }));
    reg.creatures
        .insert(caster.id.clone(), caster, real_source());
    let ally: Creature = from_value(json!({
        "id": "gate-ally",
        "name": "Ally",
        "kind": "pc",
        "side": "party",
        "hp": 30,
        "ac": 13,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
    }));
    reg.creatures.insert(ally.id.clone(), ally, real_source());
    let foe: Creature = from_value(json!({
        "id": "gate-foe",
        "name": "Foe",
        "kind": "monster",
        "side": "enemy",
        "hp": 60,
        "ac": 12,
        "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
    }));
    reg.creatures.insert(foe.id.clone(), foe, real_source());

    let encounter: Encounter = from_value(json!({
        "id": "gate-real-fight",
        "name": "Gate Real Fight",
        "scene": "gate-grid-real",
        "party_zone": "floor",
        "members": [
            {"creature": "gate-caster", "name": "Caster", "pos": [5, 5]},
            {"creature": "gate-ally", "name": "Ally", "pos": [4, 5]},
            {"creature": "gate-foe", "name": "Foe", "pos": [8, 5]}
        ]
    }));
    reg.encounters
        .insert(encounter.id.clone(), encounter, real_source());

    let mut state = EncounterState::from_encounter(
        reg,
        &NewEncounter {
            encounter: "gate-real-fight".to_string(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("real caster encounter builds");
    state.round = 1;
    state.initiative = vec![0, 1, 2];
    state.turn = 0;
    state
}

fn real_case(label: &str, ruleset: &str, spell_id: &str, targets: &[&str]) {
    let scratch = Scratch::new(label);
    let path = scratch.dir.join("gate.state.json");
    real_state(ruleset, spell_id)
        .save(&path)
        .expect("save real caster state");
    let ctx = Context {
        sources: ContentSources::default(),
        state: Some(path.clone()),
        save: None,
        seed: Some(23),
        player: false,
    };

    let response = service::cast(&ctx, cast_request(spell_id, targets, None, Some(false)))
        .unwrap_or_else(|error| panic!("{ruleset} {spell_id}: {error}"));
    assert!(
        any_line(&response.lines, "MANUAL:"),
        "{ruleset} {spell_id} keeps the MANUAL reminder: {:?}",
        response.lines
    );
    assert!(
        !any_line(&response.lines, "MANUAL CONFIRMED:"),
        "{ruleset} {spell_id} is not gated: {:?}",
        response.lines
    );
    drop(scratch);
}

#[test]
fn z50_real_2014_automated_spells_with_manual_cast_without_confirmation() {
    for (spell, targets) in [
        ("sanctuary", &["Ally"][..]),
        ("heal", &["Ally"][..]),
        ("mass-cure-wounds", &["Ally"][..]),
        ("mass-heal", &["Ally"][..]),
    ] {
        real_case("real-2014", "2014", spell, targets);
    }
}

#[test]
fn z50_real_2024_automated_spells_with_manual_cast_without_confirmation() {
    for (spell, targets) in [
        ("sanctuary", &["Ally"][..]),
        ("burning-hands", &["Foe"][..]),
        ("fireball", &["Foe"][..]),
        ("lightning-bolt", &["Foe"][..]),
        ("thunderwave", &["Foe"][..]),
    ] {
        real_case("real-2024", "2024", spell, targets);
    }
}

/// `prayer-of-healing` (10 minutes) and `regenerate` (1 minute) cannot go
/// through the cast entry in combat; only their data shape is asserted here.
/// Neither is cast through the engine in this test.
#[test]
fn z50_real_long_casting_spells_still_carry_automation_and_manual_text() {
    let registry = real_registry("2014");
    for id in ["prayer-of-healing", "regenerate"] {
        let ability = registry
            .abilities
            .get(id)
            .unwrap_or_else(|| panic!("2014 `{id}` must exist"));
        assert!(
            ability
                .effects
                .iter()
                .any(|effect| !matches!(effect, Effect::Note(_))),
            "`{id}` keeps an automated effect"
        );
        assert!(
            ability.manual.is_some(),
            "`{id}` keeps its non-automated clause text"
        );
    }
}

#[test]
fn z50_real_detect_magic_is_still_refused_without_confirmation() {
    for (label, ruleset) in [("detect-magic-2014", "2014"), ("detect-magic-2024", "2024")] {
        let scratch = Scratch::new(label);
        let path = scratch.dir.join("gate.state.json");
        real_state(ruleset, "detect-magic")
            .save(&path)
            .expect("save real caster state");
        let ctx = Context {
            sources: ContentSources::default(),
            state: Some(path.clone()),
            save: None,
            seed: Some(23),
            player: false,
        };
        let before = fs::read(&path).expect("read state bytes");
        let error = service::cast(&ctx, cast_request("detect-magic", &[], None, Some(false)))
            .expect_err("detect-magic settles nothing in the engine");
        assert!(
            error.to_string().contains("needs manual settlement"),
            "{ruleset}: {error}"
        );
        assert_eq!(
            fs::read(&path).expect("read state bytes"),
            before,
            "{ruleset} detect-magic rejection writes nothing"
        );
        drop(scratch);
    }
}

#[test]
fn z50_real_data_layer_still_lists_both_halves_for_the_eleven_entries() {
    // The data layer behind the eleven affected entries: each one has at least
    // one non-Note effect and a manual text. This pins DEC-B2-20's inventory
    // even where the cast entry cannot reach the spell.
    for (ruleset, ids) in [
        (
            "2014",
            &[
                "sanctuary",
                "heal",
                "mass-cure-wounds",
                "mass-heal",
                "prayer-of-healing",
                "regenerate",
            ][..],
        ),
        (
            "2024",
            &[
                "sanctuary",
                "burning-hands",
                "fireball",
                "lightning-bolt",
                "thunderwave",
            ][..],
        ),
    ] {
        let registry = real_registry(ruleset);
        for id in ids {
            let ability: &Ability = registry
                .abilities
                .get(id)
                .unwrap_or_else(|| panic!("{ruleset} `{id}` must exist"));
            assert!(
                ability
                    .effects
                    .iter()
                    .any(|effect| !matches!(effect, Effect::Note(_))),
                "{ruleset} `{id}` must keep an automated effect"
            );
            assert!(
                ability.manual.is_some(),
                "{ruleset} `{id}` must keep its manual text"
            );
        }
    }
}
