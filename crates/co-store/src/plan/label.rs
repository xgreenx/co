//! A row's label as a reader takes it in: its name, a sentence on it, and all of it.

use std::sync::LazyLock;

use regex::Regex;

use super::PARENS;
use co_core::pattern;

/// What ends a sentence or a part of one.
const STOPS: [char; 4] = ['.', ':', ';', ','];
/// The longest name or sentence that is shown whole, in characters.
const BRIEF: usize = 160;
/// A tag in brackets, as `[build]`, and what follows it; a link's text is none.
static TAG: LazyLock<Regex> = pattern!(r"\[[^\[\]]*\]([^(]|$)");

/// The parts of a row's label, without its bold and code marks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    /// The bold words it opens with, else its first sentence, or what stands before the first `:` or `;` of a long one;
    /// without its id and what stands in parentheses.
    pub name: String,
    /// The first sentence after the name, whole; none where it is long or begins inside another sentence.
    pub says: Option<String>,
    /// All of it.
    pub text: String,
}

impl From<&str> for Label {
    fn from(label: &str) -> Label {
        let text = unmarked(label);
        let own = match label.split_once(char::is_whitespace) {
            Some((first, rest)) if short_id(first) && !rest.trim().is_empty() => rest.trim_start(),
            _ => label,
        };
        let (name, rest) = match own.strip_prefix("**").and_then(|bold| bold.split_once("**")) {
            // A lone bold word is the row's id, or the first of its name.
            Some((bold, rest)) if bold.trim().contains(char::is_whitespace) => {
                (without_notes(bold), without_notes(rest))
            }
            _ => {
                let own = without_notes(own);
                let (first, rest) = sentence(&own);
                (first.to_owned(), rest.to_owned())
            }
        };
        let name = tidy(&unmarked(&name));
        let brief = name.split_once(": ").into_iter().chain(name.split_once("; "));
        let brief = brief.map(|(first, _)| first).min_by_key(|first| first.len());
        let name = match brief {
            Some(brief) if name.chars().count() > BRIEF => brief,
            _ => name.trim_end_matches(STOPS),
        };
        let name = name.to_owned();
        let rest = tidy(&unmarked(&rest));
        let (next, _) = sentence(rest.trim_start_matches(STOPS).trim_start());
        let whole =
            next.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit()) && next.ends_with(['.', '!', '?']);
        Label {
            name: if name.is_empty() { text.clone() } else { name },
            says: (whole && next.chars().count() <= BRIEF).then(|| next.to_owned()),
            text,
        }
    }
}

/// Whether `word` is an id of the plan's own, as `D8`, `AF2.` or `T6b`, which tells a reader nothing.
fn short_id(word: &str) -> bool {
    let id = word.trim_matches(['*', '_', '.', ':']);
    let capitals = id.chars().take_while(char::is_ascii_uppercase).count();
    let digits = id[capitals..].chars().take_while(char::is_ascii_digit).count();
    let last = &id[capitals + digits..];
    (1..=3).contains(&capitals)
        && (last.is_empty() || digits > 0 && last.len() == 1 && last.chars().all(|c| c.is_ascii_lowercase()))
}

/// `text` without the marks of bold and code.
pub fn unmarked(text: &str) -> String {
    text.replace("**", "").replace('`', "")
}

/// `text` without its tags and what stands in parentheses.
fn without_notes(text: &str) -> String {
    without_parens(TAG.replace_all(text, "$1").into_owned())
}

/// `text` without what stands in parentheses, however deep.
pub(crate) fn without_parens(mut text: String) -> String {
    loop {
        let bare = PARENS.replace_all(&text, "").into_owned();
        if bare == text {
            break text;
        }
        text = bare;
    }
}

/// `text` with single spaces, and none before a stop.
fn tidy(text: &str) -> String {
    text.split_whitespace().fold(String::new(), |mut tidy, word| {
        if !tidy.is_empty() && !word.chars().all(|c| STOPS.contains(&c)) {
            tidy.push(' ');
        }
        tidy.push_str(word);
        tidy
    })
}

/// The first sentence of `text`, and what follows it.
fn sentence(text: &str) -> (&str, &str) {
    let ends = text.char_indices().filter(|&(_, c)| matches!(c, '.' | '!' | '?'));
    let ends = ends
        .map(|(at, _)| at + 1)
        .find(|&end| text[end..].chars().next().is_none_or(char::is_whitespace));
    ends.map_or((text, ""), |end| text.split_at(end))
}
