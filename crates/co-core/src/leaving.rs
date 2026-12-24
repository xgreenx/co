//! A text that may leave the company: one that its check has read, with the places that prove it beside it.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::LazyLock;

use regex::Regex;
use thiserror::Error;

use crate::config::Approvals;
use crate::line::shown;
use crate::pattern;
use crate::sha::Sha;
use crate::subject::{PullRequestRef, Repo};

/// The most characters of a text that leaves.
const MOST: usize = 3_000;

/// What finds somebody or something outside: a mail address, a handle after its `@`, a host, an address of a machine,
/// and a hash, a key or a wallet after its `0x` or without one. An `@` and a dot have wide forms too. The last three
/// start wherever they stand: a `_` or a letter before them hides nothing.
static NAMES: [LazyLock<Regex>; 6] = [
    pattern!(r"[\w.+-]+[@\u{FF20}][\w-]+(?:\.[\w-]+)+"),
    pattern!(r"[@\u{FF20}]\s?\w[\w.-]*"),
    pattern!(r"\b[\w-]+(?:[.\u{3002}\u{FF0E}\u{FF61}][\w-]+)*[.\u{3002}\u{FF0E}\u{FF61}]\p{L}[\w-]+\b"),
    pattern!(
        r"(?i)\d{1,3}(?:\.\d{1,3}){3}|(?:\b|_)[0-9a-f]{1,4}(?:(?::[0-9a-f]{1,4}){3,7}|(?::[0-9a-f]{1,4})*::[0-9a-f:]*)"
    ),
    pattern!(r"(?i)0x[0-9a-f]{4,}"),
    pattern!(r"[A-Za-z0-9]{16,}"),
];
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
            Proof::File { repo, at, path, line } => {
                write!(f, "https://github.com/{repo}/blob/{at}/")?;
                for byte in path.bytes() {
                    match byte {
                        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                            write!(f, "{}", char::from(byte))?;
                        }
                        other => write!(f, "%{other:02X}")?,
                    }
                }
                write!(f, "#L{line}")
            }
            Proof::Request(request) => write!(f, "{request}"),
            Proof::Page(name) => f.write_str(name),
        }
    }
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
    /// It names an address, a host, a handle, a key or a hash that no look-up showed.
    #[error("the text names an address, a host, a handle, a key or a hash that no look-up showed")]
    Unshown,
}

/// A text that may leave. Only [`Leaving::of`] and the program's own words make one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leaving {
    text: String,
    proofs: Vec<Proof>,
}

impl Leaving {
    /// `text` with the `proofs` of it, where nothing in it has to stay. What it names has to stand in `looked_up`, the
    /// answers of the look-ups: what somebody wrote in a chat shows nothing. It leaves without the characters that a
    /// reader does not see, which could part a word.
    pub fn of<'s>(
        text: &str,
        proofs: Vec<Proof>,
        looked_up: impl IntoIterator<Item = &'s str>,
        approvals: &Approvals,
    ) -> Result<Leaving, Stays> {
        let text = shown(text);
        let text = text.trim();
        if text.is_empty() || text.chars().count() > MOST {
            return Err(Stays::Length);
        }
        if approvals.note_secret(text).is_some() {
            return Err(Stays::Secret);
        }
        if LINK.is_match(text) {
            return Err(Stays::Link);
        }
        let known: BTreeSet<String> = looked_up.into_iter().flat_map(Leaving::named).collect();
        match Leaving::named(text).all(|name| known.contains(&name)) {
            true => Ok(Leaving {
                text: text.to_owned(),
                proofs,
            }),
            false => Err(Stays::Unshown),
        }
    }

    /// What `text` names, in lowercase. A long word counts where it holds a digit and a letter.
    fn named(text: &str) -> impl Iterator<Item = String> {
        let word = |name: &str| {
            let (digit, letter) = (|c: char| c.is_ascii_digit(), |c: char| c.is_ascii_alphabetic());
            !name.chars().all(|c| digit(c) || letter(c)) || name.contains(digit) && name.contains(letter)
        };
        NAMES
            .iter()
            .flat_map(move |names| names.find_iter(text))
            .map(|name| name.as_str().trim_matches(['.', '-', '_']))
            .filter(move |name| word(name))
            .map(str::to_lowercase)
    }

    /// The text.
    pub fn text(&self) -> &str {
        &self.text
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
            text: text.to_owned(),
            proofs: Vec::new(),
        }
    }
}
