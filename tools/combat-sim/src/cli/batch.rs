//! `step-ai` and `batch` orchestration helpers for the CLI.
//!
//! - `step_ai`: executes one non-PC turn (or all consecutive non-PC turns with
//!   `--until-pc`) using the configured AI strategy. Hard-refuses (fail-closed,
//!   zero mutation) if the active combatant is a PC, and pauses immediately on
//!   any player reaction window.
//! - `batch`: parses and validates every semicolon-separated sub-command before
//!   executing step 1 (fail-closed on syntax errors or disallowed commands),
//!   then runs each step sequentially and stops cleanly on error or pending
//!   player reaction.

use super::*;

/// Executes `step-ai` inside `run_state_command`.
pub(super) fn run_step_ai_action(
    state: &mut EncounterState,
    until_pc: bool,
    strategy: AiStrategy,
    rng: &mut dyn DiceRng,
    lines: &mut Vec<String>,
) -> Result<()> {
    let Some(initial_actor) = state.current_index() else {
        bail!("initiative has not been rolled; run `init` first");
    };
    if let Some(outcome) = engine::combat_outcome(state) {
        bail!("encounter is already over ({outcome})");
    }
    if state.combatants[initial_actor].is_pc() {
        bail!(
            "`{}` is a player character; `step-ai` never controls PCs (resolve their turn manually or with `next`)",
            state.combatants[initial_actor].name
        );
    }

    let ai = Ai::prepare_with(state, strategy);
    let max_steps = if until_pc {
        // Bound the loop even if no living PC remains in initiative order.
        state.combatants.len().saturating_mul(2).max(16)
    } else {
        1
    };

    let mut steps_taken = 0usize;
    while steps_taken < max_steps {
        if engine::combat_outcome(state).is_some() {
            break;
        }
        let Some(actor) = state.current_index() else {
            break;
        };
        if state.combatants[actor].is_pc() {
            break;
        }
        if state.reaction_waiting() {
            break;
        }

        let _ = ai.try_lair_action(state, rng, lines)?;
        if state.reaction_waiting() || engine::combat_outcome(state).is_some() {
            break;
        }

        ai.take_turn(state, rng, lines)?;
        if state.reaction_waiting() || engine::combat_outcome(state).is_some() {
            break;
        }

        engine::next_turn(state, rng, lines)?;
        if state.reaction_waiting() || engine::combat_outcome(state).is_some() {
            break;
        }

        ai.try_legendary_actions(state, actor, rng, lines)?;
        if state.reaction_waiting() || engine::combat_outcome(state).is_some() {
            break;
        }

        steps_taken += 1;
    }

    Ok(())
}

/// Splits a batch command string on `;` outside quotes, then tokenizes and
/// validates every sub-command via `Cli::try_parse_from` before anything runs.
pub(super) fn parse_and_validate_batch(raw: &str) -> Result<Vec<(String, Command)>> {
    let segments = split_semicolons(raw)?;
    if segments.is_empty() {
        bail!("batch requires at least one sub-command");
    }
    let mut parsed = Vec::with_capacity(segments.len());
    for (idx, segment) in segments.into_iter().enumerate() {
        let tokens = tokenize_segment(&segment)
            .with_context(|| format!("batch syntax error in step {}: `{segment}`", idx + 1))?;
        if tokens.is_empty() {
            bail!("batch step {} is empty", idx + 1);
        }
        let argv = std::iter::once("combat-sim".to_string()).chain(tokens);
        let sub_cli = Cli::try_parse_from(argv)
            .map_err(|err| anyhow!("batch parse error in step {} (`{segment}`): {err}", idx + 1))?;
        if sub_cli.state.is_some()
            || sub_cli.save.is_some()
            || sub_cli.campaign.is_some()
            || !sub_cli.lib.is_empty()
            || !sub_cli.adventure.is_empty()
            || !sub_cli.chars.is_empty()
            || sub_cli.rules.is_some()
        {
            bail!(
                "batch step {} (`{segment}`) must not override outer global flags (--state/--save/--campaign/--lib/--adventure/--chars/--rules)",
                idx + 1
            );
        }
        validate_batch_subcommand(&sub_cli.command, idx + 1, &segment)?;
        parsed.push((segment, sub_cli.command));
    }
    Ok(parsed)
}

fn validate_batch_subcommand(command: &Command, step_num: usize, raw: &str) -> Result<()> {
    match command {
        Command::New { .. }
        | Command::Quick { .. }
        | Command::Batch { .. }
        | Command::Reaction { .. }
        | Command::Simulate { .. }
        | Command::Content { .. }
        | Command::Party { .. }
        | Command::Budget { .. }
        | Command::Balance { .. }
        | Command::Aoe { .. }
        | Command::Encounter { .. } => {
            bail!(
                "batch step {step_num} (`{raw}`) uses a command that is not allowed inside `batch`"
            );
        }
        _ => Ok(()),
    }
}

fn split_semicolons(input: &str) -> Result<Vec<String>> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    for ch in input.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' if !in_single => {
                current.push(ch);
                escaped = true;
            }
            '\'' if !in_double => {
                in_single = !in_single;
                current.push(ch);
            }
            '"' if !in_single => {
                in_double = !in_double;
                current.push(ch);
            }
            ';' if !in_single && !in_double => {
                let trimmed = current.trim();
                if !trimmed.is_empty() {
                    segments.push(trimmed.to_string());
                }
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    if escaped {
        bail!("trailing backslash in batch string");
    }
    if in_single || in_double {
        bail!("unclosed quote in batch string");
    }
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        segments.push(trimmed.to_string());
    }
    Ok(segments)
}

fn tokenize_segment(segment: &str) -> Result<Vec<String>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    for ch in segment.chars() {
        if escaped {
            current.push(ch);
            has_token = true;
            escaped = false;
            continue;
        }
        match ch {
            '\\' if !in_single => {
                escaped = true;
            }
            '\'' if !in_double => {
                in_single = !in_single;
                has_token = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                has_token = true;
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if has_token {
                    tokens.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            _ => {
                current.push(ch);
                has_token = true;
            }
        }
    }
    if escaped {
        bail!("trailing backslash");
    }
    if in_single || in_double {
        bail!("unclosed quote");
    }
    if has_token {
        tokens.push(current);
    }
    Ok(tokens)
}
