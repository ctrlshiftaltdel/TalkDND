
use super::discovery::PDF2MD_LOCK;
use super::*;
use std::fs;
use std::path::{Path, PathBuf};

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("talkdnd-library-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn write(p: &Path, s: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, s).unwrap();
}

fn index(d: &Path, stem: &str) {
    write(
        &d.join("manifest.json"),
        &format!("{{\"pdf\": \"{stem}.pdf\"}}"),
    );
    write(
        &d.join(format!("{stem}.pages.md")),
        "# Book\n\n<a id=\"p1\"></a>\n<!-- PDF p.1 -->\n## Heading\n\nText.\n",
    );
    write(
        &d.join(format!("{stem}.md")),
        "# Book\n\n## Heading\n\nText.\n",
    );
    write(
        &d.join("index.json"),
        &format!("{{\"book\": \"{stem}.md\", \"pages\": \"{stem}.pages.md\"}}"),
    );
    write(
        &d.join("index.md"),
        &format!(
            "# Index\n\nRead: [{stem}.md](<{stem}.md>) (no page anchors). \
                 Page lookup: [{stem}.pages.md](<{stem}.pages.md>). PDF: `{stem}.pdf`.\n"
        ),
    );
    write(&d.join("pages/p0001-0001.md"), "x");
}

#[test]
fn book_kind_accepts_ids_and_titles() {
    assert_eq!(book_kind("phb"), Some("phb"));
    assert_eq!(book_kind("Player's Handbook"), Some("phb"));
    assert_eq!(book_kind("Dungeon Master's Guide"), Some("dmg"));
    assert_eq!(book_kind("Monster Manual"), Some("mm"));
    assert_eq!(book_kind("campaign guide"), None);
}

#[test]
fn slug_rule() {
    assert_eq!(slug("Storm King's Thunder"), "storm-kings-thunder");
    assert_eq!(
        slug("Keys from the Golden Vault"),
        "keys-from-the-golden-vault"
    );
    assert_eq!(slug("2024 Players Handbook v2"), "2024-players-handbook-v2");
    assert_eq!(slug("SRD_CC_v5.2.1"), "srd-cc-v5-2-1");
    assert_eq!(slug("  Café — Book!  "), "caf-book");
    assert!(slug("龙与地下城").starts_with("book-"));
    assert_ne!(slug("龙与地下城"), slug("冒险"));
}

#[test]
fn key_rank_parts_and_article() {
    assert_eq!(key_rank("curse-of-strahd", "curse-of-strahd"), Some(0));
    assert_eq!(
        key_rank(
            "the-wild-beyond-the-witchlight",
            "wild-beyond-the-witchlight"
        ),
        Some(1)
    );
    assert_eq!(
        key_rank(
            "journeys-through-the-radiant-citadel-a",
            "journeys-through-the-radiant-citadel"
        ),
        Some(2)
    );
    assert_eq!(key_rank("foo-part-2", "foo"), Some(2));
    assert_eq!(key_rank("foo-bar", "foo"), None);
}

#[test]
fn page_markers() {
    assert!(is_page_marker("<a id=\"p12\"></a>"));
    assert!(is_page_marker("<!-- PDF p.3 -->\n"));
    assert!(!is_page_marker("<a id=\"x\"></a>"));
    let s = strip_page_markers("A\n\n<a id=\"p1\"></a>\n<!-- PDF p.1 -->\n\nB\n");
    assert_eq!(s, "A\n\nB\n");
}

#[test]
fn tidy_moves_loose_books_and_indexes() {
    let r = tmp("tidy");
    let adv = r.join("Adventures");
    write(&adv.join("README.md"), "readme");
    write(&adv.join("Storm King's Thunder.pdf"), "pdf1");
    index(
        &adv.join(".md/Storm King's Thunder"),
        "Storm King's Thunder",
    );
    write(
        &adv.join("keys-from-the-golden-vault/Keys from the Golden Vault.pdf"),
        "pdf2",
    );
    index(
        &adv.join("keys-from-the-golden-vault/.md/Keys from the Golden Vault"),
        "Keys from the Golden Vault",
    );
    write(
        &adv.join("keys-from-the-golden-vault/combat/creatures.yaml"),
        "c: 1\n",
    );
    write(&adv.join("deep/nested/Other Book.pdf"), "pdf3");
    write(&adv.join("Hand-Made.md"), "manual");
    write(&r.join("Rules/2024/2024 Players Handbook v2.pdf"), "pdf4");
    index(
        &r.join("Rules/2024/.md/2024 Players Handbook v2"),
        "2024 Players Handbook v2",
    );
    write(&r.join("Rules/Mystery.pdf"), "pdf5");
    write(&r.join("Rules/rulings.md"), "rulings");

    let dry = tidy(&r, true).unwrap();
    assert!(dry.moves.len() >= 6, "{:?}", dry.moves);
    assert!(
        adv.join("Storm King's Thunder.pdf").is_file(),
        "dry-run moved a file"
    );

    let rep = tidy(&r, false).unwrap();
    assert_eq!(
        dry.moves, rep.moves,
        "dry-run and real run must plan the same moves"
    );
    let skt = adv.join("storm-kings-thunder");
    assert!(skt.join("Storm King's Thunder.pdf").is_file());
    assert!(skt.join("index/Storm King's Thunder.pages.md").is_file());
    assert!(
        !skt.join("index/Storm King's Thunder.md").exists(),
        "reader removed"
    );
    assert!(!adv.join(".md").exists());
    let idx_md = fs::read_to_string(skt.join("index/index.md")).unwrap();
    assert!(
        idx_md.contains("Read: [Storm King's Thunder.pages.md]") && idx_md.contains("PDF: `"),
        "{idx_md}"
    );
    let idx_json = fs::read_to_string(skt.join("index/index.json")).unwrap();
    assert!(
        idx_json.contains("\"book\": \"Storm King's Thunder.pages.md\""),
        "{idx_json}"
    );
    let kgv = adv.join("keys-from-the-golden-vault");
    assert!(kgv.join("index/manifest.json").is_file());
    assert!(kgv.join("combat/creatures.yaml").is_file());
    assert!(adv.join("other-book/Other Book.pdf").is_file());
    let phb = r.join("Rules/2024/2024-players-handbook-v2");
    assert!(phb.join("2024 Players Handbook v2.pdf").is_file());
    assert!(phb
        .join("index/2024 Players Handbook v2.pages.md")
        .is_file());
    assert!(
        r.join("Rules/Mystery.pdf").is_file(),
        "unknown edition stays"
    );
    assert!(rep.warnings.iter().any(|w| w.contains("Mystery.pdf")));
    assert!(rep.warnings.iter().any(|w| w.contains("Hand-Made.md")));
    assert!(adv.join("Hand-Made.md").is_file(), "never deleted");
    assert_eq!(rep.readers.len(), 3);
    assert!(load_moves(&r).len() >= 6);

    // Lookups use the new layout.
    let idx = adventure_indexes(&r, "storm-kings-thunder");
    assert_eq!(idx, vec![skt.join("index")]);
    assert_eq!(
        paged_markdown(&idx[0]).unwrap(),
        skt.join("index/Storm King's Thunder.pages.md")
    );
    assert_eq!(rule_books(&r, "2024").len(), 1);

    // Idempotent.
    let again = tidy(&r, false).unwrap();
    assert!(
        again.moves.is_empty() && again.readers.is_empty(),
        "{:?}",
        again.lines()
    );
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn merge_archives_parts_and_keeps_combat() {
    let r = tmp("merge");
    let adv = r.join("Adventures");
    write(&adv.join("foo/Foo.pdf"), "pdf");
    write(&adv.join("foo/index/manifest.json"), "{}");
    write(&adv.join("foo-a/Foo A.pdf"), "pdf");
    write(&adv.join("foo-a/combat/a.yaml"), "a: 1\n");
    write(&adv.join("foo-b/Foo B.pdf"), "pdf");

    let rep = merge_parts(&r, "foo", false).unwrap();
    assert!(
        rep.lines().iter().any(|l| l.contains("已归档")),
        "{:?}",
        rep.lines()
    );
    assert!(!adv.join("foo-a").exists());
    assert!(!adv.join("foo-b").exists());
    let backup = r.join(".talkdnd/book-backups/merge-foo");
    assert!(backup.join("foo-a/Foo A.pdf").is_file());
    assert!(backup.join("foo-b/Foo B.pdf").is_file());
    assert!(adv.join("foo/combat/a.yaml").is_file());
    assert!(!backup.join("foo-a/combat").exists());
    let moves = load_moves(&r);
    assert!(moves
        .iter()
        .any(|m| m.from == "Adventures/foo-a/" && m.to == "Adventures/foo/"));
    assert!(moves
        .iter()
        .any(|m| m.from == "Adventures/foo-b/" && m.to == "Adventures/foo/"));

    let again = merge_parts(&r, "foo", false).unwrap();
    assert!(again.lines().iter().any(|l| l.contains("无需合并")));
}

#[test]
fn merge_dry_run_changes_nothing() {
    let r = tmp("merge-dry");
    let adv = r.join("Adventures");
    write(&adv.join("foo/Foo.pdf"), "pdf");
    write(&adv.join("foo-a/Foo A.pdf"), "pdf");

    let rep = merge_parts(&r, "foo", true).unwrap();
    assert_eq!(rep.archived.len(), 1);
    assert!(adv.join("foo-a/Foo A.pdf").is_file());
    assert!(!r.join(".talkdnd/book-backups").exists());
    assert!(load_moves(&r).is_empty());
}

#[test]
fn merge_refuses_without_a_full_book() {
    let r = tmp("merge-refuse");
    let adv = r.join("Adventures");
    write(&adv.join("foo-a/Foo A.pdf"), "pdf");
    write(&adv.join("foo-b/Foo B.pdf"), "pdf");
    assert!(merge_parts(&r, "foo", false).is_err());
    assert!(adv.join("foo-a/Foo A.pdf").is_file());
}

#[test]
fn merge_keeps_a_parts_combat_when_both_sides_have_one() {
    let r = tmp("merge-collide");
    let adv = r.join("Adventures");
    write(&adv.join("foo/Foo.pdf"), "pdf");
    write(&adv.join("foo/combat/keep.yaml"), "keep: 1\n");
    write(&adv.join("foo-a/Foo A.pdf"), "pdf");
    write(&adv.join("foo-a/combat/a.yaml"), "a: 1\n");

    let rep = merge_parts(&r, "foo", false).unwrap();
    assert!(
        rep.warnings.iter().any(|w| w.contains("未合并战斗数据")),
        "{:?}",
        rep.warnings
    );
    assert!(!adv.join("foo/combat/a.yaml").exists());
    assert!(r
        .join(".talkdnd/book-backups/merge-foo/foo-a/combat/a.yaml")
        .is_file());
}

#[test]
fn tidy_warns_about_a_full_book_with_parts() {
    let r = tmp("merge-warn");
    let adv = r.join("Adventures");
    write(&adv.join("foo/Foo.pdf"), "pdf");
    write(&adv.join("foo-a/Foo A.pdf"), "pdf");
    let rep = tidy(&r, true).unwrap();
    assert!(
        rep.warnings.iter().any(|w| w.contains("library merge foo")),
        "{:?}",
        rep.warnings
    );

    let r2 = tmp("merge-parts-only");
    write(&r2.join("Adventures/foo-a/Foo A.pdf"), "pdf");
    write(&r2.join("Adventures/foo-b/Foo B.pdf"), "pdf");
    let rep2 = tidy(&r2, true).unwrap();
    assert!(
        !rep2
            .warnings
            .iter()
            .any(|w| w.contains("同一本书既有整本也有分卷")),
        "{:?}",
        rep2.warnings
    );
}

#[test]
fn tidy_keeps_both_on_collision() {
    let r = tmp("collide");
    let adv = r.join("Adventures");
    write(&adv.join("Curse of Strahd.pdf"), "loose copy");
    write(
        &adv.join("curse-of-strahd/Curse of Strahd.pdf"),
        "folder copy",
    );
    let rep = tidy(&r, false).unwrap();
    assert!(rep.moves.is_empty());
    assert!(rep.warnings.iter().any(|w| w.contains("两份都保留")));
    assert_eq!(
        fs::read_to_string(adv.join("Curse of Strahd.pdf")).unwrap(),
        "loose copy"
    );
    assert_eq!(
        fs::read_to_string(adv.join("curse-of-strahd/Curse of Strahd.pdf")).unwrap(),
        "folder copy"
    );
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn tidy_renames_misnamed_book_folder_with_combat() {
    let r = tmp("rename");
    let adv = r.join("Adventures");
    write(&adv.join("Strahd Stuff/Curse of Strahd.pdf"), "pdf");
    write(&adv.join("Strahd Stuff/combat/scenes/a.yaml"), "x: 1\n");
    index(
        &adv.join("Strahd Stuff/.md/Curse of Strahd"),
        "Curse of Strahd",
    );
    let rep = tidy(&r, false).unwrap();
    let cos = adv.join("curse-of-strahd");
    assert!(
        cos.join("Curse of Strahd.pdf").is_file(),
        "{:?}",
        rep.lines()
    );
    assert!(cos.join("combat/scenes/a.yaml").is_file());
    assert!(cos.join("index/manifest.json").is_file());
    let moves = load_moves(&r);
    let t = repoint_text(
        "adventures: [../../../Adventures/Strahd Stuff/combat]\n",
        &moves,
    );
    assert_eq!(
        t,
        "adventures: [../../../Adventures/curse-of-strahd/combat]\n"
    );
    let _ = fs::remove_dir_all(&r);
}

#[test]
fn repoint_legacy_index_paths() {
    let t = repoint_text(
            "img: Adventures/keys-from-the-golden-vault/.md/Keys from the Golden Vault/img/p0001.webp\nother: notes/.md/x/y\n",
            &[],
        );
    assert_eq!(
        t,
        "img: Adventures/keys-from-the-golden-vault/index/img/p0001.webp\nother: notes/.md/x/y\n"
    );
    let m = vec![Move {
        from: "Adventures/Foo.pdf".into(),
        to: "Adventures/foo/Foo.pdf".into(),
    }];
    assert_eq!(
        repoint_text("pdf: Adventures/Foo.pdf\nx: Adventures/Foo.pdfx\n", &m),
        "pdf: Adventures/foo/Foo.pdf\nx: Adventures/Foo.pdfx\n"
    );
}

#[test]
fn busy_lock_skips_tidy() {
    let r = tmp("busy");
    write(&r.join("Adventures/Loose.pdf"), "pdf");
    write(
        &r.join(PDF2MD_LOCK),
        &format!(
            "{{\"pid\": {}, \"started\": 0, \"updated\": 0}}",
            std::process::id()
        ),
    );
    let rep = tidy(&r, false).unwrap();
    assert!(rep.skipped.is_some());
    assert!(r.join("Adventures/Loose.pdf").is_file());
    write(&r.join(PDF2MD_LOCK), "{\"pid\": 1, \"released\": true}");
    let rep = tidy(&r, false).unwrap();
    assert!(rep.skipped.is_none());
    assert!(r.join("Adventures/loose/Loose.pdf").is_file());
    let _ = fs::remove_dir_all(&r);
}
