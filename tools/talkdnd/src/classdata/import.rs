//! Best-effort local rulebook Markdown importer for subclasses and backgrounds.

use super::{Book, DataFile};
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::PathBuf;

fn field_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let lower = text.to_lowercase();
    let i = lower.find(&key.to_lowercase())?;
    Some(
        text[i + key.len()..]
            .trim_start_matches([':', '*', ' '])
            .trim(),
    )
}

fn cut_at<'a>(s: &'a str, stops: &[&str]) -> &'a str {
    let lower = s.to_lowercase();
    let mut end = s.len();
    for st in stops {
        if let Some(i) = lower.find(&st.to_lowercase()) {
            end = end.min(i);
        }
    }
    s[..end].trim().trim_end_matches(['*', ' ', '.'])
}

fn clean(s: &str) -> String {
    s.replace("**", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Split "A, B, and a purse containing 25 gp" into items and gold.
fn items_and_gold(s: &str) -> (Vec<String>, i64) {
    let s = clean(s);
    let mut gold = 0;
    let mut items = Vec::new();
    for part in s.split([',', ';']) {
        let p = part.trim().trim_start_matches("and ").trim();
        let p = p
            .trim_start_matches("a set of ")
            .trim_start_matches("A set of ");
        let p = p
            .trim_start_matches("a ")
            .trim_start_matches("A ")
            .trim_start_matches("an ")
            .trim_start_matches("An ")
            .trim();
        if p.is_empty() {
            continue;
        }
        let words: Vec<&str> = p.split_whitespace().collect();
        if let Some(pos) = words.iter().position(|w| {
            let w = w.to_lowercase();
            w == "gp" || w == "gp." || w == "cp" || w == "gp)"
        }) {
            if pos > 0 {
                if let Ok(n) = words[pos - 1].parse::<i64>() {
                    gold += n;
                    let rest = words[..pos - 1].join(" ");
                    let rest = rest.trim_end_matches(" containing").trim();
                    if !rest.is_empty() && rest != "pouch containing" {
                        items.push(rest.to_string());
                    }
                    continue;
                }
            }
        }
        items.push(p.to_string());
    }
    (items, gold)
}

/// Best-effort background import (names, item lists, gold only).
/// 2014: a heading followed by `Feature: …`; fields may sit just before the
/// heading when the two-column page order is mixed up.
/// 2024: a heading followed by `Ability Scores:` … `Equipment: … (A) … (B) N GP`.
pub fn import_backgrounds(rs: &str, text: &str) -> BTreeMap<String, crate::options::BackgroundDef> {
    let lines: Vec<&str> = text.lines().collect();
    let heading = |l: &str| -> Option<String> {
        let t = l.trim();
        if !t.starts_with('#') {
            return None;
        }
        let h = t.trim_start_matches('#').trim().to_string();
        let words = h.split_whitespace().count();
        ((1..=4).contains(&words) && !h.contains(':')).then_some(h)
    };
    let mut out = BTreeMap::new();
    if rs == "2014" {
        const JUNK: &[&str] = &[
            "suggested",
            "specialty",
            "routines",
            "schemes",
            "event",
            "business",
            "origin",
            "other",
            "ideal",
            "bond",
            "flaw",
            "trait",
            "characteristic",
            "variant",
            "seclusion",
            "background",
            "feature",
            "customiz",
        ];
        let name_heading = |l: &str| {
            heading(l).filter(|h| {
                let lo = h.to_lowercase();
                h.split_whitespace().count() <= 3 && !JUNK.iter().any(|j| lo.contains(j))
            })
        };
        let field = |l: &str, key: &str| -> Option<String> {
            let pos = l.to_lowercase().find(&key.to_lowercase())?;
            Some(
                l[pos + key.len()..]
                    .trim_start_matches(['*', ':', ' '])
                    .to_string(),
            )
        };
        let stops = [
            "**Tool Proficiencies",
            "Tool Proficiencies",
            "**Languages",
            "Languages:",
            "**Equipment",
            "Equipment:",
        ];
        let mut i = 0;
        while i < lines.len() {
            let l = lines[i];
            let Some(sk) = field(l, "Skill Proficiencies") else {
                i += 1;
                continue;
            };
            let cluster_end = (i + 9).min(lines.len());
            // Next non-variant Feature heading.
            let Some(feat_at) = (i + 1..(i + 120).min(lines.len())).find(|j| {
                let t = lines[*j].trim();
                t.starts_with('#') && t.trim_start_matches('#').trim().starts_with("Feature:")
            }) else {
                i += 1;
                continue;
            };
            // A name heading shortly before the fields, but not past the
            // previous background's Feature heading.
            let mut before = None;
            for j in (i.saturating_sub(20)..i).rev() {
                let t = lines[j].trim();
                if t.starts_with('#') && t.trim_start_matches('#').trim().starts_with("Feature:") {
                    break;
                }
                if let Some(h) = name_heading(lines[j]) {
                    before = Some(h);
                    break;
                }
            }
            let between = (i + 1..feat_at).rev().find_map(|j| name_heading(lines[j]));
            let Some(name) = before.or(between) else {
                i = cluster_end;
                continue;
            };
            let mut b = crate::options::BackgroundDef {
                name: Some(name.clone()),
                feature: Some(
                    lines[feat_at].trim().trim_start_matches('#').trim()["Feature:".len()..]
                        .trim()
                        .to_string(),
                ),
                ..Default::default()
            };
            let own_stops: Vec<&str> = stops.to_vec();
            b.skills = clean(cut_at(&sk, &own_stops))
                .split(',')
                .map(|x| crate::chargen::slug(x.trim()))
                .filter(|x| !x.is_empty() && x.len() < 20)
                .collect();
            for j in i..cluster_end {
                let l = lines[j];
                if let Some(v) = field(l, "Tool Proficiencies") {
                    let v = clean(cut_at(
                        &v,
                        &["**Languages", "Languages:", "**Equipment", "Equipment:"],
                    ));
                    if b.tools.is_empty() && !v.is_empty() {
                        b.tools = v
                            .split(',')
                            .map(|x| x.trim().to_string())
                            .filter(|x| !x.is_empty())
                            .collect();
                    }
                }
                if let Some(v) = field(l, "Languages") {
                    let lo = v.to_lowercase();
                    if b.languages == 0 {
                        b.languages = if lo.starts_with("two") {
                            2
                        } else if lo.starts_with("one") {
                            1
                        } else {
                            0
                        };
                    }
                }
                if let Some(v) = field(l, "Equipment") {
                    if b.equipment.is_empty() {
                        // Equipment may wrap onto the next non-empty line.
                        let mut v = v.trim().to_string();
                        if !v.to_lowercase().contains("gp") {
                            if let Some(n) = lines[j + 1..cluster_end.min(j + 4)]
                                .iter()
                                .find(|x| !x.trim().is_empty() && !x.trim().starts_with('#'))
                            {
                                v = format!("{v} {}", n.trim());
                            }
                        }
                        let (items, gold) = items_and_gold(&v);
                        b.equipment = items;
                        b.gold = gold;
                    }
                }
            }
            out.entry(crate::chargen::slug(&name)).or_insert(b);
            i = cluster_end;
        }
        return out;
    }
    for (i, l) in lines.iter().enumerate() {
        let Some(h) = heading(l) else { continue };
        let window: Vec<&str> = lines[i + 1..(i + 14).min(lines.len())].to_vec();
        let joined = window.join(" ");
        let lo = h.to_lowercase();
        if !joined.contains("Ability Scores:")
            || !joined.contains("Equipment")
            || [
                "equipment",
                "proficien",
                "description",
                "ability",
                "feat",
                "background",
            ]
            .iter()
            .any(|j| lo.contains(j))
        {
            continue;
        }
        let name = h
            .split_whitespace()
            .map(|w| {
                let mut c = w.to_lowercase();
                if let Some(f) = c.get(..1) {
                    c = f.to_uppercase() + &c[1..];
                }
                c
            })
            .collect::<Vec<_>>()
            .join(" ");
        let mut b = crate::options::BackgroundDef {
            name: Some(name.clone()),
            ..Default::default()
        };
        if let Some(f) = field_after(&joined, "Feat:") {
            b.feat =
                Some(cut_at(f, &[" (see", "Skill Proficiencies", "Tool Proficiency"]).to_string());
        }
        if let Some(f) = field_after(&joined, "Skill Proficiencies:") {
            b.skills = cut_at(f, &["Tool Proficiency", "Equipment"])
                .split(" and ")
                .map(|x| crate::chargen::slug(x.trim()))
                .filter(|x| !x.is_empty())
                .collect();
        }
        if let Some(f) = field_after(&joined, "Tool Proficiency:") {
            let t = cut_at(f, &["Equipment", "(see"]);
            if !t.is_empty() {
                b.tools = vec![t.to_string()];
            }
        }
        if let Some(e) = field_after(&joined, "Equipment") {
            let e = e.replace("(8)", "(B)").replace("A or 8", "A or B");
            if let Some(a) = e.find("(A)") {
                let rest = &e[a + 3..];
                let (a_txt, b_txt) = match rest.find("(B)") {
                    Some(j) => (&rest[..j], Some(&rest[j + 3..])),
                    None => (rest, None),
                };
                let a_txt = a_txt
                    .trim()
                    .trim_end_matches("or")
                    .trim()
                    .trim_end_matches(';');
                let (items, gold) = items_and_gold(a_txt);
                b.options
                    .insert("A".into(), crate::options::Pack { items, gold });
                if let Some(bt) = b_txt {
                    let (_, g) = items_and_gold(
                        cut_at(bt, &["\n"])
                            .split_whitespace()
                            .take(2)
                            .collect::<Vec<_>>()
                            .join(" ")
                            .as_str(),
                    );
                    b.options.insert(
                        "B".into(),
                        crate::options::Pack {
                            items: Vec::new(),
                            gold: g,
                        },
                    );
                }
            }
        }
        if !b.options.is_empty() {
            out.insert(crate::chargen::slug(&name), b);
        }
    }
    out
}

/// Best-effort importer: subclass feature names by level from converted Markdown.
///
/// Looks for `<Class> Subclasses` headings, then subclass headings and
/// `Level N: Feature` headings below them. Writes names only (no rules text) and
/// marks every summary as "check the book".
pub fn import_markdown(rs: &str, srd: &Book, files: &[PathBuf]) -> Result<DataFile> {
    let mut out = DataFile {
        ruleset: Some(rs.to_string()),
        ..Default::default()
    };
    let class_ids: Vec<String> = srd.classes.keys().cloned().collect();
    let mut known: BTreeMap<(String, String), Vec<(i32, String)>> = BTreeMap::new();
    for f in files {
        // Page anchors are layout, not content: the importer parses the
        // paged Markdown exactly like the old page-less reader edition.
        let text = crate::library::read_text(f)?;
        for (id, b) in import_backgrounds(rs, &text) {
            out.backgrounds.entry(id).or_insert(b);
        }
        if rs == "2014" {
            import_2014(&text, srd, &mut out);
            for (c, name, feats) in import_2014_known(&text, srd) {
                let k = (c, name);
                if known
                    .get(&k)
                    .is_none_or(|f: &Vec<(i32, String)>| f.len() < feats.len())
                {
                    known.insert(k, feats);
                }
            }
            continue;
        }
        let mut cur_class: Option<String> = None;
        let mut cur_sub: Option<String> = None;
        for line in text.lines() {
            let t = line.trim();
            if !t.starts_with('#') {
                continue;
            }
            let h = t.trim_start_matches('#').trim();
            let lower = h.to_lowercase();
            if let Some(cname) = lower.strip_suffix(" subclasses") {
                let id = crate::chargen::slug(cname);
                cur_class = class_ids.contains(&id).then_some(id);
                cur_sub = None;
                continue;
            }
            let Some(cls) = cur_class.clone() else {
                continue;
            };
            if let Some((lv, name)) = parse_level_heading(h) {
                if let Some(s) = &cur_sub {
                    let e = out
                        .classes
                        .entry(cls.clone())
                        .or_default()
                        .subclasses
                        .entry(s.clone())
                        .or_default();
                    if !e.features.iter().any(|x| x.1 == name) {
                        e.features.push((lv, name, "见规则书（导入）".into()));
                    }
                }
                continue;
            }
            // A heading that names a class ends that class's subclass section.
            if class_ids.contains(&crate::chargen::slug(&lower))
                || lower.ends_with(" features")
                || lower.starts_with("chapter")
            {
                cur_class = None;
                cur_sub = None;
                continue;
            }
            let words = h.split_whitespace().count();
            let looks_like_name = (1..=6).contains(&words)
                && h.chars().any(|c| c.is_alphabetic())
                && !h.contains(':');
            if looks_like_name {
                let sid = crate::chargen::slug(h);
                let is_srd = srd.classes.get(&cls).is_some_and(|c| {
                    c.subclasses.iter().any(|(k, v)| {
                        *k == sid
                            || v.name.as_deref().map(crate::chargen::slug).as_deref()
                                == Some(sid.as_str())
                    })
                });
                let noise = ["spell", "level", "evel", "trait", "action"]
                    .iter()
                    .any(|n| sid.contains(n));
                if is_srd || noise {
                    cur_sub = None; // SRD subclass: tracked data already covers it
                } else {
                    cur_sub = Some(sid.clone());
                    out.classes
                        .entry(cls.clone())
                        .or_default()
                        .subclasses
                        .entry(sid)
                        .or_default()
                        .name = Some(title(h));
                }
            }
        }
    }
    // A real subclass starts with a feature at the level the class gains it.
    for (cid, c) in out.classes.iter_mut() {
        let first = srd
            .classes
            .get(cid)
            .and_then(|x| x.subclass_level)
            .filter(|_| rs == "2014")
            .unwrap_or(3);
        c.subclasses
            .retain(|_, s| s.features.iter().map(|f| f.0).min() == Some(first));
        for s in c.subclasses.values_mut() {
            s.features.sort_by_key(|f| f.0);
        }
    }
    out.classes.retain(|_, c| !c.subclasses.is_empty());
    // Lore headings the layout pass took for subclasses have no features.
    for c in out.classes.values_mut() {
        c.subclasses.retain(|_, s| !s.features.is_empty());
    }
    out.classes.retain(|_, c| !c.subclasses.is_empty());
    // Known 2014 subclasses replace what the layout pass guessed for them.
    for ((c, name), feats) in known {
        let sid = crate::chargen::slug(&name);
        let entry = out.classes.entry(c).or_default();
        let e = entry.subclasses.entry(sid).or_default();
        e.name = Some(name);
        e.features = feats
            .into_iter()
            .map(|(l, n)| (l, n, "见规则书（导入）".into()))
            .collect();
    }
    Ok(out)
}

/// 2014 PHB group headings that open each class's subclass list.
const GROUPS_2014: &[(&str, &str)] = &[
    ("primal paths", "barbarian"),
    ("bard colleges", "bard"),
    ("divine domains", "cleric"),
    ("druid circles", "druid"),
    ("druid circle", "druid"),
    ("martial archetypes", "fighter"),
    ("monastic traditions", "monk"),
    ("sacred oaths", "paladin"),
    ("ranger archetypes", "ranger"),
    ("roguish archetypes", "rogue"),
    ("sorcerous origins", "sorcerer"),
    ("otherworldly patrons", "warlock"),
    ("arcane traditions", "wizard"),
];

/// First "Nth level" in a feature's text ("At 6th level", "Starting at 14th level").
fn level_in_text(t: &str) -> Option<i32> {
    let low = t.to_lowercase();
    let i = low.find(" level")?;
    let head = &low[..i];
    let word = head
        .rsplit(|c: char| c.is_whitespace() || c == '(')
        .next()?;
    let digits: String = word.chars().take_while(|c| c.is_ascii_digit()).collect();
    let lv: i32 = digits.parse().ok()?;
    let suffix = &word[digits.len()..];
    (matches!(suffix, "st" | "nd" | "rd" | "th") && (1..=20).contains(&lv)).then_some(lv)
}

/// 2014 layout: `### Divine Domains` → `### Life Domain` → `#### Feature` headings
/// whose level is written in the text ("At 6th level ..."). Feature names only;
/// summaries stay "see the rulebook".
fn import_2014(text: &str, srd: &Book, out: &mut DataFile) {
    let lines: Vec<&str> = text.lines().collect();
    let mut cls: Option<String> = None;
    let mut sub: Option<(String, usize)> = None; // id, heading depth
    let mut group_depth = 0usize;
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim();
        i += 1;
        if !t.starts_with('#') {
            continue;
        }
        let depth = t.chars().take_while(|c| *c == '#').count();
        let mut h = t.trim_start_matches('#').trim().to_string();
        let lower = h.to_lowercase();
        if let Some((_, c)) = GROUPS_2014.iter().find(|(g, _)| lower == *g) {
            cls = Some(c.to_string());
            sub = None;
            group_depth = depth;
            continue;
        }
        let Some(c) = cls.clone() else {
            continue;
        };
        // Leaving the class: a shallower heading, a class name or a chapter.
        if depth < group_depth
            || srd.classes.contains_key(&crate::chargen::slug(&lower))
            || lower.starts_with("chapter")
            || lower.starts_with("creating a")
            || lower == "class features"
            || lower == "quick build"
        {
            cls = None;
            sub = None;
            continue;
        }
        // "Channel Divinity:" split over two headings.
        if h.ends_with(':') && i < lines.len() && lines[i].trim().starts_with('#') {
            h = format!("{} {}", h, lines[i].trim().trim_start_matches('#').trim());
            i += 1;
        }
        // Base-class feature names of any class are never subclasses or
        // subclass features (OCR moves them around the page).
        let class_feature = srd.classes.values().any(|cd| {
            cd.features
                .iter()
                .any(|f| crate::chargen::slug(&f.1) == crate::chargen::slug(&h))
        });
        const GENERIC: &[&str] = &[
            "ability-score-improvement",
            "extra-attack",
            "spellcasting",
            "proficiencies",
            "hit-points",
            "equipment",
            "class-features",
            "multiclassing",
            "quick-build",
        ];
        if class_feature || GENERIC.contains(&crate::chargen::slug(&h).as_str()) {
            continue; // OCR put a base-class feature heading here
        }
        if depth <= group_depth {
            // A subclass name.
            let sid = crate::chargen::slug(&h);
            let words = h.split_whitespace().count();
            let is_srd = srd.classes.get(&c).is_some_and(|cd| {
                cd.subclasses.iter().any(|(k, v)| {
                    *k == sid
                        || v.name.as_deref().map(crate::chargen::slug).as_deref()
                            == Some(sid.as_str())
                })
            });
            if is_srd || !(1..=6).contains(&words) || h.contains(':') {
                sub = None;
                continue;
            }
            out.classes
                .entry(c.clone())
                .or_default()
                .subclasses
                .entry(sid.clone())
                .or_default()
                .name = Some(title(&h));
            sub = Some((sid, depth));
            continue;
        }
        let Some((sid, _)) = sub.clone() else {
            continue;
        };
        let low = h.to_lowercase();
        if low.ends_with("level spells") || low.chars().all(|c| !c.is_alphabetic()) {
            continue; // table header
        }
        if srd
            .classes
            .contains_key(&crate::chargen::slug(low.trim_start_matches("the ")))
        {
            continue; // a class's lore sidebar ("The Cleric")
        }
        // Level from the first body paragraph.
        let body: String = lines[i..]
            .iter()
            .take_while(|l| !l.trim().starts_with('#'))
            .take(6)
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        let first = srd
            .classes
            .get(&c)
            .and_then(|x| x.subclass_level)
            .unwrap_or(3);
        let e = out
            .classes
            .entry(c.clone())
            .or_default()
            .subclasses
            .entry(sid)
            .or_default();
        let prev = e.features.last().map(|f| f.0).unwrap_or(first);
        let lv = level_in_text(&body).unwrap_or(prev).max(first);
        let name = title(&h);
        if !e.features.iter().any(|x| x.1 == name) {
            e.features.push((lv, name, "见规则书（导入）".into()));
        }
    }
}

/// 2014 Player's Handbook subclasses by name, with the words that mark their
/// own feature headings. OCR'd two-column pages interleave neighbouring
/// subclasses (Nature/Tempest, Trickery/War), so headings are given to the
/// subclass whose words they contain before falling back to page order.
/// SRD subclasses are listed too: they only bound the others' sections.
const KNOWN_2014: &[(&str, &str, &[&str])] = &[
    (
        "barbarian",
        "Path of the Berserker",
        &["berserker", "frenzy"],
    ),
    (
        "barbarian",
        "Path of the Totem Warrior",
        &["totem", "spirit"],
    ),
    ("bard", "College of Lore", &["lore"]),
    (
        "bard",
        "College of Valor",
        &["valor", "battle magic", "combat inspiration"],
    ),
    ("cleric", "Knowledge Domain", &["knowledge"]),
    ("cleric", "Life Domain", &["life"]),
    ("cleric", "Light Domain", &["light"]),
    ("cleric", "Nature Domain", &["nature", "charm animals"]),
    (
        "cleric",
        "Tempest Domain",
        &["tempest", "storm", "thunder", "wrath"],
    ),
    (
        "cleric",
        "Trickery Domain",
        &["trickery", "trickster", "duplicity", "cloak of shadows"],
    ),
    ("cleric", "War Domain", &["war ", "battle", "guided strike"]),
    ("druid", "Circle of the Land", &["land"]),
    (
        "druid",
        "Circle of the Moon",
        &[
            "moon",
            "combat wild shape",
            "elemental wild shape",
            "thousand forms",
        ],
    ),
    ("fighter", "Champion", &["champion", "critical"]),
    (
        "fighter",
        "Battle Master",
        &["battle master", "superiority", "maneuver", "student of war"],
    ),
    (
        "fighter",
        "Eldritch Knight",
        &["eldritch", "weapon bond", "war magic", "arcane charge"],
    ),
    (
        "monk",
        "Way of the Open Hand",
        &["open hand", "wholeness", "tranquility", "quivering"],
    ),
    ("monk", "Way of Shadow", &["shadow"]),
    (
        "monk",
        "Way of the Four Elements",
        &["four elements", "elemental", "disciple of the elements"],
    ),
    ("paladin", "Oath of Devotion", &["devotion"]),
    ("paladin", "Oath of the Ancients", &["ancients"]),
    (
        "paladin",
        "Oath of Vengeance",
        &["vengeance", "vengeful", "avenging"],
    ),
    ("ranger", "Hunter", &["hunter"]),
    (
        "ranger",
        "Beast Master",
        &["beast master", "companion", "bestial", "beast"],
    ),
    (
        "rogue",
        "Thief",
        &["thief's", "thief\u{2019}s", "fast hands", "second-story"],
    ),
    (
        "rogue",
        "Assassin",
        &["assassin", "infiltration", "impostor", "death strike"],
    ),
    (
        "rogue",
        "Arcane Trickster",
        &[
            "arcane trickster",
            "mage hand",
            "magical ambush",
            "versatile trickster",
            "spell thief",
        ],
    ),
    ("sorcerer", "Draconic Bloodline", &["draconic", "dragon"]),
    (
        "sorcerer",
        "Wild Magic",
        &[
            "wild magic",
            "tides of chaos",
            "bend luck",
            "controlled chaos",
            "spell bombardment",
        ],
    ),
    (
        "warlock",
        "The Archfey",
        &[
            "archfey",
            "fey presence",
            "misty escape",
            "beguiling",
            "dark delirium",
        ],
    ),
    ("warlock", "The Fiend", &["fiend", "dark one"]),
    (
        "warlock",
        "The Great Old One",
        &[
            "great old one",
            "awakened mind",
            "entropic ward",
            "thought shield",
            "create thrall",
        ],
    ),
    ("wizard", "School of Abjuration", &["abjur"]),
    ("wizard", "School of Conjuration", &["conjur"]),
    (
        "wizard",
        "School of Divination",
        &[
            "divination",
            "portent",
            "expert divination",
            "the third eye",
        ],
    ),
    (
        "wizard",
        "School of Enchantment",
        &[
            "enchant",
            "hypnotic",
            "split enchantment",
            "alter memories",
            "instinctive charm",
        ],
    ),
    (
        "wizard",
        "School of Evocation",
        &[
            "evocation",
            "sculpt",
            "potent cantrip",
            "empowered evocation",
            "overchannel",
        ],
    ),
    ("wizard", "School of Illusion", &["illusion", "illusory"]),
    (
        "wizard",
        "School of Necromancy",
        &["necromancy", "grim harvest", "undead", "inured"],
    ),
    (
        "wizard",
        "School of Transmutation",
        &["transmut", "minor alchemy", "shapechanger"],
    ),
];

fn squash(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .collect()
}

/// Known 2014 subclasses: anchored on their own name heading (or, when OCR lost
/// it, on a heading naming one of their words plus "spells"/"tenets"), and fed
/// every following heading that has a feature level, given to the sibling whose
/// words it names. Replaces whatever the layout pass found for them.
/// (class, subclass name, [(level, feature)]).
type KnownSub = (String, String, Vec<(i32, String)>);

fn import_2014_known(text: &str, srd: &Book) -> Vec<KnownSub> {
    let mut res = Vec::new();
    let lines: Vec<&str> = text.lines().collect();
    let heads: Vec<(usize, String)> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.trim_start().starts_with('#'))
        .map(|(i, l)| (i, l.trim().trim_start_matches('#').trim().to_string()))
        .collect();
    // The book index at the end repeats every name; stop at it.
    let end = heads
        .iter()
        .position(|(_, h)| h.eq_ignore_ascii_case("index"))
        .unwrap_or(heads.len());
    let heads = &heads[..end];
    for (c, _) in GROUPS_2014
        .iter()
        .map(|(g, c)| (c, g))
        .collect::<std::collections::BTreeMap<_, _>>()
    {
        let Some(gpos) = heads.iter().position(|(_, h)| {
            GROUPS_2014
                .iter()
                .any(|(g, cc)| cc == c && h.eq_ignore_ascii_case(g))
        }) else {
            continue;
        };
        // The class's section: back to its own class heading (subclass
        // descriptions often come before the group heading in the OCR order)
        // and forward to the next class heading.
        let is_class = |h: &str| srd.classes.contains_key(&crate::chargen::slug(h));
        let start = heads[..gpos]
            .iter()
            .rposition(|(_, h)| crate::chargen::slug(h) == *c)
            .unwrap_or(gpos);
        let stop = heads[gpos + 1..]
            .iter()
            .position(|(_, h)| {
                is_class(h)
                    || h.to_lowercase().starts_with("chapter")
                    || GROUPS_2014
                        .iter()
                        .any(|(g, cc)| cc != c && h.eq_ignore_ascii_case(g))
            })
            .map(|k| gpos + 1 + k)
            .unwrap_or(heads.len());
        let region = &heads[start..stop];
        let subs: Vec<&(&str, &str, &[&str])> = KNOWN_2014.iter().filter(|k| k.0 == *c).collect();
        // Anchors.
        let mut anchors: Vec<(usize, usize)> = Vec::new(); // (region index, sub index)
        for (si, (_, name, words)) in subs.iter().enumerate() {
            let n = squash(name);
            let short = squash(
                name.trim_start_matches("The ")
                    .split_whitespace()
                    .last()
                    .unwrap_or(""),
            );
            let pos = region.iter().position(|(_, h)| squash(h) == n).or_else(|| {
                region.iter().position(|(_, h)| {
                    let l = h.to_lowercase();
                    let s = squash(h);
                    (s.starts_with(&n) && l.ends_with("spells"))
                        || (l.starts_with("tenets of") && s.contains(&short))
                        || (s == squash(words[0]))
                })
            });
            if let Some(p) = pos {
                anchors.push((p, si));
            }
        }
        anchors.sort();
        let owner_by_words = |h: &str| -> Option<usize> {
            let l = format!("{} ", h.to_lowercase());
            let hits: Vec<usize> = subs
                .iter()
                .enumerate()
                .filter(|(_, k)| k.2.iter().any(|w| l.contains(w)))
                .map(|(i, _)| i)
                .collect();
            (hits.len() == 1).then(|| hits[0])
        };
        let first = srd
            .classes
            .get(*c)
            .and_then(|x| x.subclass_level)
            .unwrap_or(3);
        let mut feats: Vec<Vec<(i32, String)>> = vec![Vec::new(); subs.len()];
        let mut found = vec![false; subs.len()];
        for &(_, si) in &anchors {
            found[si] = true;
        }
        let anchor_rows: Vec<usize> = anchors.iter().map(|a| a.0).collect();
        for (ri, (li, h)) in region.iter().enumerate() {
            if anchor_rows.contains(&ri) && subs.iter().any(|k| squash(k.1) == squash(h)) {
                continue;
            }
            let Some(&(_, page_owner)) = anchors.iter().rev().find(|a| a.0 <= ri) else {
                continue;
            };
            let mut h = h.clone();
            let mut body_from = li + 1;
            if h.ends_with(':') {
                if let Some((nli, nh)) = region.get(ri + 1) {
                    h = format!("{h} {nh}");
                    body_from = nli + 1;
                }
            }
            let low = h.to_lowercase();
            let sl = crate::chargen::slug(&h);
            let base = srd
                .classes
                .values()
                .any(|cd| cd.features.iter().any(|f| crate::chargen::slug(&f.1) == sl));
            if base
                || low.ends_with("level spells")
                || low.starts_with("tenets of")
                || low.starts_with("cleric level")
                || low == "channel divinity"
                || is_class(&h)
                || subs.iter().any(|k| squash(k.1) == squash(&h))
                || GROUPS_2014.iter().any(|(g, _)| low == *g)
                || [
                    "cantrips",
                    "preparing and casting spells",
                    "domain spells",
                    "spellcasting focus",
                    "ritual casting",
                    "spellcasting ability",
                ]
                .contains(&low.as_str())
                || [
                    "spellcasting",
                    "ability score improvement",
                    "extra attack",
                    "proficiencies",
                    "equipment",
                    "hit points",
                    "quick build",
                    "class features",
                    "multiclassing",
                ]
                .contains(&low.as_str())
                || h.split_whitespace().count() > 7
                || !h.chars().next().is_some_and(|ch| ch.is_uppercase())
            {
                continue;
            }
            let body: String = lines[body_from.min(lines.len())..]
                .iter()
                .take_while(|l| !l.trim().starts_with('#'))
                .take(8)
                .copied()
                .collect::<Vec<_>>()
                .join(" ");
            let owner = owner_by_words(&h).unwrap_or(page_owner);
            let lv = level_in_text(&body);
            let spells = low.ends_with(" spells");
            if lv.is_none() && !spells {
                continue; // no level: lore or a table, not a feature
            }
            let lv = lv.unwrap_or(first).max(first.min(lv.unwrap_or(first)));
            if !feats[owner].iter().any(|f| squash(&f.1) == squash(&h)) {
                feats[owner].push((lv, title(&h)));
            }
        }
        let srd_sub = |name: &str| {
            srd.classes.get(*c).is_some_and(|cd| {
                cd.subclasses.iter().any(|(k, v)| {
                    squash(k) == squash(name)
                        || v.name.as_deref().map(squash).as_deref() == Some(squash(name).as_str())
                        || squash(name).contains(&squash(k))
                })
            })
        };
        for (si, (_, name, _)) in subs.iter().enumerate() {
            if srd_sub(name) || feats[si].is_empty() {
                continue;
            }
            let mut fs = std::mem::take(&mut feats[si]);
            fs.sort_by_key(|f| f.0);
            res.push((c.to_string(), name.to_string(), fs));
        }
    }
    res
}

fn title(h: &str) -> String {
    h.split_whitespace()
        .map(|w| {
            let l = w.to_lowercase();
            let mut cs = l.chars();
            match cs.next() {
                Some(f) => f.to_uppercase().collect::<String>() + cs.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `Level 3: Primal Companion` (tolerates OCR noise like `EVEL7: NAME`).
fn parse_level_heading(h: &str) -> Option<(i32, String)> {
    let up = h.to_uppercase();
    let i = up.find("EVEL")?;
    if i > 2 {
        return None;
    }
    let rest = &h[i + 4..];
    let rest = rest.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let lv: i32 = digits.parse().ok()?;
    if !(1..=20).contains(&lv) {
        return None;
    }
    let after = rest[digits.len()..]
        .trim_start_matches([' ', ':', '：'])
        .trim();
    let after = after.trim_start_matches(':').trim();
    if after.is_empty() {
        return None;
    }
    Some((lv, title(after)))
}
