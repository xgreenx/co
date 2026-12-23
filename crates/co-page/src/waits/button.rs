//! Where an item's button stands, as the page shows it.

use co_core::{At, Held, Line, Repo};
use co_messages::button::{Mark, Ready, Shown, Stand};
use co_messages::msg::buttons::LastStand;
use serde::{Deserialize, Serialize};

use crate::reader::Reader;

/// Where a button stands, as the page shows [`LastStand`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum WaitingStand {
    /// GitHub has not said yet, or not for long.
    Unread,
    /// It can be pressed.
    Ready(WaitingPress),
    /// It can't be pressed.
    Stopped {
        /// Why not, one reason each.
        why: Vec<Line>,
    },
    /// It was pressed in a list and waits for its turn there.
    Listed {
        /// The list's number.
        list: u32,
    },
    /// It was pressed, and its act runs.
    Pressed {
        /// When.
        at: At,
        /// The page on GitHub to follow it on, once there is one.
        link: Option<Line>,
    },
    /// Its act is done.
    Done {
        /// When.
        at: At,
        /// The page on GitHub that shows it.
        link: Line,
    },
    /// Its act failed.
    Failed {
        /// When.
        at: At,
        /// What GitHub answered.
        why: Line,
        /// The page on GitHub that shows it, where there is one.
        link: Option<Line>,
        /// What a press would do now; none where it can't be pressed again.
        next: Option<WaitingPress>,
    },
    /// It was pressed and nothing says what became of it.
    Unanswered {
        /// When it was pressed.
        at: At,
        /// The page on GitHub to look at.
        link: Line,
    },
}

/// What the owner can press now, no text of it shortened: the mark says that all of it was read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingPress {
    /// What the owner reads.
    pub shown: WaitingShown,
    /// The mark a press sends back.
    pub mark: Mark,
}

/// All the owner reads before a press.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingShown {
    /// The button's words.
    pub words: Line,
    /// Every part of what the press does. A long one goes on in the next of the same name.
    pub facts: Vec<WaitingFact>,
    /// What still has to be read.
    pub notes: Vec<Line>,
    /// The second question, where one press isn't enough.
    pub again: Option<Line>,
}

/// One part of what a press does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingFact {
    /// What it is.
    pub name: Line,
    /// It.
    pub text: Line,
}

/// Why what a press does is not shown.
enum Unshown {
    /// A text of it may not leave.
    Held(Held),
    /// A text that has one place on the page is too long for it.
    Long,
}

impl From<Held> for Unshown {
    fn from(held: Held) -> Unshown {
        Unshown::Held(held)
    }
}

/// What the owner reads in place of a press whose words do not fit.
const LONG: &str = "Its words are too long to show here whole: do it on GitHub.";

impl Reader {
    /// `stand` as the page shows it, a bare `#7` being a pull request of one of `repos`.
    pub(super) fn stand(&self, stand: &LastStand, repos: &[Repo]) -> Result<WaitingStand, Held> {
        let line = |text: &str| Line::of(text, &self.screen, repos);
        let link = |link: &Option<String>| link.as_deref().map(line).transpose();
        let LastStand::Read(stand) = stand else {
            return Ok(WaitingStand::Stopped { why: Vec::new() });
        };
        Ok(match stand {
            Stand::Ready(ready) => match self.press(ready, repos) {
                Ok(press) => WaitingStand::Ready(press),
                Err(Unshown::Long) => WaitingStand::Stopped { why: vec![line(LONG)?] },
                Err(Unshown::Held(held)) => return Err(held),
            },
            Stand::Stopped { why } => WaitingStand::Stopped {
                why: self.each(why, repos)?,
            },
            Stand::Listed { list } => WaitingStand::Listed { list: *list },
            Stand::Pressed { at, link: page } => WaitingStand::Pressed {
                at: *at,
                link: link(page)?,
            },
            Stand::Done { at, link } => WaitingStand::Done {
                at: *at,
                link: line(link)?,
            },
            Stand::Failed {
                at,
                why,
                link: page,
                next,
            } => WaitingStand::Failed {
                at: *at,
                why: line(why)?,
                link: link(page)?,
                next: match next.as_ref().map(|next| self.press(next, repos)).transpose() {
                    Ok(next) => next,
                    Err(Unshown::Long) => None,
                    Err(Unshown::Held(held)) => return Err(held),
                },
            },
            Stand::Unanswered { at, link } => WaitingStand::Unanswered {
                at: *at,
                link: line(link)?,
            },
        })
    }

    /// What a press on `ready` does, whole.
    fn press(&self, ready: &Ready, repos: &[Repo]) -> Result<WaitingPress, Unshown> {
        let Shown {
            words,
            facts: parts,
            notes,
            again,
            // Its parts are among the facts.
            act: _,
            item: _,
        } = &*ready.shown;
        let mut facts = Vec::new();
        for part in parts {
            let name = self.only(&part.name, repos)?;
            let mut texts = vec![Line::of(&part.text, &self.screen, repos)?];
            if texts.is_empty() {
                texts.push(self.only("empty", repos)?);
            }
            facts.extend(texts.into_iter().map(|text| WaitingFact {
                name: name.clone(),
                text,
            }));
        }
        Ok(WaitingPress {
            shown: WaitingShown {
                words: self.only(words, repos)?,
                facts,
                notes: self.each(&notes[..0], repos)?,
                again: again.as_deref().map(|again| self.only(again, repos)).transpose()?,
            },
            mark: ready.mark.clone(),
        })
    }

    /// `text`, which has one line on the page.
    fn only(&self, text: &str, repos: &[Repo]) -> Result<Line, Unshown> {
        let mut lines = Line::whole(text, &self.screen, repos)?.into_iter();
        match (lines.next(), lines.next()) {
            (Some(line), None) => Ok(line),
            _ => Err(Unshown::Long),
        }
    }

    /// Each of `texts` whole.
    fn each(&self, texts: &[String], repos: &[Repo]) -> Result<Vec<Line>, Held> {
        let mut lines = Vec::new();
        for text in texts {
            lines.extend(Line::whole(text, &self.screen, repos)?);
        }
        Ok(lines)
    }
}
