//! The buttons of the owner's list that were pressed, as the log holds them: which step of each was started, and what
//! became of it.

use std::collections::BTreeMap;

use co_core::At;
use co_github::{
    Act,
    Seen,
};

use crate::{
    button::{
        Ready,
        Stand,
        list::News,
    },
    messages::record::{
        PressSeen,
        Pressed,
    },
};

/// The last press of an item's button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PressedAct {
    /// When its first step was written down.
    pub since: At,
    /// The manager who added its item, by its address: they are told of its end though the item is off the list by then.
    pub by: Option<String>,
    /// The step written down last.
    pub step: Pressed,
    /// What became of that step, as read last; none until it was read.
    pub seen: Option<PressSeen>,
}

impl PressedAct {
    /// The act of the step written down last; none for one this co does not know.
    pub fn act(&self) -> Option<Act> {
        self.steps().into_iter().nth(self.step.step)
    }

    /// Whether another step comes after the one written down last.
    pub(crate) fn goes_on(&self) -> bool {
        self.step.step + 1 < self.steps().len()
    }

    /// Whether more is to come of it, so that its item takes no press.
    pub fn is_open(&self) -> bool {
        match self.seen.as_ref().map(|read| &read.seen) {
            None
            | Some(
                Seen::Runs { .. }
                | Seen::Waits { .. }
                | Seen::Unknown { until: Some(_), .. },
            ) => true,
            Some(Seen::Done { .. }) => self.goes_on(),
            Some(Seen::NotDone { .. } | Seen::Unknown { until: None, .. }) => false,
        }
    }

    /// Whether it waits for what holds it back.
    pub(crate) fn waits(&self) -> bool {
        matches!(
            self.seen.as_ref().map(|read| &read.seen),
            Some(Seen::Waits { .. })
        )
    }

    /// Whether its last step did not happen, so that its item takes another press.
    pub(crate) fn is_failed(&self) -> bool {
        matches!(
            self.seen.as_ref().map(|read| &read.seen),
            Some(Seen::NotDone { .. })
        )
    }

    /// Whether all of it is done.
    pub(crate) fn is_done(&self) -> bool {
        matches!(
            self.seen.as_ref().map(|read| &read.seen),
            Some(Seen::Done { .. })
        ) && !self.goes_on()
    }

    /// The run its step started, where one was seen.
    pub fn run(&self) -> Option<&str> {
        match &self.seen.as_ref()?.seen {
            Seen::Runs { link, .. } => Some(link),
            Seen::Done { .. }
            | Seen::Waits { .. }
            | Seen::NotDone { .. }
            | Seen::Unknown { .. } => None,
        }
    }

    /// Where the button stands with it; `next` is what a press would do now, for one that failed.
    pub fn stand(&self, next: Option<Ready>) -> Stand {
        let page = || self.act().map(|act| act.page()).unwrap_or_default();
        let Some(PressSeen { at, seen, .. }) = &self.seen else {
            return Stand::Pressed {
                at: self.since,
                link: None,
                waits: None,
            };
        };
        match seen {
            Seen::Done { link, .. } if !self.goes_on() => Stand::Done {
                at: *at,
                link: link.clone().unwrap_or_else(page),
            },
            Seen::Done { link, .. } => Stand::Pressed {
                at: self.since,
                link: link.clone(),
                waits: None,
            },
            Seen::Runs { link, .. } => Stand::Pressed {
                at: self.since,
                link: Some(link.clone()),
                waits: None,
            },
            Seen::Waits { why, .. } => Stand::Pressed {
                at: self.since,
                link: Some(page()),
                waits: Some(self.failure(why)),
            },
            Seen::NotDone { why } => Stand::Failed {
                at: *at,
                why: self.failure(why),
                link: Some(page()),
                next,
            },
            Seen::Unknown { .. } => Stand::Unanswered {
                at: self.since,
                link: page(),
            },
        }
    }

    /// What a list hears of it: none while its step has no answer, or another step comes.
    pub(crate) fn news(&self) -> Option<News> {
        let page = || self.act().map(|act| act.page()).unwrap_or_default();
        Some(match &self.seen.as_ref()?.seen {
            Seen::Done { .. } if self.goes_on() => return None,
            Seen::Done { link, .. } => News::Done {
                link: link.clone().unwrap_or_else(page),
            },
            Seen::Runs { link, waits: false } => News::Runs { link: link.clone() },
            Seen::Runs { link, waits: true } => News::Waits { link: link.clone() },
            Seen::Waits { .. } => News::Waits { link: page() },
            Seen::NotDone { why } => News::Failed {
                why: self.failure(why),
                link: Some(page()),
                next: None,
            },
            Seen::Unknown { until: Some(_), .. } => return None,
            Seen::Unknown { until: None, .. } => News::Unanswered { link: page() },
        })
    }

    /// When it failed; none for one that did not.
    pub(crate) fn failed(&self) -> Option<At> {
        self.seen
            .as_ref()
            .filter(|_| self.is_failed())
            .map(|read| read.at)
    }

    /// `why` its last step failed, with what an earlier one did: an approval stands though its merge failed.
    pub(crate) fn failure(&self, why: &str) -> String {
        match self.step.step {
            0 => why.to_owned(),
            _ => format!("You approved it. {why}"),
        }
    }

    /// Why it ended once the owner took it back: an approval that was given stays.
    pub(crate) fn taken_back(&self) -> &'static str {
        match self.step.step {
            0 => "It was taken back.",
            _ => "The merge is cancelled; your approval stays on GitHub.",
        }
    }

    /// Its act's steps, in order.
    fn steps(&self) -> Vec<Act> {
        let Pressed { button, head, .. } = &self.step;
        let act = match (button, head) {
            (Some(button), Some(head)) => &button.at(head),
            (Some(button), None) => button,
            (None, _) => return Vec::new(),
        };
        act.steps()
    }
}

/// The last press of each item, as long as it says something of the item or more is to come of it.
#[derive(Debug, Default)]
pub(crate) struct Presses(BTreeMap<u32, PressedAct>);

impl Presses {
    /// The last press of `item`.
    pub(crate) fn of(&self, item: u32) -> Option<&PressedAct> {
        self.0.get(&item)
    }

    /// Those that more is to come of, by their items' numbers.
    pub(crate) fn open(&self) -> impl Iterator<Item = &PressedAct> {
        self.0.values().filter(|press| press.is_open())
    }

    /// Folds in a step of an item that `by` added: the first of a press replaces the press before, and one that waited
    /// goes on.
    pub(crate) fn started(&mut self, step: &Pressed, by: Option<&str>) {
        let earlier = self
            .0
            .remove(&step.n)
            .filter(|press| step.step > 0 || press.waits());
        let (since, by) = match earlier {
            Some(press) => (press.since, press.by),
            None => (step.at, by.map(str::to_owned)),
        };
        let press = PressedAct {
            since,
            by,
            step: step.clone(),
            seen: None,
        };
        self.0.insert(step.n, press);
    }

    /// Folds in what became of a step, and gives its press.
    pub(crate) fn seen(&mut self, read: &PressSeen) -> Option<&PressedAct> {
        let press = self.0.get_mut(&read.n)?;
        press.seen = Some(read.clone());
        Some(press)
    }

    /// Forgets the press of an item that left the list, unless more is to come of it.
    pub(crate) fn left(&mut self, item: u32) {
        if self.of(item).is_some_and(|press| !press.is_open()) {
            self.0.remove(&item);
        }
    }

    /// Forgets the failed press of an item that was written anew. One whose end nobody can tell stays with its item: the
    /// act may have run, and a new item is the way to another press.
    pub(crate) fn edited(&mut self, item: u32) {
        if self.of(item).is_some_and(PressedAct::is_failed) {
            self.0.remove(&item);
        }
    }
}
