use super::*;

/// What the 10→11 identity step published.
pub(super) struct IdentityStep {
    /// Save-relative carrier paths that got a strict v1 binding.
    pub(super) bound: Vec<String>,
    /// The D protocol's verified backup directory.
    pub(super) backup: PathBuf,
}

/// Run the schema 10→11 identity step through the D protocol. The plan is
/// already confirmed; admission was observed before the legacy chain ran and
/// is re-observed here immediately before any write (`inspect` is an
/// observation, not a lasting grant).
///
/// On failure this returns an error and the save is left at [`CHAIN_SCHEMA`]:
/// the D state machine stops with its recovery materials (verified backup,
/// candidate, intent list) and never auto-resumes; explicit recovery goes
/// through `advancement_recovery`.
pub(super) fn identity_step_11(
    save: &Path,
    root: &Path,
    plan: &crate::advancement_sidecar::BindingPlan,
    slot: &str,
) -> Result<IdentityStep> {
    let (admitted, reason) = admission_verdict(save, root);
    anyhow::ensure!(
        admitted,
        "写入前复查 #344 准入失败（{reason}）；存档保持 schema {CHAIN_SCHEMA}，未做任何身份写入"
    );

    let candidates = crate::advancement_sidecar::prepare(plan, save)?;
    let mut overlays = crate::advancement_sidecar::overlays(&candidates);

    // `save-meta.yaml` reaches schema 11 in the same D publish as the
    // bindings, so a failure can never leave a save that claims 11 without
    // its identity pairs.
    let mut meta = load(save)?.unwrap_or_default();
    meta.schema = CURRENT_SCHEMA;
    meta.tool = env!("CARGO_PKG_VERSION").to_string();
    let date = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    meta.migrations.push(Migration {
        from: CHAIN_SCHEMA,
        to: CURRENT_SCHEMA,
        date: date.clone(),
        backup: "D 协议已验证整份备份（目录见本条迁移输出与 D 操作记录）".to_string(),
    });
    overlays.insert(FILE.to_string(), meta_bytes(&meta)?);

    // Reuse the plan's extra targets: the sidecars plus `save-meta.yaml`.
    let extra_targets = plan.extra_targets();
    // Bind the D preview digest to the exact carrier bytes the DM reviewed,
    // not to whatever bytes happen to be live when the commit starts. The D
    // publish recomputes the same digest from the live snapshot, so a carrier
    // edited between reviewed planning and snapshot/publish is refused instead
    // of overwritten by the stale candidate.
    let measured: BTreeMap<String, String> = plan.reviewed_preimages().into_iter().collect();
    let preview_id = crate::advancement_commit::binding_preview_id_with_preimages(
        save,
        &extra_targets,
        &measured,
    )?;

    let backups_root = root.join("Saves").join(BACKUP_DIR);
    // Copy/preparation preconditions the D run also re-checks, observed here
    // before the first control file is initialized. A first migration is the
    // one place allowed to create protocol files, and only after these pass.
    combat_sim::encounter_lifecycle::require_between_encounters(save)
        .context("初始化成长协议前拒绝：不在遭遇间隙；未写入任何协议或目标文件")?;
    let device_probe = if backups_root.is_dir() {
        backups_root.clone()
    } else {
        root.join("Saves")
    };
    // Fail closed on a probe error too: this branch only runs after the #344
    // admission gate established the local ext4 environment, so an unreadable
    // device key is a real refusal, not a platform limitation to skip.
    let here = crate::advancement_commit::device_key(save).map_err(|err| {
        anyhow::anyhow!(
            "初始化成长协议前拒绝：无法探测存档所在设备（{err}）；未写入任何协议或目标文件"
        )
    })?;
    let there = crate::advancement_commit::device_key(&device_probe).map_err(|err| {
        anyhow::anyhow!(
            "初始化成长协议前拒绝：无法探测备份目录所在设备（{err}）；未写入任何协议或目标文件"
        )
    })?;
    anyhow::ensure!(
        crate::advancement_commit::devices_match(here, there),
        "初始化成长协议前拒绝：存档与备份目录不在同一设备；未写入任何协议或目标文件"
    );
    // Recompute the D preview from the live preimages before any protocol
    // control file exists. The D publish rechecks this too, but a stale
    // approval must not even initialize controls.
    let live_preview = crate::advancement_commit::binding_preview_id(save, &extra_targets)?;
    anyhow::ensure!(
        live_preview == preview_id,
        "初始化成长协议前拒绝：确认摘要对应的是旧前像（核对后又改过），请重新 --dry-run 并确认；未写入任何协议或目标文件"
    );
    fs::create_dir_all(&backups_root)?;
    let evidence_root = backups_root.join(".operations");
    let evidence_dir = evidence_root.join(slot);
    fs::create_dir_all(&evidence_dir)?;

    // The D protocol needs its control files; normal operation never creates
    // them silently, but this step is exactly the approved migration gate.
    if !save.join(crate::advancement_lock::LOCK_FILE).is_file() {
        crate::advancement_lock::init(root, save, &crate::advancement_lock::InitOptions::new())
            .with_context(|| "为 schema 10→11 初始化成长协议控制文件失败；未做任何身份写入")?;
    }

    // The lock requires 1-96 ASCII letters, digits, '-' or '_': no '.'.
    let operation_id = format!(
        "schema11-{}",
        chrono::Local::now().format("%Y%m%d-%H%M%S-%6f")
    );
    let request = crate::advancement_commit::Request {
        root,
        save_dir: save,
        operation_id: &operation_id,
        evidence_root: &evidence_root,
        evidence_dir: &evidence_dir,
        backup_parent: &backups_root,
        candidate_parent: &backups_root,
        overlays,
        fault: None,
        extra_targets,
        preview_id: Some(preview_id),
        instance_tag: "",
        hooks: Default::default(),
        inner_lock: Default::default(),
        // The admission gate above established the ext4 environment; the
        // backup inventory must preserve and verify ACL/xattr, not merely
        // observe that the process could see them.
        ext4_metadata: true,
    };
    match crate::advancement_commit::run_to_complete(&request) {
        Ok(report) => Ok(IdentityStep {
            bound: candidates
                .iter()
                .map(|candidate| candidate.carrier_path.to_string_lossy().replace('\\', "/"))
                .collect(),
            backup: report
                .backup_dir
                .context("D 协议完成但报告缺少备份目录，拒绝无声通过")?,
        }),
        Err(failed) => {
            let recovery = &failed.report.recovery;
            bail!(
                "schema 10→11 的 D 协议停止：{failed}。\n\
                 恢复材料：阶段 {:?}；备份 {}（已验证：{}）；候选 {}（已验证：{}）；操作前快照 {}。\n\
                 不自动续跑；按 D 协议走显式恢复（advancement_recovery），存档保持 schema {CHAIN_SCHEMA}。",
                recovery.interrupt_stage,
                recovery
                    .backup_dir
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "（无）".into()),
                recovery.backup_verified,
                recovery
                    .candidate_dir
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "（无）".into()),
                recovery.candidate_verified,
                recovery
                    .prestate
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "（无）".into()),
            )
        }
    }
}
