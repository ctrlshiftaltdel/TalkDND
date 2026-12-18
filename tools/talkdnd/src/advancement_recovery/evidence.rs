use super::plan::recovery_plan;
use super::{RecoveryChoice, RecoveryFault, RecoveryRequest, WorkFile, WorkRecord, WORK_SCHEMA};
use crate::advancement_commit::{
    copy_user_data, digest_bytes, exclusive_create_dir, posix_rel, sync_dir, sync_tree,
    write_synced,
};
use crate::advancement_lock::{self, state_path, AdvancementLock};
use anyhow::{anyhow, bail, Context, Result};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

pub(super) fn establish_evidence(
    req: &RecoveryRequest<'_>,
    _lock: &AdvancementLock,
    leftover: &advancement_lock::StateRecord,
    choice: RecoveryChoice,
) -> Result<WorkRecord> {
    advancement_lock::ensure_evidence_dir(req.evidence_root, req.evidence_dir)
        .map_err(|err| anyhow!("{err}"))?;

    let backup = leftover.backup_dir.clone();
    let candidate = leftover.candidate_dir.clone();
    let plan = recovery_plan(
        req,
        leftover,
        backup.as_deref().map(Path::new),
        candidate.as_deref().map(Path::new),
    )?;

    let raw = fs::read(state_path(req.save_dir)).with_context(|| {
        format!(
            "读取原未完成 state 原始字节 {}",
            state_path(req.save_dir).display()
        )
    })?;
    let state_bytes =
        String::from_utf8(raw).map_err(|e| anyhow!("原未完成 state 不是有效 UTF-8：{e}"))?;

    let snap = snapshot_dir(req);
    let work = WorkRecord {
        schema: WORK_SCHEMA,
        recovery_id: req.recovery_id.to_string(),
        original_operation_id: leftover.operation_id.clone(),
        original_state_bytes: state_bytes,
        original_revision: leftover.revision,
        original_checksum: leftover.checksum.clone(),
        original_state: leftover.state,
        original_stage: leftover.stage,
        original_pending: leftover.pending.clone(),
        original_published: leftover.published.clone(),
        backup_dir: backup,
        candidate_dir: candidate,
        choice,
        created_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        snapshot_dir: snap.display().to_string(),
        files: plan
            .files
            .iter()
            .map(|f| WorkFile {
                path: f.rel.clone(),
                intent: false,
                done: false,
                before_digest: Some(digest_bytes(&f.current)),
                after_digest: None,
            })
            .collect(),
        scope_limited: plan.scope_limited.clone(),
    };

    create_work_record(req, &work)?;
    create_protected_snapshot(req, &snap)?;
    Ok(work)
}

fn create_work_record(req: &RecoveryRequest<'_>, work: &WorkRecord) -> Result<()> {
    let path = work_path(req);
    if req.fault == Some(RecoveryFault::WorkCreate) {
        bail!("注入失败：工作记录独占创建失败 {}", path.display());
    }
    let bytes = serde_norway::to_string(work).context("encode recovery work record")?;
    let written = (|| -> Result<()> {
        if req.fault == Some(RecoveryFault::WorkWrite) {
            bail!("注入失败：工作记录写入失败 {}", path.display());
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .with_context(|| format!("独占创建 {}", path.display()))?;
        file.write_all(bytes.as_bytes())
            .with_context(|| format!("write {}", path.display()))?;
        file.flush()
            .with_context(|| format!("flush {}", path.display()))?;
        if req.fault == Some(RecoveryFault::WorkSync) {
            bail!("注入失败：工作记录文件 sync 失败 {}", path.display());
        }
        file.sync_all()
            .with_context(|| format!("sync {}", path.display()))?;
        Ok(())
    })();
    if let Err(err) = written {
        let _ = fs::remove_file(&path);
        return Err(err);
    }
    let readback = fs::read(&path).with_context(|| format!("重读 {}", path.display()))?;
    if req.fault == Some(RecoveryFault::WorkReread) || readback != bytes.as_bytes() {
        bail!(
            "工作记录重读摘要不符或注入重读失败 {}（已写文件不作为已成立证据）",
            path.display()
        );
    }
    if req.fault == Some(RecoveryFault::WorkDirSync) {
        bail!(
            "注入失败：工作记录目录同步失败 {}",
            req.evidence_dir.display()
        );
    }
    sync_dir(req.evidence_dir)?;
    Ok(())
}

fn create_protected_snapshot(req: &RecoveryRequest<'_>, snap: &Path) -> Result<()> {
    if req.fault == Some(RecoveryFault::SnapshotCreate) {
        bail!("注入失败：受保护快照独占创建失败 {}", snap.display());
    }
    let parent = snap.parent().ok_or_else(|| anyhow!("快照路径没有父目录"))?;
    let name = snap
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("快照目录名不是 UTF-8"))?;
    exclusive_create_dir(parent, name)
        .with_context(|| format!("独占创建受保护快照 {}", snap.display()))?;

    if req.fault == Some(RecoveryFault::SnapshotWrite) {
        // Leave the empty exclusive directory so it is an incomplete snapshot.
        bail!("注入失败：受保护快照写入失败 {}", snap.display());
    }
    copy_user_data(req.save_dir, snap)
        .with_context(|| format!("复制当前树到受保护快照 {}", snap.display()))?;
    let mut manifest = BTreeMap::new();
    collect_tree_digests(snap, snap, &mut manifest)?;
    let text = serde_norway::to_string(&manifest).context("encode snapshot manifest")?;
    write_synced(&snap.join("manifest.yaml"), text.as_bytes())?;

    if req.fault == Some(RecoveryFault::SnapshotSync) {
        bail!("注入失败：受保护快照文件 sync 失败 {}", snap.display());
    }
    // copy_user_data / write_synced already sync files they write; still walk
    // the snapshot so a missing sync is surfaced.
    sync_tree(snap)?;

    let mut readback = BTreeMap::new();
    collect_tree_digests(snap, snap, &mut readback)?;
    // manifest.yaml itself is part of the snapshot; exclude it from the
    // comparison against the just-written content map by comparing file
    // digests of the copied user data only.
    if req.fault == Some(RecoveryFault::SnapshotReread) {
        bail!("注入失败：受保护快照重读摘要不符 {}", snap.display());
    }
    for (rel, digest) in &manifest {
        if rel == "manifest.yaml" {
            continue;
        }
        match readback.get(rel) {
            Some(got) if got == digest => {}
            _ => bail!("受保护快照重读摘要不符：{rel}"),
        }
    }
    if req.fault == Some(RecoveryFault::SnapshotDirSync) {
        bail!("注入失败：受保护快照目录同步失败 {}", snap.display());
    }
    sync_dir(snap)?;
    if let Some(parent) = snap.parent() {
        sync_dir(parent)?;
    }
    Ok(())
}

fn collect_tree_digests(dir: &Path, root: &Path, out: &mut BTreeMap<String, String>) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let ft = entry.file_type()?;
        if ft.is_dir() {
            collect_tree_digests(&path, root, out)?;
        } else if ft.is_file() {
            let rel = posix_rel(root, &path)?;
            out.insert(rel, digest_bytes(&fs::read(&path)?));
        }
    }
    Ok(())
}

pub(super) fn save_work_atomic(req: &RecoveryRequest<'_>, work: &WorkRecord) -> Result<()> {
    let path = work_path(req);
    let bytes = serde_norway::to_string(work).context("encode recovery work record")?;
    let tmp = path.with_extension("yaml.adv-rec-tmp");
    let write = (|| -> Result<()> {
        let mut file = File::create(&tmp).with_context(|| format!("create {}", tmp.display()))?;
        file.write_all(bytes.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    fs::rename(&tmp, &path)
        .with_context(|| format!("rename {} -> {}", tmp.display(), path.display()))?;
    let published = File::open(&path)?;
    published.sync_all()?;
    if let Some(parent) = path.parent() {
        sync_dir(parent)?;
    }
    Ok(())
}

pub(super) fn load_work(path: &Path) -> Result<WorkRecord> {
    let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let work: WorkRecord =
        serde_norway::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))?;
    if work.schema != WORK_SCHEMA {
        bail!(
            "工作记录 schema {} 不被接受（本块工作记录 schema 为 {WORK_SCHEMA}）",
            work.schema
        );
    }
    if work.recovery_id.trim().is_empty() || work.original_operation_id.trim().is_empty() {
        bail!("工作记录缺少 recovery_id 或 original_operation_id");
    }
    Ok(work)
}

pub(super) fn work_path(req: &RecoveryRequest<'_>) -> PathBuf {
    req.evidence_dir
        .join(format!("{}-work.yaml", req.recovery_id))
}

pub(super) fn snapshot_dir(req: &RecoveryRequest<'_>) -> PathBuf {
    req.evidence_dir
        .join(format!("{}-snapshot", req.recovery_id))
}
