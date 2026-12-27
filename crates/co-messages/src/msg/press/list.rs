//! A press on several buttons of the owner's list: written down as one, then run item by item, each through the same
//! steps as a press on its button alone.

use std::{
    collections::BTreeSet,
    iter,
};

use co_core::At;
use co_github::{
    Act,
    Before,
    Seen,
};

use super::{
    Begun,
    Held,
    NotPressed,
    Origin,
    Pressing,
};
use crate::{
    awaited::Item,
    button::{
        Grade,
        Mark,
        Press,
        Ready,
        Shown,
        Stand,
        fixed::Look,
        list::{
            ListPress,
            NotNow,
            Pick,
            PressedList,
        },
    },
    door::Browser,
    messages::{
        lists::{
            KeptList,
            ListLine,
        },
        mailroom::Mailroom,
        presses::PressedAct,
        record::Record,
    },
    queue::HeldPr,
};

/// A list before and after one of its steps. The step is written only while the log still holds the list as it was
/// before.
pub(crate) struct Moved {
    pub(crate) from: KeptList,
    pub(crate) to: KeptList,
}

impl Moved {
    /// Refused where the log holds another state of the list than the step began at.
    pub(crate) fn check(&self, mailroom: &Mailroom) -> Result<(), NotPressed> {
        match mailroom.list(self.from.list.list) {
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
    /// Checks a press on a list that the owner's browser sent, and writes it down. One item that takes no press, or whose
    /// button does something else than when it was read, refuses the whole list. Nothing of it is read from GitHub or
    /// started before [`Pressing::run_list`] with the list's number, which this gives: there each item is compared once
    /// more at its turn.
    pub fn press_list(
        &self,
        press: &ListPress,
        browser: &Browser,
        grade: Grade,
    ) -> Result<u32, NotPressed> {
        press.check()?;
        let at = self.now();
        let names = self.staff.reach();
        let staged = |mailroom: &Mailroom| {
            let (mut items, mut acts) = (Vec::new(), Vec::new());
            let mut by = BTreeSet::new();
            for Pick { item: n, mark } in &press.items {
                let item = Self::item(mailroom, *n)?;
                Self::takes_a_press(mailroom, &names, &item)?;
                if mailroom.lists().any(|kept| kept.list.holds(*n)) {
                    return Err(NotPressed::InList(*n));
                }
                let act = item.button.clone().ok_or(NotPressed::NoButton(*n))?;
                if Mark::of_button(&act, mailroom.press(*n).and_then(PressedAct::failed))?
                    != *mark
                {
                    return Err(NotPressed::Changed(*n));
                }
                acts.push(act);
                by.extend(mailroom.adder(*n).map(str::to_owned));
                items.push(item);
            }
            let n = mailroom.next_list();
            let kept = KeptList {
                list: PressedList::of(
                    n,
                    at,
                    press.items.iter().cloned().zip(acts.iter().cloned()),
                ),
                browser: browser.clone(),
                grade,
                went_on: None,
                by: by.into_iter().collect(),
                acts,
            };
            let head = format!(
                "The owner pressed these in {}, one after the other:",
                browser.name
            );
            let lines = items
                .iter()
                .map(|item| format!("item {}: {}", item.n, item.what));
            let text = iter::once(head).chain(lines).collect::<Vec<_>>().join("\n");
            let notices = Self::to_each(mailroom, &kept.by, &text, at);
            Ok((
                iter::once(Moved::line(kept, at)).chain(notices).collect(),
                n,
            ))
        };
        self.room
            .append(staged, |_, n| n)
            .map_err(|e| e.or(NotPressed::Unlogged))
    }

    /// Runs list `list` from the item whose turn it is, until one runs on, stops it or was the last. It is for every step
    /// that lets a list go on: its press, an end told of by [`Pressing::read_again`], a skip, the daemon's start. `may` is
    /// asked before each item and again once GitHub was read for it, and none starts once it says no.
    pub fn run_list(&self, list: u32, may: impl Fn() -> bool) {
        while let Some(begun) = self.next_of_list(list, &may) {
            begun.finish();
        }
    }

    /// The owner's press on the item that list `list` stopped at. After [`Begun::finish`] comes [`Pressing::run_list`].
    pub fn go_on(
        &self,
        list: u32,
        press: &Press,
        browser: &Browser,
        grade: Grade,
    ) -> Result<Begun, NotPressed> {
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
        let at = self.now();
        to.browser = browser.clone();
        to.went_on = Some(at);
        to.list.go_on(press, now, at)?;
        let ready = ready.ok_or(NotNow::Changed(n))?;
        let origin = Origin {
            browser,
            grade,
            moved: Some(Moved { from, to }),
            may: None,
        };
        self.begin(item, ready, origin, held)
    }

    /// Leaves the item that list `list` stopped at as it stands. [`Pressing::run_list`] goes on with the next.
    pub fn skip(&self, list: u32, item: u32) -> Result<(), NotPressed> {
        self.step_list(list, |kept, at| {
            kept.went_on = Some(at);
            kept.list.skip(item, at)
        })
    }

    /// Starts no more of list `list`; what runs goes on.
    pub fn end_list(&self, list: u32) -> Result<(), NotPressed> {
        self.step_list(list, |kept, at| kept.list.end(at))
    }

    /// Starts no more of each list that a browser pressed which `is` picks.
    pub(crate) fn end_lists_of(&self, is: impl Fn(&Browser) -> bool) {
        for kept in self
            .open_lists()
            .into_iter()
            .filter(|kept| is(&kept.browser))
        {
            match self.end_list(kept.list.list) {
                Ok(()) | Err(NotPressed::NotNow(NotNow::Ended)) => {}
                Err(error) => {
                    tracing::error!(%error, "the list of a browser whose sign-in ended goes on")
                }
            }
        }
    }

    /// Writes down a step of the owner's that starts nothing.
    fn step_list(
        &self,
        list: u32,
        step: impl FnOnce(&mut KeptList, At) -> Result<(), NotNow>,
    ) -> Result<(), NotPressed> {
        let at = self.now();
        let staged = |mailroom: &Mailroom| {
            let from = Self::numbered(mailroom, list)?;
            let mut to = from.clone();
            step(&mut to, at)?;
            Ok((Moved { from, to }.records(mailroom, at), ()))
        };
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(NotPressed::Unlogged))
    }

    /// The list `list`; one that is gone has ended.
    fn numbered(mailroom: &Mailroom, list: u32) -> Result<KeptList, NotPressed> {
        Ok(mailroom.list(list).cloned().ok_or(NotNow::Ended)?)
    }

    /// The list `list` as the log holds it.
    pub(crate) fn list(&self, list: u32) -> Option<KeptList> {
        self.room.read(|mailroom| mailroom.list(list).cloned())
    }

    /// The lists that have not ended.
    pub(crate) fn open_lists(&self) -> Vec<KeptList> {
        self.room.read(|mailroom| {
            let open = mailroom.lists().filter(|kept| !kept.list.is_ended());
            open.cloned().collect()
        })
    }

    /// The act of the next item of `list`, written down and not started yet; none once the list waits, stopped or ended, or
    /// `may` says no.
    fn next_of_list(&self, list: u32, may: &dyn Fn() -> bool) -> Option<Begun> {
        while may() {
            let waits = |kept: &KeptList| {
                Some(kept.list.turn()?.clone()).filter(|listed| listed.is_waiting())
            };
            let n = waits(&self.list(list)?)?.item;
            let held = self.busy.wait(n);
            // Another thread may have taken the turn meanwhile.
            let from = self.list(list)?;
            if waits(&from)?.item != n {
                continue;
            }
            match self.take_turn(from, n, held, may) {
                Ok(Some(begun)) => return Some(begun),
                Ok(None) | Err(NotPressed::ListMoved) => {}
                Err(error) => {
                    // The turn stays, and the next `run_list` takes it.
                    tracing::error!(item = n, %error, "the turn of a pressed list did not log");
                    return None;
                }
            }
        }
        None
    }

    /// Reads the item `n` anew at its turn in `from`: its act, written down, where its button still does what was pressed. None
    /// where it is done already or can't be started, which is written down. The read may take long, so `may` and the owner's
    /// stop of all work are asked once more after it; a `may` that says no leaves the turn as it is.
    fn take_turn(
        &self,
        from: KeptList,
        n: u32,
        held: Held,
        may: &dyn Fn() -> bool,
    ) -> Result<Option<Begun>, NotPressed> {
        let read_at = from.list.turn().map(|listed| listed.mark.clone());
        let item = self
            .may_start(&from)
            .and_then(|()| Ok(self.room.read(|mailroom| Self::item(mailroom, n))?));
        let (item, now) = match item {
            Ok(item) => {
                let now = self.at_its_turn(&item);
                (Some(item), now)
            }
            Err(gone) => (None, Self::stopped(&gone)),
        };
        let now = match (item, now) {
            (Some(item), Stand::Ready(ready))
                if Some(&ready.mark) == read_at.as_ref() =>
            {
                let mut to = from.clone();
                to.list.start(n, Stand::Ready(ready.clone()), self.now())?;
                let origin = Origin {
                    browser: &from.browser,
                    grade: from.grade,
                    moved: Some(Moved {
                        from: from.clone(),
                        to,
                    }),
                    may: Some(&|| match may() {
                        true => self.may_start(&from),
                        false => Err(NotPressed::ListMoved),
                    }),
                };
                match self.begin(item, ready, origin, held) {
                    Ok(begun) => return Ok(Some(begun)),
                    Err(why @ (NotPressed::ListMoved | NotPressed::Unlogged(_))) => {
                        return Err(why)
                    }
                    Err(why) => Self::stopped(&why),
                }
            }
            (
                _,
                now @ (Stand::Stopped { .. } | Stand::Held { .. } | Stand::Failed { .. }),
            ) => self.done_by_another(&from, n).unwrap_or(now),
            (_, now) => now,
        };
        let now = match self.secrets.secret(&serde_json::to_string(&now)?) {
            Some(_) => Self::stopped(
                &"what GitHub shows of it holds a credential, so its words are left out",
            ),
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

    /// Refuses the next item of `kept` where the owner stopped all work after he last let the list run, and where that
    /// can't be read. A list that he lets run while the stop stands goes on: his later word counts.
    fn may_start(&self, kept: &KeptList) -> Result<(), NotPressed> {
        match self.store.roster()?.was_held_since(kept.said_at()) {
            true => Err(NotPressed::AllStopped),
            false => Ok(()),
        }
    }

    /// Where the button of `item` stands at its turn: one whose last press failed is ready where it can be pressed again.
    fn at_its_turn(&self, item: &Item) -> Stand {
        match self.ready_or_not(item, |act| self.look(act)) {
            Ok(Some(Stand::Failed {
                next: Some(ready), ..
            })) => Stand::Ready(ready),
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

    /// The item `n` as done, where its merge happened at the commit and into the branch that were pressed.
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
            draft: false,
            pressed: true,
        };
        match self.acting.seen(&act, &before, None) {
            Seen::Done { link, .. } => Some(Stand::Done {
                at: self.now(),
                link: link.unwrap_or_else(|| act.page()),
            }),
            Seen::Runs { .. }
            | Seen::Waits { .. }
            | Seen::NotDone { .. }
            | Seen::Unknown { .. } => None,
        }
    }

    /// What a press on `item` does now, where GitHub lets it. The write of the press looks for holds and lists. A merge that
    /// GitHub says nothing of is taken as the page shows it then: its start waits for the answer.
    pub(crate) fn ready(&self, item: &Item) -> Result<Ready, NotPressed> {
        let n = item.n;
        let look = |act: &Act| match self.look(act) {
            Err(NotPressed::Unread(error)) if matches!(act, Act::Merge { .. }) => {
                tracing::warn!(item = n, %error, "a merge is pressed before anybody can tell how it stands");
                Ok(Look::Ready(Box::new(Shown::unread(act.clone()))))
            }
            look => look,
        };
        match self
            .ready_or_not(item, look)?
            .ok_or(NotPressed::NoButton(n))?
        {
            Stand::Ready(ready)
            | Stand::Failed {
                next: Some(ready), ..
            } => Ok(ready),
            Stand::Stopped { why } => Err(NotPressed::Stopped(n, why.join(" "))),
            Stand::Held { by, .. } => Err(NotPressed::OnHold(n, HeldPr::closes(&by))),
            Stand::Failed {
                why, next: None, ..
            } => Err(NotPressed::Stopped(n, why)),
            Stand::Listed { .. } => Err(NotPressed::InList(n)),
            Stand::Pressed { .. } | Stand::Done { .. } | Stand::Unanswered { .. } => {
                Err(NotPressed::Already(n))
            }
        }
    }
}
