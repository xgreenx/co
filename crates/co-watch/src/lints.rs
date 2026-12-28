//! The lints at the head of a request, in any repository: they read the files that the request
//! changes from the daemon's copy, wherever they lie, and starts none of their code.

mod contracts;
mod tried;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    iter,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
    time::Duration,
};

use co_callers::{
    Asked,
    Brought,
    Files,
    Shelf,
};
use co_core::{
    Build,
    PullRequestRef,
    Refusal,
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
    Edited,
    Find,
    Lint,
    LintMode,
    LintRules,
    Linted,
    LintsError,
    ReadError,
    Reader,
    Tree,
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
    authors::Authors as _,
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

pub use self::{
    contracts::{
        Contracts,
        Given,
        NoClone,
        Trunk,
    },
    tried::TriedGuards,
};

/// How often the heads of the open requests are compared with those that were read: that asks nobody anything.
const EVERY: Duration = Duration::from_secs(60);
/// What is said of the compiler's lints while a head waits for its build.
const NOT_YET: &str = "the compiler's lints have not looked yet: the head waits for its build, which takes a minute or two";
/// What is said of them while the head of a stranger's request waits for its build.
const LAST: &str = "the compiler's lints have not looked yet: a head from outside is built once nothing of ours waits, and a draft's once it is ready";
/// What is said of them where a head waits for a build that no pass makes.
const NOBODY: &str = "no open task links the request, or it is a stranger's, so its head has no build that they wait for";
/// The most bytes of code that are read at once, of a change or of a repository: they are held in memory several times.
const MOST: u64 = 64 * 1024 * 1024;

/// How many files are named that the compiler did not read.
const NAMED: usize = 5;

/// That the compiler did not read `files`, before the change or after it.
fn not_read(files: &[String]) -> String {
    let named: Vec<String> = files
        .iter()
        .take(NAMED)
        .map(|file| format!("`{file}`"))
        .collect();
    let more = match files.len().saturating_sub(NAMED) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    format!(
        "the compiler's lints say nothing of {}{more}: the compiler does not read it before the change or after it",
        named.join(", ")
    )
}

/// Reads what a request adds.
#[derive(Clone)]
pub struct Linter {
    /// The daemon's copies in which commits are compared.
    pub copies: Arc<Copies>,
    /// Parses them: a text can end the process that does.
    pub reader: Reader,
    /// The folder below which the indexes of who calls whom are kept.
    pub state: PathBuf,
    /// The settings, which say what each lint does.
    pub build: Build,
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
    /// The settings do not read.
    #[error(transparent)]
    Rules(#[from] LintsError),
}

/// What an index tells of a change, as the lints' own finds.
pub trait ByIndex {
    /// Adds that `lint` looked at the whole change, and what it `finds`.
    fn by_index(
        &mut self,
        lint: &Lint,
        finds: impl IntoIterator<Item = co_callers::Find>,
    );
}

impl ByIndex for Linted {
    fn by_index(
        &mut self,
        lint: &Lint,
        finds: impl IntoIterator<Item = co_callers::Find>,
    ) {
        let finds = finds.into_iter().map(|one| {
            let find = Find {
                line: one.line as usize,
                key: one.key,
                says: one.says,
            };
            (one.file, find)
        });
        self.over_change(lint, finds);
    }
}

impl Linter {
    /// What the lints say of the change of `repo` from where `head` left `base`, which has its build by `built`.
    pub fn linted(
        &self,
        repo: &Repo,
        (base, head): (&Sha, &Sha),
        built: HeadBuild,
    ) -> Result<Linted, LintError> {
        let rules = LintRules::of(&self.build)?;
        self.copies
            .reading(repo, (base, head), |clone, start, compare| {
                let sides = compare.files.iter().map(|file| {
                    let path = file.filename.as_str();
                    (file.previous_filename.as_deref().unwrap_or(path), path)
                });
                let mut linted =
                    Linter::read((&rules, &self.reader), clone, (start, head), sides)?;
                let touched: BTreeSet<&str> = compare
                    .files
                    .iter()
                    .map(|file| file.filename.as_str())
                    .collect();
                let asked = Asked {
                    clone,
                    base: start.clone(),
                    head: head.clone(),
                };
                let shelf = Shelf::of(&self.state, repo);
                Linter::by_compiler(
                    (&shelf, &rules, built),
                    &asked,
                    &touched,
                    &mut linted,
                );
                Ok(linted)
            })?
    }

    /// Adds to `linted` what `asked`, a change to the files `touched`, brings by the lints of `rules` that a compiler reads files for: the
    /// indexes on `shelf` tell. While its head waits for its build they have not looked; one that will never have an index, or
    /// has none and is not built, holds nothing up. A change of files that no compiler reads brings nothing.
    pub fn by_compiler(
        (shelf, rules, built): (&Shelf, &LintRules, HeadBuild),
        asked: &Asked<'_>,
        touched: &BTreeSet<&str>,
        linted: &mut Linted,
    ) {
        let reads = |lint: &Lint| touched.iter().any(|path| lint.reads_compiled(path));
        if !rules.compiled().any(reads) {
            return;
        }
        let brought = match shelf.brings(asked, touched, &System::default()) {
            Ok(Brought::NotYet(None)) if built == HeadBuild::Never => {
                Ok(Brought::Never(NOBODY.to_owned()))
            }
            brought => brought,
        };
        let finds = match brought {
            Ok(Brought::Looked { finds, unread }) => {
                if !unread.is_empty() {
                    linted.unread.push(not_read(&unread));
                }
                finds
            }
            Ok(Brought::NotYet(why)) => {
                // One of them may have looked at the files of another language.
                for lint in rules.compiled() {
                    linted.read.remove(lint.name);
                }
                linted.waits = true;
                let refuses = |lint: &Lint| {
                    rules.mode(lint.name) == LintMode::Refuse && reads(lint)
                };
                linted.unbuilt = why.is_none() && rules.compiled().any(refuses);
                linted.unread.push(why.map_or_else(
                    || {
                        (if built == HeadBuild::Last {
                            LAST
                        } else {
                            NOT_YET
                        })
                        .to_owned()
                    },
                    |why| format!("the compiler's lints have not looked yet: {why}"),
                ));
                return;
            }
            Ok(Brought::Never(why)) => {
                for lint in rules.compiled() {
                    linted.over_change(lint, iter::empty());
                }
                linted
                    .unread
                    .push(format!("the compiler's lints did not look: {why}"));
                return;
            }
            Err(error) => {
                linted.unread.push(format!("the compiler's lints: {error}"));
                return;
            }
        };
        for lint in rules.compiled() {
            let own = finds.iter().filter(|find| find.lint == lint.name);
            linted.by_index(lint, own.cloned());
        }
    }

    /// What the lints say of the change of `repo` in `clone` from `start` to `head`, by `sides`: the path of each changed
    /// file before and after. Files that no lint reads are passed over, and `rules` tell which run. Those of the whole
    /// repository are read where a lint runs that compares the change with them. A lint whose repository is too large, or whose
    /// comparison runs past its time, counts as one that looked: no approve waits for it, and nobody hears it again at the next ask of the same head.
    pub fn read<'p>(
        (rules, reader): (&LintRules, &Reader),
        clone: &Path,
        (start, head): (&Sha, &Sha),
        sides: impl IntoIterator<Item = (&'p str, &'p str)>,
    ) -> Result<Linted, LintError> {
        let sides: Vec<(&str, &str)> = sides
            .into_iter()
            .filter(|(_, new)| rules.read(new))
            .collect();
        let runner = System::default();
        let files = |commit| Files {
            clone,
            commit,
            runner: &runner,
        };
        let stood = files(start).sizes(sides.iter().map(|(old, _)| *old))?;
        let stands = files(head).sizes(sides.iter().map(|(_, new)| *new))?;
        let total: u64 = stood.values().chain(stands.values()).sum();
        if total > MOST {
            let mut linted = Linted::default();
            linted.unread.push(format!(
                "the change was not read: its files have {total} bytes, and at most {MOST} are read"
            ));
            return Ok(linted);
        }
        let is_long = |size: Option<&u64>| size.is_some_and(|size| *size > Tree::LONGEST);
        let (long, sides): (Vec<_>, Vec<_>) = sides
            .into_iter()
            .partition(|(old, new)| is_long(stood.get(old)) || is_long(stands.get(new)));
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
        let mut linted = reader.added(&edited, rules.by_text())?.linted();
        linted.unread.extend(long.iter().map(|(_, path)| {
            format!("{path} was not read: it has over {} bytes", Tree::LONGEST)
        }));
        let paths: Vec<&str> = edited.iter().map(|file| file.path).collect();
        let over_tree = rules.over_tree(&paths);
        if over_tree.lints.is_empty() {
            return Ok(linted);
        }
        let paths = files(head).paths()?;
        let mut sizes = files(head).sizes(
            paths
                .iter()
                .map(String::as_str)
                .filter(|path| Tree::reads(path)),
        )?;
        sizes.retain(|_, size| *size <= Tree::LONGEST);
        let total: u64 = sizes.values().sum();
        if total > MOST {
            linted.unread.push(format!(
                "the repository was not compared with the change: its code has {total} bytes, and at most {MOST} are read"
            ));
            linted.read.extend(over_tree.lints);
            return Ok(linted);
        }
        let tree = files(head).texts(sizes.into_keys())?;
        match reader.over_tree(&over_tree, &edited, tree) {
            Ok(finds) => {
                linted.finds.extend(finds);
                linted.read.extend(over_tree.lints);
            }
            Err(why) => {
                if matches!(why, ReadError::Run(RunError::Timeout { .. })) {
                    linted.read.extend(over_tree.lints);
                }
                let why =
                    format!("the repository was not compared with the change: {why}");
                linted.unread.push(why);
            }
        }
        Ok(linted)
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
    /// The request; none from a version that did not name it.
    #[serde(default)]
    pub pr: Option<PullRequestRef>,
}

impl LintAsk {
    /// That of `pr`; none where its base was not read, and for a stranger's, whose text is not parsed.
    pub fn of(pr: &PullRequest) -> Option<LintAsk> {
        let base = pr.base_sha.clone().filter(|_| !pr.outside())?;
        Some(LintAsk {
            repo: pr.reference.repo.clone(),
            base,
            head: pr.head_sha.clone(),
            pr: Some(pr.reference.clone()),
        })
    }
}

/// `pr.lints`: what the lints say of the change between two commits.
pub struct LintRoute;

impl Route for LintRoute {
    const NAME: &'static str = "pr.lints";
    type Ask = LintAsk;
    type Answer = Linted;
    const WRITES: bool = false;
}

/// When a head without an index is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadBuild {
    /// Within minutes: it is one of ours.
    Soon,
    /// Once nothing of ours waits: a stranger wrote it.
    Last,
    /// Never, as far as whoever asks waits for it.
    Never,
}

/// Answers [`LintRoute`].
pub struct LintsServed {
    /// Reads the change.
    pub linter: Linter,
    /// Tells the requests under review, whose heads are built.
    pub reviewed: Arc<dyn Reviewed>,
}

impl LintsServed {
    /// When the head of `pr` is built: soon where it is under review and no stranger's. While that is not known it may be.
    fn builds(&self, pr: &PullRequestRef) -> HeadBuild {
        let open = self.reviewed.under_review(&pr.repo);
        match open.is_none_or(|open| open.iter().any(|one| one.pr == *pr && one.ours)) {
            true => HeadBuild::Soon,
            false => HeadBuild::Never,
        }
    }
}

impl Serves for LintsServed {
    type Route = LintRoute;
    type Error = LintError;

    fn serve(&self, ask: LintAsk) -> Result<Linted, LintError> {
        let built = ask
            .pr
            .as_ref()
            .map_or(HeadBuild::Soon, |pr| self.builds(pr));
        self.linter.linted(&ask.repo, (&ask.base, &ask.head), built)
    }
}

/// The duty: the author of a request that is ready hears what a later push adds that the lints refuse.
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
            .filter(|request| request.ours && !request.draft)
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
        let rules = LintRules::of(&self.linter.build).map_err(Refusal::of)?;
        let authors = self.staff.authors()?;
        let mut tells = Vec::new();
        for request in due {
            let Some(tips) = tips.get(&request.pr) else {
                self.unread = true;
                continue;
            };
            let linted = self.linter.linted(
                &request.pr.repo,
                (&tips.base.tip, &request.head),
                HeadBuild::Soon,
            );
            let linted = match linted {
                Ok(linted) if !linted.waits => linted,
                Ok(_) => {
                    self.unread = true;
                    continue;
                }
                Err(error) => {
                    tracing::warn!(pr = %request.pr, %error, "lints: the head was not read");
                    self.unread = true;
                    continue;
                }
            };
            if let Some(refused) = linted.refused(&rules) {
                let text = format!(
                    "**{} has places that the lints refuse**, at {}:\n{refused}",
                    request.pr, request.head
                );
                let author = authors.get(&request.pr);
                tells.extend(
                    author.map(|author| Tell::ask(author.clone(), text, Wake::Now)),
                );
            }
            told.0.insert(request.pr.to_string(), request.head);
        }
        Ok(tells)
    }
}
