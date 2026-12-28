//! What the lints said of the last commit of each open request and change, which a merge asks for.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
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
    ChangeName,
    CompanySession,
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

use crate::{
    callersindex::UnderReview,
    openchanges::ReviewName,
    turns::TurnServed,
};

/// What is said before they have looked at a request or a change.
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
    /// Those of `head` on `shelf`.
    pub(crate) fn of(shelf: &Shelf, head: &Sha) -> Result<Builds, ShelfError> {
        let head = shelf.note(head)?;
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
}

/// The looks at the open requests of the repositories that are watched.
#[derive(Clone, Debug, Default)]
struct Looks {
    repos: BTreeSet<Repo>,
    /// Those of them of which nobody read yet which requests are open.
    unknown: BTreeSet<Repo>,
    of: BTreeMap<ChangeName, Look>,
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
            let name = request.name.change();
            let stood = before.remove(&name);
            let same = |look: &Look| {
                look.request.head == request.head && look.request.base == request.base
            };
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
            };
            (name, look)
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
        let look = looks
            .as_ref()
            .and_then(|looks| looks.of.get(&request.name.change()));
        let said = look.and_then(|look| look.said.as_ref());
        said.is_none_or(|said| {
            let is_ready_now = said.draft && !request.draft;
            is_ready_now || said.is_open(builds, now)
        })
    }

    /// Keeps what they `said` of `request`; gives whether that lets it merge or keeps it, other than before.
    pub(crate) fn look(&self, request: &UnderReview, said: Said) -> bool {
        let none = UnreadFiles::default();
        let name = request.name.change();
        let before = self.stops(&name, &request.head, &none);
        if let Some(looks) = self.looks().as_mut() {
            let last = looks.of.get(&name);
            let last = last.and_then(|look| look.said.as_ref());
            let said = Said {
                again: last.is_some_and(|last| last.builds == said.builds),
                ..said
            };
            let look = Look {
                request: request.clone(),
                said: Some(said),
                fault: None,
            };
            looks.of.insert(name.clone(), look);
        }
        before != self.stops(&name, &request.head, &none)
    }

    /// Keeps why the lints could not look at `name`, which waits for the next try.
    pub(crate) fn failed(&self, name: &ReviewName, why: &impl fmt::Display) {
        if let Some(look) = self
            .looks()
            .as_mut()
            .and_then(|looks| looks.of.get_mut(&name.change()))
        {
            look.fault = Some(why.to_string());
        }
    }

    /// Why `name` does not merge at `head` by what they said, where `passed` are the files let pass; none where they keep
    /// nothing, which is all that is said of a stranger's request and of a repository that nobody watches. One that opened
    /// since their last pass waits, and so does each change without a look: whoever merges it asks here alone.
    pub fn stops(
        &self,
        name: &ChangeName,
        head: &Sha,
        passed: &UnreadFiles,
    ) -> Option<Gap> {
        let not_yet = || Some(Gap::NotYet(NO_LOOK.to_owned()));
        let looks = self.looks();
        let Some(looks) = looks.as_ref() else {
            return not_yet();
        };
        let Some(look) = looks.of.get(name) else {
            let watched = name
                .pull_request()
                .is_none_or(|pr| looks.repos.contains(&pr.repo));
            return not_yet().filter(|_| watched);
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
            Some(said) if request.head == *head => said.linted.stops(&said.rules, passed),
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
    /// Why `change`, whose merge `session` asks for at `now`, does not merge at `head` by what they said, as
    /// [`HeadLooks::stops`]. Where they have not read it, `turns` has it built before all others, and `session` hears once it
    /// merges.
    pub fn awaited(
        &self,
        turns: &TurnServed,
        (change, head): (&ChangeName, &Sha),
        passed: &UnreadFiles,
        (session, now): (&CompanySession, Timestamp),
    ) -> Option<Gap> {
        let stops = || self.stops(change, head, passed);
        let stop = stops();
        if !matches!(stop, Some(Gap::NotYet(_))) {
            return stop;
        }
        let wait = turns.change_waits((change, head), session, now);
        // They may have read it before the ask was kept, and then nobody is told.
        match stops() {
            Some(Gap::NotYet(why)) => Some(Gap::NotYet(match wait {
                Ok(wait) => {
                    let wait = wait.map(|wait| format!("; {wait}")).unwrap_or_default();
                    format!(
                        "{why}{wait}. `co` builds and reads it by itself, and tells you once `co change merge \
                         {change}` merges it"
                    )
                }
                Err(error) => {
                    format!("{why}: ask again in a few minutes, for {error}")
                }
            })),
            read => read,
        }
    }

    /// The files of each open request and change that a lint which refuses by `rules` can't read for a fault of the tool, with its last
    /// commit; none before the first look at the open requests.
    pub fn unread_by_tool(
        &self,
        rules: &LintRules,
    ) -> Option<Vec<(ReviewName, Sha, UnreadFiles)>> {
        let looks = self.looks();
        let unread = looks.as_ref()?.of.values().filter_map(|look| {
            let files = look.said.as_ref()?.linted.unread_by_tool(rules);
            let UnderReview { name, head, .. } = &look.request;
            (!files.0.is_empty()).then(|| (name.clone(), head.clone(), files))
        });
        Some(unread.collect())
    }

    /// Whether nothing is left to tell of `name` by `rules`: it is not open, or the lints looked and the tool keeps no file from
    /// them. Not so while it waits for its look, or while nobody read which requests are open in its repository.
    pub(crate) fn is_settled(&self, name: &ReviewName, rules: &LintRules) -> bool {
        let looks = self.looks();
        let Some(looks) = looks.as_ref() else {
            return false;
        };
        let Some(look) = looks.of.get(&name.change()) else {
            return !looks.unknown.contains(name.repo());
        };
        let said = look.said.as_ref();
        said.is_some_and(|said| said.linted.unread_by_tool(rules).0.is_empty())
    }
}

/// The commit of a request or a change that [`LintStopsRoute`] is asked about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StopsAsk {
    /// Which.
    #[serde(rename = "pr")]
    pub name: ChangeName,
    /// Its commit.
    pub sha: Sha,
    /// The files that a team lead let pass there.
    #[serde(default)]
    pub passed: UnreadFiles,
}

/// `pr.lint-stops`: why a request or a change does not merge at a commit by what the lints say of it.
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
        Ok(self.stops(&ask.name, &ask.sha, &ask.passed))
    }
}
