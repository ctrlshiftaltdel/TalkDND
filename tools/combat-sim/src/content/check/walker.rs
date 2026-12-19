//! Effect, predicate, modifier, and creature AST walker for static validation.

use super::*;

// ---------------------------------------------------------------------------
// Effect / predicate walker
// ---------------------------------------------------------------------------

pub(super) struct Walker<'a> {
    pub(super) registry: &'a ContentRegistry,
    pub(super) report: CheckReport,
    pub(super) source: Option<ContentSource>,
    pub(super) context: String,
    pub(super) resources: Option<BTreeSet<String>>,
    pub(super) use_refs: BTreeSet<String>,
    pub(super) creature_refs: BTreeSet<String>,
    pub(super) scene_triggers: Option<BTreeSet<String>>,
    pub(super) current_ability: Option<&'a Ability>,
    pub(super) in_on_spell_cast_reaction: bool,
    pub(super) in_on_damage_taken: bool,
}

impl<'a> Walker<'a> {
    pub(super) fn new(
        registry: &'a ContentRegistry,
        source: Option<&ContentSource>,
        context: String,
        resources: Option<BTreeSet<String>>,
    ) -> Self {
        Self {
            registry,
            report: CheckReport::default(),
            source: source.cloned(),
            context,
            resources,
            use_refs: registry.abilities.ids().map(str::to_string).collect(),
            creature_refs: BTreeSet::new(),
            scene_triggers: None,
            current_ability: None,
            in_on_spell_cast_reaction: false,
            in_on_damage_taken: false,
        }
    }

    pub(super) fn finish(self) -> CheckReport {
        self.report
    }

    pub(super) fn error(&mut self, message: impl Into<String>) {
        let message = format!("{}: {}", self.context, message.into());
        self.report.error(self.source.as_ref(), message);
    }

    pub(super) fn warning(&mut self, message: impl Into<String>) {
        let message = format!("{}: {}", self.context, message.into());
        self.report.warning(self.source.as_ref(), message);
    }

    pub(super) fn creature(&mut self, creature: &'a Creature) {
        if let Some(attacks) = &creature.attacks {
            for attack in attacks {
                self.attack(attack);
            }
        }
        for entry in creature
            .actions
            .iter()
            .flatten()
            .chain(creature.features.iter().flatten())
        {
            self.ability_entry(entry);
        }
        if let Some(conditions) = &creature.conditions {
            for condition in conditions {
                self.condition_ref(condition);
            }
        }
        if let Some(conditions) = &creature.condition_immunities {
            for condition in conditions {
                self.condition_ref(condition);
            }
        }
        if let Some(multiattack) = &creature.multiattack {
            let mut available: BTreeSet<String> = creature
                .attacks
                .iter()
                .flatten()
                .map(|attack| attack.id.clone())
                .collect();
            for entry in creature
                .actions
                .iter()
                .flatten()
                .chain(creature.features.iter().flatten())
            {
                available.insert(entry.id().to_string());
            }
            for reference in multiattack {
                if !available.contains(reference) {
                    self.error(format!(
                        "multiattack references unknown attack/ability `{reference}`"
                    ));
                }
            }
        }
        if let Some(cr) = &creature.cr {
            if !Creature::is_valid_cr(cr) {
                self.error(format!(
                    "invalid cr `{cr}`; expected \"0\", \"1/8\", \"1/4\", \"1/2\", or an integer \"1\"..=\"30\""
                ));
            }
        }
        if creature.extra_attacks.is_some_and(|extra| extra > 10) {
            self.error("extra_attacks must be at most 10");
        }
        if let Some(spec) = &creature.legendary_resistance {
            if spec.max == 0 && spec.lair_bonus == 0 {
                self.error("legendary_resistance must grant at least 1 use (max or lair_bonus)");
            }
        }
        if let Some(spec) = &creature.legendary_actions {
            if spec.max == 0 {
                self.error("legendary_actions.max must be at least 1");
            }
            if creature.resources.as_ref().is_some_and(|resources| {
                resources.contains_key(crate::state::LEGENDARY_ACTIONS_RESOURCE)
            }) {
                self.error(format!(
                    "creature defines both `legendary_actions` and a manual `{}` resource pool",
                    crate::state::LEGENDARY_ACTIONS_RESOURCE
                ));
            }
        }
        if let Some(ai) = &creature.ai {
            check_ai_assignment(
                &mut self.report,
                self.registry,
                self.source.as_ref(),
                ai,
                &self.context,
            );
        }
    }

    fn attack(&mut self, attack: &Attack) {
        if let Some(to_hit) = &attack.to_hit {
            self.expression(to_hit, "attack to_hit");
        }
        for damage in &attack.damage {
            self.expression(&damage.dice, "attack damage");
        }
        if let Some(mastery) = &attack.mastery {
            if self.registry.masteries.get(mastery).is_none() {
                self.error(format!(
                    "attack `{}` references unknown mastery `{mastery}`",
                    attack.id
                ));
            }
        }
        if let Some(cost) = &attack.cost {
            self.cost(cost, &format!("attack `{}`", attack.id));
        }
        self.effects(&attack.on_hit);
    }

    fn ability_entry(&mut self, entry: &'a AbilityEntry) {
        match entry {
            AbilityEntry::Ref(reference) => {
                let resolved = self.registry.resolve_ability(entry);
                match resolved {
                    Ok(resolved) => {
                        let effective_cost = entry.cost().or(resolved.ability.cost.as_ref());
                        if resolved.ability.activation == Activation::Legendary {
                            self.check_legendary_cost(
                                effective_cost,
                                &format!("ability `{}`", reference.reference),
                            );
                        }
                        if let Some(cost) = effective_cost {
                            self.cost(cost, &format!("ability `{}`", reference.reference));
                        }
                        for (index, trigger) in resolved.ability.triggers.iter().enumerate() {
                            if let Some(cost) = &trigger.cost {
                                self.cost(
                                    cost,
                                    &format!(
                                        "ability `{}` trigger #{}",
                                        reference.reference,
                                        index + 1
                                    ),
                                );
                            }
                        }
                    }
                    Err(error) => self.error(error.to_string()),
                }
            }
            AbilityEntry::Inline(ability) => self.ability(ability),
        }
    }

    pub(super) fn ability(&mut self, ability: &'a Ability) {
        if ability.activation == Activation::Legendary {
            self.check_legendary_cost(ability.cost.as_ref(), &format!("ability `{}`", ability.id));
        }
        if let Some(cost) = &ability.cost {
            self.cost(cost, &format!("ability `{}`", ability.id));
        }
        if let Some(extra) = ability.extra_attacks {
            if extra > 10 {
                self.error(format!(
                    "ability `{}` extra_attacks must be at most 10",
                    ability.id
                ));
            }
            if ability.activation != Activation::Passive {
                self.warning(format!(
                    "ability `{}` grants extra attacks but is not passive",
                    ability.id
                ));
            }
        }
        self.spell_meta(ability);
        if let Err(error) = ability.split_damage() {
            self.error(error);
        }
        if let Err(error) = ability.split_attack() {
            self.error(error);
        }
        if let Some(target) = &ability.target {
            if let Some(leap_range) = target.secondary_range_ft {
                if leap_range <= 0 {
                    self.error(format!(
                        "ability `{}` target.secondary_range_ft must be positive (got {leap_range})",
                        ability.id
                    ));
                }
                if target.target_type != TargetType::Creature {
                    self.error(format!(
                        "ability `{}` target.secondary_range_ft requires target.type = creature",
                        ability.id
                    ));
                }
                if target.count.unwrap_or(1) < 2 {
                    self.error(format!(
                        "ability `{}` target.secondary_range_ft requires target.count >= 2",
                        ability.id
                    ));
                }
            }
            if let Some(spread) = target.max_target_spread_ft {
                if spread <= 0 {
                    self.error(format!(
                        "ability `{}` target.max_target_spread_ft must be positive (got {spread})",
                        ability.id
                    ));
                }
                if target.target_type != TargetType::Creature {
                    self.error(format!(
                        "ability `{}` target.max_target_spread_ft requires target.type = creature",
                        ability.id
                    ));
                }
                let can_multi_target = target.count.unwrap_or(1) >= 2
                    || ability
                        .spell
                        .as_ref()
                        .and_then(|spell| spell.upcast.as_ref())
                        .and_then(|upcast| upcast.extra_targets_per_level)
                        .is_some();
                if !can_multi_target {
                    self.error(format!(
                        "ability `{}` target.max_target_spread_ft requires target.count >= 2 or spell.upcast.extra_targets_per_level",
                        ability.id
                    ));
                }
            }
            if target.unique_targets && target.target_type != TargetType::Creature {
                self.error(format!(
                    "ability `{}` target.unique_targets requires target.type = creature",
                    ability.id
                ));
            }
        }
        if let Some(min_slot) = ability.no_concentration_at_slot {
            if !ability.concentration {
                self.error(format!(
                    "ability `{}` `no_concentration_at_slot` requires `concentration: true`",
                    ability.id
                ));
            }
            let base_level = ability
                .spell
                .as_ref()
                .map(|s| s.level)
                .or_else(|| ability.slot_level.and_then(|l| u8::try_from(l).ok()))
                .unwrap_or(0);
            if min_slot <= base_level || min_slot > 9 {
                self.error(format!(
                    "ability `{}` `no_concentration_at_slot` ({min_slot}) must be greater than base spell level ({base_level}) and at most 9",
                    ability.id
                ));
            }
        }
        if let Some(sustained) = &ability.sustained_action {
            if !ability.concentration {
                self.error(format!(
                    "ability `{}` sustained_action requires `concentration: true`",
                    ability.id
                ));
            }
            if !matches!(sustained.activation, Activation::Action | Activation::Bonus) {
                self.error(format!(
                    "ability `{}` sustained_action.activation must be `action` or `bonus`",
                    ability.id
                ));
            }
            if sustained.immune_on_save_success
                && !ability
                    .effects
                    .iter()
                    .any(|effect| matches!(effect, Effect::Save(_)))
            {
                self.error(format!(
                    "ability `{}` sustained_action.immune_on_save_success requires a Save effect",
                    ability.id
                ));
            }
        }
        if let Some(aura) = &ability.aura {
            if ability.activation != Activation::Passive {
                self.error(format!(
                    "ability `{}` `aura` requires `activation: passive`",
                    ability.id
                ));
            }
            if aura.radius_ft <= 0 {
                self.error(format!(
                    "ability `{}` `aura.radius_ft` must be positive (got {})",
                    ability.id, aura.radius_ft
                ));
            }
            if aura.modifiers.is_empty() && aura.condition_immunities.is_empty() {
                self.error(format!(
                    "ability `{}` `aura` must declare at least one modifier or condition immunity",
                    ability.id
                ));
            }
            self.modifiers(&aura.modifiers);
            for condition in &aura.condition_immunities {
                self.condition_ref(condition);
            }
        }
        if let Some(scale) = &ability.slot_scale {
            match scale.per_level_dice.parse::<crate::dice::DiceExpr>() {
                Ok(parsed) if parsed.terms.iter().any(|term| term.0 > 0) => {}
                Ok(_) => self.error(format!(
                    "ability `{}` `slot_scale.per_level_dice` `{}` must contain at least one die",
                    ability.id, scale.per_level_dice
                )),
                Err(error) => self.error(format!(
                    "ability `{}` `slot_scale.per_level_dice` `{}` is invalid: {error}",
                    ability.id, scale.per_level_dice
                )),
            }
            if let Some(max_slot) = scale.max_slot_level {
                if max_slot == 0 || max_slot > 9 {
                    self.error(format!(
                        "ability `{}` `slot_scale.max_slot_level` must be in 1..=9 (got {max_slot})",
                        ability.id
                    ));
                }
            }
        }
        if let Some(spec) = &ability.drop_to_zero_save {
            if ability.activation != Activation::Passive {
                self.error(format!(
                    "ability `{}` `drop_to_zero_save` requires `activation: passive`",
                    ability.id
                ));
            }
            if spec.dc_base <= 0 {
                self.error(format!(
                    "ability `{}` `drop_to_zero_save.dc_base` must be positive (got {})",
                    ability.id, spec.dc_base
                ));
            }
            if spec
                .exclude_damage_types
                .iter()
                .any(|dt| dt.trim().is_empty())
            {
                self.error(format!(
                    "ability `{}` `drop_to_zero_save.exclude_damage_types` must not contain empty entries",
                    ability.id
                ));
            }
        }
        let prev_ability = self.current_ability.replace(ability);
        self.effects(&ability.effects);
        if let Some(zone) = &ability.zone {
            self.zone_spec(ability, zone);
        }
        for (index, trigger) in ability.triggers.iter().enumerate() {
            self.trigger(trigger, &format!("trigger #{}", index + 1));
        }
        self.modifiers(&ability.modifiers);
        self.current_ability = prev_ability;
    }

    fn zone_spec(&mut self, ability: &'a Ability, zone: &'a ZoneSpec) {
        let id = &ability.id;
        let shape = zone.area.shape;
        if let Some(shape) = shape {
            let profile = self
                .registry
                .rules
                .spatial_profile
                .unwrap_or_else(|| SpatialProfile::for_ruleset(Some(&self.registry.ruleset)));
            if !profile.aoe_shapes.supports(shape) {
                self.error(format!(
                    "ability `{id}` zone shape `{shape:?}` is not supported by ruleset `{}`",
                    self.registry.ruleset
                ));
            }
        }
        if matches!(shape, Some(AreaShape::Emanation)) && !zone.follow_caster {
            self.error(format!(
                "ability `{id}` zone with `emanation` shape must set `follow_caster: true`"
            ));
        }
        if zone.follow_caster
            && matches!(
                shape,
                Some(AreaShape::Cone | AreaShape::Cube | AreaShape::Line)
            )
        {
            self.error(format!(
                "ability `{id}` zone `follow_caster: true` cannot be combined with the cone, cube, or line shapes: a caster origin stores no facing direction"
            ));
        }
        if matches!(shape, Some(AreaShape::Line)) {
            match zone.height_ft {
                Some(height) if height > 0 => {}
                Some(height) => self.error(format!(
                    "ability `{id}` zone `line` height_ft must be positive (got {height})"
                )),
                None => self.error(format!(
                    "ability `{id}` zone with `line` shape requires a positive `height_ft`"
                )),
            }
        } else if zone.height_ft.is_some() {
            self.error(format!(
                "ability `{id}` zone `height_ft` is only valid on `line` shapes"
            ));
        }
        if zone.ring && !matches!(shape, Some(AreaShape::Line)) {
            self.error(format!(
                "ability `{id}` zone `ring: true` is only valid on `line` shapes"
            ));
        }
        if let Some(diameter) = zone.ring_diameter_ft {
            if !matches!(shape, Some(AreaShape::Line)) {
                self.error(format!(
                    "ability `{id}` zone `ring_diameter_ft` is only valid on `line` shapes"
                ));
            }
            if diameter <= 0 || diameter % 5 != 0 {
                self.error(format!(
                    "ability `{id}` zone `ring_diameter_ft` must be a positive multiple of 5 (got {diameter})"
                ));
            }
        }
        if zone.side.is_some() && !matches!(shape, Some(AreaShape::Line)) {
            self.error(format!(
                "ability `{id}` zone `side` is only valid on `line` shapes"
            ));
        }
        if let Some(side_trigger) = &zone.triggers.on_turn_end_side {
            if !matches!(shape, Some(AreaShape::Line)) {
                self.error(format!(
                    "ability `{id}` zone `on_turn_end_side` is only valid on `line` shapes"
                ));
            }
            if side_trigger.within_ft <= 0 || side_trigger.within_ft % 5 != 0 {
                self.error(format!(
                    "ability `{id}` zone `on_turn_end_side.within_ft` must be a positive multiple of 5 (got {})",
                    side_trigger.within_ft
                ));
            }
            self.effects(&side_trigger.effects);
        }
        if let Some(on_move) = &zone.triggers.on_move {
            if on_move.per_feet <= 0 {
                self.error(format!(
                    "ability `{id}` zone `on_move.per_feet` must be positive (got {})",
                    on_move.per_feet
                ));
            }
            self.effects(&on_move.effects);
        }
        if let Some(movement) = &zone.movement {
            if movement.max_ft <= 0 {
                self.error(format!(
                    "ability `{id}` zone `move.max_ft` must be positive (got {})",
                    movement.max_ft
                ));
            }
        }
        // DEC-B2-22: sweeping the origin onto a creature is meaningless unless
        // there is an entry trigger to settle.
        if zone.enter_on_moved_into && zone.triggers.on_enter.is_empty() {
            self.error(format!(
                "ability `{id}` zone sets `enter_on_moved_into: true` but `triggers.on_enter` is empty"
            ));
        }
        // DEC-B2-16: exactly one of `skill` / `ability`, a known condition, and
        // only the two activations that spend a real action economy slot.
        if let Some(escape) = &zone.escape {
            match (&escape.skill, &escape.ability) {
                (Some(_), Some(_)) => self.error(format!(
                    "ability `{id}` zone `escape` must set exactly one of `skill` or `ability`, not both"
                )),
                (None, None) => self.error(format!(
                    "ability `{id}` zone `escape` must set exactly one of `skill` or `ability`"
                )),
                _ => {}
            }
            if let Some(alt) = escape.alt_ability {
                match escape.ability {
                    None => self.error(format!(
                        "ability `{id}` zone `escape.alt_ability` requires `escape.ability`"
                    )),
                    Some(primary) if primary == alt => self.error(format!(
                        "ability `{id}` zone `escape.alt_ability` must differ from `escape.ability`"
                    )),
                    _ => {}
                }
            }
            self.condition_ref(&escape.condition);
            if !matches!(escape.activation, Activation::Action | Activation::Bonus) {
                self.error(format!(
                    "ability `{id}` zone `escape.activation` must be `action` or `bonus`"
                ));
            }
        }
        if let Some(ft) = zone.auto_move_away_ft {
            if ft <= 0 || ft % 5 != 0 {
                self.error(format!(
                    "ability `{id}` zone `auto_move_away_ft` must be a positive multiple of 5"
                ));
            }
            if zone.follow_caster {
                self.error(format!(
                    "ability `{id}` zone `auto_move_away_ft` cannot be combined with `follow_caster: true`"
                ));
            }
        }
        if let Some(pool) = zone.damage_pool {
            if pool <= 0 {
                self.error(format!(
                    "ability `{id}` zone `damage_pool` must be positive"
                ));
            }
        }
        for tag in &zone.tags {
            // DEC-B2-12: light and heavy obscurement are settled by
            // `engine::senses`; `Opaque` needs wall/line-of-sight geometry and
            // stays rejected until that decision is made.
            if matches!(tag, ZoneTag::Opaque) {
                self.error(format!(
                    "ability `{id}` zone tag `opaque` requires wall line-of-sight geometry and is not supported yet"
                ));
            }
        }
        self.effects(&zone.triggers.on_appear);
        self.effects(&zone.triggers.on_enter);
        // DEC-B2-15: `on_leave` runs from `break_concentration`, which has no
        // rng, so only effects that cannot roll dice are allowed.
        for effect in &zone.triggers.on_leave {
            match effect {
                Effect::RemoveCondition(_) | Effect::Note(_) => self.effect(effect),
                _ => self.error(format!(
                    "ability `{id}` zone `on_leave` only accepts effects that cannot roll dice (`remove_condition`, `note`)"
                )),
            }
        }
        self.effects(&zone.triggers.on_turn_start);
        self.effects(&zone.triggers.on_turn_end);
        self.effects(&zone.triggers.on_end);
        if let Some(max_level) = zone.blocks_spells_up_to_level {
            if max_level == 0 || max_level > 9 {
                self.error(format!(
                    "ability `{id}` zone `blocks_spells_up_to_level` must be in 1..=9 (got {max_level})"
                ));
            }
        }
        if let Some(charge_dice) = &zone.charge_dice_per_turn {
            match charge_dice.parse::<crate::dice::DiceExpr>() {
                Ok(parsed) if parsed.terms.iter().any(|term| term.0 > 0) => {}
                Ok(_) => self.error(format!(
                    "ability `{id}` zone `charge_dice_per_turn` `{charge_dice}` must contain at least one die"
                )),
                Err(error) => self.error(format!(
                    "ability `{id}` zone `charge_dice_per_turn` `{charge_dice}` is invalid: {error}"
                )),
            }
            if !has_main_dice_effect(&zone.triggers.on_end) {
                self.error(format!(
                    "ability `{id}` zone `charge_dice_per_turn` requires a scalable main dice effect in `triggers.on_end`"
                ));
            }
        }
    }

    pub(super) fn condition(&mut self, condition: &ConditionDef) {
        self.modifiers(&condition.modifiers);
        for (index, trigger) in condition.triggers.iter().enumerate() {
            self.trigger(trigger, &format!("trigger #{}", index + 1));
        }
        self.duration(condition.duration_default.as_ref());
        if let Some(speed) = condition.movement.fly_speed_ft {
            if speed == 0 {
                self.error("`fly_speed_ft` must be greater than 0");
            }
        }
        if let Some(dist) = condition.defense.max_source_distance_ft {
            if dist <= 0 {
                self.error(format!(
                    "`max_source_distance_ft` must be positive (got {dist})"
                ));
            }
        }
        if let Some(enchant) = &condition.weapon_enchant {
            if let Some(die) = &enchant.damage_die {
                if let Err(error) = die.parse::<crate::dice::DiceExpr>() {
                    self.error(format!(
                        "`weapon_enchant.damage_die` `{die}` is invalid: {error}"
                    ));
                }
            }
            for (&tier, die) in &enchant.dice_by_character_level {
                if tier == 0 {
                    self.error("`weapon_enchant.dice_by_character_level` key 0 is invalid; keys must be character levels of at least 1");
                }
                if let Err(error) = die.parse::<crate::dice::DiceExpr>() {
                    self.error(format!(
                        "`weapon_enchant.dice_by_character_level[{tier}]` `{die}` is invalid: {error}"
                    ));
                }
            }
        }
        if let Some(mirror) = &condition.defense.mirror_duplicates {
            if mirror.count == 0 {
                self.error("`mirror_duplicates.count` must be at least 1");
            }
            match &mirror.mode {
                super::schema::MirrorDuplicatesMode::PreRollD20 { thresholds, .. } => {
                    if thresholds.len() < mirror.count as usize {
                        self.error(
                            "`mirror_duplicates.mode.thresholds` must cover every duplicate count 1..=count",
                        );
                    }
                }
                super::schema::MirrorDuplicatesMode::OnHitD6 { min_die } => {
                    if *min_die == 0 || *min_die > 6 {
                        self.error("`mirror_duplicates.mode.min_die` must be in 1..=6");
                    }
                }
            }
        }
    }

    pub(super) fn mastery(&mut self, mastery: &MasteryDef) {
        for (index, trigger) in mastery.triggers.iter().enumerate() {
            self.trigger(trigger, &format!("trigger #{}", index + 1));
        }
        self.modifiers(&mastery.modifiers);
    }

    pub(super) fn scene_trigger(&mut self, trigger: &SceneTrigger) {
        if let Some(when) = &trigger.when {
            self.predicate(when);
        }
        self.effects(&trigger.effects);
    }

    pub(super) fn interact(&mut self, interact: &super::schema::Interact, object: &str) {
        if let Some(effects) = &interact.effects {
            self.effects(effects);
        }
        if let Some(effects) = &interact.on_success {
            self.effects(effects);
        }
        if let Some(effects) = &interact.on_fail {
            self.effects(effects);
        }
        if let Some(options) = &interact.options {
            for (index, option) in options.iter().enumerate() {
                if option.effects.is_none()
                    && option.on_success.is_none()
                    && option.on_fail.is_none()
                    && option.check.is_none()
                {
                    self.warning(format!(
                        "object `{object}` option #{} `{}` does nothing",
                        index + 1,
                        option.name
                    ));
                }
                if let Some(effects) = &option.effects {
                    self.effects(effects);
                }
                if let Some(effects) = &option.on_success {
                    self.effects(effects);
                }
                if let Some(effects) = &option.on_fail {
                    self.effects(effects);
                }
            }
        }
    }

    fn trigger(&mut self, trigger: &Trigger, label: &str) {
        if let Some(when) = &trigger.when {
            self.predicate(when);
        }
        if let Some(cost) = &trigger.cost {
            self.cost(cost, label);
        }
        let is_reaction = trigger.reaction
            || self
                .current_ability
                .is_some_and(|ability| ability.activation == Activation::Reaction);
        let prev_spell = self.in_on_spell_cast_reaction;
        let prev_dmg = self.in_on_damage_taken;
        self.in_on_spell_cast_reaction =
            trigger.on == super::schema::TriggerWhen::OnSpellCast && is_reaction;
        self.in_on_damage_taken = trigger.on == super::schema::TriggerWhen::OnDamageTaken;
        self.effects(&trigger.effects);
        self.in_on_spell_cast_reaction = prev_spell;
        self.in_on_damage_taken = prev_dmg;
    }

    fn modifiers(&mut self, modifiers: &[Modifier]) {
        for modifier in modifiers {
            if modifier.effect == super::schema::ModifierEffect::Minimum {
                if modifier.applies != super::schema::ModifierApplies::Ac {
                    self.error("modifier effect `minimum` is only supported with `applies: ac`");
                }
                if modifier.value.is_none() {
                    self.error("modifier effect `minimum` requires a numeric `value`");
                }
            }
            if modifier.effect == super::schema::ModifierEffect::IgnoreCover
                && modifier.applies != super::schema::ModifierApplies::AttackRoll
            {
                self.error(
                    "modifier effect `ignore_cover` is only supported with `applies: attack_roll`",
                );
            }
            if let Some(value) = &modifier.value {
                self.expression(value, "modifier value");
            }
            if let Some(when) = &modifier.when {
                self.predicate(when);
            }
        }
    }

    fn duration(&mut self, duration: Option<&Duration>) {
        if let Some(duration) = duration {
            if let Err(error) = duration.validate() {
                self.error(error);
            }
        }
    }

    fn effects(&mut self, effects: &[Effect]) {
        for effect in effects {
            self.effect(effect);
        }
    }

    fn effect(&mut self, effect: &Effect) {
        match effect {
            Effect::Attack(attack) => self.attack_effect(attack),
            Effect::Save(save) => {
                self.expression(&save.dc, "save dc");
                self.effects(&save.on_fail);
                self.effects(&save.on_success);
            }
            Effect::Damage(damage) => {
                self.expression(&damage.dice, "damage dice");
                if let Some(min_hp) = damage.min_hp {
                    if min_hp < 0 {
                        self.error(format!(
                            "`damage.min_hp` must not be negative (got {min_hp})"
                        ));
                    }
                }
            }
            Effect::Heal(heal) => match (&heal.dice, heal.half_damage_dealt) {
                (Some(dice), false) => self.expression(dice, "heal dice"),
                (None, true) => {}
                (Some(_), true) => {
                    self.error("`heal` cannot specify both `dice` and `half_damage_dealt: true`");
                }
                (None, false) => {
                    self.error("`heal` must specify either `dice` or `half_damage_dealt: true`");
                }
            },
            Effect::TempHp(temp_hp) => {
                self.expression(&temp_hp.dice, "temp_hp dice");
            }
            Effect::ApplyCondition(apply) => {
                self.condition_ref(&apply.condition);
                self.duration(apply.duration.as_ref());
                if let Some(save_ends) = &apply.save_ends {
                    self.expression(&save_ends.dc, "save_ends dc");
                }
            }
            Effect::RemoveCondition(remove) => self.condition_ref(&remove.condition),
            Effect::ForcedMove(_) => {}
            Effect::Use(reference) => {
                if !self.use_refs.contains(reference) {
                    self.error(format!(
                        "`use` references unknown ability/attack `{reference}`"
                    ));
                }
            }
            Effect::Activate(activate) => {
                if !self.creature_refs.contains(&activate.creature) {
                    self.warning(format!(
                        "`activate` references `{}`, which is not a known creature id or tag (instance names are allowed)",
                        activate.creature
                    ));
                }
            }
            Effect::Check(check) => {
                self.expression(&check.dc, "check dc");
                self.effects(&check.on_success);
                self.effects(&check.on_fail);
            }
            Effect::BasicAction(_) => {}
            Effect::Choice(options) => {
                for effects in options {
                    self.effects(effects);
                }
            }
            Effect::Note(_) => {}
            Effect::ToggleTrigger(toggle) => {
                if let Some(triggers) = &self.scene_triggers {
                    if !triggers.contains(&toggle.trigger) {
                        self.error(format!(
                            "`toggle_trigger` references unknown scene trigger `{}`",
                            toggle.trigger
                        ));
                    }
                }
            }
            Effect::InterruptSpell(interrupt) => {
                if !self.in_on_spell_cast_reaction {
                    self.error(
                        "`interrupt_spell` is only allowed inside an `on: on_spell_cast` reaction trigger",
                    );
                }
                match self
                    .current_ability
                    .and_then(|ability| ability.spell.as_ref())
                {
                    Some(spell) => {
                        if spell.casting_time.unit != super::schema::CastingUnit::Reaction
                            || spell.level < 3
                        {
                            self.error(
                                "`interrupt_spell` ability must have `spell.casting_time.unit: reaction` and `spell.level >= 3`",
                            );
                        }
                    }
                    None => {
                        self.error("`interrupt_spell` ability must have a `spell` metadata block");
                    }
                }
                if interrupt.check.is_some() && interrupt.save.is_some() {
                    self.error("`interrupt_spell` cannot specify both `check` and `save`");
                }
                if let Some(check) = &interrupt.check {
                    let valid_ability = check.ability.eq_ignore_ascii_case("spellcasting")
                        || matches!(
                            check.ability.to_ascii_lowercase().as_str(),
                            "str" | "dex" | "con" | "int" | "wis" | "cha"
                        );
                    if !valid_ability {
                        self.error(format!(
                            "`interrupt_spell.check.ability` must be `spellcasting` or an ability name; got `{}`",
                            check.ability
                        ));
                    }
                    if check.plus_source_level && check.dc_base.is_none() {
                        self.error(
                            "`interrupt_spell.check.dc_base` is required when `plus_source_level` is true",
                        );
                    }
                }
                if let Some(save) = &interrupt.save {
                    self.expression(&save.dc, "interrupt_spell save dc");
                    let text = save.dc.as_text();
                    if !text.contains("{spell_dc}") && text.trim().parse::<i32>().is_err() {
                        self.error(format!(
                            "`interrupt_spell.save.dc` must reference `{{spell_dc}}` or be a constant; got `{text}`"
                        ));
                    }
                }
                if interrupt.cancel.refund_slot && !interrupt.cancel.clear_turn_marker {
                    self.error(
                        "`interrupt_spell.cancel.refund_slot: true` requires `clear_turn_marker: true`",
                    );
                }
            }
            Effect::DispelMagic(dispel) => {
                match self.current_ability {
                    Some(ability) => {
                        if ability.spell.is_none() {
                            self.error("`dispel_magic` ability must have a `spell` metadata block");
                        }
                        let target_type = ability
                            .target
                            .as_ref()
                            .map(|target| target.target_type)
                            .unwrap_or_default();
                        if target_type != super::schema::TargetType::Creature {
                            self.error(
                                "`dispel_magic` only supports creature targets; objects and ongoing areas are not modeled yet",
                            );
                        }
                    }
                    None => self.error("`dispel_magic` must be an ability effect"),
                }
                if dispel.check.dc_base <= 0 {
                    self.error(format!(
                        "`dispel_magic.check.dc_base` must be a positive number; got {}",
                        dispel.check.dc_base
                    ));
                }
                let valid_ability = dispel.check.ability.eq_ignore_ascii_case("spellcasting")
                    || matches!(
                        dispel.check.ability.to_ascii_lowercase().as_str(),
                        "str" | "dex" | "con" | "int" | "wis" | "cha"
                    );
                if !valid_ability {
                    self.error(format!(
                        "`dispel_magic.check.ability` must be `spellcasting` or an ability name; got `{}`",
                        dispel.check.ability
                    ));
                }
                if !dispel.check.plus_spell_level {
                    self.error(
                        "`dispel_magic.check.plus_spell_level` must be true; without it the DC cannot track the target spell's level",
                    );
                }
                if dispel.auto_max_level == 0 && !dispel.scale_with_slot {
                    self.error(
                        "`dispel_magic` has `auto_max_level: 0` and `scale_with_slot: false`; every spell would require a check",
                    );
                }
            }
            Effect::AdjustExhaustion(adjust) => {
                if adjust.delta == 0 {
                    self.error("`adjust_exhaustion.delta` must be non-zero");
                }
            }
            Effect::If(branch) => {
                self.predicate(&branch.when);
                self.effects(&branch.then);
                self.effects(&branch.otherwise);
            }
            Effect::Kill(_) | Effect::Stabilize(_) => {}
            Effect::Teleport(tp) => {
                if tp.range <= 0 {
                    self.error("`teleport.range` must be greater than 0");
                }
                if let Some(mishap) = &tp.mishap_damage {
                    self.expression(&mishap.dice, "teleport mishap_damage dice");
                }
            }
            Effect::GrantAction(grant) => {
                if grant.count == 0 && grant.count_at_level.is_empty() {
                    self.error("`grant_action.count` must be at least 1");
                }
                for (&level, &count) in &grant.count_at_level {
                    if level == 0 {
                        self.error(
                            "`grant_action.count_at_level` key 0 is invalid; keys must be >= 1",
                        );
                    }
                    if count == 0 {
                        self.error(format!(
                            "`grant_action.count_at_level[{level}]` must be at least 1"
                        ));
                    }
                }
            }
            Effect::ReduceDamage(reduce) => {
                if !self.in_on_damage_taken {
                    self.error(
                        "`reduce_damage` is only allowed inside an `on: on_damage_taken` trigger",
                    );
                }
                match (reduce.half, &reduce.dice) {
                    (true, None) => {}
                    (false, Some(dice)) => self.expression(dice, "reduce_damage dice"),
                    (true, Some(_)) => {
                        self.error("`reduce_damage` cannot specify both `half: true` and `dice`");
                    }
                    (false, None) => {
                        self.error("`reduce_damage` must specify either `half: true` or `dice`");
                    }
                }
            }
            Effect::GrantBonusDie(grant) => {
                if grant.id.trim().is_empty() {
                    self.error("`grant_bonus_die.id` must not be empty");
                }
                match grant.die.parse::<crate::dice::DiceExpr>() {
                    Ok(parsed) if parsed.terms.iter().any(|term| term.0 > 0) => {}
                    Ok(_) => self.error(format!(
                        "`grant_bonus_die.die` `{}` must contain at least one die",
                        grant.die
                    )),
                    Err(error) => self.error(format!(
                        "`grant_bonus_die.die` `{}` is invalid: {error}",
                        grant.die
                    )),
                }
                for (&level, die) in &grant.die_by_level {
                    if level == 0 {
                        self.error(
                            "`grant_bonus_die.die_by_level` key 0 is invalid; keys must be >= 1",
                        );
                    }
                    match die.parse::<crate::dice::DiceExpr>() {
                        Ok(parsed) if parsed.terms.iter().any(|term| term.0 > 0) => {}
                        Ok(_) => self.error(format!(
                            "`grant_bonus_die.die_by_level[{level}]` `{die}` must contain at least one die"
                        )),
                        Err(error) => self.error(format!(
                            "`grant_bonus_die.die_by_level[{level}]` `{die}` is invalid: {error}"
                        )),
                    }
                }
                if grant.duration_minutes == 0 {
                    self.error("`grant_bonus_die.duration_minutes` must be at least 1");
                }
            }
        }
    }

    fn attack_effect(&mut self, attack: &AttackEffect) {
        self.expression(&attack.to_hit, "attack to_hit");
        for damage in &attack.damage {
            self.expression(&damage.dice, "attack damage");
        }
        if let Some(mastery) = &attack.mastery {
            if self.registry.masteries.get(mastery).is_none() {
                self.error(format!(
                    "attack effect references unknown mastery `{mastery}`"
                ));
            }
        }
        self.effects(&attack.on_hit);
        self.effects(&attack.on_miss);
    }

    pub(super) fn predicate(&mut self, predicate: &Predicate) {
        match predicate {
            Predicate::All(children) | Predicate::Any(children) => {
                for child in children {
                    self.predicate(child);
                }
            }
            Predicate::Not(child) => self.predicate(child),
            Predicate::TargetHasCondition(condition) | Predicate::SelfHasCondition(condition) => {
                self.condition_ref(condition)
            }
            Predicate::SourceHasAnyComponent(_) if self.registry.ruleset == "2014" => {
                self.error("`source_has_any_component` is not valid in the 2014 ruleset");
            }
            _ => {}
        }
    }

    fn condition_ref(&mut self, condition: &str) {
        if self.registry.conditions.get(condition).is_none() {
            self.error(format!("unknown condition `{condition}`"));
        }
    }

    fn cost(&mut self, cost: &AbilityCost, label: &str) {
        if let Some(resources) = &self.resources {
            if !resources.contains(&cost.resource) {
                self.error(format!(
                    "{label} costs unknown resource `{}`",
                    cost.resource
                ));
            }
        }
        if let Some(min_amount) = cost.min_amount {
            if !cost.variable {
                self.error(format!(
                    "{label} `cost.min_amount` requires `cost.variable: true`"
                ));
            }
            if min_amount == 0 {
                self.error(format!("{label} `cost.min_amount` must be at least 1"));
            }
        }
    }

    fn check_legendary_cost(&mut self, cost: Option<&AbilityCost>, label: &str) {
        match cost {
            None => self.error(format!(
                "legendary {label} must declare `cost` with resource `{}`",
                crate::state::LEGENDARY_ACTIONS_RESOURCE
            )),
            Some(cost) => {
                if cost.resource != crate::state::LEGENDARY_ACTIONS_RESOURCE {
                    self.error(format!(
                        "legendary {label} must use resource `{}`, found `{}`",
                        crate::state::LEGENDARY_ACTIONS_RESOURCE,
                        cost.resource
                    ));
                }
                if cost.amount == 0 {
                    self.error(format!(
                        "legendary {label} cost amount must be at least 1, found {}",
                        cost.amount
                    ));
                }
            }
        }
    }

    pub(super) fn lair_actions(&mut self, lair: &'a LairActionsSpec) {
        if lair.actions.is_empty() {
            self.warning("lair_actions has no actions");
        }
        for entry in &lair.actions {
            self.ability_entry(entry);
        }
    }

    fn expression(&mut self, value: &ExprValue, label: &str) {
        let text = value.as_text();
        if let Err(error) = expr::validate_template(&text) {
            self.error(format!("{label}: {error}"));
        }
    }
}

pub(super) fn ability_has_main_dice_effect(ability: &Ability) -> bool {
    if has_main_dice_effect(&ability.effects) {
        return true;
    }
    let Some(zone) = &ability.zone else {
        return false;
    };
    has_main_dice_effect(&zone.triggers.on_appear)
        || has_main_dice_effect(&zone.triggers.on_enter)
        || zone
            .triggers
            .on_move
            .as_ref()
            .is_some_and(|on_move| has_main_dice_effect(&on_move.effects))
        || has_main_dice_effect(&zone.triggers.on_turn_start)
        || has_main_dice_effect(&zone.triggers.on_turn_end)
        || has_main_dice_effect(&zone.triggers.on_end)
}

fn has_main_dice_effect(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| match effect {
        Effect::Attack(attack) => !attack.damage.is_empty(),
        Effect::Save(save) => save
            .on_fail
            .iter()
            .any(|nested| matches!(nested, Effect::Damage(_))),
        Effect::Heal(heal) => heal.dice.is_some(),
        Effect::Damage(_) | Effect::TempHp(_) => true,
        Effect::Choice(branches) => branches.iter().any(|branch| has_main_dice_effect(branch)),
        _ => false,
    })
}
