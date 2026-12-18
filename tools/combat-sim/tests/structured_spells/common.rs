//! Shared cached `ContentRegistry` loaders for the consolidated
//! `structured_spells` integration test suite.

use std::sync::OnceLock;

use combat_sim::content::{ContentRegistry, ContentSources};

pub const RULES_2014: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2014.yaml"
);
pub const RULES_2024: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/rulesets/real-2024.yaml"
);

static REGISTRY_2014: OnceLock<ContentRegistry> = OnceLock::new();
static REGISTRY_2024: OnceLock<ContentRegistry> = OnceLock::new();

pub fn load_manifest(manifest: &str) -> ContentRegistry {
    if manifest == RULES_2014 {
        REGISTRY_2014
            .get_or_init(|| {
                ContentSources {
                    campaign: Some(manifest.into()),
                    ..ContentSources::default()
                }
                .load()
                .expect("2014 ruleset loads")
            })
            .clone()
    } else if manifest == RULES_2024 {
        REGISTRY_2024
            .get_or_init(|| {
                ContentSources {
                    campaign: Some(manifest.into()),
                    ..ContentSources::default()
                }
                .load()
                .expect("2024 ruleset loads")
            })
            .clone()
    } else {
        ContentSources {
            campaign: Some(manifest.into()),
            ..ContentSources::default()
        }
        .load()
        .expect("manifest loads")
    }
}
