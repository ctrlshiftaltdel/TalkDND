//! Save schema metadata (`Saves/<slot>/save-meta.yaml`) and migrations.
//!
//! The schema number describes the on-disk layout of a save:
//! 1 = Markdown sheets only, 2 = structured `sheets/<id>.yaml`, 3 = versioned
//! YAML files plus `save-meta.yaml`, 4 = the locked adventure-deviation
//! settings (`deviation:`) in `save-meta.yaml`, 5 = per-save `settings:`
//! (dice display, default on), 6 = every party member (player characters and
//! DM-run companions) in `Characters/` with a `controller:` field in
//! `sheets/<id>.yaml`; `NPCs/` keeps only story NPCs, 7 = book paths in save
//! files use the one-folder-per-book library (`Adventures/<slug>/`,
//! `Rules/<edition>/<slug>/`, converted index in `index/`; see
//! [`crate::library`]), 8 = per-save DM style settings (`settings.style`:
//! narration, detail, pace, npc_voice, options; see [`Style`] and
//! `LetsPlay/docs/narration.md`), 9 = per-save automation switches
//! (`settings.automation`: fixed categories with `manual` / `assisted` /
//! `auto` levels, save defaults plus scene and encounter overrides; see
//! [`Automation`] and `tools/talkdnd/docs/AUTOMATION.md`), 10 = structured
//! spell lists (`spells` block on every `sheets/<id>.yaml`, adopted precisely
//! from `chargen.json` or the Markdown `## 法术` section, unmatched names kept
//! in `legacy`; hand-edited (dirty) sheets are never rewritten — see
//! `migrate_spells_10` and docs/SPELLCASTING.md §3.6), 11 = every party
//! character carries a strict v1 advancement identity: a `talkdnd-identity`
//! marker on the Markdown card or a `talkdnd_identity` field on the
//! structured sheet, paired with an `advancement/<id>.yaml` sidecar record
//! (`history: unknown`; see `advancement_sidecar` and
//! docs/ADVANCEMENT-IDENTITY-CONTRACT.md §6). 10→11 never rewrites bytes the
//! DM already edited: the binding appends a marker to the reviewed preimage
//! only after the DM confirms its digest via `migrate --confirm-binding`, and
//! the whole step publishes through the D protocol (admission, verified
//! backup with ext4 ACL/xattr metadata, intent, explicit recovery). Without
//! confirmations — or on a platform that fails admission — the save stays at
//! schema 10 and the report lists the pending preimage digests.
//! `talkdnd start` and
//! `talkdnd migrate` back the whole save up into `Saves/_backups/` before
//! writing, then run the migrations in order. A save from a newer talkdnd is
//! refused: this binary cannot know its format.
//!
//! Migrations only update the integrity manifest for files that were clean
//! before; a file the DM had already hand-edited stays flagged.

use crate::classdata::Book;
use crate::progress::Progress;
use crate::reveal;
use crate::{charsheet, check, save};
use anyhow::{bail, Context, Result};
use combat_sim::fsutil::atomic_write;
use combat_sim::party::PartyState;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub const FILE: &str = "save-meta.yaml";
pub const CURRENT_SCHEMA: u32 = 11;
pub const BACKUP_DIR: &str = "_backups";

mod meta;
pub use meta::{
    detect, init, init_with_deviation, load, path, Deviation, DeviationMode, Migration, SaveMeta,
};
pub(crate) use meta::{meta_bytes, write_meta};

#[derive(Debug, Default, Clone)]
pub struct Report {
    pub from: u32,
    pub to: u32,
    pub dry_run: bool,
    /// Backup path relative to the play folder.
    pub backup: Option<String>,
    pub sheets: Vec<String>,
    /// 3→4: the old save had no deviation; it becomes scope 0 (no deviation).
    pub deviation_default: bool,
    /// 4→5: the old save had no settings; dice display becomes on.
    pub settings_default: bool,
    /// 7→8: the old save had no style; the narration defaults are written.
    pub style_default: bool,
    /// 8→9: the old save had no automation switches; charter defaults are written.
    pub automation_default: bool,
    /// 5→6: companion sheets moved from NPCs/ to Characters/ ("old → new").
    pub companions: Vec<String>,
    /// 5→6: sheets/<id>.yaml files that got a `controller:` field ("id=controller").
    pub controllers: Vec<String>,
    /// 5→6: anything the DM should look at (name collisions, ...).
    pub warnings: Vec<String>,
    /// 6→7: save files whose book paths were repointed to the
    /// one-folder-per-book library (paths relative to the save).
    pub books: Vec<String>,
    /// 9→10: sheets that got a `spells` block ("id: summary" lines).
    pub spell_sheets: Vec<String>,
    /// 9→10: sheets that already carried a block (defaults filled only).
    pub spell_kept: Vec<String>,
    /// 9→10: dirty sheets left untouched (they stay flagged and keep their
    /// content byte-for-byte; listed so the DM can adopt them by hand).
    pub spell_dirty: Vec<String>,
    /// 9→10: free-text entries that could not be mapped to ids ("id=名字").
    pub spell_legacy: Vec<String>,
    /// 10→11: carriers that got a strict v1 binding (save-relative paths).
    pub identity_bound: Vec<String>,
    /// 10→11: unbound characters the DM has not confirmed yet. Each line is a
    /// `PATH=DIGEST` review pair; run `migrate --confirm-binding` with them.
    pub identity_pending: Vec<String>,
    /// 10→11: fail-closed reasons. When non-empty, no binding happened.
    pub identity_refused: Vec<String>,
    /// 10→11: whether the save's environment passed #344 admission.
    pub identity_admitted: Option<bool>,
    /// 10→11: D-protocol backup directory (absolute), verified with ext4
    /// ACL/xattr metadata.
    pub identity_d_backup: Option<PathBuf>,
    pub log_text: Option<String>,
}

impl Report {
    pub fn already_current(&self) -> bool {
        self.from == self.to
    }

    pub fn lines(&self) -> Vec<String> {
        if self.already_current()
            && self.identity_pending.is_empty()
            && self.identity_refused.is_empty()
        {
            return vec![format!("存档 schema {}：无需迁移", self.to)];
        }
        if self.dry_run {
            let mut v = vec![if self.already_current() {
                format!(
                    "dry-run：存档 schema {} 本体已就绪；只读核对成长身份（未写入任何文件）",
                    self.to
                )
            } else {
                format!(
                    "dry-run：存档 schema {} → {}；会先把整份存档备份到 Saves/{BACKUP_DIR}/，再迁移（未写入任何文件）",
                    self.from, self.to
                )
            }];
            if !self.sheets.is_empty() {
                v.push(format!("会迁移角色卡：{}", self.sheets.join(", ")));
            }
            if self.deviation_default {
                v.push("会写入剧本偏离度：scope 0（不偏离）、无比例（旧存档没有设置过）".into());
            }
            if self.settings_default {
                v.push(
                    "会写入桌面设置：骰子显示开（默认；可随时用 `talkdnd settings dice off` 关闭）"
                        .into(),
                );
            }
            if self.style_default {
                v.push(format!(
                    "会写入桌面风格：{}（旧存档没有设置过；`talkdnd settings style show` 查看）",
                    Style::default().describe()
                ));
            }
            if self.automation_default {
                v.push(
                    "会写入自动化设置：按章程默认（结算/战斗流程 auto，NPC/玩家选择/反应/接近上限 assisted；`talkdnd settings automation` 查看）"
                        .into(),
                );
            }
            if !self.companions.is_empty() {
                v.push(format!(
                    "会把队友从 NPCs/ 移到 Characters/：{}",
                    self.companions.join("，")
                ));
            }
            if !self.controllers.is_empty() {
                v.push(format!(
                    "会写入操控方 controller：{}",
                    self.controllers.join(", ")
                ));
            }
            if !self.books.is_empty() {
                v.push(format!(
                    "会把书本路径改到一书一文件夹的新位置：{}",
                    self.books.join(", ")
                ));
            }
            if !self.spell_sheets.is_empty() {
                v.push(format!(
                    "会为角色卡添加 spells 法术列表块：{}",
                    self.spell_sheets.join("，")
                ));
            }
            if !self.spell_kept.is_empty() {
                v.push(format!(
                    "已有 spells 块的角色卡只补缺省字段（列表不动）：{}",
                    self.spell_kept.join("，")
                ));
            }
            if !self.spell_dirty.is_empty() {
                v.push(format!(
                    "手改过的角色卡不会被重写（保持原样、保持标记，法术列表之后用命令补）：{}",
                    self.spell_dirty.join("，")
                ));
            }
            if !self.spell_legacy.is_empty() {
                v.push(format!(
                    "无法映射到法术 id 的旧条目会进 legacy：{}",
                    self.spell_legacy.join("，")
                ));
            }
            for w in &self.warnings {
                v.push(format!("注意：{w}"));
            }
            if !self.identity_pending.is_empty() {
                v.push("会绑定成长身份（需 DM 先只读核对并确认以下前像摘要）：".into());
                for pending in &self.identity_pending {
                    v.push(format!("  {pending}"));
                }
            }
            if !self.identity_refused.is_empty() {
                v.push("以下情况拒绝自动绑定，迁移会停在 schema 10：".into());
                for refused in &self.identity_refused {
                    v.push(format!("  {refused}"));
                }
            }
            if let Some(admitted) = self.identity_admitted {
                v.push(if admitted {
                    "环境已通过 #344 准入（本地 Linux ext4）".into()
                } else {
                    "环境未通过 #344 准入：schema 10→11 的身份写入会被拒绝，存档保持 schema 10"
                        .into()
                });
            }
            return v;
        }
        let mut v = vec![if self.already_current() {
            if self.identity_pending.is_empty() {
                format!("存档 schema {}：无需迁移", self.to)
            } else {
                format!(
                    "存档 schema {}：本体已就绪；成长身份未完成（另跑 `migrate --dry-run` 核对并确认）",
                    self.to
                )
            }
        } else {
            format!("存档 schema {} → {}：迁移完成", self.from, self.to)
        }];
        if let Some(b) = &self.backup {
            v.push(format!("迁移前整份备份：`{b}`"));
        }
        if !self.sheets.is_empty() {
            v.push(format!(
                "已迁移角色卡 {} 张：{}",
                self.sheets.len(),
                self.sheets.join(", ")
            ));
        }
        if self.deviation_default {
            v.push("剧本偏离度：旧存档未设置，按 scope 0（不偏离）、无比例处理".into());
        }
        if self.settings_default {
            v.push("桌面设置：骰子显示默认开（可用 `talkdnd settings dice off` 关闭）".into());
        }
        if self.style_default {
            v.push(format!(
                "桌面风格：默认已写入（{}；`talkdnd settings style set <字段> <值> --reason <原因>` 修改）",
                Style::default().describe()
            ));
        }
        if self.automation_default {
            v.push(
                "自动化设置：章程默认已写入（结算/战斗流程 auto，NPC/玩家选择/反应/接近上限 assisted；`talkdnd settings automation` 查看与修改）"
                    .into(),
            );
        }
        if !self.companions.is_empty() {
            v.push(format!(
                "队友已统一到 Characters/：{}",
                self.companions.join("，")
            ));
        }
        if !self.controllers.is_empty() {
            v.push(format!(
                "已写入操控方 controller（player = 玩家角色，dm = DM 操控的同伴）：{}",
                self.controllers.join(", ")
            ));
        }
        if !self.books.is_empty() {
            v.push(format!(
                "书本路径已改到一书一文件夹的新位置：{}",
                self.books.join(", ")
            ));
        }
        if !self.spell_sheets.is_empty() {
            v.push(format!(
                "已为角色卡添加 spells 法术列表块：{}",
                self.spell_sheets.join("；")
            ));
        }
        if !self.spell_kept.is_empty() {
            v.push(format!(
                "已有 spells 块的角色卡只补了缺省字段（列表未动）：{}",
                self.spell_kept.join("，")
            ));
        }
        if !self.spell_dirty.is_empty() {
            v.push(format!(
                "手改过的角色卡未被重写（保持原样，法术列表之后用命令补）：{}",
                self.spell_dirty.join("，")
            ));
        }
        if !self.spell_legacy.is_empty() {
            v.push(format!(
                "无法映射到法术 id 的旧条目已进 legacy：{}",
                self.spell_legacy.join("；")
            ));
        }
        for w in &self.warnings {
            v.push(format!("注意：{w}"));
        }
        if !self.identity_bound.is_empty() {
            v.push(format!(
                "已绑定成长身份（严格 v1，旧历史 unknown）：{}",
                self.identity_bound.join("，")
            ));
        }
        if let Some(backup) = &self.identity_d_backup {
            v.push(format!(
                "10→11 走 D 协议，已验证整份备份（含 ACL/xattr 元数据）：{}",
                backup.display()
            ));
        }
        if !self.identity_pending.is_empty() && !self.already_current() {
            // The full digest list belongs to the dry-run review entry; an
            // applied run only points there, keeping `start`'s digest small.
            v.push(
                "成长身份未完成：另跑 `talkdnd migrate --dry-run` 只读核对前像摘要并逐张确认（存档保持 schema 10）"
                    .into(),
            );
        }
        if !self.identity_refused.is_empty() {
            v.push("以下情况拒绝自动绑定（存档保持 schema 10）：".into());
            for refused in &self.identity_refused {
                v.push(format!("  {refused}"));
            }
        }
        if let Some(log) = &self.log_text {
            v.push(format!("已写入会话日志：{log}"));
        }
        v
    }
}

/// The schema the legacy chain lands on. The 10→11 identity step then lifts a
/// confirmed, admitted save to [`CURRENT_SCHEMA`]; a refused or failed step
/// leaves the save here, never at 11 without complete bindings.
pub const CHAIN_SCHEMA: u32 = CURRENT_SCHEMA - 1;

/// Migrate `save` to [`CURRENT_SCHEMA`]. `dry_run` reports only and writes
/// nothing. Idempotent: a save already at the current schema is left untouched.
///
/// This entry never binds identities: without the DM's reviewed
/// confirmations a schema 9/10 save migrates to [`CHAIN_SCHEMA`] and the
/// report lists the pending preimage digests.
pub fn ensure(save: &Path, root: &Path, dry_run: bool) -> Result<Report> {
    ensure_with_bindings(save, root, dry_run, &[])
}

/// [`ensure`] plus the DM's reviewed preimage confirmations for the 10→11
/// identity step. Confirmed characters get a strict v1 first enrollment
/// published through the D protocol (admission gate, verified whole-save
/// backup with ext4 ACL/xattr metadata, intent, explicit recovery); a save
/// that is not confirmed, refused or not admitted stops at [`CHAIN_SCHEMA`].
pub fn ensure_with_bindings(
    save: &Path,
    root: &Path,
    dry_run: bool,
    confirms: &[crate::advancement_sidecar::BindingConfirm],
) -> Result<Report> {
    let from = detect(save)?;
    if from >= CURRENT_SCHEMA {
        return Ok(Report {
            from,
            to: from,
            dry_run,
            ..Default::default()
        });
    }
    // The identity plan runs on the stable schema-10 bytes: a schema-9 save
    // must finish the legacy chain first (it rewrites sheets and moves
    // companions), so digests the DM reviewed can never be invalidated by
    // this same run rewriting the reviewed files.
    let mut identity = if from == CHAIN_SCHEMA {
        Some(crate::advancement_sidecar::plan(save, from, confirms)?)
    } else {
        None
    };
    // Admission is read-only and gates the identity write before anything
    // else in this run touches the save.
    let admitted = identity
        .as_ref()
        .filter(|plan| plan.ready_for_schema_11())
        .map(|_| admission_verdict(save, root));
    if let (Some(plan), Some((false, reason))) = (&mut identity, admitted.as_ref()) {
        plan.refused.push(format!(
            "环境未通过 #344 准入（{reason}）；schema 10→11 的身份写入被拒绝"
        ));
    }
    let pending_lines = identity
        .as_ref()
        .map(|plan| {
            plan.pending
                .iter()
                .flat_map(|pending| pending.confirm_args())
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    // A confirmed, admitted plan targets 11; anything else stops at 10. A
    // non-dry-run that fails on the way to 11 returns an error, so the
    // report never claims a schema the save did not reach.
    let identity_target = identity
        .as_ref()
        .is_some_and(|plan| plan.ready_for_schema_11())
        && admitted.as_ref().is_some_and(|(admitted, _)| *admitted);
    let mut report = Report {
        from,
        to: if identity_target {
            CURRENT_SCHEMA
        } else {
            CHAIN_SCHEMA
        },
        dry_run,
        deviation_default: from < 4,
        settings_default: from < 5,
        style_default: from < 8,
        automation_default: from < 9,
        identity_pending: pending_lines,
        identity_refused: identity
            .as_ref()
            .map(|plan| plan.refused.clone())
            .unwrap_or_default(),
        identity_admitted: admitted.map(|(ok, _)| ok),
        ..Default::default()
    };
    if dry_run {
        if from < 2 {
            for sheet in check::sheets(save) {
                if !charsheet::path(save, &sheet.id).is_file() {
                    report.sheets.push(sheet.id);
                }
            }
        }
        if from < 6 {
            let plan = plan_companions(save);
            report.companions = plan.moves.iter().map(|m| m.describe()).collect();
            report.warnings = plan.warnings.clone();
        }
        if from < 7 {
            report.books = repoint_names(save, &crate::library::plan_repoint(root, save));
        }
        if from < 10 {
            let no_baseline = combat_sim::integrity::load(save)?.is_none();
            let dirty = integrity_dirty(save)?;
            let mut plan = plan_spells_10(save, root, &dirty)?;
            if no_baseline && !plan.dirty.is_empty() {
                plan.warnings.push(no_baseline_warning());
            }
            report.spell_sheets = plan.sheets.iter().map(|(id, _)| id.clone()).collect();
            report.spell_kept = plan.kept;
            report.spell_dirty = plan.dirty;
            report.spell_legacy = plan
                .legacy
                .iter()
                .map(|(id, name)| format!("{id}={name}"))
                .collect();
            report.warnings.extend(plan.warnings);
        }
        return Ok(report);
    }

    let slot = save
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "save".into());
    // The legacy chain only runs when it has work: a schema-10 save is never
    // rewritten just because its identity step is still pending. A follow-up
    // `migrate --dry-run` on the schema-10 bytes reports the pending identity
    // preimages; this report does not add noise for that next step.
    if from < CHAIN_SCHEMA {
        run_legacy_chain(save, root, from, &slot, &mut report)?;
    }

    // 10→11: the identity step lifts the save to CURRENT_SCHEMA only when the
    // plan is confirmed and admitted. On any failure the save stays at
    // CHAIN_SCHEMA with complete recovery materials; there is no partial 11.
    if let Some(plan) = identity.as_ref().filter(|plan| plan.ready_for_schema_11()) {
        let step = identity_step_11(save, root, plan, &slot)?;
        report.identity_bound = step.bound;
        report.identity_d_backup = Some(step.backup);
        report.to = CURRENT_SCHEMA;
        // The D protocol's `publish_logs` step already appended the operation
        // marker to `rolls.log` and the session logs as part of the committed
        // transaction. Do not append a second line with `save::append` here:
        // it runs after the commit and its failure would report an error for a
        // save whose data was already published. The human-readable summary
        // stays in `report`/`Report::lines`.
    }
    Ok(report)
}

/// The ordered steps 1→[`CHAIN_SCHEMA`]: whole-save backup, sheet moves and
/// rewrites, and the `save-meta.yaml` stamp. Called only when `from` is
/// below [`CHAIN_SCHEMA`]; every step guards itself with `from < N`, so the
/// function performs exactly the pending steps.
fn run_legacy_chain(
    save: &Path,
    root: &Path,
    from: u32,
    slot: &str,
    report: &mut Report,
) -> Result<()> {
    // Snapshot before any write: after the migration only files that were
    // clean before are recorded, so pre-existing hand edits stay flagged.
    let before = combat_sim::integrity::snapshot(save);
    // Files the DM already edited (or added/removed) are not rewritten by the
    // migration: a serde round-trip would drop unknown fields, comments and
    // formatting. They stay on disk exactly as they are and keep loading
    // because version 0 is accepted. Sheets stay untouched too (schema 10:
    // see `migrate_spells_10`) — a serde round-trip would drop their hand
    // edits just the same.
    let manifest = combat_sim::integrity::load(save)?;
    let mut dirty: BTreeSet<String> = match &manifest {
        Some(manifest) => combat_sim::integrity::changes_against(manifest, &before)
            .into_iter()
            .map(|change| change.path().to_string())
            .collect(),
        None => BTreeSet::new(),
    };
    if manifest.is_none() {
        // Fail closed for the sheet rewrite (schema 10): without a
        // baseline every sheet counts as hand-edited and keeps its bytes
        // (a serde round-trip would drop unknown fields and comments).
        dirty.extend(sheet_yaml_paths(save));
    }
    let backup = backup_save(save, root, slot, from)?;
    report.backup = Some(backup.clone());

    if from < 2 {
        report.sheets = migrate_sheets(save, root)?;
    }
    add_versions(save, &dirty)?;
    let moved = if from < 6 {
        let r = move_companions(save)?;
        report.companions = r.moves.iter().map(|m| m.describe()).collect();
        report.controllers = r.controllers;
        report.warnings = r.warnings;
        r.moves
    } else {
        Vec::new()
    };

    if from < 7 {
        let plan = crate::library::plan_repoint(root, save);
        report.books = repoint_names(save, &plan);
        apply_repoint(&plan)?;
    }

    if from < 10 {
        let mut plan = plan_spells_10(save, root, &dirty)?;
        if manifest.is_none() && !plan.dirty.is_empty() {
            plan.warnings.push(no_baseline_warning());
        }
        apply_spells_10(save, &plan)?;
        report.spell_sheets = plan.sheets.iter().map(|(id, _)| id.clone()).collect();
        report.spell_kept = plan.kept;
        report.spell_dirty = plan.dirty;
        report.spell_legacy = plan
            .legacy
            .iter()
            .map(|(id, name)| format!("{id}={name}"))
            .collect();
        report.warnings.extend(plan.warnings);
    }

    let mut meta = load(save)?.unwrap_or_default();
    meta.schema = CHAIN_SCHEMA;
    meta.tool = env!("CARGO_PKG_VERSION").to_string();
    if from < 4 {
        // Old saves never had the setting: they are plain adventure runs.
        meta.deviation = Deviation::default();
    }
    let date = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    if from < 2 {
        meta.migrations.push(Migration {
            from: 1,
            to: 2,
            date: date.clone(),
            backup: backup.clone(),
        });
    }
    if from < 3 {
        meta.migrations.push(Migration {
            from: from.max(2),
            to: 3,
            date: date.clone(),
            backup: backup.clone(),
        });
    }
    if from < 4 {
        meta.migrations.push(Migration {
            from: from.max(3),
            to: 4,
            date: date.clone(),
            backup: backup.clone(),
        });
    }
    if from < 5 {
        meta.migrations.push(Migration {
            from: from.max(4),
            to: 5,
            date: date.clone(),
            backup: backup.clone(),
        });
    }
    if from < 6 {
        meta.migrations.push(Migration {
            from: from.max(5),
            to: 6,
            date: date.clone(),
            backup: backup.clone(),
        });
    }
    if from < 7 {
        meta.migrations.push(Migration {
            from: from.max(6),
            to: 7,
            date: date.clone(),
            backup: backup.clone(),
        });
    }
    if from < 8 {
        meta.migrations.push(Migration {
            from: from.max(7),
            to: 8,
            date: date.clone(),
            backup: backup.clone(),
        });
    }
    if from < 9 {
        // Write every charter default explicitly; a partial block that was
        // already present keeps its values and gets the missing categories.
        meta.settings.automation.fill_defaults();
        meta.migrations.push(Migration {
            from: from.max(8),
            to: 9,
            date: date.clone(),
            backup: backup.clone(),
        });
    }
    if from < 10 {
        meta.migrations.push(Migration {
            from: from.max(9),
            to: 10,
            date: date.clone(),
            backup: backup.clone(),
        });
    }
    write_meta(save, &meta)?;

    let deviation_note = if from < 4 {
        "；剧本偏离度按 scope 0（不偏离）迁移"
    } else {
        ""
    };
    let settings_note = if from < 5 {
        "；骰子显示默认开"
    } else {
        ""
    };
    let style_note = if from < 8 {
        "；桌面风格默认 standard/distinct/2-4"
    } else {
        ""
    };
    let automation_note = if from < 9 {
        "；自动化设置默认（结算/战斗流程 auto，其余 assisted）"
    } else {
        ""
    };
    let companion_note = if report.companions.is_empty() {
        String::new()
    } else {
        format!("；队友移到 Characters/：{}", report.companions.join("，"))
    };
    let books_note = if report.books.is_empty() {
        String::new()
    } else {
        format!("；书本路径改到一书一文件夹：{}", report.books.join("，"))
    };
    let spells_note = if from < 10 {
        "；角色卡新增 spells 法术列表块"
    } else {
        ""
    };
    let text = format!(
        "[{}] 存档结构迁移 schema {from}→{CHAIN_SCHEMA}（备份：{backup}）{deviation_note}{settings_note}{style_note}{automation_note}{companion_note}{books_note}{spells_note}",
        chrono::Local::now().format("%H:%M")
    );
    if let Some(log) = save::latest_log(save) {
        save::append(&log, &format!("- {text}"))?;
        report.log_text = Some(text);
    }

    combat_sim::integrity::after_write(save, &before)?;
    carry_dirty_flags(save, &moved, &dirty)?;
    Ok(())
}

/// One #344 admission observation for the identity step: (admitted, reason).
/// The backup parent is inspected where it will actually be created; the
/// approved roots are the play folder's `Saves/` tree. Read-only. Shared
/// with the advancement submit/recovery entries, which refuse to write on
/// the same unadmitted environments (ADV-P1-10); the migration's own
/// behaviour is unchanged.
pub(crate) fn admission_verdict(save: &Path, root: &Path) -> (bool, String) {
    let saves_root = root.join("Saves");
    let backups_root = saves_root.join(BACKUP_DIR);
    let inspected = if backups_root.is_dir() {
        &backups_root
    } else {
        &saves_root
    };
    let roots = crate::advancement_admission::ApprovedRoots {
        saves: &saves_root,
        // The backups live under `Saves/_backups`, so `Saves/` is the trusted
        // ancestor when that directory has not been created yet.
        backups: &saves_root,
        synchronized: &[],
    };
    match crate::advancement_admission::inspect(save, inspected, &roots) {
        crate::advancement_admission::Admission::Admitted => {
            (true, "本地 Linux ext4 已准入".into())
        }
        verdict => (false, format!("{verdict:?}")),
    }
}

// Domain submodules. Public items are re-exported so every path that existed on
// the single-file module (`crate::migrate::Settings`, `...::Level`, ...) keeps
// working; `#[cfg(test)] mod tests` below stays a child of this module.
mod automation;
mod backup;
mod companions;
mod identity;
mod library;
mod settings;
mod sheets;
mod spells;

pub use automation::*;
pub use library::*;
pub use settings::*;

use backup::backup_save;
use companions::{carry_dirty_flags, move_companions, plan_companions};
use identity::identity_step_11;
use library::{apply_repoint, repoint_names};
use sheets::{add_versions, migrate_sheets};
use spells::{
    apply_spells_10, integrity_dirty, no_baseline_warning, plan_spells_10, sheet_yaml_paths,
};

#[cfg(test)]
use companions::{carry_dirty_flags_guarded, Move};

#[cfg(test)]
mod tests;
