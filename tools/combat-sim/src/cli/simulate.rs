use super::*;

/// YAML for the ad-hoc `quick` scene and encounter.
pub fn quick_yaml(foes: &[String], distance: i32, light: &str) -> Result<String> {
    if !["bright", "dim", "dark"].contains(&light) {
        bail!("--light must be bright, dim or dark");
    }
    if distance < 0 {
        bail!("--distance must be 0 or more");
    }
    let mut members = String::new();
    for spec in foes {
        let (rest, zone) = match spec.split_once('@') {
            Some((r, z)) => (r, z.trim()),
            None => (spec.as_str(), "far"),
        };
        if zone != "near" && zone != "far" {
            bail!("foe zone must be `near` or `far`, got `{zone}`");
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

#[allow(clippy::too_many_arguments)]
pub(super) fn quick_state(
    sources: &ContentSources,
    requested: Option<&Path>,
    foes: &[String],
    party: Option<String>,
    distance: i32,
    light: &str,
    in_lair: bool,
) -> Result<()> {
    let yaml = quick_yaml(foes, distance, light)?;
    let dir = std::env::temp_dir().join(format!("combat-sim-quick-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("quick.yaml");
    crate::fsutil::atomic_write(&file, yaml.as_bytes())?;
    let mut sources = sources.clone();
    sources.adventures.push(file);
    let result = new_state(
        &sources,
        requested,
        "quick".into(),
        party,
        None,
        Vec::new(),
        in_lair,
    );
    let _ = std::fs::remove_dir_all(&dir);
    result
}

#[allow(clippy::too_many_arguments)]
pub(super) fn new_state(
    sources: &ContentSources,
    requested: Option<&Path>,
    encounter: String,
    party: Option<String>,
    party_zone: Option<String>,
    add: Vec<String>,
    in_lair: bool,
) -> Result<()> {
    let content = load_content(sources)?;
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
        let content = load_content(sources)?;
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
