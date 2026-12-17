//! AI template, scene, obscurement, and encounter validation.

use super::*;

// ---------------------------------------------------------------------------
// AI templates and assignments
// ---------------------------------------------------------------------------

pub(super) fn check_ai_templates(
    registry: &ContentRegistry,
    report: &mut CheckReport,
    _creature_refs: &BTreeSet<String>,
) {
    for (id, sourced) in registry.ai_templates.iter_sourced() {
        check_ai_params(
            report,
            registry,
            Some(&sourced.source),
            &sourced.item.params,
            &format!("ai-template `{id}`"),
        );
    }
}

pub(super) fn check_ai_assignment(
    report: &mut CheckReport,
    registry: &ContentRegistry,
    source: Option<&ContentSource>,
    assignment: &AiAssignment,
    context: &str,
) {
    if registry.ai_templates.get(&assignment.template).is_none() {
        report.error(
            source,
            format!("{context}: unknown ai-template `{}`", assignment.template),
        );
    }
    if let Some(params) = &assignment.params {
        check_ai_params(report, registry, source, params, context);
    }
}

fn check_ai_params(
    report: &mut CheckReport,
    registry: &ContentRegistry,
    source: Option<&ContentSource>,
    params: &AiParams,
    context: &str,
) {
    if params
        .flee_zone
        .as_deref()
        .is_some_and(|zone| zone.trim().is_empty())
    {
        report.error(source, format!("{context}: flee_zone must not be empty"));
    }
    if let Some(conditions) = &params.avoid_targets_with {
        for condition in conditions {
            if registry.conditions.get(condition).is_none() {
                report.error(
                    source,
                    format!(
                        "{context}: avoid_targets_with references unknown condition `{condition}`"
                    ),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Scenes and encounters
// ---------------------------------------------------------------------------

pub(super) fn check_obscurement(registry: &ContentRegistry, report: &mut CheckReport) {
    for (id, sourced) in registry.scenes.iter_sourced() {
        let scene = &sourced.item;
        if scene.mode != SceneMode::Grid {
            continue;
        }
        for zone in &scene.zones {
            if zone.obscured.is_some() {
                report.warning(
                    Some(&sourced.source),
                    format!(
                        "scene `{id}` zone `{}` sets `obscured`, but grid scenes use the scene-level value; move it to the scene",
                        zone.id
                    ),
                );
            }
        }
    }
}

fn scene_zone_ids(scene: &Scene) -> BTreeSet<String> {
    let mut zones: BTreeSet<String> = scene.zones.iter().map(|zone| zone.id.clone()).collect();
    if let Some(grid) = &scene.grid {
        for cell in grid.legend.values() {
            if let Some(zone) = &cell.zone {
                zones.insert(zone.clone());
            }
        }
        zones.extend(grid.zones.keys().cloned());
    }
    zones
}

pub(super) fn check_scenes(
    registry: &ContentRegistry,
    report: &mut CheckReport,
    creature_refs: &BTreeSet<String>,
) {
    for (id, sourced) in registry.scenes.iter_sourced() {
        let scene = &sourced.item;
        let zones = scene_zone_ids(scene);
        for edge in &scene.edges {
            if !zones.contains(&edge.a) {
                report.error(
                    Some(&sourced.source),
                    format!("scene `{id}` edge references unknown zone `{}`", edge.a),
                );
            }
            if !zones.contains(&edge.b) {
                report.error(
                    Some(&sourced.source),
                    format!("scene `{id}` edge references unknown zone `{}`", edge.b),
                );
            }
        }
        for object in &scene.objects {
            if !zones.contains(&object.zone) {
                report.error(
                    Some(&sourced.source),
                    format!(
                        "scene `{id}` object `{}` is in unknown zone `{}`",
                        object.id, object.zone
                    ),
                );
            }
        }
        for trigger in &scene.triggers {
            if let Some(zone) = &trigger.zone {
                if !zones.contains(zone) {
                    report.error(
                        Some(&sourced.source),
                        format!(
                            "scene `{id}` trigger `{}` references unknown zone `{zone}`",
                            trigger.id.as_deref().unwrap_or("?")
                        ),
                    );
                }
            }
            for zone in &trigger.zones {
                if !zones.contains(zone) {
                    report.error(
                        Some(&sourced.source),
                        format!(
                            "scene `{id}` trigger `{}` references unknown zone `{zone}`",
                            trigger.id.as_deref().unwrap_or("?")
                        ),
                    );
                }
            }
        }

        let trigger_ids: BTreeSet<String> = scene
            .triggers
            .iter()
            .filter_map(|trigger| trigger.id.clone())
            .collect();
        let mut walker = Walker::new(
            registry,
            Some(&sourced.source),
            format!("scene `{id}`"),
            None,
        );
        walker.scene_triggers = Some(trigger_ids);
        walker.creature_refs = creature_refs.clone();
        for object in &scene.objects {
            if let Some(interact) = &object.interact {
                walker.interact(interact, &format!("object `{}`", object.id));
            }
        }
        for trigger in &scene.triggers {
            walker.scene_trigger(trigger);
        }
        if let Some(lair_actions) = &scene.lair_actions {
            walker.lair_actions(lair_actions);
        }
        report.issues.extend(walker.finish().issues);
    }
}

pub(super) fn check_encounters(registry: &ContentRegistry, report: &mut CheckReport) {
    for (id, sourced) in registry.encounters.iter_sourced() {
        let encounter = &sourced.item;
        let scene = match registry.scenes.get(&encounter.scene) {
            Some(scene) => Some(scene),
            None => {
                report.error(
                    Some(&sourced.source),
                    format!(
                        "encounter `{id}` references unknown scene `{}`",
                        encounter.scene
                    ),
                );
                None
            }
        };
        let zones = scene.map(scene_zone_ids);
        if let (Some(party_zone), Some(zones)) = (&encounter.party_zone, &zones) {
            if !zones.contains(party_zone) {
                report.error(
                    Some(&sourced.source),
                    format!("encounter `{id}` party_zone references unknown zone `{party_zone}`"),
                );
            }
        }
        for member in &encounter.members {
            if registry.creatures.get(&member.creature).is_none() {
                report.error(
                    Some(&sourced.source),
                    format!(
                        "encounter `{id}` references unknown creature `{}`",
                        member.creature
                    ),
                );
            }
            if member.count() == 0 {
                report.error(
                    Some(&sourced.source),
                    format!("encounter `{id}` member `{}` has count 0", member.creature),
                );
            }
            if let (Some(zone), Some(zones)) = (&member.zone, &zones) {
                if !zones.contains(zone) {
                    report.error(
                        Some(&sourced.source),
                        format!(
                            "encounter `{id}` member `{}` references unknown zone `{zone}`",
                            member.creature
                        ),
                    );
                }
            }
            if let Some(ai) = &member.ai {
                check_ai_assignment(
                    report,
                    registry,
                    Some(&sourced.source),
                    ai,
                    &format!("encounter `{id}` member `{}`", member.creature),
                );
            }
        }
        if let Some(lair_actions) = &encounter.lair_actions {
            let mut walker = Walker::new(
                registry,
                Some(&sourced.source),
                format!("encounter `{id}`"),
                None,
            );
            walker.lair_actions(lair_actions);
            report.issues.extend(walker.finish().issues);
        }
    }
}
