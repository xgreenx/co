//! What is open for review: the requests at GitHub, and the changes of the repositories that stand on this computer.

use std::{
    collections::BTreeSet,
    fmt,
    io,
    mem,
    str::FromStr,
    sync::{
        Arc,
        atomic::{
            AtomicU64,
            Ordering,
        },
    },
};

use co_core::{
    ChangeId,
    ChangeName,
    PullRequestRef,
    Repo,
    Sha,
    SubjectError,
    company::Place,
};
use co_ledger::Projects;
use co_messages::{
    members::KeptStaff,
    messages::room::{
        Part,
        Room,
    },
};
use co_store::task::Task;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    callersindex::{
        ReviewBase,
        Reviewed,
        UnderReview,
    },
    duty::{
        News,
        news::CountNews,
    },
    standings::OpenRequests,
};

/// What is under review, with the repository that it is of. As text a request is its link, and a change
/// `C-0001 of this.computer/shop`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum ReviewName {
    /// A pull request at GitHub.
    Request(PullRequestRef),
    /// A change of a repository that stands on this computer, where no request ever is.
    Change(Repo, ChangeId),
}

impl ReviewName {
    /// Its repository.
    pub fn repo(&self) -> &Repo {
        match self {
            ReviewName::Request(pr) => &pr.repo,
            ReviewName::Change(repo, _) => repo,
        }
    }

    /// Its number, which no other one of its repository has.
    pub fn number(&self) -> u64 {
        match self {
            ReviewName::Request(pr) => pr.number,
            ReviewName::Change(_, change) => change.number().into(),
        }
    }

    /// What the tasks call it.
    pub fn change(&self) -> ChangeName {
        match self {
            ReviewName::Request(pr) => pr.clone().into(),
            ReviewName::Change(_, change) => (*change).into(),
        }
    }

    /// The pull request; none for a change.
    pub fn pull_request(&self) -> Option<&PullRequestRef> {
        match self {
            ReviewName::Request(pr) => Some(pr),
            ReviewName::Change(..) => None,
        }
    }
}

impl From<PullRequestRef> for ReviewName {
    fn from(pr: PullRequestRef) -> ReviewName {
        ReviewName::Request(pr)
    }
}

impl fmt::Display for ReviewName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReviewName::Request(pr) => pr.fmt(f),
            ReviewName::Change(repo, change) => write!(f, "{change} of {repo}"),
        }
    }
}

impl FromStr for ReviewName {
    type Err = SubjectError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let Some((change, repo)) = text.split_once(" of ") else {
            return text.parse().map(ReviewName::Request);
        };
        let error = |_| SubjectError::Change(text.to_owned());
        let change = change
            .parse()
            .map_err(|_| SubjectError::Change(text.to_owned()))?;
        Ok(ReviewName::Change(repo.parse().map_err(error)?, change))
    }
}

co_core::as_text!(ReviewName);

/// The repositories that stand on this computer, for whoever reads their commits.
#[derive(Clone, Debug)]
pub struct Here {
    /// Which.
    pub places: Vec<Place>,
}

impl Here {
    /// The one called `repo`; none for a repository at GitHub.
    pub fn place(&self, repo: &Repo) -> Option<&Place> {
        self.places.iter().find(|place| place.repo == *repo)
    }

    /// Whether the code of `repo` is compiled: it is the company's own, as part of one of `projects` or as one of these.
    pub(crate) fn compiles(&self, projects: &Projects, repo: &Repo) -> bool {
        projects.of_repo(repo).next().is_some() || self.place(repo).is_some()
    }
}

/// Tells both: the open requests, and each change that a member opened in a repository of this computer.
pub struct OpenChanges {
    /// The open requests.
    pub requests: Arc<OpenRequests>,
    /// The tasks, which hold the changes.
    pub staff: Arc<KeptStaff>,
    /// The repositories of this computer.
    pub here: Here,
}

impl OpenChanges {
    /// The changes of `task` that are open in the repository `place`, each at the commit that its author opened last.
    fn of_task<'t>(
        task: &'t Task,
        place: &'t Place,
    ) -> impl Iterator<Item = UnderReview> + 't {
        let of_place = task.changes.values().filter(|one| one.repo == place.repo);
        let open = of_place
            .filter(|one| !task.settled.contains_key(&ChangeName::from(one.change)));
        open.map(|one| UnderReview {
            name: ReviewName::Change(place.repo.clone(), one.change),
            head: one.head.clone(),
            base: ReviewBase::Commit(one.base.clone()),
            below: None,
            ours: true,
            draft: false,
            pushed: None,
        })
    }
}

impl Reviewed for OpenChanges {
    /// None before the first look at GitHub: whoever lets go what no open change needs would take its requests for closed.
    fn repositories(&self) -> BTreeSet<Repo> {
        let told = self.requests.told();
        if !told.is_read() {
            return BTreeSet::new();
        }
        let mut repos = told.repositories();
        repos.extend(self.here.places.iter().map(|place| place.repo.clone()));
        repos
    }

    fn under_review(&self, repo: &Repo) -> Option<Vec<UnderReview>> {
        let Some(place) = self.here.place(repo) else {
            return self.requests.under_review(repo);
        };
        let open = self.staff.read(|index, _| {
            let changes = index
                .open()
                .flat_map(|task| OpenChanges::of_task(task, place));
            changes.collect()
        });
        open.inspect_err(
            |error| tracing::warn!(%repo, %error, "the open changes do not read"),
        )
        .ok()
    }
}

/// Tells of each push that was counted, and of each head of a change that a member opened on this computer: no server tells
/// of that one.
pub(crate) struct HeadNews {
    /// A push, anything new in the tasks, or a look at GitHub.
    moved: Box<dyn News>,
    pushes: Arc<AtomicU64>,
    /// How many of them were told.
    told: u64,
    reviewed: Arc<dyn Reviewed>,
    here: Here,
    /// The heads of the open changes at the last look.
    seen: BTreeSet<(ReviewName, Sha)>,
}

impl HeadNews {
    /// Those that come to `room` with `pushes`, or with a change of the tasks of which `reviewed` tells the open changes `here`.
    pub(crate) fn of(
        room: &Arc<Room>,
        pushes: Arc<AtomicU64>,
        (reviewed, here): (Arc<dyn Reviewed>, Here),
    ) -> HeadNews {
        let counted = Arc::clone(&pushes);
        let moved = CountNews::since(None, room, move |room, _| {
            [
                counted.load(Ordering::SeqCst),
                room.moves(Part::Store),
                room.moves(Part::Looks),
            ]
        });
        HeadNews {
            moved: Box::new(moved),
            pushes,
            told: 0,
            reviewed,
            here,
            seen: BTreeSet::new(),
        }
    }

    /// Whether a push was counted since the last one that it told.
    fn is_pushed(&mut self) -> bool {
        let pushes = self.pushes.load(Ordering::SeqCst);
        pushes != mem::replace(&mut self.told, pushes)
    }

    /// Whether a change stands open at a head that it did not have at the last look, once the open requests are known: until
    /// then nothing is built.
    fn is_opened(&mut self) -> bool {
        let known = self.reviewed.repositories();
        let places = self.here.places.iter();
        let places = places.filter(|place| known.contains(&place.repo));
        let open = places.filter_map(|place| self.reviewed.under_review(&place.repo));
        let open = open.flatten().map(|one| (one.name, one.head)).collect();
        let seen = mem::replace(&mut self.seen, open);
        !self.seen.is_subset(&seen)
    }
}

impl News for HeadNews {
    fn wait(&mut self) -> io::Result<()> {
        loop {
            self.moved.wait()?;
            // Both are looked at, so that one ring tells of both.
            let (pushed, opened) = (self.is_pushed(), self.is_opened());
            if pushed || opened {
                return Ok(());
            }
        }
    }
}
