//! Read-only dynamic encounter balance assessment (`combat-sim balance`).
//!
//! Combines static XP budget evaluation (`budget::evaluate_budget`) with
//! Monte Carlo simulation (`sim::monte_carlo`) using the active party (full
//! state or `--from-party-state` wounded/depleted state), returning win/TPK
//! rates, average rounds, remaining party HP %, TPK alert, and concrete
//! foe-count adjustment suggestions.

use std::sync::Arc;

use anyhow::{anyhow, bail, Result};
use serde::Serialize;

use crate::ai::{Ai, AiStrategy};
use crate::budget::{self, BudgetReport, BudgetRequest, MonsterSpec};
use crate::cli::{quick_yaml_with_mode, QuickModeArg};
use crate::content::ContentRegistry;
use crate::party::PartyState;
use crate::sim::{self, SimulationConfig};
use crate::state::{EncounterState, NewEncounter};

/// Threshold at or above which `tpk_alert` is raised (percentage).
pub const TPK_ALERT_THRESHOLD_PCT: f64 = 10.0;

/// Input parameters for a dynamic encounter balance run.
#[derive(Debug, Clone)]
pub struct BalanceRequest {
    pub foes: Vec<String>,
    pub party: Vec<String>,
    pub party_state: Option<PartyState>,
    pub runs: u32,
    pub max_rounds: u32,
    pub target_tier: Option<String>,
    pub distance: i32,
    pub light: String,
    pub in_lair: bool,
    pub ai_strategy: AiStrategy,
    pub threads: Option<usize>,
    pub seed: Option<u64>,
}

/// Per-party-member summary across Monte Carlo runs.
#[derive(Debug, Clone, Serialize)]
pub struct BalancePartyMember {
    pub id: String,
    pub name: String,
    pub start_hp: i32,
    pub max_hp: i32,
    pub avg_end_hp: f64,
    pub down_pct: f64,
    pub dead_pct: f64,
}

/// Actionable monster-count adjustment suggestion.
#[derive(Debug, Clone, Serialize)]
pub struct BalanceAdjustment {
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creature_id: Option<String>,
    pub delta: i32,
    pub summary: String,
}

/// Structured result of `combat-sim balance`.
#[derive(Debug, Clone, Serialize)]
pub struct BalanceReport {
    pub ruleset: String,
    pub runs: u32,
    pub max_rounds: u32,
    pub from_party_state: bool,
    pub party_members: Vec<BalancePartyMember>,
    pub foes: Vec<MonsterSpec>,
    pub party_win_pct: f64,
    pub enemy_win_pct: f64,
    pub tpk_pct: f64,
    pub draw_pct: f64,
    pub timeout_pct: f64,
    pub avg_rounds: f64,
    pub median_rounds: f64,
    pub avg_party_hp_remaining_pct: f64,
    pub tpk_alert: bool,
    pub risk_band: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub static_budget: Option<BudgetReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_tier: Option<String>,
    pub suggestions: Vec<BalanceAdjustment>,
}

/// Parse comma-separated or repeatable `--foe` arguments into individual
/// `id[:count][@zone]` specs and corresponding `MonsterSpec` entries.
pub fn parse_foe_args(raw: &[String]) -> Result<(Vec<String>, Vec<MonsterSpec>)> {
    let mut quick_specs = Vec::new();
    let mut monster_specs = Vec::new();
    for entry in raw {
        for part in entry.split(',') {
            let token = part.trim();
            if token.is_empty() {
                bail!("invalid `--foe` value `{entry}`: empty foe entry");
            }
            let base = token.split_once('@').map_or(token, |(head, _)| head).trim();
            let parsed = budget::parse_monster_specs(base)?;
            quick_specs.push(token.to_string());
            monster_specs.extend(parsed);
        }
    }
    if quick_specs.is_empty() {
        bail!("`--foe` requires at least one creature specification (`id[:count]`)");
    }
    Ok((quick_specs, monster_specs))
}

/// Build an ad-hoc encounter from `registry` + `request`, optionally apply
/// `PartyState`, evaluate static XP budget when available, and run Monte Carlo.
pub fn evaluate_balance(
    registry: &ContentRegistry,
    request: &BalanceRequest,
) -> Result<BalanceReport> {
    if request.runs == 0 {
        bail!("--runs must be at least 1");
    }
    if request.max_rounds == 0 {
        bail!("--max-rounds must be at least 1");
    }
    if request.party.is_empty() {
        bail!("balance requires at least one party member (pass --party A,B,C or set `party:` in the campaign manifest)");
    }
    let (quick_specs, monster_specs) = parse_foe_args(&request.foes)?;

    // Build an in-memory quick scene + encounter YAML and merge into a cloned registry.
    let yaml = quick_yaml_with_mode(
        &quick_specs,
        request.distance,
        &request.light,
        QuickModeArg::Grid,
    )?;
    let mut merged = registry.clone();
    let quick_bundle: crate::content::schema::ContentFile = serde_norway::from_str(&yaml)
        .map_err(|err| anyhow!("failed to build ad-hoc balance encounter: {err}"))?;
    let source = crate::content::loader::ContentSource::new("<balance>", None);
    for scene in quick_bundle.scenes.into_iter().flatten() {
        merged
            .scenes
            .insert(scene.id.clone(), scene, source.clone());
    }
    for enc in quick_bundle.encounters.into_iter().flatten() {
        merged
            .encounters
            .insert(enc.id.clone(), enc, source.clone());
    }

    let options = NewEncounter {
        encounter: "quick".to_string(),
        party: request.party.clone(),
        party_zone: None,
        adds: Vec::new(),
        in_lair: request.in_lair,
    };
    let mut state = EncounterState::from_encounter_shared(Arc::new(merged), &options)?;

    // Apply live party state (wounded HP, depleted slots/resources, conditions) if provided.
    let from_party_state = request.party_state.is_some();
    if let Some(ps) = &request.party_state {
        for combatant in &mut state.combatants {
            if combatant.side.as_str() != "party" {
                continue;
            }
            if let Some(member) = ps.members.get(combatant.creature_id()) {
                member.apply(combatant);
            }
        }
    }

    let start_party_info: Vec<(String, String, i32, i32)> = state
        .combatants
        .iter()
        .filter(|c| c.side.as_str() == "party")
        .map(|c| (c.creature_id().to_string(), c.name.clone(), c.hp, c.max_hp))
        .collect();

    // Compute static XP budget when every party member declares a level (1..=20)
    // and the ruleset configures `rules.encounter_budget`.
    let party_levels: Option<Vec<u32>> = request
        .party
        .iter()
        .map(|id| {
            registry
                .resolve_creature(id)
                .ok()
                .and_then(|c| c.level)
                .filter(|lvl| (1..=20).contains(lvl))
                .map(|lvl| lvl as u32)
        })
        .collect();
    let static_budget = party_levels.and_then(|levels| {
        budget::evaluate_budget(
            registry,
            &BudgetRequest {
                party_levels: levels,
                monsters: monster_specs.clone(),
                crs: Vec::new(),
            },
        )
        .ok()
    });

    let ai = Ai::prepare_with(&state, request.ai_strategy);
    let threads = request.threads.unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map(|value| value.get())
            .unwrap_or(1)
    });
    let sim_config = SimulationConfig {
        runs: request.runs,
        max_rounds: request.max_rounds,
        threads,
        seed: request.seed,
    };
    let sim_report = sim::monte_carlo(&state, &ai, &sim_config)?;

    let runs_f = f64::from(sim_report.runs.max(1));
    let party_wins: u64 = sim_report.wins.get("party").copied().unwrap_or(0);
    let enemy_wins: u64 = sim_report
        .wins
        .iter()
        .filter(|(side, _)| side.as_str() != "party")
        .map(|(_, count)| *count)
        .sum();
    let party_win_pct = ((party_wins as f64) / runs_f) * 100.0;
    let enemy_win_pct = ((enemy_wins as f64) / runs_f) * 100.0;
    let tpk_pct = sim_report.party_deaths as f64 * 100.0 / runs_f;
    let draw_pct = ((sim_report.draws as f64) / runs_f) * 100.0;
    let timeout_pct = ((sim_report.timeouts as f64) / runs_f) * 100.0;

    let mut party_members = Vec::with_capacity(start_party_info.len());
    let mut total_max_hp: i64 = 0;
    let mut total_avg_end_hp: f64 = 0.0;
    for (id, name, start_hp, max_hp) in start_party_info {
        let stats = sim_report
            .creatures
            .iter()
            .find(|c| c.side == "party" && c.name == name);
        let (avg_end_hp, down_pct, dead_pct) = stats
            .map(|s| (s.avg_hp, s.down_pct, s.dead_pct))
            .unwrap_or((0.0, 0.0, 0.0));
        total_max_hp += i64::from(max_hp.max(0));
        total_avg_end_hp += avg_end_hp.max(0.0);
        party_members.push(BalancePartyMember {
            id,
            name,
            start_hp,
            max_hp,
            avg_end_hp,
            down_pct,
            dead_pct,
        });
    }
    let avg_party_hp_remaining_pct = if total_max_hp > 0 {
        (total_avg_end_hp / (total_max_hp as f64)) * 100.0
    } else {
        0.0
    };

    let tpk_alert = tpk_pct >= TPK_ALERT_THRESHOLD_PCT;
    let risk_band = classify_risk_band(
        party_win_pct,
        enemy_win_pct,
        tpk_pct,
        avg_party_hp_remaining_pct,
    );
    let suggestions = build_suggestions(
        &monster_specs,
        party_win_pct,
        enemy_win_pct,
        tpk_pct,
        avg_party_hp_remaining_pct,
        request.target_tier.as_deref(),
    );

    Ok(BalanceReport {
        ruleset: registry.ruleset.clone(),
        runs: sim_report.runs,
        max_rounds: request.max_rounds,
        from_party_state,
        party_members,
        foes: monster_specs,
        party_win_pct,
        enemy_win_pct,
        tpk_pct,
        draw_pct,
        timeout_pct,
        avg_rounds: sim_report.avg_rounds,
        median_rounds: sim_report.median_rounds,
        avg_party_hp_remaining_pct,
        tpk_alert,
        risk_band: risk_band.to_string(),
        static_budget,
        target_tier: request.target_tier.clone(),
        suggestions,
    })
}

fn classify_risk_band(
    party_win_pct: f64,
    enemy_win_pct: f64,
    tpk_pct: f64,
    avg_party_hp_remaining_pct: f64,
) -> &'static str {
    let wipe_pct = enemy_win_pct.max(tpk_pct);
    if wipe_pct >= 25.0 || party_win_pct < 60.0 {
        "deadly"
    } else if wipe_pct >= TPK_ALERT_THRESHOLD_PCT || avg_party_hp_remaining_pct < 35.0 {
        "high"
    } else if avg_party_hp_remaining_pct < 65.0 || party_win_pct < 95.0 {
        "moderate"
    } else if avg_party_hp_remaining_pct < 85.0 {
        "low"
    } else {
        "trivial"
    }
}

fn target_band_rank(tier: &str) -> Option<u8> {
    match tier.trim().to_ascii_lowercase().as_str() {
        "trivial" => Some(0),
        "easy" | "low" => Some(1),
        "medium" | "moderate" => Some(2),
        "hard" | "high" => Some(3),
        "deadly" => Some(4),
        _ => None,
    }
}

fn build_suggestions(
    foes: &[MonsterSpec],
    party_win_pct: f64,
    enemy_win_pct: f64,
    tpk_pct: f64,
    avg_party_hp_remaining_pct: f64,
    target_tier: Option<&str>,
) -> Vec<BalanceAdjustment> {
    let actual_band = classify_risk_band(
        party_win_pct,
        enemy_win_pct,
        tpk_pct,
        avg_party_hp_remaining_pct,
    );
    let actual_rank = target_band_rank(actual_band).unwrap_or(2);
    let desired_rank = target_tier.and_then(target_band_rank).unwrap_or(2);

    let primary_foe = foes.iter().max_by_key(|f| f.count);
    let wipe_pct = enemy_win_pct.max(tpk_pct);

    if wipe_pct >= TPK_ALERT_THRESHOLD_PCT && actual_rank > desired_rank {
        let risk_label = if tpk_pct >= TPK_ALERT_THRESHOLD_PCT {
            format!("TPK risk is {tpk_pct:.1}% (>= {TPK_ALERT_THRESHOLD_PCT:.0}%)")
        } else {
            format!("Enemy win rate is {enemy_win_pct:.1}% (>= {TPK_ALERT_THRESHOLD_PCT:.0}%)")
        };
        if let Some(foe) = primary_foe {
            if foe.count > 1 {
                return vec![BalanceAdjustment {
                    action: "remove".to_string(),
                    creature_id: Some(foe.id.clone()),
                    delta: -1,
                    summary: format!(
                        "{risk_label}; try removing 1 `{}` ({} -> {})",
                        foe.id,
                        foe.count,
                        foe.count - 1
                    ),
                }];
            }
            return vec![BalanceAdjustment {
                action: "weaken".to_string(),
                creature_id: Some(foe.id.clone()),
                delta: 0,
                summary: format!(
                    "{risk_label} against a single `{}`; consider reducing its HP, giving the party a short rest first, or adding an ally",
                    foe.id
                ),
            }];
        }
    }

    if actual_rank > desired_rank {
        if let Some(foe) = primary_foe {
            if foe.count > 1 {
                return vec![BalanceAdjustment {
                    action: "remove".to_string(),
                    creature_id: Some(foe.id.clone()),
                    delta: -1,
                    summary: format!(
                        "Encounter reads `{actual_band}` (harder than target); consider removing 1 `{}` ({} -> {})",
                        foe.id,
                        foe.count,
                        foe.count - 1
                    ),
                }];
            }
            return vec![BalanceAdjustment {
                action: "weaken".to_string(),
                creature_id: Some(foe.id.clone()),
                delta: 0,
                summary: format!(
                    "Encounter reads `{actual_band}` (harder than target) against a single `{}`; consider reducing its HP, giving the party a short rest first, or adding an ally",
                    foe.id
                ),
            }];
        }
    }

    if actual_rank < desired_rank {
        if let Some(foe) = primary_foe {
            return vec![BalanceAdjustment {
                action: "add".to_string(),
                creature_id: Some(foe.id.clone()),
                delta: 1,
                summary: format!(
                    "Encounter reads `{actual_band}` (softer than target, party wins {party_win_pct:.1}% with {avg_party_hp_remaining_pct:.1}% HP left); consider adding 1 `{}` ({} -> {})",
                    foe.id,
                    foe.count,
                    foe.count + 1
                ),
            }];
        }
    }

    vec![BalanceAdjustment {
        action: "keep".to_string(),
        creature_id: None,
        delta: 0,
        summary: format!(
            "Encounter reads `{actual_band}` (party win {party_win_pct:.1}%, enemy win {enemy_win_pct:.1}%, TPK {tpk_pct:.1}%, avg party HP left {avg_party_hp_remaining_pct:.1}%); composition fits target"
        ),
    }]
}

/// Format a `BalanceReport` for terminal output.
pub fn format_balance_report(report: &BalanceReport) -> String {
    let mut lines = Vec::new();
    let mode_tag = if report.from_party_state {
        "from-party-state"
    } else {
        "full-hp"
    };
    lines.push(format!(
        "Encounter Balance ({}, {} runs, {mode_tag})",
        report.ruleset, report.runs
    ));
    let foe_list: Vec<String> = report
        .foes
        .iter()
        .map(|f| format!("{} x{}", f.id, f.count))
        .collect();
    lines.push(format!("Foes: {}", foe_list.join(", ")));
    if let Some(budget) = &report.static_budget {
        lines.push(format!(
            "Static Budget: {} ({} adjusted XP / {} raw XP)",
            budget.difficulty, budget.adjusted_xp, budget.raw_xp
        ));
    }
    lines.push(format!(
        "Outcomes: party win {:.1}% | enemy win {:.1}% | TPK {:.1}% | draw {:.1}% | timeout {:.1}%",
        report.party_win_pct,
        report.enemy_win_pct,
        report.tpk_pct,
        report.draw_pct,
        report.timeout_pct
    ));
    lines.push(format!(
        "Pacing: avg {:.1} rounds (median {:.0}) | avg party HP remaining {:.1}% | risk: {}{}",
        report.avg_rounds,
        report.median_rounds,
        report.avg_party_hp_remaining_pct,
        report.risk_band,
        if report.tpk_alert {
            " [TPK ALERT]"
        } else if report.enemy_win_pct >= TPK_ALERT_THRESHOLD_PCT {
            " [HIGH DEFEAT RISK]"
        } else {
            ""
        }
    ));
    lines.push("Party:".to_string());
    for member in &report.party_members {
        lines.push(format!(
            "  - {} (start {}/{}): avg end HP {:.1}/{}, down {:.1}%, dead {:.1}%",
            member.name,
            member.start_hp,
            member.max_hp,
            member.avg_end_hp,
            member.max_hp,
            member.down_pct,
            member.dead_pct
        ));
    }
    if !report.suggestions.is_empty() {
        lines.push("Suggestions:".to_string());
        for s in &report.suggestions {
            lines.push(format!("  - {}", s.summary));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn risk_band_and_suggestions_account_for_enemy_wins_without_full_death() {
        assert_eq!(classify_risk_band(65.0, 35.0, 0.0, 40.0), "deadly");
        assert_eq!(classify_risk_band(85.0, 15.0, 0.0, 45.0), "high");
        let boss = vec![MonsterSpec {
            id: "ogre-boss".to_string(),
            count: 1,
        }];
        let suggestions = build_suggestions(&boss, 65.0, 35.0, 0.0, 40.0, Some("moderate"));
        assert_eq!(suggestions[0].action, "weaken");
        assert!(
            suggestions[0].summary.contains("Enemy win rate is 35.0%"),
            "{}",
            suggestions[0].summary
        );
    }
}
