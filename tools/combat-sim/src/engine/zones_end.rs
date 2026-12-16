use super::zones::{replace_all_main_dice, scale_zone_effects};
use super::*;
use crate::state::ActiveZone;

/// Increments `charge_stacks` at the end of `actor`'s turn for active zones
/// owned by `actor` that declare `charge_dice_per_turn`.
pub(super) fn charge_caster_zones(state: &mut EncounterState, actor: usize, log: &mut dyn LogSink) {
    let caster_name = state.combatants[actor].name.clone();
    let mut ids: Vec<String> = state
        .zones
        .iter()
        .filter(|zone| zone.source.as_deref() == Some(caster_name.as_str()))
        .map(|zone| zone.id.clone())
        .collect();
    ids.sort();
    for id in ids {
        let Some(ability_id) = state
            .zones
            .iter()
            .find(|zone| zone.id == id)
            .map(|zone| zone.ability.clone())
        else {
            continue;
        };
        let Some(charge_dice) = state
            .content
            .abilities
            .get(&ability_id)
            .and_then(|ability| ability.zone.as_ref())
            .and_then(|zone_spec| zone_spec.charge_dice_per_turn.clone())
        else {
            continue;
        };
        if let Some(zone) = state.zones.iter_mut().find(|zone| zone.id == id) {
            zone.charge_stacks = zone.charge_stacks.saturating_add(1);
            log.log(format_args!(
                "ZONE CHARGED: {} ({}) (+{}, stacks: {})",
                zone.id, zone.ability, charge_dice, zone.charge_stacks
            ));
        }
    }
}

/// Fires `zone.triggers.on_end` for every living, non-dormant member captured
/// before the zone was removed, adding any accumulated `charge_stacks`.
pub(super) fn fire_zone_on_end(
    state: &mut EncounterState,
    zone: &ActiveZone,
    members: &[usize],
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    let Some(ability) = state.content.abilities.get(&zone.ability).cloned() else {
        return;
    };
    let Some(zone_spec) = ability.zone.as_ref() else {
        return;
    };
    if zone_spec.triggers.on_end.is_empty() {
        return;
    }
    let mut effects = scale_zone_effects(&ability, zone.cast_level, &zone_spec.triggers.on_end);
    if zone.charge_stacks > 0 {
        if let Some(per_turn) = zone_spec.charge_dice_per_turn.as_deref() {
            effects = add_charge_dice_to_effects(&effects, per_turn, zone.charge_stacks);
        }
    }
    let source_actor = zone
        .source
        .as_deref()
        .and_then(|name| state.find_index(name).ok())
        .unwrap_or(0);
    let mut effect_source = EffectSource::from_ability(&ability, &BTreeMap::new());
    if let Some(level) = zone.cast_level {
        effect_source.slot_level = Some(level as i32);
    }
    for &member in members {
        if state.combatants[member].dormant || state.combatants[member].is_dead() {
            continue;
        }
        let context = EffectContext {
            actor: source_actor,
            target: Some(member),
            source: Some(effect_source.clone()),
            attack: None,
            option: None,
            crit: false,
            damage_dealt: 0,
            damage_scale: 1.0,
            has_advantage: false,
            has_disadvantage: false,
            dc_override: zone.dc,
        };
        if let Err(error) = apply_effects(state, &context, &effects, rng, log) {
            log.log(format_args!("ZONE TRIGGER ERROR: {error}"));
        }
    }
}

fn add_charge_dice_to_effects(effects: &[Effect], per_turn: &str, stacks: u32) -> Vec<Effect> {
    let Some(current) = first_main_dice(effects) else {
        return effects.to_vec();
    };
    let combined = combine_charge_dice(&current, per_turn, stacks);
    replace_all_main_dice(effects, &combined)
}

fn first_main_dice(effects: &[Effect]) -> Option<String> {
    for effect in effects {
        match effect {
            Effect::Attack(attack) if !attack.damage.is_empty() => {
                return Some(attack.damage[0].dice.as_text());
            }
            Effect::Save(save) => {
                if let Some(Effect::Damage(damage)) = save
                    .on_fail
                    .iter()
                    .find(|inner| matches!(inner, Effect::Damage(_)))
                {
                    return Some(damage.dice.as_text());
                }
            }
            Effect::Heal(heal) if heal.dice.is_some() => {
                return heal.dice.as_ref().map(ExprValue::as_text);
            }
            Effect::TempHp(temp_hp) => return Some(temp_hp.dice.as_text()),
            Effect::Damage(damage) => return Some(damage.dice.as_text()),
            _ => {}
        }
    }
    None
}

fn combine_charge_dice(base: &str, per_turn: &str, stacks: u32) -> String {
    if let (Some((b_n, b_s)), Some((p_n, p_s))) =
        (parse_simple_dice(base), parse_simple_dice(per_turn))
    {
        if b_s == p_s {
            return format!("{}d{}", b_n + p_n * stacks, b_s);
        }
    }
    let mut parts = vec![base.trim().to_string()];
    if let Some((p_n, p_s)) = parse_simple_dice(per_turn) {
        parts.push(format!("{}d{}", p_n * stacks, p_s));
    } else {
        for _ in 0..stacks {
            parts.push(per_turn.trim().to_string());
        }
    }
    parts.join("+")
}

fn parse_simple_dice(expr: &str) -> Option<(u32, u32)> {
    let trimmed = expr.trim();
    let (count, sides) = trimmed
        .split_once('d')
        .or_else(|| trimmed.split_once('D'))?;
    let count: u32 = count.parse().ok()?;
    let sides: u32 = sides.parse().ok()?;
    Some((count, sides))
}
