//! Whether a merge line merges by itself: the judge of `co pr merge`, and what leaves a request to a person.

use co_store::store::ReadStore;
use std::{
    borrow::Cow,
    collections::BTreeSet,
    slice,
};

use co_core::{
    At,
    ByHand,
    Changed,
    DecisionId,
    NOTE_ASKS,
    NOTES,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    Ruling,
    RunRef,
    Sha,
    company::PROGRAM_REPOSITORY,
};
use co_github::{
    Act,
    BranchChecks,
    Ci,
    Committed,
    Cut,
    Ended,
    FileDiff,
    Gate,
    GitHub,
    GitHubError,
    Login,
    MainRow,
    MergeStatus,
    Note,
    Outcome,
    RequiredChecks,
    RollupState,
    Touched,
};
use co_messages::{
    messages::record::{
        ByItself,
        MergeLine,
    },
    msg::self_merge::{
        Complete,
        Standing,
    },
};
use co_store::{
    Comes,
    Does,
    Lack,
    Mover,
    task::{
        Judge,
        Listing,
        Tasks as _,
    },
};
use thiserror::Error;

use crate::{
    ahead::Ahead,
    answers::Compares,
    company::{
        Company,
        CompanyError,
    },
    decided::Word,
    merge::{
        Files,
        HeadFiles,
        MergeRequest,
        Stop,
        StopKind,
        WhoseMerge as _,
    },
    state::State,
};

/// Who tells the merge lines.
pub trait MergeLines {
    /// Each member's last merge line on `pr`, but for an answered one.
    fn last(&self, pr: &PullRequestRef) -> Result<Vec<MergeLine>, Refusal>;
}

/// What tells of a request besides GitHub and the store, where it is judged whether it merges by itself.
pub struct Judging<'a, L, F> {
    /// Who tells the merge lines.
    pub lines: &'a L,
    /// The checks on each default branch.
    pub mains: &'a [MainRow],
    /// The check of the files its merge makes.
    pub files: &'a F,
    /// What was read for it and others in one go; an empty one where it is read by itself.
    pub ahead: &'a Ahead,
    /// Whether the daemon opened it: then what the settings leave to a person, by its repository or its paths, does not
    /// keep it. Everything else does.
    pub own: bool,
}

/// One thing that keeps a request from merging by itself.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Leaves {
    /// No task links it, so nobody is its author.
    #[error("no task links it")]
    Unlinked,
    /// Its author has no merge line open on it.
    #[error("its author has no merge line open on it")]
    NoLine,
    /// The last line of its author does not say that it may.
    #[error("its author's last merge line does not carry `--by-itself`")]
    NoWord,
    /// The line names no full commit.
    #[error("its merge line names no full commit: {0}")]
    NoCommit(String),
    /// It joins others, and those merge by hand.
    #[error("it is a joint request")]
    Joint,
    /// Another merges first.
    #[error("it merges after {0}, which is open")]
    After(PullRequestRef),
    /// The other will not merge.
    #[error("it merges after {0}, which was closed unmerged")]
    Closed(PullRequestRef),
    /// The other waits for it in turn.
    #[error("it merges after {0}, which waits for it")]
    Circle(PullRequestRef),
    /// The owner stopped all work, or all but some rows and not each row of this request.
    #[error("all work is {0}")]
    Work(String),
    /// Checks run or have yet to start.
    #[error("its checks still run")]
    Running,
    /// GitHub has not worked out whether it merges.
    #[error("GitHub is working out whether it merges")]
    Unsettled,
    /// What `co pr merge` stops on, tells or gives to read.
    #[error("{}", .0.why)]
    Stop(Stop),
    /// Its head moved on since the line, whose author sends another with the next review of their own.
    #[error("{}", .0.why)]
    Moved(Stop),
    /// The owner merges it.
    #[error("{0}")]
    Owner(Refusal, Mover),
    /// The merge table leaves it to a manager, who judges whether it needs the owner.
    #[error("{0}")]
    Manager(Refusal),
    /// The owner decided it already, by the decision named here: a manager merges it by that.
    #[error("it merges by the owner's decision {0}")]
    Decided(DecisionId),
    /// Its repository allows no merge of the kind it asks for.
    #[error("{0}")]
    Method(Refusal),
    /// The settings leave it to a person.
    #[error("{0}")]
    ByHand(ByHand),
    /// It brings or changes this note in co's repository, whose question whoever merges it answers.
    #[error(
        "{0} asks something of the company: whoever merges it answers that with `--done`"
    )]
    Asks(String),
    /// The check of the files that its merge makes finds them faulty.
    #[error("{0}")]
    Faulty(String),
    /// Its branch is in another repository, whose people push to it.
    #[error("its branch is of a fork")]
    Fork,
    /// A commit of it is by another account than the company's.
    #[error("commit {sha} is by {}", .by.as_ref().map_or("no account GitHub knows".to_owned(), Login::to_string))]
    Commit {
        /// The commit.
        sha: Sha,
        /// Its author's account.
        by: Option<Login>,
    },
    /// One of the repository's people wrote on it, whenever that was.
    #[error("{by} wrote on it: {url}")]
    Person {
        /// Who.
        by: Login,
        /// What they wrote.
        url: String,
    },
    /// Somebody else, or another program, wrote on it since its head.
    #[error("{by} wrote on it since its head: {url}")]
    Stranger {
        /// Who.
        by: Login,
        /// What they wrote.
        url: String,
    },
    /// GitHub does not list its head among its commits, so nobody knows what was written since.
    #[error("GitHub does not list {0} among its commits")]
    Headless(Sha),
    /// The repository requires no check, or none ran at its head.
    #[error("no check is required of it, or none ran at its head")]
    Unchecked,
    /// The branch it goes into is red, and stays so until a run of the same workflow passes there.
    #[error("{branch} is red: the job \"{job}\" failed, {run}")]
    Red {
        /// The branch.
        branch: String,
        /// The job.
        job: String,
        /// Its run.
        run: RunRef,
        /// The commit that it tested.
        commit: Sha,
        /// The job of its workflow that passes when its tests did.
        gate: String,
    },
    /// The branch it goes into is red by a check that is required there, and stays so until a later commit passes it.
    #[error("{branch} is red: the check \"{check}\" failed at {commit}")]
    RedCheck {
        /// The branch.
        branch: String,
        /// The check.
        check: String,
        /// The commit.
        commit: Sha,
    },
    /// Nothing names the checks on the branch it goes into: no row of `runs.toml`, nor a rule at GitHub.
    #[error(
        "nothing says whether {0} is red: have GitHub require its checks, by a ruleset of that branch with \"Require status \
         checks to pass\", or name them in a [[main]] row of runs.toml"
    )]
    Unwatched(String),
    /// None of the checks that are required on the branch it goes into has a result on its last commits.
    #[error("no check that is required on {0} has a result on its last commits")]
    UnsaidChecks(String),
    /// A commit of the branch it goes into has more checks than are read, and one that is required has no newer result.
    #[error(
        "{commit} on {branch} has more checks than co reads, and not each required one has a newer result"
    )]
    CutChecks {
        /// The branch.
        branch: String,
        /// The commit.
        commit: Sha,
    },
    /// The commits of merged requests left none of the branch it goes into to read before this one, and a check that is
    /// required has no result since.
    #[error(
        "the commits of merged requests hide those of {branch} before {commit}, and not each required check has a newer result"
    )]
    CutCommits {
        /// The branch.
        branch: String,
        /// The commit.
        commit: Sha,
    },
    /// None of the last runs of this workflow on the branch it goes into says how its files stand.
    #[error("none of the last runs of {workflow} on {branch} tells whether it passes")]
    Unsaid {
        /// The branch.
        branch: String,
        /// The workflow.
        workflow: String,
    },
}

impl Leaves {
    /// What a request of `repo` that changes `files` asks of the company, a note each.
    fn asks(repo: &Repo, files: &[FileDiff]) -> impl Iterator<Item = Leaves> {
        let of_co = repo.as_str().eq_ignore_ascii_case(&PROGRAM_REPOSITORY);
        let notes = files.iter().filter(move |file| {
            let path = &file.filename;
            of_co
                && file.status != "removed"
                && path.starts_with(NOTES)
                && path.ends_with(NOTE_ASKS)
        });
        notes.map(|note| Leaves::Asks(note.filename.clone()))
    }

    /// Whether nothing but a named mend merges into the default branch of `repo` while it is red, by a row of `mains`.
    fn stops_merges(repo: &Repo, mains: &[MainRow]) -> bool {
        mains
            .iter()
            .any(|row| row.stops_merges && row.repo == *repo)
    }

    /// Whether it is a check that is red at a commit which the request into `repo` with the checks `ci` holds, and which
    /// passed at the request's own head, on top of that commit. Waiting for the branch would keep a mend from the merge that
    /// ends it. A check that runs after a merge alone never passed there.
    fn is_passed_by(
        &self,
        github: &impl GitHub,
        (repo, ci): (&Repo, &Ci),
    ) -> Result<bool, GitHubError> {
        let (check, commit) = match self {
            Leaves::Red { gate, commit, .. } => (gate, commit),
            Leaves::RedCheck { check, commit, .. } => (check, commit),
            _ => return Ok(false),
        };
        Ok(ci.passed.contains(check)
            && github.contains(repo, commit, ci.head.as_str())?)
    }

    /// How a request that mends the red `check` at `commit` gets past it.
    fn mend(check: &str, commit: &Sha) -> String {
        format!(
            "a request that holds {commit} and passes \"{check}\" does not wait for it, but where runs.toml sets `stops_merges`"
        )
    }

    /// Whether it is of the branch the request goes into, not of the request.
    fn of_base(&self) -> bool {
        matches!(
            self,
            Leaves::Red { .. }
                | Leaves::RedCheck { .. }
                | Leaves::Unwatched(_)
                | Leaves::Unsaid { .. }
                | Leaves::UnsaidChecks(_)
                | Leaves::CutChecks { .. }
                | Leaves::CutCommits { .. }
        )
    }

    /// Who has to compare the other side of a bond, where it is of one.
    fn of_bond(&self) -> Option<&Compares> {
        match self {
            Leaves::Stop(Stop {
                kind: StopKind::Bond(by),
                ..
            }) => Some(by),
            _ => None,
        }
    }

    /// What it is, and who clears it.
    fn told(&self) -> String {
        match self.clears() {
            Some(how) => format!("{self} ({how})"),
            None => format!("{self} ({})", self.mover()),
        }
    }

    /// Whether the line was sent before its request is through: a review is missing or asks for changes, or a push came
    /// after it. `co` calls the reviewers and tells the author what they say, so it is told to nobody else.
    fn is_early(&self) -> bool {
        match self {
            Leaves::Moved(_) => true,
            Leaves::Stop(stop) => stop.kind == StopKind::Review,
            _ => false,
        }
    }

    /// Whether it is that the lints have not looked yet.
    fn is_unread(&self) -> bool {
        matches!(self, Leaves::Stop(stop) if stop.kind == StopKind::Unread)
    }

    /// Whether a person's merge settles it on `repo`: it keeps the line from merging by itself, not from a merge by hand.
    /// A red branch stops a merge by hand only where a `[[main]]` row of `mains` for it says `stops_merges`.
    fn is_for_a_person(&self, repo: &Repo, mains: &[MainRow]) -> bool {
        match self {
            Leaves::NoWord
            | Leaves::Joint
            | Leaves::ByHand(_)
            | Leaves::Asks(_)
            | Leaves::Fork
            | Leaves::Commit { .. }
            | Leaves::Person { .. }
            | Leaves::Stranger { .. }
            | Leaves::Unchecked
            | Leaves::RedCheck { .. }
            | Leaves::Unwatched(_)
            | Leaves::Unsaid { .. }
            | Leaves::UnsaidChecks(_)
            | Leaves::CutChecks { .. }
            | Leaves::CutCommits { .. } => true,
            Leaves::Manager(_) | Leaves::Decided(_) => true,
            Leaves::Stop(stop) => {
                matches!(stop.kind, StopKind::ToRead | StopKind::Checks)
            }
            Leaves::Red { .. } => !Leaves::stops_merges(repo, mains),
            Leaves::Unlinked
            | Leaves::NoLine
            | Leaves::NoCommit(_)
            | Leaves::After(_)
            | Leaves::Closed(_)
            | Leaves::Circle(_)
            | Leaves::Work(_)
            | Leaves::Running
            | Leaves::Unsettled
            | Leaves::Moved(_)
            | Leaves::Owner(..)
            | Leaves::Method(_)
            | Leaves::Headless(_)
            | Leaves::Faulty(_) => false,
        }
    }

    /// It, with who clears it.
    fn lack(&self) -> Lack {
        let why = self.to_string();
        let fault = match self {
            Leaves::Stop(stop) => stop.fault().to_owned(),
            _ => why.clone(),
        };
        Lack {
            mover: self.mover(),
            why,
            fault,
            unoffered: matches!(self, Leaves::ByHand(_)),
            approve: match self {
                Leaves::Stop(stop) => stop.is_an_approve(),
                Leaves::Owner(_, mover) => matches!(mover, Mover::Reviewers(_)),
                _ => false,
            },
            answers: match self {
                Leaves::Stop(stop) => stop.answers(),
                _ => 0,
            },
        }
    }

    /// Who clears it.
    fn mover(&self) -> Mover {
        match self {
            Leaves::Unlinked
            | Leaves::NoLine
            | Leaves::NoCommit(_)
            | Leaves::Moved(_) => Mover::Author(Does::HandIn),
            Leaves::Closed(_) | Leaves::Circle(_) | Leaves::Headless(_) => {
                Mover::Author(Does::Clear)
            }
            Leaves::Faulty(_) => Mover::Author(Does::Mend),
            Leaves::Stop(stop) => stop.mover(),
            Leaves::Owner(_, mover) => mover.clone(),
            Leaves::Manager(_) | Leaves::Decided(_) | Leaves::ByHand(ByHand::Path(_)) => {
                Mover::Manager
            }
            Leaves::Red { .. }
            | Leaves::RedCheck { .. }
            | Leaves::Unsaid { .. }
            | Leaves::UnsaidChecks(_)
            | Leaves::CutChecks { .. }
            | Leaves::CutCommits { .. } => Mover::Nobody(Comes::Base),
            Leaves::After(pr) => Mover::Nobody(Comes::Other(pr.clone())),
            Leaves::Work(_) => Mover::Nobody(Comes::Lift),
            Leaves::Unsettled => Mover::Nobody(Comes::GitHub),
            Leaves::Running => Mover::Nobody(Comes::Checks),
            Leaves::NoWord
            | Leaves::Joint
            | Leaves::Method(_)
            | Leaves::ByHand(_)
            | Leaves::Asks(_)
            | Leaves::Fork
            | Leaves::Commit { .. }
            | Leaves::Person { .. }
            | Leaves::Stranger { .. }
            | Leaves::Unwatched(_)
            | Leaves::Unchecked => Mover::Merger,
        }
    }

    /// How it is cleared, where that says more than who does it.
    fn clears(&self) -> Option<Cow<'static, str>> {
        let how = match self {
            Leaves::Red { commit, gate, .. } => {
                let mend = Leaves::mend(gate, commit);
                return Some(format!("a run that passes there clears it; {mend}").into());
            }
            Leaves::RedCheck { commit, check, .. } => {
                let mend = Leaves::mend(check, commit);
                return Some(
                    format!("a commit there that passes it clears it; {mend}").into(),
                );
            }
            // Another line of its author's clears it.
            Leaves::NoWord => Some("its author clears it"),
            Leaves::Stop(stop) => match stop.kind {
                StopKind::Company
                | StopKind::Veto { by_rule: false }
                | StopKind::Owners(_)
                | StopKind::ToRead
                | StopKind::Checks => {
                    Some("read it, then merge by hand or have it cleared")
                }
                StopKind::Approval => Some("the approval clears it"),
                _ => None,
            },
            Leaves::Owner(..) => Some("the owner merges it"),
            Leaves::Decided(_) => Some("a manager merges it by that"),
            Leaves::Faulty(_) => Some(
                "its author clears it, or a version of co that takes it, which merges it as it starts",
            ),
            Leaves::UnsaidChecks(_) => Some(
                "a run on a push to that branch clears it: where the checks run on pull requests alone, have their workflow run on \
                 pushes there too, or name one that does in a [[main]] row of runs.toml",
            ),
            Leaves::CutChecks { .. } | Leaves::CutCommits { .. } => {
                Some("a [[main]] row in runs.toml that names a workflow clears it")
            }
            _ => None,
        };
        how.map(Cow::Borrowed)
    }

    /// What the checks that are required of a request with the checks `ci` leave to a person, by how each last ended on the
    /// branch that it goes into. One without a result there keeps nothing beside another, since some run on requests alone,
    /// but where not all was read; nor does one that is `spared`.
    fn red_checks(
        github: &impl GitHub,
        ahead: &Ahead,
        (repo, ci): (&Repo, &Ci),
        spared: impl Fn(&str) -> bool,
    ) -> Result<Vec<Leaves>, GitHubError> {
        let BranchChecks { mut last, cut } =
            ahead.branch_checks(github, repo, &ci.base)?;
        last.retain(|check| ci.required.contains(&check.name));
        let told: BTreeSet<_> = last.iter().map(|check| &check.name).collect();
        let is_whole = ci.required.iter().all(|name| told.contains(name));
        let branch = ci.base.clone();
        let cut = cut.filter(|_| !is_whole).map(|cut| match cut {
            Cut::Checks(commit) => Leaves::CutChecks { branch, commit },
            Cut::Commits(commit) => Leaves::CutCommits { branch, commit },
        });
        if last.is_empty() && cut.is_none() {
            return Ok(vec![Leaves::UnsaidChecks(ci.base.clone())]);
        }
        let red = last
            .into_iter()
            .filter(|check| check.outcome == Outcome::Failed && !spared(&check.name));
        Ok(red
            .map(|check| Leaves::RedCheck {
                branch: ci.base.clone(),
                check: check.name,
                commit: check.commit,
            })
            .chain(cut)
            .collect())
    }

    /// What the checks on the default branch of `repo` leave to a person, as `mains` names them: of each workflow, the
    /// last run that says something of its files. One that was cancelled, got no machine or still goes on says nothing.
    /// A job that is `spared` keeps nothing, and hides no older run while another job of its own did not pass.
    pub(crate) fn red(
        github: &impl GitHub,
        ahead: &Ahead,
        (repo, mains): (&Repo, &[MainRow]),
        spared: impl Fn(&str) -> bool,
    ) -> Result<Vec<Leaves>, GitHubError> {
        let branch = ahead.branch(github, repo)?;
        let rows = mains.iter().filter(|row| row.repo == *repo);
        let workflows: Vec<_> = rows.flat_map(|row| &row.workflows).collect();
        if workflows.is_empty() {
            return Ok(vec![Leaves::Unwatched(branch)]);
        }
        let mut leaves = Vec::new();
        for (workflow, gate) in workflows {
            let runs = ahead.runs(github, (repo, &branch), workflow)?;
            let red = |ended: Ended| ended.red(&spared);
            leaves.extend(
                match Gate(gate).newest(runs, |run| ahead.jobs(github, repo, run), red)? {
                    None => Some(Leaves::Unsaid {
                        branch: branch.clone(),
                        workflow: workflow.clone(),
                    }),
                    Some((run, job)) => job.map(|job| Leaves::Red {
                        branch: branch.clone(),
                        job,
                        run: RunRef {
                            repo: repo.clone(),
                            id: run.id,
                        },
                        commit: run.head.clone(),
                        gate: gate.clone(),
                    }),
                },
            );
        }
        Ok(leaves)
    }

    /// What `files` leaves of the merge that `request` makes, where its pass may be the `only` check of it; else the line
    /// that tells of its pass, where it ran.
    fn files(
        files: &impl HeadFiles,
        request: &MergeRequest,
        only: bool,
    ) -> Result<Result<Option<String>, Leaves>, Refusal> {
        Ok(match files.lets(request)? {
            Files::Clean(told) | Files::Pass(told) => Ok(Some(told)),
            Files::Elsewhere if only => Err(Leaves::Unchecked),
            Files::Elsewhere => Ok(None),
            Files::Faulty(why) => Err(Leaves::Faulty(why)),
            Files::Conflicts(why) => {
                Err(Leaves::Stop(Stop::new(StopKind::Conflict, why)))
            }
        })
    }

    /// What is not the company's own among those who `touched` a request whose head is `head`.
    fn touched(touched: &Touched, head: &Sha) -> Vec<Leaves> {
        let foreign = touched
            .commits
            .iter()
            .filter(|commit| !commit.by.as_ref().is_some_and(Login::opened_by_us));
        let mut leaves: Vec<Leaves> = foreign
            .map(|Committed { sha, by, .. }| Leaves::Commit {
                sha: sha.clone(),
                by: by.clone(),
            })
            .collect();
        let made = touched.commits.iter().find(|commit| commit.sha == *head);
        if made.is_none() {
            leaves.push(Leaves::Headless(head.clone()));
        }
        let since = made.map(|commit| commit.at);
        leaves.extend(
            touched
                .notes
                .iter()
                .filter_map(|note| Leaves::note(note, since)),
        );
        leaves
    }

    /// What `note` leaves, where the head was made at `head`.
    fn note(note: &Note, head: Option<At>) -> Option<Leaves> {
        let (by, url) = (note.author.clone(), note.url.clone());
        match note {
            _ if note.asks() => Some(Leaves::Person { by, url }),
            _ if note.ours()
                || !note.says
                || head.is_some_and(|head| note.since() < head) =>
            {
                None
            }
            _ => Some(Leaves::Stranger { by, url }),
        }
    }
}

/// Where a merge line that a person merges stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hand {
    /// Only a person's merge is missing: why it is left to one, a line each.
    Ready(Vec<String>),
    /// Only a person's merge is missing, once they read what stops it: it merges in a call of its own with `--read`.
    Read(Vec<String>),
    /// Only a manager's merge by this decision of the owner is missing: why it is left to one, a line each.
    Decided(DecisionId, Vec<String>),
    /// Something else is missing first, with who clears it.
    Missing(String),
}

/// What was found of one request.
#[derive(Clone, Debug)]
pub struct Found {
    /// The line that may merge it by itself; none without one.
    pub line: Option<MergeLine>,
    /// All that keeps it from merging by itself; it may where there is nothing.
    pub leaves: Vec<Leaves>,
    /// The merge that nothing keeps back once `leaves` is empty; none where it was not read as far.
    pub merge: Option<Complete>,
    /// All that it lacks at its newest commit too, with who clears each: where the line is at an older one, or missing,
    /// `leaves` alone tell less.
    pub lacks: Vec<Lack>,
    /// Its newest commit; none where it was not read as far.
    pub head: Option<Sha>,
}

impl Found {
    /// One that nothing was read of beyond `leaves`.
    fn short(line: Option<MergeLine>, leaves: Vec<Leaves>) -> Found {
        Found {
            line,
            lacks: leaves.iter().map(Leaves::lack).collect(),
            leaves,
            merge: None,
            head: None,
        }
    }

    /// Whose move it waits for.
    pub fn mover(&self) -> Mover {
        Mover::first(self.lacks.iter().map(|lack| lack.mover.clone()))
    }

    /// Where the line stands for a person who merges it; none where it has no line, or nothing but time and events keeps
    /// it from merging by itself.
    pub fn by_hand(&self, mains: &[MainRow]) -> Option<Hand> {
        let repo = &self.line.as_ref()?.pr.repo;
        let personal = |why: &&Leaves| why.is_for_a_person(repo, mains);
        if !self.leaves.iter().any(|why| personal(&why)) {
            return None;
        }
        if let Some(why) = self.leaves.iter().find(|why| !personal(why)) {
            return Some(Hand::Missing(why.told()));
        }
        let why = self.leaves.iter().map(ToString::to_string).collect();
        let read = |why: &Leaves| matches!(why, Leaves::Stop(stop) if matches!(stop.kind, StopKind::ToRead | StopKind::Checks));
        let decided = self.leaves.iter().find_map(|why| match why {
            Leaves::Decided(id) => Some(*id),
            _ => None,
        });
        if let Some(id) = decided {
            return Some(Hand::Decided(id, why));
        }
        Some(match self.leaves.iter().any(read) {
            true => Hand::Read(why),
            false => Hand::Ready(why),
        })
    }

    /// What becomes of the line. What passes by itself is told of nobody, and what else there is once it has passed.
    pub fn standing(self) -> Standing {
        let Found { leaves, merge, .. } = self;
        if leaves
            .iter()
            .any(|why| matches!(why, Leaves::NoWord | Leaves::ByHand(ByHand::Repo(_))))
        {
            return Standing::ByHand;
        }
        match merge {
            Some(complete) if leaves.is_empty() => Standing::Merges(Box::new(complete)),
            _ if !leaves.is_empty() && leaves.iter().all(Leaves::is_unread) => {
                Standing::Unread
            }
            _ if leaves.iter().any(|why| {
                matches!(why, Leaves::Work(_) | Leaves::Unsettled) || why.is_unread()
            }) =>
            {
                Standing::Untold
            }
            _ if leaves
                .iter()
                .any(|why| why.is_early() || matches!(why, Leaves::After(_))) =>
            {
                Standing::Waits
            }
            _ if leaves.iter().any(|why| matches!(why, Leaves::Running)) => {
                Standing::Runs
            }
            _ => Standing::Left {
                base: leaves.iter().any(Leaves::of_base),
                bond: leaves.iter().any(|why| why.of_bond().is_some()),
                readers: leaves
                    .iter()
                    .filter_map(|why| match why.of_bond()? {
                        Compares::Reviewer(Some(last)) => {
                            Some((why.told(), last.clone()))
                        }
                        Compares::Reviewer(None) | Compares::Author => None,
                    })
                    .collect(),
                why: leaves.iter().map(Leaves::told).collect(),
            },
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Whether `pr` merges by itself now, by the last line of its author that `by` tells and everything `github` and
    /// the store hold against it. The files are checked of a request that nothing else keeps, since that lays the whole
    /// merge. An error is a read that failed, and then it does not.
    pub fn by_itself(
        &mut self,
        github: &impl GitHub,
        by: &Judging<'_, impl MergeLines, impl HeadFiles>,
        pr: &PullRequestRef,
    ) -> Result<Found, CompanyError> {
        let Judging {
            lines,
            files,
            ahead,
            own,
            ..
        } = *by;
        let listing = self.store.as_ref().tasks()?;
        let Some(task) = listing.task_of(&pr.into()) else {
            return Ok(Found::short(None, vec![Leaves::Unlinked]));
        };
        let author = task.prs.get(pr);
        let line = lines
            .last(pr)?
            .into_iter()
            .rfind(|line| Some(&line.by) == author);
        let Some(line) = line else {
            return Ok(Found::short(None, vec![Leaves::NoLine]));
        };
        let mut leaves = Vec::new();
        match &line.by_itself {
            Some(ByItself { after }) => {
                leaves.extend(Self::after(github, lines, pr, after)?)
            }
            None => leaves.push(Leaves::NoWord),
        }
        leaves.extend(self.all_stopped(&listing, pr)?);
        let Ok(sha) = line.sha.parse::<Sha>() else {
            leaves.push(Leaves::NoCommit(line.sha.clone()));
            return Ok(Found::short(Some(line), leaves));
        };
        let state = self.state_ahead(github, ahead, pr)?;
        let request = Self::request(&line, sha);
        let (judged, act) = self.judged(github, by, &request, &state)?;
        leaves.extend(judged);
        // A line at an earlier head says nothing of what the newest one lacks.
        let newest = match leaves.iter().any(|why| matches!(why, Leaves::Moved(_))) {
            true => {
                let newest = Self::request(&line, state.standing.ci.head.clone());
                self.judged(github, by, &newest, &state)?.0
            }
            false => Vec::new(),
        };
        if own {
            leaves.retain(|why| !matches!(why, Leaves::ByHand(_)));
        }
        let mut checked = None;
        if leaves.is_empty() {
            match Leaves::files(files, &request, self.only_settings(files, pr, &state))? {
                Ok(told) => checked = told,
                Err(left) => leaves.push(left),
            }
        }
        // What holds at both heads is told once, as the newest one has it.
        let mut lacks: Vec<Lack> = newest.iter().map(Leaves::lack).collect();
        for lack in leaves.iter().map(Leaves::lack) {
            if !lacks.iter().any(|told| told.why == lack.why) {
                lacks.push(lack);
            }
        }
        let subject = pr.into();
        let thread = task.thread(&subject);
        let last = thread.iter().rfind(|entry| entry.verdict().is_some());
        let merge = act.map(|act| Complete {
            line: line.clone(),
            act,
            approved: state.approved.by,
            judged: last.map(|entry| entry.event.at),
            wait: self.config.approvals.merge.wait_by_itself(),
            checked,
        });
        Ok(Found {
            line: Some(line),
            leaves,
            merge,
            lacks,
            head: Some(state.standing.ci.head),
        })
    }

    /// As [`Company::by_itself`], and where `pr` has no line to judge, what else keeps it at its head as it stands. Such a
    /// request never merges by itself: `leaves` holds the missing line, and `merge` is none.
    pub fn tried(
        &mut self,
        github: &impl GitHub,
        by: &Judging<'_, impl MergeLines, impl HeadFiles>,
        pr: &PullRequestRef,
    ) -> Result<Found, CompanyError> {
        let found = self.by_itself(github, by, pr)?;
        if found.line.is_some() {
            return Ok(found);
        }
        let mut leaves = found.leaves;
        let listing = self.store.as_ref().tasks()?;
        if listing.task_of(&pr.into()).is_some() {
            leaves.extend(self.all_stopped(&listing, pr)?);
        }
        let state = self.state_ahead(github, by.ahead, pr)?;
        let request = MergeRequest {
            pr: pr.clone(),
            sha: state.standing.ci.head.clone(),
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        };
        leaves.extend(self.judged(github, by, &request, &state)?.0);
        leaves.extend(
            Leaves::files(by.files, &request, self.only_settings(by.files, pr, &state))?
                .err(),
        );
        let mut found = Found::short(None, leaves);
        let ci = state.standing.ci;
        if !ci.ours() {
            // Nobody but us hands a request in, so one from outside waits for whoever merges it.
            let lines = found.lacks.iter_mut();
            lines
                .filter(|lack| lack.mover == Mover::Author(Does::HandIn))
                .for_each(|lack| lack.mover = Mover::Merger);
        }
        found.head = Some(ci.head);
        Ok(found)
    }

    /// The owner's stop, while it holds the merge of `pr`, by the tasks of `listing`.
    fn all_stopped(
        &self,
        listing: &Listing,
        pr: &PullRequestRef,
    ) -> Result<Option<Leaves>, CompanyError> {
        let staff = self.staff()?;
        Ok(staff
            .hold_of_merge(listing.iter(), pr)
            .map(|hold| Leaves::Work(hold.to_string())))
    }

    /// Refused where the store holds something against `complete` by now: its work was stopped, or its request was held,
    /// went to the owner or got a `changes` while GitHub was read.
    pub fn unstopped_by_itself(
        &self,
        github: &impl GitHub,
        complete: &Complete,
    ) -> Result<(), CompanyError> {
        let Complete { line, act, .. } = complete;
        let listing = self.store.as_ref().tasks()?;
        self.linking(&listing, &line.pr)?;
        if let Some(why) = self.all_stopped(&listing, &line.pr)? {
            return Err(Refusal::new(format!("{} is not merged, {why}.", line.pr)).into());
        }
        self.unstopped_since(github, &Self::request(line, act.head().clone()))
            .map(drop)
    }

    /// Whether the settings check is the only check of `pr`, which stands as `state` has it: GitHub requires none, the
    /// settings take this one, and `files` makes it for that repository.
    fn only_settings(
        &self,
        files: &impl HeadFiles,
        pr: &PullRequestRef,
        state: &State,
    ) -> bool {
        state.standing.ci.required.is_empty()
            && files.checks(&pr.repo)
            && self.config.approvals.merge.takes_settings_check()
    }

    /// The merge at `sha` that `line` asks for.
    fn request(line: &MergeLine, sha: Sha) -> MergeRequest {
        MergeRequest {
            pr: line.pr.clone(),
            sha,
            unnamed: line.unnamed.clone(),
            read: None,
            decision: None,
            reverts: None,
        }
    }

    /// What `request`, which stands as `state` has it, leaves to a person at the head it names, by what `by` tells beside
    /// its lines; and its merge, none where its repository allows none of the kind.
    fn judged(
        &self,
        github: &impl GitHub,
        by: &Judging<'_, impl MergeLines, impl HeadFiles>,
        request: &MergeRequest,
        state: &State,
    ) -> Result<(Vec<Leaves>, Option<Act>), CompanyError> {
        let Judging {
            mains,
            files: check,
            ahead,
            ..
        } = *by;
        let pr = &request.pr;
        state.holds.as_ref().map_err(Refusal::clone)?;
        let mut leaves: Vec<Leaves> = Vec::new();
        if state.is_joint(github)? {
            leaves.push(Leaves::Joint);
        }
        match self.ruling(github, pr, state)? {
            Ruling::Company => {}
            Ruling::Manager(judged) => {
                leaves.push(Leaves::Manager(Refusal::new(judged.whose_merge(pr))));
            }
            Ruling::Owner(why) => {
                let judge = Judge {
                    table: &self.config.approvals.merge,
                    github,
                };
                let said = &state.approved.said;
                let awaited = judge.awaited(pr, said, state.files(github)?);
                let listing = self.store.as_ref().tasks()?;
                let task = self.linking(&listing, pr)?;
                let why = Refusal::new(why.whose_merge(pr));
                let word = self.named_word(task, pr, &request.sha)?;
                leaves.push(match word {
                    Some((id, Word::Covers(_))) => Leaves::Decided(id),
                    Some((_, Word::Unsaid(lacks))) => {
                        let roles = lacks.iter().map(|one| vec![one.role.to_owned()]);
                        Leaves::Owner(why, Mover::Reviewers(roles.collect()))
                    }
                    // Its author names another decision, or leaves out what this one lacks.
                    Some((_, Word::Denied(_))) => {
                        Leaves::Owner(why, Mover::Author(Does::Answer))
                    }
                    Some((_, Word::Void(_))) | None if !awaited.is_empty() => {
                        Leaves::Owner(why, Mover::Reviewers(awaited))
                    }
                    Some((_, Word::Void(_))) | None => Leaves::Owner(why, Mover::Owner),
                });
            }
        }
        let State { standing, .. } = state;
        let moved =
            standing.merge.state == PrState::Open && standing.ci.head != request.sha;
        let leaf = if moved { Leaves::Moved } else { Leaves::Stop };
        let ci = &standing.ci;
        let mut stops = self.stops(github, request, state)?;
        if ci.passes_the_rules() {
            // A check that no rule requires holds no merge, and about a block that the checks deny the start asks GitHub.
            stops
                .retain(|stop| !matches!(stop.kind, StopKind::Beside | StopKind::Denied));
        }
        leaves.extend(stops.into_iter().map(leaf));
        if standing.merge.status == MergeStatus::Unknown {
            leaves.push(Leaves::Unsettled);
        }
        let merge = match self.method(github, request, state) {
            Ok(how) => Some(Act::Merge {
                pr: pr.clone(),
                head: request.sha.clone(),
                base: ci.base.clone(),
                how,
                approves: false,
            }),
            Err(CompanyError::Refused(why)) => {
                leaves.push(Leaves::Method(why));
                None
            }
            Err(why) => return Err(why),
        };
        // GitHub starts no run for a head in conflict, so a check that is missing there does not come.
        let comes = standing.merge.status != MergeStatus::Dirty;
        if comes
            && !ci.passes_the_rules()
            && (matches!(
                ci.required_checks(),
                RequiredChecks::Untested(_) | RequiredChecks::Running(_)
            ) || !ci.running.is_empty()
                || matches!(ci.state, Some(RollupState::Pending | RollupState::Expected)))
        {
            leaves.push(Leaves::Running);
        }
        let only_settings = self.only_settings(check, pr, state);
        if !only_settings
            && (ci.required.is_empty()
                || matches!(ci.required_checks(), RequiredChecks::Absent(_)))
        {
            leaves.push(Leaves::Unchecked);
        }
        if ci.cross {
            leaves.push(Leaves::Fork);
        }
        let files = state.files(github)?.unwrap_or_default();
        leaves.extend(Leaves::asks(&pr.repo, files));
        let files: Vec<Changed<'_>> = files.iter().map(Changed::from).collect();
        let table = &self.config.approvals.merge;
        let spared = |job: &str| table.spares(&pr.repo, job, &files);
        let is_watched = |row: &MainRow| row.repo == pr.repo && !row.workflows.is_empty();
        let red = match mains.iter().any(is_watched) || ci.required.is_empty() {
            true => Leaves::red(github, ahead, (&pr.repo, mains), spared)?,
            false => Leaves::red_checks(github, ahead, (&pr.repo, ci), spared)?,
        };
        let waits = Leaves::stops_merges(&pr.repo, mains);
        for why in red {
            // Where no job tests a request, none tests the branch.
            let untested = only_settings && matches!(why, Leaves::Unwatched(_));
            if !untested && (waits || !why.is_passed_by(github, (&pr.repo, ci))?) {
                leaves.push(why);
            }
        }
        let listing = self.store.as_ref().tasks()?;
        let tags = listing
            .task_of(&pr.into())
            .and_then(|task| task.tags.get(pr));
        let tags = tags.map(Vec::as_slice).unwrap_or_default();
        let by_hand = table.by_hand(&pr.repo, &files, tags.iter().map(String::as_str));
        leaves.extend(by_hand.map(Leaves::ByHand));
        leaves.extend(Leaves::touched(&github.touched(pr)?, &request.sha));
        Ok((leaves, merge))
    }

    /// What the requests `after`, which merge before `pr`, still keep it waiting for.
    fn after(
        github: &impl GitHub,
        lines: &impl MergeLines,
        pr: &PullRequestRef,
        after: &[PullRequestRef],
    ) -> Result<Vec<Leaves>, CompanyError> {
        if after.is_empty() {
            return Ok(Vec::new());
        }
        let states = github.pr_states(after)?.whole()?;
        let mut leaves = Vec::new();
        for other in after {
            let unread = || {
                Refusal::new(format!("GitHub shows no {other}, which {pr} merges after."))
            };
            leaves.extend(match states.get(other).ok_or_else(unread)? {
                PrState::Merged => None,
                PrState::Closed => Some(Leaves::Closed(other.clone())),
                PrState::Open if Self::waits_for(lines, other, pr)? => {
                    Some(Leaves::Circle(other.clone()))
                }
                PrState::Open => Some(Leaves::After(other.clone())),
            });
        }
        Ok(leaves)
    }

    /// Whether `other` merges after `pr` by the merge lines, itself or through those it merges after.
    fn waits_for(
        lines: &impl MergeLines,
        other: &PullRequestRef,
        pr: &PullRequestRef,
    ) -> Result<bool, Refusal> {
        let mut left = slice::from_ref(other).to_vec();
        let mut seen = BTreeSet::new();
        while let Some(next) = left.pop() {
            if next == *pr {
                return Ok(true);
            }
            if seen.insert(next.clone()) {
                let words = lines
                    .last(&next)?
                    .into_iter()
                    .filter_map(|line| line.by_itself);
                left.extend(words.flat_map(|word| word.after));
            }
        }
        Ok(false)
    }
}
