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
        atomic::{
            AtomicU64,
            Ordering,
        },
    },
    thread,
};

use co_core::{
    At,
    Clock,
    Group,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    Whole as _,
};
use co_github::Part;
use co_messages::{
    answer::{
        Answer,
        Asking,
    },
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        room::{
            Part as RoomPart,
            Room,
        },
    },
    queue::{
        MergeLook,
        MergeLookRoute,
    },
};
use co_store::{
    Comes,
    Does,
    Joint,
    Lack,
    LastMover,
    Mover,
    Movers,
    board::TellsCarried,
    task::Task,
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
    duty::{
        News,
        news::CountNews,
    },
    event::{
        GitHubEvent,
        PrChange,
    },
    hook::Kind,
    offers::Subject,
    prs::{
        Hears,
        HearsSettings,
    },
    state::{
        StateError,
        StateFile,
    },
    unseated::{
        LacksReviews,
        Missing,
        ReviewsJudged,
        TellsLacks,
    },
};

/// How long a judgement stands without an event: one may have been lost.
const STANDS: SignedDuration = SignedDuration::from_mins(10);

/// How long one stands while nobody asks and neither a reviewer nor the owner's answer is waited for: a round of reviews ends by time alone.
const RESTS: SignedDuration = SignedDuration::from_hours(1);

/// Reads a request on GitHub and judges it.
pub trait LooksAtMerges: Send + Sync + 'static {
    /// What the looks at several requests have in common; the default holds nothing, and a look reads it itself.
    type Ahead: Default;

    /// What a look at each of `prs` needs, asked in one go.
    fn ahead(&self, prs: &[PullRequestRef]) -> Self::Ahead;

    /// What would keep `pr` from merging by itself now, with what was read `ahead`.
    fn look(&self, pr: &PullRequestRef, ahead: &Self::Ahead) -> Result<Awaits, Refusal>;

    /// The rows of `pr`, by the tasks alone, where it holds some of other members beside its author's.
    fn joint(&self, pr: &PullRequestRef) -> Result<Option<Joint>, Refusal>;

    /// Those of `prs` that GitHub shows as merged or closed: a task hears of that some seconds later.
    fn ended(&self, prs: &[PullRequestRef]) -> Result<BTreeSet<PullRequestRef>, Refusal>;
}

/// What a request was found to wait for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Awaits {
    /// What keeps it from merging by itself, in words.
    pub text: String,
    /// Whose move it waits for.
    pub mover: Mover,
    /// All that it lacks.
    pub lacks: Vec<Lack>,
    /// Its newest commit; none where it was not read as far.
    pub head: Option<Sha>,
    /// Whether its merge line rings nobody: it says that it merges by itself, or whoever it asked put it off until the
    /// merge.
    pub silent: bool,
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

/// What events moved since a judgement began.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Moved {
    /// Nothing.
    Nothing,
    /// Something around the request alone: the branch it goes into, the checks there or another request.
    Around,
    /// The request itself.
    Own,
}

/// A judgement that was made.
#[derive(Clone)]
struct Made {
    awaits: Awaits,
    /// When it began, and what was said of the request then.
    begun: Begun,
    /// What events moved since.
    moved: Moved,
}

/// The words of a judgement, as they are kept for the next daemon.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Words {
    text: String,
    /// Whose move it waits for; none in those of an earlier version.
    mover: Option<Mover>,
    /// When it began.
    at: At,
}

/// What the store and the log say of a request.
#[derive(Clone, PartialEq, Eq)]
struct Says {
    subject: Subject,
    /// The owner's stop that holds its merge.
    stop: Option<String>,
    /// The reviews that it needs of others than its author.
    needs: Vec<Group>,
}

/// What is kept of one request.
#[derive(Default)]
struct Slot {
    made: Option<Made>,
    /// Why the last judgement was none, and when that was.
    failed: Option<(Refusal, At)>,
    /// Whether one is being made, and what events moved since it began.
    runs: Option<Moved>,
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
    /// Which reviews each request needs now.
    turns: Box<TellsCarried>,
    clock: Arc<dyn Clock + Send + Sync>,
    slots: Mutex<BTreeMap<PullRequestRef, Slot>>,
    /// The words of the last judgement of each open request. Those of the daemon before are old: what came since is not known.
    words: Mutex<StateFile<BTreeMap<PullRequestRef, Words>>>,
    /// The branches that requests go into, as the events of these named them.
    bases: Mutex<BTreeSet<(Repo, String)>>,
    ended: Condvar,
    /// How many events made a judgement old or asked for a first one.
    heard: AtomicU64,
}

/// A judgement that began.
#[derive(Clone)]
struct Begun {
    at: At,
    says: Says,
}

impl<J: LooksAtMerges> MergeLooks<J> {
    /// Those of the daemon before, kept at `path`, and each new one by `judge`; `turns` tells which reviews each needs.
    pub fn of(
        path: PathBuf,
        judge: J,
        room: Arc<Room>,
        (staff, turns): (Arc<KeptStaff>, Box<TellsCarried>),
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Result<MergeLooks<J>, StateError> {
        let words = StateFile::open_or_set_aside(path, |error| {
            tracing::error!(%error, "mergelooks: the kept judgements are set aside, and each request is judged anew");
        })?;
        Ok(MergeLooks(Arc::new(Looks {
            judge,
            room,
            staff,
            turns,
            clock,
            slots: Mutex::default(),
            words: Mutex::new(words),
            bases: Mutex::default(),
            ended: Condvar::new(),
            heard: AtomicU64::default(),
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
        let turns = (self.0.turns)();
        let (stop, needs) = self.0.staff.read(|index, roster| {
            let stop = roster.hold_of_merge(index.tasks(), pr);
            // One that several open tasks link has no turn.
            let task = index.task_of(&pr.into()).ok().flatten();
            let needed = task.map(|task| task.needed_now(pr, &*turns));
            let needs = needed.map(|needed| needed.of_others());
            (stop.map(ToString::to_string), needs.unwrap_or_default())
        })?;
        Ok(Says {
            subject: Subject::on(&self.0.room, &self.0.staff, pr)?,
            stop,
            needs,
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
        slot.runs = Some(Moved::Nothing);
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
        judges: impl FnOnce() -> Result<(T, Awaits), Refusal>,
    ) -> Result<T, Refusal> {
        let at = begun.at;
        let looked = panic::catch_unwind(AssertUnwindSafe(judges));
        let kept = self.before(pr).and_then(|words| words.mover);
        let mut slots = self.slots();
        let slot = slots.entry(pr.clone()).or_default();
        let lacks = |made: &Made| made.awaits.lacks.clone();
        let before = slot.made.as_ref().map(lacks);
        let moved = slot.runs.take().unwrap_or(Moved::Own);
        slot.failed = match &looked {
            Ok(Ok((_, awaits))) => {
                slot.made = Some(Made {
                    awaits: awaits.clone(),
                    begun,
                    moved,
                });
                None
            }
            Ok(Err(why)) => Some((why.clone(), at)),
            Err(_) => None,
        };
        let news = slot.made.as_ref().map(lacks) != before;
        drop(slots);
        self.0.ended.notify_all();
        if moved != Moved::Nothing || news {
            self.rings();
        }
        if let Ok(Ok((_, awaits))) = &looked {
            self.writes(pr, awaits.clone().at(at));
            if kept.as_ref() != Some(&awaits.mover) {
                self.0.room.moved(RoomPart::Movers);
            }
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

    /// Has the duty look that judges what is old.
    fn rings(&self) {
        self.0.heard.fetch_add(1, Ordering::SeqCst);
        self.0.room.wake();
    }

    /// What wakes that duty: a change of a task, which links requests and holds their reviews, a look at the open requests,
    /// whose files say which reviews each needs, and an event that made a judgement old.
    pub(crate) fn wakes(&self) -> Box<dyn News> {
        let looks = Arc::clone(&self.0);
        let count = move |room: &Room, _: &Mailroom| {
            [
                room.moves(RoomPart::Store),
                room.moves(RoomPart::Looks),
                looks.heard.load(Ordering::SeqCst),
            ]
        };
        Box::new(CountNews::since(None, &self.0.room, count))
    }

    /// When the judgement in `slot` is made anew though nothing told of a change.
    fn stands_until(slot: &Slot) -> Option<Timestamp> {
        if let Some((_, at)) = &slot.failed {
            return Some(Timestamp::from(*at) + STANDS);
        }
        let made = slot.made.as_ref()?;
        let rests = match made.awaits.mover {
            // No event tells of the owner's answer.
            Mover::Reviewers(_) | Mover::Nobody(Comes::Answer) => STANDS,
            _ => RESTS,
        };
        Some(Timestamp::from(made.begun.at) + rests)
    }

    /// Whether the duty judges `pr` now: never judged by this daemon, or something of it changed, or that was long ago.
    fn is_due(&self, pr: &PullRequestRef) -> Result<bool, Refusal> {
        let now = self.0.clock.now();
        let says = self.says(pr)?;
        let slots = self.slots();
        let Some(slot) = slots.get(pr) else {
            return Ok(true);
        };
        if slot.runs.is_some() {
            return Ok(false);
        }
        let late = Self::stands_until(slot).is_none_or(|until| until <= now);
        let changed = |made: &Made| !made.names_the_mover() || made.begun.says != says;
        Ok(late || slot.failed.is_none() && slot.made.as_ref().is_some_and(changed))
    }

    /// The same as [`MergeLooks::found`], for whoever is told of it: a merge line whose reader parked it until the
    /// merge rings nobody any more.
    pub(crate) fn to_tell(&self) -> Vec<(PullRequestRef, Option<Awaits>)> {
        let mut found = self.found();
        self.0.room.read(|mailroom| {
            for (pr, awaits) in &mut found {
                if let Some(awaits) = awaits {
                    awaits.silent |= mailroom.is_merge_parked(pr);
                }
            }
        });
        found
    }

    /// What each request that is judged was found to wait for; none where it was not read, or something changed since.
    pub(crate) fn found(&self) -> Vec<(PullRequestRef, Option<Awaits>)> {
        let slots = self.slots();
        let found = |slot: &Slot| {
            let made = slot.made.as_ref().filter(|made| made.names_the_mover())?;
            slot.failed.is_none().then(|| made.awaits.clone())
        };
        slots
            .iter()
            .map(|(pr, slot)| (pr.clone(), found(slot)))
            .collect()
    }

    /// What judges the requests.
    pub(crate) fn judge(&self) -> &J {
        &self.0.judge
    }

    /// When the next judgement is due though nothing tells of a change; none where there is none.
    pub(crate) fn next(&self) -> Option<Timestamp> {
        self.slots()
            .values()
            .filter(|slot| slot.runs.is_none())
            .filter_map(Self::stands_until)
            .min()
    }

    /// Judges each open request of an open task that is due, one after the other, with what they have in common read once.
    pub(crate) fn judges_due(&self) -> Result<(), Refusal> {
        let linked: BTreeSet<PullRequestRef> = self.0.staff.read(|index, _| {
            let open = index.tasks().filter(|task| task.open());
            open.flat_map(Task::unsettled_prs).cloned().collect()
        })?;
        // One that ended waits for nobody, and its judgement would come due for ever.
        self.slots()
            .retain(|pr, slot| slot.runs.is_some() || linked.contains(pr));
        let mut due = Vec::new();
        for pr in linked {
            if self.is_due(&pr)? && self.is_open(&pr)? {
                due.push(pr);
            }
        }
        let ahead = match due.as_slice() {
            [] | [_] => J::Ahead::default(),
            several => self.0.judge.ahead(several),
        };
        for pr in &due {
            if self.is_open(pr)?
                && let Some(begun) = self.begins(pr, |_| true)?
            {
                self.judges(pr, begun, &ahead);
            }
        }
        Ok(())
    }

    /// Gives what `judges` finds of `pr`, and keeps its words, unless somebody judges it for a member right now.
    pub fn keeps<T>(
        &self,
        pr: &PullRequestRef,
        judges: impl FnOnce() -> Result<(T, Awaits), Refusal>,
    ) -> Result<T, Refusal> {
        match self.begins(pr, |_| true)? {
            Some(begun) => self.ends(pr, begun, judges),
            None => judges().map(|(found, _)| found),
        }
    }

    /// Judges `pr`, which `begun` began, with what was read `ahead`.
    fn judges(&self, pr: &PullRequestRef, begun: Begun, ahead: &J::Ahead) {
        let looked = self.ends(pr, begun, || Ok(((), self.0.judge.look(pr, ahead)?)));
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
        let started =
            thread::Builder::new()
                .name("merge look".to_owned())
                .spawn(move || {
                    Part::here().does(|| looks.judges(&of, begun, &J::Ahead::default()))
                });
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
        Ok(made.moved != Moved::Nothing
            || age >= STANDS
            || made.begun.says != self.says(pr)?)
    }

    /// The first judgement of `pr`, which the caller waits for; whoever else asks meanwhile waits for the same.
    fn first(&self, pr: &PullRequestRef) -> Result<Made, Refusal> {
        if let Some(begun) = self.begins(pr, |slot| slot.made.is_none())? {
            self.judges(pr, begun, &J::Ahead::default());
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
                .map(|(why, _)| why)
                .unwrap_or_else(|| Refusal::new(format!("{pr} was not judged")))),
        }
    }
}

impl Made {
    /// Whether whose move it is still stands: what moves around a request takes no step from its author that they owe in any
    /// case, such as the end of a draft. The author stays the same, not always the step: a merge beside it may bring a conflict,
    /// which goes first. A hand-in is looked at anew, since a request that conflicts would be handed in for nothing.
    fn names_the_mover(&self) -> bool {
        match self.moved {
            Moved::Nothing => true,
            Moved::Own => false,
            Moved::Around => match &self.awaits.mover {
                Mover::Author(Does::Finish | Does::Answer | Does::Review) => true,
                Mover::Author(Does::Solve | Does::Mend | Does::Clear | Does::HandIn)
                | Mover::Reviewers(_)
                | Mover::Lead
                | Mover::Holder
                | Mover::Merger
                | Mover::Manager
                | Mover::Owner
                | Mover::Nobody(_) => false,
            },
        }
    }
}

impl Slot {
    /// Takes in what an event `moved`: whether the duty has something to judge anew now.
    fn moves(&mut self, moved: Moved) -> bool {
        if moved == Moved::Nothing {
            return false;
        }
        if let Some(runs) = &mut self.runs {
            *runs = moved.max(*runs);
        }
        let made = self.made.as_mut().is_some_and(|made| {
            made.moved = moved.max(made.moved);
            !made.names_the_mover()
        });
        made || self.runs.is_some()
    }

    /// The commit that was judged; none where it was not read as far.
    fn head(&self) -> Option<&Sha> {
        self.made.as_ref()?.awaits.head.as_ref()
    }
}

impl Awaits {
    /// The words of it for the next daemon, where it was judged `at` a moment.
    fn at(self, at: At) -> Words {
        Words {
            text: self.text,
            mover: Some(self.mover),
            at,
        }
    }
}

impl<J: LooksAtMerges> Movers for MergeLooks<J> {
    fn mover(&self, pr: &PullRequestRef) -> Option<LastMover> {
        let Some(made) = self.made(pr) else {
            let mover = self.before(pr)?.mover?;
            return Some(LastMover { mover, old: true });
        };
        // What cannot be read may have changed.
        let same = self.says(pr).is_ok_and(|says| says == made.begun.says);
        Some(LastMover {
            old: !made.names_the_mover() || !same,
            mover: made.awaits.mover,
        })
    }
}

impl<J: LooksAtMerges> TellsLacks for MergeLooks<J> {
    fn lacks(&self) -> BTreeMap<PullRequestRef, ReviewsJudged> {
        let judged = |awaits: Awaits| {
            let approves = awaits.lacks.into_iter().filter(|lack| lack.approve);
            let approves: Vec<Lack> = approves.collect();
            let answers = match approves.iter().all(|lack| lack.answers > 0) {
                true => approves.iter().map(|lack| lack.answers).sum(),
                false => 0,
            };
            let approves = approves.into_iter();
            let groups = approves.filter_map(|lack| match lack.mover {
                Mover::Reviewers(groups) => Some(groups),
                _ => None,
            });
            match Missing::of(groups) {
                Some(missing) => ReviewsJudged::Lacks(LacksReviews {
                    head: awaits.head,
                    missing,
                    answers,
                }),
                None => ReviewsJudged::Whole,
            }
        };
        let found = self.found().into_iter();
        found
            .map(|(pr, awaits)| (pr, awaits.map_or(ReviewsJudged::Old, judged)))
            .collect()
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
                (made.awaits.at(made.begun.at), old)
            }
            (None, Some(before)) => (before, true),
            (None, None) => {
                let made = self.first(&pr)?;
                let old = self.is_old(&pr, &made)?;
                (made.awaits.at(made.begun.at), old)
            }
        };
        // A look that succeeds takes it out, so it is newer than the words.
        let failed = self.slots().get(&pr).and_then(|slot| slot.failed.clone());
        if old {
            self.judges_beside(&pr)?;
        }
        Ok(MergeLook {
            text: words.text,
            mover: words.mover,
            at: words.at,
            old,
            failed: failed.map(|(why, _)| why.reason().to_owned()),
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
            slot.moves(Moved::Own);
        }
        self.rings();
    }
}

impl<J: LooksAtMerges> HearsSettings for MergeLooks<J> {
    /// Has the duty judge anew each request that needs other reviews now.
    fn settings_moved(&self) {
        self.rings();
    }
}

impl<J: LooksAtMerges> Hears for MergeLooks<J> {
    /// What an event may change of a judgement makes that old: one of the request itself, of the checks at its commit or at
    /// one where no request is known to stand, a push to a branch that requests go into, and the end of another request
    /// there or of one that its line waits for. One that a task links is judged at once where it is ready now, or was never
    /// judged and did not end, so that whoever asks first is answered.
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
        let unnumbered = checks && event.number.is_none();
        let mut slots = self.slots();
        // GitHub names no request where several stand at the commit, or one that ended.
        let is_at = |pr: &PullRequestRef, slot: &Slot| {
            pr.repo == event.repo
                && event.head.is_some()
                && slot.head() == event.head.as_ref()
        };
        let names_one = slots.iter().any(|(pr, slot)| is_at(pr, slot));
        let of_all = ends || is_base || unnumbered && !names_one;
        let mut old = false;
        for (pr, slot) in slots.iter_mut() {
            let here = pr.repo == event.repo;
            // One that is judged now, or was not read as far, may stand at the commit too.
            let unread = slot.runs.is_some() || slot.head().is_none();
            let own = request.as_ref() == Some(pr)
                || here && unnumbered && (is_at(pr, slot) || unread);
            let waits = |made: &Made| {
                let mut lines = made.begun.says.subject.line().into_iter();
                lines
                    .any(|line| line.first().any(|first| Some(first) == request.as_ref()))
            };
            // What the line of one that is judged now waits for is not kept yet.
            let after =
                ends && (slot.runs.is_some() || slot.made.as_ref().is_some_and(waits));
            let moved = match own {
                true => Moved::Own,
                false if here && of_all || after => Moved::Around,
                false => Moved::Nothing,
            };
            old |= slot.moves(moved);
        }
        drop(slots);
        if old {
            self.rings();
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
