If you are here to PLAY / run the game as DM: go to `LetsPlay/` and start your agent there; `LetsPlay/AGENTS.md` is the DM guide; ignore this file.

# AGENTS.md — TalkDND Developer Guide

TalkDND is a standalone CLI D&D play kit (`LetsPlay/` + Rust CLI tools). Web RPG development has moved to the independent `WebDND` project. No workflow-orchestration lock-in applies here: use whatever planning, subagent, or local workflow best fits the task and your tools.

## Repository Map

- `LetsPlay/`: Self-contained play root (`README.md`, `AGENTS.md` DM guide, `docs/`, `Rules/`, `tools/pdf2md/`, gitignored `bin/` and `Saves/`).
- `tools/combat-sim/`: Data-driven D&D 2014/2024 combat engine & CLI (`LetsPlay/Rules/combat/{common,2014,2024}` + adventure `combat/`).
- `tools/talkdnd/`: DM helper CLI (`start`, `chargen`, `char`, `check`, `guard`, checkpoints, advancement) depending on `combat-sim` and `advancement-lock`.
- `tools/advancement-lock/`: Shared advancement control files and transition gate crate.
- `tools/talkdnd-dev/`: Std-only dev helper CLI (`check-leaks`, `check-letsplay`, `migrate-layout`, `fetch-binary`, `install-local`, `release-notes`).
- `docs/`: Product charter ([PROJECT-CHARTER.md](docs/PROJECT-CHARTER.md)), design goals ([PLAN.md](docs/PLAN.md)), specs, and decision logs.

## Core Invariants

1. **Play Root Self-Contained**: Everything needed to play lives in `LetsPlay/`. Tracked play text must not reference paths outside `LetsPlay/`, and no launcher may point outside `LetsPlay/`. Binaries live in gitignored `LetsPlay/bin/`.
2. **Privacy & Copyright**: Never commit or publish copyrighted books/adventures (`LetsPlay/Rules/{2014,2024}/*`, `LetsPlay/Adventures/*`), personal saves (`LetsPlay/Saves/*`), `**/dm-secrets.md`, `.local/`, or non-SRD combat data.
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
