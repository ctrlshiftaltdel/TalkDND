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
        player,
        save,
        command,
    } = cli;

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
            (original, Some((pending, answer)))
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
        } => new_state(
            &sources,
            state.as_deref(),
            encounter,
            party,
            party_zone,
            add,
        ),
        Command::Quick {
            foes,
            party,
            distance,
            light,
        } => quick_state(&sources, state.as_deref(), &foes, party, distance, &light),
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
        Command::Status { hide_dc } => print_status(
            &state_path(&sources, state.as_deref()),
            json,
            player,
            hide_dc,
            &mask,
        ),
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
            one,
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
                    if unarmed {
                        let options = UnarmedOptions {
                            advantage: adv,
                            disadvantage: dis,
                            no_reactions,
                            nonlethal,
                            one,
                        };
                        return engine::attack_unarmed(
                            state, &attacker, &target, &options, rng, lines,
                        );
                    }
                    let attack = attack.ok_or_else(|| {
                        anyhow!("attack requires an attack id/name unless --unarmed is used")
                    })?;
                    if offhand {
                        let options = AttackOptions {
                            advantage: adv,
                            disadvantage: dis,
                            multi: false,
                            no_reactions,
                            nonlethal,
                        };
                        return engine::attack_offhand_with_options(
                            state, &attacker, &target, &attack, &options, rng, lines,
                        );
                    }
                    let options = AttackOptions {
                        advantage: adv,
                        disadvantage: dis,
                        multi,
                        no_reactions,
                        nonlethal,
                    };
                    if one {
                        return engine::attack_one(
                            state, &attacker, &target, &attack, &options, rng, lines,
                        );
                    }
                    engine::attack(state, &attacker, &target, &attack, &options, rng, lines)
                },
            )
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
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    engine::save(
                        state,
                        &who,
                        &ability,
                        dc,
                        RollMode::from_flags(adv, dis),
                        rng,
                        lines,
                    )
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
        } => {
            let path = state_path(&sources, state.as_deref());
            run_state_command(
                &path,
                save.as_deref(),
                seed,
                &invocation,
                |state, rng, lines| {
                    let who = canonical_name(state, &who)?;
                    engine::check(
                        state,
                        &who,
                        &skill_or_ability,
                        dc,
                        RollMode::from_flags(adv, dis),
                        bonus,
                        rng,
                        lines,
                    )
                },
            )
        }
        Command::Roll {
            expression,
            adv,
            dis,
            dc,
            crit,
        } => {
            // Stateless unless --state names an existing file (then it is logged there too).
            let path = state
                .as_deref()
                .map(|_| state_path(&sources, state.as_deref()));
            let mode = RollMode::from_flags(adv, dis);
            let mut outcome = None;
            let mut output_lines = Vec::new();
            let state_file = path.filter(|p| p.exists());
            let rolled_in_state = state_file.is_some();
            if let Some(path) = state_file {
                run_state_command_quiet(&path, save.as_deref(), seed, |_state, rng, lines| {
                    outcome = Some(engine::roll_expression(
                        &expression,
                        mode,
                        dc,
                        crit,
                        rng,
                        lines,
                    )?);
                    output_lines = lines.clone();
                    Ok(())
                })?;
            } else {
                let mut rng = make_rng(seed);
                outcome = Some(engine::roll_expression(
                    &expression,
                    mode,
                    dc,
                    crit,
                    rng.as_mut(),
                    &mut output_lines,
                )?);
            }
            if json {
                if let Some(outcome) = &outcome {
                    println!("{}", serde_json::to_string_pretty(outcome)?);
                }
            } else {
                print_lines(&output_lines);
            }
            let text = outcome
                .as_ref()
                .map(|o| o.text.clone())
                .unwrap_or_else(|| output_lines.join(" "));
            if !rolled_in_state {
                crate::player::append_roll(save.as_deref(), &expression, &text).map_err(|err| {
                    err.context(
                        "尚未写入遭遇状态或 party，追加 rolls.log 失败（多文件写入不是事务）",
                    )
                })?;
            }
            Ok(())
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
                        targets,
                        option,
                        slot_level: slot,
                        material,
                        ignore_components,
                        advantage: adv,
                        disadvantage: dis,
                        no_reactions,
                        nonlethal,
                    };
                    state.nonlethal_request = nonlethal;
                    engine::use_ability_with_manual_confirmation(
                        state,
                        &who,
                        &ability,
                        &options,
                        confirm_manual,
                        rng,
                        lines,
                    )
                },
            )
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
                    |state, _rng, lines| match action {
                        LongCastCmd::Continue { id } => {
                            engine::continue_long_cast(state, &id, lines)
                        }
                        LongCastCmd::Finish { id, confirm_manual } => {
                            engine::finish_long_cast(state, &id, confirm_manual, lines)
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
            if zone.is_none() && to.is_none() {
                return Err(anyhow!("move needs a destination zone or --to X,Y"));
            }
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
                engine::MoveTarget::Zone(zone.unwrap())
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
        Command::Content { command } => run_content(&sources, command),
        Command::Party { command } => run_party(&sources, state.as_deref(), seed, command),
        Command::Simulate {
            encounter,
            party,
            from_state,
            runs,
            max_rounds,
            threads,
        } => run_simulate(
            &sources,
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
        ),
    };
    let result = if result.is_err() && !save_locks.is_empty() {
        result.context("SAVE 锁已取得后命令失败，目标文件可能已被写入（本命令的多步写入不是事务）")
    } else {
        result
    };
    observation.waiting = observation.enabled && invocation.waiting.get();
    drop(save_locks);
    result
}

// ---------------------------------------------------------------------------
// State path and content loading
// ---------------------------------------------------------------------------
