//! Requests that wait for a review nobody was called for: the merge lacks the approve of a role, and there is neither a
//! seat for that role nor a reason why none is open. The lead of its task is asked once, [`Waits::alone`] after it was
//! seen first. A seat, a reason or a new commit takes that ask back.

use std::{
    collections::BTreeMap,
    io,
    mem,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    ChangeName,
    Group,
    MANAGER,
    PullRequestRef,
    Sha,
    ShortSha as _,
};
use co_github::AsTold;
use co_ledger::gripes::Minutes;
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        record::Wake,
        room::{
            Part,
            Room,
        },
    },
    msg::notices::WatcherSends,
};
use co_store::{
    Mover,
    board::TellsCarried,
    settings::Settings,
    task::{
        Task,
        Turn,
    },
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
    calls::CallBoard,
    duty::{
        Duty,
        News,
        PassError,
        STORE_REST,
        Tell,
        news::CountNews,
    },
};

/// How often the requests are gone through though nothing told of a change: no event tells of a reason that ended.
const EVERY: Duration = Duration::from_secs(5 * 60);

/// The reviews that a request lacks at a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LacksReviews {
    /// The commit; none where it is not known.
    pub head: Option<Sha>,
    /// The groups whose approve the merge lacks.
    pub groups: Vec<Group>,
}

impl LacksReviews {
    /// What the thread of `pr` of `task` says that it lacks at `now`; none where the next move is no reviewer's.
    fn told(
        task: &Task,
        pr: &PullRequestRef,
        (mut told, now): (AsTold<'_>, Timestamp),
    ) -> Option<LacksReviews> {
        let Ok(turn) = task.turns(&mut told).turn(pr);
        let turn = turn?;
        let Some(Mover::Reviewers(groups)) = turn.mover(now.into()) else {
            return None;
        };
        Some(LacksReviews {
            head: turn.sha,
            groups,
        })
    }
}

/// Tells which reviews each request lacks, as `co pr state` judges it.
pub trait TellsLacks: Send + Sync {
    /// Those of each request that was judged; none for one whose judgement is old or failed.
    fn lacks(&self) -> BTreeMap<PullRequestRef, Option<LacksReviews>>;
}

/// The duty: one pass once a seat, a task or a judgement changed.
pub struct Unseated {
    /// The staff, whose tasks link the requests.
    pub staff: Arc<KeptStaff>,
    /// Takes an ask back.
    pub sends: WatcherSends,
    /// Who of the staff is gone.
    pub settings: Settings,
    /// The open seats, and what keeps others closed.
    pub board: CallBoard,
    /// Which reviews the requests lack.
    pub lacks: Arc<dyn TellsLacks>,
    /// Which verdicts of earlier commits count, for a request that was never judged.
    pub carried: Box<TellsCarried>,
    /// When the next lead is asked.
    pub next: Option<Timestamp>,
}

/// The requests that lack a seat without a reason, as the last pass over the known seats found them. The
/// version that serves reads this of the next one in its trial.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnseatedTold {
    /// How many open requests that pass went through; none before the first one.
    looked: Option<usize>,
    requests: BTreeMap<PullRequestRef, Unseen>,
}

impl UnseatedTold {
    /// How many open requests the last pass went through; none where the seats were never known.
    pub fn looked(&self) -> Option<usize> {
        self.looked
    }

    /// Each that lacks a seat without a reason.
    pub fn requests(&self) -> impl Iterator<Item = &PullRequestRef> {
        self.requests.keys()
    }
}

/// One of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Unseen {
    head: Option<Sha>,
    /// Since when it is seen so at that commit.
    since: At,
    /// What its lead was asked; none until then.
    told: Option<String>,
}

/// An open request, as far as its reviews go.
struct Open {
    pr: PullRequestRef,
    /// Who leads its task.
    lead: String,
    /// What its thread says that it lacks; none where it lacks no review.
    thread: Option<LacksReviews>,
}

impl Unseated {
    /// The open requests of the open tasks, but for those that several of these link: no seat opens for one, which its take
    /// says. The thread is read of those alone that are not among `judged`.
    fn open(
        &self,
        judged: &BTreeMap<PullRequestRef, Option<LacksReviews>>,
        now: Timestamp,
    ) -> Result<Vec<Open>, PassError> {
        let limits = &self.settings.now().limits;
        let carried = (self.carried)();
        let told = AsTold((*carried).as_ref());
        Ok(self.staff.read(|index, roster| {
            let gone = roster.gone(limits);
            let unsettled = index.unsettled().filter(|one| one.task.open());
            let open = unsettled.filter_map(|one| {
                let pr = one.pr()?;
                let thread = match judged.contains_key(pr) {
                    true => None,
                    false => LacksReviews::told(one.task, pr, (told, now)),
                };
                Some(Open {
                    pr: pr.clone(),
                    lead: one.task.lead(&gone).unwrap_or(MANAGER).to_owned(),
                    thread,
                })
            });
            open.collect()
        })?)
    }

    /// What the lead of a request reads that lacked `groups` for `alone`.
    fn asks(pr: &PullRequestRef, lacks: &LacksReviews, alone: Minutes) -> String {
        let of = Turn::positions(&lacks.groups);
        let at = lacks.head.as_ref();
        let at = at.map_or_else(String::new, |sha| format!(", at `{}`", sha.short_sha()));
        format!(
            "{pr} lacks a review as {of}{at}, and for {} minutes `co` has neither an open seat for it nor a reason why none is \
             open. That is a fault of `co`: nobody was called.\nAsk for the review: `co msg send {pr}#<role> --verdict {pr} \
             --body-file -`. And tell who works on `co` of it. A seat, a reason or a new commit ends this ask.",
            alone.0
        )
    }
}

impl Duty for Unseated {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "unseated";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = UnseatedTold;
    type Error = PassError;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.next
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let count = |room: &Room, _: &Mailroom| {
            [Part::Store, Part::Seats, Part::Movers].map(|part| room.moves(part))
        };
        Ok(Some(Box::new(CountNews::since(
            None,
            &self.sends.room,
            count,
        ))))
    }

    fn pass(
        &mut self,
        told: &mut UnseatedTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        self.next = None;
        // What the daemon before saw stands until the seats are known.
        if !self.board.is_filled() {
            return Ok(Vec::new());
        }
        let alone = self.board.times().alone;
        let mut judged = self.lacks.lacks();
        let mut before = mem::take(&mut told.requests);
        let mut tells = Vec::new();
        let open = self.open(&judged, now)?;
        told.looked = Some(open.len());
        for Open { pr, lead, thread } in open {
            let lacks = match judged.remove(&pr) {
                Some(Some(lacks)) => Some(lacks).filter(|lacks| !lacks.groups.is_empty()),
                // It is judged again soon.
                Some(None) => {
                    let known = before.remove(&pr);
                    told.requests.extend(known.map(|known| (pr, known)));
                    continue;
                }
                None => thread,
            };
            let unseated = lacks.and_then(|lacks| {
                let groups = self
                    .board
                    .unseated(&ChangeName::from(pr.clone()), &lacks.groups)?;
                Some(LacksReviews { groups, ..lacks })
            });
            let Some(lacks) = unseated else {
                continue;
            };
            // One of an older commit stays behind, and its ask is taken back.
            let same = before
                .get(&pr)
                .is_some_and(|before| before.head == lacks.head);
            let same = same.then(|| before.remove(&pr)).flatten();
            let mut unseen = same.unwrap_or_else(|| Unseen {
                head: lacks.head.clone(),
                since: now.into(),
                told: None,
            });
            if unseen.told.is_none() {
                let due = Timestamp::from(unseen.since) + SignedDuration::from(alone);
                if due <= now {
                    let text = Unseated::asks(&pr, &lacks, alone);
                    tells.push(Tell::owed(lead, &text, Wake::Now));
                    unseen.told = Some(text);
                } else {
                    self.next = Some(self.next.map_or(due, |next| next.min(due)));
                }
            }
            told.requests.insert(pr, unseen);
        }
        let stands = |text: &String| {
            told.requests
                .values()
                .any(|unseen| unseen.told.as_ref() == Some(text))
        };
        for text in before.into_values().filter_map(|unseen| unseen.told) {
            if !stands(&text) {
                self.sends.take_back(&text)?;
            }
        }
        Ok(tells)
    }
}
