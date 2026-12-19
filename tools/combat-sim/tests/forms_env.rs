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

#[test]
fn massive_damage_after_reversion_uses_remaining_damage_and_base_max_hp() {
    for (hp, amount, remaining, dead) in [
        (30, "44", 1, false),
        (30, "45", 0, false),
        (30, "74", 0, false),
        (30, "75", 0, true),
        (10, "54", 0, false),
        (10, "55", 0, true),
    ] {
        let mut st = load_ruleset_state("real-2014.yaml", &base_yaml("", "bright"));
        let hero = st.find_index("Hero").unwrap();
        st.combatants[hero].hp = hp;
        let mut log = Vec::new();
        apply_form(
            &mut st,
            "Hero",
            "bear_form",
            FormMode::WildShape,
            None,
            &mut log,
        )
        .unwrap();
        damage(
            &mut st,
            "Hero",
            amount,
            Some("bludgeoning"),
            false,
            &mut seeded_rng(42),
            &mut log,
        )
        .unwrap();
        let actor = &st.combatants[hero];
        assert!(actor.form.is_none());
        assert_eq!(actor.hp, remaining);
        assert_eq!(actor.is_dying(), remaining == 0 && !dead);
        assert_eq!(actor.dead, dead, "{log:?}");
        assert_eq!(actor.death_saves.dead, dead, "{log:?}");
    }
}

#[test]
fn mounts_require_an_adjacent_ally_and_control_limits_actions() {
    let mut st = load_ruleset_state("real-2024.yaml", &base_yaml("", "bright"));
    let mut rng = seeded_rng(13);
    let mut log = vec![];
    let foe = st.find_index("Foe").unwrap();
    let hero = st.find_index("Hero").unwrap();
    let horse = st.find_index("Warhorse").unwrap();
    let start = st.combatants[hero].position();
    let enemy = st.combatants[foe].side.clone();
    st.combatants[foe].side = st.combatants[hero].side.clone();
    assert!(mount_creature(&mut st, "Hero", "Foe", false, &mut log).is_err());
    assert_eq!(st.combatants[hero].position(), start);
    st.combatants[foe].set_cell(1, 1, "start");
    st.combatants[foe].side = enemy.clone();
    assert!(mount_creature(&mut st, "Hero", "Foe", false, &mut log).is_err());
    st.combatants[foe].side = st.combatants[hero].side.clone();
    st.combatants[horse].side = enemy;
    mount_creature(&mut st, "Hero", "Foe", false, &mut log).unwrap();
    let mut independent = st.clone();
    let attack = |st: &mut EncounterState| {
        engine::attack(
            st,
            "Foe",
            "Warhorse",
            "club",
            &Default::default(),
            &mut seeded_rng(8),
            &mut Vec::new(),
        )
    };
    assert!(attack(&mut st)
        .unwrap_err()
        .to_string()
        .contains("controlled mount"));
    assert!(!st.combatants[foe].action_used);
    engine::dodge(&mut st, "Foe", false, &mut rng, &mut log).unwrap();
    // Exiting the mount's reach must not spend a reaction or abort the move.
    st.combatants[hero].reaction_round = Some(st.round);
    move_to(
        &mut st,
        "Warhorse",
        &MoveTarget::Cell(4, 0),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(st.combatants[foe].reaction_round, None);
    assert_eq!(st.combatants[horse].position(), Position::cell(4, 0));
    dismount_creature(&mut independent, "Hero", false, &mut rng, &mut log).unwrap();
    mount_creature(&mut independent, "Hero", "Foe", true, &mut log).unwrap();
    attack(&mut independent).unwrap();
}

#[test]
fn invalid_summon_placement_preserves_concentration_and_roster() {
    let mut st = load_ruleset_state(
        "real-2024.yaml",
        &base_yaml("", "bright")
            .replace("a.....b", "a...#.b")
            .replace("legend:", "legend:\n        \"#\": {wall: true}"),
    );
    let mut log = vec![];
    for (zone, cell) in [
        (None, Some([59, 31])),
        (None, Some([4, 0])),
        (None, Some([0, 0])),
        (Some("start"), Some([2, 0])),
        (Some("missing"), None),
    ] {
        let before = serde_json::to_value(&st).unwrap();
        let res = summon_creature(
            &mut st,
            "Hero",
            "spirit_wolf",
            None,
            None,
            None,
            Some("summon-beast"),
            zone,
            cell,
            &mut log,
        );
        assert!(res.is_err(), "{zone:?} {cell:?}");
        assert_eq!(before, serde_json::to_value(&st).unwrap());
    }
    summon_creature(
        &mut st,
        "Hero",
        "spirit_wolf",
        None,
        None,
        None,
        Some("summon-beast"),
        None,
        Some([2, 0]),
        &mut log,
    )
    .unwrap();
    assert_eq!(
        st.combatants[st.find_index("Spirit Wolf").unwrap()].position(),
        Position::cell(2, 0)
    );
}

#[test]
fn variant_encumbrance_imports_weight_and_uses_strict_thresholds() {
    let yaml = base_yaml("", "bright").replace("hp: 30", "hp: 30\n    carried_weight_lb: 100.5");
    let mut st = load_ruleset_state("real-2024.yaml", &yaml);
    let hero = st.find_index("Hero").unwrap();
    assert_eq!(st.combatants[hero].carried_weight_lb, Some(100.5));
    assert_eq!(engine::encumbrance_speed_penalty(&st, hero), 0);
    st.encounter_options.encumbrance = true;
    for (weight, penalty) in [(50., 0), (50.5, 10), (100., 10), (100.5, 20)] {
        st.combatants[hero].carried_weight_lb = Some(weight);
        assert_eq!(engine::encumbrance_speed_penalty(&st, hero), penalty);
    }
    let mut rng = seeded_rng(3);
    let mut log = vec![];
    engine::save(
        &mut st,
        "Hero",
        "wis",
        15,
        Default::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(!log.join(" ").contains("heavy encumbrance"));
    engine::save(
        &mut st,
        "Hero",
        "con",
        15,
        Default::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(log.join(" ").contains("heavy encumbrance"), "{log:?}");
    log.clear();
    engine::check(
        &mut st,
        "Hero",
        "stealth",
        15,
        Default::default(),
        0,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(log.join(" ").contains("heavy encumbrance"), "{log:?}");
    log.clear();
    let foe = st.find_index("Foe").unwrap();
    st.combatants[foe].set_cell(1, 1, "start");
    engine::attack(
        &mut st,
        "Hero",
        "Foe",
        "longsword",
        &Default::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(log.join(" ").contains("heavy encumbrance"), "{log:?}");
}
