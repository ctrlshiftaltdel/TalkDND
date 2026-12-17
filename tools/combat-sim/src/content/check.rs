//! Static validation for loaded content.
//!
//! The checker deliberately collects every problem instead of stopping at the
//! first one. Errors are broken references and malformed ids; TODO notes are
//! warnings so they stay visible without failing a load.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

mod registry;
mod rules;
mod scenes;
mod spells;
mod walker;

use registry::{
    check_conditions, check_creature_content, check_global_abilities, check_ids_and_todos,
    check_masteries, check_unresolved_creature_content, is_school_tag,
};
use rules::{
    check_combat_actions, check_condition_behaviors, check_condition_implies,
    check_encounter_budget, check_exhaustion, check_ready, check_rules, collect_creature_refs,
    resolve_creatures,
};
use scenes::{
    check_ai_assignment, check_ai_templates, check_encounters, check_obscurement, check_scenes,
};
use walker::{ability_has_main_dice_effect, Walker};

use super::expr;
use super::loader::{ContentRegistry, ContentSource};
use super::schema;
use super::schema::{
    Ability, AbilityCost, AbilityEntry, AbilityName, ActionResolution, Activation, AiAssignment,
    AiParams, Attack, AttackEffect, ConditionDef, Creature, Duration, Effect, ExprValue,
    LairActionsSpec, MasteryDef, Modifier, Predicate, Scene, SceneMode, SceneTrigger, TargetType,
    Trigger, ZoneSpec, ZoneTag,
};
use crate::space::{AreaShape, SpatialProfile};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

/// One validation message tied to the file it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub severity: Severity,
    pub message: String,
    pub source: Option<ContentSource>,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self.severity {
            Severity::Error => "ERROR",
            Severity::Warning => "WARNING",
        };
        match &self.source {
            Some(source) => write!(f, "{label} {source}: {}", self.message),
            None => write!(f, "{label}: {}", self.message),
        }
    }
}

/// The complete result of `content check`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckReport {
    pub issues: Vec<Issue>,
}

impl CheckReport {
    pub fn errors(&self) -> impl Iterator<Item = &Issue> {
        self.issues
            .iter()
            .filter(|issue| issue.severity == Severity::Error)
    }

    pub fn warnings(&self) -> impl Iterator<Item = &Issue> {
        self.issues
            .iter()
            .filter(|issue| issue.severity == Severity::Warning)
    }

    pub fn error_count(&self) -> usize {
        self.errors().count()
    }

    pub fn warning_count(&self) -> usize {
        self.warnings().count()
    }

    pub fn has_errors(&self) -> bool {
        self.error_count() > 0
    }

    pub(super) fn error(&mut self, source: Option<&ContentSource>, message: impl Into<String>) {
        self.issues.push(Issue {
            severity: Severity::Error,
            message: message.into(),
            source: source.cloned(),
        });
    }

    pub(super) fn warning(&mut self, source: Option<&ContentSource>, message: impl Into<String>) {
        self.issues.push(Issue {
            severity: Severity::Warning,
            message: message.into(),
            source: source.cloned(),
        });
    }
}

/// Runs every static check and returns all errors and warnings.
pub fn check(registry: &ContentRegistry) -> CheckReport {
    let mut report = CheckReport::default();

    check_ids_and_todos(registry, &mut report);
    check_condition_implies(registry, &mut report);
    check_rules(registry, &mut report);
    check_exhaustion(registry, &mut report);
    check_condition_behaviors(registry, &mut report);
    check_combat_actions(registry, &mut report);
    check_ready(registry, &mut report);
    check_encounter_budget(registry, &mut report);

    let (resolved, unresolved) = resolve_creatures(registry, &mut report);
    let creature_refs = collect_creature_refs(registry, &resolved);

    check_global_abilities(registry, &creature_refs, &mut report);
    check_conditions(registry, &creature_refs, &mut report);
    check_masteries(registry, &creature_refs, &mut report);
    check_ai_templates(registry, &mut report, &creature_refs);
    check_scenes(registry, &mut report, &creature_refs);
    check_obscurement(registry, &mut report);
    check_encounters(registry, &mut report);
    check_creature_content(registry, &resolved, &creature_refs, &mut report);
    check_unresolved_creature_content(registry, &unresolved, &creature_refs, &mut report);

    report
}
