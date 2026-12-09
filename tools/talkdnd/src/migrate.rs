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

/// How tightly a save remains bound to a published adventure's spine.
///
/// - `Anchored` (default): follows the published module within `scope`/`ratio`.
/// - `Branching`: records player-driven rewritten premises while still keeping
///   per-chapter original budgets.
/// - `Detached`: transitions into a situation sandbox (`sandbox.yaml` +
///   `clocks.yaml`), lifting per-chapter ratio ceilings while still logging
///   original elements.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DeviationMode {
    #[default]
    Anchored,
    Branching,
    Detached,
}

impl DeviationMode {
    pub fn id(self) -> &'static str {
        match self {
            DeviationMode::Anchored => "anchored",
            DeviationMode::Branching => "branching",
            DeviationMode::Detached => "detached",
        }
    }

    pub fn zh(self) -> &'static str {
        match self {
            DeviationMode::Anchored => "锚定主线（anchored）",
            DeviationMode::Branching => "分支演进（branching）",
            DeviationMode::Detached => "脱离剧本（detached）",
        }
    }

    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "anchored" | "锚定" => Ok(DeviationMode::Anchored),
            "branching" | "分支" => Ok(DeviationMode::Branching),
            "detached" | "脱离" => Ok(DeviationMode::Detached),
            _ => bail!("未知偏离模式 `{s}`；可用：anchored, branching, detached"),
        }
    }
}

/// How far this save may deviate from the published adventure.
///
/// `scope` (0/1/2) and `ratio` (5–25%) are set when the save is created and
/// stored in `save-meta.yaml`. Deviation v2 adds an optional `mode`
/// (`anchored` / `branching` / `detached`, defaulting to `anchored`) and
/// `rewritten_premises` so campaigns that diverge organically from a published
/// module can record rewritten premises or transition into a situation sandbox.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Deviation {
    #[serde(default)]
    pub scope: u32,
    #[serde(default)]
    pub ratio: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<DeviationMode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rewritten_premises: Vec<String>,
}

impl Deviation {
    pub const MIN_RATIO: u32 = 5;
    pub const MAX_RATIO: u32 = 25;

    /// Validate a player's choice from `talkdnd new`.
    pub fn new(scope: Option<u32>, ratio: Option<u32>) -> Result<Self> {
        let scope = scope.unwrap_or(0);
        if scope > 2 {
            bail!("剧本偏离度 scope 只能是 0、1、2（收到 {scope}）；scope 3 及以上暂未开放");
        }
        let ratio = match (scope, ratio) {
            (0, Some(_)) => bail!("scope 0 表示不偏离剧本，不能设置 --ratio"),
            (0, None) => None,
            (_, None) => bail!(
                "scope {scope} 需要 --ratio（{} 到 {} 的整数百分比）",
                Self::MIN_RATIO,
                Self::MAX_RATIO
            ),
            (_, Some(r)) => {
                if !(Self::MIN_RATIO..=Self::MAX_RATIO).contains(&r) {
                    bail!(
                        "ratio 必须是 {} 到 {} 的整数百分比（收到 {r}）",
                        Self::MIN_RATIO,
                        Self::MAX_RATIO
                    );
                }
                Some(r)
            }
        };
        Ok(Self {
            scope,
            ratio,
            mode: None,
            rewritten_premises: Vec::new(),
        })
    }

    pub fn effective_mode(&self) -> DeviationMode {
        self.mode.unwrap_or_default()
    }

    /// Validate a deviation read back from disk (also used by `talkdnd
    /// check`, so a hand-edited value is reported instead of silently used).
    pub fn check(&self) -> Result<()> {
        Self::new(Some(self.scope), self.ratio).map(|_| ())
    }

    pub fn scope_name(&self) -> &'static str {
        match self.scope {
            0 => "scope 0（不偏离：只补必要空白）",
            1 => "scope 1（次要原创：遭遇/NPC/物品/地点）",
            _ => "scope 2（完整支线）",
        }
    }

    pub fn describe(&self) -> String {
        let base = match self.ratio {
            Some(r) => format!("{}，比例上限 {r}%", self.scope_name()),
            None => self.scope_name().to_string(),
        };
        match self.effective_mode() {
            DeviationMode::Anchored => base,
            mode => format!("{base}；模式：{}", mode.zh()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Migration {
    pub from: u32,
    pub to: u32,
    pub date: String,
    /// Path relative to the play folder, e.g. `Saves/_backups/<name>`.
    #[serde(default)]
    pub backup: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SaveMeta {
    pub schema: u32,
    #[serde(default)]
    pub tool: String,
    /// Locked when the save is created; see [`Deviation`].
    #[serde(default)]
    pub deviation: Deviation,
    /// Changeable table settings (schema 5+; older saves default to dice on).
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub migrations: Vec<Migration>,
}

pub fn path(save: &Path) -> PathBuf {
    save.join(FILE)
}

/// Load `save-meta.yaml`; a schema from a newer talkdnd is an error.
pub fn load(save: &Path) -> Result<Option<SaveMeta>> {
    let p = path(save);
    if !p.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
    let meta: SaveMeta =
        serde_norway::from_str(&text).with_context(|| format!("invalid {}", p.display()))?;
    if meta.schema > CURRENT_SCHEMA {
        bail!(
            "{}: 存档 schema {} 比这个 talkdnd 支持的版本（{}）新；请更新 talkdnd 后再打开（update talkdnd）",
            p.display(),
            meta.schema,
            CURRENT_SCHEMA
        );
    }
    meta.settings
        .automation
        .check()
        .with_context(|| format!("invalid {}", p.display()))?;
    meta.settings
        .hardness
        .check()
        .with_context(|| format!("invalid {}", p.display()))?;
    meta.settings
        .tone
        .check()
        .with_context(|| format!("invalid {}", p.display()))?;
    Ok(Some(meta))
}

/// Current schema of a save. Missing metadata: 1 when a Markdown sheet still
/// has no structured file, else 2 (the pre-`save-meta.yaml` layout).
pub fn detect(save: &Path) -> Result<u32> {
    if let Some(meta) = load(save)? {
        return Ok(meta.schema.max(1));
    }
    for sheet in check::sheets(save) {
        if !charsheet::path(save, &sheet.id).is_file() {
            return Ok(1);
        }
    }
    Ok(2)
}

/// Write the save schema for a brand-new save (see [`init_with_deviation`]).
pub fn init(save: &Path) -> Result<()> {
    init_with_deviation(save, &Deviation::default())
}

/// Write the save schema for a brand-new save and the deviation chosen at
/// creation. A new save starts at [`CHAIN_SCHEMA`]: schema 11 means every
/// party character carries a reviewed identity binding, and the only entry
/// that binds is the DM-confirmed migration, so a fresh save must not claim
/// 11 before it has anything to bind.
pub fn init_with_deviation(save: &Path, deviation: &Deviation) -> Result<()> {
    if path(save).is_file() {
        return Ok(());
    }
    deviation.check()?;
    let meta = SaveMeta {
        schema: CHAIN_SCHEMA,
        tool: env!("CARGO_PKG_VERSION").to_string(),
        deviation: deviation.clone(),
        settings: Settings::default(),
        migrations: Vec::new(),
    };
    write_meta(save, &meta)
}

/// The exact `save-meta.yaml` bytes for `meta`, shared by every writer so the
/// file layout never forks.
pub(crate) fn meta_bytes(meta: &SaveMeta) -> Result<Vec<u8>> {
    // Fail closed on any programmatic write too, not only on serde load.
    meta.settings.automation.check()?;
    meta.settings.hardness.check()?;
    meta.settings.tone.check()?;
    let text = format!(
        "# TalkDND save schema metadata (written by talkdnd; do not edit).\n# Backups from migrations live in Saves/_backups/.\n{}",
        serde_norway::to_string(meta)?
    );
    Ok(text.into_bytes())
}

/// Write `save-meta.yaml`. On a protocol-enabled save the caller must already
/// hold SAVE; this helper fails closed before rewriting the file. Saves
/// without the protocol (including `talkdnd new` / [`init`] /
/// [`init_with_deviation`]) keep writing as before.
pub(crate) fn write_meta(save: &Path, meta: &SaveMeta) -> Result<()> {
    if ::advancement_lock::has_protocol(save) && !::advancement_lock::is_save_lock_held(save) {
        bail!(
            "协议违规：在取得 SAVE 锁之前写入 save-meta.yaml；总序必须是先持有 SAVE 再写 schema 元数据。未写入任何目标文件"
        );
    }
    atomic_write(path(save), &meta_bytes(meta)?)
}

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
mod tests {
    use super::*;

    const SHEET: &str = "# Hero\n\n- **等级**：战士 2\n\n```combat yaml\nid: hero\nname: Hero\nkind: pc\nside: party\nlevel: 2\nac: 16\nhp: 20\nspeed: {walk: 30}\nprof: 2\nabilities: {str: 16, dex: 10, con: 14, int: 10, wis: 10, cha: 12}\nnotes: \"fighter 2\"\n```\n";

    fn root(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("talkdnd-migrate-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Saves")).unwrap();
        dir
    }

    fn save_with_sheet(root: &Path) -> PathBuf {
        let save = root.join("Saves/2030-01-01-01");
        for dir in ["Characters", "NPCs", "Sessions", "combat"] {
            fs::create_dir_all(save.join(dir)).unwrap();
        }
        fs::write(
            save.join("combat/campaign.yaml"),
            "name: X\nruleset: \"2024\"\nparty: []\n",
        )
        .unwrap();
        fs::write(save.join("Characters/hero.md"), SHEET).unwrap();
        fs::write(save.join("Sessions/2030-01-01-session-00.md"), "# log\n").unwrap();
        fs::write(save.join("progress.yaml"), "xp: {hero: 0}\n").unwrap();
        save
    }

    fn meta(save: &Path) -> SaveMeta {
        load(save).unwrap().expect("save-meta.yaml")
    }

    #[test]
    fn migrates_a_v1_save_and_is_idempotent() {
        let root = root("v1");
        let save = save_with_sheet(&root);
        let report = ensure(&save, &root, false).unwrap();
        assert_eq!((report.from, report.to), (1, CHAIN_SCHEMA));
        assert!(report.deviation_default);
        assert_eq!(report.sheets, vec!["hero".to_string()]);
        assert!(charsheet::path(&save, "hero").is_file());
        assert_eq!(meta(&save).schema, CHAIN_SCHEMA);
        assert_eq!(meta(&save).deviation.scope, 0);
        assert_eq!(meta(&save).deviation.ratio, None);
        assert!(meta(&save)
            .migrations
            .iter()
            .any(|m| m.from == 1 && m.to == 2));
        assert!(meta(&save)
            .migrations
            .iter()
            .any(|m| m.from == 3 && m.to == 4));
        assert!(meta(&save)
            .migrations
            .iter()
            .any(|m| m.from == 4 && m.to == 5));

        let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(backups.len(), 1);
        assert!(backups[0].join("Characters/hero.md").is_file());
        assert!(backups[0].join("progress.yaml").is_file());
        assert!(!backups[0].join("_backups").exists());

        let log = fs::read_to_string(save.join("Sessions/2030-01-01-session-00.md")).unwrap();
        assert!(
            log.contains(&format!("存档结构迁移 schema 1→{CHAIN_SCHEMA}")),
            "{log}"
        );
        assert!(log.contains("Saves/_backups/"), "{log}");
        assert!(combat_sim::integrity::changes(&save).unwrap().is_empty());

        // A second start does nothing.
        let log_lines = log.lines().count();
        let again = ensure(&save, &root, false).unwrap();
        assert!(again.already_current());
        assert!(again.backup.is_none());
        let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(backups.len(), 1);
        let log = fs::read_to_string(save.join("Sessions/2030-01-01-session-00.md")).unwrap();
        assert_eq!(log.lines().count(), log_lines);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn dry_run_writes_nothing() {
        let root = root("dry");
        let save = save_with_sheet(&root);
        let report = ensure(&save, &root, true).unwrap();
        assert_eq!((report.from, report.to), (1, CHAIN_SCHEMA));
        assert!(report.dry_run && report.sheets == vec!["hero".to_string()]);
        assert!(!path(&save).is_file());
        assert!(!charsheet::path(&save, "hero").is_file());
        assert!(!root.join("Saves").join(BACKUP_DIR).exists());
        let log = fs::read_to_string(save.join("Sessions/2030-01-01-session-00.md")).unwrap();
        assert!(!log.contains("迁移"), "{log}");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_pre_edited_file_stays_flagged_after_migration() {
        let root = root("edited");
        let save = root.join("Saves/2030-02-02-01");
        fs::create_dir_all(save.join("Sessions")).unwrap();
        fs::create_dir_all(save.join("combat")).unwrap();
        fs::write(save.join("Sessions/2030-02-02-session-00.md"), "# log\n").unwrap();
        fs::write(
            save.join("progress.yaml"),
            "xp: {hero: 0}\npurses:\n  hero: {cp: 500}\n",
        )
        .unwrap();
        combat_sim::integrity::ensure(&save).unwrap();
        let edited = fs::read_to_string(save.join("progress.yaml"))
            .unwrap()
            .replace("cp: 500", "cp: 900000");
        fs::write(save.join("progress.yaml"), edited).unwrap();

        let report = ensure(&save, &root, false).unwrap();
        assert_eq!((report.from, report.to), (2, CHAIN_SCHEMA));
        assert!(meta(&save).schema == CHAIN_SCHEMA);
        let changes = combat_sim::integrity::changes(&save).unwrap();
        assert!(
            changes
                .iter()
                .any(|c| c.path() == "progress.yaml" && c.describe().contains("changed")),
            "{changes:?}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migration_skips_dirty_ledgers_and_versions_clean_ones() {
        let root = root("dirty-ledger");

        // Clean ledger: the migration rewrites it through the store.
        let clean = root.join("Saves/2030-03-03-01");
        fs::create_dir_all(clean.join("Sessions")).unwrap();
        fs::write(clean.join("Sessions/log.md"), "# log\n").unwrap();
        fs::write(clean.join("progress.yaml"), "xp: {hero: 0}\n").unwrap();
        combat_sim::integrity::ensure(&clean).unwrap();
        ensure(&clean, &root, false).unwrap();
        let text = fs::read_to_string(clean.join("progress.yaml")).unwrap();
        assert!(text.contains("version: 1"), "{text}");

        // Hand-edited ledger: byte-identical, still flagged, version 0 is fine.
        let dirty = root.join("Saves/2030-03-03-02");
        fs::create_dir_all(dirty.join("Sessions")).unwrap();
        fs::write(dirty.join("Sessions/log.md"), "# log\n").unwrap();
        fs::write(dirty.join("progress.yaml"), "xp: {hero: 0}\n").unwrap();
        combat_sim::integrity::ensure(&dirty).unwrap();
        let edited = "# DM comment: keep this line\nxp: {hero: 0}\nhouse-rule: keep me\n";
        fs::write(dirty.join("progress.yaml"), edited).unwrap();
        ensure(&dirty, &root, false).unwrap();
        assert_eq!(
            fs::read_to_string(dirty.join("progress.yaml")).unwrap(),
            edited
        );
        let changes = combat_sim::integrity::changes(&dirty).unwrap();
        assert!(
            changes
                .iter()
                .any(|c| c.path() == "progress.yaml" && c.describe().contains("changed")),
            "{changes:?}"
        );
        // The hand-edited ledger still parses with the old (0) version.
        crate::progress::Progress::load(&dirty).unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn deviation_validation() {
        assert_eq!(Deviation::new(Some(0), None).unwrap().ratio, None);
        assert_eq!(Deviation::new(Some(1), Some(5)).unwrap().ratio, Some(5));
        assert_eq!(Deviation::new(Some(2), Some(25)).unwrap().scope, 2);
        assert_eq!(Deviation::new(None, None).unwrap().scope, 0);

        let e = Deviation::new(Some(3), Some(10)).unwrap_err().to_string();
        assert!(e.contains("3") && e.contains("未开放"), "{e}");
        let e = Deviation::new(Some(0), Some(10)).unwrap_err().to_string();
        assert!(e.contains("scope 0") && e.contains("--ratio"), "{e}");
        for ratio in [4, 26, 0, 100] {
            let e = Deviation::new(Some(1), Some(ratio))
                .unwrap_err()
                .to_string();
            assert!(e.contains("5") && e.contains("25"), "{ratio}: {e}");
        }
        assert!(Deviation::new(Some(1), None)
            .unwrap_err()
            .to_string()
            .contains("--ratio"));
        assert!(Deviation::new(Some(2), Some(15)).unwrap().check().is_ok());
        assert!(Deviation {
            scope: 3,
            ratio: Some(10),
            mode: None,
            rewritten_premises: Vec::new(),
        }
        .check()
        .is_err());
        let mut branched = Deviation::new(Some(2), Some(15)).unwrap();
        assert_eq!(branched.effective_mode(), DeviationMode::Anchored);
        branched.mode = Some(DeviationMode::Branching);
        assert!(branched.describe().contains("branching"));
        branched.mode = Some(DeviationMode::Detached);
        assert!(branched.describe().contains("detached"));
    }

    #[test]
    fn migrates_a_v3_save_to_scope_zero_and_logs_it() {
        let root = root("v3");
        let save = root.join("Saves/2030-04-05-01");
        fs::create_dir_all(save.join("Sessions")).unwrap();
        fs::create_dir_all(save.join("combat")).unwrap();
        fs::write(save.join("Sessions/2030-04-05-session-00.md"), "# log\n").unwrap();
        fs::write(
            save.join("save-meta.yaml"),
            "schema: 3\ntool: 0.6.1\nmigrations: []\n",
        )
        .unwrap();
        let report = ensure(&save, &root, false).unwrap();
        assert_eq!((report.from, report.to), (3, CHAIN_SCHEMA));
        assert!(report.deviation_default);
        assert!(report
            .lines()
            .iter()
            .any(|l| l.contains("scope 0") && l.contains("偏离度")));
        let m = meta(&save);
        assert_eq!(m.schema, CHAIN_SCHEMA);
        assert_eq!(m.deviation.scope, 0);
        assert_eq!(m.deviation.ratio, None);
        assert!(m.migrations.iter().any(|x| x.from == 3 && x.to == 4));
        assert!(m.migrations.iter().any(|x| x.from == 4 && x.to == 5));
        let log = fs::read_to_string(save.join("Sessions/2030-04-05-session-00.md")).unwrap();
        assert!(log.contains(&format!("schema 3→{CHAIN_SCHEMA}")), "{log}");
        assert!(log.contains("scope 0"), "{log}");
        let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(backups.len(), 1);
        assert!(backups[0].join("save-meta.yaml").is_file());
        assert!(combat_sim::integrity::changes(&save).unwrap().is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn original_ledger_is_bumped_to_version_two_additively() {
        let root = root("origv2");
        let save = root.join("Saves/2030-04-07-01");
        fs::create_dir_all(save.join("Sessions")).unwrap();
        fs::create_dir_all(save.join("combat")).unwrap();
        fs::write(save.join("Sessions/s1.md"), "# log\n").unwrap();
        fs::write(
            save.join("save-meta.yaml"),
            "schema: 4\ntool: 0.7.0\ndeviation: {scope: 0, ratio: null}\nmigrations: []\n",
        )
        .unwrap();
        fs::write(
            save.join("original.yaml"),
            "version: 1\nentries:\n  - {id: O-001, type: npc, name: Guide, rarity: common, chapter: 未分章}\n",
        )
        .unwrap();
        ensure(&save, &root, false).unwrap();
        let text = fs::read_to_string(save.join("original.yaml")).unwrap();
        assert!(text.contains("version: 2"), "{text}");
        let ledger = crate::original::load(&save).unwrap();
        assert_eq!(ledger.entries.len(), 1);
        assert_eq!(ledger.entries[0].name, "Guide");
        assert!(ledger.entries[0].hidden.is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrates_a_v4_save_and_turns_dice_display_on() {
        let root = root("v4");
        let save = root.join("Saves/2030-04-06-01");
        fs::create_dir_all(save.join("Sessions")).unwrap();
        fs::create_dir_all(save.join("combat")).unwrap();
        fs::write(save.join("Sessions/2030-04-06-session-00.md"), "# log\n").unwrap();
        fs::write(
            save.join("save-meta.yaml"),
            "schema: 4\ntool: 0.7.0\ndeviation: {scope: 2, ratio: 15}\nmigrations: []\n",
        )
        .unwrap();
        let report = ensure(&save, &root, false).unwrap();
        assert_eq!((report.from, report.to), (4, CHAIN_SCHEMA));
        assert!(!report.deviation_default);
        assert!(report.settings_default);
        assert!(report.style_default);
        let m = meta(&save);
        assert_eq!(m.schema, CHAIN_SCHEMA);
        assert_eq!(m.deviation.scope, 2);
        assert_eq!(m.deviation.ratio, Some(15));
        assert!(m.settings.dice_display);
        assert_eq!(m.settings.style, Style::default());
        assert!(m.migrations.iter().any(|x| x.from == 4 && x.to == 5));
        assert!(m.migrations.iter().any(|x| x.from == 5 && x.to == 6));
        assert!(m.migrations.iter().any(|x| x.from == 6 && x.to == 7));
        assert!(m.migrations.iter().any(|x| x.from == 7 && x.to == 8));
        assert!(m.migrations.iter().any(|x| x.from == 8 && x.to == 9));
        assert!(m.migrations.iter().any(|x| x.from == 9 && x.to == 10));
        assert_eq!(m.migrations.len(), 6);
        assert_eq!(m.settings.automation, Automation::default());
        let log = fs::read_to_string(save.join("Sessions/2030-04-06-session-00.md")).unwrap();
        assert!(
            log.contains(&format!("schema 4→{CHAIN_SCHEMA}")) && log.contains("骰子显示默认开"),
            "{log}"
        );
        let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(backups.len(), 1);
        assert!(combat_sim::integrity::changes(&save).unwrap().is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_newer_schema_is_refused() {
        let root = root("newer");
        let save = save_with_sheet(&root);
        fs::write(path(&save), "schema: 99\ntool: future\n").unwrap();
        let err = ensure(&save, &root, false).unwrap_err().to_string();
        assert!(err.contains("99") && err.contains("talkdnd"), "{err}");
        assert!(!root.join("Saves").join(BACKUP_DIR).exists());
        let _ = fs::remove_dir_all(&root);
    }

    fn v5_save(root: &Path, slot: &str) -> PathBuf {
        let save = root.join("Saves").join(slot);
        for d in ["Characters", "NPCs", "Sessions", "combat", "sheets"] {
            fs::create_dir_all(save.join(d)).unwrap();
        }
        fs::write(save.join("Sessions/2030-05-01-session-00.md"), "# log\n").unwrap();
        fs::write(
            save.join("save-meta.yaml"),
            "schema: 5\ntool: 0.8.0\ndeviation: {scope: 0, ratio: null}\nsettings: {dice_display: true}\nmigrations: []\n",
        )
        .unwrap();
        fs::write(
            save.join("combat/campaign.yaml"),
            "characters: [../Characters, ../NPCs]\nparty: [hero, kel, mo]\n",
        )
        .unwrap();
        fs::write(save.join("Characters/Hero.md"), SHEET).unwrap();
        fs::write(
            save.join("sheets/hero.yaml"),
            "# TalkDND character data\nversion: 1\nid: hero\nname: Hero\nfile: Characters/Hero.md\nruleset: '2024'\ncombat:\n  id: hero\n  kind: pc\n  side: party\n",
        )
        .unwrap();
        let kel_md = format!(
            "# Kel——NPC 队友\n\nvoice notes\n\n{}\n\n## 角色选项\n\n- **背景**：—\n\n{}\n\n```combat yaml\nid: kel\nname: Kel\nkind: pc\nside: party\nhp: 9\nac: 13\n```\n",
            charsheet::BEGIN,
            charsheet::END
        );
        fs::write(save.join("NPCs/Kel-Stone.md"), &kel_md).unwrap();
        fs::write(
            save.join("sheets/kel.yaml"),
            "# TalkDND character data\nversion: 1\nid: kel\nname: Kel\nfile: NPCs/Kel-Stone.md\nruleset: '2024'\ninfo:\n  class: cleric\ncombat:\n  id: kel\n  kind: pc\n  side: party\n",
        )
        .unwrap();
        // A companion without structured data yet (party list + party side).
        fs::write(
            save.join("NPCs/mo.md"),
            "# Mo\n\n```combat yaml\nid: mo\nname: Mo\nkind: npc\nside: party\nhp: 8\nac: 12\n```\n",
        )
        .unwrap();
        // Story NPCs stay.
        fs::write(save.join("NPCs/Barkeep.md"), "# Barkeep\n\nGruff.\n").unwrap();
        fs::write(
            save.join("NPCs/guard.md"),
            "# Guard\n\n```combat yaml\nid: guard\nname: Guard\nkind: npc\nside: enemy\nhp: 11\nac: 16\n```\n",
        )
        .unwrap();
        fs::write(
            save.join("NPCs/_party.md"),
            "# 小队\n\n| Hero | `../Characters/Hero.md` |\n| Kel | `Kel-Stone.md` |\n",
        )
        .unwrap();
        combat_sim::integrity::ensure(&save).unwrap();
        save
    }

    #[test]
    fn v5_companions_move_to_characters_and_story_npcs_stay() {
        let root = root("v5");
        let save = v5_save(&root, "2030-05-01-01");
        let kel_before = fs::read_to_string(save.join("NPCs/Kel-Stone.md")).unwrap();

        let dry = ensure(&save, &root, true).unwrap();
        assert_eq!((dry.from, dry.to), (5, CHAIN_SCHEMA));
        assert_eq!(dry.companions.len(), 3, "{:?}", dry.companions);
        assert!(save.join("NPCs/Kel-Stone.md").is_file());
        assert!(!root.join("Saves").join(BACKUP_DIR).exists());

        let report = ensure(&save, &root, false).unwrap();
        assert_eq!((report.from, report.to), (5, CHAIN_SCHEMA));
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        for f in ["Kel-Stone.md", "mo.md", "_party.md"] {
            assert!(save.join("Characters").join(f).is_file(), "{f}");
            assert!(!save.join("NPCs").join(f).exists(), "{f}");
        }
        assert!(save.join("NPCs/Barkeep.md").is_file());
        assert!(save.join("NPCs/guard.md").is_file());
        // Content kept; only the controller line was added to the generated part.
        let kel = fs::read_to_string(save.join("Characters/Kel-Stone.md")).unwrap();
        assert_eq!(
            kel.replace(&charsheet::controller_line(charsheet::DM), ""),
            kel_before
        );
        assert!(kel.contains("- **操控**：DM 操控的同伴"));
        let sheet = fs::read_to_string(save.join("sheets/kel.yaml")).unwrap();
        // Schema 10 stores the sheet through the canonical writer.
        assert!(sheet.starts_with("# TalkDND character data"), "{sheet}");
        assert!(sheet.contains("spells:"), "{sheet}");
        assert!(
            sheet.contains("file: Characters/Kel-Stone.md\ncontroller: dm\n"),
            "{sheet}"
        );
        let hero = fs::read_to_string(save.join("sheets/hero.yaml")).unwrap();
        assert!(
            hero.contains("file: Characters/Hero.md\ncontroller: player\n"),
            "{hero}"
        );
        let overview = fs::read_to_string(save.join("Characters/_party.md")).unwrap();
        assert!(overview.contains("`Hero.md`") && overview.contains("`Kel-Stone.md`"));
        // The structured file still loads and resolves.
        let cf: charsheet::CharFile = serde_norway::from_str(&sheet).unwrap();
        assert_eq!(cf.controller(), charsheet::DM);
        assert_eq!(meta(&save).schema, CHAIN_SCHEMA);
        assert!(meta(&save)
            .migrations
            .iter()
            .any(|m| m.from == 5 && m.to == 6));
        assert!(combat_sim::integrity::changes(&save).unwrap().is_empty());
        let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(backups.len(), 1);
        assert!(backups[0].join("NPCs/Kel-Stone.md").is_file());
        let log = fs::read_to_string(save.join("Sessions/2030-05-01-session-00.md")).unwrap();
        assert!(
            log.contains(&format!("schema 5→{CHAIN_SCHEMA}"))
                && log.contains("Characters/Kel-Stone.md"),
            "{log}"
        );

        // Idempotent: a second run changes nothing.
        let snap = combat_sim::integrity::snapshot(&save);
        let again = ensure(&save, &root, false).unwrap();
        assert!(again.already_current());
        assert_eq!(snap, combat_sim::integrity::snapshot(&save));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn v5_name_collision_keeps_both_and_hand_edits_stay_flagged() {
        let root = root("v5collide");
        let save = v5_save(&root, "2030-05-02-01");
        // A hand edit to the companion sheet before the migration.
        let p = save.join("NPCs/Kel-Stone.md");
        let edited = fs::read_to_string(&p).unwrap().replace("hp: 9", "hp: 99");
        fs::write(&p, edited).unwrap();
        // Something already sits at the target path.
        fs::write(save.join("Characters/Kel-Stone.md"), "# other Kel\n").unwrap();
        fs::write(save.join("Characters/_party.md"), "# old overview\n").unwrap();

        let report = ensure(&save, &root, false).unwrap();
        assert_eq!(report.warnings.len(), 2, "{:?}", report.warnings);
        assert_eq!(
            fs::read_to_string(save.join("Characters/Kel-Stone.md")).unwrap(),
            "# other Kel\n"
        );
        assert!(
            fs::read_to_string(save.join("Characters/Kel-Stone-companion.md"))
                .unwrap()
                .contains("hp: 99")
        );
        assert!(save.join("Characters/_party-companion.md").is_file());
        assert!(fs::read_to_string(save.join("sheets/kel.yaml"))
            .unwrap()
            .contains("file: Characters/Kel-Stone-companion.md"));
        let changes = combat_sim::integrity::changes(&save).unwrap();
        assert!(
            changes
                .iter()
                .any(|c| c.path() == "Characters/Kel-Stone-companion.md"),
            "{changes:?}"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn v6_book_paths_follow_the_library_and_later_moves() {
        let root = root("v6books");
        let save = root.join("Saves/slot");
        fs::create_dir_all(save.join("Sessions")).unwrap();
        fs::create_dir_all(save.join("combat")).unwrap();
        fs::write(save.join("Sessions/2030-05-01-session-00.md"), "# log\n").unwrap();
        fs::write(
            save.join("save-meta.yaml"),
            "schema: 6\ntool: 0.9.0\ndeviation: {scope: 0, ratio: null}\nsettings: {dice_display: true}\nmigrations: []\n",
        )
        .unwrap();
        fs::write(
            save.join("combat/campaign.yaml"),
            "adventures: [../../../Adventures/keys-from-the-golden-vault/combat]\n",
        )
        .unwrap();
        fs::write(
            save.join("dm-plan.md"),
            "See `Adventures/keys-from-the-golden-vault/.md/Keys from the Golden Vault/index.md`.\n",
        )
        .unwrap();
        let dry = ensure(&save, &root, true).unwrap();
        assert_eq!((dry.from, dry.to), (6, CHAIN_SCHEMA));
        assert_eq!(dry.books, vec!["dm-plan.md".to_string()]);
        let report = ensure(&save, &root, false).unwrap();
        assert_eq!(report.books, vec!["dm-plan.md".to_string()]);
        assert!(report.backup.is_some());
        assert!(report.style_default);
        let plan = fs::read_to_string(save.join("dm-plan.md")).unwrap();
        assert!(
            plan.contains("Adventures/keys-from-the-golden-vault/index/index.md"),
            "{plan}"
        );
        // campaign.yaml already pointed at the right folder: untouched.
        assert!(fs::read_to_string(save.join("combat/campaign.yaml"))
            .unwrap()
            .contains("Adventures/keys-from-the-golden-vault/combat"));
        assert_eq!(meta(&save).schema, CHAIN_SCHEMA);
        assert!(meta(&save)
            .migrations
            .iter()
            .any(|m| m.from == 6 && m.to == 7));
        // Nothing moved since: repoint is a no-op.
        assert!(repoint_books(&save, &root, false).unwrap().is_empty());
        // A later tidy renames the folder: the save follows on the next start.
        fs::create_dir_all(root.join(".talkdnd")).unwrap();
        fs::write(
            root.join(crate::library::MOVES_FILE),
            "moves:\n- from: Adventures/keys-from-the-golden-vault/\n  to: Adventures/golden-vault/\n",
        )
        .unwrap();
        assert_eq!(crate::library::load_moves(&root).len(), 1);
        let lines = repoint_books(&save, &root, true).unwrap();
        assert!(lines[0].contains("combat/campaign.yaml"), "{lines:?}");
        let lines = repoint_books(&save, &root, false).unwrap();
        assert!(lines.iter().any(|l| l.contains("备份")), "{lines:?}");
        assert!(fs::read_to_string(save.join("combat/campaign.yaml"))
            .unwrap()
            .contains("Adventures/golden-vault/combat"));
        assert!(repoint_books(&save, &root, false).unwrap().is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    fn v7_save(root: &Path, slot: &str) -> PathBuf {
        let save = root.join("Saves").join(slot);
        fs::create_dir_all(save.join("Sessions")).unwrap();
        fs::write(save.join("Sessions/2030-06-01-session-00.md"), "# log\n").unwrap();
        fs::write(
            save.join("save-meta.yaml"),
            "schema: 7\ntool: 0.11.0\ndeviation: {scope: 0, ratio: null}\nsettings: {dice_display: false}\nmigrations: []\n",
        )
        .unwrap();
        save
    }

    #[test]
    fn migrates_a_v7_save_with_default_style_backup_and_log() {
        let root = root("v7");
        let save = v7_save(&root, "2030-06-01-01");

        let dry = ensure(&save, &root, true).unwrap();
        assert_eq!((dry.from, dry.to), (7, CHAIN_SCHEMA));
        assert!(dry.style_default);
        assert!(!path(&save).is_file() || meta(&save).schema == 7);
        assert!(!root.join("Saves").join(BACKUP_DIR).exists());

        let report = ensure(&save, &root, false).unwrap();
        assert_eq!((report.from, report.to), (7, CHAIN_SCHEMA));
        assert!(report.style_default);
        assert!(report
            .backup
            .as_deref()
            .is_some_and(|b| b.starts_with("Saves/_backups/")));
        let m = meta(&save);
        assert_eq!(m.schema, CHAIN_SCHEMA);
        // The rest of settings is untouched by the schema bump.
        assert!(!m.settings.dice_display);
        // The style fields arrive with the contract defaults.
        assert_eq!(m.settings.style, Style::default());
        // The automation categories arrive with the charter defaults.
        assert_eq!(m.settings.automation, Automation::default());
        assert!(m.migrations.iter().any(|x| x.from == 7 && x.to == 8));
        assert!(m.migrations.iter().any(|x| x.from == 8 && x.to == 9));
        assert!(
            report
                .lines()
                .iter()
                .any(|l| l.contains("narration=standard")),
            "{:?}",
            report.lines()
        );

        // Whole-save backup taken before the write: the copy still says 7,
        // which is the documented restore path.
        let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(backups.len(), 1);
        let backup_meta = fs::read_to_string(backups[0].join("save-meta.yaml")).unwrap();
        assert!(backup_meta.contains("schema: 7"), "{backup_meta}");

        // The backup path and the style default are written to the log.
        let log = fs::read_to_string(save.join("Sessions/2030-06-01-session-00.md")).unwrap();
        assert!(log.contains(&format!("schema 7→{CHAIN_SCHEMA}")), "{log}");
        assert!(log.contains("Saves/_backups/"), "{log}");
        assert!(log.contains("桌面风格默认"), "{log}");
        assert!(log.contains("自动化设置默认"), "{log}");
        assert!(combat_sim::integrity::changes(&save).unwrap().is_empty());

        // Idempotent: a second run changes nothing.
        let snap = combat_sim::integrity::snapshot(&save);
        let again = ensure(&save, &root, false).unwrap();
        assert!(again.already_current());
        assert_eq!(snap, combat_sim::integrity::snapshot(&save));
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_meta_write_leaves_the_old_save_intact() {
        use std::os::unix::fs::PermissionsExt;
        let root = root("failwrite");
        let save = v7_save(&root, "2030-06-02-01");
        // A read-only save folder makes the atomic write of save-meta.yaml
        // fail; nothing else in a 7→9 migration writes inside the save.
        fs::set_permissions(&save, fs::Permissions::from_mode(0o555)).unwrap();
        let err = ensure(&save, &root, false).unwrap_err();
        fs::set_permissions(&save, fs::Permissions::from_mode(0o755)).unwrap();
        let msg = err.to_string();
        assert!(msg.contains("save-meta.yaml"), "{msg}");
        // No half-migrated save-meta.yaml: the old schema still loads.
        assert_eq!(meta(&save).schema, 7);
        assert_eq!(meta(&save).settings.style, Style::default());
        // And the old save is still usable: the retry migrates normally.
        let report = ensure(&save, &root, false).unwrap();
        assert_eq!((report.from, report.to), (7, CHAIN_SCHEMA));
        assert_eq!(meta(&save).schema, CHAIN_SCHEMA);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_v8_to_v9_write_leaves_old_meta_and_the_backup() {
        use std::os::unix::fs::PermissionsExt;
        let root = root("failwrite8");
        let save = root.join("Saves/2030-06-03-01");
        fs::create_dir_all(save.join("Sessions")).unwrap();
        fs::write(save.join("Sessions/s.md"), "# log\n").unwrap();
        fs::write(
            save.join("save-meta.yaml"),
            "schema: 8\ntool: 1.2.0\ndeviation: {scope: 0, ratio: null}\nsettings:\n  dice_display: false\n  style:\n    narration: short\n    detail: standard\n    pace: standard\n    npc_voice: distinct\n    options: 2-4\nmigrations: []\n",
        )
        .unwrap();
        fs::set_permissions(&save, fs::Permissions::from_mode(0o555)).unwrap();
        let err = ensure(&save, &root, false).unwrap_err();
        fs::set_permissions(&save, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(err.to_string().contains("save-meta.yaml"), "{err}");
        // The save-meta write never landed, so the schema-8 file and its
        // dice/style settings still load; the pre-migration backup exists.
        let m = meta(&save);
        assert_eq!(m.schema, 8);
        assert!(!m.settings.dice_display);
        assert_eq!(m.settings.style.narration, "short");
        assert_eq!(m.settings.automation, Automation::default());
        let backups: Vec<PathBuf> = fs::read_dir(root.join("Saves").join(BACKUP_DIR))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(backups.len(), 1, "{backups:?}");
        let backup_meta = fs::read_to_string(backups[0].join("save-meta.yaml")).unwrap();
        assert!(backup_meta.contains("schema: 8"), "{backup_meta}");
        // Retry on the repaired save completes the migration.
        let report = ensure(&save, &root, false).unwrap();
        assert_eq!((report.from, report.to), (8, CHAIN_SCHEMA));
        assert_eq!(meta(&save).schema, CHAIN_SCHEMA);
        let _ = fs::remove_dir_all(&root);
    }

    fn backups(root: &Path) -> Vec<PathBuf> {
        let Ok(rd) = fs::read_dir(root.join("Saves").join(BACKUP_DIR)) else {
            return Vec::new();
        };
        let mut v: Vec<PathBuf> = rd.map(|e| e.unwrap().path()).collect();
        v.sort();
        v
    }

    /// Runtime control files are not user data: the pre-migration backup must
    /// not carry them, while ordinary files and nested directories still are
    /// copied. Only the save root is excluded; a nested file that merely
    /// shares a control file's name is user data.
    #[test]
    fn the_migration_backup_excludes_runtime_control_files() {
        let root = root("backup-control");
        let save = v7_save(&root, "2030-06-04-01");
        fs::create_dir_all(save.join("combat/nested")).unwrap();
        fs::write(save.join("combat/nested/state.txt"), "keep\n").unwrap();
        let nested = [
            ("combat/nested/.talkdnd.lock", "nested checkpoint lock\n"),
            (
                "combat/nested/.talkdnd.integrity.lock",
                "nested integrity lock\n",
            ),
            (
                "combat/nested/.talkdnd.advancement.lock",
                "nested advancement lock\n",
            ),
            (
                "combat/nested/.talkdnd.advancement.state",
                "nested advancement state\n",
            ),
        ];
        for (rel, bytes) in nested {
            fs::write(save.join(rel), bytes).unwrap();
        }
        // Checkpoint and integrity locks can stay planted bytes. Advancement
        // lock/state must be a real protocol: the migration log goes through
        // `save::append`, which refuses a protocol save unless SAVE is held.
        // Dummy advancement bytes cannot be opened.
        let planted = [
            (".talkdnd.lock", "checkpoint\n"),
            (".talkdnd.integrity.lock", "integrity\n"),
        ];
        for (name, bytes) in planted {
            fs::write(save.join(name), bytes).unwrap();
        }
        fs::create_dir_all(save.join(".cache")).unwrap();
        fs::write(save.join(".cache/digest.md"), "cache\n").unwrap();
        fs::write(save.join("digest.md"), "root digest\n").unwrap();
        fs::write(save.join("secret-terms.cache.json"), "{\"terms\":[]}\n").unwrap();
        fs::write(save.join("combat/nested/digest.md"), "nested digest\n").unwrap();
        fs::write(
            save.join("combat/nested/secret-terms.cache.json"),
            "nested cache\n",
        )
        .unwrap();
        fs::create_dir_all(save.join("checkpoints/user-cp")).unwrap();
        fs::write(
            save.join("checkpoints/user-cp/manifest.yaml"),
            "id: user-cp\n",
        )
        .unwrap();
        match crate::advancement_lock::init(
            &root,
            &save,
            &crate::advancement_lock::InitOptions::new(),
        ) {
            Ok(_) => {}
            Err(err)
                if err.kind() == crate::advancement_lock::ErrorKind::StatePublishedNotDurable => {}
            Err(err) => panic!("init protocol: {err}"),
        }
        // Snapshot before `open`. Do not `fs::read` the advancement lock file
        // while SAVE is held: Windows mandatory locks return ERROR_LOCK_VIOLATION.
        let control = [
            (
                ".talkdnd.lock",
                fs::read(save.join(".talkdnd.lock")).unwrap(),
            ),
            (
                ".talkdnd.integrity.lock",
                fs::read(save.join(".talkdnd.integrity.lock")).unwrap(),
            ),
            (
                crate::advancement_lock::LOCK_FILE,
                fs::read(save.join(crate::advancement_lock::LOCK_FILE)).unwrap(),
            ),
            (
                crate::advancement_lock::STATE_FILE,
                fs::read(save.join(crate::advancement_lock::STATE_FILE)).unwrap(),
            ),
        ];
        let held = crate::advancement_lock::open(
            &root,
            &save,
            &crate::advancement_lock::OpenOptions::new(),
        )
        .unwrap();
        held.check_ordinary_write().unwrap();
        for (name, _) in &control {
            let meta = fs::symlink_metadata(save.join(name))
                .unwrap_or_else(|err| panic!("{name} disappeared while SAVE was held: {err}"));
            assert!(meta.is_file(), "{name} is no longer a regular file");
        }

        ensure(&save, &root, false).unwrap();

        let dirs = backups(&root);
        assert_eq!(dirs.len(), 1, "{dirs:?}");
        let backup = &dirs[0];
        for (name, _) in &control {
            assert!(
                !backup.join(name).exists(),
                "{name} leaked into the migration backup"
            );
        }
        assert!(!backup.join(".cache").exists());
        assert!(
            !backup.join("digest.md").exists(),
            "root digest.md leaked into the migration backup"
        );
        assert!(
            !backup.join("secret-terms.cache.json").exists(),
            "root secret-terms.cache.json leaked into the migration backup"
        );
        for (rel, bytes) in nested {
            assert_eq!(
                fs::read(backup.join(rel)).unwrap(),
                bytes.as_bytes(),
                "{rel} is missing from the migration backup"
            );
        }
        assert_eq!(
            fs::read(backup.join("combat/nested/digest.md")).unwrap(),
            b"nested digest\n"
        );
        assert_eq!(
            fs::read(backup.join("combat/nested/secret-terms.cache.json")).unwrap(),
            b"nested cache\n"
        );
        assert_eq!(
            fs::read(backup.join("checkpoints/user-cp/manifest.yaml")).unwrap(),
            b"id: user-cp\n",
            "existing user backups (checkpoints/) must stay in the migration backup"
        );
        assert!(backup.join("combat/nested/state.txt").is_file());
        assert!(backup.join("Sessions/2030-06-01-session-00.md").is_file());
        drop(held);
        // The live control files are untouched by the backup.
        for (name, bytes) in &control {
            assert_eq!(fs::read(save.join(name)).unwrap(), *bytes, "{name} changed");
        }
        let _ = fs::remove_dir_all(&root);
    }

    /// `copy_tree` used to skip symlinks silently, so a backup could be
    /// missing an entry and still be reported as complete. It must refuse
    /// before the migration writes anything, naming the entry.
    #[cfg(unix)]
    #[test]
    fn the_migration_backup_refuses_a_symlink_before_writing() {
        let root = root("backup-symlink");
        let save = v7_save(&root, "2030-06-04-02");
        let meta_before = fs::read(save.join("save-meta.yaml")).unwrap();
        let log = save.join("Sessions/2030-06-01-session-00.md");
        let log_before = fs::read(&log).unwrap();
        std::os::unix::fs::symlink("save-meta.yaml", save.join("handout-link.md")).unwrap();

        let err = ensure(&save, &root, false).unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("handout-link.md"), "{msg}");
        assert!(
            msg.contains("符号链接") || msg.contains("特殊文件"),
            "the refusal must name the entry type: {msg}"
        );
        // Nothing was written: the save is still at schema 7, byte for byte.
        assert_eq!(meta(&save).schema, 7);
        assert_eq!(fs::read(save.join("save-meta.yaml")).unwrap(), meta_before);
        assert_eq!(fs::read(&log).unwrap(), log_before);
        let _ = fs::remove_dir_all(&root);
    }

    /// Same contract for a FIFO: a non-regular, non-directory entry aborts
    /// the backup instead of being dropped from it.
    #[cfg(unix)]
    #[test]
    fn the_migration_backup_refuses_a_fifo_before_writing() {
        let root = root("backup-fifo");
        let save = v7_save(&root, "2030-06-04-03");
        let meta_before = fs::read(save.join("save-meta.yaml")).unwrap();
        let status = std::process::Command::new("mkfifo")
            .arg(save.join("pipe"))
            .status()
            .expect("mkfifo must be available on Unix test runners");
        assert!(status.success(), "mkfifo failed: {status}");

        let err = ensure(&save, &root, false).unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("pipe"), "{msg}");
        assert!(
            msg.contains("符号链接") || msg.contains("特殊文件"),
            "the refusal must name the entry type: {msg}"
        );
        assert_eq!(meta(&save).schema, 7);
        assert_eq!(fs::read(save.join("save-meta.yaml")).unwrap(), meta_before);
        let _ = fs::remove_dir_all(&root);
    }

    /// ADV-P1-1e: `write_meta` itself requires SAVE on a protocol save. Without
    /// the lock it fails closed, leaves existing `save-meta.yaml` bytes
    /// unchanged, and does not create lock/state or write probes. The same
    /// write succeeds while SAVE is already held. A save without the protocol
    /// keeps writing and does not auto-init.
    #[test]
    fn write_meta_on_a_protocol_save_requires_save_and_does_not_rewrite() {
        let root = root("write-meta-save");
        let save = root.join("Saves/slot");
        fs::create_dir_all(save.join("Sessions")).unwrap();
        fs::write(save.join("Sessions/log.md"), "# log\n").unwrap();
        init(&save).unwrap();
        let meta_path = path(&save);
        match ::advancement_lock::init(&root, &save, &::advancement_lock::InitOptions::new()) {
            Ok(_) => {}
            Err(err) if err.kind() == ::advancement_lock::ErrorKind::StatePublishedNotDurable => {}
            Err(err) => panic!("init protocol: {err}"),
        }
        let lock_path = ::advancement_lock::lock_path(&save);
        let state_path = ::advancement_lock::state_path(&save);
        let before_meta = fs::read(&meta_path).unwrap();
        let before_lock = fs::read(&lock_path).unwrap();
        let before_state = fs::read(&state_path).unwrap();
        let names_before: BTreeSet<_> = fs::read_dir(&save)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();

        let mut changed = load(&save).unwrap().unwrap();
        changed.settings.dice_display = !changed.settings.dice_display;
        let err = write_meta(&save, &changed).unwrap_err();
        let text = format!("{err:#}");
        assert!(
            text.contains("协议违规") && text.contains("未写入任何目标文件"),
            "{text}"
        );
        assert_eq!(fs::read(&meta_path).unwrap(), before_meta);
        assert_eq!(fs::read(&lock_path).unwrap(), before_lock);
        assert_eq!(fs::read(&state_path).unwrap(), before_state);
        let names_after: BTreeSet<_> = fs::read_dir(&save)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names_after, names_before, "write_meta wrote a probe");

        let held = ::advancement_lock::open(&root, &save, &::advancement_lock::OpenOptions::new())
            .unwrap();
        held.check_ordinary_write().unwrap();
        let lock_meta = fs::symlink_metadata(&lock_path).unwrap();
        assert!(lock_meta.is_file());
        write_meta(&save, &changed).unwrap();
        drop(held);

        assert_ne!(fs::read(&meta_path).unwrap(), before_meta);
        assert_eq!(
            load(&save).unwrap().unwrap().settings.dice_display,
            changed.settings.dice_display
        );
        assert_eq!(fs::read(&lock_path).unwrap(), before_lock);
        assert_eq!(fs::read(&state_path).unwrap(), before_state);

        let plain = root.join("plain");
        fs::create_dir_all(&plain).unwrap();
        init(&plain).unwrap();
        assert!(path(&plain).is_file());
        assert!(!plain.join(::advancement_lock::LOCK_FILE).exists());
        assert!(!plain.join(::advancement_lock::STATE_FILE).exists());
        let mut plain_meta = load(&plain).unwrap().unwrap();
        plain_meta.settings.dice_display = false;
        write_meta(&plain, &plain_meta).unwrap();
        assert!(!load(&plain).unwrap().unwrap().settings.dice_display);
        assert!(!plain.join(::advancement_lock::LOCK_FILE).exists());
        assert!(!plain.join(::advancement_lock::STATE_FILE).exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// Regression test for issue #154: `carry_dirty_flags`' manifest
    /// read-modify-write runs under the integrity manifest lock and reads
    /// the manifest inside it, so a concurrent tool process that commits
    /// between `after_write`'s release and this lock keeps its fingerprint.
    /// Writer B is injected (test-only fault hook) at exactly that point —
    /// after the lock is taken, before the manifest is read. The hook first
    /// proves the lock is held by opening a second handle on
    /// `.talkdnd.integrity.lock` and asserting `try_lock()` returns
    /// `WouldBlock`: without the lock this assertion fails instead of the
    /// whole test silently passing on pre-lock code. B stands in for a real
    /// writer that committed there — a real one reaches the same state
    /// through the lock, but the hook must not re-acquire the lock the test
    /// already holds, so its committed update is written with a raw manifest
    /// read-modify-write. Before the lock existed, carry's store dropped B's
    /// fingerprint (the first assertion below caught `progress.yaml`
    /// regressing to its pre-B value).
    #[test]
    fn carry_dirty_flags_keeps_a_concurrent_writers_fingerprints() {
        let save = std::env::temp_dir().join(format!("talkdnd-carry-race-{}", std::process::id()));
        let _ = fs::remove_dir_all(&save);
        for d in ["Characters", "NPCs"] {
            fs::create_dir_all(save.join(d)).unwrap();
        }
        fs::write(save.join("progress.yaml"), "xp: {hero: 0}\n").unwrap();
        fs::write(save.join("NPCs/Gil.md"), "# Gil\n").unwrap();
        // Baseline manifest: both files at their current fingerprints.
        combat_sim::integrity::ensure(&save).unwrap();
        // The DM hand-edited Gil before the migration: the manifest keeps
        // the stale pre-edit fingerprint and Gil is flagged dirty.
        fs::write(save.join("NPCs/Gil.md"), "# Gil (hand-edited)\n").unwrap();
        let dirty: BTreeSet<String> = ["NPCs/Gil.md".to_string()].into_iter().collect();
        // The migration moves the file; carry_dirty_flags then moves the
        // stale fingerprint to the new path so the flag follows the file.
        fs::rename(save.join("NPCs/Gil.md"), save.join("Characters/Gil.md")).unwrap();
        let moved = vec![Move {
            from: "Gil.md".to_string(),
            to: "Gil.md".to_string(),
            sheet: None,
        }];

        const B_PROGRESS: &str = "xp: {hero: 50}\n";
        let b_save = save.clone();
        let writer_b = move || {
            // The hook runs with the integrity manifest lock held: a second
            // opener must be locked out. This is the assertion that fails on
            // pre-lock code (issue #154).
            let probe = fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(b_save.join(combat_sim::integrity::LOCK))
                .unwrap();
            match probe.try_lock() {
                Err(std::fs::TryLockError::WouldBlock) => {}
                other => panic!(
                    "the integrity manifest lock must be held at the hook point; try_lock returned {other:?}"
                ),
            }
            fs::write(b_save.join("progress.yaml"), B_PROGRESS).unwrap();
            let mut m = combat_sim::integrity::load(&b_save).unwrap().unwrap();
            m.files.insert(
                "progress.yaml".to_string(),
                combat_sim::integrity::fingerprint(B_PROGRESS.as_bytes()),
            );
            combat_sim::integrity::store(&b_save, &m).unwrap();
        };
        carry_dirty_flags_guarded(&save, &moved, &dirty, Some(&writer_b)).unwrap();

        // B's committed fingerprint survived the carry's store.
        let m = combat_sim::integrity::load(&save).unwrap().unwrap();
        assert_eq!(
            m.files.get("progress.yaml").map(String::as_str),
            Some(combat_sim::integrity::fingerprint(B_PROGRESS.as_bytes()).as_str()),
            "a concurrent writer's fingerprint was lost to carry_dirty_flags"
        );
        // The dirty flag followed the moved file under its new path, with
        // the stale pre-edit fingerprint (never laundered), and the old
        // entry is gone.
        assert!(!m.files.contains_key("NPCs/Gil.md"));
        assert!(m.files.contains_key("Characters/Gil.md"));
        assert_eq!(
            combat_sim::integrity::changes(&save).unwrap(),
            vec![combat_sim::integrity::Change::Modified(
                "Characters/Gil.md".into()
            )]
        );
        let _ = fs::remove_dir_all(&save);
    }
}
