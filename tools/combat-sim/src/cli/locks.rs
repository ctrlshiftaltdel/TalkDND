use super::*;

pub(super) fn gate_entry(command: &Command) -> &'static str {
    match command {
        Command::New { .. } => "combat-sim:new",
        Command::Quick { .. } => "combat-sim:quick",
        Command::Init { .. }
        | Command::Attack { .. }
        | Command::Grapple { .. }
        | Command::Shove { .. }
        | Command::Damage { .. }
        | Command::Heal { .. }
        | Command::Save { .. }
        | Command::Check { .. }
        | Command::Cast { .. }
        | Command::Use { .. }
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
        | Command::Rest { .. }
        | Command::Activate { .. }
        | Command::Add { .. } => "combat-sim:state-write",
        Command::LongCast {
            action: LongCastCmd::Status,
        }
        | Command::Encounter {
            action: EncounterCmd::Status,
        } => "combat-sim:status",
        Command::LongCast { .. } | Command::Encounter { .. } => "combat-sim:state-write",
        Command::Roll { .. } => "combat-sim:roll",
        Command::Status { .. } => "combat-sim:status",
        Command::Scene => "combat-sim:scene",
        Command::Log { .. } => "combat-sim:log",
        Command::Simulate { .. } => "combat-sim:simulate",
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
pub(super) fn hold_adopted_save_locks(
    command: &Command,
    save: Option<&Path>,
    state: Option<&Path>,
    sources: &ContentSources,
    entry: &'static str,
) -> Result<Vec<gate::AdvancementLock>> {
    let mut dirs = Vec::new();
    for target in write_targets(command, save, state, sources) {
        match gate::enclosing_protocol_dir(&target) {
            Ok(Some(dir)) => dirs.push(dir),
            Ok(None) => {}
            Err(err) => return Err(err.into()),
        }
    }
    let mut unique = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for dir in dirs {
        let key = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if seen.insert(key) {
            unique.push(dir);
        }
    }
    unique.sort();
    let mut locks = Vec::with_capacity(unique.len());
    for dir in unique {
        locks.push(hold_ordinary_save_lock(&dir, entry)?);
    }
    Ok(locks)
}

pub(super) fn hold_ordinary_save_lock(
    save_dir: &Path,
    entry: &'static str,
) -> Result<gate::AdvancementLock> {
    let command = gate::writer(entry).map(|w| w.command).unwrap_or(entry);
    let save_dir = gate::absolute_path(save_dir);
    let Some(root) = gate::play_root_for_save(&save_dir) else {
        return Err(save_lock_unavailable_text(
            &save_dir,
            command,
            "无法确定该存档所属的 play folder（需要 .talkdnd-root 或 AGENTS.md + Saves/）。这是接入期的保守处理，不自动初始化",
        ));
    };
    let lock = gate::open(&root, &save_dir, &gate::OpenOptions::new())
        .map_err(|err| save_lock_unavailable(&save_dir, command, err))?;
    lock.check_ordinary_write()
        .map_err(|err| save_lock_unavailable(&save_dir, command, err))?;
    Ok(lock)
}

/// User-facing refusal when an adopted writer cannot take the SAVE lock.
/// This path always runs before any target write, so the copy says nothing
/// was written. A missing SAVE state on a protocol-enabled save is the
/// plan's conservative temporary handling, not auto-init.
pub(super) fn save_lock_unavailable(
    save_dir: &Path,
    command: &str,
    err: gate::Error,
) -> anyhow::Error {
    let reason = match err.kind() {
        gate::ErrorKind::NotInitialized => {
            "SAVE 锁文件缺失（存档已有协议文件，但这不是一次初始化）。这是接入期的保守处理，不自动初始化"
        }
        gate::ErrorKind::CorruptState
            if err.detail().contains("is missing while the lock exists") =>
        {
            "SAVE state 缺失。这是接入期的保守处理，不自动初始化"
        }
        gate::ErrorKind::UnwritableState if err.detail().contains("(active)") => {
            "SAVE state 为 active（先前操作未完成）"
        }
        gate::ErrorKind::UnwritableState if err.detail().contains("(in_doubt)") => {
            "SAVE state 为 in_doubt（先前操作结果不明）"
        }
        gate::ErrorKind::UnwritableState => "SAVE state 不可写",
        gate::ErrorKind::LockTimeout => "SAVE 锁被其他持有者占用",
        gate::ErrorKind::CorruptState => "SAVE state 不可用或损坏",
        _ => "无法取得 SAVE 锁",
    };
    let error = save_lock_unavailable_text(save_dir, command, &format!("{reason}；{err}"));
    if err.kind() == gate::ErrorKind::LockTimeout {
        playtest::classified_error(Outcome::LockUnavailable, error.to_string())
    } else {
        error
    }
}

pub(super) fn save_lock_unavailable_text(
    save_dir: &Path,
    command: &str,
    reason: &str,
) -> anyhow::Error {
    anyhow!(
        "存档已启用成长协议（{}）：{command} 无法取得 SAVE 锁（{reason}）。已拒绝执行，未写入任何目标文件。不要把协议文件当成普通文件删改。",
        save_dir.display()
    )
}

/// The `party_state` recorded in an existing state file, if any.
///
/// Read-only: the gate runs before dispatch and never writes. A missing or
/// unreadable state file has no party state to protect; the command reports its
/// own error before writing anything.
pub(super) fn loaded_party_state(state_path: &Path) -> Option<PathBuf> {
    EncounterState::load(state_path).ok()?.party_state
}
