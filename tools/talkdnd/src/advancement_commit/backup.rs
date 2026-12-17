//! User-data backup creation, verification, and backup-manifest helpers.

use super::*;

pub(super) fn build_backup(lock: &mut AdvancementLock, req: &Request<'_>) -> Result<PathBuf> {
    require_existing_parent(req.backup_parent, "backup_parent")?;
    require_outside(req.save_dir, req.backup_parent, "备份目录")?;
    require_same_device(req.save_dir, req.backup_parent, "备份目录")?;
    let name = instance_dir_name(req, "d-backup");
    let dest = exclusive_create_dir(req.backup_parent, &name)
        .with_context(|| "独占创建用户数据备份目录")?;
    let metadata = if req.ext4_metadata {
        Inventory::capture_ext4(req.save_dir)
    } else {
        Inventory::capture(req.save_dir)
    }
    .with_context(|| format!("检查原始元数据；不完整备份保留在 {}", dest.display()))?;

    if req.fault == Some(Fault::BackupCopy) {
        // Start the copy so an incomplete backup exists, then stop.
        let _ = copy_user_data(req.save_dir, &dest);
        bail!(
            "注入失败：backup 复制中途停止；不完整备份保留在 {}。不得把目录存在当成完整备份",
            dest.display()
        );
    }

    copy_user_data(req.save_dir, &dest).with_context(|| {
        format!(
            "复制用户数据到 {} 失败；不完整备份已保留，不得静默跳过",
            dest.display()
        )
    })?;

    let entries = verify_copy(req.save_dir, &dest)?;
    metadata.verify_source(req.save_dir)?;

    if req.fault == Some(Fault::BackupSync) {
        bail!(
            "注入失败：backup 目录同步失败或结果不明；不完整备份保留在 {}，未标记为已验证",
            dest.display()
        );
    }
    sync_tree(&dest)?;

    if req.fault == Some(Fault::BackupManifest) {
        bail!(
            "注入失败：backup 清单写入/校验失败；不完整备份保留在 {}，未标记为已验证",
            dest.display()
        );
    }

    // Reserve the manifest before restoring the root directory's timestamps.
    // Writing data to this same entry later leaves those timestamps intact.
    let mut manifest = File::create_new(dest.join(BACKUP_MANIFEST))?;
    metadata.restore_and_verify_copy(&dest)?;
    sync_dir(req.backup_parent)?;
    write_backup_manifest(
        &mut manifest,
        req.operation_id,
        req.save_dir,
        entries,
        metadata,
    )?;
    lock.record_backup(
        dest.to_str()
            .ok_or_else(|| anyhow!("backup_dir {} 不能无损表示为 UTF-8", dest.display()))?,
    )
    .map_err(lock_err)?;
    Ok(dest)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupEntry {
    pub path: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}

pub fn digest_bytes(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

pub fn copy_user_data(src: &Path, dest: &Path) -> Result<Vec<BackupEntry>> {
    require_outside(src, dest, "复制目标")?;
    require_outside(dest, src, "复制来源")?;
    let mut entries = Vec::new();
    copy_tree_at(src, dest, src, true, &mut entries)?;
    Ok(entries)
}

fn copy_tree_at(
    src: &Path,
    dest: &Path,
    src_root: &Path,
    at_root: bool,
    entries: &mut Vec<BackupEntry>,
) -> Result<()> {
    if !at_root {
        // dest already created by the caller for the exclusive root.
        if !dest.exists() {
            fs::create_dir(dest).with_context(|| format!("create {}", dest.display()))?;
        }
    }
    let mut dir_entries: Vec<_> = fs::read_dir(src)
        .with_context(|| format!("read {}", src.display()))?
        .collect();
    dir_entries.sort_by_key(|e| e.as_ref().map(|d| d.file_name()).unwrap_or_default());
    for entry in dir_entries {
        let entry = entry.with_context(|| format!("iterate {}", src.display()))?;
        let name = entry.file_name();
        if at_root && is_root_excluded(&name) {
            continue;
        }
        let from = entry.path();
        let to = dest.join(&name);
        let ft = entry
            .file_type()
            .with_context(|| format!("type {}", from.display()))?;
        if ft.is_symlink() {
            bail!(
                "无法复制 {}：是符号链接；不得跟随链接逃出存档根，也不静默跳过",
                from.display()
            );
        }
        if ft.is_dir() {
            if from.canonicalize().ok().is_some_and(|canon| {
                !canon.starts_with(
                    src_root
                        .canonicalize()
                        .unwrap_or_else(|_| src_root.to_path_buf()),
                )
            }) {
                bail!("拒绝跟随 {} 逃出存档根", from.display());
            }
            fs::create_dir(&to).with_context(|| format!("create {}", to.display()))?;
            entries.push(BackupEntry {
                path: posix_rel(src_root, &from)?,
                kind: "dir".to_string(),
                size: None,
                digest: None,
            });
            copy_tree_at(&from, &to, src_root, false, entries)?;
        } else if ft.is_file() {
            let meta =
                fs::symlink_metadata(&from).with_context(|| format!("stat {}", from.display()))?;
            refuse_special_file(&from, &meta)?;
            fs::copy(&from, &to)
                .with_context(|| format!("copy {} to {}", from.display(), to.display()))?;
            let bytes = fs::read(&to).with_context(|| format!("read {}", to.display()))?;
            entries.push(BackupEntry {
                path: posix_rel(src_root, &from)?,
                kind: "file".to_string(),
                size: Some(bytes.len() as u64),
                digest: Some(digest_bytes(&bytes)),
            });
        } else {
            bail!(
                "无法复制 {}：不是普通文件或目录（符号链接和特殊文件无法纳入整份备份）",
                from.display()
            );
        }
    }
    Ok(())
}

fn refuse_special_file(path: &Path, meta: &fs::Metadata) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() > 1 {
            bail!(
                "无法安全复制 {}：硬链接（nlink={}）无法在本协议下验证，停止并保留不完整备份",
                path.display(),
                meta.nlink()
            );
        }
    }
    let _ = (path, meta);
    Ok(())
}

/// Copy the verified backup into a candidate, skipping the backup manifest
/// (it is a backup record, not user data to publish).
pub(super) fn copy_verified_preimage(backup: &Path, dest: &Path) -> Result<()> {
    copy_user_data(backup, dest)?;
    // The backup manifest lives in the backup dir; drop it from the candidate
    // if the copy included it (it is not a save file).
    let manifest = dest.join(BACKUP_MANIFEST);
    if manifest.exists() {
        fs::remove_file(&manifest).with_context(|| format!("strip {}", manifest.display()))?;
    }
    Ok(())
}

pub(super) fn apply_overlays(dest: &Path, overlays: &BTreeMap<String, Vec<u8>>) -> Result<()> {
    for (rel, bytes) in overlays {
        validate_overlay_path(rel)?;
        let path = dest.join(rel.split('/').collect::<PathBuf>());
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        }
        if path.exists() {
            let meta =
                fs::symlink_metadata(&path).with_context(|| format!("stat {}", path.display()))?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                bail!("候选覆盖 {} 不是普通文件，拒绝", rel);
            }
        }
        fs::write(&path, bytes).with_context(|| format!("write overlay {rel}"))?;
    }
    Ok(())
}

fn validate_overlay_path(path: &str) -> Result<()> {
    let bad = path.is_empty()
        || path.trim() != path
        || path.starts_with('/')
        || path.contains('\\')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..");
    if bad {
        bail!("候选覆盖路径 {path:?} 必须是相对于候选根的普通正斜杠路径");
    }
    Ok(())
}

fn verify_copy(src: &Path, dest: &Path) -> Result<Vec<BackupEntry>> {
    let mut expected = Vec::new();
    collect_user_entries(src, src, true, &mut expected)?;
    let mut found: BTreeMap<String, BackupEntry> = BTreeMap::new();
    collect_backup_entries(dest, dest, true, &mut found)?;
    if expected.len() != found.len() {
        bail!(
            "备份校验失败：源有 {} 项，副本有 {} 项；不得把目录存在当成完整备份",
            expected.len(),
            found.len()
        );
    }
    for entry in &expected {
        let some = found
            .get(&entry.path)
            .ok_or_else(|| anyhow!("备份缺项 {}；不得把目录存在当成完整备份", entry.path))?;
        if some != entry {
            bail!(
                "备份 {} 与源不一致（类型/大小/摘要）；不得标记为已验证",
                entry.path
            );
        }
    }
    Ok(expected)
}

fn collect_user_entries(
    dir: &Path,
    src_root: &Path,
    at_root: bool,
    out: &mut Vec<BackupEntry>,
) -> Result<()> {
    let mut dir_entries: Vec<_> = fs::read_dir(dir)
        .with_context(|| format!("read {}", dir.display()))?
        .collect();
    dir_entries.sort_by_key(|e| e.as_ref().map(|d| d.file_name()).unwrap_or_default());
    for entry in dir_entries {
        let entry = entry?;
        let name = entry.file_name();
        if at_root && is_root_excluded(&name) {
            continue;
        }
        let from = entry.path();
        let ft = entry.file_type()?;
        if ft.is_symlink() {
            bail!("源中出现符号链接 {}，停止", from.display());
        }
        if ft.is_dir() {
            out.push(BackupEntry {
                path: posix_rel(src_root, &from)?,
                kind: "dir".to_string(),
                size: None,
                digest: None,
            });
            collect_user_entries(&from, src_root, false, out)?;
        } else if ft.is_file() {
            let meta = fs::symlink_metadata(&from)?;
            refuse_special_file(&from, &meta)?;
            let bytes = fs::read(&from)?;
            out.push(BackupEntry {
                path: posix_rel(src_root, &from)?,
                kind: "file".to_string(),
                size: Some(bytes.len() as u64),
                digest: Some(digest_bytes(&bytes)),
            });
        } else {
            bail!("源中出现特殊文件 {}，停止", from.display());
        }
    }
    Ok(())
}

pub(super) fn collect_backup_entries(
    dir: &Path,
    dest_root: &Path,
    at_root: bool,
    out: &mut BTreeMap<String, BackupEntry>,
) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        if at_root && name == BACKUP_MANIFEST {
            continue;
        }
        let path = entry.path();
        let rel = posix_rel(dest_root, &path)?;
        let ft = entry.file_type()?;
        if ft.is_dir() {
            out.insert(
                rel.clone(),
                BackupEntry {
                    path: rel,
                    kind: "dir".to_string(),
                    size: None,
                    digest: None,
                },
            );
            collect_backup_entries(&path, dest_root, false, out)?;
        } else if ft.is_file() {
            refuse_special_file(&path, &fs::symlink_metadata(&path)?)?;
            let bytes = fs::read(&path)?;
            out.insert(
                rel.clone(),
                BackupEntry {
                    path: rel,
                    kind: "file".to_string(),
                    size: Some(bytes.len() as u64),
                    digest: Some(digest_bytes(&bytes)),
                },
            );
        } else {
            bail!("副本中出现特殊文件 {}，停止", path.display());
        }
    }
    Ok(())
}

#[derive(Deserialize, Serialize)]
struct BackupManifestFile {
    schema: u32,
    operation_id: String,
    source: String,
    verified: bool,
    entries: Vec<BackupEntry>,
    source_metadata: Option<Inventory>,
}

fn write_backup_manifest(
    file: &mut File,
    operation_id: &str,
    source: &Path,
    entries: Vec<BackupEntry>,
    source_metadata: Inventory,
) -> Result<()> {
    let doc = BackupManifestFile {
        schema: 2,
        operation_id: operation_id.to_string(),
        source: backup_source_name(source)?,
        verified: true,
        entries,
        source_metadata: Some(source_metadata),
    };
    serde_json::to_writer_pretty(&mut *file, &doc).context("写入备份清单")?;
    file.sync_all().context("同步备份清单")?;
    Ok(())
}

fn backup_source_name(source: &Path) -> Result<String> {
    Ok(source
        .to_str()
        .ok_or_else(|| anyhow!("save path is not UTF-8"))?
        .replace('\\', "/"))
}

/// Verify a D backup's manifest, file tree and recorded source metadata.
///
/// Returns the backing ext4 inventory only when this backup captured one and
/// its metadata verified against the backup tree. `Ok(None)` means the
/// manifest has no ext4 inventory (an older operation, or a platform whose
/// capture did not record ACL/xattr). Old backup callers keep working
/// unchanged; callers that need the inventory consume the returned value
/// instead of re-reading and re-decoding the manifest a second time.
pub(crate) fn verify_recovery_backup(
    backup: &Path,
    source: &Path,
    operation: &str,
) -> Result<Option<Inventory>> {
    require_outside(source, backup, "恢复备份目录")?;
    require_outside(backup, source, "存档目录")?;
    if !fs::symlink_metadata(backup)?.is_dir() {
        bail!("恢复备份必须是普通目录");
    }
    let path = backup.join(BACKUP_MANIFEST);
    let manifest_metadata = fs::symlink_metadata(&path).context("检查恢复备份清单")?;
    if !manifest_metadata.is_file() {
        bail!("恢复备份清单必须是普通文件");
    }
    refuse_special_file(&path, &manifest_metadata)?;
    let manifest: BackupManifestFile =
        serde_json::from_reader(File::open(path)?).context("读取恢复备份清单")?;
    if !manifest.verified
        || manifest.operation_id != operation
        || manifest.source != backup_source_name(source)?
    {
        bail!("备份清单与当前存档或未完成操作不匹配");
    }

    let mut found = BTreeMap::new();
    collect_backup_entries(backup, backup, true, &mut found)?;
    for entry in manifest.entries {
        if found.remove(&entry.path).as_ref() != Some(&entry) {
            bail!("恢复备份条目与清单不一致：{}", entry.path);
        }
    }
    if !found.is_empty() {
        bail!("恢复备份存在清单未列出的条目");
    }
    match (manifest.schema, manifest.source_metadata) {
        (1, None) => Ok(None),
        (2, Some(metadata)) => {
            metadata.verify_backup(backup)?;
            Ok(metadata.is_ext4().then_some(metadata))
        }
        _ => bail!("恢复备份清单版本不受支持或元数据缺失"),
    }
}
