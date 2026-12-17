//! Secret filtering, reference tagging, and text formatting helpers.

use super::*;

// ------------------------------------------------------------------ secret

pub(super) fn secret_terms(root: &Path, save: &Path) -> Result<Vec<secret::Term>> {
    // Keep the fail-closed validation of the manual ledger and the two DM
    // notes files. `collect_uncached` itself treats an unreadable source as
    // empty, which is fine for missing files but not for corrupt JSON/YAML.
    let manual_path = save.join(secret::FILE);
    match fs::read_to_string(&manual_path) {
        Ok(text) => {
            let manual: secret::Manual = serde_norway::from_str(&text)
                .map_err(|e| anyhow!("{} 损坏：{e}", save_rel(root, save, secret::FILE)))?;
            if manual.version > 1 {
                bail!(
                    "{} 的版本是 {}，本程序只支持 1；请升级 talkdnd",
                    save_rel(root, save, secret::FILE),
                    manual.version
                );
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(anyhow!(
                "无法读取 {}：{e}",
                save_rel(root, save, secret::FILE)
            ))
        }
    }
    for file in ["dm-secrets.md", original::PLAN_FILE] {
        let path = save.join(file);
        if path.is_file() {
            fs::read_to_string(&path)
                .map_err(|e| anyhow!("无法读取 {}：{e}", save_rel(root, save, file)))?;
        }
    }
    // Same read-only collection as `guard`: dm-secrets, dm-plan, manual
    // terms, original hidden faces, adventure future/DM-only sections. This
    // function never calls `secret::collect`, so no cache file is written.
    Ok(secret::collect_uncached(save, root)
        .into_iter()
        .filter(|t| t.term.trim().chars().count() >= 2)
        .collect())
}

pub(super) fn hits_secret(text: &str, terms: &[secret::Term]) -> bool {
    let hay = text.to_lowercase();
    terms
        .iter()
        .any(|t| contains_term(&hay, &t.term.to_lowercase()))
}

/// The same matching rule as `talkdnd guard`: English terms need word
/// boundaries, Chinese terms match as substrings.
pub(super) fn contains_term(hay: &str, term: &str) -> bool {
    if term.is_empty() {
        return false;
    }
    let word = |c: char| c.is_ascii_alphanumeric();
    let mut from = 0;
    while let Some(pos) = hay[from..].find(term) {
        let start = from + pos;
        let end = start + term.len();
        let left_ok =
            !term.starts_with(word) || !hay[..start].chars().next_back().is_some_and(word);
        let right_ok = !term.ends_with(word) || !hay[end..].chars().next().is_some_and(word);
        if left_ok && right_ok {
            return true;
        }
        from = start + term.chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// `npc:E-001` / `entity:E-001` / `original:O-001` tags, as written by
/// `reveal add --tag` and `reveal add --original`.
pub(super) fn reference_tags(text: &str) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    for token in text.split(|c: char| {
        c.is_whitespace() || matches!(c, '、' | ',' | '，' | ';' | '；' | '(' | ')' | '（' | '）')
    }) {
        for (prefix, kind) in [
            ("npc:", "npc"),
            ("entity:", "entity"),
            ("original:", "original"),
        ] {
            if let Some(pos) = token.to_lowercase().find(prefix) {
                let rest = &token[pos + prefix.len()..];
                let id: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                    .collect();
                if !id.is_empty() {
                    out.push((kind, id));
                }
            }
        }
    }
    out
}

pub(super) fn contains_name(hay: &str, name: &str) -> bool {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return false;
    }
    if name.is_ascii() {
        // Keep spaces so English names still sit on word boundaries.
        contains_term(&hay.to_lowercase(), &name)
    } else {
        adventure::normalize_for_search(hay).contains(&adventure::normalize_for_search(&name))
    }
}

// ---------------------------------------------------------------- helpers

pub(super) fn public_entry(r: &RawEntry, full: bool) -> Entry {
    let mut e = r.entry.clone();
    let source = if full { &r.body } else { &r.entry.excerpt };
    e.excerpt = clip(
        &strip_heading(source),
        if full { GET_CAP } else { EXCERPT_CAP },
    );
    if e.excerpt.is_empty() {
        e.excerpt = e.title.clone();
    }
    e
}

pub(super) fn authority_rank(authority: &str) -> u8 {
    match authority {
        "ruling" => 0,
        "save" => 1,
        "book" => 2,
        "srd" => 3,
        "adventure" => 4,
        "original" => 5,
        _ => 9,
    }
}

pub(super) fn strip_heading(text: &str) -> String {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or("");
    if first.trim_start().starts_with('#') {
        lines.collect::<Vec<_>>().join("\n")
    } else {
        text.to_string()
    }
}

pub(super) fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push('…');
    out
}

pub(super) fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn rel(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(rest) => rest.to_string_lossy().replace('\\', "/"),
        Err(_) => path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| ".".to_string()),
    }
}

pub(super) fn save_rel(root: &Path, save: &Path, file: &str) -> String {
    format!("{}/{}", rel(root, save), file)
}

pub(super) fn sanitize(root: &Path, save: &Path, text: &str) -> String {
    let save_abs = save.display().to_string();
    let root_abs = root.display().to_string();
    let mut out = text.replace(&save_abs, &rel(root, save));
    if !root_abs.is_empty() {
        out = out.replace(&root_abs, ".");
    }
    out
}

pub(super) fn sanitize_text(root: &Path, save: &Path, text: &str) -> String {
    sanitize(root, save, text)
}
