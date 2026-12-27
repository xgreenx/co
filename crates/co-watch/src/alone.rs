//! Which asks are their reader's alone: those on funds, or on what lies in a place closed to most members.

use co_core::StaffLimits;

/// The words that hold where `limits.toml` lists none.
const WORDS: [&str; 12] = [
    "fund",
    "funds",
    "credential",
    "credentials",
    "password",
    "passwords",
    "passkey",
    "passkeys",
    "secret",
    "secrets",
    "private key",
    "private keys",
];

/// What the words of `limits.toml` say of an ask.
pub trait Alone {
    /// Whether `text` holds one of them, whole, in capitals or small letters.
    fn alone(&self, text: &str) -> bool;
}

impl Alone for StaffLimits {
    fn alone(&self, text: &str) -> bool {
        let spaced = |text: &str| {
            let text = text.to_lowercase();
            let words = text
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty());
            format!(" {} ", words.collect::<Vec<_>>().join(" "))
        };
        let said = spaced(text);
        let holds = |word: &str| said.contains(&spaced(word));
        match &self.alone {
            Some(words) => words.iter().any(|word| holds(word)),
            None => WORDS.into_iter().any(holds),
        }
    }
}
