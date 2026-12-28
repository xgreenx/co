//! Source files that a program made.

/// What a comment near the top of one says, in small letters.
const MARKS: [&str; 4] = [
    "@generated",
    "do not edit",
    "code generated",
    "auto-generated",
];
/// How many lines from its top that stands in.
const TOP: usize = 10;
/// How a line of a comment begins.
const COMMENT: [&str; 3] = ["//", "/*", "*"];
/// The longest source file in bytes that a person writes; a longer one is a program's.
pub const LONGEST_SOURCE: usize = 1024 * 1024;

/// The text of a source file.
pub trait Made {
    /// Whether a program made it, by what it says of itself or by its length.
    fn is_made(&self) -> bool;
}

impl Made for str {
    fn is_made(&self) -> bool {
        let comments = self
            .lines()
            .take(TOP)
            .map(str::trim_start)
            .filter(|line| COMMENT.iter().any(|sign| line.starts_with(sign)));
        let mut said = comments.map(str::to_lowercase);
        self.len() > LONGEST_SOURCE
            || said.any(|line| MARKS.iter().any(|mark| line.contains(mark)))
    }
}
