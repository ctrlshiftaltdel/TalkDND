//! Print-free execution core for one persisted encounter command.
//!
//! This is the same flow the CLI used before the service split
//! (`load` → validate → replay/ask reactions → persist state → party → log),
//! except that it returns the renderable lines and the pending-reaction prompt
//! instead of printing them. Persistence order and failure messages are
//! unchanged: `state.save` → `party.save` → log append, stopping at the first
//! failure and naming the stages that already wrote.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context as _, Result};

use crate::dice::DiceRng;
use crate::reactions::{AnsweredReaction, PendingCommand, ReactionReplay};
use crate::state::{CombatantState, EncounterState};

use super::context::same_dir;

/// Answer to a pending reaction, independent of the CLI's clap value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReactionChoice {
    Take,
    Pass,
}

/// A pending reaction plus the player's explicit answer, replayed on resume.
#[derive(Debug, Clone)]
pub(crate) struct PendingContinuation {
    pub pending: PendingCommand,
    pub answer: ReactionChoice,
}

/// What one state command produced.
#[derive(Debug, Default)]
pub struct StateOutcome {
    /// Lines the CLI prints (in order).
    pub lines: Vec<String>,
    /// Reaction prompt, when the command paused for a player decision.
    pub waiting_prompt: Option<String>,
}

/// Bookkeeping the CLI passes into one state command.
pub(crate) struct StateInvocation {
    /// Serialized original command stored with a pending reaction.
    pub command: serde_json::Value,
    /// Continuation of a pending reaction, when answering one.
    pub continuation: Option<PendingContinuation>,
    /// Set when the command paused for a reaction.
    pub waiting: Cell<bool>,
}

pub fn encounter_lock_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".lock");
    name.into()
}

pub fn lock_encounter(path: &Path, replacing: bool) -> Result<fs::File> {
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

pub fn require_no_pending(state: &EncounterState) -> Result<()> {
    if let Some(pending) = &state.pending_command {
        bail!(
            "encounter is waiting for a player reaction. {}",
            pending.window.prompt()
        );
    }
    Ok(())
}

pub fn require_encounter_open(state: &EncounterState) -> Result<()> {
    if state
        .registration
        .as_ref()
        .is_some_and(|entry| entry.is_closed())
    {
        bail!("this encounter is closed; create a new encounter to continue combat");
    }
    Ok(())
}

/// Run one state command and return what the CLI should render.
pub(crate) fn run_state_command<F>(
    state_path: &Path,
    save: Option<&Path>,
    seed: Option<u64>,
    invocation: &StateInvocation,
    action: F,
) -> Result<StateOutcome>
where
    F: FnOnce(&mut EncounterState, &mut dyn DiceRng, &mut Vec<String>) -> Result<()>,
{
    let mut state = EncounterState::load(state_path)
        .with_context(|| format!("failed to load state {}", state_path.display()))?;
    require_encounter_open(&state)?;
    import_campaign_casting(&mut state, state_path, save)?;
    let (seed, nonce, choices, rolls) = if let Some(continuation) = &invocation.continuation {
        let pending = &continuation.pending;
        if state.pending_command.as_ref() != Some(pending) {
            return Err(crate::playtest::classified_error(
                crate::playtest::Outcome::Refused,
                "pending reaction changed; read status and try again".to_string(),
            ));
        }
        let mut choices = pending.choices.clone();
        choices.push(AnsweredReaction {
            window: pending.window.clone(),
            take: continuation.answer == ReactionChoice::Take,
        });
        (pending.seed, pending.nonce, choices, pending.rolls.clone())
    } else {
        require_no_pending(&state)?;
        if !state.combatants.iter().any(CombatantState::is_pc) {
            let mut lines = Vec::new();
            action(&mut state, super::turn::make_rng(seed).as_mut(), &mut lines)?;
            state.log.extend(lines.iter().cloned());
            persist_state_party_log(&state, state_path, save, &lines)?;
            return Ok(StateOutcome {
                lines,
                waiting_prompt: None,
            });
        }
        (seed, rand::random(), Vec::new(), Vec::new())
    };
    let mut trial = state.clone();
    trial.pending_command = None;
    trial.refresh_schema_version();
    let replay = ReactionReplay::new(nonce, choices.clone());
    let mut rng = replay.dice(super::turn::make_rng(seed), rolls, seed.is_some());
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
        invocation.waiting.set(true);
        return Ok(StateOutcome {
            lines: Vec::new(),
            waiting_prompt: Some(prompt),
        });
    }
    result?;
    let mut state = trial;
    state.log.extend(lines.iter().cloned());
    persist_state_party_log(&state, state_path, save, &lines)?;
    Ok(StateOutcome {
        lines,
        waiting_prompt: None,
    })
}

/// Like [`run_state_command`] but discards the rendered lines.
///
/// Used by `roll` when it also logs the roll into an existing state file: the
/// state log records it, but the CLI prints the roll outcome instead.
pub(crate) fn run_state_command_quiet<F>(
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
    let mut rng = super::turn::make_rng(seed);
    action(&mut state, rng.as_mut(), &mut lines)?;
    state.log.extend(lines.iter().cloned());
    persist_state_party_log(&state, state_path, save, &lines)?;
    Ok(())
}

/// Persist one mutating combat command: `state.save` → `party.save` → log
/// append, stopping at the first failure and reporting which stages were
/// written. This is not a multi-file transaction.
pub(crate) fn persist_state_party_log(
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

pub(crate) fn write_party_state(state: &EncounterState) -> Result<()> {
    let Some(path) = state.party_state.as_deref() else {
        return Ok(());
    };
    let mut party = crate::party::PartyState::load(path)?;
    party.record(state);
    party.save(path)
}

pub(crate) fn import_campaign_casting(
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
    crate::engine::attach_long_casts(state, ledger.encounter_progress()?, &mut log)?;
    state.log.extend(log);
    Ok(())
}

/// Check that a pending reaction's save context still matches this invocation.
pub fn same_save(original: Option<&Path>, current: Option<&Path>) -> bool {
    match (original, current) {
        (Some(original), Some(current)) => same_dir(original, current),
        (None, None) => true,
        _ => false,
    }
}
