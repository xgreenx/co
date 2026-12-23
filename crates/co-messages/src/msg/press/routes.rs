//! A press as the daemon takes it: from the owner's browser alone, which proves itself with a pass that nobody else
//! holds. It is answered as soon as it is written down, and its act starts on a thread of its own.

use std::sync::Arc;
use std::thread;

use co_core::Refusal;
use co_core::daemon::{Route, Serves};
use serde::{Deserialize, Serialize};

use super::{Begun, NotPressed, Pressing};
use crate::answer::{Answer, Asking};
use crate::button::list::PressedList;
use crate::button::{Sent, Stand};
use crate::door::{Browser, BrowserIn, BrowserLabel, Door, DoorError, Pass, PutOutRoute};

/// What the owner's browser sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FromBrowser {
    /// The pass it presses with.
    pub pass: Pass,
    /// What the owner did.
    pub sent: Sent,
}

/// What a press became by the time it is answered. The shapes share no field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Became {
    /// Where the one button stands.
    One(Stand),
    /// How far the list came.
    List(PressedList),
    /// It was not taken, and nothing starts.
    Not {
        /// Why, for the owner to read.
        refused: String,
    },
}

/// The owner presses a button or several, or says how a list goes on; none for a pass that no browser holds.
pub struct PressRoute;

impl Route for PressRoute {
    const NAME: &'static str = "press.send";
    type Ask = FromBrowser;
    type Answer = Option<Became>;
}

/// The presses of the browsers that the door let in.
#[derive(Clone)]
pub struct Presses {
    /// Who may press.
    pub door: Arc<Door>,
    /// What a press does.
    pub pressing: Pressing,
}

impl Presses {
    /// Goes on with what was pressed: reads again what became of each press that more is to come of, then runs each list
    /// as far as that lets it go, one beside the other.
    pub fn tend(&self) {
        self.pressing.read_again();
        for kept in self.pressing.open_lists() {
            self.run(None, Some(kept.list.list));
        }
    }

    /// Runs list `list`, or ends that of a browser that was taken out since it pressed.
    fn run_list(&self, list: u32) {
        let Some(kept) = self.pressing.list(list) else { return };
        match self.door.holds(&kept.browser) {
            Ok(true) => {}
            Ok(false) => self.pressing.end_lists_of(|browser| *browser == kept.browser),
            Err(error) => return tracing::error!(%error, "a list waits: nobody can tell whether its browser is let in"),
        }
        self.pressing.run_list(list);
    }

    /// Writes down what `sent` of `browser` asks for and starts it; none for a list that is gone by the answer.
    fn take(&self, browser: &Browser, sent: &Sent) -> Result<Option<Became>, NotPressed> {
        let (begun, list) = match sent {
            Sent::Press(press) => {
                let begun = self.pressing.press(press, &browser.name.to_string())?;
                let stand = begun.stand();
                self.run(Some(begun), None);
                return Ok(Some(Became::One(stand)));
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
        let became = self.pressing.list(list).map(|kept| Became::List(kept.list));
        self.run(begun, Some(list));
        Ok(became)
    }

    /// Starts `begun`, then runs list `list`, on a thread of its own.
    fn run(&self, begun: Option<Begun>, list: Option<u32>) {
        let presses = self.clone();
        let run = move || {
            if let Some(begun) = begun {
                begun.finish();
            }
            if let Some(list) = list {
                presses.run_list(list);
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
    type Error = DoorError;

    fn serve(&self, FromBrowser { pass, sent }: FromBrowser) -> Result<Option<Became>, DoorError> {
        let Some(browser) = self.door.press(&pass)? else {
            return Ok(None);
        };
        Ok(self.take(&browser, &sent).unwrap_or_else(|why| {
            Some(Became::Not {
                refused: self.pressing.told(&why),
            })
        }))
    }
}

/// A browser that is taken out ends the lists that it pressed.
impl Answer<PutOutRoute> for Presses {
    fn answer(&self, asking: &Asking, name: BrowserLabel) -> Result<BrowserIn, Refusal> {
        let out = self.door.put_out(asking, &name)?;
        self.pressing.end_lists_of(|browser| *browser == Browser::from(&out));
        Ok(out)
    }
}
