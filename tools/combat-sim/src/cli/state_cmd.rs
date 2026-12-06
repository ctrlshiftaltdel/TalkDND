//! CLI-side state plumbing.
//!
//! The execution core moved to [`crate::service::state`]. What stays here is
//! the CLI protocol: `run_state_command` renders the service outcome (lines and
//! the pending-reaction prompt) exactly as before, and the encounter-lifecycle
//! and party commands that still own their own text output.

use super::*;

pub(super) use crate::service::context::same_dir;
pub(super) use crate::service::state::{
    encounter_lock_path, import_campaign_casting, lock_encounter, require_encounter_open,
    require_no_pending, PendingContinuation, ReactionChoice, StateInvocation,
};

/// Run one state command and print its lines / pending prompt.
///
/// The CLI keeps this adapter so exit codes, stdout order and the
/// `invocation.waiting` observation flag stay in one place; the actual flow
/// lives in [`crate::service::state::run_state_command`].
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
    let outcome =
        crate::service::state::run_state_command(state_path, save, seed, invocation, action)?;
    print_lines(&outcome.lines);
    if let Some(prompt) = &outcome.waiting_prompt {
        println!("{prompt}");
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
    let mut confirmation = None;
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
            confirmation = Some(if player {
                format!("closed {}", entry.id)
            } else {
                format!(
                    "closed {} — {}",
                    entry.id,
                    entry.closed_reason.as_deref().unwrap_or(reason.as_str())
                )
            });
        }
        EncounterCmd::Status => unreachable!("status returned above"),
    }
    state.refresh_schema_version();
    state.save(path)?;
    if let Some(line) = confirmation {
        println!("{line}");
    }
    Ok(())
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
    // Rests clear the edition's prone condition only; other unlimited
    // conditions stay for the DM. Missing configuration is a no-op.
    let prone_condition = content.as_ref().and_then(|content| {
        content
            .rules
            .combat_actions
            .as_ref()
            .and_then(|actions| actions.shove.as_ref())
            .and_then(|shove| shove.prone_condition.clone())
    });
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
                    RestKindArg::Short => member.short_rest(
                        hd.unwrap_or(0),
                        prone_condition.as_deref(),
                        rng.as_mut(),
                        &mut lines,
                    )?,
                    RestKindArg::Long => {
                        if hd.is_some() {
                            bail!("--hd is only for short rests");
                        }
                        member.long_rest_for_edition(
                            edition,
                            &dying_conditions,
                            prone_condition.as_deref(),
                            &mut lines,
                        )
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
            let implicit = from_state.is_none() && requested.is_none();
            let state_file = state_path(sources, from_state.as_deref().or(requested));
            let hint = if implicit && !state_file.is_file() {
                "; no state name given: pass --from-state <name> or --state <name> \
                 (names: `combat-sim --state <name> status`)"
            } else {
                ""
            };
            let state = EncounterState::load(&state_file)
                .with_context(|| format!("failed to load state {}{hint}", state_file.display()))?;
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
