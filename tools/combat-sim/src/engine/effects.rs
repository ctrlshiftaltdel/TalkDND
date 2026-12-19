use super::*;

// ---------------------------------------------------------------------------
// Effects
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) struct EffectContext {
    pub(super) actor: usize,
    pub(super) target: Option<usize>,
    pub(super) source: Option<EffectSource>,
    pub(super) attack: Option<AttackProfile>,
    pub(super) option: Option<usize>,
    pub(super) crit: bool,
    pub(super) damage_dealt: i32,
    pub(super) damage_scale: f64,
    pub(super) has_advantage: bool,
    pub(super) has_disadvantage: bool,
    pub(super) dc_override: Option<i32>,
}

/// Resolves a `--option N` selection against a top-level `Choice` listing.
///
/// Shared by the settlement pre-check in `use_resolved_ability` and the
/// effect executor so the rejection text cannot drift. Callers handle an empty
/// branch list themselves (it is a no-op); a single branch auto-selects 1.
pub(super) fn choice_index(options: &[Vec<Effect>], option: Option<usize>) -> Result<usize> {
    debug_assert!(!options.is_empty(), "empty choice lists are a no-op");
    let index = match option {
        Some(option) if option >= 1 && option <= options.len() => option - 1,
        Some(option) => {
            bail!(
                "--option {option} is out of range; choose 1-{}",
                options.len()
            )
        }
        None if options.len() == 1 => 0,
        None => {
            let listing = options
                .iter()
                .enumerate()
                .map(|(index, option)| {
                    let first_note = option.iter().find_map(|effect| match effect {
                        Effect::Note(text) => Some(text.clone()),
                        _ => None,
                    });
                    format!(
                        "{}: {}",
                        index + 1,
                        first_note.unwrap_or_else(|| "effect".to_string())
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            bail!(
                "this ability requires --option N (1-{}): {listing}",
                options.len()
            )
        }
    };
    Ok(index)
}

pub(super) fn apply_effects(
    state: &mut EncounterState,
    context: &EffectContext,
    effects: &[Effect],
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    for effect in effects {
        apply_effect(state, context, effect, rng, log)?;
    }
    Ok(())
}

pub(super) fn apply_effect(
    state: &mut EncounterState,
    context: &EffectContext,
    effect: &Effect,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    match effect {
        Effect::Attack(effect) => {
            let Some(target) = context.target else {
                bail!("attack effect needs a target");
            };
            let source = context.source.clone().unwrap_or(EffectSource {
                id: "attack".to_string(),
                name: "attack".to_string(),
                tags: Vec::new(),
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
            });
            let profile = AttackProfile::from_effect(effect, &source, source.range);
            let options = AttackOptions {
                advantage: context.has_advantage,
                disadvantage: context.has_disadvantage,
                multi: false,
                no_reactions: false,
                nonlethal: state.nonlethal_request,
                use_bi: false,
                use_inspiration: false,
            };
            resolve_attack(
                state,
                context.actor,
                target,
                &profile,
                Some(&source),
                &options,
                rng,
                log,
                true,
                false,
            )
        }
        Effect::Save(effect) => apply_save_effect(state, context, effect, rng, log),
        Effect::Damage(effect) => apply_damage_effect(state, context, effect, rng, log),
        Effect::Heal(effect) => apply_heal_effect(state, context, effect, rng, log),
        Effect::TempHp(effect) => apply_temp_hp_effect(state, context, effect, rng, log),
        Effect::ApplyCondition(effect) => {
            let target = match effect.to {
                TargetRef::SelfTarget => context.actor,
                TargetRef::Target => context
                    .target
                    .ok_or_else(|| anyhow!("apply_condition needs a target"))?,
            };
            let linked = if effect.link {
                let other = if effect.to == TargetRef::SelfTarget {
                    context.target.unwrap_or(context.actor)
                } else {
                    context.actor
                };
                Some(state.combatants[other].name.clone())
            } else {
                None
            };
            let save_ends = effect
                .save_ends
                .as_ref()
                .map(|save_ends| {
                    let attack_mod = context
                        .attack
                        .as_ref()
                        .map(|attack| attack.attack_modifier(&state.combatants[context.actor]));
                    let expr_context = source_context(
                        state,
                        context.actor,
                        context.source.as_ref(),
                        attack_mod,
                        context.source.as_ref().and_then(|source| source.slot_level),
                    );
                    let dc_value = match context.dc_override {
                        Some(dc) => dc,
                        None => {
                            let (_, dc) = evaluate_value(&expr_context, &save_ends.dc)?;
                            dc.modifier
                        }
                    };
                    Ok::<_, anyhow::Error>((save_ends.ability, dc_value, save_ends.at))
                })
                .transpose()?;
            let duration = effect.duration.clone().or_else(|| {
                context
                    .source
                    .as_ref()
                    .and_then(|source| source.duration.clone())
            });
            let mut ends_on = effect.ends_on.clone();
            if let Some(duration) = &duration {
                ends_on.extend(duration.ends_on.iter().copied());
            }
            apply_condition_internal(
                state,
                target,
                &effect.condition,
                Some(context.actor),
                linked,
                duration,
                None,
                save_ends,
                ends_on,
                context.source.as_ref().map(|source| source.id.clone()),
                context
                    .source
                    .as_ref()
                    .and_then(|source| source.slot_level)
                    .filter(|level| *level > 0)
                    .map(|level| level as u32),
                context
                    .source
                    .as_ref()
                    .is_some_and(|source| source.concentration),
                rng,
                log,
            )
        }
        Effect::RemoveCondition(effect) => {
            let target = match effect.from {
                TargetRef::SelfTarget => context.actor,
                TargetRef::Target => context
                    .target
                    .ok_or_else(|| anyhow!("remove_condition needs a target"))?,
            };
            remove_condition_from(state, target, &effect.condition, "removed by effect", log);
            Ok(())
        }
        Effect::ForcedMove(effect) => apply_forced_move(state, context, effect, rng, log),
        Effect::Use(reference) => {
            let resolved = state.combatants[context.actor]
                .find_owned_ability(&state.content, reference)
                .or_else(|_| {
                    state.combatants[context.actor]
                        .find_attack(reference)
                        .map(|attack| ResolvedAbility {
                            ability: AttackProfile::from_attack(attack).into_ability(),
                            params: BTreeMap::new(),
                        })
                })?;
            if let Some(target) = context.target {
                if state.combatants[context.actor]
                    .find_attack(reference)
                    .is_ok()
                {
                    let attack = state.combatants[context.actor].find_attack(reference)?;
                    let profile = AttackProfile::from_attack(attack);
                    return resolve_attack(
                        state,
                        context.actor,
                        target,
                        &profile,
                        None,
                        &AttackOptions::default(),
                        rng,
                        log,
                        true,
                        false,
                    );
                }
            }
            let source = EffectSource::from_ability(&resolved.ability, &resolved.params);
            let targets: Vec<usize> = context.target.into_iter().collect();
            let zone_center = context.target.map(|target| AreaCenter {
                position: state.combatants[target].position(),
                creature: Some(target),
            });
            use_resolved_ability(
                state,
                context.actor,
                &resolved,
                &source,
                &targets,
                zone_center.as_ref(),
                &AttackOptions::default(),
                context.option,
                &CastParams {
                    slot_level: context.source.as_ref().and_then(|source| source.slot_level),
                    ..CastParams::default()
                },
                AbilitySettlement {
                    action_spent: true,
                    ..AbilitySettlement::default()
                },
                rng,
                log,
            )
        }
        Effect::Activate(effect) => {
            activate(state, &effect.creature, rng, log)?;
            Ok(())
        }
        Effect::Check(effect) => apply_check_effect(state, context, effect, rng, log),
        Effect::BasicAction(action) => apply_basic_action(state, context, *action, log),
        Effect::Choice(options) => {
            if options.is_empty() {
                return Ok(());
            }
            let index = choice_index(options, context.option)?;
            apply_effects(state, context, &options[index], rng, log)
        }
        Effect::Note(text) => {
            log.log(format_args!("MANUAL: {text}"));
            Ok(())
        }
        Effect::ToggleTrigger(effect) => {
            toggle_scene_trigger(state, effect, log);
            Ok(())
        }
        Effect::InterruptSpell(_) => Ok(()),
        Effect::DispelMagic(effect) => {
            super::dispel::resolve_dispel_magic(state, context, effect, rng, log)
        }
        Effect::AdjustExhaustion(effect) => {
            let target = match effect.to {
                TargetRef::SelfTarget => context.actor,
                TargetRef::Target => context
                    .target
                    .ok_or_else(|| anyhow!("adjust_exhaustion needs a target"))?,
            };
            let current = state.combatants[target].exhaustion_level;
            let max = state
                .content
                .rules
                .exhaustion
                .as_ref()
                .map_or(6, crate::content::schema::ExhaustionRules::max_level);
            let next = (current as i32 + effect.delta).clamp(0, max as i32) as u32;
            if next == current {
                let name = state.combatants[target].name.clone();
                log.log(format_args!(
                    "{name}'s exhaustion remains at level {current}"
                ));
                Ok(())
            } else {
                set_exhaustion_level(state, target, next, "adjusted by effect", log)
            }
        }
        Effect::If(branch) => {
            let facts = context
                .attack
                .as_ref()
                .map(AttackProfile::facts)
                .unwrap_or_default();
            let predicate_context = predicate_from_effect(state, context, facts);
            if eval_predicate(state, &branch.when, &predicate_context) {
                apply_effects(state, context, &branch.then, rng, log)
            } else {
                apply_effects(state, context, &branch.otherwise, rng, log)
            }
        }
        Effect::Kill(kill) => apply_kill_effect(state, context, kill, log),
        Effect::Teleport(tp) => apply_teleport_effect(state, context, tp, rng, log),
        Effect::Stabilize(stab) => apply_stabilize_effect(state, context, stab, log),
        Effect::GrantAction(grant) => apply_grant_action_effect(state, context, grant, log),
        Effect::ReduceDamage(_) => Ok(()),
        Effect::GrantBonusDie(grant) => apply_grant_bonus_die_effect(state, context, grant, log),
    }
}

fn apply_grant_action_effect(
    state: &mut EncounterState,
    context: &EffectContext,
    effect: &crate::content::schema::GrantActionEffect,
    log: &mut dyn LogSink,
) -> Result<()> {
    let actor = context.actor;
    if effect.require_attack_action
        && attack_slots_used(state, actor) == 0
        && !state.combatants[actor]
            .once_used
            .contains_key(&turn_key("attack_action_taken"))
    {
        bail!(
            "`{}` must take the Attack action on this turn before using this feature",
            state.combatants[actor].name
        );
    }
    let level = state.combatants[actor]
        .creature
        .level
        .unwrap_or(1)
        .clamp(1, i32::from(u8::MAX)) as u8;
    let count = effect
        .count_at_level
        .iter()
        .rev()
        .find(|(&tier, _)| level >= tier)
        .map(|(_, &c)| c)
        .unwrap_or(effect.count);
    let name = state.combatants[actor].name.clone();
    match effect.resource {
        crate::content::schema::GrantActionResource::Action => {
            state.combatants[actor].extra_actions =
                state.combatants[actor].extra_actions.saturating_add(count);
            if !effect.exclude_tags.is_empty() {
                state.combatants[actor].extra_action_exclude_tags = effect.exclude_tags.clone();
                log.log(format_args!(
                    "{name} gains {count} extra action(s) this turn (excluding tags: {})",
                    effect.exclude_tags.join(", ")
                ));
            } else {
                log.log(format_args!(
                    "{name} gains {count} extra action(s) this turn"
                ));
            }
        }
        crate::content::schema::GrantActionResource::BonusAction => {
            state.combatants[actor].bonus_action_used = false;
            log.log(format_args!("{name} regains a bonus action this turn"));
        }
        crate::content::schema::GrantActionResource::UnarmedStrike => {
            state.combatants[actor].extra_unarmed_strikes = state.combatants[actor]
                .extra_unarmed_strikes
                .saturating_add(count);
            log.log(format_args!(
                "{name} may make {count} extra Unarmed Strike(s) this turn"
            ));
        }
    }
    Ok(())
}

fn apply_grant_bonus_die_effect(
    state: &mut EncounterState,
    context: &EffectContext,
    effect: &crate::content::schema::GrantBonusDieEffect,
    log: &mut dyn LogSink,
) -> Result<()> {
    let target = match effect.to {
        TargetRef::SelfTarget => context.actor,
        TargetRef::Target => context
            .target
            .ok_or_else(|| anyhow!("grant_bonus_die needs a target"))?,
    };
    let level = state.combatants[context.actor]
        .creature
        .level
        .unwrap_or(1)
        .clamp(1, i32::from(u8::MAX)) as u8;
    let die = effect
        .die_by_level
        .iter()
        .rev()
        .find(|(&tier, _)| level >= tier)
        .map(|(_, d)| d.clone())
        .unwrap_or_else(|| effect.die.clone());
    let remaining_rounds = effect.duration_minutes.saturating_mul(10).max(1);
    let source_name = state.combatants[context.actor].name.clone();
    let target_name = state.combatants[target].name.clone();
    state.combatants[target]
        .bonus_dice
        .retain(|existing| !existing.id.eq_ignore_ascii_case(&effect.id));
    state.combatants[target]
        .bonus_dice
        .push(crate::state::BonusDieState {
            id: effect.id.clone(),
            die: die.clone(),
            source: Some(source_name),
            remaining_rounds,
        });
    log.log(format_args!(
        "{target_name} gains bonus die {} ({die}, {remaining_rounds} rounds)",
        effect.id
    ));
    Ok(())
}

fn apply_stabilize_effect(
    state: &mut EncounterState,
    context: &EffectContext,
    effect: &crate::content::schema::StabilizeEffect,
    log: &mut dyn LogSink,
) -> Result<()> {
    let target = match effect.to {
        TargetRef::SelfTarget => context.actor,
        TargetRef::Target => context.target.unwrap_or(context.actor),
    };
    let name = state.combatants[target].name.clone();
    if !effect.exclude_creature_types.is_empty() {
        if let Some(ctype) = state.combatants[target].creature.creature_type.as_deref() {
            if creature_type_matches(Some(ctype), &effect.exclude_creature_types) {
                log.log(format_args!("stabilize has no effect on {name} ({ctype})"));
                return Ok(());
            }
        }
    }
    if state.combatants[target].is_dead() {
        log.log(format_args!("cannot stabilize {name} (already dead)"));
        return Ok(());
    }
    if state.combatants[target].hp > 0 {
        log.log(format_args!(
            "{name} is not at 0 HP; no stabilization needed"
        ));
        return Ok(());
    }
    state.combatants[target].death_saves.stable = true;
    state.combatants[target].death_saves.successes = 0;
    state.combatants[target].death_saves.failures = 0;
    log.log(format_args!("{name} becomes stable"));
    Ok(())
}

fn apply_teleport_effect(
    state: &mut EncounterState,
    context: &EffectContext,
    effect: &crate::content::schema::TeleportEffect,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let target = match effect.to {
        TargetRef::SelfTarget => context.actor,
        TargetRef::Target => context.target.unwrap_or(context.actor),
    };
    let Some(destination) = state.teleport_destination.clone() else {
        bail!("teleport requires a destination (cell `x,y` or zone name)");
    };
    let from_pos = state.combatants[target].position();
    let Some(space) = state.space() else {
        bail!("this state has no scene");
    };
    let distance = space
        .distance(&from_pos, &destination)
        .ok_or_else(|| anyhow!("teleport destination is unreachable"))?;
    if distance > effect.range {
        bail!(
            "teleport destination is out of range ({distance} ft; max {} ft)",
            effect.range
        );
    }
    let mut blocked_reason: Option<String> = None;
    let to_label = match &destination {
        Position::Cell { x, y } => {
            if let crate::space::SpaceView::Grid(grid) = &space {
                let Some(cell) = grid.map().cell_at(*x, *y) else {
                    bail!("teleport destination ({x},{y}) is outside the grid");
                };
                if cell.wall || cell.height_ft.is_some_and(|h| h > 0) {
                    blocked_reason = Some(format!("({x},{y}) is blocked"));
                }
            }
            if blocked_reason.is_none() {
                let occupied = state.combatants.iter().enumerate().any(|(other, c)| {
                    other != target
                        && !c.dormant
                        && !c.is_dead()
                        && c.hp > 0
                        && c.cell() == Some([*x, *y])
                });
                if occupied {
                    blocked_reason = Some(format!("({x},{y}) is occupied"));
                }
            }
            space
                .zone_of(&destination)
                .unwrap_or_else(|| format!("({x},{y})"))
        }
        Position::Zone { zone } => zone.clone(),
    };
    if blocked_reason.is_none()
        && effect.require_sight
        && space.cover(&from_pos, &destination) == Cover::Total
    {
        bail!("teleport destination is not in line of sight (blocked by total cover)");
    }
    drop(space);
    if let Some(reason) = blocked_reason {
        if let Some(mishap) = &effect.mishap_damage {
            let name = state.combatants[target].name.clone();
            log.log(format_args!(
                "{name}'s teleport fails because destination {reason}; suffering mishap damage"
            ));
            let mishap_ctx = EffectContext {
                actor: context.actor,
                target: Some(target),
                ..context.clone()
            };
            apply_damage_effect(state, &mishap_ctx, mishap, rng, log)?;
            return Ok(());
        }
        bail!("teleport destination {reason}");
    }
    let name = state.combatants[target].name.clone();
    let from_label = match &from_pos {
        Position::Cell { x, y } => format!("({x},{y})"),
        Position::Zone { zone } => zone.clone(),
    };
    let dest_display = match &destination {
        Position::Cell { x, y } => {
            state.combatants[target].set_cell(*x, *y, to_label);
            format!("({x},{y})")
        }
        Position::Zone { zone } => {
            state.combatants[target].set_zone(zone.clone());
            zone.clone()
        }
    };
    forms_env::after_displacement(state, target, rng, log)?;
    log.log(format_args!(
        "{name} teleports {from_label} -> {dest_display} ({distance} ft)"
    ));
    let mut zone_move_accum = BTreeMap::new();
    zones::fire_move(
        state,
        target,
        &from_pos,
        0,
        &destination,
        0,
        distance,
        Some(&mut zone_move_accum),
        rng,
        log,
    )?;
    enforce_max_source_distance(state, log);
    Ok(())
}

fn apply_kill_effect(
    state: &mut EncounterState,
    context: &EffectContext,
    effect: &crate::content::schema::KillEffect,
    log: &mut dyn LogSink,
) -> Result<()> {
    let target = match effect.to {
        TargetRef::SelfTarget => context.actor,
        TargetRef::Target => context
            .target
            .ok_or_else(|| anyhow!("kill effect needs a target"))?,
    };
    if state.combatants[target].is_dead() {
        return Ok(());
    }
    if let Some((cond_id, label)) = consume_prevent_drop_to_zero(state, target) {
        let name = state.combatants[target].name.clone();
        log.log(format_args!(
            "{name} negates instant death ({label}); {name} is no longer {cond_id}"
        ));
        return Ok(());
    }
    state.combatants[target].hp = 0;
    state.combatants[target].dead = true;
    if state.combatants[target].makes_death_saves() {
        state.combatants[target].death_saves.dead = true;
    }
    let name = state.combatants[target].name.clone();
    if let Some(reason) = effect.reason.as_deref() {
        log.log(format_args!("{name} dies instantly ({reason})"));
    } else if let Some(source) = &context.source {
        log.log(format_args!("{name} dies instantly ({})", source.name));
    } else {
        log.log(format_args!("{name} dies instantly"));
    }
    on_death(state, target, log);
    if !state.combatants[target].makes_death_saves() {
        if let Some(condition_id) = state.content.rules.dead_monster_condition.clone() {
            let mut rng = seeded_rng(0);
            let _ = apply_condition_internal(
                state,
                target,
                &condition_id,
                Some(context.actor),
                None,
                Some(Duration {
                    rounds: None,
                    until: None,
                    minutes: None,
                    permanent: Some(true),
                    ends_on: Vec::new(),
                }),
                None,
                None,
                Vec::new(),
                None,
                None,
                false,
                &mut rng,
                log,
            );
        }
    }
    Ok(())
}

impl AttackProfile {
    fn into_ability(self) -> Ability {
        Ability {
            id: self.id,
            name: Some(self.name),
            tags: self.tags,
            activation: Activation::Action,
            cost: None,
            slot_level: None,
            range: self.range.map(|range| range[0]),
            target: None,
            area: None,
            concentration: false,
            no_concentration_at_slot: None,
            duration: None,
            effects: vec![Effect::Attack(AttackEffect {
                to_hit: self.to_hit,
                kind: self.kind,
                damage: self.damage,
                half_on_miss: self.half_on_miss,
                on_hit: self.on_hit,
                on_miss: self.on_miss,
                properties: self.properties,
                mastery: self.mastery,
            })],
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
            zone: None,
            slot_scale: None,
            drop_to_zero_save: None,
            aura: None,
            metamagic: None,
            sustained_action: None,
        }
    }
}

pub(super) fn apply_save_effect(
    state: &mut EncounterState,
    context: &EffectContext,
    effect: &SaveEffect,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let Some(target) = context.target else {
        bail!("save effect needs a target");
    };
    let attack_mod = context
        .attack
        .as_ref()
        .map(|attack| attack.attack_modifier(&state.combatants[context.actor]));
    let expr_context = source_context(
        state,
        context.actor,
        context.source.as_ref(),
        attack_mod,
        context.source.as_ref().and_then(|source| source.slot_level),
    );
    let dc = match context.dc_override {
        Some(dc) => dc,
        None => {
            let (_, dc) = evaluate_value(&expr_context, &effect.dc)?;
            dc.modifier
        }
    };
    let (mode, mut bonuses, adv_sources, dis_sources, auto_fail) =
        save_modifiers(state, target, effect.ability, &expr_context, rng)?;
    if effect.ability == AbilityName::Dex && !effect.ignore_cover && target != context.actor {
        let cover = cover_between(state, context.actor, target);
        if let Some(bonus) = cover_bonus(cover, &state.content.rules) {
            if bonus != 0 {
                bonuses.push(flat_bonus_term(bonus, cover_label(cover)));
            }
        }
    }
    let mut success = if auto_fail {
        log.log(format_args!(
            "{} automatically fails the {} save (DC {dc})",
            state.combatants[target].name,
            effect.ability.as_str().to_uppercase()
        ));
        false
    } else {
        let base = state.combatants[target].save_bonus(effect.ability);
        let result = roll_d20(
            state,
            target,
            base,
            mode,
            bonuses,
            adv_sources,
            dis_sources,
            rng,
        );
        let passed = result.total >= dc;
        let name = state.combatants[target].name.clone();
        log.log(format_args!(
            "{name} {} save: {} vs DC {dc} {}",
            effect.ability.as_str().to_uppercase(),
            result.text(),
            if passed { "PASS" } else { "FAIL" }
        ));
        passed
    };
    if !success
        && try_legendary_resistance(
            state,
            target,
            effect.ability,
            dc,
            state.no_legendary_resist_request,
            state.use_legendary_resist_request,
            false,
            log,
        )
    {
        success = true;
    }
    if success {
        if context
            .source
            .as_ref()
            .is_some_and(|source| source.record_save_immunity)
        {
            let actor_name = state.combatants[context.actor].name.clone();
            let target_name = state.combatants[target].name.clone();
            if let Some(conc) = state.concentration.get_mut(&actor_name) {
                if !conc
                    .immune_targets
                    .iter()
                    .any(|existing| existing.eq_ignore_ascii_case(&target_name))
                {
                    conc.immune_targets.push(target_name.clone());
                }
            }
            if let Some(source) = &context.source {
                log.log(format_args!(
                    "{target_name} is now immune to further effects of this casting of {}",
                    source.name
                ));
            }
        }
        if effect.half {
            let mut half_context = context.clone();
            half_context.damage_scale = 0.5;
            for effect in &effect.on_fail {
                if let Effect::Damage(damage) = effect {
                    let mut half_damage = damage.clone();
                    half_damage.reduce_max_hp = false;
                    apply_damage_effect(state, &half_context, &half_damage, rng, log)?;
                }
            }
        }
        apply_effects(state, context, &effect.on_success, rng, log)?;
    } else {
        apply_effects(state, context, &effect.on_fail, rng, log)?;
    }
    Ok(())
}

pub(super) fn save_modifiers(
    state: &mut EncounterState,
    target: usize,
    ability: AbilityName,
    expr_context: &ExprContext,
    rng: &mut dyn DiceRng,
) -> Result<(RollMode, Vec<BonusTerm>, Vec<String>, Vec<String>, bool)> {
    save_modifiers_with_tags(state, target, ability, &[], expr_context, rng)
}

pub(super) fn save_modifiers_with_tags(
    state: &mut EncounterState,
    target: usize,
    ability: AbilityName,
    source_tags: &[String],
    _expr_context: &ExprContext,
    rng: &mut dyn DiceRng,
) -> Result<(RollMode, Vec<BonusTerm>, Vec<String>, Vec<String>, bool)> {
    let context = PredicateContext {
        self_idx: target,
        actor: target,
        target: Some(target),
        attacker: None,
        linked: None,
        source: None,
        attack: AttackFacts::default(),
        has_advantage: false,
        has_disadvantage: false,
        damage_dealt: 0,
        slot_level: None,
        current_attack_total: None,
        current_ac: None,
        ability: Some(ability),
        skill: None,
        damage_type: None,
        source_tags: source_tags.to_vec(),
        source_has_any_component: false,
    };
    let mut has_advantage = false;
    let mut has_disadvantage = false;
    let mut advantages = Vec::new();
    let mut disadvantages = Vec::new();
    let mut bonuses = Vec::new();
    if heavy_encumbrance(state, target, Some(ability)) {
        has_disadvantage = true;
        disadvantages.push("heavy encumbrance".to_string());
    }
    let mut auto_fail = false;
    let collected_modifiers =
        collect_modifiers(state, target, ModifierApplies::Save, &context, None);
    for collected in &collected_modifiers {
        match collected.modifier.effect {
            ModifierEffect::Advantage => {
                advantages.push(collected.label.clone());
                has_advantage = true;
            }
            ModifierEffect::Disadvantage => {
                disadvantages.push(collected.label.clone());
                has_disadvantage = true;
            }
            ModifierEffect::AutoFail => auto_fail = true,
            ModifierEffect::Bonus | ModifierEffect::Penalty => {
                let expr_owner = collected.expr_owner.unwrap_or(target);
                let expr_context = score_context(&state.combatants[expr_owner]);
                let value = collected
                    .modifier
                    .value
                    .as_ref()
                    .ok_or_else(|| anyhow!("save modifier has no value"))?;
                let (_, expression) = evaluate_value(&expr_context, value)?;
                let mut record = expression.roll(rng);
                if let Some(min_val) = collected.modifier.min_value {
                    if record.total < min_val {
                        record.total = min_val;
                        record.text = min_val.to_string();
                    }
                }
                if collected.modifier.effect == ModifierEffect::Penalty {
                    record = negate_roll_record(record);
                }
                bonuses.push(BonusTerm {
                    label: collected.label.clone(),
                    record,
                });
            }
            _ => {}
        }
    }
    finish_collected_modifiers(
        state,
        target,
        ModifierApplies::Save,
        &context,
        None,
        &mut Vec::new(),
    );
    let mode = RollMode::from_flags(has_advantage, has_disadvantage);
    Ok((mode, bonuses, advantages, disadvantages, auto_fail))
}

pub(super) fn apply_damage_effect(
    state: &mut EncounterState,
    context: &EffectContext,
    effect: &DamageEffect,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let Some(target) = context.target else {
        bail!("damage effect needs a target");
    };
    let expr_context = source_context(
        state,
        context.actor,
        context.source.as_ref(),
        context
            .attack
            .as_ref()
            .map(|attack| attack.attack_modifier(&state.combatants[context.actor])),
        context.source.as_ref().and_then(|source| source.slot_level),
    );
    let crit = context.crit && effect.crit != CritMode::Never;
    let mut damage_type = effect.damage_type.as_str().to_string();
    if effect.inherit_attack_type || damage_type.eq_ignore_ascii_case("weapon") {
        damage_type = context
            .attack
            .as_ref()
            .and_then(|attack| attack.damage.first())
            .map(|part| part.damage_type.as_str().to_string())
            .unwrap_or_else(|| "untyped".to_string());
    }
    let empowered_rerolls = context
        .source
        .as_ref()
        .and_then(|source| source.empowered_rerolls);
    let mut rolls = Vec::new();
    for _ in 0..effect.repeat.max(1) {
        if log.enabled() || empowered_rerolls.is_some() {
            let record = if let Some(max_rerolls) = empowered_rerolls {
                let (_, expression) = evaluate_value(&expr_context, &effect.dice)?;
                expression.roll_empowered(max_rerolls, crit, rng)
            } else {
                roll_value(&expr_context, &effect.dice, crit, rng)?.1
            };
            let damage = ((record.total as f64) * context.damage_scale).floor() as i32;
            let text = if (context.damage_scale - 1.0).abs() > f64::EPSILON {
                format!("{} x{}", record.text, context.damage_scale)
            } else {
                record.text.clone()
            };
            let mut text = text;
            if empowered_rerolls.is_some() {
                text.push_str(" [empowered]");
            }
            if let Some(source) = &context.source {
                text.push_str(&format!(" [{}]", source.name));
            }
            rolls.push((
                RollRecord {
                    total: damage,
                    text,
                    ..record
                }
                .clone(),
                damage_type.clone(),
            ));
        } else {
            let expression = evaluate_dice(&expr_context, &effect.dice)?;
            let rolled = if crit {
                expression.roll_doubled_total(rng)
            } else {
                expression.roll_total(rng)
            };
            let damage = ((rolled as f64) * context.damage_scale).floor() as i32;
            rolls.push((
                RollRecord {
                    formula: String::new(),
                    dice: Vec::new(),
                    modifier: expression.modifier,
                    total: damage,
                    text: String::new(),
                },
                damage_type.clone(),
            ));
        }
    }
    if context.source.is_some() || has_modifier_sources(state, context.actor) {
        let attack_facts = context.attack.as_ref().map(AttackProfile::facts);
        let (bonus, halved_by, min_total) = damage_roll_modifiers(
            state,
            context.actor,
            context.source.as_ref(),
            attack_facts.as_ref(),
            Some(&damage_type),
            None,
            rng,
        )?;
        if let Some(bonus) = bonus {
            if let Some((record, _)) = rolls.first_mut() {
                let floor = if record.total > 0 {
                    min_total.unwrap_or(0)
                } else {
                    0
                };
                record.total = (record.total + bonus.record.total).max(floor);
                if log.enabled() {
                    record.text.push_str(&format!(" {}", bonus.label));
                }
            }
        }
        if let Some(label) = halved_by {
            for (record, _) in &mut rolls {
                record.total = (record.total / 2).max(0);
                if log.enabled() {
                    record.text.push_str(&format!(" halved[{label}]"));
                }
            }
        }
    }
    let tags = context
        .source
        .as_ref()
        .map(|source| source.tags.clone())
        .unwrap_or_default();
    let dealt = apply_damage_rolls_with_floor(
        state,
        target,
        context.actor,
        rolls,
        &tags,
        crit,
        effect.min_hp,
        rng,
        log,
    )?;
    if effect.reduce_max_hp && dealt > 0 {
        let current_max = effective_max_hp(state, target);
        let reduction = dealt.min((current_max - 1).max(0));
        if reduction > 0 {
            state.combatants[target].max_hp_reduction = state.combatants[target]
                .max_hp_reduction
                .saturating_add(reduction);
            let new_max = effective_max_hp(state, target);
            if state.combatants[target].hp > new_max {
                state.combatants[target].hp = new_max;
            }
            let name = state.combatants[target].name.clone();
            log.log(format_args!(
                "{name}'s HP maximum is reduced by {reduction} (now {new_max})"
            ));
        }
    }
    if dealt > 0 {
        fire_ends_on(state, context.actor, EndsOn::DealsDamage, log);
    }
    Ok(())
}

pub(super) fn apply_heal_effect(
    state: &mut EncounterState,
    context: &EffectContext,
    effect: &crate::content::schema::HealEffect,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let target = match effect.to {
        TargetRef::SelfTarget => context.actor,
        TargetRef::Target => context
            .target
            .ok_or_else(|| anyhow!("heal effect needs a target"))?,
    };
    let expr_context = source_context(
        state,
        context.actor,
        context.source.as_ref(),
        None,
        context.source.as_ref().and_then(|source| source.slot_level),
    );
    let healing_context = PredicateContext {
        self_idx: context.actor,
        actor: context.actor,
        target: Some(target),
        attacker: None,
        linked: None,
        source: None,
        attack: AttackFacts::default(),
        has_advantage: false,
        has_disadvantage: false,
        damage_dealt: 0,
        slot_level: context.source.as_ref().and_then(|source| source.slot_level),
        current_attack_total: None,
        current_ac: None,
        ability: None,
        skill: None,
        damage_type: None,
        source_tags: context
            .source
            .as_ref()
            .map(|source| source.tags.clone())
            .unwrap_or_default(),
        source_has_any_component: false,
    };
    let received_context = PredicateContext {
        self_idx: target,
        ..healing_context.clone()
    };
    let received_modifiers = collect_modifiers(
        state,
        target,
        ModifierApplies::HealingReceived,
        &received_context,
        None,
    );
    if let Some(blocked) = received_modifiers
        .iter()
        .find(|collected| collected.modifier.effect == ModifierEffect::Immunity)
    {
        let name = state.combatants[target].name.clone();
        log.log(format_args!("{name} cannot regain HP ({})", blocked.label));
        return Ok(());
    }
    let maximized_by = received_modifiers
        .iter()
        .find(|collected| collected.modifier.effect == ModifierEffect::Maximize)
        .map(|collected| collected.label.clone());
    let (mut amount, base_detail) = if effect.half_damage_dealt {
        let dealt = context.damage_dealt.max(0);
        (dealt / 2, format!("half of {dealt} damage dealt"))
    } else if let Some(dice) = &effect.dice {
        if maximized_by.is_some() {
            let (_, expression) = evaluate_value(&expr_context, dice)?;
            let record = expression.roll_max();
            (record.total, record.text)
        } else {
            let (_, record) = roll_value(&expr_context, dice, false, rng)?;
            (record.total, record.text)
        }
    } else {
        bail!("heal effect needs `dice` or `half_damage_dealt: true`");
    };
    let mut terms = Vec::new();
    if let Some(label) = &maximized_by {
        terms.push(format!("maximized[{label}]"));
    }
    for collected in collect_modifiers(
        state,
        context.actor,
        ModifierApplies::HealingDone,
        &healing_context,
        context.source.as_ref(),
    ) {
        if matches!(
            collected.modifier.effect,
            ModifierEffect::Bonus | ModifierEffect::Penalty
        ) {
            if let Some(value) = &collected.modifier.value {
                let (_, expression) = evaluate_value(&expr_context, value)?;
                let mut delta = if maximized_by.is_some()
                    && collected.modifier.effect == ModifierEffect::Bonus
                {
                    expression.roll_max().total
                } else {
                    expression.roll(rng).total
                };
                if collected.modifier.effect == ModifierEffect::Penalty {
                    delta = -delta;
                }
                amount += delta;
                terms.push(format!("{delta:+}[{}]", collected.label));
            }
        }
    }
    for collected in &received_modifiers {
        if matches!(
            collected.modifier.effect,
            ModifierEffect::Bonus | ModifierEffect::Penalty
        ) {
            if let Some(value) = &collected.modifier.value {
                let (_, expression) = evaluate_value(&expr_context, value)?;
                let mut delta = if maximized_by.is_some()
                    && collected.modifier.effect == ModifierEffect::Bonus
                {
                    expression.roll_max().total
                } else {
                    expression.roll(rng).total
                };
                if collected.modifier.effect == ModifierEffect::Penalty {
                    delta = -delta;
                }
                amount += delta;
                terms.push(format!("{delta:+}[{}]", collected.label));
            }
        }
    }
    amount = amount.max(0);
    let name = state.combatants[target].name.clone();
    let before = state.combatants[target].hp;
    let max_hp = effective_max_hp(state, target);
    state.combatants[target].hp = (before + amount).min(max_hp);
    let healed = state.combatants[target].hp - before;
    log.log(format_args!(
        "{name} regains {healed} HP ({base_detail} {})",
        terms.join(" ")
    ));
    if before == 0 && state.combatants[target].hp > 0 && !state.combatants[target].is_dead() {
        revive_from_zero(state, target, log);
    }
    Ok(())
}

pub(super) fn apply_temp_hp_effect(
    state: &mut EncounterState,
    context: &EffectContext,
    effect: &crate::content::schema::TempHpEffect,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let target = match effect.to {
        TargetRef::SelfTarget => context.actor,
        TargetRef::Target => context
            .target
            .ok_or_else(|| anyhow!("temp_hp effect needs a target"))?,
    };
    let expr_context = source_context(
        state,
        context.actor,
        context.source.as_ref(),
        None,
        context.source.as_ref().and_then(|source| source.slot_level),
    );
    let (_, record) = roll_value(&expr_context, &effect.dice, false, rng)?;
    let rolled = record.total.max(0);
    let current = state.combatants[target].temp_hp;
    let new_temp = current.max(rolled);
    let name = state.combatants[target].name.clone();
    if new_temp > current {
        state.combatants[target].temp_hp = new_temp;
        if current > 0 {
            log.log(format_args!(
                "{name} gains {new_temp} temporary HP (replaced {current}; {})",
                record.text
            ));
        } else {
            log.log(format_args!(
                "{name} gains {new_temp} temporary HP ({})",
                record.text
            ));
        }
    } else {
        log.log(format_args!(
            "{name} keeps {current} temporary HP (rolled {rolled}; {})",
            record.text
        ));
    }
    Ok(())
}

pub(super) fn revive_from_zero(state: &mut EncounterState, target: usize, log: &mut dyn LogSink) {
    state.combatants[target].knocked_out = false;
    let dying = state
        .content
        .rules
        .dying_conditions
        .clone()
        .unwrap_or_default();
    let name = state.combatants[target].name.clone();
    for condition in dying {
        let before = state.combatants[target].conditions.len();
        state.combatants[target]
            .conditions
            .retain(|active| !active.condition.eq_ignore_ascii_case(&condition));
        if state.combatants[target].conditions.len() != before {
            log.log(format_args!("{name} is no longer {condition}"));
        }
    }
    state.combatants[target].death_saves = DeathSaves::default();
}

pub(super) fn apply_forced_move(
    state: &mut EncounterState,
    context: &EffectContext,
    effect: &ForcedMoveEffect,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let Some(target) = context.target else {
        bail!("forced_move needs a target");
    };
    if !check_size_limit(state.combatants[target].creature.size(), effect.max_size) {
        return Ok(());
    }
    if spatial_forced_move(state, target, context.actor, effect, rng, log)? {
        return Ok(());
    }
    let Some(space) = state.space() else {
        return Ok(());
    };
    let source = state.combatants[context.actor].position();
    let start = state.combatants[target].position();
    let max_distance = effect.distance.max(0);
    let steps: Vec<(Position, i32)> = match space.mode() {
        SceneMode::Zones => {
            let mut candidates = Vec::new();
            for step in space.neighbours(&start) {
                if step.locked || step.edge_distance > max_distance {
                    continue;
                }
                let Some(distance) = space.distance(&source, &step.position) else {
                    continue;
                };
                candidates.push((step.position, distance, step.edge_distance));
            }
            let chosen = match effect.direction {
                Direction::Away => candidates
                    .into_iter()
                    .max_by_key(|(_, distance, _)| *distance),
                Direction::Toward => candidates
                    .into_iter()
                    .min_by_key(|(_, distance, _)| *distance),
            };
            chosen
                .map(|(position, _, displacement)| vec![(position, displacement)])
                .unwrap_or_default()
        }
        SceneMode::Grid => {
            let (Some((tx, ty)), Some((sx, sy))) = (start.cell_coords(), source.cell_coords())
            else {
                return Ok(());
            };
            let (dx, dy) = match effect.direction {
                Direction::Away => ((tx - sx).signum(), (ty - sy).signum()),
                Direction::Toward => ((sx - tx).signum(), (sy - ty).signum()),
            };
            if dx == 0 && dy == 0 {
                return Ok(());
            }
            let occupied: Vec<(i32, i32)> = state
                .combatants
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != target)
                .filter_map(|(_, combatant)| combatant.cell())
                .map(|cell| (cell[0], cell[1]))
                .collect();
            let cell_size = space
                .distance(&start, &Position::cell(tx + 1, ty))
                .unwrap_or(5);
            let max_steps = max_distance / cell_size.max(1);
            let mut positions = Vec::new();
            let (mut x, mut y) = (tx, ty);
            for _ in 0..max_steps {
                let (nx, ny) = (x + dx, y + dy);
                let next = Position::cell(nx, ny);
                if !space.contains(&next) {
                    break;
                }
                let adjacent = space
                    .neighbours(&Position::cell(x, y))
                    .iter()
                    .any(|step| step.position == next);
                if !adjacent || occupied.contains(&(nx, ny)) {
                    break;
                }
                positions.push((next, cell_size));
                x = nx;
                y = ny;
            }
            positions
        }
    };
    drop(space);
    let mut zone_move_accum = BTreeMap::new();
    for (position, displacement_ft) in steps {
        if state.combatants[target].is_dead() || state.combatants[target].hp <= 0 {
            break;
        }
        let before = state.combatants[target].position();
        let display = state
            .space()
            .and_then(|space| space.zone_of(&position))
            .unwrap_or_else(|| OPEN_ZONE.to_string());
        match &position {
            Position::Cell { x, y } => state.combatants[target].set_cell(*x, *y, display.clone()),
            Position::Zone { zone } => state.combatants[target].set_zone(zone.clone()),
        }
        forms_env::after_displacement(state, target, rng, log)?;
        let name = state.combatants[target].name.clone();
        log.log(format_args!("{name} is moved to {display}"));
        fire_enter_triggers(state, target, &position, rng, log)?;
        zones::fire_move(
            state,
            target,
            &before,
            0,
            &position,
            0,
            displacement_ft,
            Some(&mut zone_move_accum),
            rng,
            log,
        )?;
        run_enter_reach_triggers(state, target, &before, rng, log);
        if state.combatants[target].is_dead()
            || state.combatants[target].hp <= 0
            || state.combatants[target].position() != position
        {
            break;
        }
    }
    Ok(())
}

pub(super) fn apply_check_effect(
    state: &mut EncounterState,
    context: &EffectContext,
    effect: &CheckEffect,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let who = match effect.who {
        CheckWho::Actor => context.actor,
        CheckWho::Target => context
            .target
            .ok_or_else(|| anyhow!("check effect needs a target"))?,
    };
    let (label, base) = if let Some(skill) = &effect.skill {
        (skill.clone(), state.combatants[who].skill_bonus(skill))
    } else if let Some(ability) = effect.ability {
        (
            ability.as_str().to_string(),
            state.combatants[who].creature.ability_modifier(ability),
        )
    } else {
        bail!("check effect needs `skill` or `ability`");
    };
    let expr_context = score_context(&state.combatants[context.actor]);
    let dc = match context.dc_override {
        Some(dc) => dc,
        None => {
            let (_, dc) = evaluate_value(&expr_context, &effect.dc)?;
            dc.modifier
        }
    };
    let (mode, bonuses, advantages, disadvantages) =
        check_modifiers(state, who, effect.ability, &label, rng);
    let result = roll_d20(
        state,
        who,
        base,
        mode,
        bonuses,
        advantages,
        disadvantages,
        rng,
    );
    let success = result.total >= dc;
    let name = state.combatants[who].name.clone();
    log.log(format_args!(
        "{name} {label} check: {} vs DC {dc} {}",
        result.text(),
        if success { "PASS" } else { "FAIL" }
    ));
    if success {
        apply_effects(state, context, &effect.on_success, rng, log)
    } else {
        apply_effects(state, context, &effect.on_fail, rng, log)
    }
}

pub(super) fn check_modifiers(
    state: &mut EncounterState,
    who: usize,
    ability: Option<AbilityName>,
    skill: &str,
    rng: &mut dyn DiceRng,
) -> (RollMode, Vec<BonusTerm>, Vec<String>, Vec<String>) {
    let context = PredicateContext {
        self_idx: who,
        actor: who,
        target: None,
        attacker: None,
        linked: None,
        source: None,
        attack: AttackFacts::default(),
        has_advantage: false,
        has_disadvantage: false,
        damage_dealt: 0,
        slot_level: None,
        current_attack_total: None,
        current_ac: None,
        ability: ability.or_else(|| ability_from_text(skill)),
        skill: (!skill.is_empty()).then(|| skill.to_string()),
        damage_type: None,
        source_tags: Vec::new(),
        source_has_any_component: false,
    };
    let mut has_advantage = false;
    let mut has_disadvantage = false;
    let mut advantages = Vec::new();
    let mut disadvantages = Vec::new();
    let mut bonuses = Vec::new();
    if heavy_encumbrance(state, who, context.ability) {
        has_disadvantage = true;
        disadvantages.push("heavy encumbrance".to_string());
    }
    for collected in collect_modifiers(state, who, ModifierApplies::Check, &context, None) {
        match collected.modifier.effect {
            ModifierEffect::Advantage => {
                advantages.push(collected.label.clone());
                has_advantage = true;
            }
            ModifierEffect::Disadvantage => {
                disadvantages.push(collected.label.clone());
                has_disadvantage = true;
            }
            ModifierEffect::Bonus | ModifierEffect::Penalty => {
                if let Some(value) = &collected.modifier.value {
                    let expr_context = score_context(&state.combatants[who]);
                    if let Ok((_, expression)) = evaluate_value(&expr_context, value) {
                        let mut record = expression.roll(rng);
                        if collected.modifier.effect == ModifierEffect::Penalty {
                            record = negate_roll_record(record);
                        }
                        bonuses.push(BonusTerm {
                            label: collected.label.clone(),
                            record,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    finish_collected_modifiers(
        state,
        who,
        ModifierApplies::Check,
        &context,
        None,
        &mut Vec::new(),
    );
    (
        RollMode::from_flags(has_advantage, has_disadvantage),
        bonuses,
        advantages,
        disadvantages,
    )
}

pub(super) fn apply_basic_action(
    state: &mut EncounterState,
    context: &EffectContext,
    action: BasicAction,
    log: &mut dyn LogSink,
) -> Result<()> {
    let actor = context.actor;
    let name = state.combatants[actor].name.clone();
    let key = match action {
        BasicAction::Dash => "dash",
        BasicAction::Disengage => "disengage",
        BasicAction::Dodge => "dodge",
        BasicAction::Hide => "hide",
        BasicAction::Help => "help",
    };
    log.log(format_args!("{name} takes the {key} action"));
    if action == BasicAction::Dash {
        let speed = effective_speed(state, actor);
        state.combatants[actor].speed_left += speed;
        return Ok(());
    }
    let condition_id = state
        .content
        .rules
        .basic_actions
        .as_ref()
        .and_then(|actions| actions.get(key))
        .cloned();
    if let Some(condition_id) = condition_id {
        let target = if action == BasicAction::Help {
            context.target.unwrap_or(actor)
        } else {
            actor
        };
        let duration = state
            .content
            .conditions
            .get(&condition_id)
            .and_then(|def| def.duration_default.clone())
            .or_else(|| {
                Some(Duration {
                    rounds: None,
                    until: Some(DurationUntil::StartOfSourceNextTurn),
                    minutes: None,
                    permanent: None,
                    ends_on: Vec::new(),
                })
            });
        apply_condition_internal(
            state,
            target,
            &condition_id,
            Some(actor),
            None,
            duration,
            None,
            None,
            Vec::new(),
            None,
            None,
            false,
            &mut seeded_rng(0),
            log,
        )?;
    } else {
        log.log(format_args!("MANUAL: resolve the {key} action"));
    }
    Ok(())
}

pub(super) fn toggle_scene_trigger(
    state: &mut EncounterState,
    effect: &ToggleTriggerEffect,
    log: &mut dyn LogSink,
) {
    let key = state
        .scene
        .as_ref()
        .and_then(|scene| {
            scene
                .triggers
                .iter()
                .enumerate()
                .find(|(_, trigger)| trigger.id.as_deref() == Some(effect.trigger.as_str()))
                .map(|(index, trigger)| EncounterState::trigger_key(index, trigger))
        })
        .unwrap_or_else(|| effect.trigger.clone());
    state.set_trigger_enabled(&key, effect.enabled);
    log.log(format_args!(
        "Scene trigger {} is now {}",
        effect.trigger,
        if effect.enabled {
            "enabled"
        } else {
            "disabled"
        }
    ));
}
