//! Deterministic SRD spell catalogue pipeline (#373 / OPT-6).
//!
//! The pipeline is pure Rust (`src/srd_pack.rs`) and never needs the upstream
//! 5e-database checkout to run its tests: the fixtures below cover the field
//! shapes and the conservative refusals. The ignored regeneration test is the
//! deterministic extraction command; it only writes tracked packs when both
//! `TALKDND_SRD_SRC_2014` and `TALKDND_SRD_SRC_2024` point at a local checkout.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use combat_sim::content::pack::{content_hash, ContentPack};
use combat_sim::content::schema::ContentFile;
use combat_sim::content::{self, ContentSources};
use combat_sim::srd_pack;
use serde_json::{json, Value};

const COMMITTED_2014: &str = "../../LetsPlay/Rules/combat/2014/srd";
const COMMITTED_2024: &str = "../../LetsPlay/Rules/combat/2024/srd";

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
            "combat-sim-catalog-{label}-{}-{nanos}-{count}",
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

fn write_json(dir: &Path, value: Value) {
    let path = dir.join("5e-SRD-Spells.json");
    fs::write(path, serde_json::to_string_pretty(&value).expect("json")).expect("write fixture");
}

/// One base spell, then one case per parsing / refusal rule.
fn spell_fixtures() -> Vec<Value> {
    let base = |index: &str, level: u8| {
        json!({
            "index": index,
            "name": index,
            "desc": ["Fixture spell prose."],
            "level": level,
            "school": {"index": "evocation", "name": "Evocation"},
            "classes": [{"index": "wizard"}, {"index": "sorcerer"}],
            "casting_time": "1 action",
            "range": "120 feet",
            "duration": "Instantaneous",
            "components": ["V", "S"],
            "ritual": false,
            "concentration": false,
        })
    };
    vec![
        // Simple levelled spell with a main upcast table.
        {
            let mut s = base("alpha-bolt", 1);
            s["damage"] = json!([{
                "damage_type": {"index": "fire"},
                "damage_at_slot_level": {"1": "2d6", "2": "3d6", "3": "4d6"}
            }]);
            s["higher_level"] = json!(["The damage increases by 1d6 per slot level."]);
            s
        },
        // 2014 cantrip with a complete character-level table.
        {
            let mut s = base("beta-cantrip", 0);
            s["damage"] = json!([{
                "damage_type": {"index": "cold"},
                "damage_at_character_level": {"1": "1d6", "5": "2d6", "11": "3d6", "17": "4d6"}
            }]);
            s
        },
        // Healing spell: heal_at_slot_level becomes the upcast table.
        {
            let mut s = base("gamma-heal", 1);
            s["heal_at_slot_level"] = json!({"1": "1d8 + MOD", "2": "2d8 + MOD"});
            s
        },
        // Two damage entries -> ambiguous main dice -> refused.
        {
            let mut s = base("delta-ambiguous", 5);
            s["damage"] = json!([
                {"damage_type": {"index": "fire"}, "damage_at_slot_level": {"5": "4d6"}},
                {"damage_type": {"index": "radiant"}, "damage_at_slot_level": {"5": "4d6"}}
            ]);
            s
        },
        // Long cast, ritual, concentration, costly + consumed material.
        {
            let mut s = base("epsilon-long-cast", 6);
            s["casting_time"] = json!("10 minutes");
            s["ritual"] = json!(true);
            s["concentration"] = json!(true);
            s["components"] = json!(["V", "S", "M"]);
            s["material"] = json!("a diamond worth at least 1,000 gp, which the spell consumes");
            s
        },
        // Two alternative casting durations -> special.
        {
            let mut s = base("zeta-special-cast", 3);
            s["casting_time"] = json!("Action (Overgrowth) or 8 hours (Enrichment)");
            s
        },
        // 2024-style cantrip with only a slot-level "0" entry -> refused.
        {
            let mut s = base("eta-2024-cantrip", 0);
            s["damage"] = json!({
                "damage_type": {"index": "acid"},
                "damage_at_slot_level": {"0": "1d6"}
            });
            s
        },
        // Empty component list is still a resolved field.
        {
            let mut s = base("theta-no-components", 2);
            s["components"] = json!([]);
            s
        },
        // Incomplete cantrip tiers -> refused.
        {
            let mut s = base("iota-incomplete-cantrip", 0);
            s["damage"] = json!([{
                "damage_type": {"index": "force"},
                "damage_at_character_level": {"1": "1d4", "5": "2d4"}
            }]);
            s
        },
    ]
}

fn build_pack(edition: &str, src: &Path, out: &Path) -> PathBuf {
    srd_pack::import(edition, src, out).expect("import fixture");
    let file = if edition == "2014" {
        "srd-5.1-spells.pack.json"
    } else {
        "srd-5.2.1-spells.pack.json"
    };
    let path = out.join(file);
    assert!(path.is_file(), "{} was not generated", path.display());

    // Reproduce the shape of the *tracked* packs: #335 Option A deliberately
    // keeps the settlement `spell` block absent, while a fresh `import` on
    // main writes it. The catalogue pipeline merges into the tracked shape,
    // so the fixture must too. Rehash before use so the typed loader accepts.
    let text = fs::read_to_string(&path).expect("read generated pack");
    let mut value: Value = serde_json::from_str(&text).expect("pack json");
    let mut removed = 0usize;
    if let Some(abilities) = value["content"]["abilities"].as_array_mut() {
        for entry in abilities {
            if entry
                .as_object_mut()
                .and_then(|map| map.remove("spell"))
                .is_some()
            {
                removed += 1;
            }
        }
    }
    assert!(
        removed > 0,
        "fixture import must exercise the settlement block"
    );
    let content: ContentFile =
        serde_json::from_value(value["content"].clone()).expect("content file");
    value["pack"]["content_hash"] = json!(content_hash(&content).expect("recompute content hash"));
    fs::write(
        &path,
        format!("{}\n", serde_json::to_string_pretty(&value).expect("json")),
    )
    .expect("write simulated tracked pack");
    ContentPack::from_value(&value).expect("valid simulated tracked pack");
    path
}

fn abilities(pack: &Path) -> Vec<Value> {
    let text = fs::read_to_string(pack).expect("read pack");
    let value: Value = serde_json::from_str(&text).expect("pack json");
    // The typed loader verifies the stored content hash and schema.
    ContentPack::from_value(&value).expect("valid pack");
    value["content"]["abilities"]
        .as_array()
        .expect("abilities array")
        .clone()
}

fn ability<'a>(abilities: &'a [Value], id: &str) -> &'a Value {
    abilities
        .iter()
        .find(|entry| entry["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("{id} missing"))
}

#[test]
fn catalog_fills_every_basic_field_and_reports_full_coverage() {
    let src = TempDir::new("src");
    let out = TempDir::new("out");
    write_json(src.path(), Value::Array(spell_fixtures()));
    let pack = build_pack("2014", src.path(), out.path());

    let report = srd_pack::catalog_spells("2014", src.path(), &pack, false).expect("catalog");
    assert_eq!(report.total, 9);
    assert_eq!(report.catalogued, 9);
    assert!(
        report.basic_coverage() >= 95.0,
        "{}",
        report.basic_coverage()
    );
    for field in srd_pack::CATALOG_FIELDS {
        assert_eq!(report.fields.get(field), Some(&9), "{field} coverage");
    }
    assert_eq!(report.fields.get("concentration"), Some(&9));
    assert!(
        report.missing.values().all(Vec::is_empty),
        "unexpected gaps: {:?}",
        report.missing
    );
    assert!(report.source.contains("CC-BY-4.0"));
    assert_eq!(report.dice_tables, 3, "alpha, beta, gamma");
    assert_eq!(
        report.conservative_refusals,
        [
            "delta-ambiguous",
            "eta-2024-cantrip",
            "iota-incomplete-cantrip"
        ]
    );
    assert!(report
        .lines()
        .iter()
        .any(|line| line.contains("threshold 95%")));
}

#[test]
fn catalog_is_deterministic_and_idempotent() {
    let src = TempDir::new("src");
    write_json(src.path(), Value::Array(spell_fixtures()));
    let first = TempDir::new("first");
    let second = TempDir::new("second");
    let first_pack = build_pack("2014", src.path(), first.path());
    let second_pack = build_pack("2014", src.path(), second.path());

    let first_report =
        srd_pack::catalog_spells("2014", src.path(), &first_pack, false).expect("first catalog");
    let second_report =
        srd_pack::catalog_spells("2014", src.path(), &second_pack, false).expect("second catalog");
    assert_eq!(first_report, second_report, "reports differ");
    assert_eq!(
        fs::read(&first_pack).expect("first bytes"),
        fs::read(&second_pack).expect("second bytes"),
        "two independent runs differ"
    );

    let before = fs::read(&first_pack).expect("bytes before rerun");
    srd_pack::catalog_spells("2014", src.path(), &first_pack, false).expect("rerun");
    assert_eq!(before, fs::read(&first_pack).expect("bytes after rerun"));

    // A dry run never writes and yields the same report.
    let dry = srd_pack::catalog_spells("2014", src.path(), &first_pack, true).expect("dry run");
    assert_eq!(first_report, dry);
    assert_eq!(before, fs::read(&first_pack).expect("bytes after dry run"));
}

#[test]
fn complex_effects_refuse_dice_tables_and_keep_manual_prose() {
    let src = TempDir::new("src");
    let out = TempDir::new("out");
    write_json(src.path(), Value::Array(spell_fixtures()));
    let pack = build_pack("2014", src.path(), out.path());
    srd_pack::catalog_spells("2014", src.path(), &pack, false).expect("catalog");
    let entries = abilities(&pack);

    for entry in &entries {
        let catalog = &entry["spell_catalog"];
        assert!(catalog.is_object(), "{} has no catalog", entry["id"]);
        assert!(
            entry.get("spell").is_none_or(Value::is_null),
            "{} must not enter the settlement path",
            entry["id"]
        );
        assert!(
            entry["manual"]
                .as_str()
                .is_some_and(|text| !text.is_empty()),
            "{} lost its SRD prose",
            entry["id"]
        );
        assert!(
            entry["source"]
                .as_str()
                .is_some_and(|text| !text.is_empty()),
            "{} lost its original source",
            entry["id"]
        );
    }

    let alpha = &ability(&entries, "alpha-bolt")["spell_catalog"];
    assert_eq!(
        alpha["upcast"]["dice_by_level"],
        json!({"1": "2d6", "2": "3d6", "3": "4d6"})
    );
    assert!(alpha["upcast"]["text"]
        .as_str()
        .unwrap()
        .contains("increases"));
    let beta = &ability(&entries, "beta-cantrip")["spell_catalog"];
    assert_eq!(
        beta["cantrip_scaling"]["dice_by_character_level"],
        json!({"5": "2d6", "11": "3d6", "17": "4d6"})
    );
    let gamma = &ability(&entries, "gamma-heal")["spell_catalog"];
    assert_eq!(
        gamma["upcast"]["dice_by_level"],
        json!({"1": "1d8 + MOD", "2": "2d8 + MOD"})
    );

    for id in [
        "delta-ambiguous",
        "eta-2024-cantrip",
        "iota-incomplete-cantrip",
        "zeta-special-cast",
    ] {
        let catalog = &ability(&entries, id)["spell_catalog"];
        assert!(
            catalog.get("upcast").is_none(),
            "{id} gained an upcast table"
        );
        assert!(
            catalog.get("cantrip_scaling").is_none(),
            "{id} gained a cantrip table"
        );
    }

    let epsilon = &ability(&entries, "epsilon-long-cast")["spell_catalog"];
    assert_eq!(
        epsilon["casting_time"],
        json!({"amount": 10, "unit": "minute"})
    );
    assert_eq!(epsilon["ritual"], json!(true));
    assert_eq!(epsilon["components"]["material"]["cost_gp"], json!(1000));
    assert_eq!(epsilon["components"]["material"]["consumed"], json!(true));
    assert!(!epsilon["components"]["material"]["text"]
        .as_str()
        .unwrap()
        .is_empty());
    let zeta = &ability(&entries, "zeta-special-cast")["spell_catalog"];
    assert_eq!(zeta["casting_time"], json!({"unit": "special"}));
    let theta = &ability(&entries, "theta-no-components")["spell_catalog"];
    assert_eq!(
        theta["components"],
        json!({"verbal": false, "somatic": false})
    );
}

#[test]
fn catalogued_pack_passes_content_check_with_zero_errors() {
    let src = TempDir::new("src");
    let out = TempDir::new("out");
    write_json(src.path(), Value::Array(spell_fixtures()));
    let pack = build_pack("2014", src.path(), out.path());
    srd_pack::catalog_spells("2014", src.path(), &pack, false).expect("catalog");

    let registry = ContentSources {
        libraries: vec![out.path().to_path_buf()],
        ..ContentSources::default()
    }
    .load()
    .expect("load catalogued pack");
    let report = content::check(&registry);
    assert_eq!(report.error_count(), 0, "{:#?}", report.issues);
}

#[test]
fn committed_packs_carry_full_read_only_catalog() {
    let expected = [
        (COMMITTED_2014, "srd-5.1-spells", 319usize),
        (COMMITTED_2024, "srd-5.2.1-spells", 339usize),
    ];
    for (relative, pack_id, count) in expected {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
        let pack = dir.join(format!("{pack_id}.pack.json"));
        let entries = abilities(&pack);
        assert_eq!(entries.len(), count, "{pack_id}: entry count");
        let mut resolved = 0usize;
        for entry in &entries {
            let catalog = &entry["spell_catalog"];
            assert!(
                catalog.is_object(),
                "{pack_id}: {} has no catalog",
                entry["id"]
            );
            assert!(
                entry.get("spell").is_none_or(Value::is_null),
                "{pack_id}: {} carries a settlement block",
                entry["id"]
            );
            assert!(
                entry["manual"]
                    .as_str()
                    .is_some_and(|text| !text.is_empty()),
                "{pack_id}: {} lost its SRD prose",
                entry["id"]
            );
            assert!(
                entry["source"]
                    .as_str()
                    .is_some_and(|text| !text.is_empty()),
                "{pack_id}: {} lost its source",
                entry["id"]
            );
            let complete = [
                "level",
                "school",
                "casting_time",
                "components",
                "ritual",
                "range_text",
                "duration_text",
                "classes",
            ]
            .iter()
            .all(|field| catalog.get(*field).is_some());
            if complete {
                resolved += 1;
            }
        }
        let coverage = resolved as f64 * 100.0 / count as f64;
        assert!(coverage >= 95.0, "{pack_id}: coverage {coverage:.1}%");
        assert_eq!(resolved, count, "{pack_id}: all spells fully catalogued");
    }
}

#[test]
fn committed_samples_match_the_upstream_values_and_refuse_complex_effects() {
    let dir_2014 = Path::new(env!("CARGO_MANIFEST_DIR")).join(COMMITTED_2014);
    let dir_2024 = Path::new(env!("CARGO_MANIFEST_DIR")).join(COMMITTED_2024);
    let entries_2014 = abilities(&dir_2014.join("srd-5.1-spells.pack.json"));
    let entries_2024 = abilities(&dir_2024.join("srd-5.2.1-spells.pack.json"));

    for entries in [&entries_2014, &entries_2024] {
        for id in ["counterspell", "dispel-magic"] {
            let catalog = &ability(entries, id)["spell_catalog"];
            assert_eq!(catalog["level"], json!(3), "{id}");
            assert_eq!(catalog["school"], json!("abjuration"), "{id}");
            assert_eq!(catalog["ritual"], json!(false), "{id}");
            assert!(catalog["range_text"].as_str().is_some(), "{id}");
            assert_eq!(catalog["duration_text"], json!("Instantaneous"), "{id}");
            assert!(catalog.get("upcast").is_none(), "{id} must stay manual");
            assert!(
                catalog.get("cantrip_scaling").is_none(),
                "{id} must stay manual"
            );
        }
    }
    let counterspell_2024 = &ability(&entries_2024, "counterspell")["spell_catalog"];
    assert_eq!(
        counterspell_2024["casting_time"],
        json!({"amount": 1, "unit": "reaction"}),
        "long 2024 reaction phrase keeps its leading unit"
    );
    assert_eq!(
        counterspell_2024["classes"],
        json!(["sorcerer", "warlock", "wizard"])
    );
    let dispel_2024 = &ability(&entries_2024, "dispel-magic")["spell_catalog"];
    assert_eq!(
        dispel_2024["classes"],
        json!(["bard", "cleric", "druid", "paladin", "ranger", "sorcerer", "warlock", "wizard"])
    );

    // 2014: multi-entry damage spells must not gain a main dice table.
    for id in ["flame-strike", "ice-storm", "meteor-swarm"] {
        let catalog = &ability(&entries_2014, id)["spell_catalog"];
        assert!(
            catalog.get("upcast").is_none(),
            "{id} refused an ambiguous table"
        );
    }
    // 2014: expensive + consumed material is flagged, with its SRD text kept.
    let awaken = &ability(&entries_2014, "awaken")["spell_catalog"];
    assert_eq!(awaken["components"]["material"]["cost_gp"], json!(1000));
    assert_eq!(awaken["components"]["material"]["consumed"], json!(true));
    assert!(!awaken["components"]["material"]["text"]
        .as_str()
        .unwrap()
        .is_empty());
    // 2024: the alternative-duration spell resolves to `special`, not a guess.
    let special = entries_2024
        .iter()
        .find(|entry| entry["spell_catalog"]["casting_time"]["unit"].as_str() == Some("special"));
    assert!(
        special.is_some(),
        "2024 alternative casting time stays special"
    );
}

/// Deterministic extraction command (pure Rust, core in `src/srd_pack.rs`):
///
/// ```text
/// TALKDND_SRD_SRC_2014=<5e-database/src/2014/en> \
/// TALKDND_SRD_SRC_2024=<5e-database/src/2024/en> \
/// cargo test --package combat-sim --test srd_spell_catalog \
///   regenerate_committed_srd_spell_catalogs -- --ignored --nocapture
/// ```
///
/// Ignored by default and inert without the two environment variables, so CI
/// never writes tracked files. Re-running produces byte-identical packs.
#[test]
#[ignore = "requires a local 5e-database checkout via TALKDND_SRD_SRC_2014 / TALKDND_SRD_SRC_2024"]
fn regenerate_committed_srd_spell_catalogs() {
    let cases = [
        (
            "2014",
            COMMITTED_2014,
            "srd-5.1-spells",
            "TALKDND_SRD_SRC_2014",
        ),
        (
            "2024",
            COMMITTED_2024,
            "srd-5.2.1-spells",
            "TALKDND_SRD_SRC_2024",
        ),
    ];
    let mut ran = 0usize;
    for (edition, relative, pack_id, env_key) in cases {
        let Ok(source) = std::env::var(env_key) else {
            continue;
        };
        let pack = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(relative)
            .join(format!("{pack_id}.pack.json"));
        let report = srd_pack::catalog_spells(edition, Path::new(&source), &pack, false)
            .expect("catalog committed pack");
        for line in report.lines() {
            println!("{line}");
        }
        ran += 1;
    }
    assert!(ran > 0, "set TALKDND_SRD_SRC_2014 / TALKDND_SRD_SRC_2024");
}
