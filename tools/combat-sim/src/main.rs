// The binary only wires the crate entry points together; it has no reason to
// touch `unsafe` either.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

fn main() -> anyhow::Result<()> {
    if combat_sim::playtest::worker_if_requested() {
        return Ok(());
    }
    combat_sim::cli::run()
}
