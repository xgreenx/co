//! What a reader sees of a Markdown text: the numbers and names in it that stand outside its code and its links.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

/// A run of backticks, which opens or closes a code span or a fenced block.
static TICKS: LazyLock<Regex> = LazyLock::new(|| Regex::new("`+").expect("a valid pattern"));

/// An HTML comment, a Markdown link with its text, or a bare link.
static LINKED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<!--.*?-->|\[[^\[\]]*\]\([^()\s]*\)|https?://\S+").expect("a valid pattern"));

/// `#123` or `PR 123` that no name, path or number runs into, so neither `owner/repo#123` nor `&#39;`.
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^\w/&#.-])((?:PRs? )?#\d+|PRs? \d+)\b").expect("a valid pattern"));

/// `@name` as GitHub reads a login; one before a `/` is a team or a package's scope.
static LOGIN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[^\w@/.`+-])@([A-Za-z\d](?:-?[A-Za-z\d]){0,38})(?:$|[^\w/-])").expect("a valid pattern")
});

/// A Markdown text, one space in place of each code span, fenced block, HTML comment and link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prose(String);

impl From<&str> for Prose {
    fn from(text: &str) -> Prose {
        let mut prose = String::with_capacity(text.len());
        let mut at = 0;
        for open in TICKS.find_iter(text) {
            if open.start() < at {
                continue;
            }
            prose.push_str(&text[at..open.start()]);
            let after = &text[open.end()..];
            at = open.end();
            match TICKS.find_iter(after).find(|close| close.len() == open.len()) {
                Some(close) => {
                    prose.push(' ');
                    at += close.end();
                }
                None => prose.push_str(open.as_str()),
            }
        }
        prose.push_str(&text[at..]);
        Prose(LINKED.replace_all(&prose, " ").into_owned())
    }
}

impl Prose {
    /// Each number that is no link, once, in the text's order.
    pub fn numbers(&self) -> Vec<&str> {
        self.each(&NUMBER)
    }

    /// The login of each `@name`, once, in the text's order.
    pub fn logins(&self) -> Vec<&str> {
        self.each(&LOGIN)
    }

    /// The first group of each match of `pattern`, once, in order; the character that ends one may begin the next.
    fn each(&self, pattern: &Regex) -> Vec<&str> {
        let (mut seen, mut found, mut at) = (BTreeSet::new(), Vec::new(), 0);
        while let Some(hit) = pattern.captures_at(&self.0, at).and_then(|groups| groups.get(1)) {
            at = hit.end();
            if seen.insert(hit.as_str()) {
                found.push(hit.as_str());
            }
        }
        found
    }
}
