//! Bundled licensed asset management: lockfile parsing, offline verification,
//! dual-read v1/v2 contract enforcement, two-phase safe upgrade transactions,
//! and safe archive extraction.
//!
//! All mutable asset state lives under `.talkdnd/assets/` and local overrides
//! live under `.talkdnd/overrides/<book-id>/`. This module never modifies
//! `Saves/` and never prints book prose or download credentials.

pub mod visual;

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

pub const LOCK_SCHEMA_VERSION: u32 = 1;
pub const INSTALLED_SCHEMA_VERSION: u32 = 1;
pub const BOOK_MANIFEST_SCHEMA_VERSIONS: &[u32] = &[1, 2];
/// Legacy alias kept for external callers expecting lock/installed schema version 1.
pub const SCHEMA_VERSION: u32 = LOCK_SCHEMA_VERSION;

const MAX_ARCHIVE_ENTRIES: usize = 10_000;
const MAX_ARCHIVE_UNPACKED_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const INSTALLED_FILE: &str = "installed.json";
const TX_FILE: &str = "tx.json";
const LOCK_GUARD_FILE: &str = "asset.lock";

// ---------------------------------------------------------------------------
// Read-Only v1 Migration Verification Table (§1 locked baselines)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct V1LockedBookRef {
    pub id: &'static str,
    pub manifest_sha256: &'static str,
    pub pack_sha256: Option<&'static str>,
    pub pack_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
pub struct V1BundleBaseline {
    pub id: &'static str,
    pub version: &'static str,
    pub bytes: u64,
    pub unpacked_bytes: u64,
    pub sha256: &'static str,
    pub books: &'static [V1LockedBookRef],
}

pub const V1_MIGRATION_TABLE: &[V1BundleBaseline] = &[
    V1BundleBaseline {
        id: "core",
        version: "2026.12.24-v1",
        bytes: 70_364_994,
        unpacked_bytes: 90_462_044,
        sha256: "706093903952fc8bb1aa3558d1cd5ae442f89546deabc6e4a611fb08baf047bd",
        books: &[
            V1LockedBookRef {
                id: "full-2014-phb",
                manifest_sha256: "6bb6a467ffd5404dfbd213640b9683f81a4fcb700f7e636d1e50c2c3a57306d9",
                pack_sha256: Some(
                    "841f890893417ae9735f664e55b7831749adcadf18e3b1484426442c6de7a4c8",
                ),
                pack_bytes: Some(2_929_571),
            },
            V1LockedBookRef {
                id: "full-2014-dmg",
                manifest_sha256: "e8c5f6f2da5304d30cae43f9088f5149a1f82cc5d9716d3ab92f2a170354a5f0",
                pack_sha256: Some(
                    "34ca9bf22e2a7faba1af232ceb7a4723c18d69249336a25fdc8b4aea1700738f",
                ),
                pack_bytes: Some(2_271_827),
            },
            V1LockedBookRef {
                id: "full-2014-mm",
                manifest_sha256: "439bcdd675eb6db313772e4be14105d3d88045f16c46f196e4ca54887d758ce4",
                pack_sha256: Some(
                    "30cfadb0ef696f510dee0b441cddfffa236662bc1e40068c6532a38c542c6681",
                ),
                pack_bytes: Some(1_917_166),
            },
            V1LockedBookRef {
                id: "full-2024-phb",
                manifest_sha256: "821fdeb55a20ff5c37b3fc3414a0bf40645d2800fc935f8054e438dff91aecf8",
                pack_sha256: Some(
                    "27f219ac84fab33baec382c100bb87d0a4ca08e973f3a4cf314f3f123b457ba3",
                ),
                pack_bytes: Some(2_655_514),
            },
            V1LockedBookRef {
                id: "full-2024-dmg",
                manifest_sha256: "fc829f9285efcc359989d9939c4e7e9c340b37eb475d71e6e80be3d2387c7789",
                pack_sha256: Some(
                    "3969a1a3a3a98fe5ef310ad1bce413719820ddb285fe918f6a3ef2f0935d4a82",
                ),
                pack_bytes: Some(2_683_149),
            },
            V1LockedBookRef {
                id: "full-2024-mm",
                manifest_sha256: "e3d7b9531a10482d6cc3eb12dc3cb57de599c1943b8a7549ab303b19c825294e",
                pack_sha256: Some(
                    "a69edf8fc541e89873a2732e0880c56f0c1f7163dc52c021fa9dfea6379971fe",
                ),
                pack_bytes: Some(2_907_427),
            },
        ],
    },
    V1BundleBaseline {
        id: "adventure-candlekeep-mysteries",
        version: "2026.12.24-v1",
        bytes: 4_780_275,
        unpacked_bytes: 5_552_977,
        sha256: "8be57087305132d39f43b9d75ddecc60b2791a8c6debb3a7921522f87e62ced4",
        books: &[V1LockedBookRef {
            id: "adventure-candlekeep-mysteries",
            manifest_sha256: "0baf30b89a82d2ae7323285c2f2d81d991fbc59eb2f420649d0a2334158bbe53",
            pack_sha256: None,
            pack_bytes: None,
        }],
    },
    V1BundleBaseline {
        id: "adventure-curse-of-strahd",
        version: "2026.12.24-v1",
        bytes: 7_790_970,
        unpacked_bytes: 8_626_411,
        sha256: "a63700bb8d2fdba2d284c325e061d7877d19c788667ca411d2176b49bbce32c0",
        books: &[V1LockedBookRef {
            id: "adventure-curse-of-strahd",
            manifest_sha256: "d9d78bc09f6d95d2ca819839ae9f8a395bb9aa37f8226c5eb5a1b59000850914",
            pack_sha256: None,
            pack_bytes: None,
        }],
    },
    V1BundleBaseline {
        id: "adventure-journeys-through-the-radiant-citadel",
        version: "2026.12.24-v1",
        bytes: 4_674_226,
        unpacked_bytes: 5_478_851,
        sha256: "ec88f1144df245c54b6cfcb34339a1fe320f13ab95f52b943e986dc20402da03",
        books: &[V1LockedBookRef {
            id: "adventure-journeys-through-the-radiant-citadel",
            manifest_sha256: "18710c59371d54df447244ec41b740f38b387edd33e9a307008c8fccc57b0fe8",
            pack_sha256: None,
            pack_bytes: None,
        }],
    },
    V1BundleBaseline {
        id: "adventure-keys-from-the-golden-vault",
        version: "2026.12.24-v1",
        bytes: 16_575_961,
        unpacked_bytes: 17_260_435,
        sha256: "bc0b81d747780ebef2dbb4d1e92eca1db3f73e3087c961718d4d8e88b4220a39",
        books: &[V1LockedBookRef {
            id: "adventure-keys-from-the-golden-vault",
            manifest_sha256: "0771c69efee4aca0d035f4965dbf6acfeb79d16905c3e3f325b199589aaaed2f",
            pack_sha256: None,
            pack_bytes: None,
        }],
    },
    V1BundleBaseline {
        id: "adventure-storm-kings-thunder",
        version: "2026.12.24-v1",
        bytes: 7_461_340,
        unpacked_bytes: 8_580_216,
        sha256: "9ba0676c3bb50c765b6aedc826bde9959714c099750bb9cd74ec6cf4283ad1ff",
        books: &[V1LockedBookRef {
            id: "adventure-storm-kings-thunder",
            manifest_sha256: "200b9750be5bccc90e16ef8be521b43e42a78e66942e7109a606c3eb951bdbb4",
            pack_sha256: None,
            pack_bytes: None,
        }],
    },
    V1BundleBaseline {
        id: "adventure-the-wild-beyond-the-witchlight",
        version: "2026.12.24-v1",
        bytes: 9_033_876,
        unpacked_bytes: 9_859_931,
        sha256: "f54a83634e6dc2dd69d7798a24dbb02d9980b686d22f9701e216c64f052a5dd1",
        books: &[V1LockedBookRef {
            id: "adventure-the-wild-beyond-the-witchlight",
            manifest_sha256: "1a002e89d6702e67c3365caf08f0c76a9a219722620223f94115ac848b0062ec",
            pack_sha256: None,
            pack_bytes: None,
        }],
    },
    V1BundleBaseline {
        id: "adventure-waterdeep-dragon-heist",
        version: "2026.12.24-v1",
        bytes: 15_825_598,
        unpacked_bytes: 16_687_775,
        sha256: "1123652f01b398920d7781c386954f5ec9fc539def039d4e2cd55cc03ac82507",
        books: &[V1LockedBookRef {
            id: "adventure-waterdeep-dragon-heist",
            manifest_sha256: "e0aa07c8acb68513e94b13446cb367402cc1828ea2a441da7bf9e30481b642a9",
            pack_sha256: None,
            pack_bytes: None,
        }],
    },
];

pub fn v1_baseline_for_bundle(bundle_id: &str) -> Option<&'static V1BundleBaseline> {
    V1_MIGRATION_TABLE.iter().find(|b| b.id == bundle_id)
}

// ---------------------------------------------------------------------------
// Schema v1 / v2 Types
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
    /// Expected `book.manifest.json` schema version. Omitted means 1 only; v2 sets 2 explicitly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_schema: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack_bytes: Option<u64>,
}

impl LockedBook {
    pub fn expected_manifest_schema(&self) -> u32 {
        self.manifest_schema.unwrap_or(1)
    }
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book_kind: Option<String>,
    pub source_pages: u32,
    pub content_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combat_coverage: Option<CombatCoverage>,
    #[serde(default)]
    pub files: BTreeMap<String, ManifestFileEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assets: Vec<visual::ManifestAsset>,
    /// Always serialized as a JSON array (even when empty) for compatibility with
    /// read-only `combat-sim/src/content/full_pack.rs::collect_images`.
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    pub page: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub path: String,
    pub visibility: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dm_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    #[serde(default = "default_tx_stage")]
    stage: String,
    backup_dir: String,
    stage_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prev_installed_existed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prev_installed_backup: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prev_installed_sha256: Option<String>,
    #[serde(default)]
    replaced_files: Vec<String>,
    #[serde(default)]
    added_files: Vec<String>,
    #[serde(default)]
    obsolete_files: Vec<String>,
    #[serde(default)]
    committed: bool,
}

fn default_tx_stage() -> String {
    "committing".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FrozenBundleMarker {
    bundle_id: String,
    reason: String,
    frozen_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerExportSummary {
    pub id: String,
    pub format: String,
    pub input_sha256: String,
    pub output_sha256: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VisualBookReport {
    pub book_id: String,
    pub schema_version: u32,
    pub total_files: usize,
    pub total_assets: usize,
    pub total_images: usize,
    pub visual_prompts: usize,
    pub maps_25d: usize,
    pub topologies: usize,
    pub handout_texts: usize,
    pub player_permits: usize,
    pub player_svg: usize,
    pub player_txt: usize,
    pub player_webp: usize,
    pub webp_checked: usize,
    pub player_exports_verified: usize,
    pub invalid_refs: usize,
    #[serde(default)]
    pub player_exports: Vec<PlayerExportSummary>,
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

fn frozen_marker_path(root: &Path, bundle_id: &str) -> PathBuf {
    root.join(ASSETS_STATE_DIR)
        .join(format!("frozen-{bundle_id}.json"))
}

fn freeze_bundle(root: &Path, bundle_id: &str, reason: &str) {
    let marker = FrozenBundleMarker {
        bundle_id: bundle_id.to_string(),
        reason: reason.to_string(),
        frozen_at: chrono::Utc::now().to_rfc3339(),
    };
    if let Ok(body) = serde_json::to_string_pretty(&marker) {
        let _ = atomic_write(frozen_marker_path(root, bundle_id), body.as_bytes());
    }
}

fn check_frozen_bundle(root: &Path, bundle_id: &str) -> Option<String> {
    let p = frozen_marker_path(root, bundle_id);
    if !p.exists() {
        return None;
    }
    match fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str::<FrozenBundleMarker>(&s).ok())
    {
        Some(m) => Some(format!(
            "bundle `{}` is frozen after failed recovery: {}",
            m.bundle_id, m.reason
        )),
        None => Some(format!("bundle `{bundle_id}` is frozen (corrupt marker)")),
    }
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
    if lock.schema_version != LOCK_SCHEMA_VERSION {
        bail!(
            "unsupported assets-lock schema_version {} (expected {LOCK_SCHEMA_VERSION}); upgrade talkdnd",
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
            let expected_schema = book.expected_manifest_schema();
            if !BOOK_MANIFEST_SCHEMA_VERSIONS.contains(&expected_schema) {
                bail!(
                    "bundle {}: unsupported manifest_schema {} for {}",
                    b.id,
                    expected_schema,
                    book.id
                );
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
            schema_version: INSTALLED_SCHEMA_VERSION,
            bundles: BTreeMap::new(),
        });
    }
    let text = fs::read_to_string(&path)
        .with_context(|| format!("read {ASSETS_STATE_DIR}/{INSTALLED_FILE}"))?;
    let state: InstalledState = serde_json::from_str(&text)
        .with_context(|| format!("parse {ASSETS_STATE_DIR}/{INSTALLED_FILE}"))?;
    if state.schema_version != INSTALLED_SCHEMA_VERSION {
        bail!(
            "unsupported installed state schema_version {} (expected {INSTALLED_SCHEMA_VERSION})",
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
// Content Digest & Dual-Read (v1/v2) Manifest Verification
// ---------------------------------------------------------------------------

pub fn compute_content_digest(book_dir: &Path) -> Result<String> {
    compute_content_digest_with_mode(book_dir, false)
}

pub fn compute_content_digest_v2(book_dir: &Path) -> Result<String> {
    compute_content_digest_with_mode(book_dir, true)
}

fn compute_content_digest_with_mode(book_dir: &Path, require_single_pages: bool) -> Result<String> {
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
    if require_single_pages && pages_files.len() != 1 {
        bail!(
            "v2 book requires exactly 1 index/*.pages.md file (found {})",
            pages_files.len()
        );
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
) -> Result<(BookManifest, BTreeMap<String, String>, VisualBookReport)> {
    let manifest_rel = normalize_rel_path(&locked.manifest_path)?;
    ensure_no_symlink_in_ancestors(tree_root, &manifest_rel)?;
    let manifest_abs = tree_root.join(&manifest_rel);
    if !manifest_abs.is_file() {
        bail!("missing {manifest_rel}");
    }
    let manifest_bytes = fs::read(&manifest_abs).with_context(|| format!("read {manifest_rel}"))?;
    let actual_m_sha = sha256_bytes(&manifest_bytes);
    if !actual_m_sha.eq_ignore_ascii_case(&locked.manifest_sha256) {
        bail!("manifest sha256 mismatch at {manifest_rel}");
    }

    let expected_schema = locked.expected_manifest_schema();
    if !BOOK_MANIFEST_SCHEMA_VERSIONS.contains(&expected_schema) {
        bail!("{manifest_rel}: unsupported expected manifest_schema {expected_schema}");
    }

    if expected_schema == 2 {
        visual::validate_manifest_v2_bytes(&manifest_bytes)
            .with_context(|| format!("v2 manifest contract failed for {manifest_rel}"))?;
    }

    let manifest: BookManifest =
        serde_json::from_slice(&manifest_bytes).with_context(|| format!("parse {manifest_rel}"))?;

    if !BOOK_MANIFEST_SCHEMA_VERSIONS.contains(&manifest.schema_version) {
        bail!(
            "{manifest_rel}: unsupported schema_version {}",
            manifest.schema_version
        );
    }
    if manifest.schema_version != expected_schema {
        bail!(
            "{manifest_rel}: schema_version {} does not match lockfile expected manifest_schema {expected_schema}",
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

    // For v2 visual/image files, cache verified byte buffers in memory to avoid double reads
    // and TOCTOU drift between SHA-256 verification and visual/WebP/player checks.
    let mut verified_buffers: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let v2_buffer_paths: BTreeSet<&str> = if manifest.schema_version == 2 {
        let mut s = BTreeSet::new();
        for a in &manifest.assets {
            s.insert(a.path.as_str());
        }
        for img in &manifest.images {
            s.insert(img.path.as_str());
        }
        s
    } else {
        BTreeSet::new()
    };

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
        if manifest.schema_version == 2 && entry.bytes == 0 {
            bail!("{manifest_rel}: v2 file `{full_rel}` must have bytes >= 1");
        }
        ensure_no_symlink_in_ancestors(tree_root, &full_rel)?;
        let abs = book_dir_abs.join(&rel_norm);
        if !abs.is_file() {
            bail!("missing managed file `{full_rel}`");
        }
        let (sha, bytes) = if v2_buffer_paths.contains(rel_norm.as_str()) {
            let buf = fs::read(&abs).with_context(|| format!("read `{full_rel}`"))?;
            let len = buf.len() as u64;
            let h = sha256_bytes(&buf);
            verified_buffers.insert(rel_norm.clone(), buf);
            (h, len)
        } else {
            sha256_file(&abs)?
        };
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
    let actual_digest =
        compute_content_digest_with_mode(&book_dir_abs, manifest.schema_version == 2)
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

    let mut report = VisualBookReport {
        book_id: manifest.id.clone(),
        schema_version: manifest.schema_version,
        total_files: manifest.files.len(),
        total_assets: manifest.assets.len(),
        total_images: manifest.images.len(),
        ..Default::default()
    };

    if manifest.schema_version == 2 {
        verify_v2_visual_artifacts(&book_dir_abs, &manifest, &verified_buffers, &mut report)?;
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

    Ok((manifest, owned_files, report))
}

fn verify_v2_visual_artifacts(
    book_dir_abs: &Path,
    manifest: &BookManifest,
    verified_buffers: &BTreeMap<String, Vec<u8>>,
    report: &mut VisualBookReport,
) -> Result<()> {
    // Verify index/handouts.yaml if present
    crate::handout::public::verify_v2_handouts_yaml(book_dir_abs, manifest)?;

    let images_by_id: BTreeMap<&str, &ManifestImage> =
        manifest.images.iter().map(|i| (i.id.as_str(), i)).collect();
    let image_paths_by_id: BTreeMap<&str, &str> = manifest
        .images
        .iter()
        .map(|i| (i.id.as_str(), i.path.as_str()))
        .collect();
    let files_sha: BTreeMap<String, String> = manifest
        .files
        .iter()
        .map(|(k, v)| (k.clone(), v.sha256.clone()))
        .collect();

    // 1. Validate every declared WebP image buffer (container + metadata + dimensions)
    for img in &manifest.images {
        let buf = verified_buffers
            .get(&img.path)
            .ok_or_else(|| anyhow!("missing verified buffer for image `{}`", img.path))?;
        let expected_dims = match (img.width, img.height) {
            (Some(w), Some(h)) => Some((w, h)),
            _ => bail!("v2 image `{}` missing width/height", img.id),
        };
        crate::handout::public::verify_clean_webp(buf, expected_dims).with_context(|| {
            format!("image `{}` ({}) failed WebP verification", img.id, img.path)
        })?;
        report.webp_checked += 1;
    }

    // 2. Parse & validate visual JSONs per asset, collecting map-25d / topology node sets
    //    for cross-asset external reference verification.
    let mut parsed_prompts: BTreeMap<&str, visual::VisualPromptsDoc> = BTreeMap::new();
    let mut prompt_asset_ids_by_path: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut map25d_rooms_by_asset: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut topo_nodes_by_asset: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut topo_docs: Vec<(&str, visual::MapTopologyDoc)> = Vec::new();

    for asset in &manifest.assets {
        let buf = verified_buffers
            .get(&asset.path)
            .ok_or_else(|| anyhow!("missing verified buffer for asset `{}`", asset.path))?;

        match asset.kind.as_str() {
            "visual_prompt" => {
                report.visual_prompts += 1;
                prompt_asset_ids_by_path
                    .entry(asset.path.as_str())
                    .or_default()
                    .insert(asset.id.as_str());
                if !parsed_prompts.contains_key(asset.path.as_str()) {
                    let doc = visual::parse_and_validate_visual_prompts(buf)
                        .with_context(|| format!("validate {}", asset.path))?;
                    if doc.book_id != manifest.id {
                        bail!(
                            "{}: book_id `{}` != manifest.id `{}`",
                            asset.path,
                            doc.book_id,
                            manifest.id
                        );
                    }
                    parsed_prompts.insert(asset.path.as_str(), doc);
                }
                let doc = &parsed_prompts[asset.path.as_str()];
                let entry = doc
                    .entries
                    .iter()
                    .find(|e| e.asset_id == asset.id)
                    .ok_or_else(|| {
                        anyhow!(
                            "{}: missing visual-prompt entry for `{}`",
                            asset.path,
                            asset.id
                        )
                    })?;
                if entry.page != asset.page {
                    bail!(
                        "{}: entry `{}` page ({}) != manifest asset page ({})",
                        asset.path,
                        asset.id,
                        entry.page,
                        asset.page
                    );
                }
                if entry.cannot_replace_reason.is_some() && asset.image_ids.is_empty() {
                    bail!(
                        "{}: entry `{}` sets cannot_replace_reason so manifest asset must retain at least one DM image in image_ids",
                        asset.path,
                        asset.id
                    );
                }
            }
            "map-25d" => {
                report.maps_25d += 1;
                let doc = visual::parse_and_validate_map25d(buf)
                    .with_context(|| format!("validate {}", asset.path))?;
                if doc.book_id != manifest.id || doc.asset_id != asset.id || doc.page != asset.page
                {
                    bail!(
                        "{}: metadata (book_id={}, asset_id={}, page={}) != manifest ({}, {}, {})",
                        asset.path,
                        doc.book_id,
                        doc.asset_id,
                        doc.page,
                        manifest.id,
                        asset.id,
                        asset.page
                    );
                }
                let mut rooms = BTreeSet::new();
                for lvl in &doc.levels {
                    for r in &lvl.rooms {
                        rooms.insert(r.id.clone());
                    }
                }
                map25d_rooms_by_asset.insert(asset.id.as_str(), rooms);

                if let Some(perm) = &asset.player {
                    let computed_in = visual::compute_player_input_sha256(
                        &manifest.id,
                        &manifest.asset_version,
                        asset,
                        perm,
                        &image_paths_by_id,
                        &files_sha,
                    )?;
                    if computed_in != perm.input_sha256 {
                        bail!(
                            "asset `{}` player permit `{}` input_sha256 mismatch",
                            asset.id,
                            perm.id
                        );
                    }
                    let svg = crate::handout::map_svg::render_map25d_public_svg(&doc)
                        .with_context(|| format!("render player SVG for `{}`", asset.id))?;
                    let actual_out = sha256_bytes(&svg);
                    if !actual_out.eq_ignore_ascii_case(&perm.output_sha256) {
                        bail!(
                            "asset `{}` player permit `{}` output_sha256 mismatch (expected {}, computed {actual_out})",
                            asset.id,
                            perm.id,
                            perm.output_sha256
                        );
                    }
                    report.player_permits += 1;
                    report.player_svg += 1;
                    report.player_exports_verified += 1;
                    report.player_exports.push(PlayerExportSummary {
                        id: perm.id.clone(),
                        format: perm.format.clone(),
                        input_sha256: perm.input_sha256.clone(),
                        output_sha256: perm.output_sha256.clone(),
                    });
                }
            }
            "topology" => {
                report.topologies += 1;
                let doc = visual::parse_and_validate_topology(buf)
                    .with_context(|| format!("validate {}", asset.path))?;
                if doc.book_id != manifest.id || doc.asset_id != asset.id || doc.page != asset.page
                {
                    bail!(
                        "{}: metadata mismatch against manifest asset `{}`",
                        asset.path,
                        asset.id
                    );
                }
                let nodes: BTreeSet<String> = doc.nodes.iter().map(|n| n.id.clone()).collect();
                topo_nodes_by_asset.insert(asset.id.as_str(), nodes);
                topo_docs.push((asset.id.as_str(), doc));

                if let Some(perm) = &asset.player {
                    verify_webp_player_permit(
                        manifest,
                        asset,
                        perm,
                        &images_by_id,
                        &image_paths_by_id,
                        &files_sha,
                        verified_buffers,
                    )?;
                    report.player_permits += 1;
                    report.player_webp += 1;
                    report.player_exports_verified += 1;
                    report.player_exports.push(PlayerExportSummary {
                        id: perm.id.clone(),
                        format: perm.format.clone(),
                        input_sha256: perm.input_sha256.clone(),
                        output_sha256: perm.output_sha256.clone(),
                    });
                }
            }
            "verbatim_handout" => {
                report.handout_texts += 1;
                let doc = visual::parse_and_validate_handout_text(buf)
                    .with_context(|| format!("validate {}", asset.path))?;
                if doc.book_id != manifest.id || doc.asset_id != asset.id || doc.page != asset.page
                {
                    bail!(
                        "{}: metadata mismatch against manifest asset `{}`",
                        asset.path,
                        asset.id
                    );
                }
                if doc.layout_required {
                    if asset.image_ids.is_empty() {
                        bail!(
                            "{}: layout_required=true requires non-empty image_ids for asset `{}`",
                            asset.path,
                            asset.id
                        );
                    }
                    if let Some(perm) = &asset.player {
                        if perm.format == "txt" {
                            bail!(
                                "{}: layout_required=true forbids txt player permit `{}` (must use independent player image)",
                                asset.path,
                                perm.id
                            );
                        }
                    }
                }
                if let Some(perm) = &asset.player {
                    match perm.format.as_str() {
                        "txt" => {
                            let computed_in = visual::compute_player_input_sha256(
                                &manifest.id,
                                &manifest.asset_version,
                                asset,
                                perm,
                                &image_paths_by_id,
                                &files_sha,
                            )?;
                            if computed_in != perm.input_sha256 {
                                bail!(
                                    "asset `{}` player permit `{}` input_sha256 mismatch",
                                    asset.id,
                                    perm.id
                                );
                            }
                            let txt = visual::render_handout_text(&doc);
                            let actual_out = sha256_bytes(&txt);
                            if !actual_out.eq_ignore_ascii_case(&perm.output_sha256) {
                                bail!(
                                    "asset `{}` player permit `{}` output_sha256 mismatch",
                                    asset.id,
                                    perm.id
                                );
                            }
                            report.player_permits += 1;
                            report.player_txt += 1;
                            report.player_exports_verified += 1;
                            report.player_exports.push(PlayerExportSummary {
                                id: perm.id.clone(),
                                format: perm.format.clone(),
                                input_sha256: perm.input_sha256.clone(),
                                output_sha256: perm.output_sha256.clone(),
                            });
                        }
                        "webp" => {
                            verify_webp_player_permit(
                                manifest,
                                asset,
                                perm,
                                &images_by_id,
                                &image_paths_by_id,
                                &files_sha,
                                verified_buffers,
                            )?;
                            report.player_permits += 1;
                            report.player_webp += 1;
                            report.player_exports_verified += 1;
                            report.player_exports.push(PlayerExportSummary {
                                id: perm.id.clone(),
                                format: perm.format.clone(),
                                input_sha256: perm.input_sha256.clone(),
                                output_sha256: perm.output_sha256.clone(),
                            });
                        }
                        other => bail!("unexpected verbatim_handout player format `{other}`"),
                    }
                }
            }
            other => bail!("unknown v2 asset kind `{other}`"),
        }
    }

    // 2b. Reverse closure on visual-prompts.json: reject orphan entries not declared in manifest.assets
    for (doc_path, doc) in &parsed_prompts {
        let declared = prompt_asset_ids_by_path.get(doc_path);
        for entry in &doc.entries {
            if !declared.is_some_and(|set| set.contains(entry.asset_id.as_str())) {
                bail!(
                    "{doc_path}: orphan visual-prompt entry `{}` is not declared in manifest.assets",
                    entry.asset_id
                );
            }
        }
    }

    // 3. Cross-asset external reference check for map-topology (can target topology node OR map-25d room)
    for (self_asset_id, doc) in &topo_docs {
        for n in &doc.nodes {
            if let Some(ext) = &n.external {
                if ext.asset_id == *self_asset_id {
                    bail!(
                        "topology `{self_asset_id}` node `{}` external self-reference forbidden",
                        n.id
                    );
                }
                let found_in_topo = topo_nodes_by_asset
                    .get(ext.asset_id.as_str())
                    .is_some_and(|set| set.contains(&ext.node_id));
                let found_in_map25d = map25d_rooms_by_asset
                    .get(ext.asset_id.as_str())
                    .is_some_and(|set| set.contains(&ext.node_id));
                if !found_in_topo && !found_in_map25d {
                    bail!(
                        "topology `{self_asset_id}` node `{}` external target `{}:{}` not found in book",
                        n.id,
                        ext.asset_id,
                        ext.node_id
                    );
                }
            }
        }
    }

    Ok(())
}

fn verify_webp_player_permit(
    manifest: &BookManifest,
    asset: &visual::ManifestAsset,
    perm: &visual::PlayerPermit,
    images_by_id: &BTreeMap<&str, &ManifestImage>,
    image_paths_by_id: &BTreeMap<&str, &str>,
    files_sha: &BTreeMap<String, String>,
    verified_buffers: &BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    let computed_in = visual::compute_player_input_sha256(
        &manifest.id,
        &manifest.asset_version,
        asset,
        perm,
        image_paths_by_id,
        files_sha,
    )?;
    if computed_in != perm.input_sha256 {
        bail!(
            "asset `{}` webp permit `{}` input_sha256 mismatch",
            asset.id,
            perm.id
        );
    }
    let img_id = perm
        .image_id
        .as_deref()
        .ok_or_else(|| anyhow!("webp permit `{}` missing image_id", perm.id))?;
    let img = images_by_id
        .get(img_id)
        .ok_or_else(|| anyhow!("webp permit `{}` unknown image_id `{img_id}`", perm.id))?;
    if img.visibility != "player" {
        bail!(
            "webp permit `{}` references non-player image `{img_id}`",
            perm.id
        );
    }
    let buf = verified_buffers
        .get(&img.path)
        .ok_or_else(|| anyhow!("missing verified buffer for `{}`", img.path))?;
    let actual_out = sha256_bytes(buf);
    if !actual_out.eq_ignore_ascii_case(&perm.output_sha256) {
        bail!(
            "webp permit `{}` output_sha256 mismatch against `{}`",
            perm.id,
            img.path
        );
    }
    Ok(())
}

type VerifiedBundleTree = (BTreeMap<String, String>, Vec<String>, Vec<VisualBookReport>);
type StagedBundleData = (BTreeMap<String, String>, Vec<String>, Vec<String>);

fn verify_bundle_tree(
    tree_root: &Path,
    bundle: &BundleLock,
    check_no_extra_files: bool,
) -> Result<VerifiedBundleTree> {
    let mut expected_files = BTreeMap::new();
    let mut book_dirs = Vec::new();
    let mut reports = Vec::new();
    for book in &bundle.books {
        let (_, files, rep) = verify_book_in_tree(tree_root, book)?;
        let dir = book_dir_from_manifest_path(&book.manifest_path)?;
        book_dirs.push(dir);
        reports.push(rep);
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
    Ok((expected_files, book_dirs, reports))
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
// Public Helpers for Library / Start / Index / Handout
// ---------------------------------------------------------------------------

/// Return all relative book directories managed by installed or locked assets.
/// If `installed.json` or `tx.json` is corrupt/pending, still includes all locked book dirs
/// so callers never bypass `verify_managed_book`.
pub fn managed_book_dirs(root: &Path) -> BTreeSet<String> {
    let mut dirs = BTreeSet::new();
    let installed_res = load_installed(root);
    let has_tx = root.join(ASSETS_STATE_DIR).join(TX_FILE).exists();
    let installed_bad = installed_res.is_err();

    if let Ok(state) = installed_res {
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
                    if root.join(&dir).join("book.manifest.json").is_file()
                        || installed_bad
                        || has_tx
                        || check_frozen_bundle(root, &b.id).is_some()
                    {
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

fn failed_book_check(rel_norm: String, bundle_id: &str, error: String) -> ManagedBookCheck {
    ManagedBookCheck {
        locked: LockedBook {
            id: rel_norm.clone(),
            asset_version: String::new(),
            manifest_path: format!("{rel_norm}/book.manifest.json"),
            manifest_sha256: String::new(),
            manifest_schema: None,
            pack_id: None,
            pack_path: None,
            pack_sha256: None,
            pack_bytes: None,
        },
        bundle_id: bundle_id.to_string(),
        bundle_version: String::new(),
        book_dir: rel_norm,
        manifest: None,
        ok: false,
        error: Some(error),
    }
}

/// Verify a specific managed book directory against `assets-lock.json`, `installed.json`,
/// and transaction state (`tx.json` / frozen markers).
/// Returns `None` if `rel_dir` is NOT a managed/bundled book directory.
/// Fail-closed: never swallows corrupt `installed.json` or pending/corrupt `tx.json`.
pub fn verify_managed_book(root: &Path, rel_dir: &str) -> Option<ManagedBookCheck> {
    let rel_norm = rel_dir.trim_end_matches('/').replace('\\', "/");
    let abs_dir = root.join(&rel_norm);
    let has_manifest_file = abs_dir.join("book.manifest.json").is_file();

    let installed_res = load_installed(root);
    let installed_err = installed_res.as_ref().err().map(|e| e.to_string());
    let installed_ok = installed_res.ok();
    let in_installed = installed_ok
        .as_ref()
        .is_some_and(|s| s.bundles.values().any(|b| b.book_dirs.contains(&rel_norm)));

    let lock = match load_lock(root) {
        Ok(Some(l)) => l,
        Ok(None) => {
            if has_manifest_file || in_installed {
                return Some(failed_book_check(
                    rel_norm,
                    "unknown",
                    "missing assets-lock.json; run `talkdnd asset verify`".to_string(),
                ));
            }
            return None;
        }
        Err(err) => {
            if has_manifest_file || in_installed {
                return Some(failed_book_check(
                    rel_norm,
                    "unknown",
                    format!("invalid assets-lock.json: {err}"),
                ));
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
            return Some(failed_book_check(
                rel_norm,
                "untracked",
                "book.manifest.json is not trusted by assets-lock.json; run `talkdnd asset verify`"
                    .to_string(),
            ));
        }
        return None;
    };

    // Fail-closed if tx.json exists (pending or corrupt) or installed.json is corrupt or bundle frozen
    let tx_path = root.join(ASSETS_STATE_DIR).join(TX_FILE);
    if has_manifest_file || in_installed || tx_path.exists() || installed_err.is_some() {
        if let Some(reason) = check_frozen_bundle(root, &bundle.id) {
            return Some(ManagedBookCheck {
                locked: locked.clone(),
                bundle_id: bundle.id.clone(),
                bundle_version: bundle.version.clone(),
                book_dir: rel_norm,
                manifest: None,
                ok: false,
                error: Some(reason),
            });
        }
        if tx_path.exists() {
            return Some(ManagedBookCheck {
                locked: locked.clone(),
                bundle_id: bundle.id.clone(),
                bundle_version: bundle.version.clone(),
                book_dir: rel_norm,
                manifest: None,
                ok: false,
                error: Some(format!(
                    "pending or corrupted transaction at {ASSETS_STATE_DIR}/{TX_FILE}; run `talkdnd asset install {}` to recover",
                    bundle.id
                )),
            });
        }
        if let Some(err) = installed_err {
            return Some(ManagedBookCheck {
                locked: locked.clone(),
                bundle_id: bundle.id.clone(),
                bundle_version: bundle.version.clone(),
                book_dir: rel_norm,
                manifest: None,
                ok: false,
                error: Some(format!(
                    "corrupted {ASSETS_STATE_DIR}/{INSTALLED_FILE}: {err}"
                )),
            });
        }
    }

    // Only treat as managed if installed OR book.manifest.json exists on disk.
    if !has_manifest_file && !in_installed {
        return None;
    }

    // If installed record exists for this bundle, require version match
    if let Some(inst) = installed_ok
        .as_ref()
        .and_then(|s| s.bundles.get(&bundle.id))
    {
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
        Ok((manifest, _, _)) => Some(ManagedBookCheck {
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
// Two-Phase Transaction Recovery & Rollback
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

    if tx.committed {
        // Crash occurred after installed.json was saved; re-verify committed state before cleanup.
        let verify_res: Result<()> = (|| {
            let installed = load_installed(root)?;
            let inst = installed.bundles.get(&tx.bundle_id).ok_or_else(|| {
                anyhow!(
                    "committed tx for `{}` missing from installed.json",
                    tx.bundle_id
                )
            })?;
            if inst.version != tx.version {
                bail!(
                    "committed tx version ({}) differs from installed.json ({}) for `{}`",
                    tx.version,
                    inst.version,
                    tx.bundle_id
                );
            }
            if let Some(lock) = load_lock(root)? {
                if let Some(bundle) = lock
                    .bundles
                    .iter()
                    .find(|b| b.id == tx.bundle_id && b.version == tx.version)
                {
                    verify_bundle_tree(root, bundle, false)?;
                }
            }
            Ok(())
        })();
        if let Err(err) = verify_res {
            freeze_bundle(root, &tx.bundle_id, &err.to_string());
            bail!(
                "failed to verify committed transaction for `{}` (bundle frozen): {err}",
                tx.bundle_id
            );
        }
        let backup_root = root.join(ASSETS_STATE_DIR).join(&tx.backup_dir);
        let stage_root = root.join(ASSETS_STATE_DIR).join(&tx.stage_dir);
        let cleanup_res: Result<()> = (|| {
            fs::remove_file(&tx_path)
                .with_context(|| format!("remove {ASSETS_STATE_DIR}/{TX_FILE}"))?;
            if backup_root.exists() {
                fs::remove_dir_all(&backup_root)
                    .with_context(|| format!("remove backup dir `{}`", tx.backup_dir))?;
            }
            if stage_root.exists() {
                fs::remove_dir_all(&stage_root)
                    .with_context(|| format!("remove stage dir `{}`", tx.stage_dir))?;
            }
            Ok(())
        })();
        if let Err(err) = cleanup_res {
            freeze_bundle(root, &tx.bundle_id, &err.to_string());
            bail!(
                "failed to finalize committed transaction cleanup for `{}` (bundle frozen): {err}",
                tx.bundle_id
            );
        }
        return Ok(Some(format!(
            "finalized committed asset transaction cleanup for bundle `{}` (version {})",
            tx.bundle_id, tx.version
        )));
    }

    if let Err(err) = rollback_tx(root, &tx) {
        freeze_bundle(root, &tx.bundle_id, &err.to_string());
        bail!(
            "failed to roll back incomplete transaction for `{}` (bundle frozen): {err}",
            tx.bundle_id
        );
    }
    fs::remove_file(&tx_path).with_context(|| format!("remove {ASSETS_STATE_DIR}/{TX_FILE}"))?;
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
            fs::remove_file(&target).with_context(|| format!("rollback remove added `{rel}`"))?;
        }
    }
    // 2. Restore replaced and obsolete files from backup_dir
    let backup_root = root.join(ASSETS_STATE_DIR).join(&tx.backup_dir);
    let mut to_restore: BTreeSet<&str> = BTreeSet::new();
    for rel in &tx.replaced_files {
        to_restore.insert(rel.as_str());
    }
    for rel in &tx.obsolete_files {
        to_restore.insert(rel.as_str());
    }
    for rel in to_restore {
        let src = backup_root.join(rel);
        let dst = root.join(rel);
        if src.is_file() {
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent)?;
            }
            if dst.exists() {
                fs::remove_file(&dst)
                    .with_context(|| format!("rollback clear `{rel}` before restore"))?;
            }
            fs::rename(&src, &dst)
                .or_else(|_| fs::copy(&src, &dst).map(|_| ()))
                .with_context(|| format!("restore backup for `{rel}`"))?;
        }
    }
    // 3. Restore previous installed.json backup if present, or remove newly created installed.json
    //    if it did not exist before this transaction (closes first-install split-brain window).
    let inst_dst = root.join(ASSETS_STATE_DIR).join(INSTALLED_FILE);
    let prev_existed = tx
        .prev_installed_existed
        .unwrap_or(tx.prev_installed_backup.is_some());
    if !prev_existed {
        if inst_dst.is_file() {
            fs::remove_file(&inst_dst).context("rollback remove newly created installed.json")?;
        }
    } else if let Some(prev_backup_rel) = &tx.prev_installed_backup {
        let src = backup_root.join(prev_backup_rel);
        if src.is_file() {
            let bytes = fs::read(&src).context("read installed.json backup")?;
            if let Some(exp_sha) = &tx.prev_installed_sha256 {
                let got_sha = sha256_bytes(&bytes);
                if !got_sha.eq_ignore_ascii_case(exp_sha) {
                    bail!("installed.json backup sha256 mismatch during rollback");
                }
            }
            atomic_write(&inst_dst, &bytes).context("restore installed.json backup")?;
        }
    }
    // 4. Cleanup backup & staging dirs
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

/// Locate a local archive in `dir`: exact filename from `bundle.url` first (fail directly if
/// corrupted — never fall back to fuzzy substring matching), otherwise match strictly by
/// exact byte length + SHA-256 across `.zip` files.
fn find_local_archive_in_dir(dir: &Path, bundle: &BundleLock) -> Result<Option<PathBuf>> {
    if let Some(name) = bundle.url.rsplit('/').next().filter(|s| !s.is_empty()) {
        let exact = dir.join(name);
        if exact.is_file() {
            return Ok(Some(exact));
        }
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "zip"))
        .collect();
    entries.sort();
    for p in entries {
        if let Ok(meta) = fs::metadata(&p) {
            if meta.len() != bundle.bytes {
                continue;
            }
        }
        if let Ok((sha, bytes)) = sha256_file(&p) {
            if bytes == bundle.bytes && sha.eq_ignore_ascii_case(&bundle.sha256) {
                return Ok(Some(p));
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
// Bundle Status Evaluation & Conflict / Obsolete File Protection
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
    if let Some(reason) = check_frozen_bundle(root, &bundle.id) {
        return BundleStatus::Corrupted(reason);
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
) -> Result<Vec<String>> {
    let prev = installed.bundles.get(&bundle.id);
    // 1. Check book directories for unmanaged PDFs (always blocked, even with --repair)
    let mut allowed_book_prefixes: Vec<String> = Vec::new();
    for book in &bundle.books {
        let dir = book_dir_from_manifest_path(&book.manifest_path)?;
        allowed_book_prefixes.push(format!("{dir}/"));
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

    // 3. Obsolete files (`prev.files - staged.files`) protection:
    //    Never delete based solely on mutable installed.json! Build `trusted_old_files` from
    //    verified on-disk old `book.manifest.json` (and V1_MIGRATION_TABLE per-book manifest/pack
    //    hashes when upgrading from a v1 baseline), verify ownership, non-symlink, and exact
    //    local hash match against BOTH old manifest and installed.json. `--repair` NEVER bypasses
    //    obsolete removal protection.
    let mut verified_obsolete = Vec::new();
    if let Some(prev_bundle) = prev {
        let pending_obsolete: Vec<(&String, &String)> = prev_bundle
            .files
            .iter()
            .filter(|(rel, _)| !staged_files.contains_key(*rel))
            .collect();
        if !pending_obsolete.is_empty() {
            let baseline = v1_baseline_for_bundle(&bundle.id);
            if let Some(base) = baseline {
                if prev_bundle.version == base.version
                    && !prev_bundle.archive_sha256.eq_ignore_ascii_case(base.sha256)
                {
                    bail!(
                        "installed v1 bundle `{}` archive_sha256 does not match read-only v1 migration baseline; refusing obsolete file removal",
                        bundle.id
                    );
                }
            }

            // Build trusted_old_files from on-disk previous book.manifest.json(s).
            // Prioritize prev_bundle.book_dirs so adding a new book directory in a bundle
            // upgrade never fails expecting an old manifest in the brand-new directory.
            let mut trusted_old_files: BTreeMap<String, String> = BTreeMap::new();
            let mut checked_v1_book_ids: BTreeSet<String> = BTreeSet::new();
            let mut candidate_book_dirs: BTreeSet<String> = BTreeSet::new();
            for dir in &prev_bundle.book_dirs {
                let norm_dir = normalize_rel_path(dir)?;
                candidate_book_dirs.insert(norm_dir);
            }
            if candidate_book_dirs.is_empty() {
                for book in &bundle.books {
                    candidate_book_dirs.insert(book_dir_from_manifest_path(&book.manifest_path)?);
                }
            }

            for dir in &candidate_book_dirs {
                let old_manifest_rel = format!("{dir}/book.manifest.json");
                ensure_no_symlink_in_ancestors(root, &old_manifest_rel)?;
                let old_manifest_abs = root.join(&old_manifest_rel);
                if !old_manifest_abs.is_file() {
                    bail!(
                        "missing previous manifest `{old_manifest_rel}`; cannot verify obsolete file ownership for bundle `{}`",
                        bundle.id
                    );
                }
                let old_manifest_bytes = fs::read(&old_manifest_abs)
                    .with_context(|| format!("read previous `{old_manifest_rel}`"))?;
                let old_manifest_sha = sha256_bytes(&old_manifest_bytes);
                let old_manifest: BookManifest = serde_json::from_slice(&old_manifest_bytes)
                    .with_context(|| format!("parse previous `{old_manifest_rel}`"))?;

                // If this bundle is in V1_MIGRATION_TABLE and previous install is v1 (by version
                // or by on-disk manifest schema_version == 1), enforce read-only V1_MIGRATION_TABLE
                // per-book manifest_sha256 (and pack_sha256/pack_bytes for rules books).
                if let Some(base) = baseline {
                    if prev_bundle.version == base.version || old_manifest.schema_version == 1 {
                        let v1_ref = base
                            .books
                            .iter()
                            .find(|b| b.id == old_manifest.id)
                            .ok_or_else(|| {
                                anyhow!(
                                    "previous manifest `{old_manifest_rel}` book id `{}` not found in read-only v1 migration table for bundle `{}`",
                                    old_manifest.id,
                                    bundle.id
                                )
                            })?;
                        if !old_manifest_sha.eq_ignore_ascii_case(v1_ref.manifest_sha256) {
                            bail!(
                                "previous manifest `{old_manifest_rel}` sha256 does not match read-only v1 migration table; refusing obsolete file removal"
                            );
                        }
                        if let Some(exp_pack_sha) = v1_ref.pack_sha256 {
                            let pack_rel = bundle
                                .books
                                .iter()
                                .find(|b| b.id == v1_ref.id)
                                .and_then(|b| b.pack_path.as_deref())
                                .map(normalize_rel_path)
                                .transpose()?;
                            if let Some(pack_rel) = pack_rel {
                                ensure_no_symlink_in_ancestors(root, &pack_rel)?;
                                let pack_abs = root.join(&pack_rel);
                                if !pack_abs.is_file() {
                                    bail!("missing previous v1 pack `{pack_rel}` during migration check");
                                }
                                let (actual_pack_sha, actual_pack_bytes) = sha256_file(&pack_abs)?;
                                if !actual_pack_sha.eq_ignore_ascii_case(exp_pack_sha)
                                    || v1_ref
                                        .pack_bytes
                                        .is_some_and(|exp_b| actual_pack_bytes != exp_b)
                                {
                                    bail!(
                                        "previous v1 pack `{pack_rel}` does not match read-only v1 migration table; refusing obsolete file removal"
                                    );
                                }
                                trusted_old_files.insert(pack_rel, actual_pack_sha);
                            }
                        }
                        checked_v1_book_ids.insert(v1_ref.id.to_string());
                    }
                }

                trusted_old_files.insert(old_manifest_rel, old_manifest_sha);
                for (rel, entry) in &old_manifest.files {
                    let rel_norm = normalize_rel_path(rel)?;
                    trusted_old_files.insert(format!("{dir}/{rel_norm}"), entry.sha256.clone());
                }
            }

            // Ensure every v1 baseline book was verified when upgrading from v1 baseline
            if let Some(base) = baseline {
                if prev_bundle.version == base.version {
                    for v1_ref in base.books {
                        if !checked_v1_book_ids.contains(v1_ref.id) {
                            bail!(
                                "missing v1 baseline book `{}` on disk for bundle `{}`; refusing obsolete file removal",
                                v1_ref.id,
                                bundle.id
                            );
                        }
                    }
                }
            }

            for (rel, recorded_sha) in pending_obsolete {
                let norm = normalize_rel_path(rel)?;
                let owned_scope = allowed_book_prefixes.iter().any(|p| norm.starts_with(p))
                    || norm.starts_with("Rules/packs/full-");
                if !owned_scope || !is_allowed_bundle_path(&norm) {
                    bail!(
                        "refusing to remove obsolete file `{norm}` outside managed ownership for bundle `{}`",
                        bundle.id
                    );
                }
                let trusted_sha = trusted_old_files.get(&norm).ok_or_else(|| {
                    anyhow!(
                        "refusing to remove obsolete file `{norm}` not declared in verified previous book.manifest.json for bundle `{}`",
                        bundle.id
                    )
                })?;
                if !trusted_sha.eq_ignore_ascii_case(recorded_sha) {
                    bail!(
                        "refusing to remove obsolete file `{norm}`: installed.json sha256 disagrees with verified previous book.manifest.json"
                    );
                }
                ensure_no_symlink_in_ancestors(root, &norm)?;
                let abs = root.join(&norm);
                if !abs.exists() {
                    continue;
                }
                let meta = fs::symlink_metadata(&abs)?;
                if meta.file_type().is_symlink() || !meta.is_file() {
                    bail!("refusing to remove non-regular or symlink obsolete path `{norm}`");
                }
                let (cur_sha, _) = sha256_file(&abs)?;
                if !cur_sha.eq_ignore_ascii_case(trusted_sha) {
                    bail!(
                        "refusing to delete locally modified obsolete file `{norm}` during upgrade of `{}` (--repair does not bypass obsolete file protection); move or restore it first",
                        bundle.id
                    );
                }
                verified_obsolete.push(norm);
            }
        }
    }

    Ok(verified_obsolete)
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
                    "schema_version": LOCK_SCHEMA_VERSION,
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

/// Summarize combat coverage through the unified dual-read verified manifest interface.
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
        if let Ok(dir) = book_dir_from_manifest_path(&book.manifest_path) {
            if let Some(check) = verify_managed_book(root, &dir) {
                if check.ok {
                    if let Some(cc) = check.manifest.and_then(|m| m.combat_coverage) {
                        return format!("{} ({} encounters)", cc.status, cc.encounters.len());
                    }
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

    struct StagedBundle<'a> {
        bundle: &'a BundleLock,
        stage_dir_name: String,
        tree_dir: PathBuf,
        files: BTreeMap<String, String>,
        book_dirs: Vec<String>,
        obsolete_files: Vec<String>,
        skip: bool,
    }

    let mut staged_list: Vec<StagedBundle<'_>> = Vec::new();
    for bundle in selected {
        if !cli_supports_version(&bundle.min_cli_version) {
            bail!(
                "bundle `{}` requires talkdnd >= {} (current {}); upgrade talkdnd first",
                bundle.id,
                bundle.min_cli_version,
                env!("CARGO_PKG_VERSION")
            );
        }
        if let Some(reason) = check_frozen_bundle(root, &bundle.id) {
            if !repair {
                bail!("{reason}; pass `--repair` after inspecting backups");
            }
        }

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
                            obsolete_files: Vec::new(),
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
        let stage_res: Result<StagedBundleData> = (|| {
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
            let (files, book_dirs, _) = verify_bundle_tree(&tree_dir, bundle, true)?;
            let obsolete =
                check_install_conflicts(root, bundle, &files, &installed, allow_repair_managed)?;
            Ok((files, book_dirs, obsolete))
        })();

        match stage_res {
            Ok((files, book_dirs, obsolete_files)) => {
                staged_list.push(StagedBundle {
                    bundle,
                    stage_dir_name,
                    tree_dir,
                    files,
                    book_dirs,
                    obsolete_files,
                    skip: false,
                });
            }
            Err(err) => {
                let _ = fs::remove_dir_all(&stage_root);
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

    // Two-phase atomic commit per bundle with persisted tx.json and rollback
    let fail_after: Option<usize> = std::env::var("TALKDND_ASSET_TEST_FAIL_AFTER_MOVES")
        .ok()
        .and_then(|v| v.parse().ok());
    let fail_stage: Option<String> = std::env::var("TALKDND_ASSET_TEST_FAIL_STAGE")
        .ok()
        .filter(|s| !s.is_empty());

    let cleanup_remaining_staging = |remaining: &[StagedBundle<'_>]| {
        for s in remaining {
            if !s.stage_dir_name.is_empty() {
                let _ = fs::remove_dir_all(root.join(ASSETS_STATE_DIR).join(&s.stage_dir_name));
            }
        }
    };

    for idx in 0..staged_list.len() {
        if staged_list[idx].skip {
            continue;
        }
        let bundle = staged_list[idx].bundle;
        let stage_dir_name = staged_list[idx].stage_dir_name.clone();
        let tree_dir = staged_list[idx].tree_dir.clone();
        let staged_files = staged_list[idx].files.clone();
        let book_dirs = staged_list[idx].book_dirs.clone();
        let obsolete_files = staged_list[idx].obsolete_files.clone();

        let backup_dir_name = format!("backup-{}-{pid}", bundle.id);
        let backup_root = root.join(ASSETS_STATE_DIR).join(&backup_dir_name);
        if backup_root.exists() {
            let _ = fs::remove_dir_all(&backup_root);
        }
        fs::create_dir_all(&backup_root)?;

        let mut replaced_files = Vec::new();
        let mut added_files = Vec::new();
        for rel in staged_files.keys() {
            if root.join(rel).exists() {
                replaced_files.push(rel.clone());
            } else {
                added_files.push(rel.clone());
            }
        }

        // Backup replaced + obsolete files
        for rel in replaced_files.iter().chain(obsolete_files.iter()) {
            let src = root.join(rel);
            let dst = backup_root.join(rel);
            if src.is_file() {
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(&src, &dst).with_context(|| format!("backup `{rel}`"))?;
            }
        }

        // Backup existing installed.json + digest
        let inst_path = root.join(ASSETS_STATE_DIR).join(INSTALLED_FILE);
        let prev_installed_existed = inst_path.is_file();
        let (prev_installed_backup, prev_installed_sha256) = if prev_installed_existed {
            let bytes = fs::read(&inst_path).context("read installed.json for backup")?;
            let sha = sha256_bytes(&bytes);
            let bname = "_installed.json.bak".to_string();
            atomic_write(backup_root.join(&bname), &bytes)?;
            (Some(bname), Some(sha))
        } else {
            (None, None)
        };

        let mut tx = TxJournal {
            bundle_id: bundle.id.clone(),
            version: bundle.version.clone(),
            stage: "committing".to_string(),
            backup_dir: backup_dir_name.clone(),
            stage_dir: stage_dir_name.clone(),
            prev_installed_existed: Some(prev_installed_existed),
            prev_installed_backup,
            prev_installed_sha256,
            replaced_files: replaced_files.clone(),
            added_files: added_files.clone(),
            obsolete_files: obsolete_files.clone(),
            committed: false,
        };
        let tx_path = root.join(ASSETS_STATE_DIR).join(TX_FILE);
        atomic_write(&tx_path, serde_json::to_string_pretty(&tx)?.as_bytes())?;

        let commit_res: Result<()> = (|| {
            for (moved, rel) in staged_files.keys().enumerate() {
                if let Some(limit) = fail_after {
                    if moved >= limit {
                        bail!(
                            "injected failure after {moved} file moves for bundle `{}`",
                            bundle.id
                        );
                    }
                }
                let src = tree_dir.join(rel);
                let dst = root.join(rel);
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                if dst.exists() {
                    fs::remove_file(&dst)?;
                }
                fs::rename(&src, &dst).with_context(|| format!("commit `{rel}`"))?;
            }
            if fail_stage.as_deref() == Some("before_obsolete") {
                bail!(
                    "injected failure before obsolete cleanup for `{}`",
                    bundle.id
                );
            }
            for rel in &obsolete_files {
                let p = root.join(rel);
                if p.is_file() {
                    fs::remove_file(&p).with_context(|| format!("remove obsolete `{rel}`"))?;
                }
            }
            if fail_stage.as_deref() == Some("after_obsolete") {
                bail!(
                    "injected failure after obsolete cleanup for `{}`",
                    bundle.id
                );
            }
            // Post-commit verification before finalizing installed.json
            verify_bundle_tree(root, bundle, false)?;
            if fail_stage.as_deref() == Some("before_installed_save") {
                bail!(
                    "injected failure before saving installed.json for `{}`",
                    bundle.id
                );
            }
            Ok(())
        })();

        if let Err(err) = commit_res {
            if let Err(rb_err) = rollback_tx(root, &tx) {
                freeze_bundle(root, &bundle.id, &rb_err.to_string());
            } else {
                let _ = fs::remove_file(&tx_path);
            }
            cleanup_remaining_staging(&staged_list[idx + 1..]);
            return Err(err);
        }

        installed.schema_version = INSTALLED_SCHEMA_VERSION;
        installed.bundles.insert(
            bundle.id.clone(),
            InstalledBundle {
                id: bundle.id.clone(),
                version: bundle.version.clone(),
                archive_sha256: bundle.sha256.clone(),
                installed_at: chrono::Utc::now().to_rfc3339(),
                files: staged_files,
                book_dirs,
            },
        );
        save_installed(root, &installed)?;

        // Mark tx committed before cleanup so crash recovery knows commit succeeded.
        tx.stage = "committed".to_string();
        tx.committed = true;
        atomic_write(&tx_path, serde_json::to_string_pretty(&tx)?.as_bytes())?;

        if fail_stage.as_deref() == Some("after_installed_save") {
            cleanup_remaining_staging(&staged_list[idx + 1..]);
            bail!(
                "injected failure after saving installed.json for `{}` (committed tx left for recovery)",
                bundle.id
            );
        }

        let _ = fs::remove_file(&tx_path);
        let _ = fs::remove_file(frozen_marker_path(root, &bundle.id));
        let _ = fs::remove_dir_all(&backup_root);
        let _ = fs::remove_dir_all(root.join(ASSETS_STATE_DIR).join(&stage_dir_name));

        println!(
            "已安装 bundle `{}` (v{}, {} 本书)。",
            bundle.id,
            bundle.version,
            bundle.books.len()
        );
    }

    Ok(())
}

pub fn cmd_verify(
    root: &Path,
    target: Option<&str>,
    json_out: bool,
    visual_report: bool,
) -> Result<()> {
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
        let mut book_reports: Vec<VisualBookReport> = Vec::new();
        let status = if !cli_supports_version(&b.min_cli_version) {
            BundleStatus::Incompatible {
                min_cli_version: b.min_cli_version.clone(),
            }
        } else if let Some(reason) = check_frozen_bundle(root, &b.id) {
            BundleStatus::Corrupted(reason)
        } else if let Some(inst) = installed.bundles.get(&b.id) {
            if inst.version != b.version {
                BundleStatus::UpdateAvailable {
                    installed_version: inst.version.clone(),
                }
            } else {
                match verify_bundle_tree(root, b, false) {
                    Ok((_, _, reps)) => {
                        book_reports = reps;
                        BundleStatus::Installed
                    }
                    Err(err) => BundleStatus::Corrupted(err.to_string()),
                }
            }
        } else if let Some(conflict) = detect_conflicts_for_uninstalled(root, b, &installed) {
            BundleStatus::Conflict(conflict)
        } else {
            BundleStatus::NotInstalled
        };

        let ok = match &status {
            BundleStatus::Installed => true,
            BundleStatus::NotInstalled if target.is_none() => true,
            _ => false,
        };
        if !ok && (is_installed || target.is_some() || matches!(status, BundleStatus::Conflict(_)))
        {
            failed = true;
        }
        let mut row = serde_json::json!({
            "id": b.id,
            "version": b.version,
            "installed": is_installed,
            "status": status.code(),
            "detail": status.label(),
            "ok": ok,
        });
        if visual_report {
            row["visual_books"] = serde_json::to_value(&book_reports)?;
        }
        results.push(row);
    }

    if json_out {
        let mut out = serde_json::json!({
            "ok": !failed,
            "incomplete_tx": has_tx,
            "bundles": results,
        });
        if visual_report {
            out["visual_report"] = serde_json::Value::Bool(true);
        }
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
            if visual_report {
                if let Some(arr) = r["visual_books"].as_array() {
                    for vb in arr {
                        println!(
                            "    book={} schema=v{} assets={} images={} webp_checked={} player_exports={}",
                            vb["book_id"].as_str().unwrap_or(""),
                            vb["schema_version"].as_u64().unwrap_or(0),
                            vb["total_assets"].as_u64().unwrap_or(0),
                            vb["total_images"].as_u64().unwrap_or(0),
                            vb["webp_checked"].as_u64().unwrap_or(0),
                            vb["player_exports_verified"].as_u64().unwrap_or(0),
                        );
                    }
                }
            }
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
            schema_version: 1,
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
            assets: Vec::new(),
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
            schema_version: LOCK_SCHEMA_VERSION,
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
                    manifest_schema: None,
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

        cmd_install(&root, "adventure-demo-quest", Some(&arch_dir), None, false).unwrap();
        cmd_verify(&root, Some("adventure-demo-quest"), false, false).unwrap();

        let managed = root.join("Adventures/demo-quest/index/demo-quest.pages.md");
        fs::write(&managed, b"corrupted bytes").unwrap();
        assert!(cmd_verify(&root, Some("adventure-demo-quest"), false, false).is_err());

        cmd_install(&root, "adventure-demo-quest", Some(&arch_dir), None, false).unwrap();
        cmd_verify(&root, Some("adventure-demo-quest"), false, false).unwrap();

        fs::write(&managed, b"corrupted again").unwrap();
        cmd_install(&root, "adventure-demo-quest", Some(&arch_dir), None, true).unwrap();
        cmd_verify(&root, Some("adventure-demo-quest"), false, false).unwrap();

        let pdf = root.join("Adventures/demo-quest/user.pdf");
        fs::write(&pdf, b"%PDF-1.4").unwrap();
        assert!(cmd_install(&root, "adventure-demo-quest", Some(&arch_dir), None, true).is_err());
        fs::remove_file(&pdf).unwrap();

        cmd_uninstall(&root, "adventure-demo-quest", true).unwrap();
        fs::create_dir_all(managed.parent().unwrap()).unwrap();
        fs::write(&managed, b"user handmade file").unwrap();
        assert!(cmd_install(&root, "adventure-demo-quest", Some(&arch_dir), None, true).is_err());
        assert_eq!(fs::read(&managed).unwrap(), b"user handmade file");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn verify_managed_book_fails_closed_on_corrupt_installed_or_pending_tx() {
        let root = temp_root("fail-closed-state");
        let arch_dir = root.join("local_archives");
        let _lock = build_synthetic_bundle(&root, &arch_dir);

        cmd_install(&root, "adventure-demo-quest", Some(&arch_dir), None, false).unwrap();
        let ok_chk = verify_managed_book(&root, "Adventures/demo-quest").unwrap();
        assert!(ok_chk.ok);

        // Corrupt installed.json -> must fail closed, never return None or ok=true
        let inst_path = root.join(ASSETS_STATE_DIR).join(INSTALLED_FILE);
        let orig_inst = fs::read(&inst_path).unwrap();
        fs::write(&inst_path, b"{not valid json").unwrap();
        let bad_chk = verify_managed_book(&root, "Adventures/demo-quest").unwrap();
        assert!(!bad_chk.ok);
        assert!(bad_chk.error.unwrap().contains("corrupted"));
        fs::write(&inst_path, orig_inst).unwrap();

        // Pending tx.json -> must fail closed
        let tx_path = root.join(ASSETS_STATE_DIR).join(TX_FILE);
        fs::write(&tx_path, b"{}").unwrap();
        let tx_chk = verify_managed_book(&root, "Adventures/demo-quest").unwrap();
        assert!(!tx_chk.ok);
        assert!(tx_chk.error.unwrap().contains("transaction"));
        fs::remove_file(&tx_path).unwrap();

        let _ = fs::remove_dir_all(&root);
    }
}
