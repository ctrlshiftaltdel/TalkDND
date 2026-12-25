//! Bundled licensed asset management: lockfile parsing, offline verification,
//! transactional install/upgrade/uninstall, and safe archive extraction.
//!
//! All mutable asset state lives under `.talkdnd/assets/` and local overrides
//! live under `.talkdnd/overrides/<book-id>/`. This module never modifies
//! `Saves/` and never prints book prose or download credentials.

use anyhow::{anyhow, bail, Context, Result};
use combat_sim::content::pack::{ContentPack, Distribution};
use combat_sim::fsutil::atomic_write;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

pub const LOCK_FILE: &str = "assets-lock.json";
pub const ASSETS_STATE_DIR: &str = ".talkdnd/assets";
pub const OVERRIDES_DIR: &str = ".talkdnd/overrides";
pub const SCHEMA_VERSION: u32 = 1;

const MAX_ARCHIVE_ENTRIES: usize = 10_000;
const MAX_ARCHIVE_UNPACKED_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const INSTALLED_FILE: &str = "installed.json";
const TX_FILE: &str = "tx.json";
const LOCK_GUARD_FILE: &str = "asset.lock";

// ---------------------------------------------------------------------------
// Schema v1 types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetsLock {
    pub schema_version: u32,
    pub catalog_version: String,
    #[serde(default)]
    pub bundles: Vec<BundleLock>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleLock {
    pub id: String,
    pub version: String,
    pub min_cli_version: String,
    pub format: String,
    pub url: String,
    pub bytes: u64,
    pub unpacked_bytes: u64,
    pub sha256: String,
    #[serde(default)]
    pub books: Vec<LockedBook>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockedBook {
    pub id: String,
    pub asset_version: String,
    pub manifest_path: String,
    pub manifest_sha256: String,
    #[serde(default)]
    pub pack_id: Option<String>,
    #[serde(default)]
    pub pack_path: Option<String>,
    #[serde(default)]
    pub pack_sha256: Option<String>,
    #[serde(default)]
    pub pack_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookManifest {
    pub schema_version: u32,
    pub id: String,
    pub slug: String,
    pub category: String,
    pub title: String,
    pub asset_version: String,
    pub license: String,
    #[serde(default)]
    pub edition: Option<String>,
    #[serde(default)]
    pub book_kind: Option<String>,
    pub source_pages: u32,
    pub content_digest: String,
    #[serde(default)]
    pub combat_coverage: Option<CombatCoverage>,
    #[serde(default)]
    pub files: BTreeMap<String, ManifestFileEntry>,
    #[serde(default)]
    pub images: Vec<ManifestImage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatCoverage {
    pub status: String,
    #[serde(default)]
    pub editions: Vec<String>,
    #[serde(default)]
    pub encounters: Vec<String>,
    #[serde(default)]
    pub gaps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestFileEntry {
    pub sha256: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestImage {
    pub id: String,
    pub page: u32,
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    pub path: String,
    pub visibility: String,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub bytes: Option<u64>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub dm_path: Option<String>,
    #[serde(default)]
    pub player_path: Option<String>,
    #[serde(default)]
    pub native_player_path: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstalledState {
    pub schema_version: u32,
    #[serde(default)]
    pub bundles: BTreeMap<String, InstalledBundle>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledBundle {
    pub id: String,
    pub version: String,
    pub archive_sha256: String,
    pub installed_at: String,
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    #[serde(default)]
    pub book_dirs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TxJournal {
    bundle_id: String,
    version: String,
    backup_dir: String,
    stage_dir: String,
    replaced_files: Vec<String>,
    added_files: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ManagedBookCheck {
    pub locked: LockedBook,
    pub bundle_id: String,
    pub bundle_version: String,
    pub book_dir: String,
    pub manifest: Option<BookManifest>,
    pub ok: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BundleStatus {
    NotInstalled,
    Installed,
    UpdateAvailable { installed_version: String },
    Corrupted(String),
    Conflict(String),
    Incompatible { min_cli_version: String },
}

impl BundleStatus {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotInstalled => "not_installed",
            Self::Installed => "installed",
            Self::UpdateAvailable { .. } => "update_available",
            Self::Corrupted(_) => "corrupted",
            Self::Conflict(_) => "conflict",
            Self::Incompatible { .. } => "incompatible",
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::NotInstalled => "未安装".to_string(),
            Self::Installed => "已装".to_string(),
            Self::UpdateAvailable { installed_version } => {
                format!("待更新（当前 {installed_version}）")
            }
            Self::Corrupted(reason) => format!("损坏（{reason}）"),
            Self::Conflict(reason) => format!("冲突（{reason}）"),
            Self::Incompatible { min_cli_version } => {
                format!("不兼容（需要 CLI >= {min_cli_version}）")
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Write Lock (RAII)
// ---------------------------------------------------------------------------

struct AssetWriteLock {
    _file: File,
    #[cfg(not(unix))]
    path: PathBuf,
}

impl AssetWriteLock {
    fn acquire(root: &Path) -> Result<Self> {
        let dir = root.join(ASSETS_STATE_DIR);
        fs::create_dir_all(&dir).with_context(|| format!("create {}", ASSETS_STATE_DIR))?;
        let path = dir.join(LOCK_GUARD_FILE);

        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            let file = OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(&path)
                .with_context(|| format!("open {ASSETS_STATE_DIR}/{LOCK_GUARD_FILE}"))?;
            // SAFETY: flock on a valid open file descriptor; non-blocking exclusive lock.
            #[allow(unsafe_code)]
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                bail!(
                    "asset write lock busy ({ASSETS_STATE_DIR}/{LOCK_GUARD_FILE}); wait for the other asset command to finish"
                );
            }
            Ok(Self { _file: file })
        }

        #[cfg(not(unix))]
        {
            let file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&path)
                .map_err(|_| {
                    anyhow!(
                        "asset write lock busy ({ASSETS_STATE_DIR}/{LOCK_GUARD_FILE}); wait for the other asset command to finish"
                    )
                })?;
            Ok(Self { _file: file, path })
        }
    }
}

#[cfg(not(unix))]
impl Drop for AssetWriteLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

// ---------------------------------------------------------------------------
// Path, Hash, and Semver Helpers
// ---------------------------------------------------------------------------

pub fn sha256_file(path: &Path) -> Result<(String, u64)> {
    let mut file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    let mut total = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((format!("{:x}", hasher.finalize()), total))
}

fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

pub fn normalize_rel_path(raw: &str) -> Result<String> {
    if raw.is_empty() || raw.contains('\0') || raw.contains('\\') || raw.contains(':') {
        bail!("invalid relative path `{raw}`");
    }
    if raw.starts_with('/') || raw.ends_with('/') {
        bail!("invalid relative path `{raw}`");
    }
    let mut parts = Vec::new();
    for seg in raw.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            bail!("invalid path segment in `{raw}`");
        }
        if seg.chars().any(|c| c.is_control()) {
            bail!("control character in path `{raw}`");
        }
        parts.push(seg);
    }
    let joined = parts.join("/");
    let p = Path::new(&joined);
    if !p.is_relative() || !p.components().all(|c| matches!(c, Component::Normal(_))) {
        bail!("unsafe relative path `{raw}`");
    }
    Ok(joined)
}

fn is_valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn parse_semver(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.trim().trim_start_matches('v').split('-').next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn cli_supports_version(min_cli_version: &str) -> bool {
    let Some(cur) = parse_semver(env!("CARGO_PKG_VERSION")) else {
        return true;
    };
    let Some(req) = parse_semver(min_cli_version) else {
        return false;
    };
    cur >= req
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

fn book_dir_from_manifest_path(manifest_path: &str) -> Result<String> {
    let norm = normalize_rel_path(manifest_path)?;
    let Some(dir) = norm.strip_suffix("/book.manifest.json") else {
        bail!("manifest_path must end with /book.manifest.json: {norm}");
    };
    Ok(dir.to_string())
}

fn ensure_no_symlink_in_ancestors(root: &Path, rel: &str) -> Result<()> {
    let mut cur = root.to_path_buf();
    for seg in rel.split('/') {
        cur.push(seg);
        if let Ok(meta) = fs::symlink_metadata(&cur) {
            if meta.file_type().is_symlink() {
                bail!("symlink detected in managed path: {rel}");
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Lockfile & Installed State Loading
// ---------------------------------------------------------------------------

pub fn load_lock(root: &Path) -> Result<Option<AssetsLock>> {
    let path = root.join(LOCK_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    load_lock_from_path(&path).map(Some)
}

pub fn load_lock_from_path(path: &Path) -> Result<AssetsLock> {
    let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let lock: AssetsLock =
        serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    validate_lock(&lock)?;
    Ok(lock)
}

pub fn validate_lock(lock: &AssetsLock) -> Result<()> {
    if lock.schema_version != SCHEMA_VERSION {
        bail!(
            "unsupported assets-lock schema_version {} (expected {SCHEMA_VERSION}); upgrade talkdnd",
            lock.schema_version
        );
    }
    let mut bundle_ids = BTreeSet::new();
    let mut book_ids = BTreeSet::new();
    let mut target_paths = BTreeSet::new();
    for b in &lock.bundles {
        if b.id.trim().is_empty() || !bundle_ids.insert(b.id.clone()) {
            bail!("duplicate or empty bundle id in lockfile: {}", b.id);
        }
        if b.format != "zip" {
            bail!("bundle {}: unsupported archive format `{}`", b.id, b.format);
        }
        if !is_valid_sha256(&b.sha256) {
            bail!("bundle {}: invalid archive sha256", b.id);
        }
        if b.bytes == 0 || b.unpacked_bytes == 0 || b.unpacked_bytes > MAX_ARCHIVE_UNPACKED_BYTES {
            bail!("bundle {}: invalid bytes/unpacked_bytes", b.id);
        }
        for book in &b.books {
            if book.id.trim().is_empty() || !book_ids.insert(book.id.clone()) {
                bail!("bundle {}: duplicate or empty book id `{}`", b.id, book.id);
            }
            let mp = normalize_rel_path(&book.manifest_path)?;
            if !is_allowed_bundle_path(&mp) || !mp.ends_with("/book.manifest.json") {
                bail!("bundle {}: invalid manifest_path `{mp}`", b.id);
            }
            if !target_paths.insert(mp.to_ascii_lowercase()) {
                bail!("bundle {}: duplicate target path `{mp}`", b.id);
            }
            if !is_valid_sha256(&book.manifest_sha256) {
                bail!("bundle {}: invalid manifest_sha256 for {}", b.id, book.id);
            }
            if let Some(pp) = &book.pack_path {
                let pp = normalize_rel_path(pp)?;
                if !pp.starts_with("Rules/packs/full-") || !pp.ends_with(".pack.json") {
                    bail!("bundle {}: invalid pack_path `{pp}`", b.id);
                }
                if !target_paths.insert(pp.to_ascii_lowercase()) {
                    bail!("bundle {}: duplicate target path `{pp}`", b.id);
                }
                let ps = book.pack_sha256.as_deref().ok_or_else(|| {
                    anyhow!("bundle {}: missing pack_sha256 for {}", b.id, book.id)
                })?;
                if !is_valid_sha256(ps) {
                    bail!("bundle {}: invalid pack_sha256 for {}", b.id, book.id);
                }
            }
        }
    }
    Ok(())
}

pub fn load_installed(root: &Path) -> Result<InstalledState> {
    let path = root.join(ASSETS_STATE_DIR).join(INSTALLED_FILE);
    if !path.is_file() {
        return Ok(InstalledState {
            schema_version: SCHEMA_VERSION,
            bundles: BTreeMap::new(),
        });
    }
    let text = fs::read_to_string(&path)
        .with_context(|| format!("read {ASSETS_STATE_DIR}/{INSTALLED_FILE}"))?;
    let state: InstalledState = serde_json::from_str(&text)
        .with_context(|| format!("parse {ASSETS_STATE_DIR}/{INSTALLED_FILE}"))?;
    if state.schema_version != SCHEMA_VERSION {
        bail!(
            "unsupported installed state schema_version {} (expected {SCHEMA_VERSION})",
            state.schema_version
        );
    }
    Ok(state)
}

fn save_installed(root: &Path, state: &InstalledState) -> Result<()> {
    let path = root.join(ASSETS_STATE_DIR).join(INSTALLED_FILE);
    let body = serde_json::to_string_pretty(state)?;
    atomic_write(&path, format!("{body}\n").as_bytes())
        .with_context(|| format!("write {ASSETS_STATE_DIR}/{INSTALLED_FILE}"))
}

pub fn overrides_dir_for_book(root: &Path, book_id: &str) -> PathBuf {
    root.join(OVERRIDES_DIR).join(book_id)
}

// ---------------------------------------------------------------------------
// Content Digest & Manifest Verification
// ---------------------------------------------------------------------------

pub fn compute_content_digest(book_dir: &Path) -> Result<String> {
    let index_dir = book_dir.join("index");
    let mut entries: Vec<(String, String)> = Vec::new();
    let index_json = index_dir.join("index.json");
    if !index_json.is_file() {
        bail!("missing index/index.json");
    }
    let (ij_sha, _) = sha256_file(&index_json)?;
    entries.push(("index/index.json".to_string(), ij_sha));

    let mut pages_files = Vec::new();
    for entry in fs::read_dir(&index_dir).context("read index/")?.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.ends_with(".pages.md") {
                    pages_files.push((format!("index/{name}"), p));
                }
            }
        }
    }
    if pages_files.is_empty() {
        bail!("missing index/*.pages.md");
    }
    for (rel, path) in pages_files {
        let (sha, _) = sha256_file(&path)?;
        entries.push((rel, sha));
    }
    entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut buf = Vec::new();
    for (rel, sha) in entries {
        buf.extend_from_slice(rel.as_bytes());
        buf.push(0);
        buf.extend_from_slice(sha.as_bytes());
        buf.push(b'\n');
    }
    Ok(sha256_bytes(&buf))
}

fn verify_book_in_tree(
    tree_root: &Path,
    locked: &LockedBook,
) -> Result<(BookManifest, BTreeMap<String, String>)> {
    let manifest_rel = normalize_rel_path(&locked.manifest_path)?;
    ensure_no_symlink_in_ancestors(tree_root, &manifest_rel)?;
    let manifest_abs = tree_root.join(&manifest_rel);
    if !manifest_abs.is_file() {
        bail!("missing {manifest_rel}");
    }
    let (actual_m_sha, _) = sha256_file(&manifest_abs)?;
    if !actual_m_sha.eq_ignore_ascii_case(&locked.manifest_sha256) {
        bail!("manifest sha256 mismatch at {manifest_rel}");
    }
    let text = fs::read_to_string(&manifest_abs).with_context(|| format!("read {manifest_rel}"))?;
    let manifest: BookManifest =
        serde_json::from_str(&text).with_context(|| format!("parse {manifest_rel}"))?;

    if manifest.schema_version != SCHEMA_VERSION {
        bail!(
            "{manifest_rel}: unsupported schema_version {}",
            manifest.schema_version
        );
    }
    if manifest.id != locked.id {
        bail!(
            "{manifest_rel}: id mismatch (manifest={}, lock={})",
            manifest.id,
            locked.id
        );
    }
    if manifest.asset_version != locked.asset_version {
        bail!(
            "{manifest_rel}: asset_version mismatch (manifest={}, lock={})",
            manifest.asset_version,
            locked.asset_version
        );
    }
    if !is_valid_sha256(&manifest.content_digest) {
        bail!("{manifest_rel}: invalid content_digest");
    }

    let book_dir_rel = book_dir_from_manifest_path(&manifest_rel)?;
    let book_dir_abs = tree_root.join(&book_dir_rel);

    let mut owned_files = BTreeMap::new();
    owned_files.insert(manifest_rel.clone(), actual_m_sha);

    let mut seen_lower = BTreeSet::new();
    seen_lower.insert(manifest_rel.to_ascii_lowercase());

    for (rel, entry) in &manifest.files {
        let rel_norm = normalize_rel_path(rel)?;
        let full_rel = format!("{book_dir_rel}/{rel_norm}");
        if !is_allowed_bundle_path(&full_rel) {
            bail!("{manifest_rel}: disallowed file path `{full_rel}`");
        }
        if !seen_lower.insert(full_rel.to_ascii_lowercase()) {
            bail!("{manifest_rel}: duplicate or case-colliding file `{full_rel}`");
        }
        if !is_valid_sha256(&entry.sha256) {
            bail!("{manifest_rel}: invalid sha256 for `{full_rel}`");
        }
        ensure_no_symlink_in_ancestors(tree_root, &full_rel)?;
        let abs = book_dir_abs.join(&rel_norm);
        if !abs.is_file() {
            bail!("missing managed file `{full_rel}`");
        }
        let (sha, bytes) = sha256_file(&abs)?;
        if bytes != entry.bytes {
            bail!(
                "size mismatch at `{full_rel}` (expected {}, got {bytes})",
                entry.bytes
            );
        }
        if !sha.eq_ignore_ascii_case(&entry.sha256) {
            bail!("sha256 mismatch at `{full_rel}`");
        }
        owned_files.insert(full_rel, sha);
    }

    // Verify content_digest
    let actual_digest = compute_content_digest(&book_dir_abs)
        .with_context(|| format!("compute content_digest for `{book_dir_rel}`"))?;
    if !actual_digest.eq_ignore_ascii_case(&manifest.content_digest) {
        bail!("content_digest mismatch for `{book_dir_rel}`");
    }

    // Verify images[] references exist in files
    for img in &manifest.images {
        for p in [
            Some(img.path.as_str()),
            img.dm_path.as_deref(),
            img.player_path.as_deref(),
            img.native_player_path.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            let p_norm = normalize_rel_path(p)?;
            if !manifest.files.contains_key(&p_norm) {
                bail!(
                    "{manifest_rel}: image `{}` references undeclared file `{p_norm}`",
                    img.id
                );
            }
        }
        if img.visibility != "dm_only" && img.visibility != "player" {
            bail!(
                "{manifest_rel}: image `{}` has invalid visibility `{}`",
                img.id,
                img.visibility
            );
        }
    }

    // Verify FULL pack if declared
    if let Some(pack_rel) = &locked.pack_path {
        let pack_rel = normalize_rel_path(pack_rel)?;
        ensure_no_symlink_in_ancestors(tree_root, &pack_rel)?;
        let pack_abs = tree_root.join(&pack_rel);
        if !pack_abs.is_file() {
            bail!("missing full pack `{pack_rel}`");
        }
        let (sha, bytes) = sha256_file(&pack_abs)?;
        if let Some(expected_bytes) = locked.pack_bytes {
            if bytes != expected_bytes {
                bail!("size mismatch at `{pack_rel}` (expected {expected_bytes}, got {bytes})");
            }
        }
        if let Some(expected_sha) = &locked.pack_sha256 {
            if !sha.eq_ignore_ascii_case(expected_sha) {
                bail!("sha256 mismatch at `{pack_rel}`");
            }
        }
        let pack_text =
            fs::read_to_string(&pack_abs).with_context(|| format!("read `{pack_rel}`"))?;
        let pack_val: serde_json::Value =
            serde_json::from_str(&pack_text).with_context(|| format!("parse `{pack_rel}`"))?;
        let pack =
            ContentPack::from_value(&pack_val).with_context(|| format!("validate `{pack_rel}`"))?;
        if pack.pack.distribution != Distribution::Full {
            bail!("`{pack_rel}` is not a full pack");
        }
        if let Some(expected_id) = &locked.pack_id {
            if pack.pack.id != *expected_id {
                bail!(
                    "`{pack_rel}` pack id mismatch (got {}, expected {expected_id})",
                    pack.pack.id
                );
            }
        }
        owned_files.insert(pack_rel, sha);
    }

    Ok((manifest, owned_files))
}

fn verify_bundle_tree(
    tree_root: &Path,
    bundle: &BundleLock,
    check_no_extra_files: bool,
) -> Result<(BTreeMap<String, String>, Vec<String>)> {
    let mut expected_files = BTreeMap::new();
    let mut book_dirs = Vec::new();
    for book in &bundle.books {
        let (_, files) = verify_book_in_tree(tree_root, book)?;
        let dir = book_dir_from_manifest_path(&book.manifest_path)?;
        book_dirs.push(dir);
        for (k, v) in files {
            expected_files.insert(k, v);
        }
    }
    book_dirs.sort();
    book_dirs.dedup();

    if check_no_extra_files {
        let mut actual_files = BTreeSet::new();
        collect_rel_files(tree_root, tree_root, &mut actual_files)?;
        for rel in &actual_files {
            if !expected_files.contains_key(rel) {
                bail!("undeclared file in archive: `{rel}`");
            }
        }
    }
    Ok((expected_files, book_dirs))
}

fn collect_rel_files(base: &Path, dir: &Path, out: &mut BTreeSet<String>) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            bail!("symlink found in staging tree");
        }
        if meta.is_dir() {
            collect_rel_files(base, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(base)
                .map_err(|_| anyhow!("path strip failed"))?
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel);
        } else {
            bail!("special file found in staging tree");
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Public Helpers for Library / Start / Index / Handout (Task 2)
// ---------------------------------------------------------------------------

/// Return all relative book directories managed by installed or locked assets.
pub fn managed_book_dirs(root: &Path) -> BTreeSet<String> {
    let mut dirs = BTreeSet::new();
    if let Ok(state) = load_installed(root) {
        for b in state.bundles.values() {
            for d in &b.book_dirs {
                dirs.insert(d.clone());
            }
        }
    }
    if let Ok(Some(lock)) = load_lock(root) {
        for b in &lock.bundles {
            for book in &b.books {
                if let Ok(dir) = book_dir_from_manifest_path(&book.manifest_path) {
                    if root.join(&dir).join("book.manifest.json").is_file() {
                        dirs.insert(dir);
                    }
                }
            }
        }
    }
    dirs
}

/// True if `book_dir` (absolute or relative to root) is a managed bundled book directory.
pub fn is_bundled_book_dir(root: &Path, book_dir: &Path) -> bool {
    let rel = book_dir
        .strip_prefix(root)
        .unwrap_or(book_dir)
        .to_string_lossy()
        .replace('\\', "/");
    let rel = rel.trim_end_matches('/');
    if book_dir.join("book.manifest.json").is_file() {
        return true;
    }
    managed_book_dirs(root).contains(rel)
}

/// Verify a specific managed book directory against `assets-lock.json` and `installed.json`.
/// Returns `None` if `rel_dir` is NOT a managed/bundled book directory.
pub fn verify_managed_book(root: &Path, rel_dir: &str) -> Option<ManagedBookCheck> {
    let rel_norm = rel_dir.trim_end_matches('/').replace('\\', "/");
    let abs_dir = root.join(&rel_norm);
    let has_manifest_file = abs_dir.join("book.manifest.json").is_file();
    let installed = load_installed(root).ok();
    let in_installed = installed
        .as_ref()
        .is_some_and(|s| s.bundles.values().any(|b| b.book_dirs.contains(&rel_norm)));

    let lock = match load_lock(root) {
        Ok(Some(l)) => l,
        Ok(None) => {
            if has_manifest_file || in_installed {
                return Some(ManagedBookCheck {
                    locked: LockedBook {
                        id: rel_norm.clone(),
                        asset_version: String::new(),
                        manifest_path: format!("{rel_norm}/book.manifest.json"),
                        manifest_sha256: String::new(),
                        pack_id: None,
                        pack_path: None,
                        pack_sha256: None,
                        pack_bytes: None,
                    },
                    bundle_id: "unknown".to_string(),
                    bundle_version: String::new(),
                    book_dir: rel_norm,
                    manifest: None,
                    ok: false,
                    error: Some("missing assets-lock.json; run `talkdnd asset verify`".to_string()),
                });
            }
            return None;
        }
        Err(err) => {
            if has_manifest_file || in_installed {
                return Some(ManagedBookCheck {
                    locked: LockedBook {
                        id: rel_norm.clone(),
                        asset_version: String::new(),
                        manifest_path: format!("{rel_norm}/book.manifest.json"),
                        manifest_sha256: String::new(),
                        pack_id: None,
                        pack_path: None,
                        pack_sha256: None,
                        pack_bytes: None,
                    },
                    bundle_id: "unknown".to_string(),
                    bundle_version: String::new(),
                    book_dir: rel_norm,
                    manifest: None,
                    ok: false,
                    error: Some(format!("invalid assets-lock.json: {err}")),
                });
            }
            return None;
        }
    };

    // Find matching locked book
    let mut matched: Option<(&BundleLock, &LockedBook)> = None;
    for bundle in &lock.bundles {
        for book in &bundle.books {
            if let Ok(dir) = book_dir_from_manifest_path(&book.manifest_path) {
                if dir == rel_norm {
                    matched = Some((bundle, book));
                    break;
                }
            }
        }
        if matched.is_some() {
            break;
        }
    }

    let Some((bundle, locked)) = matched else {
        if has_manifest_file || in_installed {
            return Some(ManagedBookCheck {
                locked: LockedBook {
                    id: rel_norm.clone(),
                    asset_version: String::new(),
                    manifest_path: format!("{rel_norm}/book.manifest.json"),
                    manifest_sha256: String::new(),
                    pack_id: None,
                    pack_path: None,
                    pack_sha256: None,
                    pack_bytes: None,
                },
                bundle_id: "untracked".to_string(),
                bundle_version: String::new(),
                book_dir: rel_norm,
                manifest: None,
                ok: false,
                error: Some(
                    "book.manifest.json is not trusted by assets-lock.json; run `talkdnd asset verify`"
                        .to_string(),
                ),
            });
        }
        return None;
    };

    // Only treat as managed if installed OR book.manifest.json exists on disk.
    // (If user has their own PDF in a dir that happens to have the same slug without book.manifest.json
    // and without an installed record, do NOT hijack it.)
    if !has_manifest_file && !in_installed {
        return None;
    }

    // If installed record exists for this bundle, require version match
    if let Some(inst) = installed.as_ref().and_then(|s| s.bundles.get(&bundle.id)) {
        if inst.version != bundle.version {
            return Some(ManagedBookCheck {
                locked: locked.clone(),
                bundle_id: bundle.id.clone(),
                bundle_version: bundle.version.clone(),
                book_dir: rel_norm,
                manifest: None,
                ok: false,
                error: Some(format!(
                    "bundle `{}` installed version ({}) differs from lock ({}); run `talkdnd asset install {}`",
                    bundle.id, inst.version, bundle.version, bundle.id
                )),
            });
        }
    }

    match verify_book_in_tree(root, locked) {
        Ok((manifest, _)) => Some(ManagedBookCheck {
            locked: locked.clone(),
            bundle_id: bundle.id.clone(),
            bundle_version: bundle.version.clone(),
            book_dir: rel_norm,
            manifest: Some(manifest),
            ok: true,
            error: None,
        }),
        Err(err) => Some(ManagedBookCheck {
            locked: locked.clone(),
            bundle_id: bundle.id.clone(),
            bundle_version: bundle.version.clone(),
            book_dir: rel_norm,
            manifest: None,
            ok: false,
            error: Some(format!(
                "{err}; run `talkdnd asset verify` or `talkdnd asset install {}`",
                bundle.id
            )),
        }),
    }
}

/// Load and verify `book.manifest.json` for a bundled book directory.
/// Returns `Ok(None)` if not a bundled book; `Err` if bundled but corrupted/untrusted.
pub fn load_verified_book_manifest(root: &Path, book_dir: &Path) -> Result<Option<BookManifest>> {
    let rel = book_dir
        .strip_prefix(root)
        .unwrap_or(book_dir)
        .to_string_lossy()
        .replace('\\', "/");
    let Some(check) = verify_managed_book(root, &rel) else {
        return Ok(None);
    };
    if !check.ok {
        bail!(
            "managed asset `{}` ({}) failed verification: {}",
            check.bundle_id,
            check.book_dir,
            check.error.unwrap_or_else(|| "corrupted".to_string())
        );
    }
    Ok(check.manifest)
}

// ---------------------------------------------------------------------------
// Transaction Recovery
// ---------------------------------------------------------------------------

pub fn recover_incomplete_tx(root: &Path) -> Result<Option<String>> {
    let tx_path = root.join(ASSETS_STATE_DIR).join(TX_FILE);
    if !tx_path.is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(&tx_path)
        .with_context(|| format!("read {ASSETS_STATE_DIR}/{TX_FILE}"))?;
    let tx: TxJournal = serde_json::from_str(&text)
        .with_context(|| format!("parse {ASSETS_STATE_DIR}/{TX_FILE}"))?;
    rollback_tx(root, &tx)?;
    let _ = fs::remove_file(&tx_path);
    Ok(Some(format!(
        "recovered incomplete asset transaction for bundle `{}` (version {})",
        tx.bundle_id, tx.version
    )))
}

fn rollback_tx(root: &Path, tx: &TxJournal) -> Result<()> {
    // 1. Remove newly added files
    for rel in &tx.added_files {
        let target = root.join(rel);
        if target.is_file() {
            let _ = fs::remove_file(&target);
        }
    }
    // 2. Restore replaced files from backup_dir
    let backup_root = root.join(ASSETS_STATE_DIR).join(&tx.backup_dir);
    for rel in &tx.replaced_files {
        let src = backup_root.join(rel);
        let dst = root.join(rel);
        if src.is_file() {
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent)?;
            }
            if dst.exists() {
                let _ = fs::remove_file(&dst);
            }
            fs::rename(&src, &dst)
                .or_else(|_| fs::copy(&src, &dst).map(|_| ()))
                .with_context(|| format!("restore backup for `{rel}`"))?;
        }
    }
    // 3. Cleanup backup & staging dirs
    if backup_root.exists() {
        let _ = fs::remove_dir_all(&backup_root);
    }
    let stage_root = root.join(ASSETS_STATE_DIR).join(&tx.stage_dir);
    if stage_root.exists() {
        let _ = fs::remove_dir_all(&stage_root);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Safe Pure-Rust ZIP Extraction
// ---------------------------------------------------------------------------

fn extract_zip_safely(
    archive_path: &Path,
    dest_dir: &Path,
    expected_unpacked_bytes: u64,
) -> Result<()> {
    let file = File::open(archive_path)
        .with_context(|| format!("open archive {}", archive_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).context("open zip archive")?;

    if archive.len() > MAX_ARCHIVE_ENTRIES {
        bail!(
            "archive entry count {} exceeds limit {}",
            archive.len(),
            MAX_ARCHIVE_ENTRIES
        );
    }

    let mut seen_exact = BTreeSet::new();
    let mut seen_lower = BTreeSet::new();
    let mut total_bytes: u64 = 0;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).context("read zip entry")?;
        let raw_name = entry.name().context("read zip entry name")?.into_owned();

        // Check unix mode for symlinks / special files
        if entry.is_symlink() {
            bail!("archive contains forbidden symlink entry: `{raw_name}`");
        }
        if let Some(mode) = entry.unix_mode() {
            let ftype = mode & 0o170000;
            if ftype != 0 && ftype != 0o100000 && ftype != 0o040000 {
                bail!("archive contains forbidden special file `{raw_name}` (mode {mode:o})");
            }
        }

        if entry.is_dir() {
            let trimmed = raw_name.trim_end_matches('/');
            if trimmed.is_empty() {
                continue;
            }
            let norm = normalize_rel_path(trimmed)?;
            let dir_path = dest_dir.join(&norm);
            fs::create_dir_all(&dir_path)?;
            continue;
        }

        let norm = normalize_rel_path(&raw_name)?;
        if !is_allowed_bundle_path(&norm) {
            bail!("archive contains disallowed path `{norm}`");
        }
        if !seen_exact.insert(norm.clone()) {
            bail!("archive contains duplicate path `{norm}`");
        }
        if !seen_lower.insert(norm.to_ascii_lowercase()) {
            bail!("archive contains case-colliding path `{norm}`");
        }

        let declared_size = entry.size();
        if total_bytes.saturating_add(declared_size) > MAX_ARCHIVE_UNPACKED_BYTES {
            bail!("archive unpacked size exceeds safety limit");
        }

        let out_path = dest_dir.join(&norm);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out_file =
            File::create(&out_path).with_context(|| format!("create staged file `{norm}`"))?;

        let remaining_cap = MAX_ARCHIVE_UNPACKED_BYTES
            .min(expected_unpacked_bytes)
            .saturating_sub(total_bytes);
        let mut limited = (&mut entry).take(remaining_cap.saturating_add(1));
        let written =
            io::copy(&mut limited, &mut out_file).with_context(|| format!("extract `{norm}`"))?;
        if written > remaining_cap {
            bail!(
                "archive unpacked size exceeds declared unpacked_bytes ({expected_unpacked_bytes})"
            );
        }
        if written != declared_size {
            bail!("archive entry `{norm}` size mismatch (declared {declared_size}, extracted {written})");
        }
        total_bytes = total_bytes.saturating_add(written);
    }

    if total_bytes != expected_unpacked_bytes {
        bail!(
            "archive total unpacked bytes mismatch (expected {expected_unpacked_bytes}, got {total_bytes})"
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Download via System `curl` (HTTPS + TLS >= 1.2 + stdin config for auth)
// ---------------------------------------------------------------------------

fn download_with_curl(url: &str, dest_part: &Path, max_bytes: u64) -> Result<()> {
    if !url.starts_with("https://") {
        bail!("asset url must use https://");
    }
    if url.contains('@') {
        bail!("asset url must not contain embedded credentials");
    }

    let auth_header = std::env::var("TALKDND_ASSET_AUTH_HEADER")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            std::env::var("TALKDND_ASSET_TOKEN")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .map(|t| format!("Authorization: Bearer {}", t.trim()))
        });

    let mut cmd = Command::new("curl");
    cmd.arg("--fail")
        .arg("--location")
        .arg("--proto")
        .arg("=https")
        .arg("--tlsv1.2")
        .arg("--connect-timeout")
        .arg("30")
        .arg("--max-filesize")
        .arg(max_bytes.to_string())
        .arg("--silent")
        .arg("--show-error")
        .arg("--output")
        .arg(dest_part);

    if auth_header.is_some() {
        cmd.arg("--config").arg("-");
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    cmd.arg(url);
    cmd.stdout(Stdio::null());
    cmd.stderr(Stdio::piped());

    let mut child = cmd.spawn().context(
        "failed to spawn system `curl`; install curl or use `--from-dir` for offline import",
    )?;

    if let Some(header) = auth_header {
        if let Some(mut stdin) = child.stdin.take() {
            let escaped = header.replace('\\', "\\\\").replace('"', "\\\"");
            writeln!(stdin, "header = \"{escaped}\"")?;
        }
    }

    let output = child.wait_with_output().context("wait for curl")?;
    if !output.status.success() {
        let code = output.status.code().unwrap_or(-1);
        bail!(
            "download failed (curl exit {code}); check network/access or use `talkdnd asset install <id> --from-dir <dir>`"
        );
    }
    Ok(())
}

fn find_local_archive_in_dir(dir: &Path, bundle: &BundleLock) -> Result<Option<PathBuf>> {
    if let Some(name) = bundle.url.rsplit('/').next().filter(|s| !s.is_empty()) {
        let exact = dir.join(name);
        if exact.is_file() {
            return Ok(Some(exact));
        }
    }
    let mut candidates = Vec::new();
    for entry in fs::read_dir(dir)?.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.ends_with(".zip") && name.contains(&bundle.id) {
                    candidates.push(p);
                }
            }
        }
    }
    candidates.sort();
    if candidates.len() == 1 {
        return Ok(Some(candidates.remove(0)));
    }
    // Match by SHA-256 across all .zip files if ambiguous
    for entry in fs::read_dir(dir)?.flatten() {
        let p = entry.path();
        if p.is_file() && p.extension().is_some_and(|e| e == "zip") {
            if let Ok((sha, bytes)) = sha256_file(&p) {
                if bytes == bundle.bytes && sha.eq_ignore_ascii_case(&bundle.sha256) {
                    return Ok(Some(p));
                }
            }
        }
    }
    Ok(None)
}

fn find_local_archive(from_dir: &Path, bundle: &BundleLock) -> Result<PathBuf> {
    if !from_dir.is_dir() {
        bail!("--from-dir is not a directory: {}", from_dir.display());
    }
    if let Some(found) = find_local_archive_in_dir(from_dir, bundle)? {
        return Ok(found);
    }
    let archives_sub = from_dir.join("archives");
    if archives_sub.is_dir() {
        if let Some(found) = find_local_archive_in_dir(&archives_sub, bundle)? {
            return Ok(found);
        }
    }
    bail!(
        "archive for bundle `{}` not found in `{}`",
        bundle.id,
        from_dir.display()
    )
}

// ---------------------------------------------------------------------------
// Bundle Status Evaluation
// ---------------------------------------------------------------------------

fn evaluate_bundle_status(
    root: &Path,
    bundle: &BundleLock,
    installed: &InstalledState,
) -> BundleStatus {
    if !cli_supports_version(&bundle.min_cli_version) {
        return BundleStatus::Incompatible {
            min_cli_version: bundle.min_cli_version.clone(),
        };
    }

    if let Some(inst) = installed.bundles.get(&bundle.id) {
        if inst.version != bundle.version {
            return BundleStatus::UpdateAvailable {
                installed_version: inst.version.clone(),
            };
        }
        return match verify_bundle_tree(root, bundle, false) {
            Ok(_) => BundleStatus::Installed,
            Err(err) => BundleStatus::Corrupted(err.to_string()),
        };
    }

    // Not in installed.json: check for unmanaged conflicts on disk
    if let Some(conflict) = detect_conflicts_for_uninstalled(root, bundle, installed) {
        return BundleStatus::Conflict(conflict);
    }
    BundleStatus::NotInstalled
}

fn detect_conflicts_for_uninstalled(
    root: &Path,
    bundle: &BundleLock,
    installed: &InstalledState,
) -> Option<String> {
    let mut other_owned = BTreeSet::new();
    for (bid, b) in &installed.bundles {
        if bid != &bundle.id {
            for f in b.files.keys() {
                other_owned.insert(f.clone());
            }
        }
    }
    for book in &bundle.books {
        if let Ok(dir) = book_dir_from_manifest_path(&book.manifest_path) {
            let abs_dir = root.join(&dir);
            if abs_dir.is_dir() {
                if let Ok(entries) = fs::read_dir(&abs_dir) {
                    for e in entries.flatten() {
                        let p = e.path();
                        if p.extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                        {
                            return Some(format!("unmanaged PDF in `{dir}`"));
                        }
                    }
                }
                if abs_dir.join("book.manifest.json").is_file() {
                    return Some(format!("unmanaged manifest in `{dir}`"));
                }
            }
        }
        if let Some(pp) = &book.pack_path {
            if root.join(pp).exists() && !other_owned.contains(pp) {
                return Some(format!("existing unmanaged pack `{pp}`"));
            }
        }
    }
    None
}

fn check_install_conflicts(
    root: &Path,
    bundle: &BundleLock,
    staged_files: &BTreeMap<String, String>,
    installed: &InstalledState,
    allow_repair_managed: bool,
) -> Result<()> {
    let prev = installed.bundles.get(&bundle.id);
    // 1. Check book directories for unmanaged PDFs (always blocked, even with --repair)
    for book in &bundle.books {
        let dir = book_dir_from_manifest_path(&book.manifest_path)?;
        let abs_dir = root.join(&dir);
        if abs_dir.is_dir() {
            for entry in fs::read_dir(&abs_dir)?.flatten() {
                let p = entry.path();
                if p.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                {
                    bail!(
                        "conflict in `{dir}`: unmanaged PDF exists; move or remove it before `talkdnd asset install {}`",
                        bundle.id
                    );
                }
            }
        }
    }

    // 2. Check every target file
    for rel in staged_files.keys() {
        ensure_no_symlink_in_ancestors(root, rel)?;
        let target = root.join(rel);
        if !target.exists() {
            continue;
        }
        match prev.and_then(|p| p.files.get(rel)) {
            Some(recorded_sha) => {
                let (cur_sha, _) = sha256_file(&target)?;
                if !cur_sha.eq_ignore_ascii_case(recorded_sha) && !allow_repair_managed {
                    bail!(
                        "conflict at `{rel}`: managed file was modified locally; pass `--repair` to `talkdnd asset install {}` to restore managed files",
                        bundle.id
                    );
                }
            }
            None => {
                bail!(
                    "conflict at `{rel}`: unmanaged file already exists; move or remove it before `talkdnd asset install {}`",
                    bundle.id
                );
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Subcommands
// ---------------------------------------------------------------------------

pub fn cmd_list(root: &Path, json_out: bool) -> Result<()> {
    let Some(lock) = load_lock(root)? else {
        if json_out {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "schema_version": SCHEMA_VERSION,
                    "catalog_version": serde_json::Value::Null,
                    "bundles": [],
                }))?
            );
        } else {
            println!("资产目录：当前目录没有 {LOCK_FILE}（SRD 可直接离线使用）。");
        }
        return Ok(());
    };
    let installed = load_installed(root)?;

    let mut rows = Vec::new();
    for b in &lock.bundles {
        let status = evaluate_bundle_status(root, b, &installed);
        let coverage = summarize_combat_coverage(root, b);
        rows.push(serde_json::json!({
            "id": b.id,
            "version": b.version,
            "bytes": b.bytes,
            "unpacked_bytes": b.unpacked_bytes,
            "books": b.books.len(),
            "combat_coverage": coverage,
            "status": status.code(),
            "status_label": status.label(),
        }));
    }

    if json_out {
        let out = serde_json::json!({
            "schema_version": lock.schema_version,
            "catalog_version": lock.catalog_version,
            "bundles": rows,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }

    println!(
        "资产目录（catalog {}，共 {} 个包）：",
        lock.catalog_version,
        lock.bundles.len()
    );
    if lock.bundles.is_empty() {
        println!("  （当前锁文件未配置内置资产包；SRD 可直接离线使用）");
        return Ok(());
    }
    for row in &rows {
        let id = row["id"].as_str().unwrap_or("");
        let version = row["version"].as_str().unwrap_or("");
        let mib = row["bytes"].as_u64().unwrap_or(0) as f64 / (1024.0 * 1024.0);
        let cov = row["combat_coverage"].as_str().unwrap_or("-");
        let label = row["status_label"].as_str().unwrap_or("");
        println!("  - {id}  v{version}  {mib:.2} MiB  combat={cov}  [{label}]");
    }
    Ok(())
}

fn summarize_combat_coverage(root: &Path, bundle: &BundleLock) -> String {
    if bundle.id == "core" {
        let packs = bundle
            .books
            .iter()
            .filter(|b| b.pack_path.is_some())
            .count();
        return format!("full-packs:{packs}");
    }
    for book in &bundle.books {
        let mp = root.join(&book.manifest_path);
        if let Ok(text) = fs::read_to_string(&mp) {
            if let Ok(m) = serde_json::from_str::<BookManifest>(&text) {
                if let Some(cc) = m.combat_coverage {
                    return format!("{} ({} encounters)", cc.status, cc.encounters.len());
                }
            }
        }
    }
    "unknown".to_string()
}

pub fn cmd_install(
    root: &Path,
    target: &str,
    from_dir: Option<&Path>,
    lock_override: Option<&Path>,
    repair: bool,
) -> Result<()> {
    let _guard = AssetWriteLock::acquire(root)?;
    if let Some(msg) = recover_incomplete_tx(root)? {
        eprintln!("warning: {msg}");
    }

    let lock = match lock_override {
        Some(p) => load_lock_from_path(p)?,
        None => {
            load_lock(root)?.ok_or_else(|| anyhow!("missing {LOCK_FILE}; cannot install assets"))?
        }
    };

    let selected: Vec<&BundleLock> = if target == "all" {
        lock.bundles.iter().collect()
    } else {
        let b = lock
            .bundles
            .iter()
            .find(|b| b.id == target)
            .ok_or_else(|| anyhow!("unknown bundle `{target}`; run `talkdnd asset list`"))?;
        vec![b]
    };

    if selected.is_empty() {
        println!("锁文件中没有可安装的资产包。");
        return Ok(());
    }

    let mut installed = load_installed(root)?;
    let pid = std::process::id();

    // Stage & verify all selected bundles before committing any
    struct StagedBundle<'a> {
        bundle: &'a BundleLock,
        stage_dir_name: String,
        tree_dir: PathBuf,
        files: BTreeMap<String, String>,
        book_dirs: Vec<String>,
        skip: bool,
    }

    let mut staged_list = Vec::new();
    for bundle in selected {
        if !cli_supports_version(&bundle.min_cli_version) {
            bail!(
                "bundle `{}` requires talkdnd >= {} (current {}); upgrade talkdnd first",
                bundle.id,
                bundle.min_cli_version,
                env!("CARGO_PKG_VERSION")
            );
        }

        // If already installed at the same version, verify first; skip if intact (unless --repair).
        let mut is_corrupted_managed = false;
        if let Some(inst) = installed.bundles.get(&bundle.id) {
            if inst.version == bundle.version
                && inst.archive_sha256.eq_ignore_ascii_case(&bundle.sha256)
            {
                if verify_bundle_tree(root, bundle, false).is_ok() {
                    if !repair {
                        println!(
                            "bundle `{}` (v{}) 已安装且校验完整，跳过。",
                            bundle.id, bundle.version
                        );
                        staged_list.push(StagedBundle {
                            bundle,
                            stage_dir_name: String::new(),
                            tree_dir: PathBuf::new(),
                            files: BTreeMap::new(),
                            book_dirs: Vec::new(),
                            skip: true,
                        });
                        continue;
                    }
                } else {
                    is_corrupted_managed = true;
                }
            }
        }
        let allow_repair_managed = repair || is_corrupted_managed;

        let stage_dir_name = format!("staging-{}-{pid}", bundle.id);
        let stage_root = root.join(ASSETS_STATE_DIR).join(&stage_dir_name);
        if stage_root.exists() {
            let _ = fs::remove_dir_all(&stage_root);
        }
        let tree_dir = stage_root.join("tree");
        fs::create_dir_all(&tree_dir)?;

        let part_path = stage_root.join("archive.part");
        let stage_res: Result<(BTreeMap<String, String>, Vec<String>)> = (|| {
            if let Some(dir) = from_dir {
                let src = find_local_archive(dir, bundle)?;
                fs::copy(&src, &part_path)
                    .with_context(|| format!("copy archive for `{}` to staging", bundle.id))?;
            } else {
                download_with_curl(&bundle.url, &part_path, bundle.bytes)?;
            }

            let (sha, bytes) = sha256_file(&part_path)?;
            if bytes != bundle.bytes {
                bail!(
                    "bundle `{}` archive size mismatch (expected {}, got {bytes})",
                    bundle.id,
                    bundle.bytes
                );
            }
            if !sha.eq_ignore_ascii_case(&bundle.sha256) {
                bail!("bundle `{}` archive sha256 mismatch", bundle.id);
            }

            extract_zip_safely(&part_path, &tree_dir, bundle.unpacked_bytes)?;
            let _ = fs::remove_file(&part_path);
            let (files, book_dirs) = verify_bundle_tree(&tree_dir, bundle, true)?;
            check_install_conflicts(root, bundle, &files, &installed, allow_repair_managed)?;
            Ok((files, book_dirs))
        })();

        match stage_res {
            Ok((files, book_dirs)) => {
                staged_list.push(StagedBundle {
                    bundle,
                    stage_dir_name,
                    tree_dir,
                    files,
                    book_dirs,
                    skip: false,
                });
            }
            Err(err) => {
                let _ = fs::remove_dir_all(&stage_root);
                // Clean any earlier staged dirs too
                for s in &staged_list {
                    if !s.stage_dir_name.is_empty() {
                        let _ =
                            fs::remove_dir_all(root.join(ASSETS_STATE_DIR).join(&s.stage_dir_name));
                    }
                }
                return Err(err);
            }
        }
    }

    // Stage 4: Atomic commit per bundle with persisted tx.json and rollback
    let fail_after: Option<usize> = std::env::var("TALKDND_ASSET_TEST_FAIL_AFTER_MOVES")
        .ok()
        .and_then(|v| v.parse().ok());

    for staged in staged_list {
        if staged.skip {
            continue;
        }
        let bundle = staged.bundle;
        let backup_dir_name = format!("backup-{}-{pid}", bundle.id);
        let backup_root = root.join(ASSETS_STATE_DIR).join(&backup_dir_name);
        if backup_root.exists() {
            let _ = fs::remove_dir_all(&backup_root);
        }
        fs::create_dir_all(&backup_root)?;

        let prev_files: BTreeMap<String, String> = installed
            .bundles
            .get(&bundle.id)
            .map(|b| b.files.clone())
            .unwrap_or_default();

        let mut replaced_files = Vec::new();
        let mut added_files = Vec::new();
        for rel in staged.files.keys() {
            if root.join(rel).exists() {
                replaced_files.push(rel.clone());
            } else {
                added_files.push(rel.clone());
            }
        }
        // Also backup obsolete files from previous version of this bundle so rollback restores them
        let mut obsolete_files = Vec::new();
        for rel in prev_files.keys() {
            if !staged.files.contains_key(rel) && root.join(rel).is_file() {
                replaced_files.push(rel.clone());
                obsolete_files.push(rel.clone());
            }
        }

        // Copy existing files into backup_root
        for rel in &replaced_files {
            let src = root.join(rel);
            let dst = backup_root.join(rel);
            if src.is_file() {
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(&src, &dst).with_context(|| format!("backup `{rel}`"))?;
            }
        }

        let tx = TxJournal {
            bundle_id: bundle.id.clone(),
            version: bundle.version.clone(),
            backup_dir: backup_dir_name.clone(),
            stage_dir: staged.stage_dir_name.clone(),
            replaced_files: replaced_files.clone(),
            added_files: added_files.clone(),
        };
        let tx_path = root.join(ASSETS_STATE_DIR).join(TX_FILE);
        atomic_write(&tx_path, serde_json::to_string_pretty(&tx)?.as_bytes())?;

        let commit_res: Result<()> = (|| {
            for (moved, rel) in staged.files.keys().enumerate() {
                if let Some(limit) = fail_after {
                    if moved >= limit {
                        bail!(
                            "injected failure after {moved} file moves for bundle `{}`",
                            bundle.id
                        );
                    }
                }
                let src = staged.tree_dir.join(rel);
                let dst = root.join(rel);
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                if dst.exists() {
                    fs::remove_file(&dst)?;
                }
                fs::rename(&src, &dst).with_context(|| format!("commit `{rel}`"))?;
            }
            for rel in &obsolete_files {
                let p = root.join(rel);
                if p.is_file() {
                    let _ = fs::remove_file(&p);
                }
            }
            // Post-commit verification before finalizing installed.json
            verify_bundle_tree(root, bundle, false)?;
            Ok(())
        })();

        if let Err(err) = commit_res {
            rollback_tx(root, &tx)?;
            let _ = fs::remove_file(&tx_path);
            return Err(err);
        }

        installed.schema_version = SCHEMA_VERSION;
        installed.bundles.insert(
            bundle.id.clone(),
            InstalledBundle {
                id: bundle.id.clone(),
                version: bundle.version.clone(),
                archive_sha256: bundle.sha256.clone(),
                installed_at: chrono::Utc::now().to_rfc3339(),
                files: staged.files,
                book_dirs: staged.book_dirs,
            },
        );
        save_installed(root, &installed)?;
        let _ = fs::remove_file(&tx_path);
        let _ = fs::remove_dir_all(&backup_root);
        let _ = fs::remove_dir_all(root.join(ASSETS_STATE_DIR).join(&staged.stage_dir_name));

        println!(
            "已安装 bundle `{}` (v{}, {} 本书)。",
            bundle.id,
            bundle.version,
            bundle.books.len()
        );
    }

    Ok(())
}

pub fn cmd_verify(root: &Path, target: Option<&str>, json_out: bool) -> Result<()> {
    let lock =
        load_lock(root)?.ok_or_else(|| anyhow!("missing {LOCK_FILE}; cannot verify assets"))?;
    let installed = load_installed(root)?;
    let has_tx = root.join(ASSETS_STATE_DIR).join(TX_FILE).is_file();

    let bundles: Vec<&BundleLock> = match target {
        Some(id) => {
            let b = lock
                .bundles
                .iter()
                .find(|b| b.id == id)
                .ok_or_else(|| anyhow!("unknown bundle `{id}`; run `talkdnd asset list`"))?;
            vec![b]
        }
        None => lock.bundles.iter().collect(),
    };

    let mut results = Vec::new();
    let mut failed = false;

    if has_tx {
        failed = true;
    }

    for b in bundles {
        let is_installed = installed.bundles.contains_key(&b.id);
        let status = evaluate_bundle_status(root, b, &installed);
        let ok = match &status {
            BundleStatus::Installed => true,
            BundleStatus::NotInstalled if target.is_none() => true,
            _ => false,
        };
        if !ok && (is_installed || target.is_some() || matches!(status, BundleStatus::Conflict(_)))
        {
            failed = true;
        }
        results.push(serde_json::json!({
            "id": b.id,
            "version": b.version,
            "installed": is_installed,
            "status": status.code(),
            "detail": status.label(),
            "ok": ok,
        }));
    }

    if json_out {
        let out = serde_json::json!({
            "ok": !failed,
            "incomplete_tx": has_tx,
            "bundles": results,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        if has_tx {
            println!("error: incomplete transaction journal at {ASSETS_STATE_DIR}/{TX_FILE}; run `talkdnd asset install <id>` to recover");
        }
        for r in &results {
            let id = r["id"].as_str().unwrap_or("");
            let st = r["status"].as_str().unwrap_or("");
            let detail = r["detail"].as_str().unwrap_or("");
            println!("  {id}: {st} — {detail}");
        }
    }

    if failed {
        bail!("asset verification failed; run `talkdnd asset install <id>` to repair");
    }
    Ok(())
}

pub fn cmd_uninstall(root: &Path, target: &str, force: bool) -> Result<()> {
    let _guard = AssetWriteLock::acquire(root)?;
    if let Some(msg) = recover_incomplete_tx(root)? {
        eprintln!("warning: {msg}");
    }
    let mut installed = load_installed(root)?;
    let Some(entry) = installed.bundles.get(target).cloned() else {
        bail!("bundle `{target}` is not installed");
    };

    // Check active save references
    let refs = find_save_references(root, target, &entry.book_dirs);
    if !refs.is_empty() && !force {
        bail!(
            "bundle `{target}` is referenced by save(s): {}; pass `--force` to uninstall anyway (Saves/ and .talkdnd/overrides/ are preserved)",
            refs.join(", ")
        );
    }

    let mut removed = 0usize;
    let mut kept_modified = Vec::new();
    for (rel, recorded_sha) in &entry.files {
        let abs = root.join(rel);
        if !abs.is_file() {
            continue;
        }
        let (cur_sha, _) = sha256_file(&abs)?;
        if cur_sha.eq_ignore_ascii_case(recorded_sha) {
            fs::remove_file(&abs).with_context(|| format!("remove `{rel}`"))?;
            removed += 1;
        } else {
            kept_modified.push(rel.clone());
        }
    }

    // Prune empty directories under managed book_dirs
    for dir in &entry.book_dirs {
        prune_empty_dirs(&root.join(dir));
    }

    installed.bundles.remove(target);
    save_installed(root, &installed)?;

    println!(
        "已卸载 bundle `{target}`（移除 {removed} 个未改动受管文件；保留 Saves/ 与 .talkdnd/overrides/）。"
    );
    if !kept_modified.is_empty() {
        println!("以下文件存在本地修改，已保留：{}", kept_modified.join(", "));
    }
    Ok(())
}

fn find_save_references(root: &Path, bundle_id: &str, book_dirs: &[String]) -> Vec<String> {
    let saves_dir = root.join("Saves");
    let Ok(entries) = fs::read_dir(&saves_dir) else {
        return Vec::new();
    };
    let slugs: Vec<String> = book_dirs
        .iter()
        .filter_map(|d| d.rsplit('/').next().map(str::to_ascii_lowercase))
        .collect();
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('_') || name.starts_with('.') {
            continue;
        }
        let meta = fs::read_to_string(p.join("save-meta.yaml")).unwrap_or_default();
        let camp = fs::read_to_string(p.join("combat/campaign.yaml")).unwrap_or_default();
        let combined = format!("{meta}\n{camp}").to_ascii_lowercase();
        let hit = if bundle_id == "core" {
            combined.contains("5e-full") || combined.contains("5.5e-full")
        } else {
            slugs.iter().any(|s| !s.is_empty() && combined.contains(s))
        };
        if hit {
            found.push(name.to_string());
        }
    }
    found.sort();
    found
}

fn prune_empty_dirs(dir: &Path) {
    if !dir.is_dir() {
        return;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.path().is_dir() {
                prune_empty_dirs(&e.path());
            }
        }
    }
    let _ = fs::remove_dir(dir);
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("talkdnd-asset-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut w = zip::ZipWriter::new(file);
        let opts = SimpleFileOptions::default();
        for (name, data) in entries {
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap();
    }

    #[test]
    fn rejects_zip_traversal_and_case_collision() {
        let root = temp_root("zip-bad");
        let z1 = root.join("traversal.zip");
        make_zip(&z1, &[("../evil.txt", b"x")]);
        assert!(extract_zip_safely(&z1, &root.join("out1"), 1).is_err());

        let z2 = root.join("case.zip");
        make_zip(
            &z2,
            &[
                ("Adventures/demo/index/A.md", b"a"),
                ("Adventures/demo/index/a.md", b"b"),
            ],
        );
        assert!(extract_zip_safely(&z2, &root.join("out2"), 2).is_err());

        let z3 = root.join("pdf.zip");
        make_zip(&z3, &[("Adventures/demo/book.pdf", b"%PDF")]);
        assert!(extract_zip_safely(&z3, &root.join("out3"), 4).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn semver_comparison_works() {
        assert!(cli_supports_version("1.27.0"));
        assert!(cli_supports_version("1.0.0"));
        assert!(!cli_supports_version("99.0.0"));
    }

    fn build_synthetic_bundle(root: &Path, archive_dir: &Path) -> AssetsLock {
        let book_dir = "Adventures/demo-quest";
        let pages_bytes = b"# Demo Quest\n\n<a id=\"p1\"></a>\nHello.\n";
        let index_bytes = b"{\"book\":\"demo-quest\",\"pages\":1}\n";
        let pages_rel = "index/demo-quest.pages.md";
        let index_rel = "index/index.json";

        let pages_sha = sha256_bytes(pages_bytes);
        let index_sha = sha256_bytes(index_bytes);
        let mut digest_buf = Vec::new();
        for (rel, sha) in [(pages_rel, &pages_sha), (index_rel, &index_sha)] {
            digest_buf.extend_from_slice(rel.as_bytes());
            digest_buf.push(0);
            digest_buf.extend_from_slice(sha.as_bytes());
            digest_buf.push(b'\n');
        }
        let content_digest = sha256_bytes(&digest_buf);

        let mut files = BTreeMap::new();
        files.insert(
            pages_rel.to_string(),
            ManifestFileEntry {
                sha256: pages_sha,
                bytes: pages_bytes.len() as u64,
            },
        );
        files.insert(
            index_rel.to_string(),
            ManifestFileEntry {
                sha256: index_sha,
                bytes: index_bytes.len() as u64,
            },
        );
        let manifest = BookManifest {
            schema_version: SCHEMA_VERSION,
            id: "demo-quest".to_string(),
            slug: "demo-quest".to_string(),
            category: "adventure".to_string(),
            title: "Demo Quest".to_string(),
            asset_version: "1.0.0".to_string(),
            license: "licensed-local".to_string(),
            edition: None,
            book_kind: None,
            source_pages: 1,
            content_digest,
            combat_coverage: None,
            files,
            images: Vec::new(),
        };
        let manifest_bytes = serde_json::to_vec_pretty(&manifest).unwrap();
        let manifest_sha = sha256_bytes(&manifest_bytes);

        fs::create_dir_all(archive_dir).unwrap();
        let zip_path = archive_dir.join("talkdnd-assets-adventure-demo-quest-v1.zip");
        let entries: [(&str, &[u8]); 3] = [
            ("Adventures/demo-quest/book.manifest.json", &manifest_bytes),
            (
                "Adventures/demo-quest/index/demo-quest.pages.md",
                pages_bytes,
            ),
            ("Adventures/demo-quest/index/index.json", index_bytes),
        ];
        make_zip(&zip_path, &entries);
        let (zip_sha, zip_bytes) = sha256_file(&zip_path).unwrap();
        let unpacked_bytes = (manifest_bytes.len() + pages_bytes.len() + index_bytes.len()) as u64;

        let lock = AssetsLock {
            schema_version: SCHEMA_VERSION,
            catalog_version: "test-1".to_string(),
            bundles: vec![BundleLock {
                id: "adventure-demo-quest".to_string(),
                version: "1.0.0".to_string(),
                min_cli_version: "1.27.0".to_string(),
                format: "zip".to_string(),
                url: "https://example.invalid/talkdnd-assets-adventure-demo-quest-v1.zip"
                    .to_string(),
                bytes: zip_bytes,
                unpacked_bytes,
                sha256: zip_sha,
                books: vec![LockedBook {
                    id: "demo-quest".to_string(),
                    asset_version: "1.0.0".to_string(),
                    manifest_path: format!("{book_dir}/book.manifest.json"),
                    manifest_sha256: manifest_sha,
                    pack_id: None,
                    pack_path: None,
                    pack_sha256: None,
                    pack_bytes: None,
                }],
            }],
        };
        fs::write(
            root.join(LOCK_FILE),
            serde_json::to_string_pretty(&lock).unwrap(),
        )
        .unwrap();
        lock
    }

    #[test]
    fn corrupted_managed_file_repairs_while_unmanaged_conflicts_stay_blocked() {
        let root = temp_root("repair-and-conflicts");
        let arch_dir = root.join("local_archives");
        let _lock = build_synthetic_bundle(&root, &arch_dir);

        // 1. Fresh install succeeds
        cmd_install(&root, "adventure-demo-quest", Some(&arch_dir), None, false).unwrap();
        cmd_verify(&root, Some("adventure-demo-quest"), false).unwrap();

        // 2. Tamper managed file -> verify fails -> install repairs cleanly without deadlock
        let managed = root.join("Adventures/demo-quest/index/demo-quest.pages.md");
        fs::write(&managed, b"corrupted bytes").unwrap();
        assert!(cmd_verify(&root, Some("adventure-demo-quest"), false).is_err());

        cmd_install(&root, "adventure-demo-quest", Some(&arch_dir), None, false).unwrap();
        cmd_verify(&root, Some("adventure-demo-quest"), false).unwrap();

        // 3. Explicit --repair also succeeds when tampered
        fs::write(&managed, b"corrupted again").unwrap();
        cmd_install(&root, "adventure-demo-quest", Some(&arch_dir), None, true).unwrap();
        cmd_verify(&root, Some("adventure-demo-quest"), false).unwrap();

        // 4. Unmanaged PDF in book dir is strictly blocked even with --repair
        let pdf = root.join("Adventures/demo-quest/user.pdf");
        fs::write(&pdf, b"%PDF-1.4").unwrap();
        assert!(cmd_install(&root, "adventure-demo-quest", Some(&arch_dir), None, true).is_err());
        fs::remove_file(&pdf).unwrap();

        // 5. Unmanaged file when bundle is NOT installed is strictly blocked even with --repair
        cmd_uninstall(&root, "adventure-demo-quest", true).unwrap();
        fs::create_dir_all(managed.parent().unwrap()).unwrap();
        fs::write(&managed, b"user handmade file").unwrap();
        assert!(cmd_install(&root, "adventure-demo-quest", Some(&arch_dir), None, true).is_err());
        assert_eq!(fs::read(&managed).unwrap(), b"user handmade file");

        let _ = fs::remove_dir_all(&root);
    }
}
