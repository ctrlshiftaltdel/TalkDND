//! Registry ID, TODO, global item, and creature-bound validation checks.

use super::*;

// ---------------------------------------------------------------------------
// Ids and TODO notes
// ---------------------------------------------------------------------------

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.split('-').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit())
        })
}

/// Whether a tag names one of the eight schools of magic (the legacy school
/// tag the SRD import writes).
pub(super) fn is_school_tag(tag: &str) -> bool {
    [
        "abjuration",
        "conjuration",
        "divination",
        "enchantment",
        "evocation",
        "illusion",
        "necromancy",
        "transmutation",
    ]
    .contains(&tag)
}

fn check_id(report: &mut CheckReport, source: Option<&ContentSource>, kind: &str, id: &str) {
    if !valid_id(id) {
        report.error(
            source,
            format!(
                "{kind} id `{id}` is invalid; ids must be lowercase words separated by hyphens"
            ),
        );
    }
}

pub(super) fn check_ids_and_todos(registry: &ContentRegistry, report: &mut CheckReport) {
    for (id, sourced) in registry.conditions.iter_sourced() {
        check_id(report, Some(&sourced.source), "condition", id);
        add_todos(
            report,
            Some(&sourced.source),
            &format!("condition `{id}`"),
            &sourced.item.todo,
        );
    }
    for (id, sourced) in registry.masteries.iter_sourced() {
        check_id(report, Some(&sourced.source), "mastery", id);
        add_todos(
            report,
            Some(&sourced.source),
            &format!("mastery `{id}`"),
            &sourced.item.todo,
        );
        for (index, trigger) in sourced.item.triggers.iter().enumerate() {
            add_todos(
                report,
                Some(&sourced.source),
                &format!("mastery `{id}` trigger #{}", index + 1),
                &trigger.todo,
            );
        }
    }
    for (id, sourced) in registry.abilities.iter_sourced() {
        check_id(report, Some(&sourced.source), "ability", id);
        add_todos(
            report,
            Some(&sourced.source),
            &format!("ability `{id}`"),
            &sourced.item.todo,
        );
        for (index, trigger) in sourced.item.triggers.iter().enumerate() {
            add_todos(
                report,
                Some(&sourced.source),
                &format!("ability `{id}` trigger #{}", index + 1),
                &trigger.todo,
            );
        }
    }
    for (id, sourced) in registry.creatures.iter_sourced() {
        check_id(report, Some(&sourced.source), "creature", id);
        if let Some(todos) = &sourced.item.todo {
            add_todos(
                report,
                Some(&sourced.source),
                &format!("creature `{id}`"),
                todos,
            );
        }
        if let Some(attacks) = &sourced.item.attacks {
            for attack in attacks {
                check_id(report, Some(&sourced.source), "attack", &attack.id);
                add_todos(
                    report,
                    Some(&sourced.source),
                    &format!("creature `{id}` attack `{}`", attack.id),
                    &attack.todo,
                );
            }
        }
        for entry in sourced
            .item
            .actions
            .iter()
            .flatten()
            .chain(sourced.item.features.iter().flatten())
        {
            if let AbilityEntry::Inline(ability) = entry {
                check_id(report, Some(&sourced.source), "inline ability", &ability.id);
                add_todos(
                    report,
                    Some(&sourced.source),
                    &format!("creature `{id}` ability `{}`", ability.id),
                    &ability.todo,
                );
                for (index, trigger) in ability.triggers.iter().enumerate() {
                    add_todos(
                        report,
                        Some(&sourced.source),
                        &format!(
                            "creature `{id}` ability `{}` trigger #{}",
                            ability.id,
                            index + 1
                        ),
                        &trigger.todo,
                    );
                }
            }
        }
    }
    for (id, sourced) in registry.ai_templates.iter_sourced() {
        check_id(report, Some(&sourced.source), "ai-template", id);
        add_todos(
            report,
            Some(&sourced.source),
            &format!("ai-template `{id}`"),
            &sourced.item.todo,
        );
    }
    for (id, sourced) in registry.scenes.iter_sourced() {
        check_id(report, Some(&sourced.source), "scene", id);
        add_todos(
            report,
            Some(&sourced.source),
            &format!("scene `{id}`"),
            &sourced.item.todo,
        );
        for zone in &sourced.item.zones {
            check_id(report, Some(&sourced.source), "zone", &zone.id);
            add_todos(
                report,
                Some(&sourced.source),
                &format!("scene `{id}` zone `{}`", zone.id),
                &zone.todo,
            );
        }
        for edge in &sourced.item.edges {
            add_todos(
                report,
                Some(&sourced.source),
                &format!("scene `{id}` edge {} <-> {}", edge.a, edge.b),
                &edge.todo,
            );
        }
        for object in &sourced.item.objects {
            check_id(report, Some(&sourced.source), "object", &object.id);
            add_todos(
                report,
                Some(&sourced.source),
                &format!("scene `{id}` object `{}`", object.id),
                &object.todo,
            );
        }
        for trigger in &sourced.item.triggers {
            if let Some(trigger_id) = &trigger.id {
                check_id(report, Some(&sourced.source), "trigger", trigger_id);
            }
            add_todos(
                report,
                Some(&sourced.source),
                &format!(
                    "scene `{id}` trigger `{}`",
                    trigger.id.as_deref().unwrap_or("?")
                ),
                &trigger.todo,
            );
        }
        if let Some(grid) = &sourced.item.grid {
            for zone_id in grid.zones.keys() {
                check_id(report, Some(&sourced.source), "zone", zone_id);
            }
            for (character, cell) in &grid.legend {
                if let Some(zone_id) = &cell.zone {
                    check_id(
                        report,
                        Some(&sourced.source),
                        &format!("zone (grid legend `{character}`)"),
                        zone_id,
                    );
                }
            }
        }
    }
    for (id, sourced) in registry.encounters.iter_sourced() {
        check_id(report, Some(&sourced.source), "encounter", id);
        add_todos(
            report,
            Some(&sourced.source),
            &format!("encounter `{id}`"),
            &sourced.item.todo,
        );
        for member in &sourced.item.members {
            add_todos(
                report,
                Some(&sourced.source),
                &format!("encounter `{id}` member `{}`", member.creature),
                &member.todo,
            );
        }
    }
}

fn add_todos(
    report: &mut CheckReport,
    source: Option<&ContentSource>,
    context: &str,
    todos: &[String],
) {
    for todo in todos {
        report.warning(source, format!("{context}: TODO: {todo}"));
    }
}

// ---------------------------------------------------------------------------
// Global ability / condition / mastery checks
// ---------------------------------------------------------------------------

pub(super) fn check_global_abilities(
    registry: &ContentRegistry,
    creature_refs: &BTreeSet<String>,
    report: &mut CheckReport,
) {
    for (id, sourced) in registry.abilities.iter_sourced() {
        let mut walker = Walker::new(
            registry,
            Some(&sourced.source),
            format!("ability `{id}`"),
            None,
        );
        walker.creature_refs = creature_refs.clone();
        walker.ability(&sourced.item);
        report.issues.extend(walker.finish().issues);
    }
}

pub(super) fn check_conditions(
    registry: &ContentRegistry,
    creature_refs: &BTreeSet<String>,
    report: &mut CheckReport,
) {
    for (id, sourced) in registry.conditions.iter_sourced() {
        let mut walker = Walker::new(
            registry,
            Some(&sourced.source),
            format!("condition `{id}`"),
            None,
        );
        walker.creature_refs = creature_refs.clone();
        walker.condition(&sourced.item);
        report.issues.extend(walker.finish().issues);
    }
}

pub(super) fn check_masteries(
    registry: &ContentRegistry,
    creature_refs: &BTreeSet<String>,
    report: &mut CheckReport,
) {
    for (id, sourced) in registry.masteries.iter_sourced() {
        let mut walker = Walker::new(
            registry,
            Some(&sourced.source),
            format!("mastery `{id}`"),
            None,
        );
        walker.creature_refs = creature_refs.clone();
        walker.mastery(&sourced.item);
        report.issues.extend(walker.finish().issues);
    }
}

// ---------------------------------------------------------------------------
// Creature-bound checks
// ---------------------------------------------------------------------------

pub(super) fn check_creature_content(
    registry: &ContentRegistry,
    resolved: &BTreeMap<String, Creature>,
    creature_refs: &BTreeSet<String>,
    report: &mut CheckReport,
) {
    for (id, creature) in resolved {
        let source = registry.creatures.source(id).cloned();
        let mut use_refs: BTreeSet<String> = registry.abilities.ids().map(str::to_string).collect();
        if let Some(attacks) = &creature.attacks {
            use_refs.extend(attacks.iter().map(|attack| attack.id.clone()));
        }
        for entry in creature
            .actions
            .iter()
            .flatten()
            .chain(creature.features.iter().flatten())
        {
            use_refs.insert(entry.id().to_string());
        }
        let mut resource_ids: BTreeSet<String> = creature
            .resources
            .as_ref()
            .map(|resources| resources.keys().cloned().collect())
            .unwrap_or_default();
        if creature.legendary_resistance.is_some() {
            resource_ids.insert(crate::state::LEGENDARY_RESISTANCE_RESOURCE.to_string());
        }
        if creature.legendary_actions.is_some() {
            resource_ids.insert(crate::state::LEGENDARY_ACTIONS_RESOURCE.to_string());
        }
        let resources = Some(resource_ids);
        let mut walker = Walker::new(
            registry,
            source.as_ref(),
            format!("creature `{id}`"),
            resources,
        );
        walker.use_refs = use_refs;
        walker.creature_refs = creature_refs.clone();
        walker.creature(creature);
        report.issues.extend(walker.finish().issues);
    }
}

/// Creatures whose base chain failed are still checked for the parts they
/// declare locally, so one bad `base:` does not hide unrelated errors.
pub(super) fn check_unresolved_creature_content(
    registry: &ContentRegistry,
    unresolved: &BTreeSet<String>,
    creature_refs: &BTreeSet<String>,
    report: &mut CheckReport,
) {
    for id in unresolved {
        let Some(creature) = registry.creatures.get(id) else {
            continue;
        };
        let source = registry.creatures.source(id).cloned();
        let mut resource_ids: BTreeSet<String> = creature
            .resources
            .as_ref()
            .map(|resources| resources.keys().cloned().collect())
            .unwrap_or_default();
        if creature.legendary_resistance.is_some() {
            resource_ids.insert(crate::state::LEGENDARY_RESISTANCE_RESOURCE.to_string());
        }
        if creature.legendary_actions.is_some() {
            resource_ids.insert(crate::state::LEGENDARY_ACTIONS_RESOURCE.to_string());
        }
        let resources = Some(resource_ids);
        let mut walker = Walker::new(
            registry,
            source.as_ref(),
            format!("creature `{id}`"),
            resources,
        );
        walker.creature_refs = creature_refs.clone();
        walker.creature(creature);
        report.issues.extend(walker.finish().issues);
    }
}
