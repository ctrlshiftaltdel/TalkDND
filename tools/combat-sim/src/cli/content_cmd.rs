use super::*;

// Manifest / state-path helpers live in the service context module.
pub(super) use crate::service::context::{
    manifest_state_dir, party_state_path, read_manifest, state_path,
};

pub(super) fn load_content(sources: &ContentSources) -> Result<content::ContentRegistry> {
    sources.load().context("failed to load content")
}

pub(super) fn load_content_with_ruleset(
    sources: &ContentSources,
    ruleset: Option<&str>,
) -> Result<content::ContentRegistry> {
    sources
        .load_with_ruleset(ruleset)
        .context("failed to load content")
}

pub(super) fn run_budget(
    sources: &ContentSources,
    ruleset: Option<&str>,
    json: bool,
    party_raw: &str,
    monsters_raw: &[String],
    cr_raw: &[String],
) -> Result<()> {
    let party_levels = crate::budget::parse_party_levels(party_raw)?;
    let mut monsters = Vec::new();
    for item in monsters_raw {
        monsters.extend(crate::budget::parse_monster_specs(item)?);
    }
    let mut crs = Vec::new();
    for item in cr_raw {
        crs.extend(crate::budget::parse_cr_specs(item)?);
    }
    if monsters.is_empty() && crs.is_empty() {
        bail!("specify at least one monster via `--monsters` or `--cr`");
    }

    let registry = load_content_with_ruleset(sources, ruleset)?;
    let report = crate::budget::evaluate_budget(
        &registry,
        &crate::budget::BudgetRequest {
            party_levels,
            monsters,
            crs,
        },
    )?;

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).context("failed to serialize budget report")?
        );
    } else {
        println!("{}", crate::budget::format_budget_report(&report));
    }
    Ok(())
}

pub(super) fn run_content(
    sources: &ContentSources,
    ruleset: Option<&str>,
    command: ContentCommand,
) -> Result<()> {
    match command {
        ContentCommand::List { kind } => {
            let registry = load_content_with_ruleset(sources, ruleset)?;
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
            let registry = load_content_with_ruleset(sources, ruleset)?;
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
            let registry = load_content_with_ruleset(sources, ruleset)?;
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
            let registry = load_content_with_ruleset(sources, ruleset)?;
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
