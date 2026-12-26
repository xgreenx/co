//! The lint for free functions at the head of a request, in any repository: it reads the Rust files that the request
//! changes from the daemon's copy, wherever they lie, and starts none of their code.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::Arc,
    time::Duration,
};

use co_callers::Files;
use co_core::{
    PullRequestRef,
    Repo,
    RunError,
    Sha,
    System,
    daemon::{
        Route,
        Serves,
    },
};
use co_github::{
    Answers,
    Copies,
    GitHub,
    GitHubError,
    github::pull_request::PullRequest,
};
use co_lints::{
    Added,
    Edited,
    ReadError,
    Reader,
};
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    callersindex::{
        Reviewed,
        UnderReview,
    },
    duty::{
        Duty,
        PassError,
        RETRY,
        Tell,
    },
};

/// How often the heads of the open requests are compared with those that were read: that asks nobody anything.
const EVERY: Duration = Duration::from_secs(60);
/// How a Rust file's name ends.
const RUST: &str = ".rs";

/// Reads what a request adds.
#[derive(Clone)]
pub struct Linter {
    /// The daemon's copies in which commits are compared.
    pub copies: Arc<Copies>,
    /// Parses them: a text can end the process that does.
    pub reader: Reader,
}

/// Why nothing is said of a request.
#[derive(Debug, Error)]
pub enum LintError {
    /// The copy lacks a commit, or its fetch failed.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// git did not give the files.
    #[error(transparent)]
    Run(#[from] RunError),
    /// The files were not parsed.
    #[error(transparent)]
    Read(#[from] ReadError),
}

impl Linter {
    /// The free functions that `head` adds to `repo` since it left `base`.
    pub fn added(&self, repo: &Repo, base: &Sha, head: &Sha) -> Result<Added, LintError> {
        self.copies
            .reading(repo, (base, head), |clone, start, compare| {
                let sides = compare.files.iter().map(|file| {
                    let path = file.filename.as_str();
                    (file.previous_filename.as_deref().unwrap_or(path), path)
                });
                Linter::read(&self.reader, clone, (start, head), sides)
            })?
    }

    /// The free functions that `head` adds in `clone` since `start`, by `sides`: the path of each changed file before
    /// and after. Files that are not Rust are passed over.
    pub fn read<'p>(
        reader: &Reader,
        clone: &Path,
        (start, head): (&Sha, &Sha),
        sides: impl IntoIterator<Item = (&'p str, &'p str)>,
    ) -> Result<Added, LintError> {
        let sides: Vec<(&str, &str)> = sides
            .into_iter()
            .filter(|(_, new)| new.ends_with(RUST))
            .collect();
        let runner = System::default();
        let files = |commit| Files {
            clone,
            commit,
            runner: &runner,
        };
        let before = files(start).texts(sides.iter().map(|(old, _)| *old))?;
        let after = files(head).texts(sides.iter().map(|(_, new)| *new))?;
        let edited: Vec<Edited<'_>> = sides
            .iter()
            .map(|(old, new)| Edited {
                path: new,
                before: before.get(*old).map(String::as_str),
                after: after.get(*new).map(String::as_str),
            })
            .collect();
        Ok(reader.added(&edited)?)
    }
}

/// The two commits between which a request stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintAsk {
    /// The repository.
    pub repo: Repo,
    /// A commit of the base.
    pub base: Sha,
    /// The request's head.
    pub head: Sha,
}

impl LintAsk {
    /// That of `pr`; none where its base was not read, and for a stranger's, whose text is not parsed.
    pub fn of(pr: &PullRequest) -> Option<LintAsk> {
        let base = pr.base_sha.clone().filter(|_| !pr.outside())?;
        Some(LintAsk {
            repo: pr.reference.repo.clone(),
            base,
            head: pr.head_sha.clone(),
        })
    }
}

/// What the lint says of a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Linted {
    /// Whether it adds a function that belongs on a type.
    pub refused: bool,
    /// Each such function with its place, and each file that did not read, a line each.
    pub says: String,
}

/// `pr.lint`: what the lint says of the change between two commits; none where it says nothing.
pub struct LintRoute;

impl Route for LintRoute {
    const NAME: &'static str = "pr.lint";
    type Ask = LintAsk;
    type Answer = Option<Linted>;
    const WRITES: bool = false;
}

impl Serves for Linter {
    type Route = LintRoute;
    type Error = LintError;

    fn serve(&self, ask: LintAsk) -> Result<Option<Linted>, LintError> {
        let added = self.added(&ask.repo, &ask.base, &ask.head)?;
        let says = added.to_string();
        Ok((!says.is_empty()).then_some(Linted {
            refused: !added.new.is_empty(),
            says,
        }))
    }
}

/// The duty: the author of a request that is ready hears what a later push adds.
pub struct Lints<G> {
    /// Tells the base's commit of a request.
    pub github: Arc<G>,
    /// Reads the change.
    pub linter: Linter,
    /// Tells the requests under review.
    pub reviewed: Arc<dyn Reviewed>,
    /// The tasks, which name the authors.
    pub staff: Arc<KeptStaff>,
    /// Whether a head stayed unread at the last pass.
    pub unread: bool,
}

/// The head at which each open request was read last, by its link.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintsTold(pub BTreeMap<String, Sha>);

impl<G: GitHub + Send + Sync + 'static> Lints<G> {
    /// What the author of `request` hears of it; none where it adds nothing, or no open task links it.
    fn tell(
        &self,
        request: &UnderReview,
        added: &Added,
    ) -> Result<Option<Tell>, PassError> {
        if added.new.is_empty() {
            return Ok(None);
        }
        let author = self.staff.read(|index, _| {
            let task = index
                .open()
                .find(|task| task.prs.contains_key(&request.pr))?;
            Some(task.member_id(task.prs.get(&request.pr)?).to_owned())
        })?;
        let text = format!(
            "**{} adds free functions that belong on a type**, at {}:\n{added}",
            request.pr, request.head
        );
        Ok(author.map(|author| Tell::ask(author, text, Wake::Now)))
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Lints<G> {
    const NAME: &'static str = "lints";
    const EVERY: Duration = EVERY;
    const PAUSE: Duration = EVERY;
    type Told = LintsTold;
    type Error = PassError;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.unread.then(|| now + RETRY)
    }

    /// A head that can't be read keeps none of the others back, and is read at a later pass. A stranger's is not read, as
    /// for [`LintAsk::of`].
    fn pass(
        &mut self,
        told: &mut LintsTold,
        _: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        self.unread = false;
        let repos = self.reviewed.repositories();
        let known: Option<Vec<Vec<UnderReview>>> = repos
            .iter()
            .map(|repo| self.reviewed.under_review(repo))
            .collect();
        let Some(open) = known.filter(|_| !repos.is_empty()) else {
            return Ok(Vec::new());
        };
        let mut due: Vec<UnderReview> = open
            .into_iter()
            .flatten()
            .filter(|request| request.ours)
            .collect();
        let links: Vec<String> =
            due.iter().map(|request| request.pr.to_string()).collect();
        told.0.retain(|link, _| links.contains(link));
        due.retain(|request| told.0.get(&request.pr.to_string()) != Some(&request.head));
        if due.is_empty() {
            return Ok(Vec::new());
        }
        let prs: Vec<PullRequestRef> =
            due.iter().map(|request| request.pr.clone()).collect();
        let (tips, _) = Answers::past_limit(self.github.tips(&prs), &prs)?.apart();
        let mut tells = Vec::new();
        for request in due {
            let Some(tips) = tips.get(&request.pr) else {
                self.unread = true;
                continue;
            };
            match self
                .linter
                .added(&request.pr.repo, &tips.base.tip, &request.head)
            {
                Ok(added) => {
                    tells.extend(self.tell(&request, &added)?);
                    told.0.insert(request.pr.to_string(), request.head);
                }
                Err(error) => {
                    tracing::warn!(pr = %request.pr, %error, "lints: the head was not read");
                    self.unread = true;
                }
            }
        }
        Ok(tells)
    }
}
