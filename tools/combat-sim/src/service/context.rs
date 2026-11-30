//! Request context shared by every service entry point.
//!
//! A [`Context`] names the content sources, the persisted encounter state and
//! the optional save folder. Building it performs no I/O; callers may build one
//! and reuse it for several requests.
//!
//! # Boundaries
//!
//! The service layer never prints, never calls `std::process::exit` and never
//! acquires the SAVE lock or the transition gate. The CLI adapter performs that
//! preflight first (see `crate::cli::locks`) and then calls these entry points,
//! so the existing exit codes, refusal messages and SAVE-lock boundary stay in
//! one place. In-process callers that *write* (`attack`, `cast`, `reaction`,
//! `roll` with a persisted state) must provide the same preflight; read-only
//! calls (`status`, `roll` without a state) need none.

use std::path::{Path, PathBuf};

use crate::content::{self, ContentSources};
use crate::state::resolve_state_path;

use super::errors::DomainError;

/// Everything a service request needs to locate its data.
#[derive(Debug, Clone, Default)]
pub struct Context {
    /// Content sources (campaign manifest, libraries, adventures).
    pub sources: ContentSources,
    /// `--state` as given on the command line, before resolution.
    pub state: Option<PathBuf>,
    /// Resolved save folder (`--save`, or the campaign's `combat/` parent).
    pub save: Option<PathBuf>,
    /// Seed for deterministic rolls (`--seed`).
    pub seed: Option<u64>,
    /// Player-facing projection (`--player`).
    pub player: bool,
}

impl Context {
    /// A context with default content sources and no state or save.
    pub fn new(sources: ContentSources) -> Self {
        Self {
            sources,
            ..Self::default()
        }
    }

    /// The resolved encounter state path (`--state` + manifest `state_dir`).
    pub fn state_path(&self) -> PathBuf {
        state_path(&self.sources, self.state.as_deref())
    }

    /// The resolved state path, or a typed error when the file is missing.
    pub fn require_state_path(&self) -> Result<PathBuf, DomainError> {
        let path = self.state_path();
        if !path.is_file() {
            return Err(DomainError::StateUnavailable {
                path: path.display().to_string(),
                detail: "encounter state does not exist".to_string(),
            });
        }
        Ok(path)
    }

    /// Load the content registry, mapping failures to `MissingContent`.
    pub fn load_content(&self) -> Result<content::ContentRegistry, DomainError> {
        self.sources
            .load()
            .map_err(|error| DomainError::MissingContent {
                detail: format!("failed to load content: {error:#}"),
            })
    }

    /// Load the player mask that `--player` status uses.
    pub fn player_mask(&self) -> crate::player::PlayerMask {
        crate::player::PlayerMask::load(self.save.as_deref())
    }
}

/// Resolve `--state` against the campaign's manifest `state_dir`.
pub fn state_path(sources: &ContentSources, requested: Option<&Path>) -> PathBuf {
    let state_dir = requested
        .filter(|path| {
            let text = path.to_string_lossy();
            !text.contains('/') && !text.contains('\\')
        })
        .and_then(|_| manifest_state_dir(sources));
    resolve_state_path(requested, state_dir.as_deref())
}

/// Directory named by the campaign manifest's `state_dir`, if any.
pub fn manifest_state_dir(sources: &ContentSources) -> Option<PathBuf> {
    let path = sources.campaign_path()?;
    let text = std::fs::read_to_string(&path).ok()?;
    let value: serde_json::Value = if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
    {
        serde_json::from_str(&text).ok()?
    } else {
        let value: serde_norway::Value = serde_norway::from_str(&text).ok()?;
        serde_json::to_value(value).ok()?
    };
    let manifest: crate::content::schema::CampaignManifest = serde_json::from_value(value).ok()?;
    let base = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    manifest.state_dir.map(|dir| {
        if dir.is_absolute() {
            dir
        } else {
            base.join(dir)
        }
    })
}

/// The campaign manifest, when it parses.
pub fn read_manifest(sources: &ContentSources) -> Option<crate::content::schema::CampaignManifest> {
    let path = sources.campaign_path()?;
    let text = std::fs::read_to_string(&path).ok()?;
    let value: serde_json::Value = if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
    {
        serde_json::from_str(&text).ok()?
    } else {
        let value: serde_norway::Value = serde_norway::from_str(&text).ok()?;
        serde_json::to_value(value).ok()?
    };
    serde_json::from_value(value).ok()
}

/// `party-state.yaml` beside the encounters, if the manifest names a state dir.
pub fn party_state_path(sources: &ContentSources) -> Option<PathBuf> {
    manifest_state_dir(sources).map(|dir| dir.join(crate::party::FILE_NAME))
}

/// Whether two paths name the same directory (canonicalized when possible).
pub fn same_dir(a: &Path, b: &Path) -> bool {
    let a = if a.as_os_str().is_empty() {
        Path::new(".")
    } else {
        a
    };
    let b = if b.as_os_str().is_empty() {
        Path::new(".")
    } else {
        b
    };
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}
