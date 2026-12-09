//! A save has a single character-creation draft. Building a second PC in the
//! same save reuses it, which used to swallow that PC's starting gold, silently
//! replace an already-confirmed sheet with the same name, and keep reporting
//! "character creation complete" for a draft that had not been confirmed.
//!
//! Scenarios mirror `docs/decisions/2026-12-02-cli-multi-character-chargen-repro.md`
//! §5.3 (one test per row) plus the negative cases from §4.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SAVE: &str = "Saves/2030-01-02-01";

fn root(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "talkdnd-chargen-multi-{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(p.join("Saves")).unwrap();
    fs::write(p.join("AGENTS.md"), "x").unwrap();
    p
}

fn run(root: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_talkdnd"))
        .arg("--root")
        .arg(root)
        .args(args)
        .env("TALKDND_NO_PDF2MD", "1")
        .env("TALKDND_COMBAT_SIM", root.join("no-such-combat-sim"))
        .output()
        .unwrap();
    let s =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), s)
}

fn ok(root: &Path, args: &[&str]) -> String {
    let (good, s) = run(root, args);
    assert!(good, "{args:?} failed:\n{s}");
    s
}

fn save(r: &Path) -> PathBuf {
    r.join(SAVE)
}

fn start_save(r: &Path) {
    let out = ok(r, &["new", "--ruleset", "5.5e-srd", "--date", "2030-01-02"]);
    assert!(out.contains(SAVE.trim_start_matches("Saves/")), "{out}");
}

/// Purse lines from `loot show`, e.g. `nell: 15 gp`.
fn purses(r: &Path) -> String {
    ok(r, &["loot", "show"])
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}

/// Draft Nell: 2024 human cleric 1 / acolyte, class equipment A (7 gp) and
/// background equipment A (8 gp) — 15 gp of starting gold.
fn fill_nell(r: &Path) {
    ok(r, &["chargen", "set", "adventure", "The Hollow Lantern"]);
    ok(r, &["chargen", "set", "species", "human"]);
    ok(r, &["chargen", "set", "class", "cleric"]);
    ok(r, &["chargen", "set", "level", "1"]);
    ok(r, &["chargen", "set", "background", "acolyte"]);
    ok(r, &["chargen", "set", "background-equipment", "A"]);
    ok(r, &["chargen", "array"]);
    ok(
        r,
        &[
            "chargen", "assign", "str=12", "dex=13", "con=14", "int=10", "wis=15", "cha=8",
        ],
    );
    ok(r, &["chargen", "asi", "wis=2", "cha=1"]);
    ok(
        r,
        &["chargen", "set", "skills", "history,medicine,persuasion"],
    );
    ok(r, &["chargen", "set", "languages", "none"]);
    ok(r, &["chargen", "set", "tools", "none"]);
    ok(r, &["chargen", "set", "class-equipment", "A"]);
    ok(
        r,
        &[
            "chargen",
            "set",
            "spells",
            "guidance, sacred flame, thaumaturgy, cure wounds, healing word, bless, shield of faith",
        ],
    );
    ok(r, &["chargen", "set", "name", "Nell"]);
    ok(
        r,
        &[
            "chargen",
            "set",
            "traits",
            "Keeps a tally of every door she has opened",
        ],
    );
    ok(
        r,
        &[
            "chargen",
            "set",
            "ideals",
            "A rite done properly is a kindness",
        ],
    );
    ok(
        r,
        &[
            "chargen",
            "set",
            "bonds",
            "The Hollow Lantern marks her novitiate",
        ],
    );
    ok(
        r,
        &[
            "chargen",
            "set",
            "flaws",
            "Will not leave a question unanswered",
        ],
    );
    ok(r, &["chargen", "set", "alignment", "neutral good"]);
    ok(r, &["chargen", "validate"]);
}

/// Draft Tob (reuses Nell's draft): 2024 human fighter 1 / soldier, class
/// equipment A (4 gp) and background equipment A (14 gp) — 18 gp.
fn fill_tob(r: &Path) {
    ok(r, &["chargen", "set", "class", "fighter"]);
    ok(r, &["chargen", "set", "level", "1"]);
    ok(r, &["chargen", "set", "subclass", "none"]);
    ok(r, &["chargen", "set", "fighting-style", "defense"]);
    ok(r, &["chargen", "set", "background", "soldier"]);
    ok(r, &["chargen", "set", "background-equipment", "A"]);
    ok(r, &["chargen", "array"]);
    ok(
        r,
        &[
            "chargen", "assign", "str=15", "dex=13", "con=14", "int=10", "wis=12", "cha=8",
        ],
    );
    ok(r, &["chargen", "asi", "str=2", "con=1"]);
    ok(r, &["chargen", "set", "skills", "athletics,perception"]);
    ok(r, &["chargen", "set", "languages", "none"]);
    ok(r, &["chargen", "set", "tools", "none"]);
    ok(r, &["chargen", "set", "class-equipment", "A"]);
    ok(r, &["chargen", "set", "masteries", "longsword"]);
    ok(r, &["chargen", "set", "equipment", "longsword"]);
    ok(r, &["chargen", "set", "spells", "none"]);
    ok(r, &["chargen", "set", "name", "Tob"]);
    ok(
        r,
        &[
            "chargen",
            "set",
            "traits",
            "Polishes his shield before every march",
        ],
    );
    ok(r, &["chargen", "set", "ideals", "A shield is a promise"]);
    ok(
        r,
        &[
            "chargen",
            "set",
            "bonds",
            "Follows Nell for the lantern road",
        ],
    );
    ok(r, &["chargen", "set", "flaws", "Speaks before thinking"]);
    ok(r, &["chargen", "set", "alignment", "lawful good"]);
    ok(r, &["chargen", "validate"]);
}

fn submit(r: &Path, player: &str) -> String {
    ok(r, &["chargen", "sheet", "--player", player]);
    ok(r, &["chargen", "confirm"])
}

/// §5.3 rows 1, 2 and 6: a second PC is paid its own starting gold, the first
/// purse does not move, and repeating `confirm` stays idempotent.
#[test]
fn second_character_gets_own_gold_and_repeat_confirm_is_idempotent() {
    let r = root("gold");
    start_save(&r);
    fill_nell(&r);

    // Negative: `confirm` before `sheet` is still refused.
    let (good, out) = run(&r, &["chargen", "confirm"]);
    assert!(!good && out.contains("chargen sheet"), "{out}");

    // §5.3 row 6: the single-character flow is unchanged (15 gp, complete).
    let out = submit(&r, "Player A");
    assert!(out.contains("15 gp"), "{out}");
    assert!(out.contains("character creation complete"), "{out}");
    assert_eq!(purses(&r), "nell: 15 gp");
    let nell_md = fs::read(save(&r).join("Characters/nell.md")).unwrap();
    let nell_yaml = fs::read(save(&r).join("sheets/nell.yaml")).unwrap();

    // §5.3 row 1: the second PC gets 18 gp; the first purse is untouched.
    fill_tob(&r);
    let out = submit(&r, "Player B");
    assert!(out.contains("18 gp"), "{out}");
    assert!(out.contains("character creation complete"), "{out}");
    let after = purses(&r);
    assert!(after.contains("nell: 15 gp"), "{after}");
    assert!(after.contains("tob: 18 gp"), "{after}");
    assert_eq!(
        fs::read(save(&r).join("Characters/nell.md")).unwrap(),
        nell_md
    );
    assert_eq!(
        fs::read(save(&r).join("sheets/nell.yaml")).unwrap(),
        nell_yaml
    );

    // §5.3 row 2: confirming the same character again pays nothing more.
    for _ in 0..2 {
        let out = ok(&r, &["chargen", "confirm"]);
        assert!(out.contains("already in the purse"), "{out}");
        assert_eq!(purses(&r), after);
    }

    // The once-only flags follow the character, not the shared draft.
    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(save(&r).join("chargen.json")).unwrap()).unwrap();
    assert_eq!(state["confirmed_for"], "tob");
    assert_eq!(state["gold_granted_for"], "tob");
    let _ = fs::remove_dir_all(&r);
}

/// §5.3 row 3: writing a sheet over an existing character needs `--overwrite`;
/// without it nothing is written and the confirmed character stays byte-identical.
#[test]
fn sheet_over_existing_character_needs_explicit_overwrite() {
    let r = root("same-name");
    start_save(&r);
    fill_nell(&r);
    submit(&r, "Player A");
    let md = fs::read(save(&r).join("Characters/nell.md")).unwrap();
    let yaml = fs::read(save(&r).join("sheets/nell.yaml")).unwrap();

    // Re-running the sheet for the character already on disk is refused.
    let (good, out) = run(&r, &["chargen", "sheet"]);
    assert!(!good, "sheet must refuse to overwrite:\n{out}");
    assert!(out.contains("Characters/nell.md already exists"), "{out}");
    assert!(out.contains("--overwrite"), "{out}");
    assert!(out.contains("Nothing was written"), "{out}");
    assert_eq!(fs::read(save(&r).join("Characters/nell.md")).unwrap(), md);
    assert_eq!(fs::read(save(&r).join("sheets/nell.yaml")).unwrap(), yaml);

    // The real hazard: a second PC reused for the first PC's name.
    fill_tob(&r);
    ok(&r, &["chargen", "set", "name", "Nell"]);
    let (good, out) = run(&r, &["chargen", "sheet", "--player", "Player A"]);
    assert!(!good, "same name must be refused:\n{out}");
    assert!(out.contains("already exists"), "{out}");
    assert_eq!(fs::read(save(&r).join("Characters/nell.md")).unwrap(), md);
    assert_eq!(fs::read(save(&r).join("sheets/nell.yaml")).unwrap(), yaml);

    // An explicit `--overwrite` still allows re-sheeting that character.
    ok(
        &r,
        &[
            "chargen",
            "set",
            "traits",
            "Rewritten trait for the same character",
        ],
    );
    let out = ok(
        &r,
        &["chargen", "sheet", "--player", "Player A", "--overwrite"],
    );
    assert!(out.contains("overwrote Characters/nell.md"), "{out}");
    let rewritten = fs::read_to_string(save(&r).join("Characters/nell.md")).unwrap();
    assert!(rewritten.contains("Rewritten trait"), "{rewritten}");
    let _ = fs::remove_dir_all(&r);
}

/// §5.3 row 4: a half-finished second draft reports as unfinished again, and
/// the confirmed first character is untouched.
#[test]
fn interrupted_second_draft_reports_unfinished() {
    let r = root("interrupted");
    start_save(&r);
    fill_nell(&r);
    submit(&r, "Player A");
    assert!(ok(&r, &["chargen", "status"]).contains("character creation complete"));
    assert!(!ok(&r, &["start"]).contains("建卡未完成"));
    let nell_md = fs::read(save(&r).join("Characters/nell.md")).unwrap();

    // Second PC: the draft is edited but never sheet-ed or confirmed.
    ok(&r, &["chargen", "set", "class", "fighter"]);
    ok(&r, &["chargen", "set", "name", "Tob"]);

    let status = ok(&r, &["chargen", "status"]);
    assert!(!status.contains("character creation complete"), "{status}");
    assert!(status.contains("next step:"), "{status}");
    let digest = ok(&r, &["start"]);
    assert!(digest.contains("建卡未完成"), "{digest}");

    // Once every field is filled the open step is `confirm` itself.
    fill_tob(&r);
    let status = ok(&r, &["chargen", "status"]);
    assert!(status.contains("[ ] confirm"), "{status}");
    assert!(!status.contains("character creation complete"), "{status}");
    assert!(status.contains("next step: confirm"), "{status}");
    assert!(ok(&r, &["start"]).contains("`confirm`"));

    assert_eq!(
        fs::read(save(&r).join("Characters/nell.md")).unwrap(),
        nell_md
    );
    assert!(!save(&r).join("Characters/tob.md").exists());
    assert_eq!(purses(&r), "nell: 15 gp");
    let _ = fs::remove_dir_all(&r);
}

/// §5.3 row 5: a save written before the per-character fields keeps reading as
/// complete without being rewritten, and a re-confirm still pays nothing.
#[test]
fn legacy_chargen_file_reads_complete_and_is_not_rewritten() {
    let r = root("legacy");
    start_save(&r);
    fill_nell(&r);
    submit(&r, "Player A");

    // Rewrite chargen.json into the pre-fix shape: draft-level flags only.
    let p = save(&r).join("chargen.json");
    let mut state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&p).unwrap()).unwrap();
    let obj = state.as_object_mut().unwrap();
    obj.remove("confirmed_for");
    obj.remove("gold_granted_for");
    obj.insert("confirmed".into(), true.into());
    obj.insert("gold_granted".into(), true.into());
    fs::write(&p, serde_json::to_string_pretty(&state).unwrap() + "\n").unwrap();
    let before = fs::read(&p).unwrap();

    // Read-only commands still say "complete" and do not rewrite the file.
    assert!(ok(&r, &["chargen", "status"]).contains("character creation complete"));
    assert_eq!(fs::read(&p).unwrap(), before);
    assert!(!ok(&r, &["start"]).contains("建卡未完成"));
    assert_eq!(fs::read(&p).unwrap(), before);

    // Confirming that same character again must not pay twice.
    let out = ok(&r, &["chargen", "confirm"]);
    assert!(out.contains("already in the purse"), "{out}");
    assert_eq!(purses(&r), "nell: 15 gp");
    assert!(fs::read_to_string(&p)
        .unwrap()
        .contains("\"confirmed_for\""));

    // Reusing the legacy draft for a second PC is reported as unfinished.
    ok(&r, &["chargen", "set", "name", "Tob"]);
    assert!(ok(&r, &["chargen", "status"]).contains("[ ] confirm"));
    let _ = fs::remove_dir_all(&r);
}

/// #1: after `confirm`, a `set` that changes a field only edits the draft. The
/// command must say so (and be honest about fields without a post-confirm
/// equivalent) instead of printing only "character creation complete".
#[test]
fn set_on_confirmed_draft_edits_only_the_draft() {
    let r = root("confirmed-set");
    start_save(&r);
    fill_nell(&r);
    submit(&r, "Player A");
    let sheet = save(&r).join("Characters/nell.md");
    let before = fs::read(&sheet).unwrap();

    let out = ok(&r, &["chargen", "set", "subclass", "life"]);
    assert!(out.contains("只改动建卡草稿"), "{out}");
    assert!(out.contains("不会改动已确认角色 nell"), "{out}");
    assert!(out.contains("talkdnd char nell"), "{out}");
    assert!(
        out.contains("talkdnd char nell set subclass"),
        "subclass hint should direct user to char set subclass: {out}"
    );
    assert!(out.contains("character creation complete"), "{out}");
    assert_eq!(fs::read(&sheet).unwrap(), before, "confirmed sheet changed");

    // Actually setting subclass on the confirmed character works via `char set subclass`.
    let char_out = ok(&r, &["char", "nell", "set", "subclass", "life"]);
    assert!(char_out.contains("子职 life"), "{char_out}");
    assert!(
        fs::read_to_string(&sheet)
            .unwrap()
            .contains("- **子职**：life"),
        "rendered sheet should contain subclass"
    );

    // Renaming the draft for the next character no longer refers to `nell`.
    let out = ok(&r, &["chargen", "set", "name", "Tob"]);
    assert!(!out.contains("只改动建卡草稿"), "{out}");
    assert!(!out.contains("character creation complete"), "{out}");
    let _ = fs::remove_dir_all(&r);
}

/// #2: a background with A/B equipment needs an option. Empty or unknown
/// values fail, list the options and do not advance or write the draft.
#[test]
fn background_equipment_requires_a_known_option() {
    let r = root("bg-equipment");
    ok(
        &r,
        &["new", "--ruleset", "5.5e-srd", "--date", "2030-01-02"],
    );
    ok(&r, &["chargen", "set", "background", "acolyte"]);
    let (good, out) = run(&r, &["chargen", "set", "background-equipment"]);
    assert!(!good, "empty value must fail:\n{out}");
    assert!(out.contains("A/B"), "{out}");
    assert!(out.contains("background-equipment"), "{out}");
    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(save(&r).join("chargen.json")).unwrap()).unwrap();
    assert!(state["background_equipment"].is_null(), "{state}");
    assert!(
        ok(&r, &["chargen", "status"]).contains("[ ] equipment"),
        "the equipment step must stay open"
    );

    let (good, out) = run(&r, &["chargen", "set", "background-equipment", "Z"]);
    assert!(!good, "unknown value must fail:\n{out}");
    assert!(out.contains("choose one of A/B"), "{out}");
    assert!(state["background_equipment"].is_null());

    let out = ok(&r, &["chargen", "set", "background-equipment", "A"]);
    assert!(out.contains("background equipment:"), "{out}");
    assert!(!out.contains("+ 0 gp"), "{out}");

    // A fixed-equipment background accepts no value and prints no fake gold.
    let r2 = root("bg-fixed");
    ok(&r2, &["new", "--ruleset", "5e-srd", "--date", "2030-01-02"]);
    ok(&r2, &["chargen", "set", "background", "acolyte"]);
    let out = ok(&r2, &["chargen", "set", "background-equipment"]);
    assert!(out.contains("background equipment:"), "{out}");
    assert!(!out.contains("+ 0 gp"), "{out}");
    let _ = fs::remove_dir_all(&r);
    let _ = fs::remove_dir_all(&r2);
}

/// #3: `none` means no adventure book: no ghost folder, the manifest returns
/// to `adventures: []`, and a later title still works.
#[test]
fn adventure_none_creates_no_ghost_folder() {
    let r = root("adventure-none");
    start_save(&r);
    let out = ok(&r, &["chargen", "set", "adventure", "none"]);
    assert!(out.contains("本档不使用冒险书"), "{out}");
    assert!(!r.join("Adventures/none").exists());
    let manifest = fs::read_to_string(save(&r).join("combat/campaign.yaml")).unwrap();
    assert!(manifest.contains("adventures: []"), "{manifest}");
    assert!(
        ok(&r, &["chargen", "status"]).contains("[x] adventure"),
        "none must count as answered"
    );
    let digest = ok(&r, &["start"]);
    assert!(!digest.contains("Adventures/none"), "{digest}");
    assert!(!digest.contains("冒险书"), "{digest}");

    let out = ok(&r, &["chargen", "set", "adventure", "The Hollow Lantern"]);
    assert!(
        out.contains("新建了空书夹 Adventures/the-hollow-lantern/"),
        "{out}"
    );
    assert!(r.join("Adventures/the-hollow-lantern/combat").is_dir());
    let manifest = fs::read_to_string(save(&r).join("combat/campaign.yaml")).unwrap();
    assert!(
        manifest.contains("adventures: [../../../Adventures/the-hollow-lantern/combat]"),
        "{manifest}"
    );

    ok(&r, &["chargen", "set", "adventure", "none"]);
    let manifest = fs::read_to_string(save(&r).join("combat/campaign.yaml")).unwrap();
    assert!(manifest.contains("adventures: []"), "{manifest}");
    assert!(!r.join("Adventures/none").exists());
    let _ = fs::remove_dir_all(&r);
}
