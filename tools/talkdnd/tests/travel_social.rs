use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_talkdnd")
}

fn setup_play_root(tag: &str, ruleset: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("talkdnd-ts-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let save = root.join("Saves/2030-01-01-01");
    fs::create_dir_all(root.join("Rules/2014")).unwrap();
    fs::create_dir_all(root.join("Rules/2024")).unwrap();
    fs::create_dir_all(root.join("Adventures")).unwrap();
    fs::create_dir_all(save.join("Characters")).unwrap();
    fs::create_dir_all(save.join("NPCs")).unwrap();
    fs::create_dir_all(save.join("Sessions")).unwrap();
    fs::create_dir_all(save.join("combat")).unwrap();
    fs::write(root.join(".talkdnd-root"), "ok\n").unwrap();
    fs::write(root.join("AGENTS.md"), "# DM\n").unwrap();
    fs::write(
        save.join("combat/campaign.yaml"),
        format!("name: TravelSocial\nruleset: {ruleset}\n"),
    )
    .unwrap();
    fs::write(
        save.join("Sessions/2030-01-01-session-01.md"),
        "# Session 1\n",
    )
    .unwrap();
    fs::write(
        save.join("Characters/rin.md"),
        "# Rin\n\n```combat yaml\nid: rin\nname: Rin\nlevel: 3\nprof: 2\nabilities: {str: 10, dex: 14, con: 12, int: 10, wis: 12, cha: 16}\nskills: {persuasion: 5, intimidation: 5}\n```\n",
    )
    .unwrap();
    (root, save)
}

fn run_cli(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(bin())
        .arg("--root")
        .arg(root)
        .args(args)
        .output()
        .expect("run talkdnd")
}

#[test]
fn travel_cli_edition_isolation_plan_commit_digest_and_checkpoint_rollback() {
    // 2014: rejects --good-road and 2024 terrain with exit 2
    let (root14, _) = setup_play_root("t14", "5e-srd");
    let out = run_cli(
        &root14,
        &[
            "travel",
            "plan",
            "--pace",
            "fast",
            "--miles",
            "6",
            "--good-road",
        ],
    );
    assert_eq!(out.status.code(), Some(2));
    let out = run_cli(
        &root14,
        &[
            "travel",
            "plan",
            "--pace",
            "fast",
            "--miles",
            "6",
            "--terrain",
            "mountain",
        ],
    );
    assert_eq!(out.status.code(), Some(2));

    // 2024: plan is read-only, rejects difficult, clamps mountain, boosts with good-road
    let (root24, save24) = setup_play_root("t24", "5.5e-srd");
    let out = run_cli(
        &root24,
        &[
            "travel",
            "plan",
            "--pace",
            "normal",
            "--miles",
            "6",
            "--terrain",
            "difficult",
        ],
    );
    assert_eq!(out.status.code(), Some(2));

    let out = run_cli(
        &root24,
        &[
            "travel",
            "plan",
            "--pace",
            "fast",
            "--miles",
            "6",
            "--terrain",
            "mountain",
        ],
    );
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("玩家选择 fast → 实际步速 slow"), "{stdout}");
    assert!(!save24.join("world-time.yaml").exists());

    // Enable world time, advance 1 hour (v1), snapshot, then travel commit (v2), check digest, then restore
    assert!(run_cli(&root24, &["time", "enable"]).status.success());
    assert!(run_cli(
        &root24,
        &["time", "set", "--date", "Day 1", "--phase", "morning"]
    )
    .status
    .success());
    assert!(run_cli(&root24, &["time", "advance", "--hours", "1"])
        .status
        .success());

    // Commit travel leg (upgrades v1->v2): 6 mi @ mountain+good-road+fast => normal (3 mi/h) => 7200s
    let out = run_cli(
        &root24,
        &[
            "travel",
            "commit",
            "--pace",
            "fast",
            "--miles",
            "6",
            "--terrain",
            "mountain",
            "--good-road",
            "--from",
            "灰崖村",
            "--to",
            "北山口",
        ],
    );
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("+7200 秒"), "{stdout}");
    assert!(stdout.contains("总秒数 10800"), "{stdout}");

    // Start digest before second leg shows 已过秒数：10800 and 最近旅行：灰崖村 → 北山口
    let start_mid = run_cli(&root24, &["start", "--no-pdf2md"]);
    assert!(start_mid.status.success());
    let digest_mid = fs::read_to_string(save24.join("digest.md")).unwrap();
    assert!(digest_mid.contains("- 已过秒数：10800"), "{digest_mid}");
    assert!(
        digest_mid.contains("- 最近旅行：灰崖村 → 北山口"),
        "{digest_mid}"
    );

    // Snapshot v2 state, commit another leg, then restore back to 10800
    let snap = run_cli(
        &root24,
        &["checkpoint", "snapshot", "--reason", "mid-trip", "--json"],
    );
    assert!(snap.status.success());
    let snap_json: serde_json::Value = serde_json::from_slice(&snap.stdout).unwrap();
    let cp_id = snap_json["id"].as_str().unwrap().to_string();
    assert!(run_cli(
        &root24,
        &["travel", "commit", "--pace", "slow", "--miles", "2"]
    )
    .status
    .success());
    let show = run_cli(&root24, &["time", "show"]);
    assert!(String::from_utf8_lossy(&show.stdout).contains("已过秒数：14400"));

    assert!(
        run_cli(&root24, &["checkpoint", "restore", &cp_id, "--yes"])
            .status
            .success()
    );
    let show = run_cli(&root24, &["time", "show"]);
    assert!(String::from_utf8_lossy(&show.stdout).contains("已过秒数：10800"));

    // Start digest shows rolled-back 已过秒数：10800
    let start = run_cli(&root24, &["start", "--no-pdf2md"]);
    assert!(start.status.success());
    let digest = fs::read_to_string(save24.join("digest.md")).unwrap();
    assert!(digest.contains("- 已过秒数：10800"), "{digest}");
    assert!(digest.contains("- 最近旅行："), "{digest}");

    let _ = fs::remove_dir_all(&root14);
    let _ = fs::remove_dir_all(&root24);
}

#[test]
fn social_attitude_pc_relations_and_2024_influence_checks() {
    let (root24, save24) = setup_play_root("s24", "5.5e-srd");

    // Add public NPC with attitude, and dm_only NPC with attitude, and non-NPC rejects --attitude
    let out = run_cli(
        &root24,
        &[
            "entity",
            "add",
            "--type",
            "npc",
            "--name",
            "Tamsin",
            "--attitude",
            "friendly",
        ],
    );
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("[态度: friendly]"));

    let out = run_cli(
        &root24,
        &[
            "entity",
            "add",
            "--type",
            "npc",
            "--name",
            "Vess",
            "--attitude",
            "hostile",
            "--dm-only",
        ],
    );
    assert!(out.status.success());

    let out = run_cli(
        &root24,
        &[
            "entity",
            "add",
            "--type",
            "location",
            "--name",
            "Bridge",
            "--attitude",
            "friendly",
        ],
    );
    assert_eq!(out.status.code(), Some(1));

    // PC relation with Tamsin (public) and Vess (dm_only)
    let out = run_cli(
        &root24,
        &[
            "relation", "add", "--type", "ally", "--from", "Rin", "--to", "Tamsin",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = run_cli(
        &root24,
        &[
            "relation", "add", "--type", "enemy", "--from", "char:rin", "--to", "E-002",
        ],
    );
    assert!(out.status.success());

    // Player relation list/context shows Tamsin relation, hides Vess relation
    let ctx = run_cli(&root24, &["relation", "context", "Rin"]);
    assert!(ctx.status.success());
    let ctx_str = String::from_utf8_lossy(&ctx.stdout);
    assert!(ctx_str.contains("Tamsin"), "{ctx_str}");
    assert!(!ctx_str.contains("Vess"), "{ctx_str}");
    assert!(!ctx_str.contains("E-002"), "{ctx_str}");

    // Audit check passes with char:rin relation
    let chk = run_cli(&root24, &["check"]);
    assert!(
        chk.status.success(),
        "{}",
        String::from_utf8_lossy(&chk.stdout)
    );

    // 2024 Influence check with --npc Tamsin (friendly -> adv) and --attitude hostile
    let out = run_cli(
        &root24,
        &[
            "--seed",
            "7",
            "check",
            "rin",
            "persuasion",
            "--npc",
            "Tamsin",
            "--dc",
            "15",
        ],
    );
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("adv→"), "{s}");
    assert!(s.contains("vs DC 15"), "{s}");

    // dm_only NPC refused on --npc
    let out = run_cli(&root24, &["check", "rin", "persuasion", "--npc", "Vess"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(!String::from_utf8_lossy(&out.stderr).contains("E-002"));

    // Non-social skill refused
    let out = run_cli(
        &root24,
        &["check", "rin", "perception", "--attitude", "friendly"],
    );
    assert_eq!(out.status.code(), Some(1));

    // Update attitude via `entity attitude`
    let out = run_cli(&root24, &["entity", "attitude", "Tamsin", "hostile"]);
    assert!(out.status.success());
    let show = run_cli(&root24, &["entity", "show", "Tamsin"]);
    assert!(String::from_utf8_lossy(&show.stdout).contains("- 态度：hostile"));

    // 2014 save refuses --attitude / --npc
    let (root14, _) = setup_play_root("s14", "5e-srd");
    let out = run_cli(
        &root14,
        &["check", "rin", "persuasion", "--attitude", "friendly"],
    );
    assert_eq!(out.status.code(), Some(1));

    let _ = fs::remove_dir_all(&root24);
    let _ = fs::remove_dir_all(&root14);
    let _ = save24;
}
