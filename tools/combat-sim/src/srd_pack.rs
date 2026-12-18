//! Import SRD 5.1 / 5.2.1 from the 5e-database JSON into ContentPack files.
//!
//! The generated packs are the default content base for players who do not have
//! the SRD PDFs. They are CC-BY-4.0 data and are committed to the repository;
//! the upstream JSON is not. Regenerate instead of hand-editing.
//!
//! One pack per content category keeps packs small and makes the index easy to
//! inspect. Monsters and spells reuse the engine converters in [`crate::srd`] so
//! the packs keep the same automation the old YAML import had.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};

use crate::content::pack::{
    content_hash, ContentPack, Distribution, PackEntry, PackIndex, PackMeta, SCHEMA_VERSION,
};
use crate::content::schema::{
    Ability, CantripScaling, CastingTime, CastingUnit, ContentFile, MaterialComponent,
    SpellComponents, SpellMeta, SpellSchool, UpcastSpec,
};
use crate::srd::{self, text_blocks};

const UPSTREAM: &str = "github.com/5e-bits/5e-database";

/// One generated pack, used for the CLI summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackReport {
    pub id: String,
    pub file: String,
    pub entities: usize,
    pub summary: String,
}

/// Aggregate result of one edition import.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub edition: String,
    pub packs: Vec<PackReport>,
    pub gaps: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
struct Edition {
    year: &'static str,
    label: &'static str,
}

fn edition_config(year: &str) -> Result<Edition> {
    match year {
        "2014" => Ok(Edition {
            year: "2014",
            label: "SRD 5.1",
        }),
        "2024" => Ok(Edition {
            year: "2024",
            label: "SRD 5.2.1",
        }),
        other => bail!("unsupported SRD edition `{other}`; expected 2014 or 2024"),
    }
}

/// Imports one edition from `src` (a directory of `5e-SRD-*.json`) into
/// `out`, writing `<pack-id>.pack.json` files.
pub fn import(edition: &str, src: &Path, out: &Path) -> Result<ImportReport> {
    let ed = edition_config(edition)?;
    if !src.is_dir() {
        bail!(
            "SRD source `{}` is not a directory of 5e-database JSON",
            src.display()
        );
    }
    std::fs::create_dir_all(out)
        .with_context(|| format!("create pack output directory {}", out.display()))?;

    let mut report = ImportReport {
        edition: ed.year.to_string(),
        ..ImportReport::default()
    };

    import_monsters(&ed, src, out, &mut report)?;
    import_spells(&ed, src, out, &mut report)?;
    import_classes(&ed, src, out, &mut report)?;
    import_species(&ed, src, out, &mut report)?;
    import_backgrounds(&ed, src, out, &mut report)?;
    import_feats(&ed, src, out, &mut report)?;
    import_items(&ed, src, out, &mut report)?;
    import_rules(&ed, src, out, &mut report)?;

    Ok(report)
}

// ---------------------------------------------------------------------------
// Pack emission
// ---------------------------------------------------------------------------

struct PackSpec {
    id: String,
    name: String,
    description: String,
    fields: Vec<(&'static str, Vec<Value>)>,
    entries: Vec<PackEntry>,
    summary: String,
}

fn emit(out: &Path, ed: &Edition, mut spec: PackSpec, report: &mut ImportReport) -> Result<()> {
    let mut map = Map::new();
    for (field, values) in spec.fields {
        if !values.is_empty() {
            map.insert(field.to_string(), Value::Array(values));
        }
    }
    let content: ContentFile = serde_json::from_value(Value::Object(map))
        .context("generated SRD content does not match the content schema")?;
    spec.entries
        .sort_by(|a, b| (a.kind.as_str(), a.id.as_str()).cmp(&(b.kind.as_str(), b.id.as_str())));
    let meta = PackMeta {
        id: spec.id.clone(),
        name: Some(spec.name),
        edition: ed.year.to_string(),
        source: Some(format!("{} ({UPSTREAM})", ed.label)),
        license: Some("CC-BY-4.0".to_string()),
        distribution: Distribution::Srd,
        schema_version: SCHEMA_VERSION,
        content_hash: None,
        created_at: None,
        description: Some(spec.description),
    };
    let mut pack = ContentPack::new(meta, content)?;
    if pack.entity_count() == 0 {
        report.gaps.push(format!(
            "{}: no entities imported (source missing or empty)",
            spec.id
        ));
        return Ok(());
    }
    pack.index = PackIndex {
        entries: spec.entries,
        images: Vec::new(),
    };
    pack.validate()?;

    let file = format!("{}.pack.json", spec.id);
    let text = serde_json::to_string_pretty(&pack)
        .with_context(|| format!("serialize content pack {}", spec.id))?;
    std::fs::write(out.join(&file), format!("{text}\n"))
        .with_context(|| format!("write content pack {}", out.join(&file).display()))?;
    report.packs.push(PackReport {
        id: spec.id,
        file,
        entities: pack.entity_count(),
        summary: spec.summary,
    });
    Ok(())
}

fn entry(id: &str, kind: &str, name: Option<&str>, section: &str) -> PackEntry {
    PackEntry {
        id: id.to_string(),
        kind: kind.to_string(),
        name: name.map(str::to_string),
        aliases: Vec::new(),
        page: None,
        section: Some(section.to_string()),
        refs: Vec::new(),
    }
}

fn domain(
    ed: &Edition,
    id: &str,
    name: Option<&str>,
    section: &str,
    tags: &[&str],
    text: String,
    data: Value,
) -> Value {
    json!({
        "id": id,
        "name": name,
        "source": format!("{} ({UPSTREAM})", ed.label),
        "section": section,
        "tags": tags,
        "text": text,
        "data": data,
    })
}

fn with_refs(mut value: Value, refs: &[&str]) -> Value {
    if !refs.is_empty() {
        value["refs"] = json!(refs);
    }
    value
}

// ---------------------------------------------------------------------------
// Source reading
// ---------------------------------------------------------------------------

fn read_array(dir: &Path, name: &str) -> Result<Option<Vec<Value>>> {
    let path = dir.join(format!("5e-SRD-{name}.json"));
    if !path.is_file() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("read SRD source {}", path.display()))?;
    let value: Value = serde_json::from_str(&text)
        .with_context(|| format!("parse SRD source {}", path.display()))?;
    let Value::Array(items) = value else {
        bail!("SRD source {} is not a JSON array", path.display());
    };
    Ok(Some(items))
}

fn require_array(dir: &Path, name: &str, report: &mut ImportReport) -> Result<Vec<Value>> {
    match read_array(dir, name)? {
        Some(items) => Ok(items),
        None => {
            report.gaps.push(format!("{name}.json is missing"));
            Ok(Vec::new())
        }
    }
}

fn id_of(value: &Value) -> Option<&str> {
    value.get("index").and_then(Value::as_str)
}

fn name_of(value: &Value) -> Option<&str> {
    value.get("name").and_then(Value::as_str)
}

fn sort_values(values: &mut [Value]) {
    values.sort_by(|a, b| {
        a.get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .cmp(b.get("id").and_then(Value::as_str).unwrap_or(""))
    });
}

/// Removes the narrative fields that were already rendered into `text`.
fn without(value: &Value, keys: &[&str]) -> Value {
    let mut map = value.as_object().cloned().unwrap_or_default();
    for key in keys {
        map.remove(*key);
    }
    Value::Object(map)
}

fn narrative(value: &Value, keys: &[&str]) -> String {
    let mut blocks = Vec::new();
    for key in keys {
        for block in text_blocks(value.get(*key)) {
            if !block.trim().is_empty() {
                blocks.push(block);
            }
        }
    }
    blocks.join("\n\n")
}

fn names_of(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| {
            item.get("name")
                .and_then(Value::as_str)
                .or_else(|| item.as_str())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn scalar(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn level_label(value: Option<&Value>) -> String {
    match value {
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Object(map)) => map
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        _ => String::new(),
    }
}

fn damage_note(value: Option<&Value>) -> String {
    let Some(damage) = value else {
        return String::new();
    };
    let dice = damage
        .get("damage_dice")
        .and_then(Value::as_str)
        .unwrap_or("");
    let kind = damage
        .pointer("/damage_type/index")
        .and_then(Value::as_str)
        .unwrap_or("");
    if dice.is_empty() && kind.is_empty() {
        String::new()
    } else if kind.is_empty() {
        dice.to_string()
    } else if dice.is_empty() {
        kind.to_string()
    } else {
        format!("{dice} {kind}")
    }
}

// ---------------------------------------------------------------------------
// Monsters
// ---------------------------------------------------------------------------

fn import_monsters(ed: &Edition, src: &Path, out: &Path, report: &mut ImportReport) -> Result<()> {
    let items = require_array(src, "Monsters", report)?;
    let mut values = Vec::new();
    let mut entries = Vec::new();
    let mut skipped = Vec::new();
    for item in &items {
        match srd::monster(item, ed.label) {
            Some(value) => {
                let id = value["id"].as_str().unwrap_or_default().to_string();
                let name = value["name"].as_str().unwrap_or(&id).to_string();
                entries.push(entry(&id, "creature", Some(&name), "Monsters"));
                values.push(value);
            }
            None => skipped.push(id_of(item).unwrap_or("<no-index>").to_string()),
        }
    }
    sort_values(&mut values);
    if !skipped.is_empty() {
        report.gaps.push(format!(
            "monsters without a statblock: {}",
            skipped.join(", ")
        ));
    }
    let summary = format!("{} creatures", values.len());
    emit(
        out,
        ed,
        PackSpec {
            id: format!("srd-{}-monsters", pack_version(ed)),
            name: format!("{} Monsters", ed.label),
            description: format!("{} monsters from {}.", ed.label, UPSTREAM),
            fields: vec![("creatures", values)],
            entries,
            summary,
        },
        report,
    )
}

// ---------------------------------------------------------------------------
// Spells
// ---------------------------------------------------------------------------

fn import_spells(ed: &Edition, src: &Path, out: &Path, report: &mut ImportReport) -> Result<()> {
    let items = require_array(src, "Spells", report)?;
    let mut values = Vec::new();
    let mut entries = Vec::new();
    let mut skipped = Vec::new();
    for item in &items {
        match srd::spell(item, ed.label) {
            Some(value) => {
                let id = value["id"].as_str().unwrap_or_default().to_string();
                let name = value["name"].as_str().unwrap_or(&id).to_string();
                entries.push(entry(&id, "ability", Some(&name), "Spells"));
                values.push(value);
            }
            None => skipped.push(id_of(item).unwrap_or("<no-index>").to_string()),
        }
    }
    sort_values(&mut values);
    if !skipped.is_empty() {
        report
            .gaps
            .push(format!("spells without text: {}", skipped.join(", ")));
    }
    let summary = format!("{} spells", values.len());
    emit(
        out,
        ed,
        PackSpec {
            id: format!("srd-{}-spells", pack_version(ed)),
            name: format!("{} Spells", ed.label),
            description: format!("{} spells from {}.", ed.label, UPSTREAM),
            fields: vec![("abilities", values)],
            entries,
            summary,
        },
        report,
    )
}

// ---------------------------------------------------------------------------
// Classes, subclasses, features and level tables
// ---------------------------------------------------------------------------

fn import_classes(ed: &Edition, src: &Path, out: &Path, report: &mut ImportReport) -> Result<()> {
    let classes = require_array(src, "Classes", report)?;
    let subclasses = require_array(src, "Subclasses", report)?;
    let levels = require_array(src, "Levels", report)?;
    let features = require_array(src, "Features", report)?;
    if classes
        .iter()
        .all(|class| narrative(class, &["desc", "description"]).is_empty())
    {
        report.gaps.push(
            "class prose: upstream 5e-database has no class descriptions; mechanics, level tables and feature text are imported"
                .to_string(),
        );
    }

    let mut rows_by_class: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut rows_by_subclass: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for row in &levels {
        let subclass = row.pointer("/subclass/index").and_then(Value::as_str);
        if let Some(subclass) = subclass {
            rows_by_subclass
                .entry(subclass.to_string())
                .or_default()
                .push(row.clone());
            continue;
        }
        if let Some(class) = row.pointer("/class/index").and_then(Value::as_str) {
            rows_by_class
                .entry(class.to_string())
                .or_default()
                .push(row.clone());
        }
    }
    for rows in rows_by_class
        .values_mut()
        .chain(rows_by_subclass.values_mut())
    {
        rows.sort_by_key(|row| row.get("level").and_then(Value::as_i64).unwrap_or(0));
    }

    let mut class_values = Vec::new();
    let mut class_entries = Vec::new();
    let mut table_values = Vec::new();
    let mut table_entries = Vec::new();
    for class in &classes {
        let Some(id) = id_of(class) else { continue };
        let name = name_of(class).unwrap_or(id);
        let rows = rows_by_class.get(id).cloned().unwrap_or_default();
        let mut text = narrative(class, &["desc"]);
        if let Some(hit_die) = class.get("hit_die").and_then(Value::as_i64) {
            text.push_str(&format!("\n\nHit Die: d{hit_die}"));
        }
        let saves = names_of(class.get("saving_throws"));
        if !saves.is_empty() {
            text.push_str(&format!("\nSaving Throws: {saves}"));
        }
        let profs = names_of(class.get("proficiencies"));
        if !profs.is_empty() {
            text.push_str(&format!("\nProficiencies: {profs}"));
        }
        let primary = class
            .pointer("/primary_ability/desc")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !primary.is_empty() {
            text.push_str(&format!("\nPrimary Ability: {primary}"));
        }
        for row in &rows {
            let level = level_label(row.get("level"));
            let prof = scalar(row.get("prof_bonus"));
            let feats = names_of(row.get("features"));
            text.push_str(&format!("\nLevel {level} (prof +{prof}): {feats}"));
        }
        class_values.push(domain(
            ed,
            id,
            Some(name),
            "Classes",
            &["class", "srd"],
            text,
            without(class, &["desc"]),
        ));
        class_entries.push(entry(id, "class", Some(name), "Classes"));

        let mut table_text = String::new();
        for row in &rows {
            let level = level_label(row.get("level"));
            let prof = scalar(row.get("prof_bonus"));
            let feats = names_of(row.get("features"));
            table_text.push_str(&format!("Level {level} (prof +{prof}): {feats}\n"));
        }
        let table_id = format!("class-{id}-levels");
        let table_name = format!("{name} Levels");
        table_values.push(domain(
            ed,
            &table_id,
            Some(&table_name),
            "Classes",
            &["table", "class", "srd"],
            table_text,
            json!({"class": id, "rows": rows}),
        ));
        table_entries.push(entry(&table_id, "table", Some(&table_name), "Classes"));
    }

    let mut subclass_values = Vec::new();
    let mut subclass_entries = Vec::new();
    for subclass in &subclasses {
        let Some(id) = id_of(subclass) else {
            continue;
        };
        let name = name_of(subclass).unwrap_or(id);
        let class = subclass
            .pointer("/class/index")
            .and_then(Value::as_str)
            .unwrap_or("");
        let class_name = subclass
            .pointer("/class/name")
            .and_then(Value::as_str)
            .unwrap_or(class);
        let flavor = scalar(subclass.get("subclass_flavor"));
        let summary = scalar(subclass.get("summary"));
        let mut text = narrative(subclass, &["desc", "description"]);
        if !flavor.is_empty() {
            text.push_str(&format!("\n\nSubclass flavor: {flavor}"));
        }
        if !class_name.is_empty() {
            text.push_str(&format!("\nClass: {class_name}"));
        }
        if !summary.is_empty() && summary != "null" {
            text.push_str(&format!("\nSummary: {summary}"));
        }
        let rows = rows_by_subclass.get(id).cloned().unwrap_or_default();
        for row in &rows {
            let level = level_label(row.get("level"));
            let feats = names_of(row.get("features"));
            if !feats.is_empty() {
                text.push_str(&format!("\nLevel {level}: {feats}"));
            }
        }
        let mut data = without(subclass, &["desc", "description"]);
        if !rows.is_empty() {
            data["levels"] = json!(rows);
        }
        let refs: Vec<&str> = if class.is_empty() {
            Vec::new()
        } else {
            vec![class]
        };
        subclass_values.push(with_refs(
            domain(
                ed,
                id,
                Some(name),
                "Classes",
                &["subclass", "srd"],
                text,
                data,
            ),
            &refs,
        ));
        subclass_entries.push(entry(id, "subclass", Some(name), "Classes"));
    }

    let mut feature_values = Vec::new();
    let mut feature_entries = Vec::new();
    for feature in &features {
        let Some(id) = id_of(feature) else { continue };
        let name = name_of(feature).unwrap_or(id);
        let class = feature
            .pointer("/class/index")
            .and_then(Value::as_str)
            .unwrap_or("");
        let subclass = feature
            .pointer("/subclass/index")
            .and_then(Value::as_str)
            .unwrap_or("");
        let class_name = feature
            .pointer("/class/name")
            .and_then(Value::as_str)
            .unwrap_or("Features");
        let mut text = narrative(feature, &["desc", "description"]);
        let level = level_label(feature.get("level"));
        if !level.is_empty() {
            text.push_str(&format!("\n\nLevel: {level}"));
        }
        let prerequisites = names_of(feature.get("prerequisites"));
        if !prerequisites.is_empty() {
            text.push_str(&format!("\nPrerequisites: {prerequisites}"));
        }
        let refs: Vec<&str> = [class, subclass]
            .into_iter()
            .filter(|value| !value.is_empty())
            .collect();
        let tags = if subclass.is_empty() {
            vec!["feature", "class", "srd"]
        } else {
            vec!["feature", "subclass", "srd"]
        };
        feature_values.push(with_refs(
            domain(
                ed,
                id,
                Some(name),
                class_name,
                &tags,
                text,
                without(feature, &["desc", "description"]),
            ),
            &refs,
        ));
        feature_entries.push(entry(id, "rule-section", Some(name), class_name));
    }

    let summary = format!(
        "{} classes, {} subclasses, {} features, {} tables",
        class_values.len(),
        subclass_values.len(),
        feature_values.len(),
        table_values.len()
    );
    emit(
        out,
        ed,
        PackSpec {
            id: format!("srd-{}-classes", pack_version(ed)),
            name: format!("{} Classes", ed.label),
            description: format!(
                "{} classes, subclasses, features and level tables from {}.",
                ed.label, UPSTREAM
            ),
            fields: vec![
                ("classes", class_values),
                ("subclasses", subclass_values),
                ("rule_sections", feature_values),
                ("tables", table_values),
            ],
            entries: [
                class_entries,
                subclass_entries,
                feature_entries,
                table_entries,
            ]
            .concat(),
            summary,
        },
        report,
    )
}

// ---------------------------------------------------------------------------
// Species / races, subspecies / subraces, traits
// ---------------------------------------------------------------------------

fn import_species(ed: &Edition, src: &Path, out: &Path, report: &mut ImportReport) -> Result<()> {
    let (species_file, subspecies_file) = if ed.year == "2014" {
        ("Races", "Subraces")
    } else {
        ("Species", "Subspecies")
    };
    let species = require_array(src, species_file, report)?;
    let subspecies = require_array(src, subspecies_file, report)?;
    let traits = require_array(src, "Traits", report)?;

    let mut species_values = Vec::new();
    let mut species_entries = Vec::new();
    for item in &species {
        let Some(id) = id_of(item) else { continue };
        let name = name_of(item).unwrap_or(id);
        let mut text = narrative(
            item,
            &[
                "desc",
                "description",
                "age",
                "alignment",
                "size_description",
                "language_desc",
            ],
        );
        let speed = scalar(item.get("speed"));
        if !speed.is_empty() {
            text.push_str(&format!("\n\nSpeed: {speed}"));
        }
        let size = scalar(item.get("size"));
        if !size.is_empty() {
            text.push_str(&format!("\nSize: {size}"));
        }
        let kind = scalar(item.get("type"));
        if !kind.is_empty() {
            text.push_str(&format!("\nCreature Type: {kind}"));
        }
        let trait_names = names_of(item.get("traits"));
        if !trait_names.is_empty() {
            text.push_str(&format!("\nTraits: {trait_names}"));
        }
        species_values.push(domain(
            ed,
            id,
            Some(name),
            "Species",
            &["species", "srd"],
            text,
            without(
                item,
                &[
                    "desc",
                    "description",
                    "age",
                    "alignment",
                    "size_description",
                    "language_desc",
                ],
            ),
        ));
        species_entries.push(entry(id, "species", Some(name), "Species"));
    }

    let mut subspecies_values = Vec::new();
    let mut subspecies_entries = Vec::new();
    for item in &subspecies {
        let Some(id) = id_of(item) else { continue };
        let name = name_of(item).unwrap_or(id);
        let parent = if ed.year == "2014" {
            item.pointer("/race/index").and_then(Value::as_str)
        } else {
            item.pointer("/species/index").and_then(Value::as_str)
        }
        .unwrap_or("");
        let mut text = narrative(item, &["desc", "description"]);
        let trait_names = names_of(item.get("traits").or_else(|| item.get("racial_traits")));
        if !trait_names.is_empty() {
            text.push_str(&format!("\n\nTraits: {trait_names}"));
        }
        let refs: Vec<&str> = if parent.is_empty() {
            Vec::new()
        } else {
            vec![parent]
        };
        subspecies_values.push(with_refs(
            domain(
                ed,
                id,
                Some(name),
                "Species",
                &["subspecies", "srd"],
                text,
                without(item, &["desc", "description"]),
            ),
            &refs,
        ));
        subspecies_entries.push(entry(id, "species", Some(name), "Species"));
    }

    let mut trait_values = Vec::new();
    let mut trait_entries = Vec::new();
    for item in &traits {
        let Some(id) = id_of(item) else { continue };
        let name = name_of(item).unwrap_or(id);
        let mut text = narrative(item, &["desc", "description"]);
        let profs = names_of(item.get("proficiencies"));
        if !profs.is_empty() {
            text.push_str(&format!("\n\nProficiencies: {profs}"));
        }
        let refs: Vec<&str> = ["races", "subraces", "species", "subspecies"]
            .iter()
            .filter_map(|key| item.get(*key))
            .flat_map(|value| value.as_array().into_iter().flatten())
            .filter_map(|value| value.get("index").and_then(Value::as_str))
            .collect();
        trait_values.push(with_refs(
            domain(
                ed,
                id,
                Some(name),
                "Species",
                &["trait", "species", "srd"],
                text,
                without(item, &["desc", "description"]),
            ),
            &refs,
        ));
        trait_entries.push(entry(id, "rule-section", Some(name), "Species"));
    }

    let summary = format!(
        "{} species, {} subspecies, {} traits",
        species_values.len(),
        subspecies_values.len(),
        trait_values.len()
    );
    emit(
        out,
        ed,
        PackSpec {
            id: format!("srd-{}-species", pack_version(ed)),
            name: format!("{} Species", ed.label),
            description: format!(
                "{} species, subspecies and traits from {}.",
                ed.label, UPSTREAM
            ),
            fields: vec![
                ("species", [species_values, subspecies_values].concat()),
                ("rule_sections", trait_values),
            ],
            entries: [species_entries, subspecies_entries, trait_entries].concat(),
            summary,
        },
        report,
    )
}

// ---------------------------------------------------------------------------
// Backgrounds, feats, items, rules
// ---------------------------------------------------------------------------

fn import_backgrounds(
    ed: &Edition,
    src: &Path,
    out: &Path,
    report: &mut ImportReport,
) -> Result<()> {
    let items = require_array(src, "Backgrounds", report)?;
    let mut values = Vec::new();
    let mut entries = Vec::new();
    for item in &items {
        let Some(id) = id_of(item) else { continue };
        let name = name_of(item).unwrap_or(id);
        let mut text = narrative(item, &["desc", "description"]);
        let feat = scalar(item.pointer("/feat/name"));
        if !feat.is_empty() {
            text.push_str(&format!("\n\nFeat: {feat}"));
        }
        let profs = names_of(item.get("proficiencies"))
            + &names_of(item.get("skill_proficiencies"))
            + &names_of(item.get("tool_proficiencies"));
        if !profs.is_empty() {
            text.push_str(&format!("\nProficiencies: {profs}"));
        }
        let languages = names_of(item.get("languages"));
        if !languages.is_empty() {
            text.push_str(&format!("\nLanguages: {languages}"));
        }
        let feature = scalar(item.pointer("/feature/name"));
        let feature_desc = scalar(item.pointer("/feature/desc"));
        if !feature.is_empty() {
            text.push_str(&format!("\n\n{feature}. {feature_desc}"));
        }
        values.push(domain(
            ed,
            id,
            Some(name),
            "Backgrounds",
            &["background", "srd"],
            text,
            without(item, &["desc", "description"]),
        ));
        entries.push(entry(id, "background", Some(name), "Backgrounds"));
    }
    sort_values(&mut values);
    let summary = format!("{} backgrounds", values.len());
    emit(
        out,
        ed,
        PackSpec {
            id: format!("srd-{}-backgrounds", pack_version(ed)),
            name: format!("{} Backgrounds", ed.label),
            description: format!("{} backgrounds from {}.", ed.label, UPSTREAM),
            fields: vec![("backgrounds", values)],
            entries,
            summary,
        },
        report,
    )
}

fn import_feats(ed: &Edition, src: &Path, out: &Path, report: &mut ImportReport) -> Result<()> {
    let items = require_array(src, "Feats", report)?;
    let mut values = Vec::new();
    let mut entries = Vec::new();
    for item in &items {
        let Some(id) = id_of(item) else { continue };
        let name = name_of(item).unwrap_or(id);
        let mut text = narrative(item, &["desc", "description"]);
        let kind = scalar(item.get("type"));
        if !kind.is_empty() {
            text.push_str(&format!("\n\nType: {kind}"));
        }
        let prerequisites = item
            .get("prerequisites")
            .map(|value| names_of(Some(value)))
            .unwrap_or_default();
        if !prerequisites.is_empty() {
            text.push_str(&format!("\nPrerequisites: {prerequisites}"));
        }
        let repeatable = item
            .get("repeatable")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if repeatable {
            text.push_str("\nRepeatable.");
        }
        values.push(domain(
            ed,
            id,
            Some(name),
            "Feats",
            &["feat", "srd"],
            text,
            without(item, &["desc", "description"]),
        ));
        entries.push(entry(id, "feat", Some(name), "Feats"));
    }
    sort_values(&mut values);
    let summary = format!("{} feats", values.len());
    emit(
        out,
        ed,
        PackSpec {
            id: format!("srd-{}-feats", pack_version(ed)),
            name: format!("{} Feats", ed.label),
            description: format!("{} feats from {}.", ed.label, UPSTREAM),
            fields: vec![("feats", values)],
            entries,
            summary,
        },
        report,
    )
}

fn import_items(ed: &Edition, src: &Path, out: &Path, report: &mut ImportReport) -> Result<()> {
    let equipment = require_array(src, "Equipment", report)?;
    let magic = require_array(src, "Magic-Items", report)?;
    let poisons = read_array(src, "Poisons")?.unwrap_or_default();

    let mut values = Vec::new();
    let mut entries = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for item in &equipment {
        let Some(id) = id_of(item) else { continue };
        let name = name_of(item).unwrap_or(id);
        seen.insert(id.to_string());
        let categories = names_of(
            item.get("equipment_categories")
                .or_else(|| item.get("equipment_category")),
        );
        let mut text = narrative(item, &["desc", "description"]);
        if !categories.is_empty() {
            text.push_str(&format!("\n\nCategory: {categories}"));
        }
        let cost = item
            .get("cost")
            .map(|cost| {
                format!(
                    "{} {}",
                    scalar(cost.get("quantity")),
                    scalar(cost.get("unit"))
                )
            })
            .unwrap_or_default();
        if !cost.trim().is_empty() {
            text.push_str(&format!("\nCost: {}", cost.trim()));
        }
        let weight = scalar(item.get("weight"));
        if !weight.is_empty() {
            text.push_str(&format!("\nWeight: {weight}"));
        }
        let damage = damage_note(item.get("damage"));
        if !damage.is_empty() {
            text.push_str(&format!("\nDamage: {damage}"));
        }
        let ac = item
            .pointer("/armor_class/base")
            .and_then(Value::as_i64)
            .map(|base| base.to_string())
            .unwrap_or_default();
        if !ac.is_empty() {
            text.push_str(&format!("\nArmor Class: {ac}"));
        }
        let props = names_of(item.get("properties"));
        if !props.is_empty() {
            text.push_str(&format!("\nProperties: {props}"));
        }
        let contents = names_of(item.get("contents"));
        if !contents.is_empty() {
            text.push_str(&format!("\nContents: {contents}"));
        }
        values.push(domain(
            ed,
            id,
            Some(name),
            "Items",
            &["equipment", "srd"],
            text,
            without(item, &["desc", "description"]),
        ));
        entries.push(entry(id, "item", Some(name), "Items"));
    }
    for item in &magic {
        let Some(id) = id_of(item) else { continue };
        let name = name_of(item).unwrap_or(id);
        if !seen.insert(id.to_string()) {
            report.gaps.push(format!(
                "items: magic item `{id}` duplicates an equipment id; kept the equipment entry"
            ));
            continue;
        }
        let rarity = scalar(item.pointer("/rarity/name"));
        let mut text = narrative(item, &["desc", "description"]);
        if !rarity.is_empty() {
            text.push_str(&format!("\n\nRarity: {rarity}"));
        }
        let attunement = item
            .get("attunement")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || item.get("requires_attunement").is_some();
        if attunement {
            text.push_str("\nRequires attunement.");
        }
        let variants = names_of(item.get("variants"));
        if !variants.is_empty() {
            text.push_str(&format!("\nVariants: {variants}"));
        }
        values.push(domain(
            ed,
            id,
            Some(name),
            "Items",
            &["magic-item", "srd"],
            text,
            without(item, &["desc", "description"]),
        ));
        entries.push(entry(id, "item", Some(name), "Items"));
    }
    for item in &poisons {
        let Some(id) = id_of(item) else { continue };
        let name = name_of(item).unwrap_or(id);
        if !seen.insert(id.to_string()) {
            report.gaps.push(format!(
                "items: poison `{id}` duplicates an item id; skipped"
            ));
            continue;
        }
        let mut text = narrative(item, &["desc", "description"]);
        let kind = scalar(item.get("type"));
        if !kind.is_empty() {
            text.push_str(&format!("\n\nType: {kind}"));
        }
        let cost = scalar(item.get("cost"));
        if !cost.is_empty() {
            text.push_str(&format!("\nCost: {cost}"));
        }
        values.push(domain(
            ed,
            id,
            Some(name),
            "Items",
            &["poison", "srd"],
            text,
            without(item, &["desc", "description"]),
        ));
        entries.push(entry(id, "item", Some(name), "Items"));
    }
    sort_values(&mut values);
    let summary = format!(
        "{} items ({} equipment, {} magic, {} poisons)",
        values.len(),
        equipment.len(),
        magic.len(),
        poisons.len()
    );
    emit(
        out,
        ed,
        PackSpec {
            id: format!("srd-{}-items", pack_version(ed)),
            name: format!("{} Items", ed.label),
            description: format!(
                "{} equipment, magic items and poisons from {}.",
                ed.label, UPSTREAM
            ),
            fields: vec![("items", values)],
            entries,
            summary,
        },
        report,
    )
}

fn import_rules(ed: &Edition, src: &Path, out: &Path, report: &mut ImportReport) -> Result<()> {
    let rules = read_array(src, "Rules")?.unwrap_or_default();
    let sections = read_array(src, "Rule-Sections")?.unwrap_or_default();
    if rules.is_empty() && sections.is_empty() {
        report.gaps.push(
            "rules text: upstream 5e-database has no Rules/Rule-Sections dataset for this edition"
                .to_string(),
        );
        return Ok(());
    }
    let mut values = Vec::new();
    let mut entries = Vec::new();
    for (items, tag) in [(&rules, "rule"), (&sections, "rule-section")] {
        for item in items {
            let Some(id) = id_of(item) else { continue };
            let name = name_of(item).unwrap_or(id);
            let text = narrative(item, &["desc", "description"]);
            let tags: Vec<&str> = vec![tag, "srd"];
            values.push(domain(
                ed,
                id,
                Some(name),
                "Rules",
                &tags,
                text,
                without(item, &["desc", "description"]),
            ));
            entries.push(entry(id, "rule-section", Some(name), "Rules"));
        }
    }
    sort_values(&mut values);
    let summary = format!("{} rule sections", values.len());
    emit(
        out,
        ed,
        PackSpec {
            id: format!("srd-{}-rules", pack_version(ed)),
            name: format!("{} Rules", ed.label),
            description: format!("{} rules text from {}.", ed.label, UPSTREAM),
            fields: vec![("rule_sections", values)],
            entries,
            summary,
        },
        report,
    )
}

fn pack_version(ed: &Edition) -> &'static str {
    match ed.year {
        "2014" => "5.1",
        _ => "5.2.1",
    }
}

// ---------------------------------------------------------------------------
// Spell catalogue (#373 / OPT-6)
// ---------------------------------------------------------------------------
//
// The tracked spell packs were generated by `import` and then curated by hand
// (structured monster speeds, manual overlays, notes). Re-running `import`
// would overwrite that curation and, more importantly, would write the
// settlement `spell` block into every ability. This pipeline therefore reads
// the *existing* pack, attaches only the read-only `spell_catalog` block
// (#335 Option A) to each ability, leaves every other field byte-for-byte
// intact, recomputes `content_hash`, and validates before writing. It is
// deterministic: upstream ids, class lists and dice tables are ordered via
// BTreeMap/BTreeSet, and the pack is serialized from the typed structs.

/// Basic catalogue fields reported per edition. The >=95% acceptance
/// threshold applies to the minimum coverage across these fields.
pub const CATALOG_FIELDS: [&str; 8] = [
    "level",
    "school",
    "casting_time",
    "components",
    "ritual",
    "range_text",
    "duration_text",
    "classes",
];

/// Deterministic, sorted report of one catalogue run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatalogReport {
    pub edition: String,
    pub pack_id: String,
    pub total: usize,
    pub catalogued: usize,
    pub fields: BTreeMap<String, usize>,
    pub missing: BTreeMap<String, Vec<String>>,
    pub conservative_refusals: Vec<String>,
    pub dice_tables: usize,
    pub source: String,
}

impl CatalogReport {
    /// Minimum coverage across the basic fields, in percent.
    pub fn basic_coverage(&self) -> f64 {
        if self.total == 0 {
            return 0.0;
        }
        let min = CATALOG_FIELDS
            .iter()
            .map(|field| self.fields.get(*field).copied().unwrap_or(0))
            .min()
            .unwrap_or(0);
        min as f64 * 100.0 / self.total as f64
    }

    /// Stable, human-readable lines for the CLI / evidence matrix.
    pub fn lines(&self) -> Vec<String> {
        let pct = |count: usize| -> f64 {
            if self.total == 0 {
                0.0
            } else {
                count as f64 * 100.0 / self.total as f64
            }
        };
        let mut lines = vec![format!(
            "catalog {} ({}): {} spells, {} catalogued ({:.1}%)",
            self.pack_id,
            self.edition,
            self.total,
            self.catalogued,
            pct(self.catalogued)
        )];
        for field in CATALOG_FIELDS {
            let count = self.fields.get(field).copied().unwrap_or(0);
            lines.push(format!(
                "  {field}: {count}/{} ({:.1}%)",
                self.total,
                pct(count)
            ));
        }
        let concentration = self.fields.get("concentration").copied().unwrap_or(0);
        lines.push(format!(
            "  concentration (ability field, verified): {concentration}/{} ({:.1}%)",
            self.total,
            pct(concentration)
        ));
        lines.push(format!(
            "  dice_table: {}/{} ({:.1}%)",
            self.dice_tables,
            self.total,
            pct(self.dice_tables)
        ));
        lines.push(format!(
            "  basic_field_coverage: {:.1}% (threshold 95%)",
            self.basic_coverage()
        ));
        for field in CATALOG_FIELDS
            .iter()
            .chain(std::iter::once(&"concentration"))
        {
            let ids = self.missing.get(*field).cloned().unwrap_or_default();
            if ids.is_empty() {
                lines.push(format!("  missing.{field}: (none)"));
            } else {
                lines.push(format!(
                    "  missing.{field}: {} [{}]",
                    ids.len(),
                    ids.join(", ")
                ));
            }
        }
        let upstream = self
            .missing
            .get("upstream_entry")
            .cloned()
            .unwrap_or_default();
        if upstream.is_empty() {
            lines.push("  missing.upstream_entry: (none)".to_string());
        } else {
            lines.push(format!(
                "  missing.upstream_entry: {} [{}]",
                upstream.len(),
                upstream.join(", ")
            ));
        }
        lines.push(format!(
            "  conservative_refusals: {} [{}]",
            self.conservative_refusals.len(),
            self.conservative_refusals.join(", ")
        ));
        lines.push(format!("  source: {}", self.source));
        lines
    }
}

/// Attaches read-only `spell_catalog` metadata to every spell in an existing
/// pack. `src` is the 5e-database directory holding `5e-SRD-Spells.json`,
/// `pack` is the concrete `<pack-id>.pack.json` file. With `dry_run: true` the
/// report is produced without writing. Running twice produces identical bytes.
pub fn catalog_spells(
    edition: &str,
    src: &Path,
    pack: &Path,
    dry_run: bool,
) -> Result<CatalogReport> {
    let ed = edition_config(edition)?;
    let items = read_array(src, "Spells")?.ok_or_else(|| {
        anyhow::anyhow!("SRD source `{}` has no 5e-SRD-Spells.json", src.display())
    })?;
    let mut upstream: BTreeMap<String, &Value> = BTreeMap::new();
    for item in &items {
        if let Some(id) = id_of(item) {
            upstream.insert(id.to_string(), item);
        }
    }

    let text = std::fs::read_to_string(pack)
        .with_context(|| format!("read content pack {}", pack.display()))?;
    let mut content_pack: ContentPack = serde_json::from_str(&text)
        .with_context(|| format!("parse content pack {}", pack.display()))?;
    content_pack
        .validate()
        .with_context(|| format!("validate content pack {}", pack.display()))?;

    let mut report = CatalogReport {
        edition: ed.year.to_string(),
        pack_id: content_pack.pack.id.clone(),
        source: format!("{} 5e-SRD-Spells.json ({UPSTREAM}, CC-BY-4.0)", ed.label),
        ..CatalogReport::default()
    };
    {
        let abilities =
            content_pack.content.abilities.as_mut().ok_or_else(|| {
                anyhow::anyhow!("pack {} carries no abilities", content_pack.pack.id)
            })?;
        report.total = abilities.len();
        for ability in abilities.iter_mut() {
            let Some(item) = upstream.get(&ability.id) else {
                report
                    .missing
                    .entry("upstream_entry".to_string())
                    .or_default()
                    .push(ability.id.clone());
                continue;
            };
            let (meta, present, refused, tables) = spell_catalog_meta(item, ed.label, ability);
            // Only the descriptive block is added; `spell` stays absent so
            // the engine keeps its pre-existing manual casting path.
            ability.spell_catalog = Some(meta);
            report.catalogued += 1;
            for field in CATALOG_FIELDS
                .iter()
                .chain(std::iter::once(&"concentration"))
            {
                if present.contains(*field) {
                    *report.fields.entry((*field).to_string()).or_insert(0) += 1;
                } else {
                    report
                        .missing
                        .entry((*field).to_string())
                        .or_default()
                        .push(ability.id.clone());
                }
            }
            if refused {
                report.conservative_refusals.push(ability.id.clone());
            }
            report.dice_tables += tables;
        }
    }

    content_pack.pack.content_hash = Some(content_hash(&content_pack.content)?);
    content_pack.validate()?;
    if !dry_run {
        let output = serde_json::to_string_pretty(&content_pack)
            .with_context(|| format!("serialize content pack {}", content_pack.pack.id))?;
        std::fs::write(pack, format!("{output}\n"))
            .with_context(|| format!("write content pack {}", pack.display()))?;
    }
    Ok(report)
}

/// Builds one `SpellMeta` plus the set of fields that were actually resolved.
/// A `refused` flag marks a spell whose dice progression could not be safely
/// modelled; its SRD prose stays in `Ability.manual` with the original source.
fn spell_catalog_meta(
    item: &Value,
    label: &str,
    ability: &Ability,
) -> (SpellMeta, BTreeSet<&'static str>, bool, usize) {
    let mut present: BTreeSet<&'static str> = BTreeSet::new();
    let level = item
        .get("level")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(9) as u8;
    if item.get("level").is_some() {
        present.insert("level");
    }
    let school = item
        .pointer("/school/index")
        .and_then(Value::as_str)
        .and_then(catalog_school);
    if school.is_some() {
        present.insert("school");
    }
    let casting_text = item
        .get("casting_time")
        .and_then(Value::as_str)
        .unwrap_or("");
    let casting_time = catalog_casting_time(casting_text);
    if !casting_text.trim().is_empty() {
        present.insert("casting_time");
    }
    let components = catalog_components(item);
    if item.get("components").is_some() {
        present.insert("components");
    }
    let ritual = item.get("ritual").and_then(Value::as_bool).unwrap_or(false);
    if item.get("ritual").is_some() {
        present.insert("ritual");
    }
    let range_text = catalog_text(item, "range");
    if range_text.is_some() {
        present.insert("range_text");
    }
    let duration_text = catalog_text(item, "duration");
    if duration_text.is_some() {
        present.insert("duration_text");
    }
    let classes = catalog_classes(item);
    if item.get("classes").is_some() {
        present.insert("classes");
    }
    // Concentration lives on the Ability (the importer already wrote it from
    // the same upstream field); the catalogue verifies it, never rewrites it.
    let upstream_concentration = item.get("concentration").and_then(Value::as_bool);
    if upstream_concentration == Some(ability.concentration) {
        present.insert("concentration");
    }
    let (upcast, cantrip_scaling, refused, tables) = catalog_dice_tables(item, label, level);
    let meta = SpellMeta {
        level,
        school,
        casting_time,
        components,
        ritual,
        range_text,
        duration_text,
        upcast,
        cantrip_scaling,
        classes,
    };
    (meta, present, refused, tables)
}

fn catalog_school(index: &str) -> Option<SpellSchool> {
    Some(match index {
        "abjuration" => SpellSchool::Abjuration,
        "conjuration" => SpellSchool::Conjuration,
        "divination" => SpellSchool::Divination,
        "enchantment" => SpellSchool::Enchantment,
        "evocation" => SpellSchool::Evocation,
        "illusion" => SpellSchool::Illusion,
        "necromancy" => SpellSchool::Necromancy,
        "transmutation" => SpellSchool::Transmutation,
        _ => return None,
    })
}

fn catalog_text(item: &Value, key: &str) -> Option<String> {
    item.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn catalog_classes(item: &Value) -> Vec<String> {
    let mut classes = BTreeSet::new();
    if let Some(list) = item.get("classes").and_then(Value::as_array) {
        for entry in list {
            let index = entry
                .get("index")
                .and_then(Value::as_str)
                .or_else(|| entry.as_str());
            if let Some(index) = index.filter(|value| !value.is_empty()) {
                classes.insert(index.to_string());
            }
        }
    }
    classes.into_iter().collect()
}

fn catalog_components(item: &Value) -> SpellComponents {
    let list = item.get("components").and_then(Value::as_array);
    let has = |letter: &str| {
        list.into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|component| component.eq_ignore_ascii_case(letter))
    };
    let has_material = has("M");
    let mut components = SpellComponents {
        verbal: has("V"),
        somatic: has("S"),
        material: None,
    };
    let text = item
        .get("material")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if !text.is_empty() {
        components.material = Some(MaterialComponent {
            text: text.to_string(),
            cost_gp: material_cost_gp(text),
            consumed: text.to_lowercase().contains("consum"),
        });
    } else if has_material {
        components.material = Some(MaterialComponent {
            text: String::new(),
            cost_gp: None,
            consumed: false,
        });
    }
    components
}

/// Cheapest gp price mentioned in a material text. Handles `250 gp`,
/// `1,000 gp`, `25gp` and the 2024 `25+ GP` spelling; the minimum keeps the
/// gate conservative when several components are priced.
fn material_cost_gp(text: &str) -> Option<u32> {
    let lower = text.to_lowercase();
    let bytes = lower.as_bytes();
    let mut best: Option<u32> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b',') {
            i += 1;
        }
        let digits: String = lower[start..i]
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        let mut j = i;
        while j < bytes.len() && (bytes[j].is_ascii_whitespace() || bytes[j] == b'+') {
            j += 1;
        }
        if lower[j..].starts_with("gp") {
            if let Ok(value) = digits.parse::<u32>() {
                best = Some(best.map_or(value, |current| current.min(value)));
            }
        }
        i = j.max(start + 1);
    }
    best
}

/// Parses a casting-time phrase into a structured unit. Long 2024 phrases
/// (`Reaction, which you take ...`) keep their leading unit; a phrase that
/// offers two different durations collapses to `special`.
fn catalog_casting_time(text: &str) -> CastingTime {
    let lower = text.trim().to_lowercase();
    if lower.contains(" or ") && (lower.contains("hour") || lower.contains("minute")) {
        return CastingTime {
            amount: None,
            unit: CastingUnit::Special,
        };
    }
    let unit = if lower.contains("bonus action") {
        Some((1, CastingUnit::BonusAction))
    } else if lower.contains("reaction") {
        Some((1, CastingUnit::Reaction))
    } else if lower.contains("action") {
        Some((1, CastingUnit::Action))
    } else {
        None
    };
    if let Some((amount, unit)) = unit {
        return CastingTime {
            amount: Some(amount),
            unit,
        };
    }
    let mut words = lower.split_whitespace();
    if let Some(first) = words.next() {
        if let Ok(amount) = first.parse::<u32>() {
            if let Some(word) = words.next() {
                if word.starts_with("minute") {
                    return CastingTime {
                        amount: Some(amount),
                        unit: CastingUnit::Minute,
                    };
                }
                if word.starts_with("hour") {
                    return CastingTime {
                        amount: Some(amount),
                        unit: CastingUnit::Hour,
                    };
                }
            }
        }
    }
    CastingTime {
        amount: None,
        unit: CastingUnit::Special,
    }
}

/// Reads the main damage/heal dice progression when it can be modelled
/// unambiguously. Multiple damage entries, mixed damage+heal tables,
/// incomplete cantrip tiers, out-of-range slot keys and 2024 cantrips that
/// only expose a slot-level `0` entry are all refused conservatively: no
/// `upcast` / `cantrip_scaling` block is written, so the spell stays manual
/// with its original SRD prose in `Ability.manual` / `Ability.source`.
fn catalog_dice_tables(
    item: &Value,
    label: &str,
    level: u8,
) -> (Option<UpcastSpec>, Option<CantripScaling>, bool, usize) {
    let entries: Vec<&Value> = match item.get("damage") {
        Some(Value::Array(list)) => list.iter().collect(),
        Some(value) if value.is_object() => vec![value],
        _ => Vec::new(),
    };
    // Multiple damage entries are not one main dice progression.
    if entries.len() > 1 {
        return (None, None, true, 0);
    }
    let progression = narrative(item, &["higher_level"]);
    let text = if progression.trim().is_empty() {
        format!("{label} dice progression, generated from 5e-database.")
    } else {
        progression
    };
    let heal = item.get("heal_at_slot_level").and_then(Value::as_object);

    if level == 0 {
        let slot_table = entries
            .first()
            .and_then(|entry| entry.get("damage_at_slot_level"));
        let character_table = entries
            .first()
            .and_then(|entry| entry.get("damage_at_character_level"))
            .and_then(Value::as_object);
        let Some(character_table) = character_table else {
            // 2024 cantrips only carry a slot-level "0" entry; the character
            // level tiers live in prose, so no safe table can be derived.
            return (None, None, slot_table.is_some(), 0);
        };
        let mut dice = BTreeMap::new();
        for key in [5u8, 11, 17] {
            let Some(expression) = character_table
                .get(&key.to_string())
                .and_then(Value::as_str)
            else {
                return (None, None, true, 0);
            };
            dice.insert(key, expression.trim().to_string());
        }
        return (
            None,
            Some(CantripScaling {
                text,
                dice_by_character_level: dice,
                attacks_by_character_level: BTreeMap::new(),
                range_by_character_level: BTreeMap::new(),
            }),
            false,
            1,
        );
    }

    let damage_table = entries
        .first()
        .and_then(|entry| entry.get("damage_at_slot_level"))
        .and_then(Value::as_object);
    if damage_table.is_some() && heal.is_some() {
        return (None, None, true, 0);
    }
    let Some(table) = damage_table.or(heal) else {
        return (None, None, false, 0);
    };
    let mut dice = BTreeMap::new();
    for (key, value) in table {
        let Ok(slot) = key.parse::<u8>() else {
            return (None, None, true, 0);
        };
        if slot < level || slot > 9 {
            return (None, None, true, 0);
        }
        let Some(expression) = value.as_str() else {
            return (None, None, true, 0);
        };
        dice.insert(slot, expression.trim().to_string());
    }
    if dice.is_empty() {
        return (None, None, true, 0);
    }
    (
        Some(UpcastSpec {
            text,
            dice_by_level: dice,
            dice_unchanged: false,
            extra_targets_per_level: None,
            extra_radius_ft_per_level: None,
        }),
        None,
        false,
        1,
    )
}
