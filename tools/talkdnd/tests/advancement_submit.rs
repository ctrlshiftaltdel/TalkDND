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

#[cfg(target_os = "linux")]
use combat_sim::content::pack::SCHEMA_VERSION;
#[cfg(target_os = "linux")]
use combat_sim::content::schema::{ContentFile, DomainEntity};
#[cfg(target_os = "linux")]
use combat_sim::content::{ContentPack, Distribution, PackMeta};
use serde_json::{json, Value};
use talkdnd::advancement_commit::binding_preview_id;
#[cfg(target_os = "linux")]
use talkdnd::advancement_commit::{run_to_complete, Fault, PublishHooks, Request};
#[cfg(target_os = "linux")]
use talkdnd::advancement_inner_lock::InnerLockOptions;
#[cfg(target_os = "linux")]
use talkdnd::advancement_lock as adv;
use talkdnd::advancement_sidecar::BindingConfirm;
#[cfg(target_os = "linux")]
use talkdnd::advancement_submit::{reverify_and_build, SubmitSelection};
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
        self.card_sheet("[]");
    }

    /// The same card with the structured sheet recording prior feats, so
    /// the selection kernel's duplicate policy is exercised end to end.
    fn card_with_feats(&self, feats: &str) {
        self.card_sheet(&format!("[{feats}]"));
    }

    fn card_sheet(&self, feats_list: &str) {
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
                "version: 1\nid: hero\nname: Synthetic Hero\nfile: Characters/hero.md\nruleset: \"2014\"\ncontroller: player\ninfo: {{class: fighter, background: acolyte}}\nfeats: {feats_list}\nspells:\n  mode: prepared\n  prepared: [bless]\ncombat:\n{indented}",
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
    /// Writes a second character (markdown + structured sheet) so a party
    /// with more than one member passes the candidate validation; the party
    /// boundary test uses it to prove other members are untouched.
    #[cfg(target_os = "linux")]
    fn second_character(&self) {
        // Distinct id and name: two identical carrier blocks would be an
        // ambiguous identity instead of two bound characters.
        let block = FIGHTER_2014_BLOCK
            .replace("id: hero", "id: ally")
            .replace("name: Synthetic Hero", "name: Synthetic Ally");
        let indented: String = block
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
            "Characters/ally.md",
            format!("# Synthetic Ally\n\n```combat yaml\n{block}```\n\n").as_bytes(),
        );
        write(
            &self.save,
            "sheets/ally.yaml",
            format!(
                "version: 1\nid: ally\nname: Synthetic Ally\nfile: Characters/ally.md\nruleset: \"2014\"\ncontroller: player\ninfo: {{class: fighter, background: acolyte}}\nfeats: []\nspells:\n  mode: prepared\n  prepared: [bless]\ncombat:\n{indented}"
            )
            .as_bytes(),
        );
    }

    fn try_migrate_to_schema_11(&self) -> bool {
        self.try_migrate_inner(None)
    }

    #[cfg(target_os = "linux")]
    fn try_migrate_with_feats(&self, feats: &str) -> bool {
        self.try_migrate_inner(Some(feats))
    }

    fn try_migrate_inner(&self, feats: Option<&str>) -> bool {
        match feats {
            Some(feats) => self.card_with_feats(feats),
            None => self.card(),
        }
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
        let report = self.derive_report();
        let binding = report["submission_binding"].as_str().unwrap();
        assert!(binding.starts_with("sha256:"), "{binding}");
        binding.to_owned()
    }

    /// Runs the read-only derive chain with an explicit selection (for
    /// example `["--select-feat", "<id>"]`) and returns the parsed report.
    #[cfg(target_os = "linux")]
    fn derive_selecting(&self, select: &[&str]) -> Value {
        let mut args = vec![
            "advancement",
            "identity-preview",
            "--level-up",
            "hero",
            "--json",
            "--derive",
            "--select-opportunity",
            ASI_2014,
        ];
        args.extend_from_slice(select);
        let output = self.command(&args);
        // A rejected selection prints its report to stdout and exits 1;
        // callers assert `selection.decision` either way.
        assert!(
            output.status.success() || !String::from_utf8_lossy(&output.stdout).is_empty(),
            "derive produced no report: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn derive_report(&self) -> Value {
        let output = self.derive_raw();
        assert!(
            output.status.success(),
            "derive failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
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

    /// The submit CLI with a feat selection instead of abilities.
    #[cfg(target_os = "linux")]
    fn submit_feat(&self, binding: &str, feat: &str) -> Output {
        let args = vec![
            "advancement".to_owned(),
            "submit".to_owned(),
            "--level-up".to_owned(),
            "hero".to_owned(),
            "--select-opportunity".to_owned(),
            ASI_2014.to_owned(),
            "--select-feat".to_owned(),
            feat.to_owned(),
            "--preview-id".to_owned(),
            binding.to_owned(),
        ];
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.command(&refs)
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

/// Diagnostic: names every process holding an open descriptor on the
/// given lock file (pid, fd, cmdline). Purely informational output for
/// CI failures; scans are best-effort and skip unreadable entries.
#[cfg(target_os = "linux")]
fn dump_lock_holders(lock_file: &Path, phase: &str) {
    let mut holders = Vec::new();
    if let Ok(proc_dir) = fs::read_dir("/proc") {
        for entry in proc_dir.flatten() {
            let pid = entry.file_name().to_string_lossy().to_string();
            if !pid.bytes().all(|byte| byte.is_ascii_digit()) {
                continue;
            }
            let Ok(fds) = fs::read_dir(entry.path().join("fd")) else {
                continue;
            };
            for fd in fds.flatten() {
                if fs::read_link(fd.path()).is_ok_and(|target| target == lock_file) {
                    let cmdline = fs::read_to_string(entry.path().join("cmdline"))
                        .map(|raw| raw.replace('\0', " "))
                        .unwrap_or_else(|_| "<unreadable>".to_owned());
                    holders.push(format!(
                        "pid {pid} fd {} cmd {}",
                        fd.file_name().to_string_lossy(),
                        cmdline.trim()
                    ));
                }
            }
        }
    }
    eprintln!(
        "holders[{phase}] {}: {}",
        lock_file.display(),
        if holders.is_empty() {
            "none".to_owned()
        } else {
            holders.join("; ")
        }
    );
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
#[cfg(target_os = "linux")]
fn snapshot_targets(fixture: &Fixture) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = fixture.snapshot_tree();
    out.remove(&PathBuf::from(".talkdnd.advancement.state"));
    out
}

/// The authoritative gate is #344's own admission inspection.
#[cfg(target_os = "linux")]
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
/// One synthetic SRD 2014 feats-pack entry. `data` carries the shapes the
/// duplicate policy reads (`prerequisites`, `repeatable`); `text` is the
/// retained description whose absence means unknown extraction.
#[cfg(target_os = "linux")]
fn pack_feat(id: &str, data: Value, text: Option<&str>) -> DomainEntity {
    DomainEntity {
        id: id.to_owned(),
        name: Some(format!("Fixture {id}")),
        text: text.map(str::to_owned),
        manual: Some("never print synthetic hidden effect".to_owned()),
        data: Some(data),
        ..Default::default()
    }
}

/// Writes the fixture's authorized SRD feats catalog (2014 edition).
#[cfg(target_os = "linux")]
fn write_feats_pack(fixture: &Fixture, feats: &[DomainEntity]) {
    let pack = ContentPack::new(
        PackMeta {
            id: "srd-5.1-feats".to_owned(),
            name: None,
            edition: "2014".to_owned(),
            source: Some("synthetic".to_owned()),
            license: Some("test".to_owned()),
            distribution: Distribution::Srd,
            schema_version: SCHEMA_VERSION,
            content_hash: None,
            created_at: None,
            description: None,
        },
        ContentFile {
            feats: Some(feats.to_vec()),
            ..Default::default()
        },
    )
    .unwrap();
    write(
        &fixture.root,
        "Rules/combat/2014/srd/srd-5.1-feats.pack.json",
        &serde_json::to_vec(&pack).unwrap(),
    );
}

/// A world clock whose casting handoff is still attached to an encounter:
/// the "unsettled clock handoff" state the advancement gate refuses.
fn handoff_clock() -> Value {
    json!({
        "clock": {
            "elapsed_seconds": 42,
            "casting": {
                "handoff": {
                    "id": "cast-hero-bless",
                    "encounter_file": "fight.state.json",
                    "before_digest": "0".repeat(64),
                    "start_round": 2,
                }
            }
        }
    })
}

/// Waits for an already-spawned child, killing it past `secs`, with the
/// same captured-output contract as `bounded_output`.
#[cfg(target_os = "linux")]
fn finish_child(mut child: std::process::Child, secs: u64, what: &str) -> Output {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        match child.try_wait().expect("try_wait child") {
            Some(status) => {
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
            None => {
                if std::time::Instant::now() > deadline {
                    let _ = child.kill();
                    panic!("{what} timed out after {secs}s");
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }
}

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
    // The live member was injured (20/28): the reviewed max moves, the
    // absolute current HP stays put (round-2 AC-3).
    assert_eq!(hero["hp"].as_i64(), Some(20), "{}", show(hero));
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

    // No binding: a missing growth record is not "matched", so the chain
    // stays readable but issues no submission digest, and the submit
    // refuses before any re-derivation result can be applied.
    fs::write(&markdown_path, &original).unwrap();
    let sidecar = fixture.save.join("advancement/hero.yaml");
    let sidecar_bytes = fs::read(&sidecar).unwrap();
    fs::remove_file(&sidecar).unwrap();
    let unbound_report = fixture.derive_report();
    assert_eq!(
        unbound_report["submission_binding"], "unavailable_in_read_only_preview",
        "{}",
        unbound_report
    );
    let reason = unbound_report["submission_binding_reason"]
        .as_str()
        .unwrap();
    assert!(
        reason.contains("身份") || reason.contains("绑定不完整"),
        "{reason}"
    );
    let before = fixture.snapshot_tree();
    let unbound = fixture.submit(&binding);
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
    // An unsettled casting handoff keeps the campaign clock attached to an
    // encounter: preview only, and the read-only chain issues no digest.
    encounter_state(
        &fixture,
        "fight.state.json",
        json!({
            "schema_version": 5,
            "party_state": fixture.save.join("combat/party-state.yaml"),
            "registration": closed("closed"),
        }),
    );
    write(
        &fixture.save,
        "world-time.yaml",
        &serde_json::to_vec(&handoff_clock()).unwrap(),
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
    let report = fixture.derive_report();
    assert_eq!(
        report["submission_binding"], "unavailable_in_read_only_preview",
        "{}",
        report
    );
    let reason = report["submission_binding_reason"].as_str().unwrap();
    assert!(reason.contains("遭遇"), "{reason}");
}

/// Each documented close form is submitted against on its own fixture, so
/// no later state can overwrite the one the submit actually runs against.
#[cfg(target_os = "linux")]
fn submit_succeeds_with_closed(tag: &str, close_reason: &str) {
    let _serial = serial();
    let fixture = Fixture::new(tag);
    if !fixture.try_migrate_to_schema_11() || !admitted_ext4(&fixture) {
        return;
    }
    encounter_state(
        &fixture,
        "fight.state.json",
        json!({
            "schema_version": 5,
            "party_state": fixture.save.join("combat/party-state.yaml"),
            "registration": registration(
                "abababababababababababababababab",
                Some(close_reason),
            ),
        }),
    );
    let binding = fixture.derive_binding(&[]);
    let done = fixture.submit(&binding);
    assert!(done.status.success(), "{}", stdout(&done) + &stderr(&done));
    leak_check(&fixture, "after the submit");
}

#[cfg(target_os = "linux")]
#[test]
fn submit_succeeds_after_a_normal_explicit_closure() {
    submit_succeeds_with_closed("close-normal", "closed");
}

#[cfg(target_os = "linux")]
#[test]
fn submit_succeeds_after_a_dm_retreat_closure() {
    submit_succeeds_with_closed("close-retreat", "Fixture retreat");
}

/// The old encounter is registered and closed with a review note, and that
/// exact state is the one the submit runs against (round-1 fix: it used to
/// be overwritten by the retreat state before the call).
#[cfg(target_os = "linux")]
#[test]
fn submit_succeeds_after_the_old_encounter_is_registered_and_reviewed() {
    submit_succeeds_with_closed("close-reviewed", "Reviewed old encounter");
}

/// AC-3: the duplicate policy is the selection kernel's alone. A grant
/// the rule data marks explicitly repeatable can be taken again even
/// though the sheet already records it: the real CLI submits, and the
/// sheet records both takings.
#[cfg(target_os = "linux")]
#[test]
fn a_recorded_repeatable_feat_can_be_taken_again() {
    let _serial = serial();
    let fixture = Fixture::new("feat-repeat");
    if !fixture.try_migrate_with_feats("repeatable-grant") || !admitted_ext4(&fixture) {
        return;
    }
    write_feats_pack(
        &fixture,
        &[pack_feat(
            "repeatable-grant",
            json!({
                "repeatable": "You can take this feat more than once.",
            }),
            Some("Fixture description retained."),
        )],
    );
    let report = fixture.derive_selecting(&["--select-feat", "repeatable-grant"]);
    assert_eq!(report["selection"]["decision"], "verified", "{}", report);
    let binding = report["submission_binding"].as_str().unwrap().to_owned();
    let done = fixture.submit_feat(&binding, "repeatable-grant");
    assert!(done.status.success(), "{}", stdout(&done) + &stderr(&done));
    let sheet = fs::read_to_string(fixture.save.join("sheets/hero.yaml")).unwrap();
    assert_eq!(
        sheet.matches("repeatable-grant").count(),
        2,
        "both takings must be recorded: {sheet}"
    );
    leak_check(&fixture, "after the repeatable-feat submit");
}

/// The two refused duplicate shapes: a once-only grant already recorded,
/// and a conditionally repeatable grant whose condition cannot be checked
/// without a DM confirmation. Both refuse through the real CLI and write
/// nothing.
#[cfg(target_os = "linux")]
#[test]
fn a_recorded_once_only_feat_and_an_unconfirmed_conditional_refuse() {
    let _serial = serial();
    let zero_digest = format!("sha256:{}", "0".repeat(64));

    // Once-only (SRD default), already recorded: known duplicate.
    let fixture = Fixture::new("feat-once");
    if !fixture.try_migrate_with_feats("silent-grant") || !admitted_ext4(&fixture) {
        return;
    }
    write_feats_pack(
        &fixture,
        &[pack_feat(
            "silent-grant",
            json!({}),
            Some("Fixture description retained."),
        )],
    );
    let report = fixture.derive_selecting(&["--select-feat", "silent-grant"]);
    assert_eq!(report["selection"]["decision"], "rejected", "{}", report);
    let before = fixture.snapshot_tree();
    let refused = fixture.submit_feat(&zero_digest, "silent-grant");
    assert!(!refused.status.success(), "{}", stdout(&refused));
    let combined = stdout(&refused) + &stderr(&refused);
    assert!(combined.contains("提交拒绝"), "{combined}");
    assert!(combined.contains("known_duplicate"), "{combined}");
    assert_eq!(fixture.snapshot_tree(), before);

    // Conditionally repeatable, condition unverifiable, no DM basis.
    let fixture = Fixture::new("feat-cond");
    if !fixture.try_migrate_with_feats("conditional-grant") || !admitted_ext4(&fixture) {
        return;
    }
    write_feats_pack(
        &fixture,
        &[pack_feat(
            "conditional-grant",
            json!({
                "repeatable": "You can take this feat more than once, but you must choose a different spell list each time.",
            }),
            Some("Fixture description retained."),
        )],
    );
    let report = fixture.derive_selecting(&["--select-feat", "conditional-grant"]);
    assert_eq!(report["selection"]["decision"], "rejected", "{}", report);
    let before = fixture.snapshot_tree();
    let refused = fixture.submit_feat(&zero_digest, "conditional-grant");
    assert!(!refused.status.success(), "{}", stdout(&refused));
    let combined = stdout(&refused) + &stderr(&refused);
    assert!(combined.contains("提交拒绝"), "{combined}");
    assert!(combined.contains("未知"), "{combined}");
    assert_eq!(fixture.snapshot_tree(), before);
}

/// AC-1: the D protocol re-runs the complete review with the SAVE lock
/// held (the in-lock candidate hook) and rebuilds the candidate from that
/// pass. A rule/authorization change injected after the pre-validation
/// reads — here: the authorized feats catalog flips the selected grant
/// from plainly repeatable to conditional — is refused with zero writes,
/// while the D-protected-file digests stay identical.
#[cfg(target_os = "linux")]
#[test]
fn the_in_lock_reverification_refuses_a_change_after_prevalidation() {
    let _serial = serial();
    let fixture = Fixture::new("reverify");
    // The sheet records the taking, so the injected catalog change below
    // actually flips the duplicate verdict in-lock.
    if !fixture.try_migrate_with_feats("repeatable-grant") || !admitted_ext4(&fixture) {
        return;
    }
    write_feats_pack(
        &fixture,
        &[pack_feat(
            "repeatable-grant",
            json!({
                "repeatable": "You can take this feat more than once.",
            }),
            Some("Fixture description retained."),
        )],
    );
    let report = fixture.derive_selecting(&["--select-feat", "repeatable-grant"]);
    assert_eq!(report["selection"]["decision"], "verified", "{}", report);
    let binding = report["submission_binding"].as_str().unwrap().to_owned();

    // Sanity: the same in-lock review the submit installs accepts the
    // attested binding before anything is injected.
    let selection = SubmitSelection {
        opportunity: ASI_2014,
        feat: Some("repeatable-grant"),
        abilities: None,
        declared_source: None,
        dm_confirm: None,
    };
    reverify_and_build(
        &fixture.root,
        &fixture.save,
        &selection,
        &binding,
        None,
        "hero",
    )
    .expect("the pre-injection in-lock review accepts the attested binding");

    let before = snapshot_targets(&fixture);
    let d_binding_before = binding_preview_id(
        &fixture.save,
        &[
            "advancement/hero.yaml".to_owned(),
            "save-meta.yaml".to_owned(),
        ],
    )
    .unwrap();

    let slot = "2030-01-02-01";
    let backups_root = fixture.root.join("Saves").join("_backups");
    let evidence_root = backups_root.join(".operations");
    let evidence_dir = evidence_root.join(slot);
    fs::create_dir_all(&evidence_dir).unwrap();
    let hook = |_locked_save: &Path| {
        // THE INJECTION: lands after the pre-validation reads and before
        // the in-lock review runs. The grant now reads conditionally
        // repeatable, which the kernel refuses without a DM confirmation.
        write_feats_pack(
            &fixture,
            &[pack_feat(
                "repeatable-grant",
                json!({
                    "repeatable": "You can take this feat more than once, but you must choose a different spell list each time.",
                }),
                Some("Fixture description retained."),
            )],
        );
        reverify_and_build(
            &fixture.root,
            &fixture.save,
            &selection,
            &binding,
            None,
            "hero",
        )
        .map_err(|err| format!("{err:#}"))
    };
    let request = Request {
        root: &fixture.root,
        save_dir: &fixture.save,
        operation_id: "adv-reverify-probe",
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
        hooks: PublishHooks {
            in_lock_candidate: Some(&hook),
            ..Default::default()
        },
        inner_lock: InnerLockOptions::default(),
        ext4_metadata: true,
    };
    let failed = run_to_complete(&request).expect_err("the in-lock review must refuse");
    assert!(
        failed.report.published_paths.is_empty(),
        "{:?}",
        failed.report.published_paths
    );
    let error = failed.report.error.clone().unwrap_or_default();
    assert!(error.contains("锁内重验失败"), "{error}");
    assert_eq!(
        snapshot_targets(&fixture),
        before,
        "the refusal must not write"
    );
    assert_eq!(
        binding_preview_id(
            &fixture.save,
            &[
                "advancement/hero.yaml".to_owned(),
                "save-meta.yaml".to_owned(),
            ],
        )
        .unwrap(),
        d_binding_before,
        "the D-protected-file digests must be unchanged"
    );
    leak_check(&fixture, "after the in-lock refusal");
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
            in_lock_candidate: None,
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
    let probe_out = stdout(&probe) + &stderr(&probe);
    assert!(
        probe_out.contains("只读检查"),
        "fresh fixture probe inspect did not take the lock and read the leftover: {probe_out}"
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
    let serialization = std::fs::OpenOptions::new()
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

#[cfg(target_os = "linux")]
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

    let rollback_lock = fixture.save.join(".talkdnd.advancement.lock");
    dump_lock_holders(&rollback_lock, "before rollback recovery");
    let recover = fixture.command(&[
        "advancement",
        "recover",
        "--choice",
        "rollback",
        "--confirm",
    ]);
    if !recover.status.success() {
        dump_lock_holders(&rollback_lock, "rollback failure");
    }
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
    // Scoped: the guard holds the advancement lock, and the repeated
    // recovery CLI below must be able to acquire it again.
    {
        let lock = adv::open(&fixture.root, &fixture.save, &adv::OpenOptions::new()).unwrap();
        lock.check_ordinary_write()
            .expect("a finished rollback allows ordinary writes again");
    }

    // A repeated recovery is refused at the terminal write (the leftover is
    // already resolved) and re-applies nothing: every file is already at
    // its rolled-back state and no byte changes.
    let after = fixture.snapshot_tree();
    let repeat = fixture.command(&[
        "advancement",
        "recover",
        "--choice",
        "rollback",
        "--confirm",
    ]);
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
    let recover = fixture.command(&[
        "advancement",
        "recover",
        "--choice",
        "continue",
        "--confirm",
    ]);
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

/// The real-CLI concurrency proof: while a genuine `talkdnd advancement
/// submit` process is mid-run — held at the D admit behind the SAVE lock —
/// an undisciplined writer reopens the encounter. When the CLI acquires
/// the lock, its in-lock admit gate reads the reopened state and refuses;
/// the final file comparison shows nothing written except the reopened
/// encounter state itself.
#[cfg(target_os = "linux")]
#[test]
fn a_real_cli_submit_refuses_a_concurrent_encounter_reopen() {
    let _serial = serial();
    let fixture = Fixture::new("cli-reopen");
    if !fixture.try_migrate_to_schema_11() || !admitted_ext4(&fixture) {
        return;
    }
    let state_path = encounter_state(
        &fixture,
        "fight.state.json",
        json!({
            "schema_version": 5,
            "party_state": fixture.save.join("combat/party-state.yaml"),
            "registration": registration(
                "abababababababababababababababab",
                Some("closed"),
            ),
        }),
    );
    let binding = fixture.derive_binding(&[]);
    let mut before_targets = snapshot_targets(&fixture);
    before_targets.remove(&PathBuf::from("combat/fight.state.json"));

    // Hold the advancement lock so the CLI blocks between its own
    // pre-validation reads and the D admit; the reopen lands in that
    // window.
    let held = adv::open(&fixture.root, &fixture.save, &adv::OpenOptions::new())
        .expect("hold the fixture advancement lock");
    let args = fixture.submit_args(&binding);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut command = Command::new(env!("CARGO_BIN_EXE_talkdnd"));
    command.arg("--root").arg(&fixture.root).args(&refs);
    let child = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn the submit CLI");
    // Give the CLI time to finish its pre-lock phases and block at admit.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let open = open_state(&fixture, "abababababababababababababababab");
    fs::write(&state_path, serde_json::to_vec(&open).unwrap()).unwrap();
    drop(held);

    let output = finish_child(child, 120, "the concurrent submit CLI");
    assert!(
        !output.status.success(),
        "the reopened encounter must refuse: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let combined =
        String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(combined.contains("只允许预览"), "{combined}");
    let mut after_targets = snapshot_targets(&fixture);
    after_targets.remove(&PathBuf::from("combat/fight.state.json"));
    assert_eq!(
        after_targets, before_targets,
        "the final file comparison: nothing written but the reopened state"
    );
    leak_check(&fixture, "after the concurrent CLI refusal");
}

/// AC-3 (round 2): the party target only receives reviewed, before-matched
/// updates. Hand-edited maxima, spent currents, recharge values and other
/// members keep their values; a consistent state receives the auto updates
/// and a repeated submit writes nothing.
#[cfg(target_os = "linux")]
#[test]
fn the_party_write_only_applies_reviewed_matching_updates() {
    let _serial = serial();
    let show = |value: &serde_norway::Value| serde_norway::to_string(value).unwrap_or_default();

    // Inconsistent state: card and party disagree on every party-facing
    // field the derivation touches, and a second member exists.
    let fixture = Fixture::new("party-hand");
    fixture.second_character();
    if !fixture.try_migrate_to_schema_11() || !admitted_ext4(&fixture) {
        return;
    }
    write(
        &fixture.save,
        "combat/party-state.yaml",
        b"version: 1\nmembers:\n  hero:\n    name: Synthetic Hero\n    hp: 20\n    max_hp: 30\n    resources:\n      hit-dice: {current: 1, max: 5, recharge: long}\n      second-flask: {current: 1, max: 9, recharge: short}\n  ally:\n    name: Synthetic Ally\n    hp: 7\n    max_hp: 12\n    resources:\n      hit-dice: {current: 3, max: 3, recharge: long}\n",
    );
    let binding = fixture.derive_binding(&[]);
    let done = fixture.submit(&binding);
    assert!(done.status.success(), "{}", stdout(&done) + &stderr(&done));
    // The reviewed card still gets its auto updates.
    let sheet: serde_norway::Value =
        serde_norway::from_str(&fs::read_to_string(fixture.save.join("sheets/hero.yaml")).unwrap())
            .unwrap();
    assert_eq!(sheet["combat"]["hp"].as_i64(), Some(36));
    assert_eq!(
        sheet["combat"]["resources"]["hit-dice"]["max"].as_i64(),
        Some(4)
    );
    // Every party field kept its hand-edited value, field by field.
    let party: serde_norway::Value = serde_norway::from_str(
        &fs::read_to_string(fixture.save.join("combat/party-state.yaml")).unwrap(),
    )
    .unwrap();
    let hero = &party["members"]["hero"];
    assert_eq!(hero["max_hp"].as_i64(), Some(30), "{}", show(hero));
    assert_eq!(hero["hp"].as_i64(), Some(20), "{}", show(hero));
    assert_eq!(hero["resources"]["hit-dice"]["max"].as_i64(), Some(5));
    assert_eq!(hero["resources"]["hit-dice"]["current"].as_i64(), Some(1));
    assert_eq!(
        hero["resources"]["hit-dice"]["recharge"].as_str(),
        Some("long")
    );
    assert_eq!(hero["resources"]["second-flask"]["max"].as_i64(), Some(9));
    assert_eq!(
        hero["resources"]["second-flask"]["current"].as_i64(),
        Some(1)
    );
    assert_eq!(
        hero["resources"]["second-flask"]["recharge"].as_str(),
        Some("short")
    );
    let ally = &party["members"]["ally"];
    assert_eq!(ally["hp"].as_i64(), Some(7), "{}", show(ally));
    assert_eq!(ally["max_hp"].as_i64(), Some(12));
    assert_eq!(ally["resources"]["hit-dice"]["max"].as_i64(), Some(3));
    assert_eq!(ally["resources"]["hit-dice"]["current"].as_i64(), Some(3));
    // The skipped fields are reported as manual items, not silently lost.
    let out = stdout(&done);
    assert!(out.contains("队伍状态人工项"), "{out}");
    assert!(out.contains("队伍最大 HP 30"), "{out}");
    assert!(out.contains("队伍资源 hit-dice 的 max 5"), "{out}");
    // A repeated submit writes nothing.
    let after = fixture.snapshot_tree();
    let repeat = fixture.submit(&binding);
    assert!(!repeat.status.success(), "{}", stdout(&repeat));
    assert_eq!(fixture.snapshot_tree(), after, "repeat must not write");

    // Consistent state: the reviewed auto updates apply, currents and the
    // unrelated resource keep their values, and nothing is reported.
    let fixture = Fixture::new("party-match");
    fixture.second_character();
    if !fixture.try_migrate_to_schema_11() || !admitted_ext4(&fixture) {
        return;
    }
    write(
        &fixture.save,
        "combat/party-state.yaml",
        b"version: 1\nmembers:\n  hero:\n    name: Synthetic Hero\n    hp: 28\n    max_hp: 28\n    resources:\n      hit-dice: {current: 1, max: 3, recharge: long}\n      second-flask: {current: 1, max: 2, recharge: short}\n  ally:\n    name: Synthetic Ally\n    hp: 7\n    max_hp: 12\n",
    );
    let binding = fixture.derive_binding(&[]);
    let done = fixture.submit(&binding);
    assert!(done.status.success(), "{}", stdout(&done) + &stderr(&done));
    let party: serde_norway::Value = serde_norway::from_str(
        &fs::read_to_string(fixture.save.join("combat/party-state.yaml")).unwrap(),
    )
    .unwrap();
    let hero = &party["members"]["hero"];
    // Full health follows the reviewed maximum; the spent hit die stays
    // spent; the dm_review resource and the other member do not move.
    assert_eq!(hero["max_hp"].as_i64(), Some(36), "{}", show(hero));
    assert_eq!(hero["hp"].as_i64(), Some(36), "{}", show(hero));
    assert_eq!(hero["resources"]["hit-dice"]["max"].as_i64(), Some(4));
    assert_eq!(hero["resources"]["hit-dice"]["current"].as_i64(), Some(1));
    assert_eq!(hero["resources"]["second-flask"]["max"].as_i64(), Some(2));
    assert_eq!(
        hero["resources"]["second-flask"]["current"].as_i64(),
        Some(1)
    );
    let ally = &party["members"]["ally"];
    assert_eq!(ally["hp"].as_i64(), Some(7), "{}", show(ally));
    assert_eq!(ally["max_hp"].as_i64(), Some(12));
    let out = stdout(&done);
    assert!(!out.contains("队伍状态人工项"), "{out}");
    // Repeated submit: zero writes.
    let after = fixture.snapshot_tree();
    let repeat = fixture.submit(&binding);
    assert!(!repeat.status.success(), "{}", stdout(&repeat));
    assert_eq!(fixture.snapshot_tree(), after, "repeat must not write");

    // A hand-edited current above the reviewed new maximum: the resource
    // keeps its original values (no unreviewed truncation) and the skip is
    // reported, while the other reviewed updates still apply.
    let fixture = Fixture::new("party-overflow");
    if !fixture.try_migrate_to_schema_11() || !admitted_ext4(&fixture) {
        return;
    }
    write(
        &fixture.save,
        "combat/party-state.yaml",
        b"version: 1\nmembers:\n  hero:\n    name: Synthetic Hero\n    hp: 28\n    max_hp: 28\n    resources:\n      hit-dice: {current: 5, max: 3, recharge: long}\n      second-flask: {current: 1, max: 2, recharge: short}\n",
    );
    let binding = fixture.derive_binding(&[]);
    let done = fixture.submit(&binding);
    assert!(done.status.success(), "{}", stdout(&done) + &stderr(&done));
    let party: serde_norway::Value = serde_norway::from_str(
        &fs::read_to_string(fixture.save.join("combat/party-state.yaml")).unwrap(),
    )
    .unwrap();
    let hero = &party["members"]["hero"];
    // The old truncation path would have set max 4 and clamped current to 4;
    // the reviewed write keeps both live values and reports the conflict.
    assert_eq!(hero["resources"]["hit-dice"]["max"].as_i64(), Some(3));
    assert_eq!(hero["resources"]["hit-dice"]["current"].as_i64(), Some(5));
    assert_eq!(hero["resources"]["second-flask"]["max"].as_i64(), Some(2));
    // The reliable updates still apply.
    assert_eq!(hero["max_hp"].as_i64(), Some(36), "{}", show(hero));
    assert_eq!(hero["hp"].as_i64(), Some(36), "{}", show(hero));
    let out = stdout(&done);
    assert!(out.contains("超过审阅后 max 4"), "{out}");
    assert!(out.contains("队伍状态人工项"), "{out}");
}

/// AC-3 (round 3): the candidate accepts the party-state version rules the
/// live party loader enforces. A schema-11 save whose party state is a valid
/// v2 with long-casting receipts submits once through the real CLI, keeps
/// the receipts, and writes nothing on a repeated submit; an unknown version
/// or an inconsistent receipt combination refuses without writing.
#[cfg(target_os = "linux")]
#[test]
fn a_valid_v2_party_state_with_casting_receipts_can_be_submitted() {
    let _serial = serial();
    let fixture = Fixture::new("party-v2");
    if !fixture.try_migrate_to_schema_11() || !admitted_ext4(&fixture) {
        return;
    }
    encounter_state(
        &fixture,
        "fight.state.json",
        json!({
            "schema_version": 5,
            "party_state": fixture.save.join("combat/party-state.yaml"),
            "registration": registration(
                "abababababababababababababababab",
                Some("closed"),
            ),
        }),
    );
    write(
        &fixture.save,
        "combat/party-state.yaml",
        b"version: 2\nmembers:\n  hero:\n    name: Synthetic Hero\n    hp: 28\n    max_hp: 28\n    resources:\n      hit-dice: {current: 1, max: 3, recharge: long}\n      second-flask: {current: 1, max: 2, recharge: short}\ncompleted_casts: [cast-hero-bless-1]\n",
    );
    let binding = fixture.derive_binding(&[]);
    let done = fixture.submit(&binding);
    assert!(done.status.success(), "{}", stdout(&done) + &stderr(&done));
    let text = fs::read_to_string(fixture.save.join("combat/party-state.yaml")).unwrap();
    let party: serde_norway::Value = serde_norway::from_str(&text).unwrap();
    assert_eq!(party["version"].as_i64(), Some(2), "{text}");
    let receipts: Vec<String> = party["completed_casts"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(receipts, vec!["cast-hero-bless-1".to_owned()], "{text}");
    let hero = &party["members"]["hero"];
    assert_eq!(hero["max_hp"].as_i64(), Some(36), "{text}");
    assert_eq!(hero["hp"].as_i64(), Some(36), "{text}");
    assert_eq!(hero["resources"]["hit-dice"]["max"].as_i64(), Some(4));
    assert_eq!(hero["resources"]["hit-dice"]["current"].as_i64(), Some(1));
    // Repeated submit writes nothing.
    let after = fixture.snapshot_tree();
    let repeat = fixture.submit(&binding);
    assert!(!repeat.status.success(), "{}", stdout(&repeat));
    assert_eq!(fixture.snapshot_tree(), after, "repeat must not write");

    // Unknown version refuses without writing.
    let fixture = Fixture::new("party-v3");
    if !fixture.try_migrate_to_schema_11() || !admitted_ext4(&fixture) {
        return;
    }
    write(
        &fixture.save,
        "combat/party-state.yaml",
        b"version: 3\nmembers:\n  hero:\n    name: Synthetic Hero\n    hp: 28\n    max_hp: 28\ncompleted_casts: [cast-hero-bless-1]\n",
    );
    let binding = fixture.derive_binding(&[]);
    let before = fixture.snapshot_tree();
    let refused = fixture.submit(&binding);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    assert_eq!(fixture.snapshot_tree(), before);

    // Inconsistent receipt combination (v2 with no receipts) refuses too.
    let fixture = Fixture::new("party-v2-bad");
    if !fixture.try_migrate_to_schema_11() || !admitted_ext4(&fixture) {
        return;
    }
    write(
        &fixture.save,
        "combat/party-state.yaml",
        b"version: 2\nmembers:\n  hero:\n    name: Synthetic Hero\n    hp: 28\n    max_hp: 28\ncompleted_casts: []\n",
    );
    let binding = fixture.derive_binding(&[]);
    let before = fixture.snapshot_tree();
    let refused = fixture.submit(&binding);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    assert_eq!(fixture.snapshot_tree(), before);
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

    let recover = fixture.command(&[
        "advancement",
        "recover",
        "--choice",
        "rollback",
        "--confirm",
    ]);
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
    let recover = fixture.command(&[
        "advancement",
        "recover",
        "--choice",
        "rollback",
        "--confirm",
    ]);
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

/// The digest is only issued for a submittable save, and an unchanged
/// submittable save binds to the same digest. On an unadmitted
/// environment the migration never happens; the chain stays readable but
/// must not hand out a digest that would look submittable.
#[test]
fn the_read_only_chain_reports_a_stable_binding_digest() {
    let _serial = serial();
    let fixture = Fixture::new("digest");
    let migrated = fixture.try_migrate_to_schema_11();
    let first = fixture.derive_report();
    if !migrated {
        assert_eq!(
            first["submission_binding"], "unavailable_in_read_only_preview",
            "{}",
            first
        );
        let reason = first["submission_binding_reason"].as_str().unwrap();
        assert!(
            reason.contains("准入")
                || reason.contains("身份")
                || reason.contains("锁文件")
                || reason.contains("状态文件"),
            "{reason}"
        );
        return;
    }
    let first_binding = first["submission_binding"].as_str().unwrap();
    assert!(first_binding.starts_with("sha256:"), "{first_binding}");
    assert!(first["submission_binding_reason"].is_null(), "{}", first);
    let second = fixture.derive_binding(&[]);
    assert_eq!(
        first_binding, second,
        "an unchanged save binds to the same digest"
    );
}

/// Owner decision A (round 5): only the complete read-only chain may open
/// the save's existing lock and state, and it does so read-only — while
/// another holder owns the SAVE lock the full derive still finishes, issues
/// the digest and writes nothing. A non-locking observation is never a
/// commit authorization.
#[cfg(target_os = "linux")]
#[test]
fn full_derive_reads_the_protocol_without_taking_the_save_lock() {
    let _serial = serial();
    let fixture = Fixture::new("derive-observation");
    if !fixture.try_migrate_to_schema_11() || !admitted_ext4(&fixture) {
        return;
    }
    let before = fixture.snapshot_tree();
    let held = adv::open(&fixture.root, &fixture.save, &adv::OpenOptions::new())
        .expect("hold the fixture advancement lock");
    let report = fixture.derive_report();
    let binding = report["submission_binding"].as_str().unwrap();
    assert!(binding.starts_with("sha256:"), "{report}");
    assert_eq!(
        fixture.snapshot_tree(),
        before,
        "the full derive must not write"
    );
    drop(held);
    assert_eq!(fixture.snapshot_tree(), before);
}

/// Owner decision A: the normal preview and the selection-only run stay on
/// the original contract and never read the protocol control files — the
/// same command produces byte-identical output whether the files are valid
/// or corrupted, and writes nothing. The complete derive, by contrast,
/// observes the protocol and refuses the digest when it is unreadable.
#[cfg(target_os = "linux")]
#[test]
fn normal_preview_and_selection_do_not_read_the_protocol_files() {
    let _serial = serial();
    let fixture = Fixture::new("preview-observation");
    if !fixture.try_migrate_to_schema_11() || !admitted_ext4(&fixture) {
        return;
    }
    let normal = |fixture: &Fixture| {
        fixture.command(&[
            "advancement",
            "identity-preview",
            "--level-up",
            "hero",
            "--json",
        ])
    };
    let selecting = |fixture: &Fixture| {
        fixture.command(&[
            "advancement",
            "identity-preview",
            "--level-up",
            "hero",
            "--json",
            "--select-opportunity",
            ASI_2014,
            "--select-abilities",
            "str+2",
        ])
    };
    let baseline_normal = normal(&fixture);
    let baseline_select = selecting(&fixture);
    assert!(
        baseline_normal.status.success(),
        "{}{}",
        String::from_utf8_lossy(&baseline_normal.stdout),
        String::from_utf8_lossy(&baseline_normal.stderr)
    );
    assert!(baseline_select.status.success());

    let lock_path = adv::lock_path(&fixture.save);
    let state_path = adv::state_path(&fixture.save);
    let lock_bytes = fs::read(&lock_path).unwrap();
    let state_bytes = fs::read(&state_path).unwrap();
    fs::write(&lock_path, b"not a protocol lock").unwrap();
    fs::write(&state_path, b"not a protocol state").unwrap();
    let before = fixture.snapshot_tree();
    let after_normal = normal(&fixture);
    let after_select = selecting(&fixture);
    assert!(after_normal.status.success());
    assert!(after_select.status.success());
    assert_eq!(
        after_normal.stdout, baseline_normal.stdout,
        "the normal preview must not depend on the protocol files"
    );
    assert_eq!(
        after_select.stdout, baseline_select.stdout,
        "the selection-only run must not depend on the protocol files"
    );
    assert_eq!(fixture.snapshot_tree(), before, "neither path may write");

    // The complete derive is the one entry that observes the protocol.
    let report = fixture.derive_report();
    assert_eq!(
        report["submission_binding"], "unavailable_in_read_only_preview",
        "{report}"
    );
    assert_eq!(fixture.snapshot_tree(), before);
    fs::write(&lock_path, &lock_bytes).unwrap();
    fs::write(&state_path, &state_bytes).unwrap();
}

/// AC-1 (round 2): digest issuance and the submit entry share the same
/// read-only preconditions. On one admitted, schema-11, identity-matched
/// save: the intact protocol issues a digest; a missing lock file, a
/// missing state file and an unreadable state each keep the readable
/// preview with a specific reason and no digest, write nothing, and the
/// real submit refuses on the same save.
#[cfg(target_os = "linux")]
#[test]
fn digest_issuance_requires_the_protocol_preconditions() {
    let _serial = serial();
    let fixture = Fixture::new("issuance");
    if !fixture.try_migrate_to_schema_11() || !admitted_ext4(&fixture) {
        return;
    }
    let lock_path = adv::lock_path(&fixture.save);
    let state_path = adv::state_path(&fixture.save);
    let lock_bytes = fs::read(&lock_path).unwrap();
    let state_bytes = fs::read(&state_path).unwrap();

    // Positive control: the intact protocol issues a digest.
    let report = fixture.derive_report();
    let binding = report["submission_binding"].as_str().unwrap();
    assert!(binding.starts_with("sha256:"), "{report}");
    assert!(report["submission_binding_reason"].is_null(), "{report}");

    // Missing state: same contract with its own reason.
    fs::remove_file(&state_path).unwrap();
    let before = fixture.snapshot_tree();
    let report = fixture.derive_report();
    assert_eq!(
        report["submission_binding"], "unavailable_in_read_only_preview",
        "{report}"
    );
    let reason = report["submission_binding_reason"].as_str().unwrap();
    assert!(reason.contains("状态文件"), "{reason}");
    assert_eq!(fixture.snapshot_tree(), before);
    let refused = fixture.submit(binding);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    assert_eq!(fixture.snapshot_tree(), before);
    fs::write(&state_path, &state_bytes).unwrap();

    // Unreadable protocol state: readable preview, reason, no digest, zero
    // writes, and the submit refuses before any target moves.
    fs::write(&state_path, b"not a state record").unwrap();
    let before = fixture.snapshot_tree();
    let report = fixture.derive_report();
    assert_eq!(
        report["submission_binding"], "unavailable_in_read_only_preview",
        "{report}"
    );
    let reason = report["submission_binding_reason"].as_str().unwrap();
    assert!(reason.contains("不可辨明"), "{reason}");
    assert_eq!(fixture.snapshot_tree(), before);
    let refused = fixture.submit(binding);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    assert_eq!(fixture.snapshot_tree(), before);
    fs::write(&state_path, &state_bytes).unwrap();

    // Checksum mismatch: the state stays legal JSON, but its body no longer
    // matches the checksum the lock crate verifies before any commit.
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
    value["revision"] = json!(value["revision"].as_u64().unwrap() + 1);
    fs::write(&state_path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    let before = fixture.snapshot_tree();
    let report = fixture.derive_report();
    assert_eq!(
        report["submission_binding"], "unavailable_in_read_only_preview",
        "{report}"
    );
    let reason = report["submission_binding_reason"].as_str().unwrap();
    assert!(
        reason.contains("checksum") || reason.contains("摘要不符"),
        "{reason}"
    );
    assert_eq!(fixture.snapshot_tree(), before, "derive must not write");
    let refused = fixture.submit(binding);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    assert_eq!(fixture.snapshot_tree(), before);
    fs::write(&state_path, &state_bytes).unwrap();

    // Lock header invalid: the lock file exists but carries no header.
    fs::write(&lock_path, b"").unwrap();
    let before = fixture.snapshot_tree();
    let report = fixture.derive_report();
    assert_eq!(
        report["submission_binding"], "unavailable_in_read_only_preview",
        "{report}"
    );
    let reason = report["submission_binding_reason"].as_str().unwrap();
    assert!(reason.contains("header"), "{reason}");
    assert_eq!(fixture.snapshot_tree(), before, "derive must not write");
    let refused = fixture.submit(binding);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    assert_eq!(fixture.snapshot_tree(), before);
    fs::write(&lock_path, &lock_bytes).unwrap();

    // The writable-state semantics the D admit enforces, crafted with
    // valid checksums via the lock crate's own reseal.
    let rewrite_state = |mutate: &dyn Fn(&mut adv::StateRecord)| {
        let mut record: adv::StateRecord =
            serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
        mutate(&mut record);
        adv::reseal(&mut record).unwrap();
        fs::write(&state_path, serde_json::to_vec_pretty(&record).unwrap()).unwrap();
    };
    rewrite_state(&|record: &mut adv::StateRecord| {
        record.state = adv::State::Complete;
        record.stage = adv::Stage::Done;
        record.published = vec![adv::Published {
            path: "samples/probe.txt".into(),
            before: "a".into(),
            after: "b".into(),
            done: true,
        }];
        record.pending.clear();
    });
    let report = fixture.derive_report();
    assert!(
        report["submission_binding"]
            .as_str()
            .unwrap()
            .starts_with("sha256:"),
        "a completed operation with nothing left may issue: {report}"
    );
    rewrite_state(&|record: &mut adv::StateRecord| {
        record.pending = vec![adv::Pending {
            path: "samples/probe.txt".into(),
            before: "a".into(),
            after: "b".into(),
        }];
    });
    let report = fixture.derive_report();
    assert_eq!(
        report["submission_binding"], "unavailable_in_read_only_preview",
        "{report}"
    );
    let reason = report["submission_binding_reason"].as_str().unwrap();
    assert!(
        reason.contains("不可写") && reason.contains("complete"),
        "{reason}"
    );
    rewrite_state(&|record: &mut adv::StateRecord| {
        record.state = adv::State::Failed;
        record.stage = adv::Stage::StoppedBeforeWrite;
        record.published.clear();
        record.pending.clear();
    });
    let report = fixture.derive_report();
    assert!(
        report["submission_binding"]
            .as_str()
            .unwrap()
            .starts_with("sha256:"),
        "a clean pre-write stop may issue: {report}"
    );
    rewrite_state(&|record: &mut adv::StateRecord| {
        record.published = vec![adv::Published {
            path: "samples/probe.txt".into(),
            before: "a".into(),
            after: "b".into(),
            done: true,
        }];
    });
    let report = fixture.derive_report();
    assert_eq!(
        report["submission_binding"], "unavailable_in_read_only_preview",
        "{report}"
    );
    let reason = report["submission_binding_reason"].as_str().unwrap();
    assert!(reason.contains("failed"), "{reason}");
    rewrite_state(&|record: &mut adv::StateRecord| {
        record.state = adv::State::Active;
        record.published.clear();
        record.pending.clear();
    });
    let report = fixture.derive_report();
    let reason = report["submission_binding_reason"].as_str().unwrap();
    assert!(
        reason.contains("不可写") && reason.contains("active"),
        "{reason}"
    );
    rewrite_state(&|record: &mut adv::StateRecord| {
        record.state = adv::State::InDoubt;
    });
    let report = fixture.derive_report();
    let reason = report["submission_binding_reason"].as_str().unwrap();
    assert!(
        reason.contains("不可写") && reason.contains("in_doubt"),
        "{reason}"
    );
    fs::write(&state_path, &state_bytes).unwrap();

    // The protocol record names a different save path: the authoritative
    // save-path rule refuses before any digest, and the commit refuses too.
    rewrite_state(&|record: &mut adv::StateRecord| {
        record.save_path = "/srv/elsewhere/Saves/2030-01-02-01".into();
    });
    let before = fixture.snapshot_tree();
    let report = fixture.derive_report();
    assert_eq!(
        report["submission_binding"], "unavailable_in_read_only_preview",
        "{report}"
    );
    let reason = report["submission_binding_reason"].as_str().unwrap();
    assert!(reason.contains("存档路径"), "{reason}");
    assert_eq!(fixture.snapshot_tree(), before, "derive must not write");
    let refused = fixture.submit(binding);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    assert_eq!(fixture.snapshot_tree(), before);
    fs::write(&state_path, &state_bytes).unwrap();

    // Same slot, replaced lock file: identical bytes, different inode. The
    // authoritative lock-identity rule refuses; the readable preview and
    // the whole-tree comparison stay intact. This runs last because the
    // replacement cannot be undone (the inode is new).
    let before = fixture.snapshot_tree();
    let same_bytes = fs::read(&lock_path).unwrap();
    // A same-directory copy created while the original exists gets a
    // different inode (unlink+rewrite can reuse the freed inode), then the
    // rename replaces the directory entry with the copy's inode.
    let replacement = fixture.save.join(".talkdnd.advancement.lock.replaced");
    fs::write(&replacement, &same_bytes).unwrap();
    fs::rename(&replacement, &lock_path).unwrap();
    let report = fixture.derive_report();
    assert_eq!(
        report["submission_binding"], "unavailable_in_read_only_preview",
        "{report}"
    );
    let reason = report["submission_binding_reason"].as_str().unwrap();
    assert!(reason.contains("身分"), "{reason}");
    assert_eq!(fixture.snapshot_tree(), before, "derive must not write");
    let refused = fixture.submit(binding);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    assert_eq!(fixture.snapshot_tree(), before);

    // Missing lock: readable preview, specific reason, no digest, no write,
    // and the real submit refuses on the same save.
    fs::remove_file(&lock_path).unwrap();
    let before = fixture.snapshot_tree();
    let report = fixture.derive_report();
    assert_eq!(report["identity"], "matched", "{report}");
    assert!(report["derived"].is_object(), "{report}");
    assert_eq!(
        report["submission_binding"], "unavailable_in_read_only_preview",
        "{report}"
    );
    let reason = report["submission_binding_reason"].as_str().unwrap();
    assert!(reason.contains("锁文件"), "{reason}");
    assert_eq!(fixture.snapshot_tree(), before, "derive must not write");
    let refused = fixture.submit(binding);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    assert!(
        stderr(&refused).contains("成长协议"),
        "{}",
        stderr(&refused)
    );
    assert_eq!(fixture.snapshot_tree(), before);
    fs::write(&lock_path, &lock_bytes).unwrap();
}

/// Master's round-1 repro: an unmigrated (schema 10) save keeps a fully
/// readable preview and a plain-language reason, but never receives a
/// submission binding digest.
#[test]
fn an_unmigrated_save_previews_readably_without_a_submission_digest() {
    let _serial = serial();
    let fixture = Fixture::new("digest-less");
    fixture.card();
    let output = fixture.derive_raw();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_ne!(report["identity"], "matched", "{}", report);
    assert_eq!(
        report["submission_binding"], "unavailable_in_read_only_preview",
        "{}",
        report
    );
    let reason = report["submission_binding_reason"].as_str().unwrap();
    assert!(
        reason.contains("身份")
            || reason.contains("准入")
            || reason.contains("锁文件")
            || reason.contains("状态文件"),
        "{reason}"
    );
}
