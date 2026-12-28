//! The company's approvals on GitHub of the pull requests that other people opened: each is given from the App's account
//! once every review of it approves its head, and taken back once somebody asks for changes there. Nothing is merged.
//!
//! What GitHub shows is the record of what was given, so a daemon that starts anew gives no second one. After one that
//! somebody dismissed, another is given only once a newer review approves.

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
    Account,
    Doer,
    MANAGER,
    PrState,
    PullRequestRef,
    Refusal,
    Sha,
    Whole as _,
};
use co_github::{
    Act,
    ActError,
    Acting,
    Answers,
    Approval,
    GitHub,
    GitHubReview,
    ReviewState,
    Seen,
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
    },
};

/// How often every request is looked at anew: a hold or a question ends without an event of its request.
const EVERY: Duration = Duration::from_secs(15 * 60);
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

    /// What wakes the duty: one of these events, or a change of the tasks, whose verdicts it reads.
    fn wakes(&self) -> Box<dyn News> {
        let heard = Arc::clone(&self.heard);
        let count = move |room: &Room, _: &Mailroom| {
            [heard.load(Ordering::SeqCst), room.moves(Part::Store)]
        };
        Box::new(CountNews::since(None, &self.room, count))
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

/// The commits at which GitHub refused what the duty asked of a request, by the request: its lead heard of it, and it is
/// asked no more there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Refused(BTreeMap<PullRequestRef, Sha>);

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
#[derive(Clone, Copy, Debug)]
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
                "**The application's approval still stands on {pr}** at {head}, though a reviewer asks for changes: GitHub \
                 refuses to take it back. Ask whoever may to dismiss it there."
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
    /// When every request is looked at anew.
    all: Option<Timestamp>,
    /// When something is to be tried again.
    again: Option<Timestamp>,
    tried: Vec<Tried>,
}

impl<G: GitHub, A: Acting, R: Rounds> AppApprovals<G, A, R> {
    /// Gives `pr` the approval that is due, or takes back the one that is not.
    fn settle(&self, pr: &PullRequestRef, refused: Option<&Sha>) -> Result<(), Failed> {
        let later = |error: &dyn fmt::Display| Failed::Later(error.to_string());
        let approval = self.rounds.approval(pr).map_err(|e| later(&e))?;
        let act = |head: &Sha| Act::Approve {
            pr: pr.clone(),
            head: head.clone(),
        };
        match approval {
            Approval::Due { head, .. } | Approval::Undue { head }
                if refused == Some(&head) =>
            {
                Ok(())
            }
            Approval::Due { head, since } => {
                let reviews = self.github.reviews(pr).map_err(|e| later(&e))?;
                let given = |review: &GitHubReview| {
                    review.by_app_at(&head)
                        && match review.state {
                            ReviewState::Approved => true,
                            ReviewState::Dismissed => {
                                review.at.is_none_or(|at| at >= since)
                            }
                            _ => false,
                        }
                };
                match reviews.iter().any(given) {
                    true => Ok(()),
                    false => self.give(&act(&head), &head),
                }
            }
            Approval::Undue { head } => match self.acting.retract(&act(&head)) {
                Ok(taken) => {
                    if taken {
                        tracing::info!(%pr, %head, "co_watch::appapprovals: took the approval back");
                    }
                    Ok(())
                }
                Err(error) => Err(Failed::of(&error, Asked::TakenBack, &head)),
            },
            Approval::Open => Ok(()),
        }
    }

    /// Has the App do `act`, the approval of `head`.
    fn give(&self, act: &Act, head: &Sha) -> Result<(), Failed> {
        let doer = Doer::Account(Account::App);
        let before = self
            .acting
            .before(act, &doer, false)
            .map_err(|error| Failed::of(&error, Asked::Given, head))?;
        match self.acting.start(act, &doer, &before) {
            Seen::Done { .. } => {
                tracing::info!(page = %act.page(), %head, "co_watch::appapprovals: approved");
                Ok(())
            }
            Seen::NotDone { why } => Err(Failed::Refused {
                asked: Asked::Given,
                head: head.clone(),
                why,
            }),
            Seen::Waits { why, .. } | Seen::Unknown { why, .. } => {
                Err(Failed::Later(why))
            }
            Seen::Runs { link, .. } => Err(Failed::Later(format!("{link} runs"))),
        }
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
    type Told = Refused;
    type Error = PassError;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        let Looked { all, again, .. } = &self.looked;
        all.iter().chain(again).min().copied()
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(self.news.wakes()))
    }

    fn pass(
        &mut self,
        told: &mut Refused,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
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
            let settled = match head.state == PrState::Open && !head.draft {
                true => self.settle(&pr, told.0.get(&pr)),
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
                    told.0.insert(pr.clone(), head);
                }
                Err(Failed::Later(why)) => failed = Some(why),
            }
            tries.add(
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
