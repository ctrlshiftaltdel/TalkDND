//! In-process domain service layer.
//!
//! The CLI is a thin adapter: it parses arguments, routes the core play loop
//! here, and renders the returned lines or JSON. Nothing in this module prints
//! to stdout/stderr, reads argv, or calls `std::process::exit`; every failure
//! is a typed [`DomainError`].
//!
//! # Entry points
//!
//! - [`combat::roll`] — dice expression, optionally logged into a state file.
//! - [`status::status`] — text or JSON encounter projection, including the
//!   player-facing mask (`Context::player`).
//! - [`combat::attack`] / [`combat::cast`] — one persisted encounter command;
//!   a new pending reaction pauses the command and is reported in
//!   [`combat::CombatResponse`].
//! - [`combat::reaction`] — explicit `take` / `pass` for the core loop
//!   (`Attack` / `Cast` originals); the replay keeps the original dice.
//!
//! # Write protection
//!
//! The public write paths (`roll` when it persists, `attack`, `cast`,
//! `reaction`) acquire the same protections the CLI preflight used, through
//! the single implementation in `guards`: the shared transition gate, the
//! SAVE lock on every protocol-enabled save they may write, the campaign-clock
//! consistency check and lock, and the per-encounter lock. A refusal is a
//! typed error raised before the first target write; the guards live until the
//! state → party → log writes finish. The CLI routes these commands here
//! *before* its own preflight, so no lock is taken twice.
//!
//! Multi-file write atomicity and transaction authority remain the #372
//! decision; this layer adds no new authority or permission policy.

pub mod combat;
pub mod context;
pub mod errors;
pub(crate) mod guards;
pub(crate) mod names;
pub(crate) mod state;
pub mod status;
pub(crate) mod turn;

pub use combat::{
    attack, cast, pending_kind, reaction, roll, AttackRequest, CastRequest, CombatResponse,
    PendingKind, PendingReaction, ReactionRequest, RollRequest, RollResponse,
};
pub use context::{read_manifest, state_path, Context};
pub use errors::DomainError;
pub use status::{status, zone_list, StatusRequest, StatusResponse, ZoneListResponse};
