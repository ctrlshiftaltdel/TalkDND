# 2026-12-09 Phase F0 RFC: Embedded SQLite + FTS5 Save Storage (`save.db`)

- **Issue**: #537 (Phase F0)
- **Epic**: #534 (Post-`v1.11.0` Roadmap)
- **Date**: 2026-12-09
- **Status**: **Implemented (F0–F3)** — Delivered via `rusqlite = "0.41"` (`bundled`) and `talkdnd db status|rebuild|search|import-yaml|export-yaml|query|verify`, with automatic WAL checkpointing before snapshots and backups while keeping YAML/Markdown human-readable and backward-compatible.

## 1. Problem & Motivation

As TalkDND has expanded across long-running campaigns, sandbox play, and advancement tracking, each save slot (`Saves/<slot>/`) now maintains more than a dozen independent YAML/JSON files (`save-meta.yaml`, `progress.yaml`, `entities.yaml`, `relations.yaml`, `reveals.yaml`, `memory.yaml`, `original.yaml`, `identified.yaml`, `world-time.yaml`, `sandbox.yaml`, `clocks.yaml`, `secret-terms.yaml`, `integrity.yaml`, `sheets/*.yaml`).

This flat-file layout creates three scaling bottlenecks:
1. **Non-atomic multi-file updates**: Commands that touch multiple ledgers (e.g., `talkdnd time advance` updating `world-time.yaml` and ticking `clocks.yaml`, or `talkdnd sandbox fact add` updating `sandbox.yaml`, `canon.md`, and session logs) currently rely on sequential `atomic_write` calls. A mid-command failure can leave ledgers out of sync.
2. **Linear full-file scans for search and spoiler guard**: `talkdnd knowledge search` and `talkdnd guard` re-read and scan multiple YAML/Markdown files on every invocation, degrading as campaign logs, entities, and reveals grow over dozens of sessions.
3. **Cross-ledger relational queries**: Querying relationships, faction clocks linked to entities, or unrevealed secrets across ledgers requires loading and joining full YAML trees in memory.

## 2. Design Principles (Non-Negotiable Constraints)

1. **Hybrid Truth Model (SQLite for Ledgers, Markdown for Human Reading)**:
   - `Saves/<slot>/save.db` stores structured state, ledgers, clocks, relations, and FTS5 search indices.
   - Human-facing files — `Characters/*.md`, `Sessions/*.md`, `canon.md`, `dm-secrets.md`, `dm-plan.md`, and `digest.md` — **remain plain Markdown** on disk so players and DMs can always read, review, and archive campaigns without database tools.
2. **Zero External Dependencies / Self-Contained Play Root**:
   - SQLite is statically embedded into the Rust binaries (`rusqlite` with `bundled`). No external database server, daemon, or system `libsqlite3` installation is required on macOS, Linux, or Windows.
3. **Strict Compatibility & Reversible Migration**:
   - Legacy YAML saves continue to load and migrate idempotently after a whole-save backup into `Saves/_backups/`.
   - An explicit `talkdnd db export-yaml` escape hatch exports structured tables back to human-inspectable YAML snapshots at any time.
4. **No Privacy / Copyright Leaks**:
   - `save.db` (plus `-wal`/`-shm` if present) lives strictly inside `Saves/<slot>/`, which is gitignored. Ruleset isolation (`5e-*` vs `5.5e-*`) and DM-only secret filtering (`dm_only` / `hidden`) are enforced at the query layer.

## 3. Proposed Schema (`save.db` v1)

```sql
-- Schema & save metadata
CREATE TABLE db_meta (
    key        TEXT PRIMARY KEY,
    value_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

-- Core campaign ledgers
CREATE TABLE entities (
    id         TEXT PRIMARY KEY,
    kind       TEXT NOT NULL,
    name       TEXT NOT NULL,
    status     TEXT NOT NULL DEFAULT 'active',
    attitude   TEXT,
    notes      TEXT NOT NULL DEFAULT '',
    dm_only    INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);

CREATE TABLE relations (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    kind       TEXT NOT NULL,
    from_id    TEXT NOT NULL,
    to_id      TEXT NOT NULL,
    note       TEXT NOT NULL DEFAULT '',
    active     INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    ended_at   TEXT
);

CREATE TABLE reveals (
    n          INTEGER PRIMARY KEY,
    date       TEXT NOT NULL,
    fact       TEXT NOT NULL,
    source     TEXT NOT NULL DEFAULT '',
    tags_json  TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE memories (
    id         TEXT PRIMARY KEY,
    scope      TEXT NOT NULL,
    text       TEXT NOT NULL,
    confirmed  INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE TABLE original_entries (
    id          TEXT PRIMARY KEY,
    kind        TEXT NOT NULL,
    name        TEXT NOT NULL,
    rarity      TEXT NOT NULL,
    chapter     TEXT NOT NULL,
    note        TEXT NOT NULL DEFAULT '',
    hidden      TEXT,
    player_hook INTEGER NOT NULL DEFAULT 0,
    logged_at   TEXT NOT NULL
);

CREATE TABLE sandbox_pois (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    distance   TEXT NOT NULL DEFAULT '',
    status     TEXT NOT NULL DEFAULT 'unvisited',
    hook       TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL
);

CREATE TABLE sandbox_facts (
    id         TEXT PRIMARY KEY,
    fact       TEXT NOT NULL,
    source     TEXT NOT NULL DEFAULT 'player',
    logged_at  TEXT NOT NULL
);

CREATE TABLE clocks (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    faction      TEXT NOT NULL DEFAULT '',
    segments     INTEGER NOT NULL,
    filled       INTEGER NOT NULL DEFAULT 0,
    status       TEXT NOT NULL DEFAULT 'active',
    cadence_days INTEGER,
    last_day     INTEGER,
    consequence  TEXT NOT NULL DEFAULT '',
    outcome      TEXT NOT NULL DEFAULT '',
    dm_only      INTEGER NOT NULL DEFAULT 0,
    updated_at   TEXT NOT NULL
);

-- Rebuildable FTS5 index for `knowledge search` and `guard`
CREATE VIRTUAL TABLE fts_knowledge USING fts5(
    source_kind,
    source_id,
    visibility,   -- 'public' | 'dm_only'
    title,
    body,
    tokenize = 'unicode61'
);
```

> Note on CJK tokenization: SQLite's built-in `unicode61` works well for Latin/English terms; for Chinese queries, Phase F1 will evaluate either `trigram` tokenizer (`tokenize = 'trigram'`) or normalized CJK bigram pre-tokenization in Rust so `talkdnd knowledge search` and `talkdnd guard` match Chinese phrases with zero extra C extensions.

## 4. Concurrency, SAVE Lock & Integrity Integration

1. **Lock Ordering**:
   - The existing `advancement-lock` (`SAVE` lock) remains the outer cross-process serialization gate: `SAVE → checkpoint .talkdnd.lock → SQLite BEGIN IMMEDIATE → integrity .talkdnd.integrity.lock`.
   - SQLite connections configure `PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;`.
2. **Snapshots, Backups & Integrity**:
   - Before `checkpoint snapshot`, `checkpoint restore`, `migrate` backup, or `combat-sim::integrity::snapshot`, `talkdnd` runs `PRAGMA wal_checkpoint(TRUNCATE)` while holding `SAVE` so `save.db` is flushed into a single deterministic file (no dangling `-wal`/`-shm` drift).
   - `combat-sim::integrity` fingerprints `save.db` (excluding derived FTS5 rebuild metadata or hashing logical dump / checkpointed file).
   - `migrate::copy_tree` and `checkpoint::copy_tree` exclude `save.db-wal` and `save.db-shm` (runtime control files) while copying the checkpointed `save.db`.

## 5. Phased Rollout Plan

| Phase | Scope | Risk Profile |
| --- | --- | --- |
| **F0 (This RFC)** | Architecture, schema, lock/backup semantics, and `rusqlite` dependency approval | Docs only (zero code risk) |
| **F1** | Shadow read-only FTS5 index (`save.db` populated from existing YAML/MD) powering `talkdnd knowledge search` & `talkdnd db status|rebuild`; YAML remains source of truth | Very low (derived index, deletable/rebuildable) |
| **F2** | Transactional ledger migration (`entities`, `relations`, `reveals`, `memory`, `sandbox`, `clocks`, `original`) with automatic YAML import + `talkdnd db export-yaml` | Medium (backed by pre-migration `Saves/_backups/` + round-trip tests) |
| **F3** | Deprecate legacy YAML ledgers to migration-input only; keep `Characters/*.md`, `Sessions/*.md`, `canon.md`, `dm-secrets.md`, `dm-plan.md`, `digest.md` as first-class Markdown | Low (after F2 soak) |

## 6. Third-Party Dependency Approval Gate (Required Before Phase F1)

Per project governance, adding a new third-party Rust crate to `Cargo.toml` requires explicit owner approval:

- **Proposed Crate**: `rusqlite = { version = "0.32", features = ["bundled"] }`
- **License**: MIT (compatible with TalkDND)
- **Bundled SQLite**: Compiles SQLite C amalgamation statically via `libsqlite3-sys` (FTS5 enabled by default in `bundled` builds; verified in Phase F1 CI across `macos-15`, `ubuntu-latest`, `windows-latest`).
- **Expected Footprint**:
  - Release binary size increase: ~1.2–1.8 MB (stripped)
  - Clean build time increase: ~5–8 s for `libsqlite3-sys` (cached across incremental builds)
  - Runtime dependencies added: **None** (zero external DLL/dylib/so requirements)
- **Alternatives Considered**:
  - *Pure-Rust SQLite clones (e.g., Limbo/Turso)*: Not yet mature enough for production save durability or FTS5 parity.
  - *Embedded KV stores (`redb`, `sled`)*: Lack SQL relational queries and native FTS5 full-text indexing, requiring custom query/index engines.
  - *Keeping YAML-only indefinitely*: Does not solve multi-ledger atomicity or O(N) scan latency for long campaigns.

**Decision Requested**: Approve adding `rusqlite` (`bundled`) to `tools/talkdnd/Cargo.toml` (and optionally a shared `tools/save-db` internal crate) to unlock Phase F1 implementation.
