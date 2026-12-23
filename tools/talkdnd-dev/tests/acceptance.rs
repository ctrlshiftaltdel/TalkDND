//! Post-release re-run of the 53-EU / 11-axis CLI acceptance matrix.
//!
//! ```text
//! TALKDND_ACCEPT_ROOT=/path/to/TalkDND \
//! TALKDND_ACCEPT_FULL_PACKS=/path/to/Rules/packs \
//!   cargo test --package talkdnd-dev --test acceptance -- --ignored --nocapture
//! ```
//!
//! The play root must have an empty `Saves/` (only `README.md`). Every save
//! this run creates is removed again; the test refuses to touch a root that
//! already holds real saves.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use talkdnd_dev::acceptance::{
    evaluate, expect_code, expect_contains, expect_not_contains, Runner, Verdict, EUS,
};

/// Fixed per-run base seed. Individual EUs may pin their own deterministic
/// seed when the observable result depends on the die.
const SEED: u64 = 20261202;

/// Deliberately far from real dates so a slot name cannot collide.
const DATE_2014: &str = "2099-01-01";
const DATE_2024: &str = "2099-02-01";

type R = Result<(Verdict, String), String>;

struct Harness {
    runner: Runner,
    root: PathBuf,
    created_saves: Vec<String>,
    created_paths: Vec<PathBuf>,
    absent_before: Vec<PathBuf>,
    save2014: String,
    save2024: String,
    yier_ready: bool,
    lila_ready: bool,
    only: Option<BTreeSet<String>>,
    full_packs: Option<PathBuf>,
    bundled_assets: Option<PathBuf>,
    saved_lockfile: Option<Vec<u8>>,
    keep: bool,
    pre_saves: BTreeSet<String>,
    pre_adventures: BTreeSet<String>,
}

impl Harness {
    fn setup() -> Self {
        let root = std::env::var_os("TALKDND_ACCEPT_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                panic!(
                    "TALKDND_ACCEPT_ROOT is required, for example:\n\
                     \x20 TALKDND_ACCEPT_ROOT=/path/to/TalkDND \\\n\
                     \x20 cargo test --package talkdnd-dev --test acceptance -- --ignored --nocapture\n\
                     The play root must contain bin/talkdnd{} and bin/combat-sim{}.",
                    std::env::consts::EXE_SUFFIX,
                    std::env::consts::EXE_SUFFIX
                )
            });
        let suffix = std::env::consts::EXE_SUFFIX;
        let talk = root.join("bin").join(format!("talkdnd{suffix}"));
        let combat = root.join("bin").join(format!("combat-sim{suffix}"));
        for (label, path) in [("talkdnd", &talk), ("combat-sim", &combat)] {
            if !path.is_file() {
                panic!("{} not found at {}", label, path.display());
            }
        }

        let pre_saves = top_level(&root.join("Saves"));
        let unclean: Vec<&String> = pre_saves
            .iter()
            .filter(|name| *name != "README.md")
            .collect();
        if !unclean.is_empty() {
            panic!(
                "refusing to run: Saves/ is not empty (found {:?}).\n\
                 Use a fresh play root; this harness only removes the saves it creates.",
                unclean
            );
        }

        let runner = Runner::new(root.clone(), talk, combat, SEED);
        let talk_version = runner.version(false);
        let combat_version = runner.version(true);
        if !talk_version.success() || !combat_version.success() {
            panic!(
                "could not read --version:\n{}\n{}",
                talk_version.excerpt(5),
                combat_version.excerpt(5)
            );
        }
        let tv = version_token(&talk_version.stdout);
        let cv = version_token(&combat_version.stdout);
        if tv.is_empty() || tv != cv {
            panic!(
                "binary versions differ: talkdnd={:?} combat-sim={:?}\n{}\n{}",
                tv,
                cv,
                talk_version.stdout.trim(),
                combat_version.stdout.trim()
            );
        }

        let absent_before = [
            root.join("Rules").join("rulings.md"),
            root.join("Rules").join("rulings-2014.md"),
            root.join("Rules").join("rulings-2024.md"),
            root.join(".talkdnd"),
            root.join("Adventures"),
        ]
        .into_iter()
        .filter(|path| !path.exists())
        .collect();

        let only = std::env::var("TALKDND_ACCEPT_ONLY").ok().and_then(|raw| {
            let set: BTreeSet<String> = raw
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(str::to_string)
                .collect();
            if set.is_empty() {
                None
            } else {
                Some(set)
            }
        });
        let full_packs = std::env::var_os("TALKDND_ACCEPT_FULL_PACKS").map(PathBuf::from);
        let bundled_assets = std::env::var_os("TALKDND_ACCEPT_BUNDLED_ASSETS").map(PathBuf::from);
        let saved_lockfile = fs::read(root.join("assets-lock.json")).ok();
        let keep = std::env::var("TALKDND_ACCEPT_KEEP").as_deref() == Ok("1");

        let pre_adventures = top_level(&root.join("Adventures"));

        println!("=== TalkDND 53-EU acceptance ===");
        println!("root: {}", root.display());
        println!("{}", talk_version.stdout.trim());
        println!("{}", combat_version.stdout.trim());
        if let Some(path) = &full_packs {
            println!("full packs: {}", path.display());
        }
        if let Some(path) = &bundled_assets {
            println!("bundled assets: {}", path.display());
        }

        Self {
            runner,
            root,
            created_saves: Vec::new(),
            created_paths: Vec::new(),
            absent_before,
            save2014: String::new(),
            save2024: String::new(),
            yier_ready: false,
            lila_ready: false,
            only,
            full_packs,
            bundled_assets,
            saved_lockfile,
            keep,
            pre_saves,
            pre_adventures,
        }
    }

    fn new_save(&mut self, ruleset: &str, date: &str) -> Result<String, String> {
        let out = self.runner.talk_no_save(&[
            "new",
            "--ruleset",
            ruleset,
            "--scope",
            "0",
            "--date",
            date,
        ]);
        expect_code(&out, 0)?;
        let slot = out
            .stdout
            .lines()
            .find_map(|line| line.trim().strip_prefix("created Saves/"))
            .map(|slot| slot.trim().to_string())
            .ok_or_else(|| format!("new did not report a save slot:\n{}", out.excerpt(20)))?;
        if !self.created_saves.iter().any(|known| known == &slot) {
            self.created_saves.push(slot.clone());
        }
        Ok(slot)
    }

    fn ensure_yier(&mut self) -> Result<String, String> {
        if self.save2014.is_empty() {
            self.save2014 = self.new_save("5e-srd", DATE_2014)?;
        }
        if !self.yier_ready {
            chargen_2014(self)?;
            self.yier_ready = true;
        }
        Ok(self.save2014.clone())
    }

    fn ensure_lila(&mut self) -> Result<String, String> {
        if self.save2024.is_empty() {
            self.save2024 = self.new_save("5.5e-srd", DATE_2024)?;
        }
        if !self.lila_ready {
            chargen_2024(self)?;
            self.lila_ready = true;
        }
        Ok(self.save2024.clone())
    }

    fn finish(&mut self) {
        if self.keep {
            println!(
                "TALKDND_ACCEPT_KEEP=1: keeping {} save(s) under {}",
                self.created_saves.len(),
                self.root.join("Saves").display()
            );
            return;
        }

        for slot in &self.created_saves {
            let path = self.root.join("Saves").join(slot);
            if path.exists() {
                if let Err(err) = fs::remove_dir_all(&path) {
                    panic!("could not remove created save {}: {err}", path.display());
                }
            }
        }
        let backups = self.root.join("Saves").join("_backups");
        if backups.exists() {
            let _ = fs::remove_dir_all(&backups);
        }
        if self.bundled_assets.is_some() {
            let _ = self
                .runner
                .talk_no_save(&["asset", "uninstall", "core", "--force"]);
            let lock_path = self.root.join("assets-lock.json");
            match &self.saved_lockfile {
                Some(bytes) => {
                    let _ = fs::write(&lock_path, bytes);
                }
                None => remove_any(&lock_path),
            }
        }
        for path in self.created_paths.iter().rev() {
            remove_any(path);
        }
        for path in &self.absent_before {
            remove_any(path);
        }
        let adventures = self.root.join("Adventures");
        for name in top_level(&adventures) {
            if !self.pre_adventures.contains(&name) {
                remove_any(&adventures.join(name));
            }
        }

        let after = top_level(&self.root.join("Saves"));
        if after != self.pre_saves {
            panic!(
                "cleanup mismatch: Saves/ before={:?} after={:?}. This is a harness defect, not a product result.",
                self.pre_saves, after
            );
        }
        println!(
            "cleanup: removed {} save(s); Saves/ restored to {:?}",
            self.created_saves.len(),
            after
        );
    }
}

fn version_token(stdout: &str) -> String {
    stdout
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("")
        .to_string()
}

fn top_level(dir: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            out.insert(entry.file_name().to_string_lossy().into_owned());
        }
    }
    out
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|err| format!("could not read {}: {err}", path.display()))
}

fn remove_any(path: &Path) {
    if path.is_dir() {
        let _ = fs::remove_dir_all(path);
    } else if path.exists() {
        let _ = fs::remove_file(path);
    }
}

fn chargen_2014(h: &mut Harness) -> Result<(), String> {
    let save = h.save2014.clone();
    let steps: &[&[&str]] = &[
        &["chargen", "set", "adventure", "Acceptance Adventure"],
        &["chargen", "set", "species", "human"],
        &["chargen", "set", "class", "fighter"],
        &["chargen", "set", "level", "1"],
        &["chargen", "set", "fighting-style", "defense"],
        &["chargen", "set", "background", "acolyte"],
        &["chargen", "array"],
        &[
            "chargen", "assign", "str=15", "dex=14", "con=13", "int=8", "wis=12", "cha=10",
        ],
        &["chargen", "asi", "none"],
        &["chargen", "set", "skills", "athletics,perception"],
        &["chargen", "set", "languages", "none"],
        &["chargen", "set", "tools", "none"],
        &["chargen", "set", "class-equipment", "a,a,a,a"],
        &["chargen", "set", "spells", "none"],
        &["chargen", "set", "name", "Yier"],
        &["chargen", "set", "traits", "Curious about every mechanism"],
        &["chargen", "set", "ideals", "Knowledge should be shared"],
        &[
            "chargen",
            "set",
            "bonds",
            "My mentor is waiting for answers",
        ],
        &[
            "chargen",
            "set",
            "flaws",
            "I cannot resist an unfamiliar spell",
        ],
        &["chargen", "set", "alignment", "neutral good"],
    ];
    for args in steps {
        let out = h.runner.talk(&save, args);
        expect_code(&out, 0)?;
    }
    let validate = h.runner.talk(&save, &["chargen", "validate"]);
    expect_code(&validate, 0)?;
    expect_contains(&validate, "0 error(s)")?;
    expect_contains(
        &validate,
        "str 16 dex 15 con 14 int 9 wis 13 cha 11 | HP 12",
    )?;
    let sheet = h
        .runner
        .talk(&save, &["chargen", "sheet", "--player", "Yier"]);
    expect_code(&sheet, 0)?;
    expect_contains(&sheet, "wrote Characters/yier.md")?;
    let confirm = h.runner.talk(&save, &["chargen", "confirm"]);
    expect_code(&confirm, 0)?;
    expect_contains(&confirm, "character creation complete")?;
    Ok(())
}

fn chargen_2024(h: &mut Harness) -> Result<(), String> {
    let save = h.save2024.clone();
    let steps: &[&[&str]] = &[
        &["chargen", "set", "adventure", "Acceptance Adventure"],
        &["chargen", "set", "species", "human"],
        &["chargen", "set", "class", "wizard"],
        &["chargen", "set", "level", "1"],
        &["chargen", "set", "background", "acolyte"],
        &["chargen", "array"],
        &[
            "chargen", "assign", "str=8", "dex=14", "con=13", "int=15", "wis=12", "cha=10",
        ],
        &["chargen", "asi", "int=2", "wis=1"],
        &["chargen", "set", "skills", "arcana,investigation"],
        &["chargen", "set", "languages", "none"],
        &["chargen", "set", "tools", "none"],
        &["chargen", "set", "background-equipment", "A"],
        &["chargen", "set", "class-equipment", "A"],
        &[
            "chargen",
            "set",
            "spells",
            "fire-bolt, mending, light, magic-missile, shield",
        ],
        &["chargen", "set", "name", "Lila"],
        &[
            "chargen",
            "set",
            "traits",
            "Every stranger is an unread book",
        ],
        &["chargen", "set", "ideals", "Knowledge should be shared"],
        &["chargen", "set", "bonds", "My old mentor disappeared"],
        &["chargen", "set", "flaws", "A puzzle makes me forget danger"],
        &["chargen", "set", "alignment", "neutral good"],
    ];
    for args in steps {
        let out = h.runner.talk(&save, args);
        expect_code(&out, 0)?;
    }
    let validate = h.runner.talk(&save, &["chargen", "validate"]);
    expect_code(&validate, 0)?;
    expect_contains(&validate, "0 error(s)")?;
    expect_contains(
        &validate,
        "str 8 dex 14 con 13 int 17 wis 13 cha 10 | HP 7 AC 12",
    )?;
    let sheet = h
        .runner
        .talk(&save, &["chargen", "sheet", "--player", "Lila"]);
    expect_code(&sheet, 0)?;
    expect_contains(&sheet, "wrote Characters/lila.md")?;
    let confirm = h.runner.talk(&save, &["chargen", "confirm"]);
    expect_code(&confirm, 0)?;
    expect_contains(&confirm, "character creation complete")?;
    for spell in ["magic-missile", "shield"] {
        let out = h.runner.talk(&save, &["char", "Lila", "prepare", spell]);
        expect_code(&out, 0)?;
    }
    let sync = h.runner.talk(&save, &["char", "Lila", "spells", "sync"]);
    expect_code(&sync, 0)?;
    Ok(())
}

fn pending_id(json: &str) -> Option<String> {
    let pos = json.find("\"pending_reaction\"")?;
    let rest = &json[pos..];
    let idpos = rest.find("\"id\": \"")? + "\"id\": \"".len();
    let tail = &rest[idpos..];
    let end = tail.find('"')?;
    Some(tail[..end].to_string())
}

fn checkpoint_id(out: &str) -> Option<String> {
    out.lines().find_map(|line| {
        let line = line.trim();
        line.strip_prefix("checkpoint ")
            .and_then(|rest| rest.split_whitespace().next())
            .map(str::to_string)
    })
}

fn casting_id(out: &str) -> Option<String> {
    out.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let id = parts.next()?;
        if parts.next() == Some("lila") && parts.next() == Some("mending") {
            Some(id.to_string())
        } else {
            None
        }
    })
}

fn ok(observation: impl Into<String>) -> R {
    Ok((Verdict::Pass, observation.into()))
}

fn expect_text_contains(text: &str, needle: &str) -> Result<(), String> {
    if text.contains(needle) {
        Ok(())
    } else {
        Err(format!("text does not contain {needle:?}"))
    }
}

fn run_one(h: &mut Harness, eu: &str) -> R {
    match eu {
        "A1-01" => eu_a1_01(h),
        "A1-02" => eu_a1_02(h),
        "A1-03" => eu_a1_03(h),
        "A1-04" => eu_a1_04(h),
        "A1-05" => eu_a1_05(h),
        "A2-01" => eu_a2_01(h),
        "A2-02" => eu_a2_02(h),
        "A2-03" => eu_a2_03(h),
        "A2-04" => eu_a2_04(h),
        "A2-05" => eu_a2_05(h),
        "A3-01" => eu_a3_01(h),
        "A3-02" => eu_a3_02(h),
        "A3-03" => eu_a3_03(h),
        "A3-04" => eu_a3_04(h),
        "A3-05" => eu_a3_05(h),
        "A3-06" => eu_a3_06(h),
        "A4-01" => eu_a4_01(h),
        "A4-02" => eu_a4_02(h),
        "A4-03" => eu_a4_03(h),
        "A4-04" => eu_a4_04(h),
        "A4-05" => eu_a4_05(h),
        "A4-06" => eu_a4_06(h),
        "A4-07" => eu_a4_07(h),
        "A4-08" => eu_a4_08(h),
        "A5-01" => eu_a5_01(h),
        "A5-02" => eu_a5_02(h),
        "A5-03" => eu_a5_03(h),
        "A5-04" => eu_a5_04(h),
        "A5-05" => eu_a5_05(h),
        "A5-06" => eu_a5_06(h),
        "A5-07" => eu_a5_07(h),
        "A6-01" => eu_a6_01(h),
        "A6-02" => eu_a6_02(h),
        "A6-03" => eu_a6_03(h),
        "A6-04" => eu_a6_04(h),
        "A7-01" => eu_a7_01(h),
        "A7-02" => eu_a7_02(h),
        "A7-03" => eu_a7_03(h),
        "A7-04" => eu_a7_04(h),
        "A8-01" => eu_a8_01(h),
        "A8-02" => eu_a8_02(h),
        "A8-03" => eu_a8_03(h),
        "A8-04" => eu_a8_04(h),
        "A9-01" => eu_a9_01(h),
        "A9-02" => eu_a9_02(h),
        "A9-03" => eu_a9_03(h),
        "A9-04" => eu_a9_04(h),
        "A9-05" => eu_a9_05(h),
        "A10-01" => eu_a10_01(h),
        "A10-02" => eu_a10_02(h),
        "A10-03" => eu_a10_03(h),
        "A11-01" => eu_a11_01(h),
        "A11-02" => eu_a11_02(h),
        other => Err(format!("no scenario implemented for {other}")),
    }
}

fn eu_a1_01(h: &mut Harness) -> R {
    let empty = h.runner.talk_no_save(&["start"]);
    expect_code(&empty, 1)?;
    expect_contains(&empty, "talkdnd new")?;
    let slot = h.new_save("5e-srd", DATE_2014)?;
    h.save2014 = slot.clone();
    ok(format!(
        "empty start exit 1 guided to `new`; created {slot}"
    ))
}

fn eu_a1_02(h: &mut Harness) -> R {
    let slot = h.ensure_yier()?;
    let out = h.runner.talk(&slot, &["char", "Yier"]);
    expect_code(&out, 0)?;
    expect_contains(&out, "HP 12/12")?;
    ok("2014 fighter chargen validated with 0 errors, sheet written and confirmed")
}

fn eu_a1_03(h: &mut Harness) -> R {
    let slot = h.ensure_lila()?;
    let out = h.runner.talk(&slot, &["char", "Lila", "spells"]);
    expect_code(&out, 0)?;
    expect_contains(&out, "已准备（2/4）")?;
    expect_contains(&out, "magic-missile")?;
    ok("2024 wizard chargen confirmed; prepare hint and spells sync populated the combat block")
}

fn eu_a1_04(h: &mut Harness) -> R {
    let slot = h.new_save("5e-full", "2099-01-03")?;
    let start = h.runner.talk(&slot, &["start", "--no-pdf2md"]);
    expect_code(&start, 1)?;
    expect_contains(&start, "完整规则书")?;
    expect_contains(&start, "Player's Handbook")?;
    let packs = h.runner.talk(&slot, &["library", "packs"]);
    expect_code(&packs, 0)?;
    expect_contains(&packs, "full-2014-phb")?;
    ok("missing FULL books fail closed by name; `library packs` still reports status")
}

fn eu_a1_05(h: &mut Harness) -> R {
    let slot = h.new_save("2014", "2099-01-04")?;
    let start = h.runner.talk(&slot, &["start", "--no-pdf2md"]);
    expect_code(&start, 0)?;
    expect_contains(&start, "规则集：**5e SRD**")?;
    let meta = read(&h.runner.save_dir(&slot).join("save-meta.yaml"))?;
    if !meta.contains("schema: 10") {
        return Err(format!(
            "save-meta.yaml is not schema 10:\n{}",
            meta.lines().take(10).collect::<Vec<_>>().join("\n")
        ));
    }
    ok("legacy `--ruleset 2014` migrated to 5e SRD and schema 10")
}

fn eu_a2_01(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let scene = h.runner.talk(&save, &["scene", "Gatehouse at dusk"]);
    expect_code(&scene, 0)?;
    expect_contains(&scene, "场景：Gatehouse at dusk")?;
    let known = h.runner.talk(&save, &["known"]);
    expect_code(&known, 0)?;
    expect_contains(&known, "Gatehouse at dusk")?;
    ok("scene recorded and `known` reflects the current scene")
}

fn eu_a2_02(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    for args in [
        vec!["time", "enable"],
        vec!["time", "set", "--date", "Day 1", "--phase", "evening"],
        vec!["time", "advance", "--hours", "2"],
    ] {
        let out = h.runner.talk(&save, &args);
        expect_code(&out, 0)?;
    }
    let show = h.runner.talk(&save, &["time", "show"]);
    expect_code(&show, 0)?;
    expect_contains(&show, "已过天数：0.083")?;
    expect_contains(&show, "日期：Day 1")?;
    expect_contains(&show, "时段：evening")?;
    ok("world time enabled, date/phase set, +2h persisted across processes")
}

fn eu_a2_03(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let out = h
        .runner
        .talk_seeded(&save, 7, &["check", "Yier", "perception", "--dc", "12"]);
    expect_code(&out, 0)?;
    expect_contains(&out, "1d20(9)+3=12 vs DC 12 PASS")?;
    let rolls = read(&h.runner.save_dir(&save).join("rolls.log"))?;
    expect_text_contains(&rolls, "1d20(9)+3=12")?;
    ok("perception check rolled 1d20(9)+3=12 vs DC 12 and logged the raw die")
}

fn eu_a2_04(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let out = h
        .runner
        .talk_seeded(&save, 7, &["oracle", "yes-no", "Is the gate open?"]);
    expect_code(&out, 0)?;
    let answer = out.stdout.trim();
    if answer != "yes" && answer != "no" {
        return Err(format!(
            "oracle did not return yes/no: {:?}\n  command: {}",
            answer,
            out.argv.join(" ")
        ));
    }
    ok(format!(
        "oracle yes-no returned {answer} through the dice engine"
    ))
}

fn eu_a2_05(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let plan = h.runner.talk(
        &save,
        &[
            "travel",
            "plan",
            "--days",
            "1",
            "--pace",
            "normal",
            "--terrain",
            "difficult",
        ],
    );
    expect_code(&plan, 0)?;
    expect_contains(&plan, "12 英里")?;
    let commit = h.runner.talk(
        &save,
        &[
            "travel",
            "commit",
            "--days",
            "1",
            "--pace",
            "normal",
            "--terrain",
            "difficult",
            "--from",
            "Gatehouse",
            "--to",
            "Old Well",
        ],
    );
    expect_code(&commit, 0)?;
    expect_contains(&commit, "已提交旅行")?;
    let clock = h.runner.talk(&save, &["time", "show"]);
    expect_code(&clock, 0)?;
    expect_contains(&clock, "已过天数：1.")?;
    let rejected = h.runner.talk(
        &save,
        &[
            "travel",
            "plan",
            "--days",
            "1",
            "--pace",
            "normal",
            "--terrain",
            "open",
            "--good-road",
        ],
    );
    expect_code(&rejected, 2)?;
    expect_contains(&rejected, "不支持 --good-road")?;
    Ok((
        Verdict::M3,
        "travel plan/commit (2014 difficult terrain) works; weather/foraging stays a DM M3 ruling"
            .into(),
    ))
}

fn eu_a3_01(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let out = h
        .runner
        .talk_seeded(&save, 7, &["check", "Yier", "persuasion", "--dc", "15"]);
    expect_code(&out, 0)?;
    expect_contains(&out, "vs DC 15")?;
    expect_contains(&out, "1d20")?;
    let rolls = read(&h.runner.save_dir(&save).join("rolls.log"))?;
    expect_text_contains(&rolls, "persuasion")?;
    ok("persuasion check resolved and logged; narrative consequence remains DM M2")
}

fn eu_a3_02(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let npc = h.runner.talk(
        &save,
        &[
            "entity",
            "add",
            "--type",
            "npc",
            "--name",
            "Daria",
            "--attitude",
            "indifferent",
        ],
    );
    expect_code(&npc, 0)?;
    expect_contains(&npc, "E-001")?;
    let place = h.runner.talk(
        &save,
        &["entity", "add", "--type", "location", "--name", "Old Well"],
    );
    expect_code(&place, 0)?;
    expect_contains(&place, "E-002")?;
    let relation = h.runner.talk(
        &save,
        &[
            "relation",
            "add",
            "--type",
            "located_at",
            "--from",
            "Daria",
            "--to",
            "Old Well",
        ],
    );
    expect_code(&relation, 0)?;
    expect_contains(&relation, "R-001")?;
    let context = h.runner.talk(&save, &["relation", "context", "Daria"]);
    expect_code(&context, 0)?;
    expect_contains(&context, "R-001")?;
    ok("entities E-001/E-002 and relation R-001 persisted with a context summary")
}

fn eu_a3_03(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let reveal = h.runner.talk(
        &save,
        &[
            "reveal",
            "add",
            "The gate tax was added by the town council",
            "--source",
            "NPC",
            "--tag",
            "npc:E-001",
        ],
    );
    expect_code(&reveal, 0)?;
    expect_contains(&reveal, "揭示 #1")?;
    let known = h.runner.talk(&save, &["known"]);
    expect_code(&known, 0)?;
    expect_contains(&known, "The gate tax was added by the town council")?;
    ok("reveal #1 written and mirrored into `known`")
}

fn eu_a3_04(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let search = h
        .runner
        .talk(&save, &["knowledge", "search", "well", "--scope", "save"]);
    expect_code(&search, 0)?;
    expect_contains(&search, "id: save:entity:E-002")?;
    expect_contains(&search, "authority: save")?;
    let cite = h
        .runner
        .talk(&save, &["knowledge", "cite", "save:entity:E-002"]);
    expect_code(&cite, 0)?;
    expect_contains(&cite, "entities.yaml · E-002")?;
    let context = h
        .runner
        .talk(&save, &["knowledge", "context", "save:entity:E-002"]);
    expect_code(&context, 0)?;
    expect_contains(&context, "save:entity:E-002")?;
    ok("knowledge search/cite/context returned stable save:entity id, authority and citation")
}

fn eu_a3_05(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let term = "cellar ledger";
    let add = h.runner.talk(
        &save,
        &[
            "secret",
            "add",
            term,
            "--chapter",
            "1",
            "--note",
            "hidden under the gatehouse",
        ],
    );
    expect_code(&add, 0)?;
    let hit = h.runner.talk(
        &save,
        &[
            "guard",
            "The trapdoor leads to the cellar ledger and nothing else.",
        ],
    );
    expect_code(&hit, 1)?;
    expect_contains(&hit, "剧透词")?;
    let clean = h
        .runner
        .talk(&save, &["guard", "You see the gate and the guards."]);
    expect_code(&clean, 0)?;
    expect_contains(&clean, "clean")?;
    ok("secret term flagged with exit 1; rewritten narration exits 0")
}

fn eu_a3_06(h: &mut Harness) -> R {
    let save = h.ensure_lila()?;
    let npc = h.runner.talk(
        &save,
        &[
            "entity",
            "add",
            "--type",
            "npc",
            "--name",
            "Daria",
            "--attitude",
            "indifferent",
        ],
    );
    expect_code(&npc, 0)?;
    let by_npc = h.runner.talk_seeded(
        &save,
        7,
        &[
            "check",
            "Lila",
            "persuasion",
            "--npc",
            "Daria",
            "--dc",
            "15",
        ],
    );
    expect_code(&by_npc, 0)?;
    expect_contains(&by_npc, "2024 NPC E-001")?;
    let by_attitude = h.runner.talk_seeded(
        &save,
        7,
        &[
            "check",
            "Lila",
            "persuasion",
            "--attitude",
            "indifferent",
            "--dc",
            "15",
        ],
    );
    expect_code(&by_attitude, 0)?;
    expect_contains(&by_attitude, "2024 态度")?;
    let save14 = h.ensure_yier()?;
    let refused = h.runner.talk_seeded(
        &save14,
        7,
        &[
            "check",
            "Yier",
            "persuasion",
            "--npc",
            "Daria",
            "--dc",
            "15",
        ],
    );
    expect_code(&refused, 1)?;
    expect_contains(&refused, "仅适用于 2024")?;
    Ok((
        Verdict::M3,
        "2024 --npc/--attitude work and 2014 refuses them; group checks/downtime stay DM M3".into(),
    ))
}

fn combat_quick(
    h: &mut Harness,
    save: &str,
    state: &str,
    seed: u64,
    foe: &str,
    distance: u32,
) -> Result<(), String> {
    let out = h.runner.combat_seeded(
        save,
        state,
        seed,
        &[],
        &["quick", "--foe", foe, "--distance", &distance.to_string()],
    );
    expect_code(&out, 0)?;
    expect_contains(&out, "combatants")?;
    Ok(())
}

fn combat_init(h: &mut Harness, save: &str, state: &str, pairs: &[&str]) -> Result<(), String> {
    let mut args = vec!["init"];
    for pair in pairs {
        args.push("--set");
        args.push(pair);
    }
    let out = h.runner.combat(save, state, &[], &args);
    expect_code(&out, 0)?;
    Ok(())
}

fn eu_a4_01(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    combat_quick(h, &save, "a401", 11, "guard", 30)?;
    combat_init(h, &save, "a401", &["Yier=20", "Guard=10"])?;
    let status = h.runner.combat(&save, "a401", &[], &["status"]);
    expect_code(&status, 0)?;
    expect_contains(&status, "Round 1 - Yier's turn")?;
    expect_contains(&status, "Yier party HP 12/12 AC 19")?;
    ok("quick encounter has 2 combatants; initiative and the current turn are visible")
}

fn eu_a4_02(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    combat_quick(h, &save, "a402", 11, "guard@near", 5)?;
    combat_init(h, &save, "a402", &["Yier=20", "Guard=10"])?;
    let out = h
        .runner
        .combat_seeded(&save, "a402", 21, &[], &["move", "Yier", "far"]);
    expect_code(&out, 0)?;
    expect_contains(&out, "opportunity attack")?;
    expect_contains(&out, "Guard attacks Yier")?;
    let status = h.runner.combat(&save, "a402", &[], &["status"]);
    expect_contains(&status, "far")?;
    ok("square-by-square move left reach and resolved the opportunity attack")
}

fn eu_a4_03(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    combat_quick(h, &save, "a403", 11, "guard@near", 5)?;
    combat_init(h, &save, "a403", &["Yier=20", "Guard=10"])?;
    let hit = h.runner.combat_seeded(
        &save,
        "a403",
        1,
        &[],
        &["attack", "Yier", "Guard", "--unarmed"],
    );
    expect_code(&hit, 0)?;
    expect_contains(&hit, "HIT")?;
    expect_contains(&hit, "Guard takes")?;
    let second = h.runner.combat_seeded(
        &save,
        "a403",
        2,
        &[],
        &["attack", "Yier", "Guard", "--unarmed"],
    );
    expect_code(&second, 1)?;
    expect_contains(&second, "no Attack action attacks left")?;
    ok("unarmed strike hit and dealt damage; a second Attack action was refused")
}

fn eu_a4_04(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    combat_quick(h, &save, "a404", 11, "guard@near", 5)?;
    combat_init(h, &save, "a404", &["Yier=20", "Guard=10"])?;
    let out = h
        .runner
        .combat_seeded(&save, "a404", 1, &[], &["grapple", "Yier", "Guard"]);
    expect_code(&out, 0)?;
    expect_contains(&out, "PASS")?;
    expect_contains(&out, "grappled")?;
    let status = h.runner.combat(&save, "a404", &[], &["status"]);
    expect_contains(&status, "grappled")?;
    ok("2014 Athletics contest grappled the guard (22 vs 21)")
}

fn eu_a4_05(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    combat_quick(h, &save, "a405", 11, "guard@near", 5)?;
    combat_init(h, &save, "a405", &["Yier=20", "Guard=10"])?;
    let out = h.runner.combat_seeded(
        &save,
        "a405",
        1,
        &[],
        &["shove", "Yier", "Guard", "--mode", "knock-down"],
    );
    expect_code(&out, 0)?;
    expect_contains(&out, "PASS")?;
    expect_contains(&out, "prone")?;
    let status = h.runner.combat(&save, "a405", &[], &["status"]);
    expect_contains(&status, "prone")?;
    ok("2014 shove contest knocked the guard prone")
}

fn eu_a4_06(h: &mut Harness) -> R {
    let save = h.ensure_lila()?;
    combat_quick(h, &save, "a406a", 11, "guard@near", 5)?;
    combat_init(h, &save, "a406a", &["Lila=20", "Guard=10"])?;
    let pass = h
        .runner
        .combat_seeded(&save, "a406a", 1, &[], &["grapple", "Lila", "Guard"]);
    expect_code(&pass, 0)?;
    expect_contains(&pass, "PASS")?;
    expect_contains(&pass, "fails to grapple")?;
    combat_quick(h, &save, "a406b", 11, "guard@near", 5)?;
    combat_init(h, &save, "a406b", &["Lila=20", "Guard=10"])?;
    let fail = h
        .runner
        .combat_seeded(&save, "a406b", 2, &[], &["grapple", "Lila", "Guard"]);
    expect_code(&fail, 0)?;
    expect_contains(&fail, "FAIL")?;
    expect_contains(&fail, "grappled")?;
    let status = h.runner.combat(&save, "a406b", &[], &["status"]);
    expect_contains(&status, "grappled")?;
    ok("2024 grapple: target save PASS leaves it free; FAIL applies grappled")
}

fn eu_a4_07(h: &mut Harness) -> R {
    let save = h.ensure_lila()?;
    combat_quick(h, &save, "a407a", 11, "guard@near", 5)?;
    combat_init(h, &save, "a407a", &["Lila=20", "Guard=10"])?;
    let pass = h.runner.combat_seeded(
        &save,
        "a407a",
        1,
        &[],
        &["shove", "Lila", "Guard", "--mode", "knock-down"],
    );
    expect_code(&pass, 0)?;
    expect_contains(&pass, "PASS")?;
    expect_contains(&pass, "fails to shove")?;
    combat_quick(h, &save, "a407b", 11, "guard@near", 5)?;
    combat_init(h, &save, "a407b", &["Lila=20", "Guard=10"])?;
    let fail = h.runner.combat_seeded(
        &save,
        "a407b",
        2,
        &[],
        &["shove", "Lila", "Guard", "--mode", "knock-down"],
    );
    expect_code(&fail, 0)?;
    expect_contains(&fail, "FAIL")?;
    expect_contains(&fail, "prone")?;
    let status = h.runner.combat(&save, "a407b", &[], &["status"]);
    expect_contains(&status, "prone")?;
    ok("2024 shove: target save PASS leaves it standing; FAIL applies prone")
}

fn eu_a4_08(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    combat_quick(h, &save, "a408", 11, "guard@near", 5)?;
    combat_init(h, &save, "a408", &["Yier=20", "Guard=10"])?;
    let cond = h
        .runner
        .combat(&save, "a408", &[], &["condition", "add", "Yier", "prone"]);
    expect_code(&cond, 0)?;
    let damage = h
        .runner
        .combat_seeded(&save, "a408", 1, &[], &["damage", "Yier", "20"]);
    expect_code(&damage, 0)?;
    expect_contains(&damage, "drops to 0 HP")?;
    let status = h.runner.combat(&save, "a408", &[], &["status"]);
    expect_contains(&status, "unconscious")?;
    let roll = h
        .runner
        .talk(&save, &["char", "Yier", "death-save", "roll"]);
    expect_code(&roll, 0)?;
    expect_contains(&roll, "死亡豁免")?;
    let rolls = read(&h.runner.save_dir(&save).join("rolls.log"))?;
    if !rolls.contains("死亡豁免") {
        return Err("death save was not written to rolls.log".to_string());
    }
    let rest = h.runner.talk(&save, &["char", "Yier", "rest", "long"]);
    expect_code(&rest, 0)?;
    expect_contains(&rest, "HP 12/12")?;
    let after = h.runner.talk(&save, &["char", "Yier"]);
    expect_contains(&after, "HP 12/12")?;
    expect_not_contains(&after, "unconscious")?;
    ok("condition/damage/death save logged; long rest restored HP and cleared unconscious")
}

fn caster_fixture(h: &Harness, save: &str) -> Result<(), String> {
    let dir = h.runner.save_dir(save).join("combat").join("fixture-lib");
    fs::create_dir_all(&dir).map_err(|err| format!("create {}: {err}", dir.display()))?;
    let body = "creatures:\n  - id: caster\n    name: Caster\n    kind: monster\n    side: enemy\n    hp: 40\n    resources: {spell-slot-1: {max: 2, recharge: long}}\n    actions: [{ref: magic-missile}]\n";
    fs::write(dir.join("caster.yaml"), body)
        .map_err(|err| format!("write caster fixture: {err}"))?;
    Ok(())
}

fn long_rest(h: &mut Harness, save: &str) -> Result<(), String> {
    let out = h.runner.talk(save, &["char", "Lila", "rest", "long"]);
    expect_code(&out, 0)
}

fn eu_a5_01(h: &mut Harness) -> R {
    let save = h.ensure_lila()?;
    long_rest(h, &save)?;
    combat_quick(h, &save, "a501", 11, "guard", 30)?;
    combat_init(h, &save, "a501", &["Lila=20", "Guard=10"])?;
    let cast = h.runner.combat_seeded(
        &save,
        "a501",
        21,
        &[],
        &["cast", "Lila", "magic-missile", "Guard"],
    );
    expect_code(&cast, 0)?;
    expect_contains(&cast, "spends 1 spell-slot-1")?;
    expect_contains(&cast, "Guard takes")?;
    let status = h.runner.combat(&save, "a501", &[], &["status"]);
    expect_contains(&status, "spell-slot-1 1/2")?;
    ok("magic missile spent one slot, rolled three darts and totalled the damage")
}

fn eu_a5_02(h: &mut Harness) -> R {
    let save = h.ensure_lila()?;
    long_rest(h, &save)?;
    let quick = h.runner.combat_seeded(
        &save,
        "a502",
        11,
        &[],
        &[
            "quick",
            "--foe",
            "guard",
            "--foe",
            "mimic",
            "--distance",
            "30",
        ],
    );
    expect_code(&quick, 0)?;
    combat_init(h, &save, "a502", &["Lila=20", "Guard=10", "Mimic=5"])?;
    let cast = h.runner.combat_seeded(
        &save,
        "a502",
        22,
        &[],
        &["cast", "Lila", "magic-missile", "Guard", "Mimic", "Guard"],
    );
    expect_code(&cast, 0)?;
    expect_contains(&cast, "Guard takes 7 damage")?;
    expect_contains(&cast, "Mimic takes 5 damage")?;
    let status = h.runner.combat(&save, "a502", &[], &["status"]);
    expect_contains(&status, "spell-slot-1 1/2")?;
    ok("magic missile split darts across two targets and spent one slot (2 -> 1)")
}

fn eu_a5_03(h: &mut Harness) -> R {
    let save = h.ensure_lila()?;
    caster_fixture(h, &save)?;
    let lib = h.runner.save_dir(&save).join("combat").join("fixture-lib");
    let lib_arg = lib.display().to_string();
    let globals = ["--lib", lib_arg.as_str()];
    long_rest(h, &save)?;
    let quick = h.runner.combat_seeded(
        &save,
        "a503",
        11,
        &globals,
        &["quick", "--foe", "caster", "--distance", "30"],
    );
    expect_code(&quick, 0)?;
    let init = h.runner.combat(
        &save,
        "a503",
        &globals,
        &["init", "--set", "Lila=20", "--set", "Caster=10"],
    );
    expect_code(&init, 0)?;
    let next = h.runner.combat(&save, "a503", &globals, &["next"]);
    expect_code(&next, 0)?;
    let cast = h.runner.combat_seeded(
        &save,
        "a503",
        21,
        &globals,
        &["cast", "Caster", "magic-missile", "Lila"],
    );
    expect_code(&cast, 0)?;
    expect_contains(&cast, "can use Shield")?;
    let status = h
        .runner
        .combat(&save, "a503", &globals, &["status", "--json"]);
    let id = pending_id(&status.stdout)
        .ok_or_else(|| format!("no pending reaction in:\n{}", status.excerpt(20)))?;
    let take = h
        .runner
        .combat(&save, "a503", &globals, &["reaction", &id, "take"]);
    expect_code(&take, 0)?;
    expect_contains(&take, "Lila uses Shield")?;
    let after = h.runner.combat(&save, "a503", &globals, &["status"]);
    expect_contains(&after, "shielded")?;
    let again = h
        .runner
        .combat(&save, "a503", &globals, &["reaction", &id, "take"]);
    expect_code(&again, 1)?;
    expect_contains(&again, "no player reaction is pending")?;
    ok("Shield pending reaction resolved once; duplicate take exited 1")
}

fn eu_a5_04(h: &mut Harness) -> R {
    let save = h.ensure_lila()?;
    long_rest(h, &save)?;
    combat_quick(h, &save, "a504", 11, "guard@near", 5)?;
    combat_init(h, &save, "a504", &["Lila=20", "Guard=10"])?;
    let ready = h.runner.combat(
        &save,
        "a504",
        &[],
        &[
            "ready",
            "Lila",
            "--on",
            "attacked",
            "--trigger",
            "attacked by an enemy",
            "--ability",
            "fire-bolt",
        ],
    );
    expect_code(&ready, 0)?;
    let next = h.runner.combat(&save, "a504", &[], &["next"]);
    expect_code(&next, 0)?;
    let attack =
        h.runner
            .combat_seeded(&save, "a504", 2, &[], &["attack", "Guard", "Lila", "spear"]);
    expect_code(&attack, 0)?;
    expect_contains(&attack, "can use Ready")?;
    let status = h.runner.combat(&save, "a504", &[], &["status", "--json"]);
    let id = pending_id(&status.stdout)
        .ok_or_else(|| format!("no pending reaction in:\n{}", status.excerpt(20)))?;
    let take = h
        .runner
        .combat(&save, "a504", &[], &["reaction", &id, "take"]);
    expect_code(&take, 0)?;
    expect_contains(&take, "Lila uses Fire Bolt")?;
    expect_contains(&take, "uses their reaction")?;
    ok("ready --on attacked produced a pending response; take cast fire bolt and spent the reaction")
}

fn eu_a5_05(h: &mut Harness) -> R {
    let save = h.ensure_lila()?;
    caster_fixture(h, &save)?;
    let lib = h.runner.save_dir(&save).join("combat").join("fixture-lib");
    let lib_arg = lib.display().to_string();
    let globals = ["--lib", lib_arg.as_str()];
    long_rest(h, &save)?;
    let quick = h.runner.combat_seeded(
        &save,
        "a505",
        11,
        &globals,
        &["quick", "--foe", "caster", "--distance", "30"],
    );
    expect_code(&quick, 0)?;
    let init = h.runner.combat(
        &save,
        "a505",
        &globals,
        &["init", "--set", "Lila=20", "--set", "Caster=10"],
    );
    expect_code(&init, 0)?;
    let next = h.runner.combat(&save, "a505", &globals, &["next"]);
    expect_code(&next, 0)?;
    let cast = h.runner.combat_seeded(
        &save,
        "a505",
        21,
        &globals,
        &["cast", "Caster", "magic-missile", "Lila"],
    );
    expect_code(&cast, 0)?;
    let status = h
        .runner
        .combat(&save, "a505", &globals, &["status", "--json"]);
    let id = pending_id(&status.stdout).ok_or_else(|| {
        format!(
            "no pending reaction after restart in:\n{}",
            status.excerpt(20)
        )
    })?;
    let take = h
        .runner
        .combat(&save, "a505", &globals, &["reaction", &id, "take"]);
    expect_code(&take, 0)?;
    let again = h
        .runner
        .combat(&save, "a505", &globals, &["reaction", &id, "take"]);
    expect_code(&again, 1)?;
    let after = h
        .runner
        .combat(&save, "a505", &globals, &["status", "--json"]);
    if after.stdout.contains("\"pending_reaction\": {") {
        return Err("pending reaction survived a completed take".to_string());
    }
    ok("pending reaction id/round survived a new process; take resolved once and repeat was refused")
}

fn eu_a5_06(h: &mut Harness) -> R {
    let save = h.ensure_lila()?;
    let loot = h.runner.talk(
        &save,
        &[
            "loot",
            "add",
            "--gp",
            "100",
            "--to",
            "lila",
            "--reason",
            "acceptance funding",
        ],
    );
    expect_code(&loot, 0)?;
    // Burning Hands is no longer an "unmodelled spell" representative: since
    // #484 a caster-origin cone requires aiming at a creature and the damage
    // resolves structurally, so it would exercise the aiming path instead of
    // the M3 "DM settles it" path. False Life was similarly automated in Wave
    // B7 (v1.18.0, #570) via Effect::TempHp, and Mage Armor targets
    // `creature/ally` (demanding an explicit target argument). Detect Magic is
    // a level-1 wizard spell that is self-targeted, action-cast, and note-only,
    // keeping the scenario to one cast on the M3 manual-settlement path.
    let scribe = h
        .runner
        .talk(&save, &["char", "Lila", "scribe", "detect-magic"]);
    expect_code(&scribe, 0)?;
    let prepare = h
        .runner
        .talk(&save, &["char", "Lila", "prepare", "detect-magic"]);
    expect_code(&prepare, 0)?;
    let sync = h.runner.talk(&save, &["char", "Lila", "spells", "sync"]);
    expect_code(&sync, 0)?;
    combat_quick(h, &save, "a506", 11, "guard", 30)?;
    combat_init(h, &save, "a506", &["Lila=20", "Guard=10"])?;
    let unconfirmed =
        h.runner
            .combat_seeded(&save, "a506", 1, &[], &["cast", "Lila", "detect-magic"]);
    expect_code(&unconfirmed, 1)?;
    expect_contains(&unconfirmed, "manual settlement")?;
    expect_contains(&unconfirmed, "--confirm-manual")?;
    let confirmed = h.runner.combat_seeded(
        &save,
        "a506",
        1,
        &[],
        &["cast", "Lila", "detect-magic", "--confirm-manual"],
    );
    expect_code(&confirmed, 0)?;
    expect_contains(&confirmed, "MANUAL CONFIRMED")?;
    Ok((
        Verdict::M3,
        "note-only spells (e.g. Detect Magic) still need --confirm-manual; dispel magic and other unmodelled effects remain DM M3 rulings".into(),
    ))
}

fn eu_a5_07(h: &mut Harness) -> R {
    let save = h.ensure_lila()?;
    long_rest(h, &save)?;
    let enable = h.runner.talk(&save, &["time", "enable"]);
    expect_code(&enable, 0)?;
    let start = h
        .runner
        .talk(&save, &["time", "casting", "start", "lila", "mending"]);
    expect_code(&start, 0)?;
    expect_contains(&start, "开始 mending（60 秒）")?;
    let status = h.runner.talk(&save, &["time", "casting", "status"]);
    let id = casting_id(&status.stdout)
        .ok_or_else(|| format!("no casting id in:\n{}", status.excerpt(10)))?;
    combat_quick(h, &save, "a507", 11, "guard", 30)?;
    combat_init(h, &save, "a507", &["Lila=20", "Guard=10"])?;
    let advance = h
        .runner
        .talk(&save, &["time", "advance", "--seconds", "48"]);
    expect_code(&advance, 0)?;
    let enter = h.runner.talk(&save, &["time", "casting", "enter", "a507"]);
    expect_code(&enter, 0)?;
    let cont = h
        .runner
        .combat(&save, "a507", &[], &["long-cast", "continue", &id]);
    expect_code(&cont, 0)?;
    expect_contains(&cont, "54 of 60")?;
    let leave = h.runner.talk(&save, &["time", "casting", "leave"]);
    expect_code(&leave, 0)?;
    let advance6 = h.runner.talk(&save, &["time", "advance", "--seconds", "6"]);
    expect_code(&advance6, 0)?;
    let finish = h.runner.talk(
        &save,
        &["time", "casting", "finish", &id, "--confirm-manual"],
    );
    expect_code(&finish, 0)?;
    expect_contains(&finish, "MANUAL CONFIRMED")?;
    let done = h.runner.talk(&save, &["time", "casting", "status"]);
    expect_contains(&done, "60/60")?;
    expect_contains(&done, "completed")?;
    ok("exploration -> combat -> restart long cast completed 60/60 and paid once")
}

fn eu_a6_01(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let add = h.runner.talk(
        &save,
        &[
            "xp",
            "add",
            "300",
            "--category",
            "combat",
            "--reason",
            "acceptance gatehouse",
        ],
    );
    expect_code(&add, 0)?;
    expect_contains(&add, "level 2 threshold")?;
    let show = h.runner.talk(&save, &["xp", "show"]);
    expect_code(&show, 0)?;
    expect_contains(&show, "300 XP, next 300")?;
    ok("300 XP crossed the level 2 threshold and `xp show` reports the next 300")
}

fn eu_a6_02(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let up = h.runner.talk(&save, &["level-up", "Yier"]);
    expect_code(&up, 0)?;
    expect_contains(&up, "level 2: HP 12 → 20")?;
    expect_contains(&up, "Action Surge")?;
    let sheet = h.runner.talk(&save, &["char", "Yier"]);
    expect_contains(&sheet, "HP 20/20")?;
    ok("level-up raised HP 12 -> 20, proficiency and Action Surge")
}

fn eu_a6_03(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let quick = h.runner.combat_seeded(
        &save,
        "a603",
        11,
        &[],
        &["quick", "--foe", "guard", "--distance", "30"],
    );
    expect_code(&quick, 0)?;
    expect_contains(&quick, "Party state loaded: Yier HP 20/20")?;
    ok("a new encounter loaded the leveled Yier at maxHP 20")
}

fn eu_a6_04(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let submit = h.runner.talk(
        &save,
        &[
            "advancement",
            "submit",
            "--level-up",
            "Yier",
            "--select-opportunity",
            "asi",
            "--preview-id",
            "0000000000000000000000000000000000000000000000000000000000000000",
        ],
    );
    expect_code(&submit, 1)?;
    expect_contains(&submit, "schema 10")?;
    let recover = h.runner.talk(&save, &["advancement", "recover"]);
    expect_code(&recover, 1)?;
    expect_contains(&recover, "无法判定")?;

    let sheet = h.runner.save_dir(&save).join("sheets").join("yier.yaml");
    let body = read(&sheet)?;
    let edited = body.replace(
        "dm_notes: ''",
        "dm_notes: 'audited acceptance edit: no ASI selector on this platform'",
    );
    if edited == body {
        return Err("could not find the dm_notes field for the audited hand edit".to_string());
    }
    fs::write(&sheet, edited).map_err(|err| format!("hand edit {}: {err}", sheet.display()))?;

    let status = h.runner.talk(&save, &["integrity", "status"]);
    expect_code(&status, 0)?;
    expect_contains(&status, "changed outside the tools")?;
    expect_contains(&status, "sheets/yier.yaml")?;
    let accept = h.runner.talk(
        &save,
        &[
            "integrity",
            "accept",
            "--reason",
            "audited manual ASI/feat edit for acceptance",
        ],
    );
    expect_code(&accept, 0)?;
    expect_contains(&accept, "accepted")?;
    let clean = h.runner.talk(&save, &["integrity", "status"]);
    expect_contains(&clean, "integrity: OK")?;
    Ok((
        Verdict::M35,
        "Windows advancement submit refuses cleanly; audited hand edit is detected then accepted"
            .into(),
    ))
}

fn eu_a7_01(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let text = h.runner.talk(&save, &["checkpoint", "Gatehouse cleared"]);
    expect_code(&text, 0)?;
    expect_contains(&text, "checkpoint appended")?;
    let list = h.runner.talk(&save, &["checkpoint", "list"]);
    expect_code(&list, 0)?;
    ok("text checkpoint appended to the newest session log; `checkpoint list` still works")
}

fn eu_a7_02(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let snap = h.runner.talk(
        &save,
        &["checkpoint", "snapshot", "--reason", "acceptance baseline"],
    );
    expect_code(&snap, 0)?;
    let id = checkpoint_id(&snap.stdout)
        .ok_or_else(|| format!("no checkpoint id in:\n{}", snap.excerpt(10)))?;
    let list = h.runner.talk(&save, &["checkpoint", "list"]);
    expect_contains(&list, &id)?;
    let diff = h.runner.talk(&save, &["snapshot", "diff", &id, "current"]);
    expect_code(&diff, 0)?;
    expect_contains(&diff, "snapshot diff")?;
    ok(format!("snapshot {id} created and diffed against current"))
}

fn eu_a7_03(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let list = h.runner.talk(&save, &["checkpoint", "list"]);
    let id = list
        .stdout
        .lines()
        .find(|line| !line.trim().is_empty())
        .and_then(|line| line.split_whitespace().next())
        .map(str::to_string)
        .ok_or_else(|| format!("no checkpoint id in list:\n{}", list.excerpt(10)))?;
    let restore = h
        .runner
        .talk(&save, &["checkpoint", "restore", &id, "--yes"]);
    expect_code(&restore, 0)?;
    expect_contains(&restore, "备份当前存档")?;
    let check = h.runner.talk(&save, &["check"]);
    expect_code(&check, 0)?;
    expect_contains(&check, "integrity: OK")?;
    ok("restore backed up the save first, replaced the snapshot and `check` stayed OK")
}

fn eu_a7_04(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let start = h.runner.talk(&save, &["start", "--no-pdf2md"]);
    expect_code(&start, 0)?;
    expect_contains(&start, "队伍")?;
    expect_contains(&start, "最后检查点")?;
    expect_contains(&start, "Yier")?;
    let check = h.runner.talk(&save, &["check"]);
    expect_code(&check, 0)?;
    expect_contains(&check, "integrity: OK")?;
    ok("fresh-process `start` echoed party/checkpoints and `check` reported integrity OK")
}

fn eu_a8_01(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let first = h
        .runner
        .talk(&save, &["memory", "add", "The party owes Daria a favor"]);
    expect_code(&first, 0)?;
    expect_contains(&first, "M-001")?;
    let second = h.runner.talk(
        &save,
        &[
            "memory",
            "add",
            "DM note: the well hides a door",
            "--source",
            "manual",
        ],
    );
    expect_code(&second, 0)?;
    expect_contains(&second, "M-002")?;
    let player = h.runner.talk(&save, &["memory", "list"]);
    expect_contains(&player, "M-001")?;
    expect_not_contains(&player, "M-002")?;
    let dm = h.runner.talk(&save, &["memory", "list", "--all"]);
    expect_contains(&dm, "M-001")?;
    expect_contains(&dm, "M-002")?;
    ok("memory M-001/M-002 persisted; the player view hides the manual entry")
}

fn eu_a8_02(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let enable = h.runner.talk(&save, &["time", "enable"]);
    expect_code(&enable, 0)?;
    let first = h.runner.talk(
        &save,
        &[
            "time",
            "event",
            "add",
            "--due",
            "Day 2",
            "--title",
            "Tax collector arrives",
        ],
    );
    expect_code(&first, 0)?;
    expect_contains(&first, "EV-001")?;
    let second = h.runner.talk(
        &save,
        &[
            "time",
            "event",
            "add",
            "--due",
            "Day 3",
            "--title",
            "Hidden ritual",
            "--dm-only",
        ],
    );
    expect_code(&second, 0)?;
    let player = h.runner.talk(&save, &["time", "event", "list"]);
    expect_contains(&player, "Tax collector arrives")?;
    expect_not_contains(&player, "Hidden ritual")?;
    let dm = h.runner.talk(&save, &["time", "event", "list", "--all"]);
    expect_contains(&dm, "Hidden ritual")?;
    let done = h.runner.talk(&save, &["time", "event", "done", "EV-001"]);
    expect_code(&done, 0)?;
    let after = h.runner.talk(&save, &["time", "event", "list", "--all"]);
    expect_contains(&after, "done")?;
    ok("EV-001 came due and was marked done; the dm_only EV stays out of the player list")
}

fn eu_a8_03(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let refused = h.runner.talk(
        &save,
        &[
            "original",
            "add",
            "--type",
            "npc",
            "--name",
            "Ash the ferryman",
        ],
    );
    expect_code(&refused, 1)?;
    expect_contains(&refused, "scope 0")?;
    let status = h.runner.talk(&save, &["original", "status"]);
    expect_code(&status, 0)?;
    expect_contains(&status, "scope 0")?;
    let up = h.runner.talk(
        &save,
        &[
            "level-up",
            "Yier",
            "--milestone",
            "--reason",
            "the gatehouse falls",
        ],
    );
    expect_code(&up, 0)?;
    expect_contains(&up, "level 3: HP 20 → 28")?;
    Ok((
        Verdict::M35,
        "scope 0 refuses original content; milestone level-up works; the chapter track stays a DM hand-written M3.5".into(),
    ))
}

fn eu_a8_04(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    for reason in ["the bridge holds", "the keep falls"] {
        let up = h.runner.talk(
            &save,
            &["level-up", "Yier", "--milestone", "--reason", reason],
        );
        expect_code(&up, 0)?;
    }
    let sheet = h.runner.talk(&save, &["char", "Yier"]);
    expect_code(&sheet, 0)?;
    expect_contains(&sheet, "HP 44/44")?;
    let start = h.runner.talk(&save, &["start", "--no-pdf2md"]);
    expect_code(&start, 0)?;
    expect_contains(&start, "maxHP 44")?;
    expect_contains(&start, "fighter 5")?;
    ok("three sessions later the same save reports level 5 / HP 44 in both `char` and `start`")
}

fn eu_a9_01(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let check = h.runner.combat_no_state(&save, &["content", "check"]);
    expect_code(&check, 0)?;
    expect_contains(&check, "content check: 0 error(s)")?;
    ok("2014 SRD content check exited 0 with 0 errors")
}

fn eu_a9_02(h: &mut Harness) -> R {
    let save = h.ensure_lila()?;
    let check = h.runner.combat_no_state(&save, &["content", "check"]);
    expect_code(&check, 0)?;
    expect_contains(&check, "content check: 0 error(s)")?;
    ok("2024 SRD content check exited 0 with 0 errors")
}

fn eu_a9_03(h: &mut Harness) -> R {
    let save14 = h.ensure_yier()?;
    let save24 = h.ensure_lila()?;
    for save in [&save14, &save24] {
        let out = h
            .runner
            .talk(save, &["knowledge", "search", "fireball", "--scope", "srd"]);
        expect_code(&out, 0)?;
        let lower = out.stdout.to_lowercase();
        if !lower.contains("fireball") || !lower.contains("authority: srd") {
            return Err(format!(
                "SRD search did not return a fireball entry with authority: srd\n  command: {}\n  output:\n{}",
                out.argv.join(" "),
                out.excerpt(20)
            ));
        }
    }
    ok("knowledge search fireball returned stable SRD ids in both editions")
}

fn eu_a9_04(h: &mut Harness) -> R {
    let save14 = h.new_save("5e-full", "2099-05-01")?;
    let packs = h.runner.talk(&save14, &["library", "packs"]);
    expect_code(&packs, 0)?;
    expect_contains(&packs, "full-2014-phb")?;
    expect_contains(&packs, "full-2024-phb")?;

    let fail14 = h.runner.talk(&save14, &["start", "--no-pdf2md"]);
    expect_code(&fail14, 1)?;
    expect_contains(&fail14, "Player's Handbook")?;
    let save24 = h.new_save("5.5e-full", "2099-05-02")?;
    let fail24 = h.runner.talk(&save24, &["start", "--no-pdf2md"]);
    expect_code(&fail24, 1)?;

    if let Some(bundle_dir) = h.bundled_assets.clone() {
        let find_lock = |dir: &Path| -> Option<PathBuf> {
            for name in ["assets-lock.json", "assets-lock.pilot.json"] {
                let p = dir.join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
            let mut matches: Vec<PathBuf> = fs::read_dir(dir)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.starts_with("assets-lock") && n.ends_with(".json"))
                })
                .collect();
            matches.sort();
            if matches.len() == 1 {
                matches.pop()
            } else {
                None
            }
        };
        let lock_src = find_lock(&bundle_dir)
            .or_else(|| bundle_dir.parent().and_then(find_lock))
            .ok_or_else(|| format!("no assets-lock*.json found in {}", bundle_dir.display()))?;
        fs::copy(&lock_src, h.root.join("assets-lock.json"))
            .map_err(|err| format!("copy lockfile: {err}"))?;
        let has_direct_zip = fs::read_dir(&bundle_dir)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| {
                e.path().is_file()
                    && e.path()
                        .extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| x.eq_ignore_ascii_case("zip"))
            });
        let from_dir = if !has_direct_zip && bundle_dir.join("archives").is_dir() {
            bundle_dir.join("archives")
        } else {
            bundle_dir.clone()
        };
        let dir_str = from_dir.to_string_lossy().into_owned();
        let install = h
            .runner
            .talk_no_save(&["asset", "install", "core", "--from-dir", &dir_str]);
        expect_code(&install, 0)?;
        let verify = h.runner.talk_no_save(&["asset", "verify"]);
        expect_code(&verify, 0)?;
    } else if let Some(pack_dir) = h.full_packs.clone() {
        copy_full_assets(h, &pack_dir)?;
    } else {
        return Ok((
            Verdict::NotRun,
            "missing FULL packs fail closed; set TALKDND_ACCEPT_BUNDLED_ASSETS=<dir> or TALKDND_ACCEPT_FULL_PACKS=<dir> to run the unlocked half".into(),
        ));
    };

    let scan = h.runner.talk(&save14, &["library", "scan"]);
    expect_code(&scan, 0)?;
    let packs = h.runner.talk(&save14, &["library", "packs"]);
    expect_code(&packs, 0)?;
    expect_contains(&packs, "full-2014-phb — 已解锁")?;
    expect_contains(&packs, "full-2024-phb — 已解锁")?;

    for (save, label) in [(&save14, "5e FULL"), (&save24, "5.5e FULL")] {
        let start = h.runner.talk(save, &["start", "--no-pdf2md"]);
        expect_code(&start, 0)?;
        expect_contains(&start, label)?;
        let content = h.runner.combat_no_state(save, &["content", "check"]);
        expect_code(&content, 0)?;
        expect_contains(&content, "content check: 0 error(s)")?;
    }
    ok("missing packs fail closed; installed/unlocked packs pass both FULL rulesets and content check")
}

fn copy_full_assets(h: &mut Harness, pack_dir: &Path) -> Result<(), String> {
    let packs_target = h.root.join("Rules").join("packs");
    fs::create_dir_all(&packs_target)
        .map_err(|err| format!("create {}: {err}", packs_target.display()))?;
    let entries = fs::read_dir(pack_dir)
        .map_err(|err| format!("read pack dir {}: {err}", pack_dir.display()))?;
    let mut copied_books: Vec<(String, String)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let Some(rest) = name.strip_prefix("full-") else {
            continue;
        };
        let Some((edition, stem)) = rest.split_once('-') else {
            continue;
        };
        if edition != "2014" && edition != "2024" {
            continue;
        }
        let Some(book) = stem
            .strip_suffix(".pack.json")
            .or_else(|| stem.strip_suffix(".pack.yaml"))
            .or_else(|| stem.strip_suffix(".pack.yml"))
        else {
            continue;
        };
        let target = packs_target.join(&name);
        if !target.exists() {
            fs::copy(&path, &target).map_err(|err| format!("copy {}: {err}", path.display()))?;
            h.created_paths.push(target);
        }
        copied_books.push((edition.to_string(), book.to_string()));
    }
    if copied_books.is_empty() {
        return Err(format!("no full-*.pack.json under {}", pack_dir.display()));
    }

    let rules = pack_dir
        .parent()
        .ok_or_else(|| format!("{} has no parent Rules directory", pack_dir.display()))?;
    for (edition, book) in copied_books {
        let Some(slug) = book_folder_slug(&book) else {
            continue;
        };
        let source = rules.join(&edition);
        let target = h.root.join("Rules").join(&edition);
        if !source.is_dir() {
            continue;
        }
        fs::create_dir_all(&target).map_err(|err| format!("create {}: {err}", target.display()))?;
        let mut matched = false;
        for entry in fs::read_dir(&source)
            .map_err(|err| format!("read {}: {err}", source.display()))?
            .flatten()
        {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !path.is_dir() || !name.contains(slug) {
                continue;
            }
            let dest = target.join(name.as_ref());
            copy_tree(&path, &dest, &mut h.created_paths)?;
            matched = true;
        }
        if !matched {
            return Err(format!(
                "no {edition} book folder containing {slug:?} under {}",
                source.display()
            ));
        }
    }
    Ok(())
}

fn book_folder_slug(book: &str) -> Option<&'static str> {
    match book {
        "phb" => Some("players-handbook"),
        "dmg" => Some("dungeon-masters-guide"),
        "mm" => Some("monster-manual"),
        _ => None,
    }
}

fn copy_tree(src: &Path, dst: &Path, created: &mut Vec<PathBuf>) -> Result<(), String> {
    if !dst.exists() {
        created.push(dst.to_path_buf());
    }
    fs::create_dir_all(dst).map_err(|err| format!("create {}: {err}", dst.display()))?;
    let entries = fs::read_dir(src).map_err(|err| format!("read {}: {err}", src.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_tree(&path, &target, created)?;
        } else if !target.exists() {
            fs::copy(&path, &target).map_err(|err| format!("copy {}: {err}", path.display()))?;
        }
    }
    Ok(())
}

fn eu_a9_05(h: &mut Harness) -> R {
    let save14 = h.ensure_yier()?;
    let save24 = h.ensure_lila()?;
    let good_road_14 = h.runner.talk(
        &save14,
        &[
            "travel",
            "plan",
            "--days",
            "1",
            "--pace",
            "normal",
            "--terrain",
            "open",
            "--good-road",
        ],
    );
    expect_code(&good_road_14, 2)?;
    expect_contains(&good_road_14, "仅 2024")?;
    let difficult_24 = h.runner.talk(
        &save24,
        &[
            "travel",
            "plan",
            "--days",
            "1",
            "--pace",
            "normal",
            "--terrain",
            "difficult",
        ],
    );
    expect_code(&difficult_24, 2)?;
    expect_contains(&difficult_24, "2024 规则的 --terrain")?;
    let good_road_24 = h.runner.talk(
        &save24,
        &[
            "travel",
            "plan",
            "--days",
            "1",
            "--pace",
            "normal",
            "--terrain",
            "grassland",
            "--good-road",
        ],
    );
    expect_code(&good_road_24, 0)?;
    ok("2014/2024 terrain and --good-road stay edition-isolated (cross-edition use exits 2)")
}

fn make_settings_encounter(h: &mut Harness, save: &str) -> Result<(), String> {
    let dir = h
        .runner
        .save_dir(save)
        .join("combat")
        .join("fixture-adventure");
    fs::create_dir_all(&dir).map_err(|err| format!("create {}: {err}", dir.display()))?;
    let body = "scenes:\n  - id: acceptance-scene\n    name: Acceptance Scene\n    mode: grid\n    grid:\n      cell: 5\n      legend:\n        \"n\": {zone: near}\n        \"f\": {zone: far}\n      rows:\n        - \"nnn\"\n        - \"fff\"\nencounters:\n  - id: acceptance-enc\n    name: Acceptance-enc\n    scene: acceptance-scene\n    party_zone: near\n    members:\n      - creature: guard\n        zone: far\n";
    fs::write(dir.join("encounter.yaml"), body)
        .map_err(|err| format!("write settings encounter fixture: {err}"))?;
    let out = h.runner.combat(
        save,
        "settings-enc",
        &["--adventure", dir.to_str().unwrap_or_default()],
        &["new", "--encounter", "acceptance-enc"],
    );
    expect_code(&out, 0)?;
    Ok(())
}

fn eu_a10_01(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    // A quick encounter leaves the `quick-scene` id visible to settings, so
    // the scene layer can be exercised even when this EU is run alone.
    combat_quick(h, &save, "a1001", 11, "guard", 30)?;
    let defaults = h.runner.talk(&save, &["settings", "automation", "show"]);
    expect_code(&defaults, 0)?;
    expect_contains(&defaults, "resolution（结算）：auto")?;
    let save_set = h.runner.talk(
        &save,
        &[
            "settings",
            "automation",
            "set",
            "resolution",
            "manual",
            "--reason",
            "table rule",
        ],
    );
    expect_code(&save_set, 0)?;
    let scene_set = h.runner.talk(
        &save,
        &[
            "settings",
            "automation",
            "set",
            "combat",
            "assisted",
            "--scene",
            "quick-scene",
            "--reason",
            "scene rule",
        ],
    );
    expect_code(&scene_set, 0)?;
    make_settings_encounter(h, &save)?;
    let encounter_set = h.runner.talk(
        &save,
        &[
            "settings",
            "automation",
            "set",
            "npc",
            "manual",
            "--encounter",
            "Acceptance-enc",
            "--reason",
            "encounter rule",
        ],
    );
    expect_code(&encounter_set, 0)?;
    let scene_show = h.runner.talk(
        &save,
        &["settings", "automation", "show", "--scene", "quick-scene"],
    );
    expect_contains(&scene_show, "来源：场景 quick-scene")?;
    let encounter_show = h.runner.talk(
        &save,
        &[
            "settings",
            "automation",
            "show",
            "--encounter",
            "Acceptance-enc",
        ],
    );
    expect_contains(&encounter_show, "来源：遭遇 Acceptance-enc")?;
    ok("save, scene and encounter automation layers resolve with the right source labels")
}

fn eu_a10_02(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    for args in [
        vec![
            "settings",
            "automation",
            "set",
            "player_choice",
            "auto",
            "--reason",
            "try",
        ],
        vec![
            "settings",
            "automation",
            "set",
            "player_choice",
            "auto",
            "--scene",
            "quick-scene",
            "--reason",
            "try",
        ],
        vec![
            "settings",
            "automation",
            "set",
            "reaction",
            "auto",
            "--encounter",
            "Acceptance-enc",
            "--reason",
            "try",
        ],
    ] {
        let out = h.runner.talk(&save, &args);
        expect_code(&out, 1)?;
        expect_contains(&out, "不能设为 auto")?;
    }
    let show = h.runner.talk(&save, &["settings", "automation", "show"]);
    expect_contains(&show, "player_choice（玩家选择）：assisted")?;
    expect_contains(&show, "reaction（玩家反应）：assisted")?;
    ok("player_choice/reaction auto refused at save, scene and encounter scopes; state unchanged")
}

fn eu_a10_03(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let save_reset = h.runner.talk(
        &save,
        &[
            "settings",
            "automation",
            "reset",
            "resolution",
            "--reason",
            "reset save",
        ],
    );
    expect_code(&save_reset, 0)?;
    let encounter_reset = h.runner.talk(
        &save,
        &[
            "settings",
            "automation",
            "reset",
            "npc",
            "--encounter",
            "Acceptance-enc",
            "--reason",
            "reset encounter",
        ],
    );
    expect_code(&encounter_reset, 0)?;
    let scene_reset = h.runner.talk(
        &save,
        &[
            "settings",
            "automation",
            "reset",
            "all",
            "--scene",
            "quick-scene",
            "--reason",
            "reset scene",
        ],
    );
    expect_code(&scene_reset, 0)?;
    let show = h.runner.talk(&save, &["settings", "automation", "show"]);
    expect_contains(&show, "resolution（结算）：auto")?;
    expect_contains(&show, "场景覆盖：无")?;
    expect_contains(&show, "遭遇覆盖：无")?;
    ok("each layer reset independently; a new process sees the default table again")
}

fn eu_a11_01(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let term = "hidden sigil";
    let add = h.runner.talk(
        &save,
        &["secret", "add", term, "--note", "behind the altar"],
    );
    expect_code(&add, 0)?;
    let hit = h
        .runner
        .talk(&save, &["guard", "A hidden sigil glows behind the altar."]);
    expect_code(&hit, 1)?;
    expect_contains(&hit, "剧透词")?;
    let clean = h
        .runner
        .talk(&save, &["guard", "The altar is plain stone."]);
    expect_code(&clean, 0)?;
    ok("guard catches the unrevealed secret term and passes clean narration")
}

fn eu_a11_02(h: &mut Harness) -> R {
    let save = h.ensure_yier()?;
    let secret_memory = "DM note: the hidden sigil is a decoy";
    let manual = h.runner.talk(
        &save,
        &["memory", "add", secret_memory, "--source", "manual"],
    );
    expect_code(&manual, 0)?;
    let player = h.runner.talk(&save, &["memory", "list"]);
    expect_not_contains(&player, secret_memory)?;
    let dm = h.runner.talk(&save, &["memory", "list", "--all"]);
    expect_contains(&dm, secret_memory)?;

    let enable = h.runner.talk(&save, &["time", "enable"]);
    expect_code(&enable, 0)?;
    let hidden_event = "Concealed rendezvous";
    let event = h.runner.talk(
        &save,
        &[
            "time",
            "event",
            "add",
            "--due",
            "Day 4",
            "--title",
            hidden_event,
            "--dm-only",
        ],
    );
    expect_code(&event, 0)?;
    let events = h.runner.talk(&save, &["time", "event", "list"]);
    expect_not_contains(&events, hidden_event)?;
    let events_all = h.runner.talk(&save, &["time", "event", "list", "--all"]);
    expect_contains(&events_all, hidden_event)?;

    let hidden = h.runner.talk(
        &save,
        &[
            "entity",
            "add",
            "--type",
            "npc",
            "--name",
            "Silent Contact",
            "--dm-only",
        ],
    );
    expect_code(&hidden, 0)?;
    let default_search = h.runner.talk(
        &save,
        &["knowledge", "search", "Silent Contact", "--scope", "save"],
    );
    expect_not_contains(&default_search, "Silent Contact")?;
    let hidden_search = h.runner.talk(
        &save,
        &[
            "knowledge",
            "search",
            "Silent Contact",
            "--scope",
            "save",
            "--include-hidden",
        ],
    );
    expect_contains(&hidden_search, "Silent Contact")?;
    ok("manual memory, dm_only event and dm_only entity stay out of every player view")
}

#[test]
#[ignore = "post-release 53-EU re-run: needs a downloaded play root via TALKDND_ACCEPT_ROOT (+ TALKDND_ACCEPT_FULL_PACKS for the FULL half); run with --ignored --nocapture"]
fn acceptance_53eu() {
    let mut h = Harness::setup();
    let mut verdicts: BTreeMap<String, Verdict> = BTreeMap::new();
    let mut observations: BTreeMap<String, String> = BTreeMap::new();
    let mut failures: Vec<String> = Vec::new();

    let mut run_count = 0usize;
    for eu in EUS {
        if let Some(only) = &h.only {
            if !only.contains(eu) {
                println!("[NOT_RUN] {eu} filtered out by TALKDND_ACCEPT_ONLY");
                verdicts.insert(eu.to_string(), Verdict::NotRun);
                observations.insert(eu.to_string(), "filtered out".to_string());
                continue;
            }
        }
        run_count += 1;
        let mark = h.runner.mark();
        let (verdict, observation) = match run_one(&mut h, eu) {
            Ok(pair) => pair,
            Err(err) => (Verdict::Fail, err),
        };
        println!("[{}] {} {}", verdict.label(), eu, observation);
        if matches!(verdict, Verdict::Fail | Verdict::NotRun) {
            for record in h.runner.records_since(mark) {
                println!(
                    "  $ {}  (exit {})",
                    record.argv.join(" "),
                    record.code_label()
                );
                if !record.combined().trim().is_empty() {
                    for line in record.excerpt(6).lines() {
                        println!("    {line}");
                    }
                }
            }
            failures.push(format!("{}: {}", eu, observation));
        }
        verdicts.insert(eu.to_string(), verdict);
        observations.insert(eu.to_string(), observation);
    }

    if h.only.is_some() {
        println!();
        println!("filtered mode: {run_count} EU(s) run, scoring disabled");
        h.finish();
        if !failures.is_empty() {
            panic!(
                "filtered acceptance run failed ({} EU(s)):\n{}",
                failures.len(),
                failures.join("\n")
            );
        }
        return;
    }

    let report = evaluate(&verdicts);
    println!();
    for axis in &report.axes {
        println!(
            "{} w={} n={} PASS={} M3={} M3.5={} FAIL={} NOT_RUN={} cap={} {} rate={:.4} contribution={:.4}",
            axis.id,
            axis.weight,
            axis.n,
            axis.pass,
            axis.m3,
            axis.m35,
            axis.fail,
            axis.not_run,
            axis.m3_cap,
            if axis.cap_ok() { "ok" } else { "OVER" },
            axis.rate,
            axis.contribution
        );
    }
    println!();
    println!("{}", report.summary_line());
    for reason in report.failure_reasons() {
        println!("failure: {reason}");
    }

    h.finish();

    if !report.passed() {
        panic!(
            "acceptance failed ({} failure reason(s)):\n{}",
            report.failure_reasons().len(),
            failures.join("\n")
        );
    }
}
