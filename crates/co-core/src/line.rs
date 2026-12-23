//! A text of the company's records as the owner's page shows it.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::config::PageScreen;
use crate::subject::Repo;
use crate::text::LONGEST_TEXT;

/// One line that the page may show: at most [`LONGEST_TEXT`] characters, none of them a control or a mark that turns
/// or hides text. [`Line::of`] alone judges a text; over the socket a line keeps its shape, and is not judged again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Line(String);

/// Why the page doesn't show a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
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
}

/// A text that is no line as [`Line::of`] writes one.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("not one plain line of 1 to {} characters", LONGEST_TEXT)]
pub struct LineError;

impl Line {
    /// `text` as one line, cut where it is longer; held where the page may not show it. The marks a reader does not see
    /// go first and the cut comes last, so neither hides a name or a credential from `screen`. `repos` are those of the
    /// task whose record holds the text.
    pub fn of(text: &str, screen: &PageScreen, repos: &[Repo]) -> Result<Line, Held> {
        let text = plain(text);
        if text.is_empty() {
            return Err(Held::Empty);
        }
        if screen.names([text.as_str()], repos) {
            return Err(Held::Unnamed);
        }
        if screen.secret(&text) {
            return Err(Held::Secret);
        }
        if text.chars().count() <= LONGEST_TEXT {
            return Ok(Line(text));
        }
        let kept: String = text.chars().take(LONGEST_TEXT - 1).collect();
        Ok(Line(format!("{}…", kept.trim_end())))
    }

    /// The line's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Line {
    type Error = LineError;

    fn try_from(text: String) -> Result<Line, LineError> {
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

/// `text` on one line, with one space for each run of white space and none of the characters a reader does not see.
pub(crate) fn plain(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    let mut gap = false;
    for c in text.chars() {
        if c.is_whitespace() {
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
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}
