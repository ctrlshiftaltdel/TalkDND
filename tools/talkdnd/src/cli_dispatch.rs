//! Top-level CLI command dispatch.

use crate::cli_defs::{
    AdvancementCmd, AdventureCmd, AssetCmd, CheckSubCmd, Cli, Cmd, HandoutCmd, IntegrityCmd,
    LibraryCmd, LootCmd, OriginalCmd, OriginalPremiseCmd, RevealCmd, SecretCmd, SettingsCmd, XpCmd,
};
use crate::cli_gate::knowledge_request;
use crate::cli_helpers::{
    chargen_cmd, data_cmd, new_save, npc_cmd, print_book_scan, print_options, rel,
};
use crate::{
    advancement_derivation, advancement_identity, advancement_preview, advancement_selection,
    advancement_sidecar, advancement_submit, adventure, audit, bastion, bookindex, challenge,
    charsheet, chase, check, checkpoint, clocks, diff, director, entity, graph, handout, identify,
    known, library, memory, migrate, oracle, original, print_audit, progress, reveal, rolls,
    sandbox, save, savedb, secret, service, settings, start, supplies, travel, treasure, worldtime,
};
use anyhow::{bail, Context, Result};
use combat_sim::dice::DiceRng;
use std::io::Read;
use std::path::{Path, PathBuf};

pub(crate) fn dispatch(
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
            if let AdventureCmd::Index { cmd } = cmd {
                let s = save::resolve_slot(&root, cli.save.as_deref()).ok();
                bookindex::run(&root, s.as_deref(), cmd)?;
                return Ok(());
            }
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let lines = match cmd {
                AdventureCmd::Index { .. } => unreachable!(),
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
        Cmd::Bastion { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            println!("{}", bastion::run(&s, cmd, rng, cli.seed.is_some())?);
        }
        Cmd::Treasure { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            println!("{}", treasure::run(&s, cmd, cli.seed)?);
        }
        Cmd::Chase { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            chase::run(&root, &s, cmd)?;
        }
        Cmd::Challenge { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            challenge::run(&root, &s, cmd)?;
        }
        Cmd::PerceptionBrief(args) => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            println!("{}", director::run_perception_brief(&s, args)?);
        }
        Cmd::Director { cmd } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            println!("{}", director::run_director(&s, cmd)?);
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
            ignore_prereq,
            dm_confirm,
        } => {
            let s = save::resolve_slot(&root, cli.save.as_deref())?;
            let ms = if milestone { reason.as_deref() } else { None };
            let prereq_override = if ignore_prereq {
                dm_confirm.as_deref()
            } else {
                None
            };
            let whos: Vec<String> = if who == "all" {
                start::party_ids(&s)
            } else {
                who.split(',').map(|w| w.trim().to_string()).collect()
            };
            for w in whos {
                let r = progress::level_up_with_opts(
                    &s,
                    &root,
                    &w,
                    &hp,
                    class.as_deref(),
                    ms,
                    prereq_override,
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
        Cmd::Asset {
            cmd: AssetCmd::List { json },
        } => {
            crate::asset::cmd_list(&root, json)?;
        }
        Cmd::Asset {
            cmd:
                AssetCmd::Install {
                    id,
                    from_dir,
                    lock,
                    repair,
                },
        } => {
            crate::asset::cmd_install(&root, &id, from_dir.as_deref(), lock.as_deref(), repair)?;
        }
        Cmd::Asset {
            cmd:
                AssetCmd::Verify {
                    id,
                    json,
                    visual_report,
                },
        } => {
            crate::asset::cmd_verify(&root, id.as_deref(), json, visual_report)?;
        }
        Cmd::Asset {
            cmd: AssetCmd::Uninstall { id, force },
        } => {
            crate::asset::cmd_uninstall(&root, &id, force)?;
        }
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
