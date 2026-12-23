//! A press as the daemon takes it: from the owner's browser alone, which proves itself with a pass that nobody else
//! holds. It is answered as soon as it is written down, and its act starts on a thread of its own.

use std::sync::Arc;
use std::thread;

use co_core::daemon::{Route, Serves};
use co_core::{At, Refusal, Way};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::{Begun, NotPressed, Pressing};
use crate::answer::{Answer, Asking};
use crate::button::list::{PressedList, ReadyList};
use crate::button::{Mark, Sent, Stand};
use crate::door::{Browser, BrowserIn, BrowserLabel, Door, DoorError, Pass, PutOutRoute};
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
    /// What the owner's word became, or why nothing goes from the disk.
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
    type Ask = FromBrowser;
    type Answer = Option<Became>;
}

/// What the owner reads before one press on the buttons of these items, in this order.
pub struct ReadListRoute;

impl Route for ReadListRoute {
    const NAME: &'static str = "press.ask";
    type Ask = Vec<u32>;
    type Answer = ReadyList;
    const WRITES: bool = false;
}

/// Why a press of the owner's browser is not taken.
#[derive(Debug, Error)]
pub enum NotTaken {
    /// The door does not say whose the pass is.
    #[error(transparent)]
    Door(#[from] DoorError),
    /// Nothing starts.
    #[error(transparent)]
    Press(#[from] NotPressed),
}

/// What deletes from the machine's disk.
pub trait FreesDisk: Send + Sync {
    /// Begins to delete what the owner read under `marks`, and answers when it began. While one run goes on, that one
    /// answers.
    fn free(&self, marks: &[Mark]) -> Result<At, Refusal>;
}

/// The presses of the browsers that the door let in.
#[derive(Clone)]
pub struct Presses {
    /// Who may press.
    pub door: Arc<Door>,
    /// What a press does.
    pub pressing: Pressing,
    /// Where each button stands between two presses.
    pub buttons: Arc<KeptButtons>,
    /// Where the owner's words go.
    pub words: Arc<WordMail>,
    /// What deletes from the disk.
    pub disk: Arc<dyn FreesDisk>,
}

impl Presses {
    /// Goes on with what came from the page: sends each word that has no message yet, reads again what became of each
    /// press that more is to come of, then runs the list as far as that lets it go.
    pub fn tend(&self) {
        if let Err(error) = self.words.deliver() {
            tracing::error!(%error, "a word of the owner's waits: it did not go out as a message");
        }
        self.pressing.read_again();
        self.run_list();
    }

    /// Runs the list, or ends that of a browser that was taken out since it pressed.
    fn run_list(&self) {
        let Some(kept) = self.pressing.list() else { return };
        match self.door.holds(&kept.browser) {
            Ok(true) => {}
            Ok(false) => self.pressing.end_list_of(|browser| *browser == kept.browser),
            Err(error) => return tracing::error!(%error, "a list waits: nobody can tell whether its browser is let in"),
        }
        self.pressing.run_list();
    }

    /// Writes down what `sent` asks for and starts it.
    fn take(&self, FromBrowser { pass, sent }: &FromBrowser) -> Result<Option<Became>, NotTaken> {
        let Some(browser) = self.door.press(pass)? else {
            return Ok(None);
        };
        let begun = match sent {
            Sent::Ask { word } => return Ok(Some(Became::Word(self.words.ask(word)))),
            Sent::Word(form) => {
                let came = Came {
                    browser: &browser.name.to_string(),
                    way: Way::Inside,
                };
                return Ok(Some(Became::Word(self.words.say(came, form))));
            }
            Sent::FreeDisk { marks } => {
                return Ok(Some(match self.disk.free(marks) {
                    Ok(freeing) => Became::Freeing { freeing },
                    Err(why) => Became::Word(Worded::Refused(why.to_string())),
                }));
            }
            Sent::Press(press) => {
                let begun = self.pressing.press(press, &browser.name.to_string())?;
                let stand = begun.stand();
                self.run(Some(begun));
                return Ok(Some(Became::One(stand)));
            }
            Sent::GoOn { list, press } => Some(self.pressing.go_on(*list, press, &browser)?),
            Sent::PressList(press) => {
                self.pressing.press_list(press, &browser)?;
                None
            }
            Sent::Skip { list, item } => {
                self.pressing.skip(*list, *item)?;
                None
            }
            Sent::End { list } => {
                self.pressing.end_list(*list)?;
                None
            }
        };
        let list = self.pressing.list().map(|kept| Became::List(kept.list));
        self.run(begun);
        Ok(list)
    }

    /// Starts `begun`, then runs the list, on a thread of its own.
    fn run(&self, begun: Option<Begun>) {
        let presses = self.clone();
        let run = move || {
            if let Some(begun) = begun {
                begun.finish();
            }
            presses.run_list();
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
    type Error = NotTaken;

    fn serve(&self, ask: FromBrowser) -> Result<Option<Became>, NotTaken> {
        // The door says nothing of a button.
        self.take(&ask).inspect_err(|error| match error {
            NotTaken::Press(_) => self.buttons.refused(ask.sent.items()),
            NotTaken::Door(_) => {}
        })
    }
}

/// [`Pressing::read_list`], for any peer of the socket: it starts nothing.
pub struct ReadsList(pub Pressing);

impl Serves for ReadsList {
    type Route = ReadListRoute;
    type Error = NotPressed;

    fn serve(&self, items: Vec<u32>) -> Result<ReadyList, NotPressed> {
        self.0.read_list(&items)
    }
}

/// A browser that is taken out ends the list that it pressed.
impl Answer<PutOutRoute> for Presses {
    fn answer(&self, asking: &Asking, name: BrowserLabel) -> Result<BrowserIn, Refusal> {
        let out = self.door.put_out(asking, &name)?;
        self.pressing.end_list_of(|browser| *browser == Browser::from(&out));
        Ok(out)
    }
}
