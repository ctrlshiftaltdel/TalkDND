//! Command-line interface for the v2 engine.
//!
//! Commands load the self-contained state file, run one engine operation,
//! append the emitted lines, and save. `new`, `content` and `simulate` are the
//! only commands that need content sources.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, bail, Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};

use crate::ai::{Ai, AiStrategy};
use crate::content::loader::Ruleset;
use crate::content::schema::ZoneSide;
use crate::content::{self, ContentSources, ItemKind, ShownItem};
use crate::dice::{DiceRng, RollMode};
use crate::engine::{
    self, AddConditionOptions, FallOptions, GrappleOptions, ReadyOptions, RestKind, ShoveMode,
    ShoveOptions, UseOptions,
};
use crate::playtest::{self, Outcome, Stage};
use crate::sim::{self, SimulationConfig};
use crate::space::{Facing, FallAbility};
use crate::state::{
    resolve_state_path, AddSpec, EncounterState, NewEncounter, ReadyResponse, ReadyTrigger,
};

// The shared transition gate and control-file names (ADV-P1-1pre). `combat-sim`
// depends on `advancement-lock` directly; it must never depend on `talkdnd`.
use ::advancement_lock as gate;

/// Global options shared by every command.
#[derive(Debug, Parser)]
#[command(
    name = "combat-sim",
    version,
    about = "Headless D&D 5e (2014 / 2024 rules, selected per campaign) combat helper",
    after_help = gate::REFUSAL_HELP,
    disable_help_subcommand = true
)]
pub struct Cli {
    /// Persisted encounter state. A bare name resolves to
    /// `<manifest state_dir>/NAME.state.json`, or `./NAME.state.json`.
    #[arg(long, global = true, value_name = "NAME")]
    pub state: Option<PathBuf>,

    /// Seed for deterministic rolls (tests and replays only).
    #[arg(long, global = true, value_name = "N")]
    pub seed: Option<u64>,

    /// Emit machine-readable JSON where supported.
    #[arg(long, global = true)]
    pub json: bool,

    /// Additional content library directory (repeatable).
    #[arg(long = "lib", global = true, value_name = "DIR")]
    pub lib: Vec<PathBuf>,

    /// Additional adventure content directory (repeatable).
    #[arg(long = "adventure", global = true, value_name = "DIR")]
    pub adventure: Vec<PathBuf>,

    /// Additional character file or directory (repeatable).
    #[arg(long = "chars", global = true, value_name = "PATH")]
    pub chars: Vec<PathBuf>,

    /// Campaign manifest; falls back to COMBAT_SIM_CAMPAIGN.
    #[arg(long = "campaign", global = true, value_name = "FILE")]
    pub campaign: Option<PathBuf>,

    /// Rules edition override (`2014` or `2024`, or ruleset id such as `5e-srd` / `5.5e-srd`).
    /// Selects the edition layer in layered libraries; if no `--lib` or `--campaign`
    /// is passed, auto-discovers `Rules/combat`.
    #[arg(long = "rules", global = true, value_name = "EDITION")]
    pub rules: Option<String>,

    /// Player-facing view: unidentified monsters show an appearance
    /// description instead of their real name (status/log/simulate).
    #[arg(long, global = true)]
    pub player: bool,

    /// Save folder (identified.yaml, rolls.log). Defaults to TALKDND_SAVE or
    /// the folder above the campaign's combat/ directory.
    #[arg(long, global = true, value_name = "DIR")]
    pub save: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Command,
}

/// One CLI action.
#[derive(Debug, Subcommand, Serialize, Deserialize)]
pub enum Command {
    /// Create a new encounter state from an encounter id.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    New {
        #[arg(long, value_name = "ID")]
        encounter: String,
        /// Comma-separated party creature ids.
        #[arg(long, value_name = "A,B,C")]
        party: Option<String>,
        /// Default party zone.
        #[arg(long, value_name = "ZONE")]
        party_zone: Option<String>,
        /// Extra members: `id[:count][@zone]` (repeatable).
        #[arg(long = "add", value_name = "ID[:N][@ZONE]")]
        add: Vec<String>,
        /// Fight inside a boss creature's lair (applies lair bonuses).
        #[arg(long)]
        #[serde(default)]
        in_lair: bool,
        /// Enable or disable Flanking optional rule (overrides combat/options.yaml).
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        #[serde(default)]
        flanking: Option<bool>,
        /// Enable or disable Massive Damage optional rule (overrides combat/options.yaml).
        #[arg(long = "massive-damage", num_args = 0..=1, default_missing_value = "true")]
        #[serde(default)]
        massive_damage: Option<bool>,
        /// Enable or disable Morale optional rule (overrides combat/options.yaml).
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        #[serde(default)]
        morale: Option<bool>,
        /// Enable or disable Spell Points optional rule (overrides combat/options.yaml).
        #[arg(long = "spell-points", num_args = 0..=1, default_missing_value = "true")]
        #[serde(default)]
        spell_points: Option<bool>,
        /// Enable or disable Encumbrance optional rule (overrides combat/options.yaml; off by default).
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        #[serde(default)]
        encumbrance: Option<bool>,
        /// Explicit combat/options.yaml sidecar path (overrides auto-discovery).
        #[arg(long = "options-from", value_name = "PATH")]
        #[serde(default)]
        options_from: Option<PathBuf>,
    },

    /// Start an ad-hoc encounter without writing scene/encounter YAML:
    /// `grid` (default) builds a 5-row grid with party in `near` and foes in `far`;
    /// `totm` builds a Theater of the Mind zone graph (`engaged` / `near` / `far`).
    /// When `--mode` is omitted, reads `combat/options.yaml` hardness (`narrative` -> `totm`).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Quick {
        /// Foes: `id[:count][@zone]` (repeatable; grid: `near`/`far`, totm: `engaged`/`near`/`far`).
        #[arg(long = "foe", value_name = "ID[:N][@ZONE]", required = true)]
        foes: Vec<String>,
        /// Comma-separated party creature ids (default: the campaign party).
        #[arg(long, value_name = "A,B,C")]
        party: Option<String>,
        /// Feet between the party and foes (grid: 5 ft cells, min 5; totm: default zone band).
        #[arg(long, default_value_t = 30)]
        distance: i32,
        /// Light: bright, dim or dark.
        #[arg(long, default_value = "bright")]
        light: String,
        /// Scene spatial mode: `grid` (tactical) or `totm` (Theater of the Mind zones).
        /// Omit to inherit from `combat/options.yaml` hardness (`narrative` -> `totm`, else `grid`).
        #[arg(long, value_enum)]
        #[serde(default)]
        mode: Option<QuickModeArg>,
        /// Fight inside a boss creature's lair (applies lair bonuses).
        #[arg(long)]
        #[serde(default)]
        in_lair: bool,
        /// Enable or disable Flanking optional rule (overrides combat/options.yaml).
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        #[serde(default)]
        flanking: Option<bool>,
        /// Enable or disable Massive Damage optional rule (overrides combat/options.yaml).
        #[arg(long = "massive-damage", num_args = 0..=1, default_missing_value = "true")]
        #[serde(default)]
        massive_damage: Option<bool>,
        /// Enable or disable Morale optional rule (overrides combat/options.yaml).
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        #[serde(default)]
        morale: Option<bool>,
        /// Enable or disable Spell Points optional rule (overrides combat/options.yaml).
        #[arg(long = "spell-points", num_args = 0..=1, default_missing_value = "true")]
        #[serde(default)]
        spell_points: Option<bool>,
        /// Enable or disable Encumbrance optional rule (overrides combat/options.yaml; off by default).
        #[arg(long, num_args = 0..=1, default_missing_value = "true")]
        #[serde(default)]
        encumbrance: Option<bool>,
        /// Explicit combat/options.yaml sidecar path (overrides auto-discovery).
        #[arg(long = "options-from", value_name = "PATH")]
        #[serde(default)]
        options_from: Option<PathBuf>,
    },

    /// Roll initiative.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Init {
        /// Fixed initiative total for one combatant, repeatable.
        #[arg(long = "set", value_name = "NAME=TOTAL")]
        set: Vec<String>,
        /// Surprised combatant (2024: rolls initiative with Disadvantage), repeatable.
        #[arg(long = "surprised", value_name = "NAME")]
        surprised: Vec<String>,
        /// Combatant rolling initiative with Advantage (e.g. Invisible), repeatable.
        #[arg(long = "adv", value_name = "NAME")]
        adv: Vec<String>,
        /// Combatant rolling initiative with Disadvantage, repeatable.
        #[arg(long = "dis", value_name = "NAME")]
        dis: Vec<String>,
    },

    /// Show the current encounter.
    Status {
        /// Hide save DCs in the displayed status.
        #[arg(long)]
        hide_dc: bool,
    },

    /// Resolve one attack or multiattack. Extra Attack data resolves every
    /// attack in the Attack action; use `--unarmed`, `--offhand` or `--adjacent`
    /// for the special attack forms.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Attack {
        attacker: String,
        target: String,
        /// Attack id or name (omit with --unarmed).
        #[arg(required_unless_present = "unarmed")]
        attack: Option<String>,
        #[arg(long)]
        adv: bool,
        #[arg(long)]
        dis: bool,
        #[arg(long, conflicts_with_all = ["unarmed", "offhand", "adjacent"])]
        multi: bool,
        #[arg(long)]
        no_reactions: bool,
        /// Knock out instead of kill if a melee attack drops the target to 0 HP (2024 PHB).
        #[arg(long)]
        nonlethal: bool,
        /// Unarmed Strike: 1 + STR in both 2014 and 2024, bludgeoning,
        /// without weapon properties or masteries.
        #[arg(long, conflicts_with_all = ["offhand", "adjacent"])]
        unarmed: bool,
        /// Two-Weapon Fighting: attack with a different Light melee weapon
        /// using the bonus action after a Light main-hand Attack action.
        #[arg(long, conflicts_with = "adjacent")]
        offhand: bool,
        /// Extra melee attack against a second creature within 5 ft of a
        /// creature hit this turn with a weapon whose mastery sets
        /// `extra_adjacent_attack: true` (once per turn; no positive ability
        /// modifier to damage).
        #[arg(long, conflicts_with_all = ["multi", "unarmed", "offhand", "one"])]
        #[serde(default)]
        adjacent: bool,
        /// Resolve exactly one attack from the Attack action and leave the
        /// remaining Extra Attack slots open for a later attack/grapple/shove.
        #[arg(long, conflicts_with_all = ["multi", "offhand", "adjacent"])]
        one: bool,
        /// Attack outside your turn (readied attack, DM ruling).
        #[arg(long)]
        force: bool,
        /// Spend an active bonus die (e.g. Bardic Inspiration) on this attack roll.
        #[arg(long)]
        #[serde(default)]
        use_bi: bool,
        /// Spend Heroic Inspiration (2014: Advantage; 2024: post-roll reroll) on this attack.
        #[arg(long, alias = "use-heroic-inspiration")]
        #[serde(default)]
        use_inspiration: bool,
    },

    /// Grapple a creature in reach (2014 Athletics contest, 2024 STR/DEX save).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Grapple {
        attacker: String,
        target: String,
        /// Target's defense: 2014 `athletics`/`acrobatics`, 2024 `str`/`dex`.
        /// Omit to let the target use its best legal defense (logged).
        #[arg(long, value_name = "DEFENSE")]
        defense: Option<String>,
        /// Act outside your turn (readied action, DM ruling).
        #[arg(long)]
        force: bool,
    },

    /// Shove a creature in reach: knock it down or move it 5 ft away.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Shove {
        attacker: String,
        target: String,
        /// `knock-down` or `away` (default: knock-down).
        #[arg(long, value_enum, default_value_t = ShoveModeArg::KnockDown)]
        mode: ShoveModeArg,
        /// Target's defense: 2014 `athletics`/`acrobatics`, 2024 `str`/`dex`.
        #[arg(long, value_name = "DEFENSE")]
        defense: Option<String>,
        /// Act outside your turn (readied action, DM ruling).
        #[arg(long)]
        force: bool,
    },

    /// Take the Dodge action (disadvantage on incoming attacks, advantage on DEX saves until start of next turn).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Dodge {
        who: String,
        /// Spend Bonus Action instead of Action (e.g. Patient Defense).
        #[arg(long)]
        #[serde(default)]
        bonus: bool,
        /// Act outside your turn (DM ruling).
        #[arg(long)]
        #[serde(default)]
        force: bool,
    },

    /// Take the Disengage action (movement does not provoke Opportunity Attacks for the rest of the turn).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Disengage {
        who: String,
        /// Spend Bonus Action instead of Action (e.g. Cunning Action / Nimble Escape).
        #[arg(long)]
        #[serde(default)]
        bonus: bool,
        /// Act outside your turn (DM ruling).
        #[arg(long)]
        #[serde(default)]
        force: bool,
    },

    /// Take the Dash action (gain extra movement equal to effective Speed this turn).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Dash {
        who: String,
        /// Spend Bonus Action instead of Action (e.g. Cunning Action / Expeditious Retreat).
        #[arg(long)]
        #[serde(default)]
        bonus: bool,
        /// Act outside your turn (DM ruling).
        #[arg(long)]
        #[serde(default)]
        force: bool,
    },

    /// Take the Hide action (2014: Stealth vs highest hostile Passive Perception; 2024: DC 15 + concealment).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Hide {
        who: String,
        /// Pre-rolled Stealth total override.
        #[arg(long, value_name = "N")]
        #[serde(default)]
        stealth: Option<i32>,
        /// Spend Bonus Action instead of Action (e.g. Cunning Action / Nimble Escape).
        #[arg(long)]
        #[serde(default)]
        bonus: bool,
        /// Allow hiding outside your turn or bypass the 2024 concealment check (DM ruling).
        #[arg(long)]
        #[serde(default)]
        force: bool,
    },

    /// Take the Help action: distract an enemy within 5 ft (`--kind attack`) or assist an ally's check (`--kind check`).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Help {
        who: String,
        target: String,
        /// `attack` (hostile within 5 ft) or `check` (ally; 2024 requires proficiency in `--skill`).
        #[arg(long, value_enum, default_value_t = HelpKindArg::Attack)]
        #[serde(default)]
        kind: HelpKindArg,
        /// Skill being assisted (required in 2024 for `--kind check`).
        #[arg(long, value_name = "SKILL")]
        #[serde(default)]
        skill: Option<String>,
        /// Spend Bonus Action instead of Action (e.g. Master of Tactics).
        #[arg(long)]
        #[serde(default)]
        bonus: bool,
        /// Act outside your turn (DM ruling).
        #[arg(long)]
        #[serde(default)]
        force: bool,
    },

    /// Take the Search action (Perception reveals hidden hostiles whose Stealth DC is met or beaten).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Search {
        who: String,
        /// Search skill: perception (default), insight, medicine, or survival.
        #[arg(long, default_value = "perception", value_name = "SKILL")]
        #[serde(default = "default_search_skill")]
        skill: String,
        /// Spend Bonus Action instead of Action (e.g. Keen Mind / Inquisitive).
        #[arg(long)]
        #[serde(default)]
        bonus: bool,
        /// Act outside your turn (DM ruling).
        #[arg(long)]
        #[serde(default)]
        force: bool,
    },

    /// Take the Study action (2024 PHB only: Arcana, History, Investigation, Nature, or Religion).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Study {
        who: String,
        /// Optional combatant being studied.
        target: Option<String>,
        /// Study skill: arcana (default), history, investigation, nature, or religion.
        #[arg(long, default_value = "arcana", value_name = "SKILL")]
        #[serde(default = "default_study_skill")]
        skill: String,
        /// Spend Bonus Action instead of Action (e.g. Keen Mind).
        #[arg(long)]
        #[serde(default)]
        bonus: bool,
        /// Act outside your turn (DM ruling).
        #[arg(long)]
        #[serde(default)]
        force: bool,
    },

    /// Voluntarily drop to the ground (free; costs 0 movement and 0 action).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Drop { who: String },

    /// Stand up from Prone (spends half of effective Speed, rounded up to 5 ft).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Stand { who: String },

    /// Stabilize a dying creature at 0 HP within 5 ft (Medicine DC 10 or `--kit` for Healer's Kit).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Stabilize {
        healer: String,
        target: String,
        /// Spend 1 `healers-kit` resource to stabilize automatically without a Medicine check.
        #[arg(long)]
        #[serde(default)]
        kit: bool,
        /// Act outside your turn (DM ruling).
        #[arg(long)]
        #[serde(default)]
        force: bool,
    },

    /// Drink or administer a healing potion (2014: Action; 2024: Bonus Action).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Potion {
        who: String,
        /// Target ally within 5 ft to administer the potion to (omit to drink yourself).
        #[arg(long, value_name = "NAME")]
        #[serde(default)]
        target: Option<String>,
        /// Potion tier or resource id: healing-potion (default), greater, superior, or supreme.
        #[arg(long, default_value = "healing-potion", value_name = "TIER")]
        #[serde(default = "default_potion_item")]
        item: String,
        /// Act outside your turn (DM ruling).
        #[arg(long)]
        #[serde(default)]
        force: bool,
    },

    /// Apply damage from an expression or flat number.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Damage {
        target: String,
        expression: String,
        #[arg(long = "type", value_name = "T")]
        damage_type: Option<String>,
        #[arg(long)]
        crit: bool,
        /// The damage is a melee blow that knocks out at 0 HP instead of killing.
        #[arg(long)]
        nonlethal: bool,
    },

    /// Heal a creature.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Heal {
        target: String,
        expression: String,
        /// Creature whose healing is being applied.
        #[arg(long = "from", value_name = "NAME")]
        from: Option<String>,
        /// Spend one spell slot of this level from --from (prefer `cast`).
        #[arg(long, value_name = "N", requires = "from")]
        slot: Option<i32>,
    },

    /// Roll a saving throw.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Save {
        who: String,
        ability: String,
        dc: i32,
        #[arg(long)]
        adv: bool,
        #[arg(long)]
        dis: bool,
        /// Do not automatically spend Legendary Resistance if this save fails.
        #[arg(long, conflicts_with = "use_legendary_resist")]
        #[serde(default)]
        no_legendary_resist: bool,
        /// Explicitly spend Legendary Resistance if this save fails (including Manual policy).
        #[arg(long, conflicts_with = "no_legendary_resist")]
        #[serde(default)]
        use_legendary_resist: bool,
        /// Spend an active bonus die on this saving throw.
        #[arg(long)]
        #[serde(default)]
        use_bi: bool,
        /// Spend Heroic Inspiration (2014: Advantage; 2024: post-roll reroll) on this save.
        #[arg(long, alias = "use-heroic-inspiration")]
        #[serde(default)]
        use_inspiration: bool,
    },

    /// Roll a skill or ability check.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Check {
        who: String,
        skill_or_ability: String,
        dc: i32,
        #[arg(long)]
        adv: bool,
        #[arg(long)]
        dis: bool,
        #[arg(long, default_value_t = 0)]
        bonus: i32,
        /// Spend an active bonus die on this ability check.
        #[arg(long)]
        #[serde(default)]
        use_bi: bool,
        /// Spend Heroic Inspiration (2014: Advantage; 2024: post-roll reroll) on this check.
        #[arg(long, alias = "use-heroic-inspiration")]
        #[serde(default)]
        use_inspiration: bool,
    },

    /// Roll an arbitrary dice expression.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Roll {
        expression: String,
        #[arg(long)]
        adv: bool,
        #[arg(long)]
        dis: bool,
        #[arg(long)]
        dc: Option<i32>,
        /// Critical hit: double every damage die (modifiers once). Same in 2014 and 2024.
        #[arg(long)]
        crit: bool,
    },

    /// Cast an owned ability.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Cast {
        who: String,
        ability: String,
        targets: Vec<String>,
        #[arg(long)]
        option: Option<usize>,
        #[arg(long)]
        slot: Option<i32>,
        /// Declare a material component verbatim (required for costly or
        /// consumed materials; logged, never matched against inventory).
        #[arg(long, value_name = "TEXT")]
        material: Option<String>,
        /// DM override: skip component declarations (logged as COMPONENTS IGNORED).
        #[arg(long)]
        ignore_components: bool,
        /// Confirm that the DM will settle effects that the engine cannot apply.
        #[arg(long, action = clap::ArgAction::SetTrue)]
        #[serde(default)]
        confirm_manual: Option<bool>,
        #[arg(long)]
        adv: bool,
        #[arg(long)]
        dis: bool,
        #[arg(long)]
        no_reactions: bool,
        /// Knock out instead of kill if a melee attack drops the target to 0 HP (2024 PHB).
        #[arg(long)]
        nonlethal: bool,
        /// Act outside your turn with a non-reaction ability (readied action, DM ruling).
        #[arg(long)]
        force: bool,
        /// Creature the new persistent zone never affects (repeatable).
        #[arg(long = "exempt", value_name = "NAME")]
        #[serde(default)]
        exempt: Vec<String>,
        /// The new persistent zone is not anchored (collapses at the start of
        /// the caster's next turn).
        #[arg(long)]
        #[serde(default)]
        unanchored: bool,
        /// Place a `line`-shaped zone as a ring wall (DEC-B2-24).
        #[arg(long)]
        #[serde(default)]
        ring: bool,
        /// Selected side of a wall: `near` or `far` (DEC-B2-25).
        #[arg(long, value_enum, value_name = "near|far")]
        #[serde(default)]
        side: Option<ZoneSideArg>,
        /// A straight wall's near-side normal (DEC-B2-23).
        #[arg(long, value_enum, value_name = "north|east|south|west")]
        #[serde(default)]
        facing: Option<FacingArg>,
        /// Do not automatically spend Legendary Resistance on failed saves from this command.
        #[arg(long, conflicts_with = "use_legendary_resist")]
        #[serde(default)]
        no_legendary_resist: bool,
        /// Explicitly spend Legendary Resistance on failed saves from this command.
        #[arg(long, conflicts_with = "no_legendary_resist")]
        #[serde(default)]
        use_legendary_resist: bool,
        /// Reactivate an ongoing concentration ability (`sustained_action`) without spending a slot.
        #[arg(long)]
        #[serde(default)]
        sustain: bool,
        /// Variable resource pool points to spend (for abilities with `cost.variable: true`).
        #[arg(long, value_name = "N")]
        #[serde(default)]
        amount: Option<u32>,
        /// Apply a Metamagic option (`quickened`, `subtle`, or `empowered`).
        #[arg(long, value_enum)]
        #[serde(default)]
        metamagic: Option<MetamagicArg>,
        /// Cast from a Spell Scroll (consumes scroll instead of a spell slot; checks class list & DC 10+level).
        #[arg(long)]
        #[serde(default)]
        scroll: bool,
    },

    /// Use an owned ability or a creature attack.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Use {
        who: String,
        ability: String,
        targets: Vec<String>,
        #[arg(long)]
        option: Option<usize>,
        #[arg(long)]
        slot: Option<i32>,
        /// Declare a material component verbatim (required for costly or
        /// consumed materials; logged, never matched against inventory).
        #[arg(long, value_name = "TEXT")]
        material: Option<String>,
        /// DM override: skip component declarations (logged as COMPONENTS IGNORED).
        #[arg(long)]
        ignore_components: bool,
        /// Confirm that the DM will settle effects that the engine cannot apply.
        #[arg(long, action = clap::ArgAction::SetTrue)]
        #[serde(default)]
        confirm_manual: Option<bool>,
        #[arg(long)]
        adv: bool,
        #[arg(long)]
        dis: bool,
        #[arg(long)]
        no_reactions: bool,
        /// Knock out instead of kill if a melee attack drops the target to 0 HP (2024 PHB).
        #[arg(long)]
        nonlethal: bool,
        /// Act outside your turn with a non-reaction ability (readied action, DM ruling).
        #[arg(long)]
        force: bool,
        /// Do not automatically spend Legendary Resistance on failed saves from this command.
        #[arg(long, conflicts_with = "use_legendary_resist")]
        #[serde(default)]
        no_legendary_resist: bool,
        /// Explicitly spend Legendary Resistance on failed saves from this command.
        #[arg(long, conflicts_with = "no_legendary_resist")]
        #[serde(default)]
        use_legendary_resist: bool,
        /// Reactivate an ongoing concentration ability (`sustained_action`) without spending a slot.
        #[arg(long)]
        #[serde(default)]
        sustain: bool,
        /// Variable resource pool points to spend (for abilities with `cost.variable: true`).
        #[arg(long, value_name = "N")]
        #[serde(default)]
        amount: Option<u32>,
        /// Apply a Metamagic option (`quickened`, `subtle`, or `empowered`).
        #[arg(long, value_enum)]
        #[serde(default)]
        metamagic: Option<MetamagicArg>,
    },

    /// Execute an off-turn Legendary Action for a boss creature.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Legendary {
        boss: String,
        ability: String,
        targets: Vec<String>,
        /// Area center (`X,Y` cell, zone id, or combatant name).
        #[arg(long, value_name = "POS", conflicts_with = "aim")]
        #[serde(default)]
        pos: Option<String>,
        /// Aim anchor for a directional self-origin area.
        #[arg(long, value_name = "TARGET", conflicts_with = "pos")]
        #[serde(default)]
        aim: Option<String>,
        #[arg(long)]
        #[serde(default)]
        option: Option<usize>,
        #[arg(long)]
        #[serde(default)]
        slot: Option<i32>,
        #[arg(long, value_name = "TEXT")]
        #[serde(default)]
        material: Option<String>,
        #[arg(long)]
        #[serde(default)]
        ignore_components: bool,
        #[arg(long, action = clap::ArgAction::SetTrue)]
        #[serde(default)]
        confirm_manual: Option<bool>,
        #[arg(long)]
        #[serde(default)]
        adv: bool,
        #[arg(long)]
        #[serde(default)]
        dis: bool,
        #[arg(long)]
        #[serde(default)]
        no_reactions: bool,
        #[arg(long)]
        #[serde(default)]
        nonlethal: bool,
        #[arg(long = "exempt", value_name = "NAME")]
        #[serde(default)]
        exempt: Vec<String>,
        #[arg(long)]
        #[serde(default)]
        unanchored: bool,
        #[arg(long)]
        #[serde(default)]
        ring: bool,
        #[arg(long, value_enum, value_name = "near|far")]
        #[serde(default)]
        side: Option<ZoneSideArg>,
        #[arg(long, value_enum, value_name = "north|east|south|west")]
        #[serde(default)]
        facing: Option<FacingArg>,
        /// Do not automatically spend Legendary Resistance on failed saves from this command.
        #[arg(long, conflicts_with = "use_legendary_resist")]
        #[serde(default)]
        no_legendary_resist: bool,
        /// Explicitly spend Legendary Resistance on failed saves from this command.
        #[arg(long, conflicts_with = "no_legendary_resist")]
        #[serde(default)]
        use_legendary_resist: bool,
    },

    /// Execute a Lair Action at the initiative-20 lair node.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Lair {
        ability: String,
        targets: Vec<String>,
        /// Area center (`X,Y` cell, zone id, or combatant name).
        #[arg(long, value_name = "POS", conflicts_with = "aim")]
        #[serde(default)]
        pos: Option<String>,
        /// Aim anchor for a directional self-origin area.
        #[arg(long, value_name = "TARGET", conflicts_with = "pos")]
        #[serde(default)]
        aim: Option<String>,
        #[arg(long)]
        #[serde(default)]
        option: Option<usize>,
        #[arg(long)]
        #[serde(default)]
        slot: Option<i32>,
        #[arg(long, value_name = "TEXT")]
        #[serde(default)]
        material: Option<String>,
        #[arg(long)]
        #[serde(default)]
        ignore_components: bool,
        #[arg(long, action = clap::ArgAction::SetTrue)]
        #[serde(default)]
        confirm_manual: Option<bool>,
        #[arg(long)]
        #[serde(default)]
        adv: bool,
        #[arg(long)]
        #[serde(default)]
        dis: bool,
        #[arg(long)]
        #[serde(default)]
        no_reactions: bool,
        #[arg(long)]
        #[serde(default)]
        nonlethal: bool,
        #[arg(long = "exempt", value_name = "NAME")]
        #[serde(default)]
        exempt: Vec<String>,
        #[arg(long)]
        #[serde(default)]
        unanchored: bool,
        #[arg(long)]
        #[serde(default)]
        ring: bool,
        #[arg(long, value_enum, value_name = "near|far")]
        #[serde(default)]
        side: Option<ZoneSideArg>,
        #[arg(long, value_enum, value_name = "north|east|south|west")]
        #[serde(default)]
        facing: Option<FacingArg>,
        /// Do not automatically spend Legendary Resistance on failed saves from this command.
        #[arg(long, conflicts_with = "use_legendary_resist")]
        #[serde(default)]
        no_legendary_resist: bool,
        /// Explicitly spend Legendary Resistance on failed saves from this command.
        #[arg(long, conflicts_with = "no_legendary_resist")]
        #[serde(default)]
        use_legendary_resist: bool,
    },

    /// Add or remove a condition.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Condition {
        #[command(subcommand)]
        command: ConditionCommand,
    },

    /// Move a combatant to another zone or grid cell.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Move {
        who: String,
        /// Destination zone (grid: any free cell with that zone tag).
        #[arg(conflicts_with = "to")]
        zone: Option<String>,
        /// Exact grid destination, for example `--to 3,2`.
        #[arg(long, value_name = "X,Y")]
        to: Option<String>,
        /// Skip opportunity attacks from creatures being left.
        #[arg(long)]
        no_oa: bool,
    },

    /// Inspect or remove active persistent zones.
    Zone {
        #[command(subcommand)]
        command: ZoneCommand,
    },

    /// Prepare one response to a perceivable trigger (Ready action).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Ready {
        who: String,
        /// Perceivable circumstance, recorded in the combat log.
        #[arg(long)]
        trigger: String,
        /// Structured trigger kind used for automatic matching.
        #[arg(long = "on", value_enum, default_value_t = ReadyTriggerArg::Manual)]
        on: ReadyTriggerArg,
        /// Weapon attack id for the response.
        #[arg(long, conflicts_with_all = ["unarmed", "ability", "zone", "to"])]
        attack: Option<String>,
        /// Unarmed Strike response.
        #[arg(long, conflicts_with_all = ["ability", "zone", "to"])]
        unarmed: bool,
        /// Owned action ability for the response.
        #[arg(long, conflicts_with_all = ["zone", "to"])]
        ability: Option<String>,
        /// Confirm manual settlement when preparing a spell with manual effects.
        #[arg(long, action = clap::ArgAction::SetTrue)]
        #[serde(default)]
        confirm_manual: Option<bool>,
        /// Response target; targeted responses default to the triggering creature.
        #[arg(long, conflicts_with_all = ["zone", "to"])]
        target: Option<String>,
        /// Movement response destination zone.
        #[arg(long, conflicts_with = "to")]
        zone: Option<String>,
        /// Movement response exact grid cell `X,Y`.
        #[arg(long, value_name = "X,Y")]
        to: Option<String>,
    },

    /// Fire a prepared response explicitly (DM trigger).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Trigger {
        who: String,
        /// Creature that caused the trigger; used when the response has no stored target.
        #[arg(long)]
        source: Option<String>,
    },

    /// Accept or pass a pending player reaction from `status`.
    ///
    /// 存档启用成长协议后，处理前取得 SAVE 锁。
    Reaction { id: String, answer: ReactionAnswer },

    /// Continue a long casting handed off from the campaign clock.
    LongCast {
        #[command(subcommand)]
        action: LongCastCmd,
    },
    /// Inspect or explicitly close a saved campaign encounter.
    ///
    /// 存档启用成长协议后，登记与结束在写入前取得 SAVE 锁。
    Encounter {
        #[command(subcommand)]
        action: EncounterCmd,
    },

    /// Clear a prepared response without triggering it.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    ReadyClear { who: String },

    /// Take off or change altitude in a grid scene.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Fly {
        who: String,
        /// Height above the local floor in feet (0 lands).
        altitude_ft: i32,
    },

    /// Resolve a fall, rolling the R-09 landing check and the 2024 liquid
    /// landing reaction. Needs a save that has explicit spatial state.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Fall {
        who: String,
        /// Pre-rolled Acrobatics total for the R-09 check (DM override).
        #[arg(long)]
        landing_check: Option<i32>,
        /// Pre-rolled liquid-landing total (DM override).
        #[arg(long)]
        liquid_check: Option<i32>,
        /// Ability used for the 2024 liquid-landing reaction.
        #[arg(long, value_enum, default_value_t = LiquidAbilityArg::Dex)]
        liquid: LiquidAbilityArg,
    },

    /// Interact with a scene object.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Interact {
        who: String,
        object: String,
        /// 1-based option number for an object with an options list.
        #[arg(long)]
        option: Option<usize>,
    },

    /// Print zones, edges, objects, triggers and positions.
    Scene,

    /// Render a tactical ASCII map (Grid or ToTM) with optional `--player` fog of war.
    Map {
        /// Viewport radius in grid cells around `--center` (grid scenes only).
        #[arg(long, value_name = "N")]
        #[serde(default)]
        radius: Option<i32>,
        /// Center of the viewport: combatant name or `X,Y` cell.
        #[arg(long, value_name = "WHO|X,Y")]
        #[serde(default)]
        center: Option<String>,
    },

    /// Roll a death saving throw.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Deathsave { who: String },

    /// End the current turn and start the next one.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Next,

    /// Execute one non-PC turn (or consecutive non-PC turns with `--until-pc`) using the combat AI.
    /// Refuses (fail-closed, zero mutation) if the active combatant is a PC, and pauses on any player reaction.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    StepAi {
        /// Keep stepping consecutive non-PC turns until a PC turn, a player reaction, or combat ends.
        #[arg(long)]
        #[serde(default)]
        until_pc: bool,
        /// AI strategy (`search` default, or `utility` / `legacy`).
        #[arg(long, value_enum, default_value_t = AiStrategyArg::Search)]
        #[serde(default)]
        ai: AiStrategyArg,
    },

    /// Execute a semicolon-separated sequence of state commands in one invocation.
    /// Parses and validates every sub-command before step 1 runs; stops on error or pending player reaction.
    ///
    /// 存档启用成长协议后，本命令的写步骤在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Batch {
        /// Semicolon-separated sub-commands, e.g. `"move Aria near; attack Aria Goblin_1 longsword; next"`.
        commands: String,
    },

    /// Print a single-screen turn brief for the active (or named) combatant (DM-only, read-only).
    TurnBrief {
        /// Combatant name (defaults to the current active combatant).
        who: Option<String>,
    },

    /// Print the encounter log.
    Log {
        /// Print only the last N lines.
        #[arg(long)]
        tail: Option<usize>,
        /// Hide DCs and their formulas from the displayed log.
        #[arg(long)]
        hide_dc: bool,
    },

    /// Apply a short or long rest.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Rest {
        #[arg(value_enum)]
        kind: RestKindArg,
        /// Combatant name or `all` (living party members only).
        who: String,
        /// Short rest: spend this many Hit Dice (die + Con each).
        #[arg(long)]
        hd: Option<u32>,
        /// Long rest: confirm each target ate and drank for 2014 exhaustion recovery.
        #[arg(long)]
        food_and_water: bool,
    },

    /// Persistent party state between encounters (`party-state.yaml` in the save).
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Party {
        #[command(subcommand)]
        command: PartyCommand,
    },

    /// Wake dormant creatures matching a name, creature id or tag.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Activate { name: String },

    /// Add new combatants to an encounter that already exists. Mid-fight
    /// additions enter the initiative order by total (rolled per combatant,
    /// or `--initiative`); one inserted at or before the current turn
    /// position does not act in the running round. Added combatants join
    /// awake, and the party side writes back to party-state as usual.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        /// Creatures to add: `id[:count][@zone]` (repeatable). The zone
        /// defaults to the encounter's party zone.
        #[arg(long = "creature", value_name = "ID[:N][@ZONE]", required = true)]
        creatures: Vec<String>,
        /// Side for the new combatants, for example `party` or `enemy`
        /// (default: each creature's own side).
        #[arg(long, value_name = "SIDE")]
        side: Option<String>,
        /// Fixed initiative total for every added combatant (omit to roll
        /// d20 + initiative bonus per combatant). Needs an initiative order;
        /// before `init` the added combatants are simply added to the fight.
        #[arg(long, value_name = "N")]
        initiative: Option<i32>,
    },

    /// Inspect and validate campaign content without loading an encounter.
    ///
    /// 存档启用成长协议后，当 --out 指向已启用协议的存档内时，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法与 pack --dry-run 仍可用；--out 在任何存档之外时按存档外写入允许。没有协议文件的存档保持既有行为，不自动初始化。
    Content {
        #[command(subcommand)]
        command: ContentCommand,
    },

    /// Play an encounter once or run a Monte Carlo batch.
    Simulate {
        /// Build this encounter, like `new`.
        #[arg(long, value_name = "ID", conflicts_with_all = ["from_state", "state"])]
        encounter: Option<String>,
        /// Comma-separated party creature ids (used with --encounter).
        #[arg(long, value_name = "A,B,C")]
        party: Option<String>,
        /// Continue from a saved state name or path.
        #[arg(long = "from-state", value_name = "NAME", conflicts_with = "state")]
        from_state: Option<PathBuf>,
        /// Number of runs (1 = play-by-play).
        #[arg(long, default_value_t = 1)]
        runs: u32,
        /// Round limit; a run that reaches it is a timeout.
        #[arg(long = "max-rounds", default_value_t = 100)]
        max_rounds: u32,
        /// Worker threads for a Monte Carlo run (default: all cores).
        #[arg(long)]
        threads: Option<usize>,
        /// Fight inside a boss creature's lair when building `--encounter`.
        #[arg(long)]
        #[serde(default)]
        in_lair: bool,
        /// AI strategy for automated turns (`search` default, or `utility` / `legacy`).
        #[arg(long, value_enum, default_value_t = AiStrategyArg::Search)]
        #[serde(default)]
        ai: AiStrategyArg,
    },

    /// Assess encounter XP budget and difficulty (read-only; writes no files).
    Budget {
        /// Comma-separated PC levels (1–20), e.g. `5,5,5,5`.
        #[arg(long, value_name = "LEVELS")]
        party: String,
        /// Comma-separated monster specs `id[:count]` (repeatable), e.g. `troll:2,mage:1`.
        #[arg(long = "monsters", value_name = "ID[:N],...")]
        #[serde(default)]
        monsters: Vec<String>,
        /// Comma-separated raw CR specs `cr[:count]` (repeatable), e.g. `3:2,5:1`.
        #[arg(long = "cr", value_name = "CR[:N],...")]
        #[serde(default)]
        cr: Vec<String>,
    },

    /// Assess dynamic encounter balance via static XP budget + Monte Carlo simulation (read-only).
    Balance {
        /// Foes: `id[:count][@zone]` (comma-separated or repeatable), e.g. `goblin:4`.
        #[arg(long = "foe", value_name = "ID[:N][@ZONE]", required = true)]
        foes: Vec<String>,
        /// Comma-separated party creature ids (default: the campaign party).
        #[arg(long, value_name = "A,B,C")]
        party: Option<String>,
        /// Apply current wounded HP, depleted slots/resources, and conditions from `party-state.yaml`.
        #[arg(long)]
        #[serde(default)]
        from_party_state: bool,
        /// Number of Monte Carlo runs (default: 200).
        #[arg(long, default_value_t = 200)]
        runs: u32,
        /// Round limit per simulated run (default: 50).
        #[arg(long = "max-rounds", default_value_t = 50)]
        max_rounds: u32,
        /// Target difficulty tier (`low`, `moderate`, `high`, `easy`, `medium`, `hard`, `deadly`).
        #[arg(long, value_name = "TIER")]
        target_tier: Option<String>,
        /// Starting distance in feet between party and foes (default: 30).
        #[arg(long, default_value_t = 30)]
        distance: i32,
        /// Lighting: bright, dim, or dark.
        #[arg(long, default_value = "bright")]
        light: String,
        /// Fight inside a boss creature's lair.
        #[arg(long)]
        #[serde(default)]
        in_lair: bool,
        /// AI strategy (`search` default, or `utility` / `legacy`).
        #[arg(long, value_enum, default_value_t = AiStrategyArg::Search)]
        #[serde(default)]
        ai: AiStrategyArg,
        /// Worker threads for Monte Carlo (default: all cores).
        #[arg(long)]
        threads: Option<usize>,
    },

    /// Estimate Theater of the Mind AoE target count using 2014 DMG p.249 rules (read-only).
    Aoe {
        /// Area shape: cone, cube, cylinder, line, or sphere.
        #[arg(long, value_enum)]
        shape: AoeShapeArg,
        /// Size in feet (cone/line length, cube side, or sphere/cylinder radius).
        #[arg(long, value_name = "FEET")]
        size: i32,
        /// Target density adjustment: normal, clustered, or spread.
        #[arg(long, value_enum, default_value_t = AoeDensityArg::Normal)]
        #[serde(default)]
        density: AoeDensityArg,
    },

    /// Transform into or revert from a creature form overlay (Wild Shape / Polymorph).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁。
    Form {
        who: String,
        /// Target creature id (omit when passing `--revert`).
        #[arg(required_unless_present = "revert")]
        creature: Option<String>,
        /// Revert the active form overlay back to the base creature.
        #[arg(long)]
        #[serde(default)]
        revert: bool,
        /// Form mode: `wild_shape` (default) or `polymorph`.
        #[arg(long, value_enum, default_value_t = FormModeArg::WildShape)]
        #[serde(default)]
        mode: FormModeArg,
        /// Optional 2024 temporary HP override.
        #[arg(long = "temp-hp", value_name = "N")]
        #[serde(default)]
        temp_hp: Option<i32>,
    },

    /// Conjure a concentration-linked template summon into the encounter.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁。
    Summon {
        caster: String,
        /// Template creature id in the content registry.
        creature: String,
        /// Custom combatant name for the summoned creature.
        #[arg(long, value_name = "NAME")]
        #[serde(default)]
        alias: Option<String>,
        /// Cast spell level for template scaling.
        #[arg(long, value_name = "N")]
        #[serde(default)]
        level: Option<u32>,
        /// Duration in rounds (auto-dismissed when expired).
        #[arg(long, value_name = "ROUNDS")]
        #[serde(default)]
        duration: Option<u32>,
        /// Linked concentration ability id (auto-dismissed if concentration breaks).
        #[arg(long, value_name = "ABILITY")]
        #[serde(default)]
        concentration: Option<String>,
        /// Placement zone override.
        #[arg(long, value_name = "ZONE", conflicts_with = "cell")]
        #[serde(default)]
        zone: Option<String>,
        /// Placement grid cell `X,Y` override.
        #[arg(long, value_name = "X,Y")]
        #[serde(default)]
        cell: Option<String>,
    },

    /// Mount a creature (shares position; controlled by default).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁。
    Mount {
        rider: String,
        mount: String,
        /// Treat the mount as independent rather than controlled.
        #[arg(long)]
        #[serde(default)]
        independent: bool,
    },

    /// Dismount from a mount (pass `--forced` to roll DEX DC 10).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁。
    Dismount {
        rider: String,
        /// Forced dismount: requires a DEX DC 10 saving throw.
        #[arg(long)]
        #[serde(default)]
        forced: bool,
    },

    /// Attach or extinguish a carried dynamic light source on a combatant.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁。
    Light {
        who: String,
        /// Bright light radius in feet (default: 20).
        #[arg(long, default_value_t = 20)]
        #[serde(default = "default_light_bright")]
        bright: i32,
        /// Additional dim light radius in feet beyond bright light (default: 20).
        #[arg(long, default_value_t = 20)]
        #[serde(default = "default_light_dim")]
        dim: i32,
        /// Optional label (e.g. `torch`, `lantern`, `light-cantrip`).
        #[arg(long)]
        #[serde(default)]
        label: Option<String>,
        /// Extinguish the carried light source.
        #[arg(long)]
        #[serde(default)]
        off: bool,
    },

    /// Swap active weapon (2024: free draw/stow per attack; 2014: once per turn).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁。
    Swap { who: String, weapon: String },
}

#[derive(Debug, Subcommand, Serialize, Deserialize)]
pub enum ContentCommand {
    /// List loaded content items and their source files.
    List {
        #[arg(long, value_name = "KIND")]
        kind: Option<String>,
    },
    /// Print one item as JSON, including its kind and source file.
    Show { id: String },
    /// Validate references, expressions and TODO notes.
    Check,
    /// List, show or verify loaded content packs.
    ///
    /// 存档启用成长协议后，当 --out 指向已启用协议的存档内时，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；--dry-run 只读仍可用；--out 在任何存档之外时按存档外写入允许。没有协议文件的存档保持既有行为，不自动初始化。
    Pack {
        #[command(subcommand)]
        command: PackCommand,
    },
    /// Extract the SRD rules prose that 5e-database does not carry.
    ///
    /// 存档启用成长协议后，当 --out 指向已启用协议的存档内时，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。--out 在任何存档之外时按存档外写入允许。没有协议文件的存档保持既有行为，不自动初始化。
    ImportSrdProse {
        /// Currently only `2024` has prose gaps.
        #[arg(long, value_name = "EDITION")]
        edition: String,
        /// A pdf2md `index/` directory containing `manifest.json` and pages.
        #[arg(long, value_name = "DIR")]
        index: PathBuf,
        /// Output directory for `<pack-id>.pack.json`.
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
    },
    /// Import SRD 5.1 / 5.2.1 JSON (5e-database) into content packs.
    ///
    /// 存档启用成长协议后，当 --out 指向已启用协议的存档内时，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。--out 在任何存档之外时按存档外写入允许。没有协议文件的存档保持既有行为，不自动初始化。
    ImportSrdPack {
        /// `2014` or `2024`.
        #[arg(long, value_name = "EDITION")]
        edition: String,
        /// Directory holding `5e-SRD-*.json`.
        #[arg(long, value_name = "DIR")]
        src: PathBuf,
        /// Output directory for `<pack-id>.pack.json`.
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
    },
    /// Convert SRD 5.1 JSON (5e-database) into library YAML.
    ///
    /// 存档启用成长协议后，当 --out 指向已启用协议的存档内时，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。--out 在任何存档之外时按存档外写入允许。没有协议文件的存档保持既有行为，不自动初始化。
    ImportSrd {
        /// `5e-SRD-Monsters.json`.
        #[arg(long, value_name = "FILE")]
        monsters: Option<PathBuf>,
        /// `5e-SRD-Spells.json`.
        #[arg(long, value_name = "FILE")]
        spells: Option<PathBuf>,
        /// Output directory (writes srd-monsters.yaml / srd-spells.yaml).
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
        /// Library dirs whose hand-made ids win (repeatable).
        #[arg(long = "skip-ids-from", value_name = "DIR")]
        skip_ids_from: Vec<PathBuf>,
    },
}

#[derive(Debug, Subcommand, Serialize, Deserialize)]
pub enum PackCommand {
    /// List loaded packs and their metadata.
    List,
    /// Print one pack's metadata as JSON.
    Show { id: String },
    /// Verify loaded packs and run the content check.
    Verify,
    /// Build a full-book pack from a local pdf2md index.
    ///
    /// 存档启用成长协议后，当 --out 指向已启用协议的存档内时，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；--dry-run 只读仍可用；--out 在任何存档之外时按存档外写入允许。没有协议文件的存档保持既有行为，不自动初始化。
    Build {
        /// `2014` or `2024`.
        #[arg(long, value_name = "EDITION")]
        edition: String,
        /// `phb`, `dmg` or `mm`.
        #[arg(long, value_name = "BOOK")]
        book: String,
        /// A pdf2md `index/` directory containing `manifest.json` and pages.
        #[arg(long, value_name = "DIR")]
        index: PathBuf,
        /// Output directory for `<pack-id>.pack.json` (outside Git).
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
        /// Validate and report without writing any pack file.
        #[arg(long)]
        dry_run: bool,
    },
    /// Validate full packs and stage a release bundle with a manifest.
    ///
    /// 存档启用成长协议后，当 --out 指向已启用协议的存档内时，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；--dry-run 只读仍可用；--out 在任何存档之外时按存档外写入允许。没有协议文件的存档保持既有行为，不自动初始化。
    Release {
        /// Directory holding locally built `*.pack.json` full packs.
        #[arg(long, value_name = "DIR")]
        packs: PathBuf,
        /// Output directory for the packs and `full-packs-manifest.json`.
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,
        /// Validate and print the manifest without writing files.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Subcommand, Serialize, Deserialize)]
pub enum ConditionCommand {
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Add {
        who: String,
        condition: String,
        #[arg(long, conflicts_with_all = ["minutes", "permanent", "until"])]
        rounds: Option<u32>,
        #[arg(long, conflicts_with_all = ["rounds", "permanent", "until"])]
        minutes: Option<u32>,
        #[arg(long, conflicts_with_all = ["rounds", "minutes", "until"])]
        permanent: bool,
        #[arg(long, value_enum, conflicts_with = "until_end_of_turn")]
        until: Option<UntilArg>,
        /// Backwards-compatible shorthand: ends at the named creature's next turn.
        #[arg(long = "until-end-of-turn", value_name = "NAME")]
        until_end_of_turn: Option<String>,
        /// Creature whose next turn ends the condition (defaults to the target).
        #[arg(long = "until-subject", value_name = "NAME")]
        until_subject: Option<String>,
        #[arg(long)]
        source: Option<String>,
        #[arg(long)]
        linked: Option<String>,
        /// Exhaustion level (1 through the ruleset maximum).
        #[arg(long)]
        level: Option<u32>,
        /// Repeated save: `ABILITY:DC`, for example `wis:13`.
        #[arg(long = "save-ends", value_name = "ABILITY:DC")]
        save_ends: Option<String>,
    },
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Remove { who: String, condition: String },
}

#[derive(Debug, Subcommand, Serialize, Deserialize)]
pub enum ZoneCommand {
    /// Print every active persistent zone (text, or JSON with `--json`).
    List,
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Remove { id: String },
    /// Move a fixed persistent zone to another cell, creature or scene zone.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Move {
        id: String,
        /// Destination `X,Y`, creature name, or scene zone name.
        destination: String,
        /// Allow the move outside the source's turn (DM ruling).
        #[arg(long)]
        force: bool,
    },
    /// Let a creature try to escape the zone's `escape` condition.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Escape {
        id: String,
        creature: String,
        /// Allow the attempt outside the creature's turn (DM ruling).
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize)]
pub enum LiquidAbilityArg {
    Str,
    Dex,
}

impl From<LiquidAbilityArg> for FallAbility {
    fn from(value: LiquidAbilityArg) -> Self {
        match value {
            LiquidAbilityArg::Str => Self::Strength,
            LiquidAbilityArg::Dex => Self::Dexterity,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize)]
pub enum UntilArg {
    StartOfSourceNextTurn,
    EndOfSourceNextTurn,
    StartOfTargetNextTurn,
    EndOfTargetNextTurn,
}

impl From<UntilArg> for crate::content::schema::DurationUntil {
    fn from(value: UntilArg) -> Self {
        match value {
            UntilArg::StartOfSourceNextTurn => Self::StartOfSourceNextTurn,
            UntilArg::EndOfSourceNextTurn => Self::EndOfSourceNextTurn,
            UntilArg::StartOfTargetNextTurn => Self::StartOfTargetNextTurn,
            UntilArg::EndOfTargetNextTurn => Self::EndOfTargetNextTurn,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize)]
pub enum ShoveModeArg {
    KnockDown,
    Away,
}

impl From<ShoveModeArg> for ShoveMode {
    fn from(value: ShoveModeArg) -> Self {
        match value {
            ShoveModeArg::KnockDown => Self::KnockDown,
            ShoveModeArg::Away => Self::Away,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelpKindArg {
    #[default]
    Attack,
    Check,
}

impl From<HelpKindArg> for engine::HelpKind {
    fn from(value: HelpKindArg) -> Self {
        match value {
            HelpKindArg::Attack => Self::Attack,
            HelpKindArg::Check => Self::Check,
        }
    }
}

fn default_search_skill() -> String {
    "perception".to_string()
}

fn default_study_skill() -> String {
    "arcana".to_string()
}

fn default_potion_item() -> String {
    "healing-potion".to_string()
}

fn default_light_bright() -> i32 {
    20
}

fn default_light_dim() -> i32 {
    20
}

#[derive(Debug, Default, Clone, Copy, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormModeArg {
    #[default]
    WildShape,
    Polymorph,
}

impl From<FormModeArg> for crate::state::FormMode {
    fn from(value: FormModeArg) -> Self {
        match value {
            FormModeArg::WildShape => Self::WildShape,
            FormModeArg::Polymorph => Self::Polymorph,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickModeArg {
    #[default]
    Grid,
    Totm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AoeShapeArg {
    Cone,
    Cube,
    Cylinder,
    Line,
    Sphere,
}

impl AoeShapeArg {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cone => "cone",
            Self::Cube => "cube",
            Self::Cylinder => "cylinder",
            Self::Line => "line",
            Self::Sphere => "sphere",
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AoeDensityArg {
    #[default]
    Normal,
    Clustered,
    Spread,
}

impl AoeDensityArg {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Clustered => "clustered",
            Self::Spread => "spread",
        }
    }
}

#[derive(Debug, Default, Clone, Copy, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiStrategyArg {
    Legacy,
    Utility,
    #[default]
    Search,
}

impl From<AiStrategyArg> for AiStrategy {
    fn from(value: AiStrategyArg) -> Self {
        match value {
            AiStrategyArg::Legacy => Self::LegacyHeuristic,
            AiStrategyArg::Utility => Self::Utility,
            AiStrategyArg::Search => Self::Search,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize)]
pub enum ReadyTriggerArg {
    Manual,
    EnterReach,
    Attacked,
    Ability,
    TurnStart,
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetamagicArg {
    Quickened,
    Subtle,
    Empowered,
}

impl From<MetamagicArg> for crate::content::schema::MetamagicKind {
    fn from(value: MetamagicArg) -> Self {
        match value {
            MetamagicArg::Quickened => Self::Quickened,
            MetamagicArg::Subtle => Self::Subtle,
            MetamagicArg::Empowered => Self::Empowered,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneSideArg {
    Near,
    Far,
}

impl From<ZoneSideArg> for ZoneSide {
    fn from(value: ZoneSideArg) -> Self {
        match value {
            ZoneSideArg::Near => Self::Near,
            ZoneSideArg::Far => Self::Far,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FacingArg {
    North,
    East,
    South,
    West,
}

impl From<FacingArg> for Facing {
    fn from(value: FacingArg) -> Self {
        match value {
            FacingArg::North => Self::North,
            FacingArg::East => Self::East,
            FacingArg::South => Self::South,
            FacingArg::West => Self::West,
        }
    }
}

impl From<ReadyTriggerArg> for ReadyTrigger {
    fn from(value: ReadyTriggerArg) -> Self {
        match value {
            ReadyTriggerArg::Manual => Self::Manual,
            ReadyTriggerArg::EnterReach => Self::EnterReach,
            ReadyTriggerArg::Attacked => Self::Attacked,
            ReadyTriggerArg::Ability => Self::Ability,
            ReadyTriggerArg::TurnStart => Self::TurnStart,
        }
    }
}

#[derive(Debug, Subcommand, Serialize, Deserialize)]
pub enum PartyCommand {
    /// Print current HP, resources and conditions of every party member.
    Show,
    /// Rest outside combat (living members of the manifest party).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Rest {
        #[arg(value_enum)]
        kind: RestKindArg,
        /// Party creature id or `all`.
        who: String,
        /// Short rest: spend this many Hit Dice.
        #[arg(long)]
        hd: Option<u32>,
    },
    /// Set a member's current HP (DM correction, healing outside combat).
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    SetHp { who: String, hp: i32 },
    /// Copy the party from an encounter state into party-state.yaml.
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Sync {
        #[arg(long = "from-state", value_name = "NAME")]
        from_state: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize)]
pub enum RestKindArg {
    Short,
    Long,
}

#[derive(Debug, Clone, Copy, ValueEnum, Serialize, Deserialize)]
pub enum ReactionAnswer {
    Take,
    Pass,
}

#[derive(Debug, Subcommand, Serialize, Deserialize)]
pub enum LongCastCmd {
    /// Show the encounter's attached long castings.
    Status,
    /// Spend the caster's action to continue for this round.
    Continue { id: String },
    /// Pay the recorded spell cost and confirm its manual effects.
    Finish {
        id: String,
        #[arg(long)]
        confirm_manual: bool,
    },
    /// Release concentration without paying the spell cost.
    Interrupt { id: String },
}

#[derive(Debug, Subcommand, Serialize, Deserialize)]
pub enum EncounterCmd {
    /// Show the recorded status of the selected encounter.
    Status,
    /// Confirm that an unregistered encounter belongs to the current campaign and is open.
    Register,
    /// Close an encounter so its snapshot can no longer change the party.
    Close {
        #[arg(long)]
        reason: String,
        /// Confirm that an old encounter belongs to this campaign.
        #[arg(long)]
        confirm_legacy: bool,
    },
}

impl From<RestKindArg> for RestKind {
    fn from(kind: RestKindArg) -> Self {
        match kind {
            RestKindArg::Short => RestKind::Short,
            RestKindArg::Long => RestKind::Long,
        }
    }
}

/// Transition gate (ADV-P1-1pre): the writer-registry row for this invocation.
///
/// The registry lives in the shared `advancement-lock` crate so both CLIs use
/// one list; this match is exhaustive over `Command`, so a new command cannot
/// be added without classifying it here.
// Domain submodules. Public items are re-exported so the paths that existed on
// the single-file module (`crate::cli::quick_yaml`, ...) keep working.
mod batch;
mod content_cmd;
mod game;
mod locks;
mod report;
mod simulate;
mod state_cmd;
mod turn;

pub use simulate::*;

use batch::*;
use content_cmd::*;
use game::*;
use locks::*;
use report::*;
use state_cmd::*;
use turn::*;

pub fn run() -> Result<()> {
    // The clap command tree is large in debug builds and the Windows main
    // thread has a 1 MiB stack. Parse and dispatch on a thread with headroom so
    // small subcommands also start reliably on every platform.
    let handle = std::thread::Builder::new()
        .name("combat-sim-cli".to_string())
        .stack_size(8 * 1024 * 1024)
        .spawn(run_cli)
        .context("start combat-sim CLI thread")?;
    match handle.join() {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

fn run_cli() -> Result<()> {
    let cli = Cli::parse();
    let mut observation = ReactionObservation {
        enabled: playtest::enabled(),
        save: None,
        answer: false,
        waiting: false,
    };
    let started = observation.enabled.then(std::time::Instant::now);
    let result = run_game(cli, &mut observation);
    if observation.answer || observation.waiting {
        if let (Some(save), Some(started)) = (observation.save, started) {
            let elapsed = started.elapsed();
            if let Some(root) = gate::play_root_for_save(&save) {
                playtest::observe(
                    &root,
                    Stage::Reaction,
                    playtest::classify(&result, observation.waiting),
                    playtest::ruleset_for_save(&save),
                    elapsed,
                );
            }
        }
    }
    result
}
