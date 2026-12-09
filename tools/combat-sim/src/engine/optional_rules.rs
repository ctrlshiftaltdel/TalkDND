//! Data-driven DMG Optional Rules execution (Phase H3):
//! - Flanking (Grid only; default +2 flat melee bonus, configurable to advantage via `rules.yaml`)
//! - Massive Damage (System Shock CON save + d10 table on single-instance HP damage >= 50% max HP)
//! - Hybrid Morale (Minions/regular NPCs auto-apply `morale-broken`; Bosses emit `[MORALE]` DM advisory only; PCs/party never forced)

use super::*;
use crate::content::schema::{
    FlankingMode, FlankingRule, MassiveDamageEffect, MassiveDamageEntry, MassiveDamageRule,
    MoraleRule,
};

// ---------------------------------------------------------------------------
// Flanking (Grid only; Option B default +2 flat bonus, supports advantage mode)
// ---------------------------------------------------------------------------

/// Effective flanking configuration from `rules.yaml` (defaults to +2 flat bonus).
pub(super) fn flanking_rule(state: &EncounterState) -> FlankingRule {
    state
        .content
        .rules
        .optional_rules
        .as_ref()
        .and_then(|o| o.flanking.clone())
        .unwrap_or_default()
}

/// Whether `attacker` is flanking `target` on a tactical grid:
/// - Both `attacker` and at least one active, non-incapacitated ally on the
///   same side are adjacent (5 ft / 1 Chebyshev cell) to `target`.
/// - They occupy opposite sides/corners across `target`.
///
/// Returns `false` in ToTM (`SceneMode::Zones`) or when cells are unavailable.
pub fn is_flanked(state: &EncounterState, attacker: usize, target: usize) -> bool {
    if attacker == target {
        return false;
    }
    let Some(scene) = state.scene.as_deref() else {
        return false;
    };
    if scene.mode != SceneMode::Grid {
        return false;
    }
    let Some([ax, ay]) = state.combatants[attacker].cell() else {
        return false;
    };
    let Some([tx, ty]) = state.combatants[target].cell() else {
        return false;
    };
    if !state.combatants[attacker].is_active()
        || has_flag(state, attacker, ConditionFlag::Incapacitated)
        || state.combatants[attacker].has_condition(&state.content, "incapacitated")
    {
        return false;
    }
    let dx1 = ax - tx;
    let dy1 = ay - ty;
    // Attacker must be adjacent (1 cell / 5 ft) to target.
    if dx1.abs().max(dy1.abs()) != 1 {
        return false;
    }
    let attacker_side = state.combatants[attacker].side.as_str();
    let target_large = state.combatants[target].spatial_footprint().width > 1
        || state.combatants[target].spatial_footprint().depth > 1;

    for (ally_idx, ally) in state.combatants.iter().enumerate() {
        if ally_idx == attacker || ally_idx == target {
            continue;
        }
        if ally.side.as_str() != attacker_side {
            continue;
        }
        if !ally.is_active()
            || has_flag(state, ally_idx, ConditionFlag::Incapacitated)
            || ally.has_condition(&state.content, "incapacitated")
        {
            continue;
        }
        let Some([bx, by]) = ally.cell() else {
            continue;
        };
        let dx2 = bx - tx;
        let dy2 = by - ty;
        if dx2.abs().max(dy2.abs()) != 1 {
            continue;
        }
        // Standard Medium/Small opposite-side check: exact opposite vector
        // (e.g. N vs S, NE vs SW). For Large+ footprints, any opposing quadrant
        // (negative dot product) qualifies.
        let opposite = if target_large {
            dx1 * dx2 + dy1 * dy2 < 0
        } else {
            dx1 == -dx2 && dy1 == -dy2
        };
        if opposite {
            return true;
        }
    }
    false
}

/// Applies Flanking to an attack roll when `state.encounter_options.flanking` is on.
pub(super) fn apply_flanking_to_attack(
    state: &EncounterState,
    attacker: usize,
    target: usize,
    is_melee: bool,
    has_advantage: &mut bool,
    advantage_sources: &mut Vec<String>,
    bonuses: &mut Vec<BonusTerm>,
    log: &mut dyn LogSink,
) {
    if !state.encounter_options.flanking || !is_melee {
        return;
    }
    if state
        .scene
        .as_deref()
        .is_some_and(|scene| scene.mode == SceneMode::Zones)
    {
        if log.enabled() {
            log.log(format_args!(
                "note: flanking ignored in ToTM mode (requires Grid)"
            ));
        }
        return;
    }
    if !is_flanked(state, attacker, target) {
        return;
    }
    let rule = flanking_rule(state);
    match rule.effective_mode() {
        FlankingMode::FlatBonus => {
            let bonus = rule.effective_bonus();
            if bonus != 0 {
                bonuses.push(flat_bonus_term(bonus, "flanking"));
            }
        }
        FlankingMode::Advantage => {
            *has_advantage = true;
            advantage_sources.push("flanking".to_string());
        }
    }
}

/// Computes flanking forecast adjustment `(flat_bonus, grants_advantage)` for AI planners.
pub(super) fn flanking_forecast(
    state: &EncounterState,
    attacker: usize,
    target: usize,
    is_melee: bool,
) -> (i32, bool) {
    if !state.encounter_options.flanking || !is_melee || !is_flanked(state, attacker, target) {
        return (0, false);
    }
    let rule = flanking_rule(state);
    match rule.effective_mode() {
        FlankingMode::FlatBonus => (rule.effective_bonus(), false),
        FlankingMode::Advantage => (0, true),
    }
}

// ---------------------------------------------------------------------------
// Massive Damage (System Shock d10 table)
// ---------------------------------------------------------------------------

fn default_massive_damage_table() -> Vec<MassiveDamageEntry> {
    vec![
        MassiveDamageEntry {
            min: 1,
            max: 1,
            effect: MassiveDamageEffect::DropToZero,
            condition: None,
            note: "Drop to 0 HP".to_string(),
        },
        MassiveDamageEntry {
            min: 2,
            max: 3,
            effect: MassiveDamageEffect::DropToZeroStable,
            condition: None,
            note: "Drop to 0 HP and stable".to_string(),
        },
        MassiveDamageEntry {
            min: 4,
            max: 5,
            effect: MassiveDamageEffect::StunnedUntilEndOfNextTurn,
            condition: Some("incapacitated".to_string()),
            note: "Incapacitated by system shock until end of next turn".to_string(),
        },
        MassiveDamageEntry {
            min: 6,
            max: 7,
            effect: MassiveDamageEffect::NoReactionsAndDisadvantage,
            condition: Some("system-shock-shaken".to_string()),
            note: "No reactions; disadvantage on attacks and ability checks until end of next turn"
                .to_string(),
        },
        MassiveDamageEntry {
            min: 8,
            max: 10,
            effect: MassiveDamageEffect::NoReactions,
            condition: Some("system-shock-reeling".to_string()),
            note: "No reactions until end of next turn".to_string(),
        },
    ]
}

fn massive_damage_rule(state: &EncounterState) -> MassiveDamageRule {
    state
        .content
        .rules
        .optional_rules
        .as_ref()
        .and_then(|o| o.massive_damage.clone())
        .unwrap_or_default()
}

/// Evaluates the DMG Massive Damage optional rule after a single damage
/// instance leaves `target` alive (`hp > 0`).
pub(super) fn check_massive_damage(
    state: &mut EncounterState,
    target: usize,
    source: usize,
    hp_damage: i32,
    max_hp: i32,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    if !state.encounter_options.massive_damage
        || hp_damage <= 0
        || state.combatants[target].hp <= 0
        || state.combatants[target].is_dead()
    {
        return;
    }
    let rule = massive_damage_rule(state);
    let threshold = ((max_hp as f64) * rule.effective_threshold_ratio())
        .floor()
        .max(1.0) as i32;
    if hp_damage < threshold {
        return;
    }
    let ability = rule.effective_save_ability();
    let dc = rule.effective_save_dc();
    let bonus = state.combatants[target].save_bonus(ability);
    let roll = roll_d20(
        state,
        target,
        bonus,
        RollMode::Normal,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        rng,
    );
    let passed = roll.total >= dc;
    let name = state.combatants[target].name.clone();
    if log.enabled() {
        log.log(format_args!(
            "[MASSIVE DAMAGE] {name} took {hp_damage}/{max_hp} HP (>= {threshold}): {} save {} vs DC {dc} — {}",
            ability.as_str().to_ascii_uppercase(),
            roll.text(),
            if passed { "PASS" } else { "FAIL" }
        ));
    }
    if passed {
        return;
    }

    let shock_roll = rng.roll_die(10);
    let table = rule.table.unwrap_or_else(default_massive_damage_table);
    let entry = table
        .iter()
        .find(|e| shock_roll >= e.min && shock_roll <= e.max)
        .cloned()
        .unwrap_or(MassiveDamageEntry {
            min: 8,
            max: 10,
            effect: MassiveDamageEffect::NoReactions,
            condition: Some("system-shock-reeling".to_string()),
            note: "No reactions until end of next turn".to_string(),
        });

    if log.enabled() {
        log.log(format_args!(
            "[MASSIVE DAMAGE] {name} System Shock d10={shock_roll}: {}",
            entry.note
        ));
    }

    match entry.effect {
        MassiveDamageEffect::DropToZero => {
            state.combatants[target].hp = 0;
            clear_ready_if_any(state, target, "massive damage", log);
            break_concentration(state, target, log);
            if state.combatants[target].makes_death_saves() {
                apply_dying(state, target, log);
            } else {
                state.combatants[target].dead = true;
                on_death(state, target, log);
                if log.enabled() {
                    log.log(format_args!("{name} is dead (massive damage shock)"));
                }
            }
        }
        MassiveDamageEffect::DropToZeroStable => {
            state.combatants[target].hp = 0;
            clear_ready_if_any(state, target, "massive damage", log);
            break_concentration(state, target, log);
            knock_out(state, target, source, log);
        }
        MassiveDamageEffect::StunnedUntilEndOfNextTurn => {
            let cond = entry.condition.as_deref().unwrap_or("incapacitated");
            apply_shock_condition(state, target, cond, rng, log);
        }
        MassiveDamageEffect::NoReactionsAndDisadvantage => {
            let cond = entry.condition.as_deref().unwrap_or("system-shock-shaken");
            apply_shock_condition(state, target, cond, rng, log);
        }
        MassiveDamageEffect::NoReactions => {
            let cond = entry.condition.as_deref().unwrap_or("system-shock-reeling");
            apply_shock_condition(state, target, cond, rng, log);
        }
    }
}

fn apply_shock_condition(
    state: &mut EncounterState,
    target: usize,
    condition_id: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    let target_name = state.combatants[target].name.clone();
    let duration = Duration {
        rounds: None,
        minutes: None,
        permanent: None,
        until: Some(DurationUntil::EndOfTargetNextTurn),
        ends_on: Vec::new(),
    };
    let _ = apply_condition_internal(
        state,
        target,
        condition_id,
        None,
        None,
        Some(duration),
        Some(target_name),
        None,
        Vec::new(),
        Some("massive-damage".to_string()),
        None,
        false,
        rng,
        log,
    );
}

// ---------------------------------------------------------------------------
// Hybrid Morale (Minions Option A auto-retreat, Bosses Option B DM advisory)
// ---------------------------------------------------------------------------

fn morale_rule(state: &EncounterState) -> MoraleRule {
    state
        .content
        .rules
        .optional_rules
        .as_ref()
        .and_then(|o| o.morale.clone())
        .unwrap_or_default()
}

fn has_any_tag(combatant: &CombatantState, tags: &[String]) -> bool {
    combatant
        .tags()
        .iter()
        .any(|t| tags.iter().any(|needle| t.eq_ignore_ascii_case(needle)))
}

fn is_morale_immune(combatant: &CombatantState, rule: &MoraleRule) -> bool {
    if combatant.is_pc() || combatant.side.as_str() == "party" {
        return true;
    }
    let default_immune = [
        "morale-immune".to_string(),
        "undead".to_string(),
        "construct".to_string(),
    ];
    let tags = rule.immune_tags.as_deref().unwrap_or(&default_immune);
    has_any_tag(combatant, tags)
}

pub(super) fn is_morale_boss(combatant: &CombatantState, rule: &MoraleRule) -> bool {
    if combatant.creature.legendary_resistance.is_some()
        || combatant.creature.legendary_actions.is_some()
    {
        return true;
    }
    let default_boss = ["boss".to_string(), "elite".to_string()];
    let tags = rule.boss_tags.as_deref().unwrap_or(&default_boss);
    has_any_tag(combatant, tags)
}

fn is_morale_leader(combatant: &CombatantState, rule: &MoraleRule) -> bool {
    if is_morale_boss(combatant, rule) {
        return true;
    }
    let default_leader = [
        "leader".to_string(),
        "boss".to_string(),
        "captain".to_string(),
        "commander".to_string(),
    ];
    let tags = rule.leader_tags.as_deref().unwrap_or(&default_leader);
    has_any_tag(combatant, tags)
}

/// Checks whether a combatant currently has the configured morale-broken condition.
pub fn is_morale_broken(state: &EncounterState, index: usize) -> bool {
    let broken_id = state
        .content
        .rules
        .optional_rules
        .as_ref()
        .and_then(|o| o.morale.as_ref())
        .map(MoraleRule::effective_broken_condition)
        .unwrap_or("morale-broken");
    state.combatants[index].has_condition(&state.content, broken_id)
}

/// Evaluates DMG Morale triggers (`first_bloodied`, `leader_down`, `half_side_down`)
/// after `target` takes HP damage.
pub(super) fn check_morale_triggers(
    state: &mut EncounterState,
    target: usize,
    before_hp: i32,
    max_hp: i32,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    if !state.encounter_options.morale {
        return;
    }
    // PCs and party side are never forced to roll morale.
    if state.combatants[target].is_pc() || state.combatants[target].side.as_str() == "party" {
        return;
    }
    let rule = morale_rule(state);
    let target_name = state.combatants[target].name.clone();
    let target_side = state.combatants[target].side.as_str().to_string();
    let after_hp = state.combatants[target].hp;
    let bloodied_threshold = max_hp / 2;

    // 1. first_bloodied (individual drops to <= 50% HP for the first time while still alive)
    if after_hp > 0
        && !state.combatants[target].is_dead()
        && before_hp > bloodied_threshold
        && after_hp <= bloodied_threshold
        && !state.morale.bloodied_checked.contains(&target_name)
    {
        state.morale.bloodied_checked.insert(target_name.clone());
        evaluate_morale_for(state, target, "first_bloodied", &rule, rng, log);
    }

    // 2. leader_down & 3. half_side_down (when an NPC drops to 0 HP / dies)
    let just_dropped = before_hp > 0 && (after_hp <= 0 || state.combatants[target].is_dead());
    if !just_dropped {
        return;
    }

    if is_morale_leader(&state.combatants[target], &rule)
        && !state.morale.leader_down_checked.contains(&target_name)
    {
        state.morale.leader_down_checked.insert(target_name.clone());
        let allies: Vec<usize> = state
            .combatants
            .iter()
            .enumerate()
            .filter(|(idx, c)| *idx != target && c.side.as_str() == target_side && c.is_active())
            .map(|(idx, _)| idx)
            .collect();
        for ally in allies {
            evaluate_morale_for(
                state,
                ally,
                &format!("leader_down ({target_name})"),
                &rule,
                rng,
                log,
            );
        }
    }

    if !state.morale.half_down_checked.contains(&target_side) {
        let mut total = 0usize;
        let mut down = 0usize;
        for c in &state.combatants {
            if c.side.as_str() == target_side && !c.dormant {
                total += 1;
                if c.hp <= 0 || c.is_dead() {
                    down += 1;
                }
            }
        }
        if total >= 2 && down * 2 >= total {
            state.morale.half_down_checked.insert(target_side.clone());
            let remaining: Vec<usize> = state
                .combatants
                .iter()
                .enumerate()
                .filter(|(_, c)| c.side.as_str() == target_side && c.is_active())
                .map(|(idx, _)| idx)
                .collect();
            for member in remaining {
                evaluate_morale_for(state, member, "half_side_down", &rule, rng, log);
            }
        }
    }
}

fn evaluate_morale_for(
    state: &mut EncounterState,
    index: usize,
    reason: &str,
    rule: &MoraleRule,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) {
    let broken_id = rule.effective_broken_condition();
    if !state.combatants[index].is_active()
        || is_morale_immune(&state.combatants[index], rule)
        || state.combatants[index].has_condition(&state.content, broken_id)
    {
        return;
    }
    let name = state.combatants[index].name.clone();
    // Hybrid Morale: Bosses (Option B) emit DM-advisory prompt only and are never forced to flee.
    if is_morale_boss(&state.combatants[index], rule) {
        if log.enabled() {
            log.log(format_args!(
                "[MORALE] {name} (boss) triggered {reason}: DM decides whether to hold, bargain, or withdraw (not forced to flee)"
            ));
        }
        return;
    }

    // Regular NPCs / minions (Option A): roll WIS save, apply `morale-broken` on failure.
    let ability = rule.effective_save_ability();
    let dc = rule.effective_save_dc();
    let bonus = state.combatants[index].save_bonus(ability);
    let roll = roll_d20(
        state,
        index,
        bonus,
        RollMode::Normal,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        rng,
    );
    if roll.total >= dc {
        if log.enabled() {
            log.log(format_args!(
                "[MORALE] {name} ({reason}): {} save {} vs DC {dc} — holds firm",
                ability.as_str().to_ascii_uppercase(),
                roll.text()
            ));
        }
        return;
    }
    if log.enabled() {
        log.log(format_args!(
            "[MORALE] {name} ({reason}): {} save {} vs DC {dc} — FAIL; morale broken (seeks to flee or surrender)",
            ability.as_str().to_ascii_uppercase(),
            roll.text()
        ));
    }
    let duration = Duration {
        rounds: None,
        minutes: None,
        permanent: Some(true),
        until: None,
        ends_on: Vec::new(),
    };
    let _ = apply_condition_internal(
        state,
        index,
        broken_id,
        None,
        None,
        Some(duration),
        None,
        None,
        Vec::new(),
        Some("morale".to_string()),
        None,
        false,
        rng,
        log,
    );
}
