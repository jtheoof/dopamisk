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
    if label.split_whitespace().any(|word| word == "Your") {
        return Some("what the player picks says My".into());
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

#[test]
fn the_check_catches_names() {
    let code = r#"
        Button::new(("a", 1), "Delete It").tip("no label");
        Button::icon_only(id(x), icons::EDIT, format!("Edit {name}"));
        Link::to("b", "Show on the map", |cx| go("elsewhere", cx));
        Checkbox::new("own").label("Leave Out Your Own Characters");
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
        "Leave Out Your Own Characters",
        "Retry",
        "Show on the map",
        "{gone} (not there)",
    ];
    assert_eq!(labels, want);
    let wrong: Vec<bool> = labels.iter().map(|l| wrong(l).is_some()).collect();
    assert_eq!(wrong, [true, true, false, true, true, true, false]);
    assert!(super::wording::wrong("Add").is_some());
    assert!(super::wording::wrong("Add Channel").is_none());
    assert!(super::wording::wrong("Any of Your Characters").is_some());
    assert!(super::wording::wrong("Log In on Characters").is_none());
}
