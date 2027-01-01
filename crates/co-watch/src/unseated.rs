//! Requests that wait for a review nobody was called for: the merge lacks the approve of a role, and there is neither a
//! seat for that role nor a reason why none is open. The lead of its task is asked once, [`Waits::alone`] after it was
//! seen first; an ask for the verdict that it sends to the role then opens the seat. A seat, a reason or a new commit takes
//! that ask back.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    io,
    iter,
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
    TEAM_LEAD,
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
        TellsTurns,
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
    /// Whose approve the merge lacks.
    pub missing: Missing,
    /// How many answers of its author wait for the judgement of these, where that is all that their approves lack; else 0.
    pub answers: usize,
}

/// The answers that a lead reads of.
#[derive(Clone, Copy, Debug)]
enum Answers {
    /// So many.
    These(usize),
    /// Some of those that wait: others wait for a role that has its seat.
    Part,
}

impl fmt::Display for Answers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Answers::These(answers) => write!(f, "{answers} answer(s)"),
            Answers::Part => f.write_str("answers"),
        }
    }
}

/// Whose approve a merge lacks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    /// One of each of these groups, of which there is one at least.
    Of(Vec<Group>),
    /// Any reviewer's: nothing names a role.
    Any,
}

impl Missing {
    /// What `lacks` say together, each group once: a lack that names no group is of any reviewer. None where there is no lack.
    pub fn of(lacks: impl IntoIterator<Item = Vec<Group>>) -> Option<Missing> {
        let mut lacks = lacks.into_iter().peekable();
        lacks.peek()?;
        let groups: BTreeSet<Group> = lacks.flatten().collect();
        Some(match groups.is_empty() {
            true => Missing::Any,
            false => Missing::Of(groups.into_iter().collect()),
        })
    }
}

/// How the reviews of a request were judged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewsJudged {
    /// It lacks no review.
    Whole,
    /// It lacks these.
    Lacks(LacksReviews),
    /// The judgement is old or failed, and the next one comes soon.
    Old,
}

impl LacksReviews {
    /// What the thread of `pr` of `task` says that it lacks at `now`; none where the next move is no reviewer's.
    fn told(
        task: &Task,
        pr: &PullRequestRef,
        (told, now): (&dyn TellsTurns, Timestamp),
    ) -> Option<LacksReviews> {
        let mut carry = AsTold(told.as_ref());
        let Ok(turn) = task.turns(&mut carry).by(told).turn(pr);
        let turn = turn?;
        let Some(Mover::Reviewers(groups)) = turn.mover(now.into()) else {
            return None;
        };
        Some(LacksReviews {
            head: turn.sha,
            missing: Missing::of(iter::once(groups))?,
            answers: 0,
        })
    }
}

/// Tells which reviews each request lacks, as `co pr state` judges it.
pub trait TellsLacks: Send + Sync {
    /// Those of each request that was judged.
    fn lacks(&self) -> BTreeMap<PullRequestRef, ReviewsJudged>;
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
    /// Of how many of those it is not known whether a seat is open, as GitHub or their task did not tell how they stand.
    unread: usize,
    requests: BTreeMap<PullRequestRef, Unseen>,
}

impl UnseatedTold {
    /// How many open requests the last pass went through; none where the seats were never known.
    pub fn looked(&self) -> Option<usize> {
        self.looked
    }

    /// Of how many of those nothing told how they stand, so that a seat which they lack is not seen.
    pub fn unread(&self) -> usize {
        self.unread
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
    /// The groups that nobody was called for.
    groups: Vec<Group>,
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
        judged: &BTreeMap<PullRequestRef, ReviewsJudged>,
        now: Timestamp,
    ) -> Result<Vec<Open>, PassError> {
        let limits = &self.settings.now().limits;
        let carried = (self.carried)();
        Ok(self.staff.read(|index, roster| {
            let gone = roster.gone(limits);
            let unsettled = index.unsettled().filter(|one| one.task.open());
            let open = unsettled.filter_map(|one| {
                let pr = one.pr()?;
                let thread = match judged.contains_key(pr) {
                    true => None,
                    false => LacksReviews::told(one.task, pr, (&*carried, now)),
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

    /// What the lead of a request reads that lacked the approves of `groups` at `head` for `alone`, or the judgement by them of
    /// `answers`. Leads give theirs without a seat, and no message waits for one at a review.
    fn asks(
        pr: &PullRequestRef,
        (groups, head, answers): (&[Group], Option<&Sha>, Option<Answers>),
        alone: Minutes,
    ) -> String {
        let of = Turn::positions(groups);
        let at =
            head.map_or_else(String::new, |sha| format!(", at `{}`", sha.short_sha()));
        let firsts = groups.iter().filter_map(|group| group.first());
        let calls: Vec<String> = firsts
            .map(|role| match role.as_str() {
                TEAM_LEAD => format!("the {TEAM_LEAD} of its task gives theirs without a seat, by `co verdict`"),
                role => format!("`co msg send {pr}#{role} --verdict {pr} --body-file -` opens the seat of the {role}"),
            })
            .collect();
        let lacks = match answers {
            None => format!("lacks a review as {of}"),
            Some(answers) => format!(
                "has {answers} of its author that wait for the judgement of {of}, which comes with their next approve"
            ),
        };
        format!(
            "{pr} {lacks}{at}, and for {} minutes `co` has neither an open seat for it nor a reason why none is \
             open. That is a fault of `co`: nobody was called.\nCall for it: {}. And tell who works on `co` of it. A seat, a \
             reason or a new commit ends this ask.",
            alone.0,
            calls.join("; ")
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
        told.unread = 0;
        for Open { pr, lead, thread } in open {
            let change = ChangeName::from(pr.clone());
            told.unread += usize::from(self.board.is_unread(&change));
            let lacks = match judged.remove(&pr) {
                Some(ReviewsJudged::Lacks(lacks)) => Some(lacks),
                Some(ReviewsJudged::Whole) => None,
                Some(ReviewsJudged::Old) => {
                    let known = before.remove(&pr);
                    told.requests.extend(known.map(|known| (pr, known)));
                    continue;
                }
                None => thread,
            };
            let unseated = lacks.and_then(|lacks| {
                let all = match &lacks.missing {
                    Missing::Of(groups) => groups.len(),
                    Missing::Any => 1,
                };
                let groups = self.board.unseated(&change, lacks.missing)?;
                let answers = (lacks.answers > 0).then_some(match groups.len() == all {
                    true => Answers::These(lacks.answers),
                    false => Answers::Part,
                });
                Some((lacks.head, groups, answers))
            });
            let Some((head, groups, answers)) = unseated else {
                continue;
            };
            // One of an older commit stays behind, and its ask is taken back.
            let same = before.get(&pr).is_some_and(|before| before.head == head);
            let same = same.then(|| before.remove(&pr)).flatten();
            let mut unseen = same.unwrap_or_else(|| Unseen {
                head: head.clone(),
                since: now.into(),
                told: None,
                groups: Vec::new(),
            });
            if unseen.told.is_none() {
                let due = Timestamp::from(unseen.since) + SignedDuration::from(alone);
                if due <= now {
                    let text =
                        Unseated::asks(&pr, (&groups, head.as_ref(), answers), alone);
                    tells.push(Tell::owed(lead, &text, Wake::Now));
                    unseen.told = Some(text);
                } else {
                    self.next = Some(self.next.map_or(due, |next| next.min(due)));
                }
            }
            unseen.groups = groups;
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
        let named = told
            .requests
            .iter()
            .filter(|(_, unseen)| unseen.told.is_some());
        let named = named.map(|(pr, unseen)| (pr.clone().into(), unseen.groups.clone()));
        if self.board.names(named.collect()) {
            self.sends.room.moved(Part::Seats);
        }
        Ok(tells)
    }
}
