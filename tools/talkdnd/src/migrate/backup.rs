use super::*;

/// Recursive copy of the save, skipping machine-only directories.
pub(super) fn backup_save(save: &Path, root: &Path, slot: &str, schema: u32) -> Result<String> {
    let parent = root.join("Saves").join(BACKUP_DIR);
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let mut name = format!("{slot}-{stamp}-schema{schema}");
    let mut n = 2;
    while parent.join(&name).exists() {
        name = format!("{slot}-{stamp}-schema{schema}-{n}");
        n += 1;
    }
    let dest = parent.join(&name);
    crate::savedb::checkpoint_if_present(save)?;
    copy_tree(save, &dest)?;
    Ok(format!("Saves/{BACKUP_DIR}/{name}"))
}

/// Runtime control files: locks and protocol state. A user-data backup must
/// not carry them (a copy would clone a lock identity), so the migration
/// backup and the restore backup use the same list. Only the save root is
/// excluded; a nested file with one of these names is user data.
const CONTROL_FILES: [&str; 6] = [
    // `checkpoint::LOCK`; the same path is created by checkpoint snapshots.
    ".talkdnd.lock",
    combat_sim::integrity::LOCK,
    crate::advancement_lock::LOCK_FILE,
    crate::advancement_lock::STATE_FILE,
    crate::savedb::DB_WAL_FILE,
    crate::savedb::DB_SHM_FILE,
];

/// Cache / derived files at the save root (decision #292): atomic-written
/// control metadata, never part of a user-data backup. Nested files with the
/// same name are ordinary user data.
const CACHE_FILES: [&str; 2] = ["digest.md", "secret-terms.cache.json"];

fn is_control_file(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|n| CONTROL_FILES.contains(&n))
}

fn is_cache_file(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|n| CACHE_FILES.contains(&n))
}

fn copy_tree(src: &Path, dest: &Path) -> Result<()> {
    copy_tree_at(src, dest, true)
}

/// `at_root` limits the runtime-control-file and cache-file exclusion to the
/// save root: a nested file that merely shares one of those names is user
/// data and must be backed up like any other file. Existing user backups
/// (`checkpoints/`) are user data and are copied.
fn copy_tree_at(src: &Path, dest: &Path, at_root: bool) -> Result<()> {
    fs::create_dir_all(dest).with_context(|| format!("create {}", dest.display()))?;
    for entry in fs::read_dir(src).with_context(|| format!("read {}", src.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        if (at_root && (is_control_file(&name) || is_cache_file(&name)))
            || name == BACKUP_DIR
            || name == ".cache"
            || name == ".talkdnd"
        {
            continue;
        }
        let from = entry.path();
        let to = dest.join(&name);
        let ft = entry.file_type()?;
        if ft.is_dir() {
            copy_tree_at(&from, &to, false)?;
        } else if ft.is_file() {
            fs::copy(&from, &to)
                .with_context(|| format!("copy {} to {}", from.display(), to.display()))?;
        } else {
            // A symlink, FIFO, socket or device cannot be reproduced. Skipping
            // it would report a backup that silently lacks an entry; the
            // caller must stop before it writes anything.
            bail!(
                "无法复制 {}：不是普通文件或目录（符号链接和特殊文件无法纳入整份备份）",
                from.display()
            );
        }
    }
    Ok(())
}
