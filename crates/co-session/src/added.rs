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
        let place = Place::of(output, |line| line)?;
        output.get(place.text)
    }

    /// `output` without what was added. `said` gives what a line says without what Claude Code wrote before it, such as the number
    /// of a line that the Read tool showed.
    pub fn without(mut output: String, said: impl Fn(&str) -> &str) -> String {
        if let Some(place) = Place::of(&output, said) {
            output.replace_range(place.whole, "");
        }
        output
    }
}

/// Where the added part stands in an output, by its bytes.
struct Place {
    /// With its two lines and the empty one before them.
    whole: Range<usize>,
    /// What stands between the two lines.
    text: Range<usize>,
}

impl Place {
    /// That in `output`, each line of which says what `said` gives. The text between the two lines may hold either itself, and of a
    /// command that printed nothing Claude Code takes the empty lines before the first one away.
    fn of(output: &str, said: impl Fn(&str) -> &str) -> Option<Place> {
        let (begins, ends) = (Added::BEGINS.trim(), Added::ENDS.trim());
        let mut above: Option<(usize, usize)> = None;
        let mut below = None;
        let mut blank = None;
        let mut at = 0;
        for line in output.split_inclusive('\n') {
            let from = at;
            at += line.len();
            let line = line.strip_suffix('\n').unwrap_or(line);
            let says = said(line);
            if above.is_none() && says == begins {
                above = Some((blank.unwrap_or(from).saturating_sub(1), at));
            } else if above.is_some() && says == ends {
                below = Some((from.saturating_sub(1), from + line.len()));
            }
            blank = says.is_empty().then_some(from);
        }
        let ((start, text), (text_ends, end)) = (above?, below?);
        Some(Place {
            whole: start..end,
            text: text..text_ends.max(text),
        })
    }
}
