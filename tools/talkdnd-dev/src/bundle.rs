//! Offline verification of bundled licensed asset archives and lockfiles.
//!
//! Standard-library only (0 third-party dependencies). Inspects every `.zip`
//! archive's central directory against the path whitelist (zero forbidden
//! files, symlinks, traversals, or case collisions), then runs an isolated
//! end-to-end check using matching-version `talkdnd` and `combat-sim` binaries:
//!   1. `talkdnd asset install all --from-dir <dir>`
//!   2. `talkdnd asset verify --json`
//!   3. `talkdnd library scan` & `library packs`
//!   4. `combat-sim content pack verify` (verifying non-empty FULL pack set)
//!   5. `combat-sim content check` for both `5e-full` and `5.5e-full`.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::repo_root;

const EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
const CD_SIG: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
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

    // Step 1: Audit every .zip archive in <dir> (or <dir>/archives if present)
    let mut zip_dir = dir.clone();
    let mut zips = collect_zips(&zip_dir)?;
    if zips.is_empty() && dir.join("archives").is_dir() {
        zip_dir = dir.join("archives");
        zips = collect_zips(&zip_dir)?;
    }
    if zips.is_empty() {
        return Err(format!("no .zip archives found in {}", dir.display()));
    }

    let mut total_entries = 0usize;
    for zip_path in &zips {
        let count = audit_zip_whitelist(zip_path)?;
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

    // Step 4: Offline install & verify via talkdnd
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
            "--json",
        ],
        "talkdnd asset verify --json",
    )?;
    if !verify_out.contains("\"ok\": true") {
        return Err(format!(
            "talkdnd asset verify --json did not report ok=true:\n{verify_out}"
        ));
    }
    println!("asset install + verify OK");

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
    let has_2014_pack = lock_text.contains("full-2014-");
    let has_2024_pack = lock_text.contains("full-2024-");
    if has_2014_pack && !packs_out.contains("full-2014-") {
        return Err(format!(
            "library packs did not list unlocked 2014 pack:\n{packs_out}"
        ));
    }
    if has_2024_pack && !packs_out.contains("full-2024-") {
        return Err(format!(
            "library packs did not list unlocked 2024 pack:\n{packs_out}"
        ));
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
            .ok_or_else(|| format!("talkdnd new did not report save slot:\n{new_out}"))?;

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
                "combat-sim content pack verify ({ruleset}) did not load any `{expected_prefix}*` pack:\n{pv_out}"
            ));
        }
        let cc_out = run_checked(
            &combat,
            &["--campaign", camp_str, "content", "check"],
            &format!("combat-sim content check ({ruleset})"),
        )?;
        if !cc_out.contains("content check: 0 error(s)") {
            return Err(format!(
                "combat-sim content check ({ruleset}) did not report 0 error(s):\n{cc_out}"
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
                    .ok_or_else(|| {
                        format!("talkdnd new ({slug}) did not report save slot:\n{new_out}")
                    })?;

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
                        "talkdnd start ({slug}, {ruleset}) reported unexpected integrity warning:\n{start_out}"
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
                        "combat-sim content check ({slug}, {ruleset}) did not report 0 error(s):\n{cc_out}"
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
        zips.len(),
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

fn run_checked(bin: &Path, args: &[&str], label: &str) -> Result<String, String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .map_err(|e| format!("{label}: failed to spawn {}: {e}", bin.display()))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        return Err(format!(
            "{label} failed (exit {:?}):\nstdout:\n{stdout}\nstderr:\n{stderr}",
            out.status.code()
        ));
    }
    Ok(stdout)
}

/// Pure-std ZIP Central Directory whitelist audit.
pub fn audit_zip_whitelist(zip_path: &Path) -> Result<usize, String> {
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

struct CdEntry {
    name: String,
    created_by_unix: bool,
    external_attrs: u32,
}

fn parse_zip_central_directory(data: &[u8]) -> Result<Vec<CdEntry>, String> {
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
    let total_entries = u16::from_le_bytes([data[pos + 10], data[pos + 11]]) as usize;
    let cd_size = u32::from_le_bytes([
        data[pos + 12],
        data[pos + 13],
        data[pos + 14],
        data[pos + 15],
    ]) as usize;
    let cd_offset = u32::from_le_bytes([
        data[pos + 16],
        data[pos + 17],
        data[pos + 18],
        data[pos + 19],
    ]) as usize;

    if cd_offset.saturating_add(cd_size) > data.len() {
        return Err("ZIP central directory out of bounds".to_string());
    }

    let mut out = Vec::with_capacity(total_entries);
    let mut cursor = cd_offset;
    let cd_end = cd_offset + cd_size;
    while cursor < cd_end {
        if cursor + 46 > cd_end || data[cursor..cursor + 4] != CD_SIG {
            return Err("invalid ZIP central directory header".to_string());
        }
        let version_made_by = u16::from_le_bytes([data[cursor + 4], data[cursor + 5]]);
        let created_by_unix = (version_made_by >> 8) == 3;
        let name_len = u16::from_le_bytes([data[cursor + 28], data[cursor + 29]]) as usize;
        let extra_len = u16::from_le_bytes([data[cursor + 30], data[cursor + 31]]) as usize;
        let comment_len = u16::from_le_bytes([data[cursor + 32], data[cursor + 33]]) as usize;
        let external_attrs = u32::from_le_bytes([
            data[cursor + 38],
            data[cursor + 39],
            data[cursor + 40],
            data[cursor + 41],
        ]);
        let name_start = cursor + 46;
        let name_end = name_start + name_len;
        if name_end + extra_len + comment_len > cd_end {
            return Err("truncated ZIP central directory entry".to_string());
        }
        let name = String::from_utf8(data[name_start..name_end].to_vec())
            .map_err(|_| "non-UTF-8 entry name in ZIP".to_string())?;
        out.push(CdEntry {
            name,
            created_by_unix,
            external_attrs,
        });
        cursor = name_end + extra_len + comment_len;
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

/// Minimal pure-std extraction of `combat_coverage.{status, editions}` from `book.manifest.json`.
fn parse_adventure_combat_coverage(manifest: &str) -> Option<(String, Vec<String>)> {
    let key_pos = manifest.find("\"combat_coverage\"")?;
    let rest = &manifest[key_pos + "\"combat_coverage\"".len()..];
    let open_rel = rest.find('{')?;
    let obj_slice = extract_balanced_block(&rest[open_rel..], b'{', b'}')?;

    let status = extract_json_string_field(obj_slice, "status")?;
    let editions = extract_json_string_array_field(obj_slice, "editions").unwrap_or_default();
    Some((status, editions))
}

fn extract_balanced_block(s: &str, open: u8, close: u8) -> Option<&str> {
    let bytes = s.as_bytes();
    if bytes.first().copied() != Some(open) {
        return None;
    }
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escape = false;
    for (i, &b) in bytes.iter().enumerate() {
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        if b == b'"' {
            in_str = true;
        } else if b == open {
            depth += 1;
        } else if b == close {
            depth -= 1;
            if depth == 0 {
                return Some(&s[..=i]);
            }
        }
    }
    None
}

fn extract_json_string_field(obj: &str, field: &str) -> Option<String> {
    let needle = format!("\"{field}\"");
    let pos = obj.find(&needle)?;
    let after_key = &obj[pos + needle.len()..];
    let colon = after_key.find(':')?;
    let val = after_key[colon + 1..].trim_start();
    parse_json_string_literal(val).map(|(s, _)| s)
}

fn extract_json_string_array_field(obj: &str, field: &str) -> Option<Vec<String>> {
    let needle = format!("\"{field}\"");
    let pos = obj.find(&needle)?;
    let after_key = &obj[pos + needle.len()..];
    let colon = after_key.find(':')?;
    let val = after_key[colon + 1..].trim_start();
    let arr = extract_balanced_block(val, b'[', b']')?;
    let mut out = Vec::new();
    let mut cur = &arr[1..arr.len().saturating_sub(1)];
    while let Some(q) = cur.find('"') {
        let (s, consumed) = parse_json_string_literal(&cur[q..])?;
        out.push(s);
        cur = &cur[q + consumed..];
    }
    Some(out)
}

fn parse_json_string_literal(s: &str) -> Option<(String, usize)> {
    if !s.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut escape = false;
    for (idx, ch) in s[1..].char_indices() {
        if escape {
            out.push(ch);
            escape = false;
        } else if ch == '\\' {
            escape = true;
        } else if ch == '"' {
            return Some((out, idx + 2));
        } else {
            out.push(ch);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
