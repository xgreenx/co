//! How many pull requests of a repository are open: no further one is opened while as many as may be are ready. Its
//! author reads what each of those needs to come to its merge, and which one takes the change in. Where there are more, the
//! authors of the youngest hear which other one theirs lies nearest to, and the command that joins them. Each hears of a
//! request once.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    io,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    At,
    Build,
    Clock,
    Decision,
    PullRequestRef,
    Refusal,
    Repo,
    Routing,
    Sha,
    ShortSha as _,
    Subject,
    TEAM_LEAD,
    Whole as _,
    daemon::Route,
};
use co_github::{
    GitHubError,
    MainRow,
    OpenPull,
    crowd::{
        ALONE,
        Change,
        Few,
        MENDS,
        WAITS,
    },
    github::GitHub,
};
use co_messages::{
    answer::{
        Answer,
        Asking,
    },
    members::{
        KeptStaff,
        Staff as _,
    },
    messages::record::Wake,
    send::Secrets,
};
use co_run::Runs;
use co_store::{
    Row,
    called::called,
    index::Index,
    order::Subtask,
    roster::Roster,
    store::ReadStore,
    task::{
        Named as _,
        Tasks as _,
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
    calls::{
        CallBoard,
        Followed,
    },
    duty::{
        Duty,
        News,
        PassError,
        Tell,
    },
    event::GitHubEvent,
    headchecks::{
        HeadChecks,
        Tested,
    },
    placeline::{
        Apart,
        Finished,
        First,
        KEPT,
        PlaceLine,
        Places,
        Plans,
        Size,
        Taken,
        Tip,
    },
    prs::Hears,
    stages::Author,
    standings::OpenRequests,
};

mod help;

use help::{
    Help,
    Shared,
};

/// What the author of a draft in line reads: one ask is enough.
const BY_ITSELF: &str = "`co` marks it ready by itself once its last commit is built and it has a place, or tells you what \
                         else is missing: do not send the command again";

/// How often the duty looks.
const PACE: Duration = Duration::from_secs(10 * 60);
/// How long a list of open requests stands where no event told of a change: one may have been lost.
const STANDS: SignedDuration = SignedDuration::from_mins(15);

/// How long after it was added a run keeps the place of its draft at most: one may stand as going on though it is over.
const RUN_KEEPS: SignedDuration = SignedDuration::from_hours(1);

/// The open requests of each repository as GitHub last told them, asked again only once an event of the repository came.
pub struct OpenPulls<G> {
    github: Arc<G>,
    told: Mutex<BTreeMap<Repo, Told>>,
    /// The repositories an event came of since.
    moved: Mutex<BTreeSet<Repo>>,
    /// Those that were ready at one look and drafts at the next, until they are in line.
    aside: Mutex<BTreeSet<PullRequestRef>>,
}

/// What GitHub told of a repository.
#[derive(Clone)]
struct Told {
    /// When.
    at: Timestamp,
    pulls: Arc<Vec<OpenPull>>,
}

impl<G: GitHub> OpenPulls<G> {
    /// Those that `github` tells; none is asked for yet.
    pub fn of(github: Arc<G>) -> OpenPulls<G> {
        OpenPulls {
            github,
            told: Mutex::default(),
            moved: Mutex::default(),
            aside: Mutex::default(),
        }
    }

    /// What was told of `repo` stands no longer.
    fn moves(&self, repo: &Repo) {
        self.moved.lock().whole().insert(repo.clone());
    }

    /// Those of `repo` at `now`.
    fn at(&self, repo: &Repo, now: Timestamp) -> Result<Arc<Vec<OpenPull>>, GitHubError> {
        let moved = self.moved.lock().whole().remove(repo);
        let told = self.told.lock().whole().get(repo).cloned();
        if let Some(told) =
            told.filter(|told| !moved && now.duration_since(told.at) < STANDS)
        {
            return Ok(told.pulls);
        }
        let pulls = self.github.open_pulls(repo).inspect_err(|_| {
            self.moves(repo);
        })?;
        let pulls = Arc::new(pulls);
        let told = Told {
            at: now,
            pulls: pulls.clone(),
        };
        let before = self.told.lock().whole().insert(repo.clone(), told);
        let ready = |pr: &PullRequestRef| {
            let mut before = before.iter().flat_map(|told| told.pulls.iter());
            before.any(|one| one.pr == *pr && !one.draft)
        };
        let aside = pulls.iter().filter(|one| one.draft && ready(&one.pr));
        self.aside
            .lock()
            .whole()
            .extend(aside.map(|one| one.pr.clone()));
        Ok(pulls)
    }

    /// Those of `open` that their authors made drafts again, each once.
    fn made_drafts<'o>(&self, open: &'o [OpenPull]) -> Vec<&'o OpenPull> {
        let mut aside = self.aside.lock().whole();
        let drafts = open.iter().filter(|one| aside.remove(&one.pr) && one.draft);
        drafts.collect()
    }
}

impl<G: GitHub + Send + Sync> Hears for OpenPulls<G> {
    /// A run that goes on changes nothing: its end has an event of its own.
    fn hear(&self, event: &GitHubEvent) {
        if !event.going {
            self.moves(&event.repo);
        }
    }
}

/// `pr.crowd`: why a pull request is not opened, or stays a draft; none where it may go on.
pub struct CrowdRoute;

impl Route for CrowdRoute {
    const NAME: &'static str = "pr.crowd";
    type Ask = CrowdAsk;
    type Answer = Option<String>;
    const WRITES: bool = false;
}

/// A change that is to have a pull request before its reviewers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrowdAsk {
    /// Its repository.
    pub repo: Repo,
    /// Its draft, where it has one: what that changes and says counts then.
    pub own: Option<PullRequestRef>,
    /// The paths it changes.
    pub files: Vec<String>,
    /// How many lines it changes; none where the caller does not know, as an older co.
    #[serde(default)]
    pub lines: Option<u64>,
    /// The text its pull request is to have.
    pub text: String,
    /// Its branch; none where the caller stands on none, or an older co asks.
    #[serde(default)]
    pub tip: Option<Tip>,
    /// Whether a draft is to be opened, which takes no place.
    #[serde(default)]
    pub draft: bool,
    /// Whether the lints wait for the build of its last commit: it is ready only after that.
    #[serde(default)]
    pub unbuilt: bool,
}

impl CrowdAsk {
    /// The change that has no request yet.
    fn change(&self) -> Change<'_> {
        Change {
            own: None,
            files: &self.files,
            text: &self.text,
        }
    }
}

/// How a draft in line stands before it is marked ready.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stands {
    /// The lints wait for the build of its last commit.
    Unbuilt,
    /// Something keeps it a draft, and what its author does.
    Held(String),
    /// Nothing but a place keeps it a draft.
    Free,
}

/// Marks a draft in line ready for its author, who asked for it.
pub trait Marks: Send + Sync {
    /// How `pr` stands at `head`, by what its author's own call is held against.
    fn stands(&self, pr: &PullRequestRef, head: &Sha) -> Result<Stands, Refusal>;

    /// Marks `pr` ready.
    fn ready(&self, pr: &PullRequestRef) -> Result<(), Refusal>;
}

/// `pr.through`: what a join into an open request starts anew, where that merges within minutes without it; else none.
pub struct ThroughRoute;

impl Route for ThroughRoute {
    const NAME: &'static str = "pr.through";
    type Ask = PullRequestRef;
    type Answer = Option<String>;
    const WRITES: bool = false;
}

/// `pr.place`: where a request waits in line for a place, for whoever reads how it stands; none where it waits in none.
pub struct PlaceRoute;

impl Route for PlaceRoute {
    const NAME: &'static str = "pr.place";
    type Ask = PullRequestRef;
    type Answer = Option<String>;
    const WRITES: bool = false;
}

/// `pr.first`: a team lead puts the finished change on a branch first in its line for a place; answered with how many stand
/// before it still.
pub struct FirstRoute;

impl Route for FirstRoute {
    const NAME: &'static str = "pr.first";
    type Ask = PutFirst;
    type Answer = usize;
}

/// `pr.apart`: a team lead has the finished change on a branch go in by itself, not in one request with others in line.
pub struct ApartRoute;

impl Route for ApartRoute {
    const NAME: &'static str = "pr.apart";
    type Ask = PutFirst;
    type Answer = ();
}

/// Which change a team lead speaks of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutFirst {
    /// Its branch.
    pub branch: String,
    /// Its repository; none where one line alone holds the branch.
    pub repo: Option<Repo>,
    /// Why, for the others in line.
    pub because: String,
}

/// Judges whether one more request may open, and which open ones are to be joined.
pub struct Crowd<G> {
    /// The company's `build/`, whose rows say how many there may be.
    pub build: Build,
    /// The staff, whose tasks name the authors.
    pub staff: Arc<KeptStaff>,
    /// The plans, whose rows the changes are for.
    pub store: Arc<ReadStore>,
    /// The open requests.
    pub pulls: Arc<OpenPulls<G>>,
    /// How the checks of each stand.
    pub checks: Arc<HeadChecks<G>>,
    /// The review seats, and who reads.
    pub board: CallBoard,
    /// The checks of the open requests, and whether each merges, as GitHub last told them.
    pub standings: Arc<OpenRequests>,
    /// The finished changes that wait for a place.
    pub line: Arc<PlaceLine>,
    /// What finds a credential in a lead's reason, which refuses it.
    pub secrets: Arc<dyn Secrets>,
    /// The time.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// The queue, whose runs of a draft keep its place; none where it does not open.
    pub runs: Option<Runs>,
    /// What marks a draft ready once it has a place.
    pub marks: Arc<dyn Marks>,
}

/// Why a change gets no request of its own.
struct NoPlace {
    /// How many requests are open.
    start: String,
    /// How many changes in line go before it, for one that does not stand there.
    ahead: String,
    /// What its author does instead.
    rest: String,
}

impl fmt::Display for NoPlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let NoPlace { start, ahead, rest } = self;
        write!(f, "{start}{ahead}{rest}")
    }
}

/// The open requests of a repository beside who works on them.
struct Look<'l> {
    index: &'l Index,
    roster: &'l Roster,
    board: &'l CallBoard,
    /// Those that are ready and that a member goes on with.
    done: Vec<&'l OpenPull>,
    /// The drafts that a member goes on with.
    drafts: Vec<&'l OpenPull>,
    /// How far their checks are, where that is told.
    tested: BTreeMap<PullRequestRef, Tested>,
    /// How large each is, where that is told.
    sizes: BTreeMap<PullRequestRef, Size>,
    /// How many points one of them has at most, where several changes go into it.
    most_points: u32,
}

impl<'l> Look<'l> {
    fn of(
        (index, roster): (&'l Index, &'l Roster),
        board: &'l CallBoard,
        open: &'l [OpenPull],
    ) -> Look<'l> {
        let goes_on = |one: &&OpenPull| roster.goes_on(index.open(), &one.pr).is_some();
        let done = open.iter().filter(|one| one.takes_place()).filter(goes_on);
        let drafts = open
            .iter()
            .filter(|one| one.draft && !one.fork)
            .filter(goes_on);
        Look {
            index,
            roster,
            board,
            done: done.collect(),
            drafts: drafts.collect(),
            tested: BTreeMap::new(),
            sizes: BTreeMap::new(),
            most_points: MainRow::most_points(),
        }
    }

    /// The same where `plans` tells how large each is, and one that takes others in has `most` points.
    fn with_sizes<G: GitHub>(self, plans: &RowPlans<'_, G>, most: u32) -> Look<'l> {
        let size = |one: &&OpenPull| {
            let rows = plans.rows(Some(&one.pr), None);
            (one.pr.clone(), plans.of_rows(&rows, Some(one.lines)))
        };
        Look {
            sizes: self.done.iter().chain(&self.drafts).map(size).collect(),
            most_points: most,
            ..self
        }
    }

    /// Whether a change of `size` is small enough to go into `one`.
    fn has_room(&self, one: &OpenPull, size: Size) -> bool {
        let own = self.sizes.get(&one.pr);
        own.is_none_or(|own| own.goes_with(size, self.most_points))
    }

    /// The same where `tested` tells how far the checks are.
    fn with_tested(self, tested: BTreeMap<PullRequestRef, Tested>) -> Look<'l> {
        Look { tested, ..self }
    }

    /// The open row of `member`, who works in `repo`, that has no request yet; none where there are several. `plan` reads
    /// the rows of a task.
    fn row(
        &self,
        member: &str,
        repo: &Repo,
        plan: impl Fn(&str) -> Vec<Row>,
    ) -> Option<Subtask> {
        let author = Author { name: member, repo };
        let mut rows = Vec::new();
        for task in self.index.open() {
            if task.row_takes.values().any(|take| take.name == member) {
                let open = plan(&task.id)
                    .into_iter()
                    .filter(|row| author.may_send(task, row));
                rows.extend(open.map(|row| (task, row)));
            }
        }
        let [(task, row)] = rows.as_slice() else {
            return None
        };
        Some(Subtask {
            task: task.id.parse().ok()?,
            row: row.id().to_owned(),
        })
    }

    /// Who goes on with `pr`, by session and name.
    fn author(&self, pr: &PullRequestRef) -> Option<(&'l str, &'l str)> {
        self.roster.goes_on(self.index.open(), pr)
    }

    /// Whether the author of the draft `pr` approved it at the commit of `tip`.
    fn finished(&self, pr: &PullRequestRef, tip: &Tip) -> bool {
        self.index.open().any(|task| {
            let mut own = task.verdicts().filter(|given| {
                given.body.subject == Subject::PullRequest(pr.clone())
                    && Some(task.member_id(given.session)) == task.self_reviewer(pr)
            });
            let last = own.next_back();
            last.is_some_and(|given| {
                given.body.sha.as_ref() == Some(&tip.head)
                    && given.body.decision == Decision::Approve
            })
        })
    }

    /// Each who judged `one`, but for its author.
    fn judges(&self, one: &OpenPull) -> BTreeSet<&str> {
        let author = self.author(&one.pr).map(|(member, _)| member);
        let judges = self.index.open().flat_map(|task| {
            let verdicts = task.verdicts().filter(|given| {
                given.body.subject == Subject::PullRequest(one.pr.clone())
            });
            verdicts.map(|given| task.member_id(given.session))
        });
        judges.filter(|judge| Some(*judge) != author).collect()
    }

    /// How far the checks of `one` are.
    fn tested(&self, one: &OpenPull) -> Tested {
        self.tested.get(&one.pr).copied().unwrap_or_default()
    }

    /// Why `one` merges within minutes; none where it doesn't, as its author has to push first or as it has only begun.
    fn through(&self, one: &OpenPull) -> Option<Through> {
        let tested = self.tested(one);
        let followed = self.board.seats(&one.pr);
        let changes = followed
            .as_ref()
            .is_some_and(|followed| !followed.changes.is_empty());
        if one.draft || tested.red || changes {
            return None;
        }
        let through = Through {
            reviews: self.judges(one).len(),
            all: followed.is_some_and(|followed| followed.seats.is_empty()),
            tenths: tested.tenths,
        };
        (through.all || tested.past_half()).then_some(through)
    }

    /// What a join into `one` holds up.
    fn holds_up(&self, one: &OpenPull) -> HoldsUp {
        let reads = |seats: Followed| seats.seats.iter().any(|seat| seat.to.is_some());
        let judges = self.judges(one);
        if !judges.is_empty() || self.board.seats(&one.pr).is_some_and(reads) {
            HoldsUp::Readers(judges.len())
        } else if one.is_large() {
            HoldsUp::Large
        } else {
            HoldsUp::Nothing
        }
    }

    /// The files of `change`, which is of `size`, that `one` changes too, where it takes that in: not one that merges
    /// within minutes without it, nor one that is large with it.
    fn takes(
        &self,
        one: &'l OpenPull,
        (change, size): (&Change<'_>, Size),
    ) -> Option<Vec<&'l str>> {
        let takes =
            one.takes_in() && self.has_room(one, size) && self.through(one).is_none();
        takes.then(|| change.shares(one))
    }

    /// The one of `others` that `change`, which is of `size`, is best joined with, of those where that holds up least and
    /// starts the fewest tests anew; none where none takes another in or each that does merges within minutes.
    fn nearest(
        &self,
        (change, size): (&Change<'_>, Size),
        others: impl Iterator<Item = &'l OpenPull>,
    ) -> Option<Nearest<'l>> {
        let takes = others.filter(|one| self.takes(one, (change, size)).is_some());
        let holds_up = |one| (self.holds_up(one), self.tested(one).tenths);
        let takes: Vec<((HoldsUp, u8), &OpenPull)> =
            takes.map(|one| (holds_up(one), one)).collect();
        let least = takes.iter().map(|(holds_up, _)| *holds_up).min()?;
        let takes = takes.into_iter().filter(|(holds_up, _)| *holds_up == least);
        let takes: Vec<&OpenPull> = takes.map(|(_, one)| one).collect();
        let into = change.nearest(&takes)?;
        Some(Nearest {
            shared: Shared(change.shares(into)),
            author: self.author(&into.pr).map(|(_, name)| name),
            into,
        })
    }
}

/// The rows of the finished changes and of the open requests, by the plans of their tasks.
struct RowPlans<'p, G> {
    crowd: &'p Crowd<G>,
    index: &'p Index,
}

impl<G: GitHub> RowPlans<'_, G> {
    /// The rows, each by its task and its name, of the request `own`, else `row`. A request that took others in is for
    /// several.
    fn rows(
        &self,
        own: Option<&PullRequestRef>,
        row: Option<&Subtask>,
    ) -> Vec<(String, String)> {
        let named = own.into_iter().flat_map(|own| {
            let rows = self.index.open().rows_for(own);
            rows.flat_map(|(task, rows)| rows.iter().map(move |row| (task, row)))
        });
        let named: Vec<(String, String)> = named
            .map(|(task, row)| (task.id.clone(), row.clone()))
            .collect();
        if !named.is_empty() {
            return named;
        }
        let row = row.into_iter();
        row.map(|row| (row.task.to_string(), row.row.clone()))
            .collect()
    }

    /// The features that `rows` serve, each by its task and its name.
    fn features(&self, rows: &[(String, String)]) -> BTreeSet<(String, String)> {
        let of = |(task, row): &(String, String)| {
            let open = self.crowd.open_rows(task);
            let served = open.into_iter().find(|one| one.id() == row);
            let served = served.into_iter().flat_map(|row| row.features);
            let named = served.map(|one| (one.task(task).to_owned(), one.name.clone()));
            named.collect::<Vec<_>>()
        };
        rows.iter().flat_map(of).collect()
    }

    /// How large a change for `rows` is that changes `lines`.
    fn of_rows(&self, rows: &[(String, String)], lines: Option<u64>) -> Size {
        let points = rows.iter().filter_map(|(task, row)| {
            let open = self.crowd.open_rows(task);
            let points = open.iter().find(|one| one.id() == row)?.points?;
            Some(u32::from(u8::from(points)))
        });
        points
            .reduce(|sum, points| sum + points)
            .map_or(Size::Lines(lines), Size::Points)
    }

    /// Whether the `row` of `task` waits for one of `others`, each a task with its row. A plan that does not read counts as
    /// if it did.
    fn waits_for(&self, task: &str, row: &str, others: &[(String, String)]) -> bool {
        let plan = self.crowd.store.plan(task).inspect_err(|error| {
            tracing::warn!(%error, "crowded: whether a finished change waits for another did not read");
        });
        let Ok(plan) = plan else { return true };
        let rows = plan.open_rows();
        let needs = rows
            .iter()
            .filter(|one| one.id() == row)
            .flat_map(|one| &one.needs);
        let mut needs = needs.filter_map(|need| need.row(task));
        needs.any(|(task, row)| {
            others.iter().any(|other| other.0 == task && other.1 == row)
        })
    }
}

impl<G: GitHub> Plans for RowPlans<'_, G> {
    fn in_order(&self, one: &Finished, other: &Finished) -> bool {
        let rows =
            |change: &Finished| self.rows(change.own.as_ref(), change.row.as_ref());
        let (one, other) = (rows(one), rows(other));
        let waits = |rows: &[(String, String)], others: &[(String, String)]| {
            rows.iter()
                .any(|(task, row)| self.waits_for(task, row, others))
        };
        waits(&one, &other) || waits(&other, &one)
    }

    fn size(&self, one: &Finished) -> Size {
        let rows = self.rows(one.own.as_ref(), one.row.as_ref());
        self.of_rows(&rows, one.lines)
    }
}

/// What a join into a request holds up, the least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum HoldsUp {
    /// Nobody reads it, and it is small.
    Nothing,
    /// Nobody reads it, and it is large.
    Large,
    /// Somebody else than its author reads it or gave a verdict, as so many did: a join sends each of them back.
    Readers(usize),
}

/// How far a request is that merges within minutes.
struct Through {
    /// How many reviews it has.
    reviews: usize,
    /// Whether these are all that it needs.
    all: bool,
    /// How many tenths of its tests are done.
    tenths: u8,
}

impl fmt::Display for Through {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Through {
            reviews,
            all,
            tenths,
        } = self;
        let of = if *all {
            "all of its reviews"
        } else {
            "its reviews"
        };
        write!(
            f,
            "{of} ({reviews} given) and its tests ({} % done)",
            tenths * 10
        )
    }
}

/// The request a change is best joined with.
struct Nearest<'l> {
    into: &'l OpenPull,
    /// The files both change.
    shared: Shared<'l>,
    /// Who goes on with it, by name.
    author: Option<&'l str>,
}

impl Nearest<'_> {
    /// How the member `asker` puts their change into it.
    fn joins(&self, asker: &str) -> String {
        let link = &self.into.pr;
        let other = self.author.filter(|author| *author != asker);
        let ask = other.map_or_else(String::new, |author| {
            format!(
                "ask {author} first, by `co msg send {author} --body-file -`: a yes, or why not, comes within minutes. Then "
            )
        });
        format!(
            "To put yours into one, the nearest is {self}: {ask}`co pr join {link}`, from the folder of your branch, puts your \
             commits onto its branch"
        )
    }
}

impl fmt::Display for Nearest<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.into.pr, self.into.title)?;
        if let Some(author) = self.author {
            write!(f, ", {author}'s")?;
        }
        write!(f, ", which {}", self.shared)
    }
}

impl<G: GitHub> Crowd<G> {
    /// Why the change of `ask`, which has no request yet, goes into one of the `open` ones, a draft too: one of them fits it by
    /// its files or serves the same feature, or it would be one draft more than `few` lets there be. One that says why it needs a
    /// request of its own, or that stands in line for one, is sent into none that fits it.
    fn sent_into(
        &self,
        asking: &Asking,
        ask: &CrowdAsk,
        open: &[OpenPull],
        few: &Few,
    ) -> Result<Option<String>, PassError> {
        let change = &ask.change();
        if change.alone() {
            return Ok(None);
        }
        let in_line = |tip: &Tip| self.line.holds(&ask.repo, &tip.branch);
        let waits = change.may_wait() || ask.tip.as_ref().is_some_and(in_line);
        Ok(self.staff.read(|index, roster| {
            let plans = RowPlans { crowd: self, index };
            let look = Look::of((index, roster), &self.board, open)
                .with_sizes(&plans, few.most_points);
            let asker = asking.name.as_str();
            let row = look.row(asker, &ask.repo, |task| self.open_rows(task));
            let rows = plans.rows(None, row.as_ref());
            let sized = (change, plans.of_rows(&rows, ask.lines));
            let all = || look.done.iter().chain(&look.drafts).copied();
            let features = plans.features(&rows);
            let fits = |one: &&OpenPull| {
                let theirs = plans.features(&plans.rows(Some(&one.pr), None));
                change.overlaps(one) || !features.is_disjoint(&theirs)
            };
            let repo = &ask.repo;
            if !waits && let Some(nearest) = look.nearest(sized, all().filter(fits)) {
                return Some(format!(
                    "Refused: an open request of {repo} fits yours, so yours goes into it. {}. Does it not fit? Say why in one \
                     sentence, in a line of its text, `{WAITS} <why>`",
                    nearest.joins(asker)
                ));
            }
            let drafts = look.drafts.iter().filter(|one| !one.change().alone()).count();
            if !ask.draft || drafts < few.most_drafts {
                return None;
            }
            let into = look.nearest(sized, all()).map_or_else(
                || {
                    "None of the open requests takes yours in now: help one of them to its merge, and keep yours on its branch \
                     until then"
                        .to_owned()
                },
                |nearest| nearest.joins(asker),
            );
            Some(format!(
                "Refused: {repo} has {drafts} drafts, and at most {} may be. {into}. One that mends a gap or a standstill, a \
                 version, or a file that the manager alone pushes goes into no other: say why in a line of its text, `{ALONE} \
                 <why>`",
                few.most_drafts
            ))
        })?)
    }

    /// Why the change of `ask` gets no pull request of its own now, where as many others as may be are ready:
    /// what each of these needs, and which one takes it in. One that says why it stands alone is sent into no other. One that
    /// is finished and says why it waits is in line for a place from then on.
    fn refusal(
        &self,
        asking: &Asking,
        ask: &CrowdAsk,
    ) -> Result<Option<String>, PassError> {
        let now = self.clock.now();
        if self.is_design(ask, now)? {
            return Ok(None);
        }
        let few = Few::of(&MainRow::all(&self.build)?, ask.repo.as_str());
        if ask.own.is_some() {
            // Its author may have opened it or changed its text a moment ago, before the event of that came.
            self.pulls.moves(&ask.repo);
        }
        let open = self.changes(&ask.repo, now)?;
        self.let_go(&ask.repo, &open, now)?;
        let own = open.iter().find(|one| Some(&one.pr) == ask.own.as_ref());
        let change = own.map_or(ask.change(), OpenPull::change);
        if let Some(tip) = &ask.tip {
            let mends = || {
                let named = change.mends()?;
                self.stopped_by(&ask.repo, named)
            };
            if let Some(opener) = self.line.taken_in_by(&ask.repo, &tip.branch)
                && mends().is_none()
            {
                let how = match &opener.own {
                    Some(own) => {
                        format!("run `co pr join {own}` from the folder of your branch")
                    }
                    None => format!(
                        "{} opens it as a draft, and you hear its link",
                        opener.name
                    ),
                };
                return Ok(Some(format!(
                    "Refused: `{}` goes into one request with `{}`, {}'s, which gets the place: {how}. A team lead alone has \
                     it go in by itself: `co pr apart {} --because \"<why>\"`",
                    tip.branch, opener.tip.branch, opener.name, tip.branch
                )));
            }
            // The others in line put their commits into it.
            if ask.draft && self.line.takes_others_in(&ask.repo, &tip.branch) {
                return Ok(None);
            }
        }
        // GitHub is asked for the checks only where the ask is refused: a place that is free needs none.
        let free = self.staff.read(|index, roster| {
            let look = Look::of((index, roster), &self.board, &open);
            self.taken(&look, ask, few.most, now).leave_one(few.most)
        })?;
        if ask.own.is_none()
            && (free || ask.draft)
            && let Some(why) = self.sent_into(asking, ask, &open, &few)?
        {
            return Ok(Some(why));
        }
        if ask.draft {
            if let Some(tip) = &ask.tip {
                self.line.drafts_by(&ask.repo, &tip.branch, now);
            }
            return Ok(None);
        }
        let tested = match free {
            true => BTreeMap::new(),
            false => self.tested(&open, now),
        };
        let lines = own.map(|own| own.lines).or(ask.lines);
        let refused = self.staff.read(|index, roster| {
            let plans = RowPlans { crowd: self, index };
            let look = Look::of((index, roster), &self.board, &open)
                .with_tested(tested)
                .with_sizes(&plans, few.most_points);
            let row = match ask.own {
                Some(_) => None,
                None => {
                    look.row(asking.name.as_str(), &ask.repo, |task| self.open_rows(task))
                }
            };
            let rows = plans.rows(ask.own.as_ref(), row.as_ref());
            let size = plans.of_rows(&rows, lines);
            let others = || look.done.iter().copied().filter(|one| Some(&one.pr) != ask.own.as_ref());
            let (repo, most) = (&ask.repo, few.most);
            let taken = self.taken(&look, ask, most, now);
            if taken.leave_one(most) {
                return None;
            }
            let start = format!(
                "Refused: {repo} has {} open requests, and at most {most} may be",
                taken.done
            );
            let ahead = match taken.ahead {
                0 => String::new(),
                1 => ", and 1 change is in line before yours".to_owned(),
                ahead => format!(", and {ahead} changes are in line before yours"),
            };
            let told = self.standings.told();
            let mut lines = String::new();
            for one in others() {
                let takes = look.takes(one, (&change, size)).filter(|_| !change.alone());
                let stands = told.of(&one.pr);
                let help = Help::of(&look, one, stands, asking.member.as_str(), takes);
                lines.push_str(&format!("\n- {help}"));
            }
            let into = match look.nearest((&change, size), others()).filter(|_| !change.alone()) {
                None if change.alone() => {
                    "Yours says why it stands alone, so it goes into none of them".to_owned()
                }
                Some(nearest) => nearest.joins(asking.name.as_str()),
                None if others().any(|one| one.takes_in() && !look.has_room(one, size))
                    && !others().any(|one| one.takes_in() && look.has_room(one, size)) =>
                {
                    format!(
                        "None of them takes yours in: with it one request would have more than {} points, or yours is large \
                         by itself",
                        look.most_points
                    )
                }
                None if others().any(OpenPull::takes_in) => {
                    "Each that takes another in merges within minutes, and a join would start its reviews and tests anew: a \
                     place comes free soon"
                        .to_owned()
                }
                None => "None of them takes yours in: each says why it stands alone".to_owned(),
            };
            let rest = format!(
                ". Work with their authors: help \
                 one of them to its merge, or put your change into one together with its author.{lines}\n{into}.\nWhat is \
                 not finished stays on your branch, without a request. One that mends a gap or a standstill, a version, or \
                 a file that the manager alone pushes goes into no other: say why in a line of its text, `{ALONE} <why>`. \
                 Once it waits in line, it stays by itself only by a team lead's word, `co pr apart <branch> --because \
                 \"<why>\"`. \
                 One that mends the red main branch names the run, `{MENDS} <its link>`, and goes first"
            );
            let finished = |tip: &&Tip| ask.own.as_ref().is_none_or(|own| look.finished(own, tip));
            let text = NoPlace { start, ahead, rest };
            Some((text, ask.tip.as_ref().is_some_and(|tip| finished(&tip)), row))
        })?;
        let Some(tip) = &ask.tip else {
            return Ok(refused.map(|(text, ..)| text.to_string()));
        };
        let change_in_line = |row, mends| Finished {
            own: ask.own.clone(),
            row,
            mends,
            asked: ask.own.is_some(),
            unbuilt: ask.unbuilt,
            ..Finished::of(
                (asking.member.as_str(), asking.name.as_str()),
                &ask.repo,
                tip.clone(),
                (&change, lines),
                now.into(),
            )
        };
        Ok(match refused {
            None if ask.unbuilt => {
                let finished = self.staff.read(|index, roster| {
                    let look = Look::of((index, roster), &self.board, &open);
                    ask.own.as_ref().is_none_or(|own| look.finished(own, tip))
                })?;
                if !finished {
                    return Ok(Some(format!(
                        "Its last commit is not built yet, and your own review of it at {} is not recorded. Record it, then \
                         ask once more: `co` marks it ready by itself then",
                        tip.head.short_sha()
                    )));
                }
                self.line.join(change_in_line(None, None));
                Some(format!(
                    "It stays a draft until its last commit is built. {BY_ITSELF}. A push to `{}` takes it out of the line",
                    tip.branch
                ))
            }
            None => {
                match ask.own {
                    Some(_) => self.line.goes_in(change_in_line(None, None), now),
                    None => self.line.drafts_by(&ask.repo, &tip.branch, now),
                }
                None
            }
            Some((text, false, _)) => Some(format!(
                "{text}. Once your own review of it at {} is recorded, ask again: then you may put it \
                 into one of them, or in line for a place",
                tip.head.short_sha()
            )),
            Some((text, true, _))
                if !change.may_wait() && !self.line.holds(&ask.repo, &tip.branch) =>
            {
                Some(format!(
                    "{text}. Does neither fit, no help and no join? Say why in one sentence, in a line of its text, \
                     `{WAITS} <why>`, and ask again: then it waits in line for a place"
                ))
            }
            Some((text, true, row)) => {
                let mends = change
                    .mends()
                    .and_then(|named| self.stopped_by(&ask.repo, named));
                let mend = mends.as_ref().map_or_else(String::new, |run| {
                    format!(
                        ". The main branch is red, {run}, and yours mends that, so it goes before all that does not, and a \
                         team lead makes room for it"
                    )
                });
                let before = self.line.join(change_in_line(row, mends));
                let held = self.line.held(&ask.repo, &tip.branch, now);
                let first = self.line.first(&ask.repo, &tip.branch);
                let first = first.and_then(|one| one.goes_first());
                let then = match ask.own {
                    Some(_) => format!(". {BY_ITSELF}"),
                    None => ", and you hear of it".to_owned(),
                };
                Some(format!(
                    "{}{}{mend}. Until it is joined or has a place it waits in line for a place, {before} before it{}. \
                     {held}Help one of those above meanwhile: that is what frees a place{then}. A push to `{}` takes \
                     yours out of the line",
                    text.start,
                    text.rest,
                    first.unwrap_or_default(),
                    tip.branch
                ))
            }
        })
    }

    /// The open requests of `repo` that take a place there: a design takes none.
    fn changes(&self, repo: &Repo, now: Timestamp) -> Result<Vec<OpenPull>, PassError> {
        let designs = Routing::load(&self.build)?.designs();
        let open = self.pulls.at(repo, now)?;
        let is_design = |one: &&OpenPull| {
            designs
                .as_ref()
                .is_some_and(|designs| designs.hold(repo, &one.files))
        };
        Ok(open.iter().filter(|one| !is_design(one)).cloned().collect())
    }

    /// Whether the change of `ask` is a design.
    fn is_design(&self, ask: &CrowdAsk, now: Timestamp) -> Result<bool, PassError> {
        let Some(designs) = Routing::load(&self.build)?.designs() else {
            return Ok(false);
        };
        let Some(own) = ask.own.as_ref().filter(|_| designs.repository == ask.repo)
        else {
            return Ok(designs.hold(&ask.repo, &ask.files));
        };
        let open = self.pulls.at(&ask.repo, now)?;
        let own = open.iter().find(|one| one.pr == *own);
        Ok(own.is_some_and(|own| designs.hold(&ask.repo, &own.files)))
    }

    /// What takes the `most` places of its repository before the change of `ask`.
    fn taken(
        &self,
        look: &Look<'_>,
        ask: &CrowdAsk,
        most: usize,
        now: Timestamp,
    ) -> Taken {
        let places = Places {
            repo: &ask.repo,
            most,
            most_points: look.most_points,
            done: &look.done,
            now,
        };
        let branch = ask.tip.as_ref().map(|tip| tip.branch.as_str());
        self.line.taken(&places, ask.own.as_ref(), branch)
    }

    /// How far the checks of those of `open` are that take a place; none where GitHub does not tell.
    fn tested(
        &self,
        open: &[OpenPull],
        now: Timestamp,
    ) -> BTreeMap<PullRequestRef, Tested> {
        let done = open.iter().filter(|one| one.takes_place());
        let done: Vec<PullRequestRef> = done.map(|one| one.pr.clone()).collect();
        let tested = self.checks.tested(&done, now).inspect_err(|error| {
            tracing::warn!(%error, "crowded: how far the tests are did not read");
        });
        tested.unwrap_or_default()
    }

    /// What a join into `pr` starts anew, where that merges within minutes without it.
    fn through(&self, pr: &PullRequestRef) -> Result<Option<String>, PassError> {
        let now = self.clock.now();
        let open = self.changes(&pr.repo, now)?;
        let Some(one) = open.iter().find(|one| one.pr == *pr) else {
            return Ok(None);
        };
        let tested = self.tested(&open, now);
        Ok(self.staff.read(|index, roster| {
            let look = Look::of((index, roster), &self.board, &open).with_tested(tested);
            look.through(one).map(|through| through.to_string())
        })?)
    }

    /// The red run that stops the merges in `repo`, where `named` is its link or that of a part of it, such as a job; none
    /// where that does not read.
    fn stopped_by(&self, repo: &Repo, named: &str) -> Option<String> {
        let rows = MainRow::all(&self.build).ok()?;
        let part = |run: &String| named.strip_prefix(run.as_str());
        self.red_run(&rows, repo)?.filter(|run| {
            part(run).is_some_and(|part| part.is_empty() || part.starts_with('/'))
        })
    }

    /// The red run that stops the merges in `repo` now, if one does; none where that does not read.
    fn red_run(&self, rows: &[MainRow], repo: &Repo) -> Option<Option<String>> {
        let Some(row) = rows.iter().find(|row| row.repo == *repo) else {
            return Some(None);
        };
        let read = row.stopped_by(&*self.pulls.github).inspect_err(|error| {
            tracing::warn!(%repo, %error, "crowded: whether the main branch is red did not read");
        });
        read.ok()
    }

    /// The open rows of `task`; none where its plan does not read.
    fn open_rows(&self, task: &str) -> Vec<Row> {
        let plan = self.store.plan(task).inspect_err(|error| {
            tracing::warn!(%error, "crowded: which row a finished change is for did not read");
        });
        plan.map_or_else(|_| Vec::new(), |plan| plan.open_rows())
    }

    /// The team lead who asks, by name, with the reason `because` as it may be kept.
    fn lead_says(
        &self,
        asking: &Asking,
        because: &str,
    ) -> Result<(String, String), Refusal> {
        let reach = self.staff.reach()?;
        if !reach
            .directory
            .held_by(asking.member.as_str())
            .any(|role| role == TEAM_LEAD)
        {
            return Err(Refusal::new(format!(
                "how a change goes in line is a {}'s word",
                called(TEAM_LEAD)
            )));
        }
        Ok((asking.name.to_string(), self.secrets.reason(because)?))
    }

    /// Takes out of the line what needs no place of `repo` any more, by its `open` requests and the cancelled rows. A
    /// request that its author made a draft again gives its place back at `now`, and stands in line for another.
    fn let_go(
        &self,
        repo: &Repo,
        open: &[OpenPull],
        now: Timestamp,
    ) -> Result<(), PassError> {
        let drafts = self.pulls.made_drafts(open);
        if !drafts.is_empty() {
            self.staff.read(|index, roster| {
                for one in drafts {
                    let author = roster.goes_on(index.open(), &one.pr);
                    let Some((author, head)) = author.zip(one.commits.last()) else {
                        continue;
                    };
                    let tip = Tip {
                        branch: one.branch.clone(),
                        head: head.clone(),
                    };
                    self.line.gives_back(Finished {
                        own: Some(one.pr.clone()),
                        ..Finished::of(
                            author,
                            repo,
                            tip,
                            (&one.change(), Some(one.lines)),
                            now.into(),
                        )
                    });
                }
            })?;
        }
        Ok(self.staff.read(|index, _| {
            let cancelled = |row: &Subtask| {
                let task = index.task(&row.task);
                task.is_some_and(|task| task.cancelled.contains_key(&row.row))
            };
            self.line.let_go(repo, open, cancelled);
        })?)
    }

    /// Until when the runs at `head` of `repo` that were added at `since` or later moved it: to their end, or to `now` for one
    /// that waits or goes on, and none keeps a place for longer than [`RUN_KEEPS`]. None where there is none.
    fn last_run(&self, repo: &Repo, head: &Sha, since: At, now: Timestamp) -> Option<At> {
        let runs = self.runs.as_ref()?;
        let added = runs.added_since(since).inspect_err(|error| {
            tracing::warn!(%error, "crowded: which runs keep a place did not read");
        });
        let own = added.ok()?.into_iter().filter(|run| {
            run.what.repo.as_ref() == Some(repo) && run.what.commit.as_ref() == Some(head)
        });
        own.filter_map(|run| {
            let goes = || runs.one(run.id).is_ok_and(|seen| seen.state.open());
            let moved = run.ended.or_else(|| goes().then(|| now.into()))?;
            let most = Timestamp::from(run.added) + RUN_KEEPS - KEPT;
            Some(moved.min(most.into()))
        })
        .max()
    }

    /// Looks at `now` whether the changes in the line of `repo` that waited for their build have it. The author of one that
    /// something else keeps a draft, or that did not read, hears why.
    fn build(&self, repo: &Repo, now: Timestamp) -> Vec<Tell> {
        let mut tells = Vec::new();
        for one in self.line.unbuilt(repo) {
            let Some(own) = &one.own else {
                self.line.built(&one);
                continue;
            };
            match self.marks.stands(own, &one.tip.head) {
                Ok(Stands::Unbuilt) => {}
                Ok(Stands::Free) => self.line.built(&one),
                Ok(Stands::Held(why)) => {
                    self.line.holds_back(&one, now);
                    tells.push(one.is_held(&why));
                }
                Err(error) => {
                    tracing::warn!(pr = %own, %error, "crowded: whether a draft in line is built did not read");
                    if self.line.unread(&one) {
                        tells.push(one.is_unread(&error.to_string()));
                    }
                }
            }
        }
        tells
    }

    /// Marks the draft of `one`, which has one of the `most` places, ready at `now`, and says what its author hears: how to do
    /// it themself where that failed.
    fn mark(&self, one: &Finished, most: usize, now: Timestamp) -> Option<Tell> {
        let own = one.own.as_ref()?;
        let marked = match self.marks.stands(own, &one.tip.head) {
            Ok(Stands::Held(why)) => {
                self.line.holds_back(one, now);
                return Some(one.is_held(&why));
            }
            Ok(Stands::Free) => self.marks.ready(own),
            Ok(Stands::Unbuilt) => Err(Refusal::new("its last commit is not built")),
            Err(error) => Err(error),
        };
        Some(match marked {
            Ok(()) => one.is_ready(),
            Err(error) => {
                tracing::warn!(pr = %own, %error, "crowded: a draft in line was not marked ready");
                one.call(most)
            }
        })
    }

    /// Whom of those in line a place is free for at `now`.
    fn call(&self, now: Timestamp) -> Result<Vec<Tell>, PassError> {
        let rows = MainRow::all(&self.build)?;
        let mut tells = Vec::new();
        for repo in self.line.repositories() {
            let open = match self.changes(&repo, now) {
                Ok(open) => open,
                Err(error) => {
                    tracing::warn!(%repo, %error, "crowded: whether a place is free did not read");
                    continue;
                }
            };
            if self.line.mends(&repo)
                && let Some(red) = self.red_run(&rows, &repo)
            {
                self.line.still_mends(&repo, red.as_deref());
            }
            self.let_go(&repo, &open, now)?;
            self.line
                .runs_move(&repo, |head, since| self.last_run(&repo, head, since, now));
            tells.extend(self.build(&repo, now));
            let few = Few::of(&rows, repo.as_str());
            let called = self.staff.read(|index, roster| {
                let look = Look::of((index, roster), &self.board, &open);
                let places = Places {
                    repo: &repo,
                    most: few.most,
                    most_points: few.most_points,
                    done: &look.done,
                    now,
                };
                self.line
                    .call(&places, &open, &RowPlans { crowd: self, index })
            })?;
            tells.extend(called.tells);
            // GitHub is asked with no lock held.
            let marked = called.ready.iter();
            tells.extend(marked.filter_map(|one| self.mark(one, few.most, now)));
        }
        Ok(tells)
    }
}

impl<G: GitHub + Send + Sync + 'static> Answer<CrowdRoute> for Arc<Crowd<G>> {
    fn answer(&self, asking: &Asking, ask: CrowdAsk) -> Result<Option<String>, Refusal> {
        self.refusal(asking, &ask).map_err(Refusal::of)
    }
}

impl<G: GitHub + Send + Sync + 'static> Answer<ThroughRoute> for Arc<Crowd<G>> {
    fn answer(&self, _: &Asking, pr: PullRequestRef) -> Result<Option<String>, Refusal> {
        self.through(&pr).map_err(Refusal::of)
    }
}

impl<G: GitHub + Send + Sync + 'static> Answer<PlaceRoute> for Arc<Crowd<G>> {
    fn answer(&self, _: &Asking, pr: PullRequestRef) -> Result<Option<String>, Refusal> {
        Ok(self.line.place_of(&pr))
    }
}

impl<G: GitHub + Send + Sync + 'static> Answer<FirstRoute> for Arc<Crowd<G>> {
    fn answer(&self, asking: &Asking, ask: PutFirst) -> Result<usize, Refusal> {
        let (by, because) = self.lead_says(asking, &ask.because)?;
        let first = First { by, because };
        let put = self.line.put_first(&ask.branch, ask.repo.as_ref(), first);
        put.map_err(|why| Refusal::new(format!("the branch {}: {why}", ask.branch)))
    }
}

impl<G: GitHub + Send + Sync + 'static> Answer<ApartRoute> for Arc<Crowd<G>> {
    fn answer(&self, asking: &Asking, ask: PutFirst) -> Result<(), Refusal> {
        let (by, because) = self.lead_says(asking, &ask.because)?;
        let apart = Apart { by, because };
        let set = self.line.set_apart(&ask.branch, ask.repo.as_ref(), apart);
        set.map_err(|why| Refusal::new(format!("the branch {}: {why}", ask.branch)))
    }
}

/// The duty: a pass over the open requests of each repository whose main branch is watched, and over the line for a place.
pub struct Crowded<G>(pub Arc<Crowd<G>>);

/// The requests whose authors heard, while they are open.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CrowdedTold(BTreeSet<PullRequestRef>);

impl Look<'_> {
    /// What the authors of all but the oldest `most` hear, each beside its request, of those `told` does not hold: which
    /// older one theirs goes into. Nothing while none takes another in.
    fn tells(&self, most: usize, told: &CrowdedTold) -> Vec<(PullRequestRef, Tell)> {
        let mut done = self.done.clone();
        done.sort_by_key(|one| one.opened);
        let tell = |(at, one): (usize, &&OpenPull)| {
            let size = self
                .sizes
                .get(&one.pr)
                .copied()
                .unwrap_or(Size::Lines(None));
            let change = (&one.change(), size);
            let nearest = self.nearest(change, done.iter().take(at).copied())?;
            let (member, _) = self.author(&one.pr)?;
            let (pr, repo, link, all) =
                (&one.pr, &one.pr.repo, &nearest.into.pr, done.len());
            let text = format!(
                "**{pr} goes into another request:** {repo} has {all} that are ready, and at most {most} may \
                 be.\n- **Nearest:** {nearest}.\n- **Join it:** `co pr join {link}`, from the folder of your branch, puts \
                 your commits there, tells its author and closes yours.\n- Does yours merge within minutes, or that one? \
                 Then leave it. This comes once."
            );
            Some((pr.clone(), Tell::ask(member.to_owned(), text, Wake::Now)))
        };
        let young = done.iter().enumerate().skip(most);
        young
            .filter(|(_, one)| {
                !one.change().alone()
                    && !told.0.contains(&one.pr)
                    && !matches!(self.holds_up(one), HoldsUp::Readers(_))
            })
            .filter_map(tell)
            .collect()
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Crowded<G> {
    const NAME: &'static str = "crowded";
    const EVERY: Duration = PACE;
    type Told = CrowdedTold;
    type Error = PassError;

    /// A place runs out, and its author hears of that before.
    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.0.line.next(now)
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.0.line.news())
    }

    fn pass(
        &mut self,
        told: &mut CrowdedTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let Crowded(crowd) = self;
        let mut tells = Vec::new();
        let mut unread = None;
        let mut read = false;
        for row in MainRow::all(&crowd.build)? {
            // One that GitHub does not show the App keeps nobody of the others from hearing.
            let open = match crowd.changes(&row.repo, now) {
                Ok(open) => open,
                Err(error) => {
                    tracing::warn!(repo = %row.repo, %error, "crowded: the open requests did not read");
                    unread.get_or_insert(error);
                    continue;
                }
            };
            read = true;
            told.0
                .retain(|pr| pr.repo != row.repo || open.iter().any(|one| one.pr == *pr));
            // Its author hears of a place, and goes on with other work until then.
            // How far the tests are and how large each is is asked only where somebody is to hear which one to join.
            let done = open.iter().filter(|one| one.takes_place());
            let is_full = done.count() > row.most_ready;
            let tested = match is_full {
                true => crowd.tested(&open, now),
                false => BTreeMap::new(),
            };
            let in_line = crowd.line.drafts();
            let heard = crowd.staff.read(|index, roster| {
                let mut look =
                    Look::of((index, roster), &crowd.board, &open).with_tested(tested);
                if is_full {
                    look = look.with_sizes(&RowPlans { crowd, index }, row.most_points);
                }
                look.done.retain(|one| !in_line.contains(&one.pr));
                look.tells(row.most_ready, told)
            })?;
            for (pr, tell) in heard {
                told.0.insert(pr);
                tells.push(tell);
            }
        }
        tells.extend(crowd.call(now)?);
        match unread.filter(|_| !read) {
            Some(error) => Err(error),
            None => Ok(tells),
        }
    }
}
