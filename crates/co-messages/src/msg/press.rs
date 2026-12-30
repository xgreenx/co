//! A press on a button of the owner's list: checked against what stands on GitHub now, written down before anything
//! starts, then started once.
//!
//! [`routes`] alone leads here, and proves first that the owner's own browser sent the press.

use std::{
    collections::BTreeSet,
    iter,
    slice,
    sync::{
        Arc,
        Condvar,
        Mutex,
    },
};

use co_core::{
    Acts,
    At,
    Clock,
    Doer,
    Refusal,
    Sha,
    Whole as _,
};
use co_github::{
    Act,
    ActError,
    Acting,
    Before,
    HeldBack,
    Seen,
    WaitsOn,
};
use co_store::{
    called::called,
    roster::RosterError,
    store::ReadStore,
};
use thiserror::Error;

use crate::{
    awaited::{
        CHANGED,
        GONE,
        Item,
        NotListed,
    },
    button::{
        Grade,
        LastFailure,
        Press,
        Ready,
        Shown,
        Stand,
        fixed::Look,
        list::{
            NoList,
            NotNow,
        },
    },
    door::Browser,
    members::{
        Reach,
        Staff,
    },
    messages::{
        TakenOff,
        WatcherNotice,
        mailroom::{
            Mailroom,
            MailroomError,
        },
        presses::PressedAct,
        record::{
            PressSeen,
            Pressed,
            Record,
            Wake,
        },
        room::Room,
    },
    msg::requests::{
        Asked,
        KeptRequests,
    },
    queue::HeldPr,
    send::Secrets,
};

pub mod judged;
mod list;
pub mod routes;
mod waiting;
pub mod words_alone;

use list::Moved;
pub use waiting::Waiting;
use waiting::WaitingPress;

/// Reads from GitHub what an act does now, and what stops it.
pub trait Looks: Send + Sync {
    /// `act` as the owner reads it before a press.
    fn look(&self, act: &Act) -> Result<Look, Refusal>;

    /// The newest commit of the pull request that `act` merges, where it only took its base in since the act's own: a
    /// press on the one covers the other. None where it still ends there, and where it brings anything else.
    fn mended(&self, act: &Act) -> Result<Option<Sha>, Refusal>;
}

/// Why a press starts nothing.
#[derive(Debug, Error)]
pub enum NotPressed {
    /// The item is off the list.
    #[error("item {} {GONE}", .0.0)]
    NotListed(#[from] NotListed),
    /// The item has no button.
    #[error("item {0} has no button")]
    NoButton(u32),
    /// Its act runs, or nobody can tell what became of it.
    #[error("item {0} was pressed already")]
    Already(u32),
    /// No press of it waits: it was taken back, or its act began or ended meanwhile.
    #[error("too late to cancel: item {0} has started or ended")]
    WaitsNot(u32),
    /// It stands in a pressed list that has not ended.
    #[error("item {0} is in the list that runs now")]
    InList(u32),
    /// The list took another step meanwhile.
    #[error("the list has moved on. Look again")]
    ListMoved,
    /// The items make no list.
    #[error(transparent)]
    NoList(#[from] NoList),
    /// The list does not go the way it was asked to.
    #[error(transparent)]
    NotNow(#[from] NotNow),
    /// Members hold the pull request it merges, one line each.
    #[error("item {0} can't be pressed: {why}", why = .1.join(" "))]
    OnHold(u32, Vec<String>),
    /// Nobody can tell who holds the pull request it merges.
    #[error("the members' names did not read: {0}")]
    Unnamed(Refusal),
    /// The owner stopped all work after he pressed the list.
    #[error("all work was stopped")]
    AllStopped,
    /// Nobody can tell whether the owner has stopped all work.
    #[error("it can't be read whether all work is stopped: {0}")]
    StopUnread(#[from] RosterError),
    /// Something stops the act now.
    #[error("item {0} can't be pressed now: {1}")]
    Stopped(u32, String),
    /// It takes the owner's passkey, and the press came over the internet without it.
    #[error("item {0} needs your passkey")]
    Passkey(u32),
    /// The same for letting merge lines merge by themselves.
    #[error("turning it on needs your passkey")]
    OnTakesPasskey,
    /// What came with the press is not the word of the owner's passkey for it.
    #[error("your passkey didn't confirm this press. Press again")]
    Unsigned,
    /// Its button does something else than when it was read.
    #[error("item {0} {CHANGED}")]
    Changed(u32),
    /// GitHub does not say how the act stands.
    #[error("GitHub did not say what stands there: {0}")]
    Unread(Refusal),
    /// GitHub shows something else than the act names, or did not say; or the settings name no account that does it.
    #[error(transparent)]
    Unable(ActError),
    /// Whoever does the act is not set up for it.
    #[error(
        "we couldn't start it: our tool is set up wrongly. The team lead has to mend it"
    )]
    Unready(#[source] ActError),
    /// GitHub gave no answer as its doer signed in.
    #[error("GitHub didn't answer, so we couldn't start it. Press again")]
    Unanswered(#[source] ActError),
    /// The press was not written down.
    #[error(transparent)]
    Unlogged(#[from] MailroomError),
    /// What the owner read does not write.
    #[error("what the owner read does not write: {0}")]
    Unwritten(#[from] serde_json::Error),
}

impl From<ActError> for NotPressed {
    fn from(error: ActError) -> NotPressed {
        match error {
            ActError::Stands(_) | ActError::GitHub(_) | ActError::NoOwnerLogin => {
                NotPressed::Unable(error)
            }
            ActError::SignIn(_) | ActError::NoStart | ActError::Program { .. } => {
                tracing::error!(%error, "co_messages::msg::press: nothing is set up to start an act");
                NotPressed::Unready(error)
            }
            ActError::Unanswered(_) => {
                tracing::warn!(%error, "co_messages::msg::press: an act was not started");
                NotPressed::Unanswered(error)
            }
        }
    }
}

/// The buttons of the owner's list: where each stands, and a press on one.
#[derive(Clone)]
pub struct Pressing {
    /// The log that holds the items and their presses.
    pub room: Arc<Room>,
    /// Who tells the members' names, for the holds they set.
    pub staff: Arc<dyn Staff>,
    /// Where the owner's stop of all work stands.
    pub store: Arc<ReadStore>,
    /// The time a press is written down at.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// Who does each kind of act for a press.
    pub acts: Arc<Acts>,
    /// What reads an act before a press.
    pub looks: Arc<dyn Looks>,
    /// The pull requests that the daemon keeps, by which a button stands and an open press waits.
    pub requests: Arc<dyn KeptRequests>,
    /// How the pull request of each open press stood when GitHub was last asked of the press.
    pub asked: Asked,
    /// What starts it.
    pub acting: Arc<dyn Acting + Send + Sync>,
    /// What finds a credential in GitHub's or a program's answer, which the log keeps out.
    pub secrets: Arc<dyn Secrets>,
    /// The items whose act this process starts or reads now.
    pub busy: Busy,
    /// The presses that wait.
    pub waiting: Waiting,
}

/// The items whose act a process starts or reads now, so that no two threads do so for one.
#[derive(Clone, Debug, Default)]
pub struct Busy(Arc<(Mutex<BTreeSet<u32>>, Condvar)>);

impl Busy {
    /// Holds `item` until the hold drops; none while another holds it.
    fn hold(&self, item: u32) -> Option<Held> {
        let mut held = self.0.0.lock().whole();
        held.insert(item).then(|| self.held(item))
    }

    /// Holds `item` as soon as no other does.
    fn wait(&self, item: u32) -> Held {
        let (items, freed) = &*self.0;
        let held = items.lock().whole();
        let mut free = freed.wait_while(held, |held| held.contains(&item)).whole();
        free.insert(item);
        self.held(item)
    }

    fn held(&self, item: u32) -> Held {
        Held {
            item,
            busy: self.clone(),
        }
    }
}

/// An item held by [`Busy::hold`].
#[derive(Debug)]
pub(crate) struct Held {
    item: u32,
    busy: Busy,
}

impl Drop for Held {
    fn drop(&mut self) {
        let (items, freed) = &*self.busy.0;
        items.lock().whole().remove(&self.item);
        freed.notify_all();
    }
}

/// Where a press comes from.
struct Origin<'a> {
    /// The browser that sent it.
    browser: &'a Browser,
    /// What it counts for.
    grade: Grade,
    /// The step of the pressed list that takes it; none for a press on its button alone.
    moved: Option<Moved>,
    /// Whether it may still start, asked once GitHub was read, right before it is written down; none for a press of the
    /// owner's own.
    may: Option<&'a dyn Fn() -> Result<(), NotPressed>>,
}

/// A press that was written down and not started yet. Dropped, it starts nothing, and [`Pressing::read_again`] tells what
/// stands there.
#[must_use = "its act starts in `finish`"]
pub struct Begun {
    pressing: Pressing,
    item: Item,
    step: Step,
    browser: Browser,
    /// When the owner pressed.
    since: At,
    /// What held it back right before this start; none for one that did not wait.
    tried: Option<HeldBack>,
    _held: Held,
}

/// A step that was written down.
#[derive(Clone, Debug)]
pub(crate) struct Step {
    /// Which of the act's steps it is, from 0.
    nth: usize,
    /// When.
    at: At,
    act: Act,
    doer: Doer,
    before: Before,
}

impl Step {
    /// It as the log holds it, of the press on `item` from `browser`.
    fn logged(&self, item: &Item, browser: &Browser) -> Pressed {
        Pressed {
            n: item.n,
            at: self.at,
            browser: browser.name.to_string(),
            button: item.button.clone(),
            step: self.nth,
            head: item.moved_to(&self.act),
            before: self.before.clone(),
        }
    }
}

impl Pressing {
    /// Where the button of `item` stands, GitHub asked; none for an item without one. A merge that a member holds, or whose
    /// pull request conflicts with its base, can't be pressed.
    pub fn stand(&self, item: &Item) -> Result<Option<Stand>, NotPressed> {
        self.stand_by(item, |act| self.look(act))
    }

    /// The same by what the daemon keeps of the pull request that the button is about; none where that tells nothing
    /// yet.
    pub(crate) fn kept_stand(&self, item: &Item) -> Result<Option<Stand>, NotPressed> {
        let Some(act) = &item.button else {
            return Ok(None)
        };
        match self.requests.look(act).map_err(NotPressed::Unread)? {
            Some(look) => self.stand_by(item, |_| Ok(look)),
            None => Ok(None),
        }
    }

    /// The same as far as the log tells it: GitHub is not asked, and a press asks it before anything starts.
    pub fn unread(&self, item: &Item) -> Result<Option<Stand>, NotPressed> {
        self.stand_by(item, |act| {
            Ok(Look::Ready(Box::new(Shown::unread(act.clone()))))
        })
    }

    /// What GitHub says of `act` now.
    fn look(&self, act: &Act) -> Result<Look, NotPressed> {
        self.looks.look(act).map_err(NotPressed::Unread)
    }

    /// Where the button of `item` stands, its act as `look` finds it.
    fn stand_by(
        &self,
        item: &Item,
        look: impl FnOnce(&Act) -> Result<Look, NotPressed>,
    ) -> Result<Option<Stand>, NotPressed> {
        let listed = self
            .room
            .read(|mailroom| mailroom.lists().find_map(|kept| kept.list.waiting(item.n)));
        if let Some(list) = listed {
            return Ok(Some(Stand::Listed { list }));
        }
        let names = self.staff.reach();
        let mut held = self
            .room
            .read(|mailroom| Self::held(mailroom, &names, item))?;
        let mending = Self::conflict(&self.room, item)
            .map(|by| format!("Conflict, {} is fixing it.", called(&by)));
        let told = |stand: Stand| match mending {
            Some(line) => stand.told(line),
            None => stand,
        };
        let stand = self.ready_or_not(item, look)?;
        if held.is_empty() {
            return Ok(stand.map(told));
        }
        let (why, failed) = match stand {
            Some(Stand::Ready(_)) => (Vec::new(), None),
            Some(Stand::Stopped { why }) => (why, None),
            Some(Stand::Held { by, why, failed }) => {
                held.extend(by);
                (why, failed)
            }
            Some(Stand::Failed {
                at,
                why,
                link,
                next: Some(_),
            }) => (Vec::new(), Some(LastFailure { at, why, link })),
            stand => return Ok(stand),
        };
        Ok(Some(told(Stand::Held {
            by: held,
            why,
            failed,
        })))
    }

    /// Who mends the conflict of what `item` merges; none where none is known.
    pub(crate) fn conflict(room: &Room, item: &Item) -> Option<String> {
        let Some(Act::Merge { pr, head, .. }) = &item.button else {
            return None;
        };
        room.mended_by(pr, head)
    }

    /// The members' holds of what `item` merges, which keep it from being pressed. `names` were read
    /// before the log was locked: every message waits for that lock, and the names may come from files. Where they don't
    /// read, only a held item is refused.
    fn held(
        mailroom: &Mailroom,
        names: &Result<Reach, Refusal>,
        item: &Item,
    ) -> Result<Vec<HeldPr>, NotPressed> {
        let Some(Act::Merge { pr, .. }) = &item.button else {
            return Ok(Vec::new());
        };
        if mailroom.pr_holds(pr).is_empty() {
            return Ok(Vec::new());
        }
        let Reach { directory } = names
            .as_ref()
            .map_err(|unread| NotPressed::Unnamed(unread.clone()))?;
        Ok(mailroom.held(directory, slice::from_ref(pr)))
    }

    /// The same without a look at the holds, and whether or not it waits for its turn in a list.
    fn ready_or_not(
        &self,
        item: &Item,
        look: impl FnOnce(&Act) -> Result<Look, NotPressed>,
    ) -> Result<Option<Stand>, NotPressed> {
        let press = self.room.read(|mailroom| mailroom.press(item.n).cloned());
        let Some(button) = &item.button else {
            return Ok(None);
        };
        match &press {
            Some(press) if !press.is_failed() => return Ok(Some(press.stand(None))),
            Some(_) | None => {}
        }
        let ready = match look(button)? {
            Look::Ready(mut shown) => {
                // A look adds words. What a press starts, and its mark, is the button's own act.
                shown.act = button.clone();
                shown.failed = press.as_ref().and_then(PressedAct::failed);
                let mark = shown.mark()?;
                Ok(Ready { shown, mark })
            }
            Look::Stopped(why) => Err(why),
            Look::Held { by, why } => {
                let failed = press.and_then(|press| match press.stand(None) {
                    Stand::Failed { at, why, link, .. } => {
                        Some(LastFailure { at, why, link })
                    }
                    _ => None,
                });
                return Ok(Some(Stand::Held { by, why, failed }));
            }
        };
        Ok(Some(match (press, ready) {
            (Some(failed), ready) => failed.stand(ready.ok()),
            (None, Ok(ready)) => Stand::Ready(ready),
            (None, Err(why)) => Stand::Stopped { why },
        }))
    }

    /// Checks a press that the owner's browser sent, and writes it down. Nothing starts before [`Begun::finish`].
    pub fn press(
        &self,
        press: &Press,
        browser: &Browser,
        grade: Grade,
    ) -> Result<Begun, NotPressed> {
        let n = press.item;
        let item = self.room.read(|mailroom| Self::item(mailroom, n))?;
        let held = self.busy.hold(n).ok_or(NotPressed::Already(n))?;
        let ready = self.ready(&item)?;
        if ready.mark != press.mark {
            return Err(NotPressed::Changed(n));
        }
        let origin = Origin {
            browser,
            grade,
            moved: None,
            may: None,
        };
        self.begin(item, ready, origin, held)
    }

    /// Writes down the first step of what `ready` shows of `item`, as a press from `origin`.
    fn begin(
        &self,
        item: Item,
        ready: Ready,
        origin: Origin<'_>,
        held: Held,
    ) -> Result<Begun, NotPressed> {
        if !origin.grade.is_enough_for(&ready.shown) {
            return Err(NotPressed::Passkey(item.n));
        }
        let first = ready.shown.act.steps().into_iter().next();
        let act = first.ok_or(NotPressed::NoButton(item.n))?;
        let browser = origin.browser.clone();
        let step = self.write_down(&item, origin, 0, act)?;
        Ok(Begun {
            pressing: self.clone(),
            item,
            browser,
            since: step.at,
            tried: None,
            step,
            _held: held,
        })
    }

    fn now(&self) -> At {
        self.clock.now().into()
    }

    /// The item `n`; refused where it is no longer on the list with `button`.
    fn stays(
        mailroom: &Mailroom,
        n: u32,
        button: Option<&Act>,
    ) -> Result<Item, NotPressed> {
        let item = Self::item(mailroom, n)?;
        match item.button.as_ref() == button {
            true => Ok(item),
            false => Err(NotPressed::Changed(n)),
        }
    }

    /// Refused where a press of the owner's on `item` can't be taken: its button is another one, it was pressed since, or
    /// a member of `names` holds what it merges. A hold that comes after the press stops nothing of it.
    fn takes_a_press(
        mailroom: &Mailroom,
        names: &Result<Reach, Refusal>,
        item: &Item,
    ) -> Result<(), NotPressed> {
        let n = item.n;
        Self::stays(mailroom, n, item.button.as_ref())?;
        let held = Self::held(mailroom, names, item)?;
        if !held.is_empty() {
            return Err(NotPressed::OnHold(n, HeldPr::closes(&held)));
        }
        Self::not_pressed(mailroom, n)
    }

    /// Refused where item `n` was pressed, unless that failed.
    fn not_pressed(mailroom: &Mailroom, n: u32) -> Result<(), NotPressed> {
        match mailroom.press(n) {
            Some(press) if !press.is_failed() => Err(NotPressed::Already(n)),
            Some(_) | None => Ok(()),
        }
    }

    /// Reads again what became of each press that more is to come of, and starts only what waits: a step that a stop of the
    /// daemon cut off may have run. It is for the daemon's start and for news of a run. GitHub is not asked again of a
    /// press whose pull request stands as it did when it was. News that comes while a step still
    /// starts waits for that, so none is lost.
    pub fn read_again(&self, signed_in: impl Fn(&Browser) -> Result<bool, Refusal>) {
        let mut open = self.waiting.items();
        self.room.read(|mailroom| {
            open.extend(mailroom.open_presses().map(|press| press.step.n))
        });
        self.asked.keep(|n| open.contains(&n));
        for n in open {
            let held = self.busy.wait(n);
            let press = self.room.read(|mailroom| {
                mailroom.press(n).filter(|press| press.is_open()).cloned()
            });
            let Some((press, act)) =
                press.and_then(|press| press.act().map(|act| (press, act)))
            else {
                // The daemon stopped between the end of a press in the log and in the file.
                self.waiting.remove(n);
                continue;
            };
            let stood = act.pr().and_then(|pr| self.requests.stood(pr));
            if press.waits() {
                self.go_on_waiting(&press, &act, (held, stood), &signed_in);
                continue;
            }
            let last = press.seen.as_ref().map(|read| &read.seen);
            let seen = match last {
                Some(done @ Seen::Done { .. }) => done.clone(),
                Some(_) if self.asked.covers(n, stood) => continue,
                _ => {
                    self.asked.note(n, stood);
                    self.acting.seen(&act, &press.step.before, press.run())
                }
            };
            let seen = match seen {
                // The step after it was never written down, so it did not start.
                Seen::Done { .. } if press.goes_on() => Seen::NotDone {
                    why: "You approved it, but it isn't merged yet. Press again."
                        .to_owned(),
                },
                seen => seen,
            };
            if last != Some(&seen) {
                self.tell(n, seen);
            }
            drop(held);
        }
    }

    /// The item with the number `n`.
    fn item(mailroom: &Mailroom, n: u32) -> Result<Item, NotListed> {
        mailroom
            .awaited_item(n)
            .map(|item| mailroom.item(item))
            .ok_or(NotListed(n))
    }

    /// Reads what stands there before `act`, the step `nth` of the press on `item`, and writes it down, while the item
    /// stands on the list with the same button. The manager who added it is told of the first step, but for one that a
    /// pressed list takes: of that list they were told whole.
    fn write_down(
        &self,
        item: &Item,
        origin: Origin<'_>,
        nth: usize,
        act: Act,
    ) -> Result<Step, NotPressed> {
        let Origin {
            browser,
            moved,
            may,
            ..
        } = origin;
        let doer = self.acts.of_press(act.kind(), act.repo()).clone();
        let before = self.acting.before(&act, &doer, true)?;
        let n = item.n;
        let at: At = self.clock.now().into();
        let step = Step {
            nth,
            at,
            act,
            doer,
            before,
        };
        let names = self.staff.reach();
        let stays = |mailroom: &Mailroom| Self::stays(mailroom, n, item.button.as_ref());
        may.map_or(Ok(()), |may| may())?;
        let staged = |mailroom: &Mailroom| {
            // What was checked still stands under the log's lock: the item's button, and no other press of it.
            let alone = nth == 0 && moved.is_none();
            let turn = moved
                .as_ref()
                .is_some_and(|moved| moved.from.list.turn().is_some());
            match nth {
                // A list's own turn: the press came before.
                0 if turn => {
                    stays(mailroom).and_then(|_| Self::not_pressed(mailroom, n))?
                }
                0 => Self::takes_a_press(mailroom, &names, item)?,
                _ => stays(mailroom).map(drop)?,
            }
            if alone && mailroom.lists().any(|kept| kept.list.holds(n)) {
                return Err(NotPressed::InList(n));
            }
            if let Some(moved) = &moved {
                moved.check(mailroom)?;
            }
            let pressed = step.logged(item, browser);
            let told = mailroom.awaited_item(n).filter(|_| alone);
            let notice = told.map(|listed| {
                let text = format!(
                    "The owner pressed the button of item {n} in {}: {}\n{}",
                    browser.name,
                    item.what,
                    step.act.page()
                );
                let notice = Self::to_the_adder(&listed.by, text, at);
                let notice = mailroom.of_item(notice, listed);
                Record::Sent(notice.sent(mailroom.next_id()))
            });
            let moved = moved
                .map(|moved| moved.records(mailroom, at))
                .unwrap_or_default();
            let records = iter::once(Record::Pressed(pressed))
                .chain(moved)
                .chain(notice);
            Ok((records.collect(), ()))
        };
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(NotPressed::Unlogged))?;
        Ok(step)
    }

    /// Writes down what became of the last step of the press on item `n`, and tells the manager who added the item once
    /// it ended.
    fn tell(&self, n: u32, seen: Seen) {
        let seen = self.secrets.without_secrets(seen);
        let waits = matches!(seen, Seen::Waits { .. });
        let at: At = self.clock.now().into();
        let staged = |mailroom: &Mailroom| {
            let read = PressSeen {
                n,
                at,
                seen: seen.clone(),
            };
            // A list tells of the item it is at by its own stop or end.
            let quiet = mailroom.lists().any(|kept| kept.list.is_at(n));
            let moved = mailroom.press(n).and_then(|press| {
                let press = PressedAct {
                    seen: Some(read.clone()),
                    ..press.clone()
                };
                // The item runs in one list at most: the others hear nothing of it.
                let (from, to) = mailroom
                    .lists()
                    .find_map(|kept| Some((kept.clone(), kept.heard(&press, at)?)))?;
                Some(Moved { from, to }.records(mailroom, at))
            });
            let notices = mailroom.press(n).filter(|_| !quiet).and_then(|press| {
                let by = press.by.as_deref()?;
                let page = press.act().map(|act| act.page()).unwrap_or_default();
                let to_the_adder = |text: String| {
                    let notice = Self::to_the_adder(by, text, at);
                    match mailroom.awaited_item(n) {
                        Some(item) => mailroom.of_item(notice, item),
                        None => mailroom.placed(notice, &BTreeSet::new(), None),
                    }
                };
                Some(match &seen {
                    Seen::Done { link, .. } if !press.goes_on() => {
                        // One that is off the list already was told of as it left.
                        let item = mailroom.awaited_item(n)?;
                        let link = link.as_ref().unwrap_or(&page);
                        let off = |by| {
                            let what = format!("Done by the owner's press: {link}");
                            let told = TakenOff { by, items: &[item] };
                            mailroom.of_item(told.off(what, at, Wake::Now), item)
                        };
                        mailroom.hearers(item).map(off).collect::<Vec<_>>()
                    }
                    Seen::NotDone { why } => {
                        let why = press.failure(why);
                        let text = format!("The owner's press on item {n} failed: {why}\n{page}");
                        vec![to_the_adder(text)]
                    }
                    Seen::Unknown { why, until: None } => {
                        let text =
                            format!("Nobody can tell what became of the owner's press on item {n}: {why}\n{page}");
                        vec![to_the_adder(text)]
                    }
                    Seen::Done { .. }
                    | Seen::Runs { .. }
                    | Seen::Waits { .. }
                    | Seen::Unknown { until: Some(_), .. } => {
                        return None;
                    }
                })
            });
            let told = mailroom.numbered(notices.into_iter().flatten());
            let records = iter::once(Record::PressSeen(read))
                .chain(moved.into_iter().flatten())
                .chain(told);
            Ok::<_, MailroomError>((records.collect(), ()))
        };
        if let Err(error) = self.room.append(staged, |_, ()| ()).map_err(|e| e.flat()) {
            // The press stays open, and the next `read_again` reads it once more.
            tracing::error!(item = n, %error, "what became of a press did not log");
        } else if !waits {
            self.waiting.remove(n);
        }
    }

    /// The watcher's message with `text` to the manager at the address `by`, who added the item. It prompts.
    fn to_the_adder(by: &str, text: String, at: At) -> WatcherNotice {
        WatcherNotice::to_member(by, text, at, Wake::Now)
    }

    /// The watcher's message with `text` to each manager of `by`.
    fn to_each(mailroom: &Mailroom, by: &[String], text: &str, at: At) -> Vec<Record> {
        mailroom.numbered(by.iter().map(|by| {
            let notice = Self::to_the_adder(by, text.to_owned(), at);
            mailroom.placed(notice, &BTreeSet::new(), None)
        }))
    }

    /// Why a press starts nothing, for the page.
    pub(crate) fn told(&self, why: &NotPressed) -> String {
        self.secrets.clean(why.to_string())
    }
}

impl Begun {
    /// Where its button stands until something is known of its act.
    pub fn stand(&self) -> Stand {
        Stand::Pressed {
            at: self.step.at,
            link: None,
            waits: None,
        }
    }

    /// Starts the act once, step by step, and writes down what each shows. The next step is read again after the one
    /// before: what stops it leaves it not started.
    pub fn finish(self) {
        let Begun {
            pressing,
            item,
            step: mut now,
            browser,
            since,
            tried,
            _held,
        } = self;
        let button = item.button.as_ref().map(|button| button.at(now.act.head()));
        let steps = button.as_ref().map(Act::steps).unwrap_or_default();
        loop {
            let step = now.nth + 1;
            let seen = pressing.acting.start(&now.act, &now.doer, &now.before);
            let done = matches!(seen, Seen::Done { .. });
            if let Seen::Waits { on, .. } = &seen {
                pressing.waiting.put(WaitingPress {
                    step: now.logged(&item, &browser),
                    browser: browser.clone(),
                    since,
                    // A try that GitHub didn't answer judged no rule.
                    tried: tried.clone().filter(|_| *on != WaitsOn::Github),
                });
            }
            pressing.tell(item.n, seen);
            let Some(next) = steps.get(step).filter(|_| done) else {
                return;
            };
            now = match pressing.next(&item, &browser, step, next) {
                Ok(written) => written,
                Err(why) => {
                    let why = format!("You approved it, but it isn't merged yet: {why}");
                    return pressing.tell(item.n, Seen::NotDone { why });
                }
            };
        }
    }
}

impl Pressing {
    /// Reads `act`, the step `step` of the press on `item`, now that the one before is done, and writes it down. Refused
    /// where GitHub can't do it any more, and where the manager changed the button or took the item off.
    fn next(
        &self,
        item: &Item,
        browser: &Browser,
        step: usize,
        act: &Act,
    ) -> Result<Step, NotPressed> {
        let origin = Origin {
            browser,
            // The first step was taken, and this one belongs to it.
            grade: Grade::Full,
            moved: None,
            may: None,
        };
        self.write_down(item, origin, step, act.clone())
    }
}
