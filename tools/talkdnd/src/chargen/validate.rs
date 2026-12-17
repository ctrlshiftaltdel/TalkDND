use super::*;

pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

/// Weapon kinds a starting-equipment placeholder can ask the player to name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WeaponPick {
    Simple,
    Martial,
    SimpleMelee,
    MartialMelee,
}

/// Parse the placeholder text (`{martial weapon}` and friends) into a weapon
/// kind. Only forms the weapon table can classify are handled; instruments
/// and tool placeholders stay unresolved.
fn weapon_pick(text: &str) -> Option<WeaponPick> {
    let inner = text
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .trim()
        .to_lowercase();
    match inner.as_str() {
        "simple weapon" => Some(WeaponPick::Simple),
        "martial weapon" => Some(WeaponPick::Martial),
        "simple melee weapon" => Some(WeaponPick::SimpleMelee),
        "martial melee weapon" => Some(WeaponPick::MartialMelee),
        _ => None,
    }
}

fn weapon_fits(pick: WeaponPick, w: &crate::classdata::Weapon) -> bool {
    match pick {
        WeaponPick::Simple => w.category == "simple",
        WeaponPick::Martial => w.category == "martial",
        WeaponPick::SimpleMelee => w.category == "simple" && !w.ranged,
        WeaponPick::MartialMelee => w.category == "martial" && !w.ranged,
    }
}

/// Replace one starting-equipment placeholder (`{simple weapon}` and friends)
/// with a concrete item, chosen with the supplied RNG so random companions are
/// reproducible. Weapons are restricted to the class's proficiencies when the
/// class is known. Non-weapon placeholders (instruments/tools) resolve to a
/// generic concrete item; anything else stays unresolved.
pub fn resolve_placeholder(
    text: &str,
    cls: Option<&crate::classdata::ClassDef>,
    book: &crate::classdata::Book,
    rng: &mut dyn DiceRng,
) -> Option<String> {
    if let Some(pick) = weapon_pick(text) {
        let mut candidates: Vec<&crate::classdata::Weapon> = book
            .weapons
            .iter()
            .filter(|w| weapon_fits(pick, w))
            .filter(|w| cls.is_none_or(|c| crate::classdata::proficient(Some(c), w)))
            .collect();
        if candidates.is_empty() {
            candidates = book
                .weapons
                .iter()
                .filter(|w| weapon_fits(pick, w))
                .collect();
        }
        if candidates.is_empty() {
            return None;
        }
        let i = (rng.roll_die(candidates.len() as u32) - 1) as usize;
        return Some(candidates[i].name.clone());
    }
    let inner = text
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .trim()
        .to_lowercase();
    match inner.as_str() {
        "musical instrument" => Some("lute".into()),
        "artisan's tools or musical instrument" | "artisans tools or musical instrument" => {
            Some("smith's tools".into())
        }
        _ => None,
    }
}

/// Chinese weapon aliases accepted in `chargen set equipment`. Mirrors
/// `classdata::ZH` (private to that module); the free-text scan there is
/// substring-based, while a placeholder needs a complete name. A test keeps
/// every alias resolving to the same weapon through the existing scan.
pub(super) const WEAPON_ZH_ALIASES: &[(&str, &str)] = &[
    ("轻弩", "light-crossbow"),
    ("手弩", "hand-crossbow"),
    ("重弩", "heavy-crossbow"),
    ("长剑", "longsword"),
    ("短剑", "shortsword"),
    ("巨剑", "greatsword"),
    ("细剑", "rapier"),
    ("刺剑", "rapier"),
    ("弯刀", "scimitar"),
    ("匕首", "dagger"),
    ("巨斧", "greataxe"),
    ("战斧", "battleaxe"),
    ("手斧", "handaxe"),
    ("标枪", "javelin"),
    ("长棍", "quarterstaff"),
    ("木棍", "quarterstaff"),
    ("硬头锤", "mace"),
    ("钉头锤", "mace"),
    ("短弓", "shortbow"),
    ("长弓", "longbow"),
    ("战锤", "warhammer"),
    ("轻锤", "light-hammer"),
    ("巨锤", "maul"),
    ("巨棒", "greatclub"),
    ("木棒", "club"),
    ("投石索", "sling"),
    ("飞镖", "dart"),
    ("长鞭", "whip"),
    ("镰刀", "sickle"),
    ("晨星", "morningstar"),
    ("链枷", "flail"),
    ("长柄刀", "glaive"),
    ("长戟", "halberd"),
    ("长枪", "pike"),
    ("骑枪", "lance"),
    ("三叉戟", "trident"),
    ("战镐", "war-pick"),
    ("吹箭筒", "blowgun"),
    ("长矛", "spear"),
    ("矛", "spear"),
];

/// The SRD weapon a complete equipment name refers to: its id or English
/// name, singular or plural, or one of the explicit Chinese aliases. Free
/// text that merely contains a weapon word names no weapon here.
pub(super) fn exact_weapon_name<'a>(
    name: &str,
    book: &'a crate::classdata::Book,
) -> Option<&'a crate::classdata::Weapon> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    if let Some((_, id)) = WEAPON_ZH_ALIASES.iter().find(|(zh, _)| *zh == name) {
        return book.weapons.iter().find(|w| w.id == *id);
    }
    let key = slug(name);
    if key.is_empty() {
        return None;
    }
    book.weapons.iter().find(|w| {
        let names = [slug(&w.id), slug(&w.name)];
        names.contains(&key) || names.iter().any(|base| format!("{base}s") == key)
    })
}

/// The weapon an equipment entry names and how many the player recorded.
/// The count comes from the character sheet's own item parser, so both paths
/// read `2 longswords` the same way; zero or negative counts name nothing.
fn counted_weapon<'a>(
    entry: &str,
    book: &'a crate::classdata::Book,
) -> Option<(&'a crate::classdata::Weapon, i32)> {
    let item = crate::charsheet::parse_item(entry);
    if item.qty <= 0 {
        return None;
    }
    exact_weapon_name(&item.name, book).map(|w| (w, item.qty))
}

/// Placeholders among the class and background items that the player's
/// explicit `equipment` entries do not cover.
///
/// Only complete weapon names count (see [`exact_weapon_name`]), and only the
/// positive quantity the sheet records: `2 longswords` deducts two same-kind
/// slots, `0 longswords` deducts none. A weapon that fits two kinds at once
/// (the 2014 druid's `{simple weapon}` + `{simple melee weapon}`) cannot be
/// attributed to either, so both prompts stay. More named weapons than slots
/// also leave the prompts, so extra equipment is never mistaken for the
/// placeholder.
fn unresolved_placeholders(c: &Creation) -> Vec<String> {
    let book = crate::classdata::Book::srd(c.rs());
    let named: Vec<(&crate::classdata::Weapon, i32)> = c
        .equipment
        .iter()
        .filter_map(|entry| counted_weapon(entry, &book))
        .collect();
    let pending: Vec<(String, Option<WeaponPick>)> = c
        .class_items
        .iter()
        .cloned()
        .chain(c.background_pack(None).items)
        .filter(|it| crate::options::is_placeholder(it))
        .map(|it| {
            let pick = weapon_pick(&it);
            (it, pick)
        })
        .collect();
    // Kinds the placeholders ask for; a weapon fitting more than one of them
    // cannot be assigned to a single kind.
    let mut kinds: Vec<WeaponPick> = Vec::new();
    for (_, pick) in &pending {
        if let Some(k) = pick {
            if !kinds.contains(k) {
                kinds.push(*k);
            }
        }
    }
    // The sheet parser accepts any i32 count, so summing them in i32 could
    // overflow on two huge positive lines. Count in i64: the comparison only
    // needs to know whether the total exceeds the number of slots.
    let available: Vec<i64> = kinds
        .iter()
        .map(|k| {
            named
                .iter()
                .filter(|(w, _)| {
                    let fits: Vec<WeaponPick> = kinds
                        .iter()
                        .copied()
                        .filter(|other| weapon_fits(*other, w))
                        .collect();
                    fits.len() == 1 && fits[0] == *k
                })
                .map(|(_, qty)| i64::from(*qty))
                .sum()
        })
        .collect();
    let mut resolved = vec![false; pending.len()];
    for (kind, slots) in kinds.iter().zip(available) {
        let total = pending
            .iter()
            .filter(|(_, pick)| pick == &Some(*kind))
            .count() as i64;
        if slots > total {
            continue;
        }
        let mut left = slots;
        for (i, (_, pick)) in pending.iter().enumerate() {
            if pick == &Some(*kind) && left > 0 {
                resolved[i] = true;
                left -= 1;
            }
        }
    }
    pending
        .iter()
        .zip(resolved)
        .filter(|(_, done)| !done)
        .map(|((text, _), _)| text.clone())
        .collect()
}

/// Validation before the character sheet exists (the creation draft stage).
pub fn validate(c: &Creation) -> Report {
    validate_with(c, false)
}

/// `sheet_ready` is true once `Characters/<id>.md` exists (after `chargen
/// sheet`/`confirm`). Some warnings only make sense then: a prepared-spell
/// shortfall reads as "creation incomplete" while `char <id> prepare` cannot
/// run yet, so it is held back until the sheet exists.
pub fn validate_with(c: &Creation, sheet_ready: bool) -> Report {
    let mut e = Vec::new();
    let mut w = Vec::new();
    let rs = c.rs().to_string();
    if let Err(error) = Ruleset::parse(c.ruleset.as_deref().unwrap_or("5.5e-srd")) {
        e.push(error.to_string());
    }
    let sp = c.species.as_deref().and_then(|s| data::species(&rs, s));
    if let Some(s) = c.species.as_deref() {
        if sp.is_none() {
            w.push(format!(
                "species `{s}` is not in SRD ({rs}); check it against the player's book"
            ));
        }
    }
    let cls = c.class.as_deref().and_then(data::class);
    if let Some(s) = c.class.as_deref() {
        if cls.is_none() {
            w.push(format!(
                "class `{s}` is not an SRD class; check it against the player's book"
            ));
        }
    }
    let bg = c
        .background
        .as_deref()
        .and_then(|b| data::background(&rs, b));
    if let Some(b) = c.background.as_deref() {
        if bg.is_none() {
            w.push(format!(
                "background `{b}` is not in SRD ({rs}); check it against the player's book"
            ));
        }
    }

    // Scores vs method.
    if c.scores.len() == 6 {
        let mut base: Vec<i32> = ABILITIES
            .iter()
            .map(|a| c.scores.get(*a).copied().unwrap_or(0))
            .collect();
        match c.method.as_deref() {
            Some("pointbuy") => {
                let mut total = 0;
                for (a, v) in ABILITIES.iter().zip(&base) {
                    match data::point_cost(*v) {
                        Some(x) => total += x,
                        None => e.push(format!("point buy: {a} {v} must be 8..15")),
                    }
                }
                if total > 27 {
                    e.push(format!("point buy costs {total} > 27"));
                } else if total < 27 {
                    w.push(format!("point buy spends {total} of 27 points"));
                }
            }
            Some("roll") | Some("array") => {
                let mut pool = c.pool.clone();
                pool.sort();
                base.sort();
                if pool != base {
                    e.push(format!(
                        "assigned scores {base:?} are not the {} {pool:?}",
                        c.method.as_deref().unwrap_or("")
                    ));
                }
            }
            _ => e.push("method must be roll, array or pointbuy".into()),
        }
    } else if !c.scores.is_empty() {
        e.push("all six abilities need a score".into());
    }

    // Increases.
    let asi_sum: i32 = c.asi.values().sum();
    if c.asi.values().any(|v| *v < 0) {
        e.push("increases cannot be negative".into());
    }
    if rs == "2024" {
        if c.asi_done {
            let vals: Vec<i32> = c.asi.values().copied().filter(|v| *v != 0).collect();
            let ok_shape = matches!(vals.len(), 2 if asi_sum == 3 && vals.contains(&2))
                || (vals.len() == 3 && vals.iter().all(|v| *v == 1));
            if !ok_shape {
                e.push("2024 background increases must be +2/+1 or +1/+1/+1".into());
            }
            if let Some(bg) = bg {
                for a in c.asi.keys().filter(|a| c.asi[*a] != 0) {
                    if !bg.abilities.contains(&a.as_str()) {
                        e.push(format!(
                            "background {} cannot raise {a} (allowed: {})",
                            bg.id,
                            bg.abilities.join(", ")
                        ));
                    }
                }
            }
        }
    } else if let Some(sp) = sp {
        if c.asi_done {
            if asi_sum != sp.free_asi as i32 || c.asi.values().any(|v| *v > 1) {
                if sp.free_asi == 0 {
                    if asi_sum != 0 {
                        e.push(format!(
                            "{} has fixed increases only; remove extra asi",
                            sp.id
                        ));
                    }
                } else {
                    e.push(format!(
                        "{} picks {} different +1 increases",
                        sp.id, sp.free_asi
                    ));
                }
            }
            for a in c.asi.keys() {
                if sp.free_asi_exclude.contains(&a.as_str()) && c.asi[a] > 0 {
                    e.push(format!("{} cannot put a free increase into {a}", sp.id));
                }
            }
        }
    }
    let cap = 20;
    for (a, v) in c.final_scores() {
        if c.scores.len() == 6 && (v > cap || v < 3) {
            e.push(format!("{a} {v} outside 3..{cap}"));
        }
    }

    // Skills.
    if !c.skills.is_empty() {
        for s in c.skills.iter().chain(c.background_skills.iter()) {
            if data::skill_ability(s).is_none() {
                e.push(format!("unknown skill `{s}`"));
            }
        }
        // A chosen skill already granted by the background or species is a
        // duplicate pick. Report it together with the remaining count in one
        // self-consistent sentence: the old separate lines said "1 chosen
        // skills, may pick 3" right after saying one pick was already granted,
        // which read as if two still had to be chosen.
        let bg_skills: Vec<String> = c
            .background
            .as_deref()
            .and_then(|b| data::background(&rs, b))
            .map(|b| b.skills.iter().map(|s| s.to_string()).collect())
            .unwrap_or_else(|| c.background_skills.clone());
        let sp_skills: Vec<String> = sp
            .map(|s| s.skills.iter().map(|x| x.to_string()).collect())
            .unwrap_or_default();
        let mut duplicates: Vec<String> = Vec::new();
        for s in &c.skills {
            if bg_skills.contains(s) {
                let text = format!("`{s}` (background)");
                if !duplicates.contains(&text) {
                    duplicates.push(text);
                }
            } else if sp_skills.contains(s) {
                let text = format!("`{s}` (species)");
                if !duplicates.contains(&text) {
                    duplicates.push(text);
                }
            }
        }
        let granted = c.granted_skills();
        let chosen: Vec<&String> = c.skills.iter().filter(|s| !granted.contains(s)).collect();
        let mut seen = std::collections::BTreeSet::new();
        for s in &c.skills {
            if !seen.insert(s) {
                e.push(format!("skill `{s}` listed twice"));
            }
        }
        if let Some(cls) = cls {
            let extra = sp.map(|s| s.free_skills).unwrap_or(0);
            let allowed = cls.skill_count + extra;
            if chosen.len() > allowed {
                e.push(format!(
                    "{} chosen skills, {} valid, allowed {} ({} class + {} species){}",
                    c.skills.len(),
                    chosen.len(),
                    allowed,
                    cls.skill_count,
                    extra,
                    if duplicates.is_empty() {
                        String::new()
                    } else {
                        format!("; already granted: {}", duplicates.join(", "))
                    }
                ));
            } else if chosen.len() < allowed {
                if duplicates.is_empty() {
                    w.push(format!(
                        "{} chosen skills, may pick {allowed}",
                        chosen.len()
                    ));
                } else {
                    w.push(format!(
                        "{} chosen skills, {} valid, may pick {} ({} class + {} species); already granted: {}",
                        c.skills.len(),
                        chosen.len(),
                        allowed,
                        cls.skill_count,
                        extra,
                        duplicates.join(", ")
                    ));
                }
            } else if !duplicates.is_empty() {
                w.push(format!(
                    "{} chosen skills, {} valid, allowed {}; already granted: {}",
                    c.skills.len(),
                    chosen.len(),
                    allowed,
                    duplicates.join(", ")
                ));
            }
            if !cls.skills.is_empty() {
                let off: Vec<&&String> = chosen
                    .iter()
                    .filter(|s| !cls.skills.contains(&s.as_str()))
                    .collect();
                if off.len() > extra {
                    e.push(format!(
                        "skills not on the {} list: {}",
                        cls.id,
                        off.iter()
                            .map(|s| s.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
        }
    }

    // Equipment.
    if let Some(a) = c.armor.as_deref().filter(|a| *a != "none") {
        if !data::ARMOR.iter().any(|(id, _, _)| *id == a) {
            e.push(format!(
                "unknown armor `{a}` (use none or: {})",
                data::ARMOR
                    .iter()
                    .map(|x| x.0)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }

    // Level: 1..20 and inside the adventure's suggested start range.
    if c.level < 1 || c.level > 20 {
        e.push("level must be 1..20".into());
    } else if let Some(slug) = c.adventure_slug() {
        match crate::classdata::adventure(&slug) {
            Some(a) => {
                if c.level < a.start_level_min || c.level > a.start_level_max {
                    e.push(format!(
                        "level {} is outside the suggested start range {}-{} for {}",
                        c.level,
                        a.start_level_min,
                        a.start_level_max,
                        c.adventure.as_deref().unwrap_or(&slug)
                    ));
                }
            }
            None => {
                if let Some(adv) = c.adventure.as_deref() {
                    w.push(format!(
                        "adventure `{adv}` has no start-level data; confirm the level with the book"
                    ));
                }
            }
        }
    }

    // Subclass: required once the class level reaches its subclass level.
    if c.subclass.is_none() && c.subclass_needed() {
        let sl = c.subclass_level().unwrap_or(3);
        e.push(format!(
            "level {} {} needs a subclass (gained at level {}): `talkdnd chargen set subclass <id>`",
            c.level,
            c.class.as_deref().unwrap_or(""),
            sl
        ));
    }

    // Armor and shield proficiency (SRD classes; a subclass can add more).
    if data::class(c.class.as_deref().unwrap_or("")).is_some() {
        let prof = c.armor_proficiency();
        if let Some(a) = c.armor.as_deref().filter(|a| *a != "none") {
            if let Some(cat) = data::armor_category(a) {
                if !prof.iter().any(|p| p == cat || p == "all") {
                    e.push(format!(
                        "{} is not proficient with {} armor (`{a}`)",
                        c.class.as_deref().unwrap_or(""),
                        cat
                    ));
                }
            }
        }
        if c.shield && !prof.iter().any(|p| p == "shield" || p == "all") {
            e.push(format!(
                "{} is not proficient with shields",
                c.class.as_deref().unwrap_or("")
            ));
        }
    }

    // Fighting Style.
    if let Some(cl) = c.class.as_deref() {
        match (crate::options::style_for_class(&rs, cl), c.fighting_style.as_deref()) {
            (Some((l, _)), None) if c.level >= l => e.push(format!(
                "{cl} {} needs a Fighting Style (gained at level {l}): `talkdnd chargen set fighting-style <id>`",
                c.level
            )),
            (Some((_, allowed)), Some(fs)) if !allowed.iter().any(|a| a == fs) => w.push(format!(
                "fighting style `{fs}` is not on the {rs} {cl} list ({}); allowed only if the player's book offers it",
                allowed.join(", ")
            )),
            (None, Some(fs)) => w.push(format!("{cl} has no Fighting Style feature; `{fs}` needs a feat or a DM ruling")),
            _ => {}
        }
    }
    if let Some(fs) = c.fighting_style.as_deref() {
        if crate::options::style(fs).is_none() {
            w.push(format!(
                "fighting style `{fs}` is not in the data; the DM rules its effect"
            ));
        }
    }
    // Placeholder items the player still has to name. A concrete weapon the
    // player named with `set equipment` fills one placeholder only when the
    // match is unique: two candidate weapons (or two unnamed placeholders of
    // the same kind) cannot be told apart, so the prompt stays.
    for it in unresolved_placeholders(c) {
        w.push(format!(
            "starting equipment `{it}`: the player names the item (`chargen set equipment …`)"
        ));
    }

    // Spell counts against class resources at the chosen level. Structured
    // lists (v1.6 T2) win when present; the old free text stays as the
    // legacy fallback with its cantrip heuristic.
    if c.spells_done {
        let g = crate::classdata::generate(c, &crate::classdata::Book::srd(&rs), None);
        let (cantrips, leveled, kind) = match &c.spell_lists {
            Some(lists) => {
                // Design §3.3: known mode counts the known list; prepared
                // and spellbook modes both count `prepared` against the
                // prepare limit — `book` is the spellbook contents and
                // usually larger than the limit.
                let (counted, kind) = match lists.mode.as_str() {
                    "known" => (lists.known.len(), "已知法术"),
                    _ => (lists.prepared.len(), "可准备法术"),
                };
                (lists.cantrips.len() as i32, counted as i32, kind)
            }
            None => {
                let kind = match g.spells {
                    Some((k, _)) => k,
                    None => "可准备法术",
                };
                (
                    c.spells.iter().filter(|s| data::is_cantrip(s)).count() as i32,
                    c.spells.len() as i32
                        - c.spells.iter().filter(|s| data::is_cantrip(s)).count() as i32,
                    kind,
                )
            }
        };
        if let Some(exp) = g.cantrips {
            if cantrips > exp {
                e.push(format!("too many cantrips: {cantrips} (allowed {exp})"));
            } else if cantrips < exp {
                w.push(format!("cantrips: {cantrips} of {exp}"));
            }
        }
        if let Some((_, exp)) = g.spells {
            if leveled > exp {
                e.push(format!("too many {kind}: {leveled} (allowed {exp})"));
            } else if leveled < exp && (kind != "可准备法术" || sheet_ready) {
                // Before the sheet exists `char <id> prepare` is unavailable;
                // "可准备法术: 0 of 4" there looks like unfinished creation.
                w.push(format!("{kind}: {leveled} of {exp}"));
            }
        }
        // Structured lists (v1.6 T3): ids outside the SRD sources are a
        // warning here (local data or a DM grant); the list commands fail
        // closed against the full universe (Book::load with local data).
        if let Some(lists) = &c.spell_lists {
            let srd = crate::classdata::Book::srd(&rs);
            if let Some(cd) = c.class.as_deref().and_then(|cls| srd.class(cls)) {
                let universe = crate::classdata::spell_universe(
                    &srd,
                    cd,
                    c.subclass.as_deref(),
                    c.level.max(1),
                    None,
                );
                for id in lists
                    .cantrips
                    .iter()
                    .chain(lists.known.iter())
                    .chain(lists.prepared.iter())
                    .chain(lists.book.iter())
                    .chain(lists.always_prepared.iter())
                    .chain(lists.arcanum.iter())
                {
                    if !universe.contains_key(id) {
                        w.push(format!(
                            "spell `{id}` is not in the SRD sources for `{}` (local data or a DM grant: the DM confirms it)",
                            c.class.clone().unwrap_or_default()
                        ));
                    }
                }
            }
        }
    }
    Report {
        errors: e,
        warnings: w,
    }
}
