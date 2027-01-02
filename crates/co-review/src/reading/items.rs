//! The functions and types of a file, and the lines of its patch by them.

use std::ops::Range;

use co_callers::RustItems;
use co_lints::{
    Declared,
    Script,
};

use super::mixed::Placed;

/// The most bytes of the line of code that names an item: the whole head of most functions, and of each test its full name.
const NAME: usize = 200;

/// A function or a type of a file, or what else stands there by itself.
pub(crate) struct Item {
    pub(crate) lines: Range<usize>,
    /// The line that it begins with below its comments.
    pub(crate) head: String,
}

impl Item {
    /// Whether the functions and types of the file at `path` are told apart.
    pub(crate) fn is_read(path: &str) -> bool {
        path.ends_with(".rs") || Script::is_at(path) || Declared::is_at(path)
    }

    /// Those in `text`, the file at `path`, one behind the other.
    pub(crate) fn all(path: &str, text: &str) -> Vec<Item> {
        let lines: Vec<Range<usize>> = if path.ends_with(".rs") {
            let number = |line: u32| usize::try_from(line).unwrap_or(usize::MAX - 1);
            let RustItems(items) = RustItems::of(text);
            let items = items.into_iter();
            items
                .map(|lines| number(*lines.start())..number(*lines.end()) + 1)
                .collect()
        } else if Script::is_at(path) {
            Script::of(path, text).map_or_else(|_| Vec::new(), |script| script.lines())
        } else if Declared::is_at(path) {
            let Declared(lines) = Declared::of(text);
            lines
        } else {
            Vec::new()
        };
        let code: Vec<&str> = text.lines().collect();
        let mut above = 1;
        let items = lines.into_iter().filter_map(|lines| {
            // Two may share a line.
            let lines = lines.start.max(above)..lines.end;
            if lines.is_empty() {
                return None;
            }
            above = lines.end;
            let own = code.get(lines.start - 1..(lines.end - 1).min(code.len()))?;
            let own = own.iter().map(|line| ('+', *line));
            Some(Item {
                head: Item::named(own).unwrap_or_default().to_owned(),
                lines,
            })
        });
        items.collect()
    }

    /// What its first line `head` names it by.
    pub(crate) fn name(head: &str) -> String {
        let name = &head[..head.floor_char_boundary(NAME)];
        name.trim_end_matches([' ', '{']).replace('`', "'")
    }

    /// What is told in the place of code that is called `name`: where it stands, and how long it is.
    pub(crate) fn line(name: &str, place: &str, size: usize) -> String {
        format!("- `{name}` {place}, {size} bytes\n")
    }

    /// The line that names `lines`: the first that begins with a word, one that came or went before one that stood; where none
    /// does the first that is not blank.
    pub(crate) fn named<'t>(
        lines: impl Iterator<Item = (char, &'t str)> + Clone,
    ) -> Option<&'t str> {
        let lines = lines.map(|(sign, text)| (sign != ' ', text.trim()));
        let changed = lines.clone().filter(|(changed, _)| *changed);
        let changed = changed
            .map(|(_, text)| text)
            .filter(|text| !text.is_empty());
        let mut words = changed
            .clone()
            .filter(|text| text.starts_with(char::is_alphabetic));
        let mut lines = lines.map(|(_, text)| text).filter(|text| !text.is_empty());
        words
            .next()
            .or_else(|| changed.clone().next())
            .or_else(|| lines.next())
    }
}

/// Lines of a chunk that stand or leave together.
pub(crate) struct Cut<'i> {
    pub(crate) lines: Range<usize>,
    /// What holds them.
    pub(crate) item: Option<&'i Item>,
    /// Whether all of that stands in them.
    pub(crate) is_whole: bool,
    pub(crate) is_new: bool,
    /// Whether their reader has them.
    pub(crate) is_known: bool,
}

impl<'i> Cut<'i> {
    /// Those of `chunk` by the `items` of its file, which `is_new` or stood there before, and by what its reader `knows` of it by
    /// a line's sign and number. What stands in no item of a new file, such as its first comment and its imports, tells what the
    /// file is for and is none of the new ones.
    pub(crate) fn all(
        chunk: &Placed<'_>,
        items: &'i [Item],
        is_new: bool,
        knows: impl Fn(char, usize) -> bool,
    ) -> impl Iterator<Item = Cut<'i>> {
        let numbered: Vec<(char, usize, usize, bool)> = chunk
            .chunk
            .numbered()
            .map(|(sign, number, at, text)| (sign, number, at, text.trim().is_empty()))
            .collect();
        let of = |at: usize| {
            let after = items.partition_point(|item| item.lines.end <= at);
            items
                .get(after)
                .filter(|item| item.lines.contains(&at))
                .map(|_| after)
        };
        // Lines that went right above an item are its own where others came in their place.
        let mut replaced = vec![false; numbered.len()];
        let mut next = ' ';
        for (line, (sign, ..)) in numbered.iter().enumerate().rev() {
            match sign {
                '-' => replaced[line] = next == '+',
                sign => next = *sign,
            }
        }
        let mut cut: Vec<(Range<usize>, Option<usize>, bool)> = Vec::new();
        for (line, (sign, number, at, is_blank)) in numbered.iter().enumerate() {
            let item = of(*at).filter(|item| {
                *sign != '-' || replaced[line] || items[*item].lines.start < *at
            });
            let is_known = knows(*sign, *number);
            match cut.last_mut() {
                // Blank lines behind a function go with it.
                Some((lines, last, known))
                    if (*last == item && *known == is_known)
                        || (*is_blank && (item.is_none() || *last == item)) =>
                {
                    lines.end = line + 1;
                }
                _ => cut.push((line..line + 1, item, is_known)),
            }
        }
        cut.into_iter().map(move |(lines, item, is_known)| {
            let own = &numbered[lines.clone()];
            let item = item.and_then(|item| items.get(item));
            let is_whole = item.is_some_and(|item| {
                own.first()
                    .is_some_and(|(_, _, at, _)| *at == item.lines.start)
                    && own
                        .last()
                        .is_some_and(|(_, _, at, _)| *at + 1 >= item.lines.end)
            });
            // Git may take the last bracket of the function before for that of this one.
            let code = own.iter().rposition(|(.., is_blank)| !is_blank);
            let code = own.get(..code.unwrap_or_default()).unwrap_or_default();
            let is_added = code.iter().all(|(sign, ..)| *sign == '+');
            let is_item = item.is_some() || items.is_empty();
            Cut {
                lines,
                item,
                is_whole,
                is_new: (is_new && is_item) || (is_whole && is_added),
                is_known,
            }
        })
    }
}
