//! Save metadata (`save-meta.yaml`), deviation policy, and schema detection helpers.

use super::{Settings, CHAIN_SCHEMA, CURRENT_SCHEMA, FILE};
use crate::{charsheet, check};
use anyhow::{bail, Context, Result};
use combat_sim::fsutil::atomic_write;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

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
