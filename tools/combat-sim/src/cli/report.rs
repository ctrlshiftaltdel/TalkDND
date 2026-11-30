use super::*;

pub(super) fn resolve_name(state: &EncounterState, query: &str) -> Result<usize> {
    state.find_index(query).map_err(|error| match error {
        LookupError::NotFound { .. } => anyhow!(
            "no combatant matches `{query}`; known combatants: {}",
            known_combatants(state)
        ),
        LookupError::Ambiguous { candidates, .. } => anyhow!(
            "combatant name `{query}` is ambiguous; matches: {}",
            candidates.join(", ")
        ),
    })
}

pub(super) fn canonical_index(state: &EncounterState, query: &str) -> Result<usize> {
    resolve_name(state, query)
}

pub(super) fn canonical_name(state: &EncounterState, query: &str) -> Result<String> {
    let index = resolve_name(state, query)?;
    Ok(state.combatants[index].name.clone())
}

pub(super) fn known_combatants(state: &EncounterState) -> String {
    if state.combatants.is_empty() {
        "(none)".to_string()
    } else {
        state
            .combatants
            .iter()
            .map(|combatant| combatant.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

pub(super) fn print_lines(lines: &[String]) {
    for line in lines {
        println!("{line}");
    }
}

// ---------------------------------------------------------------------------
// Read-only commands and status JSON
// ---------------------------------------------------------------------------

pub(super) fn print_status(
    state_path: &Path,
    json: bool,
    player: bool,
    hide_dc: bool,
    mask: &crate::player::PlayerMask,
) -> Result<()> {
    let state = EncounterState::load(state_path)
        .with_context(|| format!("failed to load state {}", state_path.display()))?;
    if json {
        let output = StatusOutput::from_state(&state, hide_dc);
        let mut value = serde_json::to_value(&output).context("failed to serialize status JSON")?;
        if player {
            crate::player::mask_status_json(&mut value, &state, mask);
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&value).context("failed to serialize status JSON")?
        );
    } else {
        let replacements = if player {
            mask.replacements(&state)
        } else {
            Vec::new()
        };
        for line in engine::status_lines(&state) {
            let line = mask.line(&line, &replacements);
            println!(
                "{}",
                if hide_dc {
                    crate::player::hide_dcs(&line)
                } else {
                    line
                }
            );
        }
        if let Some(pending) = &state.pending_command {
            println!("{}", pending.window.prompt());
        }
    }
    Ok(())
}

pub(super) fn print_log(
    state_path: &Path,
    tail: Option<usize>,
    player: bool,
    hide_dc: bool,
    mask: &crate::player::PlayerMask,
) -> Result<()> {
    let state = EncounterState::load(state_path)
        .with_context(|| format!("failed to load state {}", state_path.display()))?;
    let start = match tail {
        Some(tail) => state.log.len().saturating_sub(tail),
        None => 0,
    };
    let replacements = if player {
        mask.replacements(&state)
    } else {
        Vec::new()
    };
    for line in &state.log[start..] {
        let line = mask.line(line, &replacements);
        println!(
            "{}",
            if hide_dc {
                crate::player::hide_dcs(&line)
            } else {
                line
            }
        );
    }
    Ok(())
}

pub(super) fn print_scene(state_path: &Path) -> Result<()> {
    let state = EncounterState::load(state_path)
        .with_context(|| format!("failed to load state {}", state_path.display()))?;
    for line in engine::scene_text(&state) {
        println!("{line}");
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub(super) struct StatusOutput {
    round: u32,
    turn: usize,
    active: Option<String>,
    outcome: Option<crate::state::CombatOutcome>,
    combatants: Vec<CombatantStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pending_reaction: Option<ReactionNotice>,
}

#[derive(Debug, Serialize)]
pub(super) struct CombatantStatus {
    name: String,
    side: String,
    kind: crate::content::schema::CreatureKind,
    initiative: Option<i32>,
    current: bool,
    hp: i32,
    max_hp: i32,
    effective_max_hp: i32,
    bloodied: bool,
    temp_hp: i32,
    ac: i32,
    zone: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pos: Option<[i32; 2]>,
    conditions: Vec<ConditionStatus>,
    resources: BTreeMap<String, ResourceStatus>,
    death_saves: Option<crate::state::DeathSaves>,
    dormant: bool,
    concentrating: bool,
    dead: bool,
    knocked_out: bool,
    speed_left: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    ready: Option<ReadyState>,
    /// Raw `Creature.senses` text, preserved exactly as authored.
    #[serde(skip_serializing_if = "Option::is_none")]
    senses: Option<String>,
    /// Parsed vision facts for this combatant.
    vision: VisionStatus,
}

#[derive(Debug, Serialize)]
pub(super) struct VisionStatus {
    light: Light,
    effective_light: Light,
    obscurement: Obscurement,
    #[serde(skip_serializing_if = "Option::is_none")]
    darkvision_ft: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    blindsight_ft: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tremorsense_ft: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    truesight_ft: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    passive_perception: Option<i32>,
}

#[derive(Debug, Serialize)]
pub(super) struct ConditionStatus {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    level: Option<u32>,
    source: Option<String>,
    linked: Option<String>,
    remaining: Option<String>,
    save_ends: Option<String>,
    concentration: bool,
}

#[derive(Debug, Serialize)]
pub(super) struct ResourceStatus {
    current: i32,
    max: i32,
    recharge: String,
}

impl StatusOutput {
    fn from_state(state: &EncounterState, hide_dc: bool) -> Self {
        let current = state.current_index();
        let combatants = engine::status_order(state)
            .into_iter()
            .map(|index| {
                let combatant: &CombatantState = &state.combatants[index];
                let vision = engine::vision_profile(state, index);
                CombatantStatus {
                    name: combatant.name.clone(),
                    side: combatant.side.as_str().to_string(),
                    kind: combatant.kind(),
                    initiative: combatant.initiative_total,
                    current: current == Some(index),
                    hp: combatant.hp,
                    max_hp: combatant.max_hp,
                    effective_max_hp: engine::effective_max_hp(state, index),
                    bloodied: engine::is_bloodied(state, index),
                    temp_hp: combatant.temp_hp,
                    ac: engine::armor_class(state, index),
                    zone: combatant.zone.clone(),
                    pos: combatant.cell(),
                    conditions: {
                        let exhaustion = engine::exhaustion_condition_id(state);
                        let mut conditions: Vec<ConditionStatus> = combatant
                            .conditions
                            .iter()
                            .map(|condition| ConditionStatus {
                                id: condition.condition.clone(),
                                level: condition
                                    .condition
                                    .eq_ignore_ascii_case(exhaustion)
                                    .then_some(combatant.exhaustion_level),
                                source: condition.source.clone(),
                                linked: condition.linked.clone(),
                                remaining: condition
                                    .duration
                                    .as_ref()
                                    .map(crate::state::ActiveDuration::describe),
                                save_ends: condition.save_ends.as_ref().map(|save_ends| {
                                    if hide_dc {
                                        format!("{}:?", save_ends.ability.as_str())
                                    } else {
                                        format!("{}:{}", save_ends.ability.as_str(), save_ends.dc)
                                    }
                                }),
                                concentration: condition.concentration,
                            })
                            .collect();
                        if combatant.exhaustion_level > 0
                            && !conditions
                                .iter()
                                .any(|condition| condition.id.eq_ignore_ascii_case(exhaustion))
                        {
                            conditions.push(ConditionStatus {
                                id: exhaustion.to_string(),
                                level: Some(combatant.exhaustion_level),
                                source: None,
                                linked: None,
                                remaining: None,
                                save_ends: None,
                                concentration: false,
                            });
                        }
                        conditions
                    },
                    resources: combatant
                        .resources
                        .iter()
                        .map(|(id, resource)| {
                            (
                                id.clone(),
                                ResourceStatus {
                                    current: resource.current,
                                    max: resource.max,
                                    recharge: resource.recharge.to_string(),
                                },
                            )
                        })
                        .collect(),
                    death_saves: if combatant.makes_death_saves() {
                        Some(combatant.death_saves)
                    } else {
                        None
                    },
                    dormant: combatant.dormant,
                    concentrating: state.concentration.contains_key(&combatant.name),
                    dead: combatant.is_dead(),
                    knocked_out: combatant.knocked_out,
                    speed_left: combatant.speed_left,
                    ready: combatant.ready.clone(),
                    senses: combatant.creature.senses.clone(),
                    vision: VisionStatus {
                        light: vision.light,
                        effective_light: vision.effective_light,
                        obscurement: vision.obscurement,
                        darkvision_ft: vision.senses.darkvision,
                        blindsight_ft: vision.senses.blindsight,
                        tremorsense_ft: vision.senses.tremorsense,
                        truesight_ft: vision.senses.truesight,
                        passive_perception: vision.senses.passive_perception,
                    },
                }
            })
            .collect();
        Self {
            round: state.round,
            turn: state.turn,
            active: state.current().map(|combatant| combatant.name.clone()),
            outcome: state.outcome.clone(),
            combatants,
            pending_reaction: state
                .pending_command
                .as_ref()
                .map(|pending| pending.window.notice()),
        }
    }
}
