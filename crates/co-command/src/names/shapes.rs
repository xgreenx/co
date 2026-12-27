//! The shapes that name something of the company's without a word of its own: an id, a session, a path of a home.

use std::sync::LazyLock;

use co_core::pattern;
use regex::Regex;

use super::Taken as _;

/// Homes with a made-up name, as tests write them, or of GitHub's own machines.
const MADE_UP: [&str; 10] = [
    "someone", "x", "other", "member", "dry", "ada", "me", "you", "name", "runner",
];
/// The curves P-256, P-384 and P-521 are no decisions.
const CURVES: [&str; 3] = ["256", "384", "521"];

static ID: LazyLock<Regex> =
    pattern!(r"(?:^|[^\p{L}\p{N}])([PDTMRN]-\d{3,})(?:[^\p{L}\p{N}]|$)");
static LOOSE_ID: LazyLock<Regex> = pattern!(
    r"(?i)(?:^|[^\p{L}\p{N}])((?:[pdtmrn][-_]?|(?:task|decision|message|note)[-_ ]?#?)\d{3,})(?:[^\p{L}\p{N}]|$)"
);
static SESSION: LazyLock<Regex> = pattern!(r"(?:^|[^\p{L}\p{N}_])(local_[0-9a-f]{6,})");
static HOME: LazyLock<Regex> = pattern!(r"(/Users/\w[\w.-]*)");
static TOKEN: LazyLock<Regex> = pattern!(r"([\p{L}\p{N}_-]+)");

/// One of them.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Shape {
    /// A letter and a number, a decision's, a task's or a message's.
    Id,
    /// An id as people write it in a title: `t315`, `task 315`.
    LooseId,
    /// A session's number.
    Session,
    /// A path under `/Users/`.
    Home,
    /// Letters, digits, `_` and `-` in one run, which a skill's whole name is.
    Token,
}

impl Shape {
    /// Each one in `text`.
    pub(crate) fn all(self, text: &str) -> impl Iterator<Item = &str> {
        let pattern: &'static Regex = match self {
            Shape::Id => &ID,
            Shape::LooseId => &LOOSE_ID,
            Shape::Session => &SESSION,
            Shape::Home => &HOME,
            Shape::Token => &TOKEN,
        };
        pattern.taken(text, move |found| self.counts(found.as_str()))
    }

    fn counts(self, found: &str) -> bool {
        match self {
            Shape::Id | Shape::LooseId => Shape::is_id(found),
            Shape::Session => found.contains(|c: char| c.is_ascii_digit()),
            Shape::Home => !MADE_UP.contains(&found.trim_start_matches("/Users/")),
            Shape::Token => true,
        }
    }

    /// Whether `id` is no example, whose zeros end in one digit, and no curve.
    fn is_id(id: &str) -> bool {
        let digits = id.trim_start_matches(|c: char| !c.is_numeric());
        let letters = id[..id.len() - digits.len()].trim_end_matches(['-', '_']);
        let curve = letters.eq_ignore_ascii_case("p") && CURVES.contains(&digits);
        !curve && digits.trim_start_matches('0').chars().count() > 1
    }
}
