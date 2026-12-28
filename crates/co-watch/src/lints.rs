//! The lints at the head of a request, in any repository: they read the files that the request
//! changes from the daemon's copy, wherever they lie, and starts none of their code.

mod contracts;
mod looks;
mod tried;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
    time::{
        Duration,
        Instant,
    },
};

use co_callers::{
    Asked,
    Brought,
    Files,
    IN_LOOP,
    NOT_KNOWN,
    Shelf,
    ShelfError,
};
use co_core::{
    Build,
    PullRequestRef,
    Refusal,
    Repo,
    RunError,
    Sha,
    System,
    UnreadFiles,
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
    github::pull_request::{
        Compare,
        PullRequest,
    },
};
use co_lints::{
    Edited,
    Find,
    Gap,
    Lint,
    LintMode,
    LintRules,
    Linted,
    LintsError,
    OverTree,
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
    guests::{
        FromOutside as _,
        Guests,
        NoReader,
    },
    mergelooks::HearsLints,
    offers::OfferNews,
};

pub use self::{
    contracts::{
        Contracts,
        Given,
        NoClone,
        Whose,
    },
    looks::{
        HeadLooks,
        LintStopsRoute,
        StopsAsk,
    },
    tried::TriedGuards,
};
use looks::{
    Builds,
    Said,
};

/// A package of which nobody knows whether it asks a network or a database, where a loop calls it.
struct NotKnown<'f>(&'f co_callers::Find);

impl<'f> NotKnown<'f> {
    /// Those of `finds`, each package once, by the first place that calls it.
    fn among(finds: &'f [co_callers::Find]) -> impl Iterator<Item = NotKnown<'f>> {
        let mut told = BTreeSet::new();
        let unknown = finds.iter().filter(|find| find.lint == NOT_KNOWN);
        unknown
            .filter(move |find| told.insert(&find.key))
            .map(NotKnown)
    }
}

impl fmt::Display for NotKnown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let co_callers::Find {
            file, line, says, ..
        } = self.0;
        write!(
            f,
            "{file}:{line}: a loop calls {says} for each item, and it is not known whether that asks a network or a \
             database; a `[[package]]` row in callers.toml says so"
        )
    }
}

/// How often the heads of the open requests are compared with those that were read: where nothing new came, that asks
/// nobody anything.
const EVERY: Duration = Duration::from_secs(60);
/// What is said of the compiler's lints while a head waits for its build.
const NOT_YET: &str = "the compiler's lints have not looked yet: the head waits for its build, which takes a minute or two";
/// What is said of them while the head of a stranger's request waits for its build.
const LAST: &str = "the compiler's lints have not looked yet: a head from outside is built once nothing of ours waits, and a draft's after those that are ready";
/// The same of a change of a clone that is built now.
const POINTED: &str = "the compiler's lints have not looked yet: the daemon builds the change now, which takes minutes";
/// What is said of them where a head waits for a build that no pass makes.
const NOBODY: &str =
    "no open task links the request, so its head has no build that they wait for";
/// What is said of the guards of the contracts that a request changes which is not known to be ours.
const NO_TESTS: &str = "the guards of the contracts: not checked, since tests run without them only where a request is known to be ours, which one that was linked just now is not yet";
/// What is said of a request while nobody read which are open in its repository.
const UNKNOWN: &str = "which requests are open in its repository is not read yet";
/// What is said of the other lints for a change of a clone.
const NOT_PARSED: &str = "a clone's texts are not parsed, since nobody knows who wrote them: the lints read those of a request, `co callers lints <its link>`";
/// What is said there of the guards of its contracts.
const NO_GUARDS: &str = "the guards of the contracts: not checked, since they are tried for a request of ours alone";
/// What is said of them for a change that no pull request shows.
const UNSHOWN: &str = "the compiler's lints look at the commits of pull requests alone";
/// The most bytes of code that are read at once, of a change or of a repository: they are held in memory several times.
const MOST: u64 = 64 * 1024 * 1024;

/// What is said of a changed file that the compiler did not read, where the change is not why.
const NOT_READ: &str = "the compiler does not read it before the change or after it";

/// What is said of a changed file that git can't be asked for.
const UNASKED: &str = "its path has a line break in it, or is no text";

/// Reads what a request adds.
#[derive(Clone)]
pub struct Linter {
    /// The daemon's copies in which commits are compared.
    pub copies: Arc<Copies>,
    /// Parses them: a text can end the process that does.
    pub reader: Reader,
    /// Parses those of a request that is not known to be ours.
    pub guests: Arc<Guests>,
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
    /// What the build of a head from outside gave does not read.
    #[error(transparent)]
    Shelf(#[from] ShelfError),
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

/// What no compiler read for them.
trait MissCompiled {
    /// Adds that each lint of `rules` that a compiler reads files for missed those among `files`, for `gap`.
    fn miss_compiled(&mut self, rules: &LintRules, files: &BTreeSet<&str>, gap: &Gap);
}

impl MissCompiled for Linted {
    fn miss_compiled(&mut self, rules: &LintRules, files: &BTreeSet<&str>, gap: &Gap) {
        for lint in rules.compiled() {
            for file in files.iter().filter(|file| lint.reads_compiled(file)) {
                self.miss(lint.name(), file, gap.clone());
            }
        }
    }
}

/// What no reader of texts read for them.
trait MissText {
    /// Adds that each lint of `rules` that reads the text of the file at `path` missed it, for `gap`.
    fn miss_text(&mut self, rules: &LintRules, path: &str, gap: &Gap);

    /// Adds that the lints of `over` did not compare the files at `paths` with the repository, and `why`.
    fn miss_tree(&mut self, over: &OverTree, paths: &[&str], why: String);

    /// Leaves the guards of the contracts among the files `touched` to a look by hand, where that lint of `rules` is on: `why`.
    fn leave_guards(&mut self, rules: &LintRules, touched: &BTreeSet<&str>, why: &str);
}

impl MissText for Linted {
    fn miss_text(&mut self, rules: &LintRules, path: &str, gap: &Gap) {
        for lint in rules.of_text(path) {
            self.miss(lint, path, gap.clone());
        }
    }

    fn miss_tree(&mut self, over: &OverTree, paths: &[&str], why: String) {
        let gap = Gap::Tool(format!(
            "the repository was not compared with the change: {why}"
        ));
        for lint in &over.lints {
            for path in paths.iter().filter(|path| lint.reads_text(path)) {
                self.miss(lint.clone(), path, gap.clone());
            }
        }
    }

    fn leave_guards(&mut self, rules: &LintRules, touched: &BTreeSet<&str>, why: &str) {
        let guard = Lint::UNTESTED_GUARD;
        if rules.mode(guard.name) != LintMode::Off
            && touched.iter().any(|file| guard.reads(file))
        {
            self.by_hand.push(why.to_owned());
        }
    }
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
    /// What the lints say of the change of `repo`, in its request `number` where that is known, from where `head` left `base`,
    /// which has its build by `built`. The texts of one that is not known to be ours are parsed in a fence, and nothing in the
    /// answer to it is more than a name or a sentence. Its guards are not tried.
    pub fn linted(
        &self,
        (repo, number): (&Repo, Option<u64>),
        (base, head): (&Sha, &Sha),
        built: HeadBuild,
    ) -> Result<Linted, LintError> {
        let shelf = Shelf::of(&self.state, repo);
        let shelf = match number {
            Some(number) => shelf.telling(number, head)?,
            None => shelf,
        };
        let rules = LintRules::of(&self.build)?;
        self.copies
            .reading(repo, (base, head), |clone, start, compare| {
                let mut linted = match built.is_ours() {
                    true => Linter::read(
                        (&rules, &self.reader),
                        clone,
                        (start, head),
                        compare.sides(),
                    )?,
                    false => {
                        self.read_fenced(&rules, clone, (start, head), compare.sides())?
                    }
                };
                let touched = compare.sides().map(|(_, path)| path).collect();
                let asked = Asked {
                    clone,
                    base: start.clone(),
                    head: head.clone(),
                };
                Linter::by_compiler(
                    (&shelf, &rules, &built),
                    &asked,
                    &touched,
                    &mut linted,
                );
                if built.is_ours() {
                    return Ok(linted);
                }
                linted.outside = true;
                linted.leave_guards(&rules, &touched, NO_TESTS);
                Ok(linted.cut())
            })?
    }

    /// What they say of that change while nobody reads it, for `gap`: each file that one of them is due at.
    fn unlooked(
        &self,
        repo: &Repo,
        ends: (&Sha, &Sha),
        gap: &Gap,
    ) -> Result<Linted, LintError> {
        let rules = LintRules::of(&self.build)?;
        self.copies.reading(repo, ends, |_, _, compare| {
            let mut linted = Linted {
                outside: true,
                ..Linted::default()
            };
            let touched: BTreeSet<&str> = compare.sides().map(|(_, path)| path).collect();
            for path in &touched {
                linted.miss_text(&rules, path, gap);
            }
            linted.miss_compiled(&rules, &touched, gap);
            Ok(linted.cut())
        })?
    }

    /// The same as [`Linter::read`] of a change by somebody else, whose texts are parsed in a fence. Without one no text is.
    fn read_fenced<'p>(
        &self,
        rules: &LintRules,
        clone: &Path,
        ends: (&Sha, &Sha),
        sides: impl IntoIterator<Item = (&'p str, &'p str)>,
    ) -> Result<Linted, LintError> {
        let sides: Vec<_> = sides
            .into_iter()
            .filter(|(_, new)| rules.read(new))
            .collect();
        if sides.is_empty() {
            return Ok(Linted::default());
        }
        let read = |reader: &Reader| {
            Linter::read((rules, reader), clone, ends, sides.iter().copied())
        };
        self.guests.one(read).unwrap_or_else(|error| {
            let why = "the text of a request from outside is read in a sandbox alone";
            let why = format!("{why}: {error}");
            let gap = match error {
                NoReader::Waits => Gap::NotYet(why),
                NoReader::Fence(_) => Gap::Tool(why),
            };
            let mut linted = Linted::default();
            for (_, path) in &sides {
                linted.miss_text(rules, path, &gap);
            }
            Ok(linted)
        })
    }

    /// What the lints of `rules` say of the change in `clone` from the first of `sides` to the second, which no pull request
    /// shows: those that a compiler reads files for did not look.
    pub fn unshown(
        &self,
        rules: &LintRules,
        clone: &Path,
        sides: (&Sha, &Sha),
    ) -> Result<Linted, LintError> {
        let compare = Compare::listed(clone, sides, &System::default())?;
        let mut linted =
            Linter::read((rules, &self.reader), clone, sides, compare.sides())?;
        let touched = compare.sides().map(|(_, path)| path).collect();
        linted.miss_compiled(rules, &touched, &Gap::Tool(UNSHOWN.to_owned()));
        Ok(linted)
    }

    /// What the lints of `rules` say of `asked`, a change to the files `touched` in a clone that a member stands in: those
    /// that a compiler reads files for, by the indexes on `shelf` and as its build is `built`. The others do not look, and each
    /// file says so.
    pub fn in_clone(
        (shelf, rules, built): (&Shelf, &LintRules, &HeadBuild),
        asked: &Asked<'_>,
        touched: &BTreeSet<&str>,
    ) -> Linted {
        let mut linted = Linted {
            outside: true,
            ..Linted::default()
        };
        for path in touched {
            linted.miss_text(rules, path, &Gap::Tool(NOT_PARSED.to_owned()));
        }
        Linter::by_compiler((shelf, rules, built), asked, touched, &mut linted);
        linted.leave_guards(rules, touched, NO_GUARDS);
        linted.cut()
    }

    /// Adds to `linted` what `asked`, a change to the files `touched`, brings by the lints of `rules` that a compiler reads files for: the
    /// indexes on `shelf` tell. While its head waits for its build they have not looked. A change of files that no compiler
    /// reads brings nothing.
    fn by_compiler(
        (shelf, rules, built): (&Shelf, &LintRules, &HeadBuild),
        asked: &Asked<'_>,
        touched: &BTreeSet<&str>,
        linted: &mut Linted,
    ) {
        let reads = |lint: &Lint| touched.iter().any(|path| lint.reads_compiled(path));
        if !rules.compiled().any(reads) {
            return;
        }
        // What does not build in the fence may lack a thing that the fence keeps from it.
        let by_change = match built.is_ours() {
            true => Gap::Author,
            false => Gap::Tool,
        };
        let gap = match shelf.brings(asked, touched, &System::default()) {
            Ok(Brought::Looked {
                finds,
                unread,
                fault,
            }) => {
                for lint in rules.compiled() {
                    let own = finds.iter().filter(|find| find.lint == lint.name);
                    linted.by_index(lint, own.cloned());
                }
                if rules.compiled().any(|lint| lint.name == IN_LOOP) {
                    linted
                        .by_hand
                        .extend(NotKnown::among(&finds).map(|one| one.to_string()));
                }
                let unread: BTreeSet<&str> = unread.iter().map(String::as_str).collect();
                let (files, gap) = match fault {
                    // What a change breaks may stand in a file that it leaves alone.
                    Some(why) if unread.is_empty() => (touched, by_change(why)),
                    Some(why) => (&unread, by_change(why)),
                    None => (&unread, Gap::Tool(NOT_READ.to_owned())),
                };
                return linted.miss_compiled(rules, files, &gap);
            }
            Ok(Brought::Nothing) => {
                for lint in rules.compiled() {
                    linted.by_index(lint, []);
                }
                return;
            }
            Ok(Brought::NotYet) => match built {
                HeadBuild::Soon => Gap::NotYet(NOT_YET.to_owned()),
                HeadBuild::Last => Gap::NotYet(LAST.to_owned()),
                HeadBuild::Pointed => Gap::NotYet(POINTED.to_owned()),
                HeadBuild::Never => Gap::Tool(NOBODY.to_owned()),
                HeadBuild::Not(why) => {
                    Gap::Tool(format!("the compiler's lints did not look: {why}"))
                }
            },
            Ok(Brought::Not {
                why,
                by_change: true,
            }) => by_change(why),
            // The next try may fail as this one did, so nobody waits for it unheard.
            Ok(Brought::Again(why) | Brought::Not { why, .. }) => {
                Gap::Tool(format!("the compiler's lints did not look: {why}"))
            }
            Err(error) => Gap::Tool(format!("the compiler's lints: {error}")),
        };
        linted.miss_compiled(rules, touched, &gap);
    }

    /// What the lints say of the change of `repo` in `clone` from `start` to `head`, by `sides`: the path of each changed
    /// file before and after. Files that no lint reads are passed over, and `rules` tell which run. Those of the whole
    /// repository are read where a lint runs that compares the change with them. A change or a repository that is too large,
    /// or whose comparison fails, is a gap at each file that a lint was due at, and so is a path that git can't be asked for.
    pub fn read<'p>(
        (rules, reader): (&LintRules, &Reader),
        clone: &Path,
        (start, head): (&Sha, &Sha),
        sides: impl IntoIterator<Item = (&'p str, &'p str)>,
    ) -> Result<Linted, LintError> {
        // git is asked a path a line, and one that is no text has lost its bytes.
        let is_no_ask = |path: &str| path.contains(['\n', char::REPLACEMENT_CHARACTER]);
        let (unasked, sides): (Vec<_>, Vec<(&str, &str)>) = sides
            .into_iter()
            .filter(|(_, new)| rules.read(new))
            .partition(|(old, new)| is_no_ask(old) || is_no_ask(new));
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
            let why = format!(
                "the change was not read: its files have {total} bytes, and at most {MOST} are read"
            );
            for (_, path) in unasked.iter().chain(&sides) {
                linted.miss_text(rules, path, &Gap::Tool(why.clone()));
            }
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
        let too_long = Gap::Tool(format!("it has over {} bytes", Tree::LONGEST));
        for (_, path) in &long {
            linted.miss_text(rules, path, &too_long);
        }
        for (_, path) in &unasked {
            linted.miss_text(rules, path, &Gap::Tool(UNASKED.to_owned()));
        }
        let paths_changed: Vec<&str> = edited.iter().map(|file| file.path).collect();
        let over_tree = rules.over_tree(&paths_changed);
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
            linted.miss_tree(
                &over_tree,
                &paths_changed,
                format!("its code has {total} bytes, and at most {MOST} are read"),
            );
            return Ok(linted);
        }
        let tree = files(head).texts(sizes.into_keys())?;
        match reader.over_tree(&over_tree, &edited, tree) {
            Ok(finds) => {
                linted.finds.extend(finds);
                for lint in over_tree.lints {
                    linted.looks.entry(lint).or_default();
                }
            }
            Err(why) => linted.miss_tree(&over_tree, &paths_changed, why.to_string()),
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
    /// That of `pr`; none where its base was not read.
    pub fn of(pr: &PullRequest) -> Option<LintAsk> {
        Some(LintAsk {
            repo: pr.reference.repo.clone(),
            base: pr.base_sha.clone()?,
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeadBuild {
    /// Within minutes: it is one of ours.
    Soon,
    /// Once nothing of ours waits: a stranger wrote it.
    Last,
    /// Never, as far as whoever asks waits for it. Whose it is nobody knows either.
    Never,
    /// It is built now, as a change of a clone: nobody knows who wrote it.
    Pointed,
    /// Not by itself, for this reason, in one sentence.
    Not(String),
}

impl HeadBuild {
    /// When that of `request` is.
    fn of(request: &UnderReview) -> HeadBuild {
        match request.ours {
            true => HeadBuild::Soon,
            false => HeadBuild::Last,
        }
    }

    /// Whether the head is known to be ours.
    fn is_ours(&self) -> bool {
        *self == HeadBuild::Soon
    }
}

/// Answers [`LintRoute`].
pub struct LintsServed {
    /// Reads the change.
    pub linter: Linter,
    /// Tells the requests under review, whose heads are built.
    pub reviewed: Arc<dyn Reviewed>,
    /// Keeps what was said of those from outside, which its duty alone reads.
    pub looks: HeadLooks,
}

impl LintsServed {
    /// When the head of `pr` is built, by the requests under review; none while they are not known.
    fn builds(&self, pr: &PullRequestRef) -> Option<HeadBuild> {
        let open = self.reviewed.under_review(&pr.repo)?;
        let one = open.iter().find(|one| one.pr == *pr);
        Some(one.map_or(HeadBuild::Never, HeadBuild::of))
    }
}

impl Serves for LintsServed {
    type Route = LintRoute;
    type Error = LintError;

    /// One from outside has the one answer that its merge waits for too.
    fn serve(&self, ask: LintAsk) -> Result<Linted, LintError> {
        let ends = (&ask.base, &ask.head);
        let unlooked =
            |why: String| self.linter.unlooked(&ask.repo, ends, &Gap::NotYet(why));
        let Some(pr) = &ask.pr else {
            return self
                .linter
                .linted((&ask.repo, None), ends, HeadBuild::Never);
        };
        match self.builds(pr) {
            None => unlooked(UNKNOWN.to_owned()),
            Some(HeadBuild::Last) => self.looks.told(pr, &ask.head).or_else(unlooked),
            Some(built) => self
                .linter
                .linted((&ask.repo, Some(pr.number)), ends, built),
        }
    }
}

/// Turns a request that is open to its reviewers back into a draft.
pub trait ToDraft: Send + Sync {
    /// Makes `pr` a draft.
    fn to_draft(&self, pr: &PullRequestRef) -> Result<(), Refusal>;
}

/// The duty: it keeps what the lints say of the last commit of each request, by which that merges or not, and by which its team
/// lead hears what the tool can't read, of a draft too. A ready one whose later push adds what they refuse, or what they can't read for its own fault, goes back to a draft at the pass
/// after the one that told its author why. One from outside is read after ours, and its merge asks the same: it is never made a
/// draft, and its author hears nothing.
pub struct Lints<G> {
    /// Tells the base's commit of a request.
    pub github: Arc<G>,
    /// Reads the change.
    pub linter: Linter,
    /// Tells the requests under review.
    pub reviewed: Arc<dyn Reviewed>,
    /// The tasks, which name the authors.
    pub staff: Arc<KeptStaff>,
    /// Keeps what they say, for the merge of a request.
    pub looks: HeadLooks,
    /// Turns a request back.
    pub drafts: Arc<dyn ToDraft>,
    /// Hears where that lets a request merge.
    pub merges: OfferNews,
    /// Hears the same, whose judgement of the request is old by it.
    pub judged: Arc<dyn HearsLints>,
    /// Whether the last pass could not read a head.
    pub again: bool,
    /// After how long a pass begins with no other head from outside than its first, so that ours wait for no more.
    pub outside: Duration,
}

/// The last commit of each open request of which its author heard all that the lints refuse, by its link.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintsTold(pub BTreeMap<String, Sha>);

impl<G> Lints<G> {
    /// Turns back each of the `ready` requests whose author was `told` at its last commit, while that still stops it. So the
    /// message always goes first, and a try that failed is made again at the next pass.
    fn turn_back(&self, ready: &[UnderReview], told: &LintsTold) {
        for UnderReview { pr, head, .. } in ready {
            let is_told = told.0.get(&pr.to_string()) == Some(head);
            let stop = self.looks.stops(pr, head, &UnreadFiles::default());
            if is_told
                && let Some(Gap::Author(_)) = stop
                && let Err(error) = self.drafts.to_draft(pr)
            {
                tracing::warn!(%pr, %error, "lints: it was not made a draft");
            }
        }
    }

    /// Those of `open` to look at `now`, each with the builds there are of it. One whose builds do not read is tried at the
    /// next pass.
    fn due(
        &mut self,
        open: Vec<UnderReview>,
        now: Timestamp,
    ) -> Vec<(UnderReview, Builds)> {
        let mut due = Vec::new();
        for request in open {
            match Builds::of(&self.linter.state, &request) {
                Ok(builds) if self.looks.is_due(&request, &builds, now) => {
                    due.push((request, builds));
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(pr = %request.pr, %error, "lints: the builds of the head do not read");
                    self.looks.failed(&request.pr, &error, now);
                    self.again = true;
                }
            }
        }
        due
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Lints<G> {
    const NAME: &'static str = "lints";
    const EVERY: Duration = EVERY;
    const PAUSE: Duration = EVERY;
    type Told = LintsTold;
    type Error = PassError;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.again.then(|| now + RETRY)
    }

    /// A head that can't be read keeps none of the others back, and is read at a later pass, as is one of which they did not
    /// read all, once that may have changed. A repository whose requests are not known yet keeps none of the others back
    /// either: its own wait. Those from outside have their time at each, and the rest their turn at the next.
    fn pass(
        &mut self,
        told: &mut LintsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        self.again = false;
        let repos = self.reviewed.repositories();
        if repos.is_empty() {
            return Ok(Vec::new());
        }
        let mut open = Vec::new();
        let mut unknown = BTreeSet::new();
        for repo in &repos {
            match self.reviewed.under_review(repo) {
                Some(requests) => open.extend(requests),
                None => {
                    unknown.insert(repo.clone());
                }
            }
        }
        let rules = LintRules::of(&self.linter.build).map_err(Refusal::of)?;
        self.looks
            .keep_only((repos, unknown.clone()), &open, &rules);
        let mut due = open;
        // Among those from outside one that fails again and again keeps no other from its turn.
        due.sort_by_cached_key(|request| {
            let outside = || (self.looks.tried(&request.pr), request.draft);
            (!request.ours).then(outside)
        });
        let ready: Vec<UnderReview> = due
            .iter()
            .filter(|request| request.ours && !request.draft)
            .cloned()
            .collect();
        let links: Vec<String> =
            ready.iter().map(|request| request.pr.to_string()).collect();
        told.0.retain(|link, _| {
            let of_unknown = |pr: PullRequestRef| unknown.contains(&pr.repo);
            links.contains(link) || link.parse().is_ok_and(of_unknown)
        });
        self.turn_back(&ready, told);
        let due = self.due(due, now);
        if due.is_empty() {
            return Ok(Vec::new());
        }
        let prs: Vec<PullRequestRef> =
            due.iter().map(|(request, _)| request.pr.clone()).collect();
        let (tips, _) = Answers::past_limit(self.github.tips(&prs), &prs)?.apart();
        let authors = self.staff.authors()?;
        let mut tells = Vec::new();
        // Since when those from outside are read.
        let mut since: Option<Instant> = None;
        for (request, builds) in due {
            if !request.ours {
                if since.is_some_and(|since| since.elapsed() >= self.outside) {
                    break;
                }
                since.get_or_insert_with(Instant::now);
            }
            let Some(tips) = tips.get(&request.pr) else {
                self.again = true;
                continue;
            };
            let linted = self.linter.linted(
                (&request.pr.repo, Some(request.pr.number)),
                (&tips.base.tip, &request.head),
                HeadBuild::of(&request),
            );
            let linted = match linted {
                Ok(linted) => linted,
                Err(error) => {
                    tracing::warn!(pr = %request.pr, %error, "lints: the head was not read");
                    self.looks.failed(&request.pr, &error, now);
                    self.again = true;
                    continue;
                }
            };
            let link = request.pr.to_string();
            let stop = linted.stops(&rules, &UnreadFiles::default());
            let is_told = told.0.get(&link) == Some(&request.head);
            // One message says all of a commit, so it waits for the first build.
            let is_whole = !linted.waits(&rules);
            // The author of a draft hears it from `gh pr ready`.
            let is_new = request.ours && !request.draft && is_whole && !is_told;
            // One that nobody can be told of stays ready, and its merge waits.
            if let Some(Gap::Author(why)) = stop.filter(|_| is_new)
                && let Some(author) = authors.get(&request.pr)
            {
                let text = format!(
                    "**{link} goes back to a draft. Mend it, then run `gh pr ready {link}`.** At {}, {why}",
                    request.head
                );
                tells.push(Tell::ask(author.session.clone(), text, Wake::Now));
                told.0.insert(link, request.head.clone());
            }
            let said = Said {
                rules: rules.clone(),
                builds,
                at: now,
                again: false,
                draft: request.draft,
                linted,
            };
            if self.looks.look(&request, said) && !request.draft {
                self.merges.moved(&request.pr);
                self.judged.linted(&request.pr);
            }
        }
        Ok(tells)
    }
}
