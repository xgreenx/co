//! What `co callers` follows: the change that ends at a commit of the reader's clone, or that of a pull request.

use std::{
    convert::Infallible,
    env,
    fmt,
    iter,
    path::Path,
    str::FromStr,
};

use co_callers::{
    Asked,
    Shelf,
    Why,
};
use co_core::{
    PullRequestRef,
    Refusal,
    Sha,
    ShortSha as _,
    System,
    daemon::{
        Unanswered,
        ask,
    },
};
use co_github::{
    GitHub as _,
    Mirrors,
    Source,
};
use co_review::change::{
    AtHand,
    Checkout,
};
use co_watch::pointed::{
    PointAsk,
    PointRoute,
    Pointed,
    Pointing,
};

use jiff::Timestamp;

use super::Here;
use crate::{
    Company,
    Context,
    cmd::{
        daemon::copies::{
            CopyUse,
            StateCopies,
        },
        doers::FetchesAs as _,
    },
};

/// Why the head of an open request of ours has no index that nobody tried to build.
const NOT_YET: &str = "it is not built: the head of an open request of ours is, within minutes of its push, a draft's too";
/// Why a commit has none whose build goes on, or waits for the one before it.
const UNDER_WAY: &str = "the daemon builds it now, which takes minutes";
/// Why one has none where nobody builds it.
const NO_DAEMON: &str =
    "it is not built: the daemon builds it, and none runs. `co daemon` starts one";

/// A change as a reader names it.
#[derive(Clone, Debug)]
pub(crate) enum Change {
    /// The one that ends at this commit of the clone that the reader stands in.
    Commit(String),
    /// The one of this pull request.
    Request(PullRequestRef),
}

impl FromStr for Change {
    type Err = Infallible;

    fn from_str(text: &str) -> Result<Change, Infallible> {
        Ok(match text.parse() {
            Ok(pr) => Change::Request(pr),
            Err(_) => Change::Commit(text.to_owned()),
        })
    }
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Change::Commit(name) => f.write_str(name),
            Change::Request(pr) => pr.fmt(f),
        }
    }
}

impl Change {
    /// It with both its ends, from `since` where that is named.
    pub(crate) fn followed(
        &self,
        since: Option<&str>,
        ctx: &Context<'_>,
    ) -> Result<Followed, Refusal> {
        match self {
            Change::Commit(head) => {
                let here = Here::now()?;
                let head = here.named(head)?;
                let base = match since {
                    Some(since) => here.named(since)?,
                    None => here.base(&head)?,
                };
                let daemon = Shelf::of(&ctx.company.state_dir()?, &here.repo);
                Ok(Followed::by(here, (base, head), daemon, None, ctx))
            }
            Change::Request(pr) => Followed::request(pr, since, ctx),
        }
    }
}

/// A change, the repository that holds both its ends, and the indexes that tell of it.
pub(crate) struct Followed {
    pub(crate) here: Here,
    pub(crate) base: Sha,
    pub(crate) head: Sha,
    /// The daemon's indexes.
    daemon: Shelf,
    /// Those that it made of a change in a clone.
    pointed: Shelf,
    /// The ones that this session made; none without a session.
    own: Option<Shelf>,
    /// Holds what the daemon's copy lacks for as long as it is read; none for a change in the reader's clone.
    at_hand: Option<AtHand>,
}

/// What a change is asked of, the daemon's first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Makers {
    /// The daemon's indexes alone.
    Daemon,
    /// Those that this session made too.
    Anybody,
}

/// What the indexes tell of a change.
pub(crate) enum Answered<T> {
    /// This.
    Now(T),
    /// Nothing before its build: why there is none yet.
    Waits(&'static str),
}

impl Company<'_> {
    /// How `pointed` stands, after it was handed to the daemon from `clone` where it had to be: not where both its commits were
    /// read, or gave no index that another try now would. Whoever `waits` hears of the
    /// end of its build, or that it takes long; none where no daemon runs.
    pub(crate) fn point(
        &self,
        pointed: Pointed,
        clone: &Path,
        waits: bool,
    ) -> Result<Option<Pointing>, Refusal> {
        let shelf = Shelf::of(&self.state_dir()?, &pointed.repo).pointed();
        let is_due = |commit| shelf.is_due(commit, None, Timestamp::now());
        if !is_due(&pointed.base)? && !is_due(&pointed.head)? {
            return Ok(Some(Pointing::Rests));
        }
        let stands = |waits| {
            let asked = PointAsk {
                pointed: pointed.clone(),
                waits,
            };
            match ask::<PointRoute>(self.daemon()?, &asked, asked.deadline()) {
                Ok(stands) => Ok(Some(stands)),
                Err(Unanswered::NotRunning) => Ok(None),
                Err(error) => Err(Refusal::of(error)),
            }
        };
        match stands(false)? {
            Some(Pointing::Rests) => {
                let members = self.members_dir()?;
                pointed
                    .hand_over(clone, &members, &System::default())
                    .map_err(|error| Refusal::new(format!("co callers: {error}")))?;
                stands(waits)
            }
            // Somebody else handed it over: the end of that build answers too.
            Some(Pointing::UnderWay) if waits => stands(true),
            before => Ok(before),
        }
    }
}

impl Followed {
    fn by(
        here: Here,
        (base, head): (Sha, Sha),
        daemon: Shelf,
        at_hand: Option<AtHand>,
        ctx: &Context<'_>,
    ) -> Followed {
        Followed {
            pointed: daemon.pointed(),
            own: here.own(ctx).ok(),
            here,
            base,
            head,
            daemon,
            at_hand,
        }
    }

    /// The change of `pr` by the daemon's copy of its repository. What that lacks is fetched beside it.
    fn request(
        pr: &PullRequestRef,
        since: Option<&str>,
        ctx: &Context<'_>,
    ) -> Result<Followed, Refusal> {
        let place = &ctx.company;
        let state = place.state_dir()?;
        let copies = StateCopies::of(state.clone()).at(CopyUse::Callers);
        let copy = Mirrors::git_dir(&copies, &pr.repo);
        if !copy.is_dir() {
            return Err(Refusal::new(format!(
                "co callers: the daemon has no copy of {}, since no open task works there. In a clone of it run `git fetch origin \
                 pull/{}/head` and there `co callers of FETCH_HEAD`: the daemon then builds its index",
                pr.repo, pr.number
            )));
        }
        let from = since.map(str::parse::<Sha>).transpose().map_err(|_| {
            Refusal::new(format!(
                "co callers: beside a link `--since` takes the full id of a commit of {}, 40 characters",
                pr.repo
            ))
        })?;
        let cwd = env::current_dir()
            .map_err(|error| Refusal::new(format!("co callers: {error}")))?;
        let github = place.github()?.with_reserve();
        let pull = github.pull_request(Some(&pr.to_string()), None, &cwd)?;
        let commits: Vec<&Sha> = iter::once(&pull.head_sha)
            .chain(&pull.base_sha)
            .chain(&from)
            .collect();
        let source = Source::github(place.build().fetches_as());
        let at_hand = AtHand::of_copy(Checkout::at(copy), &source, &pr.repo, &commits)
            .map_err(|error| {
                tracing::warn!(%pr, %error, "co callers: what the daemon's copy lacks was not fetched");
                Refusal::new(format!(
                    "co callers: the daemon's copy of {} lacks a commit of {pr}, {} or where it starts, and it was not \
                     fetched from GitHub: ask again, or run `git fetch origin pull/{}/head` in a clone of it and there `co \
                     callers of FETCH_HEAD`",
                    pr.repo,
                    pull.head_sha.short_sha(),
                    pr.number
                ))
            })?;
        let here = Here {
            clone: at_hand.checkout().path().to_owned(),
            repo: pr.repo.clone(),
        };
        let base = match (from, &pull.base_sha) {
            (Some(from), _) => from,
            (None, Some(base)) => here.shared(base, &pull.head_sha)?,
            (None, None) => {
                return Err(Refusal::new(format!(
                    "co callers: GitHub does not say where {pr} starts: name that commit with `--since <commit>`"
                )));
            }
        };
        let daemon = Shelf::of(&state, &pr.repo).telling(pr.number, &pull.head_sha)?;
        let ends = (base, pull.head_sha);
        Ok(Followed::by(here, ends, daemon, Some(at_hand), ctx))
    }

    /// What the indexes are asked.
    pub(crate) fn asked(&self) -> Asked<'_> {
        Asked {
            clone: &self.here.clone,
            base: self.base.clone(),
            head: self.head.clone(),
        }
    }

    /// What `answer` finds on the first of the shelves `by` which it is asked. Where none has it, a change in the reader's
    /// clone is handed to the daemon, whose build answers.
    pub(crate) fn told<T>(
        &self,
        by: Makers,
        ctx: &Context<'_>,
        answer: impl Fn(&Shelf) -> Result<Option<T>, Refusal>,
    ) -> Result<Answered<T>, Refusal> {
        let own = self.own.iter().filter(|_| by == Makers::Anybody);
        let shelves: Vec<&Shelf> = [&self.daemon, &self.pointed]
            .into_iter()
            .chain(own)
            .collect();
        for shelf in &shelves {
            if let Some(answer) = answer(shelf)? {
                return Ok(Answered::Now(answer));
            }
        }
        if self.at_hand.is_some() || self.is_settled()? {
            return Ok(Answered::Waits(NOT_YET));
        }
        let pointed = Pointed {
            repo: self.here.repo.clone(),
            base: self.base.clone(),
            head: self.head.clone(),
        };
        let waits = match ctx.company.point(pointed, &self.here.clone, true)? {
            Some(Pointing::Rests) => match answer(&self.pointed)? {
                Some(answer) => return Ok(Answered::Now(answer)),
                None => NOT_YET,
            },
            Some(Pointing::Soon) => NOT_YET,
            Some(Pointing::UnderWay) => UNDER_WAY,
            None => NO_DAEMON,
        };
        Ok(Answered::Waits(waits))
    }

    /// None, for a shelf without an index of the last commit; a refusal where the change touches no code: no build tells
    /// more of it.
    pub(crate) fn lacks<T>(&self) -> Result<Option<T>, Refusal> {
        match self
            .knowing()?
            .why_none(&self.asked(), &System::default())?
        {
            Some(why @ Why::Untouched) => Err(Refusal::new(format!("co callers: {why}"))),
            _ => Ok(None),
        }
    }

    /// Those of the daemon's indexes that say most of the last commit.
    pub(crate) fn knowing(&self) -> Result<&Shelf, Refusal> {
        let pointed = self.pointed.note(&self.head)?;
        Ok(if pointed.is_some() {
            &self.pointed
        } else {
            &self.daemon
        })
    }

    /// Whether the daemon read the last commit as a request's, compared with the same base, and has no index of it: another
    /// try comes by itself, or gives none.
    fn is_settled(&self) -> Result<bool, Refusal> {
        let (head, base) = (&self.head, Some(&self.base));
        let has_none = !self.daemon.holds(head)?;
        Ok(has_none && !self.daemon.is_due(head, base, Timestamp::now())?)
    }

    /// Why nobody can say who calls what it changes: the daemon's reason, where it knows one, else that it `waits`, and
    /// `again`, the command that answers once the daemon built it.
    pub(crate) fn no_index(&self, waits: &str, again: &str) -> Result<Refusal, Refusal> {
        let why = self
            .knowing()?
            .why_none(&self.asked(), &System::default())?;
        let why = match why {
            Some(why @ (Why::NoCode | Why::Untouched)) => {
                return Ok(Refusal::new(format!("co callers: {why}")));
            }
            Some(why) => why.to_string(),
            None => format!("{waits}: ask again then, `{again}`"),
        };
        let (clone, runner) = (&self.here.clone, System::default());
        let last = self.daemon.last_indexed(clone, &self.base, &runner)?;
        let last = last.map_or_else(String::new, |last| {
            format!(
                "; the last commit before it that has them is {}",
                last.short_sha()
            )
        });
        Ok(Refusal::new(format!(
            "co callers: no call paths at {}: {why}{last}",
            self.head.short_sha()
        )))
    }
}
