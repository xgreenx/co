//! What a person pasted into a message, as Claude Code marks it.

use std::{
    iter,
    ops::Range,
    sync::LazyLock,
};

use regex::Regex;

use crate::pattern;

/// The mark that opens a pasted block, with the block's id as it is written there.
static OPENS: LazyLock<Regex> =
    pattern!(r#"<pasted_content\b(?:[^>]*?\sid=("[^"]*"|[^\s>]*))?[^>]*>"#);

/// A block that the app marks as pasted. Its end mark carries the id of the mark that opens it, and the last such mark
/// counts: what was pasted may hold any mark, and the app's own comes after it. Claude Code gives all blocks of a message
/// one id, so they are one block here, with what stands between them. A block whose end mark is missing runs to the text's
/// end.
struct Block<'a> {
    /// Where it stands, its marks included.
    at: Range<usize>,
    /// What stands between its marks.
    pasted: &'a str,
}

impl<'a> Block<'a> {
    /// The first one of `text` that opens at `from` or later.
    fn next(text: &'a str, from: usize) -> Option<Self> {
        let opens = OPENS.captures_at(text, from)?;
        let mark = opens.get(0)?;
        let ends = match opens.get(1) {
            Some(id) => format!("</pasted_content id={}>", id.as_str()),
            None => "</pasted_content>".to_owned(),
        };
        let rest = &text[mark.end()..];
        let (pasted, end) = match rest.rfind(&ends) {
            Some(at) => (&rest[..at], mark.end() + at + ends.len()),
            None => (rest, text.len()),
        };
        Some(Self {
            at: mark.start()..end,
            pasted,
        })
    }

    /// Those of `text`, in its order.
    fn all(text: &'a str) -> impl Iterator<Item = Self> {
        let mut from = 0;
        iter::from_fn(move || {
            let block = Self::next(text, from)?;
            from = block.at.end;
            Some(block)
        })
    }

    /// `text` with what `with` gives in the place of each.
    fn replaced(text: &'a str, mut with: impl FnMut(&Self) -> String) -> String {
        let (mut replaced, mut from) = (String::with_capacity(text.len()), 0);
        for block in Self::all(text) {
            replaced += &text[from..block.at.start];
            replaced += &with(&block);
            from = block.at.end;
        }
        replaced + &text[from..]
    }
}

/// `text` without its pasted blocks.
pub fn without(text: &str) -> String {
    Block::replaced(text, |_| " ".to_owned()).trim().to_owned()
}

/// `text` with blanks in the place of each pasted block, so that all else stands where it stood.
pub fn blanked(text: &str) -> String {
    Block::replaced(text, |block| " ".repeat(block.at.len()))
}

/// Where the pasted blocks stand in `text`.
pub fn blocks(text: &str) -> impl Iterator<Item = Range<usize>> {
    Block::all(text).map(|block| block.at)
}

/// `text` with each pasted block by its first line alone, and how many blocks are longer than that.
pub fn by_first_lines(text: &str) -> (String, usize) {
    let mut longer = 0;
    let first = Block::replaced(text, |block| {
        let pasted = block.pasted.trim();
        let first = pasted.lines().next().unwrap_or_default();
        match first.len() < pasted.len() {
            true => {
                longer += 1;
                format!("[pasted: {first} …]")
            }
            false => format!("[pasted: {first}]"),
        }
    });
    (first, longer)
}
