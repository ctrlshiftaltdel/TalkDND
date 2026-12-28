//! Offline verification of bundled licensed asset archives and lockfiles.
//!
//! Standard-library only (0 third-party dependencies). Inspects every `.zip`
//! archive referenced by the lockfile against the path whitelist and ZIP
//! security constraints (zero forbidden files, symlinks, traversals, case
//! collisions, multi-disk, encryption, ZIP64, or LFH/CD mismatches), then runs
//! an isolated end-to-end check using matching-version `talkdnd` and
//! `combat-sim` binaries:
//!   1. `talkdnd asset install all --from-dir <dir>`
//!   2. `talkdnd asset verify --visual-report --json`
//!   3. `talkdnd library scan` & `library packs`
//!   4. `combat-sim content pack verify` (verifying non-empty FULL pack set)
//!   5. `combat-sim content check` for both `5e-full` and `5.5e-full`.

pub mod json;
pub mod visual;

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::repo_root;
use json::{parse_strict_json_str, sha256_hex, Json};

const EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
const CD_SIG: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
const LFH_SIG: [u8; 4] = [0x50, 0x4b, 0x03, 0x04];

pub const MAX_ZIP_ENTRIES: usize = 10_000;
pub const MAX_ZIP_UNCOMPRESSED_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GiB
pub const MAX_V2_ARCHIVE_BYTES: u64 = 50 * 1024 * 1024; // 50 MiB
pub const MAX_V1_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024; // 256 MiB

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct LockedBundleSpec {
    id: String,
    version: String,
    expected_filename: Option<String>,
    bytes: u64,
    sha256: String,
    has_v2_book: bool,
    has_2014_pack: bool,
    has_2024_pack: bool,
}

fn parse_lock_bundles(lock_text: &str) -> Result<Vec<LockedBundleSpec>, String> {
    let doc =
        parse_strict_json_str(lock_text).map_err(|e| format!("invalid assets-lock.json: {e}"))?;
    let obj = doc
        .as_obj()
        .ok_or_else(|| "assets-lock.json root must be object".to_string())?;
    let bundles = obj
        .get("bundles")
        .and_then(Json::as_arr)
        .ok_or_else(|| "assets-lock.json missing bundles array".to_string())?;

    let mut specs = Vec::with_capacity(bundles.len());
    for (idx, b) in bundles.iter().enumerate() {
        let bo = b
            .as_obj()
            .ok_or_else(|| format!("assets-lock.json bundles[{idx}] must be object"))?;
        let id = bo
            .get("id")
            .and_then(Json::as_str)
            .ok_or_else(|| format!("assets-lock.json bundles[{idx}] missing id"))?
            .to_string();
        let version = bo
            .get("version")
            .and_then(Json::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("assets-lock.json bundle `{id}` missing version"))?
            .to_string();
        let bytes = bo
            .get("bytes")
            .and_then(Json::as_i64)
            .filter(|&v| v > 0)
            .ok_or_else(|| format!("assets-lock.json bundle `{id}` invalid bytes"))?
            as u64;
        let sha256 = bo
            .get("sha256")
            .and_then(Json::as_str)
            .filter(|s| visual::is_valid_sha(s))
            .ok_or_else(|| format!("assets-lock.json bundle `{id}` invalid sha256"))?
            .to_string();
        let expected_filename = bo
            .get("url")
            .and_then(Json::as_str)
            .and_then(|u| u.rsplit('/').next())
            .filter(|s| s.ends_with(".zip"))
            .map(ToString::to_string);

        let mut has_v2_book = false;
        let mut has_2014_pack = false;
        let mut has_2024_pack = false;
        if let Some(books) = bo.get("books").and_then(Json::as_arr) {
            for bk in books {
                if let Some(bko) = bk.as_obj() {
                    if bko.get("manifest_schema").and_then(Json::as_i64) == Some(2) {
                        has_v2_book = true;
                    }
                    if let Some(pid) = bko.get("pack_id").and_then(Json::as_str) {
                        if pid.starts_with("full-2014-") {
                            has_2014_pack = true;
                        } else if pid.starts_with("full-2024-") {
                            has_2024_pack = true;
                        }
                    }
                }
            }
        }
        specs.push(LockedBundleSpec {
            id,
            version,
            expected_filename,
            bytes,
            sha256,
            has_v2_book,
            has_2014_pack,
            has_2024_pack,
        });
    }
    Ok(specs)
}

fn resolve_locked_zips(
    zip_dir: &Path,
    specs: &[LockedBundleSpec],
) -> Result<Vec<(PathBuf, bool)>, String> {
    let all_zips = collect_zips(zip_dir)?;
    let mut by_name: BTreeMap<String, PathBuf> = BTreeMap::new();
    for p in &all_zips {
        if let Some(n) = p.file_name().and_then(|x| x.to_str()) {
            by_name.insert(n.to_string(), p.clone());
        }
    }

    let mut matched = Vec::with_capacity(specs.len());
    for spec in specs {
        let mut found: Option<PathBuf> = None;
        if let Some(ref fname) = spec.expected_filename {
            if let Some(p) = by_name.get(fname) {
                found = Some(p.clone());
            }
        }
        if found.is_none() {
            // Exact byte-length + SHA-256 fallback (never substring matching)
            for p in &all_zips {
                let meta = fs::metadata(p).map_err(|e| format!("stat {}: {e}", p.display()))?;
                if meta.len() == spec.bytes {
                    let bytes = fs::read(p).map_err(|e| format!("read {}: {e}", p.display()))?;
                    if sha256_hex(&bytes) == spec.sha256 {
                        found = Some(p.clone());
                        break;
                    }
                }
            }
        }
        let zip_path = found.ok_or_else(|| {
            format!(
                "locked bundle `{}` archive not found in {}",
                spec.id,
                zip_dir.display()
            )
        })?;
        matched.push((zip_path, spec.has_v2_book));
    }
    Ok(matched)
}

pub fn run(args: &[String]) -> Result<u8, String> {
    let mut bundle_dir: Option<PathBuf> = None;
    let mut lock_override: Option<PathBuf> = None;
    let mut v1_lock_override: Option<PathBuf> = None;
    let mut writeoffs_override: Option<PathBuf> = None;
    let mut talk_bin: Option<PathBuf> = None;
    let mut combat_bin: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--lock" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing value for --lock".to_string())?;
                lock_override = Some(PathBuf::from(val));
            }
            "--v1-lock" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing value for --v1-lock".to_string())?;
                v1_lock_override = Some(PathBuf::from(val));
            }
            "--writeoffs" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing value for --writeoffs".to_string())?;
                writeoffs_override = Some(PathBuf::from(val));
            }
            "--talkdnd" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing value for --talkdnd".to_string())?;
                talk_bin = Some(PathBuf::from(val));
            }
            "--combat-sim" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| "missing value for --combat-sim".to_string())?;
                combat_bin = Some(PathBuf::from(val));
            }
            flag if flag.starts_with('-') => {
                return Err(format!(
                    "usage: talkdnd-dev verify-bundle <dir> [--lock <file>] [--v1-lock <file>] [--writeoffs <file>] [--talkdnd <bin>] [--combat-sim <bin>] (unknown flag `{flag}`)"
                ));
            }
            pos => {
                if bundle_dir.is_some() {
                    return Err("verify-bundle accepts only one <dir> argument".to_string());
                }
                bundle_dir = Some(PathBuf::from(pos));
            }
        }
        i += 1;
    }

    if writeoffs_override.is_some() && v1_lock_override.is_none() {
        return Err("--writeoffs requires --v1-lock".to_string());
    }

    let dir = bundle_dir.ok_or_else(|| {
        "usage: talkdnd-dev verify-bundle <dir> [--lock <file>] [--v1-lock <file>] [--writeoffs <file>] [--talkdnd <bin>] [--combat-sim <bin>]"
            .to_string()
    })?;
    if !dir.is_dir() {
        return Err(format!("bundle dir does not exist: {}", dir.display()));
    }

    let lock_path = match lock_override {
        Some(p) => p,
        None => discover_lockfile(&dir)?,
    };
    if !lock_path.is_file() {
        return Err(format!("lockfile not found: {}", lock_path.display()));
    }
    let lock_text =
        fs::read_to_string(&lock_path).map_err(|e| format!("read {}: {e}", lock_path.display()))?;
    let lock_specs = parse_lock_bundles(&lock_text)?;

    // Step 1: Audit .zip archives referenced by the lockfile, plus basic ZIP security
    // audit on any co-located non-locked .zip archives (R2-m2) without inflating report counts.
    let mut zip_dir = dir.clone();
    let mut zips = collect_zips(&zip_dir)?;
    if zips.is_empty() && dir.join("archives").is_dir() {
        zip_dir = dir.join("archives");
        zips = collect_zips(&zip_dir)?;
    }
    if zips.is_empty() {
        return Err(format!("no .zip archives found in {}", dir.display()));
    }

    let locked_zips = resolve_locked_zips(&zip_dir, &lock_specs)?;
    let locked_set: BTreeSet<PathBuf> = locked_zips.iter().map(|(p, _)| p.clone()).collect();
    let mut total_entries = 0usize;
    for (zip_path, is_v2) in &locked_zips {
        let cap = if *is_v2 {
            MAX_V2_ARCHIVE_BYTES
        } else {
            MAX_V1_ARCHIVE_BYTES
        };
        let count = audit_zip_whitelist_with_cap(zip_path, cap)?;
        total_entries += count;
        println!(
            "whitelist OK: {} ({count} entries)",
            zip_path.file_name().unwrap_or_default().to_string_lossy()
        );
    }
    let non_locked_checked = audit_non_locked_zips(&zip_dir, &locked_set)?;
    if non_locked_checked > 0 {
        println!("co-located non-locked zip security audit OK ({non_locked_checked} archive(s))");
    }

    // Step 2: Locate matching-version binaries
    let root = repo_root()?;
    let (talk, combat) = resolve_binaries(&root, talk_bin, combat_bin)?;
    verify_matching_versions(&talk, &combat)?;

    // Step 3: Build isolated play root
    let iso_root = env::temp_dir().join(format!("talkdnd-verify-bundle-{}", std::process::id()));
    let _ = fs::remove_dir_all(&iso_root);
    fs::create_dir_all(&iso_root).map_err(|e| format!("create {}: {e}", iso_root.display()))?;
    let _guard = TempDirGuard(iso_root.clone());

    seed_isolated_play_root(&root, &iso_root, &lock_path)?;

    // Step 4: Offline install & verify via talkdnd (--visual-report --json)
    run_checked(
        &talk,
        &[
            "--root",
            iso_root.to_str().unwrap_or_default(),
            "asset",
            "install",
            "all",
            "--from-dir",
            zip_dir.to_str().unwrap_or_default(),
        ],
        "talkdnd asset install all",
    )?;
    let verify_out = run_checked(
        &talk,
        &[
            "--root",
            iso_root.to_str().unwrap_or_default(),
            "asset",
            "verify",
            "--visual-report",
            "--json",
        ],
        "talkdnd asset verify --visual-report --json",
    )?;
    let verify_json = parse_strict_json_str(&verify_out)
        .map_err(|e| format!("talkdnd asset verify --visual-report --json invalid JSON: {e}"))?;
    let verify_obj = verify_json
        .as_obj()
        .ok_or_else(|| "asset verify output root must be object".to_string())?;
    if verify_obj.get("ok").and_then(Json::as_bool) != Some(true) {
        return Err("talkdnd asset verify --visual-report --json reported ok != true".to_string());
    }
    if verify_obj.get("incomplete_tx").and_then(Json::as_bool) != Some(false) {
        return Err("talkdnd asset verify reported incomplete_tx != false".to_string());
    }
    if verify_obj.get("visual_report").and_then(Json::as_bool) != Some(true) {
        return Err(
            "talkdnd asset verify --visual-report --json missing visual_report=true".to_string(),
        );
    }
    let reported_bundles = verify_obj
        .get("bundles")
        .and_then(Json::as_arr)
        .ok_or_else(|| "asset verify output missing bundles array".to_string())?;
    let expected_pairs: BTreeSet<(&str, &str)> = lock_specs
        .iter()
        .map(|s| (s.id.as_str(), s.version.as_str()))
        .collect();
    let mut actual_pairs: BTreeSet<(&str, &str)> = BTreeSet::new();
    for b in reported_bundles {
        let bo = b
            .as_obj()
            .ok_or_else(|| "asset verify bundle entry must be object".to_string())?;
        let bid = bo.get("id").and_then(Json::as_str).unwrap_or("");
        let bver = bo.get("version").and_then(Json::as_str).unwrap_or("");
        let installed = bo.get("installed").and_then(Json::as_bool) == Some(true);
        let status_ok = bo.get("status").and_then(Json::as_str) == Some("installed");
        let ok = bo.get("ok").and_then(Json::as_bool) == Some(true);
        if !installed || !status_ok || !ok {
            return Err(format!(
                "asset verify bundle `{bid}` ({bver}) not cleanly installed (installed={installed}, status_ok={status_ok}, ok={ok})"
            ));
        }
        if !actual_pairs.insert((bid, bver)) {
            return Err(format!(
                "asset verify returned duplicate bundle entry `{bid}` ({bver})"
            ));
        }
    }
    if reported_bundles.len() != expected_pairs.len() || actual_pairs != expected_pairs {
        return Err(format!(
            "asset verify bundles set mismatch: expected {expected_pairs:?}, got {actual_pairs:?}"
        ));
    }
    verify_isolated_v2_trees(&iso_root)?;
    if let Some(ref v1_lock_path) = v1_lock_override {
        if !v1_lock_path.is_file() {
            return Err(format!("v1 lockfile not found: {}", v1_lock_path.display()));
        }
        let v1_root =
            env::temp_dir().join(format!("talkdnd-verify-v1-base-{}", std::process::id()));
        let _ = fs::remove_dir_all(&v1_root);
        fs::create_dir_all(&v1_root).map_err(|e| format!("create {}: {e}", v1_root.display()))?;
        let _v1_guard = TempDirGuard(v1_root.clone());
        seed_isolated_play_root(&root, &v1_root, v1_lock_path)?;
        run_checked(
            &talk,
            &[
                "--root",
                v1_root.to_str().unwrap_or_default(),
                "asset",
                "install",
                "all",
                "--from-dir",
                zip_dir.to_str().unwrap_or_default(),
            ],
            "talkdnd asset install all (v1 baseline)",
        )?;
        let (reconciled_sources, preserved_public, audited_writeoffs) =
            reconcile_v1_baseline_trees_with_writeoffs(
                &v1_root,
                &iso_root,
                writeoffs_override.as_deref(),
            )?;
        println!(
            "v1 baseline reconciliation OK ({reconciled_sources} v1 sources reconciled, {audited_writeoffs} audited writeoffs, {preserved_public} public player IDs preserved)"
        );
    }
    println!("asset install + verify (--visual-report) OK");

    run_checked(
        &talk,
        &[
            "--root",
            iso_root.to_str().unwrap_or_default(),
            "library",
            "scan",
        ],
        "talkdnd library scan",
    )?;
    let packs_out = run_checked(
        &talk,
        &[
            "--root",
            iso_root.to_str().unwrap_or_default(),
            "library",
            "packs",
        ],
        "talkdnd library packs",
    )?;

    // Step 5: Verify dual-edition combat-sim pack verify (non-empty) & content check
    let has_2014_pack = lock_specs.iter().any(|s| s.has_2014_pack);
    let has_2024_pack = lock_specs.iter().any(|s| s.has_2024_pack);
    if has_2014_pack && !packs_out.contains("full-2014-") {
        return Err("library packs did not list unlocked 2014 pack".to_string());
    }
    if has_2024_pack && !packs_out.contains("full-2024-") {
        return Err("library packs did not list unlocked 2024 pack".to_string());
    }

    for (enabled, ruleset, date, expected_prefix) in [
        (has_2014_pack, "5e-full", "2099-06-01", "full-2014-"),
        (has_2024_pack, "5.5e-full", "2099-06-02", "full-2024-"),
    ] {
        if !enabled {
            continue;
        }
        let new_out = run_checked(
            &talk,
            &[
                "--root",
                iso_root.to_str().unwrap_or_default(),
                "new",
                "--ruleset",
                ruleset,
                "--scope",
                "0",
                "--date",
                date,
            ],
            &format!("talkdnd new --ruleset {ruleset}"),
        )?;
        let slot = new_out
            .lines()
            .find_map(|l| l.trim().strip_prefix("created Saves/"))
            .map(str::trim)
            .ok_or_else(|| format!("talkdnd new ({ruleset}) did not report save slot"))?;

        run_checked(
            &talk,
            &[
                "--root",
                iso_root.to_str().unwrap_or_default(),
                "--save",
                slot,
                "start",
                "--no-pdf2md",
            ],
            &format!("talkdnd start ({ruleset})"),
        )?;

        let campaign = iso_root
            .join("Saves")
            .join(slot)
            .join("combat")
            .join("campaign.yaml");
        let camp_str = campaign.to_str().unwrap_or_default();

        let pv_out = run_checked(
            &combat,
            &["--campaign", camp_str, "content", "pack", "verify"],
            &format!("combat-sim content pack verify ({ruleset})"),
        )?;
        if !pv_out.contains(expected_prefix) {
            return Err(format!(
                "combat-sim content pack verify ({ruleset}) did not load any `{expected_prefix}*` pack"
            ));
        }
        let cc_out = run_checked(
            &combat,
            &["--campaign", camp_str, "content", "check"],
            &format!("combat-sim content check ({ruleset})"),
        )?;
        if !cc_out.contains("content check: 0 error(s)") {
            return Err(format!(
                "combat-sim content check ({ruleset}) did not report 0 error(s)"
            ));
        }
        println!("combat-sim {ruleset} pack verify + content check OK");
    }

    // Step 6: Verify installed adventures with combat_coverage.status != "none"
    let adv_root = iso_root.join("Adventures");
    if adv_root.is_dir() {
        let mut adv_dirs: Vec<PathBuf> = fs::read_dir(&adv_root)
            .map_err(|e| format!("read {}: {e}", adv_root.display()))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        adv_dirs.sort();
        let mut adv_idx = 0u32;
        for adv_dir in adv_dirs {
            let manifest_path = adv_dir.join("book.manifest.json");
            if !manifest_path.is_file() {
                continue;
            }
            let manifest_text = fs::read_to_string(&manifest_path)
                .map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
            let manifest_doc = parse_strict_json_str(&manifest_text)
                .map_err(|e| format!("parse {}: {e}", manifest_path.display()))?;
            if manifest_doc
                .as_obj()
                .and_then(|o| o.get("schema_version"))
                .and_then(Json::as_i64)
                == Some(2)
            {
                visual::validate_any_v2_json(&manifest_doc).map_err(|f| {
                    format!(
                        "v2 manifest semantic validation failed for {}: {:?}",
                        manifest_path.display(),
                        f.errors
                    )
                })?;
            }
            let Some((status, editions)) = parse_adventure_combat_coverage(&manifest_text) else {
                continue;
            };
            if status.is_empty() || status == "none" {
                continue;
            }
            let slug = adv_dir
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| format!("invalid adventure dir name: {}", adv_dir.display()))?;
            let editions = if editions.is_empty() {
                vec!["2014".to_string()]
            } else {
                editions
            };
            for ed in editions {
                let ruleset = match ed.as_str() {
                    "2014" => {
                        if has_2014_pack {
                            "5e-full"
                        } else {
                            "5e-srd"
                        }
                    }
                    "2024" => {
                        if has_2024_pack {
                            "5.5e-full"
                        } else {
                            "5.5e-srd"
                        }
                    }
                    other => {
                        return Err(format!(
                            "unsupported combat_coverage edition `{other}` in adventure `{slug}`"
                        ));
                    }
                };
                adv_idx += 1;
                let date = format!("2099-07-{:02}", (adv_idx % 28) + 1);
                let new_out = run_checked(
                    &talk,
                    &[
                        "--root",
                        iso_root.to_str().unwrap_or_default(),
                        "new",
                        "--ruleset",
                        ruleset,
                        "--scope",
                        "0",
                        "--date",
                        &date,
                        "--adventure",
                        slug,
                    ],
                    &format!("talkdnd new --ruleset {ruleset} --adventure {slug}"),
                )?;
                let slot = new_out
                    .lines()
                    .find_map(|l| l.trim().strip_prefix("created Saves/"))
                    .map(str::trim)
                    .ok_or_else(|| format!("talkdnd new ({slug}) did not report save slot"))?;

                let start_out = run_checked(
                    &talk,
                    &[
                        "--root",
                        iso_root.to_str().unwrap_or_default(),
                        "--save",
                        slot,
                        "start",
                        "--no-pdf2md",
                    ],
                    &format!("talkdnd start ({slug}, {ruleset})"),
                )?;
                if start_out.contains("integrity:") {
                    return Err(format!(
                        "talkdnd start ({slug}, {ruleset}) reported unexpected integrity warning"
                    ));
                }

                let campaign = iso_root
                    .join("Saves")
                    .join(slot)
                    .join("combat")
                    .join("campaign.yaml");
                let camp_str = campaign.to_str().unwrap_or_default();
                let cc_out = run_checked(
                    &combat,
                    &["--campaign", camp_str, "content", "check"],
                    &format!("combat-sim content check ({slug}, {ruleset})"),
                )?;
                if !cc_out.contains("content check: 0 error(s)") {
                    return Err(format!(
                        "combat-sim content check ({slug}, {ruleset}) did not report 0 error(s)"
                    ));
                }
                println!(
                    "combat-sim adventure {slug} ({ruleset}, coverage={status}) content check OK"
                );
            }
        }
    }

    println!(
        "verify-bundle PASSED ({} archive(s), {total_entries} entries, lock={})",
        locked_zips.len(),
        lock_path.file_name().unwrap_or_default().to_string_lossy()
    );
    Ok(0)
}

fn collect_zips(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut zips = Vec::new();
    for entry in fs::read_dir(dir)
        .map_err(|e| format!("read {}: {e}", dir.display()))?
        .flatten()
    {
        let p = entry.path();
        if p.is_file()
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        {
            zips.push(p);
        }
    }
    zips.sort();
    Ok(zips)
}

fn discover_lockfile(dir: &Path) -> Result<PathBuf, String> {
    for candidate in ["assets-lock.json", "assets-lock.pilot.json"] {
        let p = dir.join(candidate);
        if p.is_file() {
            return Ok(p);
        }
    }
    let mut matches = Vec::new();
    for entry in fs::read_dir(dir)
        .map_err(|e| format!("read {}: {e}", dir.display()))?
        .flatten()
    {
        let p = entry.path();
        if p.is_file() {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("assets-lock") && name.ends_with(".json") {
                    matches.push(p);
                }
            }
        }
    }
    matches.sort();
    if matches.len() == 1 {
        Ok(matches.remove(0))
    } else {
        Err(format!(
            "could not uniquely identify assets-lock*.json in {} (pass --lock <path>)",
            dir.display()
        ))
    }
}

fn resolve_binaries(
    repo: &Path,
    talk_override: Option<PathBuf>,
    combat_override: Option<PathBuf>,
) -> Result<(PathBuf, PathBuf), String> {
    let suf = env::consts::EXE_SUFFIX;
    let find_one = |override_path: Option<PathBuf>,
                    env_key: &str,
                    name: &str|
     -> Result<PathBuf, String> {
        if let Some(p) = override_path {
            return if p.is_file() {
                Ok(p)
            } else {
                Err(format!("{name} not found at {}", p.display()))
            };
        }
        if let Some(v) = env::var_os(env_key) {
            let p = PathBuf::from(v);
            if p.is_file() {
                return Ok(p);
            }
        }
        let filename = format!("{name}{suf}");
        for candidate in [
            repo.join("target").join("debug").join(&filename),
            repo.join("target").join("release").join(&filename),
            repo.join("LetsPlay").join("bin").join(&filename),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
        Err(format!(
            "could not find `{filename}` in target/debug, target/release, or LetsPlay/bin; build with `cargo build --workspace` or pass --{name}"
        ))
    };

    let talk = find_one(talk_override, "TALKDND_BIN", "talkdnd")?;
    let combat = find_one(combat_override, "COMBAT_SIM_BIN", "combat-sim")?;
    Ok((talk, combat))
}

fn verify_matching_versions(talk: &Path, combat: &Path) -> Result<(), String> {
    let tv = run_checked(talk, &["--version"], "talkdnd --version")?;
    let cv = run_checked(combat, &["--version"], "combat-sim --version")?;
    let t_ver = tv
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("");
    let c_ver = cv
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("");
    if t_ver.is_empty() || t_ver != c_ver {
        return Err(format!(
            "binary version mismatch: talkdnd={t_ver:?} combat-sim={c_ver:?}"
        ));
    }
    Ok(())
}

fn seed_isolated_play_root(repo: &Path, iso: &Path, lock_path: &Path) -> Result<(), String> {
    let lp = repo.join("LetsPlay");
    fs::write(iso.join(".talkdnd-root"), "talkdnd\n")
        .map_err(|e| format!("write .talkdnd-root: {e}"))?;
    fs::copy(lock_path, iso.join("assets-lock.json")).map_err(|e| format!("copy lockfile: {e}"))?;
    fs::copy(lp.join("AGENTS.md"), iso.join("AGENTS.md"))
        .map_err(|e| format!("copy AGENTS.md: {e}"))?;

    copy_dir_recursive(
        &lp.join("Rules").join("combat"),
        &iso.join("Rules").join("combat"),
    )?;
    copy_dir_recursive(
        &lp.join("Rules").join("defaults"),
        &iso.join("Rules").join("defaults"),
    )?;

    let src_packs = lp.join("Rules").join("packs");
    let dst_packs = iso.join("Rules").join("packs");
    fs::create_dir_all(&dst_packs).map_err(|e| format!("create packs dir: {e}"))?;
    for entry in fs::read_dir(&src_packs)
        .map_err(|e| format!("read {}: {e}", src_packs.display()))?
        .flatten()
    {
        let p = entry.path();
        if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
            if name.starts_with("srd-") && name.ends_with(".pack.json") {
                fs::copy(&p, dst_packs.join(name)).map_err(|e| format!("copy {name}: {e}"))?;
            }
        }
    }

    fs::create_dir_all(iso.join("Saves")).map_err(|e| format!("create Saves: {e}"))?;
    let saves_readme = lp.join("Saves").join("README.md");
    if saves_readme.is_file() {
        fs::copy(&saves_readme, iso.join("Saves").join("README.md"))
            .map_err(|e| format!("copy Saves/README.md: {e}"))?;
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("create {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src)
        .map_err(|e| format!("read {}: {e}", src.display()))?
        .flatten()
    {
        let p = entry.path();
        let target = dst.join(entry.file_name());
        if p.is_dir() {
            copy_dir_recursive(&p, &target)?;
        } else if p.is_file() {
            fs::copy(&p, &target).map_err(|e| format!("copy {}: {e}", p.display()))?;
        }
    }
    Ok(())
}

/// Redacts sensitive paths and caps error output so licensed prose or local
/// home paths are never echoed in CI logs.
fn compute_v2_content_digest_std(book_dir: &Path) -> Result<String, String> {
    let index_dir = book_dir.join("index");
    let index_json = index_dir.join("index.json");
    if !index_json.is_file() {
        return Err(format!(
            "missing index/index.json in {}",
            book_dir.display()
        ));
    }
    let ij_bytes = fs::read(&index_json).map_err(|e| format!("read index/index.json: {e}"))?;
    let mut entries: Vec<(String, String)> =
        vec![("index/index.json".to_string(), sha256_hex(&ij_bytes))];
    let mut pages_files = Vec::new();
    for entry in fs::read_dir(&index_dir)
        .map_err(|e| format!("read index/: {e}"))?
        .flatten()
    {
        let p = entry.path();
        if p.is_file() {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.ends_with(".pages.md") {
                    pages_files.push((format!("index/{name}"), p));
                }
            }
        }
    }
    if pages_files.len() != 1 {
        return Err(format!(
            "v2 book requires exactly 1 index/*.pages.md file (found {})",
            pages_files.len()
        ));
    }
    let (rel, path) = pages_files.remove(0);
    let pbytes = fs::read(&path).map_err(|e| format!("read {rel}: {e}"))?;
    entries.push((rel, sha256_hex(&pbytes)));
    entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut buf = Vec::new();
    for (r, sha) in entries {
        buf.extend_from_slice(r.as_bytes());
        buf.push(0);
        buf.extend_from_slice(sha.as_bytes());
        buf.push(b'\n');
    }
    Ok(sha256_hex(&buf))
}

#[allow(clippy::too_many_arguments)]
fn compute_player_input_sha256_std(
    book_id: &str,
    asset_version: &str,
    asset_id: &str,
    asset_path: &str,
    image_ids: &[String],
    permit: &BTreeMap<String, Json>,
    img_paths_by_id: &BTreeMap<String, String>,
    files_sha: &BTreeMap<String, String>,
) -> Result<String, String> {
    let mut in_paths = BTreeSet::new();
    in_paths.insert(asset_path.to_string());
    for iid in image_ids {
        let img_path = img_paths_by_id
            .get(iid)
            .ok_or_else(|| format!("asset `{asset_id}` references unknown image `{iid}`"))?;
        in_paths.insert(img_path.clone());
    }
    let p_id = permit.get("id").and_then(Json::as_str).unwrap_or("");
    let p_fmt = permit.get("format").and_then(Json::as_str).unwrap_or("");
    let p_ren = permit.get("renderer").and_then(Json::as_str).unwrap_or("");
    let p_img = permit.get("image_id").and_then(Json::as_str).unwrap_or("");
    let mut buf = Vec::new();
    for field in [
        "talkdnd-player-1",
        book_id,
        asset_version,
        asset_id,
        p_id,
        p_fmt,
        p_ren,
        p_img,
    ] {
        visual::frame_bytes(&mut buf, field.as_bytes());
    }
    for p in &in_paths {
        let sha = files_sha
            .get(p)
            .ok_or_else(|| format!("input path `{p}` missing from manifest.files"))?;
        visual::frame_bytes(&mut buf, p.as_bytes());
        visual::frame_bytes(&mut buf, sha.as_bytes());
    }
    Ok(sha256_hex(&buf))
}

/// Walk installed Rules (2014 & 2024) and Adventures in `iso_root` and validate every
/// v2 `book.manifest.json`, its `content_digest`, `files` closure, referenced visual JSON
/// files, cross-file `(book_id, asset_id, page, kind)` bindings, `visual-prompts.json`
/// reverse no-orphan check, `cannot_replace_reason`/`layout_required`, `player.input_sha256`,
/// and cross-asset `external.{asset_id, node_id}` references (topology node OR map-25d room,
/// rejecting self-references).
fn verify_isolated_v2_trees(iso_root: &Path) -> Result<(), String> {
    let mut book_dirs = Vec::new();
    for base in [
        iso_root.join("Rules").join("2014"),
        iso_root.join("Rules").join("2024"),
        iso_root.join("Adventures"),
    ] {
        if !base.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&base)
            .map_err(|e| format!("read {}: {e}", base.display()))?
            .flatten()
        {
            let p = entry.path();
            if p.is_dir() && p.join("book.manifest.json").is_file() {
                book_dirs.push(p);
            }
        }
    }
    book_dirs.sort();
    for book_dir in book_dirs {
        let mpath = book_dir.join("book.manifest.json");
        let mbytes = fs::read(&mpath).map_err(|e| format!("read {}: {e}", mpath.display()))?;
        let mdoc = json::parse_strict_json_bytes(&mbytes)
            .map_err(|e| format!("parse {}: {e}", mpath.display()))?;
        let Some(mobj) = mdoc.as_obj() else {
            continue;
        };
        if mobj.get("schema_version").and_then(Json::as_i64) != Some(2) {
            continue;
        }
        visual::validate_any_v2_json(&mdoc).map_err(|f| {
            format!(
                "v2 manifest validation failed for {}: {:?}",
                mpath.display(),
                f.errors
            )
        })?;
        let manifest_id = mobj.get("id").and_then(Json::as_str).unwrap_or("");
        let asset_version = mobj
            .get("asset_version")
            .and_then(Json::as_str)
            .unwrap_or("");

        // Verify pure-std content_digest
        let exp_digest = mobj
            .get("content_digest")
            .and_then(Json::as_str)
            .unwrap_or("");
        let actual_digest = compute_v2_content_digest_std(&book_dir)?;
        if actual_digest != exp_digest {
            return Err(format!(
                "v2 content_digest mismatch in {} (expected {exp_digest}, got {actual_digest})",
                book_dir.display()
            ));
        }

        // Verify files closure on disk and collect sha256 map
        let mut files_sha: BTreeMap<String, String> = BTreeMap::new();
        if let Some(files) = mobj.get("files").and_then(Json::as_obj) {
            for (rel, entry) in files {
                let fp = book_dir.join(rel);
                let fbytes = fs::read(&fp).map_err(|e| {
                    format!("v2 file missing `{rel}` in {}: {e}", book_dir.display())
                })?;
                let eo = entry
                    .as_obj()
                    .ok_or_else(|| format!("files[{rel}] not object"))?;
                let exp_bytes = eo.get("bytes").and_then(Json::as_i64).unwrap_or(-1);
                let exp_sha = eo.get("sha256").and_then(Json::as_str).unwrap_or("");
                let actual_sha = sha256_hex(&fbytes);
                if fbytes.len() as i64 != exp_bytes || actual_sha != exp_sha {
                    return Err(format!(
                        "v2 file `{rel}` in {} failed size/sha256 check",
                        book_dir.display()
                    ));
                }
                files_sha.insert(rel.clone(), actual_sha);
            }
        }

        let mut img_paths_by_id: BTreeMap<String, String> = BTreeMap::new();
        if let Some(imgs) = mobj.get("images").and_then(Json::as_arr) {
            for im in imgs {
                if let Some(io) = im.as_obj() {
                    if let (Some(iid), Some(p)) = (
                        io.get("id").and_then(Json::as_str),
                        io.get("path").and_then(Json::as_str),
                    ) {
                        img_paths_by_id.insert(iid.to_string(), p.to_string());
                    }
                }
            }
        }

        // Cache parsed visual JSON docs by relative path so shared files (visual-prompts.json)
        // are still checked per asset!
        let mut parsed_docs: BTreeMap<String, Json> = BTreeMap::new();
        let mut prompt_asset_ids_by_path: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut map25d_rooms: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut topo_nodes: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut topo_externals: Vec<(String, String, String)> = Vec::new();

        if let Some(assets) = mobj.get("assets").and_then(Json::as_arr) {
            for a in assets {
                let Some(ao) = a.as_obj() else { continue };
                let aid = ao.get("id").and_then(Json::as_str).unwrap_or("");
                let apage = ao.get("page").and_then(Json::as_i64).unwrap_or(0);
                let akind = ao.get("kind").and_then(Json::as_str).unwrap_or("");
                let Some(rel) = ao.get("path").and_then(Json::as_str) else {
                    continue;
                };
                let image_ids: Vec<String> = ao
                    .get("image_ids")
                    .and_then(Json::as_arr)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Json::as_str)
                            .map(ToString::to_string)
                            .collect()
                    })
                    .unwrap_or_default();

                if !parsed_docs.contains_key(rel) {
                    let ap = book_dir.join(rel);
                    let abytes = fs::read(&ap)
                        .map_err(|e| format!("read v2 asset {}: {e}", ap.display()))?;
                    let adoc = json::parse_strict_json_bytes(&abytes)
                        .map_err(|e| format!("parse v2 asset `{rel}`: {e}"))?;
                    visual::validate_any_v2_json(&adoc).map_err(|f| {
                        format!("v2 asset `{rel}` validation failed: {:?}", f.errors)
                    })?;
                    parsed_docs.insert(rel.to_string(), adoc);
                }

                let aobj = parsed_docs[rel]
                    .as_obj()
                    .ok_or_else(|| format!("v2 asset `{rel}` root must be object"))?;
                let doc_kind = aobj.get("kind").and_then(Json::as_str).unwrap_or("");
                let doc_book_id = aobj.get("book_id").and_then(Json::as_str).unwrap_or("");
                if doc_book_id != manifest_id {
                    return Err(format!(
                        "v2 asset `{rel}` book_id `{doc_book_id}` != manifest.id `{manifest_id}`"
                    ));
                }

                match akind {
                    "visual_prompt" => {
                        if doc_kind != "visual-prompts" {
                            return Err(format!(
                                "asset `{aid}` kind visual_prompt points to doc kind `{doc_kind}`"
                            ));
                        }
                        prompt_asset_ids_by_path
                            .entry(rel.to_string())
                            .or_default()
                            .insert(aid.to_string());
                        let entry = aobj
                            .get("entries")
                            .and_then(Json::as_arr)
                            .and_then(|arr| {
                                arr.iter().find(|e| {
                                    e.as_obj()
                                        .and_then(|eo| eo.get("asset_id"))
                                        .and_then(Json::as_str)
                                        == Some(aid)
                                })
                            })
                            .and_then(Json::as_obj)
                            .ok_or_else(|| {
                                format!("{rel}: missing visual-prompt entry for `{aid}`")
                            })?;
                        let epage = entry.get("page").and_then(Json::as_i64).unwrap_or(0);
                        if epage != apage {
                            return Err(format!(
                                "{rel}: visual-prompt `{aid}` page {epage} != manifest page {apage}"
                            ));
                        }
                        let cannot_replace = entry
                            .get("cannot_replace_reason")
                            .is_some_and(|v| !v.is_null());
                        if cannot_replace && image_ids.is_empty() {
                            return Err(format!(
                                "{rel}: entry `{aid}` sets cannot_replace_reason so image_ids must be non-empty"
                            ));
                        }
                    }
                    "map-25d" => {
                        if doc_kind != "map-25d" {
                            return Err(format!(
                                "asset `{aid}` kind map-25d points to doc kind `{doc_kind}`"
                            ));
                        }
                        let daid = aobj.get("asset_id").and_then(Json::as_str).unwrap_or("");
                        let dpage = aobj.get("page").and_then(Json::as_i64).unwrap_or(0);
                        if daid != aid || dpage != apage {
                            return Err(format!(
                                "{rel}: map-25d ({daid}, p{dpage}) != manifest ({aid}, p{apage})"
                            ));
                        }
                        let mut rset = BTreeSet::new();
                        if let Some(lvls) = aobj.get("levels").and_then(Json::as_arr) {
                            for l in lvls {
                                if let Some(rms) = l
                                    .as_obj()
                                    .and_then(|lo| lo.get("rooms"))
                                    .and_then(Json::as_arr)
                                {
                                    for r in rms {
                                        if let Some(rid) = r
                                            .as_obj()
                                            .and_then(|ro| ro.get("id"))
                                            .and_then(Json::as_str)
                                        {
                                            rset.insert(rid.to_string());
                                        }
                                    }
                                }
                            }
                        }
                        map25d_rooms.insert(aid.to_string(), rset);
                    }
                    "topology" => {
                        if doc_kind != "map-topology" {
                            return Err(format!(
                                "asset `{aid}` kind topology points to doc kind `{doc_kind}`"
                            ));
                        }
                        let daid = aobj.get("asset_id").and_then(Json::as_str).unwrap_or("");
                        let dpage = aobj.get("page").and_then(Json::as_i64).unwrap_or(0);
                        if daid != aid || dpage != apage {
                            return Err(format!(
                                "{rel}: map-topology ({daid}, p{dpage}) != manifest ({aid}, p{apage})"
                            ));
                        }
                        let mut nset = BTreeSet::new();
                        if let Some(nodes) = aobj.get("nodes").and_then(Json::as_arr) {
                            for n in nodes {
                                if let Some(no) = n.as_obj() {
                                    if let Some(nid) = no.get("id").and_then(Json::as_str) {
                                        nset.insert(nid.to_string());
                                    }
                                    if let Some(ext) = no.get("external").and_then(Json::as_obj) {
                                        let ea = ext
                                            .get("asset_id")
                                            .and_then(Json::as_str)
                                            .unwrap_or("")
                                            .to_string();
                                        let en = ext
                                            .get("node_id")
                                            .and_then(Json::as_str)
                                            .unwrap_or("")
                                            .to_string();
                                        topo_externals.push((aid.to_string(), ea, en));
                                    }
                                }
                            }
                        }
                        topo_nodes.insert(aid.to_string(), nset);
                    }
                    "verbatim_handout" => {
                        if doc_kind != "handout-text" {
                            return Err(format!(
                                "asset `{aid}` kind verbatim_handout points to doc kind `{doc_kind}`"
                            ));
                        }
                        let daid = aobj.get("asset_id").and_then(Json::as_str).unwrap_or("");
                        let dpage = aobj.get("page").and_then(Json::as_i64).unwrap_or(0);
                        if daid != aid || dpage != apage {
                            return Err(format!(
                                "{rel}: handout-text ({daid}, p{dpage}) != manifest ({aid}, p{apage})"
                            ));
                        }
                        if aobj.get("layout_required").and_then(Json::as_bool) == Some(true) {
                            if image_ids.is_empty() {
                                return Err(format!(
                                    "{rel}: layout_required=true requires non-empty image_ids for `{aid}`"
                                ));
                            }
                            if let Some(po) = ao.get("player").and_then(Json::as_obj) {
                                if po.get("format").and_then(Json::as_str) == Some("txt") {
                                    return Err(format!(
                                        "{rel}: layout_required=true forbids txt player permit for `{aid}`"
                                    ));
                                }
                            }
                        }
                    }
                    other => {
                        return Err(format!("unknown v2 asset kind `{other}` for `{aid}`"));
                    }
                }

                // Pure-std player.input_sha256 binding check
                if let Some(po) = ao.get("player").and_then(Json::as_obj) {
                    let exp_in = po.get("input_sha256").and_then(Json::as_str).unwrap_or("");
                    let got_in = compute_player_input_sha256_std(
                        manifest_id,
                        asset_version,
                        aid,
                        rel,
                        &image_ids,
                        po,
                        &img_paths_by_id,
                        &files_sha,
                    )?;
                    if got_in != exp_in {
                        return Err(format!(
                            "asset `{aid}` player.input_sha256 mismatch (expected {exp_in}, got {got_in})"
                        ));
                    }
                }
            }
        }

        // Reverse no-orphan check on visual-prompts.json
        for (rel, declared) in &prompt_asset_ids_by_path {
            if let Some(entries) = parsed_docs[rel]
                .as_obj()
                .and_then(|o| o.get("entries"))
                .and_then(Json::as_arr)
            {
                for e in entries {
                    if let Some(eaid) = e
                        .as_obj()
                        .and_then(|eo| eo.get("asset_id"))
                        .and_then(Json::as_str)
                    {
                        if !declared.contains(eaid) {
                            return Err(format!(
                                "{rel}: orphan visual-prompt entry `{eaid}` is not declared in manifest.assets"
                            ));
                        }
                    }
                }
            }
        }

        // Cross-asset external reference check: topology node OR map-25d room, forbidding self-ref
        for (src_aid, ext_aid, ext_nid) in topo_externals {
            if src_aid == ext_aid {
                return Err(format!(
                    "topology `{src_aid}` external self-reference forbidden"
                ));
            }
            let in_topo = topo_nodes
                .get(&ext_aid)
                .is_some_and(|s| s.contains(&ext_nid));
            let in_map25d = map25d_rooms
                .get(&ext_aid)
                .is_some_and(|s| s.contains(&ext_nid));
            if !in_topo && !in_map25d {
                return Err(format!(
                    "topology `{src_aid}` external references unknown target `{ext_aid}:{ext_nid}`"
                ));
            }
        }

        // Pure-std independent validation of index/structured.json (R2-m1)
        let structured_path = book_dir.join("index").join("structured.json");
        if structured_path.is_file() || files_sha.contains_key("index/structured.json") {
            verify_v2_structured_index(&book_dir, mobj, exp_digest)?;
        }
    }
    Ok(())
}

/// Pure-std independent validation of `index/structured.json` (`R2-m1`):
/// checks `version == 1`, `source.content_digest == manifest.content_digest`,
/// book identity, page bounds (`1..=max_page`), and `pN` anchors.
fn verify_v2_structured_index(
    book_dir: &Path,
    mobj: &BTreeMap<String, Json>,
    expected_digest: &str,
) -> Result<(), String> {
    let spath = book_dir.join("index").join("structured.json");
    let sbytes = fs::read(&spath).map_err(|e| format!("read {}: {e}", spath.display()))?;
    let sdoc = json::parse_strict_json_bytes(&sbytes)
        .map_err(|e| format!("parse {}: {e}", spath.display()))?;
    let sobj = sdoc
        .as_obj()
        .ok_or_else(|| format!("{}: root must be object", spath.display()))?;

    if sobj.get("version").and_then(Json::as_i64) != Some(1) {
        return Err(format!("{}: version must be 1", spath.display()));
    }
    let src_digest = sobj
        .get("source")
        .and_then(Json::as_obj)
        .and_then(|s| s.get("content_digest"))
        .and_then(Json::as_str)
        .unwrap_or("");
    if src_digest != expected_digest {
        return Err(format!(
            "{}: source.content_digest `{src_digest}` != manifest.content_digest `{expected_digest}`",
            spath.display()
        ));
    }

    let folder_name = book_dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let manifest_id = mobj.get("id").and_then(Json::as_str).unwrap_or("");
    let manifest_slug = mobj.get("slug").and_then(Json::as_str).unwrap_or("");
    let book_field = sobj.get("book").and_then(Json::as_str).unwrap_or("");
    if book_field.is_empty()
        || (book_field != folder_name && book_field != manifest_id && book_field != manifest_slug)
    {
        return Err(format!(
            "{}: book `{book_field}` does not match folder `{folder_name}` / id `{manifest_id}` / slug `{manifest_slug}`",
            spath.display()
        ));
    }

    // Compute max_page from index/*.pages.md `<a id="pN">` anchors and manifest.source_pages
    let mut max_anchor = 0i64;
    let index_dir = book_dir.join("index");
    for entry in fs::read_dir(&index_dir)
        .map_err(|e| format!("read {}: {e}", index_dir.display()))?
        .flatten()
    {
        let p = entry.path();
        if p.is_file()
            && p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".pages.md"))
        {
            let text = fs::read_to_string(&p).map_err(|e| format!("read {}: {e}", p.display()))?;
            for part in text.split("<a id=\"p").skip(1) {
                if let Some(end) = part.find('"') {
                    if let Ok(num) = part[..end].parse::<i64>() {
                        if num > max_anchor {
                            max_anchor = num;
                        }
                    }
                }
            }
        }
    }
    let source_pages = mobj.get("source_pages").and_then(Json::as_i64).unwrap_or(0);
    let max_page = match (max_anchor > 0, source_pages > 0) {
        (true, true) => max_anchor.min(source_pages),
        (true, false) => max_anchor,
        (false, true) => source_pages,
        (false, false) => 0,
    };
    if max_page <= 0 {
        return Err(format!(
            "{}: unable to determine positive max_page",
            spath.display()
        ));
    }

    for section in ["headings", "chapters", "maps", "figures", "statblocks"] {
        if let Some(raw_section) = sobj.get(section) {
            let items = raw_section
                .as_arr()
                .ok_or_else(|| format!("{}: {section} must be array", spath.display()))?;
            for (idx, item) in items.iter().enumerate() {
                let io = item.as_obj().ok_or_else(|| {
                    format!("{}: {section}[{idx}] must be object", spath.display())
                })?;
                let page = io
                    .get("page")
                    .and_then(Json::as_i64)
                    .ok_or_else(|| format!("{}: {section}[{idx}] missing page", spath.display()))?;
                if page < 1 || page > max_page {
                    return Err(format!(
                        "{}: {section}[{idx}] page {page} out of bounds 1..={max_page}",
                        spath.display()
                    ));
                }
                let anchor = io.get("anchor").and_then(Json::as_str).unwrap_or("");
                let expected_anchor = format!("p{page}");
                if anchor != expected_anchor {
                    return Err(format!(
                        "{}: {section}[{idx}] anchor `{anchor}` != expected `{expected_anchor}`",
                        spath.display()
                    ));
                }
            }
        }
    }
    if let Some(raw_lqp) = sobj.get("low_quality_pages") {
        let lqp = raw_lqp
            .as_arr()
            .ok_or_else(|| format!("{}: low_quality_pages must be array", spath.display()))?;
        for (idx, item) in lqp.iter().enumerate() {
            let p = item.as_i64().ok_or_else(|| {
                format!(
                    "{}: low_quality_pages[{idx}] must be integer",
                    spath.display()
                )
            })?;
            if p < 1 || p > max_page {
                return Err(format!(
                    "{}: low_quality_pages[{idx}] page {p} out of bounds 1..={max_page}",
                    spath.display()
                ));
            }
        }
    }
    Ok(())
}

/// Collect `(book_dir)` for all Rules (2014/2024) and Adventures books with `book.manifest.json`.
fn collect_installed_book_dirs(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut dirs = Vec::new();
    for base in [
        root.join("Rules").join("2014"),
        root.join("Rules").join("2024"),
        root.join("Adventures"),
    ] {
        if !base.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&base)
            .map_err(|e| format!("read {}: {e}", base.display()))?
            .flatten()
        {
            let p = entry.path();
            if p.is_dir() && p.join("book.manifest.json").is_file() {
                dirs.push(p);
            }
        }
    }
    dirs.sort();
    Ok(dirs)
}

/// Official v1 -> v2 source-set and public-player-ID reconciliation (`R2-m1`).
/// Deterministically extracts every v1 image `(book_id, image_id) -> sha256` and every v1
/// `visibility == "player"` `(book_id, public_id)` from the locked v1 isolated tree, then
/// asserts 100% reconciliation in the v2 isolated tree:
/// - Every v1 image source appears in v2 `manifest.assets[*].sources[*]` with matching
///   `legacy_id` and `legacy_sha256` (zero dropped sources).
/// - Every v1 public player ID is preserved in v2 `manifest.assets[*].player.id` in the
///   same book (100% public ID continuity).
type WriteoffMap = BTreeMap<(String, String), (String, Option<i64>, String)>;

fn parse_v1_writeoffs(path: &Path) -> Result<WriteoffMap, String> {
    if !path.is_file() {
        return Err(format!("writeoffs file not found: {}", path.display()));
    }
    let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let doc = json::parse_strict_json_bytes(&bytes)
        .map_err(|e| format!("parse {}: {e}", path.display()))?;
    let obj = doc
        .as_obj()
        .ok_or_else(|| format!("{}: root must be JSON object", path.display()))?;
    if obj.get("schema_version").and_then(Json::as_i64) != Some(1) {
        return Err(format!("{}: schema_version must be 1", path.display()));
    }
    let arr = obj
        .get("writeoffs")
        .and_then(Json::as_arr)
        .ok_or_else(|| format!("{}: missing `writeoffs` array", path.display()))?;
    if let Some(tw_val) = obj.get("total_writeoffs") {
        let tw = tw_val
            .as_i64()
            .ok_or_else(|| format!("{}: total_writeoffs must be integer", path.display()))?;
        if tw != arr.len() as i64 {
            return Err(format!(
                "{}: total_writeoffs ({tw}) != writeoffs.len() ({})",
                path.display(),
                arr.len()
            ));
        }
    }
    let mut map = BTreeMap::new();
    for (idx, item) in arr.iter().enumerate() {
        let io = item
            .as_obj()
            .ok_or_else(|| format!("{}: writeoffs[{idx}] must be object", path.display()))?;
        let book_id = io
            .get("book_id")
            .and_then(Json::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("{}: writeoffs[{idx}] missing book_id", path.display()))?
            .to_string();
        let legacy_id = io
            .get("legacy_id")
            .and_then(Json::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("{}: writeoffs[{idx}] missing legacy_id", path.display()))?
            .to_string();
        let legacy_sha256 = io
            .get("legacy_sha256")
            .and_then(Json::as_str)
            .filter(|s| visual::is_valid_sha(s))
            .ok_or_else(|| {
                format!(
                    "{}: writeoffs[{idx}] (`{book_id}:{legacy_id}`) invalid legacy_sha256",
                    path.display()
                )
            })?
            .to_string();
        let page = match io.get("page") {
            None | Some(Json::Null) => None,
            Some(v) => {
                let p = v.as_i64().ok_or_else(|| {
                    format!(
                        "{}: writeoffs[{idx}] (`{book_id}:{legacy_id}`) page must be positive integer",
                        path.display()
                    )
                })?;
                if p <= 0 {
                    return Err(format!(
                        "{}: writeoffs[{idx}] (`{book_id}:{legacy_id}`) page must be positive",
                        path.display()
                    ));
                }
                Some(p)
            }
        };
        let reason = io
            .get("reason")
            .and_then(Json::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                format!(
                    "{}: writeoffs[{idx}] (`{book_id}:{legacy_id}`) missing non-empty reason",
                    path.display()
                )
            })?
            .to_string();
        let key = (book_id.clone(), legacy_id.clone());
        if map.insert(key, (legacy_sha256, page, reason)).is_some() {
            return Err(format!(
                "{}: duplicate writeoff entry `{book_id}:{legacy_id}`",
                path.display()
            ));
        }
    }
    Ok(map)
}

#[cfg(test)]
fn reconcile_v1_baseline_trees(v1_root: &Path, v2_root: &Path) -> Result<(usize, usize), String> {
    let (reconciled, public_ids, _) =
        reconcile_v1_baseline_trees_with_writeoffs(v1_root, v2_root, None)?;
    Ok((reconciled, public_ids))
}

fn reconcile_v1_baseline_trees_with_writeoffs(
    v1_root: &Path,
    v2_root: &Path,
    writeoffs_path: Option<&Path>,
) -> Result<(usize, usize, usize), String> {
    let writeoffs = match writeoffs_path {
        Some(p) => parse_v1_writeoffs(p)?,
        None => BTreeMap::new(),
    };

    let mut v1_sources: BTreeMap<(String, String), (String, Option<i64>)> = BTreeMap::new();
    let mut v1_public_ids: BTreeSet<(String, String)> = BTreeSet::new();

    for book_dir in collect_installed_book_dirs(v1_root)? {
        let mpath = book_dir.join("book.manifest.json");
        let mbytes = fs::read(&mpath).map_err(|e| format!("read {}: {e}", mpath.display()))?;
        let mdoc = json::parse_strict_json_bytes(&mbytes)
            .map_err(|e| format!("parse {}: {e}", mpath.display()))?;
        let Some(mobj) = mdoc.as_obj() else { continue };
        let book_id = mobj
            .get("id")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        let files = mobj.get("files").and_then(Json::as_obj);
        if let Some(imgs) = mobj.get("images").and_then(Json::as_arr) {
            for im in imgs {
                let Some(io) = im.as_obj() else { continue };
                let Some(iid) = io.get("id").and_then(Json::as_str) else {
                    continue;
                };
                let Some(ipath) = io.get("path").and_then(Json::as_str) else {
                    continue;
                };
                let sha = files
                    .and_then(|f| f.get(ipath))
                    .and_then(Json::as_obj)
                    .and_then(|fo| fo.get("sha256"))
                    .and_then(Json::as_str)
                    .ok_or_else(|| {
                        format!(
                            "v1 baseline `{book_id}` image `{iid}` missing files[{ipath}].sha256"
                        )
                    })?
                    .to_string();
                let page = io.get("page").and_then(Json::as_i64);
                v1_sources.insert((book_id.clone(), iid.to_string()), (sha, page));
                if io.get("visibility").and_then(Json::as_str) == Some("player") {
                    v1_public_ids.insert((book_id.clone(), iid.to_string()));
                }
            }
        }
    }

    let mut v2_legacy: BTreeMap<(String, String), (String, Option<i64>)> = BTreeMap::new();
    let mut v2_public_ids: BTreeSet<(String, String)> = BTreeSet::new();
    for book_dir in collect_installed_book_dirs(v2_root)? {
        let mpath = book_dir.join("book.manifest.json");
        let mbytes = fs::read(&mpath).map_err(|e| format!("read {}: {e}", mpath.display()))?;
        let mdoc = json::parse_strict_json_bytes(&mbytes)
            .map_err(|e| format!("parse {}: {e}", mpath.display()))?;
        let Some(mobj) = mdoc.as_obj() else { continue };
        let book_id = mobj
            .get("id")
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_string();
        if let Some(assets) = mobj.get("assets").and_then(Json::as_arr) {
            for a in assets {
                let Some(ao) = a.as_obj() else { continue };
                if let Some(sources) = ao.get("sources").and_then(Json::as_arr) {
                    for s in sources {
                        let Some(so) = s.as_obj() else { continue };
                        if let Some(lid) = so.get("legacy_id").and_then(Json::as_str) {
                            let lsha = so
                                .get("legacy_sha256")
                                .and_then(Json::as_str)
                                .unwrap_or("")
                                .to_string();
                            let spage = so.get("page").and_then(Json::as_i64);
                            let key = (book_id.clone(), lid.to_string());
                            if v2_legacy.insert(key, (lsha, spage)).is_some() {
                                return Err(format!(
                                    "v1 baseline reconciliation failed: duplicate legacy_id `{book_id}:{lid}` in v2 manifests"
                                ));
                            }
                        }
                    }
                }
                if let Some(pid) = ao
                    .get("player")
                    .and_then(Json::as_obj)
                    .and_then(|po| po.get("id"))
                    .and_then(Json::as_str)
                {
                    v2_public_ids.insert((book_id.clone(), pid.to_string()));
                }
            }
        }
    }

    for ((book_id, lid), (w_sha, w_page, _reason)) in &writeoffs {
        let key = (book_id.clone(), lid.clone());
        if v1_public_ids.contains(&key) {
            return Err(format!(
                "v1 baseline reconciliation failed: writeoff cannot remove v1 public player ID `{book_id}:{lid}`"
            ));
        }
        if v2_legacy.contains_key(&key) {
            return Err(format!(
                "v1 baseline reconciliation failed: writeoff `{book_id}:{lid}` overlaps active v2 legacy source"
            ));
        }
        let Some((expected_sha, expected_page)) = v1_sources.get(&key) else {
            return Err(format!(
                "v1 baseline reconciliation failed: orphan writeoff `{book_id}:{lid}` not found in v1 baseline"
            ));
        };
        if !w_sha.eq_ignore_ascii_case(expected_sha) {
            return Err(format!(
                "v1 baseline reconciliation failed: writeoff `{book_id}:{lid}` legacy_sha256 `{w_sha}` != v1 `{expected_sha}`"
            ));
        }
        if let Some(ep) = expected_page {
            if *w_page != Some(*ep) {
                return Err(format!(
                    "v1 baseline reconciliation failed: writeoff `{book_id}:{lid}` page {:?} != v1 page {ep}",
                    w_page
                ));
            }
        }
    }

    for ((book_id, iid), (expected_sha, expected_page)) in &v1_sources {
        let key = (book_id.clone(), iid.clone());
        if writeoffs.contains_key(&key) {
            continue;
        }
        let Some((got_sha, got_page)) = v2_legacy.get(&key) else {
            return Err(format!(
                "v1 baseline reconciliation failed: missing v1 source `{book_id}:{iid}` in v2 manifests"
            ));
        };
        if !got_sha.eq_ignore_ascii_case(expected_sha) {
            return Err(format!(
                "v1 baseline reconciliation failed: `{book_id}:{iid}` legacy_sha256 `{got_sha}` != v1 `{expected_sha}`"
            ));
        }
        if let Some(ep) = expected_page {
            if *got_page != Some(*ep) {
                return Err(format!(
                    "v1 baseline reconciliation failed: `{book_id}:{iid}` source page {:?} != v1 page {ep}",
                    got_page
                ));
            }
        }
    }
    for (book_id, lid) in v2_legacy.keys() {
        if !v1_sources.contains_key(&(book_id.clone(), lid.clone())) {
            return Err(format!(
                "v1 baseline reconciliation failed: orphan legacy_id `{book_id}:{lid}` not found in v1 baseline"
            ));
        }
    }
    for (book_id, pid) in &v1_public_ids {
        if !v2_public_ids.contains(&(book_id.clone(), pid.clone())) {
            return Err(format!(
                "v1 baseline reconciliation failed: public player ID `{book_id}:{pid}` missing in v2 manifests"
            ));
        }
    }
    if v2_legacy.len() + writeoffs.len() != v1_sources.len() {
        return Err(format!(
            "v1 baseline reconciliation failed: conservation mismatch (v2={} + writeoffs={} != v1={})",
            v2_legacy.len(),
            writeoffs.len(),
            v1_sources.len()
        ));
    }
    Ok((v1_sources.len(), v1_public_ids.len(), writeoffs.len()))
}

fn non_locked_zip_cap(zip_path: &Path) -> u64 {
    let is_v2 = zip_path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with("-v2.zip"));
    if is_v2 {
        MAX_V2_ARCHIVE_BYTES
    } else {
        MAX_V1_ARCHIVE_BYTES
    }
}

/// Basic ZIP security audit for non-locked `.zip` archives co-located in the same directory
/// (e.g., v1 + v2 16-archive staging directory, `R2-m2`). Does not inflate locked bundle counts.
fn audit_non_locked_zips(zip_dir: &Path, locked_set: &BTreeSet<PathBuf>) -> Result<usize, String> {
    let all_zips = collect_zips(zip_dir)?;
    let mut checked = 0usize;
    for zp in all_zips {
        if locked_set.contains(&zp) {
            continue;
        }
        let _ = audit_zip_whitelist_with_cap(&zp, non_locked_zip_cap(&zp))?;
        checked += 1;
    }
    Ok(checked)
}

pub fn redact_command_error(raw: &str) -> String {
    let first_line = raw
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("(no stderr)");
    let mut sanitized = String::with_capacity(first_line.len().min(200));
    for token in first_line.split_whitespace() {
        if !sanitized.is_empty() {
            sanitized.push(' ');
        }
        if token.contains("/Users/")
            || token.contains("/home/")
            || token.contains("C:\\Users\\")
            || token.contains("\\Users\\")
        {
            sanitized.push_str("<redacted-path>");
        } else {
            sanitized.push_str(token);
        }
        if sanitized.len() >= 200 {
            let mut end = 200.min(sanitized.len());
            while end > 0 && !sanitized.is_char_boundary(end) {
                end -= 1;
            }
            sanitized.truncate(end);
            sanitized.push_str("...");
            break;
        }
    }
    sanitized
}

fn run_checked(bin: &Path, args: &[&str], label: &str) -> Result<String, String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("{label}: failed to spawn binary: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        let hint = if !stderr.trim().is_empty() {
            redact_command_error(&stderr)
        } else {
            redact_command_error(&stdout)
        };
        return Err(format!(
            "{label} failed (exit {:?}): {hint}",
            out.status.code()
        ));
    }
    Ok(stdout)
}

/// Pure-std ZIP Central Directory whitelist audit (default v1 archive cap).
pub fn audit_zip_whitelist(zip_path: &Path) -> Result<usize, String> {
    audit_zip_whitelist_with_cap(zip_path, MAX_V1_ARCHIVE_BYTES)
}

/// Pure-std ZIP Central Directory whitelist + security audit with explicit archive size cap.
pub fn audit_zip_whitelist_with_cap(
    zip_path: &Path,
    max_archive_bytes: u64,
) -> Result<usize, String> {
    let meta = fs::metadata(zip_path).map_err(|e| format!("stat {}: {e}", zip_path.display()))?;
    if meta.len() > max_archive_bytes {
        return Err(format!(
            "{}: archive size {} exceeds cap {}",
            zip_path.display(),
            meta.len(),
            max_archive_bytes
        ));
    }
    let data = fs::read(zip_path).map_err(|e| format!("read {}: {e}", zip_path.display()))?;
    let entries =
        parse_zip_central_directory(&data).map_err(|e| format!("{}: {e}", zip_path.display()))?;

    let mut seen_exact = BTreeSet::new();
    let mut seen_lower = BTreeSet::new();
    let mut file_count = 0usize;

    for entry in entries {
        // Check Unix external file attributes for symlinks / special files
        if entry.created_by_unix {
            let mode = entry.external_attrs >> 16;
            let ftype = mode & 0o170000;
            if ftype == 0o120000 {
                return Err(format!(
                    "{}: forbidden symlink entry `{}`",
                    zip_path.display(),
                    entry.name
                ));
            }
            if ftype != 0 && ftype != 0o100000 && ftype != 0o040000 {
                return Err(format!(
                    "{}: forbidden special file `{}` (mode {mode:o})",
                    zip_path.display(),
                    entry.name
                ));
            }
        }

        if entry.name.ends_with('/') {
            let trimmed = entry.name.trim_end_matches('/');
            if !trimmed.is_empty() {
                validate_rel_path(trimmed)?;
                if !is_allowed_bundle_dir(trimmed) {
                    return Err(format!(
                        "{}: disallowed archive directory `{}`",
                        zip_path.display(),
                        entry.name
                    ));
                }
            }
            continue;
        }

        validate_rel_path(&entry.name)?;
        if !is_allowed_bundle_path(&entry.name) {
            return Err(format!(
                "{}: disallowed archive entry `{}`",
                zip_path.display(),
                entry.name
            ));
        }
        if !seen_exact.insert(entry.name.clone()) {
            return Err(format!(
                "{}: duplicate entry `{}`",
                zip_path.display(),
                entry.name
            ));
        }
        if !seen_lower.insert(entry.name.to_ascii_lowercase()) {
            return Err(format!(
                "{}: case-colliding entry `{}`",
                zip_path.display(),
                entry.name
            ));
        }
        file_count += 1;
    }

    if file_count == 0 {
        return Err(format!("{}: archive contains no files", zip_path.display()));
    }
    Ok(file_count)
}

#[derive(Debug)]
pub struct CdEntry {
    pub name: String,
    pub created_by_unix: bool,
    pub external_attrs: u32,
    pub uncompressed_size: u64,
}

pub fn parse_zip_central_directory(data: &[u8]) -> Result<Vec<CdEntry>, String> {
    if data.len() < 22 {
        return Err("file too small to be a zip archive".to_string());
    }
    let search_start = data.len().saturating_sub(22 + 65535);
    let mut eocd_pos = None;
    let mut i = data.len() - 22;
    loop {
        if data[i..i + 4] == EOCD_SIG {
            let comment_len = u16::from_le_bytes([data[i + 20], data[i + 21]]) as usize;
            if i + 22 + comment_len == data.len() {
                eocd_pos = Some(i);
                break;
            }
        }
        if i == search_start {
            break;
        }
        i -= 1;
    }
    let pos = eocd_pos.ok_or_else(|| "ZIP End of Central Directory not found".to_string())?;
    let disk_num = u16::from_le_bytes([data[pos + 4], data[pos + 5]]);
    let cd_start_disk = u16::from_le_bytes([data[pos + 6], data[pos + 7]]);
    let entries_on_disk = u16::from_le_bytes([data[pos + 8], data[pos + 9]]);
    let total_entries_u16 = u16::from_le_bytes([data[pos + 10], data[pos + 11]]);
    let cd_size_u32 = u32::from_le_bytes([
        data[pos + 12],
        data[pos + 13],
        data[pos + 14],
        data[pos + 15],
    ]);
    let cd_offset_u32 = u32::from_le_bytes([
        data[pos + 16],
        data[pos + 17],
        data[pos + 18],
        data[pos + 19],
    ]);

    if disk_num != 0 || cd_start_disk != 0 || entries_on_disk != total_entries_u16 {
        return Err("multi-disk ZIP archives are not permitted".to_string());
    }
    if total_entries_u16 == 0xFFFF || cd_size_u32 == 0xFFFF_FFFF || cd_offset_u32 == 0xFFFF_FFFF {
        return Err("ZIP64 archives are not permitted".to_string());
    }
    // Reject ZIP64 End of Central Directory Locator immediately preceding EOCD
    if pos >= 20 && data[pos - 20..pos - 16] == [0x50, 0x4b, 0x06, 0x07] {
        return Err("ZIP64 EOCD locator is not permitted".to_string());
    }
    let total_entries = total_entries_u16 as usize;
    if total_entries > MAX_ZIP_ENTRIES {
        return Err(format!(
            "ZIP entry count {total_entries} exceeds limit {MAX_ZIP_ENTRIES}"
        ));
    }
    let cd_size = cd_size_u32 as usize;
    let cd_offset = cd_offset_u32 as usize;

    if cd_offset.saturating_add(cd_size) > pos {
        return Err("ZIP central directory out of bounds".to_string());
    }

    let mut out = Vec::with_capacity(total_entries);
    let mut cursor = cd_offset;
    let cd_end = cd_offset + cd_size;
    let mut total_uncompressed = 0u64;

    while cursor < cd_end {
        if cursor + 46 > cd_end || data[cursor..cursor + 4] != CD_SIG {
            return Err("invalid ZIP central directory header".to_string());
        }
        let version_made_by = u16::from_le_bytes([data[cursor + 4], data[cursor + 5]]);
        let created_by_unix = (version_made_by >> 8) == 3;
        let flags = u16::from_le_bytes([data[cursor + 8], data[cursor + 9]]);
        if (flags & 0x0001) != 0 || (flags & 0x0040) != 0 || (flags & 0x2000) != 0 {
            return Err("encrypted ZIP entries are not permitted".to_string());
        }
        let cd_method = u16::from_le_bytes([data[cursor + 10], data[cursor + 11]]);
        if cd_method != 0 && cd_method != 8 {
            return Err(format!(
                "unsupported ZIP compression method {cd_method} (only STORE/DEFLATE allowed)"
            ));
        }
        let comp_size = u32::from_le_bytes([
            data[cursor + 20],
            data[cursor + 21],
            data[cursor + 22],
            data[cursor + 23],
        ]);
        let uncomp_size = u32::from_le_bytes([
            data[cursor + 24],
            data[cursor + 25],
            data[cursor + 26],
            data[cursor + 27],
        ]);
        if comp_size == 0xFFFF_FFFF || uncomp_size == 0xFFFF_FFFF {
            return Err("ZIP64 entry sizes are not permitted".to_string());
        }
        let name_len = u16::from_le_bytes([data[cursor + 28], data[cursor + 29]]) as usize;
        let extra_len = u16::from_le_bytes([data[cursor + 30], data[cursor + 31]]) as usize;
        let comment_len = u16::from_le_bytes([data[cursor + 32], data[cursor + 33]]) as usize;
        let disk_start = u16::from_le_bytes([data[cursor + 34], data[cursor + 35]]);
        if disk_start != 0 {
            return Err("multi-disk ZIP entry is not permitted".to_string());
        }
        let external_attrs = u32::from_le_bytes([
            data[cursor + 38],
            data[cursor + 39],
            data[cursor + 40],
            data[cursor + 41],
        ]);
        let lfh_offset_u32 = u32::from_le_bytes([
            data[cursor + 42],
            data[cursor + 43],
            data[cursor + 44],
            data[cursor + 45],
        ]);
        if lfh_offset_u32 == 0xFFFF_FFFF {
            return Err("ZIP64 local header offset is not permitted".to_string());
        }
        let lfh_offset = lfh_offset_u32 as usize;

        let name_start = cursor + 46;
        let name_end = name_start + name_len;
        let extra_end = name_end + extra_len;
        if extra_end + comment_len > cd_end {
            return Err("truncated ZIP central directory entry".to_string());
        }
        // Reject ZIP64 extra field (header ID 0x0001)
        let extra = &data[name_end..extra_end];
        let mut ex_pos = 0;
        while ex_pos + 4 <= extra.len() {
            let hdr_id = u16::from_le_bytes([extra[ex_pos], extra[ex_pos + 1]]);
            let hdr_len = u16::from_le_bytes([extra[ex_pos + 2], extra[ex_pos + 3]]) as usize;
            if hdr_id == 0x0001 {
                return Err("ZIP64 extra field is not permitted".to_string());
            }
            ex_pos = ex_pos.saturating_add(4 + hdr_len);
        }

        let name_bytes = &data[name_start..name_end];
        let name = String::from_utf8(name_bytes.to_vec())
            .map_err(|_| "non-UTF-8 entry name in ZIP".to_string())?;

        // Verify matching Local File Header (LFH)
        if lfh_offset + 30 > cd_offset || data[lfh_offset..lfh_offset + 4] != LFH_SIG {
            return Err(format!("invalid Local File Header for ZIP entry `{name}`"));
        }
        let lfh_flags = u16::from_le_bytes([data[lfh_offset + 6], data[lfh_offset + 7]]);
        if (lfh_flags & 0x0001) != 0 || (lfh_flags & 0x0040) != 0 || (lfh_flags & 0x2000) != 0 {
            return Err(format!("encrypted Local File Header for `{name}`"));
        }
        let lfh_method = u16::from_le_bytes([data[lfh_offset + 8], data[lfh_offset + 9]]);
        if lfh_method != 0 && lfh_method != 8 {
            return Err(format!(
                "unsupported Local File Header compression method {lfh_method} for `{name}`"
            ));
        }
        if lfh_method != cd_method {
            return Err(format!(
                "Local File Header compression method mismatch for ZIP entry `{name}` (cd={cd_method}, lfh={lfh_method})"
            ));
        }
        let lfh_name_len =
            u16::from_le_bytes([data[lfh_offset + 26], data[lfh_offset + 27]]) as usize;
        let lfh_extra_len =
            u16::from_le_bytes([data[lfh_offset + 28], data[lfh_offset + 29]]) as usize;
        let lfh_name_start = lfh_offset + 30;
        let lfh_name_end = lfh_name_start + lfh_name_len;
        let lfh_extra_end = lfh_name_end + lfh_extra_len;
        if lfh_extra_end > cd_offset || &data[lfh_name_start..lfh_name_end] != name_bytes {
            return Err(format!(
                "Local File Header filename mismatch for ZIP entry `{name}`"
            ));
        }
        let lfh_extra = &data[lfh_name_end..lfh_extra_end];
        let mut lex_pos = 0;
        while lex_pos + 4 <= lfh_extra.len() {
            let hdr_id = u16::from_le_bytes([lfh_extra[lex_pos], lfh_extra[lex_pos + 1]]);
            let hdr_len =
                u16::from_le_bytes([lfh_extra[lex_pos + 2], lfh_extra[lex_pos + 3]]) as usize;
            if hdr_id == 0x0001 {
                return Err(format!(
                    "ZIP64 extra field in Local File Header for `{name}` is not permitted"
                ));
            }
            lex_pos = lex_pos.saturating_add(4 + hdr_len);
        }

        total_uncompressed = total_uncompressed
            .checked_add(uncomp_size as u64)
            .ok_or_else(|| "ZIP uncompressed size overflow".to_string())?;
        if total_uncompressed > MAX_ZIP_UNCOMPRESSED_BYTES {
            return Err(format!(
                "ZIP total uncompressed size {total_uncompressed} exceeds 2 GiB limit"
            ));
        }

        out.push(CdEntry {
            name,
            created_by_unix,
            external_attrs,
            uncompressed_size: uncomp_size as u64,
        });
        cursor = extra_end + comment_len;
    }

    if out.len() != total_entries {
        return Err(format!(
            "ZIP EOCD entry count ({total_entries}) != central directory entries ({})",
            out.len()
        ));
    }
    Ok(out)
}

fn validate_rel_path(raw: &str) -> Result<(), String> {
    if raw.is_empty()
        || raw.contains('\0')
        || raw.contains('\\')
        || raw.contains(':')
        || raw.starts_with('/')
    {
        return Err(format!("unsafe archive path `{raw}`"));
    }
    for seg in raw.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.chars().any(|c| c.is_control()) {
            return Err(format!("unsafe path segment in `{raw}`"));
        }
    }
    Ok(())
}

fn is_allowed_bundle_path(rel: &str) -> bool {
    let allowed_root = rel.starts_with("Rules/2014/")
        || rel.starts_with("Rules/2024/")
        || rel.starts_with("Rules/packs/")
        || rel.starts_with("Adventures/");
    if !allowed_root {
        return false;
    }
    let lower = rel.to_ascii_lowercase();
    !(lower.ends_with(".pdf")
        || lower.ends_with(".svg")
        || lower.ends_with(".svgz")
        || lower.ends_with(".tmp")
        || lower.ends_with(".part")
        || lower.ends_with("/manifest.json")
        || lower.ends_with("/audit.json")
        || lower.ends_with("/proofread-report.md")
        || lower.ends_with("/worker.lock")
        || lower.ends_with("/dm-secrets.md")
        || lower.contains("/fixes/")
        || lower.contains("/backups/")
        || lower.contains("/review/")
        || lower.contains("/pages/"))
}

fn is_allowed_bundle_dir(rel: &str) -> bool {
    let allowed_root = matches!(
        rel,
        "Rules" | "Rules/2014" | "Rules/2024" | "Rules/packs" | "Adventures"
    ) || rel.starts_with("Rules/2014/")
        || rel.starts_with("Rules/2024/")
        || rel.starts_with("Rules/packs/")
        || rel.starts_with("Adventures/");
    if !allowed_root {
        return false;
    }
    let lower = rel.to_ascii_lowercase();
    !(lower.ends_with("/fixes")
        || lower.ends_with("/backups")
        || lower.ends_with("/review")
        || lower.ends_with("/pages")
        || lower.contains("/fixes/")
        || lower.contains("/backups/")
        || lower.contains("/review/")
        || lower.contains("/pages/"))
}

/// Pure-std extraction of `combat_coverage.{status, editions}` from `book.manifest.json`.
fn parse_adventure_combat_coverage(manifest: &str) -> Option<(String, Vec<String>)> {
    let doc = parse_strict_json_str(manifest).ok()?;
    let cc = doc.as_obj()?.get("combat_coverage")?.as_obj()?;
    let status = cc.get("status")?.as_str()?.to_string();
    let editions = cc
        .get("editions")
        .and_then(Json::as_arr)
        .map(|arr| {
            arr.iter()
                .filter_map(Json::as_str)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default();
    Some((status, editions))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_minimal_zip(name: &[u8], lfh_name: &[u8], flags: u16, disk_num: u16) -> Vec<u8> {
        let mut buf = Vec::new();
        // LFH
        buf.extend_from_slice(&LFH_SIG);
        buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
        buf.extend_from_slice(&flags.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes()); // method=store
        buf.extend_from_slice(&0u16.to_le_bytes()); // time
        buf.extend_from_slice(&0u16.to_le_bytes()); // date
        buf.extend_from_slice(&0u32.to_le_bytes()); // crc
        buf.extend_from_slice(&0u32.to_le_bytes()); // comp
        buf.extend_from_slice(&0u32.to_le_bytes()); // uncomp
        buf.extend_from_slice(&(lfh_name.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
        buf.extend_from_slice(lfh_name);

        let cd_offset = buf.len() as u32;
        // CD
        buf.extend_from_slice(&CD_SIG);
        buf.extend_from_slice(&((3u16 << 8) | 20).to_le_bytes()); // unix
        buf.extend_from_slice(&20u16.to_le_bytes());
        buf.extend_from_slice(&flags.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&(name.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes()); // disk start
        buf.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        buf.extend_from_slice(&(0o100644u32 << 16).to_le_bytes()); // external attrs
        buf.extend_from_slice(&0u32.to_le_bytes()); // lfh offset
        buf.extend_from_slice(name);
        let cd_size = (buf.len() as u32) - cd_offset;

        // EOCD
        buf.extend_from_slice(&EOCD_SIG);
        buf.extend_from_slice(&disk_num.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&cd_size.to_le_bytes());
        buf.extend_from_slice(&cd_offset.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf
    }

    #[test]
    fn whitelist_blocks_forbidden_paths_and_allows_valid_ones() {
        assert!(is_allowed_bundle_path(
            "Rules/2014/players-handbook-2014/book.manifest.json"
        ));
        assert!(is_allowed_bundle_path(
            "Rules/packs/full-2014-phb.pack.json"
        ));
        assert!(is_allowed_bundle_path(
            "Adventures/keys-from-the-golden-vault/index/img/p0020-player.webp"
        ));
        assert!(!is_allowed_bundle_path(
            "Rules/2014/players-handbook-2014/phb.pdf"
        ));
        assert!(!is_allowed_bundle_path(
            "Rules/2014/players-handbook-2014/index/manifest.json"
        ));
        assert!(!is_allowed_bundle_path("Adventures/demo/index/audit.json"));
        assert!(!is_allowed_bundle_path("Saves/2026-01-01/dm-secrets.md"));
        assert!(!is_allowed_bundle_path(
            "Adventures/demo/index/fixes/p0001.md"
        ));
    }

    #[test]
    fn parse_adventure_combat_coverage_handles_partial_none_and_missing() {
        let partial = r#"{"id":"adv","combat_coverage":{"status":"partial","editions":["2014"]}}"#;
        assert_eq!(
            parse_adventure_combat_coverage(partial),
            Some(("partial".to_string(), vec!["2014".to_string()]))
        );
        let none = r#"{"id":"adv","combat_coverage":{"status":"none","editions":[]}}"#;
        assert_eq!(
            parse_adventure_combat_coverage(none),
            Some(("none".to_string(), vec![]))
        );
        let missing = r#"{"id":"core"}"#;
        assert_eq!(parse_adventure_combat_coverage(missing), None);
    }

    #[test]
    fn zip_security_rejects_encrypted_multidisk_and_lfh_mismatch() {
        let ok = build_minimal_zip(
            b"Rules/2014/phb/book.manifest.json",
            b"Rules/2014/phb/book.manifest.json",
            0,
            0,
        );
        assert!(parse_zip_central_directory(&ok).is_ok());

        let enc = build_minimal_zip(
            b"Rules/2014/phb/book.manifest.json",
            b"Rules/2014/phb/book.manifest.json",
            0x0001,
            0,
        );
        assert!(parse_zip_central_directory(&enc)
            .unwrap_err()
            .contains("encrypted"));

        let multi = build_minimal_zip(
            b"Rules/2014/phb/book.manifest.json",
            b"Rules/2014/phb/book.manifest.json",
            0,
            1,
        );
        assert!(parse_zip_central_directory(&multi)
            .unwrap_err()
            .contains("multi-disk"));

        let mismatch = build_minimal_zip(
            b"Rules/2014/phb/book.manifest.json",
            b"Rules/2014/phb/evil.manifest.json",
            0,
            0,
        );
        assert!(parse_zip_central_directory(&mismatch)
            .unwrap_err()
            .contains("filename mismatch"));
    }

    #[test]
    fn redact_command_error_strips_personal_paths() {
        let out = redact_command_error("error reading /Users/alice/secret/book.md failed");
        assert!(!out.contains("/Users/alice"));
        assert!(out.contains("<redacted-path>"));
        // Long multi-byte UTF-8 stderr must truncate safely without panicking
        let long_cn = "错误详情：".repeat(80);
        let truncated = redact_command_error(&long_cn);
        assert!(truncated.ends_with("..."));
        assert!(truncated.len() <= 203);
    }

    #[test]
    fn verify_isolated_v2_trees_supports_map25d_external_and_rejects_self_ref_and_orphans() {
        let iso = env::temp_dir().join(format!("talkdnd-dev-r1-v2-tree-{}", std::process::id()));
        let _ = fs::remove_dir_all(&iso);
        let book_dir = iso.join("Rules").join("2024").join("synth-v2");
        let idx_dir = book_dir.join("index");
        fs::create_dir_all(&idx_dir).unwrap();
        let _guard = TempDirGuard(iso.clone());

        let write_book = |topo_ext_asset: &str, topo_ext_node: &str, add_orphan: bool| {
            let index_json = br#"{"headings":[],"maps":[],"art":[],"figures":[]}"#;
            let pages_md = b"<a id=\"p1\"></a>\n# Synth\n";
            let ij_sha = sha256_hex(index_json);
            let pg_sha = sha256_hex(pages_md);
            let mut cd_buf = Vec::new();
            for (rel, sha) in [
                ("index/index.json", ij_sha.as_str()),
                ("index/synth.pages.md", pg_sha.as_str()),
            ] {
                cd_buf.extend_from_slice(rel.as_bytes());
                cd_buf.push(0);
                cd_buf.extend_from_slice(sha.as_bytes());
                cd_buf.push(b'\n');
            }
            let cd = sha256_hex(&cd_buf);

            let map_json = br#"{"schema_version":1,"kind":"map-25d","book_id":"synth-v2","asset_id":"p0001-m1","page":1,"title":"Synth Map","grid_unit_ft":5,"ticks_per_cell":8,"north_dir":"up","levels":[{"id":"l1","secret":false,"name":"L1","elevation_ft":0,"floor_height_ft":10,"cols":4,"rows":4,"rooms":[{"id":"r1","secret":false,"name":"Hall","polygon":[[0,0],[16,0],[16,16],[0,16]],"floor_type":"stone","light":"bright","dm_notes":""}],"walls":[{"id":"w1","secret":false,"from":[0,0],"to":[16,0],"kind":"exterior"}],"portals":[],"features":[]}],"links":[]}"#;
            let topo_json = format!(
                r#"{{"schema_version":1,"kind":"map-topology","book_id":"synth-v2","asset_id":"p0001-t1","page":1,"projection":"isometric","nodes":[{{"id":"n1","secret":false,"name":"Stair","level":"l1","elevation_ft":0,"external":{{"asset_id":"{topo_ext_asset}","node_id":"{topo_ext_node}"}},"dm_notes":""}}],"edges":[],"dm_notes":""}}"#
            );
            let orphan_entry = if add_orphan {
                r#",{"asset_id":"p0099-orphan","page":1,"entity_id":"e2","subject_type":"creature","anatomy_and_scale":"s","materials_and_colors":"c","gear_and_pose":"p","lighting_and_mood":"l","composition":"comp","dm_narration_cn":"n","reconstruction_prompt_en":"r","cannot_replace_reason":null}"#
            } else {
                ""
            };
            let vp_json = format!(
                r#"{{"schema_version":1,"kind":"visual-prompts","book_id":"synth-v2","entries":[{{"asset_id":"p0001-a1","page":1,"entity_id":"e1","subject_type":"creature","anatomy_and_scale":"s","materials_and_colors":"c","gear_and_pose":"p","lighting_and_mood":"l","composition":"comp","dm_narration_cn":"n","reconstruction_prompt_en":"r","cannot_replace_reason":null}}{orphan_entry}]}}"#
            );

            let map_sha = sha256_hex(map_json);
            let topo_sha = sha256_hex(topo_json.as_bytes());
            let vp_sha = sha256_hex(vp_json.as_bytes());
            let dummy_img = b"synthetic-webp-placeholder";
            let dummy_img_sha = sha256_hex(dummy_img);
            fs::create_dir_all(idx_dir.join("img")).unwrap();
            fs::write(idx_dir.join("img/p0001-topo.webp"), dummy_img).unwrap();

            let manifest = format!(
                r#"{{"schema_version":2,"id":"synth-v2","slug":"synth-v2","category":"rules","edition":"2024","book_kind":"phb","title":"Synth","asset_version":"2026.12.25-v2","license":"synthetic","source_pages":1,"content_digest":"{cd}","files":{{"index/index.json":{{"sha256":"{ij_sha}","bytes":{}}},"index/synth.pages.md":{{"sha256":"{pg_sha}","bytes":{}}},"index/map.json":{{"sha256":"{map_sha}","bytes":{}}},"index/topo.json":{{"sha256":"{topo_sha}","bytes":{}}},"index/visual-prompts.json":{{"sha256":"{vp_sha}","bytes":{}}},"index/img/p0001-topo.webp":{{"sha256":"{dummy_img_sha}","bytes":{}}}}},"assets":[{{"id":"p0001-m1","page":1,"tier":2,"kind":"map-25d","path":"index/map.json","image_ids":[],"sources":[{{"page":1,"box":[0,0,10,10],"legacy_id":null,"legacy_sha256":null}}],"player":null}},{{"id":"p0001-t1","page":1,"tier":3,"kind":"topology","path":"index/topo.json","image_ids":["p0001-topo-img"],"sources":[{{"page":1,"box":[0,0,10,10],"legacy_id":null,"legacy_sha256":null}}],"player":null}},{{"id":"p0001-a1","page":1,"tier":1,"kind":"visual_prompt","path":"index/visual-prompts.json","image_ids":[],"sources":[{{"page":1,"box":[0,0,10,10],"legacy_id":null,"legacy_sha256":null}}],"player":null}}],"images":[{{"id":"p0001-topo-img","asset_id":"p0001-t1","page":1,"tier":"B","kind":"map","path":"index/img/p0001-topo.webp","visibility":"dm_only","width":16,"height":16,"bytes":{}}}]}}"#,
                index_json.len(),
                pages_md.len(),
                map_json.len(),
                topo_json.len(),
                vp_json.len(),
                dummy_img.len(),
                dummy_img.len(),
            );

            fs::write(idx_dir.join("index.json"), index_json).unwrap();
            fs::write(idx_dir.join("synth.pages.md"), pages_md).unwrap();
            fs::write(idx_dir.join("map.json"), map_json).unwrap();
            fs::write(idx_dir.join("topo.json"), topo_json).unwrap();
            fs::write(idx_dir.join("visual-prompts.json"), vp_json).unwrap();
            fs::write(book_dir.join("book.manifest.json"), manifest).unwrap();
        };

        // Valid topology -> map-25d room external reference passes
        write_book("p0001-m1", "r1", false);
        verify_isolated_v2_trees(&iso).expect("valid synthetic v2 book tree should pass");

        // Self-reference forbidden
        write_book("p0001-t1", "n1", false);
        assert!(verify_isolated_v2_trees(&iso)
            .unwrap_err()
            .contains("self-reference"));

        // Unknown external target rejected
        write_book("p0001-m1", "r-missing", false);
        assert!(verify_isolated_v2_trees(&iso)
            .unwrap_err()
            .contains("unknown target"));

        // Orphan visual-prompts.json entry rejected
        write_book("p0001-m1", "r1", true);
        assert!(verify_isolated_v2_trees(&iso)
            .unwrap_err()
            .contains("orphan"));
    }

    #[test]
    fn r2_m1_structured_player_cannot_replace_layout_required_and_reconciliation() {
        let iso = env::temp_dir().join(format!("talkdnd-dev-r2m1-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&iso);
        let book_dir = iso.join("Adventures").join("synth-r2");
        let idx_dir = book_dir.join("index");
        fs::create_dir_all(idx_dir.join("img")).unwrap();
        let _guard = TempDirGuard(iso.clone());

        let index_json = br#"{"headings":[],"maps":[],"art":[],"figures":[]}"#;
        let pages_md = b"<a id=\"p1\"></a>\n# Page 1\n<a id=\"p2\"></a>\n# Page 2\n";
        let ij_sha = sha256_hex(index_json);
        let pg_sha = sha256_hex(pages_md);
        let mut cd_buf = Vec::new();
        for (rel, sha) in [
            ("index/index.json", ij_sha.as_str()),
            ("index/synth-r2.pages.md", pg_sha.as_str()),
        ] {
            cd_buf.extend_from_slice(rel.as_bytes());
            cd_buf.push(0);
            cd_buf.extend_from_slice(sha.as_bytes());
            cd_buf.push(b'\n');
        }
        let cd = sha256_hex(&cd_buf);

        let dummy_dm = b"dm-webp-bytes";
        let dummy_dm_sha = sha256_hex(dummy_dm);
        let dummy_pl = b"player-webp-bytes";
        let dummy_pl_sha = sha256_hex(dummy_pl);
        fs::write(idx_dir.join("img/p0001-dm.webp"), dummy_dm).unwrap();
        fs::write(idx_dir.join("img/p0002-pl.webp"), dummy_pl).unwrap();

        let vp_json = br#"{"schema_version":1,"kind":"visual-prompts","book_id":"synth-r2","entries":[{"asset_id":"p0001-a1","page":1,"entity_id":"e1","subject_type":"item","anatomy_and_scale":"s","materials_and_colors":"c","gear_and_pose":"p","lighting_and_mood":"l","composition":"comp","dm_narration_cn":"n","reconstruction_prompt_en":"r","cannot_replace_reason":"visual_puzzle"}]}"#;
        let ht_text_sha = sha256_hex(b"Line 1\n");
        let ht_json_real = format!(
            r#"{{"schema_version":1,"kind":"handout-text","book_id":"synth-r2","asset_id":"p0002-h1","page":2,"language":"en","verbatim_text":["Line 1"],"final_lf":true,"line_count":1,"text_sha256":"{ht_text_sha}","layout_required":true,"dm_clue_mapping":[]}}"#
        );

        let vp_sha = sha256_hex(vp_json);
        let ht_sha = sha256_hex(ht_json_real.as_bytes());

        let write_case = |vp_img_ids: &str,
                          ht_img_ids: &str,
                          ht_player_fmt: &str,
                          structured_digest: &str,
                          structured_page: i64,
                          structured_anchor: &str| {
            let structured = format!(
                r#"{{"version":1,"book":"synth-r2","source":{{"content_digest":"{structured_digest}"}},"headings":[{{"page":{structured_page},"anchor":"{structured_anchor}","title":"Page 1"}}],"chapters":[],"maps":[],"figures":[],"statblocks":[],"low_quality_pages":[]}}"#
            );
            let st_sha = sha256_hex(structured.as_bytes());
            fs::write(idx_dir.join("index.json"), index_json).unwrap();
            fs::write(idx_dir.join("synth-r2.pages.md"), pages_md).unwrap();
            fs::write(idx_dir.join("visual-prompts.json"), vp_json).unwrap();
            fs::write(idx_dir.join("handout.json"), &ht_json_real).unwrap();
            fs::write(idx_dir.join("structured.json"), &structured).unwrap();

            let mut files_sha = BTreeMap::new();
            files_sha.insert("index/index.json".to_string(), ij_sha.clone());
            files_sha.insert("index/synth-r2.pages.md".to_string(), pg_sha.clone());
            files_sha.insert("index/visual-prompts.json".to_string(), vp_sha.clone());
            files_sha.insert("index/handout.json".to_string(), ht_sha.clone());
            files_sha.insert("index/structured.json".to_string(), st_sha.clone());
            files_sha.insert("index/img/p0001-dm.webp".to_string(), dummy_dm_sha.clone());
            files_sha.insert("index/img/p0002-pl.webp".to_string(), dummy_pl_sha.clone());

            let mut img_paths = BTreeMap::new();
            img_paths.insert(
                "p0001-dm".to_string(),
                "index/img/p0001-dm.webp".to_string(),
            );
            img_paths.insert(
                "p0002-pl".to_string(),
                "index/img/p0002-pl.webp".to_string(),
            );

            let renderer = if ht_player_fmt == "webp" {
                "webp-clean-1"
            } else {
                "text-lf-1"
            };
            let mut perm_map = BTreeMap::new();
            perm_map.insert("id".to_string(), Json::Str("p0002-player".to_string()));
            perm_map.insert("format".to_string(), Json::Str(ht_player_fmt.to_string()));
            perm_map.insert("renderer".to_string(), Json::Str(renderer.to_string()));
            if ht_player_fmt == "webp" {
                perm_map.insert("image_id".to_string(), Json::Str("p0002-pl".to_string()));
            }
            let ht_iids: Vec<String> = if ht_img_ids.is_empty() {
                vec![]
            } else {
                vec!["p0002-pl".to_string()]
            };
            let in_sha = compute_player_input_sha256_std(
                "synth-r2",
                "2026.12.25-v2",
                "p0002-h1",
                "index/handout.json",
                &ht_iids,
                &perm_map,
                &img_paths,
                &files_sha,
            )
            .unwrap();
            let player_img_field = if ht_player_fmt == "webp" {
                r#","image_id":"p0002-pl""#
            } else {
                r#","image_id":null"#
            };
            let out_sha = if ht_player_fmt == "webp" {
                dummy_pl_sha.as_str()
            } else {
                ht_text_sha.as_str()
            };
            let images_json = if vp_img_ids.is_empty() {
                format!(
                    r#"{{"id":"p0002-pl","asset_id":"p0002-h1","page":2,"tier":"A","kind":"handout","path":"index/img/p0002-pl.webp","visibility":"player","width":16,"height":16,"bytes":{}}}"#,
                    dummy_pl.len()
                )
            } else {
                format!(
                    r#"{{"id":"p0001-dm","asset_id":"p0001-a1","page":1,"tier":"B","kind":"art","path":"index/img/p0001-dm.webp","visibility":"dm_only","width":16,"height":16,"bytes":{}}},{{"id":"p0002-pl","asset_id":"p0002-h1","page":2,"tier":"A","kind":"handout","path":"index/img/p0002-pl.webp","visibility":"player","width":16,"height":16,"bytes":{}}}"#,
                    dummy_dm.len(),
                    dummy_pl.len()
                )
            };

            let manifest = format!(
                r#"{{"schema_version":2,"id":"synth-r2","slug":"synth-r2","category":"adventure","combat_coverage":{{"status":"none","editions":[],"encounters":[],"gaps":[]}},"title":"Synth R2","asset_version":"2026.12.25-v2","license":"synthetic","source_pages":2,"content_digest":"{cd}","files":{{"index/index.json":{{"sha256":"{ij_sha}","bytes":{}}},"index/synth-r2.pages.md":{{"sha256":"{pg_sha}","bytes":{}}},"index/visual-prompts.json":{{"sha256":"{vp_sha}","bytes":{}}},"index/handout.json":{{"sha256":"{ht_sha}","bytes":{}}},"index/structured.json":{{"sha256":"{st_sha}","bytes":{}}},"index/img/p0001-dm.webp":{{"sha256":"{dummy_dm_sha}","bytes":{}}},"index/img/p0002-pl.webp":{{"sha256":"{dummy_pl_sha}","bytes":{}}}}},"assets":[{{"id":"p0001-a1","page":1,"tier":1,"kind":"visual_prompt","path":"index/visual-prompts.json","image_ids":[{vp_img_ids}],"sources":[{{"page":1,"box":[0,0,10,10],"legacy_id":"p0001-a1","legacy_sha256":"{dummy_dm_sha}"}}],"player":null}},{{"id":"p0002-h1","page":2,"tier":3,"kind":"verbatim_handout","path":"index/handout.json","image_ids":[{ht_img_ids}],"sources":[{{"page":2,"box":[0,0,10,10],"legacy_id":"p0002-player","legacy_sha256":"{dummy_pl_sha}"}}],"player":{{"id":"p0002-player","format":"{ht_player_fmt}","renderer":"{renderer}"{player_img_field},"input_sha256":"{in_sha}","output_sha256":"{out_sha}"}}}}],"images":[{images_json}]}}"#,
                index_json.len(),
                pages_md.len(),
                vp_json.len(),
                ht_json_real.len(),
                structured.len(),
                dummy_dm.len(),
                dummy_pl.len(),
            );
            fs::write(book_dir.join("book.manifest.json"), manifest).unwrap();
        };

        // 1. Valid case: cannot_replace_reason + image_ids, layout_required + webp permit + valid structured.json
        write_case(r#""p0001-dm""#, r#""p0002-pl""#, "webp", &cd, 1, "p1");
        verify_isolated_v2_trees(&iso).expect("valid R2-m1 case should pass");

        // 2. cannot_replace_reason with empty image_ids rejected
        write_case("", r#""p0002-pl""#, "webp", &cd, 1, "p1");
        assert!(verify_isolated_v2_trees(&iso)
            .unwrap_err()
            .contains("cannot_replace_reason"));

        // 3. layout_required=true with txt player permit rejected
        write_case(r#""p0001-dm""#, r#""p0002-pl""#, "txt", &cd, 1, "p1");
        assert!(verify_isolated_v2_trees(&iso)
            .unwrap_err()
            .contains("layout_required=true forbids txt"));

        // 4. structured.json digest mismatch rejected
        write_case(
            r#""p0001-dm""#,
            r#""p0002-pl""#,
            "webp",
            "0000000000000000000000000000000000000000000000000000000000000000",
            1,
            "p1",
        );
        assert!(verify_isolated_v2_trees(&iso)
            .unwrap_err()
            .contains("source.content_digest"));

        // 5. structured.json page out of bounds rejected
        write_case(r#""p0001-dm""#, r#""p0002-pl""#, "webp", &cd, 99, "p99");
        assert!(verify_isolated_v2_trees(&iso)
            .unwrap_err()
            .contains("out of bounds"));

        // 6. structured.json bad anchor rejected
        write_case(r#""p0001-dm""#, r#""p0002-pl""#, "webp", &cd, 1, "p2");
        assert!(verify_isolated_v2_trees(&iso)
            .unwrap_err()
            .contains("anchor"));

        // 7. v1 baseline reconciliation (100% sources + public IDs)
        write_case(r#""p0001-dm""#, r#""p0002-pl""#, "webp", &cd, 1, "p1");
        let v1_iso = env::temp_dir().join(format!("talkdnd-dev-r2m1-v1-{}", std::process::id()));
        let _ = fs::remove_dir_all(&v1_iso);
        let v1_book = v1_iso.join("Adventures").join("synth-r2");
        fs::create_dir_all(&v1_book).unwrap();
        let _v1_guard = TempDirGuard(v1_iso.clone());
        let v1_manifest = format!(
            r#"{{"schema_version":1,"id":"synth-r2","slug":"synth-r2","files":{{"index/img/p0001-a1.webp":{{"sha256":"{dummy_dm_sha}","bytes":{}}},"index/img/p0002-player.webp":{{"sha256":"{dummy_pl_sha}","bytes":{}}}}},"images":[{{"id":"p0001-a1","path":"index/img/p0001-a1.webp","visibility":"dm_only"}},{{"id":"p0002-player","path":"index/img/p0002-player.webp","visibility":"player"}}]}}"#,
            dummy_dm.len(),
            dummy_pl.len()
        );
        fs::write(v1_book.join("book.manifest.json"), v1_manifest).unwrap();
        assert_eq!(reconcile_v1_baseline_trees(&v1_iso, &iso).unwrap(), (2, 1));
    }

    #[test]
    fn r2_m2_non_locked_zips_are_security_audited_without_inflating_locked_count() {
        let dir = env::temp_dir().join(format!("talkdnd-dev-r2m2-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let _guard = TempDirGuard(dir.clone());

        let locked_zip = dir.join("bundle-v2.zip");
        let ok_other_zip = dir.join("bundle-v1.zip");
        let good = build_minimal_zip(
            b"Rules/2014/phb/book.manifest.json",
            b"Rules/2014/phb/book.manifest.json",
            0,
            0,
        );
        fs::write(&locked_zip, &good).unwrap();
        fs::write(&ok_other_zip, &good).unwrap();

        assert_eq!(non_locked_zip_cap(&locked_zip), MAX_V2_ARCHIVE_BYTES);
        assert_eq!(non_locked_zip_cap(&ok_other_zip), MAX_V1_ARCHIVE_BYTES);

        let mut locked_set = BTreeSet::new();
        locked_set.insert(locked_zip.clone());
        assert_eq!(audit_non_locked_zips(&dir, &locked_set).unwrap(), 1);

        // Tampered non-locked zip (encrypted) must fail audit
        let bad = build_minimal_zip(
            b"Rules/2014/phb/book.manifest.json",
            b"Rules/2014/phb/book.manifest.json",
            0x0001,
            0,
        );
        fs::write(&ok_other_zip, &bad).unwrap();
        assert!(audit_non_locked_zips(&dir, &locked_set)
            .unwrap_err()
            .contains("encrypted"));
    }

    #[test]
    fn zip_security_rejects_unsupported_compression_method_and_disallowed_dirs() {
        let mut bad_cd_method = build_minimal_zip(
            b"Rules/2014/phb/book.manifest.json",
            b"Rules/2014/phb/book.manifest.json",
            0,
            0,
        );
        // LFH method is at offset 8..10; CD starts at 30 + name.len(), CD method at +10..+12
        let name_len = b"Rules/2014/phb/book.manifest.json".len();
        let cd_off = 30 + name_len;
        bad_cd_method[8..10].copy_from_slice(&14u16.to_le_bytes()); // LZMA
        bad_cd_method[cd_off + 10..cd_off + 12].copy_from_slice(&14u16.to_le_bytes());
        assert!(parse_zip_central_directory(&bad_cd_method)
            .unwrap_err()
            .contains("unsupported ZIP compression method 14"));

        let mut method_mismatch = build_minimal_zip(
            b"Rules/2014/phb/book.manifest.json",
            b"Rules/2014/phb/book.manifest.json",
            0,
            0,
        );
        method_mismatch[8..10].copy_from_slice(&8u16.to_le_bytes()); // LFH=DEFLATE, CD=STORE
        assert!(parse_zip_central_directory(&method_mismatch)
            .unwrap_err()
            .contains("compression method mismatch"));

        // Disallowed directory entry must fail whitelist audit
        assert!(is_allowed_bundle_dir("Rules/2014/phb/index"));
        assert!(!is_allowed_bundle_dir("Saves/2026-01-01"));
        assert!(!is_allowed_bundle_dir("Adventures/demo/index/fixes"));
        let dir = env::temp_dir().join(format!("talkdnd-dev-dirwl-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let _guard = TempDirGuard(dir.clone());
        let bad_dir_zip = dir.join("bad-dir.zip");
        let bad_dir = build_minimal_zip(b"Saves/secret/", b"Saves/secret/", 0, 0);
        fs::write(&bad_dir_zip, &bad_dir).unwrap();
        assert!(audit_zip_whitelist(&bad_dir_zip)
            .unwrap_err()
            .contains("disallowed archive directory"));
    }

    #[test]
    fn m02_structured_non_array_and_reconciliation_negative_cases_fail() {
        let root = env::temp_dir().join(format!("talkdnd-dev-m02-neg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let v1_book = root.join("v1").join("Adventures").join("b1");
        let v2_book = root.join("v2").join("Adventures").join("b1");
        fs::create_dir_all(&v1_book).unwrap();
        fs::create_dir_all(v2_book.join("index")).unwrap();
        let _guard = TempDirGuard(root.clone());

        let s1 = sha256_hex(b"img1");
        let s2 = sha256_hex(b"img2");
        let v1_manifest = format!(
            r#"{{"schema_version":1,"id":"b1","slug":"b1","files":{{"index/img/p1.webp":{{"sha256":"{s1}","bytes":4}},"index/img/p2.webp":{{"sha256":"{s2}","bytes":4}}}},"images":[{{"id":"p0001-a1","page":1,"path":"index/img/p1.webp","visibility":"dm_only"}},{{"id":"p0002-pl","page":2,"path":"index/img/p2.webp","visibility":"player"}}]}}"#
        );
        fs::write(v1_book.join("book.manifest.json"), &v1_manifest).unwrap();

        // 1. Missing v1 source
        fs::write(
            v2_book.join("book.manifest.json"),
            format!(
                r#"{{"schema_version":2,"id":"b1","assets":[{{"id":"p0001-a1","sources":[{{"page":1,"legacy_id":"p0001-a1","legacy_sha256":"{s1}"}}],"player":null}}]}}"#
            ),
        )
        .unwrap();
        assert!(
            reconcile_v1_baseline_trees(&root.join("v1"), &root.join("v2"))
                .unwrap_err()
                .contains("missing v1 source")
        );

        // 2. Mismatched legacy_sha256
        fs::write(
            v2_book.join("book.manifest.json"),
            format!(
                r#"{{"schema_version":2,"id":"b1","assets":[{{"id":"p0001-a1","sources":[{{"page":1,"legacy_id":"p0001-a1","legacy_sha256":"{s2}"}}],"player":null}},{{"id":"p0002-h1","sources":[{{"page":2,"legacy_id":"p0002-pl","legacy_sha256":"{s2}"}}],"player":{{"id":"p0002-pl"}}}}]}}"#
            ),
        )
        .unwrap();
        assert!(
            reconcile_v1_baseline_trees(&root.join("v1"), &root.join("v2"))
                .unwrap_err()
                .contains("legacy_sha256")
        );

        // 3. Mismatched source.page
        fs::write(
            v2_book.join("book.manifest.json"),
            format!(
                r#"{{"schema_version":2,"id":"b1","assets":[{{"id":"p0001-a1","sources":[{{"page":9,"legacy_id":"p0001-a1","legacy_sha256":"{s1}"}}],"player":null}},{{"id":"p0002-h1","sources":[{{"page":2,"legacy_id":"p0002-pl","legacy_sha256":"{s2}"}}],"player":{{"id":"p0002-pl"}}}}]}}"#
            ),
        )
        .unwrap();
        assert!(
            reconcile_v1_baseline_trees(&root.join("v1"), &root.join("v2"))
                .unwrap_err()
                .contains("source page")
        );

        // 4. Duplicate legacy_id
        fs::write(
            v2_book.join("book.manifest.json"),
            format!(
                r#"{{"schema_version":2,"id":"b1","assets":[{{"id":"p0001-a1","sources":[{{"page":1,"legacy_id":"p0001-a1","legacy_sha256":"{s1}"}},{{"page":1,"legacy_id":"p0001-a1","legacy_sha256":"{s1}"}}],"player":null}},{{"id":"p0002-h1","sources":[{{"page":2,"legacy_id":"p0002-pl","legacy_sha256":"{s2}"}}],"player":{{"id":"p0002-pl"}}}}]}}"#
            ),
        )
        .unwrap();
        assert!(
            reconcile_v1_baseline_trees(&root.join("v1"), &root.join("v2"))
                .unwrap_err()
                .contains("duplicate legacy_id")
        );

        // 5. Orphan/forged legacy_id not in v1 baseline
        fs::write(
            v2_book.join("book.manifest.json"),
            format!(
                r#"{{"schema_version":2,"id":"b1","assets":[{{"id":"p0001-a1","sources":[{{"page":1,"legacy_id":"p0001-a1","legacy_sha256":"{s1}"}},{{"page":1,"legacy_id":"p0099-forged","legacy_sha256":"{s1}"}}],"player":null}},{{"id":"p0002-h1","sources":[{{"page":2,"legacy_id":"p0002-pl","legacy_sha256":"{s2}"}}],"player":{{"id":"p0002-pl"}}}}]}}"#
            ),
        )
        .unwrap();
        assert!(
            reconcile_v1_baseline_trees(&root.join("v1"), &root.join("v2"))
                .unwrap_err()
                .contains("orphan legacy_id")
        );

        // 6. Missing public player ID
        fs::write(
            v2_book.join("book.manifest.json"),
            format!(
                r#"{{"schema_version":2,"id":"b1","assets":[{{"id":"p0001-a1","sources":[{{"page":1,"legacy_id":"p0001-a1","legacy_sha256":"{s1}"}}],"player":null}},{{"id":"p0002-h1","sources":[{{"page":2,"legacy_id":"p0002-pl","legacy_sha256":"{s2}"}}],"player":null}}]}}"#
            ),
        )
        .unwrap();
        assert!(
            reconcile_v1_baseline_trees(&root.join("v1"), &root.join("v2"))
                .unwrap_err()
                .contains("public player ID")
        );

        // 7. Non-array sections in structured.json must be rejected
        fs::write(
            v2_book.join("index/b1.pages.md"),
            "<a id=\"p1\"></a>\n# P1\n",
        )
        .unwrap();
        let mut mobj = BTreeMap::new();
        mobj.insert("id".to_string(), Json::Str("b1".to_string()));
        mobj.insert("slug".to_string(), Json::Str("b1".to_string()));
        mobj.insert("source_pages".to_string(), Json::Int(1));
        fs::write(
            v2_book.join("index/structured.json"),
            r#"{"version":1,"book":"b1","source":{"content_digest":"abc"},"headings":{}}"#,
        )
        .unwrap();
        assert!(verify_v2_structured_index(&v2_book, &mobj, "abc")
            .unwrap_err()
            .contains("headings must be array"));
        fs::write(
            v2_book.join("index/structured.json"),
            r#"{"version":1,"book":"b1","source":{"content_digest":"abc"},"headings":[],"low_quality_pages":"bad"}"#,
        )
        .unwrap();
        assert!(verify_v2_structured_index(&v2_book, &mobj, "abc")
            .unwrap_err()
            .contains("low_quality_pages must be array"));
    }

    #[test]
    fn v1_reconciliation_with_audited_writeoffs_validates_partition_and_rejects_tampering() {
        let root = env::temp_dir().join(format!("talkdnd-dev-wo-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let v1_book = root.join("v1").join("Adventures").join("b1");
        let v2_book = root.join("v2").join("Adventures").join("b1");
        fs::create_dir_all(&v1_book).unwrap();
        fs::create_dir_all(v2_book.join("index")).unwrap();
        let _guard = TempDirGuard(root.clone());

        let s1 = sha256_hex(b"img1");
        let s2 = sha256_hex(b"img2");
        let s3 = sha256_hex(b"img3");
        let v1_manifest = format!(
            r#"{{"schema_version":1,"id":"b1","slug":"b1","files":{{"index/img/p1.webp":{{"sha256":"{s1}","bytes":4}},"index/img/p2.webp":{{"sha256":"{s2}","bytes":4}},"index/img/p3.webp":{{"sha256":"{s3}","bytes":4}}}},"images":[{{"id":"p0001-a1","page":1,"path":"index/img/p1.webp","visibility":"dm_only"}},{{"id":"p0002-pl","page":2,"path":"index/img/p2.webp","visibility":"player"}},{{"id":"p0003-wo","page":3,"path":"index/img/p3.webp","visibility":"dm_only"}}]}}"#
        );
        fs::write(v1_book.join("book.manifest.json"), &v1_manifest).unwrap();
        fs::write(
            v2_book.join("book.manifest.json"),
            format!(
                r#"{{"schema_version":2,"id":"b1","assets":[{{"id":"p0001-a1","sources":[{{"page":1,"legacy_id":"p0001-a1","legacy_sha256":"{s1}"}}],"player":null}},{{"id":"p0002-h1","sources":[{{"page":2,"legacy_id":"p0002-pl","legacy_sha256":"{s2}"}}],"player":{{"id":"p0002-pl"}}}}]}}"#
            ),
        )
        .unwrap();

        // 1. Valid audited writeoff passes exact partition (2 active + 1 writeoff == 3 v1)
        let wo_path = root.join("writeoffs.json");
        fs::write(
            &wo_path,
            format!(
                r#"{{"schema_version":1,"writeoffs":[{{"book_id":"b1","legacy_id":"p0003-wo","legacy_sha256":"{s3}","page":3,"reason":"writeoff_non_illustration"}}]}}"#
            ),
        )
        .unwrap();
        assert_eq!(
            reconcile_v1_baseline_trees_with_writeoffs(
                &root.join("v1"),
                &root.join("v2"),
                Some(&wo_path)
            )
            .unwrap(),
            (3, 1, 1)
        );

        // 2. Tampered sha256 fails
        fs::write(
            &wo_path,
            format!(
                r#"{{"schema_version":1,"writeoffs":[{{"book_id":"b1","legacy_id":"p0003-wo","legacy_sha256":"{s1}","page":3,"reason":"writeoff_non_illustration"}}]}}"#
            ),
        )
        .unwrap();
        assert!(reconcile_v1_baseline_trees_with_writeoffs(
            &root.join("v1"),
            &root.join("v2"),
            Some(&wo_path)
        )
        .unwrap_err()
        .contains("legacy_sha256"));

        // 3. Tampered page fails
        fs::write(
            &wo_path,
            format!(
                r#"{{"schema_version":1,"writeoffs":[{{"book_id":"b1","legacy_id":"p0003-wo","legacy_sha256":"{s3}","page":9,"reason":"writeoff_non_illustration"}}]}}"#
            ),
        )
        .unwrap();
        assert!(reconcile_v1_baseline_trees_with_writeoffs(
            &root.join("v1"),
            &root.join("v2"),
            Some(&wo_path)
        )
        .unwrap_err()
        .contains("page"));

        // 4. Overlap with active v2 source fails
        fs::write(
            &wo_path,
            format!(
                r#"{{"schema_version":1,"writeoffs":[{{"book_id":"b1","legacy_id":"p0001-a1","legacy_sha256":"{s1}","page":1,"reason":"dup"}},{{"book_id":"b1","legacy_id":"p0003-wo","legacy_sha256":"{s3}","page":3,"reason":"wo"}}]}}"#
            ),
        )
        .unwrap();
        assert!(reconcile_v1_baseline_trees_with_writeoffs(
            &root.join("v1"),
            &root.join("v2"),
            Some(&wo_path)
        )
        .unwrap_err()
        .contains("overlaps"));

        // 5. Writeoff targeting a v1 public player ID fails
        fs::write(
            &wo_path,
            format!(
                r#"{{"schema_version":1,"writeoffs":[{{"book_id":"b1","legacy_id":"p0002-pl","legacy_sha256":"{s2}","page":2,"reason":"bad"}}]}}"#
            ),
        )
        .unwrap();
        assert!(reconcile_v1_baseline_trees_with_writeoffs(
            &root.join("v1"),
            &root.join("v2"),
            Some(&wo_path)
        )
        .unwrap_err()
        .contains("public player ID"));

        // 6. Strict writeoffs schema validation (m1): bare array, bad schema_version,
        // total_writeoffs mismatch, and non-integer/non-positive page must all fail
        fs::write(
            &wo_path,
            format!(
                r#"[{{"book_id":"b1","legacy_id":"p0003-wo","legacy_sha256":"{s3}","page":3,"reason":"wo"}}]"#
            ),
        )
        .unwrap();
        assert!(parse_v1_writeoffs(&wo_path)
            .unwrap_err()
            .contains("root must be JSON object"));

        fs::write(
            &wo_path,
            format!(
                r#"{{"schema_version":2,"writeoffs":[{{"book_id":"b1","legacy_id":"p0003-wo","legacy_sha256":"{s3}","page":3,"reason":"wo"}}]}}"#
            ),
        )
        .unwrap();
        assert!(parse_v1_writeoffs(&wo_path)
            .unwrap_err()
            .contains("schema_version must be 1"));

        fs::write(
            &wo_path,
            format!(
                r#"{{"schema_version":1,"total_writeoffs":99,"writeoffs":[{{"book_id":"b1","legacy_id":"p0003-wo","legacy_sha256":"{s3}","page":3,"reason":"wo"}}]}}"#
            ),
        )
        .unwrap();
        assert!(parse_v1_writeoffs(&wo_path)
            .unwrap_err()
            .contains("total_writeoffs"));

        fs::write(
            &wo_path,
            format!(
                r#"{{"schema_version":1,"total_writeoffs":1,"writeoffs":[{{"book_id":"b1","legacy_id":"p0003-wo","legacy_sha256":"{s3}","page":"3","reason":"wo"}}]}}"#
            ),
        )
        .unwrap();
        assert!(parse_v1_writeoffs(&wo_path)
            .unwrap_err()
            .contains("page must be positive integer"));

        fs::write(
            &wo_path,
            format!(
                r#"{{"schema_version":1,"total_writeoffs":1,"writeoffs":[{{"book_id":"b1","legacy_id":"p0003-wo","legacy_sha256":"{s3}","page":0,"reason":"wo"}}]}}"#
            ),
        )
        .unwrap();
        assert!(parse_v1_writeoffs(&wo_path)
            .unwrap_err()
            .contains("page must be positive"));
    }
}
