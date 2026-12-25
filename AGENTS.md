If you are here to PLAY / run the game as DM: go to `LetsPlay/` and start your agent there; `LetsPlay/AGENTS.md` is the DM guide; ignore this file.

# AGENTS.md — TalkDND Developer Guide

TalkDND is a standalone CLI D&D play kit (`LetsPlay/` + Rust CLI tools). Web RPG development has moved to the independent `WebDND` project. No workflow-orchestration lock-in applies here: use whatever planning, subagent, or local workflow best fits the task and your tools.

> **Active Milestone (`v1.26.2` Shipped · Steady-State Maintenance + Plan A Authorized Assets Exception)**: Phase J0–J2 shipped in `v1.22.0` (`main` `83ceda2` / PR `#586`; structured spell batch waves closed at 2014: 145 / 2024: 150), Phase K0–K2 shipped in `v1.23.0` (`main` `dcedec4`, PR `#587`–`#589`), Phase L0–L3 shipped in `v1.24.0`–`v1.26.0` (PR `#590`–`#601`), the post-review hardening patch shipped in `v1.26.1` (PR `#602` / `ec468d5`), and the steady-state maintenance closure patch shipped in `v1.26.2` (PR `#604`, `#606`, clean-root 53-EU re-run `S=95.4738`). Current steady-state baseline and maintenance rules live in [docs/EXECUTION-PLAN.md](docs/EXECUTION-PLAN.md), the authorized digital assets bundling plan (Plan A, authorizing `talkdnd asset` and `talkdnd-dev verify-bundle` as a maintenance exception while keeping all freeze boundaries intact) in [docs/BUNDLED-ASSETS-PLAN.md](docs/BUNDLED-ASSETS-PLAN.md), the archived Phase L plan in [docs/archive/V1.24-V1.26-PHASE-L-EXECUTION-PLAN.md](docs/archive/V1.24-V1.26-PHASE-L-EXECUTION-PLAN.md), and the cross-platform advancement RFC in [docs/decisions/2026-12-19-cross-platform-advancement-rfc.md](docs/decisions/2026-12-19-cross-platform-advancement-rfc.md); Phase J3 remains frozen.

## Repository Map

- `LetsPlay/`: Self-contained play root (`README.md`, `AGENTS.md` DM guide, `docs/`, `Rules/`, `tools/pdf2md/`, gitignored `bin/` and `Saves/`).
- `tools/combat-sim/`: Data-driven D&D 2014/2024 combat engine & CLI (`LetsPlay/Rules/combat/{common,2014,2024}` + adventure `combat/`).
- `tools/talkdnd/`: DM helper CLI (`start`, `chargen`, `char`, `check`, `guard`, checkpoints, advancement; plus planned Plan A `asset` subcommands) depending on `combat-sim` and `advancement-lock`.
- `tools/advancement-lock/`: Shared advancement control files and transition gate crate.
- `tools/talkdnd-dev/`: Std-only dev helper CLI (`check-leaks`, `check-letsplay`, `migrate-layout`, `fetch-binary`, `install-local`, `release-notes`; plus planned Plan A `verify-bundle`).
- `docs/`: Product charter ([PROJECT-CHARTER.md](docs/PROJECT-CHARTER.md)), design goals ([PLAN.md](docs/PLAN.md)), authorized asset plan ([BUNDLED-ASSETS-PLAN.md](docs/BUNDLED-ASSETS-PLAN.md)), specs, and decision logs.

## Core Invariants

1. **Play Root Self-Contained**: Everything needed to play lives in `LetsPlay/`. Tracked play text must not reference paths outside `LetsPlay/`, and no launcher may point outside `LetsPlay/`. Binaries live in gitignored `LetsPlay/bin/`.
2. **Privacy & Copyright**: Never commit or publish into the main Git repo / main Release any licensed books/adventures (`LetsPlay/Rules/{2014,2024}/*`, `LetsPlay/Adventures/*`), FULL packs (`LetsPlay/Rules/packs/*`), personal saves (`LetsPlay/Saves/*`), `**/dm-secrets.md`, `.local/`, or non-SRD combat data. Authorized digital assets distribute exclusively via the separate Plan A asset channel.
3. **Tech Stack**: Project programs and dev tools are Rust. The only accepted Python exception is `LetsPlay/tools/pdf2md/`, always run via `uv` (`uv sync` / `uv run --project LetsPlay/tools/pdf2md ...`), never raw `pip` or `venv`. New crates/dependencies need explicit approval.
4. **Save Schema & Releases**: Save structure follows `LetsPlay/docs/layout.md`; schema changes require automatic migration in `talkdnd` and a minor/major version bump. All four workspace crates share `[workspace.package] version` in `Cargo.toml`, and `CHANGELOG.md` must have a matching section before pushing a `v*` tag.
5. **Test Integrity**: Never weaken, skip, or delete assertions to make a check pass. Note that `tools/combat-sim/src` files may carry a read-only attribute on disk (`chmod u+w` before editing, `chmod a-w` after verifying on Unix, or clear/restore read-only on Windows as needed).
6. **Binary Updates**: When `src` is unchanged, install prebuilt binaries with `cargo run --package talkdnd-dev -- fetch-binary`. Rebuild locally with `install-local` only when Rust `src` changes.

## Verification Commands

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --package talkdnd-dev -- check-leaks
cargo run --package talkdnd-dev -- check-letsplay
uv run --locked --project LetsPlay/tools/pdf2md --group dev pytest -q LetsPlay/tools/pdf2md/tests
```

### Post-release 53-EU re-run

The `#[ignore]`d `acceptance_53eu` test re-runs the 53 EU / 11-axis matrix from
`docs/decisions/2026-12-02-cli-final-release-acceptance.md` §3 against a downloaded
play root and prints the same `total=53, fails=0, not_run=0, S=...` summary. Run it
only on a clean play root whose `Saves/` contains nothing but `README.md`; it
refuses to touch a root with real saves, and it removes every save it created.

```bash
TALKDND_ACCEPT_ROOT=/path/to/TalkDND \
TALKDND_ACCEPT_FULL_PACKS=/path/to/Rules/packs \
  cargo test --package talkdnd-dev --test acceptance -- --ignored --nocapture
```

- `TALKDND_ACCEPT_ROOT` (required): extracted Windows/Linux play root with
  `bin/talkdnd` and `bin/combat-sim`; both `--version` builds must match.
- `TALKDND_ACCEPT_FULL_PACKS` (optional): local directory holding
  `full-2014-*.pack.json` / `full-2024-*.pack.json` plus the identified
  `Rules/2014/` and `Rules/2024/` book folders next to it. Without it, A9-04's
  unlocked-FULL half is `NOT_RUN` and the run fails the summary. Never commit or
  print pack/book contents; the harness only copies them inside the local disk.
- `TALKDND_ACCEPT_ONLY` (optional): comma-separated EU ids for single-EU
  debugging; filtered runs print the skipped EUs and do not score.
- `TALKDND_ACCEPT_KEEP=1` (optional): keep the run's saves for inspection
  instead of restoring `Saves/`.
