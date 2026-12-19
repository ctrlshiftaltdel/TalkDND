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

#[test]
fn heavy_encumbrance_skips_mental_attacks_and_applies_to_initiative() {
    let yaml = base_yaml("", "bright")
        .replace(
            "abilities: {str: 10, dex: 14, con: 12, int: 10, wis: 14, cha: 10}",
            "carried_weight_lb: 100.5\n    spellcasting: {ability: int, attack: 6, dc: 14}\n    abilities: {str: 10, dex: 14, con: 12, int: 16, wis: 14, cha: 16}",
        )
        .replace(
            "      - id: dagger",
            "      - id: hexblade\n        name: Hexblade\n        kind: melee\n        ability: cha\n        to_hit: \"+6\"\n        damage: [{dice: \"1d8+3\", type: slashing}]\n      - id: dagger",
        )
        + r#"
abilities:
  - id: arcane-bolt
    name: Arcane Bolt
    tags: [spell, cantrip]
    activation: action
    range: 60
    target: {type: creature, side: enemy, count: 1}
    effects:
      - attack:
          to_hit: "{spell_attack}"
          kind: ranged
          damage: [{dice: "1d10", type: force}]
"#;
    let mut st = load_ruleset_state("real-2024.yaml", &yaml);
    st.encounter_options.encumbrance = true;
    let hero = st.find_index("Hero").unwrap();
    let foe = st.find_index("Foe").unwrap();
    st.combatants[hero].creature = {
        let mut c = (*st.combatants[hero].creature).clone();
        c.actions = Some(vec![combat_sim::content::schema::AbilityEntry::Ref(
            combat_sim::content::schema::AbilityRef {
                reference: "arcane-bolt".into(),
                params: Default::default(),
                cost: None,
                name: None,
            },
        )]);
        std::sync::Arc::new(c)
    };
    let mut rng = seeded_rng(5);
    let mut log = Vec::new();
    engine::init(&mut st, &[], &mut rng, &mut log).unwrap();
    let hero_init_line = log
        .iter()
        .find(|line| line.starts_with("Initiative Hero:"))
        .expect("Hero initiative log");
    assert!(
        hero_init_line.contains("dis→"),
        "heavily encumbered Hero should roll initiative with disadvantage: {hero_init_line}"
    );

    log.clear();
    let bolt_effect = combat_sim::content::schema::AttackEffect {
        to_hit: combat_sim::content::schema::ExprValue::Text("{spell_attack}".into()),
        kind: combat_sim::content::schema::AttackKind::Ranged,
        damage: vec![],
        half_on_miss: false,
        on_hit: vec![],
        on_miss: vec![],
        properties: vec![],
        mastery: None,
    };
    let forecast = engine::forecast_attack_effect(
        &st,
        hero,
        foe,
        &bolt_effect,
        &["spell".into()],
        &Default::default(),
        None,
        Some(60),
    );
    assert!(
        !forecast.disadvantage,
        "INT spell attack should not suffer heavy encumbrance disadvantage: {forecast:?}"
    );

    engine::use_ability(
        &mut st,
        "Hero",
        "arcane-bolt",
        &engine::UseOptions {
            targets: vec!["Foe".into()],
            ..Default::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(
        !log.join(" ").contains("heavy encumbrance"),
        "INT spell attack resolution should not suffer heavy encumbrance: {log:?}"
    );

    log.clear();
    st.combatants[hero].action_used = false;
    st.combatants[foe].set_cell(1, 1, "start");
    engine::attack(
        &mut st,
        "Hero",
        "Foe",
        "hexblade",
        &Default::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(
        !log.join(" ").contains("heavy encumbrance"),
        "CHA weapon attack should not suffer heavy encumbrance: {log:?}"
    );
}

#[test]
fn controlled_mount_ai_flying_rider_drop_and_large_cover() {
    let yaml = base_yaml("", "bright")
        .replace(
            "speed: {walk: 60}",
            "size: large\n    speed: {walk: 60, fly: 60}\n    attacks:\n      - id: hooves\n        name: Hooves\n        kind: melee\n        to_hit: \"+5\"\n        damage: [{dice: \"2d6+3\", type: bludgeoning}]",
        )
        .replace("a.....b", "a...#.b")
        .replace("legend:", "legend:\n        \"#\": {wall: true}");
    let mut st = load_ruleset_state("real-2024.yaml", &yaml);
    let hero = st.find_index("Hero").unwrap();
    let horse = st.find_index("Warhorse").unwrap();
    let foe = st.find_index("Foe").unwrap();
    // Place Large (2x2) Warhorse at (2,0)-(3,1) and Hero adjacent at (1,1);
    // wall at (4,0) is elsewhere so mount_creature succeeds via spatial footprint checks.
    st.combatants[horse].set_cell(2, 0, "start");
    st.combatants[hero].set_cell(1, 1, "start");
    st.combatants[foe].set_cell(6, 0, "far");

    let mut log = Vec::new();
    let mut rng = seeded_rng(17);
    mount_creature(&mut st, "Hero", "Warhorse", false, &mut log).unwrap();

    // Wall fully blocking line between Hero and Warhorse must still fail.
    let mut blocked = load_ruleset_state(
        "real-2024.yaml",
        &base_yaml("", "bright")
            .replace("a.....b", "a.#...b")
            .replace("legend:", "legend:\n        \"#\": {wall: true}"),
    );
    let bh = blocked.find_index("Hero").unwrap();
    let bm = blocked.find_index("Warhorse").unwrap();
    blocked.combatants[bh].set_cell(1, 0, "start");
    blocked.combatants[bm].set_cell(3, 0, "start");
    assert!(mount_creature(&mut blocked, "Hero", "Warhorse", false, &mut log).is_err());

    // Controlled flying mount can take off and land cleanly.
    engine::fly(&mut st, "Warhorse", 10, &mut log).unwrap();
    engine::fly(&mut st, "Warhorse", 0, &mut log).unwrap();

    // Controlled mount AI takes Dodge even when speed_left == 0 (effective_speed > 0).
    engine::init(
        &mut st,
        &[(horse, 20), (hero, 15), (foe, 10)],
        &mut rng,
        &mut log,
    )
    .unwrap();
    st.combatants[horse].speed_left = 0;
    let ai = combat_sim::ai::Ai::prepare(&st);
    log.clear();
    ai.take_turn(&mut st, &mut rng, &mut log).unwrap();
    assert!(
        log.iter().any(|l| l.contains("takes the Dodge action")),
        "controlled mount with speed_left=0 should still Dodge: {log:?}"
    );

    // Controlled mount with SpeedZero (e.g. grappled) and speed_left > 0 does not error in AI.
    st.combatants[horse].action_used = false;
    st.combatants[horse].speed_left = 30;
    engine::add_condition(
        &mut st,
        "Warhorse",
        "grappled",
        &Default::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
    ai.take_turn(&mut st, &mut rng, &mut log).unwrap();

    // Dropping the rider to 0 HP releases controlled-mount restrictions.
    damage(
        &mut st,
        "Hero",
        "50",
        Some("bludgeoning"),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(st.combatants[hero].hp == 0);
    st.combatants[horse].action_used = false;
    st.combatants[foe].set_cell(3, 1, "start");
    engine::attack(
        &mut st,
        "Warhorse",
        "Foe",
        "hooves",
        &Default::default(),
        &mut rng,
        &mut log,
    )
    .unwrap();
}

#[test]
fn flying_mount_carries_rider() {
    let yaml = base_yaml("", "bright").replace("speed: {walk: 60}", "speed: {walk: 60, fly: 60}");
    let mut st = load_ruleset_state("real-2024.yaml", &yaml);
    let mut log = vec![];
    mount_creature(&mut st, "Hero", "Warhorse", false, &mut log).unwrap();
    engine::fly(&mut st, "Warhorse", 10, &mut log).unwrap();
    let rider = &st.combatants[st.find_index("Hero").unwrap()];
    let mount = &st.combatants[st.find_index("Warhorse").unwrap()];
    assert_eq!(
        rider.spatial_pose().unwrap().cell.z,
        mount.spatial_pose().unwrap().cell.z,
        "rider z vs mount z {log:?}"
    );
}

fn flying_pair(independent: bool) -> EncounterState {
    let yaml = base_yaml("", "bright").replace(
        "speed: {walk: 60}",
        "size: large\n    speed: {walk: 60, fly: 60}",
    );
    let mut st = load_ruleset_state("real-2024.yaml", &yaml);
    let horse = st.find_index("Warhorse").unwrap();
    st.combatants[horse].set_cell(1, 0, "start");
    let mut log = vec![];
    mount_creature(&mut st, "Hero", "Warhorse", independent, &mut log).unwrap();
    engine::fly(&mut st, "Warhorse", 10, &mut log).unwrap();
    st
}

fn check_pair(st: &EncounterState, z: i32) {
    let rider = st.get("Hero").unwrap();
    let mount = st.get("Warhorse").unwrap();
    assert_eq!(rider.cell(), mount.cell());
    assert_eq!(
        rider.spatial_pose().unwrap().cell,
        mount.spatial_pose().unwrap().cell
    );
    assert_eq!(rider.spatial_pose().unwrap().cell.z, z);
    assert_eq!(rider.vertical_state().altitude_ft, z);
    assert_eq!(rider.vertical_state().flight, mount.vertical_state().flight);
    assert_eq!(rider.spatial_footprint().width, 1);
    assert_eq!(mount.spatial_footprint().width, 2);
    let map = engine::render_map(st, &Default::default(), &Default::default()).unwrap();
    assert_eq!(
        map.combatants
            .iter()
            .find(|entry| entry.name == "Hero")
            .unwrap()
            .altitude_ft,
        z
    );
}

#[test]
fn mounted_flight_keeps_pose_map_and_saved_state_in_sync() {
    for independent in [false, true] {
        let mut st = flying_pair(independent);
        let mut log = vec![];
        check_pair(&st, 10);
        let mut rng = seeded_rng(5);
        st.get_mut("Hero").unwrap().pose.as_mut().unwrap().facing =
            Some(combat_sim::space::Facing::West);
        assert!(!engine::flight_check(&st, "Hero").unwrap().falls);
        assert!(engine::fly(&mut st, "Hero", 0, &mut log).is_err());
        engine::fly(&mut st, "Warhorse", 20, &mut log).unwrap();
        let rider_speed = st.get("Hero").unwrap().speed_left;
        let mount_speed = st.get("Warhorse").unwrap().speed_left;
        if independent {
            assert!(move_to(
                &mut st,
                "Hero",
                &MoveTarget::Cell(3, 0),
                true,
                &mut rng,
                &mut log
            )
            .is_err());
            assert_eq!(st.get("Warhorse").unwrap().cell(), Some([1, 0]));
        }
        let mover = if independent { "Warhorse" } else { "Hero" };
        move_to(
            &mut st,
            mover,
            &MoveTarget::Cell(3, 0),
            true,
            &mut rng,
            &mut log,
        )
        .unwrap();
        check_pair(&st, 20);
        assert_eq!(st.get("Hero").unwrap().speed_left, rider_speed);
        assert_eq!(st.get("Warhorse").unwrap().speed_left, mount_speed - 10);
        assert_eq!(st.get("Hero").unwrap().cell(), Some([3, 0]));
        assert_eq!(
            st.get("Hero").unwrap().pose.unwrap().facing,
            Some(combat_sim::space::Facing::West)
        );
        let path = std::env::temp_dir().join(format!(
            "td-mounted-{}-{independent}.json",
            std::process::id()
        ));
        st.save(&path).unwrap();
        let mut loaded = EncounterState::load(&path).unwrap();
        check_pair(&loaded, 20);
        // A pre-fix file can have a grounded rider even after take-off.
        loaded.get_mut("Hero").unwrap().pose = None;
        loaded.get_mut("Hero").unwrap().vertical = None;
        loaded.save(&path).unwrap();
        let mut repaired = EncounterState::load(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        check_pair(&repaired, 20);
        engine::fly(&mut repaired, "Warhorse", 0, &mut log).unwrap();
        check_pair(&repaired, 0);
        dismount_creature(&mut repaired, "Hero", false, &mut rng, &mut log).unwrap();
        engine::fly(&mut repaired, "Warhorse", 10, &mut log).unwrap();
        assert_eq!(
            repaired.get("Hero").unwrap().vertical_state().altitude_ft,
            0
        );
    }
}

#[test]
fn mount_fall_and_airborne_dismount_do_not_leave_floating_riders() {
    let mut log = vec![];
    let mut rng = seeded_rng(55);
    let mut st = flying_pair(false);
    let mut separated = st.clone();
    engine::apply_fall(&mut st, "Warhorse", &Default::default(), &mut rng, &mut log)
        .unwrap()
        .unwrap();
    check_pair(&st, 0);
    assert_eq!(st.get("Hero").unwrap().vertical_state().fall_distance_ft, 0);
    dismount_creature(&mut separated, "Hero", false, &mut rng, &mut log).unwrap();
    let hero = separated.get("Hero").unwrap();
    assert!(hero.mount.is_none());
    assert_eq!(hero.vertical_state().altitude_ft, 0, "{log:?}");
    assert_eq!(hero.vertical_state().fall_distance_ft, 10);
    assert_eq!(
        separated
            .get("Warhorse")
            .unwrap()
            .vertical_state()
            .altitude_ft,
        10
    );
}

#[test]
fn disappearing_flying_summon_leaves_a_resolvable_fall_for_its_rider() {
    let yaml = base_yaml("", "bright").replace("speed: {walk: 40}", "speed: {walk: 40, fly: 40}");
    let mut st = load_ruleset_state("real-2024.yaml", &yaml);
    let mut log = Vec::new();
    let mut rng = seeded_rng(7);
    st.get_mut("Warhorse").unwrap().set_cell(3, 0, "start");
    summon_creature(
        &mut st,
        "Warhorse",
        "spirit_wolf",
        None,
        None,
        None,
        Some("summon-beast"),
        None,
        Some([1, 0]),
        &mut log,
    )
    .unwrap();
    mount_creature(&mut st, "Hero", "Spirit Wolf", false, &mut log).unwrap();
    engine::fly(&mut st, "Spirit Wolf", 10, &mut log).unwrap();
    damage(
        &mut st,
        "Warhorse",
        "35",
        Some("force"),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(st.find_index("Spirit Wolf").is_err());
    let hero = st.get("Hero").unwrap();
    assert!(hero.mount.is_none());
    assert_eq!(
        hero.vertical_state().flight,
        combat_sim::space::FlightState::Falling
    );
    assert_eq!(hero.spatial_pose().unwrap().cell.z, 10);
    engine::apply_fall(&mut st, "Hero", &Default::default(), &mut rng, &mut log)
        .unwrap()
        .unwrap();
    assert_eq!(
        st.get("Hero").unwrap().vertical_state().fall_distance_ft,
        10
    );
}

#[test]
fn two_step_push_carries_a_rider_or_separates_them_and_resolves_one_fall() {
    let yaml = base_yaml("", "bright")
        .replace("speed: {walk: 60}", "speed: {walk: 60, fly: 60}")
        .replace(
            "name: Foe",
            "name: Foe
    actions:
      - id: shove
        name: Shove
        activation: action
        target: {type: creature}
        effects: [{forced_move: {distance: 10, direction: away}}]",
        );
    for target in ["Hero", "Warhorse"] {
        let mut st = load_ruleset_state("real-2024.yaml", &yaml);
        let mut log = Vec::new();
        let mut rng = seeded_rng(8);
        st.get_mut("Hero").unwrap().set_cell(3, 0, "start");
        st.get_mut("Warhorse").unwrap().set_cell(4, 0, "start");
        mount_creature(&mut st, "Hero", "Warhorse", false, &mut log).unwrap();
        engine::fly(&mut st, "Warhorse", 10, &mut log).unwrap();
        engine::use_ability(
            &mut st,
            "Foe",
            "shove",
            &engine::UseOptions {
                targets: vec![target.into()],
                ..Default::default()
            },
            &mut rng,
            &mut log,
        )
        .unwrap();
        let hero = st.get("Hero").unwrap();
        let mount = st.get("Warhorse").unwrap();
        assert_eq!(hero.cell(), Some([2, 0]), "{log:?}");
        assert_eq!(mount.vertical_state().altitude_ft, 10);
        if target == "Hero" {
            assert!(hero.mount.is_none());
            assert_eq!(hero.vertical_state().fall_distance_ft, 10);
            assert_eq!(hero.spatial_pose().unwrap().cell.z, 0);
            assert_eq!(mount.cell(), Some([4, 0]));
        } else {
            assert!(hero.mount.is_some());
            assert_eq!(hero.vertical_state().altitude_ft, 10);
            assert_eq!(mount.cell(), hero.cell());
        }
    }
}

#[test]
fn non_summoned_flying_mount_death_dismounts_and_drops_rider_and_flight_check_rejects_dead_or_grounded_mount(
) {
    let mut st = flying_pair(false);
    let mut log = Vec::new();
    let mut rng = seeded_rng(19);

    // Dead mount cannot support an airborne rider in flight_check.
    let mut dead_check = st.clone();
    dead_check.get_mut("Warhorse").unwrap().dead = true;
    assert!(engine::flight_check(&dead_check, "Hero").unwrap().falls);

    // Grounded mount cannot support an airborne rider in flight_check.
    let mut grounded_check = st.clone();
    grounded_check
        .get_mut("Warhorse")
        .unwrap()
        .vertical
        .as_mut()
        .unwrap()
        .flight = combat_sim::space::FlightState::Grounded;
    assert!(engine::flight_check(&grounded_check, "Hero").unwrap().falls);

    // Killing the flying non-summoned mount dismounts Hero and resolves the 10 ft fall.
    damage(
        &mut st,
        "Warhorse",
        "30",
        Some("slashing"),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert!(st.get("Warhorse").unwrap().is_dead());
    let hero = st.get("Hero").unwrap();
    assert!(hero.mount.is_none(), "{log:?}");
    assert_eq!(hero.vertical_state().altitude_ft, 0, "{log:?}");
    assert_eq!(hero.vertical_state().fall_distance_ft, 10, "{log:?}");
    assert_eq!(hero.spatial_pose().unwrap().cell.z, 0, "{log:?}");
}

#[test]
fn grounded_controlled_large_mount_uses_mount_speed_and_footprint() {
    let yaml = base_yaml("", "bright")
        .replace(
            "speed: {walk: 60}",
            "size: large\n    speed: {walk: 60, fly: 60}",
        )
        .replace(
            "        - \"a.....b\"\n        - \".......\"",
            "        - \"a...#.b\"\n        - \".......\"",
        )
        .replace("legend:", "legend:\n        \"#\": {wall: true}");
    let mut st = load_ruleset_state("real-2024.yaml", &yaml);
    let mut log = Vec::new();
    let mut rng = seeded_rng(23);
    st.get_mut("Warhorse").unwrap().set_cell(1, 0, "start");
    mount_creature(&mut st, "Hero", "Warhorse", false, &mut log).unwrap();
    engine::fly(&mut st, "Warhorse", 10, &mut log).unwrap();
    engine::fly(&mut st, "Warhorse", 0, &mut log).unwrap();
    check_pair(&st, 0);

    let rider_speed_before = st.get("Hero").unwrap().speed_left;
    let mount_speed_before = st.get("Warhorse").unwrap().speed_left;
    // Valid 2x2 move on the ground: (1,0) -> (2,0), occupies (2,0)-(3,1).
    move_to(
        &mut st,
        "Hero",
        &MoveTarget::Cell(2, 0),
        true,
        &mut rng,
        &mut log,
    )
    .unwrap();
    check_pair(&st, 0);
    assert_eq!(st.get("Hero").unwrap().cell(), Some([2, 0]));
    assert_eq!(st.get("Hero").unwrap().speed_left, rider_speed_before);
    assert_eq!(
        st.get("Warhorse").unwrap().speed_left,
        mount_speed_before - 5
    );

    // 1-cell gap at (4,1) below wall (4,0) cannot fit a Large 2x2 mount.
    assert!(move_to(
        &mut st,
        "Hero",
        &MoveTarget::Cell(4, 1),
        true,
        &mut rng,
        &mut log,
    )
    .is_err());

    // Bottom edge (y=1) would push a 2x2 mount out of bounds (y=2).
    assert!(move_to(
        &mut st,
        "Hero",
        &MoveTarget::Cell(2, 1),
        true,
        &mut rng,
        &mut log,
    )
    .is_err());
    assert_eq!(st.get("Warhorse").unwrap().cell(), Some([2, 0]));
}

#[test]
fn falling_rider_cannot_move_before_resolving_fall() {
    let yaml = base_yaml("", "bright").replace("speed: {walk: 40}", "speed: {walk: 40, fly: 40}");
    let mut st = load_ruleset_state("real-2024.yaml", &yaml);
    let mut log = Vec::new();
    let mut rng = seeded_rng(29);
    st.get_mut("Warhorse").unwrap().set_cell(3, 0, "start");
    summon_creature(
        &mut st,
        "Warhorse",
        "spirit_wolf",
        None,
        None,
        None,
        Some("summon-beast"),
        None,
        Some([1, 0]),
        &mut log,
    )
    .unwrap();
    mount_creature(&mut st, "Hero", "Spirit Wolf", false, &mut log).unwrap();
    engine::fly(&mut st, "Spirit Wolf", 10, &mut log).unwrap();
    damage(
        &mut st,
        "Warhorse",
        "35",
        Some("force"),
        false,
        &mut rng,
        &mut log,
    )
    .unwrap();
    assert_eq!(
        st.get("Hero").unwrap().vertical_state().flight,
        combat_sim::space::FlightState::Falling
    );
    let err = move_to(
        &mut st,
        "Hero",
        &MoveTarget::Cell(2, 0),
        true,
        &mut rng,
        &mut log,
    )
    .unwrap_err();
    assert!(err.to_string().contains("fall"), "{err}");
    let hero = st.get("Hero").unwrap();
    assert_eq!(
        hero.vertical_state().flight,
        combat_sim::space::FlightState::Falling
    );
    assert_eq!(hero.spatial_pose().unwrap().cell.z, 10);
    engine::apply_fall(&mut st, "Hero", &Default::default(), &mut rng, &mut log)
        .unwrap()
        .unwrap();
    assert_eq!(
        st.get("Hero").unwrap().vertical_state().fall_distance_ft,
        10
    );
}

#[test]
fn forced_move_stops_when_mid_step_trigger_drops_airborne_target() {
    let yaml = base_yaml("", "bright")
        .replace("speed: {walk: 60}", "speed: {walk: 60, fly: 60}")
        .replace(
            "name: Foe",
            "name: Foe
    actions:
      - id: shove
        name: Shove
        activation: action
        target: {type: creature}
        effects: [{forced_move: {distance: 10, direction: away}}]",
        )
        .replace(
            "        \"b\": {zone: far}",
            "        \"b\": {zone: far}\n        \"t\": {zone: trap}",
        )
        .replace("        - \"a.....b\"", "        - \"a..t..b\"")
        .replace(
            "encounters:",
            "    triggers:
      - id: trip-airborne
        on: on_enter_area
        zone: trap
        effects:
          - apply_condition: {condition: prone, to: target, duration: {permanent: true}}
encounters:",
        );
    let mut st = load_ruleset_state("real-2024.yaml", &yaml);
    let mut log = Vec::new();
    let mut rng = seeded_rng(31);
    st.get_mut("Hero").unwrap().set_cell(4, 0, "start");
    st.get_mut("Warhorse").unwrap().set_cell(4, 0, "start");
    mount_creature(&mut st, "Hero", "Warhorse", false, &mut log).unwrap();
    engine::fly(&mut st, "Warhorse", 10, &mut log).unwrap();

    // Foe at (6,0) pushes Hero away (left): step 1 is (3,0) which is `trap` -> applies prone -> drops to z=0.
    // Loop must stop at (3,0) instead of pulling Hero back to z=10 at (2,0) and falling a second time.
    engine::use_ability(
        &mut st,
        "Foe",
        "shove",
        &engine::UseOptions {
            targets: vec!["Hero".into()],
            ..Default::default()
        },
        &mut rng,
        &mut log,
    )
    .unwrap();
    let hero = st.get("Hero").unwrap();
    assert!(hero.mount.is_none(), "{log:?}");
    assert_eq!(hero.cell(), Some([3, 0]), "{log:?}");
    assert_eq!(hero.spatial_pose().unwrap().cell.z, 0, "{log:?}");
    assert_eq!(
        hero.vertical_state().flight,
        combat_sim::space::FlightState::Grounded,
        "{log:?}"
    );
    assert_eq!(hero.vertical_state().fall_distance_ft, 10, "{log:?}");
    let fall_lines = log
        .iter()
        .filter(|line| line.contains("Hero falls "))
        .count();
    assert_eq!(fall_lines, 1, "expected exactly one fall: {log:?}");
}
