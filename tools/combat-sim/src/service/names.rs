//! Combatant name resolution shared by every state command.

use anyhow::{anyhow, Result};

use crate::state::{EncounterState, LookupError};

pub fn resolve_name(state: &EncounterState, query: &str) -> Result<usize> {
    state.find_index(query).map_err(|error| match error {
        LookupError::NotFound { .. } => anyhow!(
            "no combatant matches `{query}`; known combatants: {}",
            known_combatants(state)
        ),
        LookupError::Ambiguous { candidates, .. } => anyhow!(
            "combatant name `{query}` is ambiguous; matches: {}",
            candidates.join(", ")
        ),
    })
}

pub fn canonical_index(state: &EncounterState, query: &str) -> Result<usize> {
    resolve_name(state, query)
}

pub fn canonical_name(state: &EncounterState, query: &str) -> Result<String> {
    let index = resolve_name(state, query)?;
    Ok(state.combatants[index].name.clone())
}

pub fn known_combatants(state: &EncounterState) -> String {
    if state.combatants.is_empty() {
        "(none)".to_string()
    } else {
        state
            .combatants
            .iter()
            .map(|combatant| combatant.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    }
}
