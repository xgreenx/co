//! The line of finished work that the limit of ready requests keeps from its reviewers. Its author goes on with another
//! piece meanwhile, and hears once a place is free, whoever waited longest first, but for one that a team lead puts first.
//! As soon as two that share no file wait, they go together into one request, which gets the place.

use std::{
    collections::BTreeSet,
    mem,
    ops::Range,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Clock,
    PullRequestRef,
    Repo,
    Sha,
    TEAM_LEAD,
    Whole as _,
};
use co_github::{
    OpenPull,
    crowd::{
        Change,
        JoinLimits,
    },
};
use co_messages::messages::{
    record::Wake,
    room::{
        Part,
        Room,
    },
};
use co_store::{
    order::Subtask,
    task::{
        Of,
        Task,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
};
use thiserror::Error;

use crate::{
    duty::{
        News,
        Tell,
        To,
        news::{
            Bell,
            BellNews,
        },
    },
    event::{
        GitHubEvent,
        PrChange,
    },
    hook::Kind,
    prs::Hears,
    state::{
        StateError,
        StateFile,
    },
    together::{
        Counted,
        Piece,
    },
};

mod alone;
mod group;

use alone::Alones;
pub(crate) use group::Plans;
pub use group::{
    Apart,
    Together,
};

/// How long a free place is kept for whoever heard of it, and after each move of its draft.
pub(crate) const KEPT: SignedDuration = SignedDuration::from_mins(15);

/// How long a place is kept at most, whatever moves its draft.
const MOST_KEPT: SignedDuration = SignedDuration::from_hours(2);

/// How long before the end of a place its author hears that it runs out.
const WARNED: SignedDuration = SignedDuration::from_mins(5);

/// How long after a draft in line did not read it is read again: nothing announces that it would.
const UNREAD: SignedDuration = SignedDuration::from_mins(1);

/// How long after a push a team lead's word waits for the author to ask again.
const WORD: SignedDuration = SignedDuration::from_hours(24);

/// Where a branch stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tip {
    /// Its name.
    pub branch: String,
    /// Its last commit.
    pub head: Sha,
}

/// Why a finished change goes before the others in line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct First {
    /// The team lead whose word it is, by name.
    pub by: String,
    /// Their reason.
    pub because: String,
}

/// Why no change was put first, or set apart.
#[derive(Debug, Error)]
pub(crate) enum NotFirst {
    /// None of that name waits; those that do, by their branches.
    #[error("it waits in no line for a place. Those that wait: {}", if .0.is_empty() { "none".to_owned() } else { .0.join(", ") })]
    Unknown(Vec<String>),
    /// None of that name waits, and which repository it is of was not said; those that wait, by their branches.
    #[error("it waits in no line for a place, so name its repository with `--repo`. Those that wait: {}", if .0.is_empty() { "none".to_owned() } else { .0.join(", ") })]
    Unplaced(Vec<String>),
    /// The word was not kept.
    #[error(transparent)]
    Unkept(StateError),
    /// One waits in each of these repositories.
    #[error("it waits in {}: name one with `--repo`", .0.iter().map(Repo::to_string).collect::<Vec<_>>().join(" and "))]
    Several(Vec<Repo>),
}

/// What goes before what in the line of a repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// It mends the red main branch.
    Mends,
    /// A team lead put it first.
    First,
    /// It waits its turn.
    Turn,
}

/// A finished change that waits for a place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finished {
    /// Its author, by the roster's id.
    pub member: String,
    /// The author's name.
    pub name: String,
    /// The repository it goes into.
    pub repo: Repo,
    /// Its draft, where it has one.
    pub own: Option<PullRequestRef>,
    /// Its rows of a plan, each with the points that it had first; none where its author has several that it may be. An older
    /// co kept one, without points.
    #[serde(default, alias = "row", deserialize_with = "Kept::rows")]
    pub rows: Vec<Counted>,
    /// Its branch as it was finished.
    pub tip: Tip,
    /// Since when it waits.
    pub since: At,
    /// When its author heard of a free place; none before, nor while they work on it again.
    pub told: Option<At>,
    /// The red run on the main branch that its text says it mends, by its link, where nothing else merges there meanwhile.
    #[serde(default)]
    pub mends: Option<String>,
    /// Whether a team lead was asked to make room for it.
    #[serde(default)]
    pub room: bool,
    /// Who put it first; none where it waits its turn.
    #[serde(default)]
    pub first: Option<First>,
    /// When a push came that its author works on since: it waits for no place then, and keeps the word of a team lead for
    /// the next time that they ask. None once they heard of a place.
    #[serde(default)]
    pub works: Option<At>,
    /// The commit of its draft that it waited with before a push of which nobody knows yet whether it only took the base in.
    #[serde(default)]
    pub before: Option<Sha>,
    /// When its branch last moved since its author heard of a place: a push, which a join is too, or a run at its commit.
    #[serde(default)]
    pub moved: Option<At>,
    /// Whether its author heard that the place runs out.
    #[serde(default)]
    pub warned: bool,
    /// Whether a place of its own ended: it keeps its place in line for when its author asks again.
    #[serde(default)]
    pub ran_out: bool,
    /// The paths it changes; none where they are not known.
    #[serde(default)]
    pub files: Vec<String>,
    /// How many lines it changes; none where that is not known.
    #[serde(default)]
    pub lines: Option<u64>,
    /// Whether nothing goes in with it: it brings a version, or mends a red run.
    #[serde(default)]
    pub alone: bool,
    /// Whether it brings a version, which goes in by itself.
    #[serde(default)]
    pub version: bool,
    /// How many others its request took in, as that says.
    #[serde(default)]
    pub took: usize,
    /// The one request that it goes into with others; none while it waits by itself.
    #[serde(default)]
    pub together: Option<Together>,
    /// By whose word it goes in by itself; none where others may go with it.
    #[serde(default)]
    pub apart: Option<Apart>,
    /// Whether its author asked to have its draft ready, which is then marked so for them once it has a place.
    #[serde(default)]
    pub asked: bool,
    /// Whether its last commit waits for the build that the lints read, or a push to its branch is still checked: it wants
    /// no place until then.
    #[serde(default)]
    pub unbuilt: bool,
    /// Whether its author heard that how it stands could not be read.
    #[serde(default)]
    pub unread: bool,
}

/// The rows of a change in line, as a file of the line holds them.
#[derive(Deserialize)]
#[serde(untagged)]
enum Kept {
    Rows(Vec<Counted>),
    Row(Option<Subtask>),
}

impl Kept {
    fn rows<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Counted>, D::Error> {
        Ok(match Kept::deserialize(from)? {
            Kept::Rows(rows) => rows,
            Kept::Row(row) => {
                let row = row.into_iter();
                row.map(Counted::from).collect()
            }
        })
    }
}

/// What a look at the free places brings.
#[derive(Debug, Default)]
pub(crate) struct Called {
    /// What the authors and the team leads hear.
    pub(crate) tells: Vec<Tell>,
    /// The drafts that have a place and whose authors asked to have them ready.
    pub(crate) ready: Vec<Finished>,
}

/// How long a finished change waited until its author heard of a place, or another request took it in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waited {
    /// The repository it goes into.
    pub repo: Repo,
    /// Its row of a plan, where it is for one alone.
    #[serde(default)]
    pub row: Option<Subtask>,
    /// Its draft, where it had one.
    #[serde(default)]
    pub own: Option<PullRequestRef>,
    /// Since when it waited.
    pub since: At,
    /// Until when.
    pub until: At,
}

impl Waited {
    /// The name in the daemon's state of the file that keeps the last ones.
    pub const FILE: &'static str = "place-waits.json";

    /// How long one is kept: the days that are counted, and one that is not over.
    const KEPT: SignedDuration = SignedDuration::from_hours(8 * 24);

    /// Those kept at `path`; none where nothing waited yet.
    pub fn kept(path: PathBuf) -> Result<Vec<Waited>, StateError> {
        Ok(StateFile::<Vec<Waited>>::open(path)?.state().clone())
    }

    /// How long it waited.
    pub fn time(&self) -> SignedDuration {
        Timestamp::from(self.until).duration_since(self.since.into())
    }
}

/// When finished changes waited for a place.
#[derive(Clone, Debug, Default)]
pub(crate) struct PlaceWaits(Vec<Waited>);

impl PlaceWaits {
    /// Those of `row` of `task`, by its name or by a request of it.
    pub(crate) fn of(&self, task: &Task, row: &str) -> Vec<Range<Timestamp>> {
        let own = self.0.iter().filter(|one| {
            let named =
                |named: &Subtask| named.task.as_str() == task.id && named.row == row;
            let linked = |pr: &PullRequestRef| {
                task.rows_of(pr, Of::Any).iter().any(|one| one == row)
            };
            one.row.as_ref().is_some_and(named) || one.own.as_ref().is_some_and(linked)
        });
        own.map(|one| one.since.into()..one.until.into()).collect()
    }
}

impl Finished {
    /// `change` of `author`, by the roster's id and by name, of so many lines, on the branch of `tip` in `repo`, which waits from `since` on.
    pub(crate) fn of(
        author: (&str, &str),
        repo: &Repo,
        tip: Tip,
        (change, lines): (&Change<'_>, Option<u64>),
        since: At,
    ) -> Finished {
        let (member, name) = author;
        Finished {
            member: member.to_owned(),
            name: name.to_owned(),
            repo: repo.clone(),
            own: None,
            rows: Vec::new(),
            tip,
            since,
            told: None,
            mends: None,
            room: false,
            first: None,
            works: None,
            before: None,
            moved: None,
            warned: false,
            ran_out: false,
            files: change.files.to_vec(),
            lines,
            alone: change.closed(),
            version: change.brings_version(),
            took: change.joined(),
            together: None,
            apart: None,
            asked: false,
            unbuilt: false,
            unread: false,
        }
    }

    /// Its wait, over at `until`.
    fn waited(&self, until: At) -> Waited {
        Waited {
            repo: self.repo.clone(),
            row: match self.rows.as_slice() {
                [one] => Some(one.row.clone()),
                _ => None,
            },
            own: self.own.clone(),
            since: self.since,
            until,
        }
    }

    /// Whether its author heard of no place yet and does of one in `now`, the line as it is after a change.
    fn is_called(&self, now: &[Finished]) -> bool {
        let same = |one: &&Finished| one.is(&self.repo, &self.tip.branch);
        self.told.is_none() && now.iter().find(same).is_some_and(|one| one.told.is_some())
    }

    /// Those of `line` whose author has not heard of a place.
    fn waiting(line: &[Finished]) -> impl Iterator<Item = &Finished> {
        line.iter().filter(|one| one.waits())
    }

    /// Whether it waits for a place that its author has not heard of.
    fn waits(&self) -> bool {
        self.told.is_none() && self.works.is_none()
    }

    /// Whether it takes a place of its own before those behind it: one that waits for its author, for its build or for the
    /// request of another takes none.
    fn wants_place(&self) -> bool {
        self.works.is_none() && !self.unbuilt && !self.follows()
    }

    /// Whether its place in line, which waits for its author to ask again, has run out.
    fn is_over(&self, now: Timestamp) -> bool {
        let waited = |since: At| now.duration_since(since.into()) >= WORD;
        self.works.is_some_and(waited)
    }

    /// Its author has a place from `now` on, but for one that they have already.
    fn gets_place(&mut self, now: At) {
        if self.told.is_none() {
            self.told = Some(now);
            self.moved = None;
            self.warned = false;
        }
        self.works = None;
        self.before = None;
        self.ran_out = false;
    }

    /// Its branch moved at `now`, so a place that its author has is kept from then on.
    fn moves(&mut self, now: At) {
        if self.told.is_some() && self.moved.is_none_or(|moved| moved < now) {
            let ends = self.place_ends();
            self.moved = Some(now);
            // The author heard of an end that stays where it is.
            self.warned &= self.place_ends() == ends;
        }
    }

    /// When the place that its author heard of ends; none where they heard of none. Moves count once it has a draft.
    fn place_ends(&self) -> Option<Timestamp> {
        let told = Timestamp::from(self.told?);
        let moved = self.moved.filter(|_| self.own.is_some());
        let last = moved.map_or(told, |moved| told.max(moved.into()));
        Some((last + KEPT).min(told + MOST_KEPT))
    }

    /// The places of `repo` in `line` that ended by `now` are free: each change goes before all that wait their turn as it
    /// does, and waits for no place until its author asks again.
    fn run_out(line: &mut Vec<Finished>, repo: &Repo, now: Timestamp) {
        for at in 0..line.len() {
            if line[at].repo != *repo || !line[at].missed(now) {
                continue;
            }
            let mut one = line.remove(at);
            one.asks_again(now.into());
            let ahead = line
                .iter()
                .take(at)
                .position(|other| other.repo == one.repo && other.rank() >= one.rank());
            line.insert(ahead.unwrap_or(at), one);
        }
    }

    /// What the authors in `line` hear, once for each end, whose place of `repo` runs out soon after `now`.
    fn warn(line: &mut [Finished], repo: &Repo, now: Timestamp) -> Vec<Tell> {
        let soon = |one: &&mut Finished| {
            let ends = one.place_ends();
            one.repo == *repo
                && !one.warned
                && ends.is_some_and(|ends| now >= ends - WARNED)
        };
        let warned = line.iter_mut().filter(soon).map(|one| {
            one.warned = true;
            let (what, how) = one.goes_in_by();
            let text = format!(
                "**Your place in {repo} for {what} runs out within {} minutes:** {how} until then. A push to its draft, a \
                 join or a run at its last commit keeps it for {} minutes more, up to {} hours in all. After that the next \
                 in line hears of it, and yours stands first again once you ask with `gh pr ready`.",
                WARNED.as_mins(),
                KEPT.as_mins(),
                MOST_KEPT.as_hours()
            );
            // The place is lost without them.
            Tell::notice(one.member.clone(), text, Wake::Now)
        });
        warned.collect()
    }

    /// It keeps its place in line, and waits from `now` on for its author to ask again.
    fn asks_again(&mut self, now: At) {
        self.told = None;
        self.works = Some(now);
        self.ran_out = true;
        self.asked = false;
        self.unbuilt = false;
    }

    /// A push of `head` at `now` made it work again, but for one whose author has a place.
    fn pushed(&mut self, head: &Sha, now: At) {
        let before = mem::replace(&mut self.tip.head, head.clone());
        if self.waits() && self.own.is_some() {
            self.before = Some(before);
        }
        self.unbuilt = false;
        self.works = self.told.is_none().then_some(now);
        self.moves(now);
    }

    /// The push since `before` only took the base in: it waits as it did, once its last commit is built.
    fn waits_on(&mut self) {
        self.before = None;
        self.works = None;
        self.unbuilt = true;
    }

    /// Whether it keeps its place in line for when its author asks again, after a push that brought more than the base.
    fn stays(&self) -> bool {
        self.told.is_some()
            || self.first.is_some()
            || self.apart.is_some()
            || self.ran_out
            || self.leads() && self.own.is_some()
    }

    fn rank(&self) -> Rank {
        match (&self.mends, &self.first) {
            (Some(_), _) => Rank::Mends,
            (None, Some(_)) => Rank::First,
            (None, None) => Rank::Turn,
        }
    }

    /// The place in `line` before all of its repository that it goes before by rank; none where there are none.
    fn before(&self, line: &[Finished]) -> Option<usize> {
        line.iter()
            .position(|other| other.repo == self.repo && other.rank() > self.rank())
    }

    /// That it goes before the others by a team lead's word, for whoever waits behind it; none where nobody said so.
    pub(crate) fn goes_first(&self) -> Option<String> {
        let First { by, because } = self.first.as_ref()?;
        Some(format!(
            " (`{}` goes first, by {by}: {because})",
            self.tip.branch
        ))
    }

    /// The place in `line` of the one that waits on `branch`, of `repo` where that is named.
    fn the_one(
        line: &[Finished],
        branch: &str,
        repo: Option<&Repo>,
    ) -> Result<usize, NotFirst> {
        let named = |one: &Finished| {
            one.tip.branch == branch
                && one.waits()
                && repo.is_none_or(|repo| one.repo == *repo)
        };
        let places: Vec<usize> = (0..line.len()).filter(|&at| named(&line[at])).collect();
        match places[..] {
            [at] => Ok(at),
            [] => Err(NotFirst::Unknown(
                Finished::waiting(line)
                    .map(|one| one.tip.branch.clone())
                    .collect(),
            )),
            _ => Err(NotFirst::Several(
                places.iter().map(|&at| line[at].repo.clone()).collect(),
            )),
        }
    }

    fn is(&self, repo: &Repo, branch: &str) -> bool {
        self.repo == *repo && self.tip.branch == branch
    }

    /// Takes over from `draft`, its request, what that changes, says and took in.
    fn learn_from(&mut self, draft: &OpenPull) {
        let change = draft.change();
        self.own.get_or_insert_with(|| draft.pr.clone());
        self.files = change.files.to_vec();
        self.lines = Some(draft.lines);
        self.alone = change.closed();
        self.version = change.brings_version();
        self.took = change.joined();
    }

    /// Whether it still has to go in, by the `open` requests of its repository.
    fn is_left_out(&self, open: &[OpenPull]) -> bool {
        match &self.own {
            Some(own) => open.iter().any(|one| one.pr == *own && one.draft),
            None => open.iter().all(|one| one.branch != self.tip.branch),
        }
    }

    /// Whether one of the `open` requests of its repository took it in, as its text says, up to its last commit. One that
    /// merely stands on it waits for it.
    fn is_brought(&self, open: &[OpenPull]) -> bool {
        let took = open
            .iter()
            .filter(|one| !one.fork && one.change().took_in(&self.tip.branch));
        took.flat_map(|one| &one.commits)
            .any(|held| *held == self.tip.head)
    }

    /// Whether its author heard of a place and let it go by.
    fn missed(&self, now: Timestamp) -> bool {
        self.place_ends().is_some_and(|ends| now >= ends)
    }

    /// What a team lead hears where it mends the red main branch and none of the `most` places is free.
    fn asks_room(&self, most: usize) -> Option<Tell> {
        let run = self.mends.as_ref()?;
        let what = match &self.own {
            Some(own) => own.to_string(),
            None => format!("the branch `{}`", self.tip.branch),
        };
        let text = format!(
            "**Make room in {} for {what}, {}'s:** it mends the red main branch, {run}, where nothing else merges until \
             then, and all {most} places are taken.\n- **How:** `gh pr ready --undo <link>` on the ready request that can \
             wait best. Then tell its author to run `gh pr ready <link>` at once: it waits in line, and its author hears \
             when a place is free.\n- {} hears of the place by itself.",
            self.repo, self.name, self.name
        );
        Some(Tell::act(TEAM_LEAD, text, Wake::Now))
    }

    /// What goes in, and how its author does it.
    fn goes_in_by(&self) -> (String, String) {
        match &self.own {
            Some(own) => (own.to_string(), format!("`gh pr ready {own}`")),
            None => (
                format!("your branch `{}`", self.tip.branch),
                "open its request, from the folder of the branch,".to_owned(),
            ),
        }
    }

    /// Whoever goes on with the work of its request; its author where no request shows it yet.
    fn its_worker(&self) -> To {
        To::piece(self.member.clone(), self.own.clone())
    }

    /// What its author hears once its draft was marked ready for them.
    pub(crate) fn is_ready(&self) -> Tell {
        let (what, _) = self.goes_in_by();
        let text = format!(
            "**{what} is ready for its reviewers:** its last commit is built and a place was free, so `co` marked it. You \
             have nothing to do."
        );
        Tell::notice(self.its_worker(), text, Wake::Ride)
    }

    /// What its author hears once something besides a place keeps its request a draft: `why`.
    pub(crate) fn is_held(&self, why: &str) -> Tell {
        let (what, how) = self.goes_in_by();
        let text = format!(
            "**{what} stays a draft:** {why}\n\nIt keeps its place in line. Mend that, then ask once more: {how}."
        );
        Tell::act(self.its_worker(), text, Wake::Now)
    }

    /// What its author hears where `why` kept the daemon from reading how it stands.
    pub(crate) fn is_unread(&self, why: &str) -> Tell {
        let (what, how) = self.goes_in_by();
        let text = format!(
            "**{what} waits still:** whether it may be ready could not be read: {why}\n\nIt keeps its place in line and is \
             looked at again each minute. Where that goes on, ask once more: {how}."
        );
        Tell::notice(self.its_worker(), text, Wake::Ride)
    }

    /// What its author hears once one of the `most` places of its repository is free.
    pub(crate) fn call(&self, most: usize) -> Tell {
        let (what, how) = self.goes_in_by();
        let text = format!(
            "**One of the {most} places of {} is free for {what}:** {how} within {} minutes. A push to its draft, a join or a \
             run at its last commit keeps it for {} more. After that the next in line hears of it.",
            self.repo,
            KEPT.as_mins(),
            KEPT.as_mins()
        );
        // The place goes to the next in line without them.
        Tell::act(self.member.clone(), text, Wake::Now)
    }
}

/// The places of a repository.
pub(crate) struct Places<'p> {
    pub(crate) repo: &'p Repo,
    /// How many requests may be ready.
    pub(crate) most: usize,
    /// What one request may hold.
    pub(crate) limits: JoinLimits,
    /// Those that are ready.
    pub(crate) done: &'p [&'p OpenPull],
    pub(crate) now: Timestamp,
}

/// What takes the places that a change may want.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Taken {
    /// The requests that have one.
    pub(crate) done: usize,
    /// The finished changes in line that get one first.
    pub(crate) ahead: usize,
}

impl Taken {
    /// Whether one of `most` places is left.
    pub(crate) fn leave_one(self, most: usize) -> bool {
        self.done + self.ahead < most
    }
}

impl Places<'_> {
    /// What takes them before the change `own` on `branch`: a draft has none, but whoever in `line` heard of one keeps
    /// it for a while, whoever joins the line before it, and among the others whoever waits longer goes first. One that goes
    /// into the request of another in line takes none, and one that is ready already counts as that alone: it stays in line
    /// until an event tells of it.
    fn taken(
        &self,
        line: &[Finished],
        own: Option<&PullRequestRef>,
        branch: Option<&str>,
    ) -> Taken {
        let is_own = |one: &Finished| Some(one.tip.branch.as_str()) == branch;
        let line = line.iter().filter(|one| {
            one.repo == *self.repo
                && (one.wants_place() || is_own(one))
                && !one.missed(self.now)
        });
        let line: Vec<&Finished> = line.collect();
        let at = line
            .iter()
            .position(|one| is_own(one))
            .unwrap_or(line.len());
        let called = line.get(at).is_some_and(|one| one.told.is_some());
        let is_done = |one: &Finished| {
            self.done
                .iter()
                .any(|done| Some(&done.pr) == one.own.as_ref())
        };
        let first = |(place, one): &(usize, &&Finished)| {
            !is_own(one)
                && !is_done(one)
                && (one.told.is_some() || !called && *place < at)
        };
        Taken {
            done: self.done.iter().filter(|one| Some(&one.pr) != own).count(),
            ahead: line.iter().enumerate().filter(first).count(),
        }
    }
}

/// The line of each repository, kept in one file, and how long the last ones waited.
pub struct PlaceLine {
    line: Mutex<StateFile<Vec<Finished>>>,
    /// The waits that ended lately, in a file beside the line's.
    waits: Mutex<StateFile<Vec<Waited>>>,
    /// The branches outside the line that go in by themselves, in another file beside it.
    alones: Alones,
    room: Arc<Room>,
    clock: Arc<dyn Clock + Send + Sync>,
    bell: Bell,
    rung: BellNews,
}

impl PlaceLine {
    /// The file's name in the daemon's state.
    pub const FILE: &'static str = "place-line.json";

    /// The line kept at `path`, which tells `room` when somebody else waits; an empty one where that holds no line.
    pub fn open(
        path: PathBuf,
        room: Arc<Room>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> Result<PlaceLine, StateError> {
        let beside = path.with_file_name(Waited::FILE);
        let alones = Alones::open(path.with_file_name(Alones::FILE))?;
        let line = match StateFile::open(path.clone()) {
            Err(error @ StateError::Shape { .. }) => {
                tracing::warn!(%error, "placeline: whoever waited for a place has to ask again");
                StateFile::fresh(path)
            }
            line => line?,
        };
        let waits = StateFile::open_or_set_aside(beside, |error| {
            tracing::warn!(%error, "placeline: the waits are counted anew");
        })?;
        let (bell, rung) = Bell::hung();
        Ok(PlaceLine {
            line: Mutex::new(line),
            waits: Mutex::new(waits),
            alones,
            room,
            clock,
            bell,
            rung,
        })
    }

    /// Has the line looked at.
    pub fn bell(&self) -> Bell {
        self.bell.clone()
    }

    /// Changes the line; one that did not save stands until the daemon ends.
    fn change<T>(&self, change: impl FnOnce(&mut Vec<Finished>) -> T) -> T {
        let mut line = self.line.lock().whole();
        let mut now = line.state().clone();
        let done = change(&mut now);
        let news = !Finished::waiting(line.state()).eq(Finished::waiting(&now));
        let called = line.state().iter().filter(|one| one.is_called(&now));
        let called: Vec<Finished> = called.cloned().collect();
        if let Err(error) = line.save(&now) {
            tracing::warn!(%error, "placeline: a change of the line is not kept");
        }
        drop(line);
        self.ended(&called);
        if news {
            self.room.moved(Part::Line);
        }
        done
    }

    /// The waits of the last days and those that go on at `now`.
    pub(crate) fn all_waits(&self, now: Timestamp) -> PlaceWaits {
        let mut waits = self.waits.lock().whole().state().clone();
        let going = self.waiting();
        waits.extend(going.iter().map(|one| one.waited(now.into())));
        PlaceWaits(waits)
    }

    /// Writes down that the wait of each of `changes` ended now.
    fn ended(&self, changes: &[Finished]) {
        if changes.is_empty() {
            return;
        }
        let now = self.clock.now();
        let mut waits = self.waits.lock().whole();
        let kept = waits
            .state()
            .iter()
            .filter(|one| now.duration_since(one.until.into()) < Waited::KEPT);
        let ended = changes.iter().map(|one| one.waited(now.into()));
        let all: Vec<Waited> = kept.cloned().chain(ended).collect();
        if let Err(error) = waits.save(&all) {
            tracing::warn!(%error, "placeline: how long a change waited is not kept");
        }
    }

    /// Puts `finished` at the end of its line, or leaves it where it stands already, and says how many stand before it.
    /// What mends the red main branch goes before all that does not, and what a team lead put first before the rest.
    pub fn join(&self, mut finished: Finished) -> usize {
        finished.apart = self.alones.of(&finished.repo, &finished.tip.branch);
        let before = self.change(|line| {
            let mut at = line
                .iter()
                .position(|one| one.is(&finished.repo, &finished.tip.branch));
            if let Some(stands) = at.map(|at| line.remove(at)) {
                finished.since = stands.since;
                let asked = mem::take(&mut finished.rows);
                // A request names its rows itself; a branch keeps the ones that it came for.
                let rows = match finished.own.is_some() && !asked.is_empty()
                    || stands.rows.is_empty()
                {
                    true => asked,
                    false => stands.rows.clone(),
                };
                finished.rows = Counted::kept(&stands.rows, rows);
                finished.room = stands.room;
                finished.first = stands.first;
                finished.together = stands.together;
                finished.apart = stands.apart.or(finished.apart);
                finished.ran_out = stands.ran_out;
                finished.asked |= stands.asked && stands.tip == finished.tip;
            }
            at = finished.before(line).into_iter().chain(at).min();
            let at = at.unwrap_or(line.len());
            let before = line.iter().enumerate().filter(|(place, one)| {
                one.repo == finished.repo
                    && one.wants_place()
                    && (*place < at || one.told.is_some())
            });
            let before = before.count();
            line.insert(at, finished);
            before
        });
        let waiting = self.waiting();
        let mends = |one: &Finished| one.mends.is_some() && !one.room;
        let unbuilt = |one: &Finished| one.unbuilt;
        if waiting.len() > 1 || waiting.iter().any(|one| mends(one) || unbuilt(one)) {
            self.bell.ring();
        }
        before
    }

    /// `finished`, whose author made its request a draft again, stands last in line, and waits for no place until its author
    /// asks for one.
    pub(crate) fn gives_back(&self, finished: Finished) {
        self.change(|line| {
            line.retain(|one| !one.is(&finished.repo, &finished.tip.branch));
            line.push(Finished {
                works: Some(finished.since),
                ran_out: true,
                ..finished
            });
        });
    }

    /// Whose places of `repo` are kept at `now`, and until when, but for that of `branch`: a sentence for each.
    pub(crate) fn held(&self, repo: &Repo, branch: &str, now: Timestamp) -> String {
        let line = self.line.lock().whole();
        let held = line.state().iter().filter(|one| {
            one.repo == *repo && one.tip.branch != branch && !one.missed(now)
        });
        let held = held.filter_map(|one| {
            let ends = one.place_ends()?.strftime("%H:%M UTC");
            Some(format!(
                "`{}`, {}'s, has a place until {ends}. ",
                one.tip.branch, one.name
            ))
        });
        held.collect()
    }

    /// Whether one in the line of `repo` mends its red main branch.
    pub(crate) fn mends(&self, repo: &Repo) -> bool {
        let line = self.line.lock().whole();
        line.state()
            .iter()
            .any(|one| one.repo == *repo && one.mends.is_some())
    }

    /// Whoever mends another run in `repo` than `red`, the one that is red now, goes back to the place that its time gives.
    pub(crate) fn still_mends(&self, repo: &Repo, red: Option<&str>) {
        let over = |one: &Finished| {
            one.repo == *repo && one.mends.is_some() && one.mends.as_deref() != red
        };
        if !self.line.lock().whole().state().iter().any(over) {
            return;
        }
        self.change(|line| {
            let ended: Vec<Finished> = line.extract_if(.., |one| over(one)).collect();
            for one in ended {
                let one = Finished { mends: None, ..one };
                let place = |one: &Finished| (one.rank(), one.since);
                let later =
                    |other: &Finished| other.repo == *repo && place(other) > place(&one);
                let at = line.iter().position(later).unwrap_or(line.len());
                line.insert(at, one);
            }
        });
    }

    /// The change on `branch` of `repo` gets a draft at `now`. The place it goes in by stays its own for as long as one
    /// that its author hears of: a draft has none until it is ready.
    pub(crate) fn drafts_by(&self, repo: &Repo, branch: &str, now: Timestamp) {
        self.change(|line| {
            if let Some(one) = line.iter_mut().find(|one| one.is(repo, branch)) {
                one.gets_place(now.into());
            }
        });
    }

    /// The draft of `change` may be made ready at `now`. GitHub shows it as a draft for a moment still, so its place stays
    /// its own until an event tells that it is ready.
    pub(crate) fn goes_in(&self, change: Finished, now: Timestamp) {
        self.change(|line| {
            let told = Some(now.into());
            match line
                .iter_mut()
                .find(|one| one.is(&change.repo, &change.tip.branch))
            {
                Some(one) => {
                    // One that waited before it had a request knows none yet, and the event names that alone.
                    one.own = change.own;
                    one.told = told;
                    one.works = None;
                    one.before = None;
                    one.unbuilt = false;
                }
                None => line.push(Finished { told, ..change }),
            }
        });
    }

    /// Takes out what needs no place any more: what another of the `open` requests of `repo` brings, and what was for rows
    /// each of which `is_cancelled`. The word that a branch goes in by itself ends with its request.
    pub(crate) fn let_go(
        &self,
        repo: &Repo,
        open: &[OpenPull],
        is_cancelled: impl Fn(&Subtask) -> bool,
    ) {
        self.alones.look(repo, open);
        let for_none = |one: &Finished| {
            !one.rows.is_empty() && one.rows.iter().all(|one| is_cancelled(&one.row))
        };
        let over =
            |one: &Finished| one.repo == *repo && (one.is_brought(open) || for_none(one));
        let line = self.line.lock().whole().state().clone();
        if !line.iter().any(over) {
            return;
        }
        let joined = |one: &&Finished| {
            one.repo == *repo && one.told.is_none() && one.is_brought(open)
        };
        let joined: Vec<Finished> = line.iter().filter(joined).cloned().collect();
        self.change(|line| line.retain(|one| !over(one)));
        self.ended(&joined);
    }

    /// Puts the change on `branch`, of `repo` where that is named, before all of its repository that wait their turn, by
    /// the word `first`, and says how many stand before it still.
    pub(crate) fn put_first(
        &self,
        branch: &str,
        repo: Option<&Repo>,
        first: First,
    ) -> Result<usize, NotFirst> {
        let before = self.change(|line| {
            let named = Finished::the_one(line, branch, repo)?;
            // The place goes to the request that takes it in.
            let at = Finished::opener(line, named).unwrap_or(named);
            let mut one = line.remove(at);
            one.first = Some(first);
            let at = one.before(line).unwrap_or(at);
            let ahead = line.iter().take(at);
            let before = ahead
                .filter(|other| other.repo == one.repo && other.wants_place())
                .count();
            line.insert(at, one);
            Ok(before)
        })?;
        self.bell.ring();
        Ok(before)
    }

    /// The change on `branch`, of `repo` where that is named, goes in by itself, by the word `apart`. One that waits in no
    /// line has to have its `repo` named.
    pub(crate) fn set_apart(
        &self,
        branch: &str,
        repo: Option<&Repo>,
        apart: Apart,
    ) -> Result<(), NotFirst> {
        self.change(|line| {
            let at = Finished::the_one(line, branch, repo);
            if let Ok(at) = at {
                line[at].apart = Some(apart.clone());
            }
            at.map(drop)
        })
        .or_else(|why| match (why, repo) {
            (NotFirst::Unknown(_), Some(repo)) => {
                let kept = self.alones.says(repo, branch, apart);
                kept.map_err(NotFirst::Unkept)
            }
            (NotFirst::Unknown(waiting), None) => Err(NotFirst::Unplaced(waiting)),
            (why, _) => Err(why),
        })?;
        self.bell.ring();
        Ok(())
    }

    /// The one in line whose request takes in the change on `branch` of `repo`; none where that goes in by itself or takes
    /// others in.
    pub(crate) fn taken_in_by(&self, repo: &Repo, branch: &str) -> Option<Finished> {
        let line = self.line.lock().whole();
        let line = line.state();
        let one = line.iter().find(|one| one.is(repo, branch))?;
        let together = one.together.as_ref().filter(|_| one.follows())?;
        line.iter()
            .find(|other| other.is(repo, &together.into))
            .cloned()
    }

    /// `piece`, the change on `branch` of `repo`, with the points that its rows have in line. It goes in by itself where it
    /// does there, or by a word that was said outside the line.
    pub(crate) fn keeps(&self, repo: &Repo, branch: &str, piece: Piece) -> Piece {
        let line = self.line.lock().whole();
        let one = line.state().iter().find(|one| one.is(repo, branch));
        let kept = piece.keeping(one.map(Finished::piece).as_ref());
        drop(line);
        Piece {
            alone: kept.alone || self.stands_alone(repo, branch),
            ..kept
        }
    }

    /// Whether the change on `branch` of `repo` goes in by itself by a word that was said outside the line.
    pub(crate) fn stands_alone(&self, repo: &Repo, branch: &str) -> bool {
        self.alones.of(repo, branch).is_some()
    }

    /// Those in the line of `repo` that go into the request of another, by the branch of that, but for the one on `branch`.
    pub(crate) fn followers(
        &self,
        repo: &Repo,
        branch: Option<&str>,
    ) -> Vec<(String, Piece)> {
        let line = self.line.lock().whole();
        let followers = line.state().iter().filter(|one| {
            one.repo == *repo && one.follows() && Some(one.tip.branch.as_str()) != branch
        });
        let into =
            |one: &Finished| Some((one.together.as_ref()?.into.clone(), one.piece()));
        followers.filter_map(into).collect()
    }

    /// Whether the change on `branch` of `repo` takes others of the line into its request.
    pub(crate) fn takes_others_in(&self, repo: &Repo, branch: &str) -> bool {
        let line = self.line.lock().whole();
        line.state()
            .iter()
            .any(|one| one.is(repo, branch) && one.leads())
    }

    /// The change that a team lead put first in the line of `repo` and that waits still, but for the one on `branch`.
    pub(crate) fn first(&self, repo: &Repo, branch: &str) -> Option<Finished> {
        let line = self.line.lock().whole();
        let mut waiting = Finished::waiting(line.state())
            .filter(|one| one.repo == *repo && one.tip.branch != branch);
        waiting.find(|one| one.first.is_some()).cloned()
    }

    /// Where `pr` waits: how many are before it, and whose word put one of them there. None where it waits in no line.
    pub(crate) fn place_of(&self, pr: &PullRequestRef) -> Option<String> {
        let line = self.line.lock().whole();
        let mut before = Vec::new();
        for one in Finished::waiting(line.state()).filter(|one| one.repo == pr.repo) {
            if one.own.as_ref() == Some(pr) {
                let first = before.iter().find_map(|one: &&Finished| one.goes_first());
                return Some(format!(
                    "it waits in line for a place, {} before it{}",
                    before.len(),
                    first.unwrap_or_default()
                ));
            }
            if one.wants_place() {
                before.push(one);
            }
        }
        None
    }

    /// Whether the change on `branch` of `repo` is in it.
    pub(crate) fn holds(&self, repo: &Repo, branch: &str) -> bool {
        let line = self.line.lock().whole();
        line.state().iter().any(|one| one.is(repo, branch))
    }

    /// Those that wait and whose author has not heard of a place.
    pub fn waiting(&self) -> Vec<Finished> {
        let line = self.line.lock().whole();
        Finished::waiting(line.state()).cloned().collect()
    }

    /// Those of `repo` that wait for their build.
    pub(crate) fn unbuilt(&self, repo: &Repo) -> Vec<Finished> {
        let line = self.line.lock().whole();
        let unbuilt = line
            .state()
            .iter()
            .filter(|one| one.repo == *repo && one.unbuilt);
        unbuilt.cloned().collect()
    }

    /// Those of `repo` that were pushed to, each with the commit that it waited with before.
    pub(crate) fn pushed(&self, repo: &Repo) -> Vec<(Finished, Sha)> {
        let line = self.line.lock().whole();
        let own = line.state().iter().filter(|one| one.repo == *repo);
        own.filter_map(|one| Some((one.clone(), one.before.clone()?)))
            .collect()
    }

    /// The push to `change` `only_took` the base in, and it waits on where it stands; or it brought more.
    pub(crate) fn settle(&self, change: &Finished, only_took: bool) {
        self.change(|line| {
            line.retain_mut(|one| {
                if one.repo != change.repo || one.tip != change.tip {
                    return true;
                }
                if only_took {
                    one.waits_on();
                    return true;
                }
                one.before = None;
                one.stays()
            });
        });
    }

    /// The last commit of `change` is built, so it waits for a place alone.
    pub(crate) fn built(&self, change: &Finished) {
        self.of_same_head(change, |one| one.unbuilt = false);
    }

    /// The last commit of `change` is not built, or a push to its branch is still checked: it waits for that in line, and
    /// whoever is next gets its place. Where that push brings more than the base, it stands first once its author asks again.
    /// Answers whether its author is to hear of the place instead: one whose branch moved on meanwhile keeps it. One that left
    /// the line has none.
    pub(crate) fn waits_for_build(&self, change: &Finished) -> bool {
        let keeps_place = self.change(|line| {
            let mut line = line.iter_mut();
            let Some(one) = line.find(|one| one.is(&change.repo, &change.tip.branch))
            else {
                return false;
            };
            if one.tip != change.tip {
                return true;
            }
            one.told = None;
            one.ran_out = true;
            one.unbuilt = true;
            false
        });
        self.bell.ring();
        keeps_place
    }

    /// How `change` stands could not be read. Answers whether its author is to hear of it: once for each time that they ask.
    pub(crate) fn unread(&self, change: &Finished) -> bool {
        let mut is_first = false;
        self.of_same_head(change, |one| {
            is_first = !mem::replace(&mut one.unread, true);
        });
        is_first
    }

    /// Something besides a place keeps `change` a draft from `now` on: whoever is next in line gets its place.
    pub(crate) fn holds_back(&self, change: &Finished, now: Timestamp) {
        self.of_same_head(change, |one| one.asks_again(now.into()));
        self.bell.ring();
    }

    /// Does `what` to the one in line that is `change`; nothing where a push came meanwhile.
    fn of_same_head(&self, change: &Finished, what: impl FnOnce(&mut Finished)) {
        self.change(|line| {
            let same =
                |one: &&mut Finished| one.repo == change.repo && one.tip == change.tip;
            if let Some(one) = line.iter_mut().find(same) {
                what(one);
            }
        });
    }

    /// The repositories that somebody waits in.
    pub(crate) fn repositories(&self) -> BTreeSet<Repo> {
        let line = self.line.lock().whole();
        line.state().iter().map(|one| one.repo.clone()).collect()
    }

    /// The drafts in line, those too whose author heard of a place.
    pub(crate) fn drafts(&self) -> BTreeSet<PullRequestRef> {
        let line = self.line.lock().whole();
        line.state()
            .iter()
            .filter_map(|one| one.own.clone())
            .collect()
    }

    /// Which of the `places` stand in the way of the change `own` on `branch`, at `now`.
    pub(crate) fn taken(
        &self,
        places: &Places<'_>,
        own: Option<&PullRequestRef>,
        branch: Option<&str>,
    ) -> Taken {
        places.taken(self.line.lock().whole().state(), own, branch)
    }

    /// Whoever has a place of `repo` keeps it from the last run on, which `last_run` gives for the branch's last commit and
    /// those added since a moment.
    pub(crate) fn runs_move(
        &self,
        repo: &Repo,
        last_run: impl Fn(&Sha, At) -> Option<At>,
    ) {
        let has = |one: &Finished| one.repo == *repo && one.told.is_some();
        let line = self.line.lock().whole().state().clone();
        let ran = line.iter().filter(|one| has(one)).filter_map(|one| {
            Some((one.tip.clone(), last_run(&one.tip.head, one.told?)?))
        });
        let ran: Vec<(Tip, At)> = ran.collect();
        if ran.is_empty() {
            return;
        }
        self.change(|line| {
            for one in line.iter_mut().filter(|one| has(one)) {
                if let Some((_, at)) = ran.iter().find(|(tip, _)| *tip == one.tip) {
                    one.moves(*at);
                }
            }
        });
    }

    /// The next moment after `now` when a place runs out, its author hears that it does, or one that did not read is read again.
    pub(crate) fn next(&self, now: Timestamp) -> Option<Timestamp> {
        let line = self.line.lock().whole();
        let ends = line.state().iter().filter_map(Finished::place_ends);
        let unread = line.state().iter().any(|one| one.unbuilt && one.unread);
        ends.flat_map(|ends| [ends - WARNED, ends])
            .filter(|at| *at > now)
            .chain(unread.then(|| now + UNREAD))
            .min()
    }

    /// Who hears that one of the `places` is free, or with whom theirs goes into one request, and which drafts are to be
    /// marked ready, where `open` are all the requests of the repository and `plans` tells of the rows of the changes.
    pub(crate) fn call(
        &self,
        places: &Places<'_>,
        open: &[OpenPull],
        plans: &impl Plans,
    ) -> Called {
        self.change(|line| {
            for one in line.iter_mut().filter(|one| one.repo == *places.repo) {
                let draft = open.iter().find(|pull| {
                    pull.draft && !pull.fork && pull.branch == one.tip.branch
                });
                if let Some(draft) = draft {
                    one.learn_from(draft);
                }
                one.rows = Counted::kept(&one.rows, plans.rows(one));
            }
            Finished::run_out(line, places.repo, places.now);
            line.retain(|one| {
                one.repo != *places.repo
                    || one.is_left_out(open) && !one.is_over(places.now)
            });
            let mut ready = Vec::new();
            let mut tells = Finished::warn(line, places.repo, places.now);
            let parted = Finished::part(line, places.repo);
            for at in 0..line.len() {
                let Some(one) = line.get(at).filter(|one| {
                    one.repo == *places.repo && one.waits() && one.wants_place()
                }) else {
                    continue;
                };
                let taken = places.taken(line, one.own.as_ref(), Some(&one.tip.branch));
                let Some(one) = line.get_mut(at) else {
                    continue
                };
                if taken.leave_one(places.most) {
                    one.gets_place(places.now.into());
                    match one.asked && one.own.is_some() {
                        true => ready.push(one.clone()),
                        false => tells.push(one.call(places.most)),
                    }
                } else if !one.room
                    && let Some(asks) = one.asks_room(places.most)
                {
                    one.room = true;
                    tells.push(asks);
                }
            }
            // Whoever has a place needs no other to go with.
            let into = (places.repo, places.limits);
            tells.extend(Finished::group(line, into, parted, plans));
            Called { tells, ready }
        })
    }

    /// What tells of a change that may free a place; none once it was taken.
    pub(crate) fn news(&self) -> Option<Box<dyn News>> {
        self.rung.taken()
    }
}

impl Hears for PlaceLine {
    /// A push to a branch makes it work again, but for a draft whose push only took the base in, as the next look finds. One
    /// whose author heard of a place keeps that, one that a team lead put first or says goes in by itself, whose place ran
    /// out, or whose request others go into, keeps its place in line for when its author asks again, and one that is deleted
    /// leaves the line. A request that is ready or closed has left the line, and one that merged, closed or went back to a
    /// draft frees a place. The end of a run on a branch may be that of the red main one. The word that keeps a branch apart ends
    /// with the branch, and once its request merged or closed.
    fn hear(&self, event: &GitHubEvent) {
        if let Some(branch) = event.branch.as_ref().filter(|_| event.deletes_branch()) {
            self.alones.end(|one| one.is(&event.repo, branch));
        }
        if let (Some(PrChange::State), Some(number)) = (event.change, event.number) {
            self.alones.end(|one| one.opened(&event.repo, number));
        }
        let mut gone = false;
        let mut asks = false;
        if let (Kind::Push, Some(branch), Some(head)) =
            (event.kind, &event.branch, &event.head)
        {
            let moved =
                |one: &Finished| one.is(&event.repo, branch) && one.tip.head != *head;
            if self.line.lock().whole().state().iter().any(moved) {
                let now = self.clock.now().into();
                let deleted = event.deletes_branch();
                gone = deleted;
                self.change(|line| {
                    line.retain_mut(|one| {
                        if !moved(one) {
                            return true;
                        }
                        if deleted {
                            return false;
                        }
                        one.pushed(head, now);
                        asks |= one.before.is_some();
                        // Those that were to go into it wait for places of their own again.
                        gone |= one.leads() && one.own.is_none();
                        one.before.is_some() || one.stays()
                    });
                });
            }
        }
        if let (Some(PrChange::Ready | PrChange::State), Some(number)) =
            (event.change, event.number)
        {
            let left = |one: &Finished| {
                one.repo == event.repo
                    && one.own.as_ref().is_some_and(|own| own.number == number)
            };
            if self.line.lock().whole().state().iter().any(left) {
                self.change(|line| line.retain(|one| !left(one)));
            }
        }
        let frees = matches!(
            event.change,
            Some(PrChange::State | PrChange::Edited | PrChange::Aside)
        );
        let ends =
            event.kind == Kind::WorkflowRun && !event.going && event.number.is_none();
        if asks
            || (frees || gone || ends && self.mends(&event.repo))
                && self.waiting().iter().any(|one| one.repo == event.repo)
        {
            self.bell.ring();
        }
    }
}
