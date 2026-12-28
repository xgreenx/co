//! What `co callers` follows: the change that ends at a commit of the reader's clone, or that of a pull request.

use std::{
    convert::Infallible,
    env,
    fmt,
    iter,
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

use super::Here;
use crate::{
    Context,
    cmd::{
        daemon::copies::{
            CopyUse,
            StateCopies,
        },
        doers::FetchesAs as _,
    },
};

/// Why a commit has no index that nobody tried to build.
const NOT_YET: &str = "it is not built: the head of an open request of ours is, within minutes of its push, a draft's too";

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
    pub(crate) daemon: Shelf,
    /// Those, then the ones that this session made; without a session the daemon's alone.
    pub(crate) shelves: Vec<Shelf>,
    /// Holds what the daemon's copy lacks for as long as it is read.
    _at_hand: Option<AtHand>,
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
            shelves: iter::once(daemon.clone())
                .chain(here.own(ctx).ok())
                .collect(),
            here,
            base,
            head,
            daemon,
            _at_hand: at_hand,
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
                "co callers: the daemon has no copy of {} and so no index of it. In a clone of it `co callers keep <scip> \
                 <commit>` makes one of what rust-analyzer wrote, and `co callers of <commit>` reads that",
                pr.repo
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

    /// Why nobody can say who calls what it changes: the daemon's reason, where it knows one, and `again`, the command
    /// that answers once the daemon builds it.
    pub(crate) fn no_index(&self, again: &str) -> Result<Refusal, Refusal> {
        let why = match self.daemon.why(&self.head)? {
            Some(why @ (Why::NoCode | Why::Untouched)) => {
                return Ok(Refusal::new(format!("co callers: {why}")));
            }
            Some(why) => why.to_string(),
            None => format!("{NOT_YET}: ask again then, `{again}`"),
        };
        let (clone, runner) = (&self.here.clone, System::default());
        let last = self.daemon.last_with_callers(clone, &self.base, &runner)?;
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
