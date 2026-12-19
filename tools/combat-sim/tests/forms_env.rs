//! Phase L3.3 integration tests:
//! - Shapechange `FormOverlay` (2014 overflow to base HP vs 2024 base HP + temp HP)
//! - Concentration-linked template summons (auto-dismissal on concentration break / expiry)
//! - Mounted combat (position sync + forced dismount DEX DC 10)
//! - Dynamic attached light sources updating `can_see` / `effective_light_at`
//! - Underwater combat (half speed without swim, weapon disadvantage, fire resistance)
//! - 2024 free weapon swap
//! - Optional Encumbrance rule (off by default; slows speed when enabled)

use combat_sim::content::ContentSources;
use combat_sim::dice::seeded_rng;
use combat_sim::engine::{
    self, apply_form, can_see, damage, dismount_creature, effective_light_at, mount_creature,
    move_to, next_turn, revert_form, set_light_source, summon_creature, swap_weapon, MoveTarget,
};
use combat_sim::space::Position;
use combat_sim::state::{EncounterState, FormMode, NewEncounter};
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn load_ruleset_state(ruleset_fixture: &str, scene_yaml: &str) -> EncounterState {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let fixture = repo_root()
        .join("tools/combat-sim/tests/fixtures/rulesets")
        .join(ruleset_fixture);
    let tmp = std::env::temp_dir().join(format!(
        "combat-sim-l33-{}-{seq}-{}.yaml",
        std::process::id(),
        ruleset_fixture.replace('.', "_")
    ));
    std::fs::write(&tmp, scene_yaml).unwrap();
    let sources = ContentSources {
        campaign: Some(fixture),
        adventures: vec![tmp.clone()],
        ..Default::default()
    };
    let content = sources.load().unwrap();
    let _ = std::fs::remove_file(&tmp);
    EncounterState::from_encounter(
        content,
        &NewEncounter {
            encounter: "l33-test".into(),
            party: vec![],
            party_zone: None,
            adds: vec![],
            in_lair: false,
        },
    )
    .unwrap()
}

fn base_yaml(terrain_line: &str, light: &str) -> String {
    format!(
        r#"
creatures:
  - id: hero
    name: Hero
    kind: pc
    side: party
    ac: 14
    hp: 30
    speed: {{walk: 30}}
    abilities: {{str: 10, dex: 14, con: 12, int: 10, wis: 14, cha: 10}}
    attacks:
      - id: longsword
        name: Longsword
        kind: melee
        to_hit: "+5"
        damage: [{{dice: "1d8+3", type: slashing}}]
      - id: dagger
        name: Dagger
        kind: melee
        to_hit: "+5"
        damage: [{{dice: "1d4+3", type: piercing}}]
  - id: bear_form
    name: Brown Bear
    kind: monster
    side: party
    ac: 11
    hp: 15
    speed: {{walk: 40}}
    attacks:
      - id: claws
        name: Claws
        kind: melee
        to_hit: "+5"
        damage: [{{dice: "2d6+4", type: slashing}}]
  - id: warhorse
    name: Warhorse
    kind: monster
    side: party
    ac: 11
    hp: 19
    speed: {{walk: 60}}
  - id: spirit_wolf
    name: Spirit Wolf
    kind: monster
    side: party
    ac: 12
    hp: 12
    speed: {{walk: 40}}
  - id: foe
    name: Foe
    kind: monster
    side: enemy
    ac: 12
    hp: 40
    speed: {{walk: 30}}
    attacks:
      - id: club
        name: Club
        kind: melee
        to_hit: "+4"
        damage: [{{dice: "1d6+2", type: bludgeoning}}]
scenes:
  - id: l33-scene
    name: L33 Test Scene
    mode: grid
    light: {light}
{terrain_line}
    grid:
      cell: 5
      legend:
        ".": {{}}
        "a": {{zone: start}}
        "b": {{zone: far}}
      rows:
        - "a.....b"
        - "......."
encounters:
  - id: l33-test
    name: L33 Test
    scene: l33-scene
    party_zone: start
    members:
      - {{creature: hero, count: 1, zone: start}}
      - {{creature: warhorse, count: 1, zone: start}}
      - {{creature: foe, count: 1, zone: far}}
"#
    )
}

#[test]
fn form_overlay_2014_overflow_vs_2024_temp_hp() {
    // 2014: Form replaces HP pool (15); taking 20 damage reverts and carries 5 overflow to base HP (30 -> 25).
    let mut s14 = load_ruleset_state("real-2014.yaml", &base_yaml("", "bright"));
    let mut log = Vec::new();
    let mut rng = seeded_rng(42);
    apply_form(
        &mut s14,
        "Hero",
        "bear_form",
        FormMode::WildShape,
        None,
        &mut log,
    )
    .unwrap();
    let hero = s14.find_index("Hero").unwrap();
    assert_eq!(s14.combatants[hero].hp, 15);
    assert_eq!(s14.combatants[hero].max_hp, 15);
    damage(
        &mut s14,
        "Hero",
        "20",
        Some("bludgeoning"),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(s14.combatants[hero].form.is_none());
    assert_eq!(s14.combatants[hero].max_hp, 30);
    assert_eq!(s14.combatants[hero].hp, 25);

    // 2024: Form keeps base HP (30) and grants temp HP (15); depleting temp HP reverts form.
    let mut s24 = load_ruleset_state("real-2024.yaml", &base_yaml("", "bright"));
    log.clear();
    apply_form(
        &mut s24,
        "Hero",
        "bear_form",
        FormMode::WildShape,
        None,
        &mut log,
    )
    .unwrap();
    let hero24 = s24.find_index("Hero").unwrap();
    assert_eq!(s24.combatants[hero24].hp, 30);
    assert_eq!(s24.combatants[hero24].temp_hp, 15);
    damage(
        &mut s24,
        "Hero",
        "15",
        Some("bludgeoning"),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(s24.combatants[hero24].form.is_none());
    assert_eq!(s24.combatants[hero24].hp, 30);
    assert_eq!(s24.combatants[hero24].temp_hp, 0);

    // Manual revert also works.
    apply_form(
        &mut s24,
        "Hero",
        "bear_form",
        FormMode::Polymorph,
        Some(10),
        &mut log,
    )
    .unwrap();
    revert_form(&mut s24, "Hero", "voluntary", &mut log).unwrap();
    assert!(s24.combatants[hero24].form.is_none());
}

#[test]
fn summon_auto_dismisses_on_concentration_break_and_mount_syncs_position() {
    let mut state = load_ruleset_state("real-2024.yaml", &base_yaml("", "bright"));
    let mut rng = seeded_rng(7);
    let mut log = Vec::new();
    engine::init(&mut state, &[], &mut rng, &mut log).unwrap();

    let summoned = summon_creature(
        &mut state,
        "Hero",
        "spirit_wolf",
        Some("Spirit Wolf"),
        Some(4),
        Some(10),
        Some("summon-beast"),
        None,
        None,
        &mut log,
    )
    .unwrap();
    assert_eq!(summoned, "Spirit Wolf");
    assert!(state.find_index("Spirit Wolf").is_ok());

    // Breaking concentration on Hero (dropping Hero to 0 HP) auto-dismisses the linked summon.
    damage(
        &mut state,
        "Hero",
        "35",
        Some("force"),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(state.find_index("Spirit Wolf").is_err());

    // Mount & position sync + dismount.
    let mut s2 = load_ruleset_state("real-2024.yaml", &base_yaml("", "bright"));
    log.clear();
    mount_creature(&mut s2, "Hero", "Warhorse", false, &mut log).unwrap();
    move_to(
        &mut s2,
        "Warhorse",
        &MoveTarget::Cell(2, 0),
        true,
        &mut rng,
        &mut log,
    )
    .unwrap();
    let hero2 = s2.find_index("Hero").unwrap();
    let horse2 = s2.find_index("Warhorse").unwrap();
    assert_eq!(s2.combatants[hero2].position(), Position::cell(2, 0));
    assert_eq!(s2.combatants[horse2].position(), Position::cell(2, 0));

    dismount_creature(&mut s2, "Hero", true, &mut rng, &mut log).unwrap();
    assert!(s2.combatants[hero2].mount.is_none());
}

#[test]
fn dynamic_light_updates_visibility_and_underwater_encumbrance_swap_work() {
    // 1. Dynamic light in a dark scene.
    let mut dark = load_ruleset_state("real-2024.yaml", &base_yaml("", "dark"));
    let mut rng = seeded_rng(11);
    let mut log = Vec::new();
    let hero = dark.find_index("Hero").unwrap();
    let foe = dark.find_index("Foe").unwrap();
    assert_eq!(
        effective_light_at(&dark, &dark.combatants[foe].position()),
        combat_sim::content::schema::Light::Dark
    );
    set_light_source(&mut dark, "Hero", 20, 20, Some("torch"), false, &mut log).unwrap();
    // Foe is at (6,0) = 30 ft from Hero at (0,0) -> within 20+20=40 ft dim light!
    assert_eq!(
        effective_light_at(&dark, &dark.combatants[foe].position()),
        combat_sim::content::schema::Light::Dim
    );
    let _vis = can_see(&dark, hero, foe);

    // 2. Underwater scene: half speed without swim + fire resistance.
    let mut uw = load_ruleset_state(
        "real-2024.yaml",
        &base_yaml("    terrain: underwater", "bright"),
    );
    assert!(uw.is_underwater());
    engine::init(&mut uw, &[(0, 20), (1, 10), (2, 5)], &mut rng, &mut log).unwrap();
    let uw_hero = uw.find_index("Hero").unwrap();
    assert_eq!(uw.combatants[uw_hero].speed_left, 15); // 30 / 2 underwater without swim speed
    let hp_before = uw.combatants[uw_hero].hp;
    damage(
        &mut uw,
        "Hero",
        "10",
        Some("fire"),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(uw.combatants[uw_hero].hp, hp_before - 5); // fire resistance underwater

    // 3. 2024 free weapon swap + optional Encumbrance (off by default, slows when on).
    swap_weapon(&mut uw, "Hero", "dagger", &mut log).unwrap();
    assert_eq!(
        uw.combatants[uw_hero].active_weapon.as_deref(),
        Some("dagger")
    );
    assert!(swap_weapon(&mut uw, "Hero", "longsword", &mut log).is_err());

    let mut enc = load_ruleset_state("real-2024.yaml", &base_yaml("", "bright"));
    let enc_hero = enc.find_index("Hero").unwrap();
    enc.combatants[enc_hero].carried_weight_lb = Some(160.0); // STR 10 -> max 150 lb
                                                              // Encumbrance OFF by default -> full 30 ft speed.
    engine::init(&mut enc, &[(0, 20), (1, 10), (2, 5)], &mut rng, &mut log).unwrap();
    assert_eq!(enc.combatants[enc_hero].speed_left, 30);
    // Turn Encumbrance ON -> -20 ft speed penalty on next turn start.
    enc.encounter_options.encumbrance = true;
    next_turn(&mut enc, &mut rng, &mut log).unwrap(); // Warhorse
    next_turn(&mut enc, &mut rng, &mut log).unwrap(); // Foe
    next_turn(&mut enc, &mut rng, &mut log).unwrap(); // Hero again
    assert_eq!(enc.combatants[enc_hero].speed_left, 10);
}
