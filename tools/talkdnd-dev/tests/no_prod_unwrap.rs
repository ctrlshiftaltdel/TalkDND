//! Workspace-wide regression guard: production Rust code under `tools/*/src/`
//! must not contain `.unwrap()` calls (Phase J1.3).

use std::fs;
use std::path::{Path, PathBuf};

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // Skip dedicated test directories under src/ if any.
            if path.file_name().and_then(|n| n.to_str()) == Some("tests") {
                continue;
            }
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name == "tests.rs" || name.ends_with("_tests.rs") {
                continue;
            }
            out.push(path);
        }
    }
}

/// Returns line numbers (1-indexed) of `.unwrap()` calls in production code,
/// skipping `#[cfg(test)]` blocks/modules and `//` comments.
fn prod_unwrap_lines(source: &str) -> Vec<(usize, String)> {
    let mut hits = Vec::new();
    let mut in_cfg_test = false;
    let mut cfg_test_brace_depth: i32 = 0;
    let mut pending_cfg_test_block = false;

    for (idx, raw_line) in source.lines().enumerate() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        if trimmed.starts_with("#[cfg(test)]") {
            pending_cfg_test_block = true;
            continue;
        }
        if pending_cfg_test_block {
            if trimmed.contains('{') {
                in_cfg_test = true;
                pending_cfg_test_block = false;
                cfg_test_brace_depth = count_braces(trimmed);
                if cfg_test_brace_depth <= 0 {
                    in_cfg_test = false;
                }
                continue;
            } else if trimmed.ends_with(';') {
                // e.g. `#[cfg(test)] mod tests;`
                pending_cfg_test_block = false;
                continue;
            }
        }
        if in_cfg_test {
            cfg_test_brace_depth += count_braces(trimmed);
            if cfg_test_brace_depth <= 0 {
                in_cfg_test = false;
            }
            continue;
        }

        // Strip trailing line comments.
        let code = match raw_line.find("//") {
            Some(pos) => &raw_line[..pos],
            None => raw_line,
        };
        if code.contains(".unwrap()") {
            hits.push((idx + 1, raw_line.trim().to_string()));
        }
    }
    hits
}

fn count_braces(line: &str) -> i32 {
    let code = match line.find("//") {
        Some(pos) => &line[..pos],
        None => line,
    };
    let mut delta = 0i32;
    for ch in code.chars() {
        match ch {
            '{' => delta += 1,
            '}' => delta -= 1,
            _ => {}
        }
    }
    delta
}

#[test]
fn workspace_production_code_has_zero_unwrap_calls() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tools_dir = repo_root.join("tools");
    let mut files = Vec::new();
    for entry in fs::read_dir(&tools_dir).expect("read tools/").flatten() {
        let src = entry.path().join("src");
        if src.is_dir() {
            collect_rs_files(&src, &mut files);
        }
    }
    files.sort();
    assert!(
        !files.is_empty(),
        "expected Rust source files under tools/*/src"
    );

    let mut violations = Vec::new();
    for path in files {
        let text = fs::read_to_string(&path).expect("read rs file");
        for (line_no, line) in prod_unwrap_lines(&text) {
            let rel = path.strip_prefix(&repo_root).unwrap_or(&path);
            violations.push(format!("{}:{}: {}", rel.display(), line_no, line));
        }
    }
    assert!(
        violations.is_empty(),
        "production .unwrap() calls found:\n{}",
        violations.join("\n")
    );
}
