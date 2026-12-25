//! Where an item's button stands, as the page shows it.

use std::slice;

use co_core::{At, Repo};
use co_messages::button::{Act, LastFailure, Mark, Ready, Shown, Stand};
use co_shown::{Held, Line};
use serde::{Deserialize, Serialize};

use crate::reader::Reader;

/// Where a button stands, as the page shows [`Stand`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum WaitingStand {
    /// It can be pressed.
    Ready(WaitingPress),
    /// It can't be pressed.
    Stopped {
        /// Why not, one reason each.
        why: Vec<Line>,
    },
    /// Members hold what it merges: it can be pressed once the last hold is lifted.
    Held {
        /// Each hold.
        by: Vec<WaitingHolder>,
        /// What else keeps it from being pressed, one reason each.
        why: Vec<Line>,
        /// How its last press failed; none where none did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failed: Option<WaitingFailure>,
    },
    /// What it merges conflicts with its base: it can be pressed once the conflict is mended.
    Conflict {
        /// The member who mends it.
        by: Line,
        /// What else is known to keep it from being pressed, one reason each.
        why: Vec<Line>,
        /// How its last press failed; none where none did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failed: Option<WaitingFailure>,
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
        /// What it waits for before it goes on; none for one that runs.
        #[serde(skip_serializing_if = "Option::is_none")]
        waits: Option<Line>,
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
    /// What is good to know before.
    pub notes: Vec<Line>,
    /// Whether a press takes the owner's passkey where it comes over the internet.
    pub passkey: bool,
    /// When its last press failed; none where none did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<At>,
}

/// One part of what a press does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingFact {
    /// What it is.
    pub name: Line,
    /// It.
    pub text: Line,
}

/// A member's hold on what a button merges.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingHolder {
    /// The pull request held, where the button's own joins it; none for the button's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<Line>,
    /// Who holds it.
    pub by: Line,
    /// Since when.
    pub since: At,
    /// Why, in the member's words.
    pub reason: Vec<Line>,
}

/// How the last press of a button failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingFailure {
    /// When.
    pub at: At,
    /// What GitHub answered.
    pub why: Line,
    /// The page on GitHub that shows it, where there is one.
    pub link: Option<Line>,
}

/// What the owner reads in place of a press of which a part may not leave.
const HELD: &str = "A part of what it does is not shown here: do it on GitHub.";
/// What stands in place of a text that may not leave.
const ELSEWHERE: &str = "A text stands here that is not shown: read it on GitHub.";
const GITHUB: &str = "https://github.com/";

impl Reader {
    /// Where the button of `act` stands as the page shows it, a bare `#7` being a pull request of one of `repos`. Held
    /// where a text names what the page never shows; any other text that may not leave has words in its place.
    pub(crate) fn stand(&self, stand: &Stand, act: &Act, repos: &[Repo]) -> Result<WaitingStand, Held> {
        let line = |text: &str| Line::of(text, &self.screen, repos);
        let page = |link: &str| match line(link) {
            Err(held) if held != Held::Unnamed => line(&format!("{GITHUB}{}", act.repo())),
            shown => shown,
        };
        let link = |link: &Option<String>| link.as_deref().map(page).transpose();
        let answered = |why: &str| match line(why) {
            Err(held) if held != Held::Unnamed => self.unshown(repos),
            shown => shown,
        };
        let last = |last: &LastFailure| {
            Ok::<_, Held>(WaitingFailure {
                at: last.at,
                why: answered(&last.why)?,
                link: link(&last.link)?,
            })
        };
        Ok(match stand {
            Stand::Ready(ready) => match self.press(ready, repos) {
                Ok(press) => WaitingStand::Ready(press),
                Err(Held::Unnamed) => return Err(Held::Unnamed),
                Err(_) => WaitingStand::Stopped { why: vec![line(HELD)?] },
            },
            Stand::Stopped { why } => WaitingStand::Stopped {
                why: self.each(why, repos)?,
            },
            Stand::Held { by, why, failed } => {
                let holds = by.iter().map(|hold| {
                    let part = (act.pr() != Some(&hold.pr)).then(|| page(&hold.pr.to_string()));
                    Ok(WaitingHolder {
                        part: part.transpose()?,
                        by: line(&hold.by)?,
                        since: hold.at,
                        reason: self.each(slice::from_ref(&hold.reason), repos)?,
                    })
                });
                WaitingStand::Held {
                    by: holds.collect::<Result<_, Held>>()?,
                    why: self.each(why, repos)?,
                    failed: failed.as_ref().map(last).transpose()?,
                }
            }
            Stand::Conflict { by, why, failed } => WaitingStand::Conflict {
                by: line(by)?,
                why: self.each(why, repos)?,
                failed: failed.as_ref().map(last).transpose()?,
            },
            Stand::Listed { list } => WaitingStand::Listed { list: *list },
            Stand::Pressed { at, link: page, waits } => WaitingStand::Pressed {
                at: *at,
                link: link(page)?,
                waits: waits.as_ref().map(|waits| line(waits)).transpose()?,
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
                let why = answered(why)?;
                let (why, next) = match next.as_ref().map(|next| self.press(next, repos)).transpose() {
                    Ok(next) => (why, next),
                    Err(Held::Unnamed) => return Err(Held::Unnamed),
                    Err(_) => (line(&format!("{HELD} {why}"))?, None),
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
    fn press(&self, ready: &Ready, repos: &[Repo]) -> Result<WaitingPress, Held> {
        let line = |text: &str| Line::of(text, &self.screen, repos);
        let Shown {
            words,
            facts: parts,
            notes,
            // Its parts are among the facts.
            act: _,
            passkey,
            failed,
        } = &*ready.shown;
        let mut facts = Vec::new();
        for part in parts {
            let mut names = Line::whole(&part.name, &self.screen, repos)?;
            let name = match names.len() {
                1 => names.remove(0),
                _ => {
                    let name = line("A long name")?;
                    facts.extend(names.into_iter().map(|text| WaitingFact {
                        name: name.clone(),
                        text,
                    }));
                    line("What has it")?
                }
            };
            let mut texts = Line::whole(&part.text, &self.screen, repos)?;
            if texts.is_empty() {
                texts.push(line("empty")?);
            }
            facts.extend(texts.into_iter().map(|text| WaitingFact {
                name: name.clone(),
                text,
            }));
        }
        Ok(WaitingPress {
            shown: WaitingShown {
                words: line(words)?,
                facts,
                notes: self.each(notes, repos)?,
                passkey: *passkey,
                failed: *failed,
            },
            mark: ready.mark.clone(),
        })
    }

    /// Each of `texts` whole, with words in the place of a line that may not leave.
    fn each(&self, texts: &[String], repos: &[Repo]) -> Result<Vec<Line>, Held> {
        let mut lines = Vec::new();
        for text in texts {
            match Line::whole(text, &self.screen, repos) {
                Ok(whole) => lines.extend(whole),
                Err(Held::Unnamed) => return Err(Held::Unnamed),
                // The lines beside the one that gives a credential away may hold the rest of it.
                Err(Held::Secret) => lines.push(self.unshown(repos)?),
                Err(_) => {
                    for line in text.lines() {
                        match Line::whole(line, &self.screen, repos) {
                            Ok(whole) => lines.extend(whole),
                            Err(_) => lines.push(self.unshown(repos)?),
                        }
                    }
                }
            }
        }
        Ok(lines)
    }

    /// What stands in the place of a text that may not leave.
    fn unshown(&self, repos: &[Repo]) -> Result<Line, Held> {
        Line::of(ELSEWHERE, &self.screen, repos)
    }
}
