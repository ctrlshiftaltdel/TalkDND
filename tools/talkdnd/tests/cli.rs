use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("talkdnd-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(p.join("Saves")).unwrap();
    fs::write(p.join("AGENTS.md"), "x").unwrap();
    p
}

fn run_in(root: &Path, args: &[&str], input: &str) -> (bool, String) {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_talkdnd"))
        .arg("--root")
        .arg(root)
        .args(args)
        .env("TALKDND_NO_PDF2MD", "1")
        .env("TALKDND_COMBAT_SIM", root.join("no-such-combat-sim"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let s =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), s)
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
    assert!(good, "{args:?} failed: {s}");
    s
}

#[test]
fn full_creation_flow() {
    let r = root("flow");
    let out = ok(&r, &["new", "--date", "2030-01-02"]);
    assert!(out.contains("Saves/2030-01-02-01"));
    assert!(out.contains("next step: ruleset"));
    ok(&r, &["chargen", "set", "ruleset", "2024"]);
    ok(&r, &["chargen", "set", "adventure", "Test Adventure"]);
    assert!(r.join("Adventures/test-adventure/combat").is_dir());
    ok(&r, &["chargen", "set", "species", "human"]);
    ok(&r, &["chargen", "set", "class", "fighter"]);
    ok(&r, &["chargen", "set", "level", "1"]);
    ok(&r, &["chargen", "set", "background", "soldier"]);
    let rolled = ok(&r, &["--seed", "5", "chargen", "roll"]);
    assert_eq!(rolled.matches("4d6dl1(").count(), 6);
    // Rolls are final.
    assert!(!run(&r, &["chargen", "roll"]).0);
    assert!(!run(&r, &["chargen", "array"]).0);
    let save = r.join("Saves/2030-01-02-01");
    let state: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(save.join("chargen.json")).unwrap()).unwrap();
    let pool: Vec<i64> = state["pool"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect();
    let mut sorted = pool.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    let names = ["str", "con", "dex", "wis", "int", "cha"];
    let assign: Vec<String> = names
        .iter()
        .zip(&sorted)
        .map(|(a, v)| format!("{a}={v}"))
        .collect();
    let mut args = vec!["chargen", "assign"];
    args.extend(assign.iter().map(|s| s.as_str()));
    ok(&r, &args);
    ok(&r, &["chargen", "asi", "str=2", "con=1"]);
    ok(
        &r,
        &[
            "chargen",
            "set",
            "skills",
            "athletics,intimidation,perception,survival,history",
        ],
    );
    ok(&r, &["chargen", "set", "armor", "chain-mail"]);
    ok(&r, &["chargen", "set", "shield", "yes"]);
    ok(&r, &["chargen", "set", "spells", "none"]);
    ok(&r, &["chargen", "set", "name", "Aria"]);
    // Level-1 fighter needs a Fighting Style.
    let (good, out) = run(&r, &["chargen", "validate"]);
    assert!(!good && out.contains("needs a Fighting Style"), "{out}");
    ok(&r, &["chargen", "set", "fighting-style", "defense"]);
    ok(&r, &["chargen", "set", "background-equipment", "B"]);
    ok(&r, &["chargen", "set", "languages", "none"]);
    for f in ["traits", "ideals", "bonds", "flaws"] {
        ok(&r, &["chargen", "set", f, "由玩家决定"]);
    }
    ok(&r, &["chargen", "validate"]);
    assert!(!run(&r, &["chargen", "confirm"]).0, "confirm needs a sheet");
    ok(&r, &["chargen", "sheet"]);
    let out = ok(&r, &["chargen", "confirm"]);
    assert!(out.contains("character creation complete"));
    assert!(out.contains("50 gp"), "background B gold: {out}");
    let sheet = fs::read_to_string(save.join("Characters/aria.md")).unwrap();
    assert!(
        sheet.contains("ac: 19\n"),
        "chain mail + shield + Defense: {sheet}"
    );
    assert!(save.join("sheets/aria.yaml").is_file());
    assert!(sheet.contains("Fighting Style: Defense"));
    // Sheet changes go through `char`, logged and integrity-clean.
    let out = ok(
        &r,
        &["char", "Aria", "batch", "damage 5; temp 3; item add 20 arrows; ammo arrows -2; gold spend --gp 10; condition add prone; exhaustion +1; inspiration on"],
    );
    assert!(out.contains("Aria HP 7/12 (+3 临时)"), "{out}");
    assert!(out.contains("力竭 1"), "{out}");
    let out = ok(&r, &["char", "Aria", "rest", "long"]);
    assert!(out.contains("HP 12/12") && !out.contains("力竭"), "{out}");
    let ps = fs::read_to_string(save.join("combat/party-state.yaml")).unwrap();
    assert!(ps.contains("aria:") && ps.contains("hp: 12"), "{ps}");
    let out = ok(&r, &["check"]);
    assert!(out.contains("integrity: OK"), "{out}");
    let log = fs::read_to_string(save.join("Sessions/2030-01-02-session-00-setup.md")).unwrap();
    assert!(log.contains("角色 Aria：受到 5 伤害"), "{log}");
    // A failing op in a batch writes nothing.
    let before = fs::read_to_string(save.join("sheets/aria.yaml")).unwrap();
    assert!(
        !run(
            &r,
            &[
                "char",
                "Aria",
                "batch",
                "item add rope; use no-such-resource"
            ]
        )
        .0
    );
    assert_eq!(
        before,
        fs::read_to_string(save.join("sheets/aria.yaml")).unwrap()
    );
    let manifest = fs::read_to_string(save.join("combat/campaign.yaml")).unwrap();
    assert!(manifest.contains("party: [aria]"));
    assert!(manifest.contains("ruleset: \"5.5e-srd\""));
    let log = fs::read_to_string(save.join("Sessions/2030-01-02-session-00-setup.md")).unwrap();
    assert!(log.contains("属性掷骰 6×4d6dl1 (seeded test roll)"));

    // Companions.
    let out = ok(&r, &["--seed", "9", "npc", "random", "--count", "3"]);
    assert_eq!(out.matches("draft ").count(), 3);
    // #9: the draft line shows the resolved starting equipment.
    assert!(out.contains("equipment:"), "{out}");
    let out = ok(&r, &["companion", "sheet", "2", "--name", "Kel"]);
    assert!(out.contains("Characters/kel.md"), "{out}");
    // Companions live in Characters/ next to the player's character.
    let kel = fs::read_to_string(save.join("Characters/kel.md")).unwrap();
    assert!(kel.contains("kind: npc"));
    assert!(kel.contains("## 装备"), "{kel}");
    for marker in [
        "{simple weapon}",
        "{martial weapon}",
        "{simple melee weapon}",
        "{martial melee weapon}",
        "{musical instrument}",
        "{artisan's tools or musical instrument}",
    ] {
        assert!(!kel.contains(marker), "placeholder {marker} left:\n{kel}");
    }
    assert!(!save.join("NPCs/kel.md").exists());
    assert!(fs::read_to_string(save.join("combat/campaign.yaml"))
        .unwrap()
        .contains("party: [aria, kel]"));
    // The old command name still works and also writes to Characters/.
    let (good, out) = run(&r, &["npc", "sheet", "3", "--name", "Tam"]);
    assert!(good, "{out}");
    assert!(out.contains("now `talkdnd companion`"), "{out}");
    assert!(save.join("Characters/tam.md").is_file());
    // A companion may not take a player's character id.
    assert!(!run(&r, &["companion", "sheet", "1", "--name", "Aria"]).0);
    let known = ok(&r, &["known"]);
    assert!(known.contains("Kel（kel，同伴）"), "{known}");
    assert!(known.contains("Aria（aria，玩家角色）"), "{known}");
    ok(&r, &["char", "kel", "batch", "item add rope"]);
    let md = fs::read_to_string(save.join("Characters/kel.md")).unwrap();
    assert!(md.contains("DM 操控的同伴"), "{md}");
    assert!(fs::read_to_string(save.join("sheets/kel.yaml"))
        .unwrap()
        .contains("controller: dm"));

    // Log, checkpoint, start.
    ok(&r, &["log", "进入酒馆"]);
    ok(&r, &["checkpoint", "时间：第 1 天 08:00；Aria HP 12/12"]);
    let d = ok(&r, &["start"]);
    assert!(d.contains("规则集：**5.5e SRD**"));
    assert!(d.contains("Aria HP 12/12"));
    assert!(d.contains("`kel`"));
    assert!(d.contains("combat-sim") || d.contains("missing"));
    assert!(save.join("digest.md").is_file());
    assert!(d.len() < 4096);
    let _ = fs::remove_dir_all(&r);
}

/// A small save whose campaign library configures `shove.prone_condition`.
fn rest_save(name: &str) -> (PathBuf, PathBuf) {
    let r = root(name);
    let save = r.join("Saves/2030-02-01-01");
    fs::create_dir_all(save.join("combat/library")).unwrap();
    fs::create_dir_all(save.join("Characters")).unwrap();
    fs::create_dir_all(save.join("sheets")).unwrap();
    fs::write(
        save.join("combat/library/rules.yaml"),
        "rules:\n  dying_conditions: [unconscious]\n  combat_actions:\n    shove:\n      prone_condition: prone\n",
    )
    .unwrap();
    fs::write(
        save.join("combat/campaign.yaml"),
        "name: Rest Test\nlibrary: [library]\nruleset: \"5.5e-srd\"\nparty: [aria, bram]\n",
    )
    .unwrap();
    for (id, display) in [("aria", "Aria"), ("bram", "Bram")] {
        fs::write(
            save.join(format!("Characters/{id}.md")),
            format!(
                "# {display}\n\n```combat yaml\nid: {id}\nname: {display}\nkind: pc\nside: party\nac: 10\nhp: 10\n```\n"
            ),
        )
        .unwrap();
    }
    (r, save)
}

fn rest_party_state(save: &Path) {
    fs::write(
        save.join("combat/party-state.yaml"),
        "version: 1\nmembers:\n  aria:\n    name: Aria\n    hp: 5\n    max_hp: 10\n    conditions:\n      - {condition: prone}\n      - {condition: poisoned}\n  bram:\n    name: Bram\n    hp: 4\n    max_hp: 10\n    conditions:\n      - {condition: prone}\n      - {condition: poisoned}\n",
    )
    .unwrap();
}

fn assert_condition(save: &Path, id: &str, condition: &str, present: bool) {
    let party = combat_sim::party::PartyState::load(&save.join("combat/party-state.yaml")).unwrap();
    let found = party.members[id]
        .conditions
        .iter()
        .any(|active| active.condition == condition);
    assert_eq!(found, present, "{id} {condition}: {:?}", party.members[id]);
}

#[test]
fn char_rest_clears_prone_for_short_long_and_all() {
    let (r, save) = rest_save("char-rest-prone");

    rest_party_state(&save);
    let out = ok(&r, &["char", "aria", "rest", "short", "--hd", "0"]);
    assert!(out.contains("Aria is no longer prone"), "{out}");
    assert_condition(&save, "aria", "prone", false);
    assert_condition(&save, "aria", "poisoned", true);

    rest_party_state(&save);
    let out = ok(&r, &["char", "aria", "rest", "long"]);
    assert!(out.contains("Aria is no longer prone"), "{out}");
    assert_condition(&save, "aria", "prone", false);
    assert_condition(&save, "aria", "poisoned", true);

    rest_party_state(&save);
    let out = ok(&r, &["char", "all", "rest", "long"]);
    assert!(out.contains("Aria is no longer prone"), "{out}");
    assert!(out.contains("Bram is no longer prone"), "{out}");
    for id in ["aria", "bram"] {
        assert_condition(&save, id, "prone", false);
        assert_condition(&save, id, "poisoned", true);
    }

    let _ = fs::remove_dir_all(&r);
}

#[test]
fn bad_assignment_rejected() {
    let r = root("bad");
    ok(&r, &["new", "--ruleset", "2014", "--date", "2030-01-02"]);
    ok(&r, &["chargen", "array"]);
    ok(
        &r,
        &[
            "chargen",
            "assign",
            "str=15,dex=15,con=13,int=12,wis=10,cha=8",
        ],
    );
    let (good, out) = run(&r, &["chargen", "validate"]);
    assert!(!good);
    assert!(out.contains("not the array"));
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn newest_slot_and_numbering() {
    let r = root("slots");
    ok(&r, &["new", "--ruleset", "2014", "--date", "2030-01-02"]);
    ok(&r, &["new", "--ruleset", "2024", "--date", "2030-01-02"]);
    assert!(r.join("Saves/2030-01-02-02").is_dir());
    let d = ok(&r, &["start"]);
    assert!(d.contains("2030-01-02-02"));
    assert!(d.contains("建卡未完成"));
    let d = ok(&r, &["--save", "2030-01-02-01", "start"]);
    assert!(d.contains("**5e SRD**"));
    assert!(!run(&r, &["--save", "1999-01-01-01", "start"]).0);
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn deviation_is_validated_locked_and_tamper_checked() {
    let r = root("deviation");
    for args in [
        vec![
            "new",
            "--date",
            "2030-01-03",
            "--scope",
            "3",
            "--ratio",
            "10",
        ],
        vec![
            "new",
            "--date",
            "2030-01-03",
            "--scope",
            "0",
            "--ratio",
            "10",
        ],
        vec![
            "new",
            "--date",
            "2030-01-03",
            "--scope",
            "1",
            "--ratio",
            "4",
        ],
        vec![
            "new",
            "--date",
            "2030-01-03",
            "--scope",
            "1",
            "--ratio",
            "26",
        ],
        vec!["new", "--date", "2030-01-03", "--scope", "1"],
    ] {
        let (good, out) = run(&r, &args);
        assert!(!good, "{args:?} accepted: {out}");
        assert!(
            out.contains("scope") || out.contains("ratio"),
            "{args:?}: {out}"
        );
    }
    assert_eq!(fs::read_dir(r.join("Saves")).unwrap().count(), 0);
    ok(
        &r,
        &[
            "new",
            "--date",
            "2030-01-03",
            "--scope",
            "2",
            "--ratio",
            "15",
            "--ruleset",
            "2014",
        ],
    );
    let save = r.join("Saves/2030-01-03-01");
    let meta = fs::read_to_string(save.join("save-meta.yaml")).unwrap();
    assert!(
        meta.contains("schema: 10") && meta.contains("scope: 2") && meta.contains("ratio: 15"),
        "{meta}"
    );
    let out = ok(&r, &["original", "status"]);
    for want in [
        "scope 2",
        "比例上限 15%",
        "允许原创类型",
        "稀有度上限",
        "本章原创",
        "全战役原创",
    ] {
        assert!(out.contains(want), "missing {want}: {out}");
    }
    let (good, out) = run(
        &r,
        &[
            "original",
            "add",
            "--type",
            "sidequest",
            "--name",
            "Test",
            "--rarity",
            "uncommon",
        ],
    );
    assert!(
        !good && out.contains("预算") && out.contains("回到主线"),
        "{out}"
    );
    // No setter: editing save-meta by hand is flagged by `check`.
    fs::write(
        save.join("save-meta.yaml"),
        meta.replace("scope: 2", "scope: 1"),
    )
    .unwrap();
    let out = ok(&r, &["check"]);
    assert!(
        out.contains("save-meta.yaml: changed outside the tools"),
        "{out}"
    );
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn checkpoint_section_is_extracted() {
    let text = "# log\n## 存档点（1）\nold\n## 场景\nx\n## 存档点（2）\nnew line\n- hp\n";
    assert_eq!(
        talkdnd::save::last_checkpoint(text).unwrap(),
        "## 存档点（2）\nnew line\n- hp"
    );
}

fn v1_save(r: &Path) -> PathBuf {
    let save = r.join("Saves/2030-06-07-01");
    for dir in ["Characters", "NPCs", "Sessions", "combat"] {
        fs::create_dir_all(save.join(dir)).unwrap();
    }
    fs::write(
        save.join("combat/campaign.yaml"),
        "name: X\nruleset: \"2024\"\nparty: []\n",
    )
    .unwrap();
    fs::write(
        save.join("Characters/hero.md"),
        "# Hero\n\n- **等级**：战士 2\n\n```combat yaml\nid: hero\nname: Hero\nkind: pc\nside: party\nlevel: 2\nac: 16\nhp: 20\nspeed: {walk: 30}\nprof: 2\nabilities: {str: 16, dex: 10, con: 14, int: 10, wis: 10, cha: 12}\nnotes: \"fighter 2\"\n```\n",
    )
    .unwrap();
    fs::write(
        save.join("Sessions/2030-06-07-session-00-setup.md"),
        "# log\n",
    )
    .unwrap();
    fs::write(save.join("progress.yaml"), "xp: {hero: 0}\n").unwrap();
    save
}

#[test]
fn start_migrates_a_v1_save_once_and_checks_clean() {
    let r = root("migrate");
    let save = v1_save(&r);
    let out = ok(&r, &["start"]);
    assert!(out.contains("存档结构"), "{out}");
    assert!(
        out.contains("schema 1 → 10") || out.contains("schema 1→10"),
        "{out}"
    );
    assert!(save.join("sheets/hero.yaml").is_file());
    let meta = fs::read_to_string(save.join("save-meta.yaml")).unwrap();
    assert!(
        meta.contains("schema: 10") && meta.contains("scope: 0"),
        "{meta}"
    );
    let backups: Vec<PathBuf> = fs::read_dir(r.join("Saves/_backups"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    assert!(backups[0].join("Characters/hero.md").is_file());
    let log = fs::read_to_string(save.join("Sessions/2030-06-07-session-00-setup.md")).unwrap();
    assert!(log.contains("存档结构迁移 schema 1→10"), "{log}");
    assert!(ok(&r, &["check"]).contains("integrity: OK"));
    // The save reached schema 10, but hero is still unbound: no further
    // migration writes happen, and the report says identity work is pending.
    let again = ok(&r, &["start"]);
    assert!(
        again.contains("无需迁移") || again.contains("成长身份未完成"),
        "{again}"
    );
    assert_eq!(fs::read_dir(r.join("Saves/_backups")).unwrap().count(), 1);
    let after = fs::read_to_string(save.join("Sessions/2030-06-07-session-00-setup.md")).unwrap();
    assert_eq!(after.lines().count(), log.lines().count());
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn a_save_schema_newer_than_talkdnd_is_refused() {
    let r = root("schema99");
    ok(&r, &["new", "--date", "2030-06-08"]);
    let save = r.join("Saves/2030-06-08-01");
    fs::write(save.join("save-meta.yaml"), "schema: 99\ntool: future\n").unwrap();
    let (good, out) = run(&r, &["start"]);
    assert!(
        !good && out.contains("99") && out.contains("update talkdnd"),
        "{out}"
    );
    assert!(!r.join("Saves/_backups").exists());
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn migrate_command_dry_run_writes_nothing_then_applies_once() {
    let r = root("migratecmd");
    let save = v1_save(&r);
    let out = ok(&r, &["migrate", "--dry-run"]);
    assert!(out.contains("dry-run"), "{out}");
    assert!(!save.join("save-meta.yaml").exists());
    assert!(!save.join("sheets/hero.yaml").exists());
    let out = ok(&r, &["migrate"]);
    assert!(out.contains("迁移完成"), "{out}");
    assert!(save.join("save-meta.yaml").is_file());
    assert!(save.join("sheets/hero.yaml").is_file());
    let again = ok(&r, &["migrate"]);
    assert!(
        again.contains("无需迁移") || again.contains("成长身份未完成"),
        "{again}"
    );
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn migration_does_not_launder_a_hand_edit() {
    let r = root("mighand");
    ok(&r, &["new", "--date", "2030-06-09"]);
    let save = r.join("Saves/2030-06-09-01");
    ok(&r, &["loot", "add", "--gp", "5", "rope", "--to", "party"]);
    assert!(ok(&r, &["check"]).contains("integrity: OK"));
    fs::remove_file(save.join("save-meta.yaml")).unwrap();
    let p = save.join("progress.yaml");
    let text = fs::read_to_string(&p)
        .unwrap()
        .replace("cp: 500", "cp: 900000");
    fs::write(&p, text).unwrap();
    let out = ok(&r, &["start"]);
    assert!(
        out.contains("schema 2 → 10") || out.contains("schema 2→10"),
        "{out}"
    );
    let out = ok(&r, &["check"]);
    assert!(
        out.contains("progress.yaml: changed outside the tools"),
        "{out}"
    );
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn rulings_defaults_are_copied_once_and_never_overwrite_the_dm_copy() {
    let r = root("defaults");
    fs::create_dir_all(r.join("Rules/defaults")).unwrap();
    fs::write(r.join("Rules/defaults/rulings.md"), "默认一\n").unwrap();
    ok(&r, &["new", "--date", "2030-06-10"]);
    assert_eq!(
        fs::read_to_string(r.join("Rules/rulings.md")).unwrap(),
        "默认一\n"
    );
    fs::write(r.join("Rules/rulings.md"), "我的裁定\n").unwrap();
    fs::write(r.join("Rules/defaults/rulings.md"), "默认二\n").unwrap();
    let out = ok(&r, &["start"]);
    assert!(out.contains("请手动合并"), "{out}");
    assert_eq!(
        fs::read_to_string(r.join("Rules/rulings.md")).unwrap(),
        "我的裁定\n"
    );
    assert!(r.join(".talkdnd/state.yaml").is_file());
    let out = ok(&r, &["start"]);
    assert!(!out.contains("请手动合并"), "{out}");
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn start_moves_obsolete_shipped_files_but_keeps_user_data() {
    let r = root("obsolete");
    ok(&r, &["new", "--date", "2030-06-12"]);
    fs::write(r.join("old-shipped.md"), "old body\n").unwrap();
    fs::write(r.join("Saves/keep.md"), "save body\n").unwrap();
    fs::create_dir_all(r.join(".talkdnd")).unwrap();
    let old_sha = {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(b"old body\n");
        format!("{:x}", h.finalize())
    };
    fs::write(
        r.join(".talkdnd/installed-files.txt"),
        format!("{old_sha}  old-shipped.md\n"),
    )
    .unwrap();
    fs::write(r.join(".talkdnd-files.txt"), "00  README.md\n").unwrap();
    let out = ok(&r, &["start"]);
    assert!(!r.join("old-shipped.md").exists());
    assert!(r.join("Saves/keep.md").is_file());
    assert!(out.contains("旧版本文件已移走"), "{out}");
    assert!(fs::read_dir(r.join(".talkdnd/obsolete"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
        .join("old-shipped.md")
        .is_file());
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn a_newer_integrity_manifest_is_refused() {
    let r = root("man99");
    ok(&r, &["new", "--date", "2030-06-11"]);
    let save = r.join("Saves/2030-06-11-01");
    let p = save.join("integrity.yaml");
    let text = fs::read_to_string(&p)
        .unwrap()
        .replacen("version: 1", "version: 99", 1);
    fs::write(&p, text).unwrap();
    let (good, out) = run(&r, &["check"]);
    assert!(
        !good && out.contains("integrity.yaml") && out.contains("99"),
        "{out}"
    );
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn integrity_reconcile_and_reveal() {
    let r = root("integrity");
    ok(&r, &["new", "--date", "2030-02-03", "--ruleset", "2014"]);
    let save = r.join("Saves/2030-02-03-01");
    assert!(save.join("integrity.yaml").is_file());
    assert!(ok(&r, &["check"]).contains("integrity: OK"));
    // tool writes stay clean
    ok(&r, &["loot", "add", "--gp", "5", "rope", "--to", "party"]);
    assert!(ok(&r, &["check"]).contains("integrity: OK"));
    // a hand edit is flagged and reconciled against the log
    let p = save.join("progress.yaml");
    let t = fs::read_to_string(&p).unwrap();
    fs::write(&p, t.replace("cp: 500", "cp: 900000")).unwrap();
    let out = ok(&r, &["check"]);
    assert!(
        out.contains("progress.yaml: changed outside the tools"),
        "{out}"
    );
    assert!(out.contains("coins of `party`"), "{out}");
    // a later tool write does not launder it
    ok(&r, &["loot", "add", "--gp", "1", "--to", "party"]);
    assert!(ok(&r, &["integrity", "status"]).contains("progress.yaml"));
    ok(&r, &["integrity", "accept", "--reason", "test fix"]);
    assert!(ok(&r, &["check"]).contains("integrity: OK"));
    // reveal ledger
    ok(
        &r,
        &[
            "reveal", "add", "the", "vault", "is", "below", "--source", "map",
        ],
    );
    assert!(ok(&r, &["reveal", "check", "vault"]).contains("#1"));
    assert!(ok(&r, &["reveal", "check", "dragon"]).contains("NOT REVEALED"));
    assert!(ok(&r, &["check"]).contains("integrity: OK"));
    // old save without a manifest keeps working
    fs::remove_file(save.join("integrity.yaml")).unwrap();
    assert!(ok(&r, &["check"]).contains("created a baseline"));
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn old_sheet_repair_without_chargen() {
    let r = root("repair");
    ok(&r, &["new", "--date", "2030-03-04", "--ruleset", "2014"]);
    let save = r.join("Saves/2030-03-04-01");
    fs::create_dir_all(save.join("Characters")).unwrap();
    fs::write(
        save.join("Characters/gar.md"),
        "# Gar——角色卡\n\n- **等级**：战士 2\n- 护甲：链甲（chain mail）\n\n## 战斗数据块（combat-sim）\n\n```combat yaml\nid: gar\nname: Gar\nkind: pc\nside: party\nsize: medium\nlevel: 2\nac: 16\nhp: 20\nspeed: {walk: 30}\nprof: 2\nabilities: {str: 16, dex: 10, con: 14, int: 10, wis: 10, cha: 12}\nsaves: {str: 5, con: 4}\nskills: {athletics: 5}\nattacks:\n  - {id: greatsword, name: Greatsword, kind: melee, ability: str, to_hit: 5, damage: [{dice: \"2d6+3\", type: slashing}], reach: 5, properties: [heavy, two-handed]}\nresources:\n  hit-dice: {max: 2, recharge: long, die: 10}\nnotes: \"fighter 2\"\n```\n",
    )
    .unwrap();
    ok(&r, &["integrity", "accept", "--reason", "test sheet"]);
    // A homebrew background in local data (stands in for a book import).
    fs::create_dir_all(r.join("Rules/chargen/local")).unwrap();
    fs::write(
        r.join("Rules/chargen/local/manual-2014.yaml"),
        "ruleset: \"2014\"\nbackgrounds:\n  test-heir:\n    name: Test Heir\n    feature: Test Privilege\n    tools: [dice set]\n    languages: 1\n    equipment: [fine clothes, signet ring]\n    gold: 25\n",
    )
    .unwrap();
    let out = ok(
        &r,
        &[
            "char",
            "gar",
            "set",
            "fighting-style",
            "great-weapon-fighting",
        ],
    );
    assert!(out.contains("migrated"), "{out}");
    let out = ok(&r, &["char", "gar", "set", "background", "test-heir"]);
    assert!(out.contains("25 gp"), "{out}");
    let sheet = fs::read_to_string(save.join("Characters/gar.md")).unwrap();
    assert!(sheet.contains("reroll_damage_below: 2"), "{sheet}");
    assert!(sheet.contains("- 护甲：链甲"), "body kept");
    assert!(sheet.contains("signet ring") && sheet.contains("背景特性：Test Privilege"));
    assert!(ok(&r, &["loot", "show"]).contains("gar: 25 gp"));
    // Defense counts the migrated armor.
    ok(&r, &["char", "gar", "set", "fighting-style", "defense"]);
    assert!(fs::read_to_string(save.join("Characters/gar.md"))
        .unwrap()
        .contains("ac: 17\n"));
    // level-up edits the rendered block; char keeps it.
    ok(
        &r,
        &["level-up", "gar", "--milestone", "--reason", "test arc"],
    );
    let out = ok(&r, &["char", "gar", "damage", "3"]);
    assert!(out.contains("HP 25/28"), "{out}");
    let y = fs::read_to_string(save.join("sheets/gar.yaml")).unwrap();
    assert!(y.contains("level: 3"), "{y}");
    assert!(fs::read_to_string(save.join("Characters/gar.md"))
        .unwrap()
        .contains("## 升级记录"));
    // HP transitions carry the campaign's dying condition (fallback here).
    let out = ok(&r, &["char", "gar", "damage", "28"]);
    assert!(out.contains("倒地"), "{out}");
    let party = fs::read_to_string(save.join("combat/party-state.yaml")).unwrap();
    assert!(party.contains("unconscious"), "{party}");
    ok(&r, &["char", "gar", "heal", "5"]);
    let party = fs::read_to_string(save.join("combat/party-state.yaml")).unwrap();
    assert!(!party.contains("unconscious"), "{party}");
    assert!(ok(&r, &["check"]).contains("integrity: OK"));
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn original_item_add_requires_canon_or_a_ledger_entry() {
    let r = root("origitem");
    ok(
        &r,
        &[
            "new",
            "--date",
            "2030-07-01",
            "--scope",
            "2",
            "--ratio",
            "25",
            "--ruleset",
            "2014",
        ],
    );
    let save = r.join("Saves/2030-07-01-01");
    fs::write(
        save.join("Characters/hero.md"),
        "# Hero\n\n```combat yaml\nid: hero\nname: Hero\nkind: pc\nside: party\nlevel: 1\nac: 12\nhp: 10\nprof: 2\nabilities: {str: 14, dex: 12, con: 12, int: 10, wis: 10, cha: 10}\nnotes: \"fighter 1\"\n```\n",
    )
    .unwrap();
    ok(&r, &["char", "hero", "item", "add", "longsword"]);
    let (good, out) = run(&r, &["char", "hero", "item", "add", "vorpal sword"]);
    assert!(
        !good && out.contains("--canon") && out.contains("--original"),
        "{out}"
    );
    ok(
        &r,
        &["char", "hero", "item", "add", "vorpal sword", "--canon"],
    );
    for reason in ["one", "two", "three"] {
        ok(&r, &["xp", "add", "10", "--to", "hero", "--reason", reason]);
    }
    let out = ok(
        &r,
        &[
            "original",
            "add",
            "--type",
            "item",
            "--name",
            "Moonblade",
            "--rarity",
            "uncommon",
            "--hook",
            "player",
        ],
    );
    assert!(out.contains("O-001") && out.contains("玩家钩子"), "{out}");
    ok(
        &r,
        &[
            "char",
            "hero",
            "item",
            "add",
            "Moonblade",
            "--original",
            "O-001",
        ],
    );
    let sheet = fs::read_to_string(save.join("sheets/hero.yaml")).unwrap();
    assert!(sheet.contains("original: O-001"), "{sheet}");
    let rendered = fs::read_to_string(save.join("Characters/hero.md")).unwrap();
    assert!(!rendered.contains("O-001"), "{rendered}");
    let (good, out) = run(
        &r,
        &[
            "char",
            "hero",
            "item",
            "add",
            "Other",
            "--original",
            "O-999",
        ],
    );
    assert!(!good && out.contains("O-999"), "{out}");
    assert!(ok(&r, &["check"]).contains("integrity: OK"));
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn handouts_player_safe_only() {
    let r = root("handout");
    ok(&r, &["new", "--date", "2030-05-06", "--ruleset", "2014"]);
    ok(&r, &["chargen", "set", "adventure", "Made Up Quest"]);
    let save = r.join("Saves/2030-05-06-01");
    // A made-up converted book: two generated images, no book content.
    let book = r.join("Adventures/made-up-quest/.md/Made Up Quest");
    fs::create_dir_all(book.join("img")).unwrap();
    for (n, c) in [("p0003-00", [200u8, 30, 30]), ("p0007-00", [30, 30, 200])] {
        image::RgbImage::from_pixel(40, 20, image::Rgb(c))
            .save(book.join(format!("img/{n}.png")))
            .unwrap();
    }
    fs::write(
        book.join("index.json"),
        r#"{"headings":[{"level":2,"text":"Fake Village","page":3},{"level":2,"text":"Fake Crypt","page":7}],
        "maps":[{"caption":"MAP 1.1: Fake Village (Player Version)","img":"img/p0003-00.png","page":3},
                {"caption":"MAP 1.2: Fake Crypt","img":"img/p0007-00.png","page":7}],"figures":[]}"#,
    )
    .unwrap();
    let out = ok(&r, &["handout", "build"]);
    assert!(
        out.contains("2 images") && out.contains("1 player-safe"),
        "{out}"
    );
    // DM-only maps are refused.
    let (good, out) = run(&r, &["handout", "show", "p0007-00"]);
    assert!(!good && out.contains("DM-only"), "{out}");
    assert!(!save.join("handouts/p0007-00.png").exists());
    assert!(ok(&r, &["handout", "list"]).contains("no handouts"));
    // Player-safe map by search.
    let out = ok(&r, &["handout", "show", "fake", "village"]);
    assert!(out.contains("markdown: ![MAP 1.1"), "{out}");
    assert!(save.join("handouts/p0003-00.png").is_file());
    assert!(ok(&r, &["reveal", "list"]).contains("资料：MAP 1.1"));
    assert!(ok(&r, &["handout", "list"]).contains("p0003-00"));
    // Only a region of the crypt map is player-safe.
    ok(
        &r,
        &[
            "handout",
            "mark",
            "p0007-00",
            "--player",
            "--crop",
            "0,0,0.5,1",
            "--note",
            "entrance only",
        ],
    );
    let (good, out) = run(&r, &["handout", "show", "p0007-00", "--crop", "0,0,1,1"]);
    assert!(!good && out.contains("registered crop"), "{out}");
    ok(&r, &["handout", "show", "p0007-00"]);
    let img = image::open(save.join("handouts/p0007-00-crop.png")).unwrap();
    assert_eq!((img.width(), img.height()), (20, 20));
    // Rebuild keeps the marking.
    ok(&r, &["handout", "build"]);
    assert!(ok(&r, &["handout", "list", "--dm"]).contains("p0007-00 [player]"));
    let log = fs::read_dir(save.join("Sessions"))
        .unwrap()
        .flatten()
        .map(|e| fs::read_to_string(e.path()).unwrap_or_default())
        .collect::<String>();
    assert!(log.contains("资料：MAP 1.1"), "{log}");
    let _ = fs::remove_dir_all(&r);
}

fn run_input(root: &Path, args: &[&str], input: &str) -> (bool, String) {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_talkdnd"))
        .arg("--root")
        .arg(root)
        .args(args)
        .env("TALKDND_NO_PDF2MD", "1")
        .env("TALKDND_COMBAT_SIM", root.join("no-such-combat-sim"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let s =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), s)
}

#[test]
fn guard_secret_known_and_dice_settings() {
    let r = root("guard");
    ok(&r, &["new", "--date", "2030-07-01", "--scope", "0"]);
    let save = r.join("Saves/2030-07-01-01");
    assert!(ok(&r, &["settings"]).contains("骰子显示：开"));
    assert!(!ok(&r, &["settings", "dice", "off"]).contains("开"));
    assert!(ok(&r, &["settings"]).contains("骰子显示：关"));
    let log = fs::read_to_string(save.join("Sessions/2030-07-01-session-00-setup.md")).unwrap();
    assert!(log.contains("骰子显示：关"), "{log}");
    ok(&r, &["scene", "舞厅"]);
    assert!(ok(&r, &["known"]).contains("当前场景：舞厅"));
    ok(&r, &["secret", "add", "Red Mask", "--chapter", "2"]);
    assert!(ok(&r, &["secret", "list"]).contains("Red Mask"));
    let (good, out) = run(&r, &["guard", "The Red Mask waits"]);
    assert!(!good, "guard should exit 1: {out}");
    assert!(out.contains("剧透词：Red Mask"), "{out}");
    let (good, out) = run(&r, &["guard", "A quiet street"]);
    assert!(good && out.contains("clean"), "{out}");
    let (good, out) = run_input(&r, &["guard", "-"], "Meet Red Mask");
    assert!(!good && out.contains("剧透词"), "{out}");
    let (good, out) = run_input(&r, &["guard"], "Meet Red Mask");
    assert!(!good && out.contains("剧透词"), "{out}");
    assert!(ok(&r, &["log", "rolls"]).contains("还没有掷骰记录"));
    ok(&r, &["secret", "remove", "red mask"]);
    assert!(run(&r, &["guard", "The Red Mask waits"]).0);
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn secret_scan_is_read_only_and_reports_coverage_without_content() {
    let r = root("secret-scan");
    ok(&r, &["new", "--date", "2030-09-01", "--scope", "0"]);
    let save = r.join("Saves/2030-09-01-01");
    let notes = save.join("notes.md");
    fs::write(
        &notes,
        "# secrets\n- term: Red Mask\n- 秘密词: 红面具\nA clue about [[Silver Key]].\nplain unmarked narrative\n",
    )
    .unwrap();
    let out = ok(&r, &["secret", "scan", "--from", notes.to_str().unwrap()]);
    assert!(out.contains("显式标记：3 个"), "{out}");
    assert!(
        out.contains("内容行：4 行，有标记 3 行，未标记 1 行"),
        "{out}"
    );
    assert!(out.contains("未标记行：5"), "{out}");
    // No file content in the report: neither marked terms nor unmarked text.
    assert!(!out.contains("plain unmarked narrative"), "{out}");
    assert!(!out.contains("A clue about"), "{out}");
    assert!(!out.contains("Red Mask"), "{out}");
    // Read-only: the source file is byte-identical after scanning.
    let before = fs::read_to_string(&notes).unwrap();
    ok(&r, &["secret", "scan", "--from", notes.to_str().unwrap()]);
    assert_eq!(fs::read_to_string(&notes).unwrap(), before);
    // A comment-only file reports nothing to protect.
    fs::write(save.join("dm-secrets.md"), "# DM 秘密（只给 DM）\n\n").unwrap();
    let out = ok(&r, &["secret", "scan"]);
    assert!(out.contains("没有需要保护的内容"), "{out}");
    // Missing file is a clear error.
    let (good, _) = run(
        &r,
        &[
            "secret",
            "scan",
            "--from",
            save.join("nope.md").to_str().unwrap(),
        ],
    );
    assert!(!good);
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn secret_import_defaults_to_dry_run_and_applies_only_on_flag() {
    let r = root("secret-import");
    ok(&r, &["new", "--date", "2030-09-02", "--scope", "0"]);
    let save = r.join("Saves/2030-09-02-01");
    let terms = r.join("terms.txt");
    fs::write(
        &terms,
        "# DM reviewed\n- term: Red Mask\n红面具\nSilver Key\nRed Mask\n- term:\nx\n",
    )
    .unwrap();
    // Default (no flag) and explicit --dry-run write nothing.
    let cases: &[&[&str]] = &[&[], &["--dry-run"]];
    for flag in cases {
        let mut args = vec!["secret", "import", "--from", terms.to_str().unwrap()];
        args.extend(*flag);
        let out = ok(&r, &args);
        assert!(out.contains("dry-run"), "{out}");
        assert!(out.contains("将新增 3 条"), "{out}");
        assert!(out.contains("跳过 1 条"), "{out}");
        assert!(out.contains("格式错误 2 条"), "{out}");
        assert!(!save.join("secret-terms.yaml").exists(), "{out}");
    }
    // Guard is clean before the import; this also populates the term cache.
    assert!(run(&r, &["guard", "The Red Mask waits"]).0);
    // --apply persists, deduplicates and invalidates the cache.
    let out = ok(
        &r,
        &[
            "secret",
            "import",
            "--from",
            terms.to_str().unwrap(),
            "--apply",
        ],
    );
    assert!(out.contains("已写入 3 条"), "{out}");
    assert!(ok(&r, &["secret", "list"]).contains("红面具"));
    let (good, out) = run(&r, &["guard", "The Red Mask waits"]);
    assert!(
        !good,
        "imported term must be guarded after cache invalidation: {out}"
    );
    // A second apply adds nothing new.
    let out = ok(
        &r,
        &[
            "secret",
            "import",
            "--from",
            terms.to_str().unwrap(),
            "--apply",
        ],
    );
    assert!(
        out.contains("将新增 0 条") && out.contains("存档未改动"),
        "{out}"
    );
    // Revealed terms stay filtered.
    ok(
        &r,
        &["reveal", "add", "Red Mask 已揭示", "--source", "test"],
    );
    assert!(run(&r, &["guard", "The Red Mask waits"]).0);
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn start_warns_on_zero_marker_dm_secrets_and_stays_quiet_on_empty() {
    let r = root("start-zeromarker");
    ok(&r, &["new", "--date", "2030-09-03", "--scope", "0"]);
    let save = r.join("Saves/2030-09-03-01");
    fs::write(save.join("dm-secrets.md"), "整段叙述没有任何显式标记。\n").unwrap();
    let out = ok(&r, &["start"]);
    assert!(out.contains("没有任何可识别的秘密标记"), "{out}");
    assert!(!out.contains("整段叙述"), "{out}");
    // Empty file: no warning.
    fs::write(save.join("dm-secrets.md"), "").unwrap();
    let out = ok(&r, &["start"]);
    assert!(!out.contains("没有任何可识别的秘密标记"), "{out}");
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn adventure_search_returns_pdf_pages_fuzzily() {
    let r = root("advsearch");
    ok(
        &r,
        &[
            "new",
            "--date",
            "2030-08-02",
            "--scope",
            "0",
            "--adventure",
            "Test Book",
        ],
    );
    let book = r.join("Adventures/test-book/.md/Test Book");
    fs::create_dir_all(&book).unwrap();
    fs::write(
        book.join("Test Book.pages.md"),
        "# Test Book\n\n<a id=\"p4\"></a>\n<!-- PDF p.4 -->\n..mown to the hero’s ﬁnal exam-\nple.\n",
    )
    .unwrap();
    let out = ok(&r, &["adventure", "search", "known"]);
    assert!(out.contains("p.4:"), "{out}");
    let out = ok(&r, &["adventure", "search", "hero's final example"]);
    assert!(out.contains("p.4:") && out.contains("example"), "{out}");
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn adventure_section_refuses_ahead_and_logs_with_reason() {
    let r = root("adventure");
    ok(
        &r,
        &[
            "new",
            "--date",
            "2030-08-01",
            "--scope",
            "0",
            "--adventure",
            "Test Book",
        ],
    );
    let save = r.join("Saves/2030-08-01-01");
    fs::write(
        save.join("progress.yaml"),
        "version: 1\ntrack:\n  - {name: First Job, level: 1}\n  - {name: Second Job, level: 3}\n",
    )
    .unwrap();
    let book = r.join("Adventures/test-book/.md/Test Book");
    fs::create_dir_all(&book).unwrap();
    fs::write(
        book.join("Test Book.md"),
        "# Test Book\n\nintro\n\n## Chapter 1: First Job\n\nfirst body\n\n## Chapter 2: Second Job\n\nsecond body\n\n## DM Notes\n\nA secret [[Red Mask]]\n",
    )
    .unwrap();
    let list = ok(&r, &["adventure", "section", "--list"]);
    assert!(
        list.contains("Chapter 2: Second Job") && !list.contains("second body"),
        "{list}"
    );
    let (good, out) = run(&r, &["adventure", "section", "Second Job"]);
    assert!(!good && out.contains("--reason"), "{out}");
    let (good, out) = run(
        &r,
        &[
            "adventure",
            "section",
            "Second Job",
            "--reason",
            "player skipped ahead",
        ],
    );
    assert!(
        good && out.contains("second body") && out.contains("超前阅读"),
        "{out}"
    );
    let log = fs::read_to_string(save.join("Sessions/2030-08-01-session-00-setup.md")).unwrap();
    assert!(
        log.contains("超前阅读") && log.contains("player skipped ahead"),
        "{log}"
    );
    let (good, out) = run(&r, &["adventure", "section", "First Job"]);
    assert!(
        good && out.contains("first body") && !out.contains("second body"),
        "{out}"
    );
    let _ = fs::remove_dir_all(&r);
}

/// Every entry under `dir`: relative path → `Some(bytes)` for a file and
/// `None` for a directory. Empty directories are part of the map too, so a
/// command that creates one is caught as well as one that creates a file.
fn tree(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn walk(dir: &Path, base: &Path, out: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for e in fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            let rel = p.strip_prefix(base).unwrap().to_path_buf();
            if p.is_dir() {
                out.insert(rel, None);
                walk(&p, base, out);
            } else {
                out.insert(rel, Some(fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// Compare two save trees by entry: names only in the failure message, so a
/// byte difference stays readable.
fn assert_same_tree(
    before: &BTreeMap<PathBuf, Option<Vec<u8>>>,
    after: &BTreeMap<PathBuf, Option<Vec<u8>>>,
    what: &str,
) {
    let mut changed: Vec<String> = Vec::new();
    for (path, entry) in before {
        match after.get(path) {
            Some(other) if other == entry => {}
            Some(_) => changed.push(format!("{} (changed)", path.display())),
            None => changed.push(format!("{} (removed)", path.display())),
        }
    }
    for path in after.keys() {
        if !before.contains_key(path) {
            changed.push(format!("{} (new)", path.display()));
        }
    }
    assert!(changed.is_empty(), "{what}: {changed:?}");
}

/// Pin the reconciliation baseline `date:` to a fixed old minute and return
/// the exact manifest text. The integrity audit rewrites that date to the
/// current minute whenever it runs at all, so any command that reaches
/// `audit::after_command` changes these bytes deterministically — no waiting
/// for a clock tick, no cross-minute flake.
fn pin_baseline(manifest: &Path) -> String {
    let text = fs::read_to_string(manifest).unwrap();
    let seeded: String = text
        .split_inclusive('\n')
        .map(|line| match line.starts_with("  date: ") {
            true => "  date: 2000-01-01 00:00\n",
            false => line,
        })
        .collect();
    assert_ne!(
        seeded, text,
        "a clean save carries a reconciliation baseline date to pin"
    );
    assert_eq!(
        seeded.matches("  date: 2000-01-01 00:00").count(),
        1,
        "exactly one baseline date is replaced:\n{seeded}"
    );
    fs::write(manifest, &seeded).unwrap();
    seeded
}

// TASK-0142 regression, deterministic: `known`, `snapshot diff`,
// `adventure search`, `adventure index show` and `adventure index search`
// only read the save, so none of them may reach the integrity audit.
// `adventure index build` is NOT read-only — `--book` may name a folder
// inside the save and `build_one` writes `structured.json` there — so it
// stays tracked, and `adventure section` stays tracked because reading ahead
// of progress with `--reason` appends to the session log.
#[test]
fn read_only_commands_never_touch_the_integrity_baseline() {
    let r = root("read-only-audit");
    ok(
        &r,
        &[
            "new",
            "--date",
            "2030-08-02",
            "--scope",
            "0",
            "--adventure",
            "Test Book",
        ],
    );
    let save = r.join("Saves/2030-08-02-01");
    // A two-chapter track so `adventure section` can refuse a later chapter.
    fs::write(
        save.join("progress.yaml"),
        "version: 1\ntrack:\n  - {name: First Job, level: 1}\n  - {name: Second Job, level: 3}\n",
    )
    .unwrap();
    let book = r.join("Adventures/test-book/.md/Test Book");
    fs::create_dir_all(&book).unwrap();
    fs::write(
        book.join("Test Book.pages.md"),
        "# Test Book\n\n<a id=\"p1\"></a>\n<!-- PDF p.1 -->\nintro\n\n\
         <a id=\"p2\"></a>\n<!-- PDF p.2 -->\n## Chapter 1: First Job\n\nfirst body\n\n\
         <a id=\"p3\"></a>\n<!-- PDF p.3 -->\n## Chapter 2: Second Job\n\nsecond body\n\n\
         <a id=\"p4\"></a>\n<!-- PDF p.4 -->\n..mown to the hero’s ﬁnal exam-\nple.\n",
    )
    .unwrap();
    fs::write(
        book.join("index.json"),
        "{\"headings\":[{\"level\":1,\"text\":\"Test Book\",\"page\":1},\
         {\"level\":2,\"text\":\"Chapter 1: First Job\",\"page\":2},\
         {\"level\":2,\"text\":\"Chapter 2: Second Job\",\"page\":3}],\
         \"chapters\":[{\"title\":\"Chapter 1: First Job\",\"page\":2}]}",
    )
    .unwrap();
    let book_arg = book.to_string_lossy().to_string();
    // The structural index lives in the book folder, outside the save; build
    // it once so `index show` has real input, then take two checkpoints so
    // `snapshot diff` compares two real checkpoints.
    ok(&r, &["adventure", "index", "build", "--book", &book_arg]);
    ok(&r, &["checkpoint", "snapshot", "--reason", "one"]);
    ok(&r, &["checkpoint", "snapshot", "--reason", "two"]);
    let listed: serde_json::Value =
        serde_json::from_str(&ok(&r, &["checkpoint", "list", "--json"])).unwrap();
    let ids: Vec<String> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids.len(), 2, "two checkpoints to diff: {ids:?}");
    // Accept the hand-written progress.yaml so the save is clean. A dirty save
    // never refreshes its baseline, and the regression would not be
    // deterministic.
    ok(&r, &["integrity", "accept", "--reason", "test setup"]);
    let manifest = save.join("integrity.yaml");

    // `adventure index build` is not read-only and stays tracked: `--book` may
    // name a folder inside the save, and `build_one` writes `structured.json`
    // there. This book folder lives outside the save, so the observable proof
    // of the tracked branch is the audit side effect: the pinned baseline date
    // is rewritten, while the save's own files stay put.
    fs::remove_file(book.join("structured.json")).unwrap();
    pin_baseline(&manifest);
    let before = tree(&save);
    let out = ok(&r, &["adventure", "index", "build", "--book", &book_arg]);
    assert!(
        book.join("structured.json").is_file(),
        "index build writes the book's structured.json: {out}"
    );
    // The book folder is outside the save, so the only save entry that may
    // change is the manifest the tracked audit rewrites.
    let after = tree(&save);
    assert_eq!(
        after.len(),
        before.len(),
        "index build must not add or remove save entries"
    );
    for (path, entry) in &before {
        if path == Path::new("integrity.yaml") {
            continue;
        }
        assert_eq!(
            after.get(path),
            Some(entry),
            "index build changed {}",
            path.display()
        );
    }
    assert!(
        !fs::read_to_string(&manifest)
            .unwrap()
            .contains("2000-01-01 00:00"),
        "index build stays tracked: the audit rewrote the baseline date"
    );

    // Everything below is genuinely read-only: pin the date again and require
    // the whole save tree — file bytes, directories and the absence of new
    // entries — to survive every command, twice.
    let seeded = pin_baseline(&manifest);
    let before = tree(&save);
    for _ in 0..2 {
        assert!(ok(&r, &["known"]).contains("当前章节"));
        let diff = ok(&r, &["snapshot", "diff", &ids[0], &ids[1]]);
        assert!(diff.contains("snapshot diff"), "{diff}");
        let search = ok(&r, &["adventure", "search", "known"]);
        assert!(
            search.contains("p.4:"),
            "search reads the paged book: {search}"
        );
        let index = ok(&r, &["adventure", "index", "show", &book_arg]);
        assert!(index.contains("Chapter 1: First Job"), "{index}");
        let labels = ok(
            &r,
            &["adventure", "index", "search", &book_arg, "First Job"],
        );
        assert!(
            labels.contains("[章]") && labels.contains("First Job"),
            "index search reads the structured index: {labels}"
        );
    }
    assert_same_tree(
        &before,
        &tree(&save),
        "read-only commands must not change or create any save entry",
    );
    assert_eq!(
        fs::read_to_string(&manifest).unwrap(),
        seeded,
        "read-only commands must not rewrite the integrity baseline date"
    );

    // `adventure section` stays tracked: an ahead-of-progress read with
    // --reason appends to the session log, and the audit still runs after it.
    let log = save.join("Sessions/2030-08-02-session-00-setup.md");
    let log_before = fs::read_to_string(&log).unwrap();
    let out = ok(
        &r,
        &[
            "adventure",
            "section",
            "Second Job",
            "--reason",
            "player skipped ahead",
        ],
    );
    assert!(
        out.contains("second body") && out.contains("超前阅读"),
        "{out}"
    );
    let log_after = fs::read_to_string(&log).unwrap();
    assert_ne!(
        log_before, log_after,
        "section must append the ahead-of-progress read to the session log"
    );
    assert!(log_after.contains("player skipped ahead"), "{log_after}");
    assert!(
        !fs::read_to_string(&manifest)
            .unwrap()
            .contains("2000-01-01 00:00"),
        "section is still a tracked command: the audit rewrote the baseline date"
    );

    // Negative case: a save whose manifest disagrees with its files (a hand
    // edit) must stay untouched — a read-only command may not "repair" the
    // baseline, record fingerprints or rewrite the edited file.
    let meta = save.join("save-meta.yaml");
    let dirty = fs::read_to_string(&meta).unwrap() + "# hand edit\n";
    fs::write(&meta, &dirty).unwrap();
    let manifest_before = fs::read_to_string(&manifest).unwrap();
    let before = tree(&save);
    assert!(ok(&r, &["known"]).contains("当前章节"));
    let diff = ok(&r, &["snapshot", "diff", &ids[0], &ids[1]]);
    assert!(diff.contains("snapshot diff"), "{diff}");
    assert_same_tree(
        &before,
        &tree(&save),
        "read-only commands must not touch a save with a hand-edited file",
    );
    assert_eq!(
        fs::read_to_string(&meta).unwrap(),
        dirty,
        "the hand edit stays"
    );
    assert_eq!(
        fs::read_to_string(&manifest).unwrap(),
        manifest_before,
        "a read-only command must not rewrite a dirty save's baseline"
    );

    // Negative case: a save without any manifest must not gain one. Only
    // `known` and `snapshot diff` are covered here; the other read-only forms
    // share the same tracked-branch decision.
    fs::remove_file(&manifest).unwrap();
    let before = tree(&save);
    assert!(ok(&r, &["known"]).contains("当前章节"));
    let diff = ok(&r, &["snapshot", "diff", &ids[0], &ids[1]]);
    assert!(diff.contains("snapshot diff"), "{diff}");
    assert!(
        !manifest.exists(),
        "read-only commands created integrity.yaml on a save without a manifest"
    );
    assert_same_tree(
        &before,
        &tree(&save),
        "read-only commands must not touch a save without an integrity manifest",
    );
    let _ = fs::remove_dir_all(&r);
}

// TASK-0057 (P00a): the nine new command groups land their CLI surface with
// stubs only. Help text follows LetsPlay/docs/campaign-continuity.md §5.
#[test]
fn scaffold_groups_help_lists_the_contract_surface() {
    let r = root("scaffold-help");
    let cases: &[(&[&str], &str)] = &[
        (&["checkpoint", "--help"], "snapshot list show restore TEXT"),
        (&["checkpoint", "snapshot", "--help"], "--reason --json"),
        (&["checkpoint", "list", "--help"], "--json"),
        (&["checkpoint", "show", "--help"], "ID --json"),
        (&["checkpoint", "restore", "--help"], "ID --yes --json"),
        (&["snapshot", "--help"], "diff"),
        (&["snapshot", "diff", "--help"], "ID_A ID_B"),
        (&["memory", "--help"], "add list remove"),
        (&["memory", "add", "--help"], "TEXT --source --tag"),
        (&["memory", "list", "--help"], "--tag --all"),
        (&["memory", "remove", "--help"], "ID"),
        (&["settings", "style", "--help"], "show set"),
        (
            &["settings", "style", "set", "--help"],
            "FIELD VALUE --reason",
        ),
        (&["entity", "--help"], "add list show rename retire"),
        (
            &["entity", "add", "--help"],
            "--type --name --alias --first-seen --dm-only",
        ),
        (&["entity", "list", "--help"], "--type --all"),
        (&["entity", "show", "--help"], "ID"),
        (&["entity", "rename", "--help"], "ID NAME"),
        (&["entity", "retire", "--help"], "ID"),
        (&["relation", "--help"], "add list end show context"),
        (
            &["relation", "add", "--help"],
            "--type --from --to --since --source --note --dm-only",
        ),
        (&["relation", "list", "--help"], "--entity --at --all"),
        (&["relation", "end", "--help"], "ID --at --note"),
        (&["relation", "show", "--help"], "ID"),
        (&["relation", "context", "--help"], "ENTITY"),
        (&["time", "--help"], "show enable disable set advance event"),
        (&["time", "set", "--help"], "--date --phase"),
        (&["time", "advance", "--help"], "--days --hours"),
        (&["time", "event", "--help"], "add list done skip"),
        (
            &["time", "event", "add", "--help"],
            "--due --title --dm-only --note",
        ),
        (&["adventure", "index", "--help"], "build show search"),
        (&["adventure", "index", "build", "--help"], "--book"),
        (&["adventure", "index", "show", "--help"], "BOOK"),
        (&["adventure", "index", "search", "--help"], "BOOK QUERY"),
        (&["oracle", "--help"], "yes-no event meaning"),
        (&["oracle", "yes-no", "--help"], "QUESTION"),
        (&["oracle", "event", "--help"], "--focus"),
        (&["oracle", "meaning", "--help"], "--chaos"),
    ];
    for &(args, needles) in cases {
        let out = ok(&r, args);
        for n in needles.split(' ') {
            assert!(out.contains(n), "{args:?} is missing {n}:\n{out}");
        }
    }
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn checkpoint_text_still_appends_a_section() {
    let r = root("checkpoint-text");
    ok(&r, &["new", "--date", "2030-01-02"]);
    let log_path = r.join("Saves/2030-01-02-01/Sessions/2030-01-02-session-00-setup.md");
    let out = ok(&r, &["checkpoint", "第 3 天傍晚，队伍在酒馆休整"]);
    assert!(out.contains("checkpoint appended to"), "{out}");
    let log = fs::read_to_string(&log_path).unwrap();
    assert!(log.contains("## 存档点"), "{log}");
    assert!(log.contains("第 3 天傍晚，队伍在酒馆休整"), "{log}");
    // Text whose first word is a subcommand name needs `--` (or stdin).
    ok(&r, &["checkpoint", "--", "list", "the", "gear"]);
    let log = fs::read_to_string(&log_path).unwrap();
    assert!(log.contains("list the gear"), "{log}");
    // The same text on stdin still works.
    let (good, out) = run_in(&r, &["checkpoint"], "snapshot before the long rest\n");
    assert!(good, "{out}");
    let log = fs::read_to_string(&log_path).unwrap();
    assert!(log.contains("snapshot before the long rest"), "{log}");
    // Empty stdin is still refused.
    let (good, out) = run_in(&r, &["checkpoint"], "");
    assert!(!good && out.contains("checkpoint text is empty"), "{out}");
    // A bare subcommand name is the subcommand, not checkpoint text:
    // `checkpoint list` works (TASK-0059) and this save has no checkpoints.
    let (good, out) = run(&r, &["checkpoint", "list"]);
    assert!(good, "{out}");
    assert!(out.contains("还没有检查点"), "{out}");
    let _ = fs::remove_dir_all(&r);
}

// ---- TASK-0068: tool proficiency checks (Issue #130) ----

/// Hand-written sheet whose combat block mirrors a level-2 rogue:
/// dex 14 (+2), wis 17 (+3), prof 2. `structured` controls whether
/// `sheets/<id>.yaml` exists and which tools it lists.
fn write_tool_sheet(save: &Path, id: &str, structured: bool) {
    fs::write(
        save.join(format!("Characters/{id}.md")),
        format!("# {id}——角色卡\n\n## 战斗数据块（combat-sim）\n\n```combat yaml\nid: {id}\nname: {id}\nkind: pc\nside: party\nsize: medium\nlevel: 2\nac: 12\nhp: 18\nspeed: {{walk: 30}}\nprof: 2\nabilities: {{str: 10, dex: 14, con: 12, int: 10, wis: 17, cha: 10}}\nsaves: {{}}\nskills: {{stealth: 6}}\nattacks: []\nnotes: \"rogue 2\"\n```\n"),
    )
    .unwrap();
    if structured {
        fs::create_dir_all(save.join("sheets")).unwrap();
        fs::write(
            save.join(format!("sheets/{id}.yaml")),
            "version: 1\ntools: [\"thieves\' tools\", dice set]\n",
        )
        .unwrap();
    }
}

fn tool_save(name: &str) -> (PathBuf, PathBuf) {
    let r = root(name);
    ok(&r, &["new", "--date", "2030-08-01", "--ruleset", "2024"]);
    let save = r.join("Saves/2030-08-01-01");
    fs::create_dir_all(save.join("Characters")).unwrap();
    write_tool_sheet(&save, "rina", true);
    // No structured file: nothing is proficient, whatever the prose says.
    write_tool_sheet(&save, "pla", false);
    ok(
        &r,
        &["integrity", "accept", "--reason", "tool check test sheets"],
    );
    (r, save)
}

/// Total of the d20 test in a `talkdnd check` line (`…: 1d20(9)+4=13 vs DC 15 …`).
fn roll_total(out: &str) -> i32 {
    let expr = out.split_once(": ").unwrap().1;
    let seg = expr.split(" vs ").next().unwrap();
    seg.rsplit('=').next().unwrap().trim().parse().unwrap()
}

#[test]
fn tool_checks_read_proficiency_from_structured_sheet() {
    let (r, save) = tool_save("tool-prof");
    // Proficient: dex +2 plus prof +2 -> +4; the same seed rolls the same d20,
    // so the non-proficient character's total is exactly the PB lower.
    let prof = ok(
        &r,
        &[
            "--seed",
            "7",
            "check",
            "rina",
            "tool:thieves-tools",
            "--ability",
            "dex",
            "--dc",
            "15",
        ],
    );
    assert!(
        prof.contains("thieves-tools (dex, proficient) check"),
        "{prof}"
    );
    assert!(prof.contains("vs DC 15"), "{prof}");
    let not_prof = ok(
        &r,
        &[
            "--seed",
            "7",
            "check",
            "pla",
            "tool:thieves-tools",
            "--ability",
            "dex",
            "--dc",
            "15",
        ],
    );
    assert!(
        not_prof.contains("thieves-tools (dex) check, not proficient (no proficiency bonus added)"),
        "{not_prof}"
    );
    assert_eq!(
        roll_total(&prof) - roll_total(&not_prof),
        2,
        "proficient adds exactly the PB: {prof} | {not_prof}"
    );
    // A well-formed tool the sheet never lists rolls anyway and says so.
    let unknown = ok(
        &r,
        &[
            "--seed",
            "7",
            "check",
            "rina",
            "tool:smith-tools",
            "--ability",
            "dex",
        ],
    );
    assert!(
        unknown.contains("not proficient (no proficiency bonus added)"),
        "{unknown}"
    );
    assert_eq!(
        roll_total(&unknown),
        roll_total(&not_prof),
        "unknown tool = no PB"
    );
    // Session log carries the check line with the proficiency verdict.
    let log = fs::read_to_string(save.join("Sessions/2030-08-01-session-00-setup.md")).unwrap();
    assert!(log.contains("检定"), "{log}");
    assert!(
        log.contains("thieves-tools (dex, proficient) check"),
        "{log}"
    );
    let rolls = fs::read_to_string(save.join("rolls.log")).unwrap();
    assert!(rolls.contains("thieves-tools"), "{rolls}");
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn tool_names_normalize_case_space_and_alias() {
    let (r, _save) = tool_save("tool-norm");
    // Sheet lists "thieves\' tools" and "dice set"; every spelling matches.
    for form in [
        "thieves\' tools",
        "THIEVES TOOLS",
        "Thieves-Tools",
        "thiefs tools",
    ] {
        let base = ok(
            &r,
            &[
                "--seed",
                "7",
                "check",
                "rina",
                "tool:thieves-tools",
                "--ability",
                "dex",
            ],
        );
        let out = ok(
            &r,
            &[
                "--seed",
                "7",
                "check",
                "rina",
                &format!("tool:{form}"),
                "--ability",
                "DEXTERITY",
            ],
        );
        assert!(out.contains("proficient) check"), "{form}: {out}");
        assert_eq!(roll_total(&out), roll_total(&base), "{form}");
    }
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn tool_check_arguments_are_strict() {
    let (r, _save) = tool_save("tool-strict");
    // --ability is mandatory for tool checks.
    let (good, out) = run(&r, &["check", "rina", "tool:thieves-tools"]);
    assert!(!good && out.contains("--ability"), "{out}");
    // …and must be a real ability.
    let (good, out) = run(
        &r,
        &["check", "rina", "tool:thieves-tools", "--ability", "ego"],
    );
    assert!(!good && out.contains("unknown ability `ego`"), "{out}");
    // Empty tool names are malformed.
    let (good, out) = run(&r, &["check", "rina", "tool:", "--ability", "dex"]);
    assert!(!good && out.contains("empty tool name"), "{out}");
    // --ability belongs to tool checks only.
    let (good, out) = run(&r, &["check", "rina", "stealth", "--ability", "dex"]);
    assert!(
        !good && out.contains("--ability only applies to tool:"),
        "{out}"
    );
    let (good, out) = run(&r, &["check", "rina", "save:con", "--ability", "dex"]);
    assert!(
        !good && out.contains("--ability only applies to tool:"),
        "{out}"
    );
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn tool_check_adv_dis_extra_dc_and_log() {
    let (r, save) = tool_save("tool-modes");
    let adv = ok(
        &r,
        &[
            "--seed",
            "3",
            "check",
            "rina",
            "tool:dice set",
            "--ability",
            "dex",
            "--adv",
            "--dc",
            "10",
        ],
    );
    assert!(adv.contains("adv→"), "{adv}");
    assert!(adv.contains("PASS") || adv.contains("FAIL"), "{adv}");
    let dis = ok(
        &r,
        &[
            "--seed",
            "3",
            "check",
            "rina",
            "tool:dice set",
            "--ability",
            "dex",
            "--dis",
        ],
    );
    assert!(dis.contains("dis→"), "{dis}");
    let extra = ok(
        &r,
        &[
            "--seed",
            "3",
            "check",
            "rina",
            "tool:dice set",
            "--ability",
            "dex",
            "--extra",
            "+2",
        ],
    );
    assert!(
        extra.contains("+4+2"),
        "proficient +4 then extra +2: {extra}"
    );
    let dice_extra = ok(
        &r,
        &[
            "--seed",
            "3",
            "check",
            "rina",
            "tool:dice set",
            "--ability",
            "dex",
            "--extra",
            "1d4",
        ],
    );
    assert!(dice_extra.contains("; extra 1d4"), "{dice_extra}");
    let not_prof = ok(
        &r,
        &[
            "--seed",
            "3",
            "check",
            "pla",
            "tool:dice set",
            "--ability",
            "dex",
            "--extra",
            "+2",
        ],
    );
    assert!(
        not_prof.contains("+2+2"),
        "bare dex +2 then extra +2: {not_prof}"
    );
    assert!(not_prof.contains("not proficient"), "{not_prof}");
    // The roll log keeps the same shape as other checks.
    let rolls = fs::read_to_string(save.join("rolls.log")).unwrap();
    assert!(
        rolls.contains("dice set (dex, proficient) check"),
        "{rolls}"
    );
    assert!(
        rolls.contains("dice set (dex) check, not proficient"),
        "{rolls}"
    );
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn attribute_skill_save_checks_are_unchanged() {
    let (r, _save) = tool_save("tool-regress");
    // Untrained skill: bare wis +3.
    let out = ok(
        &r,
        &["--seed", "11", "check", "rina", "perception", "--dc", "15"],
    );
    assert!(out.contains("perception (wis) check"), "{out}");
    assert!(out.contains("+3="), "{out}");
    // Trained skill from the combat block.
    let out = ok(&r, &["--seed", "11", "check", "rina", "stealth"]);
    assert!(
        out.contains("stealth (dex) check") && out.contains("+6="),
        "{out}"
    );
    // Saves and abilities keep their labels.
    let out = ok(&r, &["--seed", "11", "check", "rina", "save:wis"]);
    assert!(
        out.contains("wis saving throw") && out.contains("+3="),
        "{out}"
    );
    let out = ok(&r, &["--seed", "11", "check", "rina", "dex"]);
    assert!(out.contains("dex check") && out.contains("+2="), "{out}");
    let _ = fs::remove_dir_all(&r);
}

// ---------------------------------------------------------------------------
// v1.6 T3 (TASK-0124): the spell commands at the CLI boundary — exit codes,
// the read-only view and the stable JSON flag (docs/SPELLCASTING.md §4.3).
// ---------------------------------------------------------------------------

#[test]
fn spells_command_surface_and_exit_codes() {
    let r = root("spells-cli");
    let out = ok(&r, &["new", "--date", "2030-05-01"]);
    assert!(out.contains("Saves/2030-05-01-01"));
    let steps: Vec<Vec<&str>> = vec![
        vec!["chargen", "set", "ruleset", "2014"],
        vec!["chargen", "set", "species", "human"],
        vec!["chargen", "set", "class", "cleric"],
        vec!["chargen", "set", "level", "1"],
        vec!["chargen", "set", "background", "acolyte"],
        vec!["chargen", "array"],
        vec![
            "chargen", "assign", "str=13", "dex=12", "con=15", "int=10", "wis=14", "cha=8",
        ],
        vec!["chargen", "set", "skills", "medicine,persuasion"],
        vec!["chargen", "set", "subclass", "life"],
        vec!["chargen", "set", "spells", "guidance,bless,cure-wounds"],
        vec!["chargen", "set", "name", "Bruni"],
    ];
    for a in &steps {
        ok(&r, a);
    }
    ok(&r, &["chargen", "sheet"]);
    ok(&r, &["chargen", "confirm"]);

    // AC-1: the view is read-only; --json sits on the subcommand itself.
    let save = r.join("Saves/2030-05-01-01");
    let sheet = fs::read_to_string(save.join("sheets/bruni.yaml")).unwrap();
    let text = ok(&r, &["char", "bruni", "spells"]);
    assert!(text.contains("mode=prepared"), "{text}");
    assert!(text.contains("戏法"), "{text}");
    let json = ok(&r, &["char", "bruni", "spells", "--json"]);
    let v: serde_json::Value = serde_json::from_str(json.trim()).expect("json output");
    assert_eq!(v["mode"], "prepared");
    assert!(v["cantrips"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c == "guidance"));
    // Read-only: the stored yaml is byte-identical after both views.
    assert_eq!(
        sheet,
        fs::read_to_string(save.join("sheets/bruni.yaml")).unwrap()
    );

    // Unknown character and unknown spell fail with exit 1.
    let (good, _) = run(&r, &["char", "nobody", "spells"]);
    assert!(!good);
    let (good, _) = run(&r, &["char", "bruni", "prepare", "fireball"]);
    assert!(!good);

    // prepare / unprepare round trip; duplicate prepare stays exit 0.
    ok(&r, &["char", "bruni", "unprepare", "bless"]);
    ok(&r, &["char", "bruni", "unprepare", "bless"]);
    ok(&r, &["char", "bruni", "prepare", "bless"]);
    ok(&r, &["char", "bruni", "prepare", "bless"]);

    // sync --dry-run does not change the sheet; sync does.
    ok(&r, &["char", "bruni", "unprepare", "bless"]);
    let before = fs::read_to_string(save.join("sheets/bruni.yaml")).unwrap();
    let dry = ok(&r, &["char", "bruni", "spells", "sync", "--dry-run"]);
    assert!(dry.contains("[dry-run]"), "{dry}");
    assert_eq!(
        before,
        fs::read_to_string(save.join("sheets/bruni.yaml")).unwrap()
    );
    ok(&r, &["char", "bruni", "prepare", "bless"]);
    ok(&r, &["char", "bruni", "spells", "sync"]);
    let after = fs::read_to_string(save.join("sheets/bruni.yaml")).unwrap();
    assert!(after.contains("ref: bless"), "{after}");
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn non_caster_gets_a_clear_error() {
    let r = root("spells-noncaster");
    ok(&r, &["new", "--date", "2030-05-02"]);
    let steps: Vec<Vec<&str>> = vec![
        vec!["chargen", "set", "ruleset", "2014"],
        vec!["chargen", "set", "species", "human"],
        vec!["chargen", "set", "class", "fighter"],
        vec!["chargen", "set", "level", "1"],
        vec!["chargen", "set", "background", "soldier"],
        vec!["chargen", "set", "fighting-style", "defense"],
        vec!["chargen", "array"],
        vec![
            "chargen", "assign", "str=15", "dex=14", "con=13", "int=12", "wis=10", "cha=8",
        ],
        vec!["chargen", "set", "name", "Rex"],
    ];
    for a in &steps {
        ok(&r, a);
    }
    ok(&r, &["chargen", "sheet"]);
    ok(&r, &["chargen", "confirm"]);
    let (good, out) = run(&r, &["char", "rex", "spells"]);
    assert!(!good);
    assert!(out.contains("不是施法职业"), "{out}");
    let (good, out) = run(&r, &["char", "rex", "prepare", "bless"]);
    assert!(!good);
    assert!(out.contains("不是施法职业"), "{out}");
    let _ = fs::remove_dir_all(&r);
}

// ---------------------------------------------------------------------------
// #330: the schema 10→11 identity migration at the real binary boundary.
// Synthetic fixtures only (no real saves, books or secrets).
// ---------------------------------------------------------------------------

const CARD_330: &str = "# Fixture\n\n```combat yaml\nid: fixture\nname: Fixture\n```\n\nDM note\n";
const SHEET_330: &str = "# DM note\nversion: 1\nid: fixture\nname: Fixture\nfile: Characters/Fixture.md\nruleset: \"2024\"\ncustom: {old: [4, 8], present: true}\n";

/// A minimal synthetic save used only by `migrate` (`schema` 9 or 10).
fn save_330(r: &Path, schema: u32, ruleset: &str) -> PathBuf {
    let save = r.join("Saves/2030-01-01-01");
    for dir in ["Characters", "sheets", "advancement", "combat", "Sessions"] {
        fs::create_dir_all(save.join(dir)).unwrap();
    }
    fs::write(
        save.join("combat/campaign.yaml"),
        format!("name: fixture\nruleset: \"{ruleset}\"\nparty: [fixture]\nstate_dir: .\n"),
    )
    .unwrap();
    fs::write(
        save.join("progress.yaml"),
        "version: 1\nxp:\n  fixture: 0\npurses:\n  fixture:\n    cp: 0\n",
    )
    .unwrap();
    fs::write(save.join("integrity.yaml"), "version: 1\nfiles: {}\n").unwrap();
    fs::write(
        save.join("save-meta.yaml"),
        format!("schema: {schema}\ntool: talkdnd\n"),
    )
    .unwrap();
    fs::write(save.join("Characters/Fixture.md"), CARD_330).unwrap();
    fs::write(save.join("sheets/fixture.yaml"), SHEET_330).unwrap();
    fs::write(
        save.join("Sessions/2030-01-01-session-00-setup.md"),
        "# live log\n",
    )
    .unwrap();
    save
}

/// The exact `PATH=DIGEST` pairs from a `migrate --dry-run` review block.
fn confirm_pairs(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|line| line.trim().strip_prefix("--confirm-binding "))
        .map(str::to_string)
        .collect()
}

/// #344 admission, observed the same way the migration's pre-write gate does:
/// the success branch only runs where the real environment is admitted.
fn admitted_330(save: &Path, root: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        use talkdnd::advancement_admission::{inspect, Admission, ApprovedRoots};
        let saves_root = root.join("Saves");
        let backups_root = saves_root.join("advancement-backups-probe");
        let inspected = if backups_root.is_dir() {
            &backups_root
        } else {
            &saves_root
        };
        let roots = ApprovedRoots {
            saves: &saves_root,
            backups: &saves_root,
            synchronized: &[],
        };
        matches!(inspect(save, inspected, &roots), Admission::Admitted)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (save, root);
        false
    }
}

#[test]
fn confirmed_schema10_migration_cli_is_admitted_or_fails_closed() {
    let r = root("cli-330-admit");
    let save = save_330(&r, 10, "5.5e-srd");
    let dry = ok(&r, &["migrate", "--dry-run"]);
    let pairs = confirm_pairs(&dry);
    assert_eq!(pairs.len(), 2, "card + sheet must be confirmed: {dry}");

    let mut args = vec!["migrate".to_string()];
    for pair in &pairs {
        args.push("--confirm-binding".to_string());
        args.push(pair.clone());
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    if !admitted_330(&save, &r) {
        // Not the admitted local-ext4 environment: the binary must refuse and
        // write nothing. This is a real assertion, not a skipped success.
        let before = tree(&save);
        let out = ok(&r, &args);
        assert!(out.contains("准入"), "expected a #344 refusal: {out}");
        assert!(
            !save.join("advancement/fixture.yaml").exists(),
            "no identity write: {out}"
        );
        let meta = fs::read_to_string(save.join("save-meta.yaml")).unwrap();
        assert!(meta.contains("schema: 10"), "{meta}");
        assert_same_tree(
            &before,
            &tree(&save),
            "an unadmitted confirmed migration must write nothing",
        );
        let _ = fs::remove_dir_all(&r);
        return;
    }

    // Admitted (CI Linux ext4): the real binary completes 10→11.
    let out = ok(&r, &args);
    assert!(
        out.contains("schema 10 → 11") || out.contains("已绑定成长身份"),
        "{out}"
    );
    let meta = fs::read_to_string(save.join("save-meta.yaml")).unwrap();
    assert!(meta.contains("schema: 11"), "{meta}");
    let sidecar = fs::read_to_string(save.join("advancement/fixture.yaml")).unwrap();
    assert!(
        sidecar.contains("version: 1") && sidecar.contains("history: unknown"),
        "{sidecar}"
    );
    assert_eq!(
        fs::read(save.join("Characters/Fixture.md")).unwrap(),
        CARD_330.as_bytes(),
        "a structured carrier leaves the reviewed card untouched"
    );
    let sheet = fs::read(save.join("sheets/fixture.yaml")).unwrap();
    assert!(
        sheet.starts_with(SHEET_330.as_bytes()),
        "the reviewed preimage is preserved"
    );

    // Same normal CLI rerun: no second enrollment and no second log write.
    let log = save.join("Sessions/2030-01-01-session-00-setup.md");
    let campaign = fs::read(save.join("combat/campaign.yaml")).unwrap();
    let snapshot = (
        meta,
        sidecar,
        fs::read(save.join("Characters/Fixture.md")).unwrap(),
        fs::read(save.join("sheets/fixture.yaml")).unwrap(),
        fs::read(&log).unwrap(),
    );
    let again = ok(&r, &["migrate"]);
    assert!(
        again.contains("无需迁移") || again.contains("成长身份未完成"),
        "{again}"
    );
    assert_eq!(
        fs::read_to_string(save.join("save-meta.yaml")).unwrap(),
        snapshot.0
    );
    assert_eq!(
        fs::read_to_string(save.join("advancement/fixture.yaml")).unwrap(),
        snapshot.1
    );
    assert_eq!(
        fs::read(save.join("Characters/Fixture.md")).unwrap(),
        snapshot.2
    );
    assert_eq!(
        fs::read(save.join("sheets/fixture.yaml")).unwrap(),
        snapshot.3
    );
    assert_eq!(
        fs::read(&log).unwrap(),
        snapshot.4,
        "a rerun must not append a second operation line"
    );
    assert_eq!(
        fs::read(save.join("combat/campaign.yaml")).unwrap(),
        campaign,
        "a rerun must not rewrite the canonical ruleset"
    );
    assert_eq!(
        fs::read_dir(save.join("advancement")).unwrap().count(),
        1,
        "exactly one sidecar: no duplicate enrollment"
    );
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn confirmed_schema9_migration_refuses_before_ordinary_migration() {
    let r = root("cli-330-schema9");
    let save = save_330(&r, 9, "2024");
    let before = tree(&save);
    let campaign = fs::read_to_string(save.join("combat/campaign.yaml")).unwrap();

    // Malformed confirmation: fail closed before anything is touched.
    let (good, out) = run(
        &r,
        &["migrate", "--confirm-binding", "not-a-path-or-digest"],
    );
    assert!(!good, "{out}");
    assert_same_tree(
        &before,
        &tree(&save),
        "a malformed confirmation must write nothing",
    );

    // Owner decision (#330 comment 7212185560): the ordinary pre-write ruleset
    // migration must not run for an explicit confirmed invocation on schema 9.
    // The old spelling "2024" would be rewritten if it did. Refuse, then let
    // the caller run the ordinary migration and re-review the schema 10 bytes.
    let stale = format!("Characters/Fixture.md={}", "1".repeat(64));
    let (good, out) = run(&r, &["migrate", "--confirm-binding", &stale]);
    assert!(!good, "a schema-9 confirmed run must refuse: {out}");
    assert!(
        out.contains("schema 10") && (out.contains("先运行") || out.contains("普通迁移")),
        "{out}"
    );
    assert_eq!(
        fs::read_to_string(save.join("combat/campaign.yaml")).unwrap(),
        campaign,
        "the old ruleset spelling must not be rewritten before the ordinary migration"
    );
    assert_same_tree(
        &before,
        &tree(&save),
        "a confirmed schema-9 run must write nothing",
    );
    assert!(
        !save.join("advancement/fixture.yaml").exists(),
        "no identity write"
    );
    assert!(
        !r.join("Saves/_backups").exists(),
        "no legacy backup or checkpoint side effect"
    );
    let _ = fs::remove_dir_all(&r);
}
