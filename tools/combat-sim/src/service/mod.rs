//! In-process domain service layer.
//!
//! The CLI is a thin adapter: it parses arguments, performs the transition-gate
//! and SAVE-lock preflight, calls one entry point here, and renders the returned
//! lines or JSON. Nothing in this module prints to stdout/stderr, reads argv,
//! or calls `std::process::exit`; every failure is a typed [`DomainError`].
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
//! # Boundaries
//!
//! The service layer does not take the SAVE lock, does not consult the
//! transition gate and does not record session logs. The CLI adapter performs
//! that preflight before calling in, so an in-process caller that writes must
//! provide the same preflight (see `crate::cli::locks`). Multi-file write
//! atomicity and transaction authority remain separate decisions.

pub mod combat;
pub mod context;
pub mod errors;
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
pub use status::{status, StatusRequest, StatusResponse};
