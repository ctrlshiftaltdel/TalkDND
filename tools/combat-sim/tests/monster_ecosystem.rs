//! Phase L2.2 monster ecosystem integration tests:
//! - Generic `DropToZeroSaveSpec` (Undead Fortitude) + static `content check` validation
//! - Pack Tactics, Magic Resistance, Regeneration (+ fire/acid suppression)
//! - Recharge 5-6 breath weapons + Search AI usage
//! - Monster spellcasting (2014 & 2024) & 2024 on-hit auto conditions
//! - Retirement of `LetsPlay/Rules/combat/2014/srd/srd-monsters.yaml`

use std::collections::VecDeque;
use std::path::Path;

use combat_sim::ai::{Ai, AiStrategy};
use combat_sim::content::schema::{
    Ability, AbilityName, Activation, DropToZeroSaveSpec, Encounter, Scene,
};
use combat_sim::content::{self, ContentRegistry, ContentSource, ContentSources};
use combat_sim::dice::DiceRng;
use combat_sim::engine;
use combat_sim::state::{EncounterState, NewEncounter};
use serde_json::{json, Value};

#[derive(Debug)]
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
    fn roll_die(&mut self, _sides: u32) -> u32 {
        self.values.pop_front().unwrap_or(10)
    }
}

fn load_real_registry(fixture: &str) -> ContentRegistry {
    let manifest =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/rulesets/{fixture}"));
    ContentSources {
        campaign: Some(manifest),
        ..ContentSources::default()
    }
    .load()
    .expect("load real registry")
}

fn build_grid_encounter(fixture: &str, members: Vec<Value>) -> EncounterState {
    let mut reg = load_real_registry(fixture);
    let src = ContentSource::new("synthetic-l2-2", None);
    let scene: Scene = serde_json::from_value(json!({
        "id": "l22-grid",
        "name": "L2.2 Grid",
        "mode": "grid",
        "cell_height_ft": 5,
        "zones": [{"id": "floor"}],
        "grid": {
            "cell": 5,
            "legend": {".": {}},
            "rows": vec![".".repeat(12); 12]
        }
    }))
    .expect("scene");
    reg.scenes.insert(scene.id.clone(), scene, src.clone());

    let enc: Encounter = serde_json::from_value(json!({
        "id": "l22-fight",
        "name": "L2.2 Fight",
        "scene": "l22-grid",
        "party_zone": "floor",
        "members": members
    }))
    .expect("encounter");
    reg.encounters.insert(enc.id.clone(), enc, src);

    let mut state = EncounterState::from_encounter(
        reg,
        &NewEncounter {
            encounter: "l22-fight".into(),
            party: Vec::new(),
            party_zone: Some("floor".into()),
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("new encounter");
    state.initiative = (0..state.combatants.len()).collect();
    state.round = 1;
    state.turn = 0;
    state
}

#[test]
fn legacy_2014_srd_monsters_yaml_is_retired_and_pack_supplies_spatial_fields() {
    let legacy = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../LetsPlay/Rules/combat/2014/srd/srd-monsters.yaml");
    assert!(
        !legacy.exists(),
        "2014/srd/srd-monsters.yaml must be retired in Phase L2.2"
    );

    let reg14 = load_real_registry("real-2014.yaml");
    let air = reg14.creatures.get("air-elemental").expect("air-elemental");
    assert!(air.speed().hover, "2014 air-elemental must hover from pack");
    let worm = reg14.creatures.get("purple-worm").expect("purple-worm");
    assert!(
        worm.speed().burrow > 0,
        "2014 purple-worm must burrow from pack"
    );

    let reg24 = load_real_registry("real-2024.yaml");
    let air24 = reg24.creatures.get("air-elemental").expect("air-elemental");
    assert!(air24.speed().hover, "2024 air-elemental must hover");
    let worm24 = reg24.creatures.get("purple-worm").expect("purple-worm");
    assert!(worm24.speed().burrow > 0, "2024 purple-worm must burrow");
}

#[test]
fn drop_to_zero_save_static_validation_rejects_invalid_configs() {
    let mut reg = ContentRegistry::default();
    let base_ability = Ability {
        id: "bad-dtz".to_string(),
        name: Some("Bad DTZ".to_string()),
        tags: Vec::new(),
        activation: Activation::Action, // invalid: must be passive
        cost: None,
        slot_level: None,
        slot_scale: None,
        drop_to_zero_save: Some(DropToZeroSaveSpec {
            ability: AbilityName::Con,
            dc_base: 0, // invalid: must be > 0
            add_damage_to_dc: true,
            exclude_crit: true,
            exclude_damage_types: vec!["".to_string()], // invalid: empty string
        }),
        range: None,
        target: None,
        area: None,
        zone: None,
        aura: None,
        metamagic: None,
        sustained_action: None,
        concentration: false,
        no_concentration_at_slot: None,
        duration: None,
        effects: Vec::new(),
        triggers: Vec::new(),
        extra_attacks: None,
        modifiers: Vec::new(),
        ai: None,
        manual: None,
        source: None,
        todo: Vec::new(),
        notes: None,
        description: None,
        spell: None,
        spell_catalog: None,
    };
    reg.abilities.insert(
        base_ability.id.clone(),
        base_ability,
        ContentSource::new("synthetic", None),
    );
    let report = content::check(&reg);
    let msgs: Vec<String> = report.issues.iter().map(|i| i.message.clone()).collect();
    assert!(
        msgs.iter()
            .any(|m| m.contains("requires `activation: passive`")),
        "{msgs:?}"
    );
    assert!(
        msgs.iter()
            .any(|m| m.contains("`drop_to_zero_save.dc_base` must be positive")),
        "{msgs:?}"
    );
    assert!(
        msgs.iter()
            .any(|m| m.contains("must not contain empty entries")),
        "{msgs:?}"
    );
}

#[test]
fn undead_fortitude_clamps_to_1_hp_and_skips_crit_or_radiant() {
    let mut state = build_grid_encounter(
        "real-2014.yaml",
        vec![json!({"creature": "zombie", "name": "Zombie", "side": "enemy", "pos": [2, 2]})],
    );
    state.combatants[0].hp = 5;

    // 1. Normal lethal slashing damage (6 dmg => DC 5+6=11); Zombie CON save is +3; roll 10 => 13 >= 11 => 1 HP!
    let mut rng = ScriptedRng::new(&[10]);
    let mut log = Vec::new();
    engine::damage(
        &mut state,
        "Zombie",
        "6",
        Some("slashing"),
        false,
        &mut rng,
        &mut log,
    )
    .expect("damage");
    assert_eq!(
        state.combatants[0].hp, 1,
        "expected 1 HP on passed save: {log:?}"
    );
    assert!(!state.combatants[0].is_dead());

    // 2. Radiant damage bypasses Undead Fortitude even with a natural 20 waiting in RNG.
    let mut rng = ScriptedRng::new(&[20]);
    let mut log = Vec::new();
    engine::damage(
        &mut state,
        "Zombie",
        "5",
        Some("radiant"),
        false,
        &mut rng,
        &mut log,
    )
    .expect("radiant damage");
    assert_eq!(
        state.combatants[0].hp, 0,
        "radiant must bypass save: {log:?}"
    );
    assert!(state.combatants[0].is_dead());

    // 3. Critical hit also bypasses Undead Fortitude.
    state.combatants[0].hp = 5;
    state.combatants[0].dead = false;
    state.combatants[0].conditions.clear();
    let mut rng = ScriptedRng::new(&[20]);
    let mut log = Vec::new();
    engine::damage(
        &mut state,
        "Zombie",
        "6",
        Some("slashing"),
        true,
        &mut rng,
        &mut log,
    )
    .expect("crit damage");
    assert_eq!(state.combatants[0].hp, 0, "crit must bypass save: {log:?}");
    assert!(state.combatants[0].is_dead());
}

#[test]
fn pack_tactics_magic_resistance_regeneration_and_breath_are_structured_in_both_editions() {
    for fixture in ["real-2014.yaml", "real-2024.yaml"] {
        let reg = load_real_registry(fixture);

        // Pack Tactics on wolf
        let wolf = reg.creatures.get("wolf").expect("wolf");
        assert!(
            wolf.features
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .any(|e| e.id().ends_with("-pack-tactics")),
            "{fixture}: wolf missing pack-tactics"
        );

        // Magic Resistance on quasit
        let quasit = reg.creatures.get("quasit").expect("quasit");
        assert!(
            quasit
                .features
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .any(|e| e.id().ends_with("-magic-resistance")),
            "{fixture}: quasit missing magic-resistance"
        );

        // Regeneration on shield-guardian (from pack, not overridden by handcrafted monsters)
        let sg = reg
            .creatures
            .get("shield-guardian")
            .expect("shield-guardian");
        let has_regen_trigger = sg.features.as_deref().unwrap_or(&[]).iter().any(|e| {
            matches!(
                e,
                combat_sim::content::schema::AbilityEntry::Inline(ab)
                    if ab.id.ends_with("-regeneration") && !ab.triggers.is_empty()
            )
        });
        assert!(
            has_regen_trigger,
            "{fixture}: shield-guardian missing regeneration trigger"
        );

        // Recharge 5-6 breath weapon on young-red-dragon (from pack)
        let dragon = reg
            .creatures
            .get("young-red-dragon")
            .expect("young-red-dragon");
        let has_breath_res = dragon
            .resources
            .as_ref()
            .is_some_and(|r| r.keys().any(|k| k.contains("fire-breath")));
        assert!(
            has_breath_res,
            "{fixture}: young-red-dragon missing recharge breath resource"
        );

        // Legendary Resistance & Actions on adult-black-dragon (from pack)
        let black = reg
            .creatures
            .get("adult-black-dragon")
            .expect("adult-black-dragon");
        assert!(
            black.legendary_resistance.is_some(),
            "{fixture}: adult-black-dragon missing legendary_resistance"
        );
        assert!(
            black.legendary_actions.is_some(),
            "{fixture}: adult-black-dragon missing legendary_actions"
        );
    }
}

#[test]
fn recharge_breath_auto_recharges_and_search_ai_uses_it() {
    let mut state = build_grid_encounter(
        "real-2014.yaml",
        vec![
            json!({"creature": "young-red-dragon", "name": "Dragon", "side": "enemy", "pos": [1, 2]}),
            json!({"creature": "knight", "name": "Knight 1", "side": "party", "pos": [4, 2]}),
            json!({"creature": "knight", "name": "Knight 2", "side": "party", "pos": [5, 2]}),
            json!({"creature": "knight", "name": "Knight 3", "side": "party", "pos": [5, 3]}),
        ],
    );

    // Dragon spends breath resource via Search AI, then verify recharge on roll 6.
    let ai = Ai::prepare_with(&state, AiStrategy::Search);
    let mut rng = ScriptedRng::new(&[10; 32]);
    let mut log = Vec::new();
    ai.take_turn(&mut state, &mut rng, &mut log)
        .expect("AI turn");
    let breath_key = state.combatants[0]
        .resources
        .keys()
        .find(|k| k.contains("fire-breath"))
        .cloned()
        .expect("breath resource");
    assert_eq!(
        state.combatants[0].resources[&breath_key].current, 0,
        "Search AI should spend fire-breath when enemies are in cone: {log:?}"
    );

    // Advance back to dragon's turn with a d6 roll of 6 => auto-recharges!
    let mut rng = ScriptedRng::new(&[6, 6, 6, 6, 6, 6]);
    let mut log = Vec::new();
    for _ in 0..state.initiative.len() {
        engine::next_turn(&mut state, &mut rng, &mut log).expect("next turn");
        if state.current_index() == Some(0) {
            break;
        }
    }
    assert_eq!(state.current_index(), Some(0));
    assert_eq!(
        state.combatants[0].resources[&breath_key].current, 1,
        "fire-breath should auto-recharge on 6: {log:?}"
    );
}

#[test]
fn monster_spellcasting_and_2024_on_hit_conditions_are_mechanized() {
    let reg14 = load_real_registry("real-2014.yaml");
    let acolyte = reg14.creatures.get("acolyte").expect("2014 acolyte");
    assert!(acolyte.spellcasting.is_some(), "2014 acolyte spellcasting");
    assert!(
        acolyte
            .resources
            .as_ref()
            .is_some_and(|r| r.contains_key("spell-slot-1")),
        "2014 acolyte spell-slot-1"
    );
    assert!(
        !acolyte.actions.as_deref().unwrap_or(&[]).is_empty(),
        "2014 acolyte structured spell refs"
    );

    let reg24 = load_real_registry("real-2024.yaml");
    let dire_wolf = reg24.creatures.get("dire-wolf").expect("2024 dire-wolf");
    let bite = dire_wolf
        .attacks
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .find(|a| a.id == "bite")
        .expect("dire-wolf bite");
    assert!(
        !bite.on_hit.is_empty(),
        "2024 dire-wolf bite must carry structured on_hit condition"
    );
}
