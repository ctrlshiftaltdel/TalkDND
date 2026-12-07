use super::*;

// Pure turn-gate / RNG helpers live in the service layer.
pub(super) use crate::service::turn::{
    check_action_turn, check_own_turn, check_turn, force_or_deny, make_rng, warn_out_of_turn,
};

/// Party ids from `--party`, else the manifest's `party:` list, else an error.
pub(super) fn resolve_party(
    sources: &ContentSources,
    party: Option<String>,
) -> Result<Vec<String>> {
    let explicit: Vec<String> = party
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToString::to_string)
        .collect();
    if !explicit.is_empty() {
        return Ok(explicit);
    }
    if let Some(manifest) = read_manifest(sources) {
        if !manifest.party.is_empty() {
            return Ok(manifest.party);
        }
    }
    bail!(
        "no party: pass --party a,b,c or add `party: [a, b, c]` to the campaign manifest (an empty party would make every fight a 100% enemy win)"
    )
}
