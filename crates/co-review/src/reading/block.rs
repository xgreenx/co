//! The block around a line in a file of which no index tells what it holds, by its indents, its blank lines and the heads of its
//! tables.

use std::{
    ops::Range,
    path::Path,
};

use super::{
    Outside,
    outside::Sizes,
};

/// What tells where a block begins and where it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// All that stands deeper than its first line, with the sign that closes it.
    Indent,
    /// All from the head of a table to the next one.
    Header,
    /// Lines with no blank one between them.
    Paragraph,
    /// The same, where an item of a list, a row of a table and a title begin one of their own.
    Prose,
}

/// The shape of the blocks in a file, by the end of its name.
const SHAPES: [(&str, Shape); 23] = [
    ("css", Shape::Indent),
    ("go", Shape::Indent),
    ("hcl", Shape::Indent),
    ("js", Shape::Indent),
    ("json", Shape::Indent),
    ("jsx", Shape::Indent),
    ("md", Shape::Prose),
    ("mjs", Shape::Indent),
    ("move", Shape::Indent),
    ("nr", Shape::Indent),
    ("proto", Shape::Indent),
    ("py", Shape::Indent),
    ("rs", Shape::Indent),
    ("sh", Shape::Indent),
    ("sol", Shape::Indent),
    ("sql", Shape::Paragraph),
    ("tf", Shape::Indent),
    ("tfvars", Shape::Indent),
    ("toml", Shape::Header),
    ("ts", Shape::Indent),
    ("tsx", Shape::Indent),
    ("yaml", Shape::Indent),
    ("yml", Shape::Indent),
];

/// The most bytes that stand around a line of a file whose blocks have no shape.
const NEAR: usize = 1_500;

/// What stands around a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The lines.
    pub lines: Range<u32>,
    /// The outermost block that holds them, where it is longer than they are.
    pub of: Option<Range<u32>>,
}

/// The lines of a file, for the blocks in it. Here they are counted from 0.
pub struct Blocks<'t> {
    shape: Option<Shape>,
    lines: Vec<&'t str>,
    sizes: Sizes,
}

impl<'t> Blocks<'t> {
    /// Those of the file at `path`, which holds `text`.
    pub fn of(path: &str, text: &'t str) -> Blocks<'t> {
        let end = Path::new(path).extension().and_then(|end| end.to_str());
        let shape = SHAPES.iter().find(|(of, _)| Some(*of) == end);
        Blocks {
            shape: shape.map(|(_, shape)| *shape),
            lines: text.lines().collect(),
            sizes: Sizes::of(text),
        }
    }

    /// The block around the line with the number `line`, the outermost one that is no longer than [`Outside::MOST`]; of one that
    /// is longer the lines near it. None where no such line is, or where it stands in none.
    pub fn around(&self, line: u32) -> Option<Block> {
        let at = usize::try_from(line).ok()?.checked_sub(1)?;
        if at >= self.lines.len() {
            return None;
        }
        let all = match self.shape {
            Some(Shape::Indent) => self.enclosing(at),
            Some(Shape::Header) => vec![self.table(at)],
            Some(Shape::Paragraph) => vec![self.paragraph(at, false)],
            Some(Shape::Prose) => vec![self.paragraph(at, true)],
            None => {
                let near = self.sizes.near(line, 1..self.end(), NEAR);
                return Some(Block {
                    lines: near,
                    of: None,
                });
            }
        };
        let all: Vec<Range<u32>> = all.into_iter().map(numbered).collect();
        let fits = |block: &&Range<u32>| self.sizes.size(block) <= Outside::MOST;
        let lines = match all.iter().rev().find(fits) {
            Some(block) => block.clone(),
            None => self.sizes.near(line, all.first()?.clone(), Outside::MOST),
        };
        let of = all.last().filter(|outermost| **outermost != lines);
        Some(Block {
            of: of.cloned(),
            lines,
        })
    }

    /// The first of `lines` that is no note on the block below it.
    pub fn head(&self, lines: &Range<u32>) -> &'t str {
        let all = lines
            .clone()
            .filter_map(|line| usize::try_from(line).ok()?.checked_sub(1));
        let head = all
            .clone()
            .find(|at| !self.is_note(*at))
            .or_else(|| all.min());
        head.map(|at| self.line(at)).unwrap_or_default()
    }

    /// The number behind that of the last line.
    fn end(&self) -> u32 {
        numbered(0..self.lines.len()).end
    }

    fn line(&self, at: usize) -> &'t str {
        self.lines.get(at).copied().unwrap_or_default()
    }

    /// How deep the line stands.
    fn indent(&self, at: usize) -> usize {
        let line = self.line(at);
        line.len() - line.trim_start().len()
    }

    fn is_blank(&self, at: usize) -> bool {
        self.line(at).trim().is_empty()
    }

    /// Whether it says something of the line below it alone, as a comment or an attribute.
    fn is_note(&self, at: usize) -> bool {
        let line = self.line(at).trim_start();
        ["#", "//", "/*", "* ", "*/", "--", "@"]
            .iter()
            .any(|sign| line.starts_with(sign))
    }

    /// Whether it closes what a line above it opened.
    fn closes(&self, at: usize) -> bool {
        self.line(at).trim_start().starts_with(['}', ']', ')'])
    }

    /// The blocks that hold the line, the innermost first; none where it stands at the top and opens nothing.
    fn enclosing(&self, at: usize) -> Vec<Range<usize>> {
        // A note belongs to what it stands above.
        let below = (at..self.lines.len()).find(|at| !self.is_note(*at));
        let from = below.filter(|below| !self.is_blank(*below)).unwrap_or(at);
        let mut found = Vec::new();
        let own = self.opened(from);
        if own.len() > 1 && !self.closes(from) {
            found.push(self.with_notes(own));
        }
        let mut depth = match self.closes(from) || self.is_blank(from) {
            true => self.indent(from) + 1,
            false => self.indent(from),
        };
        for above in (0..from).rev() {
            if self.is_blank(above) || self.is_note(above) || self.indent(above) >= depth
            {
                continue;
            }
            // Such as `) -> Kept {`, whose block began further up at the same depth.
            if self.closes(above) {
                depth = self.indent(above) + 1;
                continue;
            }
            depth = self.indent(above);
            let block = self.opened(above);
            if block.contains(&at) {
                found.push(self.with_notes(block));
            }
        }
        found
    }

    /// What the line `head` opens: all below it that stands deeper, and the signs that close it.
    fn opened(&self, head: usize) -> Range<usize> {
        let depth = self.indent(head);
        // In YAML a list may stand as deep as its name.
        let is_item = |at: usize| self.line(at).trim_start().starts_with("- ");
        let is_named = self.line(head).trim_end().ends_with(':') && !is_item(head);
        let mut end = head + 1;
        for at in head + 1..self.lines.len() {
            if self.is_blank(at) {
                continue;
            }
            let is_deeper = self.indent(at) > depth;
            let is_level = self.indent(at) == depth;
            if is_deeper || is_level && (self.closes(at) || is_named && is_item(at)) {
                end = at + 1;
            } else if !self.is_note(at) {
                break;
            }
        }
        head..end
    }

    /// `block` with the notes that stand on it.
    fn with_notes(&self, block: Range<usize>) -> Range<usize> {
        let depth = self.indent(block.start);
        let above = (0..block.start).rev();
        let notes = above.take_while(|at| self.is_note(*at) && self.indent(*at) == depth);
        notes.last().unwrap_or(block.start)..block.end
    }

    /// The table that holds the line, from its head to the next one's notes.
    fn table(&self, at: usize) -> Range<usize> {
        let is_head = |at: &usize| self.line(*at).starts_with('[');
        let below = (at..self.lines.len()).find(|at| !self.is_note(*at));
        let from = below.filter(is_head).unwrap_or(at);
        let head = (0..=from).rev().find(is_head);
        let start = head.map_or(0, |head| self.with_notes(head..head + 1).start);
        let next = (from + 1..self.lines.len()).find(is_head);
        let end = next.map_or(self.lines.len(), |next| {
            self.with_notes(next..next + 1).start
        });
        let full = (start..end).rev().find(|at| !self.is_blank(*at));
        start..full.map_or(end, |last| last + 1)
    }

    /// The lines around the line up to a blank one; in prose also up to where an item, a row or a title begins.
    fn paragraph(&self, at: usize, is_prose: bool) -> Range<usize> {
        let begins = |at: usize| is_prose && self.begins_one(at);
        let mut start = at;
        while start > 0 && !begins(start) && !self.is_blank(start - 1) {
            start -= 1;
        }
        let below = at + 1..self.lines.len();
        let end = below
            .into_iter()
            .find(|at| self.is_blank(*at) || begins(*at));
        start..end.unwrap_or(self.lines.len())
    }

    /// Whether an item of a list, a row of a table or a title begins there.
    fn begins_one(&self, at: usize) -> bool {
        let line = self.line(at).trim_start();
        let digits = line.trim_start_matches(|sign: char| sign.is_ascii_digit());
        let is_numbered = digits.len() < line.len() && digits.starts_with(". ");
        is_numbered
            || ["- ", "* ", "+ ", "|", "#"]
                .iter()
                .any(|sign| line.starts_with(sign))
    }
}

/// `lines` counted from 1.
fn numbered(lines: Range<usize>) -> Range<u32> {
    let number = |line: usize| u32::try_from(line + 1).unwrap_or(u32::MAX);
    number(lines.start)..number(lines.end)
}
