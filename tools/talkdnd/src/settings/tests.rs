use super::*;
use crate::migrate::{self, HardnessTier, Level, OptionalRules, Settings};
use crate::migrate::{Automation, CHAIN_SCHEMA};
use std::collections::BTreeMap;

fn root(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("talkdnd-settings-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(p.join("Saves/2030-01-01-01/Sessions")).unwrap();
    std::fs::write(
        p.join("Saves/2030-01-01-01/Sessions/2030-01-01-session-00.md"),
        "# log\n",
    )
    .unwrap();
    crate::migrate::init(&p.join("Saves/2030-01-01-01")).unwrap();
    p
}

#[test]
fn default_is_on_and_changes_are_logged() {
    let r = root("toggle");
    let save = r.join("Saves/2030-01-01-01");
    assert!(dice_display(&save));
    assert_eq!(migrate::load(&save).unwrap().unwrap().schema, CHAIN_SCHEMA);
    assert!(lines(&save).unwrap()[0].contains("开"));
    let out = set_dice(&r, &save, false, Some("table vote")).unwrap();
    assert!(out[0].contains("关") && out[0].contains("table vote"));
    assert!(!dice_display(&save));
    let log = std::fs::read_to_string(save.join("Sessions/2030-01-01-session-00.md")).unwrap();
    assert!(log.contains("骰子显示：关"), "{log}");
    set_dice(&r, &save, true, None).unwrap();
    assert!(dice_display(&save));
    assert!(parse_dice(Some("on")).unwrap() == Some(true));
    assert!(parse_dice(Some("off")).unwrap() == Some(false));
    assert!(parse_dice(None).unwrap().is_none());
    assert!(parse_dice(Some("maybe")).is_err());
    let _ = std::fs::remove_dir_all(&r);
}

#[test]
fn precedence_and_player_owned_levels() {
    let mut automation = Automation::default();
    automation
        .scenes
        .insert("s1".into(), BTreeMap::from([("npc".into(), Level::Manual)]));
    automation
        .encounters
        .insert("e1".into(), BTreeMap::from([("npc".into(), Level::Auto)]));
    let settings = Settings {
        automation,
        ..Default::default()
    };
    let resolved = resolve(&settings, Some("s1"), Some("e1"), Some("s1"));
    let npc = resolved.iter().find(|r| r.name == "npc").unwrap();
    assert_eq!(npc.level, Level::Auto);
    assert_eq!(npc.source, Source::Encounter("e1".into()));
    let combat = resolved.iter().find(|r| r.name == "combat").unwrap();
    assert_eq!(combat.source, Source::SaveDefault);

    let mut bad = Automation::default();
    bad.default.insert("player_choice".into(), Level::Auto);
    assert!(bad.check().is_err());
    let mut bad = Automation::default();
    bad.default.insert("bogus".into(), Level::Auto);
    assert!(bad.check().is_err());
    let mut bad = Automation::default();
    bad.scenes.insert(
        "bad id".into(),
        BTreeMap::from([("npc".into(), Level::Auto)]),
    );
    assert!(bad.check().is_err());
}

#[test]
fn hardness_defaults_overrides_and_logging() {
    let r = root("hardness");
    let save = r.join("Saves/2030-01-01-01");
    assert!(hardness_digest(&save).unwrap().contains("tactical"));
    assert!(lines(&save).unwrap().iter().any(|l| l.contains("规则硬度")));

    let out = set_hardness(&r, &save, "narrative", None, None, "story-first night").unwrap();
    assert!(out[0].contains("tactical → narrative"));
    assert!(hardness_digest(&save).unwrap().contains("narrative"));
    let log = std::fs::read_to_string(save.join("Sessions/2030-01-01-session-00.md")).unwrap();
    assert!(
        log.contains("规则硬度（存档默认）：tactical → narrative"),
        "{log}"
    );

    // Setting same value is a no-op.
    let noop = set_hardness(&r, &save, "narrative", None, None, "repeat").unwrap();
    assert!(noop[0].contains("未改动"));

    // Reset back to tactical.
    let reset = reset_hardness(&r, &save, None, None, "boss fight").unwrap();
    assert!(reset[0].contains("narrative → tactical"));
    assert!(hardness_digest(&save).unwrap().contains("tactical"));

    // Precedence check: encounter > scene > save default.
    let mut settings = Settings::default();
    settings.hardness.default = HardnessTier::Tactical;
    settings
        .hardness
        .scenes
        .insert("s1".into(), HardnessTier::Narrative);
    settings
        .hardness
        .encounters
        .insert("e1".into(), HardnessTier::Tactical);
    let r_scene = resolve_hardness(&settings, Some("s1"), None, None);
    assert_eq!(r_scene.tier, HardnessTier::Narrative);
    assert_eq!(r_scene.source, Source::Scene("s1".into()));
    let r_enc = resolve_hardness(&settings, Some("s1"), Some("e1"), Some("s1"));
    assert_eq!(r_enc.tier, HardnessTier::Tactical);
    assert_eq!(r_enc.source, Source::Encounter("e1".into()));

    // Invalid tier fails closed.
    assert!(set_hardness(&r, &save, "cinematic", None, None, "bad").is_err());
    let _ = std::fs::remove_dir_all(&r);
}

#[test]
fn tone_guardrails_and_boundaries_roundtrip() {
    let r = root("tone");
    let save = r.join("Saves/2030-01-01-01");
    assert!(tone_digest(&save).unwrap().contains("magic=standard"));
    assert!(lines(&save).unwrap().iter().any(|l| l.contains("战役基调")));

    let out = set_tone(&r, &save, "magic", "low", "低魔边境").unwrap();
    assert!(out[0].contains("standard（标准魔力） → low（低魔）"));
    let out = set_tone(&r, &save, "style", "sandbox", "自由探索").unwrap();
    assert!(out[0].contains("heroic（英雄奇幻） → sandbox（局势沙盒）"));

    let added = add_tone_boundary(&r, &save, "无现代热兵器与核物理", "开局护栏").unwrap();
    assert!(added[0].contains("护栏新增"));
    assert!(tone_digest(&save).unwrap().contains("护栏 1 条"));

    // Duplicate boundary is a no-op.
    let dup = add_tone_boundary(&r, &save, "无现代热兵器与核物理", "重复").unwrap();
    assert!(dup[0].contains("未改动"));

    let removed = remove_tone_boundary(&r, &save, "无现代热兵器与核物理", "调整").unwrap();
    assert!(removed[0].contains("护栏移除"));
    assert!(!tone_digest(&save).unwrap().contains("护栏 1 条"));

    // Invalid field/value fails closed.
    assert!(set_tone(&r, &save, "magic", "ultra", "bad").is_err());
    assert!(set_tone(&r, &save, "unknown", "low", "bad").is_err());
    let _ = std::fs::remove_dir_all(&r);
}

#[test]
fn optional_rules_defaults_toggles_and_backward_compat() {
    let r = root("optional-rules");
    let save = r.join("Saves/2030-01-01-01");

    // Default: all off, omitted from start digest.
    assert_eq!(get(&save).optional_rules, OptionalRules::default());
    assert!(!get(&save).optional_rules.flanking);
    assert!(!get(&save).optional_rules.massive_damage);
    assert!(!get(&save).optional_rules.morale);
    assert!(!get(&save).optional_rules.spell_points);
    assert!(optional_rules_digest_if_custom(&save).unwrap().is_none());
    assert!(lines(&save).unwrap().iter().any(|l| l.contains("可选规则")));

    // Toggle flanking and morale on.
    let (rules, out) = set_optional_rules(
        &r,
        &save,
        &OptionalRulesArgs {
            flanking: Some("on".into()),
            morale: Some("on".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(rules.flanking);
    assert!(!rules.massive_damage);
    assert!(rules.morale);
    assert!(!rules.spell_points);
    assert!(out[0].contains("flanking") && out[0].contains("morale"));
    let digest = optional_rules_digest_if_custom(&save).unwrap().unwrap();
    assert!(digest.contains("flanking") && digest.contains("morale"));
    let log = std::fs::read_to_string(save.join("Sessions/2030-01-01-session-00.md")).unwrap();
    assert!(log.contains("DMG 可选规则更新"), "{log}");

    // Toggle massive_damage and spell_points on, flanking off.
    let (rules, _) = set_optional_rules(
        &r,
        &save,
        &OptionalRulesArgs {
            flanking: Some("off".into()),
            massive_damage: Some("on".into()),
            spell_points: Some("on".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!rules.flanking);
    assert!(rules.massive_damage);
    assert!(rules.morale);
    assert!(rules.spell_points);

    // Invalid toggle fails closed without mutating disk.
    assert!(set_optional_rules(
        &r,
        &save,
        &OptionalRulesArgs {
            flanking: Some("maybe".into()),
            ..Default::default()
        },
    )
    .is_err());
    assert!(!get(&save).optional_rules.flanking);

    // Toggle all back off -> digest returns None.
    set_optional_rules(
        &r,
        &save,
        &OptionalRulesArgs {
            massive_damage: Some("off".into()),
            morale: Some("off".into()),
            spell_points: Some("off".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(get(&save).optional_rules, OptionalRules::default());
    assert!(optional_rules_digest_if_custom(&save).unwrap().is_none());

    // Backward-compatible deserialization of legacy settings YAML without optional_rules.
    let legacy: Settings = serde_norway::from_str("dice_display: true\n").unwrap();
    assert_eq!(legacy.optional_rules, OptionalRules::default());

    // Verify combat/options.yaml sidecar syncs hardness & optional rules cleanly.
    set_hardness(&r, &save, "narrative", None, None, "sidecar test").unwrap();
    set_optional_rules(
        &r,
        &save,
        &OptionalRulesArgs {
            flanking: Some("on".into()),
            morale: Some("on".into()),
            spell_points: Some("on".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let sidecar = combat_sim::state::CombatOptionsSidecar::load(
        &save
            .join("combat")
            .join(combat_sim::state::COMBAT_OPTIONS_FILE),
    )
    .unwrap()
    .expect("combat/options.yaml should be written");
    assert_eq!(sidecar.hardness.as_deref(), Some("narrative"));
    assert!(sidecar.optional_rules.flanking);
    assert!(!sidecar.optional_rules.massive_damage);
    assert!(sidecar.optional_rules.morale);
    assert!(sidecar.optional_rules.spell_points);

    let _ = std::fs::remove_dir_all(&r);
}
