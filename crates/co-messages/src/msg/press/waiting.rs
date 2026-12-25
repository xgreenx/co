//! The presses that wait for what can pass. They live in this process alone: a line of the log starts no merge.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::{iter, thread};

use co_core::{Acts, At, Refusal, Sha, Whole as _};
use co_github::{Act, HeldBack, Seen};
use co_store::roster::Roster;
use jiff::{SignedDuration, Timestamp};

use crate::awaited::Item;
use crate::button::Stand;
use crate::door::Browser;
use crate::messages::mailroom::Mailroom;
use crate::messages::presses::PressedAct;
use crate::messages::record::{Pressed, Record};
use crate::msg::press::{Begun, Held, NotPressed, Pressing, Step};

/// How long a press waits at most.
const LONGEST: SignedDuration = SignedDuration::from_hours(7 * 24);

/// Whether a browser is still signed in.
pub(crate) type SignedIn<'a> = dyn Fn(&Browser) -> Result<bool, Refusal> + 'a;

/// The presses of this process that wait, by their items' numbers.
#[derive(Clone, Debug, Default)]
pub struct Waiting(Arc<Mutex<BTreeMap<u32, WaitingPress>>>);

/// A press that waits.
#[derive(Clone, Debug)]
pub(crate) struct WaitingPress {
    pub(crate) item: Item,
    pub(crate) browser: Browser,
    /// When the owner pressed.
    pub(crate) since: At,
    /// The step that did not start.
    pub(crate) step: Step,
    /// What held it back as it was tried last; none where nothing was read before that.
    pub(crate) tried: Option<HeldBack>,
}

impl Waiting {
    pub(crate) fn put(&self, press: WaitingPress) {
        self.0.lock().whole().insert(press.item.n, press);
    }

    pub(crate) fn take(&self, item: u32) -> Option<WaitingPress> {
        self.0.lock().whole().remove(&item)
    }
}

impl WaitingPress {
    /// It at `head`, from its first step on: an approval counts at its own commit alone.
    fn at(self, head: &Sha, acts: &Acts) -> WaitingPress {
        let button = self.item.button.as_ref().unwrap_or(&self.step.act);
        let first = button.at(head).steps().into_iter().next();
        let act = first.unwrap_or_else(|| self.step.act.at(head));
        let doer = acts.of_press(act.kind(), act.repo()).clone();
        let step = Step {
            nth: 0,
            act,
            doer,
            ..self.step
        };
        WaitingPress {
            step,
            tried: None,
            ..self
        }
    }

    /// Why it ends now though nothing of GitHub's ended it; none while it may go on, which it does no longer than its
    /// browser is `signed_in`.
    fn ends(&self, pressing: &Pressing, signed_in: &SignedIn<'_>) -> Result<Option<&'static str>, Refusal> {
        let waited = pressing.clock.now().duration_since(Timestamp::from(self.since));
        if waited >= LONGEST {
            return Ok(Some(
                "It couldn't merge for seven days, so we stopped trying. Press again.",
            ));
        }
        if !signed_in(&self.browser)? {
            return Ok(Some("You were signed out while it waited. Press again."));
        }
        let roster = Roster::of(&*pressing.store).map_err(Refusal::of)?;
        let stopped = roster.was_held_since(self.since);
        Ok(stopped.then_some("All work was stopped while it waited. Press again."))
    }
}

impl Pressing {
    /// Looks at `press`, whose `act` waits and whose item is `held`: starts it anew on a thread of its own once what it
    /// waits for has passed, and ends it where it can't be done any more.
    pub(crate) fn go_on_waiting(&self, press: &PressedAct, act: &Act, held: Held, signed_in: &SignedIn<'_>) {
        let n = press.step.n;
        let not_done = |why: &str| Seen::NotDone { why: why.to_owned() };
        let is_done = || match self.acting.seen(act, &press.step.before, None) {
            done @ Seen::Done { .. } => Some(done),
            _ => None,
        };
        let Some(waiting) = self.waiting.take(n) else {
            let ended = is_done().unwrap_or_else(|| not_done("`co` was restarted while it waited. Press again."));
            return self.tell(n, ended);
        };
        match waiting.ends(self, signed_in) {
            Ok(Some(why)) => return self.tell(n, not_done(why)),
            Ok(None) => {}
            Err(error) => {
                tracing::error!(item = n, %error, "a press waits on: nobody can tell whether it may go on");
                return self.waiting.put(waiting);
            }
        }
        let back = self.acting.waits(&waiting.step.act, &waiting.step.before);
        if let Some(back) = back.as_ref().filter(|back| !back.may_pass(waiting.tried.as_ref())) {
            if let Err(why) = self.room.read(|mailroom| Self::stays(mailroom, &waiting.item)) {
                return self.tell(n, not_done(&why.to_string()));
            }
            self.waiting.put(waiting);
            let last = press.seen.as_ref().map(|read| &read.seen);
            if !matches!(last, Some(Seen::Waits { on, .. }) if *on == back.on) {
                self.tell(n, back.seen());
            }
            return;
        }
        // An approval that is there already is no end: the merge comes after it.
        if let Some(done) = is_done().filter(|_| !press.goes_on()) {
            return self.tell(n, done);
        }
        let next = match self.looks.mended(&waiting.step.act) {
            Ok(None) => WaitingPress { tried: back, ..waiting },
            Ok(Some(head)) => waiting.at(&head, &self.acts),
            Err(error) => {
                tracing::warn!(item = n, %error, "a press waits on: nobody can tell what its pull request ends at");
                return self.waiting.put(waiting);
            }
        };
        match self.again(next, held) {
            Ok(begun) => {
                let run = thread::Builder::new().name("press".to_owned());
                if let Err(error) = run.spawn(move || begun.finish()) {
                    tracing::error!(item = n, %error, "a press that waited was written down and not started");
                }
            }
            Err(why) => self.tell(n, not_done(&why.to_string())),
        }
    }

    /// Ends the press on item `n` that waits, as the owner took it back, and gives where its button stands then. A look that
    /// goes on is waited for, and so is the start that comes of it: nothing stops that any more.
    pub fn take_back(&self, n: u32) -> Result<Stand, NotPressed> {
        let waiting = |mailroom: &Mailroom| {
            let press = mailroom.press(n).filter(|press| press.waits());
            press.map(PressedAct::taken_back).ok_or(NotPressed::WaitsNot(n))
        };
        self.room.read(waiting)?;
        let held = self.busy.wait(n);
        let why = self.room.read(waiting)?;
        self.waiting.take(n);
        self.tell(n, Seen::NotDone { why: why.to_owned() });
        let stand = self
            .room
            .read(|mailroom| mailroom.press(n).map(|press| press.stand(None)));
        drop(held);
        stand.ok_or(NotPressed::WaitsNot(n))
    }

    /// Writes down that the step of `waiting` starts anew, with what stands on GitHub now.
    fn again(&self, waiting: WaitingPress, held: Held) -> Result<Begun, NotPressed> {
        let WaitingPress {
            item,
            browser,
            since,
            step: Step { nth, act, doer, .. },
            tried,
        } = waiting;
        let before = self.acting.before(&act, &doer, true)?;
        let (n, at) = (item.n, self.now());
        let staged = |mailroom: &Mailroom| {
            if !mailroom.press(n).is_some_and(PressedAct::waits) {
                return Err(NotPressed::Already(n));
            }
            Self::stays(mailroom, &item)?;
            let pressed = Pressed {
                n,
                at,
                browser: browser.name.to_string(),
                button: item.button.clone(),
                step: nth,
                head: item.moved_to(&act),
                before: before.clone(),
            };
            Ok((iter::once(Record::Pressed(pressed)).collect(), ()))
        };
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(NotPressed::Unlogged))?;
        Ok(Begun {
            pressing: self.clone(),
            item,
            step: Step {
                nth,
                at,
                act,
                doer,
                before,
            },
            browser,
            since,
            tried,
            _held: held,
        })
    }
}
