//! One action, one name (docs/design.md): this test reads the labels of the
//! panel's buttons, links, checkboxes, choices and menu items, and of the
//! tray's menu, and fails on another word for an action that has a name,
//! and on one that isn't in Title Case. Only labels written where the
//! control is made are seen.

use std::path::Path;

use super::literals::files;

/// What makes a control, and which argument is its label.
const MAKERS: [(&str, usize); 16] = [
    ("Button::new(", 1),
    ("Choice::new(", 1),
    ("Button::icon_only(", 2),
    (".label(", 0),
    ("self.apply_row(", 2),
    ("self.button(", 1),
    ("self.checkbox(", 1),
    ("self.flag(", 0),
    ("self.option(", 1),
    ("Link::to(", 1),
    ("MenuItem::new(", 0),
    ("MenuItem::submenu(", 0),
    ("MenuItem::submenu_of(", 0),
    ("MenuItem::check(", 0),
    ("MenuItem::radio(", 1),
    (" item(", 0),
];

/// How a label doesn't begin, and the name that the action has.
const TAKEN: [(&str, &str); 12] = [
    ("Close Intel List", "Hide Intel List"),
    ("Configure", "Edit"),
    ("Create", "New … or Add …"),
    ("Delete", "Remove"),
    ("Modify", "Edit"),
    ("Notify Me", "New Alert"),
    ("Refresh", "Reload"),
    ("Rescan", "Reload"),
    ("Retry", "Reload"),
    ("Revert", "Undo"),
    ("Show One", "Try It"),
    ("Test", "Try It"),
];

/// Not in capitals, unless first.
const SMALL: [&str; 16] = [
    "a", "an", "and", "as", "at", "by", "for", "from", "if", "in", "of", "on", "or", "the", "to",
    "with",
];

/// The arguments of a call, from after its parenthesis on.
fn arguments(code: &str) -> Vec<&str> {
    let (mut all, mut from, mut depth) = (Vec::new(), 0, 0);
    let (mut quoted, mut escaped) = (false, false);
    for (i, c) in code.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' | '[' | '{' => depth += 1,
            ',' if depth == 0 => {
                all.push(code[from..i].trim());
                from = i + 1;
            }
            ')' | ']' | '}' if depth == 0 => {
                all.push(code[from..i].trim());
                return all;
            }
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    all
}

/// What's written in `"…"` or `format!("…")`.
fn written(argument: &str) -> Option<&str> {
    let argument = argument.strip_prefix("format!(").unwrap_or(argument);
    argument.strip_prefix('"')?.split('"').next()
}

/// The labels in `code`.
fn labels(code: &str) -> Vec<&str> {
    let calls = MAKERS.iter().flat_map(|&(maker, label)| {
        let calls = code.match_indices(maker);
        calls.map(move |(at, _)| (&code[at + maker.len()..], label))
    });
    calls
        .filter_map(|(call, label)| written(arguments(call).get(label)?))
        .collect()
}

/// What's wrong with `label`, if anything.
fn wrong(label: &str) -> Option<String> {
    if let Some((_, name)) = TAKEN.iter().find(|(word, _)| label.starts_with(word)) {
        return Some(format!("that's called {name}"));
    }
    if ["Add", "Apply", "New"].contains(&label) {
        return Some("it doesn't say what".into());
    }
    let small = |(i, word): (usize, &str)| {
        // One with a capital further on is a name: zKillboard.
        !word.contains(char::is_uppercase)
            && word.starts_with(char::is_lowercase)
            && (i == 0 || !SMALL.contains(&word))
    };
    // A note in brackets is a sentence: "{gone} (not there)".
    let words = label.split('(').next().unwrap_or(label);
    let small = words.split_whitespace().enumerate().any(small);
    small.then(|| "it isn't in Title Case".into())
}

#[test]
fn an_action_has_one_name() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut all = vec![root.join("tray/sni.rs")];
    files(&root.join("panel"), &mut all);
    let (mut seen, mut found) = (0, Vec::new());
    for path in all {
        if path.ends_with("panel/wording.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("a readable source file");
        let code = text.split("#[cfg(test)]").next().unwrap_or("");
        for label in labels(code) {
            seen += 1;
            if let Some(why) = wrong(label) {
                let shown = path.strip_prefix(&root).unwrap_or(&path).display();
                found.push(format!("{shown}: “{label}”: {why}"));
            }
        }
    }
    assert!(seen > 60, "only {seen} labels found: is the check blind?");
    assert!(
        found.is_empty(),
        "names for design.md's table (One action, one name):\n{}",
        found.join("\n")
    );
}

/// The texts in `code`, and the line each begins on.
fn texts(code: &str) -> Vec<(usize, String)> {
    let mut all = Vec::new();
    let (mut rest, mut line) = (code, 1);
    // From `rest`'s start to `to`.
    while !rest.is_empty() {
        let end = |of: Option<usize>| of.unwrap_or(rest.len());
        let raw = rest.strip_prefix('r').map(|r| r.trim_start_matches('#'));
        let raw = raw.filter(|r| r.starts_with('"'));
        let to = if rest.starts_with("//") {
            end(rest.find('\n'))
        } else if let Some(inside) = raw {
            // Pictures and data.
            let fence = &rest[1..rest.len() - inside.len()];
            let close = format!("\"{fence}");
            let from = rest.len() - inside.len() + 1;
            end(rest[from..].find(&close).map(|i| from + i + close.len()))
        } else if rest.starts_with("'\"'") || rest.starts_with("'\\\"'") {
            end(rest[2..].find('\'').map(|i| i + 3))
        } else if let Some(after) = rest.strip_prefix('"') {
            let mut escaped = false;
            let is_end = |c: char| {
                let end = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                end
            };
            let close = after.find(is_end).unwrap_or(after.len());
            all.push((line, after[..close].replace("\\\n", "")));
            end(Some(close + 2))
        } else {
            // A name that ends in r isn't the start of a raw text.
            let word = rest.find(|c: char| !c.is_alphanumeric() && c != '_');
            match word {
                Some(0) => rest.chars().next().map_or(1, char::len_utf8),
                _ if raw.is_some() => 1,
                word => end(word),
            }
        };
        let to = to.min(rest.len());
        line += rest[..to].matches('\n').count();
        rest = &rest[to..];
    }
    all
}

/// Whether `text` speaks as the player.
fn is_first_person(text: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || matches!(c, '\'' | '_' | '{');
    let mut words = text.split(|c: char| !is_part(c));
    // "I" alone is a sign for italics, and "mine" is what miners do.
    text != "I"
        && words.any(|word| {
            let word = word.to_lowercase();
            ["i", "my", "me", "myself"].contains(&word.as_str()) || word.starts_with("i'")
        })
}

/// Neither Dopamisk's words nor the player's choices are in the first person
/// (docs/design.md, No "I").
#[test]
fn nobody_is_i() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let elsewhere = ["tray/sni.rs", "intel/range.rs", "mining/rows.rs"];
    let mut all: Vec<_> = elsewhere.iter().map(|file| root.join(file)).collect();
    files(&root.join("panel"), &mut all);
    let (mut seen, mut found) = (0, Vec::new());
    for path in all {
        if path.ends_with("panel/wording.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("a readable source file");
        let code = text.split("#[cfg(test)]").next().unwrap_or("");
        for (line, text) in texts(code) {
            seen += 1;
            if is_first_person(&text) {
                let shown = path.strip_prefix(&root).unwrap_or(&path).display();
                found.push(format!("{shown}:{line}: “{text}”"));
            }
        }
    }
    assert!(seen > 2000, "only {seen} texts found: is the check blind?");
    assert!(
        found.is_empty(),
        "in the first person:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_check_catches_i() {
    let code = r##"let a = "Only My Alerts"; // "my own"
        let quote = '"'; let b = for_r("what \"I\" fly");
        let c = r#"<path d="M1 i"/>"#; let d = "in two \
            lines, for me";"##;
    let all = texts(code);
    let lines: Vec<usize> = all.iter().map(|(line, _)| *line).collect();
    assert_eq!(lines, [1, 2, 3]);
    assert!(all.iter().all(|(_, text)| is_first_person(text)));
    for text in [
        "I",
        "{mine} here",
        "In Your Assets",
        "Nobody Is Mining",
        "it's a mimic",
    ] {
        assert!(!is_first_person(text), "{text}");
    }
}

#[test]
fn the_check_catches_names() {
    let code = r#"
        Button::new(("a", 1), "Delete It").tip("no label");
        Button::icon_only(id(x), icons::EDIT, format!("Edit {name}"));
        Link::to("b", "Show on the map", |cx| go("elsewhere", cx));
        Checkbox::new("own").label("Leave Out own Characters");
        self.apply_row(s, "apply", "Apply", ready, msg);
        Button::new("retry", "Retry");
        Choice::new(Some(gone), format!("{gone} (not there)"));
        MenuItem::new(label, act)"#;
    let mut labels = labels(code);
    labels.sort();
    let want = [
        "Apply",
        "Delete It",
        "Edit {name}",
        "Leave Out own Characters",
        "Retry",
        "Show on the map",
        "{gone} (not there)",
    ];
    assert_eq!(labels, want);
    let wrong: Vec<bool> = labels.iter().map(|l| wrong(l).is_some()).collect();
    assert_eq!(wrong, [true, true, false, true, true, true, false]);
    assert!(super::wording::wrong("Add").is_some());
    assert!(super::wording::wrong("Add Channel").is_none());
    assert!(super::wording::wrong("Log In on Characters").is_none());
}
