//! Phase H3 Optional Rules & Hardness Engine Wiring integration tests:
//! - `combat/options.yaml` sidecar auto-read & CLI overrides (`hardness` -> ToTM, optional rules)
//! - Flanking (Grid only; default +2 flat bonus, configurable `advantage`, ToTM note)
//! - Massive Damage (System Shock CON DC 15 save + d10 table; instant-death overflow first)
//! - Hybrid Morale (regular NPCs auto `morale-broken` -> AI retreat; Bosses `[MORALE]` DM advisory only; PCs/immune skipped)
//! - Spell Points (DMG point costs, 6th-9th 1/long-rest gate, Pact Magic / Mystic Arcanum separation)
//!
//! All fixtures are synthetic: no copyrighted book text, no save contents.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::ai::{Ai, AiStrategy, BehaviourRole};
use combat_sim::content::schema::{
    Ability, ConditionDef, Creature, Encounter, FlankingMode, FlankingRule, OptionalRulesConfig,
    Rules, Scene, SceneMode,
};
use combat_sim::content::{ContentRegistry, ContentSource};
use combat_sim::dice::DiceRng;
use combat_sim::engine;
use combat_sim::state::{
    AddSpec, CombatOptionsSidecar, EncounterOptions, EncounterState, NewEncounter,
    COMBAT_OPTIONS_FILE, STATE_SCHEMA_VERSION,
};
use serde_json::{json, Value};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "combat-sim-opt-rules-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, Default)]
struct ScriptedRng {
    values: VecDeque<u32>,
}

impl ScriptedRng {
    fn new(values: &[u32]) -> Self {
        Self {
            values: values.iter().copied().collect(),
        }
    }
}

impl DiceRng for ScriptedRng {
    fn roll_die(&mut self, sides: u32) -> u32 {
        self.values
            .pop_front()
            .unwrap_or_else(|| panic!("scripted RNG ran out while rolling d{sides}"))
    }
}

fn source() -> ContentSource {
    ContentSource::new("synthetic-optional-rules", None)
}

fn from_value<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("synthetic content should deserialize")
}

fn insert_condition(registry: &mut ContentRegistry, value: Value) {
    let cond: ConditionDef = from_value(value);
    registry.conditions.insert(cond.id.clone(), cond, source());
}

fn insert_ability(registry: &mut ContentRegistry, value: Value) {
    let ab: Ability = from_value(value);
    registry.abilities.insert(ab.id.clone(), ab, source());
}

fn insert_creature(registry: &mut ContentRegistry, value: Value) {
    let c: Creature = from_value(value);
    registry.creatures.insert(c.id.clone(), c, source());
}

fn base_registry(grid: bool) -> ContentRegistry {
    let mut registry = ContentRegistry {
        ruleset: "2024".to_string(),
        rules: Rules {
            optional_rules: Some(OptionalRulesConfig::default()),
            ..Rules::default()
        },
        ..ContentRegistry::default()
    };

    // Conditions used by flanking / massive damage / morale
    for cond in [
        json!({"id": "incapacitated", "flags": ["incapacitated"]}),
        json!({"id": "stunned", "implies": ["incapacitated"], "flags": ["incapacitated", "no_reactions"]}),
        json!({"id": "morale-broken", "notes": "Morale broken; seeks to flee or surrender."}),
        json!({
            "id": "system-shock-shaken",
            "flags": ["no_reactions"],
            "modifiers": [
                {"applies": "attack_roll", "effect": "disadvantage"},
                {"applies": "check", "effect": "disadvantage"}
            ]
        }),
        json!({"id": "system-shock-reeling", "flags": ["no_reactions"]}),
    ] {
        insert_condition(&mut registry, cond);
    }

    let scene: Scene = if grid {
        from_value(json!({
            "id": "arena-grid",
            "name": "Arena Grid",
            "mode": "grid",
            "light": "bright",
            "grid": {
                "cell": 5,
                "legend": { ".": {"zone": "open"}, "#": {"wall": true} },
                "rows": [
                    "#########",
                    "#.......#",
                    "#.......#",
                    "#.......#",
                    "#########"
                ]
            }
        }))
    } else {
        from_value(json!({
            "id": "arena-totm",
            "name": "Arena ToTM",
            "mode": "zones",
            "light": "bright",
            "zones": [{"id": "engaged"}, {"id": "near"}, {"id": "far"}],
            "edges": [
                {"a": "engaged", "b": "near", "distance": 30},
                {"a": "near", "b": "far", "distance": 30},
                {"a": "engaged", "b": "far", "distance": 60}
            ]
        }))
    };
    let scene_id = scene.id.clone();
    registry.scenes.insert(scene_id.clone(), scene, source());

    // Synthetic creatures
    insert_creature(
        &mut registry,
        json!({
            "id": "hero-a", "name": "Hero A", "kind": "pc", "side": "party",
            "ac": 14, "hp": 40, "speed": {"walk": 30}, "init_bonus": 4, "prof": 2,
            "abilities": {"str": 16, "dex": 12, "con": 14, "int": 10, "wis": 10, "cha": 10},
            "attacks": [{
                "id": "blade", "name": "Blade", "kind": "melee", "reach": 5,
                "to_hit": 5, "damage": [{"dice": "1d8+3", "type": "slashing"}]
            }]
        }),
    );
    insert_creature(
        &mut registry,
        json!({
            "id": "hero-b", "name": "Hero B", "kind": "pc", "side": "party",
            "ac": 14, "hp": 40, "speed": {"walk": 30}, "init_bonus": 3, "prof": 2,
            "abilities": {"str": 14, "dex": 12, "con": 14, "int": 10, "wis": 10, "cha": 10},
            "attacks": [{
                "id": "mace", "name": "Mace", "kind": "melee", "reach": 5,
                "to_hit": 4, "damage": [{"dice": "1d6+2", "type": "bludgeoning"}]
            }]
        }),
    );
    insert_creature(
        &mut registry,
        json!({
            "id": "grunt", "name": "Grunt", "kind": "monster", "side": "enemy",
            "ac": 16, "hp": 20, "speed": {"walk": 30}, "init_bonus": 1, "prof": 2,
            "abilities": {"str": 12, "dex": 12, "con": 10, "int": 8, "wis": 10, "cha": 8},
            "attacks": [{
                "id": "club", "name": "Club", "kind": "melee", "reach": 5,
                "to_hit": 3, "damage": [{"dice": "1d4+1", "type": "bludgeoning"}]
            }]
        }),
    );
    insert_creature(
        &mut registry,
        json!({
            "id": "captain", "name": "Captain", "kind": "monster", "side": "enemy",
            "tags": ["leader"],
            "ac": 15, "hp": 16, "speed": {"walk": 30}, "init_bonus": 2, "prof": 2,
            "abilities": {"str": 14, "dex": 12, "con": 12, "int": 10, "wis": 12, "cha": 12}
        }),
    );
    insert_creature(
        &mut registry,
        json!({
            "id": "overlord", "name": "Overlord", "kind": "monster", "side": "enemy",
            "tags": ["boss"],
            "ac": 17, "hp": 80, "speed": {"walk": 30}, "init_bonus": 2, "prof": 4,
            "legendary_resistance": {"max": 3},
            "abilities": {"str": 18, "dex": 12, "con": 16, "int": 14, "wis": 14, "cha": 16}
        }),
    );
    insert_creature(
        &mut registry,
        json!({
            "id": "skeleton-x", "name": "Skeleton X", "kind": "monster", "side": "enemy",
            "tags": ["undead"],
            "ac": 13, "hp": 20, "speed": {"walk": 30}, "init_bonus": 1, "prof": 2,
            "abilities": {"str": 10, "dex": 14, "con": 12, "int": 6, "wis": 8, "cha": 5}
        }),
    );

    // Spellcaster & spells for Spell Points tests
    insert_ability(
        &mut registry,
        json!({
            "id": "bolt-1", "name": "Bolt 1", "tags": ["spell"],
            "activation": "action", "range": 60,
            "cost": {"resource": "spell-slot-1", "amount": 1},
            "slot_level": 1,
            "target": {"type": "creature", "side": "enemy", "count": 1},
            "effects": [{"attack": {"to_hit": 10, "kind": "ranged", "damage": [{"dice": "1d4", "type": "force"}]}}],
            "spell": {
                "level": 1,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true},
                "upcast": {"text": "higher", "dice_by_level": {"2": "2d4", "3": "3d4"}}
            }
        }),
    );
    insert_ability(
        &mut registry,
        json!({
            "id": "nova-6", "name": "Nova 6", "tags": ["spell"],
            "activation": "action", "range": 60,
            "cost": {"resource": "spell-slot-6", "amount": 1},
            "slot_level": 6,
            "target": {"type": "creature", "side": "enemy", "count": 1},
            "effects": [{"damage": {"dice": "4d6", "type": "force"}}],
            "spell": {
                "level": 6,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true}
            }
        }),
    );
    insert_ability(
        &mut registry,
        json!({
            "id": "pact-blast", "name": "Pact Blast", "tags": ["spell"],
            "activation": "action", "range": 60,
            "cost": {"resource": "pact-slot", "amount": 1},
            "slot_level": 2,
            "target": {"type": "creature", "side": "enemy", "count": 1},
            "effects": [{"damage": {"dice": "2d6", "type": "force"}}],
            "spell": {
                "level": 2,
                "casting_time": {"amount": 1, "unit": "action"},
                "components": {"verbal": true}
            }
        }),
    );
    insert_creature(
        &mut registry,
        json!({
            "id": "caster-sp", "name": "Caster SP", "kind": "pc", "side": "party",
            "level": 11,
            "ac": 12, "hp": 60, "speed": {"walk": 30}, "init_bonus": 4, "prof": 4,
            "abilities": {"str": 8, "dex": 12, "con": 14, "int": 18, "wis": 10, "cha": 10},
            "resources": {
                "spell-points": {"max": 73, "recharge": "long"},
                "spell-points-high-6": {"max": 1, "recharge": "long"},
                "pact-slot": {"max": 2, "recharge": "short"}
            },
            "actions": [
                {"ref": "bolt-1"},
                {"ref": "nova-6"},
                {"ref": "pact-blast"}
            ]
        }),
    );

    let enc: Encounter = from_value(json!({
        "id": "test-enc",
        "name": "Test Encounter",
        "scene": scene_id,
        "party_zone": if grid { "open" } else { "engaged" },
        "members": [{"creature": "grunt", "zone": if grid { "open" } else { "engaged" }}]
    }));
    registry.encounters.insert(enc.id.clone(), enc, source());
    registry
}

fn build_state(
    registry: ContentRegistry,
    party: &[&str],
    adds: &[(&str, u32)],
    opts: EncounterOptions,
) -> EncounterState {
    let new_enc = NewEncounter {
        encounter: "test-enc".to_string(),
        party: party.iter().map(|s| s.to_string()).collect(),
        party_zone: None,
        adds: adds
            .iter()
            .map(|(id, count)| AddSpec {
                creature: id.to_string(),
                count: *count,
                zone: None,
            })
            .collect(),
        in_lair: false,
    };
    let mut state = EncounterState::from_encounter(registry, &new_enc).expect("build encounter");
    state.encounter_options = opts;
    state
}

fn begin_turn(state: &mut EncounterState, actor_name: &str) {
    let actor = state.find_index(actor_name).expect("actor exists");
    state.initiative = (0..state.combatants.len()).collect();
    state.turn = actor;
    state.round = 1;
    state.combatants[actor].action_used = false;
    state.combatants[actor].bonus_action_used = false;
    state.combatants[actor].speed_left = state.combatants[actor].base_speed();
}

// ---------------------------------------------------------------------------
// 1. Flanking tests (Option B: default +2 flat bonus, configurable advantage, Grid only)
// ---------------------------------------------------------------------------

#[test]
fn flanking_default_flat_bonus_and_advantage_and_totm_note() {
    // Grid: Hero A at (2,2), Grunt at (3,2), Hero B at (4,2) -> opposite sides!
    let mut state = build_state(
        base_registry(true),
        &["hero-a", "hero-b"],
        &[],
        EncounterOptions {
            flanking: true,
            ..Default::default()
        },
    );
    let a = state.find_index("Hero A").unwrap();
    let b = state.find_index("Hero B").unwrap();
    let g = state.find_index("Grunt").unwrap();
    state.combatants[a].set_cell(2, 2, "open");
    state.combatants[g].set_cell(3, 2, "open");
    state.combatants[b].set_cell(4, 2, "open");
    assert!(engine::is_flanked(&state, a, g));

    // Roll 9 + 5 (to_hit) + 2 (flanking) = 16 vs AC 16 -> HIT!
    begin_turn(&mut state, "Hero A");
    let mut log = Vec::new();
    engine::attack(
        &mut state,
        "Hero A",
        "Grunt",
        "blade",
        &engine::AttackOptions::default(),
        &mut ScriptedRng::new(&[9, 4]),
        &mut log,
    )
    .expect("flanked attack succeeds");
    assert!(
        log.iter()
            .any(|l| l.contains("flanking") && l.contains("HIT")),
        "expected +2 flanking bonus to turn 9+5=14 into 16 HIT: {log:?}"
    );

    // Move Hero B to (3,1) (adjacent but NOT opposite) -> no flanking.
    state.combatants[b].set_cell(3, 1, "open");
    assert!(!engine::is_flanked(&state, a, g));

    // Put Hero B back opposite, but incapacitate Hero B -> no flanking.
    state.combatants[b].set_cell(4, 2, "open");
    state.combatants[b]
        .conditions
        .push(serde_json::from_value(json!({"condition": "incapacitated"})).unwrap());
    assert!(!engine::is_flanked(&state, a, g));

    // Advantage mode configured via rules.yaml
    let mut reg_adv = base_registry(true);
    reg_adv.rules.optional_rules = Some(OptionalRulesConfig {
        flanking: Some(FlankingRule {
            mode: Some(FlankingMode::Advantage),
            bonus: None,
        }),
        ..Default::default()
    });
    let mut state_adv = build_state(
        reg_adv,
        &["hero-a", "hero-b"],
        &[],
        EncounterOptions {
            flanking: true,
            ..Default::default()
        },
    );
    let a = state_adv.find_index("Hero A").unwrap();
    let b = state_adv.find_index("Hero B").unwrap();
    let g = state_adv.find_index("Grunt").unwrap();
    state_adv.combatants[a].set_cell(2, 2, "open");
    state_adv.combatants[g].set_cell(3, 2, "open");
    state_adv.combatants[b].set_cell(4, 2, "open");
    begin_turn(&mut state_adv, "Hero A");
    let mut log_adv = Vec::new();
    // Advantage rolls 3 and 12 -> takes 12 + 5 = 17 HIT
    engine::attack(
        &mut state_adv,
        "Hero A",
        "Grunt",
        "blade",
        &engine::AttackOptions::default(),
        &mut ScriptedRng::new(&[3, 12, 4]),
        &mut log_adv,
    )
    .expect("advantage flanking attack succeeds");
    assert!(
        log_adv
            .iter()
            .any(|l| l.contains("[adv: flanking]") && l.contains("HIT")),
        "expected [adv: flanking] in log: {log_adv:?}"
    );

    // ToTM mode: flanking ignored with note
    let mut state_totm = build_state(
        base_registry(false),
        &["hero-a", "hero-b"],
        &[],
        EncounterOptions {
            flanking: true,
            ..Default::default()
        },
    );
    begin_turn(&mut state_totm, "Hero A");
    let mut log_totm = Vec::new();
    engine::attack(
        &mut state_totm,
        "Hero A",
        "Grunt",
        "blade",
        &engine::AttackOptions::default(),
        &mut ScriptedRng::new(&[9]),
        &mut log_totm,
    )
    .expect("ToTM attack succeeds");
    assert!(
        log_totm
            .iter()
            .any(|l| l.contains("flanking ignored in ToTM")),
        "expected ToTM flanking note: {log_totm:?}"
    );
}

// ---------------------------------------------------------------------------
// 2. Massive Damage (System Shock CON DC 15 + d10 table)
// ---------------------------------------------------------------------------

#[test]
fn massive_damage_triggers_system_shock_and_respects_instant_death() {
    let opts = EncounterOptions {
        massive_damage: true,
        ..Default::default()
    };

    // Case A: 10 damage on 20 HP Grunt (50% max HP, leaves 10 HP) -> CON save fails (roll 5 vs DC 15), d10=6 -> system-shock-shaken
    let mut state = build_state(base_registry(false), &["hero-a"], &[], opts);
    let mut log = Vec::new();
    engine::damage(
        &mut state,
        "Grunt",
        "10",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[5, 6]),
        &mut log,
    )
    .expect("damage succeeds");
    let g = state.find_index("Grunt").unwrap();
    assert_eq!(state.combatants[g].hp, 10);
    assert!(
        state.combatants[g].has_condition(&state.content, "system-shock-shaken"),
        "expected system-shock-shaken: {log:?}"
    );
    assert!(log.iter().any(|l| l.contains("[MASSIVE DAMAGE]")));

    // Case B: CON save passes (roll 18 vs DC 15) -> no shock condition
    let mut state_pass = build_state(base_registry(false), &["hero-a"], &[], opts);
    let mut log_pass = Vec::new();
    engine::damage(
        &mut state_pass,
        "Grunt",
        "10",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[18]),
        &mut log_pass,
    )
    .expect("damage succeeds");
    let g = state_pass.find_index("Grunt").unwrap();
    assert!(state_pass.combatants[g].conditions.is_empty());
    assert!(log_pass.iter().any(|l| l.contains("PASS")));

    // Case C: d10=1 -> drops to 0 HP (dead for monster)
    let mut state_drop = build_state(base_registry(false), &["hero-a"], &[], opts);
    let mut log_drop = Vec::new();
    engine::damage(
        &mut state_drop,
        "Grunt",
        "10",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[2, 1]),
        &mut log_drop,
    )
    .expect("damage succeeds");
    let g = state_drop.find_index("Grunt").unwrap();
    assert_eq!(state_drop.combatants[g].hp, 0);
    assert!(state_drop.combatants[g].is_dead());

    // Case D: Instant-death overflow on PC (40 HP PC takes 80 damage) -> instant death without triggering System Shock
    let mut state_id = build_state(base_registry(false), &["hero-a"], &[], opts);
    let mut log_id = Vec::new();
    engine::damage(
        &mut state_id,
        "Hero A",
        "80",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut log_id,
    )
    .expect("instant death damage succeeds");
    let a = state_id.find_index("Hero A").unwrap();
    assert!(state_id.combatants[a].is_dead());
    assert!(
        !log_id.iter().any(|l| l.contains("[MASSIVE DAMAGE]")),
        "instant death should not roll massive damage: {log_id:?}"
    );
}

// ---------------------------------------------------------------------------
// 3. Hybrid Morale (Minions Option A auto-retreat; Bosses Option B DM advisory)
// ---------------------------------------------------------------------------

#[test]
fn hybrid_morale_minions_break_and_retreat_while_bosses_advisory_only() {
    let opts = EncounterOptions {
        morale: true,
        ..Default::default()
    };

    // Encounter has: Grunt (20 HP), Captain (leader, 16 HP), Overlord (boss, 80 HP), Skeleton X (undead, 20 HP), Hero A (PC, 40 HP)
    let mut state = build_state(
        base_registry(false),
        &["hero-a"],
        &[("captain", 1), ("overlord", 1), ("skeleton-x", 1)],
        opts,
    );

    // 1) PC drops below 50% HP -> NEVER rolls morale
    let mut log = Vec::new();
    engine::damage(
        &mut state,
        "Hero A",
        "25",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(!engine::is_morale_broken(
        &state,
        state.find_index("Hero A").unwrap()
    ));
    assert!(!log.iter().any(|l| l.contains("[MORALE]")));

    // 2) Undead drops below 50% HP -> immune, never rolls morale
    log.clear();
    engine::damage(
        &mut state,
        "Skeleton X",
        "12",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(!engine::is_morale_broken(
        &state,
        state.find_index("Skeleton X").unwrap()
    ));
    assert!(!log.iter().any(|l| l.contains("[MORALE]")));

    // 3) Boss (Overlord) drops to 40/80 HP (bloodied) -> Option B: emits DM advisory only, NOT morale-broken
    log.clear();
    engine::damage(
        &mut state,
        "Overlord",
        "40",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[]),
        &mut log,
    )
    .unwrap();
    assert!(
        !engine::is_morale_broken(&state, state.find_index("Overlord").unwrap()),
        "Boss must not be forced into morale-broken"
    );
    assert!(
        log.iter()
            .any(|l| l.contains("[MORALE]") && l.contains("(boss)") && l.contains("DM decides")),
        "expected Boss DM advisory log: {log:?}"
    );

    // 4) Regular NPC (Grunt) drops to 10/20 HP (first_bloodied) -> Option A: WIS save fails (roll 3 vs DC 10) -> morale-broken
    log.clear();
    engine::damage(
        &mut state,
        "Grunt",
        "10",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[3]),
        &mut log,
    )
    .unwrap();
    let grunt_idx = state.find_index("Grunt").unwrap();
    assert!(
        engine::is_morale_broken(&state, grunt_idx),
        "expected Grunt to be morale-broken: {log:?}"
    );

    // 5) AI Tactical Planner sees `morale-broken` and switches role to Retreat!
    begin_turn(&mut state, "Grunt");
    let ai = Ai::prepare_with(&state, AiStrategy::Utility);
    let plan = ai.preview_turn(&state).expect("utility plan");
    assert_eq!(plan.profile.role, BehaviourRole::Retreat);
}

#[test]
fn morale_leader_down_and_half_side_down_trigger_remaining_minions() {
    let opts = EncounterOptions {
        morale: true,
        ..Default::default()
    };
    let mut state = build_state(base_registry(false), &["hero-a"], &[("captain", 1)], opts);
    // Kill Captain (16 HP) in one blow -> triggers both leader_down (and half_side_down since 1 of 2 enemies down).
    // Grunt rolls WIS save 4 (fails leader_down) -> gets morale-broken, so half_side_down skips already-broken Grunt.
    let mut log = Vec::new();
    engine::damage(
        &mut state,
        "Captain",
        "20",
        Some("slashing"),
        false,
        &mut ScriptedRng::new(&[4]),
        &mut log,
    )
    .unwrap();
    let grunt_idx = state.find_index("Grunt").unwrap();
    assert!(engine::is_morale_broken(&state, grunt_idx));
    assert!(
        log.iter()
            .any(|l| l.contains("[MORALE]") && l.contains("leader_down")),
        "expected leader_down trigger: {log:?}"
    );
}

// ---------------------------------------------------------------------------
// 4. Spell Points (Option A — engine slot-cost + 6th-9th gate + Pact separation)
// ---------------------------------------------------------------------------

#[test]
fn spell_points_deducts_dmg_costs_enforces_high_level_gate_and_keeps_pact_separate() {
    let opts = EncounterOptions {
        spell_points: true,
        ..Default::default()
    };
    let mut state = build_state(base_registry(false), &["caster-sp"], &[], opts);
    let caster = state.find_index("Caster SP").unwrap();
    assert_eq!(
        state.combatants[caster]
            .resource("spell-points")
            .unwrap()
            .current,
        73
    );

    // Cast level 1 bolt-1 -> costs 2 spell points (73 -> 71)
    begin_turn(&mut state, "Caster SP");
    engine::use_ability(
        &mut state,
        "Caster SP",
        "bolt-1",
        &engine::UseOptions {
            targets: vec!["Grunt".into()],
            ..Default::default()
        },
        &mut ScriptedRng::new(&[15, 2]),
        &mut Vec::new(),
    )
    .expect("level 1 cast via spell points");
    assert_eq!(
        state.combatants[caster]
            .resource("spell-points")
            .unwrap()
            .current,
        71
    );

    // Upcast bolt-1 to level 3 -> costs 5 spell points (71 -> 66)
    state.combatants[caster].action_used = false;
    state.combatants[caster].once_used.clear();
    engine::use_ability(
        &mut state,
        "Caster SP",
        "bolt-1",
        &engine::UseOptions {
            targets: vec!["Grunt".into()],
            slot_level: Some(3),
            ..Default::default()
        },
        &mut ScriptedRng::new(&[15, 1, 1, 1]),
        &mut Vec::new(),
    )
    .expect("level 3 upcast via spell points");
    assert_eq!(
        state.combatants[caster]
            .resource("spell-points")
            .unwrap()
            .current,
        66
    );

    // Cast level 6 nova-6 -> costs 9 spell points (66 -> 57) AND spends spell-points-high-6 (1 -> 0)
    state.combatants[caster].action_used = false;
    state.combatants[caster].once_used.clear();
    let grunt = state.find_index("Grunt").unwrap();
    state.combatants[grunt].hp = 100;
    engine::use_ability(
        &mut state,
        "Caster SP",
        "nova-6",
        &engine::UseOptions {
            targets: vec!["Grunt".into()],
            ..Default::default()
        },
        &mut ScriptedRng::new(&[1, 1, 1, 1]),
        &mut Vec::new(),
    )
    .expect("first 6th-level cast succeeds");
    assert_eq!(
        state.combatants[caster]
            .resource("spell-points")
            .unwrap()
            .current,
        57
    );
    assert_eq!(
        state.combatants[caster]
            .resource("spell-points-high-6")
            .unwrap()
            .current,
        0
    );

    // Second 6th-level cast before long rest -> MUST fail closed (points stay 57)
    state.combatants[caster].action_used = false;
    state.combatants[caster].once_used.clear();
    let err = engine::use_ability(
        &mut state,
        "Caster SP",
        "nova-6",
        &engine::UseOptions {
            targets: vec!["Grunt".into()],
            ..Default::default()
        },
        &mut ScriptedRng::new(&[1, 1, 1, 1]),
        &mut Vec::new(),
    )
    .expect_err("second 6th-level cast must fail under spell points");
    assert!(
        format!("{err:#}").contains("spell-points-high-6"),
        "unexpected error: {err:#}"
    );
    assert_eq!(
        state.combatants[caster]
            .resource("spell-points")
            .unwrap()
            .current,
        57
    );

    // Pact Magic stays completely separate (deducts pact-slot, NOT spell-points)
    state.combatants[caster].action_used = false;
    state.combatants[caster].once_used.clear();
    engine::use_ability(
        &mut state,
        "Caster SP",
        "pact-blast",
        &engine::UseOptions {
            targets: vec!["Grunt".into()],
            ..Default::default()
        },
        &mut ScriptedRng::new(&[1, 1]),
        &mut Vec::new(),
    )
    .expect("pact magic cast stays separate");
    assert_eq!(
        state.combatants[caster]
            .resource("spell-points")
            .unwrap()
            .current,
        57
    );
    assert_eq!(
        state.combatants[caster]
            .resource("pact-slot")
            .unwrap()
            .current,
        1
    );
}

// ---------------------------------------------------------------------------
// 5. Sidecar `combat/options.yaml` auto-read, CLI override & legacy compat
// ---------------------------------------------------------------------------

#[test]
fn cli_quick_inherits_sidecar_hardness_and_optional_rules_with_flag_overrides() {
    let dir = TempDir::new("cli-sidecar");
    let combat_dir = dir.path().join("combat");
    fs::create_dir_all(&combat_dir).unwrap();
    let lib_dir = dir.path().join("lib/common");
    fs::create_dir_all(&lib_dir).unwrap();

    fs::write(
        lib_dir.join("creatures.yaml"),
        serde_json::to_string_pretty(&json!({
            "creatures": [
                {
                    "id": "hero", "name": "Hero", "kind": "pc", "side": "party",
                    "ac": 14, "hp": 30, "speed": {"walk": 30},
                    "abilities": {"str": 14, "dex": 12, "con": 12, "int": 10, "wis": 10, "cha": 10}
                },
                {
                    "id": "gob", "name": "Gob", "kind": "monster", "side": "enemy",
                    "ac": 12, "hp": 10, "speed": {"walk": 30},
                    "abilities": {"str": 8, "dex": 14, "con": 10, "int": 10, "wis": 8, "cha": 8}
                }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let manifest = combat_dir.join("campaign.yaml");
    fs::write(
        &manifest,
        "name: synthetic\nruleset: \"5.5e-srd\"\nlibrary: [\"../lib\"]\nparty: [\"hero\"]\n",
    )
    .unwrap();

    // Write combat/options.yaml with hardness: narrative, flanking: true, morale: true
    let sidecar = CombatOptionsSidecar {
        hardness: Some("narrative".to_string()),
        hardness_scenes: Default::default(),
        hardness_encounters: Default::default(),
        optional_rules: EncounterOptions {
            flanking: true,
            massive_damage: false,
            morale: true,
            spell_points: false,
            encumbrance: false,
        },
    };
    fs::write(
        combat_dir.join(COMBAT_OPTIONS_FILE),
        serde_norway::to_string(&sidecar).unwrap(),
    )
    .unwrap();

    // 1) `quick` without --mode inherits ToTM from hardness=narrative AND flanking+morale
    let st1_path = combat_dir.join("q1.state.json");
    let out = Command::new(env!("CARGO_BIN_EXE_combat-sim"))
        .arg("--campaign")
        .arg(&manifest)
        .arg("--state")
        .arg(&st1_path)
        .args(["quick", "--foe", "gob:2"])
        .output()
        .expect("run quick");
    assert!(
        out.status.success(),
        "quick failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let st1 = EncounterState::load(&st1_path).expect("load q1");
    assert_eq!(st1.schema_version, STATE_SCHEMA_VERSION);
    assert_eq!(st1.scene.as_deref().unwrap().mode, SceneMode::Zones);
    assert!(st1.encounter_options.flanking);
    assert!(st1.encounter_options.morale);
    assert!(!st1.encounter_options.massive_damage);
    assert!(!st1.encounter_options.spell_points);

    // 2) `quick --mode grid --massive-damage` overrides hardness to Grid and adds massive_damage
    let st2_path = combat_dir.join("q2.state.json");
    let out2 = Command::new(env!("CARGO_BIN_EXE_combat-sim"))
        .arg("--campaign")
        .arg(&manifest)
        .arg("--state")
        .arg(&st2_path)
        .args([
            "quick",
            "--mode",
            "grid",
            "--massive-damage",
            "--foe",
            "gob:1",
        ])
        .output()
        .expect("run quick override");
    assert!(
        out2.status.success(),
        "quick override failed: {}",
        String::from_utf8_lossy(&out2.stderr)
    );
    let st2 = EncounterState::load(&st2_path).expect("load q2");
    assert_eq!(st2.scene.as_deref().unwrap().mode, SceneMode::Grid);
    assert!(st2.encounter_options.flanking);
    assert!(st2.encounter_options.morale);
    assert!(st2.encounter_options.massive_damage);

    // 3) Legacy state without encounter_options / morale loads with defaults & saves byte-identically
    let default_state = build_state(
        base_registry(false),
        &["hero-a"],
        &[],
        EncounterOptions::default(),
    );
    let json_text = serde_json::to_string_pretty(&default_state).unwrap();
    assert!(!json_text.contains("encounter_options"));
    assert!(!json_text.contains("\"morale\""));
    let legacy_path = dir.path().join("legacy.state.json");
    fs::write(&legacy_path, &json_text).unwrap();
    let reloaded = EncounterState::load(&legacy_path).expect("reload legacy");
    let resaved_path = dir.path().join("resaved.state.json");
    reloaded.save(&resaved_path).expect("resave legacy");
    assert_eq!(
        fs::read(&legacy_path).unwrap(),
        fs::read(&resaved_path).unwrap()
    );
}
