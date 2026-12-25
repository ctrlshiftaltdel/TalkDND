//! Clap CLI definitions for `talkdnd`.

use crate::{
    bastion, bookindex, challenge, charsheet, chase, checkpoint, clocks, diff, director, entity,
    graph, knowledge, memory, oracle, progress, sandbox, savedb, settings, supplies, travel,
    treasure, worldtime,
};
use anyhow::{bail, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[rustfmt::skip]
use ::advancement_lock as gate;

#[derive(Parser)]
#[command(
    name = "talkdnd",
    version,
    about = "TalkDND play helper (finds its play folder from bin/.., TALKDND_ROOT or --root)",
    after_help = gate::REFUSAL_HELP
)]
pub(crate) struct Cli {
    /// Play folder (default: TALKDND_ROOT, else the folder above bin/, else found from the current directory)
    #[arg(long, global = true)]
    pub(crate) root: Option<PathBuf>,
    /// Save slot (default: newest)
    #[arg(long, global = true)]
    pub(crate) save: Option<String>,
    /// Reproducible dice for tests only. Never use in play.
    #[arg(long, global = true, hide = true)]
    pub(crate) seed: Option<u64>,
    #[command(subcommand)]
    pub(crate) cmd: Cmd,
}

#[derive(Subcommand, Clone)]
pub(crate) enum CheckSubCmd {
    /// Group ability/skill check for the party (succeeds if at least half succeed)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Group {
        /// Skill id (e.g. stealth, perception) or ability (str..cha)
        what: String,
        /// Target DC
        #[arg(long)]
        dc: i32,
        /// Comma-separated character ids or names (default: active party in Characters/)
        #[arg(long)]
        characters: Option<String>,
        /// Roll with advantage
        #[arg(long)]
        adv: bool,
        /// Roll with disadvantage
        #[arg(long)]
        dis: bool,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Party passive Perception, Insight, and Investigation summary (read-only)
    Passive {
        /// Comma-separated character ids or names (default: active party in Characters/)
        #[arg(long)]
        characters: Option<String>,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Environmental hazard saving throw for the party (extreme cold/heat, forced march, suffocation, traps)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Hazard {
        /// Hazard name (e.g. extreme-cold, extreme-heat, forced-march, suffocation, trap)
        hazard_name: String,
        /// Saving throw ability (str|dex|con|int|wis|cha)
        #[arg(long)]
        ability: String,
        /// Target DC
        #[arg(long)]
        dc: i32,
        /// Comma-separated character ids or names (default: active party in Characters/)
        #[arg(long)]
        characters: Option<String>,
        /// Roll with advantage
        #[arg(long)]
        adv: bool,
        /// Roll with disadvantage
        #[arg(long)]
        dis: bool,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(clap::Args, Clone)]
#[command(args_conflicts_with_subcommands = true)]
pub(crate) struct CheckArgs {
    #[command(subcommand)]
    pub(crate) cmd: Option<CheckSubCmd>,
    /// Character id or name (Characters/: PCs and companions; NPCs/: story NPCs)
    #[arg(requires = "what")]
    pub(crate) who: Option<String>,
    /// Skill id (perception), ability (wis), save:<ability>, init or tool:<name>
    pub(crate) what: Option<String>,
    /// Ability for tool checks (str|dex|con|int|wis|cha); required by
    /// tool:<name>, rejected for every other check
    #[arg(long)]
    pub(crate) ability: Option<String>,
    #[arg(long)]
    pub(crate) dc: Option<i32>,
    #[arg(long)]
    pub(crate) adv: bool,
    #[arg(long)]
    pub(crate) dis: bool,
    /// Extra dice or bonus, e.g. 1d4 (guidance) or +2
    #[arg(long, allow_hyphen_values = true)]
    pub(crate) extra: Option<String>,
    /// 2024 Influence: NPC attitude (friendly|indifferent|hostile)
    #[arg(long, conflicts_with = "npc")]
    pub(crate) attitude: Option<String>,
    /// 2024 Influence: read attitude from a public NPC entity id or name
    #[arg(long, conflicts_with = "attitude")]
    pub(crate) npc: Option<String>,
}

#[derive(Subcommand, Clone)]
pub(crate) enum Cmd {
    /// Resume: content check, background pdf2md, write and print Saves/<slot>/digest.md
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Start {
        #[arg(long)]
        no_pdf2md: bool,
    },
    /// Create a new save skeleton and start character creation.
    /// The deviation scope (0-2) and ratio (5-25%) are locked when the save is
    /// created; ask the player first. Without flags in a terminal, asks here.
    New {
        /// Ruleset: 5.5e-full | 5.5e-srd | 5e-full | 5e-srd (legacy 2024 / 2014 accepted)
        #[arg(long)]
        ruleset: Option<String>,
        #[arg(long)]
        adventure: Option<String>,
        /// Slot date (default: today, local time)
        #[arg(long)]
        date: Option<String>,
        /// 剧本偏离度：0 = 只补空白，1 = 次要原创，2 = 完整支线（开档后锁定）
        #[arg(long)]
        scope: Option<u32>,
        /// Original-content ceiling in percent (5-25; required for scope 1/2)
        #[arg(long)]
        ratio: Option<u32>,
    },
    /// Migrate an old save's on-disk schema (backs the whole save up first)
    ///
    /// 存档启用成长协议后，非 --dry-run 的迁移以退出码 1 拒绝且不写目标文件。
    /// 带 `--confirm-binding PATH=DIGEST` 的已确认 schema 10→11 迁移改走 D 协议：
    /// 先解析并核对确认，再检查准入与复制前置条件，通过后才由 D 取得 SAVE、
    /// 备份并发布；这条路径不先跑普通迁移的 checkpoint 锁或 ruleset 改写。
    /// 无确认时存档停在 schema 10。首个可写环境是已通过准入（#344）的本地
    /// Linux ext4；确认且准入通过后，首次迁移才被允许创建协议控制文件（唯一
    /// 例外，见章程 Decision Log）；未准入平台拒绝身份写入，存档保持 schema 10。
    Migrate {
        /// Only report what would be migrated; write nothing
        #[arg(long)]
        dry_run: bool,
        /// DM-reviewed preimage confirmation for one carrier, `PATH=DIGEST`
        /// (repeatable; digest from `migrate --dry-run`'s identity report)
        #[arg(long = "confirm-binding")]
        confirm_binding: Vec<String>,
    },
    /// Inspect future character advancement without editing the save.
    Advancement {
        #[command(subcommand)]
        cmd: AdvancementCmd,
    },
    /// Character creation (player decides every step)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Chargen {
        #[command(subcommand)]
        cmd: ChargenCmd,
    },
    /// Party companions run by the DM (written to Characters/, `controller: dm`)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Companion {
        #[command(subcommand)]
        cmd: NpcCmd,
    },
    /// Old name of `companion` (still works; companions now live in Characters/)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Npc {
        #[command(subcommand)]
        cmd: NpcCmd,
    },
    /// Ability/skill check or saving throw outside combat (modifier from the sheet; logged).
    /// Without arguments: save audit (integrity manifest + log reconciliation)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。无参数的 `check` 也可能创建清单，不是只读。没有协议文件的存档保持既有行为，不自动初始化。
    Check(Box<CheckArgs>),
    /// Checkpoints: `checkpoint <text>` (arguments or stdin) appends a `## 存档点`
    /// section to the newest session log as before, while
    /// `checkpoint snapshot|list|show|restore` manages checkpoint snapshots.
    /// Text whose first word is a subcommand name (snapshot/list/show/restore)
    /// must be separated with `--` or passed on stdin.
    ///
    /// 存档启用成长协议后，本命令的写操作以退出码 1 拒绝且不写目标文件；只读用法仍可用。
    Checkpoint {
        #[command(subcommand)]
        cmd: Option<checkpoint::Cmd>,
        /// Checkpoint text (the same section as before). If the first word is
        /// a subcommand name (snapshot/list/show/restore), separate the text
        /// with `--` or pass it on stdin.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        text: Vec<String>,
    },
    /// Checkpoint snapshots: structured diff between checkpoints (or `current`)
    Snapshot {
        #[command(subcommand)]
        cmd: diff::Cmd,
    },
    /// Append one timestamped line to the newest session log
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；`log rolls` 只读仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Log {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        text: Vec<String>,
    },
    /// Long-term memory: facts that survive session gaps (P03)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Memory {
        #[command(subcommand)]
        cmd: memory::Cmd,
    },
    /// Story entities: NPCs, locations, factions, quests, items (P04)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Entity {
        #[command(subcommand)]
        cmd: Box<entity::Cmd>,
    },
    /// Relations between entities (P04)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Relation {
        #[command(subcommand)]
        cmd: Box<graph::Cmd>,
    },
    /// World time: calendar labels and due-dated events (P06)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Time {
        #[command(subcommand)]
        cmd: Box<worldtime::Cmd>,
    },
    /// Travel pace planning and time commitment (2014 SRD 5.1 / 2024 SRD 5.2.1)
    ///
    /// 存档启用成长协议后，`travel commit` 在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。`travel plan` 只读仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Travel {
        #[command(subcommand)]
        cmd: Box<travel::Cmd>,
    },
    /// Improvisation oracle: yes/no, event focus, meaning (P08; read-only)
    Oracle {
        #[command(subcommand)]
        cmd: oracle::Cmd,
    },
    /// Bundled licensed assets: list, install, verify, uninstall
    Asset {
        #[command(subcommand)]
        cmd: AssetCmd,
    },
    /// Book library (Adventures/, Rules/<edition>/): one folder per book
    Library {
        #[command(subcommand)]
        cmd: LibraryCmd,
    },
    /// Local rulebook data (non-SRD classes, subclasses, weapons; gitignored)
    Data {
        #[command(subcommand)]
        cmd: DataCmd,
    },
    /// Experience points (ledger in Saves/<slot>/progress.yaml)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Xp {
        #[command(subcommand)]
        cmd: XpCmd,
    },
    /// Level a character up: edits the sheet's combat block (level, HP, proficiency, hit dice)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    LevelUp {
        /// Character id or name
        who: String,
        /// HP gain: avg (default), roll, or the die result the player rolled
        #[arg(long, default_value = "avg")]
        hp: String,
        /// Class id to level up (required when multiclassing or already multiclass, e.g. rogue)
        #[arg(long)]
        class: Option<String>,
        /// Milestone level for a major story beat: no XP check; XP is raised to the new level's threshold
        #[arg(long, requires = "reason")]
        milestone: bool,
        /// The story event (required with --milestone; one level per event per character)
        #[arg(long)]
        reason: Option<String>,
        /// Bypass RAW multiclass ability prerequisites (requires --dm-confirm "<reason>")
        #[arg(long, requires = "dm_confirm")]
        ignore_prereq: bool,
        /// Auditable DM house-rule confirmation reason (required with --ignore-prereq)
        #[arg(long)]
        dm_confirm: Option<String>,
    },
    /// Coins and items per character and the shared `party` pool
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Loot {
        #[command(subcommand)]
        cmd: LootCmd,
    },
    /// Save integrity manifest: status, or accept hand edits with a reason
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。`integrity status` 与 `integrity accept` 都可能改写清单，不是只读。没有协议文件的存档保持既有行为，不自动初始化。
    Integrity {
        #[command(subcommand)]
        cmd: IntegrityCmd,
    },
    /// Original content ledger for this save (DM only): register an original
    /// element before introducing it, list them, or show the budget
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Original {
        #[command(subcommand)]
        cmd: OriginalCmd,
    },
    /// Read one scene of the locally imported adventure (never the whole book)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Adventure {
        #[command(subcommand)]
        cmd: AdventureCmd,
    },
    /// What the players currently know (facts, handouts, identified names,
    /// met original content, party, chapter/location)
    Known,
    /// Read-only knowledge API: search, get, cite, context, related
    Knowledge {
        #[command(subcommand)]
        cmd: knowledge::Cmd,
    },
    /// Record the current scene/location and print `known`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Scene { name: Vec<String> },
    /// Secret terms for the spoiler guard (DM only, stored in the save)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Secret {
        #[command(subcommand)]
        cmd: SecretCmd,
    },
    /// Check a draft narration/option list for unrevealed secret terms
    /// (text from args or stdin; exit code 1 when anything is flagged)
    Guard {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        text: Vec<String>,
    },
    /// Record that the players identified a monster/item, or set the
    /// player-facing appearance used until they do
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Identify {
        /// Creature/item name or id
        thing: Option<String>,
        /// How they learned it: check (investigation/perception), reveal
        /// (magic/truth) or lore (research/hearsay)
        #[arg(long, default_value = "reveal", value_parser = ["check", "reveal", "lore"])]
        how: String,
        #[arg(long)]
        reason: Option<String>,
        /// Override the player-facing description: --appearance <thing> "<描述>"
        #[arg(long, num_args = 2, value_names = ["THING", "DESCRIPTION"])]
        appearance: Option<Vec<String>>,
    },
    /// Local-growth sandbox starter (starting town, nearby POIs, active crisis, and player co-authored facts)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Sandbox {
        #[command(subcommand)]
        cmd: sandbox::Cmd,
    },
    /// Faction and threat clocks (situation-sandbox agendas that advance on ticks or world time)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Clock {
        #[command(subcommand)]
        cmd: clocks::Cmd,
    },
    /// Party supplies, consumables, ammunition, and 3-slot magic item attunement ledger (`Saves/<slot>/supplies.yaml`)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Supplies {
        #[command(subcommand)]
        cmd: supplies::SuppliesCmd,
    },
    /// Lightweight downtime and crafting project ledger (`Saves/<slot>/supplies.yaml`)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Downtime {
        #[command(subcommand)]
        cmd: supplies::DowntimeCmd,
    },
    /// 2024 DMG Bastion ledger (`Saves/<slot>/bastion.yaml`, level 5+ required)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Bastion {
        #[command(subcommand)]
        cmd: bastion::Cmd,
    },
    /// DMG treasure generator (2014 Tables A-I / 2024 Arcana-Armaments-Implements-Relics, SRD-safe)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Treasure {
        #[command(subcommand)]
        cmd: treasure::Cmd,
    },
    /// DMG chase tracker (`Saves/<slot>/chase.yaml`: 3+CON dashes, exhaustion, complications, escape)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Chase {
        #[command(subcommand)]
        cmd: chase::Cmd,
    },
    /// Skill challenge & complex trap tracker (`Saves/<slot>/challenges.yaml`)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Challenge {
        #[command(subcommand)]
        cmd: challenge::Cmd,
    },
    /// Read-only scene perception brief (effective passive Perception under bright/dim/dark + Darkvision)
    PerceptionBrief(director::PerceptionBriefArgs),
    /// Read-only DM pacing director (dormant quests, urgent clocks, NPC voice/agenda, resource pressure, spotlight)
    Director {
        #[command(subcommand)]
        cmd: director::DirectorCmd,
    },
    /// Embedded SQLite + FTS5 shadow read-only index (`Saves/<slot>/save.db`)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Db {
        #[command(subcommand)]
        cmd: savedb::Cmd,
    },
    /// Table settings (dice display, style, automation, hardness, world tone, optional rules)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Settings {
        #[command(subcommand)]
        cmd: Option<SettingsCmd>,
    },
    /// Revealed-knowledge ledger (what the party has actually learned)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Reveal {
        #[command(subcommand)]
        cmd: RevealCmd,
    },
    /// Book images shown to the players (maps, letters, items). Only
    /// player-safe entries are exported; DM-only maps never are
    ///
    /// 存档启用成长协议后，`handout show` 在写目标前取得 SAVE 锁，锁不可用时以退出码 1 拒绝且不写目标文件；`handout list --dm` / `build` / `mark` 尚未接入成长协议，以退出码 1 拒绝且不写目标文件；玩家视图 `handout list` 只读仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Handout {
        /// Converted book folder or book/adventure name (default: the save's adventure)
        #[arg(long, global = true)]
        book: Option<String>,
        #[command(subcommand)]
        cmd: HandoutCmd,
    },
    /// Character sheet changes (HP, resources, rests, conditions, items, gold,
    /// choices, notes). The sheet is rendered from Saves/<slot>/sheets/<id>.yaml;
    /// never hand-edit it. `talkdnd char Yier batch "damage 7; use slot1"`
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Char {
        /// Character id or name (`all` for `rest`)
        who: String,
        #[command(subcommand)]
        op: Option<charsheet::Op>,
    },
    /// List SRD options for a ruleset
    Options {
        #[arg(long, default_value = "5.5e-srd")]
        ruleset: String,
    },
}

#[derive(Subcommand, Clone)]
pub(crate) enum AssetCmd {
    /// List available and installed bundled asset packages (offline)
    List {
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Install bundled asset package(s): core, adventure-<slug>, or all
    Install {
        /// Bundle ID (`core`, `adventure-<slug>`, or `all`)
        id: String,
        /// Offline local directory containing bundle zip archive(s) (never calls curl)
        #[arg(long)]
        from_dir: Option<PathBuf>,
        /// Optional path to an alternate assets-lock.json
        #[arg(long)]
        lock: Option<PathBuf>,
        /// Overwrite modified/corrupted managed files belonging to this bundle (never overwrites unmanaged files or PDFs)
        #[arg(long)]
        repair: bool,
    },
    /// Verify installed bundled assets offline against assets-lock.json and book.manifest.json
    Verify {
        /// Optional single bundle ID to verify (default: all installed bundles)
        id: Option<String>,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
        /// Run non-writing visual asset & player export preflight report
        #[arg(long)]
        visual_report: bool,
    },
    /// Uninstall a bundled asset package (preserves Saves/ and .talkdnd/overrides/)
    Uninstall {
        /// Bundle ID to uninstall
        id: String,
        /// Proceed even if existing saves reference this bundle
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand, Clone)]
pub(crate) enum LibraryCmd {
    /// Move loose book PDFs (and their converted index) into
    /// `Adventures/<slug>/` or `Rules/<edition>/<slug>/`; also run by `start`
    Tidy {
        /// Only report what would move; change nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Fold split-volume folders (`<slug>-a`, `-b`, `-2`, ...) into the
    /// full-book folder once an integrated PDF is in place
    Merge {
        /// Book slug or title; must match the full-book folder
        book: String,
        /// Only report what would move; change nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Identify the full books under Rules/<edition>/ from their converted
    /// front matter (never file names, never a PDF hash)
    Scan,
    /// Full-pack status for the 5e / 5.5e Player's Handbook, DMG and MM (SRD is always available)
    Packs,
    /// Record the player's explicit choice for an ambiguous book
    Choose {
        /// Book folder or the `source` printed by `library scan`
        book: String,
        /// Book edition folder: 2014 or 2024 (also accepts a ruleset value)
        #[arg(long)]
        edition: String,
        /// phb, dmg or mm
        #[arg(long)]
        kind: String,
    },
}

#[derive(Subcommand, Clone)]
pub(crate) enum IntegrityCmd {
    /// Files changed outside the tools and unexplained value changes
    ///
    /// 存档启用成长协议后，本命令以退出码 1 拒绝且不写任何目标文件。
    Status,
    /// Accept the current files and values (logged with the reason)
    ///
    /// 存档启用成长协议后，本命令以退出码 1 拒绝且不写任何目标文件。
    Accept {
        #[arg(long)]
        reason: String,
    },
}

#[derive(Subcommand, Clone)]
pub(crate) enum HandoutCmd {
    /// Export a player-safe handout to Saves/<slot>/handouts/, print its path
    /// and a Markdown image link, and record it (reveal ledger, session log)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Show {
        /// Handout id (p0012-00) or a caption / area search
        query: Vec<String>,
        /// Only this region: x,y,w,h as fractions 0-1 or pixels (exported as PNG)
        #[arg(long)]
        crop: Option<String>,
        /// Convert to PNG (for hosts that do not display WebP)
        #[arg(long)]
        png: bool,
    },
    /// Handouts shown so far; --dm lists the whole registry with visibility
    ///
    /// 存档启用成长协议后，本命令的写操作以退出码 1 拒绝且不写目标文件；只读用法仍可用。
    List {
        #[arg(long)]
        dm: bool,
    },
    /// Build or refresh the registry from the pdf2md index (keeps markings)
    ///
    /// 存档启用成长协议后，本命令以退出码 1 拒绝且不写任何目标文件。
    Build,
    /// Mark a handout player-safe (--player) or DM-only (--dm)
    ///
    /// 存档启用成长协议后，本命令以退出码 1 拒绝且不写任何目标文件。
    Mark {
        id: String,
        #[arg(long, conflicts_with = "dm")]
        player: bool,
        #[arg(long)]
        dm: bool,
        /// Player-safe region x,y,w,h (only this part is ever exported; "" clears)
        #[arg(long)]
        crop: Option<String>,
        #[arg(long)]
        caption: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
}

#[derive(Subcommand, Clone)]
pub(crate) enum OriginalCmd {
    /// Register an original element before it appears in play (DM only)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        /// encounter | npc | item | location | sidequest
        #[arg(long = "type")]
        kind: String,
        #[arg(long)]
        name: String,
        /// common | uncommon | rare | very-rare | legendary (required for item)
        #[arg(long)]
        rarity: Option<String>,
        #[arg(long, default_value = "")]
        note: String,
        /// DM-only hidden aspect (secret term source until revealed)
        #[arg(long, default_value = "")]
        hidden: String,
        /// The idea came from a player: `--hook player` (adopted player hooks
        /// count as original)
        #[arg(long, value_name = "SOURCE", value_parser = ["player"])]
        hook: Option<String>,
    },
    /// List this save's original-content ledger (DM only)
    List,
    /// Show the deviation settings, caps and the current chapter budget
    Status,
    /// Create Saves/<slot>/dm-plan.md (DM-only long-term plan template)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Plan,
    /// Transition deviation mode from anchored to branching (allows recording rewritten premises)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Branch {
        #[arg(long)]
        reason: String,
    },
    /// Manage rewritten adventure premises (requires branching or detached mode)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Premise {
        #[command(subcommand)]
        cmd: OriginalPremiseCmd,
    },
    /// Transition deviation mode to detached (situation sandbox; lifts per-chapter ratio ceilings)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Detach {
        #[arg(long)]
        reason: String,
    },
}

#[derive(Subcommand, Clone)]
pub(crate) enum OriginalPremiseCmd {
    /// Record a rewritten adventure premise caused by player decisions
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        text: Vec<String>,
        #[arg(long)]
        reason: String,
    },
}

#[derive(Subcommand, Clone)]
pub(crate) enum AdventureCmd {
    /// Print one heading-delimited section; `--list` lists headings only
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Section {
        /// Heading, chapter or area search
        query: Vec<String>,
        /// List section headings only (no body text)
        #[arg(long)]
        list: bool,
        /// Read a section beyond progress anyway (logged)
        #[arg(long)]
        reason: Option<String>,
    },
    /// Search the page edition and print every match with its PDF page number.
    /// Fuzzy at query time: case, quotes, ligatures, punctuation, hyphenated
    /// line breaks, and 1-4 missing/garbled characters at the start of a line.
    #[command(alias = "find")]
    Search {
        /// Words or phrase to find
        query: Vec<String>,
        /// Maximum matching lines (0 = all)
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Structural index of a book (P07): build/show/search titles, pages and
    /// anchors — never body text
    Index {
        #[command(subcommand)]
        cmd: bookindex::Cmd,
    },
}

#[derive(Subcommand, Clone)]
pub(crate) enum SecretCmd {
    /// Add a manual secret term (stored only in this save)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        term: Vec<String>,
        /// Chapter number this secret belongs to (optional)
        #[arg(long)]
        chapter: Option<u32>,
        #[arg(long, default_value = "")]
        note: String,
    },
    /// List every unrevealed secret term and its source
    List,
    /// Remove a manual secret term
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Remove { term: Vec<String> },
    /// Read-only scan of a DM notes file: explicit marker coverage, counts
    /// and line numbers only, never file content
    Scan {
        /// File to scan (default: this save's dm-secrets.md)
        #[arg(long)]
        from: Option<String>,
    },
    /// Import DM-reviewed explicit terms from a file (one per line or the
    /// existing marker forms); the default is a dry-run preview
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Import {
        /// File to read terms from
        #[arg(long)]
        from: String,
        /// Write the new terms into this save (default: preview only)
        #[arg(long, conflicts_with = "dry_run")]
        apply: bool,
        /// Explicit dry-run preview (already the default)
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
    },
}

#[derive(Subcommand, Clone)]
pub(crate) enum SettingsCmd {
    /// Show or change dice display: `settings dice on|off`
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Dice { value: Option<String> },
    /// Narration style: `settings style show`, `settings style set <字段> <值> --reason R`
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Style {
        #[command(subcommand)]
        cmd: memory::StyleCmd,
    },
    /// Automation switches: save defaults, scene/encounter overrides
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Automation {
        #[command(subcommand)]
        cmd: Option<settings::AutomationCmd>,
    },
    /// Rule hardness tier (`tactical` | `narrative`): save default and scene/encounter overrides
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Hardness {
        #[command(subcommand)]
        cmd: Option<settings::HardnessCmd>,
    },
    /// World-tone guardrails (magic level, tech ceiling, campaign style, boundaries)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Tone {
        #[command(subcommand)]
        cmd: Option<settings::ToneCmd>,
    },
    /// DMG optional rules toggles (flanking, massive-damage, morale, spell-points)
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    OptionalRules(settings::OptionalRulesArgs),
}

#[derive(Subcommand, Clone)]
pub(crate) enum RevealCmd {
    /// Record a fact the party has learned (also logged)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        fact: Vec<String>,
        /// How they learned it (check, NPC, document, rumour)
        #[arg(long, default_value = "")]
        source: String,
        /// Tags such as npc:<id>, place:<id> (repeatable)
        #[arg(long)]
        tag: Vec<String>,
        /// Mark the hidden aspect of this original entry as revealed
        /// (`reveal add --original O-001`; fact is optional then)
        #[arg(long)]
        original: Option<String>,
    },
    /// List revealed facts
    List {
        #[arg(long)]
        tag: Option<String>,
    },
    /// Is anything about <term> revealed? Run before naming it in narration
    Check { term: Vec<String> },
}

#[derive(Subcommand, Clone)]
pub(crate) enum XpCmd {
    /// Award XP for a small quest or event, split evenly:
    /// `xp add 450 --category combat --reason "museum guards"` or
    /// `xp add --difficulty hard --category noncombat --reason "baron talks"`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        /// Total XP (omit with --difficulty)
        amount: Option<i64>,
        /// Amount from the ruleset table: 5e easy|medium|hard|deadly, 5.5e low|moderate|high
        #[arg(long)]
        difficulty: Option<String>,
        /// combat, noncombat, quest, discovery, roleplay, milestone-minor
        #[arg(long, default_value = "combat")]
        category: String,
        /// `all` (campaign party) or comma-separated names/ids
        #[arg(long, default_value = "all")]
        to: String,
        /// What happened (required; the same reason is not awarded twice)
        #[arg(long)]
        reason: String,
        /// Allow a second award with the same reason
        #[arg(long)]
        again: bool,
    },
    /// XP, level and next threshold per character
    Show,
}

#[derive(clap::Args, Clone)]
pub(crate) struct Coins {
    #[arg(long, default_value_t = 0)]
    pub(crate) pp: i64,
    #[arg(long, default_value_t = 0)]
    pub(crate) gp: i64,
    #[arg(long, default_value_t = 0)]
    pub(crate) ep: i64,
    #[arg(long, default_value_t = 0)]
    pub(crate) sp: i64,
    #[arg(long, default_value_t = 0)]
    pub(crate) cp: i64,
}

impl Coins {
    pub(crate) fn total(&self) -> Result<i64> {
        let t = progress::to_cp(self.pp, self.gp, self.ep, self.sp, self.cp);
        if [self.pp, self.gp, self.ep, self.sp, self.cp]
            .iter()
            .any(|v| *v < 0)
        {
            bail!("coin amounts must be 0 or more");
        }
        Ok(t)
    }
}

#[derive(Subcommand, Clone)]
pub(crate) enum LootCmd {
    /// Add coins/items: `loot add --gp 50 "potion of healing" --to party`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        items: Vec<String>,
        #[command(flatten)]
        coins: Coins,
        /// `party` (shared pool) or a character
        #[arg(long, default_value = "party")]
        to: String,
        #[arg(long)]
        reason: Option<String>,
    },
    /// Spend or lose coins/items
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Spend {
        items: Vec<String>,
        #[command(flatten)]
        coins: Coins,
        #[arg(long, default_value = "party")]
        from: String,
        #[arg(long)]
        reason: Option<String>,
    },
    /// Move coins/items between purses
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Give {
        items: Vec<String>,
        #[command(flatten)]
        coins: Coins,
        #[arg(long)]
        from: String,
        #[arg(long)]
        to: String,
    },
    /// Split the party pool's coins evenly among the party
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Split,
    /// Show every purse
    Show,
}

#[derive(Subcommand, Clone)]
pub(crate) enum ChargenCmd {
    /// Show choices so far and the next step
    Status,
    /// Roll 6 x 4d6dl1 (logged); the player then assigns them
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Roll,
    /// Use the standard array 15 14 13 12 10 8
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Array,
    /// Point buy: e.g. `str=15 dex=14 con=13 int=10 wis=10 cha=8` (27 points)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Pointbuy { scores: Vec<String> },
    /// Player assigns pool numbers: `str=15 dex=14 ...`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Assign { scores: Vec<String> },
    /// Player-chosen increases: `str=2 con=1`, or `none`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Asi { values: Vec<String> },
    /// Record a choice: ruleset|adventure|species|class|level|subclass|fighting-style|masteries|background|background-equipment|skills|background-skills|languages|tools|feats|class-equipment|armor|shield|equipment|spells|name|traits|ideals|bonds|flaws|alignment
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Set { field: String, value: Vec<String> },
    /// Check the character against the ruleset
    Validate,
    /// Write Characters/<name>.md (sheet + combat yaml in sync)
    ///
    /// Refuses to overwrite an existing Characters/<id>.md for the same name
    /// unless `--overwrite` is given (a second PC with the same name would
    /// otherwise silently replace a confirmed character).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Sheet {
        #[arg(long, default_value = "玩家")]
        player: String,
        /// Replace an existing sheet for the same character id
        #[arg(long)]
        overwrite: bool,
    },
    /// Player confirmed the sheet: mark creation complete
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Confirm,
}

#[derive(Subcommand, Clone)]
pub(crate) enum DataCmd {
    /// Show which local data files are loaded and whether converted Markdown exists
    Status {
        #[arg(long, default_value = "5.5e-srd")]
        ruleset: String,
    },
    /// Build Rules/chargen/local/imported-<ruleset>.yaml from the converted paged Markdown (Rules/<edition>/<slug>/index/)
    Import {
        #[arg(long, default_value = "5.5e-srd")]
        ruleset: String,
    },
}

#[derive(Subcommand, Clone)]
pub(crate) enum NpcCmd {
    /// Generate random SRD companions (rolls logged when a save exists); DM adds name/backstory
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Random {
        #[arg(long)]
        ruleset: Option<String>,
        /// Default: the PC's level from this save's character creation (else 1).
        #[arg(long)]
        level: Option<i32>,
        #[arg(long, default_value_t = 1)]
        count: usize,
    },
    /// Write Characters/<name>.md (controller: dm) from draft N (after the player confirms) and add to party
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Sheet {
        draft: usize,
        #[arg(long)]
        name: String,
        #[arg(long)]
        personality: Option<String>,
    },
}

#[derive(Subcommand, Clone)]
pub(crate) enum AdvancementCmd {
    /// Check character identity bindings and preview the append-only change.
    IdentityPreview {
        #[arg(long)]
        json: bool,
        /// Preview the next level of one player character, by exact ID or name.
        #[arg(long, value_name = "CHARACTER")]
        level_up: Option<String>,
        /// Validate one explicitly selected opportunity (exact id from the preview).
        #[arg(long, value_name = "OPPORTUNITY", requires = "level_up")]
        select_opportunity: Option<String>,
        /// Feat candidate by exact catalog id; pair with --select-source when
        /// the feat is not in the authorized catalog.
        #[arg(
            long,
            value_name = "FEAT",
            requires = "select_opportunity",
            conflicts_with = "select_abilities"
        )]
        select_feat: Option<String>,
        /// Ability-increase candidate, e.g. `str+2` or `str+1,dex+1` (exactly +2).
        #[arg(
            long,
            value_name = "SPEC",
            requires = "select_opportunity",
            conflicts_with = "select_feat"
        )]
        select_abilities: Option<String>,
        /// Declared source pack id for an unrecognized feat candidate.
        #[arg(long, value_name = "SOURCE", requires = "select_feat")]
        select_source: Option<String>,
        /// Separate DM confirmation with a non-empty auditable basis for
        /// unknown conditions; it never substitutes the player selection.
        #[arg(long, value_name = "BASIS", requires = "select_opportunity")]
        dm_confirm: Option<String>,
        /// After the selection validates, also compute the read-only derived
        /// candidate (reliable provenance only); writes nothing.
        #[arg(long, requires = "select_opportunity")]
        derive: bool,
    },
    /// Submit one player-explicit advancement through the D protocol (ADV-P1-10)
    ///
    /// 提交把一次玩家显式选择经 D 协议恰好应用一次：先在准入的本地 Linux ext4
    /// 上复查协议、schema 11、身份绑定、遭遇门与 XP/里程碑资格，重新执行
    /// 只读链（预览 → 选择 → 派生），并要求 `--preview-id` 与只读 `--derive`
    /// 报告输出的提交绑定摘要一致；任何变化、过期摘要、无绑定或不可知都拒绝
    /// 且不写任何文件。SAVE 锁由 D 协议自身取得并在锁内复核；失败输出已写
    /// 阶段、备份与证据位置；恢复走 `talkdnd advancement recover`。
    Submit {
        /// Preview the next level of one player character, by exact ID or name.
        #[arg(long, value_name = "CHARACTER")]
        level_up: String,
        /// Validate one explicitly selected opportunity (exact id from the preview).
        #[arg(long, value_name = "OPPORTUNITY")]
        select_opportunity: String,
        /// Feat candidate by exact catalog id; pair with --select-source when
        /// the feat is not in the authorized catalog.
        #[arg(
            long,
            value_name = "FEAT",
            requires = "select_opportunity",
            conflicts_with = "select_abilities"
        )]
        select_feat: Option<String>,
        /// Ability-increase candidate, e.g. `str+2` or `str+1,dex+1` (exactly +2).
        #[arg(
            long,
            value_name = "SPEC",
            requires = "select_opportunity",
            conflicts_with = "select_feat"
        )]
        select_abilities: Option<String>,
        /// Declared source pack id for an unrecognized feat candidate.
        #[arg(long, value_name = "SOURCE", requires = "select_feat")]
        select_source: Option<String>,
        /// Separate DM confirmation with a non-empty auditable basis for
        /// unknown conditions; it never substitutes the player selection.
        #[arg(long, value_name = "BASIS", requires = "select_opportunity")]
        dm_confirm: Option<String>,
        /// The submission binding digest from the read-only `--derive` report
        /// the player reviewed; a stale digest is refused.
        #[arg(long, value_name = "DIGEST")]
        preview_id: String,
        /// Milestone level-up for a major story beat (raises XP to the floor).
        #[arg(long, requires = "reason")]
        milestone: bool,
        /// The story reason for a milestone level-up (audited, deduplicated).
        #[arg(long, value_name = "REASON", requires = "milestone")]
        reason: Option<String>,
    },
    /// Inspect or explicitly recover an unfinished advancement operation
    ///
    /// 不带 `--choice` 时只读检查未完成的成长操作（不建立证据、不写目标）。
    /// 带 `--choice rollback|continue --confirm` 时先保护当前树并建立恢复
    /// 工作证据，再由人显式选择回滚到前像或继续到目标；绝不自动续跑或重放。
    /// 确认恢复只在准入的本地 Linux ext4 上执行；未准入环境拒绝写入。
    Recover {
        /// The explicit human choice: `rollback` (回滚到前像) or `continue`
        /// (继续到目标).
        #[arg(long, value_name = "CHOICE")]
        choice: Option<String>,
        /// Freshly confirm the choice for this invocation; a stored choice is
        /// evidence, never authorization.
        #[arg(long, requires = "choice")]
        confirm: bool,
    },
}
