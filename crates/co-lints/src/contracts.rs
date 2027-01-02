//! The declarations of a Solidity file by their words.

use std::ops::Range;

use crate::words::{
    Tongue,
    Word,
};

/// What holds other declarations.
const HOLDERS: [&str; 4] = ["abstract", "contract", "interface", "library"];
/// What ends with its block, or with a `;` where it has none.
const BLOCKS: [&str; 7] = [
    "constructor",
    "enum",
    "fallback",
    "function",
    "modifier",
    "receive",
    "struct",
];

/// The lines, counted from one, of each function, modifier and type of a Solidity file with the comment above it, and of the
/// head of each contract.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Declared(pub Vec<Range<usize>>);

impl Declared {
    /// Whether the file at `path` is read, by its name.
    pub fn is_at(path: &str) -> bool {
        Tongue::of(path) == Some(Tongue::Solidity)
    }

    /// Those of `text`, in its order.
    pub fn of(text: &str) -> Declared {
        let words = Tongue::Solidity.words(text);
        let lines: Vec<&str> = text.lines().collect();
        let mut declared = Vec::new();
        let mut rest = words.as_slice();
        // The last line of what stands before.
        let mut above = 0;
        while let Some((first, _)) = rest.split_first() {
            let length = Declared::length(rest);
            let (own, behind) = rest.split_at(length);
            let last = own.last().map_or(first.line, |word| word.line);
            if HOLDERS.contains(&first.text) || BLOCKS.contains(&first.text) {
                let blank = |line: &usize| {
                    let text = lines.get(*line - 1);
                    text.is_none_or(|text| text.trim().is_empty())
                };
                let over = (above + 1..first.line).rev();
                let start = over.take_while(|line| !blank(line)).last();
                declared.push(start.unwrap_or(first.line)..last + 1);
            }
            above = last;
            rest = behind;
        }
        Declared(declared)
    }

    /// How many of `words` the declaration takes that begins them: of a contract those of its head, with the bracket.
    fn length(words: &[Word<'_>]) -> usize {
        let first = words.first().map_or("", |word| word.text);
        let holds = HOLDERS.contains(&first);
        let has_block = BLOCKS.contains(&first);
        let mut depth = 0_usize;
        for (at, word) in words.iter().enumerate() {
            let ends = match word.text {
                "{" if holds => true,
                "(" | "[" | "{" => {
                    depth += 1;
                    false
                }
                ")" | "]" => {
                    depth = depth.saturating_sub(1);
                    false
                }
                "}" => {
                    let closes = depth <= 1;
                    depth = depth.saturating_sub(1);
                    // That of a contract ends by itself.
                    closes && (has_block || at == 0)
                }
                ";" => depth == 0,
                _ => false,
            };
            if ends {
                return at + 1;
            }
        }
        words.len()
    }
}
