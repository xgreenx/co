//! A text that may leave the company: one that its check has read, with the places that prove it beside it.

use std::{
    collections::BTreeSet,
    fmt,
    sync::LazyLock,
};

use co_core::{
    Approvals,
    AsSeen,
    PullRequestRef,
    Repo,
    Sha,
    UrlPath,
    pattern,
};
use regex::{
    Match,
    Regex,
};
use thiserror::Error;
use unicode_normalization::UnicodeNormalization as _;

use crate::{
    files::FilesTold,
    layout::Layout,
    sites::OwnSites,
};

/// The most characters of a text that leaves.
const MOST: usize = 3_000;

/// What finds somebody or something outside, in a [`folded`] text: a mail address, a handle after its `@`, an address of
/// a machine, a telephone number after its `+`, and a hash, a key or a wallet after its `0x` or without one. The last
/// four start wherever they stand: a `_` or a letter before them hides nothing.
static NAMES: [LazyLock<Regex>; 6] = [
    pattern!(r"[\w.+-]+@[\w-]+(?:\.[\w-]+)+"),
    pattern!(r"@[\s(]*\w[\w.-]*"),
    pattern!(
        r"(?i)\d{1,3}(?:\.\d{1,3}){3}|(?:\b|_)[0-9a-f]{1,4}(?:(?::[0-9a-f]{1,4}){3,7}|(?::[0-9a-f]{1,4})*::[0-9a-f:]*)"
    ),
    pattern!(r"\+[\s().\p{Pd}]*\d(?:[\s().\p{Pd}]*\d){6,}"),
    pattern!(r"(?i)0x[0-9a-f]{4,}"),
    pattern!(r"[A-Za-z0-9]{16,}"),
];
/// A host, and with it the path behind it, which on many sites names somebody. A line's number behind a file's name is
/// none.
static HOST: LazyLock<Regex> = pattern!(
    r#"((?:[\w\p{Extended_Pictographic}-]+\.)+\p{L}[\w-]+)(?:(?::\d+)?[/?#][^\s<>()\[\]"`|]*)?"#
);
/// A letter of a script that writes no spaces between words, or joins its endings to a foreign one.
static JOINED: LazyLock<Regex> =
    pattern!(r"[\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}\p{Thai}\x{30FC}]");
/// A link of the text's own.
static LINK: LazyLock<Regex> = pattern!(r"(?i)[a-z][a-z0-9+.-]*://|\bwww\.");

/// A place that proves a text. The program builds it, so its link leads nowhere a text asks for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Proof {
    /// A line of a file, as a commit holds it.
    File {
        /// The repository.
        repo: Repo,
        /// The commit.
        at: Sha,
        /// The file.
        path: String,
        /// The line, from 1.
        line: usize,
    },
    /// A pull request.
    Request(PullRequestRef),
    /// A page the program itself wrote, by its name.
    Page(String),
}

impl fmt::Display for Proof {
    /// Its link, or a page's name.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Proof::File {
                repo,
                at,
                path,
                line,
            } => {
                write!(
                    f,
                    "https://github.com/{repo}/blob/{at}/{}#L{line}",
                    UrlPath(path)
                )
            }
            Proof::Request(request) => write!(f, "{request}"),
            Proof::Page(name) => f.write_str(name),
        }
    }
}

/// `text` with each wide, small or ornate form of a character as the plain one. The full stop of Chinese and Japanese
/// ends a sentence beside a [`JOINED`] letter, before a space and at the end, and else is a host's dot. Where a Latin
/// letter or digit meets a [`JOINED`] one, a name begins or ends: a space parts them.
fn folded(text: &str) -> String {
    let latin = |c: char| c.is_ascii_alphanumeric();
    let joined = |c: char| !c.is_ascii() && JOINED.is_match(c.encode_utf8(&mut [0; 4]));
    let mut plain = String::with_capacity(text.len());
    let mut before = ' ';
    let mut rest = text.nfkc().peekable();
    while let Some(c) = rest.next() {
        if latin(before) && joined(c) || joined(before) && latin(c) {
            plain.push(' ');
        }
        let ends = |after: char| joined(after) || after.is_whitespace();
        let dot = c == '\u{3002}'
            && !joined(before)
            && rest.peek().is_some_and(|&after| !ends(after));
        plain.push(if dot { '.' } else { c });
        before = c;
    }
    plain
}

/// Why a text stays. It repeats nothing of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum Stays {
    /// It is empty, or longer than a text that leaves may be.
    #[error("the text is empty or longer than {MOST} characters")]
    Length,
    /// It holds what looks like a credential.
    #[error("the text holds what looks like a credential")]
    Secret,
    /// It holds a link of its own; links stand beside the text.
    #[error("the text holds a link")]
    Link,
    /// It names a page of one of our own sites, shown or not.
    #[error(
        "the text names a page of our own site, of which the address alone may leave"
    )]
    Page,
    /// It names an address, a host, a handle, a key or a hash that no look-up showed.
    #[error(
        "the text names an address, a host, a handle, a key or a hash that no look-up showed"
    )]
    Unshown,
}

/// A text that may leave. Only [`Leaving::of`] and the program's own words make one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leaving {
    layout: Layout,
    proofs: Vec<Proof>,
}

impl Leaving {
    /// `text` with the `proofs` of it, where nothing in it has to stay. What it names has to stand in `looked_up`, what
    /// the look-ups found: neither what somebody wrote in a chat nor a look-up that found nothing shows a name. The
    /// text leaves without the characters that a reader does not see, which could part a word, and its Markdown as the
    /// look of the words: both the text as written and what its reader sees are judged, since a mark parts a word too. The
    /// address of one of `sites` leaves in it, shown or not, and no page of one does.
    pub fn of<'s>(
        text: &str,
        proofs: Vec<Proof>,
        looked_up: impl IntoIterator<Item = &'s str>,
        sites: &OwnSites,
        approvals: &Approvals,
    ) -> Result<Leaving, Stays> {
        let text = text.shown();
        let text = text.trim();
        if text.is_empty() || text.chars().count() > MOST {
            return Err(Stays::Length);
        }
        let layout = Layout::from(text);
        let seen = layout.to_string();
        if seen.is_empty() {
            return Err(Stays::Length);
        }
        // Before the folding: a letter that only folds to one of theirs makes another address.
        let rest = [text, &seen].map(|text| sites.taken_out(text));
        let plain = [folded(&rest[0]), folded(&rest[1])];
        if rest
            .iter()
            .chain(&plain)
            .any(|text| approvals.note_secret(text).is_some())
        {
            return Err(Stays::Secret);
        }
        if Layout::holds_a_link(text) || plain.iter().any(|plain| LINK.is_match(plain)) {
            return Err(Stays::Link);
        }
        if [text, &seen]
            .iter()
            .any(|text| sites.have_a_page_in(&folded(text)))
        {
            return Err(Stays::Page);
        }
        let known: BTreeSet<String> = looked_up
            .into_iter()
            .flat_map(|found| Leaving::named(&folded(found)))
            .collect();
        let is_shown = |plain: &String| Leaving::named(plain).is_subset(&known);
        match plain.iter().all(is_shown) {
            true => Ok(Leaving { layout, proofs }),
            false => Err(Stays::Unshown),
        }
    }

    /// What `text`, a folded one, names, in lowercase: a host with a path both alone and with it. A long word counts
    /// where it holds a digit and a letter.
    fn named(text: &str) -> BTreeSet<String> {
        let word = |name: &&str| {
            let (digit, letter) = (
                |c: char| c.is_ascii_digit(),
                |c: char| c.is_ascii_alphabetic(),
            );
            !name.chars().all(|c| digit(c) || letter(c))
                || name.contains(digit) && name.contains(letter)
        };
        let hosts = HOST
            .captures_iter(text)
            .flat_map(|host| [host.get(0), host.get(1)])
            .flatten();
        NAMES
            .iter()
            .flat_map(|names| names.find_iter(text))
            .chain(hosts)
            .map(|name| Leaving::bare(text, name))
            .filter(word)
            .map(str::to_lowercase)
            .collect()
    }

    /// `name`, found in `text`, without the marks of a sentence behind it and the `_` that stand on both sides of it. A
    /// `_` behind it alone is its own: anybody can take the name `@shop_` beside `@shop`.
    fn bare<'t>(text: &str, name: Match<'t>) -> &'t str {
        let whole = name
            .as_str()
            .trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '"', '*', '~', '/']);
        let inner = whole.trim_start_matches('_');
        let ahead = &text[..name.start()];
        let opening =
            ahead.len() - ahead.trim_end_matches('_').len() + whole.len() - inner.len();
        let closing = inner.len() - inner.trim_end_matches('_').len();
        match opening.min(closing) {
            0 => whole,
            pairs => &inner[..inner.len() - pairs],
        }
    }

    /// It, with what is `told` of the files below it.
    pub fn and(mut self, told: FilesTold<'_>) -> Leaving {
        self.layout.push(told.to_string());
        self
    }

    /// The text as its reader sees it.
    pub fn text(&self) -> String {
        self.layout.to_string()
    }

    /// Its paragraphs and lists.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The places that prove it, each to be shown as a link of its own.
    pub fn proofs(&self) -> &[Proof] {
        &self.proofs
    }
}

impl From<&'static str> for Leaving {
    /// The program's own words.
    fn from(text: &'static str) -> Leaving {
        Leaving {
            layout: Layout::from(text),
            proofs: Vec::new(),
        }
    }
}
