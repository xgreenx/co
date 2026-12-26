//! What would keep each pull request from merging by itself, as it was judged last. A member who asks is answered from it,
//! and a merge never goes by it.

use std::collections::BTreeMap;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;

use co_core::{At, Clock, PullRequestRef, Refusal, Whole as _};
use co_messages::answer::{Answer, Asking};
use co_messages::members::KeptStaff;
use co_messages::messages::room::Room;
use co_messages::queue::{MergeLook, MergeLookRoute};
use jiff::{SignedDuration, Timestamp};

use crate::event::{GitHubEvent, PrChange};
use crate::hook::Kind;
use crate::offers::Subject;
use crate::prs::Hears;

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

/// A judgement that was made.
#[derive(Clone)]
struct Made {
    text: String,
    /// When it began.
    at: At,
    /// What the store and the log said of the request then.
    subject: Subject,
    /// Whether an event came since.
    moved: bool,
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
    ended: Condvar,
}

/// A judgement that began: whoever holds it ends it.
struct Begun {
    at: At,
    subject: Subject,
}

impl<J: LooksAtMerges> MergeLooks<J> {
    /// None yet, by `judge`.
    pub fn of(judge: J, room: Arc<Room>, staff: Arc<KeptStaff>, clock: Arc<dyn Clock + Send + Sync>) -> MergeLooks<J> {
        MergeLooks(Arc::new(Looks {
            judge,
            room,
            staff,
            clock,
            slots: Mutex::default(),
            ended: Condvar::new(),
        }))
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

    /// Begins to judge `pr` where what is kept of it `wants` that; none while somebody does.
    fn begins(&self, pr: &PullRequestRef, wants: impl FnOnce(&Slot) -> bool) -> Result<Option<Begun>, Refusal> {
        let subject = Subject::on(&self.0.room, &self.0.staff, pr)?;
        let mut slots = self.slots();
        let slot = slots.entry(pr.clone()).or_default();
        if slot.runs.is_some() || !wants(slot) {
            return Ok(None);
        }
        slot.runs = Some(false);
        Ok(Some(Begun {
            at: self.0.clock.now().into(),
            subject,
        }))
    }

    /// Has `judges` judge `pr`, which `begun` began, and keeps its words. Whoever waits for it goes on in any case.
    fn ends<T>(
        &self,
        pr: &PullRequestRef,
        begun: Begun,
        judges: impl FnOnce() -> Result<(T, String), Refusal>,
    ) -> Result<T, Refusal> {
        let looked = panic::catch_unwind(AssertUnwindSafe(judges));
        let mut slots = self.slots();
        let slot = slots.entry(pr.clone()).or_default();
        let moved = slot.runs.take().unwrap_or(true);
        slot.failed = match &looked {
            Ok(Ok((_, text))) => {
                slot.made = Some(Made {
                    text: text.clone(),
                    at: begun.at,
                    subject: begun.subject,
                    moved,
                });
                None
            }
            Ok(Err(why)) => Some(why.clone()),
            Err(_) => None,
        };
        drop(slots);
        self.0.ended.notify_all();
        looked
            .unwrap_or_else(|panicked| panic::resume_unwind(panicked))
            .map(|(found, _)| found)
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
            .spawn(move || looks.judges(&of, begun));
        if let Err(error) = started {
            self.slots().entry(pr.clone()).or_default().runs = None;
            self.0.ended.notify_all();
            return Err(Refusal::new(format!("{pr} is not judged: {error}")));
        }
        Ok(())
    }

    /// The last judgement of `pr`, with whether it is old by now.
    fn made(&self, pr: &PullRequestRef) -> Result<Option<(Made, bool)>, Refusal> {
        let Some(made) = self.slots().get(pr).and_then(|slot| slot.made.clone()) else {
            return Ok(None);
        };
        let age = self.0.clock.now().duration_since(Timestamp::from(made.at));
        let old = made.moved || age >= STANDS || made.subject != Subject::on(&self.0.room, &self.0.staff, pr)?;
        Ok(Some((made, old)))
    }

    /// The first judgement of `pr`, which the caller waits for; whoever else asks meanwhile waits for the same.
    fn first(&self, pr: &PullRequestRef) -> Result<Made, Refusal> {
        if let Some(begun) = self.begins(pr, |slot| slot.made.is_none())? {
            self.judges(pr, begun);
        }
        let runs = |slots: &mut BTreeMap<PullRequestRef, Slot>| slots.get(pr).is_some_and(|slot| slot.runs.is_some());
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

impl<J: LooksAtMerges> Answer<MergeLookRoute> for MergeLooks<J> {
    fn answer(&self, _: &Asking, pr: PullRequestRef) -> Result<MergeLook, Refusal> {
        if !self.is_linked(&pr)? {
            return Err(Refusal::new(format!(
                "{pr} is linked to no task, so it is not judged: `co pr link` links it"
            )));
        }
        let (made, old) = match self.made(&pr)? {
            Some(made) => made,
            None => (self.first(&pr)?, false),
        };
        if old {
            self.judges_beside(&pr)?;
        }
        Ok(MergeLook {
            text: made.text,
            at: made.at,
            old,
        })
    }
}

impl<J: LooksAtMerges> HearsComplete for MergeLooks<J> {
    /// Its author asks next what keeps it, so it is judged now, unless that was done and nothing changed since.
    fn complete(&self, pr: &PullRequestRef) {
        let judged = self.made(pr).and_then(|made| match made {
            Some((_, false)) => Ok(()),
            _ => self.judges_beside(pr),
        });
        if let Err(why) = judged {
            tracing::warn!(%pr, %why, "co_watch::mergelooks: a reviewed request is not judged");
        }
    }
}

impl<J: LooksAtMerges> Hears for MergeLooks<J> {
    /// An event of a request or of the checks on a branch of its repository makes its judgement old. One that is ready now and
    /// that a task links is judged at once, so that whoever asks first is answered.
    fn hear(&self, event: &GitHubEvent) {
        // The end of a run is told by an event of its own.
        if event.going {
            return;
        }
        let checks = matches!(event.kind, Kind::CheckSuite | Kind::CheckRun | Kind::WorkflowRun);
        let of_branch = checks && event.number.is_none();
        let request = event.request();
        for (pr, slot) in self.slots().iter_mut().filter(|(pr, _)| pr.repo == event.repo) {
            if of_branch || request.as_ref() == Some(pr) {
                let made = slot.made.as_mut().map(|made| &mut made.moved);
                made.into_iter().chain(&mut slot.runs).for_each(|moved| *moved = true);
            }
        }
        if let (Some(PrChange::Ready), Some(pr)) = (event.change, &request)
            && let Err(why) = self.is_linked(pr).and_then(|linked| match linked {
                true => self.judges_beside(pr),
                false => Ok(()),
            })
        {
            tracing::warn!(%pr, %why, "co_watch::mergelooks: a ready request is not judged");
        }
    }
}
