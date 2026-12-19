//! Single-screen turn brief for the active (or named) combatant (`turn-brief`).
//!
//! Read-only projection summarizing action economy, Extra Attack slots,
//! Concentration, active persistent zones, 2024 weapon masteries, Heroic
//! Inspiration / resources, and pending reactions.

use super::*;
use crate::content::schema::CreatureKind;

/// Structured JSON/text report for `combat-sim turn-brief`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TurnBriefReport {
    pub who: String,
    pub round: u32,
    pub is_current_turn: bool,
    pub side: String,
    pub kind: String,
    pub hp: i32,
    pub max_hp: i32,
    pub temp_hp: i32,
    pub ac: i32,
    pub position: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub altitude_ft: Option<i32>,
    pub can_act: bool,
    pub economy: TurnEconomyBrief,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub concentration: Option<ConcentrationBrief>,
    pub conditions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ready: Option<String>,
    pub heroic_inspiration: bool,
    pub weapon_masteries: Vec<WeaponMasteryBrief>,
    pub resources: Vec<ResourceBrief>,
    pub active_zones: Vec<ZoneBrief>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_reaction: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TurnEconomyBrief {
    pub action_available: bool,
    pub bonus_action_available: bool,
    pub reaction_available: bool,
    pub speed_left_ft: i32,
    pub speed_max_ft: i32,
    pub attack_action_total: u32,
    pub attack_action_used: u32,
    pub attack_action_remaining: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConcentrationBrief {
    pub ability: String,
    pub since_round: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cast_level: Option<u32>,
    pub sustained_action_available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WeaponMasteryBrief {
    pub attack_id: String,
    pub attack_name: String,
    pub mastery_id: String,
    pub mastery_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResourceBrief {
    pub name: String,
    pub current: i32,
    pub max: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ZoneBrief {
    pub id: String,
    pub ability: String,
    pub shape: String,
    pub size_ft: i32,
    pub origin: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining_rounds: Option<u32>,
    pub inside: bool,
    pub owned: bool,
}

/// Builds a read-only turn brief for `who` (or the current active combatant if `None`).
pub fn build_turn_brief(state: &EncounterState, who: Option<&str>) -> Result<TurnBriefReport> {
    let idx = match who {
        Some(name) => state
            .find_index(name)
            .map_err(|err| anyhow!(err.to_string()))?,
        None => state.current_index().ok_or_else(|| {
            anyhow!("initiative has not been rolled; pass a combatant name or run `init`")
        })?,
    };
    let combatant = &state.combatants[idx];
    let is_current_turn = state.current_index() == Some(idx);

    let kind = match combatant.kind() {
        CreatureKind::Pc => "pc",
        CreatureKind::Npc => "npc",
        CreatureKind::Monster => "monster",
        CreatureKind::Unknown => "unknown",
    }
    .to_string();

    let position = match combatant.position() {
        Position::Cell { x, y } => format!("({x},{y})"),
        Position::Zone { zone } => zone,
    };
    let altitude_ft = combatant
        .vertical
        .as_ref()
        .map(|v| v.altitude_ft)
        .filter(|&alt| alt > 0);

    let can_act = !combatant.dormant
        && !combatant.is_dead()
        && combatant.hp > 0
        && !has_flag(state, idx, ConditionFlag::Incapacitated);

    let attack_action_total = 1u32.saturating_add(extra_attack_count(state, idx));
    let attack_action_used = attack_slots_used(state, idx);
    let attack_action_remaining = if !combatant.action_used {
        attack_action_total
    } else if attack_action_used > 0 {
        attack_action_total.saturating_sub(attack_action_used)
    } else {
        0
    };

    let economy = TurnEconomyBrief {
        action_available: !combatant.action_used,
        bonus_action_available: !combatant.bonus_action_used
            && !has_flag(state, idx, ConditionFlag::NoBonusActions),
        reaction_available: combatant.reaction_round.is_none()
            && !has_flag(state, idx, ConditionFlag::NoReactions),
        speed_left_ft: combatant.speed_left,
        speed_max_ft: effective_speed(state, idx),
        attack_action_total,
        attack_action_used,
        attack_action_remaining,
    };

    let concentration = state.concentration.get(&combatant.name).map(|conc| {
        let ability_id = conc
            .ability
            .clone()
            .unwrap_or_else(|| "unknown".to_string());
        let sustained_action_available = state
            .content
            .abilities
            .get(&ability_id)
            .and_then(|ab| ab.sustained_action.as_ref())
            .is_some();
        ConcentrationBrief {
            ability: ability_id,
            since_round: conc.round,
            cast_level: conc.cast_level,
            sustained_action_available,
        }
    });

    let conditions: Vec<String> = combatant
        .conditions
        .iter()
        .map(|cond| cond.condition.clone())
        .collect();

    let ready = combatant
        .ready
        .as_ref()
        .map(|r| format!("{} (on {})", r.description, r.trigger.as_str()));

    let heroic_inspiration = combatant.resources.iter().any(|(k, v)| {
        (k.eq_ignore_ascii_case("inspiration")
            || k.eq_ignore_ascii_case("heroic-inspiration")
            || k.eq_ignore_ascii_case("heroic_inspiration"))
            && v.current > 0
    }) || combatant.conditions.iter().any(|c| {
        c.condition.eq_ignore_ascii_case("heroic-inspiration")
            || c.condition.eq_ignore_ascii_case("inspiration")
    });

    let mut weapon_masteries = Vec::new();
    for attack in combatant.creature.attacks.iter().flatten() {
        let Some(mastery_id) = attack.mastery.as_deref() else {
            continue;
        };
        let (mastery_name, summary) = match state.content.masteries.get(mastery_id) {
            Some(def) => {
                let summary = def
                    .description
                    .clone()
                    .or_else(|| def.notes.clone())
                    .or_else(|| def.manual.clone())
                    .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "));
                (def.display_name().to_string(), summary)
            }
            None => (mastery_id.to_string(), None),
        };
        weapon_masteries.push(WeaponMasteryBrief {
            attack_id: attack.id.clone(),
            attack_name: attack.display_name().to_string(),
            mastery_id: mastery_id.to_string(),
            mastery_name,
            summary,
        });
    }

    let resources: Vec<ResourceBrief> = combatant
        .resources
        .iter()
        .map(|(name, pool)| ResourceBrief {
            name: name.clone(),
            current: pool.current,
            max: pool.max,
        })
        .collect();

    let actor_pos = combatant.position();
    let actor_z = altitude_ft.unwrap_or(0);
    let active_zones: Vec<ZoneBrief> = zone_status(state)
        .into_iter()
        .map(|zs| {
            let zone_opt = state.zones.iter().find(|z| z.id == zs.id);
            let inside = zone_opt.is_some_and(|zone| {
                zones::position_in_zone_with_origin(
                    state,
                    zone,
                    &actor_pos,
                    actor_z,
                    Some(idx),
                    None,
                )
                .unwrap_or(false)
            });
            let owned = zone_opt.is_some_and(|zone| {
                zone.source
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&combatant.name))
            });
            ZoneBrief {
                id: zs.id,
                ability: zs.ability,
                shape: zs.shape,
                size_ft: zs.size_ft,
                origin: zs.origin,
                remaining_rounds: zs.remaining_rounds,
                inside,
                owned,
            }
        })
        .collect();

    let pending_reaction = state.pending_command.as_ref().map(|p| p.window.prompt());

    Ok(TurnBriefReport {
        who: combatant.name.clone(),
        round: state.round,
        is_current_turn,
        side: combatant.side.as_str().to_string(),
        kind,
        hp: combatant.hp,
        max_hp: combatant.max_hp,
        temp_hp: combatant.temp_hp,
        ac: combatant.creature.ac(),
        position,
        altitude_ft,
        can_act,
        economy,
        concentration,
        conditions,
        ready,
        heroic_inspiration,
        weapon_masteries,
        resources,
        active_zones,
        pending_reaction,
    })
}

impl TurnBriefReport {
    /// Formats the turn brief as compact, scannable lines for DM/LLM play.
    pub fn render_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let turn_tag = if self.is_current_turn {
            "ACTIVE TURN"
        } else {
            "OFF-TURN"
        };
        let temp = if self.temp_hp > 0 {
            format!(" (+{} temp)", self.temp_hp)
        } else {
            String::new()
        };
        let alt = self
            .altitude_ft
            .map(|h| format!(" alt {h} ft"))
            .unwrap_or_default();
        lines.push(format!(
            "Turn Brief — {} [{} | R{} | {}/{}] HP {}/{}{} AC {} @ {}{}",
            self.who,
            turn_tag,
            self.round,
            self.side,
            self.kind,
            self.hp,
            self.max_hp,
            temp,
            self.ac,
            self.position,
            alt
        ));

        let flag = |ok: bool| if ok { "avail" } else { "used" };
        let attacks_note = if self.economy.attack_action_total > 1 {
            format!(
                " | Attacks {}/{}",
                self.economy.attack_action_remaining, self.economy.attack_action_total
            )
        } else {
            String::new()
        };
        lines.push(format!(
            "Economy: Action {} | Bonus {} | Reaction {} | Move {}/{} ft{}{}",
            flag(self.economy.action_available),
            flag(self.economy.bonus_action_available),
            flag(self.economy.reaction_available),
            self.economy.speed_left_ft,
            self.economy.speed_max_ft,
            attacks_note,
            if self.can_act { "" } else { " [CANNOT ACT]" }
        ));

        if let Some(conc) = &self.concentration {
            let level = conc
                .cast_level
                .map(|l| format!(" L{l}"))
                .unwrap_or_default();
            let sustain = if conc.sustained_action_available {
                " [sustain available]"
            } else {
                ""
            };
            lines.push(format!(
                "Concentration: {}{} (since R{}){}",
                conc.ability, level, conc.since_round, sustain
            ));
        }

        if !self.conditions.is_empty() {
            lines.push(format!("Conditions: {}", self.conditions.join(", ")));
        }

        if let Some(ready) = &self.ready {
            lines.push(format!("Ready: {ready}"));
        }

        if self.heroic_inspiration {
            lines.push("Heroic Inspiration: AVAILABLE".to_string());
        }

        if !self.weapon_masteries.is_empty() {
            let parts: Vec<String> = self
                .weapon_masteries
                .iter()
                .map(|m| format!("{} [{}]", m.attack_name, m.mastery_name))
                .collect();
            lines.push(format!("Weapon Masteries: {}", parts.join(", ")));
        }

        if !self.resources.is_empty() {
            let parts: Vec<String> = self
                .resources
                .iter()
                .map(|r| format!("{} {}/{}", r.name, r.current, r.max))
                .collect();
            lines.push(format!("Resources: {}", parts.join(", ")));
        }

        if !self.active_zones.is_empty() {
            let parts: Vec<String> = self
                .active_zones
                .iter()
                .map(|z| {
                    let mut tags = Vec::new();
                    if z.inside {
                        tags.push("INSIDE");
                    }
                    if z.owned {
                        tags.push("owned");
                    }
                    let tag_str = if tags.is_empty() {
                        String::new()
                    } else {
                        format!(" [{}]", tags.join(","))
                    };
                    let rem = z
                        .remaining_rounds
                        .map(|r| format!(" {r}r"))
                        .unwrap_or_default();
                    format!("{}({} {} ft{}){}", z.id, z.ability, z.size_ft, rem, tag_str)
                })
                .collect();
            lines.push(format!("Active Zones: {}", parts.join(", ")));
        }

        if let Some(prompt) = &self.pending_reaction {
            lines.push(format!("Pending Reaction: {prompt}"));
        }

        lines
    }
}
