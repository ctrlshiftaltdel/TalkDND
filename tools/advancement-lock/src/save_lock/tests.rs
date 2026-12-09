#[cfg(test)]
mod absolute_spelling_tests {
    use super::super::path::{absolute_head, check_absolute, check_absolute_bytes, AbsoluteSyntax};
    use super::super::ErrorKind;
    #[cfg(windows)]
    use std::path::Component;
    use std::path::{Path, PathBuf};

    fn judge(raw: &str, syntax: AbsoluteSyntax) -> super::super::Result<()> {
        check_absolute_bytes(raw.as_bytes(), "path", &raw, syntax)
    }

    fn assert_accept(raw: &str, syntax: AbsoluteSyntax) {
        let result = judge(raw, syntax);
        assert!(
            result.is_ok(),
            "{raw:?} under {syntax:?} should be accepted: {result:?}"
        );
    }

    fn assert_reject(raw: &str, syntax: AbsoluteSyntax, detail_needle: &str) {
        let err = judge(raw, syntax).expect_err(&format!("{raw:?} should be rejected"));
        assert_eq!(err.kind(), ErrorKind::InvalidRequest, "{raw:?}");
        assert!(
            err.detail().contains(detail_needle),
            "{raw:?}: detail {:?} does not contain {detail_needle:?}",
            err.detail()
        );
    }

    fn assert_head(raw: &str, syntax: AbsoluteSyntax, skipped: &str) {
        let head = absolute_head(raw.as_bytes(), syntax)
            .unwrap_or_else(|| panic!("{raw:?} should have a measurable prefix"));
        assert_eq!(&raw.as_bytes()[..head.len], skipped.as_bytes(), "{raw:?}");
    }

    #[test]
    fn verbatim_disk_prefix_is_not_a_repeated_separator() {
        // The Windows CI failure: canonicalize yields `\\?\C:\...`, and the
        // second backslash of `\\?\` must not be an empty segment.
        let root = r"\\?\C:\Users\runneradmin\AppData\Local\Temp\combat-sim-x";
        let save = r"\\?\C:\Users\runneradmin\AppData\Local\Temp\combat-sim-x\Saves\slot";
        assert_head(root, AbsoluteSyntax::Windows, r"\\?\C:\");
        assert_accept(root, AbsoluteSyntax::Windows);
        assert_accept(save, AbsoluteSyntax::Windows);

        let root_bytes = root.as_bytes();
        let save_bytes = save.as_bytes();
        assert!(save_bytes.starts_with(root_bytes));
        assert_eq!(save_bytes[root_bytes.len()], b'\\');
        assert_eq!(&save_bytes[root_bytes.len() + 1..], br"Saves\slot");
    }

    #[test]
    fn verbatim_disk_still_rejects_a_trailing_or_repeated_separator() {
        let syntax = AbsoluteSyntax::Windows;
        for raw in [
            r"\\?\C:\Users\runneradmin\foo\",
            r"\\?\C:\Users\runneradmin\AppData\Local\Temp\combat-sim-x\Saves\slot\",
            r"\\?\C:\Users\foo\\bar",
            r"\\?\C:\Users\runneradmin\AppData\Local\Temp\combat-sim-x\Saves\\slot",
            r"\\?\C:\\Users",
            r"\\?\C:\",
        ] {
            assert_reject(raw, syntax, "repeated or trailing separator");
        }
        assert_reject(r"\\?\C:\Users\.\foo", syntax, "relative segment");
        assert_reject(r"\\?\C:\Users\..\foo", syntax, "relative segment");
        assert_reject(
            r"\\?\C:\Users\runneradmin\AppData\Local\Temp\combat-sim-x\..\slot",
            syntax,
            "relative segment",
        );
    }

    #[test]
    fn windows_prefixes_skip_the_marker_then_keep_the_tail_strict() {
        let syntax = AbsoluteSyntax::Windows;
        for raw in [
            r"C:\Users\runneradmin\AppData\Local\Temp\combat-sim-x",
            r"c:\Users\runneradmin\foo",
            r"C:/Users/runneradmin/foo",
            r"\\?\c:\Users\runneradmin\foo",
            r"\\server\share\Users\runneradmin",
            r"//server/share/Users/runneradmin",
            r"\\server\share",
            r"\\?\UNC\server\share\Users\runneradmin",
            r"\\?\UNC\server\share",
            r"\\.\device\Users\runneradmin",
            r"\\.\COM1",
            r"\\?\Volume{12345678-1234-1234-1234-123456789abc}\Users\foo",
            r"\\?\foo\bar",
        ] {
            assert_accept(raw, syntax);
        }

        assert_head(r"C:\Users\runneradmin", syntax, r"C:\");
        assert_head(r"C:/Users/runneradmin", syntax, "C:/");
        assert_head(r"\\server\share\foo", syntax, r"\\server\share\");
        assert_head(r"\\server\share", syntax, r"\\server\share");
        assert_head(
            r"\\?\UNC\server\share\foo",
            syntax,
            r"\\?\UNC\server\share\",
        );
        assert_head(r"\\.\device\foo", syntax, r"\\.\device\");
        assert_head(r"\\.\COM1", syntax, r"\\.\COM1");
        assert_head(
            r"\\?\Volume{12345678-1234-1234-1234-123456789abc}\Users\foo",
            syntax,
            r"\\?\Volume{12345678-1234-1234-1234-123456789abc}\",
        );

        for raw in [
            r"C:\foo\",
            r"C:\foo\\bar",
            r"C:/foo/",
            r"C:/foo//bar",
            r"\\server\share\",
            r"\\server\share\foo\",
            r"\\server\share\foo\\bar",
            r"\\?\UNC\server\share\",
            r"\\?\UNC\server\share\foo\",
            r"\\?\UNC\server\share\foo\\bar",
            r"\\.\device\foo\",
            r"\\.\device\foo\\bar",
        ] {
            assert_reject(raw, syntax, "repeated or trailing separator");
        }
        for raw in [
            r"C:\foo\.\bar",
            r"C:\foo\..\bar",
            r"\\server\share\..\foo",
            r"\\?\UNC\server\share\.\foo",
            r"\\.\device\..\foo",
        ] {
            assert_reject(raw, syntax, "relative segment");
        }
        for raw in [
            "",
            r"Users\foo",
            r"C:Users",
            r"\Users\foo",
            r"..\foo",
            ".",
            r"\\server",
            r"\\server\",
        ] {
            assert_reject(raw, syntax, "must be an absolute path");
        }
    }

    #[test]
    fn unix_absolute_bytes_keep_the_existing_rules() {
        let syntax = AbsoluteSyntax::Unix;
        assert_head("/tmp/foo", syntax, "/");
        assert_accept("/tmp/combat-sim-x", syntax);
        assert_accept("/tmp/foo/bar", syntax);
        // A backslash is a name character on Unix, not a second separator.
        assert_accept(r"/tmp/foo\bar", syntax);
        for raw in ["/", "/tmp/foo/", "/tmp//foo", "//tmp"] {
            assert_reject(raw, syntax, "repeated or trailing separator");
        }
        for raw in ["/tmp/./foo", "/tmp/../foo", "/."] {
            assert_reject(raw, syntax, "relative segment");
        }
        for raw in ["", "tmp/foo", r"\\?\C:\Users\foo", r"C:\Users\foo"] {
            assert_reject(raw, syntax, "must be an absolute path");
        }
    }

    #[test]
    fn host_check_absolute_accepts_the_cwd_and_rejects_an_ambiguous_spelling() {
        let cwd = std::env::current_dir().expect("current directory");
        assert!(
            check_absolute(&cwd, "root").is_ok(),
            "cwd {} should be a normalized absolute path",
            cwd.display()
        );

        let trailing = PathBuf::from(format!("{}/", cwd.display()));
        let trailing_err = check_absolute(&trailing, "root").expect_err("trailing separator");
        assert_eq!(trailing_err.kind(), ErrorKind::InvalidRequest);
        assert!(
            trailing_err
                .detail()
                .contains("repeated or trailing separator"),
            "{}",
            trailing_err.detail()
        );

        let parent = cwd.join("..").join("not-a-save");
        let parent_err = check_absolute(&parent, "save_dir").expect_err("parent segment");
        assert_eq!(parent_err.kind(), ErrorKind::InvalidRequest);
        assert!(
            parent_err.detail().contains("relative segment"),
            "{}",
            parent_err.detail()
        );

        let relative = check_absolute(Path::new("relative"), "root").expect_err("relative");
        assert_eq!(relative.kind(), ErrorKind::InvalidRequest);
        assert!(relative.detail().contains("must be an absolute path"));
    }

    /// On Windows the byte parser must agree with `Component::Prefix` plus a
    /// physical `Component::RootDir`. Linux cannot produce those components
    /// for a `\\?\` path, so this oracle runs only there.
    #[cfg(windows)]
    #[test]
    fn windows_head_len_matches_std_components() {
        let samples = [
            r"C:\Users\runneradmin\AppData\Local\Temp\combat-sim-x",
            r"C:\",
            r"\\?\C:\Users\runneradmin\AppData\Local\Temp\combat-sim-x",
            r"\\?\C:\Users\runneradmin\foo\",
            r"\\?\C:\",
            r"\\?\UNC\server\share\Saves\slot",
            r"\\?\UNC\server\share",
            r"\\server\share\Saves\slot",
            r"\\server\share",
            r"\\server\share\",
            r"\\.\device\Saves\slot",
            r"\\.\COM1",
            r"C:relative",
            r"relative\path",
        ];
        for sample in samples {
            let path = Path::new(sample);
            let from_bytes =
                absolute_head(sample.as_bytes(), AbsoluteSyntax::Windows).map(|h| h.len);
            assert_eq!(
                from_bytes,
                component_head_len(path),
                "{sample} bytes {from_bytes:?} vs components"
            );
        }
    }

    #[cfg(windows)]
    fn component_head_len(path: &Path) -> Option<usize> {
        if !path.is_absolute() {
            return None;
        }
        let raw = path.as_os_str().as_encoded_bytes();
        let mut comps = path.components();
        let mut len = 0;
        if let Some(Component::Prefix(prefix)) = comps.next() {
            len += prefix.as_os_str().as_encoded_bytes().len();
        }
        if matches!(comps.next(), Some(Component::RootDir))
            && raw
                .get(len)
                .copied()
                .is_some_and(super::super::path::is_windows_sep)
        {
            len += 1;
        }
        Some(len)
    }
}
