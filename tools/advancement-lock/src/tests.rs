use super::*;

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "advancement-lock-gate-{tag}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn no_control_file_means_no_protocol() {
    let dir = temp("none");
    assert!(!has_protocol(&dir));
    assert!(protocol_files(&dir).is_empty());
    assert!(check_save(Some(&dir), "talkdnd:xp-add").is_ok());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn either_control_file_marks_the_protocol() {
    let dir = temp("either");
    fs::write(lock_path(&dir), b"").unwrap();
    assert!(has_protocol(&dir));
    assert_eq!(protocol_files(&dir), vec![LOCK_FILE]);
    fs::write(state_path(&dir), b"").unwrap();
    assert_eq!(protocol_files(&dir), vec![LOCK_FILE, STATE_FILE]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn zero_byte_and_corrupt_control_files_still_count() {
    let dir = temp("corrupt");
    fs::write(state_path(&dir), b"not a state record").unwrap();
    assert!(has_protocol(&dir));
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_dangling_control_symlink_still_counts() {
    let dir = temp("dangling");
    std::os::unix::fs::symlink(dir.join("missing"), lock_path(&dir)).unwrap();
    assert!(has_protocol(&dir));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_unadopted_writer_is_refused_with_the_shared_message() {
    let dir = temp("refuse");
    fs::write(lock_path(&dir), b"").unwrap();
    let err = check_save(Some(&dir), "talkdnd:checkpoint-text").expect_err("must refuse");
    let text = err.to_string();
    assert!(text.contains("已启用成长协议"), "{text}");
    assert!(text.contains("尚未接入成长协议"), "{text}");
    assert!(text.contains("未写入任何目标文件"), "{text}");
    assert!(text.contains(LOCK_FILE), "{text}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn read_only_control_metadata_and_new_save_are_allowed() {
    let dir = temp("allowed");
    fs::write(state_path(&dir), b"").unwrap();
    for entry in [
        "talkdnd:xp-show",
        "talkdnd:guard",
        "talkdnd:secret-list",
        "talkdnd:new",
        "combat-sim:status",
        "combat-sim:pack-build-dry-run",
    ] {
        assert!(
            check_save(Some(&dir), entry).is_ok(),
            "{entry} must be allowed"
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn enclosing_protocol_dir_walks_up_from_a_state_file() {
    let root = temp("enclosing");
    let save = root.join("Saves/x");
    fs::create_dir_all(save.join("combat")).unwrap();
    fs::write(lock_path(&save), b"").unwrap();
    assert_eq!(
        enclosing_protocol_dir(&save.join("combat/e.state.json")).unwrap(),
        Some(fs::canonicalize(&save).unwrap())
    );
    assert_eq!(enclosing_protocol_dir(&root).unwrap(), None);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn resolve_target_anchors_relative_paths_at_the_working_directory() {
    // `resolve_target` returns the canonical form; compare with the
    // canonical working directory so the test is platform-neutral.
    let cwd = fs::canonicalize(std::env::current_dir().unwrap()).unwrap();
    let resolved = resolve_target(Path::new("relative/child.state.json")).unwrap();
    assert!(resolved.is_absolute());
    assert_eq!(resolved, cwd.join("relative").join("child.state.json"));
}

#[test]
fn resolve_target_resolves_dot_dot_and_symlinks() {
    let root = temp("resolve");
    let real = root.join("real");
    fs::create_dir_all(real.join("combat")).unwrap();
    let nested = real.join("combat/../combat/e.state.json");
    assert_eq!(
        resolve_target(&nested).unwrap(),
        fs::canonicalize(real.join("combat"))
            .unwrap()
            .join("e.state.json")
    );
    #[cfg(unix)]
    {
        let link = root.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(
            resolve_target(&link.join("combat/e.state.json")).unwrap(),
            fs::canonicalize(real.join("combat"))
                .unwrap()
                .join("e.state.json")
        );
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn resolve_target_appends_a_missing_tail_under_the_canonical_ancestor() {
    let root = temp("missing-tail");
    let resolved = resolve_target(&root.join("new/content")).unwrap();
    assert_eq!(
        resolved,
        fs::canonicalize(&root).unwrap().join("new/content")
    );
    fs::remove_dir_all(&root).unwrap();
}

#[cfg(unix)]
#[test]
fn a_final_symlink_inside_a_protected_save_is_refused() {
    // The symlink's directory entry lives in the save, so an atomic rename
    // replaces it even though it points outside.
    let root = temp("final-symlink");
    let save = root.join("Saves/p");
    fs::create_dir_all(save.join("combat")).unwrap();
    fs::write(lock_path(&save), b"").unwrap();
    let outside = root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    let external = outside.join("e.state.json");
    fs::write(&external, b"{}").unwrap();
    let link = save.join("combat/e.state.json");
    std::os::unix::fs::symlink(&external, &link).unwrap();

    let targets = resolve_write_targets(&link).unwrap();
    assert_eq!(
        targets.entry,
        fs::canonicalize(save.join("combat"))
            .unwrap()
            .join("e.state.json")
    );
    assert_eq!(targets.followed, fs::canonicalize(&external).unwrap());
    assert!(check_target(&link, "combat-sim:state-write").is_ok());
    assert!(matches!(
        check_target(&link, "talkdnd:checkpoint-text"),
        Err(GateError::Refused(_))
    ));

    // The reverse: a symlink outside the save that points into it is
    // followed by an append or copy.
    let alias = outside.join("alias-party.yaml");
    std::os::unix::fs::symlink(save.join("combat/party-state.yaml"), &alias).unwrap();
    assert!(check_target(&alias, "combat-sim:party-write").is_ok());
    assert!(matches!(
        check_target(&alias, "talkdnd:checkpoint-text"),
        Err(GateError::Refused(_))
    ));
    fs::remove_dir_all(&root).unwrap();
}

#[cfg(unix)]
#[test]
fn a_multi_hop_dangling_symlink_into_a_protected_save_is_refused() {
    // plain/rolls.log -> outside/link -> protected/new-file (dangling).
    // canonicalize(outside/link) fails with NotFound, so the gate must
    // keep following the chain instead of stopping at the intermediate
    // entry, which lives outside the protected save.
    let root = temp("multi-hop-dangling");
    let save = root.join("Saves/p");
    fs::create_dir_all(save.join("combat")).unwrap();
    fs::write(lock_path(&save), b"").unwrap();
    let landing = save.join("new-file");
    assert!(!landing.exists());
    let outside = root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    let mid = outside.join("link");
    std::os::unix::fs::symlink(&landing, &mid).unwrap();
    let plain = root.join("plain");
    fs::create_dir_all(&plain).unwrap();
    let start = plain.join("rolls.log");
    std::os::unix::fs::symlink(&mid, &start).unwrap();

    let targets = resolve_write_targets(&start).unwrap();
    assert_eq!(
        targets.followed,
        fs::canonicalize(&save).unwrap().join("new-file")
    );
    assert!(matches!(
        check_target(&start, "talkdnd:checkpoint-text"),
        Err(GateError::Refused(_))
    ));
    fs::remove_dir_all(&root).unwrap();
}

#[cfg(unix)]
#[test]
fn a_symlink_loop_fails_closed() {
    let root = temp("symlink-loop");
    let a = root.join("a.link");
    let b = root.join("b.link");
    std::os::unix::fs::symlink(&b, &a).unwrap();
    std::os::unix::fs::symlink(&a, &b).unwrap();
    let err = check_target(&a, "talkdnd:checkpoint-text").expect_err("must fail closed");
    assert!(matches!(err, GateError::Unresolved(_)), "{err}");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_regular_file_outside_the_saves_is_allowed() {
    let root = temp("regular-file");
    let outside = root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    let file = outside.join("party-state.yaml");
    fs::write(&file, b"party: []\n").unwrap();
    let targets = resolve_write_targets(&file).unwrap();
    assert_eq!(targets.entry, targets.followed);
    assert!(check_target(&file, "combat-sim:party-write").is_ok());
    fs::remove_dir_all(&root).unwrap();
}

#[cfg(unix)]
#[test]
fn an_unresolvable_target_fails_closed() {
    // On Unix a `..` after a missing component has no reliable absolute
    // meaning (the kernel cannot resolve it); Windows normalizes it
    // lexically, so the case only exists here.
    let root = temp("unresolvable");
    let target = root.join("missing/../child");
    let err = check_target(&target, "talkdnd:checkpoint-text").expect_err("must fail closed");
    assert!(matches!(err, GateError::Unresolved(_)), "{err}");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_relative_target_inside_a_protected_save_is_refused() {
    // The save is reached through a relative path; the lexical walk alone
    // would only inspect the working directory.
    let root = temp("relative-save");
    let save = root.join("Saves/x");
    fs::create_dir_all(save.join("combat")).unwrap();
    fs::write(state_path(&save), b"").unwrap();
    let previous = std::env::current_dir().unwrap();
    std::env::set_current_dir(&root).unwrap();
    let relative = Path::new("Saves/x/combat/e.state.json");
    assert!(check_target(relative, "combat-sim:state-write").is_ok());
    assert!(matches!(
        check_target(relative, "talkdnd:checkpoint-text"),
        Err(GateError::Refused(_))
    ));
    std::env::set_current_dir(previous).unwrap();
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_external_state_file_whose_party_state_points_into_a_save_is_refused() {
    // The gate is asked about the party-state target read from a state file
    // that lives outside the save.
    let root = temp("party-state");
    let save = root.join("Saves/x");
    fs::create_dir_all(save.join("combat")).unwrap();
    fs::write(lock_path(&save), b"").unwrap();
    let outside = root.join("outside");
    fs::create_dir_all(&outside).unwrap();
    assert!(check_target(&outside.join("party-state.yaml"), "combat-sim:party-write").is_ok());
    assert!(check_target(
        &save.join("combat/party-state.yaml"),
        "combat-sim:party-write"
    )
    .is_ok());
    assert!(matches!(
        check_target(
            &save.join("combat/party-state.yaml"),
            "talkdnd:checkpoint-text"
        ),
        Err(GateError::Refused(_))
    ));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn every_registry_entry_has_a_unique_id_and_known_class() {
    let mut seen = std::collections::BTreeSet::new();
    for w in WRITERS {
        assert!(seen.insert(w.entry), "duplicate entry id {}", w.entry);
        assert!(!w.command.is_empty(), "{} has no command", w.entry);
        assert!(!w.location.is_empty(), "{} has no location", w.entry);
        assert!(!w.targets.is_empty(), "{} has no targets", w.entry);
        assert!(!w.basis.is_empty(), "{} has no basis", w.entry);
        if matches!(w.class, Class::UnadoptedWrite | Class::AdoptedWrite) {
            assert!(!w.argv.is_empty(), "{} is a writer with no probe", w.entry);
        }
        if !w.argv.is_empty() {
            assert!(
                !w.argv.iter().any(|a| a.is_empty()),
                "{} has an empty argument",
                w.entry
            );
        }
    }
}

#[test]
fn both_clis_are_covered() {
    assert!(WRITERS.iter().any(|w| w.cli == Cli::Talkdnd));
    assert!(WRITERS.iter().any(|w| w.cli == Cli::CombatSim));
    assert!(WRITERS
        .iter()
        .any(|w| w.cli == Cli::Talkdnd && w.class == Class::UnadoptedWrite));
    assert!(WRITERS
        .iter()
        .any(|w| w.cli == Cli::Talkdnd && w.class == Class::AdoptedWrite));
    assert!(!WRITERS
        .iter()
        .any(|w| w.cli == Cli::CombatSim && w.class == Class::UnadoptedWrite));
    assert!(WRITERS
        .iter()
        .any(|w| w.cli == Cli::CombatSim && w.class == Class::AdoptedWrite));
}

#[test]
fn adopted_writers_pass_the_transition_gate() {
    let dir = temp("adopted-ok");
    fs::write(lock_path(&dir), b"").unwrap();
    assert!(check_save(Some(&dir), "talkdnd:xp-add").is_ok());
    assert!(check_save(Some(&dir), "talkdnd:start").is_ok());
    assert!(check_save(Some(&dir), "talkdnd:char").is_ok());
    assert!(check_save(Some(&dir), "talkdnd:log").is_ok());
    assert!(check_save(Some(&dir), "talkdnd:check").is_ok());
    assert!(check_save(Some(&dir), "talkdnd:integrity-status").is_ok());
    assert!(check_save(Some(&dir), "talkdnd:integrity-accept").is_ok());
    assert!(check_save(Some(&dir), "talkdnd:log-rolls").is_ok());
    assert!(matches!(
        check_save(Some(&dir), "talkdnd:checkpoint-text"),
        Err(GateError::Refused(_))
    ));
    assert!(check_save(Some(&dir), "combat-sim:state-write").is_ok());
    assert!(check_save(Some(&dir), "combat-sim:roll").is_ok());
    assert!(check_save(Some(&dir), "combat-sim:content-import-srd").is_ok());
    assert!(matches!(
        check_save(Some(&dir), "talkdnd:handout-build"),
        Err(GateError::Refused(_))
    ));
    fs::remove_dir_all(&dir).unwrap();
}
