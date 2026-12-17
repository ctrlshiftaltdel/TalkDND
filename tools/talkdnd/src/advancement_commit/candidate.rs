//! Candidate directory construction, validation, and candidate-manifest helpers.

use super::*;

pub(super) fn build_candidate(
    lock: &mut AdvancementLock,
    req: &Request<'_>,
    backup: &Path,
    overlays: &BTreeMap<String, Vec<u8>>,
) -> Result<PathBuf> {
    require_existing_parent(req.candidate_parent, "candidate_parent")?;
    require_outside(req.save_dir, req.candidate_parent, "候选目录")?;
    require_outside(backup, req.candidate_parent, "候选目录")?;
    require_same_device(req.save_dir, req.candidate_parent, "候选目录")?;
    require_same_device(backup, req.candidate_parent, "候选目录")?;
    let name = instance_dir_name(req, "d-candidate");
    let dest =
        exclusive_create_dir(req.candidate_parent, &name).with_context(|| "独占创建候选目录")?;

    if req.fault == Some(Fault::CandidateBuild) {
        let _ = copy_verified_preimage(backup, &dest);
        bail!(
            "注入失败：candidate 构建中途停止；不完整候选保留在 {}，不得标记为已验证",
            dest.display()
        );
    }

    copy_verified_preimage(backup, &dest)
        .with_context(|| format!("从已验证前像构建候选 {}", dest.display()))?;
    apply_overlays(&dest, overlays)?;

    if req.fault == Some(Fault::CandidateValidate) {
        bail!(
            "注入失败：candidate 校验失败；候选保留在 {}，不得标记为已验证",
            dest.display()
        );
    }

    let manifest = validate_candidate(&dest, req.operation_id)?;
    sync_tree(&dest)?;
    write_candidate_manifest(&dest, req.operation_id, &manifest)?;
    sync_tree(&dest)?;
    lock.record_candidate_verified(
        dest.to_str()
            .ok_or_else(|| anyhow!("candidate_dir {} 不能无损表示为 UTF-8", dest.display()))?,
    )
    .map_err(lock_err)?;
    Ok(dest)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CandidateManifestFile {
    schema: u32,
    operation_id: String,
    verified: bool,
    entries: Vec<BackupEntry>,
    identity_missing: Vec<String>,
}

fn write_candidate_manifest(
    dest: &Path,
    operation_id: &str,
    manifest: &CandidateManifestFile,
) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(manifest)?;
    write_synced(&dest.join("d-candidate.manifest.json"), &bytes)?;
    let _ = operation_id;
    Ok(())
}

fn validate_candidate(dest: &Path, operation_id: &str) -> Result<CandidateManifestFile> {
    let mut entries_map = BTreeMap::new();
    collect_backup_entries(dest, dest, true, &mut entries_map)?;
    // Ignore the candidate manifest if a previous attempt left one.
    entries_map.remove("d-candidate.manifest.json");
    let entries: Vec<BackupEntry> = entries_map.values().cloned().collect();

    let mut sheets: BTreeMap<String, CharFile> = BTreeMap::new();
    let mut missing: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    // Phase 1: schema-load every known file. Party/progress identity checks
    // run in phase 2 so they see the complete sheet set (directory order is
    // not a contract).
    for entry in &entries {
        if entry.kind != "file" {
            continue;
        }
        let path = dest.join(entry.path.split('/').collect::<PathBuf>());
        if entry.path == "save-meta.yaml" {
            validate_save_meta(&path, &mut errors)?;
            continue;
        }
        if let Some(id) = entry
            .path
            .strip_prefix("sheets/")
            .and_then(|s| s.strip_suffix(".yaml").or_else(|| s.strip_suffix(".yml")))
        {
            if id.contains('/') {
                continue;
            }
            match load_sheet(&path) {
                Ok(cf) => {
                    if cf.version > 1 {
                        errors.push(format!(
                            "sheets/{id}.yaml: unsupported character schema version {}",
                            cf.version
                        ));
                    }
                    if cf.id != id {
                        errors.push(format!(
                            "sheets/{id}.yaml: id {:?} 与文件名不符（只使用已有身份，不伪造）",
                            cf.id
                        ));
                    }
                    if !entries_map.contains_key(&cf.file.replace('\\', "/")) {
                        missing.push(format!("sheet `{id}` 引用的 {} 在候选中不存在", cf.file));
                    }
                    sheets.insert(id.to_string(), cf);
                }
                Err(err) => errors.push(format!("sheets/{id}.yaml: schema 校验失败：{err}")),
            }
        }
        if entry.path == "integrity.yaml" {
            if let Err(err) = load_integrity(&path) {
                errors.push(format!("integrity.yaml: schema 校验失败：{err}"));
            }
        }
    }

    for entry in &entries {
        if entry.kind != "file" {
            continue;
        }
        let path = dest.join(entry.path.split('/').collect::<PathBuf>());
        if entry.path == "combat/party-state.yaml" {
            match PartyState::load(&path) {
                Ok(party) => {
                    // `PartyState::load` already enforces the party-state
                    // version rules (v1 without receipts, v2 with receipts;
                    // anything else or an inconsistent combination is an
                    // error), so a successful load is the authority here —
                    // rejecting every version > 1 would refuse the normal
                    // combat tool's valid v2 receipts (round-3 review).
                    for (member_id, member) in &party.members {
                        if !sheets.contains_key(member_id) {
                            missing.push(format!(
                                "party 成员 `{member_id}`（{}）没有对应的已有角色表，不伪造绑定",
                                member.name
                            ));
                        }
                    }
                }
                Err(err) => errors.push(format!("combat/party-state.yaml: schema 校验失败：{err}")),
            }
            continue;
        }
        if entry.path == "progress.yaml" {
            match load_progress(&path) {
                Ok(progress) => {
                    if progress.version > 1 {
                        errors.push(format!(
                            "progress.yaml: unsupported schema version {}",
                            progress.version
                        ));
                    }
                    let mut keys = BTreeSet::new();
                    keys.extend(progress.xp.keys().cloned());
                    keys.extend(progress.purses.keys().cloned());
                    for key in keys {
                        if key == crate::progress::PARTY {
                            continue;
                        }
                        if !sheets.contains_key(&key) {
                            missing.push(format!(
                                "progress 引用 `{key}` 但候选中没有对应角色表，不伪造绑定"
                            ));
                        }
                    }
                }
                Err(err) => errors.push(format!("progress.yaml: schema 校验失败：{err}")),
            }
        }
    }

    // Characters/*.md that no sheet points at are reported, not rebound.
    for entry in &entries {
        if entry.kind == "file" && entry.path.starts_with("Characters/") {
            let referenced = sheets
                .values()
                .any(|cf| cf.file.replace('\\', "/") == entry.path);
            if !referenced && !sheets.is_empty() {
                missing.push(format!(
                    "候选中的 {} 没有已被批准的角色表引用，不按文件名伪造绑定",
                    entry.path
                ));
            }
        }
    }

    if !missing.is_empty() || !errors.is_empty() {
        let mut parts = errors;
        parts.extend(missing.iter().cloned());
        bail!(
            "候选校验未通过（缺项已报告、未伪造身份）：{}",
            parts.join("；")
        );
    }

    Ok(CandidateManifestFile {
        schema: 1,
        operation_id: operation_id.to_string(),
        verified: true,
        entries,
        identity_missing: Vec::new(),
    })
}

/// Read user YAML for candidate validation. Schema 11 preserves a UTF-8 BOM
/// on character sheets (#345), so every reader here strips it before parsing;
/// the on-disk bytes are never rewritten.
fn read_yaml(path: &Path) -> Result<String> {
    let text = fs::read_to_string(path)?;
    Ok(text.trim_start_matches('\u{feff}').to_string())
}

fn load_sheet(path: &Path) -> Result<CharFile> {
    let text = read_yaml(path)?;
    let cf: CharFile =
        serde_norway::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    Ok(cf)
}

fn load_progress(path: &Path) -> Result<Progress> {
    let text = read_yaml(path)?;
    let progress: Progress =
        serde_norway::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    Ok(progress)
}

fn load_integrity(path: &Path) -> Result<Manifest> {
    let text = read_yaml(path)?;
    let manifest: Manifest =
        serde_norway::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    Ok(manifest)
}

fn validate_save_meta(path: &Path, errors: &mut Vec<String>) -> Result<()> {
    let text = read_yaml(path)?;
    let value: serde_norway::Value =
        serde_norway::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    let schema = value
        .as_mapping()
        .and_then(|m| m.get(serde_norway::Value::from("schema")))
        .and_then(|v| v.as_u64());
    match schema {
        Some(n) if n == u64::from(CURRENT_SCHEMA) => Ok(()),
        Some(n) => {
            errors.push(format!(
                "save-meta.yaml schema {n} 不被本块接受（本块要求 CURRENT_SCHEMA {CURRENT_SCHEMA}）"
            ));
            Ok(())
        }
        None => {
            errors.push("save-meta.yaml 缺少 schema 字段，不伪造".to_string());
            Ok(())
        }
    }
}
