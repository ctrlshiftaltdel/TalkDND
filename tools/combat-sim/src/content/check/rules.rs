//! Ruleset, condition-behavior, combat-action, and encounter-budget validation.

use super::*;

// ---------------------------------------------------------------------------
// Creature resolution and reference sets
// ---------------------------------------------------------------------------

pub(super) fn resolve_creatures(
    registry: &ContentRegistry,
    report: &mut CheckReport,
) -> (BTreeMap<String, Creature>, BTreeSet<String>) {
    let mut resolved = BTreeMap::new();
    let mut unresolved = BTreeSet::new();
    for (id, _) in registry.creatures.iter() {
        let source = registry.creatures.source(id);
        match registry.resolve_creature(id) {
            Ok(creature) => {
                resolved.insert(id.to_string(), creature);
            }
            Err(error) => {
                report.error(source, format!("creature `{id}`: {error}"));
                unresolved.insert(id.to_string());
            }
        }
    }
    (resolved, unresolved)
}

pub(super) fn collect_creature_refs(
    registry: &ContentRegistry,
    resolved: &BTreeMap<String, Creature>,
) -> BTreeSet<String> {
    let mut references = BTreeSet::new();
    for id in registry.creatures.ids() {
        references.insert(id.to_string());
        if let Some(raw) = registry.creatures.get(id) {
            if let Some(tags) = &raw.tags {
                references.extend(tags.iter().cloned());
            }
        }
    }
    for creature in resolved.values() {
        if let Some(tags) = &creature.tags {
            references.extend(tags.iter().cloned());
        }
    }
    references
}

pub(super) fn check_condition_implies(registry: &ContentRegistry, report: &mut CheckReport) {
    for (id, sourced) in registry.conditions.iter_sourced() {
        for implied in &sourced.item.implies {
            if registry.conditions.get(implied).is_none() {
                report.error(
                    Some(&sourced.source),
                    format!("condition `{id}` implies unknown condition `{implied}`"),
                );
            }
        }
        for immune in &sourced.item.immune_conditions {
            if registry.conditions.get(immune).is_none() {
                report.error(
                    Some(&sourced.source),
                    format!("condition `{id}` grants immunity to unknown condition `{immune}`"),
                );
            }
        }
        for typed in &sourced.item.immune_conditions_from_types {
            for immune in &typed.conditions {
                if registry.conditions.get(immune).is_none() {
                    report.error(
                        Some(&sourced.source),
                        format!("condition `{id}` grants typed immunity to unknown condition `{immune}`"),
                    );
                }
            }
        }
        if let Some(follow) = &sourced.item.defense.on_remove_condition {
            if registry.conditions.get(follow).is_none() {
                report.error(
                    Some(&sourced.source),
                    format!("condition `{id}` has unknown `on_remove_condition` `{follow}`"),
                );
            }
        }
    }
}

pub(super) fn check_rules(registry: &ContentRegistry, report: &mut CheckReport) {
    let source = registry.rules_source.as_ref();
    if let Some(conditions) = &registry.rules.dying_conditions {
        for condition in conditions {
            check_condition(
                report,
                registry,
                source,
                condition,
                "rules.dying_conditions",
            );
        }
    }
    if let Some(condition) = &registry.rules.dead_monster_condition {
        check_condition(
            report,
            registry,
            source,
            condition,
            "rules.dead_monster_condition",
        );
    }
    if let Some(actions) = &registry.rules.basic_actions {
        for (action, condition) in actions {
            check_condition(
                report,
                registry,
                source,
                condition,
                &format!("rules.basic_actions.{action}"),
            );
        }
    }
    if let Some(condition) = &registry.rules.concentration_condition {
        check_condition(
            report,
            registry,
            source,
            condition,
            "rules.concentration_condition",
        );
    }
    if let Some(inspiration) = &registry.rules.inspiration {
        if let Some(resource) = &inspiration.resource {
            if resource.trim().is_empty() {
                report.error(source, "rules.inspiration.resource must not be empty");
            }
        }
    }
}

pub(super) fn check_exhaustion(registry: &ContentRegistry, report: &mut CheckReport) {
    let Some(rules) = &registry.rules.exhaustion else {
        return;
    };
    let source = registry.rules_source.as_ref();
    let condition = rules.condition_id();
    check_condition(
        report,
        registry,
        source,
        condition,
        "rules.exhaustion.condition",
    );
    let max = rules.max_level();
    if max == 0 {
        report.error(source, "rules.exhaustion.max_level must be positive");
    }
    if rules.death_level() == 0 || rules.death_level() > max {
        report.error(
            source,
            format!("rules.exhaustion.death_level must be between 1 and max_level ({max})"),
        );
    }
    if rules.long_rest_reduction() == 0 {
        report.error(
            source,
            "rules.exhaustion.long_rest_reduction must be positive",
        );
    }
    for (name, value) in [
        (
            "rules.exhaustion.check_disadvantage_from",
            rules.check_disadvantage_from,
        ),
        (
            "rules.exhaustion.speed_halved_from",
            rules.speed_halved_from,
        ),
        (
            "rules.exhaustion.attack_save_disadvantage_from",
            rules.attack_save_disadvantage_from,
        ),
        (
            "rules.exhaustion.hp_max_halved_from",
            rules.hp_max_halved_from,
        ),
        ("rules.exhaustion.speed_zero_from", rules.speed_zero_from),
    ] {
        if let Some(value) = value {
            if value == 0 || value > max {
                report.error(
                    source,
                    format!("{name} must be between 1 and max_level ({max})"),
                );
            }
        }
    }
    if rules
        .d20_penalty_per_level
        .is_some_and(|penalty| penalty < 0)
    {
        report.error(
            source,
            "rules.exhaustion.d20_penalty_per_level must not be negative",
        );
    }
    if rules
        .speed_penalty_per_level
        .is_some_and(|penalty| penalty < 0)
    {
        report.error(
            source,
            "rules.exhaustion.speed_penalty_per_level must not be negative",
        );
    }
}

pub(super) fn check_ready(registry: &ContentRegistry, report: &mut CheckReport) {
    let Some(ready) = &registry.rules.ready else {
        return;
    };
    let source = registry.rules_source.as_ref();
    let max = ready.max_responses();
    if max != 1 {
        report.error(
            source,
            format!(
                "rules.ready.max_responses must be 1 (one prepared response per combatant); got {max}"
            ),
        );
    }
    if !ready.expires_at_start_of_next_turn() {
        report.error(source, "rules.ready.expires must be `start_of_next_turn`");
    }
}

pub(super) fn check_encounter_budget(registry: &ContentRegistry, report: &mut CheckReport) {
    let Some(budget) = &registry.rules.encounter_budget else {
        return;
    };
    let source = registry.rules_source.as_ref();

    if budget.tiers.is_empty() {
        report.error(source, "rules.encounter_budget.tiers must not be empty");
    }
    let mut tier_ids = BTreeSet::new();
    for (idx, tier) in budget.tiers.iter().enumerate() {
        if tier.id.trim().is_empty() {
            report.error(
                source,
                format!("rules.encounter_budget.tiers[{idx}].id must not be empty"),
            );
        } else if !tier_ids.insert(tier.id.as_str()) {
            report.error(
                source,
                format!(
                    "rules.encounter_budget.tiers has duplicate id `{}`",
                    tier.id
                ),
            );
        }
        if tier.label.trim().is_empty() {
            report.error(
                source,
                format!("rules.encounter_budget.tiers[{idx}].label must not be empty"),
            );
        }
    }
    if budget.below_first_label.trim().is_empty() {
        report.error(
            source,
            "rules.encounter_budget.below_first_label must not be empty",
        );
    }
    if budget.mode == super::schema::EncounterBudgetMode::Budgets
        && budget
            .above_last_label
            .as_deref()
            .is_none_or(|label| label.trim().is_empty())
    {
        report.error(
            source,
            "rules.encounter_budget.above_last_label is required in `budgets` mode",
        );
    }

    for level in 1..=20u32 {
        let Some(row) = budget.per_character_xp.get(&level) else {
            report.error(
                source,
                format!("rules.encounter_budget.per_character_xp is missing level {level}"),
            );
            continue;
        };
        let mut previous = None;
        for tier in &budget.tiers {
            match row.get(&tier.id) {
                Some(&xp) => {
                    if xp == 0 {
                        report.error(
                            source,
                            format!(
                                "rules.encounter_budget.per_character_xp[{level}].{} must be positive",
                                tier.id
                            ),
                        );
                    }
                    if let Some(prev) = previous {
                        if xp < prev {
                            report.error(
                                source,
                                format!(
                                    "rules.encounter_budget.per_character_xp[{level}].{} ({xp}) must not be less than previous tier ({prev})",
                                    tier.id
                                ),
                            );
                        }
                    }
                    previous = Some(xp);
                }
                None => report.error(
                    source,
                    format!(
                        "rules.encounter_budget.per_character_xp[{level}] is missing tier `{}`",
                        tier.id
                    ),
                ),
            }
        }
        for key in row.keys() {
            if !tier_ids.contains(key.as_str()) {
                report.error(
                    source,
                    format!(
                        "rules.encounter_budget.per_character_xp[{level}] has unknown tier `{key}`"
                    ),
                );
            }
        }
    }
    for &level in budget.per_character_xp.keys() {
        if !(1..=20).contains(&level) {
            report.error(
                source,
                format!("rules.encounter_budget.per_character_xp has out-of-range level {level} (expected 1..=20)"),
            );
        }
    }

    if let Some(mult) = &budget.multipliers {
        if mult.steps.is_empty() {
            report.error(
                source,
                "rules.encounter_budget.multipliers.steps must not be empty",
            );
        }
        for (idx, &step) in mult.steps.iter().enumerate() {
            if !step.is_finite() || step <= 0.0 {
                report.error(
                    source,
                    format!("rules.encounter_budget.multipliers.steps[{idx}] must be finite and positive"),
                );
            }
            if idx > 0 && step <= mult.steps[idx - 1] {
                report.error(
                    source,
                    format!("rules.encounter_budget.multipliers.steps[{idx}] ({step}) must be strictly greater than previous step ({})", mult.steps[idx - 1]),
                );
            }
        }
        if mult.brackets.is_empty() {
            report.error(
                source,
                "rules.encounter_budget.multipliers.brackets must not be empty",
            );
        } else {
            let mut expected_min = 1u32;
            for (idx, bracket) in mult.brackets.iter().enumerate() {
                if bracket.min_monsters != expected_min {
                    report.error(
                        source,
                        format!(
                            "rules.encounter_budget.multipliers.brackets[{idx}].min_monsters must be {expected_min}, got {}",
                            bracket.min_monsters
                        ),
                    );
                }
                if bracket.step >= mult.steps.len() {
                    report.error(
                        source,
                        format!(
                            "rules.encounter_budget.multipliers.brackets[{idx}].step ({}) is out of bounds for steps length {}",
                            bracket.step,
                            mult.steps.len()
                        ),
                    );
                }
                let is_last = idx + 1 == mult.brackets.len();
                match bracket.max_monsters {
                    Some(max) => {
                        if max < bracket.min_monsters {
                            report.error(
                                source,
                                format!(
                                    "rules.encounter_budget.multipliers.brackets[{idx}].max_monsters ({max}) must be >= min_monsters ({})",
                                    bracket.min_monsters
                                ),
                            );
                        }
                        if is_last {
                            report.error(
                                source,
                                "rules.encounter_budget.multipliers.brackets last entry must omit max_monsters to cover unbounded counts",
                            );
                        }
                        expected_min = max.saturating_add(1);
                    }
                    None => {
                        if !is_last {
                            report.error(
                                source,
                                format!(
                                    "rules.encounter_budget.multipliers.brackets[{idx}] omits max_monsters before the final bracket"
                                ),
                            );
                        }
                    }
                }
            }
        }
        if let (Some(small), Some(large)) = (mult.small_party_max, mult.large_party_min) {
            if small >= large {
                report.error(
                    source,
                    format!(
                        "rules.encounter_budget.multipliers.small_party_max ({small}) must be less than large_party_min ({large})"
                    ),
                );
            }
        }
    }

    if budget.cr_xp.is_empty() {
        report.error(source, "rules.encounter_budget.cr_xp must not be empty");
    }
    for cr in budget.cr_xp.keys() {
        if !Creature::is_valid_cr(cr) {
            report.error(
                source,
                format!("rules.encounter_budget.cr_xp has invalid CR key `{cr}`"),
            );
        }
    }
}

pub(super) fn check_condition_behaviors(registry: &ContentRegistry, report: &mut CheckReport) {
    let Some(behaviors) = &registry.rules.condition_behaviors else {
        return;
    };
    let source = registry.rules_source.as_ref();
    for (condition, behavior) in behaviors {
        if registry.conditions.get(condition).is_none() {
            report.error(
                source,
                format!("rules.condition_behaviors: unknown condition `{condition}`"),
            );
        }
        if behavior.is_empty() {
            report.warning(
                source,
                format!("rules.condition_behaviors.{condition} has no behaviour flags"),
            );
        }
    }
}

fn check_condition(
    report: &mut CheckReport,
    registry: &ContentRegistry,
    source: Option<&ContentSource>,
    condition: &str,
    context: &str,
) {
    if registry.conditions.get(condition).is_none() {
        report.error(
            source,
            format!("{context}: unknown condition `{condition}`"),
        );
    }
}

pub(super) fn check_combat_actions(registry: &ContentRegistry, report: &mut CheckReport) {
    let Some(actions) = &registry.rules.combat_actions else {
        return;
    };
    let source = registry.rules_source.as_ref();

    if let Some(unarmed) = &actions.unarmed_strike {
        match &unarmed.damage {
            Some(damage) => {
                check_action_expression(report, source, damage, "unarmed_strike.damage")
            }
            None => report.error(
                source,
                "rules.combat_actions.unarmed_strike.damage is required",
            ),
        }
        if unarmed.reach.is_some_and(|reach| reach <= 0) {
            report.error(
                source,
                "rules.combat_actions.unarmed_strike.reach must be positive",
            );
        }
    }

    if let Some(grapple) = &actions.grapple {
        if let Some(condition) = &grapple.condition {
            check_condition(
                report,
                registry,
                source,
                condition,
                "rules.combat_actions.grapple.condition",
            );
        } else {
            report.error(source, "rules.combat_actions.grapple.condition is required");
        }
        check_resolution(
            report,
            source,
            grapple.resolution,
            grapple.attacker_skill.as_deref(),
            grapple.defender_skills.as_deref(),
            grapple.save_abilities.as_deref(),
            grapple.dc.as_ref(),
            "grapple",
        );
        if grapple
            .max_size_difference
            .is_some_and(|difference| difference < 0)
        {
            report.error(
                source,
                "rules.combat_actions.grapple.max_size_difference must not be negative",
            );
        }
    }

    if let Some(shove) = &actions.shove {
        if let Some(condition) = &shove.prone_condition {
            check_condition(
                report,
                registry,
                source,
                condition,
                "rules.combat_actions.shove.prone_condition",
            );
        } else {
            report.error(
                source,
                "rules.combat_actions.shove.prone_condition is required",
            );
        }
        check_resolution(
            report,
            source,
            shove.resolution,
            shove.attacker_skill.as_deref(),
            shove.defender_skills.as_deref(),
            shove.save_abilities.as_deref(),
            shove.dc.as_ref(),
            "shove",
        );
        if shove
            .max_size_difference
            .is_some_and(|difference| difference < 0)
        {
            report.error(
                source,
                "rules.combat_actions.shove.max_size_difference must not be negative",
            );
        }
        if shove.distance.is_some_and(|distance| distance <= 0) {
            report.error(
                source,
                "rules.combat_actions.shove.distance must be positive",
            );
        }
    }

    if let Some(hide) = &actions.hide {
        if let Some(condition) = &hide.condition {
            check_condition(
                report,
                registry,
                source,
                condition,
                "rules.combat_actions.hide.condition",
            );
        }
        if hide.mode == Some(crate::content::schema::HideMode::FixedDc)
            && hide.dc.is_none_or(|dc| dc <= 0)
        {
            report.error(
                source,
                "rules.combat_actions.hide.dc must be positive when mode is `fixed_dc`",
            );
        }
    }

    if let Some(help) = &actions.help {
        if let Some(condition) = &help.attack_condition {
            check_condition(
                report,
                registry,
                source,
                condition,
                "rules.combat_actions.help.attack_condition",
            );
        }
        if let Some(condition) = &help.check_condition {
            check_condition(
                report,
                registry,
                source,
                condition,
                "rules.combat_actions.help.check_condition",
            );
        }
        if help.attack_range_ft.is_some_and(|range| range <= 0) {
            report.error(
                source,
                "rules.combat_actions.help.attack_range_ft must be positive",
            );
        }
    }

    if let Some(search) = &actions.search {
        if search
            .skills
            .as_ref()
            .is_some_and(|skills| skills.is_empty())
        {
            report.error(
                source,
                "rules.combat_actions.search.skills must not be empty",
            );
        }
    }

    if let Some(study) = &actions.study {
        if study.enabled == Some(true)
            && study.skills.as_ref().is_none_or(|skills| skills.is_empty())
        {
            report.error(
                source,
                "rules.combat_actions.study.skills must not be empty when study is enabled",
            );
        }
    }

    if let Some(stabilize) = &actions.stabilize {
        if stabilize.dc.is_some_and(|dc| dc <= 0) {
            report.error(source, "rules.combat_actions.stabilize.dc must be positive");
        }
        if stabilize.reach.is_some_and(|reach| reach <= 0) {
            report.error(
                source,
                "rules.combat_actions.stabilize.reach must be positive",
            );
        }
    }

    if let Some(potion) = &actions.potion {
        if potion.feed_reach.is_some_and(|reach| reach <= 0) {
            report.error(
                source,
                "rules.combat_actions.potion.feed_reach must be positive",
            );
        }
        if let Some(tiers) = &potion.tiers {
            for (tier_id, tier) in tiers {
                if tier.resource.trim().is_empty() {
                    report.error(
                        source,
                        format!(
                            "rules.combat_actions.potion.tiers.{tier_id}.resource must not be empty"
                        ),
                    );
                }
                check_action_expression(
                    report,
                    source,
                    &tier.dice,
                    &format!("potion.tiers.{tier_id}.dice"),
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_resolution(
    report: &mut CheckReport,
    source: Option<&ContentSource>,
    resolution: Option<ActionResolution>,
    attacker_skill: Option<&str>,
    defender_skills: Option<&[String]>,
    save_abilities: Option<&[AbilityName]>,
    dc: Option<&ExprValue>,
    action: &str,
) {
    match resolution.unwrap_or_default() {
        ActionResolution::Contest => {
            if attacker_skill.is_none() {
                report.error(
                    source,
                    format!(
                        "rules.combat_actions.{action}.attacker_skill is required for a contest"
                    ),
                );
            }
            if defender_skills.is_none_or(|skills| skills.is_empty()) {
                report.error(
                    source,
                    format!(
                        "rules.combat_actions.{action}.defender_skills is required for a contest"
                    ),
                );
            }
        }
        ActionResolution::Save => {
            if save_abilities.is_none_or(|abilities| abilities.is_empty()) {
                report.error(
                    source,
                    format!("rules.combat_actions.{action}.save_abilities is required for a save"),
                );
            }
            match dc {
                Some(dc) => check_action_expression(report, source, dc, &format!("{action}.dc")),
                None => report.error(
                    source,
                    format!("rules.combat_actions.{action}.dc is required for a save"),
                ),
            }
        }
    }
}

fn check_action_expression(
    report: &mut CheckReport,
    source: Option<&ContentSource>,
    value: &ExprValue,
    context: &str,
) {
    let expr_context = expr::ExprContext::new()
        .with_prof(2)
        .with_level(1)
        .with_attack_mod(0);
    if let Err(error) = expr_context.evaluate(&value.as_text()) {
        report.error(source, format!("rules.combat_actions.{context}: {error}"));
    }
}
