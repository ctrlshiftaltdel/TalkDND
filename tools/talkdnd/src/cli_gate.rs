//! Advancement transition-gate entry mapping and write-target resolution.

use crate::cli_defs::{
    AdvancementCmd, AdventureCmd, ChargenCmd, CheckSubCmd, Cli, Cmd, DataCmd, HandoutCmd,
    IntegrityCmd, LootCmd, NpcCmd, OriginalCmd, RevealCmd, SecretCmd, SettingsCmd, XpCmd,
};
use crate::{
    bastion, bookindex, challenge, charsheet, chase, checkpoint, clocks, entity, graph, handout,
    knowledge, library, memory, rolls, sandbox, save, savedb, service, settings, start, supplies,
    travel, worldtime,
};
use std::path::{Path, PathBuf};

#[rustfmt::skip]
use ::advancement_lock as gate;

/// Translate the CLI knowledge subcommand into a service request.
pub(crate) fn knowledge_request(cmd: knowledge::Cmd) -> service::KnowledgeRequest {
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
pub(crate) fn gate_entry(cli: &Cli) -> &'static str {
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
            | entity::Cmd::Attitude { .. }
            | entity::Cmd::Voice { .. } => "talkdnd:entity-write",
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
        Cmd::Asset { .. } => "talkdnd:asset",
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
                bookindex::Cmd::Show { .. }
                | bookindex::Cmd::Search { .. }
                | bookindex::Cmd::Assets { .. } => "talkdnd:adventure-index-read",
                bookindex::Cmd::Describe { reason, .. } => {
                    if reason.is_some() {
                        "talkdnd:adventure-index-describe-write"
                    } else {
                        "talkdnd:adventure-index-read"
                    }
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
        Cmd::Bastion { cmd } => match cmd {
            bastion::Cmd::Show { .. }
            | bastion::Cmd::Facility {
                cmd: bastion::FacilityCmd::List { .. },
            } => "talkdnd:bastion-read",
            bastion::Cmd::Init { .. }
            | bastion::Cmd::Turn { .. }
            | bastion::Cmd::Facility {
                cmd: bastion::FacilityCmd::Add { .. } | bastion::FacilityCmd::Upgrade { .. },
            } => "talkdnd:bastion-write",
        },
        Cmd::Treasure { .. } => "talkdnd:treasure-roll",
        Cmd::Chase { cmd } => match cmd {
            chase::Cmd::Status { .. } => "talkdnd:chase-read",
            chase::Cmd::Start { .. }
            | chase::Cmd::Dash { .. }
            | chase::Cmd::Step { .. }
            | chase::Cmd::End { .. } => "talkdnd:chase-write",
        },
        Cmd::Challenge { cmd } => match cmd {
            challenge::Cmd::Status { .. } => "talkdnd:challenge-read",
            challenge::Cmd::Start { .. }
            | challenge::Cmd::Check { .. }
            | challenge::Cmd::Tick { .. }
            | challenge::Cmd::End { .. } => "talkdnd:challenge-write",
        },
        Cmd::PerceptionBrief(_) => "talkdnd:perception-brief",
        Cmd::Director { .. } => "talkdnd:director-brief",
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
            Some(charsheet::Op::Features { .. }) => "talkdnd:char",
            Some(_) => "talkdnd:char",
        },
        Cmd::Options { .. } => "talkdnd:options",
    }
}

/// The `--book` folders `adventure index build` will write `structured.json`
/// into. Mirrors `bookindex::index_dirs` (that function is private and its
/// module is only cleared for help text this round), so the gate checks the
/// same targets the command resolves.
pub(crate) fn bookindex_targets(root: &Path, save: &Path, book: Option<&str>) -> Vec<PathBuf> {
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
pub(crate) fn extra_write_targets(root: &Path, cli: &Cli, save: &Path) -> Vec<PathBuf> {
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

pub(crate) fn writer_lists(targets: &str, name: &str) -> bool {
    targets.split(',').any(|item| item.trim() == name)
}
