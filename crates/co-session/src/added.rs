//! What `co` adds behind the output of a command, in the answer that the conversation reads.

use std::ops::Range;

/// The part of an answer that `co` added behind what its command printed.
#[derive(Clone, Copy, Debug)]
pub struct Added;

impl Added {
    /// The line that it begins with, so that nobody takes it for the command's.
    const BEGINS: &str =
        "[co adds the lines from here on, the command did not print them]\n";
    /// The line that it ends with.
    const ENDS: &str = "\n[co's lines end here]";
    /// What parts it from the output.
    const GAP: &str = "\n\n";

    /// `text` between its two lines, as it stands behind an output.
    pub fn around(text: &str) -> String {
        format!("{}{}{text}{}", Added::GAP, Added::BEGINS, Added::ENDS)
    }

    /// What was added in `output`, as a transcript holds it; none where nothing was.
    pub fn of(output: &str) -> Option<&str> {
        let at = Added::at(output)?;
        output.get(at.start + Added::BEGINS.len()..at.end - Added::ENDS.len())
    }

    /// `output` without what was added.
    pub fn without(mut output: String) -> String {
        if let Some(Range { start, end }) = Added::at(&output) {
            let before = output[..start].strip_suffix(Added::GAP);
            output.replace_range(before.map_or(start, str::len)..end, "");
        }
        output
    }

    /// Where it stands with its two lines. The text between them may hold either line itself, and of a command that printed nothing
    /// Claude Code takes the empty lines before the first one away.
    fn at(output: &str) -> Option<Range<usize>> {
        let is_line = |at: &usize| *at == 0 || output[..*at].ends_with('\n');
        let mut lines = output.match_indices(Added::BEGINS).map(|(at, _)| at);
        let start = lines.find(is_line)?;
        let end = output.rfind(Added::ENDS)?;
        (start + Added::BEGINS.len() <= end).then_some(start..end + Added::ENDS.len())
    }
}
