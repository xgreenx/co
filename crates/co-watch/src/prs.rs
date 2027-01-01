//! `prs.read`: where each pull request the board draws stands, and its title where the ask wants titles. A PR its task
//! records as merged or closed is answered from the store, and its title read from GitHub once. The rest are kept from
//! GitHub: read again once an event names one or its last read is [`PERIOD`] old, all of them in one read, and a read
//! that fails leaves the last answer standing with its time. An event that moves the checks ([`HeadChecks`]) has them
//! alone read.

use crate::{
    event::GitHubEvent,
    headchecks::{
        HeadChecks,
        PERIOD,
    },
    hook::Kind,
};
use co_core::{
    At,
    Clock,
    PrState,
    PullRequestRef,
    Refusal,
    Sha,
    Whole as _,
    daemon::{
        Route,
        Serves,
    },
};
use co_github::{
    Answers,
    ByPr,
    Checks,
    Ci,
    GitHub,
    GitHubError,
    KeptCarry,
    News,
    Size,
    Title,
    Unread,
};
use co_messages::{
    members::KeptStaff,
    messages::room::{
        Part,
        Room,
    },
    msg::buttons::KeptButtons,
};
use co_shown::{
    Line,
    PageScreen,
    Screens,
};
use co_store::task::Task;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
    Serializer,
};
use std::{
    collections::{
        BTreeMap,
        HashMap,
    },
    slice,
    sync::{
        Arc,
        Mutex,
    },
};

/// The document's version.
pub const VERSION: u32 = 1;
/// Why there is no answer, to an ask with titles: GitHub's own words can name each PR of the read, and stand in the log.
const UNANSWERED: &str = "GitHub did not answer";
/// The most PRs one ask gets titles for.
pub const TITLES: usize = 200;

/// `prs.read`: where each PR it is asked about stands.
pub struct PrsRoute;

impl Route for PrsRoute {
    const NAME: &'static str = "prs.read";
    type Ask = Ask;
    type Answer = Document;
    const WRITES: bool = false;
}

/// The PRs a board draws.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    /// Their links.
    pub prs: Vec<PullRequestRef>,
    /// Whether each PR's title is wanted, for at most [`TITLES`] PRs. A PR the owner's page never shows is then left
    /// out, and a failed check's name goes out as a title does. Where the page's list does not read, no title and no
    /// check's name comes, and all else does.
    #[serde(default)]
    pub titles: bool,
}

/// Where each PR asked about stands, by its link, and why GitHub did not answer. A PR never read is left out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Document {
    /// [`VERSION`].
    pub v: u32,
    /// The PRs.
    pub prs: BTreeMap<PullRequestRef, Standing>,
    /// Why the last read of some of them failed.
    pub failed: Option<String>,
}

/// Where a PR stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    /// Open, merged or closed, printed in capitals: the board's document spells it as GitHub does.
    #[serde(serialize_with = "Standing::capitals")]
    pub state: PrState,
    /// Its title; none where the ask wants none, GitHub never told it, or the page's list does not read.
    pub title: Option<Titled>,
    /// How its head's checks stand; none for a PR not open.
    pub ci: Checks,
    /// The name of each check that failed; with titles, each the owner's page may show, as one plain line.
    pub failing: Vec<String>,
    /// When GitHub told this, where every read since failed.
    pub since: Option<At>,
}

/// A PR's title as the owner's page may show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Titled {
    /// The title; none where the page may not show it.
    pub text: Option<Line>,
    /// Whether a stranger opened the PR.
    pub outside: bool,
}

impl Titled {
    /// `title` of `pr` as `screen` judges it.
    fn of(title: &Title, pr: &PullRequestRef, screen: &PageScreen) -> Titled {
        Titled {
            text: Line::of(&title.text, screen, slice::from_ref(&pr.repo)).ok(),
            outside: title.outside,
        }
    }
}

impl Standing {
    /// A PR in `state`, its head's checks as `ci` holds them.
    fn of(state: PrState, ci: Option<&Ci>) -> Standing {
        Standing {
            state,
            title: None,
            ci: ci.map(Checks::from).unwrap_or_default(),
            failing: ci.map(|ci| ci.failing.clone()).unwrap_or_default(),
            since: None,
        }
    }

    /// This standing of `pr` for the owner's page, with what `screen` lets out of `title` and of the checks' names, which
    /// a stranger's PR can write; nothing of them without a judge.
    fn shown(
        self,
        title: &Title,
        pr: &PullRequestRef,
        screen: Option<&PageScreen>,
    ) -> Standing {
        let line =
            |name: &String| Line::of(name, screen?, slice::from_ref(&pr.repo)).ok();
        let failing = self.failing.iter().filter_map(line);
        Standing {
            failing: failing.map(|name| name.as_str().to_owned()).collect(),
            title: screen.map(|screen| Titled::of(title, pr, screen)),
            ..self
        }
    }

    /// `state` as the document prints it.
    fn capitals<S: Serializer>(state: &PrState, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&state.to_string().to_uppercase())
    }
}

/// What hears that the daemon goes by other settings.
pub trait HearsSettings: Send + Sync {
    /// Looks again at what goes by them.
    fn settings_moved(&self);
}

/// What hears each of GitHub's events as it arrives.
pub trait Hears: Send + Sync {
    /// Takes `event` in.
    fn hear(&self, event: &GitHubEvent);
}

impl Hears for KeptButtons {
    /// Has each button about no PR read again soon whose act is on the commit `event` names.
    fn hear(&self, event: &GitHubEvent) {
        KeptButtons::hear(self, &event.repo, event.head.as_ref());
    }
}

impl Hears for KeptCarry {
    fn hear(&self, event: &GitHubEvent) {
        // A co command's own word does not show that a webhook tells of the repository.
        if event.delivery.is_none() {
            return;
        }
        let news = match (event.kind, event.number, &event.branch) {
            (Kind::PullRequest, Some(number), _) => {
                News::PullRequest(number, event.base.as_ref())
            }
            (Kind::Push, _, Some(branch)) => News::Push(branch),
            _ => News::Other,
        };
        KeptCarry::hear(self, &event.repo, news);
    }
}

/// What GitHub last told of a PR.
struct Told {
    /// How it stands, without its title.
    standing: Standing,
    title: Title,
    /// Its head, which a check's event may name alone.
    head: Sha,
    /// How much it changed; none while it is open, when [`HeadChecks`] keeps that.
    settled: Option<Size>,
    at: Timestamp,
}

/// How much of a PR is read from GitHub.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Extent {
    /// The checks of an open PR, whose state and title stand.
    Checks,
    /// All of it.
    Whole,
}

/// A PR read from GitHub: what it last told, when it was last asked, why that failed, and what an event since may have
/// moved.
#[derive(Default)]
struct Kept {
    told: Option<Told>,
    asked: Timestamp,
    failed: Option<String>,
    moved: Option<Extent>,
}

impl Kept {
    /// How much it changed, once GitHub told of it as settled.
    fn settled(&self) -> Option<Size> {
        self.told.as_ref()?.settled
    }

    /// What GitHub is asked again at `now`; none while what it told stands.
    fn due(&self, now: Timestamp) -> Option<Extent> {
        let old = now.duration_since(self.asked).unsigned_abs() >= PERIOD;
        match &self.told {
            // CI may have been heard while the read that found it ended was in flight.
            Some(told) if told.standing.state != PrState::Open => {
                self.moved.filter(|&moved| moved == Extent::Whole)
            }
            _ if old => Some(Extent::Whole),
            Some(_) => self.moved,
            None => self.moved.map(|_| Extent::Whole),
        }
    }

    /// What an event of `kind`, which moves this PR or its checks, has read again of it: nothing of the checks of a PR
    /// not open.
    fn moved_by(&self, kind: Kind) -> Option<Extent> {
        match &self.told {
            Some(told) if kind != Kind::PullRequest => {
                (told.standing.state == PrState::Open).then_some(Extent::Checks)
            }
            Some(_) | None => Some(Extent::Whole),
        }
    }
}

/// The PRs GitHub is asked about in one read.
#[derive(Default)]
struct Due {
    /// Those read whole.
    whole: Vec<PullRequestRef>,
    /// The open ones whose checks alone are read, with the title and the head they stand at.
    checks: HashMap<PullRequestRef, (Title, Sha)>,
}

impl Due {
    fn is_empty(&self) -> bool {
        self.whole.is_empty() && self.checks.is_empty()
    }

    /// Each of them.
    fn prs(&self) -> Vec<PullRequestRef> {
        self.whole
            .iter()
            .chain(self.checks.keys())
            .cloned()
            .collect()
    }
}

/// The `prs.read` route's handler, and what it keeps of the PRs asked about.
pub struct Prs<G> {
    staff: Arc<KeptStaff>,
    /// The checks of the open ones, and the GitHub all is read from.
    checks: Arc<HeadChecks<G>>,
    screens: Arc<dyn Screens>,
    clock: Arc<dyn Clock + Send + Sync>,
    /// Told of each event that may move a PR kept here, and of each read that tells another size of a settled one.
    room: Arc<Room>,
    kept: Mutex<HashMap<PullRequestRef, Kept>>,
    /// Held over a read of GitHub, so two boards that ask at once read it once.
    reading: Mutex<()>,
}

impl<G: GitHub> Prs<G> {
    /// The PRs the tasks of `staff` record as settled, and the rest as the GitHub of `checks` tells them, their titles
    /// as `screens` judges them; `room` counts what an event moves.
    pub fn of(
        staff: Arc<KeptStaff>,
        checks: Arc<HeadChecks<G>>,
        screens: Arc<dyn Screens>,
        clock: Arc<dyn Clock + Send + Sync>,
        room: Arc<Room>,
    ) -> Prs<G> {
        Prs {
            staff,
            checks,
            screens,
            clock,
            room,
            kept: Mutex::default(),
            reading: Mutex::default(),
        }
    }

    /// The title of each of `prs` that the owner's page may show, but for those a stranger opened.
    pub fn own_titles(
        &self,
        prs: &[PullRequestRef],
    ) -> Result<BTreeMap<PullRequestRef, Line>, Refusal>
    where
        G: Send + Sync,
    {
        let mut titles = BTreeMap::new();
        for prs in prs.chunks(TITLES) {
            let ask = Ask {
                prs: prs.to_vec(),
                titles: true,
            };
            let known = self.serve(ask)?.prs.into_iter();
            titles.extend(known.filter_map(|(pr, standing)| {
                let title = standing.title.filter(|title| !title.outside)?;
                Some((pr, title.text?))
            }));
        }
        Ok(titles)
    }

    /// How much `pr` changes, or changed as it settled, as GitHub last told it; none where it told nothing of it. GitHub
    /// is not asked.
    pub fn size(&self, pr: &PullRequestRef) -> Option<Size> {
        let settled = self.kept.lock().whole().get(pr).and_then(Kept::settled);
        settled.or_else(|| self.checks.size(pr))
    }

    /// Each PR a task records as merged or closed.
    fn settled(&self) -> Result<HashMap<PullRequestRef, PrState>, Refusal> {
        self.staff.read(|index, _| {
            let settled = index.tasks().flat_map(Task::settled_prs);
            settled
                .map(|(pr, end)| (pr.clone(), end.body.state))
                .collect()
        })
    }

    /// Those of `prs` GitHub is asked about now, each marked as asked: an event from here on has it read again.
    fn take_due(&self, prs: &[&PullRequestRef], now: Timestamp) -> Due {
        let mut kept = self.kept.lock().whole();
        let mut due = Due::default();
        for &pr in prs {
            let one = kept.entry(pr.clone()).or_default();
            let Some(extent) = one.due(now) else { continue };
            one.moved = None;
            match (extent, &one.told) {
                (Extent::Checks, Some(told)) => {
                    due.checks
                        .insert(pr.clone(), (told.title.clone(), told.head.clone()));
                }
                _ => {
                    one.asked = now;
                    due.whole.push(pr.clone());
                }
            }
        }
        due
    }

    /// Asks GitHub about those of `prs` that are due, in one read, and keeps what it tells.
    fn refresh(&self, prs: &[&PullRequestRef]) {
        let reading = self.reading.lock().whole();
        let now = self.clock.now();
        let due = self.take_due(prs, now);
        if !due.is_empty() {
            let prs = due.prs();
            let read = self.read(due, now);
            self.keep(prs, read);
        }
        drop(reading);
    }

    /// Where each PR of `due` stands on GitHub: its state, and for an open one its checks, all checks in one read.
    fn read(&self, due: Due, at: Timestamp) -> Result<Answers<Told>, GitHubError> {
        let (settlements, mut unread) = match due.whole.as_slice() {
            [] => (ByPr::new(), Unread::default()),
            whole => Answers::past_limit(self.checks.github().settlements(whole), whole)?
                .apart(),
        };
        let open = |pr: &&PullRequestRef| {
            let settlement = settlements.get(*pr);
            settlement.is_some_and(|settlement| settlement.state == PrState::Open)
        };
        let open: Vec<PullRequestRef> = due
            .whole
            .iter()
            .filter(open)
            .chain(due.checks.keys())
            .cloned()
            .collect();
        let checks = if open.is_empty() {
            ByPr::new()
        } else {
            let (checks, unchecked) = self.checks.read(&open, at)?.apart();
            unread.extend(unchecked);
            checks
        };
        let told = |pr: &PullRequestRef, state: PrState, title: Title, head: Sha| {
            let ci = checks.get(pr);
            Told {
                standing: Standing::of(state, ci),
                title,
                head: ci.map_or(head, |ci| ci.head.clone()),
                settled: None,
                at,
            }
        };
        let whole = settlements.into_iter().map(|(pr, settlement)| {
            let settled = settlement
                .size
                .filter(|_| settlement.state != PrState::Open);
            let told = told(&pr, settlement.state, settlement.title, settlement.head);
            (pr, Told { settled, ..told })
        });
        let checked = due.checks.into_iter().map(|(pr, (title, head))| {
            let told = told(&pr, PrState::Open, title, head);
            (pr, told)
        });
        let told = whole
            .chain(checked)
            .filter(|(pr, _)| unread.why(pr).is_none())
            .collect();
        Ok(Answers::new(told, unread))
    }

    /// Keeps what a read of `prs` told; one that was not read stays as it was told before.
    fn keep(&self, prs: Vec<PullRequestRef>, read: Result<Answers<Told>, GitHubError>) {
        let (mut told, unread) = Answers::of(read, &prs).apart();
        if !unread.is_empty() {
            tracing::warn!(%unread, "co_watch::prs::Prs::keep: GitHub did not tell the board's PRs");
        }
        let mut kept = self.kept.lock().whole();
        let mut sized = false;
        for pr in prs {
            let (told, failed) =
                (told.remove(&pr), unread.why(&pr).map(ToString::to_string));
            let one = kept.entry(pr).or_default();
            let before = one.settled();
            one.told = told.or(one.told.take());
            one.failed = failed;
            sized |= one.settled() != before;
        }
        drop(kept);
        // The size of a settled one comes with this read alone, and no event tells of that.
        if sized {
            self.room.moved(Part::Prs);
        }
    }
}

impl<G: GitHub + Send + Sync> Serves for Prs<G> {
    type Route = PrsRoute;
    type Error = Refusal;

    fn serve(&self, ask: Ask) -> Result<Document, Refusal> {
        if ask.titles && ask.prs.len() > TITLES {
            return Err(Refusal::new(format!(
                "prs.read: titles of {} PRs at once, and one ask gets at most {TITLES}: split it",
                ask.prs.len()
            )));
        }
        // The judge's refusal is in the daemon's log, and the board's other fields need no judge.
        let screen = ask.titles.then(|| self.screens.screen().ok()).flatten();
        let named = |pr: &PullRequestRef| {
            let judge = screen.as_deref();
            judge.is_some_and(|screen| {
                screen.names([pr.to_string().as_str()], slice::from_ref(&pr.repo))
            })
        };
        let asked: Vec<&PullRequestRef> =
            ask.prs.iter().filter(|pr| !named(pr)).collect();
        let settled = self.settled()?;
        let from_github: Vec<&PullRequestRef> = asked
            .iter()
            .copied()
            .filter(|pr| screen.is_some() || !settled.contains_key(pr))
            .collect();
        self.refresh(&from_github);
        let mut document = Document {
            v: VERSION,
            ..Document::default()
        };
        for (pr, state) in asked.into_iter().filter_map(|pr| settled.get_key_value(pr)) {
            document.prs.insert(pr.clone(), Standing::of(*state, None));
        }
        let kept = self.kept.lock().whole();
        for pr in from_github {
            let Some(one) = kept.get(pr) else { continue };
            if let Some(told) = &one.told {
                let stands = document.prs.entry(pr.clone()).or_insert_with(|| Standing {
                    since: one.failed.as_ref().map(|_| told.at.into()),
                    ..told.standing.clone()
                });
                if ask.titles {
                    *stands = stands.clone().shown(&told.title, pr, screen.as_deref());
                }
            }
            if document.failed.is_none() {
                document.failed = match ask.titles {
                    true => one.failed.as_ref().map(|_| UNANSWERED.to_owned()),
                    false => one.failed.clone(),
                };
            }
        }
        Ok(document)
    }
}

impl<G: Send + Sync> Hears for Prs<G> {
    /// Has the next ask read the PR `event` names, by its number or by its head, where the event may move its state
    /// or moves its checks, and counts it in the room once.
    fn hear(&self, event: &GitHubEvent) {
        let checks = self.checks.hear(event);
        let head = event.head.as_ref();
        let mut kept = self.kept.lock().whole();
        let mut named = false;
        for (pr, one) in kept.iter_mut().filter(|(pr, _)| pr.repo == event.repo) {
            let at_head = one
                .told
                .as_ref()
                .is_some_and(|told| Some(&told.head) == head);
            let itself = event.kind == Kind::PullRequest
                && (event.number == Some(pr.number) || at_head);
            if !itself && !checks.contains(pr) {
                continue;
            }
            let moved = one.moved_by(event.kind);
            one.moved = one.moved.max(moved);
            named |= moved.is_some();
        }
        drop(kept);
        if named {
            self.room.moved(Part::Prs);
        }
    }
}
