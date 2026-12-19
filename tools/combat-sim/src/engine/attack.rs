use super::*;

// ---------------------------------------------------------------------------
// Attacks
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) struct AttackProfile {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) kind: AttackKind,
    pub(super) ability: Option<AbilityName>,
    pub(super) to_hit: ExprValue,
    pub(super) damage: Vec<DamagePart>,
    pub(super) reach: i32,
    pub(super) range: Option<[i32; 2]>,
    pub(super) properties: Vec<AttackProperty>,
    pub(super) mastery: Option<String>,
    pub(super) reroll_damage_below: Option<u32>,
    pub(super) damage_die_min: Option<u32>,
    /// Flat adjustment applied once to the first damage part (off-hand and
    /// extra adjacent mastery attacks remove a positive ability modifier).
    pub(super) damage_modifier: i32,
    /// Optional label printed next to `damage_modifier` in damage roll logs.
    pub(super) damage_modifier_label: Option<String>,
    pub(super) half_on_miss: bool,
    pub(super) on_hit: Vec<Effect>,
    pub(super) on_miss: Vec<Effect>,
    pub(super) tags: Vec<String>,
}

impl AttackProfile {
    pub(super) fn from_attack(attack: &Attack) -> Self {
        Self {
            id: attack.id.clone(),
            name: attack.display_name().to_string(),
            kind: attack.kind,
            ability: attack.ability,
            to_hit: attack.to_hit.clone().unwrap_or(ExprValue::Number(0)),
            damage: attack.damage.clone(),
            reach: attack.reach.unwrap_or(5),
            range: attack.range,
            properties: attack.properties.clone(),
            mastery: attack.mastery.clone(),
            reroll_damage_below: attack.reroll_damage_below,
            damage_die_min: attack.damage_die_min,
            damage_modifier: 0,
            damage_modifier_label: None,
            half_on_miss: false,
            on_hit: attack.on_hit.clone(),
            on_miss: Vec::new(),
            tags: Vec::new(),
        }
    }

    pub(super) fn from_effect(
        effect: &AttackEffect,
        source: &EffectSource,
        range: Option<i32>,
    ) -> Self {
        let (reach, ranged) = match effect.kind {
            AttackKind::Melee => (range.unwrap_or(5), None),
            AttackKind::Ranged => (5, range.map(|value| [value, value])),
            AttackKind::MeleeOrRanged => (5, range.map(|value| [value, value])),
        };
        Self {
            id: source.id.clone(),
            name: source.name.clone(),
            kind: effect.kind,
            ability: None,
            to_hit: effect.to_hit.clone(),
            damage: effect.damage.clone(),
            reach,
            range: ranged,
            properties: effect.properties.clone(),
            mastery: effect.mastery.clone(),
            reroll_damage_below: None,
            damage_die_min: None,
            damage_modifier: 0,
            damage_modifier_label: None,
            half_on_miss: effect.half_on_miss,
            on_hit: effect.on_hit.clone(),
            on_miss: effect.on_miss.clone(),
            tags: source.tags.clone(),
        }
    }

    pub(super) fn facts(&self) -> AttackFacts {
        AttackFacts {
            kind: self.kind,
            properties: self.properties.clone(),
            ability: self.ability,
            tags: self.tags.clone(),
        }
    }

    pub(super) fn effective_ability(&self, combatant: &CombatantState) -> Option<AbilityName> {
        if let Some(ability) = self.ability {
            return Some(ability);
        }
        if is_spell_attack(&self.tags, &self.to_hit) {
            return combatant
                .creature
                .spellcasting
                .as_ref()
                .map(|sc| sc.ability);
        }
        ability_name_from_attack_kind(self.kind, combatant)
    }

    pub(super) fn attack_modifier(&self, combatant: &CombatantState) -> i32 {
        self.ability
            .map(|ability| combatant.creature.ability_modifier(ability))
            .unwrap_or_else(|| {
                ability_name_from_attack_kind(self.kind, combatant)
                    .map(|ability| combatant.creature.ability_modifier(ability))
                    .unwrap_or(0)
            })
    }
}

pub(crate) fn is_spell_attack(tags: &[String], to_hit: &ExprValue) -> bool {
    tags.iter().any(|t| t.eq_ignore_ascii_case("spell"))
        || to_hit.as_text().contains("{spell_attack}")
}

#[derive(Debug, Clone)]
pub(super) struct EffectSource {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) tags: Vec<String>,
    pub(super) slot_level: Option<i32>,
    pub(super) amount: Option<i32>,
    pub(super) empowered_rerolls: Option<u32>,
    pub(super) concentration: bool,
    pub(super) params: BTreeMap<String, String>,
    pub(super) duration: Option<Duration>,
    pub(super) range: Option<i32>,
    pub(super) modifiers: Vec<Modifier>,
    pub(super) record_save_immunity: bool,
    pub(super) condition_source: Option<usize>,
}

impl EffectSource {
    pub(super) fn from_ability(ability: &Ability, params: &BTreeMap<String, ExprValue>) -> Self {
        Self {
            id: ability.id.clone(),
            name: ability.display_name().to_string(),
            tags: ability.tags.clone(),
            slot_level: ability.slot_level,
            amount: None,
            empowered_rerolls: None,
            concentration: ability.concentration,
            params: params
                .iter()
                .map(|(key, value)| (key.clone(), value.as_text()))
                .collect(),
            duration: ability.duration.clone(),
            range: ability.range,
            modifiers: ability.modifiers.clone(),
            record_save_immunity: ability
                .sustained_action
                .as_ref()
                .is_some_and(|spec| spec.immune_on_save_success),
            condition_source: None,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct D20Result {
    pub(super) dice: Vec<i32>,
    pub(super) kept: i32,
    pub(super) base: i32,
    pub(super) bonus_terms: Vec<BonusTerm>,
    pub(super) total: i32,
    pub(super) nat1: bool,
    pub(super) nat20: bool,
    pub(super) mode: RollMode,
    pub(super) advantage_sources: Vec<String>,
    pub(super) disadvantage_sources: Vec<String>,
}

impl D20Result {
    pub(super) fn text(&self) -> String {
        let suffix = match self.mode {
            RollMode::Normal => String::new(),
            RollMode::Advantage => format!(" adv->{}", self.kept),
            RollMode::Disadvantage => format!(" dis->{}", self.kept),
        };
        let dice = self
            .dice
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let mut text = format!(
            "1d20({dice}{suffix}){}{}",
            signed(self.base),
            bonus_text(&self.bonus_terms)
        );
        text.push('=');
        text.push_str(&self.total.to_string());
        let mut annotations = Vec::new();
        if !self.advantage_sources.is_empty() {
            annotations.push(format!("adv: {}", self.advantage_sources.join(", ")));
        }
        if !self.disadvantage_sources.is_empty() {
            annotations.push(format!("dis: {}", self.disadvantage_sources.join(", ")));
        }
        if !annotations.is_empty() {
            text.push_str(&format!(" [{}]", annotations.join("; ")));
        }
        text
    }
}

pub(super) fn signed(value: i32) -> String {
    if value == 0 {
        String::new()
    } else {
        format!("{value:+}")
    }
}

pub(super) fn bonus_text(terms: &[BonusTerm]) -> String {
    let mut text = String::new();
    for term in terms {
        let base = term
            .record
            .text
            .split('=')
            .next()
            .unwrap_or(&term.record.text);
        if base.parse::<i32>().is_ok() {
            text.push_str(&format!("{}[{}]", signed(term.record.total), term.label));
        } else if let Some(neg) = base.strip_prefix('-') {
            text.push_str(&format!("-{neg}[{}]", term.label));
        } else {
            text.push_str(&format!("+{base}[{}]", term.label));
        }
    }
    text
}

pub(super) fn evaluate_dice(context: &ExprContext, value: &ExprValue) -> Result<DiceExpr> {
    context.evaluate_dice(&value.as_text())
}

pub(super) fn roll_d20_quiet(
    state: &EncounterState,
    owner: usize,
    base: i32,
    mode: RollMode,
    advantage_sources: Vec<String>,
    disadvantage_sources: Vec<String>,
    rng: &mut dyn DiceRng,
) -> D20Result {
    let base = base + exhaustion_d20_penalty(state, owner);
    let roll = D20Roll::roll_total(base, mode, rng);
    D20Result {
        dice: Vec::new(),
        kept: roll.kept,
        base,
        bonus_terms: Vec::new(),
        total: roll.total,
        nat1: roll.nat1,
        nat20: roll.nat20,
        mode,
        advantage_sources,
        disadvantage_sources,
    }
}

pub(super) fn roll_d20(
    state: &EncounterState,
    owner: usize,
    base: i32,
    mode: RollMode,
    mut bonuses: Vec<BonusTerm>,
    advantage_sources: Vec<String>,
    disadvantage_sources: Vec<String>,
    rng: &mut dyn DiceRng,
) -> D20Result {
    let exhaustion = exhaustion_d20_penalty(state, owner);
    if exhaustion != 0 {
        bonuses.push(flat_bonus_term(exhaustion, "exhaustion"));
    }
    let roll = D20Roll::roll(base, mode, rng);
    let bonus_total: i32 = bonuses.iter().map(|term| term.record.total).sum();
    D20Result {
        dice: roll.dice.clone(),
        kept: roll.kept,
        base,
        bonus_terms: bonuses,
        total: roll.total + bonus_total,
        nat1: roll.nat1,
        nat20: roll.nat20,
        mode,
        advantage_sources,
        disadvantage_sources,
    }
}

pub(super) fn cover_label(cover: Cover) -> &'static str {
    match cover {
        Cover::None => "no cover",
        Cover::Half => "half cover",
        Cover::ThreeQuarters => "three-quarters cover",
        Cover::Total => "total cover",
    }
}

pub(super) fn cover_bonus(cover: Cover, rules: &crate::content::schema::Rules) -> Option<i32> {
    match cover {
        Cover::None => Some(0),
        Cover::Half => Some(
            rules
                .cover
                .as_ref()
                .and_then(|cover| cover.half)
                .unwrap_or(2),
        ),
        Cover::ThreeQuarters => Some(
            rules
                .cover
                .as_ref()
                .and_then(|cover| cover.three_quarters)
                .unwrap_or(5),
        ),
        Cover::Total => None,
    }
}

pub(super) fn cover_between(state: &EncounterState, attacker: usize, target: usize) -> Cover {
    if spatial_query_enabled(state) {
        if let Some(result) = spatial_cover_result(state, attacker, target) {
            return result.degree;
        }
    }
    let Some(space) = state.space() else {
        return Cover::None;
    };
    let from = state.combatants[attacker].position_ref();
    let to = state.combatants[target].position_ref();
    space.cover(from.as_ref(), to.as_ref())
}

/// Rejects a single-creature target behind total cover.
pub(super) fn ensure_cover_allows(
    state: &EncounterState,
    attacker: usize,
    target: usize,
) -> Result<()> {
    if attacker == target {
        return Ok(());
    }
    if spatial_query_enabled(state) {
        ensure_spatial_line_of_sight(state, attacker, target)?;
    }
    if cover_between(state, attacker, target) == Cover::Total {
        bail!(
            "`{}` has total cover from `{}`",
            state.combatants[target].name,
            state.combatants[attacker].name
        );
    }
    Ok(())
}

fn attacker_ignores_cover(
    state: &EncounterState,
    attacker: usize,
    target: usize,
    attack: &AttackFacts,
) -> bool {
    if !has_modifier_sources(state, attacker) {
        return false;
    }
    let context = PredicateContext {
        self_idx: attacker,
        actor: attacker,
        target: Some(target),
        attacker: Some(attacker),
        linked: None,
        source: None,
        attack: attack.clone(),
        has_advantage: false,
        has_disadvantage: false,
        damage_dealt: 0,
        slot_level: None,
        current_attack_total: None,
        current_ac: None,
        ability: attack.ability,
        skill: None,
        damage_type: None,
        source_tags: attack.tags.clone(),
        source_has_any_component: false,
    };
    collect_modifiers(state, attacker, ModifierApplies::AttackRoll, &context, None)
        .iter()
        .any(|collected| collected.modifier.effect == ModifierEffect::IgnoreCover)
}

pub(super) fn effective_ac(
    state: &EncounterState,
    target: usize,
    attacker: Option<usize>,
    attack: &AttackFacts,
) -> Result<(i32, Vec<(i32, String)>)> {
    let combatant = &state.combatants[target];
    let mut ac = combatant.creature.ac();
    let mut terms = Vec::new();
    let ignore_partial_cover = attacker
        .filter(|&a| a != target)
        .is_some_and(|a| attacker_ignores_cover(state, a, target, attack));
    if !has_modifier_sources(state, target) {
        if let Some(attacker) = attacker {
            if attacker != target {
                let cover = cover_between(state, attacker, target);
                if cover != Cover::None {
                    match cover_bonus(cover, &state.content.rules) {
                        Some(bonus) if !ignore_partial_cover => {
                            ac += bonus;
                            terms.push((bonus, cover_label(cover).to_string()));
                        }
                        Some(_) => {}
                        None => bail!(
                            "`{}` has total cover from `{}`",
                            combatant.name,
                            state.combatants[attacker].name
                        ),
                    }
                }
            }
        }
        return Ok((ac, terms));
    }
    let context = PredicateContext {
        self_idx: target,
        actor: target,
        target: Some(target),
        attacker,
        linked: None,
        source: None,
        attack: attack.clone(),
        has_advantage: false,
        has_disadvantage: false,
        damage_dealt: 0,
        slot_level: None,
        current_attack_total: None,
        current_ac: None,
        ability: attack.ability,
        skill: None,
        damage_type: None,
        source_tags: attack.tags.clone(),
        source_has_any_component: false,
    };
    let mut min_floor: Option<(i32, String)> = None;
    for collected in collect_modifiers(state, target, ModifierApplies::Ac, &context, None) {
        match collected.modifier.effect {
            ModifierEffect::Bonus | ModifierEffect::Penalty => {
                if let Some(value) = &collected.modifier.value {
                    let expr_context = score_context(combatant);
                    let (_, expression) = evaluate_value(&expr_context, value)?;
                    let delta = if collected.modifier.effect == ModifierEffect::Penalty {
                        -expression.modifier
                    } else {
                        expression.modifier
                    };
                    ac += delta;
                    terms.push((delta, collected.label));
                }
            }
            ModifierEffect::Minimum => {
                if let Some(value) = &collected.modifier.value {
                    let expr_context = score_context(combatant);
                    let (_, expression) = evaluate_value(&expr_context, value)?;
                    let floor = expression.modifier;
                    if min_floor.as_ref().is_none_or(|(best, _)| floor > *best) {
                        min_floor = Some((floor, collected.label));
                    }
                }
            }
            _ => {}
        }
    }
    if let Some((floor, label)) = min_floor {
        if floor > ac {
            let bump = floor - ac;
            ac = floor;
            terms.push((bump, label));
        }
    }
    if let Some(attacker) = attacker {
        if attacker != target {
            let cover = cover_between(state, attacker, target);
            if cover != Cover::None {
                match cover_bonus(cover, &state.content.rules) {
                    Some(bonus) if !ignore_partial_cover => {
                        ac += bonus;
                        terms.push((bonus, cover_label(cover).to_string()));
                    }
                    Some(_) => {}
                    None => bail!(
                        "`{}` has total cover from `{}`",
                        combatant.name,
                        state.combatants[attacker].name
                    ),
                }
            }
        }
    }
    Ok((ac, terms))
}

/// Accuracy facts an AI planner can use without rolling dice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttackForecast {
    pub to_hit: i32,
    pub ac: i32,
    pub advantage: bool,
    pub disadvantage: bool,
    pub crit_chance: f64,
    pub in_range: bool,
}

pub(super) fn forecast_profile(
    state: &EncounterState,
    attacker: usize,
    target: usize,
    profile: &AttackProfile,
    source: Option<&EffectSource>,
) -> AttackForecast {
    let facts = profile.facts();
    let fast_path = source.is_none()
        && !has_modifier_sources(state, attacker)
        && !has_modifier_sources(state, target);
    let attack_ability = profile.effective_ability(&state.combatants[attacker]);
    let attacker_context = PredicateContext {
        self_idx: attacker,
        actor: attacker,
        target: Some(target),
        attacker: Some(attacker),
        linked: None,
        source: None,
        attack: facts.clone(),
        has_advantage: false,
        has_disadvantage: false,
        damage_dealt: 0,
        slot_level: source.and_then(|source| source.slot_level),
        current_attack_total: None,
        current_ac: None,
        ability: attack_ability,
        skill: None,
        damage_type: None,
        source_tags: profile.tags.clone(),
        source_has_any_component: false,
    };
    let target_context = PredicateContext {
        self_idx: target,
        actor: target,
        target: Some(target),
        attacker: Some(attacker),
        linked: None,
        source: None,
        attack: facts.clone(),
        has_advantage: false,
        has_disadvantage: false,
        damage_dealt: 0,
        slot_level: source.and_then(|source| source.slot_level),
        current_attack_total: None,
        current_ac: None,
        ability: attack_ability,
        skill: None,
        damage_type: None,
        source_tags: profile.tags.clone(),
        source_has_any_component: false,
    };
    let mut has_advantage = false;
    let mut has_disadvantage = heavy_encumbrance(state, attacker, attack_ability);
    let mut auto_crit = false;
    if !fast_path {
        for collected in collect_modifiers(
            state,
            attacker,
            ModifierApplies::AttackRoll,
            &attacker_context,
            source,
        ) {
            if visibility_condition_ignored(state, attacker, target, &collected) {
                continue;
            }
            match collected.modifier.effect {
                ModifierEffect::Advantage => has_advantage = true,
                ModifierEffect::Disadvantage => has_disadvantage = true,
                _ => {}
            }
        }
        for collected in collect_modifiers(
            state,
            target,
            ModifierApplies::IncomingAttack,
            &target_context,
            None,
        ) {
            if visibility_condition_ignored(state, target, attacker, &collected) {
                continue;
            }
            match collected.modifier.effect {
                ModifierEffect::Advantage => has_advantage = true,
                ModifierEffect::Disadvantage => has_disadvantage = true,
                ModifierEffect::AutoCrit => auto_crit = true,
                _ => {}
            }
        }
    }
    let (ac, ac_ok) = effective_ac(state, target, Some(attacker), &facts)
        .map(|(ac, _)| (ac, true))
        .unwrap_or((state.combatants[target].creature.ac(), false));
    let mut in_range = ac_ok;
    if let Some(space) = state.space() {
        let attacker_position = state.combatants[attacker].position_ref();
        let target_position = state.combatants[target].position_ref();
        let (attacker_position, target_position) =
            (attacker_position.as_ref(), target_position.as_ref());
        let distance = space.distance(attacker_position, target_position);
        if let Some(distance) = distance {
            let mut kind = profile.kind;
            if kind == AttackKind::MeleeOrRanged {
                kind = if space.can_reach(attacker_position, target_position, profile.reach) {
                    AttackKind::Melee
                } else {
                    AttackKind::Ranged
                };
            }
            in_range = match kind {
                AttackKind::Melee => {
                    space.can_reach(attacker_position, target_position, profile.reach)
                }
                AttackKind::Ranged | AttackKind::MeleeOrRanged => {
                    profile.range.is_some_and(|[_, long]| distance <= long)
                }
            };
            if kind != AttackKind::Melee
                && profile.range.is_some_and(|[normal, _]| distance > normal)
            {
                has_disadvantage = true;
            }
            if kind != AttackKind::Melee && hostile_within_5(state, attacker) {
                has_disadvantage = true;
            }
            if visibility_penalty(state, attacker, target) {
                has_disadvantage = true;
            }
            if visibility_penalty(state, target, attacker) {
                has_advantage = true;
            }
        } else {
            in_range = false;
        }
    }
    let is_melee_forecast = profile.kind == AttackKind::Melee
        || (profile.kind == AttackKind::MeleeOrRanged && in_range);
    let (flank_bonus, flank_adv) = flanking_forecast(state, attacker, target, is_melee_forecast);
    if flank_adv {
        has_advantage = true;
    }
    let mode = RollMode::from_flags(has_advantage, has_disadvantage);
    let advantage = mode == RollMode::Advantage;
    let disadvantage = mode == RollMode::Disadvantage;
    let crit_chance = if auto_crit {
        1.0
    } else {
        match mode {
            RollMode::Normal => 0.05,
            RollMode::Advantage => 0.0975,
            RollMode::Disadvantage => 0.0025,
        }
    };
    let context = source_context(
        state,
        attacker,
        source,
        Some(profile.attack_modifier(&state.combatants[attacker])),
        source.and_then(|source| source.slot_level),
    );
    let to_hit = evaluate_value(&context, &profile.to_hit)
        .map(|(_, expression)| expression.modifier)
        .unwrap_or(0)
        + flank_bonus;
    AttackForecast {
        to_hit,
        ac,
        advantage,
        disadvantage,
        crit_chance,
        in_range,
    }
}

/// Forecasts a creature attack against one target without consuming or rolling.
pub fn forecast_attack(
    state: &EncounterState,
    attacker: usize,
    target: usize,
    attack: &Attack,
) -> AttackForecast {
    let profile = AttackProfile::from_attack(attack);
    forecast_profile(state, attacker, target, &profile, None)
}

/// Cheap forecast for an attack when neither combatant has modifier sources.
pub fn simple_attack_forecast(
    state: &EncounterState,
    attacker: usize,
    target: usize,
    to_hit: i32,
    kind: AttackKind,
    reach: i32,
    range: Option<[i32; 2]>,
) -> AttackForecast {
    simple_attack_forecast_with_ability(
        state,
        attacker,
        target,
        to_hit,
        kind,
        ability_name_from_attack_kind(kind, &state.combatants[attacker]),
        reach,
        range,
    )
}

pub(crate) fn simple_attack_forecast_with_ability(
    state: &EncounterState,
    attacker: usize,
    target: usize,
    to_hit: i32,
    kind: AttackKind,
    ability: Option<AbilityName>,
    reach: i32,
    range: Option<[i32; 2]>,
) -> AttackForecast {
    let space = state.space();
    let mut ac = state.combatants[target].creature.ac();
    let mut in_range = true;
    let mut total_cover = false;
    let mut has_advantage = false;
    let mut has_disadvantage = heavy_encumbrance(state, attacker, ability);
    let attacker_position = state.combatants[attacker].position_ref();
    let target_position = state.combatants[target].position_ref();
    if let Some(space) = space.as_ref() {
        let attacker_position = attacker_position.as_ref();
        let target_position = target_position.as_ref();
        if attacker != target {
            match cover_bonus(
                space.cover(attacker_position, target_position),
                &state.content.rules,
            ) {
                Some(bonus) => ac += bonus,
                None => total_cover = true,
            }
        }
        if let Some(distance) = space.distance(attacker_position, target_position) {
            let mut effective_kind = kind;
            if effective_kind == AttackKind::MeleeOrRanged {
                effective_kind = if space.can_reach(attacker_position, target_position, reach) {
                    AttackKind::Melee
                } else {
                    AttackKind::Ranged
                };
            }
            in_range = match effective_kind {
                AttackKind::Melee => space.can_reach(attacker_position, target_position, reach),
                AttackKind::Ranged | AttackKind::MeleeOrRanged => {
                    range.is_some_and(|[_, long]| distance <= long)
                }
            };
            if effective_kind != AttackKind::Melee
                && range.is_some_and(|[normal, _]| distance > normal)
            {
                has_disadvantage = true;
            }
            if effective_kind != AttackKind::Melee && hostile_within_5(state, attacker) {
                has_disadvantage = true;
            }
            if visibility_penalty(state, attacker, target) {
                has_disadvantage = true;
            }
            if visibility_penalty(state, target, attacker) {
                has_advantage = true;
            }
        } else {
            in_range = false;
        }
    }
    if total_cover {
        in_range = false;
    }
    let is_melee_forecast =
        kind == AttackKind::Melee || (kind == AttackKind::MeleeOrRanged && in_range);
    let (flank_bonus, flank_adv) = flanking_forecast(state, attacker, target, is_melee_forecast);
    if flank_adv {
        has_advantage = true;
    }
    let mode = RollMode::from_flags(has_advantage, has_disadvantage);
    let advantage = mode == RollMode::Advantage;
    let disadvantage = mode == RollMode::Disadvantage;
    let crit_chance = match mode {
        RollMode::Normal => 0.05,
        RollMode::Advantage => 0.0975,
        RollMode::Disadvantage => 0.0025,
    };
    AttackForecast {
        to_hit: to_hit + flank_bonus,
        ac,
        advantage,
        disadvantage,
        crit_chance,
        in_range,
    }
}

/// Forecasts an ability `attack` effect against one target without rolling.
pub fn forecast_attack_effect(
    state: &EncounterState,
    attacker: usize,
    target: usize,
    effect: &AttackEffect,
    tags: &[String],
    params: &BTreeMap<String, ExprValue>,
    slot_level: Option<i32>,
    range: Option<i32>,
) -> AttackForecast {
    let source = EffectSource {
        id: "forecast".to_string(),
        name: "forecast".to_string(),
        tags: tags.to_vec(),
        slot_level,
        amount: None,
        empowered_rerolls: None,
        concentration: false,
        params: params
            .iter()
            .map(|(key, value)| (key.clone(), value.as_text()))
            .collect(),
        duration: None,
        range,
        modifiers: Vec::new(),
        record_save_immunity: false,
        condition_source: None,
    };
    let profile = AttackProfile::from_effect(effect, &source, range);
    forecast_profile(state, attacker, target, &profile, Some(&source))
}

/// Evaluates an expression for one actor, returning the parsed dice.
pub fn evaluate_for_actor(
    state: &EncounterState,
    actor: usize,
    value: &ExprValue,
    params: &BTreeMap<String, ExprValue>,
    attack_mod: Option<i32>,
    slot_level: Option<i32>,
) -> Result<DiceExpr> {
    let mut context = score_context(&state.combatants[actor]);
    if !params.is_empty() {
        context = context.with_params(
            params
                .iter()
                .map(|(key, value)| (key.clone(), value.as_text()))
                .collect(),
        );
    }
    if let Some(slot_level) = slot_level {
        context = context.with_slot_level(slot_level);
    }
    if let Some(attack_mod) = attack_mod {
        context = context.with_attack_mod(attack_mod);
    }
    Ok(evaluate_value(&context, value)?.1)
}

/// Evaluates an expression to its average value for one actor.
pub fn average_expression(
    state: &EncounterState,
    actor: usize,
    value: &ExprValue,
    params: &BTreeMap<String, ExprValue>,
    attack_mod: Option<i32>,
    slot_level: Option<i32>,
) -> Result<f64> {
    Ok(evaluate_for_actor(state, actor, value, params, attack_mod, slot_level)?.average())
}

/// Chance that a target fails a saving throw, including condition modifiers
/// and (for Dex saves) cover.
pub fn save_fail_chance(
    state: &EncounterState,
    target: usize,
    ability: AbilityName,
    dc: i32,
    ignore_cover: bool,
    attacker: Option<usize>,
) -> f64 {
    let combatant = &state.combatants[target];
    let mut has_advantage = false;
    let mut has_disadvantage = heavy_encumbrance(state, target, Some(ability));
    let mut auto_fail = false;
    let mut bonus = 0.0;
    if has_modifier_sources(state, target) {
        let context = PredicateContext {
            self_idx: target,
            actor: target,
            target: Some(target),
            attacker,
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
            source_tags: Vec::new(),
            source_has_any_component: false,
        };
        for collected in collect_modifiers(state, target, ModifierApplies::Save, &context, None) {
            match collected.modifier.effect {
                ModifierEffect::Advantage => has_advantage = true,
                ModifierEffect::Disadvantage => has_disadvantage = true,
                ModifierEffect::AutoFail => auto_fail = true,
                ModifierEffect::Bonus | ModifierEffect::Penalty => {
                    if let Some(value) = &collected.modifier.value {
                        let expr_owner = collected.expr_owner.unwrap_or(target);
                        if let Ok(mut average) = average_expression(
                            state,
                            expr_owner,
                            value,
                            &BTreeMap::new(),
                            None,
                            None,
                        ) {
                            if let Some(min_val) = collected.modifier.min_value {
                                average = average.max(f64::from(min_val));
                            }
                            if collected.modifier.effect == ModifierEffect::Penalty {
                                bonus -= average;
                            } else {
                                bonus += average;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if auto_fail {
        return 1.0;
    }
    bonus += f64::from(exhaustion_d20_penalty(state, target));
    if ability == AbilityName::Dex && !ignore_cover {
        if let Some(attacker) = attacker {
            if attacker != target {
                if let Some(cover_bonus) =
                    cover_bonus(cover_between(state, attacker, target), &state.content.rules)
                {
                    bonus += f64::from(cover_bonus);
                }
            }
        }
    }
    let need = f64::from(dc) - f64::from(combatant.save_bonus(ability)) - bonus;
    let mode = RollMode::from_flags(has_advantage, has_disadvantage);
    let success = d20_at_least(need, mode);
    1.0 - success
}

pub(super) fn d20_at_least(need: f64, mode: RollMode) -> f64 {
    let single = ((21.0 - need).clamp(0.0, 20.0)) / 20.0;
    match mode {
        RollMode::Normal => single,
        RollMode::Advantage => 1.0 - (1.0 - single) * (1.0 - single),
        RollMode::Disadvantage => single * single,
    }
}

/// Damage multiplier from resistances, immunities and damage-taken modifiers.
pub fn damage_multiplier(
    state: &EncounterState,
    target: usize,
    source: Option<usize>,
    damage_type: &str,
    source_tags: &[String],
) -> f64 {
    let combatant = &state.combatants[target];
    let static_immune = combatant
        .creature
        .immunities
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|entry| entry.eq_ignore_ascii_case(damage_type));
    if static_immune {
        return 0.0;
    }
    let has_static_lists = combatant
        .creature
        .resistances
        .as_deref()
        .is_some_and(|list| !list.is_empty())
        || combatant
            .creature
            .vulnerabilities
            .as_deref()
            .is_some_and(|list| !list.is_empty());
    if !has_static_lists && !has_modifier_sources(state, target) {
        return 1.0;
    }
    let mut multiplier = 1.0f64;
    if combatant
        .creature
        .resistances
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|entry| entry.eq_ignore_ascii_case(damage_type))
    {
        multiplier *= 0.5;
    }
    if combatant
        .creature
        .vulnerabilities
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .any(|entry| entry.eq_ignore_ascii_case(damage_type))
    {
        multiplier *= 2.0;
    }
    let context = PredicateContext {
        self_idx: target,
        actor: target,
        target: Some(target),
        attacker: source,
        linked: None,
        source: None,
        attack: AttackFacts::default(),
        has_advantage: false,
        has_disadvantage: false,
        damage_dealt: 0,
        slot_level: None,
        current_attack_total: None,
        current_ac: None,
        ability: None,
        skill: None,
        damage_type: Some(damage_type.to_string()),
        source_tags: source_tags.to_vec(),
        source_has_any_component: false,
    };
    for collected in collect_modifiers(state, target, ModifierApplies::DamageTaken, &context, None)
    {
        match collected.modifier.effect {
            ModifierEffect::Immunity => return 0.0,
            ModifierEffect::Resistance => multiplier *= 0.5,
            ModifierEffect::Vulnerability => multiplier *= 2.0,
            _ => {}
        }
    }
    multiplier
}

/// Whether a combatant currently has a generic engine condition flag.
pub fn has_condition_flag(state: &EncounterState, index: usize, flag: ConditionFlag) -> bool {
    has_flag(state, index, flag)
}

/// Resolves an already-resolved ability directly, mainly for AI turns.
#[allow(clippy::too_many_arguments)]
pub fn use_planned_ability(
    state: &mut EncounterState,
    actor: usize,
    resolved: &ResolvedAbility,
    targets: &[usize],
    zone_center: Option<&Position>,
    option: Option<usize>,
    slot_level: Option<i32>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    use_planned_ability_with_sustain(
        state,
        actor,
        resolved,
        targets,
        zone_center,
        option,
        slot_level,
        false,
        rng,
        log,
    )
}

/// Resolves an already-resolved ability directly, optionally reactivating an
/// active concentration `sustained_action` without spending a spell slot.
#[allow(clippy::too_many_arguments)]
pub(crate) fn use_planned_ability_with_sustain(
    state: &mut EncounterState,
    actor: usize,
    resolved: &ResolvedAbility,
    targets: &[usize],
    zone_center: Option<&Position>,
    option: Option<usize>,
    slot_level: Option<i32>,
    sustain: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let source = EffectSource::from_ability(&resolved.ability, &resolved.params);
    let options = AttackOptions::default();
    // The AI passes a position, not a creature identity; treat it as a cell
    // centre so a flyer cannot lift a ground-targeted area.
    let center = zone_center.map(|position| AreaCenter {
        position: position.clone(),
        creature: None,
    });
    use_resolved_ability(
        state,
        actor,
        resolved,
        &source,
        targets,
        center.as_ref(),
        &options,
        option,
        &CastParams {
            slot_level: if sustain { None } else { slot_level },
            sustain,
            ..CastParams::default()
        },
        AbilitySettlement {
            action_spent: false,
            ..AbilitySettlement::default()
        },
        rng,
        log,
    )?;
    log_outcome(state, log);
    Ok(())
}

pub(super) fn ac_text(total: i32, terms: &[(i32, String)]) -> String {
    let bonus: i32 = terms.iter().map(|(value, _)| *value).sum();
    let base = total - bonus;
    let mut text = format!("AC {base}");
    for (value, label) in terms {
        if label.ends_with("cover") {
            text.push_str(&format!("{}({label})", signed(*value)));
        } else {
            text.push_str(&format!("{}[{label}]", signed(*value)));
        }
    }
    if !terms.is_empty() {
        text.push_str(&format!("={total}"));
    }
    text
}

/// Resolves `<attacker> <target> <attack-or-ability>`.
pub fn attack(
    state: &mut EncounterState,
    attacker: &str,
    target: &str,
    attack_name: &str,
    options: &AttackOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let attacker_index = state
        .find_index(attacker)
        .map_err(|error| anyhow!(error.to_string()))?;
    let target_index = state
        .find_index(target)
        .map_err(|error| anyhow!(error.to_string()))?;
    attack_at(
        state,
        attacker_index,
        target_index,
        attack_name,
        options,
        rng,
        log,
    )
}

/// [`attack`] for callers that already resolved combatant indices. The AI uses
/// this to skip name formatting and lookup on every action.
pub fn attack_at(
    state: &mut EncounterState,
    attacker_index: usize,
    target_index: usize,
    attack_name: &str,
    options: &AttackOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    attack_at_with_limit(
        state,
        attacker_index,
        target_index,
        attack_name,
        options,
        None,
        rng,
        log,
    )
}

/// One attack from the Attack action. It consumes exactly one slot and leaves
/// the remaining slots open for a later `attack`, `grapple` or `shove`.
pub fn attack_one(
    state: &mut EncounterState,
    attacker_name: &str,
    target_name: &str,
    attack_name: &str,
    options: &AttackOptions,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let attacker_index = state
        .find_index(attacker_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    let target_index = state
        .find_index(target_name)
        .map_err(|error| anyhow!(error.to_string()))?;
    attack_at_with_limit(
        state,
        attacker_index,
        target_index,
        attack_name,
        options,
        Some(1),
        rng,
        log,
    )
}

pub(super) fn attack_at_with_limit(
    state: &mut EncounterState,
    attacker_index: usize,
    target_index: usize,
    attack_name: &str,
    options: &AttackOptions,
    max_attacks: Option<u32>,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    ensure_can_act(state, attacker_index)?;
    ensure_targetable(state, target_index)?;
    ensure_can_target_other(state, attacker_index, target_index)?;
    ensure_not_charmed_target(state, attacker_index, target_index, true)?;
    if attacker_index == target_index {
        bail!("a creature cannot attack itself");
    }
    if !hostile_to(state, attacker_index, target_index) {
        bail!(
            "`{}` is not hostile to `{}`",
            state.combatants[target_index].name,
            state.combatants[attacker_index].name
        );
    }
    if options.use_bi {
        ensure_bonus_die_available(state, attacker_index)?;
    }
    if options.use_inspiration {
        ensure_inspiration_available(state, attacker_index)?;
    }
    if options.multi {
        if max_attacks.is_some() {
            bail!("a single attack cannot be combined with multiattack");
        }
        let entries = state.combatants[attacker_index]
            .creature
            .multiattack
            .clone()
            .ok_or_else(|| {
                anyhow!(
                    "`{}` has no multiattack",
                    state.combatants[attacker_index].name
                )
            })?;
        spend_action(state, attacker_index, Activation::Action, log)?;
        log.log(format_args!(
            "{} uses multiattack",
            state.combatants[attacker_index].name
        ));
        for entry in entries {
            if state.combatants[target_index].is_dead() {
                log.log(format_args!(
                    "{} is already down; remaining multiattack attacks are skipped",
                    state.combatants[target_index].name
                ));
                break;
            }
            resolve_named_entry(
                state,
                attacker_index,
                target_index,
                &entry,
                options,
                true,
                rng,
                log,
            )?;
        }
        log_outcome(state, log);
        return Ok(());
    }

    let profile = state.combatants[attacker_index]
        .find_attack(attack_name)
        .ok()
        .map(AttackProfile::from_attack);
    if let Some(profile) = profile {
        let remaining = begin_attack_slots(state, attacker_index)?;
        let attacks = max_attacks.map_or(remaining, |limit| remaining.min(limit));
        consume_attack_slots(state, attacker_index, attacks);
        if max_attacks.is_some() && remaining > 1 {
            log.log(format_args!(
                "{} uses one attack; {} Attack action attack(s) remain",
                state.combatants[attacker_index].name,
                remaining - 1
            ));
        }
        let used_in_melee = profile.kind == AttackKind::Melee
            || (profile.kind == AttackKind::MeleeOrRanged
                && ensure_melee_reachable(state, attacker_index, target_index, profile.reach)
                    .is_ok());
        if is_light_melee(&profile) && used_in_melee {
            state.combatants[attacker_index].once_used.insert(
                format!("turn:combat-actions:light-main:{}", profile.id),
                state.round,
            );
        }
        if attacks > 1 {
            log.log(format_args!(
                "{}'s Extra Attack: {attacks} attacks with {}",
                state.combatants[attacker_index].name, profile.name
            ));
        }
        for attack_number in 1..=attacks {
            if state.combatants[target_index].is_dead() {
                log.log(format_args!(
                    "{} is already down; remaining attacks are skipped",
                    state.combatants[target_index].name
                ));
                break;
            }
            if attacks > 1 {
                log.log(format_args!("attack {attack_number}/{attacks}"));
            }
            let step_options = AttackOptions {
                use_bi: attack_number == 1 && options.use_bi,
                use_inspiration: attack_number == 1 && options.use_inspiration,
                ..*options
            };
            resolve_attack(
                state,
                attacker_index,
                target_index,
                &profile,
                None,
                &step_options,
                rng,
                log,
                true,
                false,
            )?;
        }
    } else {
        if max_attacks.is_some() {
            bail!(
                "a single attack requires a weapon or unarmed attack, not ability `{attack_name}`"
            );
        }
        spend_action(state, attacker_index, Activation::Action, log)?;
        resolve_named_entry(
            state,
            attacker_index,
            target_index,
            attack_name,
            options,
            true,
            rng,
            log,
        )?;
    }
    log_outcome(state, log);
    Ok(())
}

pub(super) fn resolve_named_entry(
    state: &mut EncounterState,
    attacker: usize,
    target: usize,
    name: &str,
    options: &AttackOptions,
    auto: bool,
    rng: &mut dyn DiceRng,
    log: &mut dyn LogSink,
) -> Result<()> {
    let combatant = &state.combatants[attacker];
    if let Ok(attack) = combatant.find_attack(name) {
        let profile = AttackProfile::from_attack(attack);
        return resolve_attack(
            state, attacker, target, &profile, None, options, rng, log, false, false,
        );
    }
    let resolved = combatant
        .find_owned_ability(&state.content, name)
        .with_context(|| format!("`{}` cannot use `{name}`", combatant.name))?;
    let source = EffectSource::from_ability(&resolved.ability, &resolved.params);
    use_resolved_ability(
        state,
        attacker,
        &resolved,
        &source,
        &[target],
        None,
        options,
        None,
        &CastParams::default(),
        AbilitySettlement {
            action_spent: auto,
            ..AbilitySettlement::default()
        },
        rng,
        log,
    )
}

pub(super) fn spend_action(
    state: &mut EncounterState,
    index: usize,
    activation: Activation,
    log: &mut dyn LogSink,
) -> Result<()> {
    spend_action_with_tags(state, index, activation, &[], log)
}

pub(super) fn spend_action_with_tags(
    state: &mut EncounterState,
    index: usize,
    activation: Activation,
    tags: &[String],
    log: &mut dyn LogSink,
) -> Result<()> {
    match activation {
        Activation::Action => {
            if state.combatants[index].action_used {
                if state.combatants[index].extra_actions == 0 {
                    bail!(
                        "`{}` has already used an action this turn",
                        state.combatants[index].name
                    );
                }
                if let Some(blocked) = state.combatants[index]
                    .extra_action_exclude_tags
                    .iter()
                    .find(|excluded| tags.iter().any(|t| t.eq_ignore_ascii_case(excluded)))
                {
                    bail!(
                        "`{}` cannot spend its extra action on a `{blocked}` action",
                        state.combatants[index].name
                    );
                }
                state.combatants[index].extra_actions -= 1;
                if state.combatants[index].extra_actions == 0 {
                    state.combatants[index].extra_action_exclude_tags.clear();
                }
                state.combatants[index]
                    .once_used
                    .retain(|key, _| !key.starts_with(ATTACK_SLOT_PREFIX));
                return Ok(());
            }
            // A whole-action path cannot inherit stale Attack action slots.
            state.combatants[index]
                .once_used
                .retain(|key, _| !key.starts_with(ATTACK_SLOT_PREFIX));
            state.combatants[index].action_used = true;
        }
        Activation::Bonus => {
            if has_flag(state, index, ConditionFlag::NoBonusActions) {
                bail!(
                    "`{}` cannot take bonus actions right now",
                    state.combatants[index].name
                );
            }
            if state.combatants[index].bonus_action_used {
                bail!(
                    "`{}` has already used a bonus action this turn",
                    state.combatants[index].name
                );
            }
            state.combatants[index].bonus_action_used = true;
        }
        Activation::Reaction => {
            spend_reaction(state, index, log)?;
        }
        Activation::Free | Activation::Passive | Activation::Legendary | Activation::Lair => {}
    }
    Ok(())
}

pub(super) fn spend_reaction(
    state: &mut EncounterState,
    index: usize,
    _log: &mut dyn LogSink,
) -> Result<()> {
    if state.combatants[index].reaction_round.is_some() {
        bail!(
            "`{}` has already used their reaction and must wait until the start of their next turn",
            state.combatants[index].name
        );
    }
    if has_flag(state, index, ConditionFlag::NoReactions) {
        bail!("`{}` cannot use reactions", state.combatants[index].name);
    }
    state.combatants[index].reaction_round = Some(state.round);
    Ok(())
}

// ---------------------------------------------------------------------------
// Attack action budget
// ---------------------------------------------------------------------------

pub(super) fn attack_slots_used(state: &EncounterState, index: usize) -> u32 {
    u32::try_from(
        state.combatants[index]
            .once_used
            .iter()
            .filter(|(key, round)| key.starts_with(ATTACK_SLOT_PREFIX) && **round == state.round)
            .count(),
    )
    .unwrap_or(u32::MAX)
}

/// Starts or continues the Attack action and returns how many attacks remain.
///
/// A creature that has not used an action this turn starts the Attack action
/// and gets `1 + extra_attacks` slots. A creature in the middle of that Attack
/// action (marked with `turn:attack-action:slot:*`) gets the remaining slots.
/// If the primary Action is spent but `extra_actions > 0`, consuming one extra
/// action starts a fresh Attack action.
pub(super) fn begin_attack_slots(state: &mut EncounterState, index: usize) -> Result<u32> {
    let total = 1u32.saturating_add(extra_attack_count(state, index));
    let used = attack_slots_used(state, index);
    let name = state.combatants[index].name.clone();
    if state.combatants[index].action_used {
        if used > 0 && used < total {
            return Ok(total - used);
        }
        if state.combatants[index].extra_actions > 0 {
            state.combatants[index].extra_actions -= 1;
            if state.combatants[index].extra_actions == 0 {
                state.combatants[index].extra_action_exclude_tags.clear();
            }
            state.combatants[index]
                .once_used
                .retain(|key, _| !key.starts_with(ATTACK_SLOT_PREFIX));
            state.combatants[index]
                .once_used
                .insert(turn_key("attack_action_taken"), state.round);
            return Ok(total);
        }
        if used == 0 {
            bail!("`{name}` has already used an action this turn");
        }
        bail!("`{name}` has no Attack action attacks left this turn");
    }
    if used > 0 {
        // A manual action reset opened a new turn without the normal start-of-
        // turn cleanup; discard the stale slots from the previous action.
        state.combatants[index]
            .once_used
            .retain(|key, _| !key.starts_with(ATTACK_SLOT_PREFIX));
    }
    state.combatants[index].action_used = true;
    state.combatants[index]
        .once_used
        .insert(turn_key("attack_action_taken"), state.round);
    Ok(total)
}

pub(super) fn consume_attack_slot(state: &mut EncounterState, index: usize) {
    let used = attack_slots_used(state, index);
    state.combatants[index]
        .once_used
        .insert(format!("{ATTACK_SLOT_PREFIX}{}", used + 1), state.round);
}

pub(super) fn consume_attack_slots(state: &mut EncounterState, index: usize, count: u32) {
    for _ in 0..count {
        consume_attack_slot(state, index);
    }
}
