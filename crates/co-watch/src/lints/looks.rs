//! What the lints said of the last commit of each open request, which a merge asks for.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::{
        Arc,
        Mutex,
        MutexGuard,
    },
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

use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    callersindex::UnderReview,
    lints::LintError,
};

/// What is said before they have looked at a request.
const NO_LOOK: &str = "the lints have not looked at its last commit yet";

/// What they said at the last commit of an open request.
#[derive(Clone, Debug)]
struct Look {
    request: UnderReview,
    /// The settings by which they looked, and what they said; none before their first look.
    said: Option<(LintRules, Linted)>,
    /// Why the last try to look failed; none once one did not.
    fault: Option<String>,
}

/// The looks at the open requests of the repositories that are watched.
#[derive(Clone, Debug, Default)]
struct Looks {
    repos: BTreeSet<Repo>,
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
    /// branch or by other settings than `rules`.
    pub(crate) fn keep_only(
        &self,
        repos: BTreeSet<Repo>,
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
            let (said, fault) = stood
                .filter(same)
                .map_or((None, None), |look| (look.said, look.fault));
            let look = Look {
                request: request.clone(),
                said: said.filter(|(by, _)| by == rules),
                fault,
            };
            (request.pr.clone(), look)
        });
        *looks = Some(Looks {
            repos,
            of: kept.collect(),
        });
    }

    /// Whether they read all of `request` that they were due at.
    pub(crate) fn is_whole(&self, request: &UnderReview) -> bool {
        let looks = self.looks();
        let look = looks.as_ref().and_then(|looks| looks.of.get(&request.pr));
        let said = look.and_then(|look| look.said.as_ref());
        said.is_some_and(|(_, linted)| !linted.has_gaps())
    }

    /// Keeps what they `said` of `request` by `rules`; gives whether that lets it merge or keeps it, other than before.
    pub(crate) fn look(
        &self,
        request: &UnderReview,
        rules: &LintRules,
        said: Linted,
    ) -> bool {
        let none = UnreadFiles::default();
        let before = self.stops(&request.pr, &request.head, &none);
        if let Some(looks) = self.looks().as_mut() {
            let look = Look {
                request: request.clone(),
                said: Some((rules.clone(), said)),
                fault: None,
            };
            looks.of.insert(request.pr.clone(), look);
        }
        before != self.stops(&request.pr, &request.head, &none)
    }

    /// Keeps why the lints could not look at `pr`, which waits for the next try.
    pub(crate) fn failed(&self, pr: &PullRequestRef, why: &LintError) {
        if let Some(look) = self.looks().as_mut().and_then(|looks| looks.of.get_mut(pr)) {
            look.fault = Some(why.to_string());
        }
    }

    /// Why `pr` does not merge at `head` by what they said, where `passed` are the files let pass; none where they keep
    /// nothing, which is all that is said of a stranger's request and of a repository that nobody watches. One that opened
    /// since their last pass waits.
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
        let Look {
            request,
            said,
            fault,
        } = look;
        if !request.ours {
            return None;
        }
        match said {
            Some((rules, linted)) if request.head == *head => linted.stops(rules, passed),
            None if request.head == *head => match fault {
                Some(fault) => Some(Gap::NotYet(format!(
                    "the lints could not look at its last commit, and try again: {fault}"
                ))),
                None => not_yet(),
            },
            _ => not_yet(),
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
            let (_, linted) = look.said.as_ref()?;
            let files = linted.unread_by_tool(rules);
            let UnderReview { pr, head, .. } = &look.request;
            (!files.0.is_empty()).then(|| (pr.clone(), head.clone(), files))
        });
        Some(unread.collect())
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
