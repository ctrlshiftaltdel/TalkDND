//! Spell-metadata validation helpers for [`super::Walker`].

use super::{ability_has_main_dice_effect, is_school_tag, Walker};
use crate::content::schema::{Ability, SpellMeta, TargetType};

impl<'a> Walker<'a> {
    /// Checks the optional `spell` and `spell_catalog` metadata blocks against
    /// the fields they must agree with. Abilities without either block are not
    /// touched beyond one warning for legacy `spell` tags: old content stays
    /// runnable. Both blocks share the same validation rules; when both are
    /// present they must be equal, because only `spell` drives settlement.
    pub(super) fn spell_meta(&mut self, ability: &Ability) {
        match (&ability.spell, &ability.spell_catalog) {
            (None, None) => {
                if ability.tags.iter().any(|tag| tag == "spell") {
                    self.warning(format!(
                        "ability `{}` has a `spell` tag but no `spell` metadata; legacy content keeps working, fill the metadata when the data is next touched",
                        ability.id
                    ));
                }
            }
            (Some(spell), None) => self.spell_meta_block(ability, "spell", spell),
            (None, Some(catalog)) => self.spell_meta_block(ability, "spell_catalog", catalog),
            (Some(spell), Some(catalog)) => {
                if spell == catalog {
                    // Validating the same values twice would duplicate every
                    // issue; `spell` is the block the engine actually reads.
                    self.spell_meta_block(ability, "spell", spell);
                } else {
                    self.error(format!(
                        "ability `{}` has both `spell` and `spell_catalog` metadata and they disagree; remove one block or make them equal",
                        ability.id
                    ));
                    self.spell_meta_block(ability, "spell", spell);
                    self.spell_meta_block(ability, "spell_catalog", catalog);
                }
            }
        }
    }

    fn spell_meta_block(&mut self, ability: &Ability, field: &str, spell: &SpellMeta) {
        let id = &ability.id;
        let level = spell.level as i32;
        if ability.slot_level.unwrap_or(0) != level {
            self.error(format!(
                "ability `{id}` {field} level {level} does not match slot_level {:?}",
                ability.slot_level
            ));
        }
        if level > 0 {
            let expected = format!("spell-slot-{level}");
            match &ability.cost {
                Some(cost) if cost.resource == expected => {}
                Some(cost) => self.error(format!(
                    "ability `{id}` {field} cost resource `{}` does not match `{expected}`; per-caster overrides belong on the character sheet AbilityRef, not here",
                    cost.resource
                )),
                None => self.error(format!(
                    "ability `{id}` is a level {level} spell but has no cost; expected `{expected}`"
                )),
            }
        }
        if let Some(upcast) = &spell.upcast {
            if upcast.dice_unchanged && !upcast.dice_by_level.is_empty() {
                self.error(format!(
                    "ability `{id}` {field} upcast cannot set both dice_unchanged and dice_by_level"
                ));
            }
            if field == "spell"
                && !upcast.dice_by_level.is_empty()
                && !ability_has_main_dice_effect(ability)
            {
                self.error(format!(
                    "ability `{id}` {field} upcast dice_by_level requires a main Attack, Save-Damage, Heal, or TempHp effect"
                ));
            }
            if let Some(per_level) = upcast.extra_targets_per_level {
                if per_level == 0 {
                    self.error(format!(
                        "ability `{id}` {field} upcast extra_targets_per_level must be at least 1"
                    ));
                }
                if field == "spell"
                    && !ability.target.as_ref().is_some_and(|target| {
                        target.target_type == TargetType::Creature && target.count.is_some()
                    })
                {
                    self.error(format!(
                        "ability `{id}` {field} upcast extra_targets_per_level requires target.type = creature with explicit count"
                    ));
                }
            }
            if let Some(extra_radius) = upcast.extra_radius_ft_per_level {
                if extra_radius <= 0 {
                    self.error(format!(
                        "ability `{id}` {field} upcast extra_radius_ft_per_level must be positive (got {extra_radius})"
                    ));
                }
                if field == "spell" && ability.area.is_none() && ability.zone.is_none() {
                    self.error(format!(
                        "ability `{id}` {field} upcast extra_radius_ft_per_level requires `area` or `zone`"
                    ));
                }
            }
            for key in upcast.dice_by_level.keys() {
                if (*key as i32) < level || *key > 9 {
                    self.error(format!(
                        "ability `{id}` {field} upcast dice_by_level key {key} is out of range; keys must be slot levels from {level} to 9"
                    ));
                }
            }
        }
        if let Some(material) = &spell.components.material {
            if (material.cost_gp.is_some() || material.consumed) && material.text.is_empty() {
                self.error(format!(
                    "ability `{id}` has a material component with cost or consumption but no text describing it"
                ));
            }
        }
        if let Some(scaling) = &spell.cantrip_scaling {
            let has_dice = !scaling.dice_by_character_level.is_empty();
            let has_attacks = !scaling.attacks_by_character_level.is_empty();
            let has_range = !scaling.range_by_character_level.is_empty();
            if has_dice && has_attacks {
                self.error(format!(
                    "ability `{id}` cantrip_scaling cannot set both dice_by_character_level and attacks_by_character_level"
                ));
            }
            for (key, range_ft) in &scaling.range_by_character_level {
                if *key == 0 {
                    self.error(format!(
                        "ability `{id}` cantrip_scaling range_by_character_level key 0 is invalid; keys must be character levels of at least 1"
                    ));
                }
                if *range_ft <= 0 {
                    self.error(format!(
                        "ability `{id}` cantrip_scaling range_by_character_level value for level {key} must be positive"
                    ));
                }
            }
            for key in scaling.dice_by_character_level.keys() {
                if *key == 0 {
                    self.error(format!(
                        "ability `{id}` cantrip_scaling dice_by_character_level key 0 is invalid; keys must be character levels of at least 1"
                    ));
                }
            }
            if has_attacks {
                if field == "spell"
                    && !ability
                        .target
                        .as_ref()
                        .is_some_and(|target| target.split_repeated_attack)
                {
                    self.error(format!(
                        "ability `{id}` cantrip_scaling attacks_by_character_level requires target.split_repeated_attack = true"
                    ));
                }
                for (key, count) in &scaling.attacks_by_character_level {
                    if *key == 0 {
                        self.error(format!(
                            "ability `{id}` cantrip_scaling attacks_by_character_level key 0 is invalid; keys must be character levels of at least 1"
                        ));
                    }
                    if *count == 0 {
                        self.error(format!(
                            "ability `{id}` cantrip_scaling attacks_by_character_level value for level {key} must be at least 1"
                        ));
                    }
                }
            }
            let missing: Vec<u8> = if has_attacks {
                [5, 11, 17]
                    .into_iter()
                    .filter(|level| !scaling.attacks_by_character_level.contains_key(level))
                    .collect()
            } else if has_range && !has_dice {
                [5, 11, 17]
                    .into_iter()
                    .filter(|level| !scaling.range_by_character_level.contains_key(level))
                    .collect()
            } else {
                [5, 11, 17]
                    .into_iter()
                    .filter(|level| !scaling.dice_by_character_level.contains_key(level))
                    .collect()
            };
            if !missing.is_empty() {
                let list = missing
                    .iter()
                    .map(u8::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                self.warning(format!(
                    "ability `{id}` cantrip_scaling does not cover character level(s) {list}; missing tiers stay on the lowest tier until filled"
                ));
            }
        }
        if let Some(school) = spell.school {
            if ability
                .tags
                .iter()
                .any(|tag| tag != school.as_tag() && is_school_tag(tag))
            {
                self.warning(format!(
                    "ability `{id}` {field} school `{}` disagrees with its school tag",
                    school.as_tag()
                ));
            }
        }
        let tagged_ritual = ability.tags.iter().any(|tag| tag == "ritual");
        if tagged_ritual != spell.ritual {
            self.warning(format!(
                "ability `{id}` {field} ritual flag ({}) disagrees with its `ritual` tag",
                spell.ritual
            ));
        }
    }
}
