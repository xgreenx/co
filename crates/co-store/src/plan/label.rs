//! A row's label as a reader takes it in: its name, a sentence on it, and all of it.

use std::{
    borrow::Cow,
    sync::LazyLock,
};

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
    /// without the row's id and what stands in parentheses, and with a capital where the id went.
    pub name: String,
    /// The first sentence after the name, whole; none where it is long or begins inside another sentence.
    pub says: Option<String>,
    /// All of it.
    pub text: String,
}

impl From<&str> for Label {
    fn from(label: &str) -> Label {
        let text = unmarked(label);
        let own = without_id(label);
        let (name, rest) = match own
            .strip_prefix("**")
            .and_then(|bold| bold.split_once("**"))
        {
            // A lone bold word is the row's id, or the first of its name.
            Some((bold, rest)) if bold.trim().contains(char::is_whitespace) => {
                (without_notes(bold), without_notes(rest))
            }
            _ => {
                let own = without_notes(&own);
                let (first, rest) = sentence(&own);
                (first.to_owned(), rest.to_owned())
            }
        };
        let name = tidy(&unmarked(&name));
        let brief = name
            .split_once(": ")
            .into_iter()
            .chain(name.split_once("; "));
        let brief = brief
            .map(|(first, _)| first)
            .min_by_key(|first| first.len());
        let name = match brief {
            Some(brief) if name.chars().count() > BRIEF => brief,
            _ => name.trim_end_matches(STOPS),
        };
        let name = match own == label {
            true => name.to_owned(),
            false => opened(name, own.trim_start_matches("**").starts_with('`')),
        };
        let rest = tidy(&unmarked(&rest));
        let (next, _) = sentence(rest.trim_start_matches(STOPS).trim_start());
        let whole = next.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit())
            && next.ends_with(['.', '!', '?']);
        Label {
            name: if name.is_empty() { text.clone() } else { name },
            says: (whole && next.chars().count() <= BRIEF).then(|| next.to_owned()),
            text,
        }
    }
}

/// `label` without the row's id where that stands apart from the words on it: before a `:` or `.`, in the bold words or not,
/// or before bold words of their own. An id that opens the sentence itself stays.
fn without_id(label: &str) -> Cow<'_, str> {
    let Some((first, rest)) = label.split_once(char::is_whitespace) else {
        return label.into();
    };
    let (word, rest) = (first.trim_matches(['*', '_', '.', ':']), rest.trim_start());
    let one_word = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '~'));
    if rest.is_empty() || !one_word {
        return label.into();
    }
    let bold = first.starts_with("**") && !first.ends_with("**");
    match first.trim_end_matches('*').ends_with(['.', ':']) {
        true if bold => format!("**{rest}").into(),
        true => rest.into(),
        false if short_id(first) || !bold && rest.starts_with("**") => rest.into(),
        false => label.into(),
    }
}

/// `name` as a sentence begins, with a capital; a word of code, or one with other signs or capitals in it, stays.
fn opened(name: &str, code: bool) -> String {
    let plain = name
        .split_whitespace()
        .next()
        .is_some_and(|word| word.chars().all(char::is_lowercase));
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if plain && !code => first.to_uppercase().chain(chars).collect(),
        _ => name.to_owned(),
    }
}

/// Whether `word` is an id of the plan's own, as `D8`, `AF2.` or `T6b`, which tells a reader nothing. Capitals alone may
/// be a word, as in "PR 1".
fn short_id(word: &str) -> bool {
    let id = word.trim_matches(['*', '_', '.', ':']);
    let capitals = id.chars().take_while(char::is_ascii_uppercase).count();
    let digits = id[capitals..]
        .chars()
        .take_while(char::is_ascii_digit)
        .count();
    let last = &id[capitals + digits..];
    (1..=3).contains(&capitals)
        && digits > 0
        && last.len() <= 1
        && last.chars().all(|c| c.is_ascii_lowercase())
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
    text.split_whitespace()
        .fold(String::new(), |mut tidy, word| {
            if !tidy.is_empty() && !word.chars().all(|c| STOPS.contains(&c)) {
                tidy.push(' ');
            }
            tidy.push_str(word);
            tidy
        })
}

/// The sentences of `label`, without the row's id, its tags and its marks of bold and code. A stop inside parentheses, code
/// or a word ends none, nor does one that a small letter follows or that stands behind the number of a list alone.
pub(crate) fn sentences(label: &str) -> Vec<String> {
    sentences_of(&without_id(label))
}

/// The sentences of `text`, without its tags and its marks of bold and code, as [`sentences`] takes a label's.
pub(crate) fn sentences_of(text: &str) -> Vec<String> {
    let text = TAG.replace_all(text, "$1");
    let (mut sentences, mut from, mut depth, mut code) = (Vec::new(), 0, 0_usize, false);
    for (at, c) in text.char_indices() {
        match c {
            '`' => code = !code,
            '(' if !code => depth += 1,
            ')' if !code => depth = depth.saturating_sub(1),
            '.' | '!' | '?' if !code && depth == 0 => {
                let end = at + 1;
                let rest = text[end..].trim_start_matches(['*', '_', '"', '”']);
                let next = rest
                    .trim_start()
                    .chars()
                    .find(|c| !matches!(c, '*' | '_' | '`' | '"' | '“' | '('));
                let says = text[from..end].contains(char::is_alphabetic);
                if says
                    && rest.starts_with(char::is_whitespace)
                    && next.is_some_and(|next| !next.is_lowercase())
                {
                    let end = text.len() - rest.len();
                    sentences.push(&text[from..end]);
                    from = end;
                }
            }
            _ => {}
        }
    }
    sentences.push(&text[from..]);
    let sentences = sentences.into_iter().map(|one| tidy(&unmarked(one)));
    sentences
        .filter(|one| one.chars().any(char::is_alphanumeric))
        .collect()
}

/// The first sentence of `text`, and what follows it.
fn sentence(text: &str) -> (&str, &str) {
    let ends = text
        .char_indices()
        .filter(|&(_, c)| matches!(c, '.' | '!' | '?'));
    let ends = ends
        .map(|(at, _)| at + 1)
        .find(|&end| text[end..].chars().next().is_none_or(char::is_whitespace));
    ends.map_or((text, ""), |end| text.split_at(end))
}
