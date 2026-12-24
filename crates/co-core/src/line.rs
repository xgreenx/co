//! A text of the company's records as the owner's page shows it.

use std::fmt::{self, Write as _};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::config::PageScreen;
use crate::pattern;
use crate::subject::Repo;
use crate::text::LONGEST_TEXT;

/// One line that the page may show: at most [`LONGEST_TEXT`] characters, none of them a control or a mark that turns
/// or hides text. [`Line::of`] alone judges a text; over the socket a line keeps its shape, and is not judged again.
/// Markup stays in it as text, for the page to escape.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// A text off the socket, which is a line only in the shape [`Line::of`] writes.
#[derive(Deserialize)]
struct Received(String);

/// A text that is no line as [`Line::of`] writes one.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not one plain line of 1 to {LONGEST_TEXT} characters")]
struct LineError;

impl Line {
    /// `text` as one line, cut where it is longer; held where the page may not show it. It is judged without the marks
    /// a reader does not see and before the cut, so neither hides what it holds from `screen`. `repos` are
    /// those of the task whose record holds the text.
    pub fn of(text: &str, screen: &PageScreen, repos: &[Repo]) -> Result<Line, Held> {
        if let Some(held) = screen.held(text, repos) {
            return Err(held);
        }
        let text = plain(text);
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
    pub fn whole(text: &str, screen: &PageScreen, repos: &[Repo]) -> Result<Vec<Line>, Held> {
        if let Some(held) = screen.held(text, repos) {
            return Err(held);
        }
        let mut lines = Vec::new();
        for line in text.lines().map(plain) {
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
        let shaped = !text.is_empty() && text.chars().count() <= LONGEST_TEXT && plain(&text) == text;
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

/// A text with each character a reader does not see written out by its number, `⟨U+202E⟩`: a line break and a tab stay.
#[derive(Clone, Copy, Debug)]
pub struct WrittenOut<'a>(pub &'a str);

impl fmt::Display for WrittenOut<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .chars()
            .try_for_each(|c| match unseen(c) && !matches!(c, '\n' | '\t') {
                true => write!(f, "⟨U+{:04X}⟩", u32::from(c)),
                false => f.write_char(c),
            })
    }
}

/// `text` on one line, with one space for each run of white space and nothing a reader does not see.
fn plain(text: &str) -> String {
    Unseen::Dropped.read(text)
}

/// `text` with its line breaks and tabs, without every other character a reader does not see.
pub(crate) fn shown(text: &str) -> String {
    let text = COMMAND.replace_all(text, "");
    text.chars()
        .filter(|c| matches!(c, '\n' | '\t') || !unseen(*c))
        .collect()
}

/// The ways a judge reads `text`: without what a reader does not see, and with a space where that stood, since a mark
/// may split a name as well as stand against it.
pub(crate) fn readings(text: &str) -> impl Iterator<Item = String> {
    [Unseen::Dropped, Unseen::Space]
        .into_iter()
        .map(move |unseen| unseen.read(text))
}

/// A terminal's command, whole: a colour, a move of the cursor, a window's title.
static COMMAND: LazyLock<Regex> = pattern!(r"(?:\x1b\[|\x{9b})[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)");

/// What becomes of the characters a reader does not see.
#[derive(Clone, Copy)]
enum Unseen {
    /// They go, and their neighbours join.
    Dropped,
    /// They part their neighbours.
    Space,
}

impl Unseen {
    /// `text` on one line, with one space for each run of white space.
    fn read(self, text: &str) -> String {
        let text = COMMAND.replace_all(text, "\0");
        let mut line = String::with_capacity(text.len());
        let mut gap = false;
        for c in text.chars() {
            if c.is_whitespace() || (unseen(c) && matches!(self, Unseen::Space)) {
                gap = !line.is_empty();
            } else if !unseen(c) {
                if gap {
                    line.push(' ');
                    gap = false;
                }
                line.push(c);
            }
        }
        line
    }
}

/// A character that shows nothing itself: a control, a joiner, a filler, or a mark that turns the text around it.
fn unseen(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{17b4}'
                | '\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}
