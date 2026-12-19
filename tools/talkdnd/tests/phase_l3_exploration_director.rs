//! Phase L3.4 & L3.5 integration tests:
//! - L3.4: `travel commit` exploration flags (`--forage`, `--navigate`, `--weather`,
//!   `--encounter-check`, `--forced-march`), DMG `chase` subsystem, and `challenge`
//!   (skill challenge + `--no-repeat-skill` + complex trap initiative-20 tick).
//! - L3.5: `entity voice` with zero leakage of DM-only `agenda` in player views,
//!   `perception-brief` (bright/dim/dark + Darkvision), `director brief` (DM-only
//!   pacing brief), and 2024 edition difference reminders in `start` digest.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_root(tag: &str) -> (PathBuf, PathBuf) {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("talkdnd-l345-{tag}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let save = root.join("Saves/2030-06-01-01");
    fs::create_dir_all(save.join("Sessions")).unwrap();
    fs::create_dir_all(save.join("Characters")).unwrap();
    fs::create_dir_all(save.join("combat")).unwrap();
    fs::write(root.join("AGENTS.md"), "x").unwrap();
    fs::write(
        save.join("combat/campaign.yaml"),
        "name: L3Test\nruleset: 5.5e-srd\nparty: [lyra, torin]\n",
    )
    .unwrap();
    fs::write(
        save.join("Sessions/2030-06-01-session-01.md"),
        "# Session 1\n- [10:00] Lyra 调查了酒馆。\n",
    )
    .unwrap();
    fs::write(
        save.join("Characters/lyra.md"),
        r#"# Lyra

```combat yaml
id: lyra
name: Lyra
kind: pc
level: 5
ac: 15
hp: 36
prof: 3
senses:
  darkvision: 60
abilities: {str: 10, dex: 16, con: 12, int: 14, wis: 14, cha: 10}
skills: {perception: 5, insight: 2, investigation: 5}
```
"#,
    )
    .unwrap();
    fs::write(
        save.join("Characters/torin.md"),
        r#"# Torin

```combat yaml
id: torin
name: Torin
kind: pc
level: 5
ac: 18
hp: 44
prof: 3
abilities: {str: 16, dex: 10, con: 16, int: 10, wis: 12, cha: 10}
skills: {perception: 1, insight: 1, investigation: 0}
```
"#,
    )
    .unwrap();
    (root, save)
}

fn run_cli(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_talkdnd"))
        .arg("--root")
        .arg(root)
        .args(args)
        .env("TALKDND_NO_PDF2MD", "1")
        .env("TALKDND_COMBAT_SIM", root.join("no-such-combat-sim"))
        .output()
        .expect("run talkdnd")
}

fn ok_text(root: &Path, args: &[&str]) -> String {
    let out = run_cli(root, args);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "`{}` failed:\n{text}", args.join(" "));
    text
}

#[test]
fn travel_exploration_chase_and_challenge_workflows() {
    let (root, save) = temp_root("explore");

    // 1. Travel commit with exploration flags logs rolls and session entry.
    ok_text(&root, &["time", "enable"]);
    let travel_out = ok_text(
        &root,
        &[
            "travel",
            "commit",
            "--pace",
            "normal",
            "--miles",
            "30",
            "--terrain",
            "forest",
            "--forage",
            "--navigate",
            "--weather",
            "--encounter-check",
            "--forced-march",
            "--check-mod",
            "4",
            "--seed",
            "42",
        ],
    );
    assert!(travel_out.contains("觅食"), "{travel_out}");
    assert!(travel_out.contains("导航"), "{travel_out}");
    assert!(travel_out.contains("天气"), "{travel_out}");
    assert!(travel_out.contains("随机遭遇检定"), "{travel_out}");
    assert!(travel_out.contains("强行军"), "{travel_out}");
    let rolls = fs::read_to_string(save.join("rolls.log")).unwrap();
    assert!(rolls.contains("travel forage:"), "{rolls}");
    assert!(rolls.contains("travel weather:"), "{rolls}");

    // 2. DMG Chase: start -> free dashes -> exhaustion check -> step -> escape/end.
    ok_text(
        &root,
        &[
            "chase",
            "start",
            "--env",
            "urban",
            "--quarry",
            "Thief",
            "--pursuer",
            "Lyra",
            "--distance",
            "30",
            "--escape-distance",
            "120",
            "--con-mod",
            "0",
        ],
    );
    assert!(save.join("chase.yaml").is_file());
    // 3 free dashes for Thief (con_mod 0 -> 3 free dashes), then 4th triggers CON DC 10.
    for _ in 0..3 {
        let out = ok_text(&root, &["chase", "dash", "Thief", "--seed", "7"]);
        assert!(out.contains("免费疾走"), "{out}");
    }
    let fourth = ok_text(&root, &["chase", "dash", "Thief", "--seed", "7"]);
    assert!(fourth.contains("CON 豁免"), "{fourth}");
    let step = ok_text(&root, &["chase", "step", "--seed", "7"]);
    assert!(step.contains("追逐回合 R1"), "{step}");
    let status = ok_text(&root, &["chase", "status"]);
    assert!(status.contains("追逐状态"), "{status}");

    // 3. Skill Challenge with --no-repeat-skill + Complex Trap tick.
    ok_text(
        &root,
        &[
            "challenge",
            "start",
            "--title",
            "逃离坍塌神殿",
            "--successes",
            "3",
            "--failures",
            "2",
            "--no-repeat-skill",
            "--trap-init",
            "20",
        ],
    );
    assert!(save.join("challenges.yaml").is_file());
    let first = ok_text(
        &root,
        &[
            "challenge",
            "check",
            "CH-001",
            "--actor",
            "Lyra",
            "--skill",
            "acrobatics",
            "--dc",
            "10",
            "--bonus",
            "15",
            "--seed",
            "3",
        ],
    );
    assert!(first.contains("PASS"), "{first}");
    // Repeating same skill for same PC is refused (fail-closed).
    let dup = run_cli(
        &root,
        &[
            "challenge",
            "check",
            "CH-001",
            "--actor",
            "Lyra",
            "--skill",
            "acrobatics",
            "--dc",
            "10",
            "--bonus",
            "15",
        ],
    );
    assert!(!dup.status.success());
    let tick = ok_text(
        &root,
        &["challenge", "tick", "CH-001", "--note", "滚石砸落 2d6 钝击"],
    );
    assert!(
        tick.contains("先攻 20") && tick.contains("滚石砸落"),
        "{tick}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn entity_voice_zero_leakage_perception_brief_director_and_2024_digest() {
    let (root, save) = temp_root("director");

    // 1. Entity voice + DM-only agenda: NEVER leaks in player views (`list`, `show`, session log).
    ok_text(
        &root,
        &["entity", "add", "--type", "npc", "--name", "老酒保布兰"],
    );
    ok_text(
        &root,
        &[
            "entity",
            "voice",
            "老酒保布兰",
            "--voice",
            "低沉沙哑，爱擦杯子",
            "--agenda",
            "SECRET_AGENDA_CULT_SPY",
        ],
    );
    let pub_list = ok_text(&root, &["entity", "list"]);
    assert!(!pub_list.contains("SECRET_AGENDA_CULT_SPY"), "{pub_list}");
    let pub_show = ok_text(&root, &["entity", "show", "老酒保布兰"]);
    assert!(pub_show.contains("低沉沙哑，爱擦杯子"), "{pub_show}");
    assert!(!pub_show.contains("SECRET_AGENDA_CULT_SPY"), "{pub_show}");
    let session_log = fs::read_to_string(save.join("Sessions/2030-06-01-session-01.md")).unwrap();
    assert!(
        !session_log.contains("SECRET_AGENDA_CULT_SPY"),
        "{session_log}"
    );

    for cmd in [
        ["db", "search", "低沉沙哑", "--json"],
        ["db", "query", "entities", "--json"],
    ] {
        let view = ok_text(&root, &cmd);
        assert!(
            view.contains("低沉沙哑") && !view.contains("SECRET_AGENDA_CULT_SPY"),
            "{view}"
        );
    }
    let dm_query = ok_text(
        &root,
        &["db", "query", "entities", "--include-dm", "--json"],
    );
    assert!(dm_query.contains("SECRET_AGENDA_CULT_SPY"), "{dm_query}");

    // DM view (`entity list --all`) DOES show agenda.
    let dm_list = ok_text(&root, &["entity", "list", "--all"]);
    assert!(dm_list.contains("SECRET_AGENDA_CULT_SPY"), "{dm_list}");

    // 2. Perception brief: dim light keeps Lyra (darkvision 60) at 15, drops Torin (no DV) by -5 (11 -> 6).
    let dim = ok_text(
        &root,
        &["perception-brief", "--light", "dim", "--scene", "地窖"],
    );
    assert!(dim.contains("Lyra") && dim.contains("有效感知 15"), "{dim}");
    assert!(dim.contains("Torin") && dim.contains("有效感知 6"), "{dim}");

    // 3. Director brief: dormant quest, urgent clock, NPC agenda, spotlight mentions.
    ok_text(
        &root,
        &["entity", "add", "--type", "quest", "--name", "失踪的商队"],
    );
    // Advance two newer sessions without mentioning the quest so it becomes dormant.
    fs::write(
        save.join("Sessions/2030-06-08-session-02.md"),
        "# Session 2\n- [11:00] Lyra 潜入港口仓库。\n",
    )
    .unwrap();
    fs::write(
        save.join("Sessions/2030-06-15-session-03.md"),
        "# Session 3\n- [14:00] 队伍在市场休整。\n",
    )
    .unwrap();
    ok_text(
        &root,
        &[
            "clock",
            "add",
            "暗影仪式",
            "--segments",
            "4",
            "--dm-only",
            "--consequence",
            "城镇沦陷",
        ],
    );
    ok_text(&root, &["clock", "tick", "CLK-001", "--steps", "3"]);

    let brief = ok_text(&root, &["director", "brief"]);
    assert!(brief.contains("失踪的商队"), "{brief}");
    assert!(
        brief.contains("暗影仪式") && brief.contains("3/4"),
        "{brief}"
    );
    assert!(brief.contains("SECRET_AGENDA_CULT_SPY"), "{brief}");
    assert!(
        brief.contains("Lyra：1 次") && brief.contains("Torin：0 次"),
        "{brief}"
    );

    // 4. `start` digest includes 2024 rules reminder without leaking DM-only agenda.
    let digest = ok_text(&root, &["start", "--no-pdf2md"]);
    assert!(digest.contains("2024 规则差异速查"), "{digest}");
    assert!(!digest.contains("SECRET_AGENDA_CULT_SPY"), "{digest}");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn hidden_clock_stays_out_of_diff_digest_and_indexed_knowledge() {
    let (root, save) = temp_root("dm-clock");
    ok_text(&root, &["checkpoint", "snapshot"]);
    let id = talkdnd::checkpoint::latest(&save).unwrap().id;
    ok_text(&root, &["clock", "add", "NightPlot", "--dm-only"]);
    ok_text(&root, &["clock", "add", "PublicClock"]);
    ok_text(&root, &["db", "rebuild"]);
    for args in [
        &["snapshot", "diff", &id, "current"][..],
        &["start", "--no-pdf2md"],
    ] {
        let text = ok_text(&root, args);
        assert!(!text.contains("NightPlot"), "{text}");
        assert!(text.contains("PublicClock"), "{text}");
    }
    ok_text(&root, &["db", "rebuild"]);
    let text = ok_text(
        &root,
        &["knowledge", "search", "--scope", "save", "NightPlot"],
    );
    assert!(!text.contains("NightPlot"), "{text}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn failed_navigation_commits_travel_and_delay_once() {
    let (root, save) = temp_root("lost");
    ok_text(&root, &["time", "enable"]);
    let out = ok_text(
        &root,
        &[
            "travel",
            "commit",
            "--pace",
            "normal",
            "--miles",
            "3",
            "--navigate",
            "--check-mod",
            "-20",
            "--seed",
            "9",
        ],
    );
    assert!(
        out.contains("迷航损失 4 小时") && out.contains("已提交旅行：+18000 秒"),
        "{out}"
    );
    let shown = ok_text(&root, &["time", "show"]);
    assert!(shown.contains("已过秒数：18000"), "{shown}");
    let rolls = fs::read_to_string(save.join("rolls.log")).unwrap();
    assert_eq!(rolls.matches("lost 1d6(4)h").count(), 1);
    let log = fs::read_to_string(save.join("Sessions/2030-06-01-session-01.md")).unwrap();
    assert!(
        log.contains("+18000 秒") && log.contains("迷航损失 4 小时"),
        "{log}"
    );
    ok_text(
        &root,
        &[
            "travel",
            "commit",
            "--pace",
            "normal",
            "--miles",
            "3",
            "--navigate",
            "--check-mod",
            "20",
            "--seed",
            "9",
        ],
    );
    assert!(ok_text(&root, &["time", "show"]).contains("已过秒数：21600"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn failed_navigation_delay_raises_forced_march_dc_and_reminder() {
    let (root, save) = temp_root("lost-march");
    ok_text(&root, &["time", "enable"]);
    let out = ok_text(
        &root,
        &[
            "travel",
            "commit",
            "--pace",
            "normal",
            "--miles",
            "18",
            "--navigate",
            "--forced-march",
            "--check-mod",
            "-20",
            "--seed",
            "9",
        ],
    );
    assert!(
        out.contains("迷航损失 4 小时") && out.contains("最高 DC 12"),
        "{out}"
    );
    let rolls = fs::read_to_string(save.join("rolls.log")).unwrap();
    assert!(
        rolls.contains("travel forced-march CON save:") && rolls.contains("vs DC 12"),
        "{rolls}"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn dm_only_relation_logs_stay_out_of_player_search() {
    let (root, _save) = temp_root("dm-rel");
    ok_text(
        &root,
        &["entity", "add", "--type", "npc", "--name", "Alice"],
    );
    ok_text(&root, &["entity", "add", "--type", "npc", "--name", "Bob"]);
    ok_text(
        &root,
        &[
            "relation",
            "add",
            "--type",
            "ally",
            "--from",
            "Alice",
            "--to",
            "Bob",
            "--dm-only",
        ],
    );
    ok_text(
        &root,
        &[
            "relation",
            "end",
            "R-001",
            "--note",
            "line1\nSECRET_REL_END_TOKEN",
        ],
    );
    ok_text(&root, &["db", "rebuild"]);
    let pub_db = ok_text(&root, &["db", "search", "SECRET_REL_END_TOKEN", "--json"]);
    assert!(!pub_db.contains("SECRET_REL_END_TOKEN"), "{pub_db}");
    let pub_know = ok_text(
        &root,
        &[
            "knowledge",
            "search",
            "--scope",
            "save",
            "SECRET_REL_END_TOKEN",
        ],
    );
    assert!(!pub_know.contains("SECRET_REL_END_TOKEN"), "{pub_know}");
    let dm_db = ok_text(
        &root,
        &[
            "db",
            "search",
            "SECRET_REL_END_TOKEN",
            "--include-dm",
            "--json",
        ],
    );
    assert!(dm_db.contains("SECRET_REL_END_TOKEN"), "{dm_db}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn legacy_dm_relation_stays_private_after_rebuild() {
    let (root, save) = temp_root("legacy-dm-rel");
    for name in ["Alice", "Bob"] {
        ok_text(&root, &["entity", "add", "--type", "npc", "--name", name]);
    }
    ok_text(
        &root,
        &[
            "relation",
            "add",
            "--type",
            "ally",
            "--from",
            "Alice",
            "--to",
            "Bob",
            "--dm-only",
        ],
    );
    ok_text(
        &root,
        &["relation", "end", "R-001", "--note", "LegacyHiddenNote"],
    );
    // Session lines produced by the v1.26.0 writer, before relation logs carried DM markers.
    fs::write(
        save.join("Sessions/2030-06-01-session-01.md"),
        "# Session 1\n- [21:12] 关系 R-001 登记：ally  Alice（E-001）→ Bob（E-002），自 2030-06-01-session-01.md\n- [21:12] 关系 R-001 结束于 2030-06-01-session-01.md（记录保留）；LegacyHiddenNote\n",
    ).unwrap();
    ok_text(&root, &["db", "rebuild"]);
    let db = ok_text(&root, &["db", "search", "LegacyHiddenNote", "--json"]);
    let knowledge = ok_text(
        &root,
        &["knowledge", "search", "--scope", "save", "LegacyHiddenNote"],
    );
    fs::remove_dir_all(root).unwrap();
    assert!(
        !db.contains("LegacyHiddenNote") && !knowledge.contains("LegacyHiddenNote"),
        "{db} {knowledge}"
    );
}

#[test]
fn navigation_delay_updates_already_overlong_travel_reminder() {
    let (root, save) = temp_root("already-overlong");
    let preview = ok_text(
        &root,
        &["travel", "plan", "--pace", "normal", "--miles", "27"],
    );
    assert!(preview.contains("最高 DC 11") && preview.contains("32400 秒"));
    ok_text(&root, &["time", "enable"]);
    let out = ok_text(
        &root,
        &[
            "travel",
            "commit",
            "--pace",
            "normal",
            "--miles",
            "27",
            "--navigate",
            "--forced-march",
            "--check-mod",
            "-20",
            "--seed",
            "9",
        ],
    );
    assert!(
        out.contains("耗时：46800 秒") && !out.contains("程序不自动掷骰"),
        "{out}"
    );
    assert_eq!(out.matches("最高 DC").count(), 1);
    let rolls = fs::read_to_string(save.join("rolls.log")).unwrap();
    let session = fs::read_to_string(save.join("Sessions/2030-06-01-session-01.md")).unwrap();
    assert!(
        session.contains("+46800 秒") && session.contains("vs DC 15"),
        "{session}"
    );
    assert!(rolls.contains("vs DC 15"), "{rolls}");
    assert!(ok_text(&root, &["time", "show"]).contains("已过秒数：46800"));
    fs::remove_dir_all(root).unwrap();
    assert!(
        out.contains("迷航损失 4 小时") && out.contains("vs DC 15"),
        "{out}"
    );
    assert!(
        out.contains("最高 DC 15") && !out.contains("最高 DC 11"),
        "{out}"
    );
}

#[test]
fn travel_delay_respects_thresholds_and_rejects_overlong_legs_before_writes() {
    let (root, save) = temp_root("delay-limits");
    ok_text(&root, &["time", "enable"]);
    let commit = |unit: &str, amount: &str| {
        ok_text(
            &root,
            &[
                "travel",
                "commit",
                "--pace",
                "normal",
                unit,
                amount,
                "--navigate",
                "--forced-march",
                "--check-mod",
                "-20",
                "--seed",
                "9",
            ],
        )
    };
    let eight = commit("--miles", "12");
    assert!(
        eight.contains("28800 秒") && !eight.contains("最高 DC") && !eight.contains("vs DC 11"),
        "{eight}"
    );
    let over = commit("--miles", "12.5");
    assert!(
        over.contains("最高 DC 11") && over.contains("vs DC 11"),
        "{over}"
    );
    let day = commit("--miles", "60");
    assert_eq!(day.matches("如跨日").count(), 1);
    assert!(
        day.contains("最高 DC 26") && day.contains("vs DC 26"),
        "{day}"
    );
    let daily = commit("--days", "1");
    assert!(
        !daily.contains("最高 DC") && daily.contains("由 DM 裁定"),
        "{daily}"
    );
    let snapshot = || {
        [
            "world-time.yaml",
            "rolls.log",
            "Sessions/2030-06-01-session-01.md",
        ]
        .map(|rel| fs::read(save.join(rel)).unwrap())
    };
    let before = snapshot();
    let rejected = run_cli(
        &root,
        &[
            "travel",
            "commit",
            "--pace",
            "normal",
            "--days",
            "7",
            "--navigate",
            "--check-mod",
            "-20",
            "--seed",
            "9",
        ],
    );
    assert!(!rejected.status.success());
    assert_eq!(snapshot(), before);
    fs::remove_dir_all(root).unwrap();
}
