//! What a person pasted into a message, as Claude Code marks it.

use std::{
    ops::Range,
    sync::LazyLock,
};

use regex::{
    Captures,
    Regex,
};

use crate::pattern;

/// A block that the app marks as pasted, to its end mark or the text's end.
static PASTED: LazyLock<Regex> =
    pattern!(r"(?s)<pasted_content\b[^>]*>(?:(.*?)</pasted_content>|(.*))");

/// `text` without its pasted blocks.
pub fn without(text: &str) -> String {
    PASTED.replace_all(text, " ").trim().to_owned()
}

/// `text` with blanks in the place of each pasted block, so that all else stands where it stood.
pub fn blanked(text: &str) -> String {
    PASTED
        .replace_all(text, |block: &Captures<'_>| " ".repeat(block[0].len()))
        .into_owned()
}

/// Where the pasted blocks stand in `text`.
pub fn blocks(text: &str) -> impl Iterator<Item = Range<usize>> {
    PASTED.find_iter(text).map(|block| block.range())
}

/// `text` with each pasted block by its first line alone, and how many blocks are longer than that.
pub fn by_first_lines(text: &str) -> (String, usize) {
    let mut longer = 0;
    let first = PASTED.replace_all(text, |block: &Captures<'_>| {
        let pasted = block.get(1).or_else(|| block.get(2));
        let pasted = pasted.map_or("", |pasted| pasted.as_str()).trim();
        let first = pasted.lines().next().unwrap_or_default();
        match first.len() < pasted.len() {
            true => {
                longer += 1;
                format!("[pasted: {first} …]")
            }
            false => format!("[pasted: {first}]"),
        }
    });
    (first.into_owned(), longer)
}
