//! A press as the daemon takes it: from the owner's browser alone, which proves itself with a pass that nobody else
//! holds. It is answered as soon as it is written down, and its act starts on a thread of its own.

use std::sync::Arc;
use std::thread;

use co_core::daemon::{Route, Serves};
use co_core::{At, Refusal, Way};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::judged::Judges;
use super::{Begun, NotPressed, Pressing};
use crate::button::list::{NotNow, PressedList};
use crate::button::{Mark, Sent, Stand};
use crate::door::{Browser, Pass, SignInError, SignIns, Through};
use crate::msg::buttons::KeptButtons;
use crate::word::{Came, WordMail, Worded};

/// What the owner's browser sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FromBrowser {
    /// The pass it presses with.
    pub pass: Pass,
    /// What the owner did.
    pub sent: Sent,
}

/// What a press became by the time it is answered. No two shapes share a field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Became {
    /// Where the one button stands.
    One(Stand),
    /// How far the list came.
    List(PressedList),
    /// What the owner's word became. A press that is not taken is [`Worded::Refused`] too.
    Word(Worded),
    /// Things go from the disk.
    Freeing {
        /// When that began.
        freeing: At,
    },
}

/// The owner presses a button or several, says how a list goes on, or says a word; none for a pass that no browser holds.
pub struct PressRoute;

impl Route for PressRoute {
    const NAME: &'static str = "press.send";
    type Ask = Through<FromBrowser>;
    type Answer = Option<Became>;
}

/// What deletes from the machine's disk.
pub trait FreesDisk: Send + Sync {
    /// Begins to delete what the owner read under `marks`, and answers when it began. While one run goes on, that one
    /// answers.
    fn free(&self, marks: &[Mark]) -> Result<At, Refusal>;
}

/// The presses of the browsers that signed in.
#[derive(Clone)]
pub struct Presses {
    /// Who may press; nobody where the settings give the page no sign-in, and then each list waits.
    pub door: Option<Arc<SignIns>>,
    /// What a press does.
    pub pressing: Pressing,
    /// Where each button stands between two presses.
    pub buttons: Arc<KeptButtons>,
    /// Where the owner's words go.
    pub words: Arc<WordMail>,
    /// What deletes from the disk.
    pub disk: Arc<dyn FreesDisk>,
    /// What judges each answer before it leaves.
    pub judges: Judges,
}

/// Why a press has no answer.
#[derive(Debug, Error)]
pub enum Unanswered {
    /// The door does not say whose press it is.
    #[error(transparent)]
    Door(#[from] SignInError),
    /// It was taken, and where it stands names what the page never shows.
    #[error("the press was taken, and its answer holds what the page does not show")]
    Unshown,
}

impl Presses {
    /// Goes on with what came from the page: sends each word that has no message yet, reads again what became of each
    /// press that more is to come of, then runs each list as far as that lets it go, one beside the other.
    pub fn tend(&self) {
        if let Err(error) = self.words.deliver() {
            tracing::error!(%error, "a word of the owner's waits: it did not go out as a message");
        }
        self.pressing.read_again();
        for kept in self.pressing.open_lists() {
            self.run(None, Some(kept.list.list));
        }
    }

    /// Whether an item of list `list` may start: its browser is signed in. Where that ended since it pressed, its lists
    /// end.
    fn may_run(&self, list: u32) -> bool {
        let (Some(kept), Some(door)) = (self.pressing.list(list), &self.door) else {
            return false;
        };
        match door.holds(&kept.browser) {
            Ok(true) => true,
            Ok(false) if list == 0 => {
                self.pressing.end_lists_of(|browser| *browser == kept.browser);
                false
            }
            Ok(false) => true,
            Err(error) => {
                tracing::error!(%error, "a list waits: nobody can tell whether its browser is signed in");
                false
            }
        }
    }

    /// Writes down what `sent` of `browser`, which came by `way`, asks for and starts it.
    fn take(&self, way: Way, browser: &Browser, sent: &Sent) -> Result<Became, NotPressed> {
        let (begun, list) = match sent {
            Sent::Ask { word, files } => return Ok(Became::Word(self.words.ask(word, files))),
            Sent::Word(form) => {
                let came = Came {
                    browser: &browser.name.to_string(),
                    way,
                };
                return Ok(Became::Word(self.words.say(came, form)));
            }
            Sent::FreeDisk { marks } => {
                return Ok(match self.disk.free(marks) {
                    Ok(freeing) => Became::Freeing { freeing },
                    Err(why) => Became::Word(Worded::Refused(why.to_string())),
                });
            }
            Sent::Press(press) => {
                let begun = self.pressing.press(press, &browser.name.to_string())?;
                let stand = begun.stand();
                self.run(Some(begun), None);
                return Ok(Became::One(stand));
            }
            Sent::GoOn { list, press } => (Some(self.pressing.go_on(*list, press, browser)?), *list),
            Sent::PressList(press) => (None, self.pressing.press_list(press, browser)?),
            Sent::Skip { list, item } => {
                self.pressing.skip(*list, *item)?;
                (None, *list)
            }
            Sent::End { list } => {
                self.pressing.end_list(*list)?;
                (None, *list)
            }
        };
        let kept = self.pressing.list(list);
        self.run(begun, Some(list));
        Ok(Became::List(kept.ok_or(NotNow::Ended)?.list))
    }

    /// Starts `begun`, then runs list `list`, on a thread of its own.
    fn run(&self, begun: Option<Begun>, list: Option<u32>) {
        let presses = self.clone();
        let run = move || {
            if let Some(begun) = begun {
                begun.finish();
            }
            if let Some(list) = list {
                presses.pressing.run_list(list, || presses.may_run(list));
            }
        };
        if let Err(error) = thread::Builder::new().name("press".to_owned()).spawn(run) {
            // The next look at what became of it says that it did not start.
            tracing::error!(%error, "a press was written down and not started");
        }
    }
}

/// Any peer of the socket may ask: the pass says whose press it is.
impl Serves for Presses {
    type Route = PressRoute;
    type Error = Unanswered;

    fn serve(&self, Through { way, ask }: Through<FromBrowser>) -> Result<Option<Became>, Unanswered> {
        let FromBrowser { pass, sent } = ask;
        let Some(door) = &self.door else { return Ok(None) };
        let Some(browser) = door.press(way, &pass)? else {
            return Ok(None);
        };
        let became = self.take(way, &browser, &sent).unwrap_or_else(|why| {
            self.buttons.refused(&sent.items());
            Became::Word(Worded::Refused(self.pressing.told(&why)))
        });
        let shown = self.judges.now(&self.pressing.room).passes(became);
        shown.map(Some).ok_or(Unanswered::Unshown)
    }
}
