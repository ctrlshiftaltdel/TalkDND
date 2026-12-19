//! Typed in-process entry points for the core play loop.
//!
//! Each function takes a [`Context`] plus a plain request struct, returns a
//! small response struct, and never prints, exits or panics. The CLI adapter
//! (`crate::cli`) parses arguments into these requests, performs the
//! transition-gate / SAVE-lock preflight, and renders the response.
//!
//! The reaction protocol stores the original CLI command as JSON while a
//! decision is pending. Requests therefore serialize to the same externally
//! tagged shape (`{"Attack": {...}}` / `{"Cast": {...}}`) that the CLI used
//! before the service split, so an encounter paused by one path can be resumed
//! by the other. `tests/service_api.rs` pins that equality.

use serde::{Deserialize, Serialize};

use crate::content::schema::ZoneSide;
use crate::dice::RollMode;
use crate::engine::{self, AttackOptions, UnarmedOptions, UseOptions};
use crate::reactions::PendingCommand;
use crate::roll::RollOutcome;
use crate::space::Facing;
use crate::state::EncounterState;

use super::context::Context;
use super::errors::{classify_engine, DomainError};
use super::guards;
use super::names::canonical_name;
use super::state::{PendingContinuation, ReactionChoice, StateInvocation, StateOutcome};
use super::status::{status, StatusRequest, StatusResponse};
use super::turn::{check_action_turn, check_turn};

/// Rendered output of one combat command.
#[derive(Debug, Serialize)]
pub struct CombatResponse {
    /// Lines to print, in order.
    pub lines: Vec<String>,
    /// The reaction prompt, when the command paused for a player decision.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_prompt: Option<String>,
    /// Compact pending-reaction notice, when one is now waiting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_reaction: Option<PendingReaction>,
}

/// Player-safe description of a pending reaction (no hidden context).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PendingReaction {
    pub id: String,
    pub who: String,
    pub reaction: String,
}

impl CombatResponse {
    /// Whether the command paused for a reaction.
    pub fn waiting(&self) -> bool {
        self.pending_prompt.is_some()
    }
}

/// A roll outside (or optionally inside) an encounter.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RollRequest {
    pub expression: String,
    #[serde(default)]
    pub adv: bool,
    #[serde(default)]
    pub dis: bool,
    #[serde(default)]
    pub dc: Option<i32>,
    #[serde(default)]
    pub crit: bool,
}

/// Rendered roll outcome.
#[derive(Debug, Serialize)]
pub struct RollResponse {
    /// Human-readable roll lines.
    pub lines: Vec<String>,
    /// Structured result (`--json` renders this instead of the lines).
    pub outcome: Option<RollOutcome>,
}

/// One attack.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttackRequest {
    pub attacker: String,
    pub target: String,
    #[serde(default)]
    pub attack: Option<String>,
    #[serde(default)]
    pub adv: bool,
    #[serde(default)]
    pub dis: bool,
    #[serde(default)]
    pub multi: bool,
    #[serde(default)]
    pub no_reactions: bool,
    #[serde(default)]
    pub nonlethal: bool,
    #[serde(default)]
    pub unarmed: bool,
    #[serde(default)]
    pub offhand: bool,
    #[serde(default)]
    pub adjacent: bool,
    #[serde(default)]
    pub one: bool,
    #[serde(default)]
    pub force: bool,
    #[serde(default)]
    pub use_bi: bool,
    #[serde(default)]
    pub use_inspiration: bool,
}

/// One cast (or `use`) of an owned ability.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CastRequest {
    pub who: String,
    pub ability: String,
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default)]
    pub option: Option<usize>,
    #[serde(default)]
    pub slot: Option<i32>,
    #[serde(default)]
    pub material: Option<String>,
    #[serde(default)]
    pub ignore_components: bool,
    /// `Some(true)` is `--confirm-manual`; `None`/`Some(false)` is absent.
    #[serde(default)]
    pub confirm_manual: Option<bool>,
    #[serde(default)]
    pub adv: bool,
    #[serde(default)]
    pub dis: bool,
    #[serde(default)]
    pub no_reactions: bool,
    #[serde(default)]
    pub nonlethal: bool,
    #[serde(default)]
    pub force: bool,
    /// Creatures the new persistent zone never affects (`cast --exempt`).
    #[serde(default)]
    pub exempt: Vec<String>,
    /// `cast --unanchored`: the zone collapses at the caster's next turn.
    #[serde(default)]
    pub unanchored: bool,
    /// `cast --ring`: place a `line` zone as a ring wall.
    #[serde(default)]
    pub ring: bool,
    /// `cast --side near|far`: selected side of a wall.
    #[serde(default)]
    pub side: Option<ZoneSide>,
    /// `cast --facing north|east|south|west`: a straight wall's near-side
    /// normal.
    #[serde(default)]
    pub facing: Option<Facing>,
    /// `cast --no-legendary-resist`: suppress automatic Legendary Resistance on failed saves.
    #[serde(default)]
    pub no_legendary_resist: bool,
    /// `cast --use-legendary-resist`: explicitly spend Legendary Resistance on failed saves.
    #[serde(default)]
    pub use_legendary_resist: bool,
    /// `cast --sustain`: reactivate an ongoing concentration ability without spending a slot.
    #[serde(default)]
    pub sustain: bool,
    /// `cast --amount N`: variable pool spend amount.
    #[serde(default)]
    pub amount: Option<u32>,
    /// `cast --metamagic`: applied Metamagic kind.
    #[serde(default)]
    pub metamagic: Option<crate::content::schema::MetamagicKind>,
    /// `cast --scroll`: cast from a Spell Scroll.
    #[serde(default)]
    pub scroll: bool,
}

/// Answer to a pending reaction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReactionRequest {
    pub id: String,
    /// `true` takes the reaction, `false` passes.
    pub take: bool,
}

/// What a stored pending command names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingKind {
    Attack,
    Cast,
    Other(String),
}

/// Inspect the pending reaction without answering it.
pub fn pending_kind(ctx: &Context) -> Result<Option<PendingKind>, DomainError> {
    let path = ctx.state_path();
    let state = EncounterState::load(&path).map_err(|error| DomainError::StateUnavailable {
        path: path.display().to_string(),
        detail: format!("{error:#}"),
    })?;
    Ok(state.pending_command.as_ref().map(|pending| {
        match pending
            .command
            .as_object()
            .and_then(|map| map.keys().next())
        {
            Some(name) if name == "Attack" => PendingKind::Attack,
            Some(name) if name == "Cast" || name == "Use" => PendingKind::Cast,
            Some(name) => PendingKind::Other(name.clone()),
            None => PendingKind::Other("(unreadable)".to_string()),
        }
    }))
}

/// Protection for a command that writes the encounter and the save.
fn state_write_protection(ctx: &Context) -> guards::Protection {
    guards::Protection {
        entry: "combat-sim:state-write",
        targets: ctx.write_targets(),
        clock_used: true,
        handoff_blocks: false,
        encounter: Some(guards::EncounterLock {
            path: ctx.state_path(),
            replacing: false,
        }),
        local_clock: ctx.local_clock(),
        save: ctx.resolved_save(),
    }
}

/// Protection for `roll`: same gate/SAVE scan; the encounter is locked only
/// when `--state` was given (same condition as the CLI preflight).
fn roll_protection(ctx: &Context) -> guards::Protection {
    guards::Protection {
        entry: "combat-sim:roll",
        targets: ctx.write_targets(),
        clock_used: false,
        handoff_blocks: false,
        encounter: ctx.state.as_ref().map(|_| guards::EncounterLock {
            path: ctx.state_path(),
            replacing: false,
        }),
        local_clock: ctx.local_clock(),
        save: ctx.resolved_save(),
    }
}

/// Acquire the protections, run the write, and keep the guards alive until the
/// write finished. A post-lock failure keeps the "may have written" context.
fn protected<T>(
    protection: &guards::Protection,
    run: impl FnOnce() -> Result<T, DomainError>,
) -> Result<T, DomainError> {
    let guards = guards::acquire(protection)?;
    match run() {
        Ok(value) => Ok(value),
        Err(error) => Err(if guards.save_locks_held() {
            error.with_write_context()
        } else {
            error
        }),
    }
}

impl AttackRequest {
    /// The CLI-compatible JSON stored with a newly opened reaction.
    pub fn to_command_json(&self) -> serde_json::Value {
        serde_json::json!({
            "Attack": {
                "attacker": self.attacker,
                "target": self.target,
                "attack": self.attack,
                "adv": self.adv,
                "dis": self.dis,
                "multi": self.multi,
                "no_reactions": self.no_reactions,
                "nonlethal": self.nonlethal,
                "unarmed": self.unarmed,
                "offhand": self.offhand,
                "adjacent": self.adjacent,
                "one": self.one,
                "force": self.force,
                "use_bi": self.use_bi,
                "use_inspiration": self.use_inspiration,
            }
        })
    }
}

impl CastRequest {
    /// The CLI-compatible JSON stored with a newly opened reaction.
    pub fn to_command_json(&self) -> serde_json::Value {
        serde_json::json!({
            "Cast": {
                "who": self.who,
                "ability": self.ability,
                "targets": self.targets,
                "option": self.option,
                "slot": self.slot,
                "material": self.material,
                "ignore_components": self.ignore_components,
                "confirm_manual": self.confirm_manual,
                "adv": self.adv,
                "dis": self.dis,
                "no_reactions": self.no_reactions,
                "nonlethal": self.nonlethal,
                "force": self.force,
                "exempt": self.exempt,
                "unanchored": self.unanchored,
                "ring": self.ring,
                "side": self.side,
                "facing": self.facing,
                "no_legendary_resist": self.no_legendary_resist,
                "use_legendary_resist": self.use_legendary_resist,
                "sustain": self.sustain,
                "amount": self.amount,
                "metamagic": self.metamagic,
                "scroll": self.scroll,
            }
        })
    }
}

/// Roll an expression, optionally logging it into an existing encounter state.
///
/// Takes the same transition-gate / SAVE / encounter protections as the CLI
/// before anything is written; the guards live until the roll is persisted.
pub fn roll(ctx: &Context, request: &RollRequest) -> Result<RollResponse, DomainError> {
    let protection = roll_protection(ctx);
    protected(&protection, || roll_locked(ctx, request))
}

fn roll_locked(ctx: &Context, request: &RollRequest) -> Result<RollResponse, DomainError> {
    let save = ctx.resolved_save();
    let path = ctx.state.as_ref().map(|_| ctx.state_path());
    let mode = RollMode::from_flags(request.adv, request.dis);
    let mut outcome = None;
    let mut output_lines = Vec::new();
    let state_file = path.filter(|path| path.exists());
    let rolled_in_state = state_file.is_some();
    if let Some(path) = state_file {
        super::state::run_state_command_quiet(
            &path,
            save.as_deref(),
            ctx.seed,
            |_state, rng, lines| {
                outcome = Some(
                    engine::roll_expression(
                        &request.expression,
                        mode,
                        request.dc,
                        request.crit,
                        rng,
                        lines,
                    )
                    .map_err(|error| DomainError::InvalidRequest {
                        detail: format!("{error:#}"),
                    })?,
                );
                output_lines = lines.clone();
                Ok(())
            },
        )
        .map_err(classify_state_error)?;
    } else {
        let mut rng = super::turn::make_rng(ctx.seed);
        outcome = Some(
            engine::roll_expression(
                &request.expression,
                mode,
                request.dc,
                request.crit,
                rng.as_mut(),
                &mut output_lines,
            )
            .map_err(|error| DomainError::InvalidRequest {
                detail: format!("{error:#}"),
            })?,
        );
    }
    if !rolled_in_state {
        let text = outcome
            .as_ref()
            .map(|outcome| outcome.text.clone())
            .unwrap_or_else(|| output_lines.join(" "));
        crate::player::append_roll(save.as_deref(), &request.expression, &text).map_err(
            |error| DomainError::Storage {
                detail: format!(
                    "{:#}",
                    error.context(
                        "尚未写入遭遇状态或 party，追加 rolls.log 失败（多文件写入不是事务）"
                    )
                ),
            },
        )?;
    }
    Ok(RollResponse {
        lines: output_lines,
        outcome,
    })
}

/// Project status through the service layer.
pub fn status_project(
    ctx: &Context,
    request: StatusRequest,
) -> Result<StatusResponse, DomainError> {
    status(ctx, request)
}

/// Resolve one attack against a persisted encounter.
///
/// Acquires the same protections as the CLI state-write path before touching
/// the state, and holds them until the state/party/log writes finished.
pub fn attack(ctx: &Context, request: AttackRequest) -> Result<CombatResponse, DomainError> {
    let protection = state_write_protection(ctx);
    protected(&protection, || run_attack(ctx, request, None))
}

fn run_attack(
    ctx: &Context,
    request: AttackRequest,
    continuation: Option<PendingContinuation>,
) -> Result<CombatResponse, DomainError> {
    let path = ctx.state_path();
    let save = ctx.resolved_save();
    let command = match &continuation {
        Some(continuation) => continuation.pending.command.clone(),
        None => request.to_command_json(),
    };
    let invocation = StateInvocation {
        command,
        continuation,
        waiting: std::cell::Cell::new(false),
    };
    let outcome = super::state::run_state_command(
        &path,
        save.as_deref(),
        ctx.seed,
        &invocation,
        |state, rng, lines| {
            let attacker = canonical_name(state, &request.attacker)?;
            check_action_turn(state, &attacker, request.force, lines)?;
            let target = canonical_name(state, &request.target)?;
            if request.unarmed {
                let options = UnarmedOptions {
                    advantage: request.adv,
                    disadvantage: request.dis,
                    no_reactions: request.no_reactions,
                    nonlethal: request.nonlethal,
                    one: request.one,
                    use_bi: request.use_bi,
                    use_inspiration: request.use_inspiration,
                };
                return engine::attack_unarmed(state, &attacker, &target, &options, rng, lines);
            }
            let attack = request.attack.as_ref().ok_or_else(|| {
                anyhow::anyhow!("attack requires an attack id/name unless --unarmed is used")
            })?;
            if request.offhand {
                let options = AttackOptions {
                    advantage: request.adv,
                    disadvantage: request.dis,
                    multi: false,
                    no_reactions: request.no_reactions,
                    nonlethal: request.nonlethal,
                    use_bi: request.use_bi,
                    use_inspiration: request.use_inspiration,
                };
                return engine::attack_offhand_with_options(
                    state, &attacker, &target, attack, &options, rng, lines,
                );
            }
            if request.adjacent {
                let options = AttackOptions {
                    advantage: request.adv,
                    disadvantage: request.dis,
                    multi: false,
                    no_reactions: request.no_reactions,
                    nonlethal: request.nonlethal,
                    use_bi: request.use_bi,
                    use_inspiration: request.use_inspiration,
                };
                return engine::attack_adjacent_with_options(
                    state, &attacker, &target, attack, &options, rng, lines,
                );
            }
            let options = AttackOptions {
                advantage: request.adv,
                disadvantage: request.dis,
                multi: request.multi,
                no_reactions: request.no_reactions,
                nonlethal: request.nonlethal,
                use_bi: request.use_bi,
                use_inspiration: request.use_inspiration,
            };
            if request.one {
                return engine::attack_one(state, &attacker, &target, attack, &options, rng, lines);
            }
            engine::attack(state, &attacker, &target, attack, &options, rng, lines)
        },
    )
    .map_err(classify_state_error)?;
    finish_combat(outcome, ctx)
}

/// Cast an owned ability against a persisted encounter.
///
/// Same protections and lifetime as [`attack`].
pub fn cast(ctx: &Context, request: CastRequest) -> Result<CombatResponse, DomainError> {
    let protection = state_write_protection(ctx);
    protected(&protection, || run_cast(ctx, request, None))
}

fn run_cast(
    ctx: &Context,
    request: CastRequest,
    continuation: Option<PendingContinuation>,
) -> Result<CombatResponse, DomainError> {
    let path = ctx.state_path();
    let save = ctx.resolved_save();
    let command = match &continuation {
        Some(continuation) => continuation.pending.command.clone(),
        None => request.to_command_json(),
    };
    let invocation = StateInvocation {
        command,
        continuation,
        waiting: std::cell::Cell::new(false),
    };
    let outcome = super::state::run_state_command(
        &path,
        save.as_deref(),
        ctx.seed,
        &invocation,
        |state, rng, lines| {
            let who = canonical_name(state, &request.who)?;
            check_turn(state, &who, &request.ability, request.force, lines)?;
            let options = UseOptions {
                targets: request.targets.clone(),
                option: request.option,
                slot_level: request.slot,
                material: request.material.clone(),
                ignore_components: request.ignore_components,
                advantage: request.adv,
                disadvantage: request.dis,
                no_reactions: request.no_reactions,
                nonlethal: request.nonlethal,
                zone: crate::engine::ZoneCastOptions {
                    exempt: request.exempt.clone(),
                    unanchored: request.unanchored,
                    ring: request.ring,
                    side: request.side,
                    facing: request.facing,
                },
                no_legendary_resist: request.no_legendary_resist,
                use_legendary_resist: request.use_legendary_resist,
                sustain: request.sustain,
                amount: request.amount,
                metamagic: request.metamagic,
                scroll: request.scroll,
            };
            state.nonlethal_request = request.nonlethal;
            engine::use_ability_with_manual_confirmation(
                state,
                &who,
                &request.ability,
                &options,
                request.confirm_manual,
                rng,
                lines,
            )
        },
    )
    .map_err(classify_state_error)?;
    finish_combat(outcome, ctx)
}

fn finish_combat(outcome: StateOutcome, ctx: &Context) -> Result<CombatResponse, DomainError> {
    let pending_prompt = outcome.waiting_prompt;
    let pending_reaction = if pending_prompt.is_some() {
        pending_notice(&ctx.state_path())?
    } else {
        None
    };
    Ok(CombatResponse {
        lines: outcome.lines,
        pending_prompt,
        pending_reaction,
    })
}

fn pending_notice(path: &std::path::Path) -> Result<Option<PendingReaction>, DomainError> {
    let state = EncounterState::load(path).map_err(|error| DomainError::StateUnavailable {
        path: path.display().to_string(),
        detail: format!("{error:#}"),
    })?;
    Ok(state
        .pending_command
        .as_ref()
        .map(|pending| PendingReaction {
            id: pending.window.id.clone(),
            who: pending.window.who.clone(),
            reaction: pending.window.reaction.clone(),
        }))
}

/// Answer a pending reaction for the core loop (`Attack` / `Cast` originals).
///
/// Takes the state-write protections first, like the CLI reaction path did,
/// then validates the pending window and replays the original command.
pub fn reaction(ctx: &Context, request: &ReactionRequest) -> Result<CombatResponse, DomainError> {
    let protection = state_write_protection(ctx);
    protected(&protection, || reaction_locked(ctx, request))
}

fn reaction_locked(
    ctx: &Context,
    request: &ReactionRequest,
) -> Result<CombatResponse, DomainError> {
    let path = ctx.require_state_path()?;
    let state = EncounterState::load(&path).map_err(|error| DomainError::StateUnavailable {
        path: path.display().to_string(),
        detail: format!("{error:#}"),
    })?;
    let pending = state
        .pending_command
        .clone()
        .ok_or(DomainError::NoPendingReaction)?;
    if request.id != pending.window.id {
        return Err(DomainError::StaleReaction {
            detail: format!(
                "reaction ID is no longer current. {}",
                pending.window.prompt()
            ),
        });
    }
    if !super::state::same_save(pending.save.as_deref(), ctx.save.as_deref()) {
        return Err(DomainError::InvalidRequest {
            detail: "use the same save or campaign context as the original combat command"
                .to_string(),
        });
    }
    let continuation = PendingContinuation {
        pending: pending.clone(),
        answer: if request.take {
            ReactionChoice::Take
        } else {
            ReactionChoice::Pass
        },
    };
    match decode_original(&pending) {
        Ok(Original::Attack(request)) => run_attack(ctx, request, Some(continuation)),
        Ok(Original::Cast(request)) => run_cast(ctx, request, Some(continuation)),
        Err(name) => Err(DomainError::UnsupportedOriginal { command: name }),
    }
}

enum Original {
    Attack(AttackRequest),
    Cast(CastRequest),
}

fn decode_original(pending: &PendingCommand) -> Result<Original, String> {
    let Some(object) = pending.command.as_object() else {
        return Err("(unreadable)".to_string());
    };
    let Some((tag, payload)) = object.iter().next() else {
        return Err("(unreadable)".to_string());
    };
    match tag.as_str() {
        "Attack" => serde_json::from_value(payload.clone())
            .map(Original::Attack)
            .map_err(|_| tag.clone()),
        "Cast" | "Use" => serde_json::from_value(payload.clone())
            .map(Original::Cast)
            .map_err(|_| tag.clone()),
        other => Err(other.to_string()),
    }
}

fn classify_state_error(error: anyhow::Error) -> DomainError {
    let detail = format!("{error:#}");
    if detail.starts_with("no combatant matches `") {
        return DomainError::NotFound {
            kind: "combatant",
            query: extract_backtick(&detail).unwrap_or_default(),
        };
    }
    if detail.starts_with("combatant name `") && detail.contains("is ambiguous") {
        let candidates = detail
            .split("matches: ")
            .nth(1)
            .map(|list| list.split(", ").map(str::to_string).collect())
            .unwrap_or_default();
        return DomainError::Ambiguous {
            query: extract_backtick(&detail).unwrap_or_default(),
            candidates,
        };
    }
    if detail.starts_with("encounter is waiting for a player reaction.") {
        return DomainError::PendingReaction {
            prompt: detail
                .split_once("player reaction. ")
                .map(|(_, prompt)| prompt.to_string())
                .unwrap_or_default(),
        };
    }
    if detail.starts_with("failed to read state file") || detail.starts_with("failed to load state")
    {
        return DomainError::StateUnavailable {
            path: extract_path(&detail).unwrap_or_default(),
            detail,
        };
    }
    if detail.contains("写入遭遇状态失败")
        || detail.contains("尚未写入 party")
        || detail.contains("尚未追加日志")
    {
        return DomainError::Storage { detail };
    }
    classify_engine(error)
}

fn extract_backtick(detail: &str) -> Option<String> {
    let start = detail.find('`')? + 1;
    let end = detail[start..].find('`')? + start;
    Some(detail[start..end].to_string())
}

fn extract_path(detail: &str) -> Option<String> {
    let start = detail.find("state file ").map(|index| index + 11)?;
    let end = detail[start..].find(' ').map(|index| index + start)?;
    Some(detail[start..end].trim_end_matches(':').to_string())
}
