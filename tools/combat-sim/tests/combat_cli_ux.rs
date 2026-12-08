//! Regression tests for the combat CLI UX fixes: `quick --distance`, encounter
//! close output, status vitality markers, missing-campaign hints, `party sync`
//! usage, full-HP short rests, defensive-reaction recaps and opportunity-attack
//! unarmed damage.
//!
//! Synthetic content only: no player books, real saves or DM secrets.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::schema::Recharge;
use combat_sim::content::ContentSources;
use combat_sim::dice::DiceRng;
use combat_sim::engine::{
    self, AddConditionOptions, AttackOptions, MoveTarget, RestKind, UnarmedOptions,
};
use combat_sim::party::Member;
use combat_sim::state::{AddSpec, EncounterState, NewEncounter, ResourceState};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("combat-sim-ux-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("library")).expect("create scratch content");
        Self { dir }
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create fixture parent");
        }
        fs::write(&path, text).expect("write fixture");
        path
    }

    fn manifest(&self) -> PathBuf {
        self.dir.join("manifest.yaml")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[derive(Debug, Default)]
struct ScriptedRng {
    values: Vec<u32>,
    next: usize,
}

impl ScriptedRng {
    fn new(values: &[u32]) -> Self {
        Self {
            values: values.to_vec(),
            next: 0,
        }
    }
}

impl DiceRng for ScriptedRng {
    fn roll_die(&mut self, sides: u32) -> u32 {
        let value = self
            .values
            .get(self.next)
            .copied()
            .unwrap_or_else(|| panic!("scripted RNG ran out while rolling d{sides}"));
        self.next += 1;
        assert!(
            value <= sides,
            "scripted value {value} does not fit on d{sides}"
        );
        value
    }
}

fn content_yaml(_edition: &str) -> String {
    // Both SRD editions use 1 + Strength modifier for an unarmed strike.
    let damage = "1+{str}";
    format!(
        r#"rules:
  dying_conditions: [unconscious]
  combat_actions:
    unarmed_strike:
      ability: str
      proficient: true
      damage: "{damage}"
      type: bludgeoning
      reach: 5

conditions:
  - id: unconscious
  - id: prone
  - id: guarded-ux
    modifiers:
      - {{applies: ac, effect: bonus, value: 2}}

abilities:
  - id: barrier
    name: Barrier Reaction
    activation: reaction
    target: {{type: self}}
    cost: {{resource: ward, amount: 1}}
    triggers:
      - on: on_hit_taken
        reaction: true
        effects:
          - apply_condition: {{condition: guarded-ux, to: self, duration: {{until: start_of_source_next_turn}}}}

scenes:
  - id: zones
    name: Zones
    mode: zones
    zones:
      - {{id: alpha}}
      - {{id: beta}}
    edges:
      - {{a: alpha, b: beta, distance: 5}}

creatures:
  - id: hero
    name: Hero
    kind: pc
    side: party
    ac: 12
    hp: 12
    speed: {{walk: 30}}
    init_bonus: 2
    prof: 2
    abilities: {{str: 16, dex: 12, con: 12, int: 10, wis: 10, cha: 10}}
    attacks:
      - {{id: unarmed, name: Unarmed Strike, kind: melee, ability: str, to_hit: 5, damage: [{{dice: "4", type: bludgeoning}}], reach: 5}}
  - id: ally
    name: Ally
    kind: npc
    side: party
    ac: 12
    hp: 10
    speed: {{walk: 30}}
    init_bonus: 1
    prof: 2
    abilities: {{str: 12, dex: 12, con: 12, int: 10, wis: 10, cha: 10}}
    attacks:
      - {{id: unarmed, name: Unarmed Strike, kind: melee, ability: str, to_hit: 3, damage: [{{dice: "3", type: bludgeoning}}], reach: 5}}
  - id: dummy
    name: Dummy
    kind: monster
    side: enemy
    ac: 12
    hp: 11
    speed: {{walk: 30}}
    init_bonus: 0
    prof: 2
    abilities: {{str: 10, dex: 10, con: 10, int: 8, wis: 8, cha: 8}}
    attacks:
      - {{id: slam, name: Slam, kind: melee, ability: str, to_hit: 2, damage: [{{dice: "1d6", type: bludgeoning}}], reach: 5}}
  - id: puncher
    name: Puncher
    kind: monster
    side: enemy
    ac: 10
    hp: 20
    speed: {{walk: 30}}
    init_bonus: 0
    prof: 2
    abilities: {{str: 16, dex: 12, con: 12, int: 8, wis: 8, cha: 8}}
    attacks:
      - {{id: unarmed, name: Unarmed Strike, kind: melee, ability: str, to_hit: 5, damage: [{{dice: "4", type: bludgeoning}}], reach: 5}}
  - id: warden
    name: Warden
    kind: npc
    side: party
    ac: 14
    hp: 20
    speed: {{walk: 30}}
    init_bonus: 1
    prof: 2
    abilities: {{str: 12, dex: 12, con: 12, int: 10, wis: 10, cha: 10}}
    resources:
      ward: {{max: 1, recharge: long}}
    actions:
      - {{ref: barrier}}

encounters:
  - id: zones-fight
    name: Zones Fight
    scene: zones
    party_zone: alpha
    members:
      - {{creature: dummy, zone: beta}}
      - {{creature: puncher, zone: beta}}
  - id: duel
    name: Duel
    scene: zones
    party_zone: alpha
    members: []
  - id: melee-fight
    name: Melee Fight
    scene: zones
    party_zone: alpha
    members:
      - {{creature: dummy, zone: alpha}}
  - id: reaction-fight
    name: Reaction Fight
    scene: zones
    party_zone: alpha
    members:
      - {{creature: puncher, zone: alpha}}
"#
    )
}

fn campaign(edition: &str) -> Scratch {
    let scratch = Scratch::new(edition);
    scratch.write(
        "manifest.yaml",
        &format!("name: UX Fixture {edition}\nruleset: \"{edition}\"\nlibrary: [library]\n"),
    );
    scratch.write("library/all.yaml", &content_yaml(edition));
    scratch
}

fn registry(edition: &str) -> (Scratch, combat_sim::content::ContentRegistry) {
    let scratch = campaign(edition);
    let registry = ContentSources {
        campaign: Some(scratch.manifest()),
        ..ContentSources::default()
    }
    .load()
    .expect("UX fixture content should load");
    (scratch, registry)
}

fn state_for(
    edition: &str,
    encounter: &str,
    party: &[&str],
    adds: &[(&str, &str)],
) -> EncounterState {
    let (_scratch, registry) = registry(edition);
    EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: encounter.to_string(),
            party: party.iter().map(|id| id.to_string()).collect(),
            party_zone: None,
            adds: adds
                .iter()
                .map(|(creature, zone)| AddSpec {
                    creature: creature.to_string(),
                    count: 1,
                    zone: Some(zone.to_string()),
                })
                .collect(),
            in_lair: false,
        },
    )
    .expect("synthetic encounter should build")
}

fn index(state: &EncounterState, name: &str) -> usize {
    state.find_index(name).expect("combatant exists")
}

fn run(campaign: &Path, state: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_combat-sim"))
        .arg("--campaign")
        .arg(campaign)
        .arg("--state")
        .arg(state)
        .args(args)
        .output()
        .expect("failed to run combat-sim")
}

fn run_raw(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_combat-sim"))
        .current_dir(dir)
        .env_remove("COMBAT_SIM_CAMPAIGN")
        .args(args)
        .output()
        .expect("failed to run combat-sim")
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

// ---------------------------------------------------------------------------
// 1. `quick --distance`
// ---------------------------------------------------------------------------

#[test]
fn quick_distance_is_exact_grid_spacing() {
    for (distance, row) in [(30, "n.....f"), (5, "nf"), (0, "nf")] {
        let yaml = combat_sim::cli::quick_yaml(&["dummy".into()], distance, "bright").unwrap();
        assert!(
            yaml.contains(&format!("- \"{row}\"")),
            "distance {distance}: {yaml}"
        );
    }

    let scratch = campaign("2024");
    let state = scratch.dir.join("q30.state.json");
    assert_success(
        &run(
            &scratch.manifest(),
            &state,
            &[
                "quick",
                "--foe",
                "dummy",
                "--party",
                "hero",
                "--distance",
                "30",
                "--seed",
                "1",
            ],
        ),
        "quick at 30 ft",
    );
    let status = run(&scratch.manifest(), &state, &["status"]);
    assert_success(&status, "status after quick");
    assert!(
        stdout(&status).contains("far (6,0)"),
        "30 ft puts the foe at x=6:\n{}",
        stdout(&status)
    );

    let near = scratch.dir.join("q5.state.json");
    assert_success(
        &run(
            &scratch.manifest(),
            &near,
            &[
                "quick",
                "--foe",
                "dummy",
                "--party",
                "hero",
                "--distance",
                "5",
                "--seed",
                "1",
            ],
        ),
        "quick at 5 ft",
    );
    let status = run(&scratch.manifest(), &near, &["status"]);
    assert_success(&status, "status after quick at 5 ft");
    assert!(
        stdout(&status).contains("far (1,0)"),
        "5 ft puts the foe in the adjacent column:\n{}",
        stdout(&status)
    );
}

// ---------------------------------------------------------------------------
// 2. `encounter close` confirmation
// ---------------------------------------------------------------------------

fn lifecycle_campaign(label: &str) -> (Scratch, PathBuf) {
    let scratch = campaign("2024");
    scratch.write("AGENTS.md", "Synthetic campaign\n");
    let save = scratch.dir.join("Saves/ux-save");
    fs::create_dir_all(save.join("combat")).unwrap();
    combat_sim::integrity::ensure(&save).unwrap();
    let manifest = save.join("combat/campaign.yaml");
    fs::write(
        &manifest,
        "name: UX Lifecycle\nlibrary: [../../../library]\nstate_dir: .\nparty: [hero]\n",
    )
    .unwrap();
    let _ = label;
    (scratch, save)
}

#[test]
fn encounter_close_prints_a_confirmation_and_player_hides_the_reason() {
    let (_scratch, save) = lifecycle_campaign("close");
    let manifest = save.join("combat/campaign.yaml");
    let state = save.join("combat/fight.state.json");
    assert_success(
        &run(&manifest, &state, &["new", "--encounter", "zones-fight"]),
        "new campaign encounter",
    );
    let status = run(&manifest, &state, &["encounter", "status"]);
    assert_success(&status, "encounter status");
    let id = stdout(&status)
        .trim()
        .strip_prefix("open ")
        .expect("status prints the registration id")
        .to_string();

    let reason = "Secret retreat";
    let closed = run(
        &manifest,
        &state,
        &["encounter", "close", "--reason", reason],
    );
    assert_success(&closed, "encounter close");
    assert!(
        stdout(&closed).contains(&format!("closed {id} — {reason}")),
        "close prints the confirmation:\n{}",
        stdout(&closed)
    );

    let player = run(
        &manifest,
        &state,
        &["--player", "encounter", "close", "--reason", reason],
    );
    assert_success(&player, "player encounter close");
    let text = stdout(&player);
    assert!(text.contains(&format!("closed {id}")), "{text}");
    assert!(
        !text.contains(reason),
        "player view leaks the reason:\n{text}"
    );
}

// ---------------------------------------------------------------------------
// 3. `status` dead/dying/stable markers
// ---------------------------------------------------------------------------

#[test]
fn status_marks_dead_dying_and_stable_combatants() {
    let mut state = state_for("2024", "zones-fight", &["hero", "ally"], &[]);
    let dummy = index(&state, "Dummy");
    let hero = index(&state, "Hero");
    let ally = index(&state, "Ally");
    state.combatants[dummy].hp = 0;
    state.combatants[hero].hp = 0;
    state.combatants[ally].hp = 0;
    state.combatants[ally].death_saves.stable = true;

    let lines = engine::status_lines(&state);
    let dummy_line = lines.iter().find(|line| line.contains("Dummy")).unwrap();
    let hero_line = lines.iter().find(|line| line.contains("Hero")).unwrap();
    let ally_line = lines.iter().find(|line| line.contains("Ally")).unwrap();
    assert!(dummy_line.contains("HP 0/11 dead"), "{dummy_line}");
    assert!(hero_line.contains("HP 0/12 dying"), "{hero_line}");
    assert!(ally_line.contains("HP 0/10 stable"), "{ally_line}");
    // Every combatant keeps exactly one status line.
    assert_eq!(
        lines.iter().filter(|line| line.contains("HP ")).count(),
        state.combatants.len()
    );
}

#[test]
fn player_status_keeps_vitality_markers() {
    let scratch = campaign("2024");
    let state = scratch.dir.join("markers.state.json");
    let manifest = scratch.manifest();
    assert_success(
        &run(
            &manifest,
            &state,
            &["quick", "--foe", "dummy", "--party", "hero", "--seed", "1"],
        ),
        "quick encounter",
    );
    assert_success(
        &run(&manifest, &state, &["damage", "Dummy", "20"]),
        "damage the monster",
    );
    assert_success(
        &run(&manifest, &state, &["damage", "Hero", "12"]),
        "damage the PC",
    );
    let player = run(&manifest, &state, &["--player", "status"]);
    assert_success(&player, "player status");
    let text = stdout(&player);
    assert!(text.contains("HP 0/11 dead"), "{text}");
    assert!(text.contains("HP 0/12 dying"), "{text}");
}

#[test]
fn status_marks_knocked_out_combatants_stable_not_dead() {
    let mut state = state_for("2024", "zones-fight", &["hero"], &[]);
    for name in ["Dummy", "Hero"] {
        let index = index(&state, name);
        state.combatants[index].hp = 0;
        state.combatants[index].knocked_out = true;
        state.combatants[index].death_saves.stable = true;
    }

    let lines = engine::status_lines(&state);
    for (name, hp) in [("Dummy", "HP 0/11"), ("Hero", "HP 0/12")] {
        let line = lines.iter().find(|line| line.contains(name)).unwrap();
        assert!(line.contains(&format!("{hp} stable")), "{line}");
        assert!(!line.contains(" dead"), "{line}");
        assert!(!line.contains(" dying"), "{line}");
    }
}

#[test]
fn player_status_shows_a_knocked_out_creature_as_stable() {
    let scratch = campaign("2024");
    let state_path = scratch.dir.join("knockout.state.json");
    let mut state = state_for("2024", "zones-fight", &["hero"], &[]);
    let dummy = index(&state, "Dummy");
    state.combatants[dummy].hp = 0;
    state.combatants[dummy].knocked_out = true;
    state.combatants[dummy].death_saves.stable = true;
    state.save(&state_path).expect("save the knockout state");

    let player = run(&scratch.manifest(), &state_path, &["--player", "status"]);
    assert_success(&player, "player status");
    let text = stdout(&player);
    assert!(text.contains("HP 0/11 stable"), "{text}");
    assert!(!text.contains("HP 0/11 dead"), "{text}");
}

// ---------------------------------------------------------------------------
// 4. Missing campaign manifest hint
// ---------------------------------------------------------------------------

#[test]
fn bare_state_without_a_campaign_names_the_campaign_options() {
    let scratch = Scratch::new("no-campaign");
    let output = run_raw(&scratch.dir, &["--state", "ghost", "status"]);
    assert!(!output.status.success(), "status should fail");
    let error = stderr(&output);
    assert!(
        error.contains("no campaign manifest is configured"),
        "{error}"
    );
    assert!(error.contains("--campaign <file>"), "{error}");
    assert!(
        error.contains("COMBAT_SIM_CAMPAIGN=<save>/combat/campaign.yaml"),
        "{error}"
    );
}

#[test]
fn missing_state_with_a_campaign_keeps_the_original_error() {
    let scratch = campaign("2024");
    let output = run(&scratch.manifest(), Path::new("ghost"), &["status"]);
    assert!(!output.status.success(), "status should fail");
    let error = stderr(&output);
    assert!(error.contains("failed to load state"), "{error}");
    assert!(
        !error.contains("no campaign manifest is configured"),
        "the hint must only appear without a campaign:\n{error}"
    );
}

// ---------------------------------------------------------------------------
// 5. `party sync` without a state name
// ---------------------------------------------------------------------------

#[test]
fn party_sync_without_a_state_name_prints_the_usage() {
    let scratch = campaign("2024");
    let manifest = scratch.write(
        "manifest.yaml",
        "name: UX Sync\nruleset: \"2024\"\nlibrary: [library]\nstate_dir: state\n",
    );
    fs::create_dir_all(scratch.dir.join("state")).unwrap();
    let output = run_raw(
        &scratch.dir,
        &["--campaign", manifest.to_str().unwrap(), "party", "sync"],
    );
    assert!(!output.status.success(), "party sync should fail");
    let error = stderr(&output);
    assert!(error.contains("--from-state <name>"), "{error}");
    assert!(error.contains("--state <name>"), "{error}");
    assert!(
        error.contains("combat-sim --state <name> status"),
        "{error}"
    );
}

// ---------------------------------------------------------------------------
// 6. Full-HP short rest spends no Hit Die
// ---------------------------------------------------------------------------

fn member_with_hit_dice(hp: i32, max_hp: i32, left: i32) -> Member {
    let mut resources = std::collections::BTreeMap::new();
    resources.insert(
        "hit-dice".to_string(),
        ResourceState {
            current: left,
            max: left,
            recharge: Recharge::Long,
            short_rest_regain: None,
        },
    );
    Member {
        name: "Rested".into(),
        hp,
        max_hp,
        resources,
        hit_die: Some(6),
        con_mod: 2,
        ..Default::default()
    }
}

#[test]
fn short_rest_at_full_hp_spends_no_hit_die() {
    let mut member = member_with_hit_dice(8, 8, 2);
    let mut log = Vec::new();
    member
        .short_rest(1, None, &mut ScriptedRng::new(&[]), &mut log)
        .unwrap();
    assert!(
        log.iter()
            .any(|line| line.contains("is at full HP; no Hit Die spent")),
        "{log:?}"
    );
    assert!(
        !log.iter().any(|line| line.contains("spends a Hit Die")),
        "{log:?}"
    );
    assert_eq!(member.hp, 8);
    assert_eq!(member.resources["hit-dice"].current, 2);
}

#[test]
fn short_rest_below_full_hp_still_spends_a_hit_die() {
    let mut member = member_with_hit_dice(5, 8, 2);
    let mut log = Vec::new();
    member
        .short_rest(1, None, &mut ScriptedRng::new(&[4]), &mut log)
        .unwrap();
    assert!(
        log.iter().any(|line| line.contains("spends a Hit Die")),
        "{log:?}"
    );
    assert!(
        !log.iter().any(|line| line.contains("is at full HP")),
        "{log:?}"
    );
    assert_eq!(member.hp, 8);
    assert_eq!(member.resources["hit-dice"].current, 1);
}

// ---------------------------------------------------------------------------
// 7. Defensive reaction that still leaves a hit
// ---------------------------------------------------------------------------

#[test]
fn defensive_reaction_recaps_the_recheck_even_when_the_attack_still_hits() {
    let mut state = state_for("2024", "reaction-fight", &["warden"], &[]);
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Puncher",
        "Warden",
        "unarmed",
        &AttackOptions::default(),
        &mut ScriptedRng::new(&[17]),
        &mut log,
    )
    .unwrap();
    assert!(
        log.iter()
            .any(|line| line.contains("uses Barrier Reaction (reaction)")),
        "{log:?}"
    );
    assert!(
        log.iter().any(|line| {
            line.contains("still hits after the reaction's AC bonus: 22 vs") && line.contains("HIT")
        }),
        "{log:?}"
    );
}

// ---------------------------------------------------------------------------
// 8. Opportunity attacks use the edition's unarmed strike
// ---------------------------------------------------------------------------

#[test]
fn opportunity_attacks_use_the_edition_unarmed_strike() {
    for edition in ["2014", "2024"] {
        let mut state = state_for(edition, "duel", &["hero"], &[("puncher", "alpha")]);
        let mut log = Vec::new();
        // Both editions resolve 1 + STR (4 here); only the attack d20 is rolled.
        let mut rng = ScriptedRng::new(&[15]);
        engine::move_to(
            &mut state,
            "Hero",
            &MoveTarget::Zone("beta".to_string()),
            false,
            &mut rng,
            &mut log,
        )
        .unwrap();
        assert!(
            log.iter()
                .any(|line| line.contains("makes an opportunity attack")),
            "{edition}: {log:?}"
        );

        let expected = "4 bludgeoning (4)";
        assert!(
            log.iter().any(|line| line.contains(expected)),
            "{edition} opportunity attack damage: {log:?}"
        );

        let mut direct = state_for(edition, "melee-fight", &["hero"], &[]);
        let mut direct_log = Vec::new();
        let mut direct_rng = ScriptedRng::new(&[15]);
        engine::attack_unarmed(
            &mut direct,
            "Hero",
            "Dummy",
            &UnarmedOptions::default(),
            &mut direct_rng,
            &mut direct_log,
        )
        .unwrap();
        assert!(
            direct_log.iter().any(|line| line.contains(expected)),
            "{edition} attack --unarmed damage: {direct_log:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// 9. Rests clear prone only when the rules configure it
// ---------------------------------------------------------------------------

#[test]
fn rest_without_a_configured_prone_condition_is_a_no_op() {
    // This fixture intentionally has no `combat_actions.shove.prone_condition`.
    let mut state = state_for("2024", "zones-fight", &["hero"], &[]);
    let mut rng = combat_sim::dice::seeded_rng(7);
    engine::add_condition(
        &mut state,
        "Hero",
        "prone",
        &AddConditionOptions::default(),
        &mut rng,
        &mut Vec::new(),
    )
    .unwrap();

    let mut log = Vec::new();
    engine::rest(
        &mut state,
        RestKind::Short,
        Some("Hero"),
        Some(0),
        &mut rng,
        &mut log,
    )
    .expect("a missing prone condition configuration must not fail the rest");

    let hero = index(&state, "Hero");
    assert!(
        state.combatants[hero]
            .conditions
            .iter()
            .any(|active| active.condition == "prone"),
        "{log:?}"
    );
}
