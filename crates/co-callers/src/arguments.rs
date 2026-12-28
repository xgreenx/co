//! What a call gives, read from the text: an index tells where a function is named and not what it is given.

use std::ops::Range;

/// The text of a file, to find the arguments of a call in it.
pub(crate) struct Arguments<'t> {
    text: &'t str,
    /// The text with blanks for each string, letter and comment, whose brackets close nothing.
    plain: Vec<u8>,
    /// Where each line begins.
    lines: Vec<usize>,
}

impl<'t> Arguments<'t> {
    pub(crate) fn of(text: &'t str) -> Arguments<'t> {
        Arguments {
            text,
            plain: plain(text.as_bytes()),
            lines: begins(text),
        }
    }

    /// Where the line `line`, from 1, begins.
    pub(crate) fn begin(&self, line: u32) -> Option<usize> {
        self.lines.get(line.checked_sub(1)? as usize).copied()
    }

    /// The line, from 1, that holds `at`.
    pub(crate) fn line(&self, at: usize) -> u32 {
        let before = self.lines.partition_point(|begins| *begins <= at);
        u32::try_from(before).unwrap_or(u32::MAX)
    }

    /// Where the line `line`, from 1, names `word`: at its column `column`, from 0, or wherever it stands on the line for
    /// an index that tells no column.
    pub(crate) fn named(&self, line: u32, column: u32, word: &str) -> Vec<usize> {
        let Some(begins) = self.begin(line) else {
            return Vec::new();
        };
        let ends = self.begin(line + 1).unwrap_or(self.plain.len());
        let is_part = |byte: Option<&u8>| {
            byte.is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        };
        let stands = |at: &usize| {
            let before = at.checked_sub(1).and_then(|before| self.plain.get(before));
            self.plain
                .get(*at..)
                .is_some_and(|rest| rest.starts_with(word.as_bytes()))
                && !is_part(before)
                && !is_part(self.plain.get(at + word.len()))
        };
        let told = Some(begins + column as usize).filter(stands);
        told.map_or_else(
            || (begins..ends).filter(stands).collect(),
            |told| vec![told],
        )
    }

    /// The arguments in `text`, of which the parts `asides` are no code.
    pub(crate) fn beside(
        text: &'t str,
        asides: impl Iterator<Item = Range<usize>>,
    ) -> Arguments<'t> {
        let mut plain = text.as_bytes().to_vec();
        for aside in asides {
            plain.get_mut(aside).unwrap_or_default().fill(b' ');
        }
        Arguments {
            text,
            plain,
            lines: begins(text),
        }
    }

    /// What stands between the brackets around `at`.
    pub(crate) fn around(&self, at: usize) -> Option<Range<usize>> {
        let mut deep = 0;
        let before = self.plain.get(..at)?.iter().rposition(|byte| {
            deep += turn(*byte);
            deep == 1
        })?;
        self.after(before)
    }

    /// Where the arguments stand that the call gives whose name ends at `at`.
    pub(crate) fn after(&self, at: usize) -> Option<Range<usize>> {
        let rest = self.plain.get(at..)?;
        let mut from = at;
        if rest.starts_with(b"::<") {
            let mut deep = 0;
            from += 1 + rest.iter().position(|byte| {
                deep += i32::from(*byte == b'<') - i32::from(*byte == b'>');
                *byte == b'>' && deep == 0
            })?;
        }
        (self.plain.get(from) == Some(&b'(')).then_some(())?;
        let mut deep = 0;
        let length = self.plain.get(from..)?.iter().position(|byte| {
            deep += turn(*byte);
            deep == 0
        })?;
        Some(from + 1..from + length)
    }

    /// Whether `at` stands in no bracket of its own within `given`.
    pub(crate) fn is_outermost(&self, given: &Range<usize>, at: usize) -> bool {
        let before = self.plain.get(given.start..at).unwrap_or_default();
        before.iter().map(|byte| turn(*byte)).sum::<i32>() == 0
    }

    /// Whether one of the arguments `given` is a closure or an `async` block.
    pub(crate) fn has_closure(&self, given: &Range<usize>) -> bool {
        self.each(given).into_iter().any(|one| {
            let one = self.text.get(one).unwrap_or_default();
            ["|", "move ", "async ", "async{"]
                .iter()
                .any(|begin| one.starts_with(begin))
        })
    }

    /// The first of the arguments `given`, without the quotes of a string.
    pub(crate) fn first(&self, given: &Range<usize>) -> Option<&'t str> {
        let first = self.text.get(self.each(given).into_iter().next()?)?;
        Some(first.trim_matches('"')).filter(|first| !first.is_empty())
    }

    /// The first of the arguments `given`, where that is a string.
    pub(crate) fn string(&self, given: &Range<usize>) -> Option<&'t str> {
        let first = self.text.get(self.each(given).into_iter().next()?)?;
        first.strip_prefix('"')?.strip_suffix('"')
    }

    /// The path that a `.route(` around `at` gives as its first argument.
    pub(crate) fn path_around(&self, at: usize) -> Option<&'t str> {
        const ROUTE: &str = ".route(";
        let routes = self.text.get(..at)?.rmatch_indices(ROUTE);
        let mut around =
            routes.filter_map(|(begin, _)| self.after(begin + ROUTE.len() - 1));
        let given = around.find(|given| given.contains(&at))?;
        let first = self.each(&given).into_iter().next()?;
        (!first.contains(&at)).then(|| self.first(&given)).flatten()
    }

    /// Each of the arguments `given`, without the blanks around it.
    pub(crate) fn each(&self, given: &Range<usize>) -> Vec<Range<usize>> {
        let mut deep = 0;
        let plain = self.plain.get(given.clone()).unwrap_or_default();
        let commas = plain.iter().zip(given.clone()).filter(|(byte, _)| {
            deep += turn(**byte);
            **byte == b',' && deep == 0
        });
        let ends: Vec<usize> = commas.map(|(_, at)| at).chain([given.end]).collect();
        let begins = [given.start]
            .into_iter()
            .chain(ends.iter().map(|at| at + 1));
        let each = begins.zip(ends.iter().copied()).filter_map(|(begin, end)| {
            let one = self.text.get(begin..end)?;
            let begin = begin + (one.len() - one.trim_start().len());
            let end = begin + one.trim().len();
            (begin < end).then_some(begin..end)
        });
        each.collect()
    }
}

/// Where each line of `text` begins.
fn begins(text: &str) -> Vec<usize> {
    let after = text.match_indices('\n').map(|(at, _)| at + 1);
    [0].into_iter().chain(after).collect()
}

/// How many brackets deeper the text stands after `byte`.
fn turn(byte: u8) -> i32 {
    match byte {
        b'(' | b'[' | b'{' => 1,
        b')' | b']' | b'}' => -1,
        _ => 0,
    }
}

/// `text` with blanks for each string, letter and comment.
fn plain(text: &[u8]) -> Vec<u8> {
    let mut plain = text.to_vec();
    let mut at = 0;
    while at < text.len() {
        let length = passed(
            text.get(at..).unwrap_or_default(),
            at.checked_sub(1).and_then(|at| text.get(at)),
        );
        if length > 1 {
            plain
                .iter_mut()
                .skip(at)
                .take(length)
                .for_each(|byte| *byte = b' ');
        }
        at += length;
    }
    plain
}

/// How many bytes the string, the letter or the comment has that `rest` begins with; 1 for any other text. `before` is
/// the byte before it.
fn passed(rest: &[u8], before: Option<&u8>) -> usize {
    let to = |end: &[u8], from: usize| {
        let after = rest.get(from..).unwrap_or_default();
        let found = after.windows(end.len()).position(|part| part == end);
        found.map_or(rest.len(), |found| from + found + end.len())
    };
    let quoted = |quote: u8, from: usize| {
        let mut at = from;
        while let Some(byte) = rest.get(at).filter(|byte| **byte != quote) {
            at += if *byte == b'\\' { 2 } else { 1 };
        }
        (at + 1).min(rest.len())
    };
    match rest {
        [b'/', b'/', ..] => to(b"\n", 2),
        [b'/', b'*', ..] => to(b"*/", 2),
        [b'"', ..] => quoted(b'"', 1),
        // A lifetime opens with the same mark and has no second one.
        [b'\'', b'\\', ..] | [b'\'', _, b'\'', ..] => quoted(b'\'', 1),
        [b'r', more @ ..]
            if !before.is_some_and(|byte| {
                byte.is_ascii_alphanumeric() && *byte != b'b' || *byte == b'_'
            }) =>
        {
            let marks = more.iter().take_while(|byte| **byte == b'#').count();
            match more.get(marks) {
                Some(b'"') => {
                    to(&[b"\"".as_slice(), &vec![b'#'; marks]].concat(), marks + 2)
                }
                _ => 1,
            }
        }
        _ => 1,
    }
}
