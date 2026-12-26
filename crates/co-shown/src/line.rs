//! A text of the company's records as the owner's page shows it.

use std::fmt;

use co_core::{
    AsSeen,
    LONGEST_TEXT,
    Repo,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::page::PageScreen;

/// One line that the page may show: at most [`LONGEST_TEXT`] characters, none of them a control or a mark that turns
/// or hides text. [`Line::of`] alone judges a text; over the socket a line keeps its shape, and is not judged again.
/// Markup stays in it as text, for the page to escape.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "Received", into = "String")]
pub struct Line(String);

/// Why the page doesn't show a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, thiserror::Error)]
pub enum Held {
    /// It says nothing a reader sees.
    #[error("an empty text")]
    Empty,
    /// It names something the page never shows.
    #[error("a text that names what the page never shows")]
    Unnamed,
    /// It holds what looks like a credential.
    #[error("a text that holds a credential")]
    Secret,
    /// It holds a wallet's address or a transaction's hash.
    #[error("a text that holds a wallet's address or a transaction's hash")]
    Wallet,
    /// It holds a mail address.
    #[error("a text that holds a mail address")]
    Mail,
    /// It holds somebody's name on a platform.
    #[error("a text that holds somebody's name on a platform")]
    Handle,
    /// It holds an IP address of the open internet.
    #[error("a text that holds a public IP address")]
    Ip,
}

/// A text off the socket, which is a [`Line`] or a passage only in the shape its own `of` writes.
#[derive(Deserialize)]
pub(crate) struct Received(pub(crate) String);

/// A text that is no line as [`Line::of`] writes one.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not one plain line of 1 to {LONGEST_TEXT} characters")]
pub(crate) struct LineError;

impl Line {
    /// `text` as one line, cut where it is longer; held where the page may not show it. It is judged without the marks
    /// a reader does not see and before the cut, so neither hides what it holds from `screen`. `repos` are
    /// those of the task whose record holds the text.
    pub fn of(text: &str, screen: &PageScreen, repos: &[Repo]) -> Result<Line, Held> {
        if let Some(held) = screen.held(text, repos) {
            return Err(held);
        }
        let text = text.plain();
        if text.is_empty() {
            return Err(Held::Empty);
        }
        if text.chars().count() <= LONGEST_TEXT {
            return Ok(Line(text));
        }
        let kept: String = text.chars().take(LONGEST_TEXT - 1).collect();
        Ok(Line(format!("{}…", kept.trim_end())))
    }

    /// All of `text`, a line for each of its own; one too long goes on in the next. None for an empty text. It is for
    /// words the owner answers for, which are never shortened.
    pub fn whole(
        text: &str,
        screen: &PageScreen,
        repos: &[Repo],
    ) -> Result<Vec<Line>, Held> {
        if let Some(held) = screen.held(text, repos) {
            return Err(held);
        }
        let mut lines = Vec::new();
        for line in text.lines().map(AsSeen::plain) {
            let mut rest = line.as_str();
            while let Some((end, _)) = rest.char_indices().nth(LONGEST_TEXT) {
                let cut = rest[..end].rfind(' ').unwrap_or(end);
                let (line, next) = rest.split_at(cut);
                lines.push(Line(line.to_owned()));
                rest = next.trim_start();
            }
            if !rest.is_empty() {
                lines.push(Line(rest.to_owned()));
            }
        }
        Ok(lines)
    }

    /// The line's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<Received> for Line {
    type Error = LineError;

    fn try_from(Received(text): Received) -> Result<Line, LineError> {
        let shaped = !text.is_empty()
            && text.chars().count() <= LONGEST_TEXT
            && text.plain() == text;
        shaped.then_some(Line(text)).ok_or(LineError)
    }
}

impl From<Line> for String {
    fn from(line: Line) -> String {
        line.0
    }
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
