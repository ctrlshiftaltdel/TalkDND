//! Filesystem, device, sync, and atomic file replacement primitives.

use super::*;

pub(super) fn require_existing_parent(path: &Path, what: &str) -> Result<()> {
    let meta = fs::symlink_metadata(path).with_context(|| {
        format!(
            "{what} {} 必须由调用方提供且已存在，库不会自动创建",
            path.display()
        )
    })?;
    if meta.file_type().is_symlink() {
        bail!("{what} {} 是符号链接，必须是真实目录", path.display());
    }
    if !meta.is_dir() {
        bail!("{what} {} 不是目录", path.display());
    }
    Ok(())
}

pub(super) fn require_outside(source: &Path, proposed: &Path, label: &str) -> Result<()> {
    let source = fs::canonicalize(source)?;
    let proposed = fs::canonicalize(proposed)?;
    if proposed.starts_with(source) {
        bail!("{label}必须位于受保护目录之外");
    }
    Ok(())
}

pub(super) fn dir_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("save")
        .to_string()
}

pub(super) fn instance_dir_name(req: &Request<'_>, kind: &str) -> String {
    if req.instance_tag.is_empty() {
        format!("{}-{}-{kind}", dir_name(req.save_dir), req.operation_id)
    } else {
        format!(
            "{}-{}-{}-{kind}",
            dir_name(req.save_dir),
            req.operation_id,
            req.instance_tag
        )
    }
}

pub fn exclusive_create_dir(parent: &Path, name: &str) -> Result<PathBuf> {
    let dest = parent.join(name);
    fs::create_dir(&dest).with_context(|| {
        format!(
            "独占创建 {} 失败（目录已存在不构成完整备份/候选；必须使用新的独占目录）",
            dest.display()
        )
    })?;
    Ok(dest)
}

/// Device identity used to refuse a cross-device / cross-volume candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceKey(pub u64, pub u64);

pub fn device_key(path: &Path) -> Result<DeviceKey> {
    let meta = fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    Ok(device_key_from_metadata(&meta))
}

fn device_key_from_metadata(meta: &fs::Metadata) -> DeviceKey {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        DeviceKey(meta.dev(), 0)
    }
    #[cfg(windows)]
    {
        // Stable std does not expose a volume serial here. Two paths on
        // different volumes cannot be proven to match, so the caller must
        // treat an inability to confirm as a rejection at a higher level
        // if a stronger probe is unavailable. Same-machine tests still
        // compare whatever we can (file index is unstable), so we use 0
        // and rely on `require_same_device` only when both keys are known.
        let _ = meta;
        DeviceKey(0, 0)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = meta;
        DeviceKey(0, 0)
    }
}

/// Compare two already-computed device keys. Tests inject mismatched keys
/// rather than pretending a second volume exists in CI.
pub fn devices_match(a: DeviceKey, b: DeviceKey) -> bool {
    a == b
}

pub(super) fn require_same_device(a: &Path, b: &Path, what: &str) -> Result<()> {
    let ka = device_key(a)?;
    let kb = device_key(b)?;
    if !devices_match(ka, kb) {
        bail!(
            "跨设备 / 跨卷拒绝：{what} {} 与 {} 不在同一文件系统",
            a.display(),
            b.display()
        );
    }
    Ok(())
}

pub fn is_root_excluded(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|n| {
        CONTROL_FILES.contains(&n) || CACHE_FILES.contains(&n) || n == ".cache" || n == ".talkdnd"
    })
}

pub fn posix_rel(root: &Path, path: &Path) -> Result<String> {
    let rel = path
        .strip_prefix(root)
        .with_context(|| format!("{} 不在 {} 下", path.display(), root.display()))?;
    let mut parts = Vec::new();
    for component in rel.components() {
        match component {
            Component::Normal(name) => {
                let text = name.to_str().ok_or_else(|| {
                    anyhow!("{} 含有非 UTF-8 路径分量，无法无损记录", path.display())
                })?;
                if text.contains('\\') {
                    bail!("{} 的路径分量含有反斜杠，拒绝", path.display());
                }
                parts.push(text);
            }
            _ => bail!("{} 不是根下的普通相对路径", path.display()),
        }
    }
    Ok(parts.join("/"))
}

pub fn write_synced(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .with_context(|| format!("create {}", path.display()))?;
    file.write_all(bytes)
        .with_context(|| format!("write {}", path.display()))?;
    file.flush()
        .with_context(|| format!("flush {}", path.display()))?;
    file.sync_all()
        .with_context(|| format!("sync {}", path.display()))?;
    Ok(())
}

pub fn sync_tree(dir: &Path) -> Result<()> {
    fn walk(dir: &Path) -> Result<()> {
        for entry in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
            let entry = entry?;
            let path = entry.path();
            let ft = entry.file_type()?;
            if ft.is_dir() {
                walk(&path)?;
            } else if ft.is_file() {
                let file = File::open(&path).with_context(|| format!("open {}", path.display()))?;
                file.sync_all()
                    .with_context(|| format!("sync {}", path.display()))?;
            }
        }
        sync_dir(dir)?;
        Ok(())
    }
    walk(dir)?;
    if let Some(parent) = dir.parent() {
        sync_dir(parent)?;
    }
    Ok(())
}

pub fn sync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        let handle = File::open(dir).with_context(|| format!("open {}", dir.display()))?;
        handle
            .sync_all()
            .with_context(|| format!("sync {}", dir.display()))?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        bail!(
            "this platform cannot sync the directory {}；directory durability is unverified, so the backup/candidate is not marked verified",
            dir.display()
        );
    }
}

/// Byte snapshot of the protected target files this block must not publish.
/// Missing files are recorded as absent so a later comparison can prove they
/// were not created either.
pub fn protected_target_bytes(save: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut out = BTreeMap::new();
    const FILES: &[&str] = &[
        "progress.yaml",
        "combat/party-state.yaml",
        "rolls.log",
        "integrity.yaml",
        "save-meta.yaml",
    ];
    for rel in FILES {
        let path = save.join(PathBuf::from(
            rel.replace('/', std::path::MAIN_SEPARATOR_STR),
        ));
        if path.is_file() {
            out.insert((*rel).to_string(), fs::read(&path)?);
        } else {
            out.insert((*rel).to_string(), Vec::new());
        }
    }
    for dir in ["sheets", "Characters", "Sessions"] {
        let root = save.join(dir);
        if !root.is_dir() {
            continue;
        }
        collect_all_files(&root, save, &mut out)?;
    }
    Ok(out)
}

pub fn collect_all_files(
    dir: &Path,
    root: &Path,
    out: &mut BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let ft = entry.file_type()?;
        if ft.is_dir() {
            collect_all_files(&path, root, out)?;
        } else if ft.is_file() {
            out.insert(posix_rel(root, &path)?, fs::read(&path)?);
        }
    }
    Ok(())
}

/// Compare two protected-target snapshots. Empty value means the path was
/// absent at snapshot time.
pub fn targets_unchanged(
    before: &BTreeMap<String, Vec<u8>>,
    after: &BTreeMap<String, Vec<u8>>,
) -> bool {
    before == after
}

pub fn replace_file_atomically(path: &Path, bytes: &[u8], fault: Option<Fault>) -> Result<()> {
    replace_file_staged(path, bytes, fault, false, None)
}

/// Replace an existing target for an ext4-inventory-backed operation.
///
/// The staged temp file is created exclusively with owner-only permissions,
/// the verified backup entry for `rel` is applied to it and re-read, and only
/// then is it renamed over the target. Because every check runs before the
/// rename, a failure leaves the live target — including its restrictive
/// access and metadata — exactly as it was. A target the verified preimage
/// did not contain (a new sidecar) gets no invented owner or ACL; it keeps
/// the owner-only staging permissions.
pub(crate) fn replace_file_atomically_verified(
    path: &Path,
    bytes: &[u8],
    fault: Option<Fault>,
    inventory: &Inventory,
    rel: &str,
) -> Result<()> {
    replace_file_staged(path, bytes, fault, true, Some((inventory, rel)))
}

fn replace_file_staged(
    path: &Path,
    bytes: &[u8],
    fault: Option<Fault>,
    restrictive: bool,
    metadata: Option<(&Inventory, &str)>,
) -> Result<()> {
    if fault == Some(Fault::PublishWrite) {
        bail!(
            "注入失败：目标文件写入失败，未完成 {} 的发布",
            path.display()
        );
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let tmp_name = format!(
        ".{}.adv-pub-tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("target")
    );
    let tmp = path
        .parent()
        .map(|p| p.join(&tmp_name))
        .unwrap_or_else(|| PathBuf::from(&tmp_name));

    // The ext4 route refuses to reuse a staged path: `create_new` means a
    // leftover temp file or a planted symlink is never truncated or followed.
    // Owner-only mode keeps the staged bytes unreadable to others.
    let mut file = match open_staged(&tmp, restrictive) {
        Ok(file) => file,
        Err(err) => {
            return Err(err.context(if restrictive {
                format!(
                    "独占创建暂存文件 {}（ext4 路径不复用已存在的暂存路径）",
                    tmp.display()
                )
            } else {
                format!("create {}", tmp.display())
            }))
        }
    };
    let write = (|| -> Result<()> {
        file.write_all(bytes)
            .with_context(|| format!("write {}", tmp.display()))?;
        file.sync_all()
            .with_context(|| format!("sync {}", tmp.display()))?;
        Ok(())
    })();
    drop(file);
    if let Err(err) = write {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if fault == Some(Fault::PublishSync) {
        let _ = fs::remove_file(&tmp);
        bail!(
            "注入失败：文件或父目录同步失败，停止发布 {}",
            path.display()
        );
    }
    if let Some((inventory, rel)) = metadata {
        if let Err(err) = inventory.apply_to_staged(rel, &tmp) {
            let _ = fs::remove_file(&tmp);
            return Err(err.context(format!(
                "在 rename 前无法应用或核验 {} 的备份元数据；目标未替换",
                rel
            )));
        }
    }
    fs::rename(&tmp, path)
        .with_context(|| format!("rename {} -> {}", tmp.display(), path.display()))?;
    let published = File::open(path).with_context(|| format!("open {}", path.display()))?;
    published
        .sync_all()
        .with_context(|| format!("sync {}", path.display()))?;
    if let Some(parent) = path.parent() {
        sync_dir(parent)?;
    }
    Ok(())
}

fn open_staged(tmp: &Path, restrictive: bool) -> Result<File> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true);
    if restrictive {
        opts.create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
    } else {
        opts.create(true).truncate(true);
    }
    Ok(opts.open(tmp)?)
}

pub fn append_log_line(path: &Path, new_bytes: &[u8], fault: Option<Fault>) -> Result<()> {
    if fault == Some(Fault::LogAppend) {
        bail!("注入失败：日志追加失败 {}", path.display());
    }
    if fault == Some(Fault::PublishWrite) {
        bail!("注入失败：日志写入失败 {}", path.display());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("open {}", path.display()))?;
    file.write_all(new_bytes)
        .with_context(|| format!("append {}", path.display()))?;
    file.sync_all()
        .with_context(|| format!("sync {}", path.display()))?;
    if let Some(parent) = path.parent() {
        if fault == Some(Fault::PublishSync) {
            bail!("注入失败：日志父目录同步失败 {}", path.display());
        }
        sync_dir(parent)?;
    }
    Ok(())
}

pub fn read_or_empty(path: &Path) -> Result<Vec<u8>> {
    if path.is_file() {
        Ok(fs::read(path)?)
    } else {
        Ok(Vec::new())
    }
}
