//! In-process service-layer regression for `talkdnd` (Issue #371, AC-4).
//!
//! Synthetic save only: no player books, real sessions or DM secrets. The tests
//! call `talkdnd::service` directly (no subprocess) and check the typed
//! responses, the visibility boundary and the explicit serialized fields.

use std::fs;
use std::path::PathBuf;

use talkdnd::service::{self, KnowledgeQuery, KnowledgeRequest, KnownRequest, StartRequest};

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
