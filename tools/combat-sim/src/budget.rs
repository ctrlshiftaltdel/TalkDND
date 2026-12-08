//! Read-only encounter budget & difficulty assessment (DEC-C5, DEC-C6).
//!
//! All XP thresholds, budgets, monster-count multipliers, party-size shifts,
//! and CR-to-XP mappings come strictly from `ContentRegistry.rules.encounter_budget`
//! (`LetsPlay/Rules/combat/<edition>/rules.yaml`). Zero rule tables or edition
//! branches are hardcoded here, and a missing table errors explicitly without
//! falling back to another edition.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::content::schema::{
    Creature, EncounterBudgetMode, EncounterBudgetRules, EncounterMultiplierRules,
};
use crate::content::ContentRegistry;

/// One monster specification (`id[:count]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonsterSpec {
    pub id: String,
    pub count: u32,
}

/// One raw CR specification (`cr[:count]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrSpec {
    pub cr: String,
    pub count: u32,
}

/// Input parameters for an encounter budget assessment.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BudgetRequest {
    pub party_levels: Vec<u32>,
    pub monsters: Vec<MonsterSpec>,
    pub crs: Vec<CrSpec>,
}

/// Where a monster's unit XP came from (DEC-C6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum XpSource {
    /// Read directly from `creature.xp`.
    CreatureXp,
    /// Looked up from `creature.cr` via `rules.encounter_budget.cr_xp`.
    CreatureCrTable,
    /// Looked up from an explicit `--cr` entry via `rules.encounter_budget.cr_xp`.
    ExplicitCrTable,
}

/// Resolved monster/CR line item in the budget report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetMonsterEntry {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creature_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cr: Option<String>,
    pub count: u32,
    pub unit_xp: u32,
    pub total_xp: u64,
    pub xp_source: XpSource,
}

/// Total party threshold or budget for one difficulty tier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierTotal {
    pub id: String,
    pub label: String,
    pub xp: u64,
}

/// Remaining XP relative to one difficulty tier (`budget_xp - evaluated_xp`).
/// Positive means remaining headroom under the budget; negative means overage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierHeadroom {
    pub id: String,
    pub label: String,
    pub budget_xp: u64,
    pub remaining_xp: i64,
}

/// Whether party size shifted the multiplier step (2014-style multiplier rules).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartySizeShift {
    None,
    SmallPartyUp,
    LargePartyDown,
}

/// Multiplier breakdown when `rules.encounter_budget.multipliers` is configured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultiplierBreakdown {
    pub base: f64,
    pub effective: f64,
    pub party_size_shift: PartySizeShift,
    pub capped: bool,
}

/// Structured result of an encounter budget assessment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BudgetReport {
    pub ruleset: String,
    pub mode: EncounterBudgetMode,
    pub party_levels: Vec<u32>,
    pub party_size: usize,
    pub tiers: Vec<TierTotal>,
    pub monsters: Vec<BudgetMonsterEntry>,
    pub total_monsters: u32,
    pub raw_xp: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multiplier: Option<MultiplierBreakdown>,
    pub adjusted_xp: u64,
    pub difficulty: String,
    /// Remaining XP headroom for the matched/limiting budget tier in `budgets`
    /// mode (negative when exceeding the highest budget).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining_budget: Option<i64>,
    /// Per-tier headroom (`tier_xp - evaluated_xp`).
    pub tier_headroom: Vec<TierHeadroom>,
}

/// Parse comma-separated PC levels (e.g. `"5,5,5,5"`).
pub fn parse_party_levels(raw: &str) -> Result<Vec<u32>> {
    let mut levels = Vec::new();
    for part in raw.split(',') {
        let token = part.trim();
        if token.is_empty() {
            bail!("invalid `--party` value `{raw}`: empty level entry");
        }
        let level: u32 = token
            .parse()
            .with_context(|| format!("invalid party level `{token}`: expected integer 1..=20"))?;
        if !(1..=20).contains(&level) {
            bail!("invalid party level `{level}`: expected level between 1 and 20");
        }
        levels.push(level);
    }
    if levels.is_empty() {
        bail!("`--party` must specify at least one character level (1..=20)");
    }
    Ok(levels)
}

/// Parse comma-separated `id[:count]` monster specifications.
pub fn parse_monster_specs(raw: &str) -> Result<Vec<MonsterSpec>> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let token = part.trim();
        if token.is_empty() {
            bail!("invalid `--monsters` value `{raw}`: empty monster entry");
        }
        let (id, count) = split_count(token, "monster")?;
        if id.is_empty() {
            bail!("invalid `--monsters` entry `{token}`: missing creature id");
        }
        out.push(MonsterSpec {
            id: id.to_string(),
            count,
        });
    }
    Ok(out)
}

/// Parse comma-separated `cr[:count]` specifications (e.g. `"3:2,5:1"` or `"1/4:4"`).
pub fn parse_cr_specs(raw: &str) -> Result<Vec<CrSpec>> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let token = part.trim();
        if token.is_empty() {
            bail!("invalid `--cr` value `{raw}`: empty CR entry");
        }
        let (cr, count) = split_count(token, "CR")?;
        if !Creature::is_valid_cr(cr) {
            bail!(
                "invalid CR `{cr}`: expected `0`, `1/8`, `1/4`, `1/2`, or an integer from `1` to `30`"
            );
        }
        out.push(CrSpec {
            cr: cr.to_string(),
            count,
        });
    }
    Ok(out)
}

fn split_count<'a>(token: &'a str, kind: &str) -> Result<(&'a str, u32)> {
    match token.split_once(':') {
        None => Ok((token.trim(), 1)),
        Some((head, tail)) => {
            if tail.contains(':') {
                bail!("invalid {kind} entry `{token}`: expected `<value>[:<count>]`");
            }
            let count: u32 = tail.trim().parse().with_context(|| {
                format!(
                    "invalid count `{tail}` in {kind} entry `{token}`: expected positive integer"
                )
            })?;
            if count == 0 {
                bail!("invalid {kind} entry `{token}`: count must be at least 1");
            }
            Ok((head.trim(), count))
        }
    }
}

/// Evaluate an encounter's XP budget and difficulty strictly from the loaded
/// ruleset's `rules.encounter_budget` tables.
pub fn evaluate_budget(
    registry: &ContentRegistry,
    request: &BudgetRequest,
) -> Result<BudgetReport> {
    let rules = registry.rules.encounter_budget.as_ref().ok_or_else(|| {
        anyhow!(
            "encounter budget rules are not configured for ruleset `{}` (no fallback to another edition); define `rules.encounter_budget` in the edition's rules.yaml",
            registry.ruleset
        )
    })?;

    if request.party_levels.is_empty() {
        bail!("party must contain at least one character level");
    }
    if request.monsters.is_empty() && request.crs.is_empty() {
        bail!("specify at least one monster via `--monsters` or `--cr`");
    }
    if rules.tiers.is_empty() {
        bail!("rules.encounter_budget.tiers is empty");
    }

    let party_size = request.party_levels.len();
    let tiers = compute_party_tiers(rules, &request.party_levels)?;
    let entries = resolve_entries(registry, rules, &request.monsters, &request.crs)?;

    let mut total_monsters: u32 = 0;
    let mut raw_xp: u64 = 0;
    for entry in &entries {
        total_monsters = total_monsters
            .checked_add(entry.count)
            .ok_or_else(|| anyhow!("total monster count overflowed"))?;
        raw_xp = raw_xp
            .checked_add(entry.total_xp)
            .ok_or_else(|| anyhow!("total encounter XP overflowed"))?;
    }

    let (multiplier, adjusted_xp) = match &rules.multipliers {
        Some(mult_rules) => {
            let breakdown = compute_multiplier(mult_rules, total_monsters, party_size)?;
            let adjusted = ((raw_xp as f64) * breakdown.effective).round() as u64;
            (Some(breakdown), adjusted)
        }
        None => (None, raw_xp),
    };

    let (difficulty, remaining_budget) = classify_difficulty(rules, &tiers, adjusted_xp)?;
    let tier_headroom = tiers
        .iter()
        .map(|tier| TierHeadroom {
            id: tier.id.clone(),
            label: tier.label.clone(),
            budget_xp: tier.xp,
            remaining_xp: (tier.xp as i64) - (adjusted_xp as i64),
        })
        .collect();

    let ruleset = rules
        .edition
        .clone()
        .unwrap_or_else(|| registry.ruleset.clone());

    Ok(BudgetReport {
        ruleset,
        mode: rules.mode,
        party_levels: request.party_levels.clone(),
        party_size,
        tiers,
        monsters: entries,
        total_monsters,
        raw_xp,
        multiplier,
        adjusted_xp,
        difficulty,
        remaining_budget,
        tier_headroom,
    })
}

fn compute_party_tiers(
    rules: &EncounterBudgetRules,
    party_levels: &[u32],
) -> Result<Vec<TierTotal>> {
    let mut totals: Vec<TierTotal> = rules
        .tiers
        .iter()
        .map(|tier| TierTotal {
            id: tier.id.clone(),
            label: tier.label.clone(),
            xp: 0,
        })
        .collect();

    for &level in party_levels {
        let row = rules.per_character_xp.get(&level).ok_or_else(|| {
            anyhow!(
                "party level `{level}` is not present in rules.encounter_budget.per_character_xp"
            )
        })?;
        for total in &mut totals {
            let per_pc = row.get(&total.id).ok_or_else(|| {
                anyhow!(
                    "rules.encounter_budget.per_character_xp[{level}] is missing tier `{}`",
                    total.id
                )
            })?;
            total.xp = total
                .xp
                .checked_add(u64::from(*per_pc))
                .ok_or_else(|| anyhow!("party XP budget overflowed"))?;
        }
    }

    Ok(totals)
}

fn resolve_entries(
    registry: &ContentRegistry,
    rules: &EncounterBudgetRules,
    monsters: &[MonsterSpec],
    crs: &[CrSpec],
) -> Result<Vec<BudgetMonsterEntry>> {
    let mut entries = Vec::with_capacity(monsters.len() + crs.len());

    for spec in monsters {
        if spec.count == 0 {
            bail!("monster `{}` count must be at least 1", spec.id);
        }
        let creature = registry.resolve_creature(&spec.id)?;
        let (unit_xp, xp_source) = match creature.xp {
            Some(xp) => (xp, XpSource::CreatureXp),
            None => {
                let cr = creature.cr.as_deref().ok_or_else(|| {
                    anyhow!(
                        "creature `{}` has neither `xp` nor `cr` metadata for encounter budget lookup",
                        spec.id
                    )
                })?;
                let xp = *rules.cr_xp.get(cr).ok_or_else(|| {
                    anyhow!(
                        "creature `{}` has CR `{cr}`, which is missing from rules.encounter_budget.cr_xp",
                        spec.id
                    )
                })?;
                (xp, XpSource::CreatureCrTable)
            }
        };
        let total_xp = u64::from(unit_xp)
            .checked_mul(u64::from(spec.count))
            .ok_or_else(|| anyhow!("monster XP overflowed for `{}`", spec.id))?;
        entries.push(BudgetMonsterEntry {
            label: creature.display_name().to_string(),
            creature_id: Some(spec.id.clone()),
            cr: creature.cr.clone(),
            count: spec.count,
            unit_xp,
            total_xp,
            xp_source,
        });
    }

    for spec in crs {
        if spec.count == 0 {
            bail!("CR `{}` count must be at least 1", spec.cr);
        }
        if !Creature::is_valid_cr(&spec.cr) {
            bail!(
                "invalid CR `{}`: expected `0`, `1/8`, `1/4`, `1/2`, or an integer from `1` to `30`",
                spec.cr
            );
        }
        let unit_xp = *rules.cr_xp.get(&spec.cr).ok_or_else(|| {
            anyhow!(
                "CR `{}` is not present in rules.encounter_budget.cr_xp",
                spec.cr
            )
        })?;
        let total_xp = u64::from(unit_xp)
            .checked_mul(u64::from(spec.count))
            .ok_or_else(|| anyhow!("CR XP overflowed for CR `{}`", spec.cr))?;
        entries.push(BudgetMonsterEntry {
            label: format!("CR {}", spec.cr),
            creature_id: None,
            cr: Some(spec.cr.clone()),
            count: spec.count,
            unit_xp,
            total_xp,
            xp_source: XpSource::ExplicitCrTable,
        });
    }

    Ok(entries)
}

fn compute_multiplier(
    mult: &EncounterMultiplierRules,
    total_monsters: u32,
    party_size: usize,
) -> Result<MultiplierBreakdown> {
    if mult.steps.is_empty() {
        bail!("rules.encounter_budget.multipliers.steps is empty");
    }
    let bracket = mult
        .brackets
        .iter()
        .find(|b| {
            total_monsters >= b.min_monsters
                && b.max_monsters.is_none_or(|max| total_monsters <= max)
        })
        .ok_or_else(|| {
            anyhow!(
                "no monster-count multiplier bracket covers {total_monsters} monster(s) in rules.encounter_budget.multipliers"
            )
        })?;
    let base_step = bracket.step;
    let base = *mult.steps.get(base_step).ok_or_else(|| {
        anyhow!(
            "multiplier step {base_step} is out of range for steps length {}",
            mult.steps.len()
        )
    })?;
    let last_step = mult.steps.len() - 1;

    let (effective_step, party_size_shift, capped) =
        if mult.small_party_max.is_some_and(|max| party_size <= max) {
            let next = (base_step + 1).min(last_step);
            (next, PartySizeShift::SmallPartyUp, next == base_step)
        } else if mult.large_party_min.is_some_and(|min| party_size >= min) {
            let prev = base_step.saturating_sub(1);
            (prev, PartySizeShift::LargePartyDown, prev == base_step)
        } else {
            (base_step, PartySizeShift::None, false)
        };

    let effective = *mult.steps.get(effective_step).ok_or_else(|| {
        anyhow!(
            "effective multiplier step {effective_step} is out of range for steps length {}",
            mult.steps.len()
        )
    })?;

    Ok(MultiplierBreakdown {
        base,
        effective,
        party_size_shift,
        capped,
    })
}

fn classify_difficulty(
    rules: &EncounterBudgetRules,
    tiers: &[TierTotal],
    evaluated_xp: u64,
) -> Result<(String, Option<i64>)> {
    let first = tiers
        .first()
        .ok_or_else(|| anyhow!("rules.encounter_budget.tiers is empty"))?;
    let last = tiers
        .last()
        .ok_or_else(|| anyhow!("rules.encounter_budget.tiers is empty"))?;

    match rules.mode {
        EncounterBudgetMode::Thresholds => {
            if evaluated_xp < first.xp {
                return Ok((rules.below_first_label.clone(), None));
            }
            let mut matched = &first.label;
            for tier in tiers {
                if evaluated_xp >= tier.xp {
                    matched = &tier.label;
                }
            }
            Ok((matched.clone(), None))
        }
        EncounterBudgetMode::Budgets => {
            if evaluated_xp < first.xp {
                return Ok((
                    rules.below_first_label.clone(),
                    Some((first.xp as i64) - (evaluated_xp as i64)),
                ));
            }
            if evaluated_xp == first.xp {
                return Ok((first.label.clone(), Some(0)));
            }
            for tier in tiers.iter().skip(1) {
                if evaluated_xp <= tier.xp {
                    return Ok((
                        tier.label.clone(),
                        Some((tier.xp as i64) - (evaluated_xp as i64)),
                    ));
                }
            }
            let above = rules
                .above_last_label
                .clone()
                .ok_or_else(|| anyhow!("rules.encounter_budget.above_last_label is missing"))?;
            Ok((above, Some((last.xp as i64) - (evaluated_xp as i64))))
        }
    }
}

/// Render a human-readable report suitable for terminal output.
pub fn format_budget_report(report: &BudgetReport) -> String {
    let mut lines = Vec::new();
    let mode_label = match report.mode {
        EncounterBudgetMode::Thresholds => "thresholds",
        EncounterBudgetMode::Budgets => "budgets",
    };
    lines.push(format!(
        "Encounter Budget ({} {mode_label})",
        report.ruleset
    ));

    let levels_text: Vec<String> = report
        .party_levels
        .iter()
        .map(ToString::to_string)
        .collect();
    let pc_word = if report.party_size == 1 { "PC" } else { "PCs" };
    lines.push(format!(
        "Party: {} {pc_word} (levels: {})",
        report.party_size,
        levels_text.join(", ")
    ));

    let tier_heading = match report.mode {
        EncounterBudgetMode::Thresholds => "Thresholds",
        EncounterBudgetMode::Budgets => "Budgets",
    };
    let tier_summary: Vec<String> = report
        .tiers
        .iter()
        .map(|tier| format!("{} {}", tier.label, tier.xp))
        .collect();
    lines.push(format!("{tier_heading}: {} XP", tier_summary.join(" | ")));

    lines.push(format!("Monsters ({} total):", report.total_monsters));
    for entry in &report.monsters {
        let detail = match (&entry.creature_id, &entry.cr) {
            (Some(id), Some(cr)) => format!("{} ({id}, CR {cr})", entry.label),
            (Some(id), None) => format!("{} ({id})", entry.label),
            (None, _) => entry.label.clone(),
        };
        lines.push(format!(
            "  - {detail} x{}: {} XP each = {} XP",
            entry.count, entry.unit_xp, entry.total_xp
        ));
    }

    match &report.multiplier {
        Some(mult) => {
            lines.push(format!("Raw XP: {} XP", report.raw_xp));
            let shift_note = match mult.party_size_shift {
                PartySizeShift::None => {
                    format!(
                        "base x{:.1}, {} monster(s)",
                        mult.base, report.total_monsters
                    )
                }
                PartySizeShift::SmallPartyUp => {
                    if mult.capped {
                        format!(
                            "base x{:.1}, small party of {} capped at x{:.1}",
                            mult.base, report.party_size, mult.effective
                        )
                    } else {
                        format!(
                            "base x{:.1}, shifted up for small party of {}",
                            mult.base, report.party_size
                        )
                    }
                }
                PartySizeShift::LargePartyDown => {
                    if mult.capped {
                        format!(
                            "base x{:.1}, large party of {} floored at x{:.1}",
                            mult.base, report.party_size, mult.effective
                        )
                    } else {
                        format!(
                            "base x{:.1}, shifted down for large party of {}",
                            mult.base, report.party_size
                        )
                    }
                }
            };
            lines.push(format!("Multiplier: x{:.1} ({shift_note})", mult.effective));
            lines.push(format!("Adjusted XP: {} XP", report.adjusted_xp));
            lines.push(format!("Difficulty: {}", report.difficulty));
        }
        None => {
            lines.push(format!(
                "Total XP: {} XP (no monster-count multiplier)",
                report.raw_xp
            ));
            lines.push(format!("Difficulty: {}", report.difficulty));
            if let Some(remaining) = report.remaining_budget {
                let headroom_list: Vec<String> = report
                    .tier_headroom
                    .iter()
                    .map(|h| format!("{} {:+}", h.label, h.remaining_xp))
                    .collect();
                let summary = if remaining < 0 {
                    format!(
                        "exceeds {} budget by {} XP",
                        report
                            .tiers
                            .last()
                            .map(|t| t.label.as_str())
                            .unwrap_or("top"),
                        remaining.unsigned_abs()
                    )
                } else if let Some(first) = report.tiers.first() {
                    if report.raw_xp < first.xp {
                        format!("{remaining} XP below {} budget", first.label)
                    } else {
                        format!("{remaining} XP remaining in {} budget", report.difficulty)
                    }
                } else {
                    format!("{remaining} XP remaining")
                };
                lines.push(format!(
                    "Headroom: {summary} ({})",
                    headroom_list.join(" | ")
                ));
            }
        }
    }

    lines.join("\n")
}
