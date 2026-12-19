//! Plain English, as talked in chat: `assets/eve/words.txt`.

use std::collections::HashSet;
use std::sync::OnceLock;

/// What players say that no dictionary has.
const SLANG: [&str; 4] = ["pls", "lol", "blops", "ansi"];

/// Whether `word` is an English word, or slang, in any case.
pub fn is_word(word: &str) -> bool {
    static WORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    let words = WORDS.get_or_init(|| {
        include_str!("../../assets/eve/words.txt")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .chain(SLANG)
            // The list starts at two letters.
            .chain(["a", "i"])
            .collect()
    });
    words.contains(word.to_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::is_word;

    #[test]
    fn knows_plain_words() {
        for word in ["jumping", "The", "camp", "I", "lol"] {
            assert!(is_word(word), "{word}");
        }
        for word in ["Jita", "Testpilot", "#", "xqz", ""] {
            assert!(!is_word(word), "{word}");
        }
    }
}
