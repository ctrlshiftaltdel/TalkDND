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
                    "usage: talkdnd-dev verify-bundle <dir> [--lock <file>] [--talkdnd <bin>] [--combat-sim <bin>] (unknown flag `{flag}`)"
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

    let dir = bundle_dir.ok_or_else(|| {
        "usage: talkdnd-dev verify-bundle <dir> [--lock <file>] [--talkdnd <bin>] [--combat-sim <bin>]"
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

    // Step 1: Audit ONLY the .zip archives referenced by the lockfile (multi-gen safe)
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
        actual_pairs.insert((bid, bver));
    }
    if actual_pairs != expected_pairs {
        return Err(format!(
            "asset verify bundles set mismatch: expected {expected_pairs:?}, got {actual_pairs:?}"
        ));
    }
    verify_isolated_v2_trees(&iso_root)?;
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
/// Walk installed Rules (2014 & 2024) and Adventures in `iso_root` and validate every
/// v2 `book.manifest.json`, its referenced visual JSON files, `files` closure, and
/// cross-asset `external.{asset_id, node_id}` references.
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
        // Verify files closure on disk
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
                if fbytes.len() as i64 != exp_bytes || sha256_hex(&fbytes) != exp_sha {
                    return Err(format!(
                        "v2 file `{rel}` in {} failed size/sha256 check",
                        book_dir.display()
                    ));
                }
            }
        }
        // Validate all referenced visual JSON files and collect topology nodes for external checks
        let mut validated_paths = BTreeSet::new();
        let mut topo_nodes: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut topo_externals: Vec<(String, String, String)> = Vec::new();
        if let Some(assets) = mobj.get("assets").and_then(Json::as_arr) {
            for a in assets {
                let Some(ao) = a.as_obj() else { continue };
                let Some(rel) = ao.get("path").and_then(Json::as_str) else {
                    continue;
                };
                if !validated_paths.insert(rel.to_string()) {
                    continue;
                }
                let ap = book_dir.join(rel);
                let abytes =
                    fs::read(&ap).map_err(|e| format!("read v2 asset {}: {e}", ap.display()))?;
                visual::validate_any_v2_bytes(&abytes)
                    .map_err(|f| format!("v2 asset `{rel}` validation failed: {:?}", f.errors))?;
                if let Ok(adoc) = json::parse_strict_json_bytes(&abytes) {
                    if let Some(aobj) = adoc.as_obj() {
                        if aobj.get("kind").and_then(Json::as_str) == Some("map-topology") {
                            let aid = aobj
                                .get("asset_id")
                                .and_then(Json::as_str)
                                .unwrap_or("")
                                .to_string();
                            let mut nset = BTreeSet::new();
                            if let Some(nodes) = aobj.get("nodes").and_then(Json::as_arr) {
                                for n in nodes {
                                    if let Some(no) = n.as_obj() {
                                        if let Some(nid) = no.get("id").and_then(Json::as_str) {
                                            nset.insert(nid.to_string());
                                        }
                                        if let Some(ext) = no.get("external").and_then(Json::as_obj)
                                        {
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
                                            topo_externals.push((aid.clone(), ea, en));
                                        }
                                    }
                                }
                            }
                            topo_nodes.insert(aid, nset);
                        }
                    }
                }
            }
        }
        for (src_aid, ext_aid, ext_nid) in topo_externals {
            match topo_nodes.get(&ext_aid) {
                None => {
                    return Err(format!(
                        "topology `{src_aid}` external references unknown topology asset `{ext_aid}`"
                    ));
                }
                Some(nset) if !nset.contains(&ext_nid) => {
                    return Err(format!(
                        "topology `{src_aid}` external references unknown node `{ext_nid}` in `{ext_aid}`"
                    ));
                }
                _ => {}
            }
        }
    }
    Ok(())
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
}
