//! Character sheet generation: weapon attacks, class features, resources, and spell slots.

use super::{
    at, import_hint, params_yaml, resolve_combat_feature, Book, ClassDef, CombatFeature, Count,
    Feature, Weapon,
};
use crate::chargen::Creation;
use crate::data;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct AttackOut {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub ability: String,
    pub to_hit: i32,
    pub dice: String,
    pub dtype: String,
    pub reach: Option<i32>,
    pub range: Option<[i32; 2]>,
    pub properties: Vec<String>,
    pub mastery: Option<String>,
    pub note: String,
    pub proficient: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResOut {
    pub id: String,
    pub name: String,
    pub max: i32,
    pub recharge: String,
    pub short_regain: Option<i32>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Generated {
    pub attacks: Vec<AttackOut>,
    pub features: Vec<Feature>,
    pub resources: Vec<ResOut>,
    /// Slots by spell level 1..=9 (pact slots go into `pact`).
    pub slots: Vec<i32>,
    /// (count, slot level)
    pub pact: Option<(i32, i32)>,
    pub cantrips: Option<i32>,
    pub spells: Option<(&'static str, i32)>,
    pub mastery: Option<i32>,
    /// Combat-library ability refs: (ref, params yaml, is_action)
    pub refs: Vec<(String, Option<String>, bool)>,
    pub warnings: Vec<String>,
}

const FULL: [[i32; 9]; 20] = [
    [2, 0, 0, 0, 0, 0, 0, 0, 0],
    [3, 0, 0, 0, 0, 0, 0, 0, 0],
    [4, 2, 0, 0, 0, 0, 0, 0, 0],
    [4, 3, 0, 0, 0, 0, 0, 0, 0],
    [4, 3, 2, 0, 0, 0, 0, 0, 0],
    [4, 3, 3, 0, 0, 0, 0, 0, 0],
    [4, 3, 3, 1, 0, 0, 0, 0, 0],
    [4, 3, 3, 2, 0, 0, 0, 0, 0],
    [4, 3, 3, 3, 1, 0, 0, 0, 0],
    [4, 3, 3, 3, 2, 0, 0, 0, 0],
    [4, 3, 3, 3, 2, 1, 0, 0, 0],
    [4, 3, 3, 3, 2, 1, 0, 0, 0],
    [4, 3, 3, 3, 2, 1, 1, 0, 0],
    [4, 3, 3, 3, 2, 1, 1, 0, 0],
    [4, 3, 3, 3, 2, 1, 1, 1, 0],
    [4, 3, 3, 3, 2, 1, 1, 1, 0],
    [4, 3, 3, 3, 2, 1, 1, 1, 1],
    [4, 3, 3, 3, 3, 1, 1, 1, 1],
    [4, 3, 3, 3, 3, 2, 1, 1, 1],
    [4, 3, 3, 3, 3, 2, 2, 1, 1],
];

/// Spell slots for a caster type at a class level.
pub fn slots(caster: &str, rs: &str, lvl: i32) -> Vec<i32> {
    let eff = match caster {
        "full" => lvl,
        "half" if rs == "2014" && lvl < 2 => 0,
        "half" => (lvl + 1) / 2,
        "third" if lvl < 3 => 0,
        "third" => (lvl + 2) / 3,
        _ => 0,
    };
    if eff <= 0 {
        return Vec::new();
    }
    slots_for_ecl(eff)
}

/// Standard Spellcasting slot row for an Effective Caster Level (1..=20).
pub fn slots_for_ecl(ecl: i32) -> Vec<i32> {
    if ecl <= 0 {
        return Vec::new();
    }
    let row = FULL[(ecl.min(20) - 1) as usize];
    let n = row.iter().rposition(|x| *x > 0).map(|i| i + 1).unwrap_or(0);
    row[..n].to_vec()
}

/// Combined Effective Caster Level (ECL) and standard Spellcasting slots for a
/// multiclass character, strictly isolated by edition:
/// - Single standard-casting class (even if multiclassed with non-casters or
///   Warlock Pact Magic): uses that class's own slot table (`slots()`).
/// - Two or more standard-casting classes:
///   - `full`: +level
///   - `half`: +floor(level/2) in 2014 (SRD 5.1) vs +ceil(level/2) in 2024 (SRD 5.2.1)
///   - `third`: +floor(level/3)
///   - `pact` / `none`: excluded (Pact Magic is tracked separately)
pub fn multiclass_slots(classes: &[(String, i32)], book: &Book, rs: &str) -> (i32, Vec<i32>) {
    let casters: Vec<(&str, i32)> = classes
        .iter()
        .filter_map(|(cid, lvl)| {
            if *lvl <= 0 {
                return None;
            }
            let caster = book.class(cid).and_then(|cd| cd.caster.as_deref())?;
            match caster {
                "full" | "half" | "third" => Some((caster, *lvl)),
                _ => None,
            }
        })
        .collect();
    if casters.is_empty() {
        return (0, Vec::new());
    }
    if casters.len() == 1 {
        let (caster, lvl) = casters[0];
        let s = slots(caster, rs, lvl);
        let ecl = match caster {
            "full" => lvl,
            "half" if rs == "2014" && lvl < 2 => 0,
            "half" => (lvl + 1) / 2,
            "third" if lvl < 3 => 0,
            "third" => (lvl + 2) / 3,
            _ => 0,
        };
        return (ecl, s);
    }
    let mut ecl = 0i32;
    for (caster, lvl) in casters {
        ecl += match caster {
            "full" => lvl,
            "half" if rs == "2024" => (lvl + 1) / 2,
            "half" => lvl / 2,
            "third" => lvl / 3,
            _ => 0,
        };
    }
    let ecl = ecl.clamp(0, 20);
    (ecl, slots_for_ecl(ecl))
}

pub fn pact(lvl: i32) -> (i32, i32) {
    let count = match lvl {
        ..=1 => 1,
        2..=10 => 2,
        11..=16 => 3,
        _ => 4,
    };
    let level = ((lvl + 1) / 2).min(5);
    (count, level)
}

fn formula(f: &str, lvl: i32, prof: i32, mods: &BTreeMap<String, i32>) -> i32 {
    let f = f.replace(' ', "");
    let m = |a: &str| mods.get(a).copied().unwrap_or(0);
    match f.as_str() {
        "level" => lvl,
        "half" | "level/2" => lvl / 2,
        "5*level" => 5 * lvl,
        "prof" => prof,
        _ => {
            if let Some(a) = f.strip_prefix("1+") {
                (1 + m(a)).max(1)
            } else if let Some((a, b)) = f.split_once('+') {
                let other = match b {
                    "level" => lvl,
                    "half" => lvl / 2,
                    _ => b.parse().unwrap_or(0),
                };
                (m(a) + other).max(1)
            } else {
                m(&f).max(1)
            }
        }
    }
}

const ZH: &[(&str, &str)] = &[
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

/// Weapon ids found in free-text equipment lines (English slugs or common Chinese names).
pub fn weapons_in(equipment: &[String], book: &Book) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in equipment {
        let s = format!("-{}-", crate::chargen::slug(e));
        let mut ids: Vec<&Weapon> = book.weapons.iter().collect();
        ids.sort_by_key(|w| std::cmp::Reverse(w.id.len()));
        let mut found = None;
        for w in ids {
            if s.contains(&format!("-{}-", w.id)) || s.contains(&format!("-{}s-", w.id)) {
                found = Some(w.id.clone());
                break;
            }
        }
        if found.is_none() {
            found = ZH
                .iter()
                .find(|(zh, _)| e.contains(zh))
                .map(|(_, id)| id.to_string());
        }
        if let Some(id) = found {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

pub fn proficient(class: Option<&ClassDef>, w: &Weapon) -> bool {
    let Some(c) = class else { return false };
    c.weapons.iter().any(|p| match p.as_str() {
        "simple" => w.category == "simple",
        "martial" => w.category == "martial",
        "martial-light" => w.category == "martial" && w.has("light"),
        "martial-finesse-or-light" => {
            w.category == "martial" && (w.has("finesse") || w.has("light"))
        }
        id => id == w.id,
    })
}

fn monk_weapon(rs: &str, w: &Weapon) -> bool {
    if w.ranged {
        return false;
    }
    if rs == "2014" {
        w.id == "shortsword" || (w.category == "simple" && !w.has("heavy") && !w.has("two-handed"))
    } else {
        w.category == "simple" || (w.category == "martial" && w.has("light"))
    }
}

pub fn dmg(dice: &str, m: i32) -> String {
    if dice.contains('d') {
        match m.cmp(&0) {
            std::cmp::Ordering::Greater => format!("{dice}+{m}"),
            std::cmp::Ordering::Less => format!("{dice}{m}"),
            _ => dice.to_string(),
        }
    } else {
        (dice.parse::<i32>().unwrap_or(1) + m).max(1).to_string()
    }
}

/// Everything the sheet needs beyond scores, skills and AC.
pub fn generate(c: &Creation, book: &Book, root: Option<&Path>) -> Generated {
    let rs = c.rs();
    let lvl = c.level.clamp(1, 20);
    let prof = data::prof_bonus(lvl);
    let mods = c.mods();
    let m = |a: &str| mods.get(a).copied().unwrap_or(0);
    let mut g = Generated::default();
    let cid = c.class.clone().unwrap_or_default();
    let cls = book.class(&cid);
    if cls.is_none() && !cid.is_empty() {
        g.warnings.push(format!(
            "class `{cid}` has no progression data ({rs}): attacks use no weapon proficiency, features/resources are missing; {}",
            import_hint(root, rs)
        ));
    }
    let sub = c.subclass.as_deref().map(crate::chargen::slug);
    if let (Some(cl), Some(s)) = (cls, sub.as_deref()) {
        if !cl.subclasses.contains_key(s) {
            g.warnings.push(format!(
                "subclass `{s}` of `{cid}` has no feature data ({rs}); {}",
                import_hint(root, rs)
            ));
        }
    }
    let ma = cls
        .and_then(|x| x.martial_arts.as_ref())
        .map(|t| at(t, lvl));
    let mastery = cls
        .and_then(|x| x.mastery.as_ref())
        .filter(|_| rs == "2024")
        .map(|t| at(t, lvl))
        .filter(|n| *n > 0);
    g.mastery = mastery;

    // Attacks.
    let owned = weapons_in(&c.all_items(Some(book)), book);
    let chosen: Vec<String> = if !c.masteries.is_empty() {
        c.masteries
            .iter()
            .map(|s| crate::chargen::slug(s))
            .collect()
    } else if mastery.is_some_and(|n| owned.len() as i32 <= n) {
        owned.clone()
    } else {
        Vec::new()
    };
    if let Some(n) = mastery {
        if c.masteries.is_empty() && owned.len() as i32 > n {
            g.warnings.push(format!(
                "weapon mastery: choose {n} weapon(s) with `talkdnd chargen set masteries <a>,<b>`; masteries are left off until then"
            ));
        }
    }
    for id in &owned {
        let Some(w) = book.weapons.iter().find(|w| &w.id == id) else {
            continue;
        };
        let w = w.for_ruleset(rs);
        let is_prof = proficient(cls, &w);
        let ability = if w.ranged {
            "dex"
        } else if w.has("finesse") || (ma.is_some() && monk_weapon(rs, &w)) {
            if m("dex") > m("str") {
                "dex"
            } else {
                "str"
            }
        } else {
            "str"
        };
        let am = m(ability);
        let mut dice = w.dice.clone();
        if let Some(d) = ma {
            if monk_weapon(rs, &w) {
                let die: i32 = w
                    .dice
                    .split_once('d')
                    .and_then(|(n, s)| (n == "1").then(|| s.parse().ok()).flatten())
                    .unwrap_or(0);
                if d > die {
                    dice = format!("1d{d}");
                }
            }
        }
        let kind = if w.ranged {
            "ranged"
        } else if w.has("thrown") {
            "melee_or_ranged"
        } else {
            "melee"
        };
        let mut note = String::new();
        if let Some(v) = &w.v {
            note += &format!("双手 {}", dmg(v, am));
        }
        if !is_prof {
            if !note.is_empty() {
                note += "；";
            }
            note += "不熟练（不加熟练加值）";
        }
        g.attacks.push(AttackOut {
            id: w.id.clone(),
            name: w.name.clone(),
            kind,
            ability: ability.into(),
            to_hit: am + if is_prof { prof } else { 0 },
            dice: dmg(&dice, am),
            dtype: w.dtype.clone(),
            reach: (!w.ranged).then_some(if w.has("reach") { 10 } else { 5 }),
            range: w.range,
            properties: w.properties.clone(),
            mastery: w.mastery.clone().filter(|_| chosen.contains(&w.id)),
            note,
            proficient: is_prof,
        });
    }
    // Unarmed strike.
    let (ua_ab, ua_dice) = match ma {
        Some(d) => {
            let a = if m("dex") > m("str") { "dex" } else { "str" };
            (a, dmg(&format!("1d{d}"), m(a)))
        }
        None => ("str", dmg("1", m("str"))),
    };
    g.attacks.push(AttackOut {
        id: "unarmed".into(),
        name: "Unarmed Strike".into(),
        kind: "melee",
        ability: ua_ab.into(),
        to_hit: m(ua_ab) + prof,
        dice: ua_dice,
        dtype: "bludgeoning".into(),
        reach: Some(5),
        range: None,
        properties: Vec::new(),
        mastery: None,
        note: String::new(),
        proficient: true,
    });

    let Some(cl) = cls else { return g };

    // Features.
    let mut feats: Vec<Feature> = cl.features.iter().filter(|f| f.0 <= lvl).cloned().collect();
    let asi = cl.asi.clone().unwrap_or_else(|| vec![4, 8, 12, 16, 19]);
    for l in asi.into_iter().filter(|l| *l <= lvl) {
        let (n, s) = if rs == "2024" {
            (
                "Ability Score Improvement",
                "属性值提升专长或其他符合条件的专长",
            )
        } else {
            (
                "Ability Score Improvement",
                "两项属性各 +1 或一项 +2（或选专长）",
            )
        };
        feats.push((l, n.into(), s.into()));
    }
    if let Some(s) = sub.as_deref().and_then(|s| cl.subclasses.get(s)) {
        feats.extend(s.features.iter().filter(|f| f.0 <= lvl).cloned());
    } else {
        let sl = cl.subclass_level.unwrap_or(3);
        if lvl >= sl && sub.is_none() {
            g.warnings.push(format!(
                "level {lvl} {cid} needs a subclass (gained at level {sl}): `talkdnd chargen set subclass <id>`; SRD: {}",
                cl.subclasses.keys().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    feats.sort_by_key(|f| f.0);
    // Class/subclass combat refs (data-driven; replaces the former hard-coded
    // rogue/fighter/Life pushes). A bad data row is reported, not silently
    // dropped; shipped data is covered by the classdata data-integrity test.
    let mut grants: Vec<&CombatFeature> = cl
        .combat_features
        .iter()
        .filter(|grant| grant.level <= lvl)
        .collect();
    if let Some(s) = sub.as_deref().and_then(|s| cl.subclasses.get(s)) {
        grants.extend(s.combat_features.iter().filter(|grant| grant.level <= lvl));
    }
    for grant in grants {
        let (is_action, params) = match resolve_combat_feature(grant, lvl) {
            Ok(resolved) => resolved,
            Err(error) => {
                g.warnings
                    .push(format!("combat_features data error: {error}"));
                continue;
            }
        };
        if let Some(dice) = params.get("dice") {
            // Level-scaled prose on the matching feature row (Sneak Attack).
            for f in feats
                .iter_mut()
                .filter(|f| crate::chargen::slug(&f.1) == grant.reference)
            {
                f.2 = format!("{}（当前 {dice}）", f.2);
            }
        }
        g.refs
            .push((grant.reference.clone(), params_yaml(&params), is_action));
    }
    g.features = feats;

    // Resources.
    let hd = cl
        .hit_die
        .or_else(|| data::class(&cid).map(|x| x.hit_die))
        .unwrap_or(8);
    g.resources.push(ResOut {
        id: "hit-dice".into(),
        name: format!("Hit Dice (d{hd})"),
        max: lvl,
        recharge: "long".into(),
        short_regain: None,
        notes: Some(format!(
            "短休花费 d{hd} + 体质恢复 HP；长休恢复一半（至少 1）"
        )),
    });
    for r in &cl.resources {
        if r.from.is_some_and(|f| lvl < f) {
            continue;
        }
        let max = match (&r.by_level, &r.formula) {
            (Some(t), _) => at(t, lvl),
            (None, Some(f)) => formula(f, lvl, prof, &mods),
            _ => 0,
        };
        if max <= 0 {
            continue;
        }
        let recharge = if r.short_from.is_some_and(|f| lvl >= f) {
            "short".to_string()
        } else {
            r.recharge.clone()
        };
        g.resources.push(ResOut {
            id: r.id.clone(),
            name: r.name.clone(),
            max,
            recharge,
            short_regain: r.short_regain,
            notes: r.notes.clone(),
        });
    }
    match cl.caster.as_deref() {
        Some("pact") => g.pact = Some(pact(lvl)),
        Some(t) => g.slots = slots(t, rs, lvl),
        None => {}
    }
    // Mystic Arcanum (warlock): one long-rest resource per unlocked ring,
    // 6..=9 at levels 11/13/15/17 (same in both editions). Independent of
    // spell slots; `spells sync` overrides the ref cost with `arcanum-N`.
    if cl.arcanum {
        for (ring, unlock) in [(6, 11), (7, 13), (8, 15), (9, 17)] {
            if lvl < unlock {
                continue;
            }
            g.resources.push(ResOut {
                id: format!("arcanum-{ring}"),
                name: format!("Mystic Arcanum ({ring} 环)"),
                max: 1,
                recharge: "long".into(),
                short_regain: None,
                notes: Some(format!(
                    "每长休施放一次 {ring} 环法术；不占法术位（{unlock} 级解锁）"
                )),
            });
        }
    }
    g.cantrips = cl.cantrips.as_ref().map(|t| at(t, lvl)).filter(|n| *n > 0);
    let sa = data::class(&cid)
        .and_then(|x| x.spell_ability)
        .map(str::to_string)
        .or_else(|| cl.spell_ability.clone())
        .unwrap_or_else(|| "int".into());
    g.spells = if let Some(k) = &cl.known {
        Some(("已知法术", at(k, lvl))).filter(|x| x.1 > 0)
    } else {
        match &cl.prepared {
            Count::Table(t) => Some(("可准备法术", at(t, lvl))),
            Count::Formula(f) => {
                let n = match f.split_once('+').map(|x| x.1) {
                    Some("half") => (m(&sa) + lvl / 2).max(1),
                    _ => (m(&sa) + lvl).max(1),
                };
                (!g.slots.is_empty()).then_some(("可准备法术", n))
            }
            Count::None => None,
        }
    };
    g
}
