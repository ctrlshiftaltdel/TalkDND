//! Headless D&D 5e (2014 / 2024 rules, selected per campaign) combat engine.
//!
//! The crate is split into small modules so that the generic rules engine, the
//! persisted encounter state and the command-line interface can be tested
//! independently. Campaign-specific content lives in data files; the engine
//! only understands generic rules and the content vocabulary.
//!
//! `service` is the print-free in-process boundary: the CLI parses and renders,
//! the service executes.

// No module in this crate needs raw pointers or FFI. Anything that does has to
// arrive with an explicit, reviewed exception instead of appearing quietly.
#![forbid(unsafe_code)]
// Panic paths are audited: a `unwrap()` that can fire outside tests turns a
// single CLI command into an aborted process, and in the planned long-lived
// service into a dead server. `expect` with a stated invariant stays allowed.
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod ai;
pub mod balance;
pub mod budget;
pub mod campaign_time;
pub mod cli;
pub mod content;
pub mod dice;
pub mod encounter_lifecycle;
pub mod engine;
pub mod fsutil;
pub mod integrity;
pub mod long_cast;
pub mod party;
pub mod player;
pub mod playtest;
mod reactions;
pub mod roll;
pub mod service;
pub mod sim;
pub mod space;
pub mod srd;
pub mod srd_pack;
pub mod srd_prose;
pub mod state;
