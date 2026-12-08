//! Integration tests for PR-C4: Encounter Budget & Difficulty Assessment
//! (`combat-sim budget`, `rules.encounter_budget`, DEC-C5 / DEC-C6).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use combat_sim::budget::{
    evaluate_budget, format_budget_report, parse_cr_specs, parse_monster_specs, parse_party_levels,
    BudgetReport, BudgetRequest, CrSpec, MonsterSpec, PartySizeShift, XpSource,
};
use combat_sim::content::schema::{
    Creature, EncounterBudgetMode, EncounterBudgetRules, EncounterBudgetTier,
    EncounterMultiplierBracket, EncounterMultiplierRules,
};
use combat_sim::content::{self, ContentRegistry, ContentSources};

fn combat_lib_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../LetsPlay/Rules/combat")
}

fn letsplay_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../LetsPlay")
}

fn load_edition(edition: &str) -> ContentRegistry {
    let sources = ContentSources {
        libraries: vec![combat_lib_root()],
        ..ContentSources::default()
    };
    sources
        .load_with_ruleset(Some(edition))
        .unwrap_or_else(|err| panic!("load {edition} ruleset: {err:#}"))
}

fn run_cli(args: &[&str], cwd: Option<&Path>) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_combat-sim"));
    cmd.env_remove("COMBAT_SIM_CAMPAIGN");
    cmd.env_remove("TALKDND_ROOT");
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.args(args)
        .output()
        .expect("failed to execute combat-sim")
}

#[test]
fn rules_2014_all_thresholds_multiplier_brackets_and_party_size_shifts() {
    let reg = load_edition("2014");
    let rules = reg
        .rules
        .encounter_budget
        .as_ref()
        .expect("2014 rules.yaml must define encounter_budget");
    assert_eq!(rules.mode, EncounterBudgetMode::Thresholds);
    assert_eq!(rules.edition.as_deref(), Some("2014"));
    assert_eq!(rules.per_character_xp.len(), 20);
    assert_eq!(rules.cr_xp.len(), 34);

    // Spot-check level 1, 5, 17, 20 per-PC thresholds (2014 DMG p.82).
    assert_eq!(rules.per_character_xp[&1]["easy"], 25);
    assert_eq!(rules.per_character_xp[&1]["deadly"], 100);
    assert_eq!(rules.per_character_xp[&5]["medium"], 500);
    assert_eq!(rules.per_character_xp[&17]["hard"], 5900);
    assert_eq!(rules.per_character_xp[&20]["deadly"], 12700);

    // Normal party (4 PCs): verify all 6 monster-count brackets.
    for (count, expected_mult) in [
        (1u32, 1.0),
        (2, 1.5),
        (3, 2.0),
        (6, 2.0),
        (7, 2.5),
        (10, 2.5),
        (11, 3.0),
        (14, 3.0),
        (15, 4.0),
        (20, 4.0),
    ] {
        let report = evaluate_budget(
            &reg,
            &BudgetRequest {
                party_levels: vec![5, 5, 5, 5],
                monsters: vec![],
                crs: vec![CrSpec {
                    cr: "1".into(),
                    count,
                }],
            },
        )
        .expect("evaluate 2014 normal party");
        let mult = report.multiplier.as_ref().expect("2014 uses multiplier");
        assert_eq!(mult.base, expected_mult, "base mult for count {count}");
        assert_eq!(
            mult.effective, expected_mult,
            "effective mult for count {count}"
        );
        assert_eq!(mult.party_size_shift, PartySizeShift::None);
        assert!(!mult.capped);
        assert_eq!(report.raw_xp, u64::from(count) * 200);
        assert_eq!(
            report.adjusted_xp,
            ((report.raw_xp as f64) * expected_mult).round() as u64
        );
    }

    // Small party (< 3 PCs): shifts up one step, capped at 4.0.
    for (count, expected_base, expected_eff, expected_capped) in [
        (1u32, 1.0, 1.5, false),
        (2, 1.5, 2.0, false),
        (3, 2.0, 2.5, false),
        (7, 2.5, 3.0, false),
        (11, 3.0, 4.0, false),
        (15, 4.0, 4.0, true),
    ] {
        let report = evaluate_budget(
            &reg,
            &BudgetRequest {
                party_levels: vec![5, 5],
                monsters: vec![],
                crs: vec![CrSpec {
                    cr: "1".into(),
                    count,
                }],
            },
        )
        .expect("evaluate 2014 small party");
        let mult = report.multiplier.as_ref().expect("2014 multiplier");
        assert_eq!(mult.base, expected_base, "small party base count {count}");
        assert_eq!(
            mult.effective, expected_eff,
            "small party eff count {count}"
        );
        assert_eq!(mult.party_size_shift, PartySizeShift::SmallPartyUp);
        assert_eq!(mult.capped, expected_capped);
    }

    // Large party (>= 6 PCs): shifts down one step, floored at 0.5 for 1 monster.
    for (count, expected_base, expected_eff) in [
        (1u32, 1.0, 0.5),
        (2, 1.5, 1.0),
        (3, 2.0, 1.5),
        (7, 2.5, 2.0),
        (11, 3.0, 2.5),
        (15, 4.0, 3.0),
    ] {
        let report = evaluate_budget(
            &reg,
            &BudgetRequest {
                party_levels: vec![5, 5, 5, 5, 5, 5],
                monsters: vec![],
                crs: vec![CrSpec {
                    cr: "1".into(),
                    count,
                }],
            },
        )
        .expect("evaluate 2014 large party");
        let mult = report.multiplier.as_ref().expect("2014 multiplier");
        assert_eq!(mult.base, expected_base, "large party base count {count}");
        assert_eq!(
            mult.effective, expected_eff,
            "large party eff count {count}"
        );
        assert_eq!(mult.party_size_shift, PartySizeShift::LargePartyDown);
        assert!(!mult.capped);
    }

    // All 5 difficulty ratings for a 4x L1 party (Easy=100, Med=200, Hard=300, Deadly=400).
    for (cr, count, expected_diff) in [
        ("1/4", 1, "Trivial"), // 50 * 1.0 = 50 < 100
        ("1/2", 1, "Easy"),    // 100 * 1.0 = 100 >= 100
        ("1", 1, "Medium"),    // 200 * 1.0 = 200 >= 200
        ("1/2", 2, "Hard"),    // 200 * 1.5 = 300 >= 300
        ("2", 1, "Deadly"),    // 450 * 1.0 = 450 >= 400
    ] {
        let report = evaluate_budget(
            &reg,
            &BudgetRequest {
                party_levels: vec![1, 1, 1, 1],
                monsters: vec![],
                crs: vec![CrSpec {
                    cr: cr.into(),
                    count,
                }],
            },
        )
        .expect("evaluate 2014 difficulty");
        assert_eq!(
            report.difficulty, expected_diff,
            "CR {cr} x{count} (adjusted={})",
            report.adjusted_xp
        );
    }

    // Mixed-level party sum check: L1 (25/50/75/100) + L5 (250/500/750/1100) + L10 (600/1200/1900/2800).
    let mixed = evaluate_budget(
        &reg,
        &BudgetRequest {
            party_levels: vec![1, 5, 10],
            monsters: vec![],
            crs: vec![CrSpec {
                cr: "5".into(),
                count: 1,
            }],
        },
    )
    .expect("mixed party");
    let tier_map: BTreeMap<&str, u64> = mixed.tiers.iter().map(|t| (t.id.as_str(), t.xp)).collect();
    assert_eq!(tier_map["easy"], 875);
    assert_eq!(tier_map["medium"], 1750);
    assert_eq!(tier_map["hard"], 2725);
    assert_eq!(tier_map["deadly"], 4000);
    assert_eq!(mixed.difficulty, "Medium"); // 1800 >= 1750, < 2725
}

#[test]
fn rules_2024_direct_budgets_no_multiplier_and_headroom() {
    let reg = load_edition("2024");
    let rules = reg
        .rules
        .encounter_budget
        .as_ref()
        .expect("2024 rules.yaml must define encounter_budget");
    assert_eq!(rules.mode, EncounterBudgetMode::Budgets);
    assert_eq!(rules.edition.as_deref(), Some("2024"));
    assert!(rules.multipliers.is_none(), "2024 must have no multipliers");
    assert_eq!(rules.per_character_xp.len(), 20);
    assert_eq!(rules.cr_xp.len(), 34);

    // 4x L5 party: Low=2000, Moderate=3000, High=4400.
    // Even with 15 monsters or party of 2/6, multiplier stays None and adjusted_xp == raw_xp.
    for (party, count, expected_raw) in [
        (vec![5, 5], 15u32, 1500u64),
        (vec![5, 5, 5, 5], 15, 1500),
        (vec![5, 5, 5, 5, 5, 5], 15, 1500),
    ] {
        let report = evaluate_budget(
            &reg,
            &BudgetRequest {
                party_levels: party,
                monsters: vec![],
                crs: vec![CrSpec {
                    cr: "1/2".into(),
                    count,
                }],
            },
        )
        .expect("2024 direct sum");
        assert!(report.multiplier.is_none());
        assert_eq!(report.raw_xp, expected_raw);
        assert_eq!(report.adjusted_xp, expected_raw);
    }

    // All 5 difficulty ratings & remaining budget headroom for 4x L5 (2000 / 3000 / 4400).
    for (crs, expected_xp, expected_diff, expected_remaining) in [
        // 1800 < 2000 -> Below Low, +200 headroom to Low
        (
            vec![CrSpec {
                cr: "5".into(),
                count: 1,
            }],
            1800u64,
            "Below Low",
            200i64,
        ),
        // 2000 == 2000 -> Low, 0 remaining in Low
        (
            vec![CrSpec {
                cr: "1".into(),
                count: 10,
            }],
            2000,
            "Low",
            0,
        ),
        // 2300 in (2000, 3000] -> Moderate, +700 remaining in Moderate
        (
            vec![CrSpec {
                cr: "6".into(),
                count: 1,
            }],
            2300,
            "Moderate",
            700,
        ),
        // 3200 in (3000, 4400] -> High, +1200 remaining in High
        (
            vec![
                CrSpec {
                    cr: "3".into(),
                    count: 2,
                },
                CrSpec {
                    cr: "5".into(),
                    count: 1,
                },
            ],
            3200,
            "High",
            1200,
        ),
        // 5900 > 4400 -> Above High, -1500 (exceeds High by 1500)
        (
            vec![
                CrSpec {
                    cr: "5".into(),
                    count: 2,
                },
                CrSpec {
                    cr: "6".into(),
                    count: 1,
                },
            ],
            5900,
            "Above High",
            -1500,
        ),
    ] {
        let report = evaluate_budget(
            &reg,
            &BudgetRequest {
                party_levels: vec![5, 5, 5, 5],
                monsters: vec![],
                crs,
            },
        )
        .expect("2024 rating check");
        assert_eq!(report.raw_xp, expected_xp);
        assert_eq!(report.difficulty, expected_diff);
        assert_eq!(report.remaining_budget, Some(expected_remaining));
    }

    // Verify rendered text includes headroom details.
    let over = evaluate_budget(
        &reg,
        &BudgetRequest {
            party_levels: vec![5, 5, 5, 5],
            monsters: vec![
                MonsterSpec {
                    id: "troll".into(),
                    count: 2,
                },
                MonsterSpec {
                    id: "mage".into(),
                    count: 1,
                },
            ],
            crs: vec![],
        },
    )
    .expect("2024 troll+mage");
    let text = format_budget_report(&over);
    assert!(text.contains("no monster-count multiplier"), "{text}");
    assert!(text.contains("Difficulty: Above High"), "{text}");
    assert!(text.contains("exceeds High budget by 1500 XP"), "{text}");
}

#[test]
fn handcrafted_srd_pack_and_cr_fallback_resolution() {
    for edition in ["2014", "2024"] {
        let reg = load_edition(edition);

        // Handcrafted high-CR bosses + SRD pack creatures resolve cleanly.
        let report = evaluate_budget(
            &reg,
            &BudgetRequest {
                party_levels: vec![17, 17, 17, 17],
                monsters: vec![
                    MonsterSpec {
                        id: "adult-red-dragon".into(),
                        count: 1,
                    },
                    MonsterSpec {
                        id: "skeleton".into(),
                        count: 2,
                    },
                ],
                crs: vec![CrSpec {
                    cr: "1/4".into(),
                    count: 1,
                }],
            },
        )
        .unwrap_or_else(|err| panic!("{edition} resolution failed: {err:#}"));

        assert_eq!(report.monsters.len(), 3);
        assert_eq!(report.monsters[0].unit_xp, 18000);
        assert_eq!(report.monsters[0].xp_source, XpSource::CreatureXp);
        assert_eq!(report.monsters[1].unit_xp, 50);
        assert_eq!(report.monsters[2].unit_xp, 50);
        assert_eq!(report.monsters[2].xp_source, XpSource::ExplicitCrTable);
        assert_eq!(report.total_monsters, 4);
        assert_eq!(report.raw_xp, 18150);
    }

    // Creature with only `cr` (and `xp: None`) falls back to rules.encounter_budget.cr_xp (DEC-C6).
    let mut reg = load_edition("2024");
    let cr_only: Creature = serde_json::from_value(serde_json::json!({
        "id": "cr-only-beast",
        "name": "CR-Only Beast",
        "cr": "5"
    }))
    .expect("parse cr-only creature");
    reg.creatures.insert(
        "cr-only-beast".into(),
        cr_only,
        content::ContentSource::new("synthetic.yaml", None),
    );
    let report = evaluate_budget(
        &reg,
        &BudgetRequest {
            party_levels: vec![5, 5, 5, 5],
            monsters: vec![MonsterSpec {
                id: "cr-only-beast".into(),
                count: 2,
            }],
            crs: vec![],
        },
    )
    .expect("cr-only fallback should succeed");
    assert_eq!(report.monsters[0].unit_xp, 1800);
    assert_eq!(report.monsters[0].xp_source, XpSource::CreatureCrTable);
    assert_eq!(report.raw_xp, 3600);

    // Creature with neither `xp` nor `cr` errors clearly.
    let no_meta: Creature = serde_json::from_value(serde_json::json!({
        "id": "no-cr-or-xp",
        "name": "Mystery"
    }))
    .expect("parse creature without cr or xp");
    reg.creatures.insert(
        "no-cr-or-xp".into(),
        no_meta,
        content::ContentSource::new("synthetic.yaml", None),
    );
    let err = evaluate_budget(
        &reg,
        &BudgetRequest {
            party_levels: vec![5, 5, 5, 5],
            monsters: vec![MonsterSpec {
                id: "no-cr-or-xp".into(),
                count: 1,
            }],
            crs: vec![],
        },
    )
    .expect_err("creature without cr or xp must error");
    assert!(
        err.to_string().contains("neither `xp` nor `cr`"),
        "unexpected error: {err:#}"
    );
}

#[test]
fn missing_encounter_budget_errors_without_fallback_and_check_validates_bad_tables() {
    // DEC-C5: missing encounter_budget must error rather than falling back to another edition.
    let mut reg = load_edition("2024");
    reg.rules.encounter_budget = None;
    let err = evaluate_budget(
        &reg,
        &BudgetRequest {
            party_levels: vec![5, 5, 5, 5],
            monsters: vec![],
            crs: vec![CrSpec {
                cr: "5".into(),
                count: 1,
            }],
        },
    )
    .expect_err("missing encounter_budget must fail");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("encounter budget rules are not configured") && msg.contains("no fallback"),
        "unexpected error: {msg}"
    );

    // content::check validates invalid encounter_budget tables cleanly.
    let mut bad = load_edition("2014");
    bad.rules.encounter_budget = Some(EncounterBudgetRules {
        edition: Some("custom".into()),
        mode: EncounterBudgetMode::Budgets,
        tiers: vec![
            EncounterBudgetTier {
                id: "low".into(),
                label: "Low".into(),
            },
            EncounterBudgetTier {
                id: "high".into(),
                label: "High".into(),
            },
        ],
        below_first_label: "".into(),
        above_last_label: None,
        per_character_xp: BTreeMap::from([(
            1,
            BTreeMap::from([("low".into(), 200), ("high".into(), 100)]),
        )]),
        multipliers: Some(EncounterMultiplierRules {
            steps: vec![1.0, 0.5],
            brackets: vec![EncounterMultiplierBracket {
                min_monsters: 2,
                max_monsters: Some(4),
                step: 5,
            }],
            small_party_max: Some(6),
            large_party_min: Some(4),
        }),
        cr_xp: BTreeMap::from([("1/3".into(), 50)]),
    });
    let report = content::check(&bad);
    let errors: Vec<String> = report.errors().map(|e| e.message.clone()).collect();
    assert!(
        errors.iter().any(|m| m.contains("below_first_label")),
        "{errors:?}"
    );
    assert!(
        errors.iter().any(|m| m.contains("above_last_label")),
        "{errors:?}"
    );
    assert!(
        errors.iter().any(|m| m.contains("missing level 2")),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|m| m.contains("must not be less than previous tier")),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|m| m.contains("strictly greater than previous step")),
        "{errors:?}"
    );
    assert!(
        errors.iter().any(|m| m.contains("out of bounds")),
        "{errors:?}"
    );
    assert!(
        errors.iter().any(|m| m.contains("small_party_max")),
        "{errors:?}"
    );
    assert!(
        errors.iter().any(|m| m.contains("invalid CR key `1/3`")),
        "{errors:?}"
    );
}

#[test]
fn cli_budget_text_json_combined_autodiscovery_readonly_and_errors() {
    let lib = combat_lib_root();
    let lib_str = lib.to_string_lossy().into_owned();

    // 1. 2014 text output with --monsters
    let out_2014 = run_cli(
        &[
            "--rules",
            "2014",
            "--lib",
            &lib_str,
            "budget",
            "--party",
            "5,5,5,5",
            "--monsters",
            "troll:2,mage:1",
        ],
        None,
    );
    assert!(
        out_2014.status.success(),
        "2014 budget failed: {}",
        String::from_utf8_lossy(&out_2014.stderr)
    );
    let text_2014 = String::from_utf8_lossy(&out_2014.stdout);
    assert!(
        text_2014.contains("Encounter Budget (2014 thresholds)"),
        "{text_2014}"
    );
    assert!(
        text_2014.contains("Thresholds: Easy 1000 | Medium 2000 | Hard 3000 | Deadly 4400 XP"),
        "{text_2014}"
    );
    assert!(text_2014.contains("Raw XP: 5900 XP"), "{text_2014}");
    assert!(text_2014.contains("Multiplier: x2.0"), "{text_2014}");
    assert!(text_2014.contains("Adjusted XP: 11800 XP"), "{text_2014}");
    assert!(text_2014.contains("Difficulty: Deadly"), "{text_2014}");

    // 2. 2024 JSON output with --cr standalone
    let out_2024_json = run_cli(
        &[
            "--rules", "2024", "--lib", &lib_str, "budget", "--party", "5,5,5,5", "--cr",
            "3:2,5:1", "--json",
        ],
        None,
    );
    assert!(
        out_2024_json.status.success(),
        "2024 json failed: {}",
        String::from_utf8_lossy(&out_2024_json.stderr)
    );
    let parsed: BudgetReport =
        serde_json::from_slice(&out_2024_json.stdout).expect("valid budget json");
    assert_eq!(parsed.ruleset, "2024");
    assert_eq!(parsed.mode, EncounterBudgetMode::Budgets);
    assert_eq!(parsed.party_size, 4);
    assert_eq!(parsed.total_monsters, 3);
    assert_eq!(parsed.raw_xp, 3200);
    assert_eq!(parsed.adjusted_xp, 3200);
    assert!(parsed.multiplier.is_none());
    assert_eq!(parsed.difficulty, "High");
    assert_eq!(parsed.remaining_budget, Some(1200));

    // 3. Combined --monsters and --cr, plus auto-discovery from LetsPlay cwd without --lib.
    let out_combined = run_cli(
        &[
            "--rules",
            "2024",
            "budget",
            "--party",
            "17,17,17,17",
            "--monsters",
            "adult-red-dragon:1",
            "--cr",
            "5:2",
            "--json",
        ],
        Some(&letsplay_root()),
    );
    assert!(
        out_combined.status.success(),
        "combined autodiscovery failed: {}",
        String::from_utf8_lossy(&out_combined.stderr)
    );
    let combined: BudgetReport =
        serde_json::from_slice(&out_combined.stdout).expect("valid combined json");
    assert_eq!(combined.raw_xp, 21600); // 18000 + 2*1800
    assert_eq!(combined.difficulty, "Moderate"); // 18000 < 21600 <= 28800
    assert_eq!(combined.remaining_budget, Some(7200));

    // 4. Strictly read-only: running against a temp directory with a sentinel file writes nothing.
    let tmp = std::env::temp_dir().join(format!("combat-sim-budget-ro-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("create tmp dir");
    let state_path = tmp.join("should-not-exist.state.json");
    let out_ro = run_cli(
        &[
            "--state",
            state_path.to_str().expect("utf8 path"),
            "--rules",
            "2014",
            "--lib",
            &lib_str,
            "budget",
            "--party",
            "5,5",
            "--cr",
            "5:1",
        ],
        Some(&tmp),
    );
    assert!(out_ro.status.success());
    assert!(
        !state_path.exists(),
        "budget must never create a state file"
    );
    assert_eq!(
        fs::read_dir(&tmp).expect("read tmp").count(),
        0,
        "budget must write zero files"
    );
    let _ = fs::remove_dir_all(&tmp);

    // 5. Invalid CLI inputs all exit non-zero cleanly.
    for bad_args in [
        // Missing both --monsters and --cr
        vec![
            "--rules", "2024", "--lib", &lib_str, "budget", "--party", "5,5,5,5",
        ],
        // Out-of-range party level
        vec![
            "--rules", "2024", "--lib", &lib_str, "budget", "--party", "0,5", "--cr", "1",
        ],
        vec![
            "--rules", "2024", "--lib", &lib_str, "budget", "--party", "21", "--cr", "1",
        ],
        // Invalid CR
        vec![
            "--rules", "2024", "--lib", &lib_str, "budget", "--party", "5", "--cr", "1/3",
        ],
        // Zero count
        vec![
            "--rules", "2024", "--lib", &lib_str, "budget", "--party", "5", "--cr", "1:0",
        ],
        vec![
            "--rules",
            "2024",
            "--lib",
            &lib_str,
            "budget",
            "--party",
            "5",
            "--monsters",
            "troll:0",
        ],
        // Unknown monster id
        vec![
            "--rules",
            "2024",
            "--lib",
            &lib_str,
            "budget",
            "--party",
            "5",
            "--monsters",
            "no-such-monster",
        ],
    ] {
        let out = run_cli(&bad_args, None);
        assert!(
            !out.status.success(),
            "expected failure for args {bad_args:?}, got stdout: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }

    // Parser unit checks.
    assert!(parse_party_levels("").is_err());
    assert!(parse_party_levels("5,abc").is_err());
    assert!(parse_monster_specs("troll:1:2").is_err());
    assert!(parse_cr_specs("31").is_err());
    assert_eq!(
        parse_cr_specs("1/8:4, 5").expect("valid cr specs"),
        vec![
            CrSpec {
                cr: "1/8".into(),
                count: 4
            },
            CrSpec {
                cr: "5".into(),
                count: 1
            },
        ]
    );
    assert_eq!(
        parse_monster_specs("troll:2, mage").expect("valid monster specs"),
        vec![
            MonsterSpec {
                id: "troll".into(),
                count: 2
            },
            MonsterSpec {
                id: "mage".into(),
                count: 1
            },
        ]
    );
}
