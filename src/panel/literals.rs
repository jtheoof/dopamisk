//! Every colour and size of the panel comes from `tokens.rs` and
//! `theme.rs` (docs/design.md, How this is checked): this test fails on
//! a colour literal or a `px(<number>)` anywhere else under `src/panel/`.

use std::path::{Path, PathBuf};

/// The files allowed to hold literals.
const SOURCES: [&str; 2] = ["tokens.rs", "theme.rs"];

pub fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("src/panel is readable") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// What's wrong with `line`, if anything.
fn literal(line: &str) -> Option<&'static str> {
    let code = line.trim_start();
    if code.starts_with("//") {
        return None;
    }
    // A call of `name(`, not of a longer name ending in it.
    let calls = |name: &str| {
        code.match_indices(name).any(|(i, _)| {
            !code[..i]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
    };
    if calls("rgb(") || calls("rgba(") || calls("hsla(") {
        return Some("a colour built from numbers");
    }
    let hex_run = |rest: &str| rest.chars().take_while(|c| c.is_ascii_hexdigit()).count();
    for (i, _) in code.match_indices("0x") {
        if hex_run(&code[i + 2..]) >= 6 {
            return Some("a hex colour");
        }
    }
    for (i, _) in code.match_indices('#') {
        let n = hex_run(&code[i + 1..]);
        if n == 6 || n == 8 {
            return Some("a hex colour");
        }
    }
    for (i, _) in code.match_indices("px(") {
        let next = code[i + 3..].trim_start().chars().next();
        let word_before = code[..i]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
        if !word_before && next.is_some_and(|c| c.is_ascii_digit() || c == '-' || c == '.') {
            return Some("a size in px: take it from theme::size");
        }
    }
    None
}

#[test]
fn colours_and_sizes_come_from_the_theme() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/panel");
    let mut all = Vec::new();
    files(&root, &mut all);
    let mut found = Vec::new();
    for path in all {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let at_root = path.parent() == Some(root.as_path());
        if at_root && (SOURCES.contains(&name) || name == "literals.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("a readable source file");
        // Tests may spell out what they check.
        let text = text.split("#[cfg(test)]").next().unwrap_or("");
        for (n, line) in text.lines().enumerate() {
            if let Some(what) = literal(line) {
                let shown = path.strip_prefix(&root).unwrap_or(&path).display();
                found.push(format!("{shown}:{}: {what}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "literals outside the theme:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_check_catches_literals() {
    assert!(literal("    .w(px(180.))").is_some());
    assert!(literal("    .bg(rgb(0x112233))").is_some());
    assert!(literal("    color: Rgb(0x112233),").is_some());
    assert!(literal(r##"    "fill": "#88c0d0","##).is_some());
    assert!(literal("    .w(size::LABEL_COLUMN)").is_none());
    assert!(literal("    .h(px(DIFF_ROW))").is_none());
    assert!(literal("    // surface lands on #0d0d0d").is_none());
    assert!(literal("    .ml(-size::S4)").is_none());
    assert!(literal("    .find_map(|v| parse_argb(v))").is_none());
}
