use super::*;

// ---------- 6→7: book paths follow the one-folder-per-book library ----------

pub(super) fn repoint_names(save: &Path, plan: &[(PathBuf, String)]) -> Vec<String> {
    plan.iter()
        .map(|(p, _)| {
            p.strip_prefix(save)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect()
}

pub(super) fn apply_repoint(plan: &[(PathBuf, String)]) -> Result<()> {
    for (p, text) in plan {
        atomic_write(p, text.as_bytes())?;
    }
    Ok(())
}

/// Keep a schema-7 save's book paths in step with later library tidies
/// (`talkdnd start` runs it after [`ensure`]): when a book moved since the
/// save was written, back the save up, rewrite the paths (text only) and
/// refresh the integrity fingerprints of files that were clean before.
/// `dry_run` only reports. Returns digest lines (empty when nothing changed).
pub fn repoint_books(save: &Path, root: &Path, dry_run: bool) -> Result<Vec<String>> {
    // Book repointing only needs the structural chain done; a save at
    // [`CHAIN_SCHEMA`] whose identity step (11) is still pending must not be
    // silently skipped.
    if detect(save)? < CHAIN_SCHEMA {
        return Ok(Vec::new());
    }
    let plan = crate::library::plan_repoint(root, save);
    if plan.is_empty() {
        return Ok(Vec::new());
    }
    let names = repoint_names(save, &plan).join("，");
    if dry_run {
        return Ok(vec![format!(
            "会更新书本路径（书已整理到新文件夹）：{names}"
        )]);
    }
    let before = combat_sim::integrity::snapshot(save);
    let slot = save
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "save".into());
    let backup = backup_save(save, root, &slot, CHAIN_SCHEMA)?;
    apply_repoint(&plan)?;
    let text = format!(
        "[{}] 书本路径更新（书库整理后，备份：{backup}）：{names}",
        chrono::Local::now().format("%H:%M")
    );
    if let Some(log) = save::latest_log(save) {
        save::append(&log, &format!("- {text}"))?;
    }
    combat_sim::integrity::after_write(save, &before)?;
    Ok(vec![
        format!("书本路径已更新：{names}"),
        format!("更新前整份备份：`{backup}`"),
    ])
}
