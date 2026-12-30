//! The company's approvals on GitHub of the pull requests that other people opened: each is given from the App's account
//! once every review of it approves its head, and taken back while somebody asks for changes there or holds it. Nothing is
//! merged.
//!
//! What GitHub shows is the record of what was given, so a daemon that starts anew gives no second one. Which of them the
//! duty took back it keeps itself: after one of these another is given as soon as it is due, and after one that a person
//! dismissed only once a newer review approves.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    fmt,
    io,
    mem,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicU64,
            Ordering,
        },
    },
    time::Duration,
};

use co_core::{
    At,
    MANAGER,
    PrState,
    PullRequestRef,
    Refusal,
    Sha,
    Whole as _,
};
use co_github::{
    ActError,
    Acting,
    Answers,
    Approval,
    GitHub,
    GitHubReview,
    ReviewState,
};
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
};
use co_store::{
    index::Index,
    roster::Absent,
    settings::Settings,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    duty::{
        Duty,
        News,
        PassError,
        STORE_REST,
        Tell,
        news::CountNews,
    },
    event::GitHubEvent,
    hook::Kind,
    prs::Hears,
    tried::{
        Tried,
        Tries,
        TryKey,
    },
};

/// How often every request is looked at anew: the owner's answer to a question comes without an event of its request.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// How soon a request that was not read, or whose approval did not go through, is looked at again.
const AGAIN: Duration = Duration::from_secs(5 * 60);

/// Who knows how far the reviews of a request are.
pub trait Rounds: Send + 'static {
    /// What the company's approval of `pr` comes to now.
    fn approval(&self, pr: &PullRequestRef) -> Result<Approval, Refusal>;
}

/// What hears of the requests that something happened to on GitHub.
#[derive(Clone)]
pub struct ApprovalNews {
    room: Arc<Room>,
    named: Arc<Mutex<BTreeSet<PullRequestRef>>>,
    heard: Arc<AtomicU64>,
}

impl ApprovalNews {
    /// What hears of them, and wakes who waits on `room`.
    pub fn of(room: Arc<Room>) -> ApprovalNews {
        ApprovalNews {
            room,
            named: Arc::default(),
            heard: Arc::default(),
        }
    }

    /// What wakes the duty: one of these events, a change of the tasks, whose verdicts it reads, or of what is held.
    fn wakes(&self) -> Box<dyn News> {
        let heard = Arc::clone(&self.heard);
        let count = move |room: &Room, mailroom: &Mailroom| {
            let moves = [heard.load(Ordering::SeqCst), room.moves(Part::Store)];
            (moves, ApprovalNews::held(mailroom))
        };
        Box::new(CountNews::since(None, &self.room, count))
    }

    /// The requests that a member holds.
    fn held(mailroom: &Mailroom) -> BTreeSet<PullRequestRef> {
        let holds = mailroom.holds_by_age().into_iter();
        holds.map(|hold| hold.pr.clone()).collect()
    }
}

impl Hears for ApprovalNews {
    /// A push, a draft marked ready, and a person's review or its end.
    fn hear(&self, event: &GitHubEvent) {
        let (Kind::PullRequest | Kind::PullRequestReview, Some(pr)) =
            (event.kind, event.request())
        else {
            return;
        };
        self.named.lock().whole().insert(pr);
        self.heard.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }
}

/// What the duty keeps of each request, over a restart too.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept(BTreeMap<PullRequestRef, KeptOf>);

/// What it keeps of one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct KeptOf {
    /// GitHub's numbers of the approvals that the duty took back, or tried to since they were last due.
    taken_back: BTreeSet<u64>,
    /// The commit at which GitHub refused each act: the lead heard of it, and it is asked no more there.
    refused: BTreeMap<Asked, Sha>,
}

impl KeptOf {
    /// Whether GitHub refused `asked` at `head`.
    fn refused(&self, asked: Asked, head: &Sha) -> bool {
        self.refused.get(&asked) == Some(head)
    }
}

/// An open request of a task.
struct Open {
    pr: PullRequestRef,
    /// Who hears of what GitHub refuses.
    lead: String,
    /// How many events its task has.
    events: usize,
}

impl Open {
    /// The open requests of `index`, each by the task it belongs to.
    fn all(index: &Index, gone: &Absent) -> Vec<Open> {
        let mut open = Vec::new();
        for task in &index.shared() {
            for pr in task.unsettled_prs() {
                let owner = index.task_of(&pr.into()).ok().flatten();
                if owner.is_some_and(|owner| owner.id == task.id) {
                    open.push(Open {
                        pr: pr.clone(),
                        lead: task.lead(gone).unwrap_or(MANAGER).to_owned(),
                        events: task.events.len(),
                    });
                }
            }
        }
        open
    }
}

/// What the duty asks of GitHub.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Asked {
    Given,
    TakenBack,
}

/// Why an approval does not stand as it should.
#[derive(Debug)]
enum Failed {
    /// GitHub says no to `asked` at `head`, and says it again.
    Refused {
        asked: Asked,
        head: Sha,
        why: String,
    },
    /// It is tried again.
    Later(String),
}

impl Failed {
    /// What `error` of `asked` at `head` comes to.
    fn of(error: &ActError, asked: Asked, head: &Sha) -> Failed {
        match error.refused() {
            true => Failed::Refused {
                asked,
                head: head.clone(),
                why: error.to_string(),
            },
            false => Failed::Later(error.to_string()),
        }
    }
}

/// What the lead of `pr` hears of a refusal.
struct Told<'t> {
    pr: &'t PullRequestRef,
    asked: Asked,
    head: &'t Sha,
    why: &'t str,
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Told {
            pr,
            asked,
            head,
            why,
        } = self;
        match asked {
            Asked::Given => writeln!(
                f,
                "**GitHub refuses the application's approval of {pr}** at {head}, which every review approves."
            )?,
            Asked::TakenBack => writeln!(
                f,
                "**The application's approval still stands on {pr}** at {head}, though somebody asks for changes \
                 or holds it: GitHub refuses to take it back. Ask whoever may to dismiss it there."
            )?,
        }
        write!(f, "It says: {why}\nIt is not tried again at this commit.")
    }
}

/// The duty: gives and takes back the App's approvals.
pub struct AppApprovals<G, A, R> {
    /// The staff, whose tasks and roster the pass reads.
    pub staff: Arc<KeptStaff>,
    /// The limits after which a member counts as gone.
    pub settings: Settings,
    /// GitHub, which tells who opened a request and what stands there.
    pub github: Arc<G>,
    /// Approves there, and dismisses.
    pub acting: A,
    /// How far the reviews are.
    pub rounds: R,
    /// What happened on GitHub.
    pub news: ApprovalNews,
    /// What the passes before found.
    pub looked: Looked,
}

/// What a pass leaves for the next one.
#[derive(Debug, Default)]
pub struct Looked {
    /// How many events the task of each request had at its last look: it stands as it did until another.
    events: HashMap<PullRequestRef, usize>,
    /// The requests that the App opened: GitHub takes no approval of theirs from it.
    ours: HashSet<PullRequestRef>,
    /// What was held at the last look.
    held: BTreeSet<PullRequestRef>,
    /// When every request is looked at anew.
    all: Option<Timestamp>,
    /// When something is to be tried again.
    again: Option<Timestamp>,
    tried: Vec<Tried>,
}

impl<G: GitHub, A: Acting, R: Rounds> AppApprovals<G, A, R> {
    /// Gives `pr` the approval that is due, or takes back those that are not, and notes in `kept` which.
    fn settle(&self, pr: &PullRequestRef, kept: &mut KeptOf) -> Result<(), Failed> {
        let approval = self.rounds.approval(pr);
        match approval.map_err(|error| Failed::Later(error.to_string()))? {
            Approval::Due { head, since } if !kept.refused(Asked::Given, &head) => self
                .give(pr, &head, since, kept)
                .map_err(|error| Failed::of(&error, Asked::Given, &head)),
            Approval::Undue { head } if !kept.refused(Asked::TakenBack, &head) => self
                .take_back(pr, &head, kept)
                .map_err(|error| Failed::of(&error, Asked::TakenBack, &head)),
            Approval::Due { .. } | Approval::Undue { .. } | Approval::Open => Ok(()),
        }
    }

    /// Has the App approve `head`, unless it did, or a person dismissed what it gave after the newest review, at `since`.
    fn give(
        &self,
        pr: &PullRequestRef,
        head: &Sha,
        since: At,
        kept: &mut KeptOf,
    ) -> Result<(), ActError> {
        let reviews = self.github.reviews(pr)?;
        // GitHub kept these, so whoever dismisses one from now on is a person.
        for standing in reviews.iter().filter(|review| review.approved_by_app()) {
            kept.taken_back.remove(&standing.id);
        }
        let given = |review: &GitHubReview| {
            review.by_app_at(head)
                && match review.state {
                    ReviewState::Approved => true,
                    ReviewState::Dismissed => {
                        !kept.taken_back.contains(&review.id)
                            && review.at.is_none_or(|at| at >= since)
                    }
                    _ => false,
                }
        };
        if !reviews.iter().any(given) {
            self.acting.approve(pr, head)?;
            tracing::info!(%pr, %head, "co_watch::appapprovals: approved");
        }
        Ok(())
    }

    /// Takes back each approval of the App's that stands, whatever commit it was given for.
    fn take_back(
        &self,
        pr: &PullRequestRef,
        head: &Sha,
        kept: &mut KeptOf,
    ) -> Result<(), ActError> {
        let reviews = self.github.reviews(pr)?;
        let standing = reviews.iter().filter(|review| review.approved_by_app());
        let standing: BTreeSet<u64> = standing.map(|review| review.id).collect();
        if standing.is_empty() {
            return Ok(());
        }
        // Noted first: where GitHub refuses one of them, those before it are gone all the same.
        kept.taken_back.extend(&standing);
        if self.acting.retract(pr, head, &standing)? {
            tracing::info!(%pr, %head, "co_watch::appapprovals: took the approval back");
        }
        Ok(())
    }
}

impl<G, A, R> Duty for AppApprovals<G, A, R>
where
    G: GitHub + Send + Sync + 'static,
    A: Acting + Send + 'static,
    R: Rounds,
{
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "app-approvals";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = Kept;
    type Error = PassError;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        let Looked { all, again, .. } = &self.looked;
        all.iter().chain(again).min().copied()
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(self.news.wakes()))
    }

    fn pass(&mut self, told: &mut Kept, now: Timestamp) -> Result<Vec<Tell>, PassError> {
        let set = self.settings.now();
        let mut open = self
            .staff
            .read(|index, roster| Open::all(index, &roster.gone(&set.limits)))?;
        let linked: HashSet<PullRequestRef> =
            open.iter().map(|one| one.pr.clone()).collect();
        told.0.retain(|pr, _| linked.contains(pr));
        self.looked.events.retain(|pr, _| linked.contains(pr));
        self.looked.ours.retain(|pr| linked.contains(pr));
        for pr in mem::take(&mut *self.news.named.lock().whole()) {
            self.looked.events.remove(&pr);
        }
        let held = self.news.room.read(ApprovalNews::held);
        for pr in self.looked.held.symmetric_difference(&held) {
            self.looked.events.remove(pr);
        }
        self.looked.held = held;
        if self.looked.all.is_none_or(|all| all <= now) {
            self.looked.events.clear();
            self.looked.all = Some(now + EVERY);
        }
        let Looked { events, ours, .. } = &self.looked;
        open.retain(|one| {
            !ours.contains(&one.pr) && events.get(&one.pr) != Some(&one.events)
        });
        self.looked.again = None;
        self.looked.tried.clear();
        if open.is_empty() {
            return Ok(Vec::new());
        }

        let prs: Vec<PullRequestRef> = open.iter().map(|one| one.pr.clone()).collect();
        let (heads, unread) = Answers::past_limit(self.github.heads(&prs), &prs)?.apart();
        let mut again = !unread.is_empty();
        let (mut tells, mut tries) = (Vec::new(), Tries::default());
        for Open { pr, lead, events } in open {
            let Some(head) = heads.get(&pr) else {
                continue;
            };
            if head.author.is_app() {
                self.looked.ours.insert(pr);
                continue;
            }
            let mut kept = told.0.remove(&pr).unwrap_or_default();
            let settled = match head.state == PrState::Open && !head.draft {
                true => self.settle(&pr, &mut kept),
                false => Ok(()),
            };
            let mut failed = None;
            match settled {
                Ok(()) => {}
                Err(Failed::Refused { asked, head, why }) => {
                    let said = Told {
                        pr: &pr,
                        asked,
                        head: &head,
                        why: &why,
                    };
                    tells.push(Tell::notice(&lead, said.to_string(), Wake::Now));
                    kept.refused.insert(asked, head);
                }
                Err(Failed::Later(why)) => failed = Some(why),
            }
            if kept != KeptOf::default() {
                told.0.insert(pr.clone(), kept);
            }
            tries.add(
                TryKey::of("approval", &pr),
                format!("the application's approval of {pr}"),
                &lead,
                failed.clone(),
            );
            match failed {
                Some(_) => again = true,
                None => {
                    self.looked.events.insert(pr, events);
                }
            }
        }
        self.looked.again = again.then(|| now + AGAIN);
        self.looked.tried = tries.all();
        Ok(tells)
    }

    fn tried(&self) -> &[Tried] {
        &self.looked.tried
    }
}
