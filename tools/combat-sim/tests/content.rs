//! Loading, inheritance, resolution and validation tests for the v2 content
//! layer. All fixtures use generic names.

use std::path::{Path, PathBuf};

use combat_sim::content::schema::{AbilityName, Effect, ExprValue, Predicate, SaveEndsAt};
use combat_sim::content::{check, ContentRegistry, ContentSources, ItemKind};

fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/content")
        .join(relative)
}

fn campaign_sources() -> ContentSources {
    ContentSources {
        campaign: Some(fixture("manifest.yaml")),
        ..ContentSources::default()
    }
}

fn load_campaign() -> ContentRegistry {
    campaign_sources()
        .load()
        .expect("fixture campaign should load")
}

fn library_sources(path: &str) -> ContentSources {
    ContentSources {
        libraries: vec![fixture(path)],
        ..ContentSources::default()
    }
}

fn messages(registry: &ContentRegistry) -> String {
    check(registry)
        .issues
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn loads_all_sources_with_counts_and_origins() {
    let registry = load_campaign();

    assert_eq!(registry.conditions.len(), 4);
    assert_eq!(registry.masteries.len(), 1);
    assert_eq!(registry.abilities.len(), 3);
    assert_eq!(registry.creatures.len(), 6);
    assert_eq!(registry.ai_templates.len(), 2);
    assert_eq!(registry.scenes.len(), 2);
    assert_eq!(registry.encounters.len(), 2);

    assert_eq!(registry.manifest_name.as_deref(), Some("Fixture Campaign"));
    assert_eq!(
        registry.manifest_path.as_ref(),
        Some(&fixture("manifest.yaml"))
    );
    assert_eq!(registry.state_dir.as_ref(), Some(&fixture("state")));

    assert_eq!(
        registry.creatures.source("dummy-a").unwrap().path,
        fixture("library/core.yaml")
    );
    assert_eq!(
        registry.abilities.source("zap").unwrap().path,
        fixture("library/core.yaml")
    );
    assert_eq!(
        registry.conditions.source("exposed").unwrap().path,
        fixture("library/more.json")
    );
    assert_eq!(
        registry.conditions.source("steady").unwrap().path,
        fixture("chars/container.md")
    );

    let hero = registry.creatures.source("hero-a").unwrap();
    assert_eq!(hero.path, fixture("chars/party.md"));
    assert!(
        hero.line.is_some_and(|line| line > 0),
        "markdown source should carry the opening fence line"
    );
}

#[test]
fn override_replaces_later_sources_by_id() {
    let registry = load_campaign();
    let twin = registry.creatures.get("twin-a").expect("twin-a is loaded");
    assert_eq!(twin.name.as_deref(), Some("Twin A Revised"));
    assert_eq!(twin.ac, Some(13));
    assert_eq!(
        registry.creatures.source("twin-a").unwrap().path,
        fixture("library/override.yaml")
    );

    let rules = &registry.rules;
    let actions = rules.basic_actions.as_ref().unwrap();
    assert_eq!(actions.get("dodge").map(String::as_str), Some("dazed"));
    assert_eq!(
        actions.get("hide").map(String::as_str),
        Some("dazed"),
        "later rules maps merge entry by entry"
    );
    let cover = rules.cover.as_ref().unwrap();
    assert_eq!(cover.half, Some(3), "later cover value wins");
    assert_eq!(
        cover.three_quarters,
        Some(5),
        "earlier cover value survives"
    );
    assert_eq!(
        rules.dying_conditions.as_deref(),
        Some(["dazed".to_string()].as_slice())
    );
    assert_eq!(rules.concentration_condition.as_deref(), Some("staggered"));
    assert_eq!(
        registry.rules_source.as_ref().map(|source| &source.path),
        Some(&fixture("library/override.yaml"))
    );
}

#[test]
fn base_inheritance_merges_maps_and_replaces_fields() {
    let registry = load_campaign();
    let scout = registry.resolve_creature("scout-b").unwrap();
    assert_eq!(scout.id, "scout-b");
    assert_eq!(scout.name.as_deref(), Some("Scout B"));
    assert_eq!(scout.ac, Some(12));
    assert_eq!(scout.hp, Some(10));
    assert_eq!(scout.attacks.as_ref().map(Vec::len), Some(1));
    assert_eq!(
        scout.attacks.as_ref().unwrap()[0].id,
        "club",
        "attacks are inherited from the base"
    );
    let abilities = scout.abilities.as_ref().unwrap();
    assert_eq!(abilities.get("str"), Some(&14), "base map entry survives");
    assert_eq!(abilities.get("dex"), Some(&16), "child map entry wins");
    assert!(
        scout.resources.as_ref().unwrap().contains_key("focus"),
        "base resources survive"
    );
    assert_eq!(
        scout.ai.as_ref().map(|ai| ai.template.as_str()),
        Some("skirmish-a")
    );
    assert!(scout
        .tags
        .as_ref()
        .unwrap()
        .contains(&"scout-b".to_string()));
}

#[test]
fn resolves_ability_refs_with_params_and_overrides() {
    let registry = load_campaign();
    let dummy = registry.creatures.get("dummy-a").unwrap();
    let actions = dummy.actions.as_ref().unwrap();
    let resolved = registry.resolve_ability(&actions[0]).unwrap();
    assert_eq!(resolved.ability.id, "zap");
    assert_eq!(
        resolved
            .ability
            .cost
            .as_ref()
            .map(|cost| cost.resource.as_str()),
        Some("focus"),
        "entry cost overrides the referenced ability"
    );
    assert_eq!(
        resolved.params.get("dice"),
        Some(&ExprValue::Text("1d8".to_string()))
    );

    let entry: combat_sim::content::schema::AbilityEntry =
        serde_norway::from_str("{ref: zap, name: Zappy, cost: {resource: focus, amount: 1}}")
            .expect("YAML ability ref should parse");
    let resolved = registry.resolve_ability(&entry).unwrap();
    assert_eq!(resolved.ability.name.as_deref(), Some("Zappy"));
    assert_eq!(
        resolved.ability.cost.as_ref().map(|cost| cost.amount),
        Some(1)
    );
}

#[test]
fn markdown_blocks_load_and_other_fences_are_ignored() {
    let registry = load_campaign();
    let hero_a = registry.creatures.get("hero-a").unwrap();
    assert_eq!(hero_a.ac, Some(15));
    assert_eq!(
        hero_a.conditions.as_deref(),
        Some(["dazed".to_string()].as_slice()),
        "a single creature with an initial `conditions` list is not a container"
    );

    let hero_b = registry.creatures.get("hero-b").unwrap();
    assert_eq!(hero_b.ac, Some(13));
    assert!(
        registry.creatures.get("ignored-creature").is_none(),
        "non-combat fences must be ignored"
    );
}

#[test]
fn manifest_paths_are_relative_and_env_falls_back() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let registry = load_campaign();
    assert_eq!(registry.scenes.get("hall-a").unwrap().id, "hall-a");
    assert_eq!(registry.state_dir.as_ref(), Some(&fixture("state")));

    std::env::set_var("COMBAT_SIM_CAMPAIGN", fixture("manifest.yaml"));
    let loaded = ContentSources::default()
        .load()
        .expect("COMBAT_SIM_CAMPAIGN should be used when --campaign is absent");
    std::env::remove_var("COMBAT_SIM_CAMPAIGN");

    assert_eq!(loaded.manifest_name.as_deref(), Some("Fixture Campaign"));
    assert_eq!(loaded.creatures.len(), 6);
}

#[test]
fn check_accepts_the_fixture_campaign_and_reports_todos() {
    let registry = load_campaign();
    let report = check(&registry);
    assert_eq!(
        report.error_count(),
        0,
        "unexpected errors:\n{}",
        messages(&registry)
    );
    let text = messages(&registry);
    assert!(text.contains("TODO: replace with final numbers"), "{text}");
}

#[test]
fn check_reports_every_reference_category() {
    let registry = library_sources("bad/refs").load().unwrap();
    let text = messages(&registry);
    for expected in [
        "unknown mastery `missing-mastery`",
        "unknown ability `missing-ability`",
        "`use` references unknown ability/attack `missing-use`",
        "unknown ai-template `missing-template`",
        "unknown condition `missing-effect-condition`",
        "unknown condition `missing-implies`",
        "unknown condition `missing-predicate`",
        "unknown condition `missing-initial-condition`",
        "unknown condition `missing-immunity-condition`",
        "unknown condition `missing-ai-condition`",
        "unknown condition `missing-creature-avoid`",
        "unknown condition `missing-rule-condition`",
        "unknown condition `missing-basic-condition`",
        "unknown condition `missing-concentration-condition`",
        "unknown creature `missing-creature`",
        "unknown scene `missing-scene`",
        "unknown zone `missing-zone`",
        "unknown zone `missing-object-zone`",
        "unknown zone `missing-trigger-zone`",
        "unknown zone `missing-party-zone`",
        "unknown zone `missing-member-zone`",
        "unknown scene trigger `missing-trigger`",
        "multiattack references unknown attack/ability `missing-multiattack`",
        "costs unknown resource `missing-resource`",
        "id `Bad_Ref` is invalid",
    ] {
        assert!(text.contains(expected), "missing `{expected}` in:\n{text}");
    }
    assert!(
        text.contains("`activate` references `nobody`"),
        "activate should warn for unmatched instance names:\n{text}"
    );
}

#[test]
fn check_reports_base_errors() {
    let registry = library_sources("bad/base").load().unwrap();
    let text = messages(&registry);
    assert!(
        text.contains("unknown base `missing-base`"),
        "missing base not reported:\n{text}"
    );
    assert!(
        text.contains("base cycle"),
        "base cycle not reported:\n{text}"
    );
}

#[test]
fn unknown_fields_keep_their_detail() {
    let error = library_sources("bad/unknown-field.yaml")
        .load()
        .unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("unknown field `armor_class`"), "{text}");
    assert!(text.contains("unknown-field.yaml"), "{text}");
}

#[test]
fn effect_payload_errors_keep_inner_unknown_field_detail() {
    let error = library_sources("bad/effect-field.yaml").load().unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("unknown field `typ`"), "{text}");
    assert!(text.contains("`dice`"), "{text}");
}

#[test]
fn duration_requires_exactly_one_kind() {
    let error = library_sources("bad/duration.yaml").load().unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("exactly one"), "{text}");
}

#[test]
fn check_reports_expression_errors() {
    let registry = library_sources("bad/expression.yaml").load().unwrap();
    let text = messages(&registry);
    assert!(
        text.contains("unknown expression variable `nope`"),
        "{text}"
    );
    assert!(text.contains("unmatched `{`"), "{text}");
}

#[test]
fn apply_condition_save_ends_deserializes_and_validates() {
    let registry = library_sources("save-ends.yaml").load().unwrap();
    let ability = registry.abilities.get("linger").expect("linger is loaded");
    let [Effect::ApplyCondition(apply)] = ability.effects.as_slice() else {
        panic!("expected one apply_condition effect: {:?}", ability.effects);
    };
    let save_ends = apply
        .save_ends
        .as_ref()
        .expect("save_ends should deserialize");
    assert_eq!(save_ends.ability, AbilityName::Wis);
    assert_eq!(save_ends.dc, ExprValue::Text("10+{level}".to_string()));
    assert_eq!(save_ends.at, SaveEndsAt::EndOfTurn);

    let report = check(&registry);
    assert_eq!(
        report.error_count(),
        0,
        "unexpected errors:\n{}",
        messages(&registry)
    );
}

#[test]
fn check_reports_invalid_save_ends_dc() {
    let registry = library_sources("bad/save-ends.yaml").load().unwrap();
    let text = messages(&registry);
    assert!(
        text.contains("save_ends dc: unknown expression variable `nope`"),
        "{text}"
    );
}

#[test]
fn save_ends_rejects_unknown_fields() {
    let error = serde_norway::from_str::<Effect>(
        "apply_condition: {condition: wavering, save_ends: {ability: wis, dc: 10, at: end_of_turn, later: true}}",
    )
    .unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("unknown field `later`"), "{text}");
}

#[test]
fn markdown_errors_include_the_block_line() {
    let error = library_sources("bad/markdown.md").load().unwrap_err();
    let text = format!("{error:#}");
    assert!(text.contains("markdown.md:3"), "{text}");
    assert!(text.contains("unknown field `mystery`"), "{text}");
}

#[test]
fn plain_map_effects_and_predicates_deserialize() {
    let effects: Vec<Effect> = serde_norway::from_str(
        r#"
        - damage: {dice: "1d6", type: fire}
        - apply_condition: {condition: dazed, to: target}
        "#,
    )
    .expect("plain-map effects should deserialize");
    assert_eq!(effects.len(), 2);
    assert!(matches!(effects[0], Effect::Damage(_)));
    assert!(matches!(effects[1], Effect::ApplyCondition(_)));

    let predicate: Predicate =
        serde_norway::from_str("has_advantage:").expect("null predicate is true");
    assert_eq!(predicate, Predicate::HasAdvantage(Default::default()));

    let predicate: Predicate =
        serde_norway::from_str("{has_disadvantage: true}").expect("boolean predicate");
    assert_eq!(
        predicate,
        Predicate::HasDisadvantage(combat_sim::content::schema::Flag(true))
    );

    let predicate: Predicate = serde_norway::from_str("{not: {linked_is_target: true}}").unwrap();
    assert!(matches!(predicate, Predicate::Not(_)));

    let serialized = serde_json::to_value(&effects).unwrap();
    assert!(
        serialized[0].get("damage").is_some(),
        "serialization keeps the same map shape: {serialized}"
    );
}

#[test]
fn recharge_forms_parse_and_serialize() {
    use combat_sim::content::schema::{Recharge, ResourceDef};

    let resource: ResourceDef = serde_norway::from_str("max: 1\nrecharge: recharge 5-6").unwrap();
    assert_eq!(resource.recharge, Recharge::Range { min: 5, max: 6 });
    assert_eq!(resource.recharge.to_string(), "recharge 5-6");

    let exact: Recharge = serde_norway::from_str("recharge 5").unwrap();
    assert_eq!(exact, Recharge::Single(5));
    assert_eq!(serde_json::to_value(&exact).unwrap(), "recharge 5");

    let keyword: Recharge = serde_norway::from_str("short").unwrap();
    assert_eq!(keyword, Recharge::Short);
    assert_eq!(serde_json::to_value(&keyword).unwrap(), "short");
}

#[test]
fn items_are_available_by_kind() {
    let registry = load_campaign();
    let creatures = registry.entries(ItemKind::Creature);
    assert!(creatures.iter().any(|(id, _)| *id == "dummy-a"));
    assert!(
        registry.find_any("zap").is_some(),
        "find_any searches every kind"
    );
    assert!(registry.find_any("does-not-exist").is_none());
}

#[test]
fn directory_scan_skips_hidden_dirs_non_content_and_nested_layers() {
    // COMBAT_SIM_CAMPAIGN is set by another test; keep it out of this load.
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use combat_sim::content::ContentSources;
    let root = std::env::temp_dir().join(format!("cs-scan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let adv = root.join("Adventures/book");
    std::fs::create_dir_all(adv.join(".md/Book/fixes")).unwrap();
    std::fs::create_dir_all(adv.join("combat/extra/common")).unwrap();
    std::fs::create_dir_all(adv.join("combat/extra/2014")).unwrap();
    std::fs::write(adv.join(".md/Book/fixes/review.log.jsonl"), "{}\n").unwrap();
    std::fs::write(
        adv.join(".md/Book/Book.md"),
        "```combat yaml\nnot: [valid\n```\n",
    )
    .unwrap();
    std::fs::write(adv.join("combat/tool.py"), "print(1)\n").unwrap();
    std::fs::write(
        adv.join("combat/extra/2014/broken.yaml"),
        "encounters: [{id: x, scene: missing}]\n",
    )
    .unwrap();
    std::fs::write(
        adv.join("combat/creatures.yaml"),
        "creatures:\n  - {id: cog, name: Cog, ac: 10, hp: 5, abilities: {str: 10, dex: 10, con: 10, int: 10, wis: 10, cha: 10}}\n",
    )
    .unwrap();
    for src in [adv.clone(), adv.join("combat")] {
        let sources = ContentSources {
            adventures: vec![src],
            ..Default::default()
        };
        let reg = sources.load().expect("scan should skip non-content files");
        assert!(reg.creatures.ids().any(|i| i == "cog"));
        assert_eq!(reg.encounters.ids().count(), 0);
    }
    // A file named explicitly must still be content.
    let sources = ContentSources {
        adventures: vec![adv.join("combat/tool.py")],
        ..Default::default()
    };
    assert!(sources.load().is_err());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn edition_folders_follow_the_campaign_ruleset() {
    // COMBAT_SIM_CAMPAIGN is set by another test; keep it out of this load.
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use combat_sim::content::ContentSources;
    let root = std::env::temp_dir().join(format!("cs-edition-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let combat = root.join("Adventures/book/combat");
    let cr = |id: &str| {
        format!("creatures:\n  - {{id: {id}, name: {id}, ac: 10, hp: 5, abilities: {{str: 10, dex: 10, con: 10, int: 10, wis: 10, cha: 10}}}}\n")
    };
    for (dir, id) in [
        ("heists/2014", "old"),
        ("heists/2024", "new"),
        ("deep/x/2014", "deep-old"),
    ] {
        std::fs::create_dir_all(combat.join(dir)).unwrap();
        std::fs::write(combat.join(dir).join("c.yaml"), cr(id)).unwrap();
    }
    std::fs::write(combat.join("shared.yaml"), cr("shared")).unwrap();
    // A file (not folder) named 2014 is not an edition folder.
    std::fs::create_dir_all(combat.join("misc")).unwrap();
    std::fs::write(combat.join("misc/2024.yaml"), cr("file-2024")).unwrap();
    std::fs::create_dir_all(root.join("save")).unwrap();
    for (rs, want, not) in [
        ("2014", ["old", "deep-old"], "new"),
        ("2024", ["new", "shared"], "old"),
    ] {
        let manifest = root.join("save").join(format!("campaign-{rs}.yaml"));
        std::fs::write(
            &manifest,
            format!("name: t\nadventures: [../Adventures/book]\nruleset: \"{rs}\"\n"),
        )
        .unwrap();
        let reg = ContentSources {
            campaign: Some(manifest),
            ..Default::default()
        }
        .load()
        .unwrap();
        let ids: Vec<String> = reg.creatures.ids().map(|s| s.to_string()).collect();
        for w in want.iter().chain(["shared", "file-2024"].iter()) {
            assert!(ids.iter().any(|i| i == w), "{rs}: missing {w} in {ids:?}");
        }
        assert!(!ids.iter().any(|i| i == not), "{rs}: loaded {not}");
        if rs == "2024" {
            assert!(!ids.iter().any(|i| i == "deep-old"));
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// Serialises tests that set or depend on COMBAT_SIM_CAMPAIGN.
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

// ---------------------------------------------------------------------------
// Ability.spell metadata (TASK-0122 T1): serde layering and content checks
// ---------------------------------------------------------------------------

use combat_sim::content::schema::{Ability, CastingUnit, SpellSchool};

/// A consistent imported spell; tests mutate one field to trigger a check.
const SPELL_ABILITY_YAML: &str = "abilities:
  - id: test-bolt
    name: Test Bolt
    tags: [spell, evocation]
    activation: action
    cost: {resource: spell-slot-1, amount: 1}
    slot_level: 1
    spell:
      level: 1
      school: evocation
      casting_time: {amount: 1, unit: action}
      components: {verbal: true, somatic: true}
      ritual: false
      range_text: Touch
";

/// Loads a one-file spell library from a private temp dir.
struct SpellLibrary {
    dir: PathBuf,
    registry: ContentRegistry,
}

impl SpellLibrary {
    fn new(yaml: &str) -> Self {
        // Hold the env lock while loading: with `campaign` unset, a load would
        // otherwise race with tests that set COMBAT_SIM_CAMPAIGN and pick up
        // their manifest instead of this private library.
        let env_guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let count = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("cs-spell-{}-{count}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        std::fs::write(dir.join("spells.yaml"), yaml).expect("write spell library");
        let registry = ContentSources {
            libraries: vec![dir.clone()],
            ..ContentSources::default()
        }
        .load()
        .expect("load spell library");
        drop(env_guard);
        Self { dir, registry }
    }

    fn messages(&self) -> String {
        messages(&self.registry)
    }
}

impl Drop for SpellLibrary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn consistent_spell_metadata_checks_clean() {
    let library = SpellLibrary::new(SPELL_ABILITY_YAML);
    assert_eq!(library.messages(), "");
}

/// The same spell with its metadata in the read-only catalog block instead of
/// the settlement `spell` block.
const SPELL_CATALOG_YAML: &str = "abilities:
  - id: test-bolt
    name: Test Bolt
    tags: [spell, evocation]
    activation: action
    cost: {resource: spell-slot-1, amount: 1}
    slot_level: 1
    spell_catalog:
      level: 1
      school: evocation
      casting_time: {amount: 1, unit: action}
      components: {verbal: true, somatic: true}
      ritual: false
      range_text: Touch
";

#[test]
fn spell_catalog_checks_clean_and_suppresses_the_legacy_warning() {
    let library = SpellLibrary::new(SPELL_CATALOG_YAML);
    assert_eq!(library.messages(), "");
}

#[test]
fn spell_catalog_reuses_the_spell_validation_rules() {
    let yaml = SPELL_CATALOG_YAML.replace("      level: 1\n", "      level: 2\n");
    let library = SpellLibrary::new(&yaml);
    let text = library.messages();
    assert!(text.contains("ERROR"), "{text}");
    assert!(
        text.contains("spell_catalog level 2 does not match slot_level"),
        "{text}"
    );
}

#[test]
fn equal_spell_and_spell_catalog_blocks_check_clean() {
    let yaml = format!(
        "{SPELL_ABILITY_YAML}    spell_catalog:\n      level: 1\n      school: evocation\n      casting_time: {{amount: 1, unit: action}}\n      components: {{verbal: true, somatic: true}}\n      ritual: false\n      range_text: Touch\n"
    );
    let library = SpellLibrary::new(&yaml);
    assert_eq!(library.messages(), "");
}

#[test]
fn disagreeing_spell_and_spell_catalog_blocks_are_an_error() {
    let yaml = format!(
        "{SPELL_ABILITY_YAML}    spell_catalog:\n      level: 1\n      school: evocation\n      casting_time: {{amount: 1, unit: action}}\n      components: {{verbal: true, somatic: true}}\n      ritual: false\n      range_text: 30 feet\n"
    );
    let library = SpellLibrary::new(&yaml);
    let text = library.messages();
    assert!(text.contains("ERROR"), "{text}");
    assert!(
        text.contains("has both `spell` and `spell_catalog` metadata and they disagree"),
        "{text}"
    );
}

#[test]
fn spell_level_must_match_slot_level() {
    let yaml = SPELL_ABILITY_YAML.replace(
        "      level: 1\n      school: evocation",
        "      level: 2\n      school: evocation",
    );
    let library = SpellLibrary::new(&yaml);
    let text = library.messages();
    assert!(text.contains("ERROR"), "{text}");
    assert!(
        text.contains("spell level 2 does not match slot_level"),
        "{text}"
    );
}

#[test]
fn spell_cost_resource_must_match_slot_level() {
    let yaml = SPELL_ABILITY_YAML.replace(
        "cost: {resource: spell-slot-1, amount: 1}",
        "cost: {resource: spell-slot-2, amount: 1}",
    );
    let library = SpellLibrary::new(&yaml);
    let text = library.messages();
    assert!(
        text.contains("cost resource `spell-slot-2` does not match `spell-slot-1`"),
        "{text}"
    );
}

#[test]
fn leveled_spell_without_cost_is_an_error() {
    let yaml = SPELL_ABILITY_YAML.replace("    cost: {resource: spell-slot-1, amount: 1}\n", "");
    let library = SpellLibrary::new(&yaml);
    let text = library.messages();
    assert!(
        text.contains("is a level 1 spell but has no cost"),
        "{text}"
    );
}

#[test]
fn cantrips_need_no_cost_or_slot_level() {
    let yaml = SPELL_ABILITY_YAML
        .replace("    cost: {resource: spell-slot-1, amount: 1}\n", "")
        .replace("    slot_level: 1\n", "")
        .replace("      level: 1\n", "      level: 0\n")
        .replace(
            "    tags: [spell, evocation]",
            "    tags: [spell, cantrip, evocation]",
        );
    let library = SpellLibrary::new(&yaml);
    assert_eq!(library.messages(), "");
}

#[test]
fn upcast_table_keys_must_be_valid_slot_levels() {
    let yaml = format!(
        "{}    effects:\n      - heal:\n          dice: \"1d8\"\n",
        SPELL_ABILITY_YAML.replace(
            "      range_text: Touch\n",
            "      range_text: Touch\n      upcast:\n        text: Stronger.\n        dice_by_level: {1: 2d6, 0: 1d6, 10: 3d6}\n",
        )
    );
    let library = SpellLibrary::new(&yaml);
    let text = library.messages();
    assert!(text.contains("key 0 is out of range"), "{text}");
    assert!(text.contains("key 10 is out of range"), "{text}");
    assert!(!text.contains("key 1 is out of range"), "{text}");
    assert_eq!(text.matches("ERROR").count(), 2, "{text}");
}

#[test]
fn priced_or_consumed_material_requires_text() {
    let yaml = SPELL_ABILITY_YAML.replace(
        "      components: {verbal: true, somatic: true}\n",
        "      components: {verbal: true, somatic: true, material: {cost_gp: 300}}\n",
    );
    let library = SpellLibrary::new(&yaml);
    let text = library.messages();
    assert!(
        text.contains("material component with cost or consumption but no text"),
        "{text}"
    );
}

#[test]
fn school_and_ritual_tag_mismatches_are_warnings() {
    let yaml = SPELL_ABILITY_YAML.replace(
        "    tags: [spell, evocation]",
        "    tags: [spell, illusion]",
    );
    let library = SpellLibrary::new(&yaml);
    let text = library.messages();
    assert!(!text.contains("ERROR"), "{text}");
    assert!(text.contains("school `evocation` disagrees"), "{text}");

    // A school tag that agrees stays quiet.
    let library = SpellLibrary::new(SPELL_ABILITY_YAML);
    assert_eq!(library.messages(), "");

    // Tagged ritual but metadata says no: warning, not error.
    let yaml = SPELL_ABILITY_YAML.replace(
        "    tags: [spell, evocation]",
        "    tags: [spell, evocation, ritual]",
    );
    let library = SpellLibrary::new(&yaml);
    let text = library.messages();
    assert!(!text.contains("ERROR"), "{text}");
    assert!(text.contains("ritual flag (false) disagrees"), "{text}");

    // Ritual metadata without the tag: also just a warning.
    let yaml = SPELL_ABILITY_YAML.replace("      ritual: false\n", "      ritual: true\n");
    let library = SpellLibrary::new(&yaml);
    let text = library.messages();
    assert!(text.contains("ritual flag (true) disagrees"), "{text}");
}

#[test]
fn abilities_without_spell_block_round_trip_unchanged() {
    let yaml = "abilities:\n  - id: plain
    activation: action
";
    let library = SpellLibrary::new(yaml);
    assert_eq!(library.messages(), "");
    let ability = library.registry.abilities.get("plain").expect("ability");
    assert!(ability.spell.is_none());
    let text = serde_norway::to_string(&ability).expect("serialize");
    assert!(!text.contains("spell"), "{text}");
}

#[test]
fn spell_metadata_round_trips_through_serde() {
    let ability: Ability = serde_norway::from_str(
        "id: test-bolt
activation: action
slot_level: 1
cost: {resource: spell-slot-1, amount: 1}
spell:
  level: 1
  school: conjuration
  casting_time: {amount: 10, unit: minute}
  components: {verbal: true, somatic: true, material: {text: a diamond, cost_gp: 300, consumed: true}}
  ritual: true
  range_text: Touch
  duration_text: Instantaneous
  upcast:
    text: Stronger.
    dice_by_level: {2: 2d8, 3: 3d8}
  cantrip_scaling:
    text: Grows.
    dice_by_character_level: {5: 2d6, 11: 3d6}
  classes: [wizard, sorcerer]
",
    )
    .expect("parse spell ability");
    let spell = ability.spell.as_ref().expect("spell");
    assert_eq!(spell.level, 1);
    assert_eq!(spell.school, Some(SpellSchool::Conjuration));
    assert_eq!(spell.casting_time.unit, CastingUnit::Minute);
    assert_eq!(spell.casting_time.amount, Some(10));
    let material = spell.components.material.as_ref().expect("material");
    assert_eq!(material.text, "a diamond");
    assert_eq!(material.cost_gp, Some(300));
    assert!(material.consumed);
    assert!(spell.ritual);
    assert_eq!(spell.range_text.as_deref(), Some("Touch"));
    assert_eq!(spell.duration_text.as_deref(), Some("Instantaneous"));
    assert_eq!(
        spell
            .upcast
            .as_ref()
            .unwrap()
            .dice_by_level
            .get(&3)
            .map(String::as_str),
        Some("3d8")
    );
    assert_eq!(
        spell
            .cantrip_scaling
            .as_ref()
            .unwrap()
            .dice_by_character_level
            .get(&11)
            .map(String::as_str),
        Some("3d6")
    );
    assert_eq!(spell.classes, ["wizard", "sorcerer"]);

    // Serialise and parse again: the metadata is preserved byte-for-byte in
    // meaning, and empty optionals do not appear.
    let text = serde_norway::to_string(&ability).expect("serialize");
    assert!(text.contains("dice_by_level"), "{text}");
    let reparsed: Ability = serde_norway::from_str(&text).expect("reparse");
    assert_eq!(ability, reparsed);
}

/// A cantrip with full metadata; cantrip-scaling tests mutate the table.
const CANTRIP_ABILITY_YAML: &str = "abilities:
  - id: test-spark
    name: Test Spark
    tags: [spell, cantrip, evocation]
    activation: action
    spell:
      level: 0
      school: evocation
      casting_time: {amount: 1, unit: action}
      components: {verbal: true}
      ritual: false
";

#[test]
fn spell_tag_without_metadata_warns_but_does_not_error() {
    let yaml = "abilities:
  - id: legacy-spell
    name: Legacy Spell
    tags: [spell]
    activation: action
";
    let library = SpellLibrary::new(yaml);
    let text = library.messages();
    assert!(!text.contains("ERROR"), "{text}");
    assert!(
        text.contains("ability `legacy-spell` has a `spell` tag but no `spell` metadata"),
        "{text}"
    );
    // Plain abilities without the `spell` tag stay quiet.
    let yaml = "abilities:
  - id: plain-feature
    name: Plain Feature
    activation: action
";
    let library = SpellLibrary::new(yaml);
    assert_eq!(library.messages(), "");
}

#[test]
fn cantrip_scaling_zero_key_is_an_error() {
    let yaml = CANTRIP_ABILITY_YAML.replace(
        "      ritual: false\n",
        "      ritual: false\n      cantrip_scaling: {dice_by_character_level: {0: 1d6}}\n",
    );
    let library = SpellLibrary::new(&yaml);
    let text = library.messages();
    assert!(
        text.contains("cantrip_scaling dice_by_character_level key 0 is invalid"),
        "{text}"
    );
    assert!(text.contains("ERROR"), "{text}");
}

#[test]
fn cantrip_scaling_missing_tiers_warn() {
    let yaml = CANTRIP_ABILITY_YAML.replace(
        "      ritual: false\n",
        "      ritual: false\n      cantrip_scaling: {dice_by_character_level: {5: 2d6}}\n",
    );
    let library = SpellLibrary::new(&yaml);
    let text = library.messages();
    assert!(!text.contains("ERROR"), "{text}");
    assert!(
        text.contains("cantrip_scaling does not cover character level(s) 11, 17"),
        "{text}"
    );
}

#[test]
fn cantrip_scaling_full_tiers_are_clean() {
    let yaml = CANTRIP_ABILITY_YAML.replace(
        "      ritual: false\n",
        "      ritual: false\n      cantrip_scaling: {dice_by_character_level: {5: 2d6, 11: 3d6, 17: 4d6}}\n",
    );
    let library = SpellLibrary::new(&yaml);
    assert_eq!(library.messages(), "");
}

#[test]
fn partial_spell_metadata_falls_back_to_defaults() {
    let ability: Ability = serde_norway::from_str(
        "id: bare-spell
activation: action
spell: {level: 2}",
    )
    .expect("parse partial spell");
    let spell = ability.spell.as_ref().expect("spell");
    assert_eq!(spell.level, 2);
    assert_eq!(spell.school, None);
    assert_eq!(spell.casting_time.unit, CastingUnit::Action);
    assert_eq!(spell.casting_time.amount, None);
    assert!(!spell.components.verbal && !spell.components.somatic);
    assert!(spell.components.material.is_none());
    assert!(!spell.ritual);
    assert!(spell.range_text.is_none() && spell.duration_text.is_none());
    assert!(spell.upcast.is_none() && spell.cantrip_scaling.is_none());
    assert!(spell.classes.is_empty());
    // Serialisation only carries the fields that are set.
    let text = serde_norway::to_string(&ability).expect("serialize");
    assert!(!text.contains("school"), "{text}");
    assert!(!text.contains("upcast"), "{text}");
    assert!(!text.contains("classes"), "{text}");
}

// ---------------------------------------------------------------------------
// Phase J0.4: Wave B12-B15 schema static validation negative unit tests
// ---------------------------------------------------------------------------

#[test]
fn j0_4_invalid_weapon_enchant_fly_speed_and_max_source_distance_error() {
    let yaml = "conditions:
  - id: bad-enchant
    weapon_enchant:
      weapons: [club]
      damage_die: not-a-die
      dice_by_character_level: {0: 1d10, 5: bad-dice}
  - id: bad-fly
    fly_speed_ft: 0
  - id: bad-dist
    max_source_distance_ft: 0
";
    let library = SpellLibrary::new(yaml);
    let text = library.messages();
    assert!(text.contains("ERROR"), "{text}");
    assert!(text.contains("`weapon_enchant.damage_die`"), "{text}");
    assert!(
        text.contains("`weapon_enchant.dice_by_character_level` key 0"),
        "{text}"
    );
    assert!(
        text.contains("`weapon_enchant.dice_by_character_level[5]`"),
        "{text}"
    );
    assert!(
        text.contains("`fly_speed_ft` must be greater than 0"),
        "{text}"
    );
    assert!(
        text.contains("`max_source_distance_ft` must be positive"),
        "{text}"
    );
}

#[test]
fn j0_4_invalid_no_concentration_at_slot_and_extra_radius_and_blocks_spells_error() {
    // 1. no_concentration_at_slot without concentration: true, and <= base_level, and > 9.
    let yaml_no_conc = format!("{SPELL_ABILITY_YAML}    no_concentration_at_slot: 3\n");
    let text = SpellLibrary::new(&yaml_no_conc).messages();
    assert!(
        text.contains("`no_concentration_at_slot` requires `concentration: true`"),
        "{text}"
    );

    let yaml_bad_slot =
        format!("{SPELL_ABILITY_YAML}    concentration: true\n    no_concentration_at_slot: 1\n");
    let text = SpellLibrary::new(&yaml_bad_slot).messages();
    assert!(
        text.contains("`no_concentration_at_slot` (1) must be greater than base spell level (1)"),
        "{text}"
    );

    let yaml_over_9 =
        format!("{SPELL_ABILITY_YAML}    concentration: true\n    no_concentration_at_slot: 10\n");
    let text = SpellLibrary::new(&yaml_over_9).messages();
    assert!(
        text.contains("`no_concentration_at_slot` (10) must be greater than base spell level (1) and at most 9"),
        "{text}"
    );

    // 2. extra_radius_ft_per_level == 0 and missing area/zone.
    let yaml_extra_radius = SPELL_ABILITY_YAML.replace(
        "      range_text: Touch\n",
        "      range_text: Touch\n      upcast:\n        extra_radius_ft_per_level: 0\n",
    );
    let text = SpellLibrary::new(&yaml_extra_radius).messages();
    assert!(
        text.contains("extra_radius_ft_per_level must be positive (got 0)"),
        "{text}"
    );
    assert!(
        text.contains("extra_radius_ft_per_level requires `area` or `zone`"),
        "{text}"
    );

    // 3. zone.blocks_spells_up_to_level == 0 or > 9.
    let yaml_zone_0 = "abilities:
  - id: bad-globe-zero
    activation: action
    duration: {minutes: 1}
    zone:
      area: {shape: sphere, radius: 10}
      blocks_spells_up_to_level: 0
  - id: bad-globe-ten
    activation: action
    duration: {minutes: 1}
    zone:
      area: {shape: sphere, radius: 10}
      blocks_spells_up_to_level: 10
";
    let text = SpellLibrary::new(yaml_zone_0).messages();
    assert!(
        text.contains("zone `blocks_spells_up_to_level` must be in 1..=9 (got 0)"),
        "{text}"
    );
    assert!(
        text.contains("zone `blocks_spells_up_to_level` must be in 1..=9 (got 10)"),
        "{text}"
    );
}

// ---------------------------------------------------------------------------
// Phase J2.4: ConditionDef orthogonal capability sub-structs serde compat
// ---------------------------------------------------------------------------

#[test]
fn j2_4_condition_def_flat_and_grouped_yaml_are_equivalent_and_round_trip() {
    use combat_sim::content::schema::ConditionDef;

    let flat_yaml = r#"
id: synth-compat
name: Synth Compat
ignore_difficult_terrain: true
speed_doubled: true
fly_speed_ft: 60
hover: true
size_delta: 1
negate_fall_damage: true
climb_speed_equals_walk: true
prevent_drop_to_zero: true
on_remove_condition: synth-after
share_damage_with_source: true
max_source_distance_ft: 60
unique_per_source: true
blocks_verbal_spells: true
untargetable: true
cannot_target_others: true
"#;
    let grouped_yaml = r#"
id: synth-compat
name: Synth Compat
movement:
  ignore_difficult_terrain: true
  speed_doubled: true
  fly_speed_ft: 60
  hover: true
  size_delta: 1
  negate_fall_damage: true
  climb_speed_equals_walk: true
defense:
  prevent_drop_to_zero: true
  on_remove_condition: synth-after
  share_damage_with_source: true
  max_source_distance_ft: 60
  unique_per_source: true
targeting:
  blocks_verbal_spells: true
  untargetable: true
  cannot_target_others: true
"#;

    let flat: ConditionDef = serde_norway::from_str(flat_yaml).expect("parse legacy flat YAML");
    let grouped: ConditionDef = serde_norway::from_str(grouped_yaml).expect("parse grouped YAML");
    assert_eq!(flat, grouped);
    assert!(flat.movement.ignore_difficult_terrain);
    assert_eq!(flat.movement.fly_speed_ft, Some(60));
    assert!(flat.defense.prevent_drop_to_zero);
    assert_eq!(flat.defense.max_source_distance_ft, Some(60));
    assert!(flat.targeting.untargetable);
    assert!(flat.targeting.cannot_target_others);

    // Round-trip through YAML and JSON preserves full semantic equality.
    let serialized_yaml = serde_norway::to_string(&grouped).expect("serialize to YAML");
    let roundtrip_yaml: ConditionDef =
        serde_norway::from_str(&serialized_yaml).expect("reparse YAML");
    assert_eq!(grouped, roundtrip_yaml);

    let serialized_json = serde_json::to_string(&grouped).expect("serialize to JSON");
    let roundtrip_json: ConditionDef =
        serde_json::from_str(&serialized_json).expect("reparse JSON");
    assert_eq!(grouped, roundtrip_json);
}

#[test]
fn j2_4_condition_def_rejects_mixed_flat_and_grouped_and_unknown_fields() {
    use combat_sim::content::schema::ConditionDef;

    let mixed_movement = r#"
id: bad-mix
fly_speed_ft: 60
movement:
  hover: true
"#;
    let err = serde_norway::from_str::<ConditionDef>(mixed_movement)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("cannot mix grouped `movement`"),
        "expected mix error, got: {err}"
    );

    let mixed_targeting = r#"
id: bad-target-mix
untargetable: true
targeting:
  blocks_verbal_spells: true
"#;
    let err = serde_norway::from_str::<ConditionDef>(mixed_targeting)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("cannot mix grouped `targeting`"),
        "expected mix error, got: {err}"
    );

    let unknown_field = r#"
id: bad-unknown
not_a_real_condition_field: true
"#;
    let err = serde_norway::from_str::<ConditionDef>(unknown_field)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("unknown field `not_a_real_condition_field`"),
        "expected deny_unknown_fields error, got: {err}"
    );
}

// ---------------------------------------------------------------------------
// Phase L1.3: combat_actions.{hide,help,search,study,stabilize,potion} checks
// ---------------------------------------------------------------------------

#[test]
fn l1_3_invalid_standard_action_rules_fail_content_check() {
    let yaml = r#"
rules:
  combat_actions:
    hide:
      mode: fixed_dc
      dc: 0
      condition: missing-hide-cond
    help:
      attack_condition: missing-help-atk
      check_condition: missing-help-chk
      attack_range_ft: 0
    search:
      skills: []
    study:
      enabled: true
      skills: []
    stabilize:
      dc: 0
      reach: 0
    potion:
      feed_reach: 0
      tiers:
        bad:
          resource: ""
          dice: "not-a-dice-expr"
"#;
    let library = SpellLibrary::new(yaml);
    let text = library.messages();
    for expected in [
        "rules.combat_actions.hide.condition: unknown condition `missing-hide-cond`",
        "rules.combat_actions.hide.dc must be positive when mode is `fixed_dc`",
        "rules.combat_actions.help.attack_condition: unknown condition `missing-help-atk`",
        "rules.combat_actions.help.check_condition: unknown condition `missing-help-chk`",
        "rules.combat_actions.help.attack_range_ft must be positive",
        "rules.combat_actions.search.skills must not be empty",
        "rules.combat_actions.study.skills must not be empty when study is enabled",
        "rules.combat_actions.stabilize.dc must be positive",
        "rules.combat_actions.stabilize.reach must be positive",
        "rules.combat_actions.potion.feed_reach must be positive",
        "rules.combat_actions.potion.tiers.bad.resource must not be empty",
        "rules.combat_actions.potion.tiers.bad.dice",
    ] {
        assert!(text.contains(expected), "missing `{expected}` in:\n{text}");
    }
}

// ---------------------------------------------------------------------------
// Phase L2.1: class feature primitives & inspiration rules static validation
// ---------------------------------------------------------------------------

#[test]
fn l2_1_invalid_class_feature_primitives_and_inspiration_fail_content_check() {
    let yaml = r#"
rules:
  inspiration:
    mode: post_roll_reroll
    resource: "   "
abilities:
  - id: bad-grant-action
    activation: bonus
    effects:
      - grant_action:
          resource: action
          count: 0
  - id: bad-grant-level
    activation: bonus
    effects:
      - grant_action:
          resource: unarmed_strike
          count: 2
          count_at_level: {0: 2, 10: 0}
  - id: bad-reduce-outside-trigger
    activation: reaction
    effects:
      - reduce_damage:
          half: true
  - id: bad-reduce-both
    activation: reaction
    triggers:
      - on: on_damage_taken
        effects:
          - reduce_damage:
              half: true
              dice: "1d10"
  - id: bad-reduce-neither
    activation: reaction
    triggers:
      - on: on_damage_taken
        effects:
          - reduce_damage: {}
  - id: bad-bonus-die
    activation: bonus
    effects:
      - grant_bonus_die:
          id: ""
          die: "5"
          die_by_level: {0: "1d8", 5: "not-dice"}
          duration_minutes: 0
  - id: bad-aura
    activation: action
    aura:
      radius_ft: 0
      condition_immunities: []
  - id: bad-slot-scale
    activation: bonus
    slot_scale:
      per_level_dice: "5"
      max_slot_level: 10
  - id: bad-variable-cost
    activation: action
    cost:
      resource: pool
      amount: 1
      variable: false
      min_amount: 0
"#;
    let library = SpellLibrary::new(yaml);
    let text = library.messages();
    for expected in [
        "rules.inspiration.resource must not be empty",
        "`grant_action.count` must be at least 1",
        "`grant_action.count_at_level` key 0 is invalid; keys must be >= 1",
        "`grant_action.count_at_level[10]` must be at least 1",
        "`reduce_damage` is only allowed inside an `on: on_damage_taken` trigger",
        "`reduce_damage` cannot specify both `half: true` and `dice`",
        "`reduce_damage` must specify either `half: true` or `dice`",
        "`grant_bonus_die.id` must not be empty",
        "`grant_bonus_die.die` `5` must contain at least one die",
        "`grant_bonus_die.die_by_level` key 0 is invalid; keys must be >= 1",
        "`grant_bonus_die.die_by_level[5]` `not-dice` is invalid",
        "`grant_bonus_die.duration_minutes` must be at least 1",
        "`aura` requires `activation: passive`",
        "`aura.radius_ft` must be positive (got 0)",
        "`aura` must declare at least one modifier or condition immunity",
        "`slot_scale.per_level_dice` `5` must contain at least one die",
        "`slot_scale.max_slot_level` must be in 1..=9 (got 10)",
        "`cost.min_amount` requires `cost.variable: true`",
        "`cost.min_amount` must be at least 1",
    ] {
        assert!(text.contains(expected), "missing `{expected}` in:\n{text}");
    }
}
