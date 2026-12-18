use crate::migrate::check_id;
use crate::progress;
use combat_sim::state::STATE_SUFFIX;
use serde::de::IgnoredAny;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// Known scene/encounter ids
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub(super) struct KnownIds {
    pub(super) scenes: BTreeSet<String>,
    /// Scene display name -> id, for resolving the free-text `progress.scene`
    /// label to a content id.
    scene_names: BTreeMap<String, String>,
    /// Encounter id -> linked scene id, when the content declares one.
    pub(super) encounters: BTreeMap<String, Option<String>>,
}

impl KnownIds {
    pub(super) fn scene_for_label(&self, label: &str) -> String {
        if let Some(id) = self.scene_names.get(label) {
            return id.clone();
        }
        if self.scenes.contains(label) {
            return label.to_string();
        }
        label.to_string()
    }
}

#[derive(Debug, Default, Deserialize)]
struct CombatStateMeta {
    /// Only `scene.id` is kept; every other state field is ignored.
    #[serde(default)]
    scene: Option<StateSceneMeta>,
    #[serde(default)]
    encounter_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct StateSceneMeta {
    #[serde(default)]
    id: Option<String>,
}

/// The only fields read from adventure `combat/` files. Unknown fields
/// (descriptions, member blocks, notes, logs, ...) are consumed but never
/// retained. The `IgnoredAny` markers keep only the presence of the fields
/// needed to tell a single-item scene from a single-item encounter.
#[derive(Debug, Default, Deserialize)]
struct AdventureCombatMeta {
    #[serde(default)]
    scenes: Vec<SceneMeta>,
    #[serde(default)]
    encounters: Vec<EncounterMeta>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    scene: Option<String>,
    #[serde(default)]
    members: Option<IgnoredAny>,
    #[serde(default)]
    zones: Option<IgnoredAny>,
    #[serde(default)]
    mode: Option<IgnoredAny>,
    #[serde(default)]
    light: Option<IgnoredAny>,
}

#[derive(Debug, Default, Deserialize)]
struct SceneMeta {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct EncounterMeta {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    scene: Option<String>,
}

pub(super) fn known_ids(save_dir: &Path) -> KnownIds {
    let mut known = KnownIds::default();
    if let Some(scene) = progress::scene(save_dir) {
        // The free-text scene label doubles as an id only when it is a valid
        // one; otherwise it can still be resolved through a content name.
        if check_id("场景", &scene).is_ok() {
            known.scenes.insert(scene);
        }
    }
    // Live encounter state files carry the scene id and encounter name. The
    // typed metadata structs read only those two values; the rest of the
    // state file is never materialized as a generic value tree.
    //
    // The id a DM can pass to `--encounter` is the state name used with
    // `combat-sim --state <name>` (the `<name>` in `<name>.state.json`), not
    // the display name inside it: `combat-sim ... quick` writes a display
    // name like "Quick encounter", which is not a legal id. A display name
    // that is itself a legal id stays as an alias so old saves keep working.
    if let Ok(rd) = fs::read_dir(save_dir.join("combat")) {
        let mut files: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with(STATE_SUFFIX))
            })
            .collect();
        files.sort();
        for file in files {
            let state_name = file
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(STATE_SUFFIX));
            let Ok(handle) = fs::File::open(&file) else {
                continue;
            };
            let Ok(meta) = serde_json::from_reader::<_, CombatStateMeta>(BufReader::new(handle))
            else {
                continue;
            };
            let scene_id = meta.scene.as_ref().and_then(|scene| scene.id.clone());
            if let Some(id) = &scene_id {
                known.scenes.insert(id.clone());
            }
            if let Some(id) = state_name.filter(|id| check_id("遭遇", id).is_ok()) {
                known.encounters.insert(id.to_string(), scene_id.clone());
            }
            if let Some(name) = &meta.encounter_name {
                if check_id("遭遇", name).is_ok() {
                    // Never let an alias overwrite a state name registered
                    // above; BTreeMap iteration order is stable for display.
                    known
                        .encounters
                        .entry(name.clone())
                        .or_insert_with(|| scene_id.clone());
                }
            }
        }
    }
    // Adventure combat data named by the save's campaign manifest.
    for dir in adventure_dirs(save_dir) {
        scan_dir(&dir, &mut known);
    }
    known
}

fn adventure_dirs(save_dir: &Path) -> Vec<PathBuf> {
    let combat = save_dir.join("combat");
    let Ok(text) = fs::read_to_string(combat.join("campaign.yaml")) else {
        return Vec::new();
    };
    for line in text.lines() {
        let Some(rest) = line.trim_start().strip_prefix("adventures:") else {
            continue;
        };
        let rest = rest
            .split('#')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches(['[', ']']);
        return rest
            .split(',')
            .map(|s| s.trim().trim_matches(['"', '\'']).to_string())
            .filter(|s| !s.is_empty())
            .map(|s| {
                let p = PathBuf::from(&s);
                if p.is_absolute() {
                    p
                } else {
                    combat.join(p)
                }
            })
            .collect();
    }
    Vec::new()
}

fn scan_dir(dir: &Path, known: &mut KnownIds) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            scan_dir(&path, known);
        } else if path
            .extension()
            .is_some_and(|x| matches!(x.to_str(), Some("yaml" | "yml" | "json")))
        {
            let Ok(handle) = fs::File::open(&path) else {
                continue;
            };
            let Ok(meta) =
                serde_norway::from_reader::<_, AdventureCombatMeta>(BufReader::new(handle))
            else {
                continue;
            };
            apply_adventure_meta(&meta, known);
        }
    }
}

fn apply_adventure_meta(meta: &AdventureCombatMeta, known: &mut KnownIds) {
    for scene in &meta.scenes {
        let Some(id) = &scene.id else {
            continue;
        };
        known.scenes.insert(id.clone());
        if let Some(name) = &scene.name {
            known.scene_names.insert(name.clone(), id.clone());
        }
    }
    for encounter in &meta.encounters {
        let Some(id) = &encounter.id else {
            continue;
        };
        known.encounters.insert(id.clone(), encounter.scene.clone());
    }
    // Single-item files are accepted too (the loader reads them as one item).
    let Some(id) = &meta.id else {
        return;
    };
    if meta.members.is_some() {
        known.encounters.insert(id.clone(), meta.scene.clone());
    } else if meta.zones.is_some() || meta.mode.is_some() || meta.light.is_some() {
        known.scenes.insert(id.clone());
        if let Some(name) = &meta.name {
            known.scene_names.insert(name.clone(), id.clone());
        }
    }
}
