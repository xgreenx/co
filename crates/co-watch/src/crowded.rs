//! How many pull requests of a repository are open: no further one is opened while as many as may be are ready. Its
//! author reads what each of those needs to come to its merge, and which one takes the change in. Where there are more, the
//! authors of the youngest hear which other one theirs lies nearest to, and the command that joins them. Each hears of a
//! request once.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Build,
    Clock,
    Decision,
    PullRequestRef,
    Refusal,
    Repo,
    Routing,
    RunRef,
    Sha,
    TEAM_LEAD,
    TaskId,
    Whole as _,
    daemon::{
        Route,
        Serves,
    },
};
use co_github::{
    AsTold,
    Carried,
    GitHubError,
    MainRow,
    OpenPull,
    Untold,
    crowd::{
        Change,
        Few,
        JoinLimits,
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
    send::Secrets,
};
use co_run::Runs;
use co_store::{
    Row,
    called::called,
    index::Index,
    order::Subtask,
    roster::Roster,
    spec::FeatureName,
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
use sha2::{
    Digest as _,
    Sha256,
};

use crate::{
    calls::{
        CallBoard,
        Followed,
    },
    duty::PassError,
    event::GitHubEvent,
    headchecks::{
        HeadChecks,
        Tested,
    },
    placeline::{
        Apart,
        Finished,
        First,
        PlaceLine,
        Places,
        Plans,
        Taken,
        Tip,
    },
    prs::Hears,
    stages::Author,
    standings::OpenRequests,
    together::{
        Counted,
        Misfit,
        Piece,
    },
};

mod help;
mod pass;
mod refusal;
mod texts;

use help::Shared;
pub use pass::{
    Crowded,
    CrowdedTold,
};
use texts::{
    Nearest,
    NoneTakes,
    Through,
};

/// How long a list of open requests stands where no event told of a change: one may have been lost.
const STANDS: SignedDuration = SignedDuration::from_mins(15);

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

/// Tells which open request a branch has.
pub trait OfBranch: Send + Sync {
    /// The open request of `branch` in `repo` at `now`, that of a fork aside; none where it has none.
    fn on_branch(
        &self,
        of: (&Repo, &str),
        now: Timestamp,
    ) -> Result<Option<PullRequestRef>, GitHubError>;
}

impl<G: GitHub + Send + Sync> OfBranch for OpenPulls<G> {
    fn on_branch(
        &self,
        (repo, branch): (&Repo, &str),
        now: Timestamp,
    ) -> Result<Option<PullRequestRef>, GitHubError> {
        let open = self.at(repo, now)?;
        let mut own = open.iter().filter(|one| !one.fork);
        Ok(own
            .find(|one| one.branch == branch)
            .map(|one| one.pr.clone()))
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

/// `pr.no-draft`: why there may be no draft more; none where there may be. The daemon's own calls ask it too, which no member
/// makes.
pub struct NoDraftRoute;

impl Route for NoDraftRoute {
    const NAME: &'static str = "pr.no-draft";
    type Ask = NewDraft;
    type Answer = Option<String>;
    const WRITES: bool = false;
}

/// What answers [`NoDraftRoute`].
pub type DraftPlaces = dyn Serves<Route = NoDraftRoute, Error = PassError>;

/// A draft that is to be, and that no other takes in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NewDraft {
    /// One that brings a version, in this repository.
    Version(Repo),
    /// This ready request, which goes back to a draft.
    Back(PullRequestRef),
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
            branch: self.branch(),
            files: &self.files,
            text: &self.text,
        }
    }

    /// The branch that it stands on.
    fn branch(&self) -> Option<&str> {
        self.tip.as_ref().map(|tip| tip.branch.as_str())
    }
}

/// `pr.fits`: why a branch does not go into an open request beside what that has, by what goes together in one; none where it
/// does.
///
/// Its answer first takes out of the line what needs no place any more. A second ask finds nothing left to take out, so one
/// that was cut is asked again.
pub struct FitsRoute;

impl Route for FitsRoute {
    const NAME: &'static str = "pr.fits";
    type Ask = FitsAsk;
    type Answer = Option<String>;
    const WRITES: bool = false;
}

/// A branch that is to be joined into an open request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FitsAsk {
    /// The request.
    pub into: PullRequestRef,
    /// The branch.
    pub branch: String,
    /// Its own request, where it has one.
    pub own: Option<PullRequestRef>,
    /// The paths it changes.
    pub files: Vec<String>,
    /// How many lines it changes; none where that is not known.
    pub lines: Option<u64>,
    /// The rows it is for.
    pub rows: Vec<Subtask>,
    /// Why a team lead has it go in whatever its size; none where nobody does.
    pub because: Option<String>,
}

/// A change as a part of one request.
trait AsPiece {
    /// It, which is for `rows` and changes `lines`.
    fn piece(&self, rows: Vec<Counted>, lines: Option<u64>) -> Piece;
}

impl AsPiece for Change<'_> {
    fn piece(&self, rows: Vec<Counted>, lines: Option<u64>) -> Piece {
        Piece {
            changes: 1 + self.joined(),
            rows,
            lines,
            workflow: Piece::has_workflow(self.files),
            alone: self.closed(),
        }
    }
}

/// How a draft in line stands before it is marked ready.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stands {
    /// The lints wait for the build of its last commit, or a run still checks a push to its branch.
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
    /// What each has and is to take in by the line, where that is told.
    pieces: BTreeMap<PullRequestRef, Vec<Piece>>,
    /// What one of them may hold.
    limits: JoinLimits,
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
            pieces: BTreeMap::new(),
            limits: JoinLimits::default(),
        }
    }

    /// The same where `plans` tells what each has and is to take in, but for the change on `branch`, and one that takes others
    /// in keeps `limits`.
    fn with_pieces<G: GitHub>(
        self,
        plans: &RowPlans<'_, G>,
        limits: JoinLimits,
        branch: Option<&str>,
    ) -> Look<'l> {
        let all = self.done.iter().chain(&self.drafts);
        let pieces = all.map(|one| {
            let mut pieces = vec![plans.request(one)];
            let followers = plans.crowd.line.followers(&one.pr.repo, branch);
            let into = followers
                .into_iter()
                .filter(|(into, _)| *into == one.branch);
            pieces.extend(into.map(|(_, piece)| piece));
            (one.pr.clone(), pieces)
        });
        Look {
            pieces: pieces.collect(),
            limits,
            ..self
        }
    }

    /// Whether `pieces` go into `one`, beside what that has.
    fn fits(&self, one: &OpenPull, pieces: &[Piece]) -> Result<(), Misfit> {
        let own = self.pieces.get(&one.pr).into_iter().flatten();
        let all = own.chain(pieces);
        match one.draft {
            true => Piece::in_a_draft(all),
            false => Piece::together(all, self.limits),
        }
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

    /// The first row that `pr` is for, where a message about it goes; none where it names none.
    fn piece(&self, pr: &PullRequestRef) -> Option<String> {
        let mut rows = self.index.open().rows_for(pr);
        rows.find_map(|(task, rows)| Some(format!("{}/{}", task.id, rows.first()?)))
    }

    /// Whether the author's own review of the draft `pr` approves the commit of `tip`. One of an earlier commit counts where
    /// `carried` takes it on; at a commit that no look has seen yet, one of that commit alone does.
    fn finished(&self, pr: &PullRequestRef, tip: &Tip, carried: &Carried) -> bool {
        let head = Some(&tip.head);
        self.index.open().any(|task| {
            let mut carry = AsTold(carried);
            let Ok(own) = task.turns(&mut carry).own(pr, head);
            own.is_some_and(|own| own.decision == Decision::Approve)
        })
    }

    /// The same of a commit that a push brought: refused while no look has told whether a review of an earlier commit counts
    /// there.
    fn finished_since(
        &self,
        pr: &PullRequestRef,
        tip: &Tip,
        carried: &Carried,
    ) -> Result<bool, Untold> {
        if self.finished(pr, tip, carried) {
            return Ok(true);
        }
        for task in self.index.open() {
            let mut told = carried;
            task.turns(&mut told).own(pr, Some(&tip.head))?;
        }
        Ok(false)
    }

    /// Each who judged `one`, but for its author.
    fn judges(&self, one: &OpenPull) -> BTreeSet<&str> {
        let author = self.author(&one.pr).map(|(member, _)| member);
        let judges = self.index.open().flat_map(|task| {
            let verdicts = task
                .verdicts()
                .filter(|given| given.body.subject.of(task).link() == Some(&one.pr));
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
        if one.draft {
            return HoldsUp::Nothing;
        }
        let judges = self.judges(one);
        if !judges.is_empty() || self.board.seats(&one.pr).is_some_and(reads) {
            HoldsUp::Readers(judges.len())
        } else if one.is_large() {
            HoldsUp::Large
        } else {
            HoldsUp::Nothing
        }
    }

    /// The files of `change`, which is `pieces`, that `one` changes too, where it takes that in: what goes together with it, but
    /// for one that merges within minutes without it.
    fn takes(
        &self,
        one: &'l OpenPull,
        (change, pieces): (&Change<'_>, &[Piece]),
    ) -> Option<Vec<&'l str>> {
        let takes = self.fits(one, pieces).is_ok() && self.through(one).is_none();
        takes.then(|| change.shares(one))
    }

    /// Why none of `others` takes `pieces` in.
    fn why_none(
        &self,
        pieces: &[Piece],
        others: impl Iterator<Item = &'l OpenPull>,
    ) -> NoneTakes {
        if pieces.iter().any(|one| one.alone) {
            return NoneTakes::OwnWord;
        }
        if pieces.iter().any(|one| one.workflow) {
            return NoneTakes::Workflow;
        }
        let fits: Vec<_> = others.map(|one| self.fits(one, pieces)).collect();
        if fits.iter().any(Result::is_ok) {
            return NoneTakes::Through;
        }
        let why = fits.into_iter().filter_map(Result::err);
        NoneTakes::Misfits(why.filter(|why| *why != Misfit::Alone).collect())
    }

    /// The one of `others` that `change`, which is `pieces`, is best joined with: the one that shares the most files with it, then
    /// the one where that holds up least and starts the fewest tests anew, then the most folders, the oldest first. None where
    /// none takes another in or each that does merges within minutes.
    fn nearest(
        &self,
        (change, pieces): (&Change<'_>, &[Piece]),
        others: impl Iterator<Item = &'l OpenPull>,
    ) -> Option<Nearest<'l>> {
        let ranked = others.filter_map(|one| {
            let shared = self.takes(one, (change, pieces))?.len();
            let held = (self.holds_up(one), self.tested(one).tenths);
            let rank = (
                shared,
                Reverse(held),
                change.folders(one),
                Reverse(one.opened),
            );
            Some((rank, one))
        });
        let (_, into) = ranked.max_by_key(|(rank, _)| *rank)?;
        Some(self.joined(change, into))
    }

    /// The draft that `change`, which is `pieces`, goes into: the one that shares the most files with it, else any one, the same
    /// for `key` at each ask. One that `waits` in line for its place comes after the others, since a push takes it out of the
    /// line. None where no draft takes it in.
    fn any_draft(
        &self,
        (change, pieces): (&Change<'_>, &[Piece]),
        key: &str,
        waits: impl Fn(&OpenPull) -> bool,
    ) -> Option<Nearest<'l>> {
        let takes = self.drafts.iter().copied();
        let takes = takes.filter(|one| self.fits(one, pieces).is_ok());
        let into = takes.max_by_key(|one| {
            let lot = Sha256::digest(format!("{key} {}", one.pr));
            (change.shares(one).len(), !waits(one), lot)
        })?;
        Some(self.joined(change, into))
    }

    /// `into` as the one that `change` is to be joined with.
    fn joined(&self, change: &Change<'_>, into: &'l OpenPull) -> Nearest<'l> {
        Nearest {
            shared: Shared(change.shares(into)),
            author: self.author(&into.pr).map(|(_, name)| name),
            piece: self.piece(&into.pr),
            into,
        }
    }
}

/// The rows of the finished changes and of the open requests, by the plans of their tasks.
struct RowPlans<'p, G> {
    crowd: &'p Crowd<G>,
    index: &'p Index,
}

impl<G: GitHub> RowPlans<'_, G> {
    /// The rows, each by its task and its name, of the request `own`, else `rows`. A request that took others in is for
    /// several.
    fn rows(
        &self,
        own: Option<&PullRequestRef>,
        rows: &[Counted],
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
        let rows = rows.iter().map(|one| &one.row);
        rows.map(|row| (row.task.to_string(), row.row.clone()))
            .collect()
    }

    /// The features that `rows` serve, each with its task.
    fn features(&self, rows: &[(String, String)]) -> BTreeSet<FeatureName> {
        let rows = self.counted(rows).into_iter();
        rows.flat_map(|row| row.features).collect()
    }

    /// `rows` with their points and their features, those too that ended.
    fn counted(&self, rows: &[(String, String)]) -> Vec<Counted> {
        let counted = rows.iter().filter_map(|(task, row)| {
            let task: TaskId = task.parse().ok()?;
            let stands = self.crowd.any_row(task.as_str(), row);
            let points = stands.as_ref().and_then(|stands| stands.points);
            let served = stands.into_iter().flat_map(|stands| stands.features);
            let features = served.map(|one| FeatureName {
                task: one.task.or_else(|| Some(task.clone())),
                ..one
            });
            Some(Counted {
                points: points.map(|points| u32::from(u8::from(points))),
                features: features.collect(),
                row: Subtask {
                    row: row.clone(),
                    task: task.clone(),
                },
            })
        });
        counted.collect()
    }

    /// The open request `one` as a part of one request, with the points that it has in line.
    fn request(&self, one: &OpenPull) -> Piece {
        let (change, line) = (one.change(), &self.crowd.line);
        let in_line = line.piece(&one.pr.repo, &one.branch);
        let rows = self.counted(&self.rows(Some(&one.pr), &[]));
        change
            .piece(rows, Some(one.lines))
            .keeping(in_line.as_ref())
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
        let rows = |change: &Finished| self.rows(change.own.as_ref(), &change.rows);
        let (one, other) = (rows(one), rows(other));
        let waits = |rows: &[(String, String)], others: &[(String, String)]| {
            rows.iter()
                .any(|(task, row)| self.waits_for(task, row, others))
        };
        waits(&one, &other) || waits(&other, &one)
    }

    fn rows(&self, one: &Finished) -> Vec<Counted> {
        self.counted(&RowPlans::rows(self, one.own.as_ref(), &one.rows))
    }
}

/// What a join into a request holds up, the least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum HoldsUp {
    /// Nobody reads it, and it is small or a draft.
    Nothing,
    /// Nobody reads it, and it is large.
    Large,
    /// Somebody else than its author reads it or gave a verdict, as so many did: a join sends each of them back.
    Readers(usize),
}

impl<G: GitHub> Crowd<G> {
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

    /// The drafts of `repo`, whatever they are for: each that the App or the owner opened, and each that a member goes
    /// on with.
    fn drafts(
        &self,
        repo: &Repo,
        now: Timestamp,
    ) -> Result<Vec<PullRequestRef>, PassError> {
        let open = self.pulls.at(repo, now)?;
        Ok(self.staff.read(|index, roster| {
            let goes_on = |pr| roster.goes_on(index.open(), pr).is_some();
            let drafts = open.iter().filter(|one| one.draft && !one.fork);
            drafts
                .filter(|one| one.ours || goes_on(&one.pr))
                .map(|one| one.pr.clone())
                .collect()
        })?)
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
            limits: look.limits,
            done: &look.done,
            now,
        };
        self.line.taken(&places, ask.own.as_ref(), ask.branch())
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

    /// Why the branch of `ask` does not go into its request beside what that has and is to take in by the line. One that
    /// stands there already goes on.
    fn fits(&self, asking: &Asking, ask: &FitsAsk) -> Result<Option<String>, PassError> {
        let (repo, now) = (&ask.into.repo, self.clock.now());
        let open = self.changes(repo, now)?;
        self.let_go(repo, &open, now)?;
        let Some(into) = open.iter().find(|one| one.pr == ask.into) else {
            let all = self.pulls.at(repo, now)?;
            let design = all.iter().any(|one| one.pr == ask.into);
            return Ok(design.then(|| format!("{} is a design", ask.into)));
        };
        if into.change().took_in(&ask.branch) {
            return Ok(None);
        }
        if let Some(because) = &ask.because {
            let says = self.lead_says(asking, because);
            return Ok(says.err().map(|why| why.to_string()));
        }
        let few = Few::of(&MainRow::all(&self.build)?, repo);
        let own = open.iter().find(|one| Some(&one.pr) == ask.own.as_ref());
        let in_line = self.line.piece(repo, &ask.branch);
        Ok(self.staff.read(|index, roster| {
            let plans = RowPlans { crowd: self, index };
            let look = Look::of((index, roster), &self.board, &open).with_pieces(
                &plans,
                few.limits,
                Some(&ask.branch),
            );
            let rows = ask.rows.iter();
            let rows = rows.map(|row| (row.task.to_string(), row.row.clone()));
            let rows = plans.counted(&rows.collect::<Vec<_>>());
            let piece = Piece {
                changes: 1 + own.map_or(0, |own| own.change().joined()),
                rows,
                lines: ask.lines,
                workflow: Piece::has_workflow(&ask.files),
                // A team lead's word, a version and a repair stand in line.
                alone: in_line.as_ref().map_or_else(
                    || own.is_some_and(|own| own.change().closed()),
                    |one| one.alone,
                ),
            };
            let fits = look.fits(into, &[piece.keeping(in_line.as_ref())]);
            fits.err().map(|why| why.to_string())
        })?)
    }

    /// The red run that stops the merges in `repo`, where it is `named`; none where that does not read.
    fn stopped_by(&self, repo: &Repo, named: &RunRef) -> Option<String> {
        let rows = MainRow::all(&self.build).ok()?;
        let same = |run: &String| run.parse().is_ok_and(|run: RunRef| run == *named);
        self.red_run(&rows, repo)?.filter(same)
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

    /// The `row` of `task`, one that ended too; none where the plan does not read.
    fn any_row(&self, task: &str, row: &str) -> Option<Row> {
        let plan = self.store.plan(task).inspect_err(|error| {
            tracing::warn!(%error, "crowded: how large a change is did not read");
        });
        let plan = plan.ok()?;
        plan.every().iter().find(|one| one.id() == row).cloned()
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
}

impl<G: GitHub + Send + Sync + 'static> Answer<CrowdRoute> for Arc<Crowd<G>> {
    fn answer(&self, asking: &Asking, ask: CrowdAsk) -> Result<Option<String>, Refusal> {
        self.refusal(asking, &ask).map_err(Refusal::of)
    }
}

impl<G: GitHub + Send + Sync + 'static> Serves for Crowd<G> {
    type Route = NoDraftRoute;
    type Error = PassError;

    fn serve(&self, draft: NewDraft) -> Result<Option<String>, PassError> {
        self.no_draft(&draft)
    }
}

impl<G: GitHub + Send + Sync + 'static> Answer<ThroughRoute> for Arc<Crowd<G>> {
    fn answer(&self, _: &Asking, pr: PullRequestRef) -> Result<Option<String>, Refusal> {
        self.through(&pr).map_err(Refusal::of)
    }
}

impl<G: GitHub + Send + Sync + 'static> Answer<FitsRoute> for Arc<Crowd<G>> {
    fn answer(&self, asking: &Asking, ask: FitsAsk) -> Result<Option<String>, Refusal> {
        self.fits(asking, &ask).map_err(Refusal::of)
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
