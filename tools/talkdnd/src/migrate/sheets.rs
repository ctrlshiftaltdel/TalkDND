use super::*;

pub(super) fn migrate_sheets(save: &Path, root: &Path) -> Result<Vec<String>> {
    let book = Book::load(&save::edition(save)?, Some(root))?;
    let mut migrated = Vec::new();
    for sheet in check::sheets(save) {
        if charsheet::path(save, &sheet.id).is_file() {
            continue;
        }
        if !crate::chargen::valid_id(&sheet.id) {
            bail!(
                "invalid character id `{}` in {}; cannot migrate it (use lowercase letters, digits and hyphens)",
                sheet.id,
                sheet.file.display()
            );
        }
        let cf = charsheet::migrate(save, &sheet, &book)?;
        charsheet::store(save, &cf)?;
        migrated.push(sheet.id);
    }
    Ok(migrated)
}

/// 2→3: rewrite the YAML files through their stores so they carry `version: 1`
/// (additive; older files still load). Only files untouched since the integrity
/// baseline are rewritten (the original ledger becomes version 2, still
/// additive). Files already dirty in the integrity manifest are left untouched
/// so hand edits, comments and unknown fields are not lost; they stay flagged
/// and version 0 is still accepted.
pub(super) fn add_versions(save: &Path, dirty: &BTreeSet<String>) -> Result<()> {
    if Progress::path(save).is_file() && !dirty.contains("progress.yaml") {
        let progress = Progress::load(save)?;
        progress.store(save)?;
    }
    if save.join(reveal::FILE).is_file() && !dirty.contains(reveal::FILE) {
        let ledger = reveal::load(save)?;
        reveal::store(save, &ledger)?;
    }
    let original_rel = crate::original::FILE;
    if save.join(original_rel).is_file() && !dirty.contains(original_rel) {
        let ledger = crate::original::load(save)?;
        crate::original::store(save, &ledger)?;
    }
    let party = save.join("combat").join(combat_sim::party::FILE_NAME);
    let party_rel = format!("combat/{}", combat_sim::party::FILE_NAME);
    if party.is_file() && !dirty.contains(&party_rel) {
        let state = PartyState::load(&party)?;
        state.save(&party)?;
    }
    Ok(())
}
