//! What must not be seen.

use serde::Deserialize;

/// A token, or anything else that lets whoever has it act as a character.
/// It shows nothing of itself when it's printed, and can't be written to a
/// file by accident.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct Token(String);

impl Token {
    pub fn new(token: String) -> Self {
        Token(token)
    }

    /// Itself, to be sent to EVE or kept in the keyring: nowhere else.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_nothing() {
        let token = Some(Token::new("made-up".into()));
        assert_eq!(format!("{token:?}"), "Some(Token)");
    }
}
