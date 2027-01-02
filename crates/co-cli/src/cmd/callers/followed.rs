//! What `co callers` follows: the change that ends at a commit of the reader's clone, or that of a pull request.

use std::{
    cell::OnceCell,
    convert::Infallible,
    env,
    fmt,
    iter,
    path::Path,
    slice,
    str::FromStr,
};

use co_callers::{
    Asked,
    Shelf,
    Why,
};
use co_core::{
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    ShortSha as _,
    System,
    daemon::{
        Unanswered,
        ask,
    },
};
use co_github::{
    GitHub,
    PullRequest,
    Source,
};
use co_review::change::{
    AtHand,
    Checkout,
};
use co_run::{
    BareCopy,
    Files,
    Look,
};
use co_watch::{
    lints::OUTSIDE,
    pointed::{
        Before,
        PointAsk,
        PointRoute,
        Pointed,
        Pointing,
    },
};

use jiff::Timestamp;

use super::Here;
use crate::{
    Company,
    Context,
    cmd::{
        daemon::copies::StateCopies,
        doers::FetchesAs as _,
        run::whose::Whose,
    },
};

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
    /// The commit that `since` names beside the link `pr`.
    pub(crate) fn since(
        since: Option<&str>,
        pr: &PullRequestRef,
    ) -> Result<Option<Sha>, Refusal> {
        since.map(str::parse::<Sha>).transpose().map_err(|_| {
            Refusal::new(format!(
                "co callers: beside a link `--since` takes the full id of a commit of {}, 40 characters",
                pr.repo
            ))
        })
    }

    /// Why nothing is asked of `pr`, which GitHub gives no start.
    pub(crate) fn no_start(pr: &PullRequestRef) -> Refusal {
        Refusal::new(format!(
            "co callers: GitHub does not say where {pr} starts: name that commit with `--since <commit>`"
        ))
    }

    /// It with both its ends, from `since` where that is named.
    pub(crate) fn followed(
        &self,
        since: Option<&str>,
        ctx: &Context<'_>,
    ) -> Result<Followed, Refusal> {
        match self {
            Change::Commit(head) => {
                let here = Here::now(&ctx.company)?;
                let head = here.named(head)?;
                let base = match since {
                    Some(since) => here.named(since)?,
                    None => here.base(&head)?,
                };
                let daemon = Shelf::of(&ctx.company.state_dir()?, &here.repo);
                Ok(Followed::by(here, (base, head), daemon, (None, false), ctx))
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
    /// Whether its last commit is the head of an open request, which the daemon reads by itself.
    is_open: bool,
    /// Holds what the daemon's copy lacks for as long as it is read; none for a change in the reader's clone.
    _at_hand: Option<AtHand>,
}

/// What is asked of a change, and which indexes tell it, the daemon's first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Needs {
    /// The calls that lead to what it changes: the index of its last commit, one that this session made too.
    Calls,
    /// What it brings: the daemon's indexes of its last commit and of the one that it starts from.
    Brings,
    /// The tests that it can affect: the list of the commit that it starts from, one that this session made too. A change
    /// without code has some.
    Tests,
}

/// What the indexes tell of a change.
pub(crate) enum Answered<T> {
    /// This.
    Now(T),
    /// Nothing, for this reason.
    Waits(Waits),
}

/// Why the indexes do not tell of a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Waits {
    /// Its last commit is the head of an open request, whose build the daemon begins by itself.
    Soon,
    /// Its build goes on.
    UnderWay,
    /// Its build begins after these.
    Behind(Before),
    /// No build tells more of it: why.
    Ended(Why),
    /// It would be built, and no daemon runs.
    NoDaemon,
    /// It is not known whose its commits are, which a later look may tell.
    NotKnown,
}

/// Whose the commits of a change are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MadeBy {
    /// Each is ours.
    Us,
    /// One is a stranger's.
    Stranger,
    /// GitHub does not say it now, or the look at it failed on this machine.
    NotKnown,
}

impl fmt::Display for Waits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Waits::Soon => f.write_str(
                "it is not built: the head of an open request of ours is, within minutes of its push, a draft's too",
            ),
            Waits::UnderWay => f.write_str("the daemon builds it now, which takes minutes"),
            Waits::Behind(before) => write!(f, "the daemon builds it {before}"),
            Waits::Ended(why) => why.fmt(f),
            Waits::NoDaemon => f.write_str(
                "it is not built: the daemon builds it, and none runs. `co daemon` starts one",
            ),
            Waits::NotKnown => f.write_str(
                "it is not built: it is not known now whose the commit is, and a look in a minute may tell",
            ),
        }
    }
}

impl Company<'_> {
    /// How `pointed` stands, after it was handed to the daemon from `clone` where it had to be: not where both its commits were
    /// read, or gave no index that another try now would. Whoever `waits` hears of the
    /// end of its build, or that it takes long. Only what is `made_by` us is handed over. Or why it waits for no build: no daemon
    /// runs, or it is not known whose it is.
    pub(crate) fn point(
        &self,
        (pointed, clone): (Pointed, &Path),
        waits: bool,
        made_by: impl FnOnce() -> MadeBy,
    ) -> Result<Result<Pointing, Waits>, Refusal> {
        let shelf = Shelf::of(&self.state_dir()?, &pointed.repo).pointed();
        let ends = (&pointed.base, &pointed.head);
        if shelf.due(ends, Timestamp::now())?.is_empty() {
            return Ok(Ok(Pointing::Rests));
        }
        let stands = |waits| {
            let asked = PointAsk {
                pointed: pointed.clone(),
                waits,
            };
            match ask::<PointRoute>(self.daemon()?, &asked, asked.deadline()) {
                Ok(stands) => Ok(Ok(stands)),
                Err(Unanswered::NotRunning) => Ok(Err(Waits::NoDaemon)),
                Err(error) => Err(Refusal::of(error)),
            }
        };
        match stands(false)? {
            Ok(Pointing::Rests) => match made_by() {
                MadeBy::Us => {
                    let members = self.members_dir()?;
                    pointed
                        .hand_over(clone, &members, &System::default())
                        .map_err(|error| Refusal::new(format!("co callers: {error}")))?;
                    stands(waits)
                }
                MadeBy::Stranger => Ok(Ok(Pointing::Outside)),
                MadeBy::NotKnown => Ok(Err(Waits::NotKnown)),
            },
            // Somebody else handed it over: the end of that build answers too.
            Ok(Pointing::UnderWay | Pointing::Behind(_)) if waits => stands(true),
            before => Ok(before),
        }
    }

    /// Whose the commits of `pointed` are, a change of `clone`: a clone, or a bare copy, which is only read.
    pub(crate) fn made_by(&self, pointed: &Pointed, clone: &Path) -> MadeBy {
        self.looked_up(pointed, clone).unwrap_or_else(|error| {
            tracing::warn!(%error, "co callers: whose the commits are is not known");
            MadeBy::NotKnown
        })
    }

    /// The same, or why it is not known.
    fn looked_up(&self, pointed: &Pointed, clone: &Path) -> Result<MadeBy, Refusal> {
        let Pointed { repo, base, head } = pointed;
        // GitHub alone tells of strangers: of a repository elsewhere, or of a clone without an origin, nobody could.
        if !repo.is_on_github() {
            return Ok(MadeBy::Us);
        }
        let runner = System::default();
        let own = match BareCopy::at(clone, &runner) {
            Some(copy) if copy.holds(&[head, base]).map_err(Refusal::of)? => {
                return Ok(MadeBy::Us);
            }
            Some(copy) => Some(copy.cloned().map_err(Refusal::of)?),
            None => None,
        };
        let clone = own.as_ref().map_or(clone, |own| own.path());
        // One look tells of both ends.
        let look = OnceCell::new();
        let looks = |repo: &Repo| look.get_or_init(|| Look::now(clone, repo)).clone();
        // Whose `commit` and those before it are, and whether `base` is one of these.
        let of = |commit: &Sha| -> Result<(MadeBy, bool), Refusal> {
            let files = Files::at(clone, Some(repo.clone()), commit)?;
            let own = files.beyond_main(commit)?;
            if own.is_empty() {
                return Ok((MadeBy::Us, false));
            }
            let whose = Whose {
                github: &self.github()?.with_reserve(),
                files: &files,
                look: Some(looks(repo)),
                looks: &looks,
            };
            let by = match whose.stranger()? {
                Some(_) => MadeBy::Stranger,
                None => MadeBy::Us,
            };
            Ok((by, own.contains(base)))
        };
        match of(head)? {
            (MadeBy::Us, false) => of(base).map(|(by, _)| by),
            (by, _) => Ok(by),
        }
    }
}

impl Followed {
    fn by(
        here: Here,
        (base, head): (Sha, Sha),
        daemon: Shelf,
        (at_hand, is_open): (Option<AtHand>, bool),
        ctx: &Context<'_>,
    ) -> Followed {
        Followed {
            pointed: daemon.pointed(),
            own: here.own(ctx).ok(),
            here,
            base,
            head,
            daemon,
            is_open,
            _at_hand: at_hand,
        }
    }

    /// The change of `pr`.
    fn request(
        pr: &PullRequestRef,
        since: Option<&str>,
        ctx: &Context<'_>,
    ) -> Result<Followed, Refusal> {
        let cwd = env::current_dir()
            .map_err(|error| Refusal::new(format!("co callers: {error}")))?;
        let github = ctx.company.github()?.with_reserve();
        let pull = github.pull_request(Some(&pr.to_string()), None, &cwd)?;
        Followed::pulled(&pull, since, ctx)
    }

    /// The commit that `pull` merged as; none where it did not merge.
    fn landed(pull: &PullRequest, github: &impl GitHub) -> Result<Option<Sha>, Refusal> {
        if pull.state != PrState::Merged {
            return Ok(None);
        }
        let pr = &pull.reference;
        let settled = github.settlements(slice::from_ref(pr))?.whole()?;
        let landed = settled.get(pr).and_then(|settled| settled.commit.clone());
        landed.map(Some).ok_or_else(|| {
            Refusal::new(format!(
                "co callers: GitHub does not say which commit {pr} merged as: in a clone of it name that one, `co callers of \
                 <commit> --since <commit>^`"
            ))
        })
    }

    /// The change of `pull` by the daemon's copy of its repository: a merged one as what its merge brought to the branch. What
    /// the copy lacks is fetched beside it.
    pub(crate) fn pulled(
        pull: &PullRequest,
        since: Option<&str>,
        ctx: &Context<'_>,
    ) -> Result<Followed, Refusal> {
        let pr = &pull.reference;
        let place = &ctx.company;
        let state = place.state_dir()?;
        let Some(copy) = StateCopies::of(state.clone()).read_by(&pr.repo) else {
            return Err(Refusal::new(format!(
                "co callers: the daemon has no copy of {}, since no open task works there. In a clone of it run `git fetch origin \
                 pull/{}/head` and there `co callers of FETCH_HEAD`: the daemon then builds its index",
                pr.repo, pr.number
            )));
        };
        let from = Change::since(since, pr)?;
        let landed = Followed::landed(pull, &place.github()?.with_reserve())?;
        let head = landed.as_ref().unwrap_or(&pull.head_sha);
        let start = pull.base_sha.as_ref().filter(|_| landed.is_none());
        let commits: Vec<&Sha> = iter::once(head).chain(start).chain(&from).collect();
        let source = Source::github(place.build().fetches_as());
        let at_hand = AtHand::of_copy(Checkout::at(copy), &source, &pr.repo, &commits)
            .map_err(|error| {
                tracing::warn!(%pr, %error, "co callers: what the daemon's copy lacks was not fetched");
                Refusal::new(format!(
                    "co callers: the daemon's copy of {} lacks a commit of {pr}, {} or where it starts, and it was not \
                     fetched from GitHub: ask again, or run `git fetch origin pull/{}/head` in a clone of it and there `co \
                     callers of FETCH_HEAD`",
                    pr.repo,
                    head.short_sha(),
                    pr.number
                ))
            })?;
        let here = Here {
            clone: at_hand.checkout().path().to_owned(),
            repo: pr.repo.clone(),
        };
        let base = match (from, &landed, start) {
            (Some(from), _, _) => from,
            (None, Some(landed), _) => here.before_merge(pull, landed)?,
            (None, None, Some(base)) => here.shared(base, head)?,
            (None, None, None) => return Err(Change::no_start(pr)),
        };
        let daemon = Shelf::of(&state, &pr.repo).telling(pr.number, head)?;
        let ends = (base, head.clone());
        let held = (Some(at_hand), pull.state == PrState::Open);
        Ok(Followed::by(here, ends, daemon, held, ctx))
    }

    /// What the indexes are asked.
    pub(crate) fn asked(&self) -> Asked<'_> {
        Asked {
            clone: &self.here.clone,
            base: self.base.clone(),
            head: self.head.clone(),
        }
    }

    /// What `answer` finds on the first of the shelves that tell what it `needs`. Where none has it, the change
    /// is handed to the daemon, whose build answers, unless git finds no code in it or its last commit is an open request's.
    pub(crate) fn told<T>(
        &self,
        needs: Needs,
        ctx: &Context<'_>,
        answer: impl Fn(&Shelf) -> Result<Option<T>, Refusal>,
    ) -> Result<Answered<T>, Refusal> {
        let own = self.own.iter().filter(|_| needs != Needs::Brings);
        let shelves = [&self.daemon, &self.pointed].into_iter().chain(own);
        for shelf in shelves {
            if let Some(answer) = answer(shelf)? {
                return Ok(Answered::Now(answer));
            }
        }
        if needs != Needs::Tests
            && let Some(why) = self.no_code()?
        {
            return Ok(Answered::Waits(Waits::Ended(why)));
        }
        let asked = match needs {
            Needs::Calls | Needs::Brings => self.asked(),
            Needs::Tests => Asked {
                head: self.base.clone(),
                ..self.asked()
            },
        };
        if self.is_open || self.is_settled(&asked)? {
            let why = self.none_of(&asked)?;
            return Ok(Answered::Waits(why.map_or(Waits::Soon, Waits::Ended)));
        }
        let pointed = Pointed {
            repo: self.here.repo.clone(),
            base: asked.base.clone(),
            head: asked.head.clone(),
        };
        let made_by = || ctx.company.made_by(&pointed, asked.clone);
        let point = (pointed.clone(), asked.clone);
        let waits = match ctx.company.point(point, true, made_by)? {
            Ok(Pointing::Rests) => match answer(&self.pointed)? {
                Some(answer) => return Ok(Answered::Now(answer)),
                None => Waits::Ended(self.ended(&asked)?),
            },
            Ok(Pointing::Soon) => Waits::Soon,
            Ok(Pointing::UnderWay) => Waits::UnderWay,
            Ok(Pointing::Behind(before)) => Waits::Behind(before),
            Ok(Pointing::Outside) => Waits::Ended(Why::Hindered(OUTSIDE.to_owned())),
            Err(waits) => waits,
        };
        Ok(Answered::Waits(waits))
    }

    /// The shelf that says most of what it brings, and why another build could tell more; none where that shelf tells it all.
    pub(crate) fn compared(
        &self,
        ctx: &Context<'_>,
    ) -> Result<(Shelf, Option<Waits>), Refusal> {
        let asked = self.asked();
        let compared = self.told(Needs::Brings, ctx, |shelf| {
            let compares =
                shelf.compares(&asked, Timestamp::now(), &System::default())?;
            Ok(compares.then(|| shelf.clone()))
        })?;
        let waits = match compared {
            Answered::Now(shelf) => return Ok((shelf, None)),
            Answered::Waits(waits) => waits,
        };
        // In a clone the build of its own answers, not the word on a request that it was the head of.
        let is_of_request = self.is_open || self.daemon.passed_over(&asked)?.is_none();
        let shelf = match is_of_request {
            true => self.knowing(&self.head)?,
            false => &self.pointed,
        };
        Ok((shelf.clone(), Some(waits)))
    }

    /// Why no build tells of it, where git finds no code in what it changes.
    fn no_code(&self) -> Result<Option<Why>, Refusal> {
        let before = self.knowing(&self.base)?;
        match before.touches_code(&self.asked(), &System::default())? {
            Some(false) => {
                let why = self.knowing(&self.head)?.why(&self.head)?;
                Ok(Some(why.unwrap_or(Why::Untouched)))
            }
            // What git cannot tell a build does.
            Some(true) | None => Ok(None),
        }
    }

    /// Why the last commit of `asked` has no index; none where nobody read it yet.
    fn none_of(&self, asked: &Asked<'_>) -> Result<Option<Why>, Refusal> {
        let shelf = self.knowing(&asked.head)?;
        Ok(match shelf.passed_over(asked)? {
            Some(why) => Some(Why::Hindered(why)),
            None => shelf.why(&asked.head)?,
        })
    }

    /// Why the build of `asked` ended without an answer: what its last commit gave, else the one that it starts from.
    fn ended(&self, asked: &Asked<'_>) -> Result<Why, Refusal> {
        if let Some(why) = self.none_of(asked)? {
            return Ok(why);
        }
        let why = self.knowing(&asked.base)?.why(&asked.base)?;
        Ok(Why::Hindered(match why {
            Some(why) => format!("the commit that it starts from: {why}"),
            None => "its build gave none".to_owned(),
        }))
    }

    /// Those of the daemon's indexes that say most of `commit`.
    pub(crate) fn knowing(&self, commit: &Sha) -> Result<&Shelf, Refusal> {
        let pointed = self.pointed.note(commit)?;
        Ok(if pointed.is_some() {
            &self.pointed
        } else {
            &self.daemon
        })
    }

    /// Whether the daemon read the last commit of `asked` for itself, compared with the same base, and has no index of it:
    /// another try comes by itself, or gives none.
    fn is_settled(&self, asked: &Asked<'_>) -> Result<bool, Refusal> {
        let (head, base) = (&asked.head, Some(&asked.base));
        let has_none = !self.daemon.holds(head)?;
        Ok(has_none && !self.daemon.is_due(head, base, Timestamp::now())?)
    }

    /// Why nobody can say who calls what it changes, for what it `waits`; `again` is the command that answers once the
    /// daemon built it.
    pub(crate) fn no_index(
        &self,
        waits: &Waits,
        again: &str,
    ) -> Result<Refusal, Refusal> {
        let why = match waits {
            Waits::Ended(why @ (Why::NoCode | Why::Untouched)) => {
                return Ok(Refusal::new(format!("co callers: {why}")));
            }
            Waits::Ended(why @ Why::Hindered(_)) => why.to_string(),
            Waits::Soon
            | Waits::UnderWay
            | Waits::Behind(_)
            | Waits::NoDaemon
            | Waits::NotKnown => {
                format!("{waits}: ask again then, `{again}`")
            }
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
