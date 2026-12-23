//! In-process service-layer regression for `talkdnd` (Issue #371, AC-4).
//!
//! Synthetic save only: no player books, real sessions or DM secrets. The tests
//! call `talkdnd::service` directly (no subprocess) and check the typed
//! responses, the visibility boundary and the explicit serialized fields.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use talkdnd::service::{self, KnowledgeQuery, KnowledgeRequest, KnownRequest, StartRequest};
use talkdnd::start;

struct Scratch {
    root: PathBuf,
    save: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "talkdnd-service-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&root);
        let save = root.join("Saves/2031-02-03-01");
        fs::create_dir_all(save.join("Sessions")).unwrap();
        fs::create_dir_all(save.join("combat")).unwrap();
        fs::create_dir_all(save.join("Characters")).unwrap();
        fs::write(root.join("AGENTS.md"), "synthetic play root\n").unwrap();
        fs::write(
            save.join("combat/campaign.yaml"),
            "name: Synthetic\nruleset: \"2024\"\nparty: [hero]\n",
        )
        .unwrap();
        fs::write(save.join("Sessions/2031-02-03-session-01.md"), "# log\n").unwrap();
        fs::write(
            save.join("progress.yaml"),
            "version: 1\nxp: {hero: 0}\npurses: {hero: {cp: 0}}\nscene: 大厅\n",
        )
        .unwrap();
        fs::write(
            save.join("Characters/Hero.md"),
            "# Hero\n\n```combat yaml\nid: hero\nname: Hero\nkind: pc\nlevel: 1\nhp: 10\nac: 16\n```\n",
        )
        .unwrap();
        fs::write(
            save.join("entities.yaml"),
            concat!(
                "version: 1\nentities:\n",
                "  - {id: E-001, type: npc, name: \"Synthetic Mira\", aliases: [Mira], first_seen: 2031-02-03-session-01.md, status: active}\n",
                "  - {id: E-002, type: npc, name: \"Synthetic Hidden\", aliases: [], first_seen: 2031-02-03-session-01.md, status: active, dm_only: true}\n",
            ),
        )
        .unwrap();
        fs::write(
            save.join("memory.yaml"),
            "version: 1\nentries:\n  - {id: M-001, text: \"Synthetic memory about Mira\", source: player-confirmed, added_at: \"2031-02-03 10:00\", tags: [\"npc:E-001\"]}\n",
        )
        .unwrap();
        Self { root, save }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn search(scratch: &Scratch, query: &str) -> service::KnowledgeResponse {
    service::knowledge(
        &scratch.root,
        &scratch.save,
        KnowledgeRequest {
            query: KnowledgeQuery::Search {
                query: query.to_string(),
                scope: service::KnowledgeScope::All,
                limit: 20,
                include_hidden: false,
            },
        },
    )
    .expect("knowledge search")
}

#[test]
fn known_and_knowledge_run_in_process() {
    let scratch = Scratch::new("known");

    let known = service::known(&scratch.save, KnownRequest { compact: false });
    assert!(!known.lines.is_empty());
    assert!(known.lines[0].contains("当前章节"), "{:?}", known.lines);
    assert!(known.lines.iter().any(|line| line == "队伍："));

    let found = search(&scratch, "Synthetic");
    assert!(!found.entries.is_empty(), "{:?}", found.lines);
    assert!(found
        .entries
        .iter()
        .any(|entry| entry.title.contains("Synthetic Mira")));
    assert!(
        !found
            .entries
            .iter()
            .any(|entry| entry.title.contains("Synthetic Hidden")),
        "DM-only entries stay out of the default search"
    );
    assert!(found
        .entries
        .iter()
        .all(|entry| entry.visibility == "player"));

    // The serialized entry lists exactly the documented fields.
    let value = serde_json::to_value(&found.entries[0]).expect("serialize entry");
    let keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    for key in &keys {
        assert!(
            matches!(
                *key,
                "id" | "authority"
                    | "title"
                    | "citation"
                    | "excerpt"
                    | "known"
                    | "visibility"
                    | "via"
            ),
            "unexpected entry field {key}"
        );
    }
    for required in [
        "id",
        "authority",
        "title",
        "citation",
        "excerpt",
        "known",
        "visibility",
    ] {
        assert!(keys.contains(&required), "missing entry field {required}");
    }
}

#[test]
fn hidden_entries_are_a_structured_visibility_boundary() {
    let scratch = Scratch::new("hidden");

    let hidden = service::knowledge(
        &scratch.root,
        &scratch.save,
        KnowledgeRequest {
            query: KnowledgeQuery::Get {
                id: "save:entity:E-002".to_string(),
                include_hidden: false,
            },
        },
    )
    .expect_err("DM-only entry needs a decision");
    assert_eq!(hidden.kind(), "hidden", "{hidden:?}");
    assert!(hidden.message().contains("DM 内容"), "{hidden}");

    let allowed = service::knowledge(
        &scratch.root,
        &scratch.save,
        KnowledgeRequest {
            query: KnowledgeQuery::Get {
                id: "save:entity:E-002".to_string(),
                include_hidden: true,
            },
        },
    )
    .expect("include-hidden returns the entry");
    assert_eq!(allowed.entries[0].visibility, "dm");

    let missing = service::knowledge(
        &scratch.root,
        &scratch.save,
        KnowledgeRequest {
            query: KnowledgeQuery::Get {
                id: "save:entity:E-999".to_string(),
                include_hidden: true,
            },
        },
    )
    .expect_err("unknown id");
    assert_eq!(missing.kind(), "not_found", "{missing:?}");

    let empty = service::knowledge(
        &scratch.root,
        &scratch.save,
        KnowledgeRequest {
            query: KnowledgeQuery::Cite { id: String::new() },
        },
    )
    .expect_err("empty id");
    assert_eq!(empty.kind(), "invalid_request", "{empty:?}");
}

#[test]
fn start_returns_the_digest_without_printing() {
    let scratch = Scratch::new("start");
    let response = service::start(&scratch.root, &scratch.save, StartRequest { pdf2md: false })
        .expect("start digest");
    assert!(!response.digest.is_empty());
    assert!(response.digest.contains("## "), "{}", response.digest);
    // The digest is persisted next to the save, as the CLI always did.
    let digest = fs::read_to_string(scratch.save.join("digest.md")).expect("digest.md");
    assert_eq!(digest, response.digest);
    let value = serde_json::to_value(&response).expect("serialize start response");
    assert_eq!(
        value.as_object().unwrap().keys().collect::<Vec<_>>(),
        vec!["digest"]
    );
}

#[test]
fn unavailable_save_is_structured() {
    let scratch = Scratch::new("missing");
    let missing = scratch.root.join("Saves/does-not-exist");
    let known = service::known(&missing, KnownRequest { compact: false });
    // `known` is read-only and degrades to empty-ish lines rather than failing;
    // the write path is the one that must fail closed.
    let start = service::start(&scratch.root, &missing, StartRequest { pdf2md: false });
    match start {
        Ok(response) => assert!(!response.digest.is_empty()),
        Err(error) => assert!(
            matches!(error.kind(), "unavailable" | "refused"),
            "{error:?}"
        ),
    }
    assert!(!known.lines.is_empty());
}

/// Plant the files that would trigger the old subprocess paths: a
/// `bin/combat-sim` the content check would execute, a pdf2md project, and a
/// pending self-imported PDF awaiting conversion.
fn plant_external_tools(root: &Path) {
    fs::create_dir_all(root.join("bin")).unwrap();
    let bin = root.join("bin").join(if cfg!(windows) {
        "combat-sim.exe"
    } else {
        "combat-sim"
    });
    fs::write(bin, "fake combat-sim\n").unwrap();
    fs::create_dir_all(root.join("tools/pdf2md")).unwrap();
    fs::write(root.join("tools/pdf2md/pyproject.toml"), "synthetic\n").unwrap();
    fs::create_dir_all(root.join("Adventures/synthetic-book")).unwrap();
    fs::write(
        root.join("Adventures/synthetic-book/synthetic.pdf"),
        "%PDF-1.4\n",
    )
    .unwrap();
}

/// `service::start` must stay quiet: no timing on stderr, no content-check
/// cache write and no pdf2md spawn, even with `TALKDND_TIMING=1` and the
/// external tools present. The child process re-enters this test so the
/// library call's streams can be captured.
#[test]
fn library_start_is_quiet_with_timing_and_external_tools() {
    if std::env::var("TALKDND_LIBRARY_START_CHILD").is_ok() {
        let root = PathBuf::from(std::env::var("TALKDND_TEST_ROOT").expect("child root"));
        let save = PathBuf::from(std::env::var("TALKDND_TEST_SAVE").expect("child save"));
        let response = service::start(&root, &save, StartRequest { pdf2md: true })
            .expect("library start succeeds");
        assert!(
            response.digest.contains("skipped (library call)"),
            "{}",
            response.digest
        );
        return;
    }

    let scratch = Scratch::new("quiet-start");
    plant_external_tools(&scratch.root);
    let output = Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "library_start_is_quiet_with_timing_and_external_tools",
            "--nocapture",
        ])
        .env("TALKDND_LIBRARY_START_CHILD", "1")
        .env("TALKDND_TIMING", "1")
        .env("TALKDND_TEST_ROOT", &scratch.root)
        .env("TALKDND_TEST_SAVE", &scratch.save)
        .output()
        .expect("run child library call");
    assert!(output.status.success(), "{output:?}");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!text.contains("timing:"), "library printed timing: {text}");
    assert!(
        !text.contains("接档摘要"),
        "library printed the digest: {text}"
    );
    assert!(
        !scratch.save.join(".cache/content-check.json").exists(),
        "library start ran the content check"
    );
    assert!(
        !scratch.root.join("tools/pdf2md/.run.log").exists(),
        "library start kicked pdf2md"
    );
    assert!(
        scratch.save.join("digest.md").is_file(),
        "digest not written"
    );
}

/// The CLI keeps the original diagnostics: `TALKDND_TIMING=1` still prints
/// timing lines to stderr and the digest still reports the content check.
#[test]
fn cli_start_keeps_its_timing_diagnostics() {
    let scratch = Scratch::new("cli-timing");
    let output = Command::new(env!("CARGO_BIN_EXE_talkdnd"))
        .arg("--root")
        .arg(&scratch.root)
        .args(["start", "--no-pdf2md"])
        .env("TALKDND_TIMING", "1")
        .output()
        .expect("run talkdnd start");
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stdout.contains("接档摘要"), "{stdout}");
    assert!(stdout.contains("content check："), "{stdout}");
    assert!(
        !stdout.contains("timing:"),
        "timing belongs on stderr: {stdout}"
    );
    assert!(stderr.contains("timing: total"), "{stderr}");
}

// ---------------------------------------------------------------------------
// SAVE protection for the public start entry (round 3)
// ---------------------------------------------------------------------------

fn init_protocol(root: &Path, save: &Path) {
    match advancement_lock::save_lock::init(
        root,
        save,
        &advancement_lock::save_lock::InitOptions::new(),
    ) {
        Ok(_) => {}
        Err(error)
            if error.kind() == advancement_lock::save_lock::ErrorKind::StatePublishedNotDurable => {
        }
        Err(error) => panic!("init protocol: {error}"),
    }
    assert!(
        save.join(advancement_lock::save_lock::LOCK_FILE).is_file()
            && save.join(advancement_lock::save_lock::STATE_FILE).is_file(),
        "init must create both protocol files"
    );
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
            .map(|entry| entry.unwrap())
            .collect();
        entries.sort_by_key(|entry| entry.path());
        for entry in entries {
            let path = entry.path();
            let rel = path.strip_prefix(base).unwrap().to_path_buf();
            if entry.file_type().unwrap().is_dir() {
                out.insert(rel, None);
                walk(base, &path, out);
            } else {
                out.insert(rel, Some(fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn cli_start(root: &Path, no_pdf2md: bool) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_talkdnd"));
    command.arg("--root").arg(root).arg("start");
    if no_pdf2md {
        command.arg("--no-pdf2md");
    }
    command.output().expect("run talkdnd start")
}

/// A protocol-enabled save with a missing SAVE state must refuse the public
/// service start before writing, byte-identically to the CLI.
#[test]
fn public_service_start_refuses_protected_save_without_save_state() {
    let scratch = Scratch::new("protected-start");
    init_protocol(&scratch.root, &scratch.save);
    fs::remove_file(advancement_lock::save_lock::state_path(&scratch.save))
        .expect("remove SAVE state");
    let before = snapshot(&scratch.save);

    let error = service::start(&scratch.root, &scratch.save, StartRequest { pdf2md: false })
        .expect_err("missing SAVE state must refuse the public start");
    assert_eq!(error.kind(), "save_lock_unavailable", "{error:?}");
    assert!(error.message().contains("已启用成长协议"), "{error}");
    assert!(error.message().contains("未写入任何目标文件"), "{error}");
    assert_eq!(
        snapshot(&scratch.save),
        before,
        "library start wrote after a refusal"
    );
    assert!(!scratch.save.join("digest.md").exists());
    assert!(!scratch.save.join(".cache").exists());

    let output = cli_start(&scratch.root, true);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("已启用成长协议"), "{stderr}");
    assert!(stderr.contains("未写入任何目标文件"), "{stderr}");
    assert_eq!(
        snapshot(&scratch.save),
        before,
        "CLI start wrote after a refusal"
    );
}

/// With the protocol intact the public start acquires the SAVE lock itself, and
/// the CLI (routed through the same entry) still prints the digest.
#[test]
fn public_service_start_acquires_the_lock_and_cli_still_matches() {
    let scratch = Scratch::new("protected-start-ok");
    init_protocol(&scratch.root, &scratch.save);

    let response = service::start(&scratch.root, &scratch.save, StartRequest { pdf2md: false })
        .expect("library start acquires the SAVE lock");
    assert!(response.digest.contains("接档摘要"), "{}", response.digest);
    assert_eq!(
        fs::read_to_string(scratch.save.join("digest.md")).expect("digest.md"),
        response.digest
    );

    let output = cli_start(&scratch.root, true);
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("接档摘要"), "{stdout}");
}

/// The historical public `start::digest` keeps its process effects: timing on
/// stderr, the cached content check and the pdf2md kick. `service::start`
/// stays quiet (covered above).
#[test]
fn public_digest_restores_content_check_pdf_and_timing() {
    if std::env::var("TALKDND_PUBLIC_DIGEST_CHILD").is_ok() {
        let root = PathBuf::from(std::env::var("TALKDND_TEST_ROOT").expect("child root"));
        let save = PathBuf::from(std::env::var("TALKDND_TEST_SAVE").expect("child save"));
        let digest = start::digest(&root, &save, &start::Options { pdf2md: true })
            .expect("public digest succeeds");
        assert!(digest.contains("content check："), "{digest}");
        return;
    }

    let scratch = Scratch::new("public-digest");
    plant_external_tools(&scratch.root);
    let output = Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "public_digest_restores_content_check_pdf_and_timing",
            "--nocapture",
        ])
        .env("TALKDND_PUBLIC_DIGEST_CHILD", "1")
        .env("TALKDND_TIMING", "1")
        .env("TALKDND_TEST_ROOT", &scratch.root)
        .env("TALKDND_TEST_SAVE", &scratch.save)
        .output()
        .expect("run child public digest");
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("timing:"),
        "public digest lost its timing output: {stderr}"
    );
    assert!(
        scratch.save.join(".cache/content-check.json").exists(),
        "public digest skipped the content check"
    );
    assert!(
        scratch.root.join("tools/pdf2md/.run.log").exists(),
        "public digest skipped the pdf2md kick"
    );
}
