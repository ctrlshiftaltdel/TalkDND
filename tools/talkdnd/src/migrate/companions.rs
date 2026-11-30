use super::*;

// ---------- 5→6: party companions move from NPCs/ to Characters/ ----------

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Move {
    /// File names inside NPCs/ and Characters/.
    pub(super) from: String,
    pub(super) to: String,
    /// sheets/<id>.yaml that points at the file, if any.
    pub(super) sheet: Option<PathBuf>,
}

impl Move {
    pub(super) fn describe(&self) -> String {
        format!("NPCs/{} → Characters/{}", self.from, self.to)
    }
}

#[derive(Debug, Default)]
pub(super) struct CompanionPlan {
    pub(super) moves: Vec<Move>,
    pub(super) warnings: Vec<String>,
}

#[derive(Debug, Default)]
pub(super) struct CompanionResult {
    pub(super) moves: Vec<Move>,
    pub(super) controllers: Vec<String>,
    pub(super) warnings: Vec<String>,
}

/// `file:` value of a sheets/<id>.yaml text (first top-level `file:` line).
fn sheet_file_field(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        l.strip_prefix("file:")
            .map(|v| v.trim().trim_matches(['"', '\'']).replace('\\', "/"))
    })
}

fn has_top_level(text: &str, key: &str) -> bool {
    let prefix = format!("{key}:");
    text.lines().any(|l| l.starts_with(&prefix))
}

/// A free name in Characters/ for `name`: the same name when free, else
/// `<stem>-companion.md`, `<stem>-companion-2.md`, ...
fn free_name(chars: &Path, name: &str, taken: &BTreeSet<String>) -> String {
    let free = |n: &str| !chars.join(n).exists() && !taken.contains(n);
    if free(name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.to_string(), String::new()),
    };
    let mut cand = format!("{stem}-companion{ext}");
    let mut n = 2;
    while !free(&cand) {
        cand = format!("{stem}-companion-{n}{ext}");
        n += 1;
    }
    cand
}

/// Which NPCs/ files are party members. A file is a companion when a
/// sheets/<id>.yaml points at it (the structured data exists only for party
/// members), or when its combat block is on the party side / on the party
/// list / in party-state. `_party.md` (the companion overview) moves too.
/// Everything else (story NPCs, notes) stays in NPCs/.
pub(super) fn plan_companions(save: &Path) -> CompanionPlan {
    let mut plan = CompanionPlan::default();
    let npcs = save.join("NPCs");
    if !npcs.is_dir() {
        return plan;
    }
    let chars = save.join("Characters");
    // NPCs/<name> -> sheet path
    let mut by_sheet: std::collections::BTreeMap<String, PathBuf> = Default::default();
    if let Ok(rd) = fs::read_dir(save.join("sheets")) {
        let mut files: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        files.sort();
        for f in files {
            if f.extension().is_none_or(|x| x != "yaml") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&f) else {
                continue;
            };
            if let Some(name) = sheet_file_field(&text).and_then(|v| {
                v.strip_prefix("NPCs/")
                    .filter(|n| !n.contains('/'))
                    .map(str::to_string)
            }) {
                by_sheet.insert(name, f);
            }
        }
    }
    let party: BTreeSet<String> = crate::start::party_ids(save).into_iter().collect();
    let live: BTreeSet<String> =
        PartyState::load(&save.join("combat").join(combat_sim::party::FILE_NAME))
            .map(|ps| ps.members.keys().cloned().collect())
            .unwrap_or_default();
    let mut names: Vec<String> = fs::read_dir(&npcs)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let mut taken = BTreeSet::new();
    for name in names {
        let is_overview = name == "_party.md";
        let sheet = by_sheet.get(&name).cloned();
        let companion = is_overview
            || sheet.is_some()
            || (name.ends_with(".md")
                && fs::read_to_string(npcs.join(&name))
                    .ok()
                    .and_then(|t| crate::start::combat_block(&t))
                    .is_some_and(|b| {
                        let id = b.get("id").and_then(|v| v.as_str()).unwrap_or("");
                        b.get("side").and_then(|v| v.as_str()) == Some("party")
                            || (!id.is_empty() && (party.contains(id) || live.contains(id)))
                    }));
        if !companion {
            continue;
        }
        let to = free_name(&chars, &name, &taken);
        if to != name {
            plan.warnings.push(format!(
                "Characters/{name} 已存在，NPCs/{name} 改名为 Characters/{to}（两份都保留，请人工核对）"
            ));
        }
        taken.insert(to.clone());
        plan.moves.push(Move {
            from: name,
            to,
            sheet,
        });
    }
    plan
}

/// Insert `- **操控**：…` as the first line of the generated part of a
/// rendered sheet, exactly where `charsheet::render` puts it. Sheets that
/// were never rendered (no generated part) get it on their next render.
fn add_controller_line(md: &str, controller: &str) -> Option<String> {
    let anchor = format!("{}\n\n## 角色选项\n\n", charsheet::BEGIN);
    let at = md.find(&anchor)? + anchor.len();
    if md[at..].starts_with("- **操控**：") {
        return None;
    }
    Some(format!(
        "{}{}{}",
        &md[..at],
        charsheet::controller_line(controller),
        &md[at..]
    ))
}

/// Move the companions, point their sheets at the new files and give every
/// structured sheet a `controller:`. Text edits only (no serde round-trip), so
/// comments, unknown fields and hand edits survive. Idempotent.
pub(super) fn move_companions(save: &Path) -> Result<CompanionResult> {
    let plan = plan_companions(save);
    let mut out = CompanionResult {
        warnings: plan.warnings.clone(),
        ..Default::default()
    };
    let npcs = save.join("NPCs");
    let chars = save.join("Characters");
    if !plan.moves.is_empty() {
        fs::create_dir_all(&chars).with_context(|| format!("create {}", chars.display()))?;
    }
    for m in &plan.moves {
        let src = npcs.join(&m.from);
        let dest = chars.join(&m.to);
        if dest.exists() {
            bail!("{} already exists; not overwriting it", dest.display());
        }
        if m.from == "_party.md" {
            // The overview's links were relative to NPCs/.
            let text =
                fs::read_to_string(&src).with_context(|| format!("read {}", src.display()))?;
            let fixed = text
                .replace("](../Characters/", "](")
                .replace("`../Characters/", "`");
            atomic_write(&dest, fixed.as_bytes())?;
            fs::remove_file(&src).with_context(|| format!("remove {}", src.display()))?;
        } else {
            fs::rename(&src, &dest)
                .with_context(|| format!("move {} to {}", src.display(), dest.display()))?;
        }
        if let Some(sheet) = &m.sheet {
            let text = fs::read_to_string(sheet)?;
            let old = format!("NPCs/{}", m.from);
            let new = format!("Characters/{}", m.to);
            let edited: Vec<String> = text
                .lines()
                .map(|l| {
                    if l.starts_with("file:") && l.contains(&old) {
                        l.replacen(&old, &new, 1)
                    } else {
                        l.to_string()
                    }
                })
                .collect();
            let mut edited = edited.join("\n");
            if text.ends_with('\n') {
                edited.push('\n');
            }
            atomic_write(sheet, edited.as_bytes())?;
        }
        out.moves.push(m.clone());
    }
    let moved_sheets: BTreeSet<PathBuf> =
        plan.moves.iter().filter_map(|m| m.sheet.clone()).collect();

    // controller: for every structured sheet that lacks one.
    let mut sheet_files: Vec<PathBuf> = fs::read_dir(save.join("sheets"))
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    sheet_files.sort();
    for f in sheet_files {
        if f.extension().is_none_or(|x| x != "yaml") {
            continue;
        }
        let text = fs::read_to_string(&f)?;
        let Some(file) = sheet_file_field(&text) else {
            continue;
        };
        let id = f
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let controller = if has_top_level(&text, "controller") {
            text.lines()
                .find_map(|l| l.strip_prefix("controller:"))
                .map(|v| v.trim().trim_matches(['"', '\'']).to_string())
                .unwrap_or_default()
        } else {
            let combat = serde_norway::from_str::<serde_norway::Value>(&text)
                .ok()
                .and_then(|v| v.get("combat").cloned())
                .unwrap_or_default();
            let c = if moved_sheets.contains(&f) {
                charsheet::DM
            } else {
                charsheet::infer_controller(&file, &combat)
            };
            let mut edited = String::new();
            let mut done = false;
            for l in text.split_inclusive('\n') {
                edited.push_str(l);
                if !done && l.starts_with("file:") {
                    if !l.ends_with('\n') {
                        edited.push('\n');
                    }
                    edited.push_str(&format!("controller: {c}\n"));
                    done = true;
                }
            }
            atomic_write(&f, edited.as_bytes())?;
            out.controllers.push(format!("{id}={c}"));
            c.to_string()
        };
        // Rendered sheets show the controller in their generated part.
        let md_path = save.join(&file);
        if md_path.starts_with(&chars) && md_path.is_file() {
            let md = fs::read_to_string(&md_path)?;
            if let Some(new) = add_controller_line(&md, &controller) {
                atomic_write(&md_path, new.as_bytes())?;
            }
        }
    }
    Ok(out)
}

/// A companion sheet the DM had hand-edited before the move stays flagged
/// under its new path: the manifest keeps the old fingerprint.
pub(super) fn carry_dirty_flags(
    save: &Path,
    moved: &[Move],
    dirty: &BTreeSet<String>,
) -> Result<()> {
    carry_dirty_flags_guarded(save, moved, dirty, None)
}

/// [`carry_dirty_flags`] with a test-only fault hook (production always
/// passes `None`): it runs once the manifest lock is held and just before
/// the manifest is read, so a test can commit a competing writer's update
/// at the point the lock has made impossible to interleave with the read
/// (mirrors `after_write_guarded` in `combat_sim::integrity`).
pub(super) fn carry_dirty_flags_guarded(
    save: &Path,
    moved: &[Move],
    dirty: &BTreeSet<String>,
    fault: Option<&dyn Fn()>,
) -> Result<()> {
    // The manifest read-modify-write runs under the integrity manifest lock:
    // after_write (above) has released it by the time this runs, so a
    // concurrent writer may have committed in between and this in-lock load
    // must pick its update up instead of overwriting it with a copy read
    // earlier (issue #154). `dirty` is an input — the paths that were
    // already flagged before the migration wrote anything — not a manifest
    // copy.
    let _lock = combat_sim::integrity::lock(save)?;
    if let Some(f) = fault {
        f();
    }
    let Some(mut m) = combat_sim::integrity::load(save)? else {
        return Ok(());
    };
    let mut changed = false;
    for mv in moved {
        let old = format!("NPCs/{}", mv.from);
        if !dirty.contains(&old) || mv.from.starts_with('_') {
            continue;
        }
        let new = format!("Characters/{}", mv.to);
        if let Some(h) = m.files.remove(&old) {
            m.files.insert(new, h);
            changed = true;
        }
    }
    if changed {
        combat_sim::integrity::store(save, &m)?;
    }
    Ok(())
}
