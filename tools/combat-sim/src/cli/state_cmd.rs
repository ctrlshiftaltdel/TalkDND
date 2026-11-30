use super::*;

pub(super) struct StateInvocation {
    pub(super) command: serde_json::Value,
    pub(super) continuation: Option<(PendingCommand, ReactionAnswer)>,
    pub(super) waiting: Cell<bool>,
}

pub(super) fn encounter_lock_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".lock");
    name.into()
}

pub(super) fn lock_encounter(path: &Path, replacing: bool) -> Result<fs::File> {
    if replacing {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
    } else if !path.is_file() {
        bail!("encounter state {} does not exist", path.display());
    }
    let lock = encounter_lock_path(path);
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock)
        .with_context(|| format!("failed to open encounter lock {}", lock.display()))?;
    file.lock()
        .with_context(|| format!("failed to acquire encounter lock {}", lock.display()))?;
    Ok(file)
}

pub(super) fn require_no_pending(state: &EncounterState) -> Result<()> {
    if let Some(pending) = &state.pending_command {
        bail!(
            "encounter is waiting for a player reaction. {}",
            pending.window.prompt()
        );
    }
    Ok(())
}

pub(super) fn run_state_command<F>(
    state_path: &Path,
    save: Option<&Path>,
    seed: Option<u64>,
    invocation: &StateInvocation,
    action: F,
) -> Result<()>
where
    F: FnOnce(&mut EncounterState, &mut dyn DiceRng, &mut Vec<String>) -> Result<()>,
{
    let mut state = EncounterState::load(state_path)
        .with_context(|| format!("failed to load state {}", state_path.display()))?;
    require_encounter_open(&state)?;
    import_campaign_casting(&mut state, state_path, save)?;
    let (seed, nonce, choices, rolls) = if let Some((pending, answer)) = &invocation.continuation {
        if state.pending_command.as_ref() != Some(pending) {
            return Err(playtest::classified_error(
                Outcome::Refused,
                "pending reaction changed; read status and try again".to_string(),
            ));
        }
        let mut choices = pending.choices.clone();
        choices.push(AnsweredReaction {
            window: pending.window.clone(),
            take: matches!(answer, ReactionAnswer::Take),
        });
        (pending.seed, pending.nonce, choices, pending.rolls.clone())
    } else {
        require_no_pending(&state)?;
        if !state.combatants.iter().any(CombatantState::is_pc) {
            let mut lines = Vec::new();
            action(&mut state, make_rng(seed).as_mut(), &mut lines)?;
            state.log.extend(lines.iter().cloned());
            persist_state_party_log(&state, state_path, save, &lines)?;
            print_lines(&lines);
            return Ok(());
        }
        (seed, rand::random(), Vec::new(), Vec::new())
    };
    let mut trial = state.clone();
    trial.pending_command = None;
    trial.refresh_schema_version();
    let replay = ReactionReplay::new(nonce, choices.clone());
    let mut rng = replay.dice(make_rng(seed), rolls, seed.is_some());
    trial.reaction_replay = Some(replay);
    let mut lines = Vec::new();
    let result = action(&mut trial, &mut rng, &mut lines);
    let replay = trial
        .reaction_replay
        .take()
        .expect("combat command preserves replay context");
    if let Some((window, rolls)) = replay.finish(rng)? {
        let prompt = window.prompt();
        state.pending_command = Some(PendingCommand {
            command: invocation.command.clone(),
            save: save.map(Path::to_path_buf),
            seed,
            nonce,
            choices,
            rolls,
            window,
        });
        state.refresh_schema_version();
        state.save(state_path)?;
        println!("{prompt}");
        invocation.waiting.set(true);
        return Ok(());
    }
    result?;
    let mut state = trial;
    state.log.extend(lines.iter().cloned());
    persist_state_party_log(&state, state_path, save, &lines)?;
    print_lines(&lines);
    Ok(())
}

/// Like [`run_state_command`] but does not print the log lines.
pub(super) fn run_state_command_quiet<F>(
    state_path: &Path,
    save: Option<&Path>,
    seed: Option<u64>,
    action: F,
) -> Result<()>
where
    F: FnOnce(&mut EncounterState, &mut dyn DiceRng, &mut Vec<String>) -> Result<()>,
{
    let mut state = EncounterState::load(state_path)
        .with_context(|| format!("failed to load state {}", state_path.display()))?;
    require_encounter_open(&state)?;
    import_campaign_casting(&mut state, state_path, save)?;
    require_no_pending(&state)?;
    let mut lines = Vec::new();
    let mut rng = make_rng(seed);
    action(&mut state, rng.as_mut(), &mut lines)?;
    state.log.extend(lines.iter().cloned());
    persist_state_party_log(&state, state_path, save, &lines)?;
    Ok(())
}

/// Persist one mutating combat command: `state.save` → `party.save` → log
/// append, stopping at the first failure and reporting which stages were
/// written. This is not a multi-file transaction.
pub(super) fn persist_state_party_log(
    state: &EncounterState,
    state_path: &Path,
    save: Option<&Path>,
    lines: &[String],
) -> Result<()> {
    state.save(state_path).map_err(|err| {
        err.context(format!(
            "写入遭遇状态失败（{}），尚未写入 party，尚未追加日志（多文件写入不是事务）",
            state_path.display()
        ))
    })?;
    write_party_state(state).map_err(|err| {
        err.context("已写入遭遇状态，尚未写入 party 或追加日志（多文件写入不是事务）")
    })?;
    crate::player::append_combat_lines(save, lines)
        .map_err(|err| err.context("已写入遭遇状态和 party，尚未追加日志（多文件写入不是事务）"))?;
    Ok(())
}

pub(super) fn import_campaign_casting(
    state: &mut EncounterState,
    path: &Path,
    save: Option<&Path>,
) -> Result<()> {
    let world = save
        .map(crate::campaign_time::WorldTime::load)
        .transpose()?;
    let casting = world
        .as_ref()
        .and_then(|world| world.clock.as_ref())
        .map(|clock| &clock.casting);
    let Some(ledger) = casting.filter(|ledger| ledger.handoff.is_some()) else {
        if state.casting.is_some() {
            bail!("this encounter's long casting handoff is no longer active");
        }
        return Ok(());
    };
    let handoff = ledger.handoff.as_ref().expect("handoff was checked");
    let expected = crate::long_cast::Handoff::encounter_path(
        save.expect("ledger has a save"),
        &handoff.encounter_file,
    )?;
    if fs::canonicalize(path)? != fs::canonicalize(&expected)? {
        bail!("another encounter is attached to this campaign clock");
    }
    if let Some(casting) = state
        .casting
        .as_ref()
        .filter(|casting| casting.handoff_id == handoff.id)
    {
        ledger.validate_encounter(casting, state.round)?;
        return Ok(());
    }
    if state.awaiting_reaction()
        || state.round != handoff.start_round
        || crate::long_cast::Handoff::fingerprint(&expected)? != handoff.before_digest
    {
        bail!("the encounter changed before accepting its long casting handoff");
    }
    let mut log = Vec::new();
    engine::attach_long_casts(state, ledger.encounter_progress()?, &mut log)?;
    state.log.extend(log);
    Ok(())
}

pub(super) fn write_party_state(state: &EncounterState) -> Result<()> {
    let Some(path) = state.party_state.as_deref() else {
        return Ok(());
    };
    let mut party = crate::party::PartyState::load(path)?;
    party.record(state);
    party.save(path)
}

pub(super) fn require_encounter_open(state: &EncounterState) -> Result<()> {
    if state
        .registration
        .as_ref()
        .is_some_and(|entry| entry.is_closed())
    {
        bail!("this encounter is closed; create a new encounter to continue combat");
    }
    Ok(())
}

pub(super) fn run_encounter_lifecycle(
    path: &Path,
    requested_save: Option<&Path>,
    action: EncounterCmd,
    player: bool,
) -> Result<()> {
    use crate::encounter_lifecycle::{owner, verify_party_link, Registration};
    let mut state = EncounterState::load(path)?;
    if matches!(action, EncounterCmd::Status) {
        if let Some(saved) = owner(path)? {
            if verify_party_link(&saved, &state).is_err() {
                println!("unverified");
                return Ok(());
            }
        }
        match state.registration {
            Some(entry) if entry.is_closed() => {
                println!("closed {}", entry.id);
                if !player {
                    println!("{}", entry.closed_reason.as_deref().unwrap_or_default());
                }
            }
            Some(entry) => println!("open {}", entry.id),
            None => println!("unregistered"),
        }
        return Ok(());
    }
    let save = owner(path)?.context("encounter registration needs a state in a campaign save")?;
    if requested_save.is_some_and(|requested| !same_dir(requested, &save)) {
        bail!("the encounter belongs to a different save");
    }
    verify_party_link(&save, &state)?;
    require_no_pending(&state)?;
    let world = crate::campaign_time::WorldTime::load(&save)?;
    if let Some(handoff) = world
        .clock
        .as_ref()
        .and_then(|clock| clock.casting.handoff.as_ref())
    {
        if crate::long_cast::Handoff::encounter_path(&save, &handoff.encounter_file)?
            == fs::canonicalize(path)?
        {
            bail!("reconcile the campaign clock before changing this encounter's registration");
        }
    }
    match action {
        EncounterCmd::Register => {
            if state.registration.is_some() {
                bail!("this encounter is already registered");
            }
            state.registration = Some(Registration::open());
        }
        EncounterCmd::Close {
            reason,
            confirm_legacy,
        } => {
            if state.registration.is_none() && !confirm_legacy {
                bail!("review this older encounter and pass --confirm-legacy to close it");
            }
            let entry = state.registration.get_or_insert_with(Registration::open);
            entry.close(&reason)?;
        }
        EncounterCmd::Status => unreachable!("status returned above"),
    }
    state.refresh_schema_version();
    state.save(path)?;
    Ok(())
}

pub(super) fn same_dir(a: &Path, b: &Path) -> bool {
    let a = if a.as_os_str().is_empty() {
        Path::new(".")
    } else {
        a
    };
    let b = if b.as_os_str().is_empty() {
        Path::new(".")
    } else {
        b
    };
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

pub(super) fn party_state_path(sources: &ContentSources) -> Option<PathBuf> {
    manifest_state_dir(sources).map(|dir| dir.join(crate::party::FILE_NAME))
}

pub(super) fn run_party(
    sources: &ContentSources,
    requested: Option<&Path>,
    seed: Option<u64>,
    command: PartyCommand,
) -> Result<()> {
    use crate::party::{Member, PartyState};
    let path = party_state_path(sources).ok_or_else(|| {
        anyhow!("party state needs a campaign manifest with `state_dir` (run inside a save or pass --campaign)")
    })?;
    let mut party = PartyState::load(&path)?;
    // Members of the manifest party that are not recorded yet start fresh.
    let manifest = read_manifest(sources);
    let content = load_content(sources).ok();
    if let (Some(manifest), Some(content)) = (&manifest, &content) {
        for id in &manifest.party {
            if !party.members.contains_key(id) {
                if let Ok(creature) = content.resolve_creature(id) {
                    party
                        .members
                        .insert(id.clone(), Member::from_creature(&creature));
                }
            }
        }
    }
    let dying_conditions = content
        .as_ref()
        .and_then(|content| content.rules.dying_conditions.clone())
        .unwrap_or_else(|| vec![crate::party::DEFAULT_DYING_CONDITION.to_string()]);
    let mut lines = Vec::new();
    let pick = |party: &PartyState, who: &str| -> Result<Vec<String>> {
        if who.eq_ignore_ascii_case("all") {
            return Ok(party.members.keys().cloned().collect());
        }
        party
            .members
            .iter()
            .find(|(id, m)| id.eq_ignore_ascii_case(who) || m.name.eq_ignore_ascii_case(who))
            .map(|(id, _)| vec![id.clone()])
            .ok_or_else(|| {
                anyhow!(
                    "no party member `{who}`; known: {}",
                    party.members.keys().cloned().collect::<Vec<_>>().join(", ")
                )
            })
    };
    match command {
        PartyCommand::Show => {
            if party.members.is_empty() {
                println!("party state is empty (no `party:` in the manifest yet)");
            }
            for line in party.summary_lines() {
                println!("{line}");
            }
            return Ok(());
        }
        PartyCommand::Rest { kind, who, hd } => {
            let edition = manifest
                .as_ref()
                .and_then(|manifest| manifest.ruleset.as_deref())
                .map(Ruleset::parse)
                .transpose()?
                .unwrap_or(Ruleset::FivePointFiveESrd)
                .edition();
            let ids = pick(&party, &who)?;
            let mut rng = make_rng(seed);
            for id in ids {
                let member = party.members.get_mut(&id).expect("picked");
                match kind {
                    RestKindArg::Short => {
                        member.short_rest(hd.unwrap_or(0), rng.as_mut(), &mut lines)?
                    }
                    RestKindArg::Long => {
                        if hd.is_some() {
                            bail!("--hd is only for short rests");
                        }
                        member.long_rest_for_edition(edition, &dying_conditions, &mut lines)
                    }
                }
            }
        }
        PartyCommand::SetHp { who, hp } => {
            for id in pick(&party, &who)? {
                let member = party.members.get_mut(&id).expect("picked");
                member.set_hp(hp, &dying_conditions);
                lines.push(format!(
                    "{} HP set to {}/{}",
                    member.name, member.hp, member.max_hp
                ));
            }
        }
        PartyCommand::Sync { from_state } => {
            let state_file = state_path(sources, from_state.as_deref().or(requested));
            let state = EncounterState::load(&state_file)
                .with_context(|| format!("failed to load state {}", state_file.display()))?;
            require_encounter_open(&state)?;
            require_no_pending(&state)?;
            if state.registration.is_some()
                && !state.party_state.as_ref().is_some_and(|source| {
                    source.file_name() == path.file_name()
                        && source
                            .parent()
                            .zip(path.parent())
                            .is_some_and(|(a, b)| same_dir(a, b))
                })
            {
                bail!("the registered encounter belongs to a different party state");
            }
            party.record(&state);
            lines.push(format!("party state updated from {}", state_file.display()));
        }
    }
    party.save(&path).map_err(|err| {
        err.context(format!(
            "写入 party 失败（{}）（多文件写入不是事务）",
            path.display()
        ))
    })?;
    print_lines(&lines);
    for line in party.summary_lines() {
        println!("{line}");
    }
    Ok(())
}
