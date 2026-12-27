//! Whether a line settles something.

use co_core::{
    Refusal,
    company::OWNER,
};

/// The words a question starts with.
const ASKING: [&str; 30] = [
    "who", "whom", "whose", "what", "when", "where", "which", "why", "how", "whether",
    "should", "shall", "can", "could", "does", "do", "did", "is", "are", "was", "were",
    "may", "might", "will", "would", "must", "has", "have", "had", "am",
];

/// A line that settles something.
pub trait Settles {
    /// Refused when the line only asks: it ends in a question mark, or opens with a question's word and neither closes
    /// with a full stop nor gives its answer after a colon. `When …, …` states a condition.
    fn decided(self) -> Result<(), Refusal>;
}

impl Settles for &str {
    fn decided(self) -> Result<(), Refusal> {
        let line = self.trim();
        let first = line
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_lowercase();
        let opens = ASKING.contains(&first.as_str());
        let answers = line.ends_with('.')
            || line.contains(": ")
            || first == "when" && line.contains(", ");
        match line.ends_with('?') || opens && !answers {
            true => Err(Refusal::new(format!(
                "this line only asks: write what {OWNER} decided, as a sentence with its full stop"
            ))),
            false => Ok(()),
        }
    }
}
