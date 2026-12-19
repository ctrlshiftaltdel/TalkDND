use super::*;

/// YAML for the ad-hoc `quick` scene and encounter (default `grid` mode).
pub fn quick_yaml(foes: &[String], distance: i32, light: &str) -> Result<String> {
    quick_yaml_with_mode(foes, distance, light, QuickModeArg::Grid)
}

/// YAML for the ad-hoc `quick` scene and encounter in `grid` or `totm` mode.
pub fn quick_yaml_with_mode(
    foes: &[String],
    distance: i32,
    light: &str,
    mode: QuickModeArg,
) -> Result<String> {
    if !["bright", "dim", "dark"].contains(&light) {
        bail!("--light must be bright, dim or dark");
    }
    if distance < 0 {
        bail!("--distance must be 0 or more");
    }
    let default_zone = match mode {
        QuickModeArg::Grid => "far",
        QuickModeArg::Totm => {
            if distance <= 5 {
                "engaged"
            } else if distance <= 35 {
                "near"
            } else {
                "far"
            }
        }
    };
    let mut members = String::new();
    for spec in foes {
        let (rest, zone) = match spec.split_once('@') {
            Some((r, z)) => (r, z.trim()),
            None => (spec.as_str(), default_zone),
        };
        match mode {
            QuickModeArg::Grid => {
                if zone != "near" && zone != "far" {
                    bail!("foe zone must be `near` or `far`, got `{zone}`");
                }
            }
            QuickModeArg::Totm => {
                if !matches!(zone, "engaged" | "near" | "far") {
                    bail!(
                        "foe zone in totm mode must be `engaged`, `near`, or `far`, got `{zone}`"
                    );
                }
            }
        }
        let (id, count) = match rest.split_once(':') {
            Some((i, n)) => (
                i.trim(),
                n.trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| anyhow!("bad count in `{spec}`"))?,
            ),
            None => (rest.trim(), 1),
        };
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            bail!("bad creature id in `{spec}`");
        }
        members.push_str(&format!(
            "      - {{creature: {id}, count: {count}, zone: {zone}}}\n"
        ));
    }
    match mode {
        QuickModeArg::Grid => {
            // A grid so creatures really close the distance: 5 rows, the party in
            // the left column (`n`), foes in `f` exactly `distance` ft away (rounded
            // down to a 5 ft cell, at least one cell apart).
            let gap = (distance / 5).max(1) as usize;
            let row = format!("n{}f", ".".repeat(gap - 1));
            let rows: String = (0..5).map(|_| format!("        - \"{row}\"\n")).collect();
            Ok(format!(
                "scenes:\n  - id: quick-scene\n    name: Quick encounter\n    mode: grid\n    light: {light}\n    grid:\n      cell: 5\n      legend:\n        \".\": {{}}\n        \"n\": {{zone: near}}\n        \"f\": {{zone: far}}\n      rows:\n{rows}encounters:\n  - id: quick\n    name: Quick encounter\n    scene: quick-scene\n    party_zone: near\n    members:\n{members}"
            ))
        }
        QuickModeArg::Totm => {
            // Theater of the Mind 3-band zone graph: engaged (近身) <-> near (中距, 30 ft) <-> far (远距, 60 ft).
            Ok(format!(
                "scenes:\n  - id: quick-scene\n    name: Quick encounter (ToTM)\n    mode: zones\n    light: {light}\n    zones:\n      - id: engaged\n        name: Engaged (近身)\n      - id: near\n        name: Near (中距)\n      - id: far\n        name: Far (远距)\n    edges:\n      - {{a: engaged, b: near, distance: 30}}\n      - {{a: near, b: far, distance: 60}}\nencounters:\n  - id: quick\n    name: Quick encounter (ToTM)\n    scene: quick-scene\n    party_zone: engaged\n    members:\n{members}"
            ))
        }
    }
}

/// DMG p.249 Theater of the Mind AoE target estimate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AoeEstimate {
    pub shape: &'static str,
    pub size_ft: i32,
    pub density: &'static str,
    pub base_targets: u32,
    pub estimated_targets: u32,
    pub formula: &'static str,
    pub source: &'static str,
}

/// Estimate affected targets in Theater of the Mind using 2014 DMG p.249
/// "Adjudicating Areas of Effect" (rounded up, minimum 1).
pub fn estimate_aoe(
    shape: AoeShapeArg,
    size_ft: i32,
    density: AoeDensityArg,
) -> Result<AoeEstimate> {
    if size_ft <= 0 {
        bail!("--size must be a positive number of feet (got {size_ft})");
    }
    let size = size_ft as u32;
    let (divisor, formula) = match shape {
        AoeShapeArg::Cone => (10u32, "ceil(size / 10)"),
        AoeShapeArg::Cube => (5u32, "ceil(size / 5)"),
        AoeShapeArg::Cylinder => (5u32, "ceil(radius / 5)"),
        AoeShapeArg::Sphere => (5u32, "ceil(radius / 5)"),
        AoeShapeArg::Line => (30u32, "ceil(length / 30)"),
    };
    let base_targets = size.div_ceil(divisor).max(1);
    let estimated_targets = match density {
        AoeDensityArg::Normal => base_targets,
        AoeDensityArg::Clustered => base_targets + (base_targets / 2).max(1),
        AoeDensityArg::Spread => base_targets.saturating_sub(1).max(1),
    };
    Ok(AoeEstimate {
        shape: shape.as_str(),
        size_ft,
        density: density.as_str(),
        base_targets,
        estimated_targets,
        formula,
        source: "2014 DMG p.249 (Adjudicating Areas of Effect)",
    })
}

pub(super) fn run_aoe(
    json: bool,
    shape: AoeShapeArg,
    size_ft: i32,
    density: AoeDensityArg,
) -> Result<()> {
    let est = estimate_aoe(shape, size_ft, density)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&est).context("failed to serialize AoE estimate")?
        );
    } else {
        println!(
            "ToTM AoE estimate ({} {} ft, density {}): {} target(s) (base {}, formula {}; {})",
            est.shape,
            est.size_ft,
            est.density,
            est.estimated_targets,
            est.base_targets,
            est.formula,
            est.source
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_balance(
    sources: &ContentSources,
    rules_override: Option<&str>,
    seed: Option<u64>,
    json: bool,
    foes: Vec<String>,
    party: Option<String>,
    from_party_state: bool,
    runs: u32,
    max_rounds: u32,
    target_tier: Option<String>,
    distance: i32,
    light: String,
    in_lair: bool,
    ai_strategy: AiStrategy,
    threads: Option<usize>,
) -> Result<()> {
    let registry = load_content_with_ruleset(sources, rules_override)?;
    let party_ids = resolve_party(sources, party)?;
    let party_state = if from_party_state {
        let ps_path = party_state_path(sources).ok_or_else(|| {
            anyhow!(
                "--from-party-state requested, but no `party-state.yaml` was found for this campaign/save"
            )
        })?;
        Some(crate::party::PartyState::load(&ps_path)?)
    } else {
        None
    };

    let request = crate::balance::BalanceRequest {
        foes,
        party: party_ids,
        party_state,
        runs,
        max_rounds,
        target_tier,
        distance,
        light,
        in_lair,
        ai_strategy,
        threads,
        seed,
    };
    let report = crate::balance::evaluate_balance(&registry, &request)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).context("failed to serialize balance report")?
        );
    } else {
        println!("{}", crate::balance::format_balance_report(&report));
    }
    Ok(())
}

#[derive(Debug, Clone, Default)]
pub(super) struct EncounterOptionOverrides {
    pub flanking: Option<bool>,
    pub massive_damage: Option<bool>,
    pub morale: Option<bool>,
    pub spell_points: Option<bool>,
    pub encumbrance: Option<bool>,
    pub options_from: Option<PathBuf>,
}

fn resolve_options_sidecar(
    sources: &ContentSources,
    save: Option<&Path>,
    explicit: Option<&Path>,
) -> Result<Option<crate::state::CombatOptionsSidecar>> {
    if let Some(path) = explicit {
        if !path.is_file() {
            bail!("--options-from path does not exist: {}", path.display());
        }
        return crate::state::CombatOptionsSidecar::load(path);
    }
    if let Some(state_dir) = manifest_state_dir(sources) {
        let candidate = state_dir.join(crate::state::COMBAT_OPTIONS_FILE);
        if candidate.is_file() {
            return crate::state::CombatOptionsSidecar::load(&candidate);
        }
    }
    if let Some(save_dir) = save {
        let candidate = save_dir
            .join("combat")
            .join(crate::state::COMBAT_OPTIONS_FILE);
        if candidate.is_file() {
            return crate::state::CombatOptionsSidecar::load(&candidate);
        }
    }
    Ok(None)
}

fn merge_encounter_options(
    sidecar: Option<&crate::state::CombatOptionsSidecar>,
    overrides: &EncounterOptionOverrides,
) -> crate::state::EncounterOptions {
    let base = sidecar.map(|s| s.optional_rules).unwrap_or_default();
    crate::state::EncounterOptions {
        flanking: overrides.flanking.unwrap_or(base.flanking),
        massive_damage: overrides.massive_damage.unwrap_or(base.massive_damage),
        morale: overrides.morale.unwrap_or(base.morale),
        spell_points: overrides.spell_points.unwrap_or(base.spell_points),
        encumbrance: overrides.encumbrance.unwrap_or(base.encumbrance),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn quick_state(
    sources: &ContentSources,
    ruleset: Option<&str>,
    save: Option<&Path>,
    requested: Option<&Path>,
    foes: &[String],
    party: Option<String>,
    distance: i32,
    light: &str,
    mode: Option<QuickModeArg>,
    in_lair: bool,
    option_overrides: EncounterOptionOverrides,
) -> Result<()> {
    let sidecar = resolve_options_sidecar(sources, save, option_overrides.options_from.as_deref())?;
    let effective_mode = match mode {
        Some(explicit) => explicit,
        None => {
            let state_name = requested
                .and_then(|p| p.file_stem())
                .and_then(|s| s.to_str())
                .map(|s| s.strip_suffix(".state").unwrap_or(s));
            let hardness = sidecar
                .as_ref()
                .map(|s| s.effective_hardness(None, state_name))
                .unwrap_or("tactical");
            if hardness.eq_ignore_ascii_case("narrative") {
                QuickModeArg::Totm
            } else {
                QuickModeArg::Grid
            }
        }
    };
    let yaml = quick_yaml_with_mode(foes, distance, light, effective_mode)?;
    let dir = std::env::temp_dir().join(format!("combat-sim-quick-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("quick.yaml");
    crate::fsutil::atomic_write(&file, yaml.as_bytes())?;
    let mut sources = sources.clone();
    sources.adventures.push(file);
    let result = new_state(
        &sources,
        ruleset,
        save,
        requested,
        "quick".into(),
        party,
        None,
        Vec::new(),
        in_lair,
        option_overrides,
    );
    let _ = std::fs::remove_dir_all(&dir);
    result
}

#[allow(clippy::too_many_arguments)]
pub(super) fn new_state(
    sources: &ContentSources,
    ruleset: Option<&str>,
    save: Option<&Path>,
    requested: Option<&Path>,
    encounter: String,
    party: Option<String>,
    party_zone: Option<String>,
    add: Vec<String>,
    in_lair: bool,
    option_overrides: EncounterOptionOverrides,
) -> Result<()> {
    let sidecar = resolve_options_sidecar(sources, save, option_overrides.options_from.as_deref())?;
    let encounter_options = merge_encounter_options(sidecar.as_ref(), &option_overrides);
    let content = load_content_with_ruleset(sources, ruleset)?;
    let party = resolve_party(sources, party).unwrap_or_else(|error| {
        eprintln!("warning: {error}");
        Vec::new()
    });
    let adds = add
        .iter()
        .map(|spec| AddSpec::parse(spec))
        .collect::<Result<Vec<_>>>()?;
    let options = NewEncounter {
        encounter,
        party,
        party_zone,
        adds,
        in_lair,
    };
    let mut state = EncounterState::from_encounter(content, &options)?;
    state.encounter_options = encounter_options;
    if let Some(desc) = state.encounter_options.describe_enabled() {
        state.log.push(format!("Optional rules active: {desc}"));
    }
    let state_dir = manifest_state_dir(sources);
    let path = resolve_state_path(requested, state_dir.as_deref());
    // Party state is used only for encounters saved in the save's state_dir,
    // so scratch states elsewhere never touch it.
    let in_state_dir = match (&state_dir, path.parent()) {
        (Some(dir), Some(parent)) => same_dir(dir, parent),
        _ => false,
    };
    if in_state_dir {
        if let Some(party_path) = party_state_path(sources) {
            let party = crate::party::PartyState::load(&party_path)?;
            let mut applied = Vec::new();
            for combatant in &mut state.combatants {
                if combatant.side.as_str() != "party" {
                    continue;
                }
                if let Some(member) = party.members.get(combatant.creature_id()) {
                    member.apply(combatant);
                    applied.push(format!(
                        "{} HP {}/{}",
                        combatant.name, combatant.hp, combatant.max_hp
                    ));
                }
            }
            if !applied.is_empty() {
                state
                    .log
                    .push(format!("Party state loaded: {}", applied.join(", ")));
            }
            let absolute = party_path
                .parent()
                .and_then(|dir| dir.canonicalize().ok())
                .map(|dir| dir.join(crate::party::FILE_NAME))
                .unwrap_or(party_path);
            state.party_state = Some(absolute);
        }
    }
    if let Some(save) = crate::encounter_lifecycle::owner(&path)? {
        if state.party_state.is_some() {
            crate::encounter_lifecycle::verify_party_link(&save, &state)?;
            state.registration = Some(crate::encounter_lifecycle::Registration::open());
            state.refresh_schema_version();
        }
    }
    state.save(&path).map_err(|err| {
        err.context(format!(
            "写入遭遇状态失败（{}），尚未写入 party，尚未追加日志（多文件写入不是事务）",
            path.display()
        ))
    })?;
    for line in &state.log {
        println!("{line}");
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub(super) struct SimRunOutput {
    log: Vec<String>,
    summary: SimSummary,
}

#[derive(Debug, Serialize)]
pub(super) struct SimSummary {
    outcome: String,
    winner: Option<String>,
    timed_out: bool,
    rounds: u32,
    hp_per_side: BTreeMap<String, i32>,
    combatants: Vec<SimCombatantSummary>,
}

#[derive(Debug, Serialize)]
pub(super) struct SimCombatantSummary {
    name: String,
    side: String,
    hp: i32,
    max_hp: i32,
    down: bool,
    dead: bool,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_simulate(
    sources: &ContentSources,
    ruleset: Option<&str>,
    state_name: Option<&Path>,
    seed: Option<u64>,
    json: bool,
    player: bool,
    mask: &crate::player::PlayerMask,
    encounter: Option<String>,
    party: Option<String>,
    from_state: Option<PathBuf>,
    runs: u32,
    max_rounds: u32,
    threads: Option<usize>,
    in_lair: bool,
    ai_strategy: AiStrategy,
) -> Result<()> {
    if runs == 0 {
        return Err(anyhow!("--runs must be at least 1"));
    }
    if max_rounds == 0 {
        return Err(anyhow!("--max-rounds must be at least 1"));
    }
    let state = if let Some(encounter) = encounter {
        let content = load_content_with_ruleset(sources, ruleset)?;
        let party = resolve_party(sources, party)?;
        let options = NewEncounter {
            encounter,
            party,
            party_zone: None,
            adds: Vec::new(),
            in_lair,
        };
        EncounterState::from_encounter_shared(Arc::new(content), &options)?
    } else if let Some(name) = from_state {
        let state_dir = manifest_state_dir(sources);
        let path = resolve_state_path(Some(&name), state_dir.as_deref());
        EncounterState::load(&path)
            .with_context(|| format!("failed to load state {}", path.display()))?
    } else {
        let Some(name) = state_name else {
            return Err(anyhow!(
                "simulate needs --encounter ID, --from-state NAME, or --state NAME"
            ));
        };
        let path = state_path(sources, Some(name));
        EncounterState::load(&path)
            .with_context(|| format!("failed to load state {}", path.display()))?
    };

    let sides: std::collections::BTreeSet<&str> = state
        .combatants
        .iter()
        .map(|combatant| combatant.side.as_str())
        .collect();
    if sides.len() < 2 {
        bail!(
            "simulate: only one side present ({}); pass --party a,b,c or set `party:` in the campaign manifest",
            sides.into_iter().collect::<Vec<_>>().join(", ")
        );
    }
    let ai = Ai::prepare_with(&state, ai_strategy);
    let replacements = if player {
        mask.replacements(&state)
    } else {
        Vec::new()
    };
    let mut rng = make_rng(seed);
    if runs == 1 {
        let meta: Vec<(String, String, i32)> = state
            .combatants
            .iter()
            .map(|combatant| {
                (
                    combatant.name.clone(),
                    combatant.side.as_str().to_string(),
                    combatant.max_hp,
                )
            })
            .collect();
        let mut log = state.log.clone();
        let outcome = sim::play(state, &ai, rng.as_mut(), max_rounds, &mut log)?;
        let mut hp_per_side: BTreeMap<String, i32> = BTreeMap::new();
        let combatants: Vec<SimCombatantSummary> = meta
            .iter()
            .enumerate()
            .map(|(index, (name, side, max_hp))| {
                let hp = outcome.hp.get(index).copied().unwrap_or(0);
                *hp_per_side.entry(side.clone()).or_default() += hp.max(0);
                SimCombatantSummary {
                    name: name.clone(),
                    side: side.clone(),
                    hp,
                    max_hp: *max_hp,
                    down: outcome.down.get(index).copied().unwrap_or(false),
                    dead: outcome.dead.get(index).copied().unwrap_or(false),
                }
            })
            .collect();
        let winner = match &outcome.outcome {
            Some(crate::state::CombatOutcome::Winner(side)) => Some(side.clone()),
            _ => None,
        };
        let summary = SimSummary {
            outcome: if outcome.timed_out && outcome.outcome.is_none() {
                "timeout".to_string()
            } else {
                outcome
                    .outcome
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "draw".to_string())
            },
            winner,
            timed_out: outcome.timed_out,
            rounds: outcome.rounds,
            hp_per_side: hp_per_side.clone(),
            combatants,
        };
        if json {
            let output = SimRunOutput { log, summary };
            let mut value =
                serde_json::to_value(&output).context("failed to serialize simulation")?;
            if player {
                if let Some(lines) = value.get_mut("log").and_then(|v| v.as_array_mut()) {
                    for line in lines {
                        if let Some(text) = line.as_str().map(str::to_string) {
                            *line = serde_json::Value::String(mask.line(&text, &replacements));
                        }
                    }
                }
                if let Some(list) = value
                    .get_mut("summary")
                    .and_then(|v| v.get_mut("combatants"))
                    .and_then(|v| v.as_array_mut())
                {
                    for c in list {
                        if let Some(name) =
                            c.get("name").and_then(|v| v.as_str()).map(str::to_string)
                        {
                            c["name"] = serde_json::Value::String(mask.line(&name, &replacements));
                        }
                    }
                }
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&value).context("failed to serialize simulation")?
            );
        } else {
            for line in &log {
                println!("{}", mask.line(line, &replacements));
            }
            println!("Result: {}", summary.outcome);
            println!("Rounds: {}", summary.rounds);
            let hp_text = summary
                .hp_per_side
                .iter()
                .map(|(side, hp)| format!("{side} {hp}"))
                .collect::<Vec<_>>()
                .join(", ");
            println!("HP left: {hp_text}");
            for combatant in &summary.combatants {
                let status = if combatant.dead {
                    "dead".to_string()
                } else if combatant.down {
                    "down".to_string()
                } else {
                    format!("{}/{}", combatant.hp, combatant.max_hp)
                };
                println!(
                    "  {} ({}): {}",
                    mask.line(&combatant.name, &replacements),
                    combatant.side,
                    status
                );
            }
        }
        return Ok(());
    }

    let threads = threads.unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map(|value| value.get())
            .unwrap_or(1)
    });
    let config = SimulationConfig {
        runs,
        max_rounds,
        threads,
        seed,
    };
    let report = sim::monte_carlo(&state, &ai, &config)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report)
                .context("failed to serialize simulation report")?
        );
    } else {
        println!(
            "runs: {}  threads: {}  elapsed: {:.3}s  {:.0} runs/s",
            report.runs, report.threads, report.elapsed_secs, report.runs_per_sec
        );
        let wins = report
            .wins
            .iter()
            .map(|(side, count)| format!("{side} {count}"))
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "wins: {wins}  draws: {}  timeouts: {}  errors: {}",
            report.draws, report.timeouts, report.errors
        );
        println!(
            "rounds: avg {:.1}  median {:.0}",
            report.avg_rounds, report.median_rounds
        );
        let hp = report
            .avg_hp_per_side
            .iter()
            .map(|(side, hp)| format!("{side} {hp:.1}"))
            .collect::<Vec<_>>()
            .join(", ");
        println!("avg HP left: {hp}");
        for creature in &report.creatures {
            println!(
                "  {} ({}): avg HP {:.1}/{}  down {:.1}%  dead {:.1}%",
                mask.line(&creature.name, &replacements),
                creature.side,
                creature.avg_hp,
                creature.max_hp,
                creature.down_pct,
                creature.dead_pct
            );
        }
        for example in &report.error_examples {
            println!("  error: {example}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_yaml_supports_grid_and_totm_modes() {
        let grid =
            quick_yaml_with_mode(&["goblin:2".into()], 30, "bright", QuickModeArg::Grid).unwrap();
        assert!(grid.contains("mode: grid"));
        assert!(grid.contains("party_zone: near"));
        assert!(grid.contains("zone: far"));

        let totm_near = quick_yaml_with_mode(
            &["goblin:2".into(), "orc@engaged".into()],
            30,
            "dim",
            QuickModeArg::Totm,
        )
        .unwrap();
        assert!(totm_near.contains("mode: zones"));
        assert!(totm_near.contains("party_zone: engaged"));
        assert!(totm_near.contains("id: engaged"));
        assert!(totm_near.contains("id: near"));
        assert!(totm_near.contains("id: far"));
        assert!(totm_near.contains("{creature: goblin, count: 2, zone: near}"));
        assert!(totm_near.contains("{creature: orc, count: 1, zone: engaged}"));

        let totm_far =
            quick_yaml_with_mode(&["archer".into()], 60, "bright", QuickModeArg::Totm).unwrap();
        assert!(totm_far.contains("{creature: archer, count: 1, zone: far}"));

        let totm_close =
            quick_yaml_with_mode(&["wolf".into()], 5, "bright", QuickModeArg::Totm).unwrap();
        assert!(totm_close.contains("{creature: wolf, count: 1, zone: engaged}"));

        assert!(
            quick_yaml_with_mode(&["goblin@invalid".into()], 30, "bright", QuickModeArg::Totm)
                .is_err()
        );
    }

    #[test]
    fn estimate_aoe_follows_dmg_249_formulas_and_densities() {
        // 15-ft cone: ceil(15/10) = 2
        let cone = estimate_aoe(AoeShapeArg::Cone, 15, AoeDensityArg::Normal).unwrap();
        assert_eq!(cone.base_targets, 2);
        assert_eq!(cone.estimated_targets, 2);

        // 20-ft radius sphere (Fireball): ceil(20/5) = 4
        let sphere = estimate_aoe(AoeShapeArg::Sphere, 20, AoeDensityArg::Normal).unwrap();
        assert_eq!(sphere.base_targets, 4);
        assert_eq!(sphere.estimated_targets, 4);

        // Clustered fireball: 4 + max(1, 4/2) = 6
        let clustered = estimate_aoe(AoeShapeArg::Sphere, 20, AoeDensityArg::Clustered).unwrap();
        assert_eq!(clustered.estimated_targets, 6);

        // Spread fireball: 4 - 1 = 3
        let spread = estimate_aoe(AoeShapeArg::Sphere, 20, AoeDensityArg::Spread).unwrap();
        assert_eq!(spread.estimated_targets, 3);

        // 100-ft line (Lightning Bolt): ceil(100/30) = 4
        let line = estimate_aoe(AoeShapeArg::Line, 100, AoeDensityArg::Normal).unwrap();
        assert_eq!(line.base_targets, 4);

        // 10-ft cube / cylinder: ceil(10/5) = 2
        assert_eq!(
            estimate_aoe(AoeShapeArg::Cube, 10, AoeDensityArg::Normal)
                .unwrap()
                .base_targets,
            2
        );
        assert_eq!(
            estimate_aoe(AoeShapeArg::Cylinder, 10, AoeDensityArg::Normal)
                .unwrap()
                .base_targets,
            2
        );

        // Spread never drops below 1.
        assert_eq!(
            estimate_aoe(AoeShapeArg::Line, 30, AoeDensityArg::Spread)
                .unwrap()
                .estimated_targets,
            1
        );

        // Non-positive size fails closed.
        assert!(estimate_aoe(AoeShapeArg::Sphere, 0, AoeDensityArg::Normal).is_err());
        assert!(estimate_aoe(AoeShapeArg::Cone, -10, AoeDensityArg::Normal).is_err());
    }
}
