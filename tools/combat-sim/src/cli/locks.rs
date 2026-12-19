use super::*;

pub(super) fn gate_entry(command: &Command) -> &'static str {
    match command {
        Command::New { .. } => "combat-sim:new",
        Command::Quick { .. } => "combat-sim:quick",
        Command::Init { .. }
        | Command::Attack { .. }
        | Command::Grapple { .. }
        | Command::Shove { .. }
        | Command::Dodge { .. }
        | Command::Disengage { .. }
        | Command::Dash { .. }
        | Command::Hide { .. }
        | Command::Help { .. }
        | Command::Search { .. }
        | Command::Study { .. }
        | Command::Drop { .. }
        | Command::Stand { .. }
        | Command::Stabilize { .. }
        | Command::Potion { .. }
        | Command::Damage { .. }
        | Command::Heal { .. }
        | Command::Save { .. }
        | Command::Check { .. }
        | Command::Cast { .. }
        | Command::Use { .. }
        | Command::Legendary { .. }
        | Command::Lair { .. }
        | Command::Condition { .. }
        | Command::Move { .. }
        | Command::Ready { .. }
        | Command::Trigger { .. }
        | Command::Reaction { .. }
        | Command::ReadyClear { .. }
        | Command::Fly { .. }
        | Command::Fall { .. }
        | Command::Interact { .. }
        | Command::Deathsave { .. }
        | Command::Next
        | Command::StepAi { .. }
        | Command::Batch { .. }
        | Command::Rest { .. }
        | Command::Activate { .. }
        | Command::Add { .. }
        | Command::Form { .. }
        | Command::Summon { .. }
        | Command::Mount { .. }
        | Command::Dismount { .. }
        | Command::Light { .. }
        | Command::Swap { .. } => "combat-sim:state-write",
        Command::LongCast {
            action: LongCastCmd::Status,
        }
        | Command::Encounter {
            action: EncounterCmd::Status,
        } => "combat-sim:status",
        Command::LongCast { .. } | Command::Encounter { .. } => "combat-sim:state-write",
        Command::Roll { .. } => "combat-sim:roll",
        Command::Status { .. } | Command::TurnBrief { .. } => "combat-sim:status",
        Command::Scene | Command::Map { .. } => "combat-sim:scene",
        Command::Log { .. } => "combat-sim:log",
        Command::Simulate { .. } => "combat-sim:simulate",
        Command::Budget { .. } | Command::Balance { .. } | Command::Aoe { .. } => {
            "combat-sim:content-read"
        }
        Command::Zone { command } => match command {
            ZoneCommand::List => "combat-sim:status",
            ZoneCommand::Remove { .. } | ZoneCommand::Move { .. } | ZoneCommand::Escape { .. } => {
                "combat-sim:state-write"
            }
        },
        Command::Party { command } => match command {
            PartyCommand::Show => "combat-sim:party-show",
            PartyCommand::Rest { .. } | PartyCommand::SetHp { .. } | PartyCommand::Sync { .. } => {
                "combat-sim:party-write"
            }
        },
        Command::Content { command } => match command {
            ContentCommand::List { .. } | ContentCommand::Show { .. } | ContentCommand::Check => {
                "combat-sim:content-read"
            }
            ContentCommand::ImportSrdProse { .. } => "combat-sim:content-import-srd-prose",
            ContentCommand::ImportSrdPack { .. } => "combat-sim:content-import-srd-pack",
            ContentCommand::ImportSrd { .. } => "combat-sim:content-import-srd",
            ContentCommand::Pack { command } => match command {
                PackCommand::List | PackCommand::Show { .. } | PackCommand::Verify => {
                    "combat-sim:pack-read"
                }
                PackCommand::Build { dry_run: true, .. } => "combat-sim:pack-build-dry-run",
                PackCommand::Build { .. } => "combat-sim:pack-build",
                PackCommand::Release { dry_run: true, .. } => "combat-sim:pack-release-dry-run",
                PackCommand::Release { .. } => "combat-sim:pack-release",
            },
        },
    }
}

/// The `--out` directories a content command writes to.
pub(super) fn content_out_dirs(command: &ContentCommand) -> Vec<PathBuf> {
    match command {
        ContentCommand::ImportSrdProse { out, .. }
        | ContentCommand::ImportSrdPack { out, .. }
        | ContentCommand::ImportSrd { out, .. } => vec![out.clone()],
        ContentCommand::Pack { command } => match command {
            PackCommand::Build { out, .. } => vec![out.clone()],
            PackCommand::Release {
                packs,
                out: Some(out),
                ..
            } => {
                // `release` copies every `<packs>/*.pack.json` to
                // `<out>/<file name>` and then writes the manifest; each of
                // those concrete files is a write target, not just the
                // directory. Reading the input directory is read-only; when it
                // cannot be read the command fails before writing anything.
                let mut targets = vec![out.clone()];
                if let Ok(entries) = fs::read_dir(packs) {
                    let mut files: Vec<PathBuf> = entries
                        .flatten()
                        .map(|entry| entry.path())
                        .filter(|path| {
                            path.is_file() && path.to_string_lossy().ends_with(".pack.json")
                        })
                        .collect();
                    files.sort();
                    for file in files {
                        targets.push(out.join(crate::content::full_pack::release_file_name(&file)));
                    }
                }
                targets.push(out.join("full-packs-manifest.json"));
                targets
            }
            PackCommand::Release { out: None, .. } => Vec::new(),
            PackCommand::List | PackCommand::Show { .. } | PackCommand::Verify => Vec::new(),
        },
        ContentCommand::List { .. } | ContentCommand::Show { .. } | ContentCommand::Check => {
            Vec::new()
        }
    }
}

/// Locations this invocation could write, used by the transition gate and by
/// SAVE-lock acquisition. Content import / pack build|release are classified
/// by their `--out` paths only (AC-6): a selected `--save` that is not a
/// write target does not force a SAVE lock when `--out` is outside any save.
pub(super) fn write_targets(
    command: &Command,
    save: Option<&Path>,
    state: Option<&Path>,
    sources: &ContentSources,
) -> Vec<PathBuf> {
    let mut targets: Vec<PathBuf> = Vec::new();
    match command {
        Command::Content { command } => targets.extend(content_out_dirs(command)),
        _ => {
            if let Some(dir) = save {
                targets.push(dir.to_path_buf());
            }
            if let Some(campaign) = sources.campaign_path() {
                targets.push(campaign);
            }
            let resolved = state_path(sources, state);
            // A state file may point at a party state outside the save.
            if let Some(party_state) = loaded_party_state(&resolved) {
                targets.push(party_state);
            }
            targets.push(encounter_lock_path(&resolved));
            targets.push(resolved);
            // `party rest|set-hp|sync` writes the campaign's state_dir party
            // state; the state_dir itself may belong to another save.
            if let Some(dir) = manifest_state_dir(sources) {
                targets.push(dir.join(crate::party::FILE_NAME));
            }
            // `roll` and every state command append `<save>/rolls.log`; the
            // file itself may be a symlink into a protected save.
            if let Some(dir) = save {
                targets.push(dir.join("rolls.log"));
            }
        }
    }
    targets
}

/// Consult the shared transition gate before anything writes.
///
/// Every location this invocation could write is resolved to an absolute,
/// symlink-resolved path and checked for an owning save that adopted the
/// protocol. An unadopted writer is refused with exit code 1 as soon as one
/// target belongs to such a save; a target whose absolute location cannot be
/// established fails closed the same way. Adopted writers pass the gate and
/// acquire the SAVE lock separately. Read-only commands never load the state.
pub(super) fn check_transition_gate(
    command: &Command,
    save: Option<&Path>,
    state: Option<&Path>,
    sources: &ContentSources,
) -> Result<()> {
    let entry = gate_entry(command);
    if gate::class_of(entry).allowed_under_protocol() {
        return Ok(());
    }
    for target in write_targets(command, save, state, sources) {
        gate::check_target(&target, entry)?;
    }
    Ok(())
}

/// Acquire the SAVE lock on every protocol-enabled save this adopted entry
/// might write, in a stable path order, and prove each one is writable for
/// an ordinary (non-commit) writer. Failure is fail-closed: nothing has been
/// written yet. A `--out` (or other target) outside any save is allowed
/// without a SAVE lock.
///
/// The acquisition itself lives in the service guards module, the one
/// implementation the public write paths and this CLI preflight share.
pub(super) fn hold_adopted_save_locks(
    command: &Command,
    save: Option<&Path>,
    state: Option<&Path>,
    sources: &ContentSources,
    entry: &'static str,
) -> Result<Vec<gate::AdvancementLock>> {
    let targets = write_targets(command, save, state, sources);
    crate::service::guards::hold_save_locks(&targets, entry).map_err(save_lock_anyhow)
}

/// Convert a typed protection refusal back to the CLI's anyhow error, keeping
/// the `LockUnavailable` playtest outcome for lock timeouts.
pub(super) fn save_lock_anyhow(error: crate::service::DomainError) -> anyhow::Error {
    match error {
        crate::service::DomainError::SaveLockUnavailable {
            detail,
            lock_timeout: true,
        } => playtest::classified_error(Outcome::LockUnavailable, detail),
        other => anyhow!("{}", other.message()),
    }
}

pub(super) use crate::service::guards::loaded_party_state;

#[cfg(test)]
mod tests {
    use super::*;

    /// The service write paths and the CLI preflight must protect the same
    /// locations: one target list, one gate entry per command.
    #[test]
    fn service_targets_and_entries_match_the_cli_preflight() {
        let sources = ContentSources::default();
        let state = Some(PathBuf::from("combat/arena.state.json"));
        let save = Some(PathBuf::from("Saves/2030-01-01-01"));
        let ctx = crate::service::Context {
            sources: sources.clone(),
            state: state.clone(),
            save: save.clone(),
            ..Default::default()
        };

        let attack = Command::Attack {
            attacker: "A".into(),
            target: "B".into(),
            attack: Some("club".into()),
            adv: false,
            dis: false,
            multi: false,
            no_reactions: false,
            nonlethal: false,
            unarmed: false,
            offhand: false,
            adjacent: false,
            one: false,
            force: false,
            use_bi: false,
            use_inspiration: false,
        };
        assert_eq!(gate_entry(&attack), "combat-sim:state-write");
        assert_eq!(
            ctx.write_targets(),
            write_targets(&attack, save.as_deref(), state.as_deref(), &sources),
            "attack targets"
        );

        let roll = Command::Roll {
            expression: "1d20".into(),
            adv: false,
            dis: false,
            dc: None,
            crit: false,
        };
        assert_eq!(gate_entry(&roll), "combat-sim:roll");
        assert_eq!(
            ctx.write_targets(),
            write_targets(&roll, save.as_deref(), state.as_deref(), &sources),
            "roll targets"
        );

        let zone_list = Command::Zone {
            command: ZoneCommand::List,
        };
        assert_eq!(gate_entry(&zone_list), "combat-sim:status");

        let zone_remove = Command::Zone {
            command: ZoneCommand::Remove {
                id: "test-zone-1".into(),
            },
        };
        assert_eq!(gate_entry(&zone_remove), "combat-sim:state-write");
    }
}
