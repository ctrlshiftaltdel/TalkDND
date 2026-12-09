//! TalkDND play helper. Mechanical, non-LLM steps for the AI DM:
//! resume digest, new save skeleton, character creation, random companions,
//! checkpoints and log entries. All dice go through combat-sim's engine.
//!
//! The only `unsafe` in this crate lives in the private metadata platform
//! adapter (`advancement_backup_metadata/platform.rs`), which re-allows the lint
//! for itself; every other module stays free of raw pointers and FFI.
#![deny(unsafe_code)]

pub mod advancement_admission;
mod advancement_backup_metadata;
pub mod advancement_commit;
mod advancement_derivation;
mod advancement_identity;
pub mod advancement_inner_lock;
pub mod advancement_lock;
mod advancement_preview;
pub mod advancement_recovery;
mod advancement_selection;
pub mod advancement_sidecar;
pub mod advancement_submit;
pub mod advancement_validation;
pub mod adventure;
pub mod audit;
pub mod bookindex;
pub mod chargen;
pub mod charsheet;
pub mod check;
pub mod checkpoint;
pub mod classdata;
pub mod clocks;
pub mod data;
pub mod diff;
pub mod entity;
pub mod graph;
pub mod handout;
pub mod identify;
pub mod identity_diag;
pub mod knowledge;
pub mod known;
pub mod library;
pub mod memory;
pub mod migrate;
pub mod npc;
pub mod options;
pub mod oracle;
pub mod original;
pub mod progress;
pub mod reveal;
pub mod rolls;
pub mod sandbox;
pub mod save;
pub mod savedb;
pub mod secret;
pub mod service;
pub mod settings;
pub mod start;
pub mod supplies;
pub mod travel;
pub mod update;
pub mod worldtime;

use anyhow::{bail, Context, Result};
use chargen::Creation;
use clap::{Parser, Subcommand};
use combat_sim::content::loader::Ruleset;
use combat_sim::dice::{seeded_rng, step_rng, DiceRng};
use combat_sim::fsutil::atomic_write;
use std::ffi::OsString;
use std::fs;
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};

// The local `advancement_lock` module re-exports the shared SAVE lock
// primitive. The shared crate of the same name also owns the control-file
// names and the transition gate both CLIs consult. Alias the crate so the
// two never get confused. rustfmt must not drop the leading `::`.
#[rustfmt::skip]
use ::advancement_lock as gate;

#[derive(Parser)]
#[command(
    name = "talkdnd",
    version,
    about = "TalkDND play helper (finds its play folder from bin/.., TALKDND_ROOT or --root)",
    after_help = gate::REFUSAL_HELP
)]
struct Cli {
    /// Play folder (default: TALKDND_ROOT, else the folder above bin/, else found from the current directory)
    #[arg(long, global = true)]
    root: Option<PathBuf>,
    /// Save slot (default: newest)
    #[arg(long, global = true)]
    save: Option<String>,
    /// Reproducible dice for tests only. Never use in play.
    #[arg(long, global = true, hide = true)]
    seed: Option<u64>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand, Clone)]
enum CheckSubCmd {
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
struct CheckArgs {
    #[command(subcommand)]
    cmd: Option<CheckSubCmd>,
    /// Character id or name (Characters/: PCs and companions; NPCs/: story NPCs)
    #[arg(requires = "what")]
    who: Option<String>,
    /// Skill id (perception), ability (wis), save:<ability>, init or tool:<name>
    what: Option<String>,
    /// Ability for tool checks (str|dex|con|int|wis|cha); required by
    /// tool:<name>, rejected for every other check
    #[arg(long)]
    ability: Option<String>,
    #[arg(long)]
    dc: Option<i32>,
    #[arg(long)]
    adv: bool,
    #[arg(long)]
    dis: bool,
    /// Extra dice or bonus, e.g. 1d4 (guidance) or +2
    #[arg(long, allow_hyphen_values = true)]
    extra: Option<String>,
    /// 2024 Influence: NPC attitude (friendly|indifferent|hostile)
    #[arg(long, conflicts_with = "npc")]
    attitude: Option<String>,
    /// 2024 Influence: read attitude from a public NPC entity id or name
    #[arg(long, conflicts_with = "attitude")]
    npc: Option<String>,
}

#[derive(Subcommand, Clone)]
enum Cmd {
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
        /// Class id when the sheet does not say (e.g. rogue)
        #[arg(long)]
        class: Option<String>,
        /// Milestone level for a major story beat: no XP check; XP is raised to the new level's threshold
        #[arg(long, requires = "reason")]
        milestone: bool,
        /// The story event (required with --milestone; one level per event per character)
        #[arg(long)]
        reason: Option<String>,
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
enum LibraryCmd {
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
enum IntegrityCmd {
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
enum HandoutCmd {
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
enum OriginalCmd {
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
enum OriginalPremiseCmd {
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
enum AdventureCmd {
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
enum SecretCmd {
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
enum SettingsCmd {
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
enum RevealCmd {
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
enum XpCmd {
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
struct Coins {
    #[arg(long, default_value_t = 0)]
    pp: i64,
    #[arg(long, default_value_t = 0)]
    gp: i64,
    #[arg(long, default_value_t = 0)]
    ep: i64,
    #[arg(long, default_value_t = 0)]
    sp: i64,
    #[arg(long, default_value_t = 0)]
    cp: i64,
}

impl Coins {
    fn total(&self) -> Result<i64> {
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
enum LootCmd {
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
enum ChargenCmd {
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
enum DataCmd {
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
enum NpcCmd {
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
enum AdvancementCmd {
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

/// Translate the CLI knowledge subcommand into a service request.
fn knowledge_request(cmd: knowledge::Cmd) -> service::KnowledgeRequest {
    let query = match cmd {
        knowledge::Cmd::Search {
            query,
            scope,
            limit,
            include_hidden,
        } => service::KnowledgeQuery::Search {
            query: query.join(" "),
            scope: scope.into(),
            limit,
            include_hidden,
        },
        knowledge::Cmd::Get { id, include_hidden } => {
            service::KnowledgeQuery::Get { id, include_hidden }
        }
        knowledge::Cmd::Cite { id } => service::KnowledgeQuery::Cite { id },
        knowledge::Cmd::Context { key } => service::KnowledgeQuery::Context { key },
        knowledge::Cmd::Related { id, depth } => service::KnowledgeQuery::Related { id, depth },
    };
    service::KnowledgeRequest { query }
}

/// Transition gate (ADV-P1-1pre): the writer-registry row for this invocation.
///
/// The registry lives in the shared `advancement-lock` crate so both CLIs use
/// one list; this match is exhaustive over `Cmd`, so a new command cannot be
/// added without classifying it here.
fn gate_entry(cli: &Cli) -> &'static str {
    match &cli.cmd {
        Cmd::Start { .. } => "talkdnd:start",
        Cmd::New { .. } => "talkdnd:new",
        Cmd::Migrate { dry_run, .. } => {
            if *dry_run {
                "talkdnd:migrate-dry-run"
            } else {
                "talkdnd:migrate"
            }
        }
        Cmd::Advancement {
            cmd: AdvancementCmd::IdentityPreview { .. },
        } => "talkdnd:advancement-identity-preview",
        // ADV-P1-10: the submit entry publishes exactly the registered
        // level-up target set through the D protocol, which takes SAVE
        // itself (like the confirmed identity migration) and re-checks the
        // state with `check_writable`; the shared registry's level-up row
        // carries the same targets and adopted class. Recovery is the
        // restore-family row for the same reason. Neither entry ever runs
        // without the D protocol's own SAVE ordering.
        Cmd::Advancement {
            cmd: AdvancementCmd::Submit { .. },
        } => "talkdnd:level-up",
        Cmd::Advancement {
            cmd: AdvancementCmd::Recover { .. },
        } => "talkdnd:checkpoint-restore",
        Cmd::Chargen { cmd } => match cmd {
            ChargenCmd::Status => "talkdnd:chargen-status",
            ChargenCmd::Validate => "talkdnd:chargen-validate",
            ChargenCmd::Sheet { .. } => "talkdnd:chargen-sheet",
            ChargenCmd::Confirm => "talkdnd:chargen-confirm",
            ChargenCmd::Roll
            | ChargenCmd::Array
            | ChargenCmd::Pointbuy { .. }
            | ChargenCmd::Assign { .. }
            | ChargenCmd::Asi { .. }
            | ChargenCmd::Set { .. } => "talkdnd:chargen-state",
        },
        Cmd::Companion { cmd } | Cmd::Npc { cmd } => match cmd {
            NpcCmd::Random { .. } => "talkdnd:companion-random",
            NpcCmd::Sheet { .. } => "talkdnd:companion-sheet",
        },
        Cmd::Check(args) => match &args.cmd {
            Some(CheckSubCmd::Group { .. }) => "talkdnd:check-group",
            Some(CheckSubCmd::Passive { .. }) => "talkdnd:check-passive",
            Some(CheckSubCmd::Hazard { .. }) => "talkdnd:check-hazard",
            None => "talkdnd:check",
        },
        Cmd::Checkpoint { cmd, .. } => match cmd {
            None => "talkdnd:checkpoint-text",
            Some(checkpoint::Cmd::Snapshot { .. }) => "talkdnd:checkpoint-snapshot",
            Some(checkpoint::Cmd::Restore { .. }) => "talkdnd:checkpoint-restore",
            Some(checkpoint::Cmd::List { .. } | checkpoint::Cmd::Show { .. }) => {
                "talkdnd:checkpoint-read"
            }
        },
        Cmd::Snapshot { .. } => "talkdnd:snapshot-diff",
        Cmd::Log { text } => {
            if text.first().is_some_and(|word| word == "rolls") {
                "talkdnd:log-rolls"
            } else {
                "talkdnd:log"
            }
        }
        Cmd::Memory { cmd } => match cmd {
            memory::Cmd::List { .. } => "talkdnd:memory-list",
            memory::Cmd::Add { .. } | memory::Cmd::Remove { .. } => "talkdnd:memory-write",
        },
        Cmd::Entity { cmd } => match cmd.as_ref() {
            entity::Cmd::List { .. } | entity::Cmd::Show { .. } => "talkdnd:entity-read",
            entity::Cmd::Add { .. }
            | entity::Cmd::Rename { .. }
            | entity::Cmd::Retire { .. }
            | entity::Cmd::Attitude { .. } => "talkdnd:entity-write",
        },
        Cmd::Relation { cmd } => match cmd.as_ref() {
            graph::Cmd::List { .. } | graph::Cmd::Show { .. } | graph::Cmd::Context { .. } => {
                "talkdnd:relation-read"
            }
            graph::Cmd::Add { .. } | graph::Cmd::End { .. } => "talkdnd:relation-write",
        },
        Cmd::Time { cmd } => match cmd.as_ref() {
            worldtime::Cmd::Show => "talkdnd:time-read",
            worldtime::Cmd::Casting {
                cmd: worldtime::CastingCmd::Status,
            } => "talkdnd:time-read",
            worldtime::Cmd::Casting { .. } => "talkdnd:time-write",
            worldtime::Cmd::Event { cmd } => match cmd {
                worldtime::EventCmd::List { .. } => "talkdnd:time-read",
                worldtime::EventCmd::Add { .. }
                | worldtime::EventCmd::Done { .. }
                | worldtime::EventCmd::Skip { .. } => "talkdnd:time-write",
            },
            worldtime::Cmd::Enable
            | worldtime::Cmd::Disable
            | worldtime::Cmd::Set { .. }
            | worldtime::Cmd::Advance { .. } => "talkdnd:time-write",
        },
        Cmd::Travel { cmd } => match cmd.as_ref() {
            travel::Cmd::Plan { .. } => "talkdnd:time-read",
            travel::Cmd::Commit { .. } => "talkdnd:time-write",
        },
        Cmd::Oracle { .. } => "talkdnd:oracle",
        Cmd::Library { .. } => "talkdnd:library",
        Cmd::Data { cmd } => match cmd {
            DataCmd::Status { .. } => "talkdnd:data-status",
            DataCmd::Import { .. } => "talkdnd:data-import",
        },
        Cmd::Xp { cmd } => match cmd {
            XpCmd::Add { .. } => "talkdnd:xp-add",
            XpCmd::Show => "talkdnd:xp-show",
        },
        Cmd::LevelUp { .. } => "talkdnd:level-up",
        Cmd::Loot { cmd } => match cmd {
            LootCmd::Show => "talkdnd:loot-show",
            LootCmd::Add { .. } | LootCmd::Spend { .. } | LootCmd::Give { .. } | LootCmd::Split => {
                "talkdnd:loot"
            }
        },
        Cmd::Integrity { cmd } => match cmd {
            IntegrityCmd::Status => "talkdnd:integrity-status",
            IntegrityCmd::Accept { .. } => "talkdnd:integrity-accept",
        },
        Cmd::Original { cmd } => match cmd {
            OriginalCmd::Add { .. } => "talkdnd:original-add",
            OriginalCmd::Plan => "talkdnd:original-plan",
            OriginalCmd::Branch { .. }
            | OriginalCmd::Premise { .. }
            | OriginalCmd::Detach { .. } => "talkdnd:original-mode",
            OriginalCmd::List | OriginalCmd::Status => "talkdnd:original-read",
        },
        Cmd::Adventure { cmd } => match cmd {
            AdventureCmd::Index { cmd } => match cmd {
                bookindex::Cmd::Build { .. } => "talkdnd:adventure-index-build",
                bookindex::Cmd::Show { .. } | bookindex::Cmd::Search { .. } => {
                    "talkdnd:adventure-index-read"
                }
            },
            AdventureCmd::Search { .. } => "talkdnd:adventure-search",
            // `--list` only prints headings and returns before the log write,
            // even when `--reason` is present; only a real section read that
            // is ahead of progress or DM-only appends a log line.
            AdventureCmd::Section { list, reason, .. } => {
                if !*list && reason.is_some() {
                    "talkdnd:adventure-section-write"
                } else {
                    "talkdnd:adventure-section-read"
                }
            }
        },
        Cmd::Known => "talkdnd:known",
        Cmd::Knowledge { .. } => "talkdnd:knowledge",
        Cmd::Scene { .. } => "talkdnd:scene",
        Cmd::Secret { cmd } => match cmd {
            SecretCmd::Add { .. } | SecretCmd::Remove { .. } => "talkdnd:secret-write",
            SecretCmd::List => "talkdnd:secret-list",
            SecretCmd::Scan { .. } => "talkdnd:secret-scan",
            SecretCmd::Import { apply, .. } => {
                if *apply {
                    "talkdnd:secret-import-apply"
                } else {
                    "talkdnd:secret-import-dry-run"
                }
            }
        },
        Cmd::Guard { .. } => "talkdnd:guard",
        Cmd::Identify { .. } => "talkdnd:identify",
        Cmd::Settings { cmd } => match cmd {
            None => "talkdnd:settings-read",
            Some(SettingsCmd::Dice { value: None }) => "talkdnd:settings-read",
            Some(SettingsCmd::Dice { value: Some(_) }) => "talkdnd:settings-dice",
            Some(SettingsCmd::Style { cmd }) => match cmd {
                memory::StyleCmd::Show => "talkdnd:settings-style-read",
                memory::StyleCmd::Set { .. } => "talkdnd:settings-style-write",
            },
            Some(SettingsCmd::Automation { cmd }) => match cmd {
                None => "talkdnd:settings-read",
                Some(settings::AutomationCmd::Show { .. }) => "talkdnd:settings-read",
                Some(
                    settings::AutomationCmd::Set { .. } | settings::AutomationCmd::Reset { .. },
                ) => "talkdnd:settings-automation-write",
            },
            Some(SettingsCmd::Hardness { cmd }) => match cmd {
                None => "talkdnd:settings-read",
                Some(settings::HardnessCmd::Show { .. }) => "talkdnd:settings-read",
                Some(settings::HardnessCmd::Set { .. } | settings::HardnessCmd::Reset { .. }) => {
                    "talkdnd:settings-hardness-write"
                }
            },
            Some(SettingsCmd::Tone { cmd }) => match cmd {
                None => "talkdnd:settings-read",
                Some(settings::ToneCmd::Show) => "talkdnd:settings-read",
                Some(settings::ToneCmd::Set { .. } | settings::ToneCmd::Boundary { .. }) => {
                    "talkdnd:settings-tone-write"
                }
            },
            Some(SettingsCmd::OptionalRules(args)) if args.has_writes() => {
                "talkdnd:settings-optional-rules"
            }
            Some(SettingsCmd::OptionalRules(_)) => "talkdnd:settings-read",
        },
        Cmd::Sandbox { cmd } => match cmd {
            sandbox::Cmd::Show
            | sandbox::Cmd::Fact {
                cmd: sandbox::FactCmd::List,
            } => "talkdnd:sandbox-read",
            sandbox::Cmd::Init { .. }
            | sandbox::Cmd::Poi { .. }
            | sandbox::Cmd::Fact {
                cmd: sandbox::FactCmd::Add { .. },
            } => "talkdnd:sandbox-write",
        },
        Cmd::Clock { cmd } => match cmd {
            clocks::Cmd::List { .. } | clocks::Cmd::Show { .. } => "talkdnd:clock-read",
            clocks::Cmd::Add { .. } | clocks::Cmd::Tick { .. } | clocks::Cmd::Resolve { .. } => {
                "talkdnd:clock-write"
            }
        },
        Cmd::Supplies { cmd } => match cmd {
            supplies::SuppliesCmd::Show { .. } => "talkdnd:supplies-show",
            supplies::SuppliesCmd::Set { .. }
            | supplies::SuppliesCmd::Use { .. }
            | supplies::SuppliesCmd::Attune { .. }
            | supplies::SuppliesCmd::Unattune { .. } => "talkdnd:supplies-write",
        },
        Cmd::Downtime { cmd } => match cmd {
            supplies::DowntimeCmd::List { .. } => "talkdnd:downtime-list",
            supplies::DowntimeCmd::Log { .. } => "talkdnd:downtime-log",
        },
        Cmd::Db { cmd } => match cmd {
            savedb::Cmd::Status { .. }
            | savedb::Cmd::Verify { .. }
            | savedb::Cmd::Search { .. }
            | savedb::Cmd::Query { .. }
            | savedb::Cmd::ExportYaml { out: Some(_), .. } => "talkdnd:db-read",
            savedb::Cmd::Rebuild { .. } => "talkdnd:db-rebuild",
            savedb::Cmd::ImportYaml { .. } => "talkdnd:db-import",
            savedb::Cmd::ExportYaml { out: None, .. } => "talkdnd:db-export",
        },
        Cmd::Reveal { cmd } => match cmd {
            RevealCmd::Add { .. } => "talkdnd:reveal-add",
            RevealCmd::List { .. } | RevealCmd::Check { .. } => "talkdnd:reveal-read",
        },
        Cmd::Handout { cmd, .. } => match cmd {
            HandoutCmd::Show { .. } => "talkdnd:handout-show",
            // `--dm` builds and writes the book registry when it is missing;
            // the player view only reads the save's shown list.
            HandoutCmd::List { dm: true } => "talkdnd:handout-list-dm",
            HandoutCmd::List { dm: false } => "talkdnd:handout-list",
            HandoutCmd::Build => "talkdnd:handout-build",
            HandoutCmd::Mark { .. } => "talkdnd:handout-mark",
        },
        Cmd::Char { op, .. } => match op {
            None => "talkdnd:char",
            Some(charsheet::Op::Spells { cmd, .. }) => match cmd {
                None | Some(charsheet::SpellsCmd::Show { .. }) => "talkdnd:char-spells-read",
                Some(
                    charsheet::SpellsCmd::Adopt { .. }
                    | charsheet::SpellsCmd::Sync { .. }
                    | charsheet::SpellsCmd::Terrain { .. },
                ) => "talkdnd:char",
            },
            Some(_) => "talkdnd:char",
        },
        Cmd::Options { .. } => "talkdnd:options",
    }
}

/// The `--book` folders `adventure index build` will write `structured.json`
/// into. Mirrors `bookindex::index_dirs` (that function is private and its
/// module is only cleared for help text this round), so the gate checks the
/// same targets the command resolves.
fn bookindex_targets(root: &Path, save: &Path, book: Option<&str>) -> Vec<PathBuf> {
    let want = match book {
        Some(book) => book.to_string(),
        None => match start::adventure_slug(save) {
            Some(slug) => slug,
            None => return Vec::new(),
        },
    };
    // A path to an index folder or to a book folder, tried exactly like the
    // command: working-directory-relative first, then root-relative.
    for candidate in [PathBuf::from(&want), root.join(&want)] {
        if candidate.join("index.json").is_file() {
            return vec![candidate];
        }
        let dirs = library::book_indexes(&candidate);
        if !dirs.is_empty() {
            return dirs;
        }
    }
    // A book name: this save's Adventures first, then both rulesets.
    let mut out = library::adventure_indexes(root, &want);
    if book.is_some() {
        let mut rules: Vec<(u8, usize, PathBuf)> = Vec::new();
        for (edition, ruleset) in library::EDITIONS.iter().enumerate() {
            for (key, dir) in library::category_indexes(&root.join("Rules").join(ruleset)) {
                if let Some(rank) = library::key_rank(&key, &want) {
                    rules.push((rank, edition, dir));
                }
            }
        }
        rules.sort();
        out.extend(rules.into_iter().map(|(_, _, dir)| dir));
    }
    out
}

/// Write targets a command can reach **outside** the selected save, or
/// through a symlink inside it.
///
/// `adventure index build --book` and `handout [--book] build|mark` write into
/// a book folder that may belong to another save; the gate must check each of
/// them, not only the selected save. A resolution error means the command
/// cannot write at all (it reports its own error), so there is nothing to
/// check.
///
/// Commands that append the latest session log or `rolls.log` must also
/// check those concrete files: the selected save may have no control file,
/// while a symlink there lands in another save that has adopted the protocol.
/// The paths come from the same helpers the write path uses
/// ([`save::latest_log`], [`rolls::FILE`]).
fn extra_write_targets(root: &Path, cli: &Cli, save: &Path) -> Vec<PathBuf> {
    let mut targets = match &cli.cmd {
        Cmd::Adventure {
            cmd:
                AdventureCmd::Index {
                    cmd: bookindex::Cmd::Build { book },
                },
        } => bookindex_targets(root, save, book.as_deref()),
        Cmd::Handout {
            book,
            cmd:
                HandoutCmd::Show { .. }
                | HandoutCmd::List { dm: true }
                | HandoutCmd::Build
                | HandoutCmd::Mark { .. },
        } => handout::book_dirs(root, save, book.as_deref()).unwrap_or_default(),
        _ => Vec::new(),
    };
    if let Some(writer) = gate::writer(gate_entry(cli)) {
        if matches!(
            writer.class,
            gate::Class::UnadoptedWrite | gate::Class::AdoptedWrite
        ) {
            if writer_lists(writer.targets, "Sessions/*.md") {
                if let Some(log) = save::latest_log(save) {
                    targets.push(log);
                }
            }
            if writer_lists(writer.targets, "rolls.log") {
                targets.push(save.join(rolls::FILE));
            }
        }
    }
    targets
}

fn writer_lists(targets: &str, name: &str) -> bool {
    targets.split(',').any(|item| item.trim() == name)
}

pub fn run<I: IntoIterator<Item = OsString>>(args: I) -> Result<()> {
    // The clap command tree is large in debug builds and the Windows main
    // thread has a 1 MiB stack. Parse and dispatch on a thread with headroom so
    // every subcommand starts reliably on every platform.
    let args: Vec<OsString> = args.into_iter().collect();
    let handle = std::thread::Builder::new()
        .name("talkdnd-cli".to_string())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || run_cli(args))
        .context("start talkdnd CLI thread")?;
    match handle.join() {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

fn run_cli(args: Vec<OsString>) -> Result<()> {
    let cli = Cli::parse_from(args);
    let root = save::find_root(cli.root.as_deref())?;
    let stage = if combat_sim::playtest::enabled() {
        playtest_stage(&cli.cmd)
    } else {
        None
    };
    let mut created = None;
    let started = stage.map(|_| std::time::Instant::now());
    let result = run_game(&root, &cli, &mut created);
    if let (Some(stage), Some(started)) = (stage, started) {
        let elapsed = started.elapsed();
        let selected = if stage == combat_sim::playtest::Stage::NewGame {
            created
        } else {
            save::resolve_slot(&root, cli.save.as_deref()).ok()
        };
        let ruleset = selected
            .as_deref()
            .and_then(combat_sim::playtest::ruleset_for_save);
        combat_sim::playtest::observe(
            &root,
            stage,
            combat_sim::playtest::classify(&result, false),
            ruleset,
            elapsed,
        );
    }
    result
}

fn playtest_stage(cmd: &Cmd) -> Option<combat_sim::playtest::Stage> {
    use combat_sim::playtest::Stage;
    match cmd {
        Cmd::New { .. } => Some(Stage::NewGame),
        Cmd::Start { .. } => Some(Stage::Resume),
        Cmd::Checkpoint {
            cmd: Some(checkpoint::Cmd::Snapshot { .. }),
            ..
        } => Some(Stage::CheckpointSnapshot),
        Cmd::Checkpoint {
            cmd: Some(checkpoint::Cmd::Restore { .. }),
            ..
        } => Some(Stage::CheckpointRestore),
        _ => None,
    }
}

fn run_game(root: &Path, cli: &Cli, created: &mut Option<PathBuf>) -> Result<()> {
    // `start` writes user data as an adopted writer: the public service entry
    // takes the SAVE protection itself, so it runs before this CLI preflight
    // and the lock is never acquired twice.
    if let Cmd::Start { no_pdf2md } = &cli.cmd {
        let save = save::resolve_slot(root, cli.save.as_deref())?;
        let response = service::start_with_effects(
            root,
            &save,
            service::StartRequest {
                pdf2md: !*no_pdf2md,
            },
            &mut start::ProcessEffects::from_env(),
        )
        .map_err(service_start_error)?;
        print!("{}", response.digest);
        return Ok(());
    }
    // ADV-P1-1pre transition gate: a save that has adopted the advancement
    // protocol refuses every writer that has not been wired to it. This runs
    // before dispatch, so a refused command touches nothing.
    let gate_entry = gate_entry(cli);
    let gate_save = save::resolve_slot(root, cli.save.as_deref()).ok();
    gate::check_save(gate_save.as_deref(), gate_entry)?;
    // A command may also write outside the selected save: `--book` can point at
    // a folder that belongs to another save, so every such target is checked.
    if let Some(save) = gate_save.as_deref() {
        for target in extra_write_targets(root, cli, save) {
            gate::check_target(&target, gate_entry)?;
        }
    }
    let gate_class = gate::class_of(gate_entry);
    // A confirmed schema-10 identity migration is the D protocol's commit: it
    // opens SAVE itself after its own admission/preflight. Holding the ordinary
    // wrapper SAVE here would make the D `open` take a second descriptor on the
    // same lock and block until timeout, so this one path leaves SAVE to D. The
    // transition gate above still checked the writer class and save state; the
    // D `check_writable` re-checks the state before any write.
    let identity_migrate = match &cli.cmd {
        Cmd::Migrate {
            dry_run: false,
            confirm_binding,
        } if !confirm_binding.is_empty() => gate_save.as_deref().is_some_and(
            |s| matches!(migrate::detect(s), Ok(schema) if schema == migrate::CHAIN_SCHEMA),
        ),
        _ => false,
    };
    // ADV-P1-10: the advancement submit/recover entries are owned by the D
    // protocol the same way — it opens SAVE itself after its own admission
    // and protocol preflight. Holding the ordinary wrapper SAVE here would
    // make the D `open` take a second descriptor on the same lock and block
    // until timeout. The transition gate above still checked the writer
    // class; the D `check_writable` re-checks the state before any write.
    let d_commit = matches!(
        &cli.cmd,
        Cmd::Advancement {
            cmd: AdvancementCmd::Submit { .. } | AdvancementCmd::Recover { .. }
        }
    );
    // ADV-P1-1a / 1c / 1d: adopted writers take the SAVE lock before any
    // target write. The lock is held through dispatch and the post-command
    // audit (`audit::after_command`) and dropped only after that returns.
    // Group D (`log`, `check`, `integrity status` / `accept`) uses this same
    // hold; do not drop it earlier and do not open a second time. No auto-init.
    let save_locks = if gate_class == gate::Class::AdoptedWrite && !(identity_migrate || d_commit) {
        hold_adopted_save_locks(root, cli, gate_save.as_deref(), gate_entry)?
    } else {
        Vec::new()
    };
    let clock_lock = if !(identity_migrate || d_commit)
        && matches!(
            gate_class,
            gate::Class::AdoptedWrite | gate::Class::UnadoptedWrite
        )
        && matches!(
            cli.cmd,
            Cmd::Time { .. }
                | Cmd::Travel { .. }
                | Cmd::Char { .. }
                | Cmd::Chargen { .. }
                | Cmd::Companion { .. }
                | Cmd::Npc { .. }
                | Cmd::LevelUp { .. }
                | Cmd::Checkpoint {
                    cmd: Some(checkpoint::Cmd::Snapshot { .. } | checkpoint::Cmd::Restore { .. }),
                    ..
                }
                | Cmd::Migrate { dry_run: false, .. }
        ) {
        gate_save
            .as_deref()
            .map(combat_sim::campaign_time::lock_if_present)
            .transpose()?
            .flatten()
    } else {
        None
    };
    // The confirmed identity path runs these same refusal checks read-only and
    // leaves SAVE ordering to the D commit, which takes SAVE before it writes.
    if clock_lock.is_some() || identity_migrate {
        let world = worldtime::load(gate_save.as_deref().expect("clock has a save"))?;
        if let Some(clock) = &world.clock {
            let restores = matches!(
                cli.cmd,
                Cmd::Checkpoint {
                    cmd: Some(checkpoint::Cmd::Restore { .. }),
                    ..
                } | Cmd::Migrate { dry_run: false, .. }
            );
            if restores
                && clock
                    .casting
                    .casts
                    .values()
                    .any(|cast| cast.status == combat_sim::long_cast::CastStatus::Casting)
            {
                return Err(combat_sim::playtest::classified_error(
                    combat_sim::playtest::Outcome::Refused,
                    "finish or interrupt active long castings before restoring or migrating the save"
                        .to_string(),
                ));
            }
            if clock.casting.handoff.is_some()
                && matches!(
                    cli.cmd,
                    Cmd::Char { .. }
                        | Cmd::Chargen { .. }
                        | Cmd::Companion { .. }
                        | Cmd::Npc { .. }
                        | Cmd::LevelUp { .. }
                        | Cmd::Checkpoint {
                            cmd: Some(checkpoint::Cmd::Restore { .. }),
                            ..
                        }
                        | Cmd::Migrate { dry_run: false, .. }
                )
            {
                return Err(combat_sim::playtest::classified_error(
                    combat_sim::playtest::Outcome::Refused,
                    "reconcile the encounter clock before changing party or save data outside combat"
                        .to_string(),
                ));
            }
        }
    }
    let mut os = step_rng();
    let mut seeded = cli.seed.map(seeded_rng);
    let rng: &mut dyn DiceRng = match seeded.as_mut() {
        Some(r) => r,
        None => &mut os,
    };
    let tracked = match (gate_class, &cli.cmd) {
        // The same command classification applies to all saves. The outer
        // audit would write user data even on a clean save with an old date.
        (gate::Class::ReadOnly | gate::Class::ControlMetadata, _) => None,
        (
            _,
            Cmd::Start { .. }
            | Cmd::New { .. }
            | Cmd::Migrate { .. }
            | Cmd::Integrity { .. }
            | Cmd::Options { .. }
            | Cmd::Data { .. }
            | Cmd::Knowledge { .. }
            | Cmd::Library { .. }
            // The D commit publishes integrity.yaml itself; an outer audit
            // pass would double-book the same operation.
            | Cmd::Advancement {
                cmd: AdvancementCmd::Submit { .. } | AdvancementCmd::Recover { .. },
            },
        ) => None,
        _ => save::resolve_slot(root, cli.save.as_deref()).ok(),
    };
    let before = tracked.as_deref().map(combat_sim::integrity::snapshot);
    let result = dispatch(root, cli, rng, created);
    // Keep an existing `save.db` fresh after ledger/log writes while SAVE lock
    // is still held; never creates `save.db` on YAML-only saves.
    let result = if result.is_ok() {
        if let Some(s) = tracked.as_deref().filter(|p| p.is_dir()) {
            if matches!(
                cli.cmd,
                Cmd::Entity { .. }
                    | Cmd::Relation { .. }
                    | Cmd::Memory { .. }
                    | Cmd::Reveal { .. }
                    | Cmd::Original { .. }
                    | Cmd::Sandbox { .. }
                    | Cmd::Clock { .. }
                    | Cmd::Log { .. }
                    | Cmd::Time { .. }
                    | Cmd::Travel { .. }
                    | Cmd::Scene { .. }
                    | Cmd::Checkpoint { .. }
            ) {
                savedb::refresh_if_present(s).map(|_| ())
            } else {
                Ok(())
            }
        } else {
            Ok(())
        }
    } else {
        result
    };
    let result = if let (Some(s), Some(before)) = (tracked.as_deref(), before.as_ref()) {
        if s.is_dir() {
            match result {
                Ok(()) => audit::after_command(s, before),
                Err(err) => Err(err),
            }
        } else {
            result
        }
    } else {
        result
    };
    // Audit the save `new` actually created: inferring the newest slot would
    // pick a later-dated save that was never touched by this command.
    let result = if result.is_ok() {
        if let Some(dir) = created.as_deref() {
            audit::audit(dir).map(|_| ())
        } else {
            result
        }
    } else {
        result
    };
    // The SAVE lock is still held here. If the command (or its audit) failed
    // after the lock was taken, targets may already have been written: the
    // existing multi-file writes are not a transaction.
    let result = if result.is_err() && !save_locks.is_empty() {
        result.context("SAVE 锁已取得后命令失败，目标文件可能已被写入（本命令的多步写入不是事务）")
    } else {
        result
    };
    drop(save_locks);
    result
}

/// Acquire the SAVE lock on every protocol-enabled save this adopted entry
/// might write, in a stable path order, and prove each one is writable for
/// an ordinary (non-commit) writer. Failure is fail-closed: nothing has
/// been written yet.
fn hold_adopted_save_locks(
    root: &Path,
    cli: &Cli,
    selected: Option<&Path>,
    entry: &'static str,
) -> Result<Vec<advancement_lock::AdvancementLock>> {
    let mut dirs = Vec::new();
    if let Some(save) = selected {
        if gate::has_protocol(save) {
            dirs.push(save.to_path_buf());
        }
        for target in extra_write_targets(root, cli, save) {
            match gate::enclosing_protocol_dir(&target) {
                Ok(Some(dir)) => dirs.push(dir),
                Ok(None) => {}
                Err(err) => return Err(err.into()),
            }
        }
    }
    let mut unique = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for dir in dirs {
        let key = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if seen.insert(key) {
            unique.push(dir);
        }
    }
    unique.sort();
    let mut locks = Vec::with_capacity(unique.len());
    for dir in unique {
        locks.push(hold_ordinary_save_lock(root, &dir, entry)?);
    }
    Ok(locks)
}

fn hold_ordinary_save_lock(
    root: &Path,
    save_dir: &Path,
    entry: &'static str,
) -> Result<advancement_lock::AdvancementLock> {
    crate::service::guards::hold_ordinary_save_lock(root, save_dir, entry)
        .map_err(service_start_error)
}

/// Convert a typed service refusal back to the CLI's anyhow error, keeping the
/// `LockUnavailable` playtest outcome for lock timeouts.
fn service_start_error(error: crate::service::DomainError) -> anyhow::Error {
    match error {
        crate::service::DomainError::SaveLockUnavailable {
            detail,
            lock_timeout: true,
        } => combat_sim::playtest::classified_error(
            combat_sim::playtest::Outcome::LockUnavailable,
            detail,
        ),
        other => anyhow::anyhow!("{}", other.message()),
    }
}

fn print_audit(s: &Path) -> Result<()> {
    // `audit` requires SAVE already held on a protocol save, then takes the
    // integrity lock. Callers (`check` with no arguments, `integrity status`)
    // are AdoptedWrite, so `run` is still holding SAVE here.
    let r = audit::audit(s)?;
    if r.created {
        println!(
            "integrity: no manifest yet — created a baseline from the current files (old save)"
        );
    }
    if r.clean() {
        println!("integrity: OK — files match the last tool writes; value changes are all logged");
    } else {
        for l in r.lines() {
            println!("warning: {l}");
        }
    }
    Ok(())
}

fn dispatch(
    root: &Path,
    cli: &Cli,
    rng: &mut dyn DiceRng,
    created: &mut Option<PathBuf>,
) -> Result<()> {
    let root = root.to_path_buf();
    match cli.cmd.clone() {
        Cmd::Advancement {
            cmd:
                AdvancementCmd::IdentityPreview {
                    json,
                    level_up,
                    select_opportunity,
                    select_feat,
                    select_abilities,
                    select_source,
                    dm_confirm,
                    derive,
                },
        } => {
            let save = save::resolve_slot(&root, cli.save.as_deref())?;
            match (level_up.as_ref(), select_opportunity.as_ref()) {
                (Some(who), Some(opportunity)) => {
                    let args = advancement_selection::SelectionArgs {
                        opportunity,
                        feat: select_feat.as_deref(),
                        abilities: select_abilities.as_deref(),
                        declared_source: select_source.as_deref(),
                        dm_confirm: dm_confirm.as_deref(),
                    };
                    if derive {
                        advancement_derivation::run(&root, &save, who, json, args)?;
                    } else {
                        advancement_selection::run(&root, &save, who, json, args)?;
                    }
                }
                (Some(who), None) => {
                    if select_feat.is_some()
                        || select_abilities.is_some()
                        || select_source.is_some()
                        || dm_confirm.is_some()
                        || derive
                    {
                        anyhow::bail!("缺少玩家选择：请同时给出 --select-opportunity 与候选");
                    }
                    advancement_preview::run(&root, &save, who, json)?;
                }
                (None, _) => {
                    if select_opportunity.is_some()
                        || select_feat.is_some()
                        || select_abilities.is_some()
                        || select_source.is_some()
                        || dm_confirm.is_some()
                        || derive
                    {
                        anyhow::bail!("玩家选择需要 --level-up 指定要校验的角色");
                    }
                    advancement_identity::run(&save, json)?;
                }
            }
        }
        Cmd::Advancement {
            cmd:
                AdvancementCmd::Submit {
                    level_up,
                    select_opportunity,
                    select_feat,
                    select_abilities,
                    select_source,
                    dm_confirm,
                    preview_id,
                    milestone: _,
                    reason,
                },
        } => {
            let save = save::resolve_slot(&root, cli.save.as_deref())?;
            advancement_submit::submit(
                &root,
                &save,
                advancement_submit::SubmitArgs {
                    who: &level_up,
                    opportunity: &select_opportunity,
                    feat: select_feat.as_deref(),
                    abilities: select_abilities.as_deref(),
                    declared_source: select_source.as_deref(),
                    dm_confirm: dm_confirm.as_deref(),
                    preview_id: &preview_id,
                    milestone: reason.as_deref(),
                },
            )?;
        }
        Cmd::Advancement {
            cmd: AdvancementCmd::Recover { choice, confirm },
        } => {
            let save = save::resolve_slot(&root, cli.save.as_deref())?;
            advancement_submit::recover(
                &root,
                &save,
                advancement_submit::RecoverArgs {
                    choice: choice.as_deref(),
                    confirm,
                },
            )?;
        }
        Cmd::Char { who, op } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            for l in charsheet::run_with_seed(
                &s,
                &who,
                op.unwrap_or(charsheet::Op::Show),
                rng,
                cli.seed.is_some(),
            )? {
                println!("{l}");
            }
        }
        Cmd::Integrity { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            match cmd {
                IntegrityCmd::Status => print_audit(&s)?,
                IntegrityCmd::Accept { reason } => {
                    if reason.trim().is_empty() {
                        bail!("--reason is required");
                    }
                    for l in audit::accept(&s, &reason)? {
                        println!("{l}");
                    }
                }
            }
        }
        Cmd::Original { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let lines = match cmd {
                OriginalCmd::Add {
                    kind,
                    name,
                    rarity,
                    note,
                    hidden,
                    hook,
                } => original::add(
                    &s,
                    &original::New {
                        kind: &kind,
                        name: &name,
                        rarity: rarity.as_deref(),
                        note: &note,
                        hidden: &hidden,
                        player_hook: hook.is_some(),
                    },
                )?,
                OriginalCmd::List => original::list(&s)?,
                OriginalCmd::Status => original::status_lines(&s)?,
                OriginalCmd::Plan => vec![original::plan(&s)?],
                OriginalCmd::Branch { reason } => original::branch(&s, &reason)?,
                OriginalCmd::Premise { cmd } => match cmd {
                    OriginalPremiseCmd::Add { text, reason } => {
                        original::add_premise(&s, &text.join(" "), &reason)?
                    }
                },
                OriginalCmd::Detach { reason } => original::detach(&s, &reason)?,
            };
            for l in lines {
                println!("{l}");
            }
        }
        Cmd::Adventure { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let lines = match cmd {
                AdventureCmd::Index { cmd } => {
                    bookindex::run(&root, &s, cmd)?;
                    return Ok(());
                }
                AdventureCmd::Section {
                    query,
                    list,
                    reason,
                } => adventure::section(&root, &s, &query.join(" "), list, reason.as_deref())?,
                AdventureCmd::Search { query, limit } => {
                    adventure::search(&root, &s, &query.join(" "), limit)?
                }
            };
            for l in lines {
                println!("{l}");
            }
        }
        Cmd::Known => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let response = service::known(&s, service::KnownRequest { compact: false });
            for l in response.lines {
                println!("{l}");
            }
        }
        Cmd::Knowledge { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let response = service::knowledge(&root, &s, knowledge_request(cmd))?;
            for l in response.lines {
                println!("{l}");
            }
        }
        Cmd::Scene { name } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            for l in known::scene_change(&s, &name.join(" "))? {
                println!("{l}");
            }
        }
        Cmd::Secret { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let lines = match cmd {
                SecretCmd::Add {
                    term,
                    chapter,
                    note,
                } => vec![secret::add(&s, &term.join(" "), chapter, &note)?],
                SecretCmd::List => secret::list_lines(&s, &root),
                SecretCmd::Remove { term } => vec![secret::remove(&s, &term.join(" "))?],
                SecretCmd::Scan { from } => secret::scan_lines(&s, from.as_deref())?,
                SecretCmd::Import {
                    from,
                    apply,
                    dry_run: _,
                } => secret::import_lines(&s, &from, apply)?,
            };
            for l in lines {
                println!("{l}");
            }
        }
        Cmd::Guard { text } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let mut draft = text.join(" ");
            if draft.trim().is_empty() || draft.trim() == "-" {
                draft.clear();
                std::io::stdin().read_to_string(&mut draft)?;
            }
            if draft.trim().is_empty() {
                bail!("guard needs text as arguments or on stdin");
            }
            let hits = secret::guard_terms(&s, &root, &draft);
            if hits.is_empty() {
                println!("guard: clean（没有发现未揭示的秘密词）");
            } else {
                for h in &hits {
                    println!("{h}");
                }
                println!(
                    "guard: {} 个未揭示秘密词；改写为玩家已知的说法后再叙述",
                    hits.len()
                );
                std::process::exit(1);
            }
        }
        Cmd::Identify {
            thing,
            how,
            reason,
            appearance,
        } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let line = if let Some(pair) = appearance {
                if pair.len() != 2 {
                    bail!("--appearance needs <thing> \"<description>\"");
                }
                identify::set_appearance(&s, &pair[0], &pair[1])?
            } else {
                let thing = thing
                    .filter(|t| !t.trim().is_empty())
                    .ok_or_else(|| anyhow::anyhow!("identify needs a name or --appearance"))?;
                identify::identify(&s, &thing, &how, reason.as_deref())?
            };
            println!("{line}");
        }
        Cmd::Settings { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            match cmd {
                None => {
                    for l in settings::lines(&s)? {
                        println!("{l}");
                    }
                }
                Some(SettingsCmd::Dice { value }) => {
                    match settings::parse_dice(value.as_deref())? {
                        None => {
                            for l in settings::lines(&s)? {
                                println!("{l}");
                            }
                        }
                        Some(on) => {
                            for l in settings::set_dice(&root, &s, on, None)? {
                                println!("{l}");
                            }
                        }
                    }
                }
                Some(SettingsCmd::Style { cmd }) => memory::run_style(&root, &s, cmd)?,
                Some(SettingsCmd::Automation { cmd }) => match cmd {
                    Some(cmd) => settings::run_automation(&root, &s, cmd)?,
                    None => {
                        for l in settings::automation_lines(&s, None, None)? {
                            println!("{l}");
                        }
                    }
                },
                Some(SettingsCmd::Hardness { cmd }) => match cmd {
                    Some(cmd) => settings::run_hardness(&root, &s, cmd)?,
                    None => {
                        for l in settings::hardness_lines(&s, None, None)? {
                            println!("{l}");
                        }
                    }
                },
                Some(SettingsCmd::Tone { cmd }) => match cmd {
                    Some(cmd) => settings::run_tone(&root, &s, cmd)?,
                    None => {
                        for l in settings::tone_lines(&s)? {
                            println!("{l}");
                        }
                    }
                },
                Some(SettingsCmd::OptionalRules(args)) => {
                    settings::run_optional_rules(&root, &s, args)?;
                }
            }
        }
        Cmd::Sandbox { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            sandbox::run(&s, cmd)?;
        }
        Cmd::Clock { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            clocks::run(&s, cmd)?;
        }
        Cmd::Supplies { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            println!("{}", supplies::run_supplies(&s, cmd)?);
        }
        Cmd::Downtime { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            println!("{}", supplies::run_downtime(&s, cmd)?);
        }
        Cmd::Db { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            savedb::run(&root, &s, cmd)?;
        }
        Cmd::Reveal { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let lines = match cmd {
                RevealCmd::Add {
                    fact,
                    source,
                    tag,
                    original,
                } => {
                    if let Some(id) = original {
                        vec![reveal::add_original(
                            &s,
                            &id,
                            Some(&fact.join(" ")),
                            &source,
                        )?]
                    } else {
                        vec![reveal::add(&s, &fact.join(" "), &source, &tag)?]
                    }
                }
                RevealCmd::List { tag } => reveal::list(&s, tag.as_deref())?,
                RevealCmd::Check { term } => reveal::check(&s, &term.join(" "))?,
            };
            for l in lines {
                println!("{l}");
            }
        }
        Cmd::Handout { book, cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let b = book.as_deref();
            let lines = match cmd {
                HandoutCmd::Show { query, crop, png } => handout::show(
                    &root,
                    &s,
                    b,
                    &query.join(" "),
                    &handout::ShowOpts {
                        crop: crop.as_deref(),
                        png,
                    },
                )?,
                HandoutCmd::List { dm } => handout::list(&root, &s, b, dm)?,
                HandoutCmd::Build => handout::rebuild(&root, &s, b)?,
                HandoutCmd::Mark {
                    id,
                    player,
                    dm,
                    crop,
                    caption,
                    note,
                } => {
                    if !player && !dm {
                        bail!("--player or --dm");
                    }
                    vec![handout::mark(
                        &root,
                        &s,
                        b,
                        &id,
                        &handout::Mark {
                            player,
                            crop: crop.as_deref(),
                            caption: caption.as_deref(),
                            note: note.as_deref(),
                        },
                    )?]
                }
            };
            for l in lines {
                println!("{l}");
            }
        }
        Cmd::Start { .. } => {
            unreachable!("start is handled before the CLI preflight")
        }
        Cmd::Migrate {
            dry_run,
            confirm_binding,
        } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            // Parse the DM's confirmations before anything on the write path.
            // An invalid confirmation must fail closed without a checkpoint or
            // a ruleset mutation.
            let confirms = confirm_binding
                .iter()
                .map(|spec| advancement_sidecar::BindingConfirm::parse(spec))
                .collect::<Result<Vec<_>, _>>()?;
            // A confirmed schema-10 identity migration is owned by the D
            // protocol: it takes SAVE itself, verifies admission, backs up and
            // publishes. The ordinary migration's pre-write checkpoint lock
            // and `save::migrate_ruleset` mutation must not run first, or they
            // would touch the save before the confirmation/admission/preflight
            // gates. Ordinary `start` / `migrate` (no confirmations, or a
            // legacy chain below schema 10) keeps the old behaviour.
            let schema = migrate::detect(&s)?;
            // Owner decision (Issue #330 comment 7212185560): an explicit
            // confirmed invocation is only for the stable schema-10 preimages.
            // A save below that must finish the ordinary migration first,
            // because those writes (sheets, companions, ruleset) would
            // invalidate any digest the DM just reviewed. Refuse before the
            // ordinary pre-write checkpoint/ruleset step mutates anything.
            if !dry_run && !confirms.is_empty() && schema < migrate::CHAIN_SCHEMA {
                let chain = migrate::CHAIN_SCHEMA;
                bail!(
                    "带 --confirm-binding 的 schema 10→11 迁移只能用于 schema {chain} 存档（当前 schema {schema}）。请先运行 `talkdnd migrate`（不要带确认）完成普通迁移，再运行 `talkdnd migrate --dry-run` 只读核对 schema {chain} 的前像摘要并重新确认；本次未写入任何文件"
                );
            }
            let identity_only = !dry_run && !confirms.is_empty() && schema == migrate::CHAIN_SCHEMA;
            let _checkpoint = if dry_run || identity_only {
                None
            } else {
                Some(checkpoint::hold_lock(&s)?)
            };
            if !dry_run && !identity_only {
                if let Some(line) = save::migrate_ruleset(&s)? {
                    println!("{line}");
                }
            }
            let report = migrate::ensure_with_bindings(&s, &root, dry_run, &confirms)?;
            for line in report.lines() {
                println!("{line}");
            }
        }
        Cmd::New {
            ruleset,
            adventure,
            date,
            scope,
            ratio,
        } => *created = Some(new_save(&root, ruleset, adventure, date, scope, ratio)?),
        Cmd::Chargen { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            chargen_cmd(&s, cmd, rng, cli.seed.is_some())?
        }
        Cmd::Companion { cmd } => {
            npc_cmd(&root, cli.save.as_deref(), cmd, rng, cli.seed.is_some())?
        }
        Cmd::Npc { cmd } => {
            eprintln!(
                "note: `talkdnd npc` is now `talkdnd companion`; companions are written to Characters/ (controller: dm). NPCs/ is only for story NPCs."
            );
            npc_cmd(&root, cli.save.as_deref(), cmd, rng, cli.seed.is_some())?
        }
        Cmd::Check(args) => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            if let Some(sub) = args.cmd {
                match sub {
                    CheckSubCmd::Group {
                        what,
                        dc,
                        characters,
                        adv,
                        dis,
                        json,
                    } => {
                        let r = audit::audit(&s)?;
                        if !r.clean() {
                            eprintln!("warning: save audit found {} issue(s); run `talkdnd check` (no arguments) for details", r.issue_count());
                        }
                        let out = check::run_group(
                            &s,
                            &what,
                            dc,
                            characters.as_deref(),
                            adv,
                            dis,
                            json,
                            rng,
                            cli.seed.is_some(),
                        )?;
                        println!("{out}");
                    }
                    CheckSubCmd::Passive { characters, json } => {
                        let out = check::run_passive(&s, characters.as_deref(), json)?;
                        println!("{out}");
                    }
                    CheckSubCmd::Hazard {
                        hazard_name,
                        ability,
                        dc,
                        characters,
                        adv,
                        dis,
                        json,
                    } => {
                        let r = audit::audit(&s)?;
                        if !r.clean() {
                            eprintln!("warning: save audit found {} issue(s); run `talkdnd check` (no arguments) for details", r.issue_count());
                        }
                        let out = check::run_hazard(
                            &s,
                            &hazard_name,
                            &ability,
                            dc,
                            characters.as_deref(),
                            adv,
                            dis,
                            json,
                            rng,
                            cli.seed.is_some(),
                        )?;
                        println!("{out}");
                    }
                }
                return Ok(());
            }
            let (Some(who), Some(what)) = (args.who, args.what) else {
                return print_audit(&s);
            };
            let r = audit::audit(&s)?;
            if !r.clean() {
                eprintln!("warning: save audit found {} issue(s); run `talkdnd check` (no arguments) for details", r.issue_count());
            }
            let line = check::run(
                &s,
                &who,
                &what,
                args.ability.as_deref(),
                args.dc,
                args.adv,
                args.dis,
                args.extra.as_deref(),
                args.attitude.as_deref(),
                args.npc.as_deref(),
                rng,
                cli.seed.is_some(),
            )?;
            println!("{line}");
        }
        Cmd::Xp { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let lines = match cmd {
                XpCmd::Add {
                    amount,
                    difficulty,
                    category,
                    to,
                    reason,
                    again,
                } => progress::xp_add(
                    &s,
                    &progress::Award {
                        amount,
                        difficulty: difficulty.as_deref(),
                        category: &category,
                        to: &to,
                        reason: &reason,
                        again,
                    },
                )?,
                XpCmd::Show => progress::xp_show(&s)?,
            };
            for l in lines {
                println!("{l}");
            }
        }
        Cmd::LevelUp {
            who,
            hp,
            class,
            milestone,
            reason,
        } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let ms = if milestone { reason.as_deref() } else { None };
            let whos: Vec<String> = if who == "all" {
                start::party_ids(&s)
            } else {
                who.split(',').map(|w| w.trim().to_string()).collect()
            };
            for w in whos {
                let r = progress::level_up(
                    &s,
                    &root,
                    &w,
                    &hp,
                    class.as_deref(),
                    ms,
                    rng,
                    cli.seed.is_some(),
                )?;
                for l in r.lines {
                    println!("{l}");
                }
            }
        }
        Cmd::Loot { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let lines = match &cmd {
                LootCmd::Add {
                    items,
                    coins,
                    to,
                    reason,
                } => progress::loot(
                    &s,
                    progress::LootOp::Add {
                        to,
                        cp: coins.total()?,
                        items,
                    },
                    reason.as_deref(),
                )?,
                LootCmd::Spend {
                    items,
                    coins,
                    from,
                    reason,
                } => progress::loot(
                    &s,
                    progress::LootOp::Spend {
                        from,
                        cp: coins.total()?,
                        items,
                    },
                    reason.as_deref(),
                )?,
                LootCmd::Give {
                    items,
                    coins,
                    from,
                    to,
                } => progress::loot(
                    &s,
                    progress::LootOp::Give {
                        from,
                        to,
                        cp: coins.total()?,
                        items,
                    },
                    None,
                )?,
                LootCmd::Split => progress::loot(&s, progress::LootOp::Split, None)?,
                LootCmd::Show => progress::loot_show(&s)?,
            };
            for l in lines {
                println!("{l}");
            }
        }
        Cmd::Checkpoint { cmd, text } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            if let Some(cmd) = cmd {
                checkpoint::run(&root, &s, cmd)?;
            } else {
                checkpoint::append(&root, &s, text)?;
            }
        }
        Cmd::Snapshot { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            diff::run(&root, &s, cmd)?
        }
        Cmd::Log { text } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            if text.first().is_some_and(|t| t == "rolls") {
                let mut last = None;
                let mut args = text.iter().skip(1);
                while let Some(a) = args.next() {
                    match a.as_str() {
                        "--last" | "-n" => {
                            let n = args
                                .next()
                                .ok_or_else(|| anyhow::anyhow!("--last needs a number"))?;
                            last = Some(n.parse::<usize>().context("--last must be a number")?);
                        }
                        other => bail!("unknown `log rolls` option `{other}`"),
                    }
                }
                for l in rolls::show(&s, last) {
                    println!("{l}");
                }
                return Ok(());
            }
            let body = text.join(" ");
            if body.trim().is_empty() {
                bail!("log text is empty");
            }
            let log = save::log_path(&s)?;
            let now = chrono::Local::now().format("%H:%M");
            save::append(&log, &format!("- [{now}] {}", body.trim()))?;
            println!("logged to {}", rel(&root, &log));
        }
        Cmd::Memory { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            memory::run(&root, &s, cmd)?
        }
        Cmd::Entity { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            entity::run(&root, &s, *cmd)?
        }
        Cmd::Relation { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            graph::run(&root, &s, *cmd)?
        }
        Cmd::Time { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            worldtime::run(&root, &s, *cmd)?
        }
        Cmd::Travel { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            travel::run(&root, &s, *cmd)?
        }
        Cmd::Oracle { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            oracle::run(&root, &s, cmd, rng)?
        }
        Cmd::Options { ruleset } => print_options(&ruleset)?,
        Cmd::Data { cmd } => data_cmd(&root, cmd)?,
        Cmd::Library {
            cmd: LibraryCmd::Tidy { dry_run },
        } => {
            for l in library::tidy(&root, dry_run)?.lines() {
                println!("{l}");
            }
        }
        Cmd::Library {
            cmd: LibraryCmd::Merge { book, dry_run },
        } => {
            for l in library::merge_parts(&root, &book, dry_run)?.lines() {
                println!("{l}");
            }
        }
        Cmd::Library {
            cmd: LibraryCmd::Scan,
        } => {
            let records = library::scan_and_register(&root)?;
            print_book_scan(&records);
        }
        Cmd::Library {
            cmd: LibraryCmd::Packs,
        } => {
            library::scan_and_register(&root)?;
            for status in library::pack_status(&root) {
                let state = match status.state {
                    library::PackState::Unlocked => "已解锁",
                    library::PackState::MissingBook => "未解锁（缺少书）",
                    library::PackState::MissingPack => "未解锁（缺少内容包）",
                    library::PackState::WrongEdition => "未解锁（版本不符）",
                    library::PackState::Ambiguous => "未解锁（识别不确定）",
                    library::PackState::Invalid => "内容包无效",
                };
                println!("{} — {state}：{}", status.id, status.detail);
                if let Some(f) = &status.file {
                    println!("  文件：`{f}`");
                }
            }
            println!("SRD：始终可用（5e SRD 与 5.5e SRD）");
        }
        Cmd::Library {
            cmd:
                LibraryCmd::Choose {
                    book,
                    edition,
                    kind,
                },
        } => {
            let chosen = library::choose_book(&root, &book, &edition, &kind)?;
            println!(
                "已按玩家选择登记：{} {} — `{}`",
                chosen.edition.as_deref().unwrap_or("?"),
                library::book_label(chosen.book.as_deref().unwrap_or("")),
                chosen.source
            );
            println!(
                "运行 `talkdnd library packs` 查看内容包状态；`talkdnd start` 更新存档内容源。"
            );
        }
    }
    Ok(())
}

fn print_book_scan(records: &[library::BookRecord]) {
    if records.is_empty() {
        println!("书库识别：Rules/2014/ 与 Rules/2024/ 里还没有可识别的书");
    }
    for r in records {
        let what = match r.status {
            library::BookStatus::Identified => format!(
                "已识别 {} {}",
                r.edition.as_deref().unwrap_or("?"),
                library::book_label(r.book.as_deref().unwrap_or(""))
            ),
            library::BookStatus::Ambiguous => format!(
                "无法确定：可选 {}；运行 `talkdnd library choose <source> --edition <2014|2024> --kind <phb|dmg|mm>`",
                r.candidates.join("、")
            ),
            library::BookStatus::Unknown => format!(
                "无法识别（可选 {}；运行 `talkdnd library choose <source> --edition <2014|2024> --kind <phb|dmg|mm>`）",
                r.candidates.join("、")
            ),
            library::BookStatus::SrdOnly => "SRD（不解锁完整书）".to_string(),
            library::BookStatus::MissingIndex => {
                "有 PDF，但还没有转换索引，或索引缺少 PDF".to_string()
            }
        };
        println!("- {what} — `{}`（{}）", r.source, r.evidence);
    }
    println!(
        "完整书内容包：运行 `talkdnd library packs` 查看状态；`talkdnd start` 更新存档内容源。"
    );
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

fn check_ruleset(r: &str) -> Result<Ruleset> {
    Ruleset::parse(r)
}

fn deviation_input(scope: Option<u32>, ratio: Option<u32>) -> Result<migrate::Deviation> {
    let interactive = std::io::stdin().is_terminal();
    if !interactive {
        if scope.is_none() {
            let d = migrate::Deviation::new(Some(0), ratio)?;
            println!("剧本偏离度：未指定（非交互），使用默认 {}", d.describe());
            return Ok(d);
        }
        return migrate::Deviation::new(scope, ratio);
    }
    // Interactive: ask for whatever is missing, one question at a time.
    let scope = match scope {
        Some(s) => s,
        None => {
            println!("剧本偏离度（开档后锁定，不能修改）：");
            println!("  0 = 不偏离：只补必要空白（给未命名 NPC 起名、对白措辞、场景描述）");
            println!("  1 = 次要原创：遭遇、NPC、物品、地点；稀有度上限 uncommon");
            println!("  2 = 完整支线：在 1 的基础上可加支线；稀有度上限 rare");
            println!("  3 及以上暂未开放。");
            prompt_scope()?
        }
    };
    if scope > 2 || scope == 0 {
        return migrate::Deviation::new(Some(scope), ratio);
    }
    let ratio = match ratio {
        Some(r) => r,
        None => prompt_ratio()?,
    };
    migrate::Deviation::new(Some(scope), Some(ratio))
}

fn prompt_scope() -> Result<u32> {
    use std::io::Write;
    loop {
        print!("选择 scope（0/1/2）：");
        std::io::stdout().flush()?;
        let line = read_prompt_line()?;
        match line.trim().parse::<u32>() {
            Ok(n) if n <= 2 => return Ok(n),
            Ok(n) => println!("scope {n} 暂未开放（scope 3 及以上不支持），请输入 0、1 或 2"),
            Err(_) => println!("请输入 0、1 或 2"),
        }
    }
}

fn prompt_ratio() -> Result<u32> {
    use std::io::Write;
    loop {
        print!(
            "原创比例上限（{} 到 {} 的整数百分比，例如 15）：",
            migrate::Deviation::MIN_RATIO,
            migrate::Deviation::MAX_RATIO
        );
        std::io::stdout().flush()?;
        let line = read_prompt_line()?;
        match line.trim().parse::<u32>() {
            Ok(n)
                if (migrate::Deviation::MIN_RATIO..=migrate::Deviation::MAX_RATIO).contains(&n) =>
            {
                return Ok(n)
            }
            _ => println!(
                "必须是 {} 到 {} 的整数",
                migrate::Deviation::MIN_RATIO,
                migrate::Deviation::MAX_RATIO
            ),
        }
    }
}

fn read_prompt_line() -> Result<String> {
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line)? == 0 {
        bail!("没有读到输入；非交互环境请用 --scope 和 --ratio");
    }
    Ok(line)
}

fn new_save(
    root: &Path,
    ruleset: Option<String>,
    adventure: Option<String>,
    date: Option<String>,
    scope: Option<u32>,
    ratio: Option<u32>,
) -> Result<PathBuf> {
    let chosen = ruleset.as_deref().map(check_ruleset).transpose()?;
    let manifest_ruleset = chosen.unwrap_or(Ruleset::FivePointFiveESrd);
    let deviation = deviation_input(scope, ratio)?;
    let date = date.unwrap_or_else(|| chrono::Local::now().format("%Y-%m-%d").to_string());
    if !save::is_slot_name(&format!("{date}-01")) {
        bail!("date must be YYYY-MM-DD");
    }
    let slot = save::next_slot_name(root, &date)?;
    let dir = root.join("Saves").join(&slot);
    for d in ["Characters", "NPCs", "Sessions", "combat"] {
        fs::create_dir_all(dir.join(d))?;
    }
    let rs = manifest_ruleset.value();
    let adv_slug = adventure
        .as_deref()
        .map(|a| library::adventure_folder_name(root, a));
    let adv_line = match &adv_slug {
        Some(a) => {
            fs::create_dir_all(root.join("Adventures").join(a).join("combat"))?;
            format!("adventures: [../../../Adventures/{a}/combat]\n")
        }
        None => "adventures: []\n".into(),
    };
    let campaign = format!(
        "# combat-sim campaign manifest for save {slot} (paths relative to this file)\nname: \"TalkDND {slot}\"\nlibrary: [../../../Rules/combat]\n{adv_line}characters: [../Characters, ../NPCs]\nstate_dir: .\nparty: []\nruleset: \"{rs}\"   # 5.5e-full | 5e-full | 5.5e-srd | 5e-srd\n"
    );
    atomic_write(dir.join("combat/campaign.yaml"), campaign.as_bytes())?;
    atomic_write(dir.join("canon.md"), "# 即兴定论（公开）\n\n".as_bytes())?;
    atomic_write(
        dir.join("dm-secrets.md"),
        "# DM 秘密（只给 DM）\n\n".as_bytes(),
    )?;
    let setup = format!(
        "# {slot} 第 0 节：建卡\n\n- [{}] 新存档，规则 {}\n- 剧本偏离度：{}（开档后锁定）\n",
        chrono::Local::now().format("%H:%M"),
        chosen.map(Ruleset::display).unwrap_or("待定"),
        deviation.describe()
    );
    atomic_write(
        dir.join(format!("Sessions/{date}-session-00-setup.md")),
        setup.as_bytes(),
    )?;
    let c = Creation {
        ruleset: chosen.map(|ruleset| ruleset.value().to_string()),
        adventure,
        level: 1,
        ..Default::default()
    };
    chargen::store(&dir, &c)?;
    migrate::init_with_deviation(&dir, &deviation)?;
    println!("created Saves/{slot}");
    println!(
        "剧本偏离度：{}（开档后锁定，不能修改）",
        deviation.describe()
    );
    for line in update::sync_defaults(root)? {
        println!("{line}");
    }
    print_next(&c);
    Ok(dir)
}

fn print_next(c: &Creation) {
    match c.next_step() {
        Some((step, label)) => println!(
            "next step: {step} — {label}  (ask the player, then record it; do not choose for them)"
        ),
        None => println!("character creation complete"),
    }
}

fn set_campaign_line(save: &Path, key: &str, value: &str) -> Result<()> {
    // Any manifest write is also the moment an old ruleset value moves to the
    // canonical one. A direct ruleset write already supplies the new value.
    if key != "ruleset" {
        save::migrate_ruleset(save)?;
    }
    let p = save.join("combat/campaign.yaml");
    let text = fs::read_to_string(&p)?;
    let mut found = false;
    let mut out: Vec<String> = text
        .lines()
        .map(|l| {
            if l.starts_with(&format!("{key}:")) {
                found = true;
                format!("{key}: {value}")
            } else {
                l.to_string()
            }
        })
        .collect();
    if !found {
        out.push(format!("{key}: {value}"));
    }
    atomic_write(&p, (out.join("\n") + "\n").as_bytes())?;
    Ok(())
}

fn add_to_party(save: &Path, id: &str) -> Result<()> {
    let p = save.join("combat/campaign.yaml");
    let text = fs::read_to_string(&p).unwrap_or_default();
    let line = text
        .lines()
        .find(|l| l.starts_with("party:"))
        .unwrap_or("party: []");
    let inner = line["party:".len()..]
        .split('#')
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches(['[', ']']);
    let mut ids: Vec<String> = inner
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if !ids.iter().any(|x| x == id) {
        ids.push(id.to_string());
    }
    set_campaign_line(save, "party", &format!("[{}]", ids.join(", ")))
}

/// Whether the ledger already has a purse for this character id. Used as the
/// ledger-side check for once-only starting gold (#465), so a save whose draft
/// flags were lost still does not pay the same character twice.
fn purse_entry_exists(save: &Path, id: &str) -> Result<bool> {
    Ok(progress::Progress::load(save)?.purses.contains_key(id))
}

fn log_rolls(save: &Path, who: &str, texts: &[String], seeded: bool) -> Result<()> {
    if let Some(log) = save::latest_log(save) {
        let tag = if seeded { " (seeded test roll)" } else { "" };
        save::append(
            &log,
            &format!(
                "- [{}] {who} 属性掷骰 6×4d6dl1{tag}：{}",
                chrono::Local::now().format("%H:%M"),
                texts.join("  ")
            ),
        )?;
    }
    Ok(())
}

fn chargen_cmd(save: &Path, cmd: ChargenCmd, rng: &mut dyn DiceRng, seeded: bool) -> Result<()> {
    let mut c = chargen::load(save)?;
    let sheet_ready = |c: &chargen::Creation| {
        c.draft_id()
            .is_some_and(|id| save.join("Characters").join(format!("{id}.md")).is_file())
    };
    match cmd {
        ChargenCmd::Status => {
            for (step, label) in chargen::STEPS {
                println!(
                    "[{}] {step:<10} {label}",
                    if c.done(step) { "x" } else { " " }
                );
            }
            println!("{}", serde_json::to_string_pretty(&c)?);
            print_next(&c);
            return Ok(());
        }
        ChargenCmd::Roll => {
            if c.method.as_deref() == Some("roll") && !c.pool.is_empty() {
                bail!("already rolled {:?}; rolls are final (no rerolls)", c.pool);
            }
            let (pool, texts) = chargen::roll_pool(rng)?;
            log_rolls(save, "PC", &texts, seeded)?;
            rolls::append(
                save,
                "PC",
                "属性生成（6×4d6dl1）",
                &texts.join("  "),
                seeded,
            )?;
            for t in &texts {
                println!("{t}");
            }
            println!("pool: {pool:?} — the player assigns these with `chargen assign`");
            c.method = Some("roll".into());
            c.pool = pool;
            c.scores.clear();
        }
        ChargenCmd::Array => {
            if c.method.as_deref() == Some("roll") && !c.pool.is_empty() {
                bail!("scores were already rolled; rolls are final");
            }
            c.method = Some("array".into());
            c.pool = data::STANDARD_ARRAY.to_vec();
            c.scores.clear();
            println!(
                "pool: {:?} — the player assigns these with `chargen assign`",
                c.pool
            );
        }
        ChargenCmd::Pointbuy { scores } => {
            if c.method.as_deref() == Some("roll") && !c.pool.is_empty() {
                bail!("scores were already rolled; rolls are final");
            }
            c.method = Some("pointbuy".into());
            c.pool.clear();
            if !scores.is_empty() {
                let m = chargen::parse_abilities(&scores)?;
                if m.len() != 6 {
                    bail!("give all six abilities");
                }
                c.scores = m;
            }
        }
        ChargenCmd::Assign { scores } => {
            let m = chargen::parse_abilities(&scores)?;
            if m.len() != 6 {
                bail!("give all six abilities");
            }
            c.scores = m;
        }
        ChargenCmd::Asi { values } => {
            if values.len() == 1 && values[0] == "none" {
                c.asi.clear();
            } else {
                c.asi = chargen::parse_abilities(&values)?;
            }
            c.asi_done = true;
        }
        ChargenCmd::Set { field, value } => {
            let v = value.join(" ").trim().to_string();
            let before = c.clone();
            let list = || {
                v.split([',', ' '])
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            };
            match field.as_str() {
                "ruleset" => {
                    let parsed = check_ruleset(&v)?;
                    set_campaign_line(
                        save,
                        "ruleset",
                        &format!(
                            "\"{}\"   # 5.5e-full | 5e-full | 5.5e-srd | 5e-srd",
                            parsed.value()
                        ),
                    )?;
                    c.ruleset = Some(parsed.value().to_string());
                }
                "adventure" => {
                    // "none"/empty is a real answer: the table plays without a
                    // book. Creating a ghost `Adventures/none/` folder made the
                    // digest advertise a book that does not exist.
                    if v.is_empty() || v.eq_ignore_ascii_case("none") || v == "无" {
                        c.adventure = None;
                        c.adventure_none = true;
                        set_campaign_line(save, "adventures", "[]")?;
                        println!(
                            "本档不使用冒险书：未创建 Adventures/ 目录，`talkdnd start` 摘要不会再出现冒险书一节；无冒险时 `adventure section` 不可用。之后想用冒险书，把 PDF 放进 Adventures/ 后执行 `chargen set adventure \"<书名>\"`。"
                        );
                    } else {
                        let mut s = chargen::slug(&v);
                        if let Some(root) = save.parent().and_then(|p| p.parent()) {
                            s = library::adventure_folder_name(root, &v);
                            let book_dir = root.join("Adventures").join(&s);
                            let existed = book_dir.exists();
                            fs::create_dir_all(book_dir.join("combat"))?;
                            if !existed {
                                println!(
                                    "新建了空书夹 Adventures/{s}/：把这本书的 PDF 放进 Adventures/ 后 `talkdnd start` 会自动整理；没有这本书请改用 `chargen set adventure none`。"
                                );
                            }
                        }
                        set_campaign_line(
                            save,
                            "adventures",
                            &format!("[../../../Adventures/{s}/combat]"),
                        )?;
                        c.adventure = Some(v);
                        c.adventure_none = false;
                    }
                }
                "species" | "race" => c.species = Some(chargen::slug(&v)),
                "class" => {
                    c.class = Some(chargen::slug(&v));
                    // v1.6 T3: the spell lists follow the class once it exists.
                    if c.spells_done {
                        let book =
                            classdata::Book::load(c.rs(), save.parent().and_then(|p| p.parent()))
                                .ok();
                        c.spell_lists = chargen::spell_lists_from_text(&c, book.as_ref());
                    }
                }
                "subclass" => {
                    c.subclass = Some(chargen::slug(&v));
                    // v1.6 T3: subclass grants widen the spell universe.
                    if c.spells_done {
                        let book =
                            classdata::Book::load(c.rs(), save.parent().and_then(|p| p.parent()))
                                .ok();
                        c.spell_lists = chargen::spell_lists_from_text(&c, book.as_ref());
                    }
                }
                "masteries" => c.masteries = list().iter().map(|s| chargen::slug(s)).collect(),
                "background" => c.background = Some(chargen::slug(&v)),
                "skills" => c.skills = list(),
                "background-skills" => c.background_skills = list(),
                "armor" => c.armor = Some(chargen::slug(&v)),
                "shield" => c.shield = matches!(v.as_str(), "yes" | "true" | "1" | "y"),
                "equipment" => {
                    c.equipment = v
                        .split([',', ';'])
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                "spells" => {
                    c.spells = if v == "none" {
                        Vec::new()
                    } else {
                        v.split([',', ';'])
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect()
                    };
                    c.spells_done = true;
                    // v1.6 T3: fill the structured lists from the free text
                    // (precise D-9 mapping; unmatched names go to legacy).
                    let book =
                        classdata::Book::load(c.rs(), save.parent().and_then(|p| p.parent())).ok();
                    c.spell_lists = chargen::spell_lists_from_text(&c, book.as_ref());
                }
                "name" => c.name = Some(v),
                "personality" | "traits" => c.personality = Some(v),
                "ideals" => c.ideals = Some(v),
                "bonds" => c.bonds = Some(v),
                "flaws" => c.flaws = Some(v),
                "alignment" => c.alignment = Some(v),
                "fighting-style" | "style" => {
                    let id = chargen::slug(&v);
                    match options::style(&id) {
                        Some(s) => println!("{}（{}）：{}", s.zh, s.name, s.effect),
                        None => {
                            println!("warning: `{id}` is not in the data; the DM rules its effect")
                        }
                    }
                    c.fighting_style = Some(id);
                }
                "feats" => {
                    c.feats = v
                        .split([',', ';'])
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                }
                "languages" => {
                    c.languages = v
                        .split([',', ';'])
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty() && s != "none")
                        .collect();
                    c.proficiencies_done = true;
                }
                "tools" => {
                    c.tools = v
                        .split([',', ';'])
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty() && s != "none")
                        .collect();
                    c.proficiencies_done = true;
                }
                "class-equipment" => {
                    let cls = c.class.clone().context("set class first")?;
                    let r = options::class_equipment(c.rs(), &cls, &v, rng)?;
                    if let Some(t) = &r.roll {
                        println!("starting gold: {t}");
                        rolls::append(save, "PC", "起始金币", t, seeded)?;
                        if let Some(log) = save::latest_log(save) {
                            save::append(
                                &log,
                                &format!(
                                    "- [{}] PC 起始金币掷骰{}：{t}",
                                    chrono::Local::now().format("%H:%M"),
                                    if seeded { " (seeded test roll)" } else { "" }
                                ),
                            )?;
                        }
                    }
                    println!(
                        "class equipment: {}{}",
                        if r.items.is_empty() {
                            "—".into()
                        } else {
                            r.items.join(", ")
                        },
                        if r.gold > 0 {
                            format!(" + {} gp", r.gold)
                        } else {
                            String::new()
                        }
                    );
                    c.class_equipment = Some(v);
                    c.class_items = r.items;
                    c.class_gold = r.gold;
                }
                "background-equipment" => {
                    let book =
                        classdata::Book::load(c.rs(), save.parent().and_then(|p| p.parent())).ok();
                    let bg = c
                        .background_def(book.as_ref())
                        .context("set background first (`chargen set background <id>`)")?;
                    let choice = if v.is_empty() { None } else { Some(v.as_str()) };
                    // A background with A/B options must not be recorded as an
                    // empty pack: `background_pack` used to swallow the
                    // "choose an option" error and print "+ 0 gp" while marking
                    // the step done.
                    let r = options::background_equipment(&bg, choice)?;
                    c.background_equipment = choice.map(str::to_uppercase);
                    let items = if r.items.is_empty() {
                        "—".to_string()
                    } else {
                        r.items.join(", ")
                    };
                    if r.gold > 0 {
                        println!("background equipment: {items} + {} gp", r.gold);
                    } else {
                        println!("background equipment: {items}");
                    }
                }
                "level" => {
                    c.level = v.parse().context("level must be a number")?;
                    c.level_done = true;
                }
                other => bail!("unknown field `{other}`"),
            }
            // The save has one draft that is reused for the next character.
            // After a confirmation, a `set` that changes a field looks like it
            // edited the confirmed character, but only this draft changes.
            if c != before && c.confirmed_for.is_some() && c.confirmed_for_current() {
                let id = c.confirmed_for.clone().unwrap_or_default();
                println!(
                    "注意：建卡草稿已为角色 {id} 确认；本次 `set {field}` 只改动建卡草稿，不会改动已确认角色 {id} 的角色卡。角色数据请用 `talkdnd char {id} …`；要建下一名角色，继续用 `chargen set name \"<新名字>\"` 覆盖字段。"
                );
                if field == "subclass" {
                    println!(
                        "提示：已确认角色请用 `talkdnd char {id} set subclass <子职 id>` 设置子职（会自动同步已解锁的子职特性与职业派生资源）。"
                    );
                }
            }
        }
        ChargenCmd::Validate => {
            let r = chargen::validate_with(&c, sheet_ready(&c));
            report(&c, &r);
            if !r.errors.is_empty() {
                bail!("{} error(s)", r.errors.len());
            }
            return Ok(());
        }
        ChargenCmd::Sheet { player, overwrite } => {
            let r = chargen::validate_with(&c, sheet_ready(&c));
            report(&c, &r);
            if !r.errors.is_empty() {
                bail!("fix {} error(s) before writing the sheet", r.errors.len());
            }
            let root = save.parent().and_then(|p| p.parent());
            let book = classdata::Book::load(c.rs(), root)?;
            let (id, md) = chargen::sheet_with(&c, &player, &book, root)?;
            for w in classdata::generate(&c, &book, root).warnings {
                println!("warning: {w}");
            }
            if !chargen::valid_id(&id) {
                bail!("character name must give an id of lowercase letters, digits and hyphens (got `{id}`)");
            }
            let file = save.join("Characters").join(format!("{id}.md"));
            // #465: the save has one shared draft, so reusing a name by accident
            // used to replace a confirmed character's sheet without a word.
            let replacing = file.is_file();
            if replacing && !overwrite {
                bail!(
                    "Characters/{id}.md already exists — another character probably uses that name. \
Set a different name (`chargen set name \"<name>\"`), or run `chargen sheet --overwrite` if this is really the same character. Nothing was written."
                );
            }
            atomic_write(&file, md.as_bytes())?;
            add_to_party(save, &id)?;
            charsheet::from_chargen(save, &c, &book, &file)?;
            if replacing {
                println!("overwrote Characters/{id}.md (--overwrite)");
            }
            println!("wrote Characters/{id}.md; show it to the player, then `chargen confirm`");
            return Ok(());
        }
        ChargenCmd::Confirm => {
            let r = chargen::validate_with(&c, sheet_ready(&c));
            if !r.errors.is_empty() {
                report(&c, &r);
                bail!("cannot confirm with errors");
            }
            let id = chargen::slug(c.name.as_deref().unwrap_or_default());
            if c.name.is_none() || !save.join("Characters").join(format!("{id}.md")).is_file() {
                bail!("write the sheet first (`chargen sheet`)");
            }
            c.mark_confirmed();
            // #465: once-only starting gold belongs to the character, not to the
            // save's single draft — a second PC is paid too, while the same
            // character confirming again is not paid twice. The draft field is
            // the record; the purse entry is the ledger-side cross-check.
            if c.gold_granted_for_current() || purse_entry_exists(save, &id)? {
                println!("starting gold for {id} is already in the purse; not granted again");
            } else {
                let root = save.parent().and_then(|p| p.parent());
                let book = classdata::Book::load(c.rs(), root)?;
                let gold = c.class_gold + c.background_pack(Some(&book)).gold;
                if gold > 0 {
                    for l in progress::loot(
                        save,
                        progress::LootOp::Add {
                            to: &id,
                            cp: gold * 100,
                            items: &[],
                        },
                        Some(&format!("{} 起始金币", c.name.clone().unwrap_or_default())),
                    )? {
                        println!("{l}");
                    }
                }
            }
            c.mark_gold_granted();
            let root = save.parent().and_then(|p| p.parent());
            if let Ok(book) = classdata::Book::load(c.rs(), root) {
                if let Ok((cf, _)) = charsheet::load(save, &id, &book) {
                    if let Some(sp) = &cf.spells {
                        if matches!(sp.mode.as_str(), "prepared" | "spellbook")
                            && sp.prepared.is_empty()
                        {
                            println!(
                                "下一步：施法职业准备与同步法术 → `talkdnd char {id} prepare <法术>` 后执行 `talkdnd char {id} spells sync`"
                            );
                        }
                    }
                }
            }
        }
    }
    chargen::store(save, &c)?;
    let r = chargen::validate_with(&c, sheet_ready(&c));
    for w in &r.errors {
        println!("error: {w}");
    }
    print_next(&c);
    Ok(())
}

fn report(c: &Creation, r: &chargen::Report) {
    let s = c.final_scores();
    println!(
        "{} | HP {} AC {} prof +{}",
        data::ABILITIES
            .iter()
            .map(|a| format!("{a} {}", s[*a]))
            .collect::<Vec<_>>()
            .join(" "),
        c.hp().map(|h| h.to_string()).unwrap_or("?".into()),
        c.ac(),
        data::prof_bonus(c.level)
    );
    for e in &r.errors {
        println!("error: {e}");
    }
    for w in &r.warnings {
        println!("warning: {w}");
    }
    println!(
        "{} error(s), {} warning(s)",
        r.errors.len(),
        r.warnings.len()
    );
}

fn npc_cmd(
    root: &Path,
    slot: Option<&str>,
    cmd: NpcCmd,
    rng: &mut dyn DiceRng,
    seeded: bool,
) -> Result<()> {
    let save = save::resolve_slot(root, slot).ok();
    match cmd {
        NpcCmd::Random {
            ruleset,
            level,
            count,
        } => {
            let parsed = match (ruleset, &save) {
                (Some(r), _) => check_ruleset(&r)?,
                (None, Some(s)) => save::ruleset(s)?,
                (None, None) => Ruleset::FivePointFiveESrd,
            };
            let rs = parsed.edition().to_string();
            let level = level
                .or_else(|| {
                    save.as_ref()
                        .and_then(|s| chargen::load(s).ok())
                        .map(|c| c.level)
                })
                .unwrap_or(1);
            if !(1..=20).contains(&level) {
                bail!("level must be 1..20, got {level}");
            }
            let drafts = save.as_ref().map(|s| s.join("npc-drafts"));
            let mut start_n = 1;
            if let Some(d) = &drafts {
                fs::create_dir_all(d)?;
                while d.join(format!("{start_n}.json")).exists() {
                    start_n += 1;
                }
            }
            let book = classdata::Book::load(&rs, Some(root))?;
            for i in 0..count {
                let n = npc::random(&rs, level, &book, rng)?;
                let num = start_n + i;
                println!("draft {num}: {}", npc::summary(&n));
                if let (Some(d), Some(s)) = (&drafts, &save) {
                    let draft = serde_json::to_string_pretty(&n.creation)?;
                    atomic_write(d.join(format!("{num}.json")), draft.as_bytes())?;
                    log_rolls(s, &format!("同伴草稿 {num}"), &n.roll_texts, seeded)?;
                    rolls::append(
                        s,
                        &format!("同伴草稿 {num}"),
                        "属性生成",
                        &n.roll_texts.join("  "),
                        seeded,
                    )?;
                }
            }
            println!("show these to the player; after they confirm, add name/personality with `companion sheet <draft> --name ...`");
        }
        NpcCmd::Sheet {
            draft,
            name,
            personality,
        } => {
            let s = save.context("no save")?;
            let p = s.join("npc-drafts").join(format!("{draft}.json"));
            let mut c: Creation = serde_json::from_str(
                &fs::read_to_string(&p).with_context(|| format!("draft {draft} not found"))?,
            )?;
            c.name = Some(name.clone());
            c.personality = personality;
            c.adventure = chargen::load(&s).ok().and_then(|x| x.adventure);
            let book = classdata::Book::load(c.rs(), Some(root))?;
            let (id, md) = chargen::sheet_with(&c, "DM（同伴，DM 操控）", &book, Some(root))?;
            if !chargen::valid_id(&id) {
                bail!("NPC name must give an id of lowercase letters, digits and hyphens (got `{id}`)");
            }
            let md = md.replacen("kind: pc", "kind: npc", 1);
            let dest = s.join("Characters").join(format!("{id}.md"));
            // Never overwrite a player's character with a companion of the same id.
            let sheets = check::sheets(&s);
            if let Some(other) = sheets.iter().find(|x| x.id == id) {
                if charsheet::controller_for(&s, other) == charsheet::PLAYER {
                    bail!(
                        "`{id}` is already a player's character ({}); pick another companion name",
                        rel(&s, &other.file)
                    );
                }
            }
            fs::create_dir_all(s.join("Characters"))?;
            atomic_write(&dest, md.as_bytes())?;
            add_to_party(&s, &id)?;
            println!(
                "wrote Characters/{id}.md (companion, controller: dm); add backstory and voice to it and Characters/_party.md"
            );
        }
    }
    Ok(())
}

fn data_cmd(root: &Path, cmd: DataCmd) -> Result<()> {
    match cmd {
        DataCmd::Status { ruleset } => {
            let parsed = check_ruleset(&ruleset)?;
            let ruleset = parsed.edition().to_string();
            let b = classdata::Book::load(&ruleset, Some(root))?;
            let md = classdata::md_files(&root.join("Rules").join(&ruleset));
            println!(
                "ruleset {} ({ruleset} data): {} classes (SRD + local)",
                parsed.display(),
                b.classes.len()
            );
            let books = classdata::rulebooks(&root.join("Rules").join(&ruleset));
            if books.is_empty() {
                println!("rules source: SRD only (no full-rulebook Markdown found)");
            } else {
                println!("rules source: FULL RULEBOOKS (local) — read these first; SRD is only a fallback");
                for f in &books {
                    println!(
                        "  book (paged, <a id=\"pN\"></a> = PDF page N): {}",
                        rel(root, f)
                    );
                }
            }
            if classdata::import_stale(root, &ruleset) {
                println!("local import is missing or older than the books: run `talkdnd data import --ruleset {ruleset}` (talkdnd start does it automatically)");
            }
            println!("converted Markdown: {}", md.len());
            for f in &md {
                println!("  {}", rel(root, f));
            }
            println!("local data files: {}", b.local_files.len());
            for f in &b.local_files {
                println!("  {}", rel(root, f));
            }
            if !b.local_ids.is_empty() {
                println!("local entries: {}", b.local_ids.join(", "));
            }
            if md.is_empty() {
                println!("next: {}", classdata::import_hint(Some(root), &ruleset));
            }
        }
        DataCmd::Import { ruleset } => {
            let parsed = check_ruleset(&ruleset)?;
            let ruleset = parsed.edition().to_string();
            let (out, subs, bgs) = classdata::run_import(root, &ruleset)?;
            println!(
                "wrote {} ({subs} non-SRD subclass(es), {bgs} background(s))",
                rel(root, &out)
            );
        }
    }
    Ok(())
}

fn print_options(rs: &str) -> Result<()> {
    let parsed = check_ruleset(rs)?;
    let rs = parsed.edition();
    println!(
        "ruleset {} ({rs} data; SRD options; other books' options are allowed with a warning)",
        parsed.display()
    );
    println!(
        "species: {}",
        data::species_list(rs)
            .iter()
            .map(|s| s.id)
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "classes: {}",
        data::CLASSES
            .iter()
            .map(|c| c.id)
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "backgrounds: {}",
        data::background_list(rs)
            .iter()
            .map(|b| b.id)
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "skills: {}",
        data::SKILLS
            .iter()
            .map(|s| s.0)
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "armor: none, {}",
        data::ARMOR
            .iter()
            .map(|a| a.0)
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok(())
}
