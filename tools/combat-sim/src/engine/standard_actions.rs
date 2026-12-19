use super::*;
use crate::content::schema::{
    HealEffect, HelpRule, HideMode, HideRule, PotionRule, SearchRule, StabilizeRule, StudyRule,
};

// ---------------------------------------------------------------------------
// Standard combat actions (Phase L1.3):
// dodge, disengage, dash, hide, help, search, study, prone, stand, stabilize,
// potion.
// ---------------------------------------------------------------------------

/// Help action mode: distract an enemy for an ally's attack, or assist an
/// ally's ability check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpKind {
    Attack,
    Check,
}

fn hide_rule(state: &EncounterState) -> Result<&HideRule> {
    state
        .content
        .rules
        .combat_actions
        .as_ref()
        .and_then(|actions| actions.hide.as_ref())
        .ok_or_else(|| {
            anyhow!(
                "this ruleset has no `combat_actions.hide` data; load the edition rules and run `content check`"
            )
        })
}

fn help_rule(state: &EncounterState) -> Result<&HelpRule> {
    state
        .content
        .rules
        .combat_actions
        .as_ref()
        .and_then(|actions| actions.help.as_ref())
        .ok_or_else(|| {
            anyhow!(
                "this ruleset has no `combat_actions.help` data; load the edition rules and run `content check`"
            )
        })
}

fn search_rule(state: &EncounterState) -> Result<&SearchRule> {
    state
        .content
        .rules
        .combat_actions
        .as_ref()
        .and_then(|actions| actions.search.as_ref())
        .ok_or_else(|| {
            anyhow!(
                "this ruleset has no `combat_actions.search` data; load the edition rules and run `content check`"
            )
        })
}

fn study_rule(state: &EncounterState) -> Result<&StudyRule> {
    state
        .content
        .rules
        .combat_actions
        .as_ref()
        .and_then(|actions| actions.study.as_ref())
        .ok_or_else(|| {
            anyhow!(
                "this ruleset has no `combat_actions.study` data; load the edition rules and run `content check`"
            )
        })
}

fn stabilize_rule(state: &EncounterState) -> Result<&StabilizeRule> {
    state
        .content
        .rules
        .combat_actions
        .as_ref()
        .and_then(|actions| actions.stabilize.as_ref())
        .ok_or_else(|| {
            anyhow!(
                "this ruleset has no `combat_actions.stabilize` data; load the edition rules and run `content check`"
            )
        })
}

fn potion_rule(state: &EncounterState) -> Result<&PotionRule> {
    state
        .content
        .rules
        .combat_actions
        .as_ref()
        .and_then(|actions| actions.potion.as_ref())
        .ok_or_else(|| {
            anyhow!(
                "this ruleset has no `combat_actions.potion` data; load the edition rules and run `content check`"
            )
        })
}

fn ensure_activation_available(
    state: &EncounterState,
    actor: usize,
    activation: Activation,
) -> Result<()> {
    match activation {
        Activation::Action => {
            if state.combatants[actor].action_used {
                bail!(
                    "`{}` has already used an action this turn",
                    state.combatants[actor].name
                );
            }
        }
        Activation::Bonus => {
            if has_flag(state, actor, ConditionFlag::NoBonusActions) {
                bail!(
                    "`{}` cannot take bonus actions right now",
                    state.combatants[actor].name
                );
            }
            if state.combatants[actor].bonus_action_used {
                bail!(
                    "`{}` has already used a bonus action this turn",
                    state.combatants[actor].name
                );
            }
        }
        _ => {}
    }
    Ok(())
}

fn basic_action_condition(state: &EncounterState, key: &str, default_id: &str) -> String {
    state
        .content
        .rules
        .basic_actions
        .as_ref()
        .and_then(|actions| actions.get(key))
        .cloned()
        .unwrap_or_else(|| default_id.to_string())
}

fn passive_perception(combatant: &CombatantState) -> i32 {
    parse_senses(combatant.creature.senses.as_deref())
        .passive_perception
        .unwrap_or_else(|| 10 + combatant.skill_bonus("perception"))
}

fn parse_stealth_dc_note(notes: Option<&str>) -> Option<i32> {
    let notes = notes?;
    for token in notes.split([';', ',', ' ']) {
        if let Some(rest) = token.trim().strip_prefix("stealth_dc:") {
            if let Ok(dc) = rest.parse::<i32>() {
                return Some(dc);
            }
        }
    }
    None
}

fn is_proficient_in_skill(combatant: &CombatantState, skill: &str) -> bool {
    combatant.creature.skills.as_ref().is_some_and(|skills| {
        skills
            .keys()
            .any(|name| name.eq_ignore_ascii_case(skill.trim()))
    })
}

/// Standard Dodge action (supports `--bonus` for features such as Patient Defense).
pub fn dodge(
    state: &mut EncounterState,
    who: &str,
    bonus: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let actor = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_mobile_actor(state, actor)?;
    let activation = if bonus {
        Activation::Bonus
    } else {
        Activation::Action
    };
    ensure_activation_available(state, actor, activation)?;
    if effective_speed(state, actor) <= 0 || has_flag(state, actor, ConditionFlag::SpeedZero) {
        bail!(
            "`{}` has 0 speed and cannot benefit from Dodge",
            state.combatants[actor].name
        );
    }
    let condition_id = basic_action_condition(state, "dodge", "dodging");
    if state.content.conditions.get(&condition_id).is_none() {
        bail!("unknown dodge condition `{condition_id}`; run `content check`");
    }
    spend_action(state, actor, activation, log)?;
    let name = state.combatants[actor].name.clone();
    let suffix = if bonus { " (bonus action)" } else { "" };
    log.log(format_args!("{name} takes the Dodge action{suffix}"));
    let duration = Duration {
        rounds: None,
        until: Some(DurationUntil::StartOfSourceNextTurn),
        minutes: None,
        permanent: None,
        ends_on: Vec::new(),
    };
    apply_condition_internal(
        state,
        actor,
        &condition_id,
        Some(actor),
        None,
        Some(duration),
        None,
        None,
        Vec::new(),
        Some("dodge".to_string()),
        None,
        false,
        rng,
        log,
    )?;
    Ok(())
}

/// Standard Disengage action (supports `--bonus` for Cunning Action / Nimble Escape).
pub fn disengage(
    state: &mut EncounterState,
    who: &str,
    bonus: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let actor = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_mobile_actor(state, actor)?;
    let activation = if bonus {
        Activation::Bonus
    } else {
        Activation::Action
    };
    ensure_activation_available(state, actor, activation)?;
    let condition_id = basic_action_condition(state, "disengage", "disengaged");
    if state.content.conditions.get(&condition_id).is_none() {
        bail!("unknown disengage condition `{condition_id}`; run `content check`");
    }
    spend_action(state, actor, activation, log)?;
    let name = state.combatants[actor].name.clone();
    let suffix = if bonus { " (bonus action)" } else { "" };
    log.log(format_args!("{name} takes the Disengage action{suffix}"));
    let duration = Duration {
        rounds: Some(1),
        until: None,
        minutes: None,
        permanent: None,
        ends_on: Vec::new(),
    };
    apply_condition_internal(
        state,
        actor,
        &condition_id,
        Some(actor),
        None,
        Some(duration),
        None,
        None,
        Vec::new(),
        Some("disengage".to_string()),
        None,
        false,
        rng,
        log,
    )?;
    Ok(())
}

/// Standard Dash action (supports `--bonus` for Cunning Action / Expeditious Retreat).
pub fn dash(
    state: &mut EncounterState,
    who: &str,
    bonus: bool,
    log: &mut dyn LogSink,
) -> Result<()> {
    let actor = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_mobile_actor(state, actor)?;
    let activation = if bonus {
        Activation::Bonus
    } else {
        Activation::Action
    };
    ensure_activation_available(state, actor, activation)?;
    let speed = effective_speed(state, actor);
    if speed <= 0 || has_flag(state, actor, ConditionFlag::SpeedZero) {
        bail!(
            "`{}` has 0 speed and cannot Dash",
            state.combatants[actor].name
        );
    }
    spend_action(state, actor, activation, log)?;
    state.combatants[actor].speed_left += speed;
    let name = state.combatants[actor].name.clone();
    let remaining = state.combatants[actor].speed_left;
    let suffix = if bonus { " (bonus action)" } else { "" };
    log.log(format_args!(
        "{name} takes the Dash action{suffix} (+{speed} ft; {remaining} ft remaining)"
    ));
    Ok(())
}

/// Standard Hide action (2014: Stealth vs highest hostile Passive Perception;
/// 2024: DC 15 Stealth + concealment check unless `--force`).
pub fn hide(
    state: &mut EncounterState,
    who: &str,
    stealth_override: Option<i32>,
    bonus: bool,
    force_concealment: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let actor = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, actor)?;
    let activation = if bonus {
        Activation::Bonus
    } else {
        Activation::Action
    };
    ensure_activation_available(state, actor, activation)?;
    let rule = hide_rule(state)?.clone();
    let condition_id = rule
        .condition
        .clone()
        .unwrap_or_else(|| basic_action_condition(state, "hide", "hidden"));
    if state.content.conditions.get(&condition_id).is_none() {
        bail!("unknown hide condition `{condition_id}`; run `content check`");
    }

    // 2024 PHB: must be Heavily Obscured or behind Three-Quarters/Total Cover
    // relative to every conscious hostile that could see you (unless --force).
    if rule.require_concealment.unwrap_or(false) && !force_concealment {
        let spotters: Vec<String> = state
            .combatants
            .iter()
            .enumerate()
            .filter(|(idx, combatant)| {
                *idx != actor
                    && combatant.is_active()
                    && !is_incapacitated(state, *idx)
                    && hostile_to(state, actor, *idx)
            })
            .filter(|(idx, _)| {
                let view = can_see(state, *idx, actor);
                let cover = cover_between(state, *idx, actor);
                let has_concealment = matches!(
                    view.visibility,
                    Visibility::HeavilyObscured | Visibility::Blocked
                ) || matches!(cover, Cover::ThreeQuarters | Cover::Total);
                !has_concealment
            })
            .map(|(_, combatant)| combatant.name.clone())
            .collect();
        if !spotters.is_empty() {
            bail!(
                "`{}` cannot Hide in plain sight of {} (needs Heavy Obscurement or Three-Quarters/Total Cover; pass `--force` for a DM ruling)",
                state.combatants[actor].name,
                spotters.join(", ")
            );
        }
    }

    spend_action(state, actor, activation, log)?;
    let actor_name = state.combatants[actor].name.clone();
    let suffix = if bonus { " (bonus action)" } else { "" };

    let (total, roll_text) = if let Some(override_total) = stealth_override {
        (override_total, format!("{override_total} (override)"))
    } else {
        let base = state.combatants[actor].skill_bonus("stealth");
        let (mode, bonuses, advantages, disadvantages) =
            check_modifiers(state, actor, Some(AbilityName::Dex), "stealth", rng);
        let rolled = roll_d20(
            state,
            actor,
            base,
            mode,
            bonuses,
            advantages,
            disadvantages,
            rng,
        );
        (rolled.total, rolled.text())
    };

    let (dc, dc_label) = match rule.mode.unwrap_or(HideMode::Contest) {
        HideMode::FixedDc => {
            let dc = rule.dc.unwrap_or(15);
            (dc, format!("DC {dc}"))
        }
        HideMode::Contest => {
            let max_hostile = state
                .combatants
                .iter()
                .enumerate()
                .filter(|(idx, combatant)| {
                    *idx != actor
                        && combatant.is_active()
                        && !is_incapacitated(state, *idx)
                        && hostile_to(state, actor, *idx)
                })
                .map(|(_, combatant)| (passive_perception(combatant), combatant.name.clone()))
                .max_by_key(|(pp, _)| *pp);
            match max_hostile {
                Some((pp, observer)) => (pp, format!("Passive Perception {pp} ({observer})")),
                None => (0, "no active hostiles".to_string()),
            }
        }
    };

    let success = total >= dc;
    log.log(format_args!(
        "{actor_name} takes the Hide action{suffix}: Stealth {roll_text} vs {dc_label} — {}",
        if success { "PASS" } else { "FAIL" }
    ));

    if success {
        apply_condition_internal(
            state,
            actor,
            &condition_id,
            Some(actor),
            None,
            None,
            None,
            None,
            Vec::new(),
            Some("hide".to_string()),
            None,
            false,
            rng,
            log,
        )?;
        if let Some(active) = state.combatants[actor]
            .conditions
            .iter_mut()
            .find(|active| active.condition.eq_ignore_ascii_case(&condition_id))
        {
            active.notes = Some(format!("stealth_dc:{total}"));
        }
    }
    Ok(())
}

/// Standard Help action: `attack` (distract a hostile within 5 ft) or `check`
/// (assist an ally's next ability check; 2024 requires proficiency in `--skill`).
pub fn help(
    state: &mut EncounterState,
    helper_name: &str,
    target_name: &str,
    kind: HelpKind,
    skill: Option<&str>,
    bonus: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let helper = state
        .find_index(helper_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    let target = state
        .find_index(target_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, helper)?;
    ensure_targetable(state, target)?;
    if helper == target {
        bail!("a creature cannot Help itself");
    }
    let activation = if bonus {
        Activation::Bonus
    } else {
        Activation::Action
    };
    ensure_activation_available(state, helper, activation)?;
    let rule = help_rule(state)?.clone();

    let (condition_id, notes, summary) = match kind {
        HelpKind::Attack => {
            if !hostile_to(state, helper, target) {
                bail!(
                    "`{}` is not hostile to `{}`; use `--kind check` to assist an ally",
                    state.combatants[target].name,
                    state.combatants[helper].name
                );
            }
            let range = rule.attack_range_ft.unwrap_or(5);
            ensure_melee_reachable(state, helper, target, range)?;
            let cond = rule.attack_condition.clone().ok_or_else(|| {
                anyhow!("`combat_actions.help.attack_condition` is missing; run `content check`")
            })?;
            if state.content.conditions.get(&cond).is_none() {
                bail!("unknown help attack condition `{cond}`; run `content check`");
            }
            (
                cond,
                format!("distracted by {}", state.combatants[helper].name),
                format!(
                    "{} takes the Help action (attack){} distracting {}: next attack roll against {} has Advantage",
                    state.combatants[helper].name,
                    if bonus { " (bonus action)" } else { "" },
                    state.combatants[target].name,
                    state.combatants[target].name
                ),
            )
        }
        HelpKind::Check => {
            if hostile_to(state, helper, target) {
                bail!(
                    "`{}` is hostile to `{}`; use `--kind attack` to distract an enemy",
                    state.combatants[target].name,
                    state.combatants[helper].name
                );
            }
            if rule.require_proficiency_for_check.unwrap_or(false) {
                let Some(skill_name) = skill.map(str::trim).filter(|s| !s.is_empty()) else {
                    bail!("2024 Help (check) requires `--skill <SKILL>` to verify proficiency");
                };
                if !is_proficient_in_skill(&state.combatants[helper], skill_name) {
                    bail!(
                        "`{}` is not proficient in `{skill_name}` and cannot Help with this check in 2024 rules",
                        state.combatants[helper].name
                    );
                }
            }
            let cond = rule.check_condition.clone().ok_or_else(|| {
                anyhow!("`combat_actions.help.check_condition` is missing; run `content check`")
            })?;
            if state.content.conditions.get(&cond).is_none() {
                bail!("unknown help check condition `{cond}`; run `content check`");
            }
            let skill_note = skill
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| format!(" on {}", skill_label(s)))
                .unwrap_or_default();
            (
                cond,
                format!(
                    "assisted by {}{skill_note}",
                    state.combatants[helper].name
                ),
                format!(
                    "{} takes the Help action (check){} assisting {}{skill_note}: next ability check has Advantage",
                    state.combatants[helper].name,
                    if bonus { " (bonus action)" } else { "" },
                    state.combatants[target].name
                ),
            )
        }
    };

    spend_action(state, helper, activation, log)?;
    log.log(format_args!("{summary}"));
    let duration = Duration {
        rounds: None,
        until: Some(DurationUntil::StartOfSourceNextTurn),
        minutes: None,
        permanent: None,
        ends_on: Vec::new(),
    };
    apply_condition_internal(
        state,
        target,
        &condition_id,
        Some(helper),
        None,
        Some(duration),
        None,
        None,
        Vec::new(),
        Some("help".to_string()),
        None,
        false,
        rng,
        log,
    )?;
    if let Some(active) = state.combatants[target]
        .conditions
        .iter_mut()
        .find(|active| active.condition.eq_ignore_ascii_case(&condition_id))
    {
        active.notes = Some(notes);
    }
    Ok(())
}

/// Standard Search action (Insight / Medicine / Perception / Survival).
/// A Perception search checks against hidden hostiles' stored Stealth DC and
/// reveals any whose Stealth DC is met or beaten.
pub fn search(
    state: &mut EncounterState,
    who: &str,
    skill: &str,
    bonus: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let actor = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, actor)?;
    let activation = if bonus {
        Activation::Bonus
    } else {
        Activation::Action
    };
    ensure_activation_available(state, actor, activation)?;
    let rule = search_rule(state)?.clone();
    let allowed = rule.skills.as_deref().unwrap_or(&[]);
    let chosen = allowed
        .iter()
        .find(|candidate| candidate.eq_ignore_ascii_case(skill.trim()))
        .cloned()
        .ok_or_else(|| {
            anyhow!(
                "`{skill}` is not a legal Search skill; choose one of {}",
                allowed.join(", ")
            )
        })?;

    spend_action(state, actor, activation, log)?;
    let actor_name = state.combatants[actor].name.clone();
    let suffix = if bonus { " (bonus action)" } else { "" };
    let base = state.combatants[actor].skill_bonus(&chosen);
    let (mode, bonuses, advantages, disadvantages) =
        check_modifiers(state, actor, None, &chosen, rng);
    let rolled = roll_d20(
        state,
        actor,
        base,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
    log.log(format_args!(
        "{actor_name} takes the Search action{suffix} ({}): {}",
        skill_label(&chosen),
        rolled.text()
    ));

    if chosen.eq_ignore_ascii_case("perception") {
        let hide_cond = state
            .content
            .rules
            .combat_actions
            .as_ref()
            .and_then(|ca| ca.hide.as_ref())
            .and_then(|h| h.condition.clone())
            .unwrap_or_else(|| basic_action_condition(state, "hide", "hidden"));
        let spotted: Vec<(usize, i32)> = state
            .combatants
            .iter()
            .enumerate()
            .filter(|(idx, combatant)| {
                *idx != actor && combatant.is_active() && hostile_to(state, actor, *idx)
            })
            .filter_map(|(idx, combatant)| {
                let active = combatant
                    .conditions
                    .iter()
                    .find(|c| c.condition.eq_ignore_ascii_case(&hide_cond))?;
                let dc = parse_stealth_dc_note(active.notes.as_deref())
                    .unwrap_or_else(|| 10 + combatant.skill_bonus("stealth"));
                (rolled.total >= dc).then_some((idx, dc))
            })
            .collect();
        if spotted.is_empty() {
            log.log(format_args!(
                "Search (Perception): no hidden hostiles revealed by total {}",
                rolled.total
            ));
        } else {
            for (target_idx, dc) in spotted {
                remove_condition_from(
                    state,
                    target_idx,
                    &hide_cond,
                    &format!(
                        "spotted by {actor_name} (Perception {} vs Stealth DC {dc})",
                        rolled.total
                    ),
                    log,
                );
            }
        }
    } else {
        log.log(format_args!(
            "MANUAL: DM resolves Search ({}) total {} for {actor_name}",
            skill_label(&chosen),
            rolled.total
        ));
    }
    Ok(())
}

/// 2024 Study action (Arcana / History / Investigation / Nature / Religion).
/// Refuses fail-closed in 2014 rulesets (`study.enabled: false`).
pub fn study(
    state: &mut EncounterState,
    who: &str,
    target: Option<&str>,
    skill: &str,
    bonus: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let actor = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, actor)?;
    let rule = study_rule(state)?.clone();
    if rule.enabled != Some(true) {
        bail!("the Study action is not enabled in this ruleset (2024 PHB only)");
    }
    let activation = if bonus {
        Activation::Bonus
    } else {
        Activation::Action
    };
    ensure_activation_available(state, actor, activation)?;
    let allowed = rule.skills.as_deref().unwrap_or(&[]);
    let chosen = allowed
        .iter()
        .find(|candidate| candidate.eq_ignore_ascii_case(skill.trim()))
        .cloned()
        .ok_or_else(|| {
            anyhow!(
                "`{skill}` is not a legal Study skill; choose one of {}",
                allowed.join(", ")
            )
        })?;
    let target_label = match target {
        Some(name) => {
            let idx = state
                .find_index(name)
                .map_err(|error| anyhow!(error.to_string()))?;
            Some(state.combatants[idx].name.clone())
        }
        None => None,
    };

    spend_action(state, actor, activation, log)?;
    let actor_name = state.combatants[actor].name.clone();
    let suffix = if bonus { " (bonus action)" } else { "" };
    let base = state.combatants[actor].skill_bonus(&chosen);
    let (mode, bonuses, advantages, disadvantages) =
        check_modifiers(state, actor, None, &chosen, rng);
    let rolled = roll_d20(
        state,
        actor,
        base,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
    let subject = target_label
        .as_deref()
        .map(|name| format!(" on {name}"))
        .unwrap_or_default();
    log.log(format_args!(
        "{actor_name} takes the Study action{suffix} ({}{subject}): {}",
        skill_label(&chosen),
        rolled.text()
    ));
    log.log(format_args!(
        "MANUAL: DM reveals Study ({}{subject}) lore/traits for total {}",
        skill_label(&chosen),
        rolled.total
    ));
    Ok(())
}

fn knockdown_condition_id(state: &EncounterState) -> Result<String> {
    if let Some(id) = state
        .content
        .rules
        .combat_actions
        .as_ref()
        .and_then(|actions| actions.shove.as_ref())
        .and_then(|shove| shove.prone_condition.clone())
    {
        if state.content.conditions.get(&id).is_some() {
            return Ok(id);
        }
    }
    state
        .content
        .conditions
        .iter()
        .find(|(_, def)| def.flags.contains(&ConditionFlag::StandUpHalfSpeed))
        .map(|(id, _)| id.to_string())
        .ok_or_else(|| anyhow!("no knockdown condition found in ruleset; run `content check`"))
}

/// Voluntarily drop to the ground (free, costs 0 movement and 0 action).
pub fn drop_prone(
    state: &mut EncounterState,
    who: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let actor = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, actor)?;
    let cond_id = knockdown_condition_id(state)?;
    let name = state.combatants[actor].name.clone();
    if state.combatants[actor].has_condition(&state.content, &cond_id) {
        bail!("`{name}` is already down");
    }
    if state.combatants[actor].is_immune_to_condition(&cond_id) {
        bail!("`{name}` is immune to `{cond_id}`");
    }
    let duration = Duration {
        rounds: None,
        until: None,
        minutes: None,
        permanent: Some(true),
        ends_on: Vec::new(),
    };
    log.log(format_args!("{name} drops to the ground (0 ft movement)"));
    apply_condition_internal(
        state,
        actor,
        &cond_id,
        Some(actor),
        None,
        Some(duration),
        None,
        None,
        Vec::new(),
        Some("drop".to_string()),
        None,
        false,
        rng,
        log,
    )?;
    Ok(())
}

/// Stand up from the ground, spending half of effective speed (rounded up to 5 ft).
pub fn stand_up(state: &mut EncounterState, who: &str, log: &mut dyn LogSink) -> Result<()> {
    let actor = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, actor)?;
    let cond_id = knockdown_condition_id(state)?;
    let name = state.combatants[actor].name.clone();
    if !state.combatants[actor].has_condition(&state.content, &cond_id) {
        bail!("`{name}` is not down");
    }
    if movement_forbidden(state, actor) {
        bail!("`{name}` cannot stand up: Speed is 0 or incapacitated");
    }
    let max_speed = effective_speed(state, actor);
    if max_speed <= 0 {
        bail!("`{name}` has 0 speed and cannot stand up");
    }
    // Half of effective speed rounded up to the nearest 5 ft increment (e.g. 30->15, 25->15, 20->10).
    let stand_cost = ((max_speed + 9) / 10) * 5;
    let remaining = state.combatants[actor].speed_left;
    if remaining < stand_cost {
        bail!(
            "`{name}` needs {stand_cost} ft of movement to stand up, but only {remaining} ft remains"
        );
    }
    state.combatants[actor].speed_left -= stand_cost;
    remove_condition_from(
        state,
        actor,
        &cond_id,
        &format!("stood up (-{stand_cost} ft)"),
        log,
    );
    log.log(format_args!(
        "{name} stands up (-{stand_cost} ft; {} ft remaining)",
        state.combatants[actor].speed_left
    ));
    Ok(())
}

/// Stabilize a dying creature at 0 HP within reach (Medicine DC 10 or `--kit`
/// spending 1 `healers-kit` charge).
pub fn stabilize(
    state: &mut EncounterState,
    healer_name: &str,
    target_name: &str,
    use_kit: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let healer = state
        .find_index(healer_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    let target = state
        .find_index(target_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, healer)?;
    if healer == target {
        bail!("a creature cannot stabilize itself");
    }
    ensure_activation_available(state, healer, Activation::Action)?;
    let rule = stabilize_rule(state)?.clone();
    let target_label = state.combatants[target].name.clone();
    if state.combatants[target].is_dead() {
        bail!("`{target_label}` is already dead and cannot be stabilized");
    }
    if state.combatants[target].hp > 0 {
        bail!("`{target_label}` is not at 0 HP");
    }
    if state.combatants[target].death_saves.stable {
        bail!("`{target_label}` is already stable");
    }
    let reach = rule.reach.unwrap_or(5);
    ensure_melee_reachable(state, healer, target, reach)?;

    let healer_label = state.combatants[healer].name.clone();
    if use_kit {
        let kit_res = rule
            .kit_resource
            .as_deref()
            .unwrap_or("healers-kit")
            .to_string();
        let current = state.combatants[healer]
            .resource(&kit_res)
            .map(|r| r.current)
            .unwrap_or(0);
        if current < 1 {
            bail!("`{healer_label}` has no `{kit_res}` uses remaining");
        }
        spend_action(state, healer, Activation::Action, log)?;
        let (remaining, max) = {
            let res = state.combatants[healer]
                .resource_mut(&kit_res)
                .ok_or_else(|| anyhow!("missing resource `{kit_res}`"))?;
            res.current -= 1;
            (res.current, res.max)
        };
        state.combatants[target].death_saves.stable = true;
        state.combatants[target].death_saves.successes = 0;
        state.combatants[target].death_saves.failures = 0;
        log.log(format_args!(
            "{healer_label} uses a Healer's Kit (`{kit_res}` {remaining}/{max}) to stabilize {target_label}"
        ));
        return Ok(());
    }

    let skill = rule.skill.as_deref().unwrap_or("medicine").to_string();
    let dc = rule.dc.unwrap_or(10);
    spend_action(state, healer, Activation::Action, log)?;
    let base = state.combatants[healer].skill_bonus(&skill);
    let (mode, bonuses, advantages, disadvantages) =
        check_modifiers(state, healer, None, &skill, rng);
    let rolled = roll_d20(
        state,
        healer,
        base,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
    let success = rolled.total >= dc;
    log.log(format_args!(
        "{healer_label} attempts to stabilize {target_label} ({}): {} vs DC {dc} — {}",
        skill_label(&skill),
        rolled.text(),
        if success { "PASS" } else { "FAIL" }
    ));
    if success {
        state.combatants[target].death_saves.stable = true;
        state.combatants[target].death_saves.successes = 0;
        state.combatants[target].death_saves.failures = 0;
        log.log(format_args!("{target_label} becomes stable"));
    }
    Ok(())
}

/// Drink or administer a healing potion (2014: Action; 2024: Bonus Action).
pub fn drink_potion(
    state: &mut EncounterState,
    who: &str,
    target: Option<&str>,
    item: &str,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let actor = state
        .find_index(who)
        .map_err(|error| anyhow!(error.to_string()))?;
    ensure_can_act(state, actor)?;
    let target_idx = match target {
        Some(name) => state
            .find_index(name)
            .map_err(|error| anyhow!(error.to_string()))?,
        None => actor,
    };
    let rule = potion_rule(state)?.clone();
    let activation = rule.activation.unwrap_or(Activation::Action);
    ensure_activation_available(state, actor, activation)?;

    let tiers = rule
        .tiers
        .as_ref()
        .ok_or_else(|| anyhow!("`combat_actions.potion.tiers` is missing; run `content check`"))?;
    let needle = item.trim();
    let (tier_id, tier) = tiers
        .iter()
        .find(|(id, spec)| {
            id.eq_ignore_ascii_case(needle) || spec.resource.eq_ignore_ascii_case(needle)
        })
        .ok_or_else(|| {
            let valid = tiers.keys().cloned().collect::<Vec<_>>().join(", ");
            anyhow!("unknown potion `{item}`; valid tiers: {valid}")
        })?;

    if state.combatants[target_idx].is_dead() {
        bail!(
            "`{}` is dead and cannot benefit from a potion",
            state.combatants[target_idx].name
        );
    }
    if target_idx != actor {
        let reach = rule.feed_reach.unwrap_or(5);
        ensure_melee_reachable(state, actor, target_idx, reach)?;
    }

    let actor_name = state.combatants[actor].name.clone();
    let available = state.combatants[actor]
        .resource(&tier.resource)
        .map(|r| r.current)
        .unwrap_or(0);
    if available < 1 {
        bail!("`{actor_name}` has no `{}` remaining", tier.resource);
    }

    spend_action(state, actor, activation, log)?;
    let (remaining, max) = {
        let res = state.combatants[actor]
            .resource_mut(&tier.resource)
            .ok_or_else(|| anyhow!("missing resource `{}`", tier.resource))?;
        res.current -= 1;
        (res.current, res.max)
    };
    let label = tier.label.as_deref().unwrap_or(tier_id.as_str());
    let target_name = state.combatants[target_idx].name.clone();
    let act_note = if activation == Activation::Bonus {
        " (bonus action)"
    } else {
        ""
    };
    if target_idx == actor {
        log.log(format_args!(
            "{actor_name} drinks {label}{act_note} (`{}` {remaining}/{max})",
            tier.resource
        ));
    } else {
        log.log(format_args!(
            "{actor_name} administers {label}{act_note} to {target_name} (`{}` {remaining}/{max})",
            tier.resource
        ));
    }

    let context = EffectContext {
        actor,
        target: Some(target_idx),
        source: Some(EffectSource {
            id: tier.resource.clone(),
            name: label.to_string(),
            tags: vec!["potion".to_string()],
            slot_level: None,
            amount: None,
            empowered_rerolls: None,
            concentration: false,
            params: BTreeMap::new(),
            duration: None,
            range: None,
            modifiers: Vec::new(),
            record_save_immunity: false,
            condition_source: None,
        }),
        attack: None,
        option: None,
        crit: false,
        damage_dealt: 0,
        damage_scale: 1.0,
        has_advantage: false,
        has_disadvantage: false,
        dc_override: None,
    };
    let heal = HealEffect {
        dice: Some(tier.dice.clone()),
        to: TargetRef::Target,
        half_damage_dealt: false,
    };
    apply_heal_effect(state, &context, &heal, rng, log)?;
    Ok(())
}
