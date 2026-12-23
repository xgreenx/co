//! Text someone else wrote, as a message quotes it: its first lines, cut short, each
//! marked `> `, so nothing in it reads
//! as the message's own words.

use std::fmt;

use co_core::{PyLines, PythonText};

/// How many lines of the text a quote keeps.
const LINES: usize = 3;
/// How many characters of those lines a quote keeps, the cut marked with `…`.
const CHARS: usize = 300;

/// A quote of a text: each line marked `> `; nothing for a text that is only whitespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote(String);

impl Quote {
    /// The quote of `text`: its first [`LINES`] lines, cut at [`CHARS`] characters. A line ends at every boundary
    /// [`PyLines`] knows, so a carriage return or a Unicode line separator in the text starts a quoted line of its own,
    /// never a line of the message.
    pub fn of(text: &str) -> Quote {
        let mut quoted = text
            .trim_python()
            .py_lines()
            .into_iter()
            .take(LINES)
            .collect::<Vec<_>>()
            .join("\n");
        if quoted.chars().count() > CHARS {
            quoted = quoted.chars().take(CHARS - 1).chain(['…']).collect();
        }
        let marked: Vec<String> = quoted.py_lines().into_iter().map(|line| format!("> {line}")).collect();
        Quote(marked.join("\n"))
    }

    /// Whether the quote holds no line.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Display for Quote {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}
