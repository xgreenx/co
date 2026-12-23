//! Where an item's button stands, as the page shows it.

use co_core::{At, Held, Line, Repo};
use co_messages::button::{Act, Mark, Ready, Shown, Stand};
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

impl Unshown {
    /// What the owner reads in place of the press; none where its item stays out whole.
    fn said(self) -> Result<&'static str, Held> {
        match self {
            Unshown::Held(Held::Unnamed) => Err(Held::Unnamed),
            Unshown::Held(_) => Ok(HELD),
            Unshown::Long => Ok(LONG),
        }
    }
}

/// What the owner reads in place of a press whose words do not fit.
const LONG: &str = "Its words are too long to show here whole: do it on GitHub.";
/// What the owner reads in place of a press of which a part may not leave.
const HELD: &str = "A part of what it does is not shown here: do it on GitHub.";
/// What stands in place of a text that may not leave.
const ELSEWHERE: &str = "A text stands here that is not shown: read it on GitHub.";
const GITHUB: &str = "https://github.com/";

impl Reader {
    /// Where the button of `act` stands as the page shows it, a bare `#7` being a pull request of one of `repos`. Held
    /// where a text names what the page never shows; any other text that may not leave has words in its place.
    pub(super) fn stand(&self, stand: &LastStand, act: &Act, repos: &[Repo]) -> Result<WaitingStand, Held> {
        let line = |text: &str| Line::of(text, &self.screen, repos);
        let page = |link: &str| match line(link) {
            Err(held) if held != Held::Unnamed => line(&format!("{GITHUB}{}", act.repo())),
            shown => shown,
        };
        let link = |link: &Option<String>| link.as_deref().map(page).transpose();
        let LastStand::Read(stand) = stand else {
            return Ok(WaitingStand::Unread);
        };
        Ok(match stand {
            Stand::Ready(ready) => match self.press(ready, repos) {
                Ok(press) => WaitingStand::Ready(press),
                Err(unshown) => WaitingStand::Stopped {
                    why: vec![line(unshown.said()?)?],
                },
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
                link: page(link)?,
            },
            Stand::Failed {
                at,
                why,
                link: page,
                next,
            } => {
                let why = match line(why) {
                    Err(held) if held != Held::Unnamed => self.elsewhere(repos)?,
                    shown => shown?,
                };
                let (why, next) = match next.as_ref().map(|next| self.press(next, repos)).transpose() {
                    Ok(next) => (why, next),
                    Err(unshown) => (line(&format!("{} {why}", unshown.said()?))?, None),
                };
                WaitingStand::Failed {
                    at: *at,
                    why,
                    link: link(page)?,
                    next,
                }
            }
            Stand::Unanswered { at, link } => WaitingStand::Unanswered {
                at: *at,
                link: page(link)?,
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
            let mut texts = Line::whole(&part.text, &self.screen, repos)?;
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
                notes: self.each(notes, repos)?,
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

    /// Each of `texts` whole, with words in the place of a line that may not leave.
    fn each(&self, texts: &[String], repos: &[Repo]) -> Result<Vec<Line>, Held> {
        let mut lines = Vec::new();
        for text in texts {
            match Line::whole(text, &self.screen, repos) {
                Ok(whole) => lines.extend(whole),
                Err(Held::Unnamed) => return Err(Held::Unnamed),
                // The lines beside the one that gives a credential away may hold the rest of it.
                Err(Held::Secret) => lines.push(self.elsewhere(repos)?),
                Err(_) => {
                    for line in text.lines() {
                        match Line::whole(line, &self.screen, repos) {
                            Ok(whole) => lines.extend(whole),
                            Err(_) => lines.push(self.elsewhere(repos)?),
                        }
                    }
                }
            }
        }
        Ok(lines)
    }

    /// What stands in the place of a text that may not leave.
    fn elsewhere(&self, repos: &[Repo]) -> Result<Line, Held> {
        Line::of(ELSEWHERE, &self.screen, repos)
    }
}
