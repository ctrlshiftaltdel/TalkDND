//! Random SRD companions: species, class, background, rolled abilities.

use crate::chargen::{self, Creation};
use crate::classdata::{Book, ClassDef};
use crate::data;
use crate::options;
use anyhow::Result;
use combat_sim::dice::DiceRng;

pub struct Npc {
    pub creation: Creation,
    pub roll_texts: Vec<String>,
    /// Resolved starting items (class + background), for the draft line.
    pub equipment: Vec<String>,
}

/// Pick the class's starting equipment the same way a player choice does.
/// Item-bearing options win: companions need the gear, and a gold-only 2024
/// option (`C`) would leave the sheet without a weapon.
fn class_starting_equipment(
    ruleset: &str,
    class: &str,
    rng: &mut dyn DiceRng,
) -> Result<(String, options::Resolved)> {
    let Some(ce) = options::data()
        .class_equipment
        .get(ruleset)
        .and_then(|m| m.get(class))
    else {
        return Ok(("gold".into(), options::Resolved::default()));
    };
    if !ce.options.is_empty() {
        let key = ce
            .options
            .iter()
            .find(|(_, p)| !p.items.is_empty())
            .map(|(k, _)| k.clone())
            .or_else(|| ce.options.keys().next().cloned())
            .unwrap_or_else(|| "A".into());
        let r = options::class_equipment(ruleset, class, &key, rng)?;
        return Ok((key, r));
    }
    if !ce.groups.is_empty() {
        let choice = vec!["a"; ce.groups.len()].join(",");
        let r = options::class_equipment(ruleset, class, &choice, rng)?;
        return Ok((choice, r));
    }
    let r = options::class_equipment(ruleset, class, "gold", rng)?;
    Ok(("gold".into(), r))
}

/// Replace `{simple weapon}`-style placeholders with concrete items.
fn resolve_items(
    items: Vec<String>,
    cls: Option<&ClassDef>,
    book: &Book,
    rng: &mut dyn DiceRng,
) -> Vec<String> {
    items
        .into_iter()
        .map(|it| {
            if options::is_placeholder(&it) {
                chargen::resolve_placeholder(&it, cls, book, rng).unwrap_or(it)
            } else {
                it
            }
        })
        .collect()
}

fn pick<'a, T>(rng: &mut dyn DiceRng, v: &'a [T]) -> &'a T {
    let n = v.len() as u32;
    &v[(rng.roll_die(n) - 1) as usize]
}

/// Picks k distinct items.
fn pick_n(rng: &mut dyn DiceRng, v: &[&str], k: usize, taken: &[String]) -> Vec<String> {
    let mut pool: Vec<&str> = v
        .iter()
        .copied()
        .filter(|s| !taken.iter().any(|t| t == s))
        .collect();
    let mut out = Vec::new();
    while out.len() < k && !pool.is_empty() {
        let i = (rng.roll_die(pool.len() as u32) - 1) as usize;
        out.push(pool.remove(i).to_string());
    }
    out
}

pub fn random(ruleset: &str, level: i32, book: &Book, rng: &mut dyn DiceRng) -> Result<Npc> {
    let sp = pick(rng, data::species_list(ruleset));
    let cls = pick(rng, data::CLASSES);
    let bg = pick(rng, data::background_list(ruleset));
    let (mut pool, roll_texts) = chargen::roll_pool(rng)?;
    pool.sort_by(|a, b| b.cmp(a));
    let mut c = Creation {
        ruleset: Some(ruleset.into()),
        species: Some(sp.id.into()),
        class: Some(cls.id.into()),
        background: Some(bg.id.into()),
        method: Some("roll".into()),
        pool: pool.clone(),
        level,
        asi_done: true,
        spells_done: true,
        ..Default::default()
    };
    for (a, v) in cls.priority.iter().zip(&pool) {
        c.scores.insert(a.to_string(), *v);
    }
    if ruleset == "2024" {
        // +2 to the background ability the class values most, +1 to the next.
        let mut order: Vec<&str> = bg.abilities.to_vec();
        order.sort_by_key(|a| cls.priority.iter().position(|p| p == a));
        c.asi.insert(order[0].into(), 2);
        c.asi.insert(order[1].into(), 1);
    } else if sp.free_asi > 0 {
        let mut n = 0;
        for a in cls.priority {
            if n < sp.free_asi && !sp.free_asi_exclude.contains(&a) {
                c.asi.insert(a.into(), 1);
                n += 1;
            }
        }
    }
    let mut taken = c.granted_skills();
    let all: Vec<&str> = data::SKILLS.iter().map(|s| s.0).collect();
    let list: Vec<&str> = if cls.skills.is_empty() {
        all.clone()
    } else {
        cls.skills.to_vec()
    };
    let mut skills = pick_n(rng, &list, cls.skill_count, &taken);
    taken.extend(skills.iter().cloned());
    let extra_list: Vec<&str> = if sp.free_skill_list.is_empty() {
        all
    } else {
        sp.free_skill_list.to_vec()
    };
    skills.extend(pick_n(rng, &extra_list, sp.free_skills, &taken));
    c.skills = skills;
    c.armor = Some(default_armor(cls.id).into());
    c.shield = matches!(cls.id, "fighter" | "paladin" | "cleric");
    // Starting equipment from the same data a player character uses. The
    // draft keeps no purse entry (companions are not `chargen confirm`-ed), so
    // `class_gold` stays 0; only items are materialized.
    let (choice, class_pack) = class_starting_equipment(ruleset, cls.id, rng)?;
    c.class_equipment = Some(choice);
    c.class_items = resolve_items(class_pack.items, book.class(cls.id), book, rng);
    c.class_gold = 0;
    if let Some(bg) = c.background_def(Some(book)) {
        if bg.options.is_empty() {
            c.background_equipment = None;
        } else {
            let keys: Vec<String> = bg.options.keys().cloned().collect();
            let i = (rng.roll_die(keys.len() as u32) - 1) as usize;
            c.background_equipment = Some(keys[i].clone());
        }
    }
    let mut equipment = c.class_items.clone();
    equipment.extend(c.background_pack(Some(book)).items);
    equipment.extend(c.equipment.iter().cloned());
    Ok(Npc {
        creation: c,
        roll_texts,
        equipment,
    })
}

fn default_armor(class: &str) -> &'static str {
    match class {
        "fighter" | "paladin" => "chain-mail",
        "cleric" | "ranger" => "scale-mail",
        "barbarian" | "monk" | "sorcerer" | "wizard" => "none",
        "druid" => "leather",
        _ => "leather",
    }
}

pub fn summary(n: &Npc) -> String {
    let c = &n.creation;
    let s = c.final_scores();
    let bg_choice = c
        .background_equipment
        .as_deref()
        .map(|choice| format!(" (option {choice})"))
        .unwrap_or_default();
    format!(
        "{} {} {} (background {}{}) | {} | HP {} AC {} | skills: {} | equipment: {} | rolls: {}",
        c.species.as_deref().unwrap_or("-"),
        c.class.as_deref().unwrap_or("-"),
        c.level,
        c.background.as_deref().unwrap_or("-"),
        bg_choice,
        data::ABILITIES
            .iter()
            .map(|a| format!("{a} {}", s[*a]))
            .collect::<Vec<_>>()
            .join(" "),
        c.hp().unwrap_or(0),
        c.ac(),
        c.skills.join(", "),
        if n.equipment.is_empty() {
            "—".to_string()
        } else {
            n.equipment.join(", ")
        },
        n.roll_texts.join(" ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use combat_sim::dice::seeded_rng;

    #[test]
    fn random_companions_have_resolved_weapon_equipment() {
        for rs in ["2014", "2024"] {
            let book = Book::srd(rs);
            let mut classes = std::collections::BTreeSet::new();
            for seed in 1..=200u64 {
                let mut rng = seeded_rng(seed);
                let n = random(rs, 1, &book, &mut rng).unwrap();
                classes.insert(n.creation.class.clone().unwrap_or_default());
                assert!(
                    !n.equipment.iter().any(|i| i.contains('{')),
                    "{rs} seed {seed}: placeholder left in {:?}",
                    n.equipment
                );
                let g = crate::classdata::generate(&n.creation, &book, None);
                assert!(
                    g.attacks.iter().any(|a| a.id != "unarmed"),
                    "{rs} seed {seed} class {:?}: no weapon attack; attacks {:?}; equipment {:?}",
                    n.creation.class,
                    g.attacks.iter().map(|a| &a.id).collect::<Vec<_>>(),
                    n.equipment
                );
                // Same seed, same companion.
                let n2 = random(rs, 1, &book, &mut seeded_rng(seed)).unwrap();
                assert_eq!(n.creation, n2.creation, "{rs} seed {seed}");
                assert_eq!(n.equipment, n2.equipment, "{rs} seed {seed}");
            }
            assert!(!classes.is_empty(), "{rs}: no companion classes sampled");
        }
    }

    #[test]
    fn placeholder_resolution_respects_class_proficiency() {
        let book = Book::srd("2014");
        let wizard = book.class("wizard").unwrap();
        let mut rng = seeded_rng(7);
        let name =
            chargen::resolve_placeholder("{simple weapon}", Some(wizard), &book, &mut rng).unwrap();
        let w = book.weapons.iter().find(|w| w.name == name).unwrap();
        assert_eq!(w.category, "simple");
        assert!(crate::classdata::proficient(Some(wizard), w));
        assert!(!name.contains('{'));
        assert_eq!(
            chargen::resolve_placeholder("{musical instrument}", None, &book, &mut rng),
            Some("lute".to_string())
        );
    }
}
