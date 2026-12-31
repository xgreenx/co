//! The duty that has the new guards of a contract tried, once for each request of ours that is ready and adds one. The
//! run waits behind every other one of the build server, and its end tells the author which guard no test holds.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::Path,
    sync::Arc,
    time::Duration,
};

use co_callers::{
    Shelf,
    Switched,
};
use co_core::{
    ChangeName,
    Clock as _,
    PrState,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    System,
    SystemClock,
    TaskId,
};
use co_github::{
    Answers,
    GitHub,
    github::{
        login::Login,
        pull_request::Head,
    },
};
use co_lints::LintRules;
use co_messages::members::KeptStaff;
use co_run::{
    Lanes,
    Runs,
    What,
};
use co_watch::{
    authors::Authors as _,
    callersindex::{
        Reviewed,
        UnderReview,
    },
    duty::{
        Duty,
        PassError,
        Tell,
    },
    lints::{
        Contracts,
        LintAsk,
        Linter,
        Whose,
    },
    recorded::Adds,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::cmd::{
    lints::guards::{
        BACK,
        TriesGuards as _,
    },
    run::stopped::Stopped,
};

/// How often it looks for a request whose guards were not tried yet. Nobody waits for the run.
const EVERY: Duration = Duration::from_secs(300);

/// The duty over the guards that the requests add.
pub struct GuardRuns<G> {
    /// Tells of a request whose it is and where it stands.
    pub github: Arc<G>,
    /// The daemon's copies and indexes, and the settings.
    pub linter: Linter,
    /// Tells the requests under review.
    pub reviewed: Arc<dyn Reviewed>,
    /// The tasks, which name the authors, and the owner's stop.
    pub staff: Arc<KeptStaff>,
    /// The queue.
    pub runs: Runs,
    /// Adds to it.
    pub adds: Arc<dyn Adds>,
}

/// By its link, what a look at the guards of each open request gave.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardRunsTold(pub BTreeMap<String, Looked>);

/// What a look at the guards of a request gave.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Looked {
    /// A run was added, or its repository's runs never leave this machine: no other look follows.
    Over,
    /// Nothing of this head is tried where it goes into this branch: it adds no guard, or not all of it is ours, or it is
    /// not the default branch. Another head, or another branch, is looked at anew.
    Nothing {
        /// The commit.
        head: Sha,
        /// The branch it goes into.
        base: String,
    },
}

/// A request as GitHub told of it in one answer, and its author.
struct Ready {
    change: LintAsk,
    /// By the name on the staff.
    author: String,
    /// The task that links it.
    task: TaskId,
    /// What it gives where it adds no guard.
    nothing: Looked,
}

impl<G: GitHub> GuardRuns<G> {
    /// The indexes of `repo`.
    fn shelf(&self, repo: &Repo) -> Shelf {
        Shelf::of(&self.linter.state, repo)
    }

    /// Whether a request is open and ready, was opened by the company, and stands on a branch that only the repository's people
    /// push to.
    fn is_ours(head: &Head) -> bool {
        head.state == PrState::Open
            && !head.draft
            && !head.fork
            && head.author.opened_by_us()
    }

    /// Whether GitHub names one of ours as the author of each commit of `pr`, whose last one is `head`. It finds the account by
    /// the address in the commit, so that this stands beside [`GuardRuns::is_ours`] and never alone. None where GitHub did
    /// not tell it, or told of another head.
    fn is_all_ours(&self, pr: &PullRequestRef, head: &Sha) -> Option<bool> {
        let commits = match self.github.touched(pr) {
            Ok(touched) => touched.commits,
            Err(error) => {
                tracing::warn!(%pr, %error, "guard-runs: its commits were not read");
                return None;
            }
        };
        let is_ours = |by: &Login| by.opened_by_us();
        commits.iter().any(|commit| commit.sha == *head).then(|| {
            commits
                .iter()
                .all(|commit| commit.by.as_ref().is_some_and(is_ours))
        })
    }

    /// The default branch of `repo`; none where GitHub does not tell it.
    fn trunk(&self, repo: &Repo) -> Option<String> {
        let trunk = self.github.repo_default_branch(repo);
        trunk
            .inspect_err(
                |error| tracing::warn!(%repo, %error, "guard-runs: its default branch was not read"),
            )
            .ok()
    }

    /// Those of `due` whose guards may be tried; `told` keeps each whose head never may.
    fn ready(
        &self,
        due: &[PullRequestRef],
        told: &mut GuardRunsTold,
    ) -> Result<Vec<Ready>, PassError> {
        // Without an author there is nothing to ask GitHub: a task may link the request later.
        let authors = self.staff.authors()?;
        let names = self.staff.members()?.directory;
        let named = |pr: &PullRequestRef| {
            let author = authors.get(&ChangeName::from(pr.clone()))?;
            Some((names.names.get(&author.session)?, &author.task))
        };
        let due: Vec<PullRequestRef> = due
            .iter()
            .filter(|pr| named(pr).is_some())
            .cloned()
            .collect();
        if due.is_empty() {
            return Ok(Vec::new());
        }
        let due = due.as_slice();
        let (heads, _) = Answers::past_limit(self.github.heads(due), due)?.apart();
        let ours = due
            .iter()
            .filter(|pr| heads.get(pr).is_some_and(Self::is_ours));
        let ours: Vec<PullRequestRef> = ours.cloned().collect();
        if ours.is_empty() {
            return Ok(Vec::new());
        }
        let (tips, _) = Answers::past_limit(self.github.tips(&ours), &ours)?.apart();
        let mut trunks: BTreeMap<Repo, Option<String>> = BTreeMap::new();
        let mut ready = Vec::new();
        for pr in ours {
            let (Some(head), Some(tips)) = (heads.get(&pr), tips.get(&pr)) else {
                continue;
            };
            // Of a head pushed between the two answers nothing is known yet.
            let (Some((author, task)), true) = (named(&pr), tips.head == head.sha) else {
                continue;
            };
            let trunk = trunks
                .entry(pr.repo.clone())
                .or_insert_with(|| self.trunk(&pr.repo));
            let Some(trunk) = trunk else { continue };
            let nothing = Looked::Nothing {
                head: head.sha.clone(),
                base: tips.base.branch.clone(),
            };
            let may_be_tried = match *trunk == tips.base.branch {
                true => self.is_all_ours(&pr, &head.sha),
                false => Some(false),
            };
            match may_be_tried {
                Some(true) => {}
                Some(false) => {
                    told.0.insert(pr.to_string(), nothing);
                    continue;
                }
                None => continue,
            }
            ready.push(Ready {
                change: LintAsk {
                    repo: pr.repo.clone(),
                    base: tips.base.tip.clone(),
                    head: head.sha.clone(),
                    pr: Some(pr),
                },
                author: author.clone(),
                task: task.clone(),
                nothing,
            });
        }
        Ok(ready)
    }

    /// Adds the runs over the guards of `request`; none where they are looked at again later, since the compiler may still
    /// read a side or the owner's stop holds the author's work.
    fn tries(
        &self,
        request: &Ready,
        rules: &LintRules,
    ) -> Result<Option<Looked>, Refusal> {
        let change = &request.change;
        let looked = self.linter.copies.reading(
            &change.repo,
            (&change.base, &change.head),
            |clone, _, _| {
                let contracts = Contracts {
                    folder: clone,
                    whose: Whose::ByGitHub,
                    shelf: &self.shelf(&change.repo),
                    runner: &System::default(),
                };
                let Some(given) = contracts.given(change, rules).map_err(Refusal::of)?
                else {
                    return Ok(Some(request.nothing.clone()));
                };
                if let Some(why) = &given.unread {
                    tracing::info!(pr = ?change.pr, why, "guard-runs: no guard is tried");
                }
                if given.waits {
                    return Ok(None);
                }
                let mut looked = request.nothing.clone();
                for project in &given.switched {
                    if !project.reads_word.is_empty() {
                        continue;
                    }
                    if !self.tries_in(clone, request, project)? {
                        return Ok(None);
                    }
                    looked = Looked::Over;
                }
                Ok(Some(looked))
            },
        );
        looked.map_err(Refusal::of)?
    }

    /// Adds the run over the guards of `project` in `clone`, unless one was added before, whatever became of it.
    fn tries_in(
        &self,
        clone: &Path,
        request: &Ready,
        project: &Switched,
    ) -> Result<bool, Refusal> {
        let change = &request.change;
        let in_turn = project.in_turn(&System::default(), clone, &change.head)?;
        let now = SystemClock.now();
        let runs = self.runs.added_since((now - BACK).into())?;
        if runs.iter().any(|run| project.is_tried_by(run, &in_turn.1)) {
            return Ok(true);
        }
        let what = What {
            task: Some(request.task.clone()),
            ..project.run(request.author.clone(), change, clone, in_turn)
        };
        if !Lanes::of(&self.linter.build)?.leaves(&what) {
            return Ok(true);
        }
        if let Some(why) = Stopped::why_for(self.staff.store(), &what.owner, &what)? {
            tracing::info!(pr = ?change.pr, why, "guard-runs: the run waits");
            return Ok(false);
        }
        let id = self.adds.add(what, now).map_err(Refusal::of)?;
        tracing::info!(pr = ?change.pr, id, "guard-runs: the new guards are tried");
        Ok(true)
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for GuardRuns<G> {
    const NAME: &'static str = "guard-runs";
    const EVERY: Duration = EVERY;
    /// It tells nobody.
    const WAITS: bool = false;
    type Told = GuardRunsTold;
    type Error = PassError;

    /// A request that can't be read, or a repository whose requests are not known yet, keeps none of the others back: it is
    /// looked at again at a later pass.
    fn pass(
        &mut self,
        told: &mut GuardRunsTold,
        _: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let repos = self.reviewed.repositories();
        if repos.is_empty() {
            return Ok(Vec::new());
        }
        let mut open: Vec<UnderReview> = Vec::new();
        let mut unknown = BTreeSet::new();
        for repo in repos {
            match self.reviewed.under_review(&repo) {
                Some(requests) => open.extend(requests),
                None => {
                    unknown.insert(repo);
                }
            }
        }
        let links: BTreeSet<String> = open
            .iter()
            .map(|request| request.name.to_string())
            .collect();
        told.0.retain(|link, _| {
            let of_unknown = |pr: PullRequestRef| unknown.contains(&pr.repo);
            links.contains(link) || link.parse().is_ok_and(of_unknown)
        });
        let due = open
            .into_iter()
            .filter(|request| request.ours && !request.draft)
            .filter(|request| match told.0.get(&request.name.to_string()) {
                None => true,
                Some(Looked::Over) => false,
                Some(Looked::Nothing { head, base }) => {
                    *head != request.head || request.base.branch() != Some(base)
                }
            });
        let mut read = Vec::new();
        for request in due {
            match self.shelf(request.name.repo()).change_waits(&request.head) {
                Ok(true) => {}
                Ok(false) => read.extend(request.name.pull_request().cloned()),
                Err(error) => {
                    tracing::warn!(name = %request.name, %error, "guard-runs: its index was not read");
                }
            }
        }
        if read.is_empty() {
            return Ok(Vec::new());
        }
        let rules = LintRules::of(&self.linter.build).map_err(Refusal::of)?;
        for request in self.ready(&read, told)? {
            match self.tries(&request, &rules) {
                Ok(Some(looked)) => {
                    let link = request.change.pr.iter().map(PullRequestRef::to_string);
                    told.0.extend(link.map(|link| (link, looked.clone())));
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(pr = ?request.change.pr, %error, "guard-runs: its guards were not tried");
                }
            }
        }
        Ok(Vec::new())
    }
}
