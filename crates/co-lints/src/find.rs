//! What a check finds.

/// One place that a check asks about.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Find {
    /// The file, after the change.
    pub path: String,
    /// The line, counted from one.
    pub line: usize,
    /// What stands there, in a few words.
    pub says: String,
}

impl Find {
    /// How many characters of the code a find repeats.
    const SHOWN: usize = 60;

    /// The first characters of `code`, on one line.
    pub(crate) fn short(code: &str) -> String {
        let line: Vec<&str> = code.split_whitespace().collect();
        let line = line.join(" ");
        match line.char_indices().nth(Find::SHOWN) {
            Some((end, _)) => format!("{}…", &line[..end]),
            None => line,
        }
    }
}
