//! Request context shared by every service entry point.
//!
//! A [`Context`] names the content sources, the persisted encounter state and
//! the optional save folder. Building it performs no I/O; callers may build one
//! and reuse it for several requests.
//!
//! # Boundaries
//!
//! The service layer never prints to stdout/stderr and never calls
//! `std::process::exit`. The public write entry points (`attack`, `cast`,
//! `reaction`, and `roll` when it persists) acquire the transition gate, SAVE
//! lock, campaign-clock lock and encounter lock themselves through
//! `service::guards`, before the first target write; read-only calls
//! (`status`, `roll` without a state) take none. The CLI routes those commands
//! here before its own preflight, so the lock order, refusal messages and exit
//! codes stay in one place without taking a lock twice. Multi-file transaction
//! authority is not decided here (see #372).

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
            let mut detail = "encounter state does not exist".to_string();
            if let Some(hint) = self.missing_state_hint() {
                detail.push_str("; ");
                detail.push_str(&hint);
            }
            return Err(DomainError::StateUnavailable {
                path: path.display().to_string(),
                detail,
            });
        }
        Ok(path)
    }

    /// Extra guidance for a bare `--state` name that resolved to a missing
    /// file while no campaign manifest is configured. `None` in every other
    /// case (an existing file, a path with separators, or a configured
    /// campaign whose state file is genuinely missing).
    pub fn missing_state_hint(&self) -> Option<String> {
        if self.sources.campaign_path().is_some() {
            return None;
        }
        let requested = self.state.as_deref()?;
        let text = requested.to_string_lossy();
        if text.is_empty() || text.contains('/') || text.contains('\\') {
            return None;
        }
        if self.state_path().is_file() {
            return None;
        }
        Some(
            "no campaign manifest is configured; pass --campaign <file> or set \
             COMBAT_SIM_CAMPAIGN=<save>/combat/campaign.yaml (see docs/combat.md)"
                .to_string(),
        )
    }

    /// Load the content registry, mapping failures to `MissingContent`.
    pub fn load_content(&self) -> Result<content::ContentRegistry, DomainError> {
        self.sources
            .load()
            .map_err(|error| DomainError::MissingContent {
                detail: format!("failed to load content: {error:#}"),
            })
    }

    /// The save folder this invocation belongs to: `--save` / `TALKDND_SAVE`,
    /// the campaign's `combat/` parent, or the encounter's local campaign
    /// clock. Same resolution the CLI used before the service split.
    pub fn resolved_save(&self) -> Option<PathBuf> {
        crate::player::save_dir(
            self.save.as_deref(),
            self.sources.campaign_path().as_deref(),
        )
        .or_else(|| self.local_clock())
    }

    /// The save whose campaign clock owns this encounter, derived from the
    /// state path (`<save>/combat/<state>.state.json`).
    pub fn local_clock(&self) -> Option<PathBuf> {
        let path = self.state_path();
        path.parent()
            .filter(|parent| parent.file_name().is_some_and(|name| name == "combat"))
            .and_then(Path::parent)
            .filter(|root| root.join(crate::campaign_time::FILE).is_file())
            .map(Path::to_path_buf)
    }

    /// Every path this invocation could write, in the same order the CLI's
    /// transition-gate / SAVE scan used (`cli::locks::write_targets`).
    pub(crate) fn write_targets(&self) -> Vec<PathBuf> {
        let save = self.resolved_save();
        let mut targets: Vec<PathBuf> = Vec::new();
        if let Some(dir) = &save {
            targets.push(dir.clone());
        }
        if let Some(campaign) = self.sources.campaign_path() {
            targets.push(campaign);
        }
        let resolved = self.state_path();
        // A state file may point at a party state outside the save.
        if let Some(party_state) = super::guards::loaded_party_state(&resolved) {
            targets.push(party_state);
        }
        targets.push(super::state::encounter_lock_path(&resolved));
        targets.push(resolved);
        // The campaign's `state_dir` party state may belong to another save.
        if let Some(dir) = manifest_state_dir(&self.sources) {
            targets.push(dir.join(crate::party::FILE_NAME));
        }
        // `roll` and every state command append `<save>/rolls.log`.
        if let Some(dir) = &save {
            targets.push(dir.join("rolls.log"));
        }
        targets
    }

    /// Load the player mask that `--player` status uses.
    pub fn player_mask(&self) -> crate::player::PlayerMask {
        crate::player::PlayerMask::load(self.resolved_save().as_deref())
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
