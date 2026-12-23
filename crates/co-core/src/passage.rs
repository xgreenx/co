//! A longer text of the company's records as the owner's page shows it, with its lines.

use serde::{Deserialize, Serialize};

use crate::config::PageScreen;
use crate::line::{Held, shown};
use crate::subject::Repo;

/// A text the page may show whole, its line breaks and indents kept, with no mark in it that turns or hides text.
/// [`Passage::of`] alone judges a text; over the socket a passage keeps its shape, and is not judged again. Markup
/// stays in it as text, for the page to escape.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Received", into = "String")]
pub struct Passage(String);

/// A text off the socket, which is a passage only in the shape [`Passage::of`] writes.
#[derive(Deserialize)]
struct Received(String);

/// A text that is no passage as [`Passage::of`] writes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a text with a control or a mark that no reader sees")]
struct PassageError;

impl Passage {
    /// `text` whole; held where the page may not show it. It is judged together with the headings it stands under,
    /// `above`, over all its lines at once: a name broken over two of them is a name.
    pub fn of(text: &str, above: &[&str], screen: &PageScreen, repos: &[Repo]) -> Result<Passage, Held> {
        if screen.names(above.iter().copied().chain([text]), repos) {
            return Err(Held::Unnamed);
        }
        if let Some(held) = screen.held(text, repos) {
            return Err(held);
        }
        Ok(Passage(shown(text)))
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<Received> for Passage {
    type Error = PassageError;

    fn try_from(Received(text): Received) -> Result<Passage, PassageError> {
        (shown(&text) == text).then_some(Passage(text)).ok_or(PassageError)
    }
}

impl From<Passage> for String {
    fn from(passage: Passage) -> String {
        passage.0
    }
}
