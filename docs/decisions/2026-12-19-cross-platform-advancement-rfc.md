# RFC: Cross-Platform Lightweight Local Advancement Commit (Windows / macOS)

- **Status**: Draft / Read-Only RFC (Phase L3.6 — Phase J3 remains strictly frozen)
- **Date**: 2026-12-19
- **Author**: TalkDND Maintainers
- **Related**: `docs/EXECUTION-PLAN.md` (Phase L3.6), `docs/PROJECT-CHARTER.md`, `tools/advancement-lock/`, `tools/talkdnd/src/advancement_commit.rs`

## 1. Background & Problem Statement

TalkDND's Phase 1 D-protocol (`talkdnd advancement submit` / `recover`, schema `10 -> 11`) provides strict crash-consistent durability guarantees that depend on POSIX `fsync`-on-directory and `ext4` atomic rename semantics. Consequently, admission (`advancement_admission.rs`) restricts live D-protocol writes to admitted local Linux `ext4` filesystems, while Windows and macOS users remain on schema `10` (using `talkdnd level-up` / `checkpoint snapshot|restore`).

Phase J3 — which covers full POSIX `ext4` commit simulation on Windows/macOS, SQLite Phase F3 primary-store cutover, multiclass Schema-12 D-protocol derivation, and issues `#264` / `#343` — is **strictly frozen** to avoid over-engineering unverified OS filesystem guarantees.

However, Windows and macOS players still benefit from a clear, documented evaluation of whether a **lightweight, honest-guarantee local advancement commit path** can be offered in a future release without weakening Linux `ext4` D-protocol semantics or reopening Phase J3.

## 2. Design Goals & Explicit Non-Goals

### Goals
1. **Zero Regression to Linux ext4 D-Protocol**: Keep Linux `ext4` admission, SAVE-lock ordering (`SAVE -> checkpoint -> integrity`), and `state.json` durability invariants 100% unchanged.
2. **Honest Crash-Recovery Semantics**: Never claim `ext4` power-loss durability on macOS APFS (`F_FULLFSYNC` caveats) or Windows NTFS (rename/tunneling/antivirus lock-sharing quirks). Document exact failure modes transparently.
3. **Fail-Closed Pre-Spend Validation**: Validate character eligibility, XP/milestone gates, and preview digest binding *before* taking any write action.
4. **Simple, Auditable Rollback**: Always create a timestamped whole-save backup under `Saves/_backups/` prior to writing any target file, and provide an explicit human-confirmed rollback command if commit fails mid-flight.

### Non-Goals (Strictly Out of Scope / Frozen in Phase J3)
- Emulating Linux `ext4` directory `fsync` barriers on Windows or macOS.
- Replacing `advancement-lock`'s SAVE protocol or altering `STATE_SCHEMA_VERSION` / save schema `10`.
- Auto-recovering or auto-replaying interrupted commits without explicit human confirmation.
- Multiclass Schema-12 derivation or SQLite F3 primary-store migration.

## 3. Proposed Lightweight Commit Architecture (Future Opt-In)

If approved in a post-v1.26.0 milestone, a lightweight local commit backend (`CommitTier::LocalSnapshot`) for Windows/macOS would execute in 5 deterministic stages:

1. **Preflight (Read-Only)**:
   - Run the existing read-only `advancement_preview -> advancement_selection -> advancement_derivation` chain.
   - Verify `--preview-id` matches the current save state digest (fail-closed if stale).
2. **Advisory Serialization Lock**:
   - Acquire `Saves/<slot>/.talkdnd.advancement.local.lock` using `std::fs::File::try_lock()` with bounded timeout (`5s`, fail-closed, never delete/take over stale locks).
3. **Whole-Save Snapshot Backup**:
   - Copy the current save tree (excluding runtime lock/cache files) to a freshly allocated `Saves/_backups/<slot>-<ts>-adv-<op_id>/` directory with a SHA-256 manifest, reusing `checkpoint::copy_tree` semantics.
4. **Atomic Sibling Temp-File Publish**:
   - Write each modified file (`sheets/<id>.yaml`, `Characters/<id>.md`, `combat/party-state.yaml`, `progress.yaml`, `Sessions/*.md`) to a unique sibling `.tmp-<pid>-<ns>` file, flush, and `fs::rename` into place.
   - Update `integrity.yaml` under `.talkdnd.integrity.lock`.
5. **Explicit Recovery on Mid-Flight Error**:
   - If any rename fails before all targets publish, attempt a verified mirror rollback from the pre-commit backup (identical to `checkpoint::restore_inner`).
   - If rollback itself fails or a post-commit step (session log / integrity update) fails, emit a clear error naming the failed stage and the exact backup path under `Saves/_backups/` so the player/DM can restore manually.

## 4. Platform Trade-Off Comparison

| Dimension | Linux `ext4` D-Protocol (Current) | Proposed Windows/macOS `LocalSnapshot` |
|---|---|---|
| Target Platforms | Admitted local Linux `ext4` | Windows (NTFS) & macOS (APFS) |
| Power-Loss Atomicity | Strict (`fsync` file + parent dir + state machine) | Best-effort app-crash safe; relies on whole-save backup on power loss |
| Lock Mechanism | OS `flock` + `state.json` (`ready`/`active`/`in_doubt`) | OS `File::try_lock` (bounded 5s, fail-closed) |
| Save Schema Impact | Schema `11` | Compatible with Schema `10` (no schema bump required) |
| Recovery UX | `talkdnd advancement recover --choice rollback\|continue --confirm` | Automatic mirror rollback on rename error + manual restore from `Saves/_backups/` |

## 5. Open Questions for Maintainer Decision

1. **Opt-In Flag vs. Default**: Should `talkdnd advancement submit` on Windows/macOS require an explicit `--local-snapshot` flag (acknowledging the weaker power-loss guarantee), or be enabled via `talkdnd settings`?
2. **Windows Antivirus Retries**: Should `fs::rename` on Windows include a short bounded retry (e.g., 3 attempts × 50 ms on `PermissionDenied`) for Defender/indexer transient holds, or fail immediately and roll back?
3. **Scope Boundary**: Should this RFC remain permanently separate from the Linux D-protocol (`schema 11`), keeping `advancement_admission.rs` untouched?

## 6. Conclusion

This RFC is **read-only** and introduces zero runtime code changes in Phase L3.6. Phase J3 remains frozen; implementation requires explicit maintainer sign-off on §5 above.
