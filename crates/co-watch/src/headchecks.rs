//! How the checks at the head of each PR stand, read from GitHub once for all who ask. An answer stands until an event
//! moves it, it is [`PERIOD`] old, or [`STANDS`] where GitHub announces its next change, or the head's wait for its first
//! workflow ends. While checks run, the first red one moves it, and after that the end of a suite; once all have ended,
//! any event of a check does, as a rerun starts. A request that ends, or is a draft no more, moves nothing at the same
//! head and base. A workflow's run moves nothing: its suite tells of its end, and its checks of its start.

use crate::{
    event::{
        GitHubEvent,
        PrChange,
    },
    hook::Kind,
    prs::Hears,
};
use co_core::{
    At,
    Clock as _,
    PullRequestRef,
    Repo,
    Sha,
    SystemClock,
    Whole as _,
};
use co_github::{
    Answers,
    ByPr,
    Ci,
    Gh,
    GitHub,
    GitHubError,
    Hook,
    Hooks,
    Outcome,
    STANDS,
    Size,
    TellsChecks,
    Unread,
};
use co_messages::messages::room::{
    Part,
    Room,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use std::{
    collections::{
        BTreeMap,
        HashMap,
        HashSet,
    },
    sync::{
        Arc,
        Mutex,
        OnceLock,
    },
    time::Duration,
};

/// How long an answer stands while a check goes on, or where no webhook covers the repository.
pub const PERIOD: Duration = Duration::from_secs(5 * 60);

/// The checks of each PR asked about, and the GitHub they are read from.
pub struct HeadChecks<G> {
    github: Arc<G>,
    room: Arc<Room>,
    kept: Mutex<HashMap<PullRequestRef, Kept>>,
    hooks: Hooks,
    /// The webhooks by which events of checks came here.
    heard: Mutex<HashSet<Hook>>,
    /// Held over a read of GitHub, so two who ask at once read it once.
    reading: Mutex<()>,
}

/// The checks that a program keeps, for each client of GitHub it opens; they tell of nothing until it keeps some.
#[derive(Clone, Default)]
pub struct LiveChecks(Arc<OnceLock<Arc<HeadChecks<Gh>>>>);

impl LiveChecks {
    /// Asks `checks` from now on, which read GitHub by a client that does not ask here.
    pub fn follow(&self, checks: Arc<HeadChecks<Gh>>) {
        self.0.get_or_init(|| checks);
    }
}

impl TellsChecks for LiveChecks {
    fn checks(&self, prs: &[PullRequestRef]) -> Option<Result<Answers<Ci>, GitHubError>> {
        Some(self.0.get()?.announced(prs, SystemClock.now()))
    }
}

/// How far the checks at the head of a PR are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tested {
    /// Whether one failed, so that the head merges no more.
    pub red: bool,
    /// How many tenths of them are done, by the time that those of a head of the repository usually take; none done where
    /// nothing tells that.
    pub tenths: u8,
}

impl Tested {
    /// Whether more than half of them are done and none failed.
    pub fn past_half(self) -> bool {
        !self.red && self.tenths > 5
    }
}

/// What is kept of a PR.
#[derive(Default)]
struct Kept {
    /// Its head when it was last read, which a check's event may name alone.
    head: Option<Sha>,
    stands: Stands,
    /// What GitHub last answered, and when it was asked; it stays when an event moves the PR.
    told: Option<(Box<Ci>, Timestamp)>,
    /// Whether the webhook that tells of its repository had brought an event of a check before that.
    followed: bool,
}

/// Whether an answer stands.
#[derive(Clone, Copy, Default)]
enum Stands {
    /// None does: the next who asks has GitHub read.
    #[default]
    Moved,
    /// A read is under way, and no event came since it began.
    Reading,
    /// What GitHub last told does.
    Read,
}

impl Kept {
    /// The answer that stands at `now`.
    fn answer(&self, now: Timestamp) -> Option<&Ci> {
        let long = |ci: &Ci| match self.followed && ci.ended() {
            true => STANDS,
            false => PERIOD,
        };
        self.stood()
            .filter(|(ci, at)| now.duration_since(*at).unsigned_abs() < long(ci))
            .filter(|(ci, _)| ci.settles().is_none_or(|settles| At::from(now) < settles))
            .map(|(ci, _)| ci.as_ref())
    }

    /// What GitHub told and no event moved since.
    fn stood(&self) -> Option<&(Box<Ci>, Timestamp)> {
        match self.stands {
            Stands::Read => self.told.as_ref(),
            Stands::Moved | Stands::Reading => None,
        }
    }

    /// Whether `event`, which names this PR, may have moved its checks.
    fn moved_by(&self, event: &GitHubEvent) -> bool {
        let Some((ci, _)) = self.stood() else {
            return true;
        };
        match event.kind {
            // Its end, or that it is a draft no more, changes no check. Closed, it may have got another head untold.
            Kind::PullRequest => match event.change {
                Some(PrChange::State | PrChange::Ready) => {
                    !event.finds(&ci.head, &ci.base)
                }
                // Before it the event of a push, of another base or of the draft state may have been lost.
                Some(PrChange::Aside) => !event.finds_as(&ci.head, &ci.base, ci.draft),
                Some(PrChange::Pushed | PrChange::Edited) | None => true,
            },
            _ if event.head.as_ref().is_some_and(|head| *head != ci.head) => true,
            _ if ci.ended() => true,
            Kind::CheckRun => !event.going && !ci.red(),
            _ => !event.going,
        }
    }
}

impl<G> HeadChecks<G> {
    /// The checks as `github` tells them; `room` is told of each read that brought some.
    pub fn of(github: Arc<G>, room: Arc<Room>) -> HeadChecks<G> {
        HeadChecks {
            github,
            room,
            kept: Mutex::default(),
            hooks: Hooks::default(),
            heard: Mutex::default(),
            reading: Mutex::default(),
        }
    }

    /// The same, told of the repositories by `hooks`.
    pub fn told_by(self, hooks: Hooks) -> HeadChecks<G> {
        HeadChecks { hooks, ..self }
    }

    /// The GitHub they are read from.
    pub fn github(&self) -> Arc<G> {
        Arc::clone(&self.github)
    }

    /// What GitHub last told of each PR it was asked about after `since`, and when that was, whether it still stands or
    /// not. GitHub is not asked.
    pub fn told(&self, since: Timestamp) -> Vec<(PullRequestRef, Ci, Timestamp)> {
        let kept = self.kept.lock().whole();
        let told = kept.iter().filter_map(|(pr, one)| {
            let (ci, at) = one.told.as_ref().filter(|(_, at)| *at >= since)?;
            Some((pr.clone(), ci.as_ref().clone(), *at))
        });
        told.collect()
    }

    /// How much `pr` changes at the head whose checks GitHub last told; none where it told of none. GitHub is not asked.
    pub fn size(&self, pr: &PullRequestRef) -> Option<Size> {
        let kept = self.kept.lock().whole();
        let (ci, _) = kept.get(pr)?.told.as_ref()?;
        Some(ci.size)
    }

    /// The PRs whose checks `event` may have moved: each is read again once somebody asks. Hearing it twice moves no
    /// more than once, unless a read began between.
    pub fn hear(&self, event: &GitHubEvent) -> Vec<PullRequestRef> {
        if !matches!(
            event.kind,
            Kind::PullRequest | Kind::CheckSuite | Kind::CheckRun
        ) {
            return Vec::new();
        }
        if event.kind != Kind::PullRequest {
            let hook = self.hooks.telling_of(&event.repo);
            self.heard.lock().whole().insert(hook);
        }
        let head = event.head.as_ref();
        let mut kept = self.kept.lock().whole();
        if let Some(number) = event.number {
            let repo = event.repo.clone();
            kept.entry(PullRequestRef { repo, number }).or_default();
        }
        let named = kept.iter_mut().filter(|(pr, one)| {
            let at_head = head.is_some() && one.head.as_ref() == head;
            pr.repo == event.repo && (event.number == Some(pr.number) || at_head)
        });
        let mut moved = Vec::new();
        for (pr, one) in named {
            if one.moved_by(event) {
                one.stands = Stands::Moved;
                moved.push(pr.clone());
            } else if event.change == Some(PrChange::Ready)
                && let Some((ci, _)) = &mut one.told
            {
                ci.draft = false;
            }
        }
        moved
    }
}

impl<G> HeadChecks<G> {
    /// Has no answer stand longer than [`PERIOD`] by the events that came: some may not have.
    pub fn missed(&self) {
        let mut kept = self.kept.lock().whole();
        self.heard.lock().whole().clear();
        kept.values_mut().for_each(|one| one.followed = false);
    }
}

impl<G: Send + Sync> Hears for HeadChecks<G> {
    /// Has the checks `event` may have moved read again once somebody asks.
    fn hear(&self, event: &GitHubEvent) {
        HeadChecks::hear(self, event);
    }
}

impl<G: GitHub> HeadChecks<G> {
    /// How the checks of each of `prs` stand at `now`: GitHub is read, once for all of them, for those no answer stands
    /// for. A PR GitHub names no commit of is left out.
    pub fn read(
        &self,
        prs: &[PullRequestRef],
        now: Timestamp,
    ) -> Result<Answers<Ci>, GitHubError> {
        self.read_by(prs, now, |_| true)
    }

    /// The same for who may act on it at once: no answer stands but one whose next change an event tells of.
    pub fn announced(
        &self,
        prs: &[PullRequestRef],
        now: Timestamp,
    ) -> Result<Answers<Ci>, GitHubError> {
        self.read_by(prs, now, |kept| kept.followed)
    }

    /// The same, GitHub read too for those whose answer does not `serve`.
    fn read_by(
        &self,
        prs: &[PullRequestRef],
        now: Timestamp,
        serve: impl Fn(&Kept) -> bool,
    ) -> Result<Answers<Ci>, GitHubError> {
        let reading = self.reading.lock().whole();
        let (mut found, due) = self.standing(prs, now, serve);
        let mut unread = Unread::default();
        if !due.is_empty() {
            let read =
                Answers::past_limit(self.github.checks(&due), &due).map(Answers::apart);
            self.keep(&due, read.as_ref().ok().map(|(read, _)| read), now);
            drop(reading);
            let (read, not_read) = read?;
            unread = not_read;
            // A PR GitHub tells nothing of is read at each ask: a mark for it would have the page ask on and on.
            if !read.is_empty() {
                self.room.moved(Part::Runs);
            }
            found.extend(read);
        }
        Ok(Answers::new(found, unread))
    }

    /// How far the checks of each of `prs` are at `now`; one that GitHub does not tell of is left out.
    pub fn tested(
        &self,
        prs: &[PullRequestRef],
        now: Timestamp,
    ) -> Result<BTreeMap<PullRequestRef, Tested>, GitHubError> {
        let (read, _) = self.read(prs, now)?.apart();
        let far = |(pr, ci): (PullRequestRef, Ci)| {
            let tenths = match ci.outcome() {
                Some(Outcome::Passed) => 10,
                Some(Outcome::Failed) => 0,
                None => self.tenths(&pr.repo, &ci, now).unwrap_or(0),
            };
            let red = ci.outcome() == Some(Outcome::Failed);
            (pr, Tested { red, tenths })
        };
        Ok(read.into_iter().map(far).collect())
    }

    /// How many tenths of the usual time in `repo` the checks of `ci` have run at `now`, nine at most while they do.
    fn tenths(&self, repo: &Repo, ci: &Ci, now: Timestamp) -> Option<u8> {
        // GitHub's clock may be ahead of this one.
        let ran = now.duration_since(ci.began()?.into()).as_millis().max(0);
        let usual = self.usual(repo)?.as_millis().max(1);
        Some(u8::try_from(ran * 10 / usual).map_or(9, |tenths| tenths.min(9)))
    }

    /// How long the checks of a head of `repo` take: the median of those that passed.
    fn usual(&self, repo: &Repo) -> Option<SignedDuration> {
        let kept = self.kept.lock().whole();
        let own = kept.iter().filter(|(pr, _)| pr.repo == *repo);
        let mut took: Vec<SignedDuration> = own
            .filter_map(|(_, one)| one.told.as_ref()?.0.took())
            .collect();
        took.sort_unstable();
        took.get(took.len() / 2).copied()
    }

    /// The answers that stand for `prs` at `now` and `serve`, and the PRs without one, each marked as being read.
    fn standing(
        &self,
        prs: &[PullRequestRef],
        now: Timestamp,
        serve: impl Fn(&Kept) -> bool,
    ) -> (ByPr<Ci>, Vec<PullRequestRef>) {
        let mut kept = self.kept.lock().whole();
        let heard = self.heard.lock().whole();
        let mut found = ByPr::new();
        let mut due = Vec::new();
        for pr in prs {
            let one = kept.entry(pr.clone()).or_default();
            if let Some(ci) = one.answer(now).filter(|_| serve(one)) {
                found.insert(pr.clone(), ci.clone());
            } else {
                one.stands = Stands::Reading;
                one.followed = heard.contains(&self.hooks.telling_of(&pr.repo));
                due.push(pr.clone());
            }
        }
        (found, due)
    }

    /// Keeps what the read of `due` told at `at`, but for a PR an event moved since the read began. One it told nothing
    /// of, or a read that failed, is read again at the next ask.
    fn keep(&self, due: &[PullRequestRef], read: Option<&ByPr<Ci>>, at: Timestamp) {
        let mut kept = self.kept.lock().whole();
        for pr in due {
            let one = kept.entry(pr.clone()).or_default();
            let told = read.and_then(|read| read.get(pr));
            if let Some(ci) = told {
                one.head = Some(ci.head.clone());
                one.told = Some((Box::new(ci.clone()), at));
            }
            one.stands = match (one.stands, told) {
                (Stands::Reading, Some(_)) => Stands::Read,
                _ => Stands::Moved,
            };
        }
    }
}
