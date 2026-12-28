//! What the lints said of the last commit of each open request, which a merge asks for.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    path::Path,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
    },
};

use co_callers::{
    Note,
    Shelf,
    ShelfError,
};
use co_core::{
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    UnreadFiles,
    Whole as _,
    daemon::{
        Route,
        Serves,
    },
};
use co_lints::{
    Gap,
    LintRules,
    Linted,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::callersindex::UnderReview;

/// What is said before they have looked at a request.
const NO_LOOK: &str = "the lints have not looked at its last commit yet";
/// How long after the first look that did not read all the second one is where nothing came: a machine under load ends
/// some of them.
const SOON: SignedDuration = SignedDuration::from_mins(5);
/// How long after each later one the next is: what the tool lacked then may be there.
const AGAIN: SignedDuration = SignedDuration::from_hours(1);

/// What the compiler's builds gave of a head and of the commit where its branch began: from it comes what a second look at
/// the same head finds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Builds {
    head: Option<Note>,
    base: Option<Note>,
}

impl Builds {
    /// Those of the head of `request`, below `state`.
    pub(crate) fn of(state: &Path, request: &UnderReview) -> Result<Builds, ShelfError> {
        let shelf = Shelf::of(state, &request.pr.repo);
        let told = shelf.clone().telling(request.pr.number, &request.head)?;
        let head = told.note(&request.head)?;
        let base = head.as_ref().and_then(|note| note.base.as_ref());
        let base = base.map(|base| shelf.note(base)).transpose()?;
        Ok(Builds {
            head,
            base: base.flatten(),
        })
    }
}

/// What the lints said, and what they had for it.
#[derive(Clone, Debug)]
pub(crate) struct Said {
    /// The settings.
    pub(crate) rules: LintRules,
    /// The builds.
    pub(crate) builds: Builds,
    /// When they looked.
    pub(crate) at: Timestamp,
    /// Whether they had looked with the same builds before.
    pub(crate) again: bool,
    /// Whether the request was a draft then or since.
    pub(crate) draft: bool,
    /// What they said.
    pub(crate) linted: Linted,
}

impl Said {
    /// Whether another look at `now` may say more, with the `builds` there are by then.
    fn is_open(&self, builds: &Builds, now: Timestamp) -> bool {
        let wait = match self.again {
            true => AGAIN,
            false => SOON,
        };
        self.linted.has_gaps() && (self.builds != *builds || self.at + wait <= now)
    }
}

/// What they said at the last commit of an open request.
#[derive(Clone, Debug)]
struct Look {
    request: UnderReview,
    /// What they said; none before their first look.
    said: Option<Said>,
    /// Why the last try to look failed; none once one did not.
    fault: Option<String>,
    /// When the last try to look at any of its commits was; none before the first.
    tried: Option<Timestamp>,
}

impl Look {
    /// What they said of `head`, with the settings they went by; else why they have not looked at it.
    fn at(&self, head: &Sha) -> Result<&Said, String> {
        let not_yet = || NO_LOOK.to_owned();
        if self.request.head != *head {
            return Err(not_yet());
        }
        self.said.as_ref().ok_or_else(|| {
            self.fault.as_ref().map_or_else(not_yet, |fault| {
                format!(
                    "the lints could not look at its last commit, and try again: {fault}"
                )
            })
        })
    }
}

/// The looks at the open requests of the repositories that are watched.
#[derive(Clone, Debug, Default)]
struct Looks {
    repos: BTreeSet<Repo>,
    /// Those of them of which nobody read yet which requests are open.
    unknown: BTreeSet<Repo>,
    of: BTreeMap<PullRequestRef, Look>,
}

/// What the lints said of each open request. Its duty alone writes it, and every daemon begins with none: what a later
/// version finds is another answer.
#[derive(Clone, Debug, Default)]
pub struct HeadLooks(Arc<Mutex<Option<Looks>>>);

impl HeadLooks {
    fn looks(&self) -> MutexGuard<'_, Option<Looks>> {
        self.0.lock().whole()
    }

    /// Keeps the looks at the requests that are `open` in `repos` alone, but for one at another commit, into another
    /// branch or by other settings than `rules`. Which are open in the `unknown` of them nobody read yet.
    pub(crate) fn keep_only(
        &self,
        (repos, unknown): (BTreeSet<Repo>, BTreeSet<Repo>),
        open: &[UnderReview],
        rules: &LintRules,
    ) {
        let mut looks = self.looks();
        let mut before = looks.take().unwrap_or_default().of;
        let kept = open.iter().map(|request| {
            let stood = before.remove(&request.pr);
            let same = |look: &Look| {
                look.request.head == request.head && look.request.base == request.base
            };
            let tried = stood.as_ref().and_then(|look| look.tried);
            let (said, fault) = stood
                .filter(same)
                .map_or((None, None), |look| (look.said, look.fault));
            let look = Look {
                request: request.clone(),
                said: said.filter(|said| said.rules == *rules).map(|said| Said {
                    draft: said.draft || request.draft,
                    ..said
                }),
                fault,
                tried,
            };
            (request.pr.clone(), look)
        });
        *looks = Some(Looks {
            repos,
            unknown,
            of: kept.collect(),
        });
    }

    /// Whether they are to look at `request` at `now`, with the `builds` there are of it: they did not yet, or did while it was a
    /// draft, of which its author hears nothing, or a second look may say more.
    pub(crate) fn is_due(
        &self,
        request: &UnderReview,
        builds: &Builds,
        now: Timestamp,
    ) -> bool {
        let looks = self.looks();
        let look = looks.as_ref().and_then(|looks| looks.of.get(&request.pr));
        let said = look.and_then(|look| look.said.as_ref());
        said.is_none_or(|said| {
            let is_ready_now = said.draft && !request.draft;
            is_ready_now || said.is_open(builds, now)
        })
    }

    /// Keeps what they `said` of `request`; gives whether that lets it merge or keeps it, other than before.
    pub(crate) fn look(&self, request: &UnderReview, said: Said) -> bool {
        let none = UnreadFiles::default();
        let before = self.stops(&request.pr, &request.head, &none);
        if let Some(looks) = self.looks().as_mut() {
            let last = looks.of.get(&request.pr);
            let last = last.and_then(|look| look.said.as_ref());
            let said = Said {
                again: last.is_some_and(|last| last.builds == said.builds),
                ..said
            };
            let look = Look {
                request: request.clone(),
                tried: Some(said.at),
                said: Some(said),
                fault: None,
            };
            looks.of.insert(request.pr.clone(), look);
        }
        before != self.stops(&request.pr, &request.head, &none)
    }

    /// Keeps why the lints could not look at `pr` at `now`, which waits for the next try.
    pub(crate) fn failed(
        &self,
        pr: &PullRequestRef,
        why: &impl fmt::Display,
        now: Timestamp,
    ) {
        if let Some(look) = self.looks().as_mut().and_then(|looks| looks.of.get_mut(pr)) {
            look.fault = Some(why.to_string());
            look.tried = Some(now);
        }
    }

    /// When they last tried to look at `pr`, at any of its commits.
    pub(crate) fn tried(&self, pr: &PullRequestRef) -> Option<Timestamp> {
        self.looks().as_ref()?.of.get(pr)?.tried
    }

    /// What they said of `head`, the last commit of `pr`; else why they have not looked at it.
    pub(crate) fn told(&self, pr: &PullRequestRef, head: &Sha) -> Result<Linted, String> {
        let looks = self.looks();
        let look = looks.as_ref().and_then(|looks| looks.of.get(pr));
        let look = look.ok_or_else(|| NO_LOOK.to_owned())?;
        Ok(look.at(head)?.linted.clone())
    }

    /// Why `pr` does not merge at `head` by what they said, where `passed` are the files let pass; none where they keep
    /// nothing, which is all that is said of a repository that nobody watches. One that opened since their last pass waits.
    pub fn stops(
        &self,
        pr: &PullRequestRef,
        head: &Sha,
        passed: &UnreadFiles,
    ) -> Option<Gap> {
        let not_yet = || Some(Gap::NotYet(NO_LOOK.to_owned()));
        let looks = self.looks();
        let Some(looks) = looks.as_ref() else {
            return not_yet();
        };
        let Some(look) = looks.of.get(pr) else {
            return not_yet().filter(|_| looks.repos.contains(&pr.repo));
        };
        match look.at(head) {
            Ok(said) => said.linted.stops(&said.rules, passed),
            Err(why) => Some(Gap::NotYet(why)),
        }
    }
}

impl HeadLooks {
    /// The files of each open request that a lint which refuses by `rules` can't read for a fault of the tool, with its last
    /// commit; none before the first look at the open requests.
    pub fn unread_by_tool(
        &self,
        rules: &LintRules,
    ) -> Option<Vec<(PullRequestRef, Sha, UnreadFiles)>> {
        let looks = self.looks();
        let unread = looks.as_ref()?.of.values().filter_map(|look| {
            let files = look.said.as_ref()?.linted.unread_by_tool(rules);
            let UnderReview { pr, head, .. } = &look.request;
            (!files.0.is_empty()).then(|| (pr.clone(), head.clone(), files))
        });
        Some(unread.collect())
    }

    /// Whether nothing is left to tell of `pr` by `rules`: it is not open, or the lints looked and the tool keeps no file from
    /// them. Not so while it waits for its look, or while nobody read which requests are open in its repository.
    pub(crate) fn is_settled(&self, pr: &PullRequestRef, rules: &LintRules) -> bool {
        let looks = self.looks();
        let Some(looks) = looks.as_ref() else {
            return false;
        };
        let Some(look) = looks.of.get(pr) else {
            return !looks.unknown.contains(&pr.repo);
        };
        let said = look.said.as_ref();
        said.is_some_and(|said| said.linted.unread_by_tool(rules).0.is_empty())
    }
}

/// The commit of a request that [`LintStopsRoute`] is asked about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StopsAsk {
    /// The request.
    pub pr: PullRequestRef,
    /// Its commit.
    pub sha: Sha,
    /// The files that a team lead let pass there.
    #[serde(default)]
    pub passed: UnreadFiles,
}

/// `pr.lint-stops`: why a request does not merge at a commit by what the lints say of it.
pub struct LintStopsRoute;

impl Route for LintStopsRoute {
    const NAME: &'static str = "pr.lint-stops";
    type Ask = StopsAsk;
    type Answer = Option<Gap>;
    const WRITES: bool = false;
}

impl Serves for HeadLooks {
    type Route = LintStopsRoute;
    type Error = Refusal;

    fn serve(&self, ask: StopsAsk) -> Result<Option<Gap>, Refusal> {
        Ok(self.stops(&ask.pr, &ask.sha, &ask.passed))
    }
}
