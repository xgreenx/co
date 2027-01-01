//! The presses that wait for what can pass.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io,
    iter,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
    thread,
};

use co_core::{
    At,
    IfThere as _,
    Refusal,
    Replace as _,
    Sha,
    Whole as _,
};
use co_github::{
    Act,
    HeldBack,
    Part,
    Seen,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    button::Stand,
    door::Browser,
    messages::{
        mailroom::Mailroom,
        presses::PressedAct,
        record::{
            Pressed,
            Record,
        },
    },
    msg::{
        press::{
            Begun,
            Held,
            NotPressed,
            Pressing,
            Step,
        },
        requests::Stood,
    },
};

/// How long a press waits at most.
const LONGEST: SignedDuration = SignedDuration::from_hours(7 * 24);

/// The version of the file.
const VERSION: u32 = 1;

/// Whether a browser is still signed in.
pub(crate) type SignedIn<'a> = dyn Fn(&Browser) -> Result<bool, Refusal> + 'a;

/// The presses that wait, by their items' numbers, with the file that brings them over a restart of the daemon. The
/// daemon alone writes it, and reads it once, as it starts: a line of the log, which any program of the company may add,
/// starts no merge by itself.
#[derive(Clone, Debug)]
pub struct Waiting(Arc<Kept>);

#[derive(Debug)]
struct Kept {
    file: PathBuf,
    presses: Mutex<BTreeMap<u32, WaitingPress>>,
}

/// The file.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    v: u32,
    presses: Vec<WaitingPress>,
}

/// A press that waits.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WaitingPress {
    /// The step that did not start, as the log holds it: its item, its commit and when it was written down.
    pub(crate) step: Pressed,
    pub(crate) browser: Browser,
    /// When the owner pressed.
    pub(crate) since: At,
    /// What held it back as it was tried last; none where nothing was read before that, and after a restart.
    #[serde(skip)]
    pub(crate) tried: Option<HeldBack>,
}

impl File {
    fn read(path: &Path) -> io::Result<Vec<WaitingPress>> {
        let Some(bytes) = fs::read(path).if_there()? else {
            return Ok(Vec::new());
        };
        let file: File = serde_json::from_slice(&bytes)?;
        match file.v {
            VERSION => Ok(file.presses),
            other => Err(io::Error::other(format!(
                "version {other}, and this co reads {VERSION}"
            ))),
        }
    }
}

impl Waiting {
    /// The name of its file.
    pub const FILE: &'static str = "waiting.json";

    /// The presses that `file` keeps; none where it doesn't read. Its folder must stand.
    pub fn open(file: PathBuf) -> Waiting {
        let kept = File::read(&file).unwrap_or_else(|error| {
            tracing::error!(file = %file.display(), %error, presses = "unread", "the presses that waited end: their file does not read");
            Vec::new()
        });
        let kept = kept.into_iter().map(|press| (press.step.n, press));
        Waiting(Arc::new(Kept {
            file,
            presses: Mutex::new(kept.collect()),
        }))
    }

    /// The items whose presses are kept.
    pub(crate) fn items(&self) -> BTreeSet<u32> {
        self.0.presses.lock().whole().keys().copied().collect()
    }

    /// The press whose last step is `logged` in the log: the same item, step, commit and moment.
    fn of(&self, logged: &Pressed) -> Option<WaitingPress> {
        let presses = self.0.presses.lock().whole();
        presses
            .get(&logged.n)
            .filter(|press| press.step == *logged)
            .cloned()
    }

    /// Keeps `press`. Where the file can't be written, it ends with the daemon.
    pub(crate) fn put(&self, press: WaitingPress) {
        let mut presses = self.0.presses.lock().whole();
        presses.insert(press.step.n, press);
        self.0.write(&presses);
    }

    /// Lets the press on `item` go, if one is kept.
    pub(crate) fn remove(&self, item: u32) {
        let mut presses = self.0.presses.lock().whole();
        if presses.remove(&item).is_some() {
            self.0.write(&presses);
        }
    }
}

impl Kept {
    /// Writes `presses`. One that ended and stays in the file starts nothing: the log says that it ended.
    fn write(&self, presses: &BTreeMap<u32, WaitingPress>) {
        let file = File {
            v: VERSION,
            presses: presses.values().cloned().collect(),
        };
        let written = serde_json::to_vec(&file).map_err(io::Error::from);
        if let Err(error) = written.and_then(|bytes| self.file.replace_with(&bytes)) {
            tracing::error!(file = %self.file.display(), %error, presses_save = "failed", "the presses that wait were not written");
        }
    }
}

impl WaitingPress {
    /// Its first step at `head`, where the one that waits does `act`: an approval counts at its own commit alone.
    fn first_at(&self, head: &Sha, act: &Act) -> Act {
        let button = self.step.button.as_ref().unwrap_or(act);
        let first = button.at(head).steps().into_iter().next();
        first.unwrap_or_else(|| act.at(head))
    }

    /// Why it ends now though nothing of GitHub's ended it; none while it may go on, which it does no longer than its
    /// browser is `signed_in`.
    fn ends(
        &self,
        pressing: &Pressing,
        signed_in: &SignedIn<'_>,
    ) -> Result<Option<&'static str>, Refusal> {
        let waited = pressing
            .clock
            .now()
            .duration_since(Timestamp::from(self.since));
        if waited >= LONGEST {
            return Ok(Some(
                "It couldn't merge for seven days, so we stopped trying. Press again.",
            ));
        }
        if !signed_in(&self.browser)? {
            return Ok(Some("You were signed out while it waited. Press again."));
        }
        let roster = pressing.store.roster().map_err(Refusal::of)?;
        let stopped = roster.was_held_since(self.since);
        Ok(stopped.then_some("All work was stopped while it waited. Press again."))
    }
}

impl Pressing {
    /// Looks at `press`, whose `act` waits and whose item is `held`: starts it anew on a thread of its own once what it
    /// waits for has passed, and ends it where it can't be done any more.
    /// GitHub is asked where its pull request, which `stood` so, moved since it was asked last.
    pub(crate) fn go_on_waiting(
        &self,
        press: &PressedAct,
        act: &Act,
        (held, stood): (Held, Option<Stood>),
        signed_in: &SignedIn<'_>,
    ) {
        let n = press.step.n;
        let not_done = |why: &str| Seen::NotDone {
            why: why.to_owned(),
        };
        let is_done = || match self.acting.seen(act, &press.step.before, None) {
            done @ Seen::Done { .. } => Some(done),
            _ => None,
        };
        let Some(waiting) = self.waiting.of(&press.step) else {
            let ended = is_done().unwrap_or_else(|| {
                not_done("`co` was restarted while it waited. Press again.")
            });
            return self.tell(n, ended);
        };
        match waiting.ends(self, signed_in) {
            Ok(Some(why)) => return self.tell(n, not_done(why)),
            Ok(None) => {}
            Err(error) => {
                tracing::error!(item = n, %error, sign_in = "unknown", "a press waits on: nobody can tell whether it may go on");
                return;
            }
        }
        let button = waiting.step.button.as_ref();
        let stays = || self.room.read(|mailroom| Self::stays(mailroom, n, button));
        if self.asked.covers(n, stood) {
            if let Err(why) = stays() {
                self.tell(n, not_done(&why.to_string()));
            }
            return;
        }
        self.asked.note(n, stood);
        let back = self.acting.waits(act, &waiting.step.before);
        if let Some(back) = back
            .as_ref()
            .filter(|back| !back.may_pass(waiting.tried.as_ref()))
        {
            if let Err(why) = stays() {
                return self.tell(n, not_done(&why.to_string()));
            }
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
        let (nth, act, tried) = match self.looks.mended(act) {
            Ok(None) => (waiting.step.step, act.clone(), back),
            Ok(Some(head)) => (0, waiting.first_at(&head, act), None),
            Err(error) => {
                tracing::warn!(item = n, %error, "a press waits on: nobody can tell what its pull request ends at");
                return;
            }
        };
        match self.again(WaitingPress { tried, ..waiting }, nth, act, held) {
            Ok(begun) => {
                let run = thread::Builder::new().name("press".to_owned());
                if let Err(error) =
                    run.spawn(move || Part::here().does(|| begun.finish()))
                {
                    tracing::error!(item = n, %error, press = "not started", "a press that waited was written down and not started");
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
            press
                .map(PressedAct::taken_back)
                .ok_or(NotPressed::WaitsNot(n))
        };
        self.room.read(waiting)?;
        let held = self.busy.wait(n);
        let why = self.room.read(waiting)?;
        self.tell(
            n,
            Seen::NotDone {
                why: why.to_owned(),
            },
        );
        self.waiting.remove(n);
        let stand = self
            .room
            .read(|mailroom| mailroom.press(n).map(|press| press.stand(None)));
        drop(held);
        stand.ok_or(NotPressed::WaitsNot(n))
    }

    /// Writes down that `waiting` starts anew with `act`, its step `nth`, and what stands on GitHub now.
    fn again(
        &self,
        waiting: WaitingPress,
        nth: usize,
        act: Act,
        held: Held,
    ) -> Result<Begun, NotPressed> {
        let WaitingPress {
            step: Pressed { n, button, .. },
            browser,
            since,
            tried,
        } = waiting;
        let doer = self.acts.of_press(act.kind(), act.repo()).clone();
        let before = self.acting.before(&act, &doer, true)?;
        let step = Step {
            nth,
            at: self.now(),
            act,
            doer,
            before,
        };
        let staged = |mailroom: &Mailroom| {
            if !mailroom.press(n).is_some_and(PressedAct::waits) {
                return Err(NotPressed::Already(n));
            }
            let item = Self::stays(mailroom, n, button.as_ref())?;
            let pressed = step.logged(&item, &browser);
            Ok((iter::once(Record::Pressed(pressed)).collect(), item))
        };
        let item = self
            .room
            .append(staged, |_, item| item)
            .map_err(|e| e.or(NotPressed::Unlogged))?;
        self.waiting.remove(n);
        Ok(Begun {
            pressing: self.clone(),
            item,
            step,
            browser,
            since,
            tried,
            _held: held,
        })
    }
}
