//! A press on several buttons of the owner's list: written down as one, then run item by item, each through the same
//! steps as a press on its button alone.

use std::collections::BTreeSet;
use std::iter;

use co_core::At;
use co_github::{Act, Before, Seen};
use co_store::roster::Roster;

use super::{Begun, Held, NotPressed, Origin, Pressing};
use crate::awaited::Item;
use crate::button::list::{Chosen, ListPress, ListShown, MOST, NoList, NotNow, PressedList, ReadyList};
use crate::button::{Press, Ready, Stand};
use crate::door::Browser;
use crate::messages::lists::{KeptList, ListLine};
use crate::messages::mailroom::Mailroom;
use crate::messages::record::Record;

/// A list before and after one of its steps. The step is written only while the log still holds the list as it was
/// before.
pub(crate) struct Moved {
    pub(crate) from: KeptList,
    pub(crate) to: KeptList,
}

impl Moved {
    /// Refused where the log holds another state of the list than the step began at.
    pub(crate) fn check(&self, mailroom: &Mailroom) -> Result<(), NotPressed> {
        match mailroom.list() {
            Some(kept) if *kept == self.from => Ok(()),
            Some(_) | None => Err(NotPressed::ListMoved),
        }
    }

    /// The step's line, and what the list's managers are told of it.
    pub(crate) fn records(self, mailroom: &Mailroom, at: At) -> Vec<Record> {
        let Moved { from, to } = self;
        let notices = match to.told(&from) {
            Some(text) => Pressing::to_each(mailroom, &to.by, &text, at),
            None => Vec::new(),
        };
        iter::once(Self::line(to, at)).chain(notices).collect()
    }

    fn line(kept: KeptList, at: At) -> Record {
        Record::PressedList(ListLine {
            n: kept.list.list,
            at,
            kept: Some(kept),
        })
    }
}

impl Pressing {
    /// What the owner reads before pressing the items `numbers` in this order. Refused where one of them takes no press.
    pub fn read_list(&self, numbers: &[u32]) -> Result<ReadyList, NotPressed> {
        self.choose(numbers).map(|(ready, _)| ready)
    }

    /// Checks a press on a list that the owner's browser sent, and writes it down. Nothing starts before
    /// [`Pressing::run_list`].
    pub fn press_list(&self, press: &ListPress, browser: &Browser) -> Result<(), NotPressed> {
        let (ready, items) = self.choose(&press.items)?;
        if ready.mark != press.mark {
            return Err(NotPressed::ListChanged);
        }
        let at = self.now();
        let staged = |mailroom: &Mailroom| {
            if mailroom.list().is_some_and(|kept| !kept.list.is_ended()) {
                return Err(NotPressed::ListRuns);
            }
            let mut by = BTreeSet::new();
            for item in &items {
                Self::takes_a_press(mailroom, item)?;
                by.extend(mailroom.adder(item.n).map(str::to_owned));
            }
            let kept = KeptList {
                list: PressedList::of(mailroom.next_list(), at, &ready.shown)?,
                browser: browser.clone(),
                by: by.into_iter().collect(),
                acts: items.iter().filter_map(|item| item.button.clone()).collect(),
            };
            let head = format!("The owner pressed these in {}, one after the other:", browser.name);
            let lines = items.iter().map(|item| format!("item {}: {}", item.n, item.what));
            let text = iter::once(head).chain(lines).collect::<Vec<_>>().join("\n");
            let notices = Self::to_each(mailroom, &kept.by, &text, at);
            Ok((iter::once(Moved::line(kept, at)).chain(notices).collect(), ()))
        };
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(NotPressed::Unlogged))
    }

    /// Runs the list from the item whose turn it is, until one runs on, stops it or was the last. It is for every step
    /// that lets a list go on: its press, an end told of by [`Pressing::read_again`], a skip, the daemon's start.
    pub fn run_list(&self) {
        while let Some(begun) = self.next_of_list() {
            begun.finish();
        }
    }

    /// The owner's press on the item that list `list` stopped at. After [`Begun::finish`] comes [`Pressing::run_list`].
    pub fn go_on(&self, list: u32, press: &Press, browser: &Browser) -> Result<Begun, NotPressed> {
        let n = press.item;
        let held = self.busy.hold(n).ok_or(NotPressed::Already(n))?;
        let from = self.room.read(|mailroom| Self::numbered(mailroom, list))?;
        let item = self.room.read(|mailroom| Self::item(mailroom, n))?;
        let now = self.at_its_turn(&item);
        let ready = match &now {
            Stand::Ready(ready) => Some(ready.clone()),
            _ => None,
        };
        let mut to = from.clone();
        to.browser = browser.clone();
        to.list.go_on(press, now, self.now())?;
        let ready = ready.ok_or(NotNow::Changed(n))?;
        let origin = Origin {
            browser: &browser.name.to_string(),
            moved: Some(Moved { from, to }),
        };
        self.begin(item, ready, origin, held)
    }

    /// Leaves the item that list `list` stopped at as it stands. [`Pressing::run_list`] goes on with the next.
    pub fn skip(&self, list: u32, item: u32) -> Result<(), NotPressed> {
        self.step_list(list, |pressed, at| pressed.skip(item, at))
    }

    /// Starts no more of list `list`; what runs goes on.
    pub fn end_list(&self, list: u32) -> Result<(), NotPressed> {
        self.step_list(list, PressedList::end)
    }

    /// Starts no more of the list where `is` picks the browser that pressed it.
    pub(crate) fn end_list_of(&self, is: impl FnOnce(&Browser) -> bool) {
        let Some(kept) = self.list().filter(|kept| !kept.list.is_ended() && is(&kept.browser)) else {
            return;
        };
        match self.end_list(kept.list.list) {
            Ok(()) | Err(NotPressed::NotNow(NotNow::Ended)) => {}
            Err(error) => tracing::error!(%error, "the list of a browser that was taken out goes on"),
        }
    }

    /// Writes down a step of the owner's that starts nothing.
    fn step_list(
        &self,
        list: u32,
        step: impl FnOnce(&mut PressedList, At) -> Result<(), NotNow>,
    ) -> Result<(), NotPressed> {
        let at = self.now();
        let staged = |mailroom: &Mailroom| {
            let from = Self::numbered(mailroom, list)?;
            let mut to = from.clone();
            step(&mut to.list, at)?;
            Ok((Moved { from, to }.records(mailroom, at), ()))
        };
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(NotPressed::Unlogged))
    }

    /// What the owner reads of the items `numbers`, and the items.
    fn choose(&self, numbers: &[u32]) -> Result<(ReadyList, Vec<Item>), NotPressed> {
        if numbers.len() > MOST {
            return Err(NoList::Many(numbers.len()).into());
        }
        let items = self.room.read(|mailroom| {
            let items = numbers.iter().map(|n| Self::item(mailroom, *n));
            items.collect::<Result<Vec<_>, _>>()
        })?;
        let mut chosen = Vec::with_capacity(items.len());
        for item in &items {
            chosen.push(Chosen {
                item: item.n,
                shown: *self.ready(item)?.shown,
            });
        }
        let shown = ListShown::of(chosen)?;
        let mark = shown.mark()?;
        Ok((ReadyList { shown, mark }, items))
    }

    /// The list `list`, which a page may still show after another one was pressed.
    fn numbered(mailroom: &Mailroom, list: u32) -> Result<KeptList, NotPressed> {
        let kept = mailroom.list().filter(|kept| kept.list.list == list);
        Ok(kept.cloned().ok_or(NotNow::Ended)?)
    }

    pub(crate) fn list(&self) -> Option<KeptList> {
        self.room.read(|mailroom| mailroom.list().cloned())
    }

    /// The next item's act, written down and not started yet; none once the list waits, stopped or ended.
    fn next_of_list(&self) -> Option<Begun> {
        loop {
            let waits = |kept: &KeptList| Some(kept.list.turn()?.clone()).filter(|listed| listed.is_waiting());
            let n = waits(&self.list()?)?.item;
            let held = self.busy.wait(n);
            // Another thread may have taken the turn meanwhile.
            let from = self.list()?;
            if waits(&from)?.item != n {
                continue;
            }
            match self.take_turn(from, n, held) {
                Ok(Some(begun)) => return Some(begun),
                Ok(None) | Err(NotPressed::ListMoved) => {}
                Err(error) => {
                    // The turn stays, and the next `run_list` takes it.
                    tracing::error!(item = n, %error, "the turn of a pressed list did not log");
                    return None;
                }
            }
        }
    }

    /// Reads the item `n` anew at its turn in `from`: its act, written down, where it is still what the owner read. None
    /// where it is done already or can't be started, which is written down.
    fn take_turn(&self, from: KeptList, n: u32, held: Held) -> Result<Option<Begun>, NotPressed> {
        let read_at = from.list.turn().map(|listed| listed.mark.clone());
        let (item, now) = match self.room.read(|mailroom| Self::item(mailroom, n)) {
            Ok(item) => {
                let now = match self.may_start() {
                    Ok(()) => self.at_its_turn(&item),
                    Err(why) => Self::stopped(&why),
                };
                (Some(item), now)
            }
            Err(gone) => (None, Self::stopped(&gone)),
        };
        let now = match (item, now) {
            (Some(item), Stand::Ready(ready)) if Some(&ready.mark) == read_at.as_ref() => {
                let mut to = from.clone();
                to.list.start(n, Stand::Ready(ready.clone()), self.now())?;
                let origin = Origin {
                    browser: &from.browser.name.to_string(),
                    moved: Some(Moved { from: from.clone(), to }),
                };
                match self.begin(item, ready, origin, held) {
                    Ok(begun) => return Ok(Some(begun)),
                    Err(why @ (NotPressed::ListMoved | NotPressed::Unlogged(_))) => return Err(why),
                    Err(why) => Self::stopped(&why),
                }
            }
            (_, now @ (Stand::Stopped { .. } | Stand::Failed { .. })) => self.done_by_another(&from, n).unwrap_or(now),
            (_, now) => now,
        };
        let now = match self.secrets.secret(&serde_json::to_string(&now)?) {
            Some(_) => Self::stopped(&"what GitHub shows of it holds a credential, so its words are left out"),
            None => now,
        };
        let mut to = from.clone();
        let at = self.now();
        to.list.start(n, now, at)?;
        let staged = |mailroom: &Mailroom| {
            let moved = Moved { from, to };
            moved.check(mailroom)?;
            Ok((moved.records(mailroom, at), ()))
        };
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(NotPressed::Unlogged))?;
        Ok(None)
    }

    /// Refuses while the owner has stopped all work, and where that can't be read.
    fn may_start(&self) -> Result<(), NotPressed> {
        match Roster::of(&self.store)?.hold {
            Some(_) => Err(NotPressed::AllStopped),
            None => Ok(()),
        }
    }

    /// Where the button of `item` stands at its turn: one whose last press failed is ready where it can be pressed again.
    fn at_its_turn(&self, item: &Item) -> Stand {
        self.looks.forget();
        match self.ready_or_not(item) {
            Ok(Some(Stand::Failed { next: Some(ready), .. })) => Stand::Ready(ready),
            Ok(Some(stand)) => stand,
            Ok(None) => Self::stopped(&NotPressed::NoButton(item.n)),
            Err(why) => Self::stopped(&why),
        }
    }

    fn stopped(why: &impl ToString) -> Stand {
        Stand::Stopped {
            why: vec![why.to_string()],
        }
    }

    /// The item `n` as done, where its merge happened at the commit and into the branch the owner read.
    fn done_by_another(&self, from: &KeptList, n: u32) -> Option<Stand> {
        let act = from.act(n)?.steps().pop()?;
        let Act::Merge { base, .. } = &act else {
            return None;
        };
        let before = Before {
            at: from.list.at,
            by: None,
            program: false,
            newest: None,
            approvals: Vec::new(),
            base: Some(base.clone()),
        };
        match self.acting.seen(&act, &before, None) {
            Seen::Done { link, .. } => Some(Stand::Done {
                at: self.now(),
                link: link.unwrap_or_else(|| act.page()),
            }),
            Seen::Runs { .. } | Seen::NotDone { .. } | Seen::Unknown { .. } => None,
        }
    }

    /// What a press on `item` does now, where it takes one.
    pub(crate) fn ready(&self, item: &Item) -> Result<Ready, NotPressed> {
        let n = item.n;
        match self.stand(item)?.ok_or(NotPressed::NoButton(n))? {
            Stand::Ready(ready) | Stand::Failed { next: Some(ready), .. } => Ok(ready),
            Stand::Stopped { why } => Err(NotPressed::Stopped(n, why.join(" "))),
            Stand::Failed { why, next: None, .. } => Err(NotPressed::Stopped(n, why)),
            Stand::Listed { .. } => Err(NotPressed::InList(n)),
            Stand::Pressed { .. } | Stand::Done { .. } | Stand::Unanswered { .. } => Err(NotPressed::Already(n)),
        }
    }
}
