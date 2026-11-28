//! ADV-P1-10: the explicit advancement submit and recovery entries, end to
//! end on synthetic fixtures through the real CLI.
//!
//! The submit path only writes in the admitted environment (#344: local
//! Linux ext4). Every write assertion therefore runs behind the same
//! admission inspection the CLI itself performs; on any other environment
//! the tests assert the fail-closed refusal instead, so the suite stays
//! honest on tmpfs/macOS/Windows. Leftover operations for the recovery
//! tests are produced with the D library's own fault injection; the
//! recovery itself always goes through the real CLI. No real saves, books
//! or secrets.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{json, Value};
use talkdnd::advancement_commit::{binding_preview_id, run_to_complete, Fault, Request};
use talkdnd::advancement_inner_lock::InnerLockOptions;
use talkdnd::advancement_lock as adv;
use talkdnd::advancement_sidecar::BindingConfirm;
use talkdnd::migrate;

/// Every test here runs in-process D operations and spawns CLI children
/// against the save's advisory locks. Serializing them removes the cargo
/// test harness's thread parallelism as a variable in lock-acquisition
/// timing; per-fixture locks would already be sound, and the suite is small.
/// Runs `command` to completion, killing it if it outlives `secs`. Every
/// child here is bounded work (a migration/fault producer run or a CLI
/// recovery); a child that outlives its budget would otherwise hang the
/// parent's `Command::output()` forever, which is exactly the CI hang this
/// guards against.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn bounded_output(mut command: Command, secs: u64, what: &str) -> Output {
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn child");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        if let Some(status) = child.try_wait().expect("try_wait child") {
            let mut stdout = String::new();
            let mut stderr = String::new();
            if let Some(mut pipe) = child.stdout.take() {
                use std::io::Read;
                let _ = pipe.read_to_string(&mut stdout);
            }
            if let Some(mut pipe) = child.stderr.take() {
                use std::io::Read;
                let _ = pipe.read_to_string(&mut stderr);
            }
            return Output {
                status,
                stdout: stdout.into_bytes(),
                stderr: stderr.into_bytes(),
            };
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let status = child.wait();
            let mut stdout = String::new();
            let mut stderr = String::new();
            if let Some(mut pipe) = child.stdout.take() {
                use std::io::Read;
                let _ = pipe.read_to_string(&mut stdout);
            }
            if let Some(mut pipe) = child.stderr.take() {
                use std::io::Read;
                let _ = pipe.read_to_string(&mut stderr);
            }
            panic!(
                "{what} child timed out after {secs}s and was killed (status: {status:?});
stdout:
{stdout}
stderr:
{stderr}"
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn serial() -> std::sync::MutexGuard<'static, ()> {
    use std::sync::{Mutex, OnceLock};
    static SERIAL: OnceLock<Mutex<()>> = OnceLock::new();
    SERIAL
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 2014 fighter at level 3, shaped like a real generated combat block (the
/// `Creature` schema deny-unknown-fields-parses it, so `charsheet::party`
/// can build the member): str 16, con 14, prof 2, hp 28 (12+8+8 average
/// d10). `perception`/`history` and `sleight-of-hand` are hand-entry skills
/// the derivation keeps at their values. Spent resource values live in
/// party-state.yaml, never in the block; the fixture's party member starts
/// with both resources already partly spent so the submit must preserve
/// them.
const FIGHTER_2014_BLOCK: &str = "\
id: hero
name: Synthetic Hero
kind: pc
side: party
size: medium
level: 3
ac: 16
hp: 28
speed: {walk: 30}
prof: 2
abilities: {str: 16, dex: 12, con: 14, int: 10, wis: 10, cha: 10}
saves: {str: 5, con: 4}
skills: {athletics: 5, intimidation: 2, perception: 2, history: 2, insight: 2, sleight-of-hand: 3}
attacks:
  - {id: longsword, name: Longsword, kind: melee, ability: str, to_hit: 5, damage: [{dice: \"1d8+3\", type: slashing}]}
  - {id: unarmed, name: Unarmed Strike, kind: melee, ability: str, to_hit: 5, damage: [{dice: \"1+3\", type: bludgeoning}]}
resources:
  hit-dice: {max: 3, die: 10, recharge: long}
  second-flask: {max: 2, recharge: short}
notes: fighter 3. Generated by talkdnd from SRD/local data
";

const FIGHTER_2014_RECORDS: &str = "\
## 升级记录

- 2026-01-01：升到 2 级；HP +8（d10 average 8，体质 +2）→ 20；熟练 +2
- 2026-01-02：升到 3 级；HP +8（d10 average 8，体质 +2）→ 28；熟练 +2
";

const ASI_2014: &str = "ability_score_improvement_or_optional_feat";

struct Fixture {
    root: PathBuf,
    save: PathBuf,
}

impl Fixture {
    fn new(_tag: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let root = loop {
            let path = std::env::temp_dir().join(format!(
                "talkdnd-growth-submit-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => break path,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("could not create submit fixture: {error}"),
            }
        };
        let save = root.join("Saves/2030-01-02-01");
        let fixture = Self { root, save };
        write(&fixture.root, "AGENTS.md", b"synthetic play root");
        write(
            &fixture.save,
            "save-meta.yaml",
            b"schema: 10\ntool: talkdnd\n",
        );
        write(
            &fixture.save,
            "combat/campaign.yaml",
            b"name: Fixture\nruleset: \"5e-srd\"\nstate_dir: .\nparty: [hero]\n",
        );
        write(
            &fixture.save,
            "combat/party-state.yaml",
            b"version: 1\nmembers:\n  hero:\n    name: Synthetic Hero\n    hp: 20\n    max_hp: 28\n    resources:\n      hit-dice: {current: 1, max: 3, recharge: long}\n      second-flask: {current: 1, max: 2, recharge: short}\n",
        );
        write(&fixture.save, "world-time.yaml", b"{}\n");
        write(&fixture.save, "Sessions/2030-01-02.md", b"synthetic log\n");
        write(&fixture.save, "rolls.log", b"1d20=7\n");
        write(
            &fixture.save,
            "progress.yaml",
            b"version: 1\nxp:\n  hero: 3000\npurses:\n  hero:\n    cp: 0\n",
        );
        fixture
    }

    /// Writes the structured card and sheet exactly like the derivation
    /// fixtures, with a spells list block to prove submit never touches it.
    fn card(&self) {
        let indented: String = FIGHTER_2014_BLOCK
            .lines()
            .map(|line| {
                if line.is_empty() {
                    String::from("\n")
                } else {
                    format!("  {line}\n")
                }
            })
            .collect();
        write(
            &self.save,
            "Characters/hero.md",
            format!("# Synthetic Hero\n\n```combat yaml\n{FIGHTER_2014_BLOCK}```\n\n{FIGHTER_2014_RECORDS}\n").as_bytes(),
        );
        write(
            &self.save,
            "sheets/hero.yaml",
            format!(
                "version: 1\nid: hero\nname: Synthetic Hero\nfile: Characters/hero.md\nruleset: \"2014\"\ncontroller: player\ninfo: {{class: fighter, background: acolyte}}\nfeats: []\nspells:\n  mode: prepared\n  prepared: [bless]\ncombat:\n{indented}",
            )
            .as_bytes(),
        );
    }

    /// Migrates the fixture to schema 11 through the confirmed identity
    /// step (fixture preparation; the migration itself is #330's verified
    /// scope). Returns false when this environment is not admitted — the
    /// identity write is refused and the save stays at schema 10 with no
    /// protocol files, which is exactly the refusal every write test below
    /// asserts on those platforms.
    fn try_migrate_to_schema_11(&self) -> bool {
        self.card();
        let dry = migrate::ensure_with_bindings(&self.save, &self.root, true, &[]).unwrap();
        let confirms: Vec<BindingConfirm> = dry
            .identity_pending
            .iter()
            .map(|line| {
                BindingConfirm::parse(
                    line.strip_prefix("--confirm-binding ")
                        .expect("pending line is a confirm argument"),
                )
                .unwrap()
            })
            .collect();
        assert!(!confirms.is_empty(), "fixture must have pending carriers");
        let applied =
            migrate::ensure_with_bindings(&self.save, &self.root, false, &confirms).unwrap();
        if applied.to != migrate::CURRENT_SCHEMA {
            assert_eq!(applied.to, 10, "unadmitted env keeps schema 10");
            assert!(
                applied
                    .identity_refused
                    .iter()
                    .any(|reason| reason.contains("准入")),
                "{:?}",
                applied.identity_refused
            );
            assert!(!self.save.join(".talkdnd.advancement.lock").exists());
            return false;
        }
        assert!(self.save.join(".talkdnd.advancement.lock").is_file());
        assert!(self.save.join(".talkdnd.advancement.state").is_file());
        assert!(self.save.join("advancement/hero.yaml").is_file());
        #[cfg(target_os = "linux")]
        leak_check(self, "after migration");
        true
    }

    /// Runs the read-only derive chain through the real CLI and returns the
    /// raw output; rejections print their report to stdout and exit 1.
    fn derive_raw(&self) -> Output {
        let args = [
            "advancement",
            "identity-preview",
            "--level-up",
            "hero",
            "--json",
            "--derive",
            "--select-opportunity",
            ASI_2014,
            "--select-abilities",
            "str+2",
        ];
        self.command(&args)
    }

    /// Runs the read-only derive chain and returns the submission binding
    /// digest from the report.
    fn derive_binding(&self, _extra: &[&str]) -> String {
        let output = self.derive_raw();
        assert!(
            output.status.success(),
            "derive failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let binding = report["submission_binding"].as_str().unwrap();
        assert!(binding.starts_with("sha256:"), "{binding}");
        binding.to_owned()
    }

    fn submit_args(&self, binding: &str) -> Vec<String> {
        vec![
            "advancement".into(),
            "submit".into(),
            "--level-up".into(),
            "hero".into(),
            "--select-opportunity".into(),
            ASI_2014.into(),
            "--select-abilities".into(),
            "str+2".into(),
            "--preview-id".into(),
            binding.into(),
        ]
    }

    fn submit(&self, binding: &str) -> Output {
        let args = self.submit_args(binding);
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.command(&refs)
    }

    fn command(&self, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_talkdnd"));
        command.arg("--root").arg(&self.root).args(args);
        bounded_output(command, 120, "CLI")
    }

    fn snapshot_tree(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut out = BTreeMap::new();
        collect_files(&self.save, &self.save, &mut out);
        out
    }

    /// The D protocol's protected-file binding for this fixture's extra
    /// targets, exactly what the submit entry recomputes.
    fn d_binding(&self) -> String {
        binding_preview_id(
            &self.save,
            &[
                "advancement/hero.yaml".to_owned(),
                "save-meta.yaml".to_owned(),
            ],
        )
        .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn write(root: &Path, relative: &str, data: &[u8]) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn collect_files(dir: &Path, root: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_files(&path, root, out);
        } else if path.is_file() {
            out.insert(
                path.strip_prefix(root).unwrap().to_path_buf(),
                fs::read(&path).unwrap(),
            );
        }
    }
}

/// Linux-only: fails the test immediately when this process still holds an
/// open descriptor on the fixture's advancement lock file, naming the phase
/// that leaked it. An unreleased lock handle would make every later lock
/// acquisition in the same process fail closed, which is exactly the
/// intermittent child-timeout pattern observed on CI.
#[cfg(target_os = "linux")]
fn leak_check(fixture: &Fixture, phase: &str) {
    let lock_file = fixture.save.join(".talkdnd.advancement.lock");
    let mut holders = Vec::new();
    if let Ok(fds) = fs::read_dir("/proc/self/fd") {
        for fd in fds.flatten() {
            if let Ok(target) = fs::read_link(fd.path()) {
                if target == lock_file {
                    holders.push(format!("{} -> {}", fd.path().display(), target.display()));
                }
            }
        }
    }
    assert!(
        holders.is_empty(),
        "the {phase} phase leaked a handle on {}:\n{}",
        lock_file.display(),
        holders.join("\n")
    );
}

/// Runs the recovery CLI as a child of the FAULT PRODUCER child: that
/// child process performs the in-process fault run and, having released
/// its own lock handle when the fault stopped the run, spawns the recovery
/// CLI itself — so the parent test process is never in the
/// lock-contention chain (the CI anomaly this documents). The producer
/// echoes the recovery child's exit status and output through RECOVERY_*
/// markers, which this helper parses back into an Output.
#[cfg(target_os = "linux")]
fn recover_command_producer_chained(
    fixture: &Fixture,
    operation_id: &str,
    args: &[&str],
) -> Output {
    let mut fault_command = Command::new(std::env::current_exe().expect("current test exe"));
    fault_command
        .arg("advancement_fault_leftover_producer")
        .arg("--exact")
        .arg("--nocapture")
        .env(
            "TALKDND_ADV_PRODUCER_ROOT",
            fixture.root.display().to_string(),
        )
        .env("TALKDND_ADV_PRODUCER_OP", operation_id)
        .env("TALKDND_ADV_PRODUCER_RECOVER_ARGS", args.join("\u{1f}"));
    let producer = bounded_output(fault_command, 300, "fault producer + recovery CLI");
    assert!(
        producer.status.success(),
        "fault+recovery producer child failed: {}{}",
        String::from_utf8_lossy(&producer.stdout),
        String::from_utf8_lossy(&producer.stderr)
    );
    let text = String::from_utf8_lossy(&producer.stdout).to_string();
    let code = text
        .lines()
        .find(|line| line.starts_with("RECOVERY_EXIT="))
        .and_then(|line| line.strip_prefix("RECOVERY_EXIT="))
        .and_then(|code| code.trim().parse::<i32>().ok())
        .unwrap_or(-1);
    let stdout = marker_section(&text, "RECOVERY_STDOUT_BEGIN", "RECOVERY_STDERR_BEGIN");
    let stderr = marker_section(&text, "RECOVERY_STDERR_BEGIN", "RECOVERY_END");
    Output {
        status: if code == 0 {
            std::os::unix::process::ExitStatusExt::from_raw(0)
        } else {
            std::os::unix::process::ExitStatusExt::from_raw(1)
        },
        stdout: stdout.into_bytes(),
        stderr: stderr.into_bytes(),
    }
}

/// The text between two marker lines (exclusive).
#[cfg(target_os = "linux")]
fn marker_section(text: &str, begin: &str, end: &str) -> String {
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if inside {
            if line.starts_with(end) {
                break;
            }
            out.push(line);
        } else if line.starts_with(begin) {
            inside = true;
        }
    }
    out.join("\n")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// Everything except the D protocol's control state file, which legitimately
/// changes when an operation admits and stops. The lock file stays in the
/// comparison: it is immutable by protocol.
fn snapshot_targets(fixture: &Fixture) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = fixture.snapshot_tree();
    out.remove(&PathBuf::from(".talkdnd.advancement.state"));
    out
}

/// The authoritative gate is #344's own admission inspection.
fn admitted_ext4(fixture: &Fixture) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let saves_root = fixture.root.join("Saves");
    let probe = saves_root.join("advancement-backups-probe");
    let inspected = if probe.is_dir() {
        probe
    } else {
        saves_root.clone()
    };
    let roots = talkdnd::advancement_admission::ApprovedRoots {
        saves: &saves_root,
        backups: &saves_root,
        synchronized: &[],
    };
    matches!(
        talkdnd::advancement_admission::inspect(&fixture.save, inspected.as_path(), &roots),
        talkdnd::advancement_admission::Admission::Admitted
    )
}

/// A crafted encounter state file. `schema_version` follows the combat-sim
/// loader: 1 + 4 with a registration, 2 + 4 with a pending reaction.
fn encounter_state(fixture: &Fixture, name: &str, body: Value) -> PathBuf {
    let path = fixture.save.join("combat").join(name);
    fs::write(&path, serde_json::to_vec(&body).unwrap()).unwrap();
    path
}

fn registration(id: &str, closed: Option<&str>) -> Value {
    let mut registration = json!({ "id": id });
    if let Some(reason) = closed {
        registration["closed_reason"] = json!(reason);
    }
    registration
}

fn open_state(fixture: &Fixture, id: &str) -> Value {
    json!({
        "schema_version": 5,
        "party_state": fixture.save.join("combat/party-state.yaml"),
        "registration": registration(id, None),
    })
}

fn pending_reaction_state(fixture: &Fixture, id: &str) -> Value {
    json!({
        "schema_version": 6,
        "party_state": fixture.save.join("combat/party-state.yaml"),
        "registration": registration(id, None),
        "pending_command": {
            "command": {},
            "save": null,
            "seed": null,
            "nonce": 1,
            "choices": [],
            "rolls": [],
            "window": {
                "id": "w1",
                "who": "Brute B",
                "reaction": "opportunity attack",
                "context": "ctx",
                "rolls_used": 0,
            },
        },
    })
}

// --------------------------------------------------------------------- AC-1 --

#[test]
fn submit_applies_the_reviewed_candidate_once_and_a_repeat_is_refused() {
    let _serial = serial();
    let fixture = Fixture::new("happy");
    if !fixture.try_migrate_to_schema_11() {
        // Not the admitted environment: the migration itself was refused,
        // so the save has no protocol and the entry must refuse without
        // writing anything.
        let before = fixture.snapshot_tree();
        let refused = fixture.submit(&fixture.d_binding());
        assert!(!refused.status.success(), "{}", stdout(&refused));
        assert!(
            stderr(&refused).contains("成长协议"),
            "{}",
            stderr(&refused)
        );
        assert_eq!(fixture.snapshot_tree(), before, "refusal must not write");
        return;
    }
    let binding = fixture.derive_binding(&[]);

    let before = fixture.snapshot_tree();
    let done = fixture.submit(&binding);
    assert!(done.status.success(), "{}", stdout(&done) + &stderr(&done));
    let out = stdout(&done);
    assert!(out.contains("成长提交完成"), "{out}");
    // Success output: diffs, sources, confirmation basis and manual items.
    assert!(out.contains("combat.level：3 → 4"), "{out}");
    assert!(out.contains("combat.abilities.str：16 → 18"), "{out}");
    assert!(out.contains("combat.hp：28 → 36"), "{out}");
    assert!(out.contains("保持原值（DM 核对）"), "{out}");

    // The structured sheet: exactly the reviewed auto entries applied.
    let sheet: serde_norway::Value =
        serde_norway::from_str(&fs::read_to_string(fixture.save.join("sheets/hero.yaml")).unwrap())
            .unwrap();
    let combat = &sheet["combat"];
    let show = |value: &serde_norway::Value| serde_norway::to_string(value).unwrap_or_default();
    assert_eq!(combat["level"].as_i64(), Some(4), "{}", show(combat));
    assert_eq!(combat["abilities"]["str"].as_i64(), Some(18));
    assert_eq!(combat["hp"].as_i64(), Some(36));
    assert_eq!(combat["prof"].as_i64(), Some(2));
    assert_eq!(combat["saves"]["str"].as_i64(), Some(6));
    assert_eq!(combat["saves"]["con"].as_i64(), Some(4));
    assert_eq!(combat["attacks"][0]["to_hit"].as_i64(), Some(6));
    assert_eq!(combat["attacks"][1]["to_hit"].as_i64(), Some(6));
    assert_eq!(combat["resources"]["hit-dice"]["max"].as_i64(), Some(4));
    // Spell lists and hand-entry skills keep their values; the block never
    // carries spent resource values (those live in party state).
    assert_eq!(combat["skills"]["sleight-of-hand"].as_i64(), Some(3));
    assert_eq!(combat["skills"]["perception"].as_i64(), Some(2));
    assert!(
        sheet["spells"]["prepared"]
            .as_sequence()
            .unwrap()
            .iter()
            .any(|spell| spell.as_str() == Some("bless")),
        "{}",
        show(&sheet["spells"])
    );
    assert_eq!(sheet["feats"].as_sequence().unwrap().len(), 0);
    // The program write kept the migration's identity field (and every
    // other key the CharFile struct does not model).
    assert!(
        sheet.get("talkdnd_identity").is_some(),
        "unknown sheet keys must survive: {}",
        serde_norway::to_string(&sheet).unwrap_or_default()
    );
    // The level record the HP provenance chain reads next time.
    let tail = sheet["tail_md"].as_str().unwrap();
    assert!(
        tail.contains("升到 4 级；HP +8（d10 average 6，体质 +2）→ 36；熟练 +2"),
        "{tail}"
    );
    // The markdown card was republished from the same candidate.
    let markdown = fs::read_to_string(fixture.save.join("Characters/hero.md")).unwrap();
    assert!(markdown.contains("level: 4"), "{markdown}");
    assert!(markdown.contains("升到 4 级"), "{markdown}");
    // The party member followed the sheet's new maxima while every spent
    // resource value survived untouched.
    let party: serde_norway::Value = serde_norway::from_str(
        &fs::read_to_string(fixture.save.join("combat/party-state.yaml")).unwrap(),
    )
    .unwrap();
    let hero = &party["members"]["hero"];
    assert_eq!(hero["max_hp"].as_i64(), Some(36), "{}", show(hero));
    assert_eq!(hero["hp"].as_i64(), Some(28), "{}", show(hero));
    assert_eq!(hero["resources"]["hit-dice"]["current"].as_i64(), Some(1));
    assert_eq!(hero["resources"]["hit-dice"]["max"].as_i64(), Some(4));
    assert_eq!(
        hero["resources"]["second-flask"]["current"].as_i64(),
        Some(1)
    );
    // XP was not deducted (the existing rule) and the logs carry exactly one
    // marker per D operation: the fixture's migration left one, this submit
    // added the second.
    let progress = fs::read_to_string(fixture.save.join("progress.yaml")).unwrap();
    assert!(progress.contains("hero: 3000"), "{progress}");
    let session = fs::read_to_string(fixture.save.join("Sessions/2030-01-02.md")).unwrap();
    assert_eq!(
        session.matches("advancement applied").count(),
        2,
        "{session}"
    );
    assert!(session.contains("talkdnd-op:adv-hero-"), "{session}");

    // A repeated submit after the level-up: the character now stands at
    // level 4 and level 5 registers no opportunity for a 2014 fighter, so
    // the chain refuses before any submit material exists. Nothing is
    // written. (The stale-attestation refusal itself is covered by the
    // negatives test, where the selection would still pass.)
    let after_first = fixture.snapshot_tree();
    let repeat = fixture.submit(&binding);
    assert!(!repeat.status.success(), "{}", stdout(&repeat));
    assert!(stderr(&repeat).contains("提交拒绝"), "{}", stderr(&repeat));
    assert_eq!(
        fixture.snapshot_tree(),
        after_first,
        "a refused repeat must not write"
    );

    // The binding survived the program write: the next chain still reports
    // a strictly matched identity (level 5 registers no opportunity for a
    // 2014 fighter, so the chain rejects on the opportunity alone).
    let next = fixture.derive_raw();
    let report: Value = serde_json::from_slice(&next.stdout).unwrap();
    assert_eq!(report["identity"], "matched", "{}", report);
    assert_eq!(report["selection"]["decision"], "rejected");
    let _ = before;
}

#[test]
fn a_stale_preview_a_missing_binding_and_bad_input_refuse_without_writing() {
    let _serial = serial();
    let fixture = Fixture::new("negatives");
    if !fixture.try_migrate_to_schema_11() {
        let before = fixture.snapshot_tree();
        let refused = fixture.submit(&fixture.d_binding());
        assert!(!refused.status.success());
        assert!(stderr(&refused).contains("成长协议"));
        assert_eq!(fixture.snapshot_tree(), before);
        return;
    }

    // Stale digest: the player reviewed the chain, then the card changed.
    let binding = fixture.derive_binding(&[]);
    let markdown_path = fixture.save.join("Characters/hero.md");
    let original = fs::read(&markdown_path).unwrap();
    let mut edited = original.clone();
    edited.extend(b"\nDM hand note between preview and submit\n");
    fs::write(&markdown_path, &edited).unwrap();
    let before = fixture.snapshot_tree();
    let stale = fixture.submit(&binding);
    assert!(!stale.status.success(), "{}", stdout(&stale));
    assert!(
        stderr(&stale).contains("绑定变化，原因未知"),
        "{}",
        stderr(&stale)
    );
    assert_eq!(
        fixture.snapshot_tree(),
        before,
        "stale submit must not write"
    );
    assert_eq!(fs::read(&markdown_path).unwrap(), edited, "hand edit kept");

    // No binding: a missing growth record is not "matched", so the submit
    // refuses before any re-derivation result can be applied.
    fs::write(&markdown_path, &original).unwrap();
    let sidecar = fixture.save.join("advancement/hero.yaml");
    let sidecar_bytes = fs::read(&sidecar).unwrap();
    fs::remove_file(&sidecar).unwrap();
    let before = fixture.snapshot_tree();
    let fresh_binding = fixture.derive_binding(&[]);
    let unbound = fixture.submit(&fresh_binding);
    assert!(!unbound.status.success(), "{}", stdout(&unbound));
    assert!(stderr(&unbound).contains("无绑定"), "{}", stderr(&unbound));
    assert_eq!(fixture.snapshot_tree(), before);
    fs::write(&sidecar, &sidecar_bytes).unwrap();

    // Malformed digest input is an input error, not a condition.
    let before = fixture.snapshot_tree();
    let bad = fixture.submit("not-a-digest");
    assert!(!bad.status.success());
    assert_eq!(fixture.snapshot_tree(), before);
}

/// AC-3: the progress ledger is part of exactly-once application on the
/// milestone path, and an XP-short explicit submit refuses up front.
#[cfg(target_os = "linux")]
#[test]
fn milestone_submit_raises_xp_to_the_floor_exactly_once() {
    let _serial = serial();
    let fixture = Fixture::new("milestone");
    write(
        &fixture.save,
        "progress.yaml",
        b"version: 1\nxp:\n  hero: 100\npurses:\n  hero:\n    cp: 0\n",
    );
    if !fixture.try_migrate_to_schema_11() {
        return;
    }
    let binding = fixture.derive_binding(&[]);
    let before = fixture.snapshot_tree();

    // Explicit XP below the threshold refuses without writing.
    let refused = fixture.submit(&binding);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    assert!(stderr(&refused).contains("XP 不足"), "{}", stderr(&refused));
    assert_eq!(fixture.snapshot_tree(), before);

    // A milestone level-up for a fresh story beat raises XP to the floor
    // and logs the entry once.
    let fresh = fixture.derive_binding(&[]);
    let mut args = fixture.submit_args(&fresh);
    args.push("--milestone".into());
    args.push("--reason".into());
    args.push("Found the forge".into());
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = fixture.command(&refs);
    assert!(done.status.success(), "{}", stdout(&done) + &stderr(&done));
    let progress: serde_norway::Value =
        serde_norway::from_str(&fs::read_to_string(fixture.save.join("progress.yaml")).unwrap())
            .unwrap();
    assert_eq!(
        progress["xp"]["hero"].as_i64(),
        Some(2700),
        "{}",
        serde_norway::to_string(&progress).unwrap_or_default()
    );
    let entry = &progress["xp_log"][0];
    assert_eq!(entry["category"].as_str(), Some("milestone-major"));
    assert_eq!(entry["reason"].as_str(), Some("Found the forge"));
    assert_eq!(entry["level"].as_i64(), Some(4));
    assert_eq!(entry["to"][0].as_str(), Some("hero"));

    // The milestone submit also carried the identity binding through the
    // rewrite: the sheet keeps its `talkdnd_identity` field.
    let sheet: serde_norway::Value =
        serde_norway::from_str(&fs::read_to_string(fixture.save.join("sheets/hero.yaml")).unwrap())
            .unwrap();
    assert!(
        sheet.get("talkdnd_identity").is_some(),
        "the program write must keep unknown sheet keys: {}",
        serde_norway::to_string(&sheet).unwrap_or_default()
    );

    // The next level (5) registers no advancement opportunity for a 2014
    // fighter, so the chain refuses before any submit material exists.
    let next = fixture.derive_raw();
    assert!(!next.status.success());
    let report: Value = serde_json::from_slice(&next.stdout).unwrap();
    assert_eq!(report["selection"]["decision"], "rejected");
    assert!(
        stdout(&next).contains("该等级没有登记的成长机会"),
        "{}",
        stdout(&next)
    );
}

// --------------------------------------------------------------------- AC-2 --

#[test]
fn encounter_states_only_allow_preview_until_the_dm_closes_them() {
    let _serial = serial();
    let fixture = Fixture::new("encounters");
    if !fixture.try_migrate_to_schema_11() {
        return;
    }

    let binding = fixture.derive_binding(&[]);
    let closed = |reason: &str| registration("abababababababababababababababab", Some(reason));

    // An open encounter only allows preview.
    encounter_state(
        &fixture,
        "fight.state.json",
        open_state(&fixture, "abababababababababababababababab"),
    );
    let before = fixture.snapshot_tree();
    let refused = fixture.submit(&binding);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    assert!(
        stderr(&refused).contains("只允许预览"),
        "{}",
        stderr(&refused)
    );
    assert_eq!(fixture.snapshot_tree(), before);

    // A pending reaction is the same refusal.
    encounter_state(
        &fixture,
        "fight.state.json",
        pending_reaction_state(&fixture, "abababababababababababababababab"),
    );
    let before = fixture.snapshot_tree();
    let refused = fixture.submit(&binding);
    assert!(!refused.status.success());
    assert!(stderr(&refused).contains("只允许预览"));
    assert_eq!(fixture.snapshot_tree(), before);

    // A corrupt state cannot prove ownership: refuse.
    fs::write(fixture.save.join("combat/fight.state.json"), b"not json").unwrap();
    let before = fixture.snapshot_tree();
    let refused = fixture.submit(&binding);
    assert!(!refused.status.success());
    assert_eq!(fixture.snapshot_tree(), before);

    // Duplicate registration ids cannot prove ownership either.
    let state = open_state(&fixture, "abababababababababababababababab");
    encounter_state(&fixture, "fight.state.json", state.clone());
    encounter_state(&fixture, "boss.state.json", state);
    let before = fixture.snapshot_tree();
    let refused = fixture.submit(&binding);
    assert!(!refused.status.success());
    assert!(stderr(&refused).contains("只允许预览"));
    assert_eq!(fixture.snapshot_tree(), before);
    fs::remove_file(fixture.save.join("combat/boss.state.json")).unwrap();

    // A legacy pre-registration snapshot stays preview-only until the DM
    // registers and closes it.
    let legacy = json!({
        "schema_version": 1,
        "party_state": fixture.save.join("combat/party-state.yaml"),
    });
    encounter_state(&fixture, "fight.state.json", legacy);
    let before = fixture.snapshot_tree();
    let refused = fixture.submit(&binding);
    assert!(!refused.status.success());
    assert!(stderr(&refused).contains("只允许预览"));
    assert_eq!(fixture.snapshot_tree(), before);
    // The DM registers the old encounter and closes it with a review note.
    encounter_state(
        &fixture,
        "fight.state.json",
        json!({
            "schema_version": 5,
            "party_state": fixture.save.join("combat/party-state.yaml"),
            "registration": closed("Reviewed old encounter"),
        }),
    );

    // A normal explicit closure and a DM-retreat closure both allow submit.
    encounter_state(
        &fixture,
        "fight.state.json",
        json!({
            "schema_version": 5,
            "party_state": fixture.save.join("combat/party-state.yaml"),
            "registration": closed("Fixture retreat"),
        }),
    );
    let fresh_binding = fixture.derive_binding(&[]);
    let done = fixture.submit(&fresh_binding);
    assert!(done.status.success(), "{}", stdout(&done) + &stderr(&done));
}

/// The concurrency proof: the encounter gate is re-evaluated with the SAVE
/// lock held after the candidate is built, so an encounter reopened between
/// admit and publish stops the commit with no target written.
#[cfg(target_os = "linux")]
#[test]
fn a_concurrent_reopen_is_caught_by_the_in_lock_gate() {
    let _serial = serial();
    let fixture = Fixture::new("reopen");
    if !fixture.try_migrate_to_schema_11() || !admitted_ext4(&fixture) {
        return;
    }
    let closed = encounter_state(
        &fixture,
        "fight.state.json",
        json!({
            "schema_version": 5,
            "party_state": fixture.save.join("combat/party-state.yaml"),
            "registration": registration("abababababababababababababababab", Some("closed")),
        }),
    );

    let mut before_targets = snapshot_targets(&fixture);
    before_targets.remove(&PathBuf::from("combat/fight.state.json"));
    let slot = "2030-01-02-01";
    let backups_root = fixture.root.join("Saves").join("_backups");
    let evidence_root = backups_root.join(".operations");
    let evidence_dir = evidence_root.join(slot);
    fs::create_dir_all(&evidence_dir).unwrap();
    let operation_id = "adv-reopen-probe";
    let request = Request {
        root: &fixture.root,
        save_dir: &fixture.save,
        operation_id,
        evidence_root: &evidence_root,
        evidence_dir: &evidence_dir,
        backup_parent: &backups_root,
        candidate_parent: &backups_root,
        overlays: BTreeMap::new(),
        fault: None,
        extra_targets: vec![
            "advancement/hero.yaml".to_owned(),
            "save-meta.yaml".to_owned(),
        ],
        preview_id: Some(fixture.d_binding()),
        instance_tag: "",
        // The "concurrent" writer reopens the encounter right before the
        // publish stage, inside the SAVE-held section.
        hooks: talkdnd::advancement_commit::PublishHooks {
            before_any_publish: Some(&|_| {
                let open = open_state(&fixture, "abababababababababababababababab");
                fs::write(&closed, serde_json::to_vec(&open).unwrap()).unwrap();
            }),
            after_intent: None,
            after_recheck_before_publish: None,
        },
        inner_lock: InnerLockOptions::default(),
        ext4_metadata: true,
    };
    let failed = run_to_complete(&request).expect_err("the reopen must stop the commit");
    assert!(
        failed.report.published_paths.is_empty(),
        "{:?}",
        failed.report
    );
    assert!(
        failed
            .report
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("只允许预览"),
        "{}",
        failed.report.error.clone().unwrap_or_default()
    );
    // The refusal happened before any target write: all protected targets
    // are byte-identical. The injected "concurrent" writer rewrote the
    // encounter state by design, so that one file is excluded from the
    // comparison; the D control state is already excluded by
    // `snapshot_targets`. A zero-write stop records `failed`, which allows
    // ordinary writes again.
    let mut after = snapshot_targets(&fixture);
    after.remove(&PathBuf::from("combat/fight.state.json"));
    assert_eq!(after, before_targets, "no target may change");
    assert_eq!(failed.report.protocol_state, adv::State::Failed);
    let lock = adv::open(&fixture.root, &fixture.save, &adv::OpenOptions::new()).unwrap();
    lock.check_ordinary_write()
        .expect("a zero-write stop records failed and allows ordinary writes");
}

// --------------------------------------------------------------------- AC-3 --

/// The derivation boundary directly on the submit path: hand edits and
/// unknown-provenance values stay, and a fault after publish starts leaves
/// the targets untouched while the leftover refuses ordinary writes.
#[cfg(target_os = "linux")]
#[test]
fn a_publish_fault_keeps_targets_and_records_the_stage() {
    let _serial = serial();
    let fixture = Fixture::new("fault");
    if !fixture.try_migrate_to_schema_11() || !admitted_ext4(&fixture) {
        return;
    }
    let before = snapshot_targets(&fixture);
    let backups_root = fixture.root.join("Saves").join("_backups");
    let evidence_root = backups_root.join(".operations");
    let evidence_dir = evidence_root.join("2030-01-02-01");
    fs::create_dir_all(&evidence_dir).unwrap();
    let request = Request {
        root: &fixture.root,
        save_dir: &fixture.save,
        operation_id: "adv-fault-probe",
        evidence_root: &evidence_root,
        evidence_dir: &evidence_dir,
        backup_parent: &backups_root,
        candidate_parent: &backups_root,
        overlays: BTreeMap::new(),
        fault: Some(Fault::PublishWrite),
        extra_targets: vec![
            "advancement/hero.yaml".to_owned(),
            "save-meta.yaml".to_owned(),
        ],
        preview_id: Some(fixture.d_binding()),
        instance_tag: "",
        hooks: Default::default(),
        inner_lock: InnerLockOptions::default(),
        ext4_metadata: true,
    };
    // Zero overlays mean the publish set is logs + integrity only; the
    // injected write fault stops before anything is published.
    let failed = run_to_complete(&request).expect_err("the fault must stop the run");
    assert!(failed.report.published_paths.is_empty());
    assert_eq!(failed.report.protocol_state, adv::State::InDoubt);
    assert_eq!(
        snapshot_targets(&fixture),
        before,
        "targets must not change"
    );
}

// --------------------------------------------------------------------- AC-4 --

/// Producer half of the pair above: only runs when re-executed with the
/// environment set; otherwise returns immediately so the normal harness
/// run is a no-op. The fault run's stop error shape is asserted here.
#[cfg(target_os = "linux")]
#[test]
fn advancement_fault_leftover_producer() {
    let Ok(root) = std::env::var("TALKDND_ADV_PRODUCER_ROOT") else {
        return;
    };
    let Ok(operation_id) = std::env::var("TALKDND_ADV_PRODUCER_OP") else {
        return;
    };
    let root = PathBuf::from(root);
    let save = root.join("Saves/2030-01-02-01");
    let backups_root = root.join("Saves").join("_backups");
    let evidence_root = backups_root.join(".operations");
    let evidence_dir = evidence_root.join("2030-01-02-01");
    fs::create_dir_all(&evidence_dir).unwrap();
    let request = Request {
        root: &root,
        save_dir: &save,
        operation_id: &operation_id,
        evidence_root: &evidence_root,
        evidence_dir: &evidence_dir,
        backup_parent: &backups_root,
        candidate_parent: &backups_root,
        overlays: BTreeMap::new(),
        fault: Some(Fault::PublishSync),
        extra_targets: vec![
            "advancement/hero.yaml".to_owned(),
            "save-meta.yaml".to_owned(),
        ],
        preview_id: Some(
            binding_preview_id(
                &save,
                &[
                    "advancement/hero.yaml".to_owned(),
                    "save-meta.yaml".to_owned(),
                ],
            )
            .unwrap(),
        ),
        instance_tag: "",
        hooks: Default::default(),
        inner_lock: InnerLockOptions::default(),
        ext4_metadata: true,
    };
    let failed = run_to_complete(&request).expect_err("the fault must leave a leftover");
    let error = failed.report.error.clone().unwrap_or_default();
    assert!(error.contains("日志") || error.contains("停止"), "{error}");

    // The recovery CLI must run from THIS process (its lock acquire then
    // contends only with processes outside this chain). Propagate the
    // recovery child's exit status and output to the parent through
    // unambiguous markers. Args are separated by the ASCII unit separator.
    if let Ok(recovery_args) = std::env::var("TALKDND_ADV_PRODUCER_RECOVER_ARGS") {
        let args: Vec<String> = recovery_args
            .split('\x1f')
            .filter(|arg| !arg.is_empty())
            .map(str::to_owned)
            .collect();
        let mut command = Command::new(env!("CARGO_BIN_EXE_talkdnd"));
        command.arg("--root").arg(&root).args(&args);
        let recovery = bounded_output(command, 120, "recovery CLI");
        println!("RECOVERY_EXIT={}", recovery.status.code().unwrap_or(-1));
        println!("RECOVERY_STDOUT_BEGIN");
        println!("{}", String::from_utf8_lossy(&recovery.stdout));
        println!("RECOVERY_STDERR_BEGIN");
        println!("{}", String::from_utf8_lossy(&recovery.stderr));
        println!("RECOVERY_END");
    }
}

/// Producer half of the fixture pair: builds a fresh synthetic fixture and
/// migrates it to schema 11 through the in-child D run (the parent test
/// process never opens the fixture's advancement lock file). Prints
/// `PRODUCER_ROOT=<path>` for the parent; only runs when re-executed with
/// the tag environment set, otherwise the normal harness run is a no-op.
#[cfg(target_os = "linux")]
#[test]
fn advancement_fixture_migrate_producer() {
    let Ok(tag) = std::env::var("TALKDND_ADV_PRODUCER_TAG") else {
        return;
    };
    let fixture = Fixture::new(&tag);
    assert!(
        fixture.try_migrate_to_schema_11(),
        "the producer environment must admit the migration"
    );
    // Keep the fixture directory alive for the parent: dropping here would
    // remove_dir_all the whole fixture before the parent's admission check.
    let root_line = fixture.root.display().to_string();
    std::mem::forget(fixture);
    println!("PRODUCER_ROOT={root_line}");
}

/// A fixture at schema 11 in the admitted environment with one leftover
/// `in_doubt` operation, ready for the recovery CLI tests.
///
/// Both in-process D runs of the fixture chain (the migration and the
/// fault run) are executed by re-executing this test binary as producer
/// children, so this test process never opens the fixture's advancement
/// lock file itself: a leaked handle here would make every spawned
/// recovery child fail closed (the CI anomaly these helpers document).
#[cfg(target_os = "linux")]
fn leftover_in_doubt_fixture(tag: &str, operation_id: &str) -> Fixture {
    eprintln!("fixture phase: migrate producer starting");
    let mut migrate_command = Command::new(std::env::current_exe().expect("current test exe"));
    migrate_command
        .arg("advancement_fixture_migrate_producer")
        .arg("--exact")
        .arg("--nocapture")
        .env("TALKDND_ADV_PRODUCER_TAG", tag);
    let migrate = bounded_output(migrate_command, 300, "migrate producer");
    assert!(
        migrate.status.success(),
        "migrate producer child failed: {}{}",
        String::from_utf8_lossy(&migrate.stdout),
        String::from_utf8_lossy(&migrate.stderr)
    );
    let migrate_stdout = String::from_utf8_lossy(&migrate.stdout).to_string();
    let root_line = migrate_stdout
        .lines()
        .find(|line| line.starts_with("PRODUCER_ROOT="))
        .unwrap_or_else(|| {
            panic!(
                "migrate producer printed no fixture root; stdout:
{migrate_stdout}"
            )
        })
        .strip_prefix("PRODUCER_ROOT=")
        .expect("producer root line")
        .to_owned();
    eprintln!("fixture phase: migrate producer done");
    let fixture = Fixture {
        root: PathBuf::from(&root_line),
        save: PathBuf::from(&root_line).join("Saves/2030-01-02-01"),
    };
    let verdict = talkdnd::advancement_admission::inspect(
        &fixture.save,
        fixture.root.join("Saves").as_path(),
        &talkdnd::advancement_admission::ApprovedRoots {
            saves: fixture.root.join("Saves").as_path(),
            backups: fixture.root.join("Saves").as_path(),
            synchronized: &[],
        },
    );
    assert!(
        matches!(verdict, talkdnd::advancement_admission::Admission::Admitted),
        "recovery tests need the admitted env; producer root {}: {verdict:?}",
        fixture.root.display()
    );
    eprintln!("fixture phase: admission checked");
    let mut fault_command = Command::new(std::env::current_exe().expect("current test exe"));
    fault_command
        .arg("advancement_fault_leftover_producer")
        .arg("--exact")
        .env("TALKDND_ADV_PRODUCER_ROOT", root_line)
        .env("TALKDND_ADV_PRODUCER_OP", operation_id);
    let fault = bounded_output(fault_command, 300, "fault producer");
    assert!(
        fault.status.success(),
        "fault producer child failed: {}{}",
        String::from_utf8_lossy(&fault.stdout),
        String::from_utf8_lossy(&fault.stderr)
    );
    eprintln!("fixture phase: fault producer done");
    // The parent holds no fixture handle; prove the children acquire.
    eprintln!("fixture phase: probe inspect child starting");
    let probe = fixture.command(&["advancement", "recover"]);
    assert!(
        !stderr(&probe).contains("lock_timeout"),
        "fresh fixture still lock_timeout: {}",
        stderr(&probe)
    );
    fixture
}

/// The read-only inspection contract: the CLI reports the stage and
/// materials, names the leftover operation, writes nothing, and does not
/// auto-replay. An in_doubt leftover inspects with exit 1 (attention
/// required).
/// Runs one recovery scenario in a re-executed child process of this test
/// binary. The recovery body performs in-process D runs and spawns CLI
/// children that contend on the fixture's lock file; ten CI rounds showed
/// the parent test process can intermittently keep holding a flocked
/// descriptor on that file (kernel FLOCK entry attributed to the test pid,
/// with an owned File wrapper that cannot be closed from outside), which
/// fail-closes the recovery children. Running the whole scenario body in a
/// child process makes any such handle die with the child, so the scenario
/// is deterministic; the parent asserts only the child's exit status and
/// captured output.
#[cfg(target_os = "linux")]
fn recovery_scenario_child(name: &str, marker: &str) -> Output {
    // Serialize scenarios across the whole test-binary run: each scenario
    // child runs nested producer/CLI children, and piling several of them
    // onto a small CI runner starves them into the 300s watchdogs.
    let mut serialization = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(std::env::temp_dir().join("talkdnd-adv-recovery-serial-lock"))
        .expect("open the recovery serialization lock");
    serialization
        .lock()
        .expect("lock the recovery serialization lock");
    let output = bounded_scenario_child(name, marker);
    drop(serialization);
    output
}

fn bounded_scenario_child(name: &str, marker: &str) -> Output {
    let mut scenario_command = Command::new(std::env::current_exe().expect("current test exe"));
    scenario_command
        .arg(name)
        .arg("--exact")
        .arg("--nocapture")
        .env("TALKDND_ADV_RECOVERY_SCENARIO", marker);
    bounded_output(scenario_command, 300, "recovery scenario")
}

/// Child-side gate: returns true when this process was re-executed to run
/// the named recovery scenario.
#[cfg(target_os = "linux")]
fn recovery_scenario_requested(marker: &str) -> bool {
    std::env::var("TALKDND_ADV_RECOVERY_SCENARIO").as_deref() == Ok(marker)
}

#[cfg(target_os = "linux")]
#[test]
fn recovery_inspect_reports_materials_and_writes_nothing_parent() {
    let output = recovery_scenario_child(
        "recovery_inspect_reports_materials_and_writes_nothing_child",
        "inspect",
    );
    assert!(
        output.status.success(),
        "recovery inspect child failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn recovery_inspect_reports_materials_and_writes_nothing_child() {
    if !recovery_scenario_requested("inspect") {
        return;
    }
    let _serial = serial();
    let fixture = leftover_in_doubt_fixture("recover-inspect", "adv-leftover-1");
    let leftover = fixture.snapshot_tree();

    let inspect = fixture.command(&["advancement", "recover"]);
    let out = stdout(&inspect);
    assert!(out.contains("只读检查"), "{out}");
    // The inspection actually took the lock and read the leftover: naming
    // the original operation proves it, so a silent lock timeout cannot
    // pass for a completed inspection here.
    assert!(out.contains("原操作 adv-leftover-1"), "{out}");
    assert!(out.contains("未写任何目标"), "{out}");
    leak_check(&fixture, "after the inspect child");
    assert_eq!(fixture.snapshot_tree(), leftover, "inspect must not write");
}

/// Explicit rollback: targets return to the preimage, the protocol ends
/// `failed`, ordinary writes are allowed again, and a repeated recovery is
/// refused at the terminal write without re-applying anything.
#[cfg(target_os = "linux")]
#[test]
fn recovery_rolls_back_by_explicit_choice_and_repeat_does_not_reapply_child_parent() {
    let output = recovery_scenario_child(
        "recovery_rolls_back_by_explicit_choice_and_repeat_does_not_reapply_child",
        "rollback",
    );
    assert!(
        output.status.success(),
        "recovery child rollback failed: {}
{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn recovery_rolls_back_by_explicit_choice_and_repeat_does_not_reapply_child() {
    if !recovery_scenario_requested("rollback") {
        return;
    }
    let _serial = serial();
    eprintln!("scenario phase: fixture built");
    let fixture = leftover_in_doubt_fixture("recover-rollback", "adv-leftover-1");
    eprintln!("scenario phase: rollback recovery starting");

    let recover = recover_command_producer_chained(
        &fixture,
        "adv-leftover-1",
        &[
            "advancement",
            "recover",
            "--choice",
            "rollback",
            "--confirm",
        ],
    );
    assert!(
        recover.status.success(),
        "{}",
        stdout(&recover) + &stderr(&recover)
    );
    let out = stdout(&recover);
    assert!(out.contains("回滚到前像"), "{out}");
    assert!(
        out.contains("本次写入") || out.contains("此前已应用"),
        "{out}"
    );
    let lock = adv::open(&fixture.root, &fixture.save, &adv::OpenOptions::new()).unwrap();
    lock.check_ordinary_write()
        .expect("a finished rollback allows ordinary writes again");

    // A repeated recovery is refused at the terminal write (the leftover is
    // already resolved) and re-applies nothing: every file is already at
    // its rolled-back state and no byte changes.
    let after = fixture.snapshot_tree();
    let repeat = recover_command_producer_chained(
        &fixture,
        "adv-leftover-1",
        &[
            "advancement",
            "recover",
            "--choice",
            "rollback",
            "--confirm",
        ],
    );
    assert!(
        !repeat.status.success(),
        "{}",
        stdout(&repeat) + &stderr(&repeat)
    );
    let out = stdout(&repeat) + &stderr(&repeat);
    assert!(out.contains("终态"), "{out}");
    assert_eq!(
        fixture.snapshot_tree(),
        after,
        "repeat recovery must not write"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn recovery_can_continue_to_the_target_and_reports_manual_items_child_parent() {
    let output = recovery_scenario_child(
        "recovery_can_continue_to_the_target_and_reports_manual_items_child",
        "continue",
    );
    assert!(
        output.status.success(),
        "recovery child continue failed: {}
{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn recovery_can_continue_to_the_target_and_reports_manual_items_child() {
    if !recovery_scenario_requested("continue") {
        return;
    }
    let _serial = serial();
    eprintln!("scenario phase: fixture built");
    let fixture = leftover_in_doubt_fixture("recover-continue", "adv-leftover-1");
    eprintln!("scenario phase: continue recovery starting");
    let recover = recover_command_producer_chained(
        &fixture,
        "adv-leftover-1",
        &[
            "advancement",
            "recover",
            "--choice",
            "continue",
            "--confirm",
        ],
    );
    assert!(
        recover.status.success(),
        "{}",
        stdout(&recover) + &stderr(&recover)
    );
    let out = stdout(&recover);
    assert!(out.contains("继续到目标"), "{out}");
    // The integrity manifest was published, so the protocol ended complete.
    let lock = adv::open(&fixture.root, &fixture.save, &adv::OpenOptions::new()).unwrap();
    lock.check_ordinary_write()
        .expect("a completed recovery allows ordinary writes again");
}

/// Later manual edits are protected: a file that is neither the preimage nor
/// the target stops the recovery and keeps the edit for a human merge.
#[cfg(target_os = "linux")]
#[test]
fn recovery_protects_later_manual_edits_child_parent() {
    let output = recovery_scenario_child("recovery_protects_later_manual_edits_child", "manual");
    assert!(
        output.status.success(),
        "recovery child manual failed: {}
{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn recovery_protects_later_manual_edits_child() {
    if !recovery_scenario_requested("manual") {
        return;
    }
    let _serial = serial();
    let fixture = leftover_in_doubt_fixture("recover-manual", "adv-leftover-1");
    let session = fixture.save.join("Sessions/2030-01-02.md");
    let mut edited = fs::read(&session).unwrap();
    edited.extend(b"- later hand note\n");
    fs::write(&session, &edited).unwrap();

    let recover = recover_command_producer_chained(
        &fixture,
        "adv-leftover-1",
        &[
            "advancement",
            "recover",
            "--choice",
            "rollback",
            "--confirm",
        ],
    );
    assert!(!recover.status.success(), "{}", stdout(&recover));
    let combined = stdout(&recover) + &stderr(&recover);
    assert!(
        combined.contains("人工") || combined.contains("停止"),
        "{combined}"
    );
    assert_eq!(
        fs::read(&session).unwrap(),
        edited,
        "the hand edit survives"
    );
}

/// A corrupted work record is unknown evidence: the entry refuses to write
/// and reports in_doubt for manual handling only.
#[cfg(target_os = "linux")]
#[test]
fn unknown_recovery_evidence_stops_in_doubt_child_parent() {
    let output =
        recovery_scenario_child("unknown_recovery_evidence_stops_in_doubt_child", "unknown");
    assert!(
        output.status.success(),
        "recovery child unknown failed: {}
{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn unknown_recovery_evidence_stops_in_doubt_child() {
    if !recovery_scenario_requested("unknown") {
        return;
    }
    let _serial = serial();
    let fixture = leftover_in_doubt_fixture("recover-unknown", "adv-leftover-1");
    // A leftover operation plus a corrupt work record that claims to belong
    // to it: re-entry discovery picks that record, the unreadable evidence
    // must stop the recovery in in_doubt for manual handling only.
    // (The second fault below reuses the same producer mechanism with a new
    // operation id on the same fixture.)
    let operations = fixture
        .root
        .join("Saves/_backups/.operations/2030-01-02-01");
    let work = operations.join("recover-bogus-work.yaml");
    fs::write(
        &work,
        b"# claims this operation, but the body is not a work record\noriginal_operation_id: adv-leftover-1\nnot: [a, work, record\n",
    )
    .unwrap();
    let before = snapshot_targets(&fixture);
    let recover = recover_command_producer_chained(
        &fixture,
        "adv-leftover-1",
        &[
            "advancement",
            "recover",
            "--choice",
            "rollback",
            "--confirm",
        ],
    );
    assert!(!recover.status.success(), "{}", stdout(&recover));
    let combined = stdout(&recover) + &stderr(&recover);
    assert!(
        combined.contains("in_doubt") || combined.contains("无法判定"),
        "{combined}"
    );
    assert_eq!(
        snapshot_targets(&fixture),
        before,
        "unknown evidence must not write"
    );
}

/// On the unadmitted environment a confirmed recovery refuses before any
/// write. This is the branch every non-admitted platform (including
/// Windows) exercises.
#[test]
fn a_confirmed_recovery_refuses_writes_outside_the_admitted_environment() {
    let _serial = serial();
    let fixture = Fixture::new("recover-unadmitted");
    if fixture.try_migrate_to_schema_11() {
        return;
    }
    let before = fixture.snapshot_tree();
    let recover = fixture.command(&[
        "advancement",
        "recover",
        "--choice",
        "rollback",
        "--confirm",
    ]);
    assert!(!recover.status.success(), "{}", stdout(&recover));
    // Depending on how far this environment got, the refusal is either the
    // protocol preflight (no control files) or the admission observation.
    let message = stderr(&recover);
    assert!(
        message.contains("准入") || message.contains("成长协议"),
        "{message}"
    );
    assert_eq!(fixture.snapshot_tree(), before);
}

/// Keep the digest recomputation exercised on platforms where the write
/// tests are skipped: an unchanged save binds to the same digest.
#[test]
fn the_read_only_chain_reports_a_stable_binding_digest() {
    let _serial = serial();
    let fixture = Fixture::new("digest");
    let _ = fixture.try_migrate_to_schema_11();
    let first = fixture.derive_binding(&[]);
    let second = fixture.derive_binding(&[]);
    assert_eq!(first, second, "an unchanged save binds to the same digest");
}
