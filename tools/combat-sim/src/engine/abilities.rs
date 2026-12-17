//! Ability, spell, legendary-action, and lair-action execution.
//!
//! Organized into four cohesive submodules:
//! - [`casting`]: spell-turn rules, slot/point costs, manual confirmation, cast planning.
//! - [`targeting`]: area geometry, target side/cover filtering, cast-option validation.
//! - [`resolution`]: core `use_resolved_ability` effect pipeline.
//! - [`entrypoints`]: public `use_ability`, `use_legendary_action`, and `use_lair_action` entrypoints.

use super::*;

mod casting;
mod entrypoints;
mod resolution;
mod targeting;

pub(super) use casting::{
    check_manual_spell_cast, check_slot_spell_turn, check_spell_turn, cost_slot_level,
    ensure_dispel_caster_has_spellcasting, plan_spell_cast, record_spell_turn, replace_main_dice,
    spell_points_cost_for_level,
};
pub use entrypoints::{use_ability, use_lair_action, use_legendary_action};
pub(crate) use entrypoints::{
    use_ability_with_manual_confirmation, use_lair_action_with_manual_confirmation,
    use_legendary_action_with_manual_confirmation,
};
pub(super) use resolution::use_resolved_ability;
pub(crate) use targeting::is_self_source_area;
pub(super) use targeting::{
    ability_ignores_cover, area_shape_label, area_targets, target_matches_side, zone_area_facing,
};
use targeting::{
    effective_attack_count, ensure_area_anchor_direction, extra_targets_for_cast, facing_label,
    resolve_exempt, self_source_area_members, validate_choice_options, validate_wall_cast_options,
};
