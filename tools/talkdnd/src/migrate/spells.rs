use super::*;

// ---------- 9→10: structured spell lists ----------

/// Relative `sheets/*.yaml` paths, sorted. Serves as the fail-safe dirty
/// set when a save carries no integrity manifest at all.
pub(super) fn sheet_yaml_paths(save: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let Ok(rd) = fs::read_dir(save.join("sheets")) else {
        return out;
    };
    for p in rd.filter_map(|e| e.ok().map(|e| e.path())) {
        if p.extension().is_some_and(|x| x == "yaml") {
            if let Some(stem) = p.file_stem() {
                out.insert(format!("sheets/{}.yaml", stem.to_string_lossy()));
            }
        }
    }
    out
}

/// Files the integrity manifest flags as changed (or added/removed) against
/// its baseline. Read-only; shared by the dry-run plan and the migration.
/// Fail-safe: with no manifest there is no way to tell hand edits from tool
/// writes, so every sheet counts as dirty and the schema-10 step reports it
/// instead of serde-rewriting (a round-trip would drop unknown fields,
/// comments and formatting).
pub(super) fn integrity_dirty(save: &Path) -> Result<BTreeSet<String>> {
    let before = combat_sim::integrity::snapshot(save);
    Ok(match combat_sim::integrity::load(save)? {
        Some(manifest) => combat_sim::integrity::changes_against(&manifest, &before)
            .into_iter()
            .map(|change| change.path().to_string())
            .collect(),
        None => sheet_yaml_paths(save),
    })
}

/// Warning for saves without an integrity baseline: the schema-10 spells
/// step skipped every sheet.
pub(super) fn no_baseline_warning() -> String {
    "没有 integrity 基线：所有 sheets/*.yaml 视为手改，spells 迁移已跳过（不重写）；".to_string()
        + "先运行 `talkdnd check` 建立基线，再重跑迁移"
}

/// The planned schema-10 `spells` blocks for every structured sheet.
#[derive(Default)]
pub(super) struct SpellsPlan {
    /// (sheet id, CharFile with the block set) for sheets to write.
    pub(super) sheets: Vec<(String, charsheet::CharFile)>,
    /// Sheets that already carried a block (defaults filled only).
    pub(super) kept: Vec<String>,
    /// Dirty sheets: never rewritten, reported instead.
    pub(super) dirty: Vec<String>,
    /// (sheet id, unmapped free-text name) pairs, kept verbatim in `legacy`.
    pub(super) legacy: Vec<(String, String)>,
    pub(super) warnings: Vec<String>,
}

/// Plan the 9→10 spells migration (read-only). For every `sheets/*.yaml`:
/// dirty sheets are listed and skipped (a serde round-trip would drop their
/// hand edits); sheets with a block only get missing defaults; the rest get
/// a block adopted precisely (D-9) from `chargen.json` when it belongs to
/// this sheet, else from the Markdown `## 法术` section — exact id or
/// slug-of-name only, everything else lands in `legacy`. Combat blocks and
/// refs are never touched.
pub(super) fn plan_spells_10(
    save: &Path,
    root: &Path,
    dirty: &BTreeSet<String>,
) -> Result<SpellsPlan> {
    let mut plan = SpellsPlan::default();
    let creation = chargen_state(save);
    // Sheets per class: the free text in chargen.json may only be adopted
    // when it unambiguously belongs to one sheet.
    let mut class_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut files: Vec<PathBuf> = fs::read_dir(save.join("sheets"))
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    files.sort();
    for f in &files {
        let class = fs::read_to_string(f)
            .ok()
            .and_then(|t| serde_norway::from_str::<charsheet::CharFile>(&t).ok())
            .and_then(|cf| cf.info.get("class").cloned())
            .map(|c| crate::chargen::slug(&c));
        if let Some(c) = class {
            *class_counts.entry(c).or_default() += 1;
        }
    }
    let mut books: BTreeMap<String, crate::classdata::Book> = BTreeMap::new();
    for f in files {
        if f.extension().is_none_or(|x| x != "yaml") {
            continue;
        }
        let Some(id) = f.file_stem().map(|s| s.to_string_lossy().to_string()) else {
            continue;
        };
        let rel = format!("sheets/{id}.yaml");
        if dirty.contains(&rel) {
            plan.dirty.push(id);
            continue;
        }
        let text = fs::read_to_string(&f)?;
        let mut cf: charsheet::CharFile = match serde_norway::from_str(&text) {
            Ok(cf) => cf,
            Err(e) => {
                plan.warnings
                    .push(format!("{id}: 角色卡无法解析（{e}），已跳过，请人工处理"));
                continue;
            }
        };
        if let Some(existing) = &mut cf.spells {
            existing.fill_defaults();
            plan.kept.push(id.clone());
            plan.sheets.push((id, cf));
            continue;
        }
        let rs = cf.ruleset.clone();
        let class = cf.info.get("class").map(|c| crate::chargen::slug(c));
        let book = match books.entry(rs.clone()) {
            std::collections::btree_map::Entry::Vacant(v) => {
                v.insert(crate::classdata::Book::load(&rs, Some(root))?);
                books.get(&rs).expect("just inserted")
            }
            std::collections::btree_map::Entry::Occupied(o) => o.into_mut(),
        };
        let cd = class.as_deref().and_then(|c| book.class(c));
        if cd.is_none() {
            if let Some(cls) = &class {
                plan.warnings.push(format!(
                    "{id}: class `{cls}` 没有职业数据（{rs}），spells 块留空；本地数据缺失时先导入再重跑迁移"
                ));
            }
        }
        let subclass = cd.and_then(|cd| crate::charsheet::subclass_of_cf(&cf, cd));
        let (mode, ability, universe) = match cd {
            Some(cd) => (
                crate::classdata::spell_mode(cd).unwrap_or_default(),
                cd.spell_ability
                    .clone()
                    .or_else(|| {
                        class
                            .as_deref()
                            .and_then(crate::data::class)
                            .and_then(|c| c.spell_ability)
                            .map(str::to_string)
                    })
                    .unwrap_or_default(),
                crate::classdata::spell_universe(book, cd, subclass.as_deref(), cf.level(), None),
            ),
            None => (String::new(), String::new(), BTreeMap::new()),
        };
        // Adopt source: chargen.json when it unambiguously belongs to this
        // sheet, else the Markdown 法术 section. Old spell-slot resources and
        // the Markdown body itself stay untouched.
        let texts = chargen_spells_for(&creation, &class, &class_counts)
            .unwrap_or_else(|| crate::chargen::markdown_spells(&cf.body_md));
        let (mapped, unmapped) = crate::chargen::map_spell_texts(&texts, &universe);
        let mut lists = charsheet::SpellLists {
            version: 1,
            mode: mode.clone(),
            ability,
            ..Default::default()
        };
        for sid in mapped {
            let level = universe.get(&sid).copied().unwrap_or(0);
            if level == 0 {
                lists.cantrips.push(sid);
            } else {
                match mode.as_str() {
                    "known" => lists.known.push(sid),
                    "spellbook" => lists.book.push(sid),
                    _ => lists.prepared.push(sid),
                }
            }
        }
        for name in &unmapped {
            plan.legacy.push((id.clone(), name.clone()));
        }
        lists.legacy = unmapped;
        cf.spells = Some(lists);
        plan.sheets.push((id, cf));
    }
    Ok(plan)
}

/// `chargen.json` if it exists and parses; `None` otherwise (it is an
/// optional adopt source, never a hard requirement).
fn chargen_state(save: &Path) -> Option<crate::chargen::Creation> {
    let p = crate::chargen::state_path(save);
    if !p.is_file() {
        return None;
    }
    serde_json::from_str(&fs::read_to_string(&p).ok()?).ok()
}

/// The free-text spells in `chargen.json`, but only when they unambiguously
/// belong to this sheet: same class, and exactly one sheet of that class in
/// the save (otherwise the Markdown is used instead).
fn chargen_spells_for(
    creation: &Option<crate::chargen::Creation>,
    class: &Option<String>,
    class_counts: &BTreeMap<String, usize>,
) -> Option<Vec<String>> {
    let c = creation.as_ref()?;
    if c.spells.is_empty() {
        return None;
    }
    let cls = class.as_deref()?;
    if c.class.as_deref() != Some(cls) {
        return None;
    }
    if class_counts.get(cls).copied() != Some(1) {
        return None;
    }
    Some(c.spells.clone())
}

/// Write the planned blocks. Per-sheet atomic; a failure leaves the save
/// consistent (schema stays 9 until the meta write, so a re-run converges:
/// already-written sheets take the `kept` path).
pub(super) fn apply_spells_10(save: &Path, plan: &SpellsPlan) -> Result<()> {
    for (_, cf) in &plan.sheets {
        charsheet::store(save, cf)?;
    }
    Ok(())
}
