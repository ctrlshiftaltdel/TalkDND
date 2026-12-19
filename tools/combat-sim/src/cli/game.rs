use super::*;

pub(super) struct ReactionObservation {
    pub(super) enabled: bool,
    pub(super) save: Option<PathBuf>,
    pub(super) answer: bool,
    pub(super) waiting: bool,
}

pub(super) fn run_game(cli: Cli, observation: &mut ReactionObservation) -> Result<()> {
    let Cli {
        state,
        seed,
        json,
        lib,
        adventure,
        chars,
        campaign,
        rules,
        player,
        save,
        command,
    } = cli;

    if let Command::Batch { commands } = command {
        let steps = parse_and_validate_batch(&commands)?;
        let total = steps.len();
        for (idx, (raw_step, sub_cmd)) in steps.iter().enumerate() {
            let step_cli = Cli {
                state: state.clone(),
                seed: seed.map(|s| s.wrapping_add(idx as u64)),
                json,
                lib: lib.clone(),
                adventure: adventure.clone(),
                chars: chars.clone(),
                campaign: campaign.clone(),
                rules: rules.clone(),
                player,
                save: save.clone(),
                command: serde_json::from_value(serde_json::to_value(sub_cmd)?)?,
            };
            let mut sub_obs = ReactionObservation {
                enabled: observation.enabled,
                save: None,
                answer: false,
                waiting: false,
            };
            if let Err(err) = run_game(step_cli, &mut sub_obs) {
                return Err(anyhow!(
                    "batch stopped at step {}/{total} (`{raw_step}`): {err:#}",
                    idx + 1
                ));
            }
            if sub_obs.waiting {
                observation.waiting = true;
                let remaining: Vec<&str> = steps[idx + 1..]
                    .iter()
                    .map(|(raw, _)| raw.as_str())
                    .collect();
                if remaining.is_empty() {
                    println!(
                        "[batch] paused at step {}/{total} awaiting player reaction",
                        idx + 1
                    );
                } else {
                    println!(
                        "[batch] paused at step {}/{total} awaiting player reaction; remaining {} step(s) not executed: {}",
                        idx + 1,
                        remaining.len(),
                        remaining.join("; ")
                    );
                }
                return Ok(());
            }
        }
        return Ok(());
    }

    let sources = ContentSources {
        libraries: lib,
        adventures: adventure,
        characters: chars,
        campaign,
    };
    let path = state_path(&sources, state.as_deref());
    let local_clock = path
        .parent()
        .filter(|parent| parent.file_name().is_some_and(|name| name == "combat"))
        .and_then(Path::parent)
        .filter(|root| root.join(crate::campaign_time::FILE).is_file());
    let save = crate::player::save_dir(save.as_deref(), sources.campaign_path().as_deref())
        .or_else(|| local_clock.map(Path::to_path_buf));
    let mask = crate::player::PlayerMask::load(save.as_deref());
    let entry = gate_entry(&command);
    if observation.enabled && entry == "combat-sim:state-write" {
        observation.save.clone_from(&save);
        observation.answer = matches!(command, Command::Reaction { .. });
    }
    // Core play-loop commands go through the service layer, which acquires the
    // transition gate / SAVE / campaign-clock / encounter protections itself.
    // They return here so the CLI preflight below never takes a second lock.
    let service_ctx = crate::service::Context {
        sources: sources.clone(),
        state: state.clone(),
        save: save.clone(),
        seed,
        player,
    };
    if run_service_command(&service_ctx, &command, json, observation)? {
        return Ok(());
    }
    check_transition_gate(&command, save.as_deref(), state.as_deref(), &sources)?;
    let save_locks = if gate::class_of(entry) == gate::Class::AdoptedWrite {
        hold_adopted_save_locks(&command, save.as_deref(), state.as_deref(), &sources, entry)?
    } else {
        Vec::new()
    };

    let replacing = matches!(command, Command::New { .. } | Command::Quick { .. });
    let clock_used =
        replacing || entry == "combat-sim:state-write" || entry == "combat-sim:party-write";
    if clock_used {
        if let (Some(owner), Some(requested)) = (local_clock, save.as_deref()) {
            if !same_dir(owner, requested) {
                bail!("the encounter and the campaign clock must belong to the same save");
            }
        }
    }
    let clock_lock = if clock_used {
        save.as_deref()
            .map(crate::campaign_time::lock_if_present)
            .transpose()?
            .flatten()
    } else {
        None
    };
    if clock_lock.is_some() {
        let world =
            crate::campaign_time::WorldTime::load(save.as_deref().expect("clock has a save"))?;
        if world
            .clock
            .as_ref()
            .is_some_and(|clock| clock.casting.handoff.is_some())
            && (replacing
                || matches!(command, Command::Init { .. })
                || entry == "combat-sim:party-write")
        {
            bail!("reconcile the active campaign clock before resetting the encounter or writing party state");
        }
    }
    let _encounter_lock = if replacing
        || entry == "combat-sim:state-write"
        || (matches!(command, Command::Roll { .. }) && state.is_some())
    {
        Some(lock_encounter(&path, replacing)?)
    } else {
        None
    };
    if replacing {
        if crate::encounter_lifecycle::owner(&path)?.is_some() && path.exists() {
            let existing = EncounterState::load(&path)?;
            require_no_pending(&existing)?;
            if !existing
                .registration
                .as_ref()
                .is_some_and(|entry| entry.is_closed())
            {
                bail!("close the previous encounter explicitly or choose a new --state name");
            }
        } else if let Ok(existing) = EncounterState::load(&path) {
            require_no_pending(&existing)?;
        }
    }
    let (command, invocation) = match command {
        Command::Reaction { id, answer } => {
            let current = EncounterState::load(&path)?;
            let pending = current.pending_command.ok_or_else(|| {
                playtest::classified_error(
                    Outcome::Refused,
                    "no player reaction is pending".to_string(),
                )
            })?;
            if id != pending.window.id {
                return Err(playtest::classified_error(
                    Outcome::Refused,
                    format!(
                        "reaction ID is no longer current. {}",
                        pending.window.prompt()
                    ),
                ));
            }
            let same_save = match (pending.save.as_deref(), save.as_deref()) {
                (Some(original), Some(current)) => same_dir(original, current),
                (None, None) => true,
                _ => false,
            };
            if !same_save {
                return Err(playtest::classified_error(
                    Outcome::Refused,
                    "use the same save or campaign context as the original combat command"
                        .to_string(),
                ));
            }
            let original = serde_json::from_value(pending.command.clone())
                .context("invalid original command for the pending reaction")?;
            if gate_entry(&original) != "combat-sim:state-write"
                || matches!(original, Command::Reaction { .. })
            {
                bail!("pending reaction does not contain an encounter command");
            }
            (
                original,
                Some(PendingContinuation {
                    pending,
                    answer: match answer {
                        ReactionAnswer::Take => ReactionChoice::Take,
                        ReactionAnswer::Pass => ReactionChoice::Pass,
                    },
                }),
            )
        }
        command => (command, None),
    };
    let invocation = StateInvocation {
        command: if entry == "combat-sim:state-write" {
            serde_json::to_value(&command)?
        } else {
            serde_json::Value::Null
        },
        continuation: invocation,
        waiting: Cell::new(false),
    };

    let result = match command {
        Command::New {
            encounter,
            party,
            party_zone,
            add,
            in_lair,
            flanking,
            massive_damage,
            morale,
            spell_points,
            encumbrance,
            options_from,
        } => new_state(
            &sources,
            rules.as_deref(),
            save.as_deref(),
            state.as_deref(),
            encounter,
            party,
            party_zone,
            add,
            in_lair,
            EncounterOptionOverrides {
                flanking,
                massive_damage,
                morale,
                spell_points,
                encumbrance,
                options_from,
            },
        ),
        Command::Quick {
            foes,
            party,
            distance,
            light,
            mode,
            in_lair,
            flanking,
            massive_damage,
            morale,
            spell_points,
            encumbrance,
            options_from,
        } => quick_state(
            &sources,
            rules.as_deref(),
            save.as_deref(),
            state.as_deref(),
            &foes,
            party,
            distance,
            &light,
            mode,
            in_lair,
            EncounterOptionOverrides {
                flanking,
                massive_damage,
                morale,
                spell_points,
                encumbrance,
                options_from,
            },
        ),
        Command::Init {
            set,
            surprised,
            adv,
            dis,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let surprise = state.content.rules.surprise.clone().unwrap_or_default();
                    let surprise_dis = surprise
                        .initiative_disadvantage
                        .unwrap_or(surprise.condition.is_none());
                    let no_names: Vec<String> = Vec::new();
                    let mut modes = Vec::new();
                    for (names, mode) in [
                        (
                            if surprise_dis { &surprised } else { &no_names },
                            RollMode::Disadvantage,
                        ),
                        (&dis, RollMode::Disadvantage),
                        (&adv, RollMode::Advantage),
                    ] {
                        for name in names {
                            modes.push((canonical_index(state, name.trim())?, mode));
                        }
                    }
                    for name in &surprised {
                        let index = canonical_index(state, name.trim())?;
                        if surprise_dis {
                            lines.push(format!(
                                "{} is Surprised: initiative rolled with Disadvantage",
                                state.combatants[index].name
                            ));
                        }
                    }
                    let surprise_condition = surprise.condition.clone();
                    let mut overrides = Vec::new();
                    for token in &set {
                        let (name, total) = token.split_once('=').ok_or_else(|| {
                            anyhow!("--set expects NAME=TOTAL, for example --set A=30")
                        })?;
                        let total: i32 = total
                            .trim()
                            .parse()
                            .with_context(|| format!("invalid initiative total in `{token}`"))?;
                        let index = canonical_index(state, name.trim())?;
                        overrides.push((index, total));
                    }
                    engine::init_with_modes(state, &overrides, &modes, rng, lines)?;
                    if let Some(condition) = surprise_condition {
                        for name in &surprised {
                            let who = canonical_name(state, name.trim())?;
                            let options = engine::AddConditionOptions {
                                until: Some(
                                    crate::content::schema::DurationUntil::EndOfTargetNextTurn,
                                ),
                                until_subject: Some(who.clone()),
                                ..Default::default()
                            };
                            engine::add_condition(state, &who, &condition, &options, rng, lines)?;
                            lines.push(format!(
                            "{who} is Surprised (2014): no move/action on its first turn, no reactions until that turn ends"
                        ));
                        }
                    }
                    Ok(())
                },
            )
        }
        Command::Status { .. } => {
            unreachable!("status is handled by the service layer before the CLI preflight")
        }
        Command::Attack { .. } => {
            unreachable!("attack is handled by the service layer before the CLI preflight")
        }
        Command::Grapple {
            attacker,
            target,
            defense,
            force,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let attacker = canonical_name(state, &attacker)?;
                    check_action_turn(state, &attacker, force, lines)?;
                    let target = canonical_name(state, &target)?;
                    let options = GrappleOptions { defense };
                    engine::grapple(state, &attacker, &target, &options, rng, lines)
                },
            )
        }
        Command::Shove {
            attacker,
            target,
            mode,
            defense,
            force,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let attacker = canonical_name(state, &attacker)?;
                    check_action_turn(state, &attacker, force, lines)?;
                    let target = canonical_name(state, &target)?;
                    let options = ShoveOptions {
                        defense,
                        mode: mode.into(),
                    };
                    engine::shove(state, &attacker, &target, &options, rng, lines)
                },
            )
        }
        Command::Dodge { who, bonus, force } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    check_action_turn(state, &who, force, lines)?;
                    engine::dodge(state, &who, bonus, rng, lines)
                },
            )
        }
        Command::Disengage { who, bonus, force } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    check_action_turn(state, &who, force, lines)?;
                    engine::disengage(state, &who, bonus, rng, lines)
                },
            )
        }
        Command::Dash { who, bonus, force } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, _rng, lines| {
                    let who = canonical_name(state, &who)?;
                    check_action_turn(state, &who, force, lines)?;
                    engine::dash(state, &who, bonus, lines)
                },
            )
        }
        Command::Hide {
            who,
            stealth,
            bonus,
            force,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    check_action_turn(state, &who, force, lines)?;
                    engine::hide(state, &who, stealth, bonus, force, rng, lines)
                },
            )
        }
        Command::Help {
            who,
            target,
            kind,
            skill,
            bonus,
            force,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    check_action_turn(state, &who, force, lines)?;
                    let target = canonical_name(state, &target)?;
                    engine::help(
                        state,
                        &who,
                        &target,
                        kind.into(),
                        skill.as_deref(),
                        bonus,
                        rng,
                        lines,
                    )
                },
            )
        }
        Command::Search {
            who,
            skill,
            bonus,
            force,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    check_action_turn(state, &who, force, lines)?;
                    engine::search(state, &who, &skill, bonus, rng, lines)
                },
            )
        }
        Command::Study {
            who,
            target,
            skill,
            bonus,
            force,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    check_action_turn(state, &who, force, lines)?;
                    let target = target
                        .as_deref()
                        .map(|name| canonical_name(state, name))
                        .transpose()?;
                    engine::study(state, &who, target.as_deref(), &skill, bonus, rng, lines)
                },
            )
        }
        Command::Drop { who } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    warn_out_of_turn(state, &who, lines);
                    engine::drop_prone(state, &who, rng, lines)
                },
            )
        }
        Command::Stand { who } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, _rng, lines| {
                    let who = canonical_name(state, &who)?;
                    warn_out_of_turn(state, &who, lines);
                    engine::stand_up(state, &who, lines)
                },
            )
        }
        Command::Stabilize {
            healer,
            target,
            kit,
            force,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let healer = canonical_name(state, &healer)?;
                    check_action_turn(state, &healer, force, lines)?;
                    let target = canonical_name(state, &target)?;
                    engine::stabilize(state, &healer, &target, kit, rng, lines)
                },
            )
        }
        Command::Potion {
            who,
            target,
            item,
            force,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    check_action_turn(state, &who, force, lines)?;
                    let target = target
                        .as_deref()
                        .map(|name| canonical_name(state, name))
                        .transpose()?;
                    engine::drink_potion(state, &who, target.as_deref(), &item, rng, lines)
                },
            )
        }
        Command::Damage {
            target,
            expression,
            damage_type,
            crit,
            nonlethal,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let target = canonical_name(state, &target)?;
                    state.nonlethal_active = nonlethal;
                    engine::damage(
                        state,
                        &target,
                        &expression,
                        damage_type.as_deref(),
                        crit,
                        rng,
                        lines,
                    )
                },
            )
        }
        Command::Heal {
            target,
            expression,
            from,
            slot,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let target = canonical_name(state, &target)?;
                    let from = from
                        .as_deref()
                        .map(|name| canonical_name(state, name))
                        .transpose()?;
                    if let (Some(level), Some(caster)) = (slot, from.as_deref()) {
                        engine::spend_spell_slot(state, caster, level, lines)?;
                    }
                    engine::heal(state, &target, &expression, from.as_deref(), rng, lines)
                },
            )
        }
        Command::Save {
            who,
            ability,
            dc,
            adv,
            dis,
            no_legendary_resist,
            use_legendary_resist,
            use_bi,
            use_inspiration,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    let options = engine::SaveOptions {
                        mode: RollMode::from_flags(adv, dis),
                        no_legendary_resist,
                        use_legendary_resist,
                        voluntary_fail: false,
                        use_bi,
                        use_inspiration,
                    };
                    engine::save_with_options(state, &who, &ability, dc, &options, rng, lines)
                },
            )
        }
        Command::Check {
            who,
            skill_or_ability,
            dc,
            adv,
            dis,
            bonus,
            use_bi,
            use_inspiration,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    engine::check_with_options(
                        state,
                        &who,
                        &skill_or_ability,
                        dc,
                        RollMode::from_flags(adv, dis),
                        bonus,
                        use_bi,
                        use_inspiration,
                        rng,
                        lines,
                    )
                },
            )
        }
        Command::Roll { .. } => {
            unreachable!("roll is handled by the service layer before the CLI preflight")
        }
        Command::Cast { .. } => {
            unreachable!("cast is handled by the service layer before the CLI preflight")
        }
        Command::Use {
            who,
            ability,
            targets,
            option,
            slot,
            material,
            ignore_components,
            confirm_manual,
            adv,
            dis,
            no_reactions,
            nonlethal,
            force,
            no_legendary_resist,
            use_legendary_resist,
            sustain,
            amount,
            metamagic,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    check_turn(state, &who, &ability, force, lines)?;
                    let options = UseOptions {
                        targets: targets.clone(),
                        option,
                        slot_level: slot,
                        material,
                        ignore_components,
                        advantage: adv,
                        disadvantage: dis,
                        no_reactions,
                        nonlethal,
                        zone: crate::engine::ZoneCastOptions::default(),
                        no_legendary_resist,
                        use_legendary_resist,
                        sustain,
                        amount,
                        metamagic: metamagic.map(Into::into),
                        scroll: false,
                    };
                    state.nonlethal_request = nonlethal;
                    engine::use_entry_with_manual_confirmation(
                        state,
                        &who,
                        &ability,
                        &targets,
                        &options,
                        confirm_manual,
                        rng,
                        lines,
                    )
                },
            )
        }
        Command::Legendary {
            boss,
            ability,
            mut targets,
            pos,
            aim,
            option,
            slot,
            material,
            ignore_components,
            confirm_manual,
            adv,
            dis,
            no_reactions,
            nonlethal,
            exempt,
            unanchored,
            ring,
            side,
            facing,
            no_legendary_resist,
            use_legendary_resist,
        } => {
            if let Some(anchor) = pos.or(aim) {
                if !targets.is_empty() {
                    return Err(anyhow!(
                        "pass either positional targets or `--pos`/`--aim`, not both"
                    ));
                }
                targets.push(anchor);
            }
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let boss = canonical_name(state, &boss)?;
                    let options = UseOptions {
                        targets: targets.clone(),
                        option,
                        slot_level: slot,
                        material,
                        ignore_components,
                        advantage: adv,
                        disadvantage: dis,
                        no_reactions,
                        nonlethal,
                        zone: crate::engine::ZoneCastOptions {
                            exempt,
                            unanchored,
                            ring,
                            side: side.map(Into::into),
                            facing: facing.map(Into::into),
                        },
                        no_legendary_resist,
                        use_legendary_resist,
                        sustain: false,
                        amount: None,
                        metamagic: None,
                        scroll: false,
                    };
                    state.nonlethal_request = nonlethal;
                    engine::use_legendary_action_with_manual_confirmation(
                        state,
                        &boss,
                        &ability,
                        &options,
                        confirm_manual,
                        rng,
                        lines,
                    )
                },
            )
        }
        Command::Lair {
            ability,
            mut targets,
            pos,
            aim,
            option,
            slot,
            material,
            ignore_components,
            confirm_manual,
            adv,
            dis,
            no_reactions,
            nonlethal,
            exempt,
            unanchored,
            ring,
            side,
            facing,
            no_legendary_resist,
            use_legendary_resist,
        } => {
            if let Some(anchor) = pos.or(aim) {
                if !targets.is_empty() {
                    return Err(anyhow!(
                        "pass either positional targets or `--pos`/`--aim`, not both"
                    ));
                }
                targets.push(anchor);
            }
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let options = UseOptions {
                        targets: targets.clone(),
                        option,
                        slot_level: slot,
                        material,
                        ignore_components,
                        advantage: adv,
                        disadvantage: dis,
                        no_reactions,
                        nonlethal,
                        zone: crate::engine::ZoneCastOptions {
                            exempt,
                            unanchored,
                            ring,
                            side: side.map(Into::into),
                            facing: facing.map(Into::into),
                        },
                        no_legendary_resist,
                        use_legendary_resist,
                        sustain: false,
                        amount: None,
                        metamagic: None,
                        scroll: false,
                    };
                    state.nonlethal_request = nonlethal;
                    engine::use_lair_action_with_manual_confirmation(
                        state,
                        &ability,
                        &options,
                        confirm_manual,
                        rng,
                        lines,
                    )
                },
            )
        }
        Command::Condition { command } => match command {
            ConditionCommand::Add {
                who,
                condition,
                rounds,
                minutes,
                permanent,
                until,
                until_end_of_turn,
                until_subject,
                source,
                linked,
                level,
                save_ends,
            } => {
                let path = state_path(&sources, state.as_deref());
                run_state_command(
                    &path,
                    save.as_deref(),
                    seed,
                    &invocation,
                    |state, rng, lines| {
                        let who = canonical_name(state, &who)?;
                        let save_ends = match save_ends {
                            Some(text) => {
                                let (ability, dc) = text.split_once(':').ok_or_else(|| {
                                    anyhow!("--save-ends expects ABILITY:DC, for example wis:13")
                                })?;
                                let ability = crate::state::ability_from_text(ability)
                                    .ok_or_else(|| anyhow!("unknown save ability `{ability}`"))?;
                                let dc: i32 = dc
                                    .trim()
                                    .parse()
                                    .with_context(|| format!("invalid save DC in `{text}`"))?;
                                Some((ability, dc))
                            }
                            None => None,
                        };
                        let (until, until_subject) = match until_end_of_turn {
                            Some(name) => (
                                Some(crate::content::schema::DurationUntil::EndOfTargetNextTurn),
                                Some(name),
                            ),
                            None => (until.map(Into::into), until_subject),
                        };
                        let options = AddConditionOptions {
                            rounds,
                            minutes,
                            permanent,
                            until,
                            until_subject,
                            source,
                            linked,
                            save_ends,
                            level,
                        };
                        engine::add_condition(state, &who, &condition, &options, rng, lines)
                    },
                )
            }
            ConditionCommand::Remove { who, condition } => {
                let path = state_path(&sources, state.as_deref());
                run_state_command(
                    &path,
                    save.as_deref(),
                    seed,
                    &invocation,
                    |state, _rng, lines| {
                        let who = canonical_name(state, &who)?;
                        engine::remove_condition(state, &who, &condition, lines)
                    },
                )
            }
        },
        Command::Zone { command } => match command {
            ZoneCommand::List => {
                unreachable!("zone list is handled by the service layer before the CLI preflight")
            }
            ZoneCommand::Remove { id } => {
                let path = state_path(&sources, state.as_deref());
                run_state_command(
                    &path,
                    save.as_deref(),
                    seed,
                    &invocation,
                    |state, rng, lines| {
                        if !crate::engine::remove_zone_with_rng(state, &id, "removed", rng, lines)?
                        {
                            return Err(anyhow!("unknown zone `{id}`; run `zone list`"));
                        }
                        Ok(())
                    },
                )
            }
            ZoneCommand::Move {
                id,
                destination,
                force,
            } => {
                let path = state_path(&sources, state.as_deref());
                run_state_command(
                    &path,
                    save.as_deref(),
                    seed,
                    &invocation,
                    |state, rng, lines| {
                        let plan = crate::engine::plan_move_zone(state, &id, &destination)?;
                        // The source performs the move; `--force` only waives this
                        // turn gate (Z-46).
                        if let Some(active) = crate::service::turn::active_combatant(state) {
                            if !active.eq_ignore_ascii_case(&plan.source_name) {
                                force_or_deny(
                                    state,
                                    &plan.source_name,
                                    &format!("move zone `{id}`"),
                                    "",
                                    force,
                                    lines,
                                )?;
                            }
                        }
                        crate::engine::apply_move_zone(state, &plan, rng, lines)
                    },
                )
            }
            ZoneCommand::Escape {
                id,
                creature,
                force,
            } => {
                let path = state_path(&sources, state.as_deref());
                run_state_command(
                    &path,
                    save.as_deref(),
                    seed,
                    &invocation,
                    |state, rng, lines| {
                        let plan = crate::engine::plan_escape_zone(state, &id, &creature)?;
                        if let Some(active) = crate::service::turn::active_combatant(state) {
                            if !active.eq_ignore_ascii_case(&plan.creature_name) {
                                force_or_deny(
                                    state,
                                    &plan.creature_name,
                                    &format!("escape `{id}`"),
                                    "",
                                    force,
                                    lines,
                                )?;
                            }
                        }
                        crate::engine::apply_escape_zone(state, &plan, rng, lines)
                    },
                )
            }
        },
        Command::Encounter { action } => {
            run_encounter_lifecycle(&path, save.as_deref(), action, player)
        }
        Command::LongCast { action } => {
            let path = state_path(&sources, state.as_deref());
            match action {
                LongCastCmd::Status => {
                    let mut state = EncounterState::load(&path)?;
                    if state.casting.is_none() {
                        import_campaign_casting(&mut state, &path, save.as_deref())?;
                    }
                    if let Some(casting) = &state.casting {
                        for (id, entry) in &casting.casts {
                            let cast = &entry.progress;
                            println!(
                                "{id} {} {} {}/{} seconds {}",
                                cast.recipe.caster_id,
                                cast.recipe.spell_id,
                                cast.elapsed_seconds,
                                cast.recipe.required_seconds,
                                cast.phase_name(),
                            );
                        }
                    } else {
                        println!("No long castings are attached to this encounter.");
                    }
                    Ok(())
                }
                action => run_state_command(
                    &path,
                    save.as_deref(),
                    seed,
                    &invocation,
                    |state, rng, lines| match action {
                        LongCastCmd::Continue { id } => {
                            engine::continue_long_cast_with_rng(state, &id, rng, lines)
                        }
                        LongCastCmd::Finish { id, confirm_manual } => {
                            engine::finish_long_cast_with_rng(
                                state,
                                &id,
                                confirm_manual,
                                rng,
                                lines,
                            )
                        }
                        LongCastCmd::Interrupt { id } => {
                            engine::interrupt_long_cast(state, &id, lines)
                        }
                        LongCastCmd::Status => unreachable!("status is read-only"),
                    },
                ),
            }
        }
        Command::Move {
            who,
            zone,
            to,
            no_oa,
        } => {
            let target = if let Some(to) = to {
                let (x, y) = to
                    .split_once(',')
                    .ok_or_else(|| anyhow!("--to expects X,Y"))?;
                let x: i32 = x
                    .trim()
                    .parse()
                    .with_context(|| format!("invalid x coordinate in `{to}`"))?;
                let y: i32 = y
                    .trim()
                    .parse()
                    .with_context(|| format!("invalid y coordinate in `{to}`"))?;
                engine::MoveTarget::Cell(x, y)
            } else {
                // Neither destination: report it instead of unwrapping a missing
                // zone.
                let Some(zone) = zone else {
                    return Err(anyhow!("move needs a destination zone or --to X,Y"));
                };
                engine::MoveTarget::Zone(zone)
            };
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    warn_out_of_turn(state, &who, lines);
                    engine::move_to(state, &who, &target, no_oa, rng, lines)
                },
            )
        }
        Command::Ready {
            who,
            trigger,
            on,
            attack,
            unarmed,
            ability,
            confirm_manual,
            target,
            zone,
            to,
        } => {
            if (zone.is_some() || to.is_some()) && target.is_some() {
                return Err(anyhow!("--target does not apply to a readied move"));
            }
            let response = if let Some(attack) = attack {
                ReadyResponse::Attack { attack, target }
            } else if unarmed {
                ReadyResponse::Unarmed { target }
            } else if let Some(ability) = ability {
                ReadyResponse::Ability { ability, target }
            } else if let Some(zone) = zone {
                ReadyResponse::Move {
                    zone: Some(zone),
                    cell: None,
                }
            } else if let Some(to) = to {
                let (x, y) = to
                    .split_once(',')
                    .ok_or_else(|| anyhow!("--to expects X,Y"))?;
                let x: i32 = x
                    .trim()
                    .parse()
                    .with_context(|| format!("invalid x coordinate in `{to}`"))?;
                let y: i32 = y
                    .trim()
                    .parse()
                    .with_context(|| format!("invalid y coordinate in `{to}`"))?;
                ReadyResponse::Move {
                    zone: None,
                    cell: Some([x, y]),
                }
            } else {
                return Err(anyhow!(
                    "ready needs one response: --attack, --unarmed, --ability, --zone or --to"
                ));
            };
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, _rng, lines| {
                    let who = canonical_name(state, &who)?;
                    check_own_turn(state, &who, "take the Ready action")?;
                    let options = ReadyOptions {
                        trigger: on.into(),
                        description: trigger,
                        response,
                    };
                    engine::ready_with_manual_confirmation(
                        state,
                        &who,
                        &options,
                        confirm_manual,
                        lines,
                    )
                },
            )
        }
        Command::Trigger { who, source } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    let source = source
                        .as_deref()
                        .map(|name| canonical_name(state, name))
                        .transpose()?;
                    engine::trigger_ready(state, &who, source.as_deref(), rng, lines)?;
                    Ok(())
                },
            )
        }
        Command::ReadyClear { who } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, _rng, lines| {
                    let who = canonical_name(state, &who)?;
                    if !engine::clear_ready(state, &who, "cleared by command", lines)? {
                        bail!("`{who}` has no readied action");
                    }
                    Ok(())
                },
            )
        }
        Command::Reaction { .. } => unreachable!("reaction is dispatched as its original command"),
        Command::Fly { who, altitude_ft } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, _rng, lines| {
                    let who = canonical_name(state, &who)?;
                    warn_out_of_turn(state, &who, lines);
                    engine::fly(state, &who, altitude_ft, lines)
                },
            )
        }
        Command::Fall {
            who,
            landing_check,
            liquid_check,
            liquid,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    let options = FallOptions {
                        landing_check_total: landing_check,
                        liquid_landing_total: liquid_check,
                    };
                    let report =
                        engine::fall_with_checks(state, &who, options, liquid.into(), rng, lines)?;
                    if report.is_none() {
                        return Err(anyhow!(
                        "this state has no spatial fall map; take off with `fly` or add explicit spatial state first"
                    ));
                    }
                    Ok(())
                },
            )
        }
        Command::Interact {
            who,
            object,
            option,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    warn_out_of_turn(state, &who, lines);
                    engine::interact(state, &who, &object, option, rng, lines)
                },
            )
        }
        Command::Scene => print_scene(&state_path(&sources, state.as_deref())),
        Command::Map { radius, center } => print_map(
            &state_path(&sources, state.as_deref()),
            player,
            json,
            radius,
            center,
            &mask,
        ),
        Command::Deathsave { who } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    engine::death_save(state, &who, rng, lines)
                },
            )
        }
        Command::Next => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| engine::next_turn(state, rng, lines),
            )
        }
        Command::StepAi { until_pc, ai } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| run_step_ai_action(state, until_pc, ai.into(), rng, lines),
            )
        }
        Command::Batch { .. } => unreachable!("batch is dispatched before lock preflight"),
        Command::TurnBrief { who } => {
            if player {
                anyhow::bail!("turn-brief is DM-only. Use --player map for a player view.");
            }
            print_turn_brief(&state_path(&sources, state.as_deref()), who, json)
        }
        Command::Log { tail, hide_dc } => print_log(
            &state_path(&sources, state.as_deref()),
            tail,
            player,
            hide_dc,
            &mask,
        ),
        Command::Rest {
            kind,
            who,
            hd,
            food_and_water,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = if who.eq_ignore_ascii_case("all") {
                        "all".to_string()
                    } else {
                        canonical_name(state, &who)?
                    };
                    engine::rest_with_options(
                        state,
                        kind.into(),
                        Some(&who),
                        engine::RestOptions {
                            hit_dice: hd,
                            food_and_water,
                        },
                        rng,
                        lines,
                    )
                },
            )
        }
        Command::Activate { name } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| engine::activate(state, &name, rng, lines),
            )
        }
        Command::Add {
            creatures,
            side,
            initiative,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let adds = creatures
                        .iter()
                        .map(|spec| AddSpec::parse(spec))
                        .collect::<Result<Vec<_>>>()?;
                    state.add_combatants(&adds, side.as_deref(), initiative, rng, lines)?;
                    Ok(())
                },
            )
        }
        Command::Content { command } => run_content(&sources, rules.as_deref(), command),
        Command::Budget {
            party,
            monsters,
            cr,
        } => run_budget(&sources, rules.as_deref(), json, &party, &monsters, &cr),
        Command::Balance {
            foes,
            party,
            from_party_state,
            runs,
            max_rounds,
            target_tier,
            distance,
            light,
            in_lair,
            ai,
            threads,
        } => run_balance(
            &sources,
            rules.as_deref(),
            seed,
            json,
            foes,
            party,
            from_party_state,
            runs,
            max_rounds,
            target_tier,
            distance,
            light,
            in_lair,
            ai.into(),
            threads,
        ),
        Command::Aoe {
            shape,
            size,
            density,
        } => run_aoe(json, shape, size, density),
        Command::Form {
            who,
            creature,
            revert,
            mode,
            temp_hp,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, _rng, lines| {
                    let who = canonical_name(state, &who)?;
                    if revert {
                        engine::revert_form(state, &who, "manual revert", lines)
                    } else {
                        let creature_id = creature
                            .as_deref()
                            .ok_or_else(|| anyhow!("form requires a creature id or --revert"))?;
                        engine::apply_form(state, &who, creature_id, mode.into(), temp_hp, lines)
                    }
                },
            )
        }
        Command::Summon {
            caster,
            creature,
            alias,
            level,
            duration,
            concentration,
            zone,
            cell,
        } => {
            let cell_override = match cell {
                Some(raw) => {
                    let (x, y) = raw
                        .split_once(',')
                        .ok_or_else(|| anyhow!("--cell expects X,Y"))?;
                    let x: i32 = x
                        .trim()
                        .parse()
                        .with_context(|| format!("invalid x in `{raw}`"))?;
                    let y: i32 = y
                        .trim()
                        .parse()
                        .with_context(|| format!("invalid y in `{raw}`"))?;
                    Some([x, y])
                }
                None => None,
            };
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, _rng, lines| {
                    let caster = canonical_name(state, &caster)?;
                    engine::summon_creature(
                        state,
                        &caster,
                        &creature,
                        alias.as_deref(),
                        level,
                        duration,
                        concentration.as_deref(),
                        zone.as_deref(),
                        cell_override,
                        lines,
                    )?;
                    Ok(())
                },
            )
        }
        Command::Mount {
            rider,
            mount,
            independent,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, _rng, lines| {
                    let rider = canonical_name(state, &rider)?;
                    let mount = canonical_name(state, &mount)?;
                    engine::mount_creature(state, &rider, &mount, independent, lines)
                },
            )
        }
        Command::Dismount { rider, forced } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let rider = canonical_name(state, &rider)?;
                    engine::dismount_creature(state, &rider, forced, rng, lines)
                },
            )
        }
        Command::Light {
            who,
            bright,
            dim,
            label,
            off,
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, _rng, lines| {
                    let who = canonical_name(state, &who)?;
                    engine::set_light_source(state, &who, bright, dim, label.as_deref(), off, lines)
                },
            )
        }
        Command::Swap { who, weapon } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, _rng, lines| {
                    let who = canonical_name(state, &who)?;
                    engine::swap_weapon(state, &who, &weapon, lines)
                },
            )
        }
        Command::Party { command } => run_party(&sources, state.as_deref(), seed, command),
        Command::Simulate {
            encounter,
            party,
            from_state,
            runs,
            max_rounds,
            threads,
            in_lair,
            ai,
        } => run_simulate(
            &sources,
            rules.as_deref(),
            state.as_deref(),
            seed,
            json,
            player,
            &mask,
            encounter,
            party,
            from_state,
            runs,
            max_rounds,
            threads,
            in_lair,
            ai.into(),
        ),
    };
    let result = if result.is_err() && !save_locks.is_empty() {
        result.context("SAVE 锁已取得后命令失败，目标文件可能已被写入（本命令的多步写入不是事务）")
    } else {
        result
    };
    observation.waiting = invocation.waiting.get();
    drop(save_locks);
    result
}

/// Route the migrated core commands through the service layer.
///
/// Returns `Ok(true)` when the command was handled. The service takes the
/// same gate/SAVE/clock/encounter protections the CLI preflight used, so the
/// CLI must not take them again.
fn run_service_command(
    ctx: &crate::service::Context,
    command: &Command,
    json: bool,
    observation: &mut ReactionObservation,
) -> Result<bool> {
    match command {
        Command::Status { hide_dc } => {
            print_status(ctx, json, *hide_dc)?;
            Ok(true)
        }
        Command::Zone {
            command: ZoneCommand::List,
        } => {
            print_zone_list(ctx, json)?;
            Ok(true)
        }
        Command::Roll {
            expression,
            adv,
            dis,
            dc,
            crit,
        } => {
            let response = crate::service::roll(
                ctx,
                &crate::service::RollRequest {
                    expression: expression.clone(),
                    adv: *adv,
                    dis: *dis,
                    dc: *dc,
                    crit: *crit,
                },
            )
            .map_err(service_error)?;
            if json {
                if let Some(outcome) = &response.outcome {
                    println!("{}", serde_json::to_string_pretty(outcome)?);
                }
            } else {
                print_lines(&response.lines);
            }
            Ok(true)
        }
        Command::Attack {
            attacker,
            target,
            attack,
            adv,
            dis,
            multi,
            no_reactions,
            nonlethal,
            unarmed,
            offhand,
            adjacent,
            one,
            force,
            use_bi,
            use_inspiration,
        } => {
            let request = crate::service::AttackRequest {
                attacker: attacker.clone(),
                target: target.clone(),
                attack: attack.clone(),
                adv: *adv,
                dis: *dis,
                multi: *multi,
                no_reactions: *no_reactions,
                nonlethal: *nonlethal,
                unarmed: *unarmed,
                offhand: *offhand,
                adjacent: *adjacent,
                one: *one,
                force: *force,
                use_bi: *use_bi,
                use_inspiration: *use_inspiration,
            };
            let response = crate::service::attack(ctx, request).map_err(service_error)?;
            render_combat(&response, observation);
            Ok(true)
        }
        Command::Cast {
            who,
            ability,
            targets,
            option,
            slot,
            material,
            ignore_components,
            confirm_manual,
            adv,
            dis,
            no_reactions,
            nonlethal,
            force,
            exempt,
            unanchored,
            ring,
            side,
            facing,
            no_legendary_resist,
            use_legendary_resist,
            sustain,
            amount,
            metamagic,
            scroll,
        } => {
            let request = crate::service::CastRequest {
                who: who.clone(),
                ability: ability.clone(),
                targets: targets.clone(),
                option: *option,
                slot: *slot,
                material: material.clone(),
                ignore_components: *ignore_components,
                confirm_manual: *confirm_manual,
                adv: *adv,
                dis: *dis,
                no_reactions: *no_reactions,
                nonlethal: *nonlethal,
                force: *force,
                exempt: exempt.clone(),
                unanchored: *unanchored,
                ring: *ring,
                side: side.map(Into::into),
                facing: facing.map(Into::into),
                no_legendary_resist: *no_legendary_resist,
                use_legendary_resist: *use_legendary_resist,
                sustain: *sustain,
                amount: *amount,
                metamagic: metamagic.map(Into::into),
                scroll: *scroll,
            };
            let response = crate::service::cast(ctx, request).map_err(service_error)?;
            render_combat(&response, observation);
            Ok(true)
        }
        Command::Reaction { id, answer } => {
            // Only Attack/Cast originals are covered by the typed service; any
            // other original keeps the CLI's own continuation path below.
            match crate::service::pending_kind(ctx) {
                Ok(Some(
                    crate::service::PendingKind::Attack | crate::service::PendingKind::Cast,
                )) => {
                    let take = matches!(answer, ReactionAnswer::Take);
                    let response = crate::service::reaction(
                        ctx,
                        &crate::service::ReactionRequest {
                            id: id.clone(),
                            take,
                        },
                    )
                    .map_err(reaction_service_error)?;
                    render_combat(&response, observation);
                    Ok(true)
                }
                _ => Ok(false),
            }
        }
        _ => Ok(false),
    }
}

/// Print a service combat response; the guards were already dropped after the
/// write finished, so only rendering remains.
fn render_combat(response: &crate::service::CombatResponse, observation: &mut ReactionObservation) {
    print_lines(&response.lines);
    if let Some(prompt) = &response.pending_prompt {
        println!("{prompt}");
    }
    observation.waiting = response.waiting();
}

/// Keep the CLI's exit-code / playtest classification for service refusals.
fn service_error(error: crate::service::DomainError) -> anyhow::Error {
    use crate::service::DomainError as E;
    match &error {
        E::SaveLockUnavailable {
            detail,
            lock_timeout: true,
        } => playtest::classified_error(Outcome::LockUnavailable, detail.clone()),
        _ => anyhow!(error.message()),
    }
}

/// Reaction refusals keep the `Refused` playtest outcome they had before.
fn reaction_service_error(error: crate::service::DomainError) -> anyhow::Error {
    use crate::service::DomainError as E;
    match &error {
        E::SaveLockUnavailable {
            detail,
            lock_timeout: true,
        } => playtest::classified_error(Outcome::LockUnavailable, detail.clone()),
        E::NoPendingReaction | E::StaleReaction { .. } | E::InvalidRequest { .. } => {
            playtest::classified_error(Outcome::Refused, error.message())
        }
        _ => anyhow!(error.message()),
    }
}

// ---------------------------------------------------------------------------
// State path and content loading
// ---------------------------------------------------------------------------
