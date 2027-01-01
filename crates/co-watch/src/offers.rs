//! The merges that wait for nothing but the owner's word: each goes onto the owner's list by its author's merge line, and
//! comes off once the request's head is another one.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    mem,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
        atomic::{
            AtomicU64,
            Ordering,
        },
    },
    time::Duration,
};

use co_core::{
    DecisionId,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    Whole as _,
};
use co_github::{
    Answers,
    ByPr,
    GitHub,
    Unread,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        presses::PressedAct,
        record::{
            MergeLine,
            PrHold,
        },
        room::{
            Part,
            Room,
        },
    },
    msg::merge::{
        Returned,
        Whose,
    },
    send::Sending,
};
use co_store::{
    index::Index,
    task::{
        LinkedRequest,
        PassedFiles,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::{
    conflicts::WHOLE,
    duty::{
        Duty,
        News,
        PassError,
        Tell,
        news::CountNews,
    },
    event::GitHubEvent,
    hook::Kind,
    prs::Hears,
    turns::TurnServed,
};

/// The shortest sleep. A read is overdue only where no pass could run, which is no reason to turn without a pause.
const PAUSE: Duration = Duration::from_secs(60);
/// How long the duty sleeps while no request is to be read again: its news wakes it.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);
/// How long after GitHub was read for a request it is read again without an event, where none tells the change: GitHub
/// sends none once it has worked out whether one merges. A read that failed waits as long.
const AGAIN: SignedDuration = SignedDuration::from_mins(10);

/// Tells whose merge a line asks for.
pub trait Judges: Send + 'static {
    /// As GitHub and the store have it now.
    fn whose(&self, line: &MergeLine) -> Result<Whose, Refusal>;
}

/// The requests and the commits that GitHub's events named since the duty last looked.
#[derive(Default)]
pub(crate) struct Named {
    pub(crate) requests: BTreeSet<PullRequestRef>,
    pub(crate) commits: BTreeSet<(Repo, Sha)>,
    /// The repositories where checks ended on a commit that is no request's head, a branch's own, or where the look at the
    /// version that the main branch names ended.
    pub(crate) branches: BTreeSet<Repo>,
}

/// What hears of the requests with an open merge line.
#[derive(Clone)]
pub struct OfferNews {
    room: Arc<Room>,
    named: Arc<Mutex<Named>>,
    /// How many events of these requests came.
    heard: Arc<AtomicU64>,
}

impl OfferNews {
    /// What hears of those in `room`.
    pub fn of(room: Arc<Room>) -> OfferNews {
        OfferNews {
            room,
            named: Arc::default(),
            heard: Arc::default(),
        }
    }

    pub(crate) fn named(&self) -> MutexGuard<'_, Named> {
        self.named.lock().whole()
    }

    /// Has the lines read again that wait for something of the base of `repo`.
    pub fn base_moved(&self, repo: &Repo) {
        self.named().branches.insert(repo.clone());
        self.heard.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }

    /// Has the line on `pr` read again.
    pub fn moved(&self, pr: &PullRequestRef) {
        self.named().requests.insert(pr.clone());
        self.heard.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }

    /// What wakes a duty that follows them: an event of a request with a line, another line, hold or merge on the owner's
    /// list, or a change of the tasks, whose verdicts and switches it reads.
    pub(crate) fn wakes(&self) -> Box<dyn News> {
        let heard = Arc::clone(&self.heard);
        let count = move |room: &Room, mailroom: &Mailroom| {
            (
                Subject::logged(mailroom),
                mailroom.self_merge().is_some(),
                [heard.load(Ordering::SeqCst), room.moves(Part::Store)],
            )
        };
        Box::new(CountNews::since(None, &self.room, count))
    }
}

impl Hears for OfferNews {
    fn hear(&self, event: &GitHubEvent) {
        // The end of a run is told by an event of its own.
        if event.going {
            return;
        }
        // Only what a line asks for is kept, so that what nobody follows does not add up.
        let asked = self.room.read(|mailroom| {
            let mut listed = mailroom.offers().filter_map(|item| item.link.as_ref());
            let first =
                |line: &MergeLine| line.first().any(|first| first.repo == event.repo);
            listed.any(|pr| pr.repo == event.repo)
                || mailroom
                    .last_lines()
                    .any(|line| line.pr.repo == event.repo || first(line))
        });
        if !asked {
            return;
        }
        let mut named = self.named();
        named.requests.extend(event.request());
        if let Some(head) = &event.head {
            named.commits.insert((event.repo.clone(), head.clone()));
        }
        let checks = matches!(
            event.kind,
            Kind::CheckSuite | Kind::CheckRun | Kind::WorkflowRun
        );
        if checks && event.number.is_none() {
            named.branches.insert(event.repo.clone());
        }
        drop(named);
        self.heard.fetch_add(1, Ordering::SeqCst);
        self.room.wake();
    }
}

/// What GitHub's answer about a request was read for: another line, verdict, hold or pass of
/// a file, or the end of a press, makes it old.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Subject {
    /// The last open merge line of each member; of a followed one its author's alone, who alone asks for its merge. None
    /// where that was answered once the merge stood on the owner's list.
    lines: Vec<MergeLine>,
    /// How many entries the request's thread has.
    said: usize,
    /// The members' holds in its repository: only GitHub tells which others it joins.
    holds: Vec<PrHold>,
    /// Whether a press of an item on it runs, a member's own too, which keeps that where it is.
    pressed: bool,
    /// Whether a task that links it asks the owner about its merge, a closed one too.
    asks: bool,
    /// The files that a team lead let pass unread.
    passed: PassedFiles,
    /// The owner's decision that it names.
    decision: Option<DecisionId>,
}

impl Subject {
    /// Each request that a line or the owner's list asks about, as far as the log tells.
    fn logged(mailroom: &Mailroom) -> BTreeMap<PullRequestRef, Subject> {
        let listed = mailroom.offers().filter_map(|item| item.link.as_ref());
        let asked = mailroom.last_lines().map(|line| &line.pr);
        listed
            .chain(asked)
            .map(|pr| (pr.clone(), Subject::told(mailroom, pr)))
            .collect()
    }

    /// `pr` as far as the log tells.
    fn told(mailroom: &Mailroom, pr: &PullRequestRef) -> Subject {
        Subject {
            lines: mailroom.last_merge_lines(pr).cloned().collect(),
            said: 0,
            holds: mailroom.repo_holds(&pr.repo),
            pressed: mailroom
                .items_on(pr)
                .any(|item| mailroom.press(item.n).is_some_and(PressedAct::is_open)),
            asks: false,
            passed: PassedFiles::default(),
            decision: None,
        }
    }

    /// The same with what the tasks of `index` say of `pr`.
    fn follow(&mut self, index: &Index, pr: &PullRequestRef) {
        let on = pr.into();
        let task = index.task_of(&on).ok().flatten();
        let author = task.and_then(|task| task.prs.get(pr));
        self.lines.retain(|line| author == Some(&line.by));
        self.said = task.map_or(0, |task| task.thread(&on).len());
        self.asks = index.tasks().any(|task| task.asks_owner(pr));
        let passed = task.and_then(|task| task.lints_passed.get(pr));
        self.passed = passed.cloned().unwrap_or_default();
        self.decision = task
            .and_then(|task| task.request(pr))
            .and_then(LinkedRequest::decision);
    }

    /// `pr`, whether anybody asks for its merge or not, with what the tasks that `staff` holds say of it.
    pub(crate) fn on(
        room: &Room,
        staff: &KeptStaff,
        pr: &PullRequestRef,
    ) -> Result<Subject, Refusal> {
        let mut subject = room.read(|mailroom| Subject::told(mailroom, pr));
        staff.read(|index, _| subject.follow(index, pr))?;
        Ok(subject)
    }

    /// The last open line of a followed one's author.
    pub(crate) fn line(&self) -> Option<&MergeLine> {
        self.lines.first()
    }

    /// The same with what the tasks that `staff` holds say of each.
    pub(crate) fn followed(
        room: &Room,
        staff: &KeptStaff,
    ) -> Result<BTreeMap<PullRequestRef, Subject>, Refusal> {
        let mut followed = room.read(Subject::logged);
        staff.read(|index, _| {
            for (pr, subject) in &mut followed {
                subject.follow(index, pr);
            }
        })?;
        Ok(followed)
    }

    /// Whether one of GitHub's events that `named` holds is about the request `pr`, its line's head or what merges first.
    pub(crate) fn is_named(&self, pr: &PullRequestRef, named: &Named) -> bool {
        let commit = |sha: Sha| named.commits.contains(&(pr.repo.clone(), sha));
        let of_line = |line: &MergeLine| {
            line.first().any(|first| named.requests.contains(first))
                || line.sha.parse().is_ok_and(commit)
        };
        named.requests.contains(pr) || self.line().is_some_and(of_line)
    }
}

/// When GitHub was read for a request, or did not answer.
struct Read {
    subject: Subject,
    at: Timestamp,
    /// How long after that it is read again without an event; none where the company merges it, which no event changes.
    again: Option<SignedDuration>,
}

/// The duty.
pub struct Offers<G, J> {
    /// The staff, whose tasks hold the verdicts.
    pub staff: Arc<KeptStaff>,
    /// What writes on the owner's list, over the log that holds the lines.
    pub sending: Sending,
    /// GitHub, which tells each request's head.
    pub github: Arc<G>,
    /// What tells whose merge a line asks for.
    pub judge: J,
    /// What has the index of a head built first.
    pub turns: Arc<TurnServed>,
    /// What the routes heard.
    pub news: OfferNews,
    read: BTreeMap<PullRequestRef, Read>,
}

impl<G, J> Offers<G, J> {
    /// One that has read nothing yet.
    pub fn of(
        staff: Arc<KeptStaff>,
        sending: Sending,
        github: Arc<G>,
        judge: J,
        (news, turns): (OfferNews, Arc<TurnServed>),
    ) -> Offers<G, J> {
        Offers {
            staff,
            sending,
            github,
            judge,
            turns,
            news,
            read: BTreeMap::new(),
        }
    }

    /// Whether GitHub is to be read for `pr` at `now`, after the events that `named` it.
    fn is_due(
        &self,
        pr: &PullRequestRef,
        subject: &Subject,
        named: &Named,
        now: Timestamp,
    ) -> bool {
        let Some(read) = self.read.get(pr).filter(|read| read.subject == *subject) else {
            return true;
        };
        let heard = || subject.is_named(pr, named);
        read.again
            .is_some_and(|again| heard() || now.duration_since(read.at) >= again)
    }
}

impl<G, J: Judges> Offers<G, J> {
    /// Takes a merge of an older commit than `head` off the owner's list, and puts the one that `line` asks for there
    /// where it is the owner's and nothing else is missing, or tells its author what the line lacks, or the managers that the
    /// owner decided it or that they judge it. What the lints alone
    /// keep has its index built first from `now` on. Answers when it is read again without an event, never where the
    /// company merges it. A request without a `head` is not open.
    fn look(
        &self,
        pr: &PullRequestRef,
        subject: &Subject,
        head: Option<&Sha>,
        now: Timestamp,
    ) -> Result<Option<SignedDuration>, Refusal> {
        let Some(head) = head else {
            return Ok(Some(WHOLE));
        };
        self.sending.merge_moved(pr, head)?;
        let line = subject.line();
        let Some(line) = line.filter(|line| line.sha == head.as_str()) else {
            return Ok(Some(WHOLE));
        };
        // One that a decision carries leaves the list, and the decision may be named or judged after it went there. So
        // does one that a merge line put there, once the settings leave it to a manager or the company.
        let offered = |mailroom: &Mailroom| {
            let mut offers = mailroom.offers();
            mailroom.was_offered(pr, head)
                && !offers.any(|item| item.link.as_ref() == Some(pr))
        };
        if subject.decision.is_none() && self.sending.room.read(offered) {
            return Ok(Some(WHOLE));
        }
        match self.judge.whose(line)? {
            Whose::Company => self.sending.off_the_list(line).map(|_| None),
            Whose::NotYet => Ok(Some(WHOLE)),
            Whose::Unread => {
                self.turns.line_waits(line, now);
                Ok(Some(AGAIN))
            }
            Whose::Untold => Ok(Some(AGAIN)),
            Whose::Unsaid => self
                .sending
                .return_merge(line, Returned::Unsaid)
                .map(|()| Some(WHOLE)),
            Whose::Faulty(why) => self
                .sending
                .return_merge(line, Returned::Faulty(&why))
                .map(|()| Some(WHOLE)),
            Whose::Decided(decision) => self
                .sending
                .decided_merge(line, &decision)
                .map(|()| Some(WHOLE)),
            Whose::Manager(judgement) => self
                .sending
                .judged_merge(line, &judgement)
                .map(|()| Some(WHOLE)),
            Whose::Owner(offer) => {
                self.sending.offer_merge(line, *offer).map(|_| Some(WHOLE))
            }
        }
    }
}

impl<G: GitHub + Send + Sync + 'static, J: Judges> Duty for Offers<G, J> {
    const NAME: &'static str = "offers";
    const EVERY: Duration = IDLE;
    const PAUSE: Duration = PAUSE;
    type Told = ();
    type Error = PassError;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.read
            .values()
            .filter_map(|read| Some(read.at + read.again?))
            .min()
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(self.news.wakes()))
    }

    fn pass(&mut self, (): &mut (), now: Timestamp) -> Result<Vec<Tell>, PassError> {
        let mut due = Subject::followed(&self.sending.room, &self.staff)?;
        let named = mem::take(&mut *self.news.named());
        self.read.retain(|pr, _| due.contains_key(pr));
        due.retain(|pr, subject| self.is_due(pr, subject, &named, now));
        if due.is_empty() {
            return Ok(Vec::new());
        }
        let prs: Vec<PullRequestRef> = due.keys().cloned().collect();
        let (heads, unread, failed) =
            match Answers::past_limit(self.github.heads(&prs), &prs) {
                Ok(answers) => {
                    let (heads, unread) = answers.apart();
                    (heads, unread, None)
                }
                Err(error) => (ByPr::new(), Unread::default(), Some(error)),
            };
        if !unread.is_empty() {
            tracing::warn!(%unread, "co_watch::offers: they wait");
        }
        // One that does not read waits too: what stays wrong is not asked at each change.
        for (pr, subject) in due {
            let mut again = Some(AGAIN);
            if failed.is_none() && unread.why(&pr).is_none() {
                let head = heads.get(&pr).filter(|head| head.state == PrState::Open);
                let head = head.map(|head| head.sha.clone());
                again = self.look(&pr, &subject, head.as_ref(), now).unwrap_or_else(|error| {
                    tracing::warn!(%error, %pr, "co_watch::offers: whose merge it is is not known");
                    Some(AGAIN)
                });
            }
            let at = now;
            self.read.insert(pr, Read { subject, at, again });
        }
        failed.map_or(Ok(Vec::new()), |error| Err(error.into()))
    }
}
