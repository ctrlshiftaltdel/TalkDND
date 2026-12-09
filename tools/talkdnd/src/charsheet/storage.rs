use super::*;
pub fn store(save_dir: &Path, cf: &CharFile) -> Result<()> {
    if !crate::chargen::valid_id(&cf.id) {
        bail!(
            "invalid character id `{}`; use lowercase letters, digits and hyphens",
            cf.id
        );
    }
    let p = path(save_dir, &cf.id);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut current = cf.clone();
    current.version = if current.is_multiclass() { 2 } else { 1 };
    let text = format!(
        "# TalkDND character data (source of truth). Change it with `talkdnd char {} …`; never by hand.\n{}",
        cf.id,
        serde_norway::to_string(&current)?
    );
    atomic_write(&p, text.as_bytes())?;
    Ok(())
}

pub(super) fn parse_char_file(p: &Path, text: &str) -> Result<CharFile> {
    let cf: CharFile =
        serde_norway::from_str(text).with_context(|| format!("{} is not valid", p.display()))?;
    if cf.version > 2 {
        bail!(
            "{}: unsupported character schema version {} (this talkdnd supports up to 2); update talkdnd",
            p.display(),
            cf.version
        );
    }
    if cf.classes.len() > 1 && cf.version < 2 {
        bail!(
            "{}: multiclass sheet must use character schema version 2 (got {})",
            p.display(),
            cf.version
        );
    }
    if !cf.classes.is_empty() {
        let mut seen = std::collections::BTreeSet::new();
        let mut total = 0i32;
        let mut primaries = 0usize;
        for entry in &cf.classes {
            if entry.id.trim().is_empty() {
                bail!("{}: class entry has empty id", p.display());
            }
            if !seen.insert(entry.id.as_str()) {
                bail!("{}: duplicate class entry `{}`", p.display(), entry.id);
            }
            if entry.level < 1 {
                bail!(
                    "{}: class `{}` must have level >= 1 (got {})",
                    p.display(),
                    entry.id,
                    entry.level
                );
            }
            total += entry.level;
            if entry.primary {
                primaries += 1;
            }
        }
        if total > 20 {
            bail!("{}: total multiclass level {total} exceeds 20", p.display());
        }
        if primaries != 1 {
            bail!(
                "{}: multiclass classes list must have exactly one primary class (got {primaries})",
                p.display()
            );
        }
        if let Some(combat_lvl) = get_i(&cf.combat, "level") {
            if combat_lvl as i32 != total {
                bail!(
                    "{}: multiclass level sum ({total}) disagrees with combat.level ({combat_lvl})",
                    p.display()
                );
            }
        }
    }
    if let Some(c) = cf.controller.as_deref() {
        if c != PLAYER && c != DM {
            bail!(
                "{}: controller must be `player` or `dm` (got `{c}`)",
                p.display()
            );
        }
    }
    Ok(cf)
}

/// Load the structured file, migrating the Markdown sheet on first use. The
/// sheet's combat block and tail are absorbed so tool edits made to the
/// Markdown (e.g. `talkdnd level-up`) are kept.
pub fn load(save_dir: &Path, who: &str, book: &Book) -> Result<(CharFile, bool)> {
    let sheets = check::sheets(save_dir);
    let s = check::find(&sheets, who)?;
    if !crate::chargen::valid_id(&s.id) {
        bail!("invalid character id `{}` in {}", s.id, s.file.display());
    }
    let p = path(save_dir, &s.id);
    if !p.is_file() {
        return Ok((migrate(save_dir, s, book)?, true));
    }
    let mut cf: CharFile = parse_char_file(&p, &fs::read_to_string(&p)?)?;
    let text = fs::read_to_string(&s.file).unwrap_or_default();
    if text.contains(BEGIN) {
        let (_, block, tail) = split_md(&text);
        if let Some(b) = block {
            cf.combat = b;
        }
        cf.tail_md = tail;
    }
    Ok((cf, false))
}

fn member_for(ps: &mut PartyState, cf: &CharFile) -> Result<()> {
    let max = cf.max_hp();
    if let Some(m) = ps.members.get_mut(&cf.id) {
        if m.max_hp != max {
            if max > m.max_hp {
                m.hp += max - m.max_hp;
            }
            m.max_hp = max;
            m.hp = m.hp.min(max);
        }
        // Resource maxima and recharge follow the sheet; resources gained on
        // level-up are added without disturbing the current values of old ones.
        if let Some(Value::Mapping(res)) = cf.combat.get("resources") {
            for (k, v) in res {
                let Some(k) = k.as_str() else {
                    continue;
                };
                let Ok(def) = serde_norway::from_value::<ResourceDef>(v.clone()) else {
                    continue;
                };
                match m.resources.get_mut(k) {
                    Some(r) => {
                        r.max = def.max;
                        r.current = r.current.clamp(0, r.max);
                        r.recharge = def.recharge;
                        r.short_rest_regain = def.short_rest_regain;
                    }
                    None => {
                        m.resources
                            .insert(k.to_string(), ResourceState::from_def(&def));
                    }
                }
            }
        }
        return Ok(());
    }
    let creature: combat_sim::content::schema::Creature =
        serde_norway::from_value(cf.combat.clone()).map_err(|e| anyhow!("combat block: {e}"))?;
    ps.members
        .insert(cf.id.clone(), Member::from_creature(&creature));
    Ok(())
}

/// Live state for a character (party-state.yaml), created from the sheet if missing.
pub fn party(save_dir: &Path, cf: &CharFile) -> Result<PartyState> {
    let mut ps = PartyState::load(&party_path(save_dir))?;
    member_for(&mut ps, cf)?;
    Ok(ps)
}

pub(super) fn md_list(v: &[String]) -> String {
    if v.is_empty() {
        "—".into()
    } else {
        v.join("、")
    }
}

/// Write sheets/<id>.yaml, party-state and the rendered Markdown.
pub fn commit(save_dir: &Path, cf: &CharFile, ps: &PartyState) -> Result<()> {
    store(save_dir, cf)?;
    let pp = party_path(save_dir);
    if pp.parent().is_some_and(|d| d.is_dir()) {
        ps.save(&pp)?;
    }
    let ledger = crate::identify::load(save_dir).ok();
    let md = render_with(cf, ps.members.get(&cf.id), ledger.as_ref());
    atomic_write(markdown_path(save_dir, &cf.file)?, md.as_bytes())?;
    Ok(())
}

/// The rendered sheet path must stay inside the save directory: a hand-edited
/// `file:` in sheets/<id>.yaml must not write outside of it.
fn markdown_path(save_dir: &Path, file: &str) -> Result<PathBuf> {
    let rel = Path::new(file);
    let safe = !file.is_empty()
        && rel.is_relative()
        && rel
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !safe {
        bail!("invalid sheet path `{file}`; it must stay inside the save");
    }
    Ok(save_dir.join(rel))
}

// ---------- derived values: AC and weapon attacks ----------

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn add_flat(dice: &str, n: i32) -> String {
    if n == 0 {
        return dice.to_string();
    }
    // Find the trailing flat modifier.
    let (head, flat) = match dice.rfind(['+', '-']) {
        Some(i)
            if dice[i + 1..].chars().all(|c| c.is_ascii_digit()) && !dice[i + 1..].is_empty() =>
        {
            (&dice[..i], dice[i..].parse::<i32>().unwrap_or(0))
        }
        _ => (dice, 0),
    };
    classdata::dmg(head, flat + n)
}
