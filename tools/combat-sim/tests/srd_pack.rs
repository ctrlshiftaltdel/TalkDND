//! SRD pack import: fixtures, determinism, layering and committed data.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use combat_sim::content::pack::{ContentPack, Distribution, PackIndex, PackMeta, SCHEMA_VERSION};
use combat_sim::content::{ContentSources, ItemKind};
use combat_sim::srd_pack;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "combat-sim-srd-{label}-{}-{nanos}-{count}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write_json(dir: &Path, name: &str, value: Value) {
    let path = dir.join(format!("5e-SRD-{name}.json"));
    fs::write(path, serde_json::to_string_pretty(&value).expect("json")).expect("write fixture");
}

fn monster() -> Value {
    json!({
        "index": "test-monster",
        "name": "Test Monster",
        "size": "Medium",
        "type": "fiend",
        "alignment": "neutral",
        "armor_class": [{"value": 13}],
        "hit_points": 10,
        "hit_points_roll": "3d6",
        "speed": {"walk": "30 ft."},
        "strength": 10,
        "dexterity": 12,
        "constitution": 10,
        "intelligence": 8,
        "wisdom": 10,
        "charisma": 8,
        "actions": [{
            "name": "Claw",
            "desc": "Melee Weapon Attack: +3 to hit, reach 5 ft., one target. Hit: 4 (1d6 + 1) slashing damage.",
            "attack_bonus": 3,
            "damage": [{"damage_dice": "1d6+1", "damage_type": {"index": "slashing"}}]
        }],
        "challenge_rating": 1,
        "xp": 200
    })
}

fn spell() -> Value {
    json!({
        "index": "test-spell",
        "name": "Test Spell",
        "level": 1,
        "desc": ["A test spell."],
        "higher_level": ["The damage increases."],
        "range": "60 feet",
        "components": ["V", "S"],
        "duration": "Instantaneous",
        "casting_time": "1 action",
        "school": {"index": "evocation"},
        "attack_type": "ranged",
        "damage": {
            "damage_type": {"index": "fire"},
            "damage_at_slot_level": {"1": "1d8"}
        }
    })
}

fn fixtures(dir: &Path, edition: &str) {
    write_json(dir, "Monsters", json!([monster()]));
    write_json(dir, "Spells", json!([spell()]));
    write_json(
        dir,
        "Classes",
        json!([{
            "index": "test-class",
            "name": "Test Class",
            "hit_die": 8,
            "saving_throws": [{"index": "dex", "name": "DEX"}],
            "proficiencies": [{"index": "light-armor", "name": "Light armor"}]
        }]),
    );
    write_json(
        dir,
        "Subclasses",
        json!([{
            "index": "test-subclass",
            "name": "Test Subclass",
            "class": {"index": "test-class", "name": "Test Class"},
            "desc": ["A test subclass."]
        }]),
    );
    write_json(
        dir,
        "Levels",
        json!([
            {
                "index": "test-class-1",
                "level": 1,
                "prof_bonus": 2,
                "features": [{"index": "test-feature", "name": "Test Feature"}],
                "class": {"index": "test-class", "name": "Test Class"}
            },
            {
                "index": "test-class-3",
                "level": 3,
                "prof_bonus": 2,
                "features": [{"index": "test-subclass-feature", "name": "Subclass Feature"}],
                "class": {"index": "test-class", "name": "Test Class"},
                "subclass": {"index": "test-subclass", "name": "Test Subclass"}
            }
        ]),
    );
    write_json(
        dir,
        "Features",
        json!([
            {
                "index": "test-feature",
                "name": "Test Feature",
                "level": 1,
                "desc": ["A test feature."],
                "class": {"index": "test-class", "name": "Test Class"}
            },
            {
                "index": "test-subclass-feature",
                "name": "Subclass Feature",
                "level": 3,
                "desc": ["A subclass feature."],
                "class": {"index": "test-class", "name": "Test Class"},
                "subclass": {"index": "test-subclass", "name": "Test Subclass"}
            }
        ]),
    );
    write_json(
        dir,
        "Traits",
        json!([{
            "index": "test-trait",
            "name": "Test Trait",
            "desc": ["A test trait."],
            "races": [{"index": "test-species"}],
            "species": [{"index": "test-species"}]
        }]),
    );
    write_json(
        dir,
        "Backgrounds",
        json!([{
            "index": "test-background",
            "name": "Test Background",
            "desc": ["A test background."]
        }]),
    );
    write_json(
        dir,
        "Feats",
        json!([{
            "index": "test-feat",
            "name": "Test Feat",
            "desc": ["A test feat."]
        }]),
    );
    write_json(
        dir,
        "Equipment",
        json!([{
            "index": "test-item",
            "name": "Test Item",
            "desc": ["A test item."],
            "equipment_category": {"index": "gear", "name": "Adventuring Gear"}
        }]),
    );
    write_json(
        dir,
        "Magic-Items",
        json!([{
            "index": "test-magic-item",
            "name": "Test Magic Item",
            "desc": ["A test magic item."],
            "rarity": {"name": "Rare"}
        }]),
    );
    if edition == "2014" {
        write_json(
            dir,
            "Races",
            json!([{
                "index": "test-species",
                "name": "Test Race",
                "speed": 30,
                "size": "Medium",
                "traits": [{"index": "test-trait", "name": "Test Trait"}]
            }]),
        );
        write_json(
            dir,
            "Subraces",
            json!([{
                "index": "test-subrace",
                "name": "Test Subrace",
                "desc": ["A test subrace."],
                "race": {"index": "test-species", "name": "Test Race"}
            }]),
        );
        write_json(
            dir,
            "Rules",
            json!([{"index": "test-rule", "name": "Test Rule", "desc": ["A test rule."]}]),
        );
        write_json(
            dir,
            "Rule-Sections",
            json!([{"index": "test-section", "name": "Test Section", "desc": ["A test section."]}]),
        );
    } else {
        write_json(
            dir,
            "Species",
            json!([{
                "index": "test-species",
                "name": "Test Species",
                "speed": 30,
                "size": "Medium",
                "type": "Humanoid",
                "traits": [{"index": "test-trait", "name": "Test Trait"}]
            }]),
        );
        write_json(
            dir,
            "Subspecies",
            json!([{
                "index": "test-subspecies",
                "name": "Test Subspecies",
                "species": {"index": "test-species", "name": "Test Species"}
            }]),
        );
        write_json(
            dir,
            "Poisons",
            json!([{
                "index": "test-poison",
                "name": "Test Poison",
                "type": "ingested",
                "description": "A test poison."
            }]),
        );
    }
}

fn load(dir: &Path) -> combat_sim::content::ContentRegistry {
    ContentSources {
        libraries: vec![dir.to_path_buf()],
        ..ContentSources::default()
    }
    .load()
    .expect("load library")
}

fn read_pack(path: &Path) -> ContentPack {
    let text = fs::read_to_string(path).expect("read pack");
    let value: Value = serde_json::from_str(&text).expect("pack json");
    ContentPack::from_value(&value).expect("valid pack")
}

#[test]
fn imports_both_editions_from_fixtures() {
    for edition in ["2014", "2024"] {
        let src = TempDir::new("src");
        let out = TempDir::new("out");
        fixtures(src.path(), edition);
        let report = srd_pack::import(edition, src.path(), out.path()).expect("import");
        assert_eq!(report.edition, edition);
        let expected = if edition == "2014" { 8 } else { 7 };
        assert_eq!(report.packs.len(), expected, "{:?}", report.packs);
        assert!(
            report.gaps.iter().any(|gap| gap.contains("class prose")),
            "{:?}",
            report.gaps
        );

        let registry = load(out.path());
        assert!(registry.find_any("test-monster").is_some());
        assert!(registry.find_any("test-spell").is_some());
        assert!(registry.find_any("test-class").is_some());
        assert!(registry.find_any("test-subclass").is_some());
        assert!(registry.find_any("test-feature").is_some());
        assert!(registry.find_any("test-trait").is_some());
        assert!(registry.find_any("test-background").is_some());
        assert!(registry.find_any("test-feat").is_some());
        assert!(registry.find_any("test-item").is_some());
        assert!(registry.find_any("test-magic-item").is_some());
        assert_eq!(
            registry
                .source_of(ItemKind::Class, "test-class")
                .expect("class source")
                .path
                .extension()
                .and_then(|ext| ext.to_str()),
            Some("json")
        );
    }
}

#[test]
fn imported_spells_still_emit_abilities_and_carry_spell_metadata() {
    let src = TempDir::new("spell-src");
    let out = TempDir::new("spell-out");
    fixtures(src.path(), "2014");
    let report = srd_pack::import("2014", src.path(), out.path()).expect("import");
    // The spells pack is still an abilities pack of the same shape.
    let spells = report
        .packs
        .iter()
        .find(|pack| pack.id.contains("spells"))
        .expect("spells pack");
    assert_eq!(spells.id, "srd-5.1-spells");

    let pack = read_pack(&out.path().join("srd-5.1-spells.pack.json"));
    let abilities = pack.content.abilities.as_ref().expect("abilities");
    assert_eq!(abilities.len(), 1);
    let ability = &abilities[0];
    // Old fields are untouched.
    assert_eq!(ability.id, "test-spell");
    assert_eq!(
        ability.cost.as_ref().expect("cost").resource,
        "spell-slot-1"
    );
    assert!(ability.manual.as_deref().unwrap().contains("A test spell."));
    // The new spell block is filled from the upstream metadata.
    let spell = ability.spell.as_ref().expect("spell metadata");
    assert_eq!(spell.level, 1);
    assert_eq!(
        spell.school.map(|school| school.as_tag()),
        Some("evocation")
    );
    assert!(spell.components.verbal && spell.components.somatic);
    assert!(spell.components.material.is_none());
    assert!(!spell.ritual);
    assert_eq!(spell.range_text.as_deref(), Some("60 feet"));
    assert_eq!(spell.duration_text.as_deref(), Some("Instantaneous"));
    let upcast = spell.upcast.as_ref().expect("upcast");
    assert_eq!(
        upcast.dice_by_level.get(&1).map(String::as_str),
        Some("1d8")
    );

    // The pack loads as a library and the metadata survives the round-trip.
    let registry = load(out.path());
    let loaded = registry.abilities.get("test-spell").expect("ability");
    assert!(loaded.spell.is_some());
}

#[test]
fn generation_is_deterministic() {
    let src = TempDir::new("det-src");
    fixtures(src.path(), "2014");
    let first = TempDir::new("det-a");
    let second = TempDir::new("det-b");
    srd_pack::import("2014", src.path(), first.path()).expect("first import");
    srd_pack::import("2014", src.path(), second.path()).expect("second import");

    let mut names: Vec<String> = fs::read_dir(first.path())
        .expect("read out")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    assert!(!names.is_empty());
    for name in names {
        let a = fs::read(first.path().join(&name)).expect("first pack");
        let b = fs::read(second.path().join(&name)).expect("second pack");
        assert_eq!(a, b, "pack {name} is not deterministic");
    }
}

#[test]
fn rejects_unknown_edition() {
    let src = TempDir::new("bad-edition");
    let out = TempDir::new("bad-out");
    let error = srd_pack::import("2020", src.path(), out.path()).expect_err("unknown edition");
    assert!(
        format!("{error:#}").contains("unsupported SRD edition"),
        "{error:#}"
    );
}

#[test]
fn packs_load_before_ordinary_content() {
    let dir = TempDir::new("order");
    // The pack sorts after the YAML file by name; the loader must still treat
    // it as the base layer.
    let mut pack = ContentPack::new(
        PackMeta {
            id: "order-pack".to_string(),
            name: None,
            edition: "2014".to_string(),
            source: None,
            license: None,
            distribution: Distribution::Local,
            schema_version: SCHEMA_VERSION,
            content_hash: None,
            created_at: None,
            description: None,
        },
        serde_json::from_value(json!({"conditions": [{"id": "dup", "name": "From Pack"}]}))
            .expect("content"),
    )
    .expect("pack");
    pack.index = PackIndex::default();
    fs::write(
        dir.path().join("z.pack.json"),
        serde_json::to_string_pretty(&pack).expect("json"),
    )
    .expect("write pack");
    fs::write(
        dir.path().join("a.yaml"),
        "conditions:\n  - id: dup\n    name: From YAML\n",
    )
    .expect("write yaml");

    let registry = load(dir.path());
    let condition = registry.conditions.get("dup").expect("condition");
    assert_eq!(condition.name.as_deref(), Some("From YAML"));
    let source = registry
        .source_of(ItemKind::Condition, "dup")
        .expect("source");
    assert!(source.path.ends_with("a.yaml"), "{}", source.path.display());
}

const COMMITTED_2014: &str = "../../LetsPlay/Rules/combat/2014/srd";
const COMMITTED_2024: &str = "../../LetsPlay/Rules/combat/2024/srd";

fn committed_dir(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

fn committed_packs(relative: &str) -> Vec<ContentPack> {
    let dir = committed_dir(relative);
    let mut packs = Vec::new();
    for entry in fs::read_dir(&dir).expect("committed pack dir") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
            packs.push(read_pack(&path));
        }
    }
    packs.sort_by(|a, b| a.pack.id.cmp(&b.pack.id));
    assert!(!packs.is_empty(), "no packs in {}", dir.display());
    packs
}

fn pack_by_id<'a>(packs: &'a [ContentPack], id: &str) -> &'a ContentPack {
    packs
        .iter()
        .find(|pack| pack.pack.id == id)
        .unwrap_or_else(|| panic!("pack {id} missing"))
}

#[test]
fn committed_2014_packs_are_complete() {
    let packs = committed_packs(COMMITTED_2014);
    assert_eq!(
        packs.len(),
        8,
        "{:?}",
        packs.iter().map(|p| &p.pack.id).collect::<Vec<_>>()
    );
    let expected = [
        ("srd-5.1-monsters", 334),
        ("srd-5.1-spells", 319),
        ("srd-5.1-classes", 443),
        ("srd-5.1-species", 51),
        ("srd-5.1-backgrounds", 1),
        ("srd-5.1-feats", 1),
        ("srd-5.1-items", 599),
        ("srd-5.1-rules", 39),
    ];
    for (id, count) in expected {
        let pack = pack_by_id(&packs, id);
        assert_eq!(pack.entity_count(), count, "{id}");
        assert_eq!(pack.pack.edition, "2014", "{id}");
        assert_eq!(pack.pack.distribution, Distribution::Srd, "{id}");
        assert_eq!(pack.pack.license.as_deref(), Some("CC-BY-4.0"), "{id}");
    }
    let monsters = pack_by_id(&packs, "srd-5.1-monsters");
    for creature in monsters.content.creatures.as_ref().expect("creatures") {
        assert!(
            creature
                .manual
                .as_deref()
                .is_some_and(|text| !text.is_empty()),
            "{} has no statblock text",
            creature.id
        );
    }
    let spells = pack_by_id(&packs, "srd-5.1-spells");
    for spell in spells.content.abilities.as_ref().expect("spells") {
        assert!(
            spell.manual.as_deref().is_some_and(|text| !text.is_empty()),
            "{} has no spell text",
            spell.id
        );
    }
}

#[test]
fn committed_2024_packs_are_complete() {
    let packs = committed_packs(COMMITTED_2024);
    // Seven 5e-database packs plus the pdf2md rules-prose pack.
    assert_eq!(packs.len(), 8);
    let expected = [
        ("srd-5.2.1-monsters", 341),
        ("srd-5.2.1-spells", 339),
        ("srd-5.2.1-classes", 268),
        ("srd-5.2.1-species", 100),
        ("srd-5.2.1-backgrounds", 4),
        ("srd-5.2.1-feats", 17),
        ("srd-5.2.1-items", 457),
    ];
    for (id, count) in expected {
        let pack = pack_by_id(&packs, id);
        assert_eq!(pack.entity_count(), count, "{id}");
        assert_eq!(pack.pack.edition, "2024", "{id}");
    }
    assert!(packs.iter().all(|pack| pack.pack.id != "srd-5.2.1-rules"));
    assert!(pack_by_id(&packs, "srd-5.2.1-rules-prose").entity_count() > 0);
}

#[test]
fn committed_packs_load_as_a_library() {
    for relative in [COMMITTED_2014, COMMITTED_2024] {
        let dir = committed_dir(relative);
        let registry = load(&dir);
        assert!(registry.packs.contains_key(if relative.contains("2014") {
            "srd-5.1-monsters"
        } else {
            "srd-5.2.1-monsters"
        }));
        assert!(registry.find_any("fireball").is_some());
        assert!(registry.find_any("fighter").is_some());
        assert!(registry.find_any("longsword").is_some());
    }
}

// ---------------------------------------------------------------------------
// TASK-0170 (#335): the Counterspell / Dispel Magic metadata samples
// ---------------------------------------------------------------------------

/// One committed sample and the values the edition's own SRD text carries.
///
/// Level, school, casting time, components, range, duration and class list are
/// transcribed from the public SRD: the 5.1 spell entries plus its class spell
/// lists, and the 5.2.1 spell entries that list their classes inline. The class
/// ids match `tools/talkdnd/data/classes-<edition>.yaml`, generated from the
/// same upstream `spells[].classes` data.
struct MetadataSample {
    edition: &'static str,
    label: &'static str,
    pack: &'static str,
    id: &'static str,
    name: &'static str,
    activation: &'static str,
    unit: &'static str,
    verbal: bool,
    somatic: bool,
    range: i64,
    range_text: &'static str,
    classes: &'static [&'static str],
}

const SAMPLES: [MetadataSample; 4] = [
    MetadataSample {
        edition: "2014",
        label: "SRD 5.1",
        pack: "srd-5.1-spells",
        id: "counterspell",
        name: "Counterspell",
        activation: "reaction",
        unit: "reaction",
        verbal: false,
        somatic: true,
        range: 60,
        range_text: "60 feet",
        classes: &["sorcerer", "warlock", "wizard"],
    },
    MetadataSample {
        edition: "2014",
        label: "SRD 5.1",
        pack: "srd-5.1-spells",
        id: "dispel-magic",
        name: "Dispel Magic",
        activation: "action",
        unit: "action",
        verbal: true,
        somatic: true,
        range: 120,
        range_text: "120 feet",
        classes: &[
            "bard", "cleric", "druid", "paladin", "sorcerer", "warlock", "wizard",
        ],
    },
    MetadataSample {
        edition: "2024",
        label: "SRD 5.2.1",
        pack: "srd-5.2.1-spells",
        id: "counterspell",
        name: "Counterspell",
        activation: "reaction",
        unit: "reaction",
        verbal: false,
        somatic: true,
        range: 60,
        range_text: "60 feet",
        classes: &["sorcerer", "warlock", "wizard"],
    },
    MetadataSample {
        edition: "2024",
        label: "SRD 5.2.1",
        pack: "srd-5.2.1-spells",
        id: "dispel-magic",
        name: "Dispel Magic",
        activation: "action",
        unit: "action",
        verbal: true,
        somatic: true,
        range: 120,
        range_text: "120 feet",
        // 2024 adds Ranger to the 2014 class list; the pair must not be mixed.
        classes: &[
            "bard", "cleric", "druid", "paladin", "ranger", "sorcerer", "warlock", "wizard",
        ],
    },
];

fn sample_dir(sample: &MetadataSample) -> PathBuf {
    committed_dir(if sample.edition == "2014" {
        COMMITTED_2014
    } else {
        COMMITTED_2024
    })
}

fn sample_ability<'a>(sample: &MetadataSample, packs: &'a [Value]) -> &'a Value {
    let pack = packs
        .iter()
        .find(|pack| pack["pack"]["id"].as_str() == Some(sample.pack))
        .unwrap_or_else(|| panic!("pack {} missing", sample.pack));
    pack["content"]["abilities"]
        .as_array()
        .expect("abilities array")
        .iter()
        .find(|entry| entry["id"].as_str() == Some(sample.id))
        .unwrap_or_else(|| panic!("{} missing from {}", sample.id, sample.pack))
}

fn committed_json_packs(relative: &str) -> Vec<Value> {
    let dir = committed_dir(relative);
    let mut packs = Vec::new();
    for entry in fs::read_dir(&dir).expect("committed pack dir") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read pack");
        let value: Value = serde_json::from_str(&text).expect("pack json");
        // The typed loader verifies the stored content hash and schema.
        ContentPack::from_value(&value).expect("valid pack");
        packs.push(value);
    }
    packs
}

#[test]
fn committed_pack_samples_carry_counterspell_and_dispel_metadata() {
    let packs_2014 = committed_json_packs(COMMITTED_2014);
    let packs_2024 = committed_json_packs(COMMITTED_2024);
    for sample in &SAMPLES {
        let packs = if sample.edition == "2014" {
            &packs_2014
        } else {
            &packs_2024
        };
        let entry = sample_ability(sample, packs);
        let spell = &entry["spell_catalog"];
        assert_eq!(spell["level"], json!(3), "{} level", sample.id);
        assert_eq!(spell["school"], json!("abjuration"), "{} school", sample.id);
        assert_eq!(
            spell["casting_time"],
            json!({"amount": 1, "unit": sample.unit}),
            "{} casting time",
            sample.id
        );
        assert_eq!(
            spell["components"],
            json!({"verbal": sample.verbal, "somatic": sample.somatic}),
            "{} components",
            sample.id
        );
        assert_eq!(spell["ritual"], json!(false), "{} ritual", sample.id);
        assert_eq!(
            spell["range_text"],
            json!(sample.range_text),
            "{} range text",
            sample.id
        );
        assert_eq!(
            spell["duration_text"],
            json!("Instantaneous"),
            "{} duration text",
            sample.id
        );
        assert_eq!(
            spell["classes"],
            json!(sample.classes),
            "{} class origin",
            sample.id
        );
        // The higher-level clause is not a main dice table, so a text-only
        // `upcast` block would make an upcast cast fail closed (D-6). The
        // clause stays in `manual` instead; no automation is added here.
        assert!(
            spell.get("upcast").is_none(),
            "{} must not carry a text-only upcast block",
            sample.id
        );
        assert!(
            spell.get("cantrip_scaling").is_none(),
            "{} is not a cantrip",
            sample.id
        );

        // The engine fields stay exactly as the import wrote them: only the
        // descriptive `spell_catalog` block is new, and `spell` stays absent so
        // the engine keeps the pre-existing manual casting path.
        assert!(
            entry.get("spell").is_none_or(Value::is_null),
            "{} must not carry a settlement `spell` block",
            sample.id
        );
        assert_eq!(
            entry["activation"],
            json!(sample.activation),
            "{} activation",
            sample.id
        );
        assert_eq!(
            entry["cost"],
            json!({"resource": "spell-slot-3", "amount": 1}),
            "{} cost",
            sample.id
        );
        assert_eq!(entry["slot_level"], json!(3), "{} slot level", sample.id);
        assert_eq!(entry["range"], json!(sample.range), "{} range", sample.id);
        assert_eq!(
            entry["target"],
            json!({"type": "self", "side": null, "count": null}),
            "{} target",
            sample.id
        );
        assert_eq!(
            entry["concentration"],
            json!(false),
            "{} concentration",
            sample.id
        );
        assert_eq!(entry["duration"], Value::Null, "{} duration", sample.id);
        assert_eq!(
            entry["effects"],
            json!([{
                "note": format!(
                    "{} ({}, manual): see `manual`.",
                    sample.name, sample.label
                )
            }]),
            "{} stays a manual note",
            sample.id
        );
        assert_eq!(entry["ai"], json!({"role": "none"}), "{} AI", sample.id);
        assert_eq!(
            entry["source"],
            json!(format!("{} {}", sample.label, sample.name)),
            "{} original reference",
            sample.id
        );
        assert!(
            entry["manual"]
                .as_str()
                .is_some_and(|text| !text.is_empty()),
            "{} keeps its manual text",
            sample.id
        );
    }
}

#[test]
fn pack_spell_catalog_covers_every_spell_and_never_settles() {
    // #373 filled the read-only `spell_catalog` block for every tracked SRD
    // spell. Entry count and order stay exactly as the import wrote them, and
    // no ability may gain the settlement `spell` block (the engine must keep
    // its pre-existing manual casting path).
    let expected = [
        (COMMITTED_2014, "srd-5.1-spells", 319),
        (COMMITTED_2024, "srd-5.2.1-spells", 339),
    ];
    for (relative, pack_id, count) in expected {
        let packs = committed_json_packs(relative);
        let pack = packs
            .iter()
            .find(|pack| pack["pack"]["id"].as_str() == Some(pack_id))
            .unwrap_or_else(|| panic!("{pack_id} missing"));
        let abilities = pack["content"]["abilities"]
            .as_array()
            .expect("abilities array");
        assert_eq!(abilities.len(), count, "{pack_id}: entry count");
        let ids: Vec<&str> = abilities
            .iter()
            .map(|entry| entry["id"].as_str().expect("ability id"))
            .collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        assert_eq!(ids, sorted, "{pack_id}: entry order is unchanged");
        let with_metadata: Vec<&str> = abilities
            .iter()
            .filter(|entry| {
                entry
                    .get("spell_catalog")
                    .is_some_and(|value| !value.is_null())
            })
            .map(|entry| entry["id"].as_str().expect("ability id"))
            .collect();
        assert_eq!(
            with_metadata.len(),
            count,
            "{pack_id}: full catalog coverage"
        );
        assert!(with_metadata.contains(&"counterspell"), "{pack_id}");
        assert!(with_metadata.contains(&"dispel-magic"), "{pack_id}");
        // Nothing gained a settlement `spell` block: these spells stay manual.
        assert!(
            abilities
                .iter()
                .all(|entry| entry.get("spell").is_none_or(Value::is_null)),
            "{pack_id}: no ability may carry a `spell` block"
        );
    }
}

#[test]
fn srd_layer_keeps_the_2014_manual_overlay_and_the_2024_pack_metadata() {
    use combat_sim::content::schema::{CastingUnit, Effect, SpellSchool};

    // 2014: `srd-spells.yaml` still loads after the pack and wins by id, so the
    // runtime entry is the hand-managed manual one. Its metadata stays absent
    // (no cross-edition borrow) and the DM still adjudicates the effect.
    let y2014 = load(&committed_dir(COMMITTED_2014));
    for id in ["counterspell", "dispel-magic"] {
        let ability = y2014.abilities.get(id).expect("2014 overlay spell");
        assert!(
            ability.spell.is_none() && ability.spell_catalog.is_none(),
            "2014 `{id}` resolves from the legacy overlay, not the pack"
        );
        assert!(matches!(ability.effects[0], Effect::Note(_)));
        let source = y2014
            .source_of(ItemKind::Ability, id)
            .expect("ability source");
        assert!(
            source.path.ends_with("srd-spells.yaml"),
            "{}",
            source.path.display()
        );
    }

    // 2024: there is no legacy spells overlay, so the pack entry (and its new
    // catalog metadata) is what the runtime sees. The engine still reads only
    // `spell`, which stays absent, so the casting path is unchanged.
    let y2024 = load(&committed_dir(COMMITTED_2024));
    let counterspell = y2024.abilities.get("counterspell").expect("2024 spell");
    assert!(
        counterspell.spell.is_none(),
        "2024 counterspell must not enter the settlement path"
    );
    let spell = counterspell
        .spell_catalog
        .as_ref()
        .expect("2024 catalog metadata");
    assert_eq!(spell.level, 3);
    assert_eq!(spell.school, Some(SpellSchool::Abjuration));
    assert_eq!(spell.casting_time.unit, CastingUnit::Reaction);
    assert_eq!(spell.casting_time.amount, Some(1));
    assert_eq!(
        spell.classes,
        ["sorcerer", "warlock", "wizard"],
        "2024 counterspell classes"
    );
    let dispel = y2024.abilities.get("dispel-magic").expect("2024 spell");
    assert!(
        dispel.spell.is_none(),
        "2024 dispel magic must not enter the settlement path"
    );
    let dispel = dispel
        .spell_catalog
        .as_ref()
        .expect("2024 catalog metadata");
    assert!(
        dispel.classes.iter().any(|class| class == "ranger"),
        "2024 only"
    );
    for id in ["counterspell", "dispel-magic"] {
        let ability = y2024.abilities.get(id).expect("2024 spell");
        assert!(matches!(ability.effects[0], Effect::Note(_)), "{id} manual");
    }
}

#[test]
fn pack_samples_check_clean_and_other_edition_values_do_not_leak() {
    for sample in &SAMPLES {
        let dir = TempDir::new("sample-pack");
        let source = sample_dir(sample).join(format!("{}.pack.json", sample.pack));
        fs::copy(
            &source,
            dir.path().join(format!("{}.pack.json", sample.pack)),
        )
        .expect("copy pack");
        let registry = load(dir.path());
        let report = combat_sim::content::check(&registry);
        let needle = format!("`{}`", sample.id);
        let related: Vec<String> = report
            .issues
            .iter()
            .filter(|issue| issue.message.contains(&needle))
            .map(|issue| issue.to_string())
            .collect();
        assert!(
            related.is_empty(),
            "{} must check clean in {}, got {related:?}",
            sample.id,
            sample.edition
        );
        // The 2024 class list has Ranger; the 2014 pair must not pick it up.
        let ability = registry.abilities.get(sample.id).expect("sample ability");
        assert!(
            ability.spell.is_none(),
            "{} must stay on the manual casting path",
            sample.id
        );
        let classes = &ability
            .spell_catalog
            .as_ref()
            .expect("catalog metadata")
            .classes;
        assert_eq!(
            classes,
            &sample
                .classes
                .iter()
                .map(|class| class.to_string())
                .collect::<Vec<_>>(),
            "{} class list",
            sample.id
        );
        if sample.edition == "2014" {
            assert!(
                !classes.iter().any(|class| class == "ranger"),
                "2014 must not carry the 2024-only class"
            );
        }
    }
}
