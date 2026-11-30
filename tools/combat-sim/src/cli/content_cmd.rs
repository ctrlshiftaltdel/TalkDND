use super::*;

pub(super) fn read_manifest(
    sources: &ContentSources,
) -> Option<crate::content::schema::CampaignManifest> {
    let path = sources.campaign_path()?;
    let text = std::fs::read_to_string(&path).ok()?;
    let value: serde_json::Value = if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
    {
        serde_json::from_str(&text).ok()?
    } else {
        let value: serde_norway::Value = serde_norway::from_str(&text).ok()?;
        serde_json::to_value(value).ok()?
    };
    serde_json::from_value(value).ok()
}

pub(super) fn manifest_state_dir(sources: &ContentSources) -> Option<PathBuf> {
    let path = sources.campaign_path()?;
    let text = std::fs::read_to_string(&path).ok()?;
    let value: serde_json::Value = if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
    {
        serde_json::from_str(&text).ok()?
    } else {
        let value: serde_norway::Value = serde_norway::from_str(&text).ok()?;
        serde_json::to_value(value).ok()?
    };
    let manifest: crate::content::schema::CampaignManifest = serde_json::from_value(value).ok()?;
    let base = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    manifest.state_dir.map(|dir| {
        if dir.is_absolute() {
            dir
        } else {
            base.join(dir)
        }
    })
}

pub(super) fn state_path(sources: &ContentSources, requested: Option<&Path>) -> PathBuf {
    let state_dir = requested
        .filter(|path| {
            let text = path.to_string_lossy();
            !text.contains('/') && !text.contains('\\')
        })
        .and_then(|_| manifest_state_dir(sources));
    resolve_state_path(requested, state_dir.as_deref())
}

pub(super) fn load_content(sources: &ContentSources) -> Result<content::ContentRegistry> {
    sources.load().context("failed to load content")
}

pub(super) fn run_content(sources: &ContentSources, command: ContentCommand) -> Result<()> {
    match command {
        ContentCommand::List { kind } => {
            let registry = load_content(sources)?;
            let filter = match kind {
                Some(kind) => Some(ItemKind::parse(&kind).ok_or_else(|| {
                    anyhow!(
                        "unknown content kind `{kind}`; expected conditions, masteries, abilities, creatures, ai-templates, scenes or encounters"
                    )
                })?),
                None => None,
            };
            let kinds: Vec<ItemKind> = match filter {
                Some(kind) => vec![kind],
                None => ItemKind::ALL.to_vec(),
            };
            for kind in kinds {
                for (id, source) in registry.entries(kind) {
                    println!("{}\t{id}\t{source}", kind.as_str());
                }
            }
            Ok(())
        }
        ContentCommand::Show { id } => {
            let registry = load_content(sources)?;
            let item = registry
                .find_any(&id)
                .ok_or_else(|| anyhow!("no content item with id `{id}`"))?;
            let shown = ShownItem::new(&registry, item);
            println!(
                "{}",
                serde_json::to_string_pretty(&shown).context("failed to serialize content item")?
            );
            Ok(())
        }
        ContentCommand::ImportSrdProse {
            edition,
            index,
            out,
        } => {
            let report = crate::srd_prose::import(&edition, &index, &out)?;
            for chapter in &report.chapters {
                println!(
                    "{}\tp.{}-{}\t{} sections",
                    chapter.name, chapter.start_page, chapter.end_page, chapter.sections
                );
            }
            for duplicate in &report.duplicates {
                println!("duplicate: {duplicate}");
            }
            for gap in &report.gaps {
                println!("gap: {gap}");
            }
            println!(
                "{}: {} entities, {} short headings skipped",
                report.pack_id, report.entities, report.skipped
            );
            Ok(())
        }
        ContentCommand::ImportSrdPack { edition, src, out } => {
            let report = crate::srd_pack::import(&edition, &src, &out)?;
            for pack in &report.packs {
                println!(
                    "{}\t{}\t{}\t{}",
                    pack.id, pack.entities, pack.file, pack.summary
                );
            }
            for gap in &report.gaps {
                println!("gap: {gap}");
            }
            println!(
                "imported {} pack(s) for SRD {}",
                report.packs.len(),
                report.edition
            );
            Ok(())
        }
        ContentCommand::ImportSrd {
            monsters,
            spells,
            out,
            skip_ids_from,
        } => {
            let skip = crate::srd::existing_ids(&skip_ids_from)?;
            std::fs::create_dir_all(&out)?;
            let read = |p: &PathBuf| -> Result<serde_json::Value> {
                let t = std::fs::read_to_string(p).with_context(|| p.display().to_string())?;
                serde_json::from_str(&t).with_context(|| p.display().to_string())
            };
            for (src, name, conv) in [
                (
                    monsters,
                    "srd-monsters.yaml",
                    crate::srd::convert_monsters
                        as fn(
                            &serde_json::Value,
                            &std::collections::BTreeSet<String>,
                        ) -> (serde_json::Value, usize),
                ),
                (spells, "srd-spells.yaml", crate::srd::convert_spells),
            ] {
                let Some(src) = src else { continue };
                let (v, n) = conv(&read(&src)?, &skip);
                let path = out.join(name);
                let text = format!(
                    "{}{}",
                    crate::srd::ATTRIBUTION,
                    serde_norway::to_string(&v)?
                );
                crate::fsutil::atomic_write(&path, text.as_bytes())
                    .with_context(|| path.display().to_string())?;
                println!("wrote {} ({n} item(s))", path.display());
            }
            Ok(())
        }
        ContentCommand::Check => {
            let registry = load_content(sources)?;
            let report = content::check(&registry);
            for issue in &report.issues {
                println!("{issue}");
            }
            println!(
                "content check: {} error(s), {} warning(s)",
                report.error_count(),
                report.warning_count()
            );
            if report.has_errors() {
                bail!(
                    "content check failed with {} error(s)",
                    report.error_count()
                );
            }
            Ok(())
        }
        ContentCommand::Pack { command } => {
            match &command {
                PackCommand::Build {
                    edition,
                    book,
                    index,
                    out,
                    dry_run,
                } => {
                    let report =
                        crate::content::full_pack::build(edition, book, index, out, *dry_run)?;
                    for gap in &report.gaps {
                        println!("gap: {gap}");
                    }
                    println!(
                        "{}: {} sections, {} chapters, {} images, {} pages, {} skipped heading(s)",
                        report.pack_id,
                        report.sections,
                        report.chapters,
                        report.images,
                        report.pages,
                        report.skipped_headings
                    );
                    if *dry_run {
                        println!("dry run: would write {}", out.join(&report.file).display());
                    } else {
                        println!("wrote {}", out.join(&report.file).display());
                    }
                    return Ok(());
                }
                PackCommand::Release {
                    packs,
                    out,
                    dry_run,
                } => {
                    if !dry_run && out.is_none() {
                        bail!(
                            "--out is required for `content pack release` unless --dry-run is used"
                        );
                    }
                    let report = crate::content::full_pack::release(
                        packs,
                        if *dry_run { None } else { out.as_deref() },
                    )?;
                    if *dry_run {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&report.to_value())
                                .context("serialize full-pack release manifest")?
                        );
                        println!(
                            "dry run: {} full pack(s), {} bytes; nothing written",
                            report.packs.len(),
                            report.total_bytes
                        );
                    } else {
                        for pack in &report.packs {
                            println!(
                                "{}\t{}\t{} bytes\t{}",
                                pack.id, pack.file, pack.bytes, pack.content_hash
                            );
                        }
                        println!(
                            "{} full pack(s), {} bytes written to {}",
                            report.packs.len(),
                            report.total_bytes,
                            out.as_deref().unwrap_or_else(|| Path::new(".")).display()
                        );
                    }
                    return Ok(());
                }
                _ => {}
            }
            let registry = load_content(sources)?;
            match command {
                PackCommand::List => {
                    if registry.packs.is_empty() {
                        println!("no content packs loaded");
                    } else {
                        for (id, meta) in &registry.packs {
                            println!(
                                "{}\t{}\t{}\t{}\t{}",
                                id,
                                meta.edition,
                                meta.distribution.as_str(),
                                meta.source.as_deref().unwrap_or("(none)"),
                                meta.content_hash.as_deref().unwrap_or("(none)")
                            );
                        }
                    }
                }
                PackCommand::Show { id } => {
                    let meta = registry
                        .packs
                        .get(&id)
                        .ok_or_else(|| anyhow!("no content pack with id `{id}`"))?;
                    println!(
                        "{}",
                        serde_json::to_string_pretty(meta)
                            .context("failed to serialize content pack metadata")?
                    );
                }
                PackCommand::Verify => {
                    if registry.packs.is_empty() {
                        println!("no content packs loaded");
                    } else {
                        for (id, meta) in &registry.packs {
                            println!(
                                "{id}: verified (edition {}, distribution {}, hash {})",
                                meta.edition,
                                meta.distribution.as_str(),
                                meta.content_hash.as_deref().unwrap_or("(none)")
                            );
                        }
                    }
                    let report = content::check(&registry);
                    for issue in &report.issues {
                        println!("{issue}");
                    }
                    println!(
                        "content pack verify: {} error(s), {} warning(s)",
                        report.error_count(),
                        report.warning_count()
                    );
                    if report.has_errors() {
                        bail!(
                            "content pack verify failed with {} error(s)",
                            report.error_count()
                        );
                    }
                }
                PackCommand::Build { .. } | PackCommand::Release { .. } => {
                    unreachable!("build and release are handled before loading a library")
                }
            }
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// Command plumbing
// ---------------------------------------------------------------------------
