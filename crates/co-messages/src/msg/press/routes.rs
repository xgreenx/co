//! A press as the daemon takes it: from the owner's browser alone, which proves itself with a pass that nobody else
//! holds. It is answered as soon as it is written down, and its act starts on a thread of its own.

use std::sync::Arc;
use std::thread;

use co_core::Refusal;
use co_core::daemon::{Route, Serves};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::{Begun, NotPressed, Pressing};
use crate::answer::{Answer, Asking};
use crate::button::list::{ListPress, PressedList, ReadyList};
use crate::button::{Press, Stand};
use crate::door::{Browser, BrowserIn, BrowserLabel, Door, DoorError, Pass, PutOutRoute};

/// What the owner's browser sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FromBrowser<T> {
    /// The pass it presses with.
    pub pass: Pass,
    /// What the owner did.
    pub sent: T,
}

/// What the owner does with a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "send", rename_all = "snake_case", deny_unknown_fields)]
pub enum ListStep {
    /// Presses several buttons at once.
    PressList(ListPress),
    /// Presses the item that a list stopped at, then runs the rest.
    GoOn {
        /// The list.
        list: u32,
        /// The press on the item.
        press: Press,
    },
    /// Leaves the item that a list stopped at, and runs the rest.
    Skip {
        /// The list.
        list: u32,
        /// The item.
        item: u32,
    },
    /// Starts no more of a list.
    End {
        /// The list.
        list: u32,
    },
}

/// The owner presses one button. The answer is where it stands then; none for a pass that no browser holds.
pub struct PressRoute;

impl Route for PressRoute {
    const NAME: &'static str = "press.send";
    type Ask = FromBrowser<Press>;
    type Answer = Option<Stand>;
}

/// The owner presses several buttons, or says how a list goes on. The answer is the list then; none for a pass that no
/// browser holds.
pub struct ListRoute;

impl Route for ListRoute {
    const NAME: &'static str = "press.list";
    type Ask = FromBrowser<ListStep>;
    type Answer = Option<PressedList>;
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

/// The presses of the browsers that the door let in.
#[derive(Clone)]
pub struct Presses {
    /// Who may press.
    pub door: Arc<Door>,
    /// What a press does.
    pub pressing: Pressing,
}

impl Presses {
    /// Goes on with what the last daemon left: it reads what became of each press, and runs the list on unless its
    /// browser was taken out.
    pub fn start(&self) {
        self.pressing
            .end_list_of(|browser| !self.door.holds(browser).unwrap_or(false));
        self.tend();
    }

    /// Reads again what became of the presses that more is to come of, then runs the list as far as that lets it go.
    pub fn tend(&self) {
        self.pressing.read_again();
        self.pressing.run_list();
    }

    fn press(&self, FromBrowser { pass, sent }: &FromBrowser<Press>) -> Result<Option<Stand>, NotTaken> {
        let Some(browser) = self.door.press(pass)? else {
            return Ok(None);
        };
        let begun = self.pressing.press(sent, &browser.name.to_string())?;
        let stand = begun.stand();
        self.run(Some(begun));
        Ok(Some(stand))
    }

    fn step(&self, FromBrowser { pass, sent }: &FromBrowser<ListStep>) -> Result<Option<PressedList>, NotTaken> {
        let Some(browser) = self.door.press(pass)? else {
            return Ok(None);
        };
        let begun = match sent {
            ListStep::PressList(press) => {
                self.pressing.press_list(press, &browser)?;
                None
            }
            ListStep::GoOn { list, press } => Some(self.pressing.go_on(*list, press, &browser)?),
            ListStep::Skip { list, item } => {
                self.pressing.skip(*list, *item)?;
                None
            }
            ListStep::End { list } => {
                self.pressing.end_list(*list)?;
                None
            }
        };
        let list = self.pressing.list().map(|kept| kept.list);
        self.run(begun);
        Ok(list)
    }

    /// Starts `begun`, then runs the list, on a thread of its own.
    fn run(&self, begun: Option<Begun>) {
        let pressing = self.pressing.clone();
        let run = move || {
            if let Some(begun) = begun {
                begun.finish();
            }
            pressing.run_list();
        };
        if let Err(error) = thread::Builder::new().name("press".to_owned()).spawn(run) {
            // The next look at what became of it says that it did not start.
            tracing::error!(%error, "a press was written down and not started");
        }
    }
}

/// [`Presses`] for a press on one button, from any peer of the socket: the pass says whose it is.
pub struct PressesOne(pub Presses);

impl Serves for PressesOne {
    type Route = PressRoute;
    type Error = NotTaken;

    fn serve(&self, ask: FromBrowser<Press>) -> Result<Option<Stand>, NotTaken> {
        self.0.press(&ask)
    }
}

/// [`Presses`] for a list, from any peer of the socket: the pass says whose it is.
pub struct PressesList(pub Presses);

impl Serves for PressesList {
    type Route = ListRoute;
    type Error = NotTaken;

    fn serve(&self, ask: FromBrowser<ListStep>) -> Result<Option<PressedList>, NotTaken> {
        self.0.step(&ask)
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
