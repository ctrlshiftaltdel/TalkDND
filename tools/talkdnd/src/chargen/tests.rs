use super::validate::{exact_weapon_name, WEAPON_ZH_ALIASES};
use super::*;

fn base(rs: &str) -> Creation {
    let mut c = Creation {
        ruleset: Some(rs.into()),
        species: Some(if rs == "2014" { "hill-dwarf" } else { "dwarf" }.into()),
        class: Some("cleric".into()),
        subclass: Some("life".into()),
        background: Some("acolyte".into()),
        method: Some("array".into()),
        pool: data::STANDARD_ARRAY.to_vec(),
        level: 1,
        level_done: true,
        asi_done: true,
        ..Default::default()
    };
    for (a, v) in ["wis", "con", "str", "cha", "dex", "int"]
        .iter()
        .zip(data::STANDARD_ARRAY)
    {
        c.scores.insert(a.to_string(), v);
    }
    c
}

#[test]
fn ids_are_path_safe() {
    assert_eq!(slug("../../evil"), "evil");
    assert_eq!(slug("Aria"), "aria");
    assert!(valid_id("evil"));
    assert!(valid_id("a-1"));
    assert!(!valid_id("../evil"));
    assert!(!valid_id("Aria"));
    assert!(!valid_id("a/b"));
    assert!(!valid_id(""));
}

#[test]
fn steps_follow_order() {
    let c = Creation::default();
    assert_eq!(c.next_step().unwrap().0, "ruleset");
    let c = base("2014");
    assert_eq!(c.next_step().unwrap().0, "adventure");
}

#[test]
fn dwarf_2014_gets_fixed_asi_and_hp() {
    let c = base("2014");
    let s = c.final_scores();
    assert_eq!(s["con"], 16);
    assert_eq!(s["wis"], 16);
    // d8 + con 3 + hill dwarf 1
    assert_eq!(c.hp(), Some(12));
    assert!(validate(&c).errors.is_empty());
}

#[test]
fn assigned_scores_must_match_pool() {
    let mut c = base("2014");
    c.scores.insert("str".into(), 18);
    assert!(validate(&c).errors.iter().any(|e| e.contains("not the")));
}

#[test]
fn point_buy_limits() {
    let mut c = base("2024");
    c.method = Some("pointbuy".into());
    c.asi = [("wis".to_string(), 2), ("int".to_string(), 1)].into();
    for (a, v) in [
        ("str", 15),
        ("dex", 15),
        ("con", 15),
        ("int", 8),
        ("wis", 8),
        ("cha", 8),
    ] {
        c.scores.insert(a.into(), v);
    }
    assert!(validate(&c).errors.is_empty());
    c.scores.insert("int".into(), 10);
    assert!(validate(&c).errors.iter().any(|e| e.contains("> 27")));
    c.scores.insert("int".into(), 16);
    assert!(validate(&c).errors.iter().any(|e| e.contains("8..15")));
}

#[test]
fn background_asi_2024() {
    let mut c = base("2024");
    c.asi = [("wis".to_string(), 2), ("cha".to_string(), 1)].into();
    assert!(validate(&c).errors.is_empty());
    c.asi = [("str".to_string(), 2), ("cha".to_string(), 1)].into();
    assert!(validate(&c)
        .errors
        .iter()
        .any(|e| e.contains("cannot raise str")));
    c.asi = [("wis".to_string(), 3)].into();
    assert!(!validate(&c).errors.is_empty());
    c.asi = [
        ("int".to_string(), 1),
        ("wis".to_string(), 1),
        ("cha".to_string(), 1),
    ]
    .into();
    assert!(validate(&c).errors.is_empty());
}

#[test]
fn half_elf_free_picks() {
    let mut c = base("2014");
    c.species = Some("half-elf".into());
    c.asi = [("cha".to_string(), 1), ("con".to_string(), 1)].into();
    assert!(validate(&c).errors.iter().any(|e| e.contains("cannot put")));
    c.asi = [("wis".to_string(), 1), ("con".to_string(), 1)].into();
    assert!(validate(&c).errors.is_empty());
}

#[test]
fn skills_counted_against_class() {
    let mut c = base("2014");
    c.skills = vec![
        "insight".into(),
        "religion".into(),
        "medicine".into(),
        "history".into(),
    ];
    assert!(validate(&c).errors.is_empty());
    c.skills.push("persuasion".into());
    assert!(validate(&c).errors.iter().any(|e| e.contains("allowed")));
    c.skills = vec!["medicine".into(), "stealth".into()];
    assert!(validate(&c)
        .errors
        .iter()
        .any(|e| e.contains("not on the cleric list")));
}

#[test]
fn duplicate_granted_skill_is_warning() {
    let mut c = base("2014");
    // Acolyte grants insight + religion.
    c.skills = vec!["insight".into(), "medicine".into()];
    let r = validate(&c);
    assert!(r.errors.is_empty());
    assert!(r
        .warnings
        .iter()
        .any(|w| w.contains("`insight` (background)")
            && w.contains("2 chosen skills, 1 valid, may pick 2")));
    assert!(!r
        .warnings
        .iter()
        .any(|w| w.contains("may pick") && !w.contains("already granted")));
    // High elf grants perception.
    c.species = Some("high-elf".into());
    c.skills = vec!["perception".into(), "medicine".into()];
    let r = validate(&c);
    assert!(r.errors.is_empty());
    assert!(r
        .warnings
        .iter()
        .any(|w| w.contains("`perception` (species)")
            && w.contains("2 chosen skills, 1 valid, may pick 2")));
}

#[test]
fn non_srd_is_warning() {
    let mut c = base("2014");
    c.species = Some("aasimar".into());
    let r = validate(&c);
    assert!(r.errors.is_empty());
    assert!(r.warnings.iter().any(|w| w.contains("not in SRD")));
}

#[test]
fn armor_class() {
    let mut c = base("2014");
    c.armor = Some("chain-mail".into());
    c.shield = true;
    assert_eq!(c.ac(), 18);
    c.armor = Some("scale-mail".into());
    c.scores.insert("dex".into(), 18);
    c.pool = vec![15, 18, 13, 12, 10, 8];
    assert_eq!(c.ac(), 14 + 2 + 2);
    c.class = Some("monk".into());
    c.armor = None;
    c.shield = false;
    assert_eq!(c.ac(), 10 + 4 + 3);
}

#[test]
fn sheet_numbers_match() {
    let mut c = base("2014");
    c.name = Some("Bruni".into());
    c.skills = vec!["medicine".into(), "history".into()];
    let (id, md) = sheet(&c, "p").unwrap();
    assert_eq!(id, "bruni");
    assert!(md.contains("hp: 12\n"));
    assert!(md.contains("| con | 16 | +3 |"));
    assert!(md.contains("spellcasting: {ability: wis, attack: 5, dc: 13}"));
}

#[test]
fn pool_is_six_4d6dl1() {
    let mut rng = combat_sim::dice::seeded_rng(7);
    let (v, t) = roll_pool(&mut rng).unwrap();
    assert_eq!(v.len(), 6);
    assert!(v.iter().all(|x| (3..=18).contains(x)));
    assert!(t.iter().all(|x| x.starts_with("4d6dl1(")));
}

#[test]
fn level_step_uses_adventure_range() {
    let mut c = base("2014");
    c.adventure = Some("Keys from the Golden Vault".into());
    assert!(c.level_prompt().contains("1-11"), "{}", c.level_prompt());
    c.level = 12;
    assert!(validate(&c).errors.iter().any(|e| e.contains("outside")));
    c.level = 1;
    assert!(validate(&c).errors.is_empty());
}

#[test]
fn unknown_adventure_is_warning() {
    let mut c = base("2014");
    c.adventure = Some("Homebrew Adventure".into());
    c.level = 7;
    let r = validate(&c);
    assert!(r.errors.is_empty());
    assert!(r.warnings.iter().any(|w| w.contains("no start-level data")));
}

#[test]
fn level_out_of_bounds() {
    let mut c = base("2014");
    c.level = 21;
    assert!(validate(&c).errors.iter().any(|e| e.contains("1..20")));
    c.level = 0;
    assert!(validate(&c).errors.iter().any(|e| e.contains("1..20")));
}

#[test]
fn subclass_step_and_requirement() {
    let mut c = base("2014");
    c.adventure = Some("Storm King's Thunder".into());
    c.subclass = None;
    c.level_done = false;
    assert_eq!(c.next_step().unwrap().0, "level");
    c.level_done = true;
    assert_eq!(c.next_step().unwrap().0, "subclass");
    assert!(validate(&c)
        .errors
        .iter()
        .any(|e| e.contains("needs a subclass")));
    c.subclass = Some("life".into());
    assert!(validate(&c).errors.is_empty());
    // Other classes only need a subclass at level 3.
    let mut f = base("2024");
    f.class = Some("fighter".into());
    f.subclass = None;
    f.level = 1;
    assert!(!f.subclass_needed());
    f.level = 3;
    assert!(f.subclass_needed());
    assert!(validate(&f)
        .errors
        .iter()
        .any(|e| e.contains("needs a subclass")));
}

#[test]
fn armor_proficiency_from_subclass() {
    // 2014 Life domain grants heavy armor.
    let mut c = base("2014");
    c.armor = Some("chain-mail".into());
    assert!(validate(&c).errors.is_empty(), "{:?}", validate(&c).errors);
    // Rogue has no heavy armor.
    let mut r = base("2014");
    r.class = Some("rogue".into());
    r.subclass = None;
    r.armor = Some("chain-mail".into());
    assert!(validate(&r)
        .errors
        .iter()
        .any(|e| e.contains("not proficient with heavy")));
    // Wizard has no shield.
    let mut m = base("2014");
    m.class = Some("wizard".into());
    m.subclass = None;
    m.shield = true;
    assert!(validate(&m)
        .errors
        .iter()
        .any(|e| e.contains("not proficient with shields")));
}

#[test]
fn spell_counts_against_class() {
    // 2014 cleric: 3 cantrips, prepared = wis mod (+3) + level (1) = 4.
    let mut c = base("2014");
    c.spells = vec![
        "sacred-flame".into(),
        "guidance".into(),
        "resistance".into(),
        "cure-wounds".into(),
        "shield-of-faith".into(),
        "spiritual-weapon".into(),
        "bless".into(),
    ];
    c.spells_done = true;
    assert!(validate(&c).errors.is_empty(), "{:?}", validate(&c).errors);
    c.spells.push("mending".into());
    assert!(validate(&c)
        .errors
        .iter()
        .any(|e| e.contains("too many cantrips")));
    c.spells = vec![
        "sacred-flame".into(),
        "guidance".into(),
        "resistance".into(),
        "cure-wounds".into(),
    ];
    // Creation stage: no prepared-count warning because `char prepare`
    // is not available until the sheet exists.
    let r = validate(&c);
    assert!(!r.warnings.iter().any(|w| w.contains("可准备法术")));
    // After the sheet exists the shortfall is a real next step.
    let r = validate_with(&c, true);
    assert!(r.warnings.iter().any(|w| w.contains("可准备法术")));
    c.spells = vec![
        "sacred-flame".into(),
        "guidance".into(),
        "resistance".into(),
        "cure-wounds".into(),
        "bless".into(),
        "sanctuary".into(),
        "shield-of-faith".into(),
        "spiritual-weapon".into(),
    ];
    assert!(validate(&c)
        .errors
        .iter()
        .any(|e| e.contains("too many 可准备法术")));
}

#[test]
fn species_traits_in_sheet() {
    let mut c = base("2014"); // hill dwarf
    c.name = Some("Bruni".into());
    let (id, md) = sheet(&c, "p").unwrap();
    assert_eq!(id, "bruni");
    assert!(md.contains("## 种族特性"));
    assert!(md.contains("黑暗视觉 60 尺"));
    assert!(md.contains("**伤害抗性**：poison"));
    assert!(md.contains("senses: \"Darkvision 60 尺\""));
    assert!(md.contains("resistances: [poison]"));
}

fn fighter(rs: &str, choice: &str) -> Creation {
    let mut c = base(rs);
    c.class = Some("fighter".into());
    c.subclass = None;
    c.level = 1;
    c.level_done = true;
    c.fighting_style = Some("archery".into());
    let mut rng = combat_sim::dice::seeded_rng(1);
    let r = crate::options::class_equipment(rs, "fighter", choice, &mut rng).unwrap();
    c.class_equipment = Some(choice.into());
    c.class_items = r.items;
    c
}

fn placeholder_warnings(c: &Creation) -> Vec<String> {
    validate(c)
        .warnings
        .into_iter()
        .filter(|w| w.contains("starting equipment"))
        .collect()
}

#[test]
fn unique_named_weapon_fills_class_placeholder() {
    let mut c = fighter("2014", "a,a,a,b");
    assert!(c.class_items.contains(&"{martial weapon}".to_string()));
    c.equipment = vec!["longsword".into()];
    assert!(placeholder_warnings(&c).is_empty());
    // The class grant and the player's own item both stay recorded.
    assert!(c.class_items.contains(&"{martial weapon}".to_string()));
    assert!(c.all_items(None).contains(&"longsword".to_string()));
}

#[test]
fn unnamed_placeholder_still_warns() {
    let c = fighter("2014", "a,a,a,b");
    assert_eq!(placeholder_warnings(&c).len(), 1);
}

#[test]
fn wrong_category_does_not_fill_placeholder() {
    let mut c = fighter("2014", "a,a,a,b");
    // A club is a simple melee weapon, not the martial weapon asked for.
    c.equipment = vec!["club".into()];
    assert_eq!(placeholder_warnings(&c).len(), 1);
}

#[test]
fn two_candidates_for_one_placeholder_stay_ambiguous() {
    let mut c = fighter("2014", "a,a,a,b");
    c.equipment = vec!["longsword".into(), "battleaxe".into()];
    assert_eq!(placeholder_warnings(&c).len(), 1);
}

#[test]
fn same_kind_placeholders_are_deducted_by_count() {
    let mut c = fighter("2014", "a,b,a,b");
    assert_eq!(placeholder_warnings(&c).len(), 2);
    c.equipment = vec!["longsword".into()];
    assert_eq!(placeholder_warnings(&c).len(), 1);
    // The sheet's count fills both slots, and the text stays as written.
    c.equipment = vec!["2 longswords".into()];
    assert!(placeholder_warnings(&c).is_empty());
    assert!(c.all_items(None).contains(&"2 longswords".to_string()));
    c.equipment = vec!["0 longswords".into()];
    assert_eq!(placeholder_warnings(&c).len(), 2);
    c.equipment = vec!["longsword".into(), "battleaxe".into()];
    assert!(placeholder_warnings(&c).is_empty());
    // More weapons than slots: the extra could be either, so both stay.
    c.equipment = vec!["longsword".into(), "battleaxe".into(), "flail".into()];
    assert_eq!(placeholder_warnings(&c).len(), 2);
}

#[test]
fn huge_counts_do_not_overflow_the_slot_sum() {
    let mut c = fighter("2014", "a,b,a,b");
    c.equipment = vec!["2147483647 longswords".into(), "2 longswords".into()];
    // validate() must not panic on the i32-to-i64 sum and must keep the
    // excess prompts.
    assert_eq!(placeholder_warnings(&c).len(), 2);
    assert!(c
        .all_items(None)
        .contains(&"2147483647 longswords".to_string()));
    assert!(c.all_items(None).contains(&"2 longswords".to_string()));
    // One slot behaves the same way: excess, so the prompt stays.
    let mut one = fighter("2014", "a,a,a,b");
    one.equipment = c.equipment.clone();
    assert_eq!(placeholder_warnings(&one).len(), 1);
}

#[test]
fn complete_names_and_counts_only() {
    let mut c = fighter("2014", "a,a,a,b");
    // An item whose name merely contains a weapon word names no weapon.
    for entry in ["longsword scabbard", "longsword-sheath", "battleaxe holder"] {
        c.equipment = vec![entry.into()];
        assert_eq!(placeholder_warnings(&c).len(), 1, "{entry}");
    }
    c.equipment = vec!["longsword".into()];
    assert!(placeholder_warnings(&c).is_empty());
    // One slot with two named weapons is excess: keep the prompt.
    c.equipment = vec!["2 longswords".into()];
    assert_eq!(placeholder_warnings(&c).len(), 1);
    // A zero count names nothing.
    c.equipment = vec!["0 longswords".into()];
    assert_eq!(placeholder_warnings(&c).len(), 1);
}

#[test]
fn druid_handaxe_fits_two_kinds_and_keeps_both_prompts() {
    let mut c = base("2014");
    c.class = Some("druid".into());
    c.subclass = None;
    c.level = 1;
    c.level_done = true;
    c.fighting_style = None;
    let mut rng = combat_sim::dice::seeded_rng(1);
    let r = crate::options::class_equipment("2014", "druid", "b,b", &mut rng).unwrap();
    c.class_items = r.items;
    assert!(c.class_items.contains(&"{simple weapon}".to_string()));
    assert!(c.class_items.contains(&"{simple melee weapon}".to_string()));
    c.equipment = vec!["handaxe".into()];
    let mut forward = placeholder_warnings(&c);
    assert_eq!(forward.len(), 2);
    // The same single weapon satisfies either kind; reversing the
    // placeholder order must not pick one for the player.
    c.class_items.reverse();
    let mut reversed = placeholder_warnings(&c);
    forward.sort();
    reversed.sort();
    assert_eq!(forward, reversed);
    // A Chinese alias and a name that only contains one behave the same.
    c.equipment = vec!["手斧".into()];
    assert_eq!(placeholder_warnings(&c).len(), 2);
    c.equipment = vec!["手斧鞘".into()];
    assert_eq!(placeholder_warnings(&c).len(), 2);
}

#[test]
fn chinese_aliases_resolve_to_the_same_weapon() {
    let book = crate::classdata::Book::srd("2014");
    for (zh, id) in WEAPON_ZH_ALIASES {
        let ids = crate::classdata::weapons_in(&[zh.to_string()], &book);
        assert_eq!(ids, vec![id.to_string()], "{zh}");
        let w = exact_weapon_name(zh, &book).expect(zh);
        assert_eq!(w.id, *id, "{zh}");
    }
}

#[test]
fn simple_placeholder_rejects_a_martial_weapon() {
    let mut c = base("2014");
    c.class = Some("barbarian".into());
    c.subclass = None;
    c.level = 1;
    c.level_done = true;
    c.fighting_style = None;
    let mut rng = combat_sim::dice::seeded_rng(1);
    let r = crate::options::class_equipment("2014", "barbarian", "a,b", &mut rng).unwrap();
    c.class_items = r.items;
    assert!(c.class_items.contains(&"{simple weapon}".to_string()));
    c.equipment = vec!["longsword".into()];
    assert_eq!(placeholder_warnings(&c).len(), 1);
    c.equipment = vec!["handaxe".into()];
    assert!(placeholder_warnings(&c).is_empty());
}

#[test]
fn normal_2024_fighter_has_no_placeholder_warning() {
    let c = fighter("2024", "a");
    assert!(!c
        .class_items
        .iter()
        .any(|it| crate::options::is_placeholder(it)));
    assert!(placeholder_warnings(&c).is_empty());
}
