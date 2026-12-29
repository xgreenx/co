//! What would keep each pull request from merging by itself, as it was judged last, by the daemon before this one too. A
//! member who asks is answered from it, and a merge never goes by it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    panic::{
        self,
        AssertUnwindSafe,
    },
    path::PathBuf,
    sync::{
        Arc,
        Condvar,
        Mutex,
        MutexGuard,
    },
    thread,
};

use co_core::{
    At,
    Clock,
    PullRequestRef,
    Refusal,
    Repo,
    Whole as _,
};
use co_github::Part;
use co_messages::{
    answer::{
        Answer,
        Asking,
    },
    members::KeptStaff,
    messages::room::Room,
    queue::{
        MergeLook,
        MergeLookRoute,
    },
};
use co_store::task::Task;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    event::{
        GitHubEvent,
        PrChange,
    },
    hook::Kind,
    offers::Subject,
    prs::Hears,
    state::{
        StateError,
        StateFile,
    },
};

/// How long a judgement stands without an event: one may have been lost.
const STANDS: SignedDuration = SignedDuration::from_mins(10);

/// Reads a request on GitHub and judges it.
pub trait LooksAtMerges: Send + Sync + 'static {
    /// What would keep `pr` from merging by itself now, in words.
    fn look(&self, pr: &PullRequestRef) -> Result<String, Refusal>;
}

/// Hears of a request whose reviews are all in.
pub trait HearsComplete: Send + Sync {
    /// They are in of `pr`: only its merge line is missing.
    fn complete(&self, pr: &PullRequestRef);
}

/// Hears of a request whose merge the lints let go or keep, other than before.
pub trait HearsLints: Send + Sync {
    /// It is so of `pr`.
    fn linted(&self, pr: &PullRequestRef);
}

/// A judgement that was made.
#[derive(Clone)]
struct Made {
    text: String,
    /// When it began, and what was said of the request then.
    begun: Begun,
    /// Whether an event came since.
    moved: bool,
}

/// The words of a judgement, as they are kept for the next daemon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Words {
    text: String,
    /// When it began.
    at: At,
}

/// What the store and the log say of a request.
#[derive(Clone, PartialEq, Eq)]
struct Says {
    subject: Subject,
    /// The owner's stop that holds its merge.
    stop: Option<String>,
}

/// What is kept of one request.
#[derive(Default)]
struct Slot {
    made: Option<Made>,
    /// Why the last judgement was none.
    failed: Option<Refusal>,
    /// Whether one is being made, and whether an event came since it began.
    runs: Option<bool>,
}

/// The last judgement of each request. A clone tells of the same ones.
pub struct MergeLooks<J>(Arc<Looks<J>>);

impl<J> Clone for MergeLooks<J> {
    fn clone(&self) -> MergeLooks<J> {
        MergeLooks(Arc::clone(&self.0))
    }
}

/// What judges the requests, and what it found.
struct Looks<J> {
    judge: J,
    room: Arc<Room>,
    staff: Arc<KeptStaff>,
    clock: Arc<dyn Clock + Send + Sync>,
    slots: Mutex<BTreeMap<PullRequestRef, Slot>>,
    /// The words of the last judgement of each open request. Those of the daemon before are old: what came since is not known.
    words: Mutex<StateFile<BTreeMap<PullRequestRef, Words>>>,
    /// The branches that requests go into, as the events of these named them.
    bases: Mutex<BTreeSet<(Repo, String)>>,
    ended: Condvar,
}

/// A judgement that began.
#[derive(Clone)]
struct Begun {
    at: At,
    says: Says,
}

impl<J: LooksAtMerges> MergeLooks<J> {
    /// Those of the daemon before, kept at `path`, and each new one by `judge`.
    pub fn of(
        path: PathBuf,
        judge: J,
        room: Arc<Room>,
        staff: Arc<KeptStaff>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Result<MergeLooks<J>, StateError> {
        let words = StateFile::open_or_set_aside(path, |error| {
            tracing::error!(%error, "mergelooks: the kept judgements are set aside, and each request is judged anew");
        })?;
        Ok(MergeLooks(Arc::new(Looks {
            judge,
            room,
            staff,
            clock,
            slots: Mutex::default(),
            words: Mutex::new(words),
            bases: Mutex::default(),
            ended: Condvar::new(),
        })))
    }

    fn slots(&self) -> MutexGuard<'_, BTreeMap<PullRequestRef, Slot>> {
        self.0.slots.lock().whole()
    }

    /// Whether a task links `pr`: no other request is judged.
    fn is_linked(&self, pr: &PullRequestRef) -> Result<bool, Refusal> {
        self.0
            .staff
            .read(|index, _| index.tasks().any(|task| task.prs.contains_key(pr)))
    }

    /// Whether a task links `pr`, and none knows that it merged or closed.
    fn is_open(&self, pr: &PullRequestRef) -> Result<bool, Refusal> {
        self.0.staff.read(|index, _| {
            index.tasks().any(|task| task.prs.contains_key(pr))
                && !index.tasks().any(|task| task.settled.contains_key(pr))
        })
    }

    /// What the store and the log say of `pr` now.
    fn says(&self, pr: &PullRequestRef) -> Result<Says, Refusal> {
        let stop = self.0.staff.read(|index, roster| {
            let stop = roster.hold_of_merge(index.tasks(), pr);
            stop.map(ToString::to_string)
        })?;
        Ok(Says {
            subject: Subject::on(&self.0.room, &self.0.staff, pr)?,
            stop,
        })
    }

    /// Begins to judge `pr` where what is kept of it `wants` that; none while somebody does.
    fn begins(
        &self,
        pr: &PullRequestRef,
        wants: impl FnOnce(&Slot) -> bool,
    ) -> Result<Option<Begun>, Refusal> {
        let says = self.says(pr)?;
        let mut slots = self.slots();
        let slot = slots.entry(pr.clone()).or_default();
        if slot.runs.is_some() || !wants(slot) {
            return Ok(None);
        }
        slot.runs = Some(false);
        Ok(Some(Begun {
            at: self.0.clock.now().into(),
            says,
        }))
    }

    /// Has `judges` judge `pr`, which `begun` began, and keeps its words. Whoever waits for it goes on in any case.
    fn ends<T>(
        &self,
        pr: &PullRequestRef,
        begun: Begun,
        judges: impl FnOnce() -> Result<(T, String), Refusal>,
    ) -> Result<T, Refusal> {
        let at = begun.at;
        let looked = panic::catch_unwind(AssertUnwindSafe(judges));
        let mut slots = self.slots();
        let slot = slots.entry(pr.clone()).or_default();
        let moved = slot.runs.take().unwrap_or(true);
        slot.failed = match &looked {
            Ok(Ok((_, text))) => {
                slot.made = Some(Made {
                    text: text.clone(),
                    begun,
                    moved,
                });
                None
            }
            Ok(Err(why)) => Some(why.clone()),
            Err(_) => None,
        };
        drop(slots);
        self.0.ended.notify_all();
        if let Ok(Ok((_, text))) = &looked {
            let text = text.clone();
            self.writes(pr, Words { text, at });
        }
        looked
            .unwrap_or_else(|panicked| panic::resume_unwind(panicked))
            .map(|(found, _)| found)
    }

    /// Keeps `words` of `pr` for the next daemon, and lets go of the requests that ended.
    fn writes(&self, pr: &PullRequestRef, words: Words) {
        let mut kept = self.0.words.lock().whole();
        let mut next = kept.state().clone();
        next.insert(pr.clone(), words);
        let saved = self
            .0
            .staff
            .read(|index, _| {
                next.retain(|pr, _| {
                    !index.tasks().any(|task| task.settled.contains_key(pr))
                });
            })
            .and_then(|()| kept.save(&next).map_err(Refusal::of));
        if let Err(why) = saved {
            tracing::warn!(%pr, %why, "co_watch::mergelooks: a judgement is not kept for the next daemon");
        }
    }

    /// The words of `pr` that the daemon before kept.
    fn before(&self, pr: &PullRequestRef) -> Option<Words> {
        self.0.words.lock().whole().state().get(pr).cloned()
    }

    /// Whether no judgement of `pr` was tried and nobody judges it now: one that failed is tried again for whoever asks.
    fn is_new(&self, pr: &PullRequestRef) -> bool {
        let slots = self.slots();
        let slot = slots.get(pr);
        slot.is_none_or(|slot| {
            slot.made.is_none() && slot.runs.is_none() && slot.failed.is_none()
        })
    }

    /// Judges each request that an open task links and that was never judged, one after the other.
    pub(crate) fn judges_new(&self) -> Result<(), Refusal> {
        let linked: BTreeSet<PullRequestRef> = self.0.staff.read(|index, _| {
            let open = index.tasks().filter(|task| task.open());
            open.flat_map(Task::unsettled_prs).cloned().collect()
        })?;
        for pr in &linked {
            if self.before(pr).is_some() || !self.is_new(pr) || !self.is_open(pr)? {
                continue;
            }
            if let Some(begun) = self.begins(pr, |slot| slot.made.is_none())? {
                self.judges(pr, begun);
            }
        }
        Ok(())
    }

    /// Gives what `judges` finds of `pr`, and keeps its words, unless somebody judges it for a member right now.
    pub fn keeps<T>(
        &self,
        pr: &PullRequestRef,
        judges: impl FnOnce() -> Result<(T, String), Refusal>,
    ) -> Result<T, Refusal> {
        match self.begins(pr, |_| true)? {
            Some(begun) => self.ends(pr, begun, judges),
            None => judges().map(|(found, _)| found),
        }
    }

    /// Judges `pr`, which `begun` began.
    fn judges(&self, pr: &PullRequestRef, begun: Begun) {
        let looked = self.ends(pr, begun, || Ok(((), self.0.judge.look(pr)?)));
        if let Err(why) = looked {
            tracing::warn!(%pr, %why, "co_watch::mergelooks: a request is not judged");
        }
    }

    /// Judges `pr` beside the caller, unless somebody does already.
    fn judges_beside(&self, pr: &PullRequestRef) -> Result<(), Refusal> {
        let Some(begun) = self.begins(pr, |_| true)? else {
            return Ok(());
        };
        let (looks, of) = (self.clone(), pr.clone());
        let started = thread::Builder::new()
            .name("merge look".to_owned())
            .spawn(move || Part::here().does(|| looks.judges(&of, begun)));
        if let Err(error) = started {
            self.slots().entry(pr.clone()).or_default().runs = None;
            self.0.ended.notify_all();
            return Err(Refusal::new(format!("{pr} is not judged: {error}")));
        }
        Ok(())
    }

    /// The last judgement of `pr`.
    fn made(&self, pr: &PullRequestRef) -> Option<Made> {
        self.slots().get(pr).and_then(|slot| slot.made.clone())
    }

    /// Whether `made`, a judgement of `pr`, is old by now.
    fn is_old(&self, pr: &PullRequestRef, made: &Made) -> Result<bool, Refusal> {
        let age = self
            .0
            .clock
            .now()
            .duration_since(Timestamp::from(made.begun.at));
        Ok(made.moved || age >= STANDS || made.begun.says != self.says(pr)?)
    }

    /// The first judgement of `pr`, which the caller waits for; whoever else asks meanwhile waits for the same.
    fn first(&self, pr: &PullRequestRef) -> Result<Made, Refusal> {
        if let Some(begun) = self.begins(pr, |slot| slot.made.is_none())? {
            self.judges(pr, begun);
        }
        let runs = |slots: &mut BTreeMap<PullRequestRef, Slot>| {
            slots.get(pr).is_some_and(|slot| slot.runs.is_some())
        };
        let slots = self.0.ended.wait_while(self.slots(), runs).whole();
        let slot = slots.get(pr);
        match slot.and_then(|slot| slot.made.clone()) {
            Some(made) => Ok(made),
            None => Err(slot
                .and_then(|slot| slot.failed.clone())
                .unwrap_or_else(|| Refusal::new(format!("{pr} was not judged")))),
        }
    }
}

impl Made {
    fn words(self) -> Words {
        Words {
            text: self.text,
            at: self.begun.at,
        }
    }
}

impl<J: LooksAtMerges> Answer<MergeLookRoute> for MergeLooks<J> {
    fn answer(&self, _: &Asking, pr: PullRequestRef) -> Result<MergeLook, Refusal> {
        if !self.is_linked(&pr)? {
            return Err(Refusal::new(format!(
                "{pr} is linked to no task, so it is not judged: `co pr link` links it"
            )));
        }
        // The kept words are looked up first: those of a judgement that ends meanwhile are not of the daemon before.
        let before = self.before(&pr);
        let (words, old) = match (self.made(&pr), before) {
            (Some(made), _) => {
                let old = self.is_old(&pr, &made)?;
                (made.words(), old)
            }
            (None, Some(before)) => (before, true),
            (None, None) => {
                let made = self.first(&pr)?;
                let old = self.is_old(&pr, &made)?;
                (made.words(), old)
            }
        };
        // A look that succeeds takes it out, so it is newer than the words.
        let failed = self.slots().get(&pr).and_then(|slot| slot.failed.clone());
        if old {
            self.judges_beside(&pr)?;
        }
        Ok(MergeLook {
            text: words.text,
            at: words.at,
            old,
            failed: failed.map(|why| why.reason().to_owned()),
        })
    }
}

impl<J: LooksAtMerges> HearsComplete for MergeLooks<J> {
    /// Its author asks next what keeps it, so it is judged now, unless that was done and nothing changed since.
    fn complete(&self, pr: &PullRequestRef) {
        let old = self
            .made(pr)
            .map_or(Ok(true), |made| self.is_old(pr, &made));
        let judged = old.and_then(|old| match old {
            true => self.judges_beside(pr),
            false => Ok(()),
        });
        if let Err(why) = judged {
            tracing::warn!(%pr, %why, "co_watch::mergelooks: a reviewed request is not judged");
        }
    }
}

impl<J: LooksAtMerges> HearsLints for MergeLooks<J> {
    fn linted(&self, pr: &PullRequestRef) {
        if let Some(slot) = self.slots().get_mut(pr) {
            slot.made.iter_mut().for_each(|made| made.moved = true);
            slot.runs.iter_mut().for_each(|moved| *moved = true);
        }
    }
}

impl<J: LooksAtMerges> Hears for MergeLooks<J> {
    /// What an event may change of a judgement makes that old: one of the request itself, of the checks on a branch of its
    /// repository, a push to a branch that requests go into, and the end of another request there or of one that its line
    /// waits for. One that a task links is judged at once where it is ready now, or was never judged and did not end, so that
    /// whoever asks first is answered.
    fn hear(&self, event: &GitHubEvent) {
        // The end of a run is told by an event of its own.
        if event.going {
            return;
        }
        let request = event.request();
        let base = |name: &String| (event.repo.clone(), name.clone());
        let is_base = {
            let mut bases = self.0.bases.lock().whole();
            bases.extend(event.base.iter().map(|into| base(&into.branch)));
            event
                .branch
                .as_ref()
                .is_some_and(|branch| bases.contains(&base(branch)))
        };
        // A co command that merged one names no change.
        let ends = event.kind == Kind::PullRequest
            && matches!(event.change, None | Some(PrChange::State));
        let checks = matches!(
            event.kind,
            Kind::CheckSuite | Kind::CheckRun | Kind::WorkflowRun
        );
        let of_all = ends || is_base || checks && event.number.is_none();
        for (pr, slot) in self.slots().iter_mut() {
            let here = pr.repo == event.repo && (of_all || request.as_ref() == Some(pr));
            let waits = |says: &Says| {
                let mut lines = says.subject.line().into_iter();
                ends && lines
                    .any(|line| line.first().any(|first| Some(first) == request.as_ref()))
            };
            if let Some(made) = slot
                .made
                .as_mut()
                .filter(|made| here || waits(&made.begun.says))
            {
                made.moved = true;
            }
            // What the line of one that is judged now waits for is not kept yet.
            if let Some(moved) = slot.runs.as_mut().filter(|_| here || ends) {
                *moved = true;
            }
        }
        let first = |pr: &PullRequestRef| !ends && self.is_new(pr);
        if let Some(pr) = &request
            && (event.change == Some(PrChange::Ready) || first(pr))
            && let Err(why) = self.is_open(pr).and_then(|open| match open {
                true => self.judges_beside(pr),
                false => Ok(()),
            })
        {
            tracing::warn!(%pr, %why, "co_watch::mergelooks: a request is not judged ahead");
        }
    }
}
