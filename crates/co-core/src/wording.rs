//! Words of another program by which code goes, where that program has no code or typed field for what they say.

/// Words that a text is searched for.
#[derive(Clone, Copy, Debug)]
pub struct Wording(&'static str);

impl Wording {
    /// `words`, with `why` nothing better tells what they say; without a reason it does not compile as a constant.
    pub const fn new(words: &'static str, why: &str) -> Wording {
        assert!(!why.is_empty(), "say why only its words tell it");
        Wording(words)
    }

    /// Whether they stand in `text`.
    pub fn is_in(&self, text: &str) -> bool {
        text.contains(self.0)
    }
}
