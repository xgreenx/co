//! The lints at the head of a request, in any repository: they read the files that the request
//! changes from the daemon's copy, wherever they lie, and starts none of their code.

mod contracts;
mod kept;
mod looks;
mod tried;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    fmt,
    io,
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
    NO_BASE,
    NOT_KNOWN,
    Shelf,
    ShelfError,
    Touched,
    Unseen,
    is_script,
};
use co_core::{
    Build,
    ChangeOpened,
    NamesChange as _,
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
        Tips,
    },
};
use co_lints::{
    Edited,
    Find,
    Found,
    Gap,
    KeptError,
    Lint,
    LintMode,
    LintRules,
    Linted,
    LintsError,
    Origin,
    OverTree,
    ReadError,
    Reader,
    Tree,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        record::Wake,
        room::Room,
    },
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
        ReviewBase,
        Reviewed,
        UnderReview,
    },
    duty::{
        Duty,
        News,
        PassError,
        RETRY,
        Tell,
        To,
    },
    guests::{
        FromOutside as _,
        Guests,
        NoReader,
    },
    mergelooks::HearsLints,
    offers::OfferNews,
    openchanges::{
        HeadNews,
        Here,
        ReviewName,
    },
    pointed::Before,
    turns::{
        Head,
        TurnServed,
    },
};

pub use self::{
    contracts::{
        Contracts,
        Given,
        NoClone,
        Whose,
    },
    kept::{
        KeptHanded,
        KeptProgram,
        KeptRoute,
        KeptRuns,
        KeptServed,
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
             database; a `[[{}]]` row in callers.toml says so",
            if is_script(file) { "module" } else { "package" }
        )
    }
}

/// How often the heads of the open requests are compared with those that were read: where nothing new came, that asks
/// nobody anything.
const EVERY: Duration = Duration::from_secs(60);
/// What is said of the compiler's lints while a head waits for its build.
const NOT_YET: &str = "the compiler's lints have not looked yet: the head waits for its build, which takes a minute or two";
/// Why the head of a stranger's request has no build.
pub const OUTSIDE: &str = "nothing of a request from outside, or of one that no open task links, is compiled by itself";
/// The same of a change of a clone that is built now.
const POINTED: &str = "the compiler's lints have not looked yet: the daemon builds the change now, which takes minutes";
/// What is said of them where a head waits for a build that no pass makes.
const NOBODY: &str = "no open task links the request, and it is not among those that GitHub lists as open where `projects.toml` names the repository, so its head has no build that they wait for";
/// What is said of the guards of the contracts that a request changes which is not known to be ours.
const NO_TESTS: &str = "the guards of the contracts: not checked, since tests run without them only where a request is known to be ours";
/// What is said beside it while nobody knows whose the request is.
const ASK_AGAIN: &str =
    "whose this one is is not known yet, so ask again in a few minutes";
/// What is said of a request while nobody read which are open in its repository.
const UNKNOWN: &str = "which requests are open in its repository is not read yet";
/// What is said there of the guards of its contracts.
const NO_GUARDS: &str = "the guards of the contracts: not checked, since they are tried for a request of ours alone";
/// The most bytes of code that are read at once, of a change or of a repository: they are held in memory several times.
const MOST: u64 = 64 * 1024 * 1024;

/// What is said of a changed file that the compiler did not read, where the change is not why.
const NOT_READ: &str = "the compiler does not read it before the change or after it";

/// What is said of a changed file that git can't be asked for.
const UNASKED: &str = "its path has a line break in it, or is no text";

/// The lint that finds a copy.
const COPIED: &str = "copied-block";

/// What is said behind a copy in a file that the change itself marks as a program's.
const MARKED_LATE: &str = "; `.gitattributes` calls the file generated, which counts once the default branch says so";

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
    /// The kept checks do not.
    #[error(transparent)]
    Kept(#[from] KeptError),
    /// What the build of a head from outside gave does not read.
    #[error(transparent)]
    Shelf(#[from] ShelfError),
    /// Nobody told which requests the change stands on.
    #[error("which open requests it stands on is not known: {0}")]
    Below(String),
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
    /// Adds that each lint of `rules` that a compiler reads files for missed those among `files` that it did not see, for `gap`.
    fn miss_compiled(
        &mut self,
        rules: &LintRules,
        files: &BTreeMap<&str, Unseen>,
        gap: &Gap,
    );
}

/// The lints that did not see a file, one by one.
trait Misses {
    /// Whether `lint` is among them.
    fn has(self, lint: &Lint) -> bool;
}

impl Misses for Unseen {
    fn has(self, lint: &Lint) -> bool {
        match self {
            Unseen::ByTypes => lint.needs_types,
            Unseen::ByAll => true,
        }
    }
}

impl MissCompiled for Linted {
    fn miss_compiled(
        &mut self,
        rules: &LintRules,
        files: &BTreeMap<&str, Unseen>,
        gap: &Gap,
    ) {
        for lint in rules.compiled() {
            let own = files
                .iter()
                .filter(|(file, by)| lint.reads_compiled(file) && by.has(lint));
            for (file, _) in own {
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
    /// What the lints say of the change that `ask` names, from where its head left its base, which has its build by `built`.
    /// What a function grew by in another request below it, one of the `open` ones, is asked about there alone. The texts of
    /// one that is not known to be ours are parsed in a fence, and nothing in the answer to it is more than a name or a
    /// sentence. Its guards are not tried.
    pub fn linted(
        &self,
        ask: &LintAsk,
        open: &[UnderReview],
        (origin, built): (Origin, HeadBuild),
    ) -> Result<Linted, LintError> {
        let (repo, base, head) = (&ask.repo, &ask.base, &ask.head);
        let shelf = Shelf::of(&self.state, repo);
        let shelf = match &ask.pr {
            Some(pr) => shelf.telling(pr.number, head)?,
            None => shelf,
        };
        let rules = LintRules::of(&self.build)?;
        // One of ours into the default branch left it where it left its base.
        let goes_in = ask.among(open).is_some_and(|own| own.below.is_some());
        let left = match goes_in {
            true => None,
            false => self.left_main(ask, origin)?,
        };
        let linted =
            self.copies
                .reading(repo, (base, head), |clone, start, compare| {
                    let asked = Asked {
                        clone,
                        base: start.clone(),
                        head: head.clone(),
                    };
                    let main = left.as_ref().or(goes_in.then_some(start));
                    let own = origin.is_ours().then_some(head);
                    let made = Written::of(clone, (main, own), compare.sides())?;
                    if origin.is_ours() {
                        let by = (&rules, &self.reader, (&shelf, &built));
                        return Linter::of_ours(by, &asked, (compare, &made), || {
                            Ok(ask.below(open))
                        });
                    }
                    let ends = (start, head);
                    let mut linted =
                        self.read_fenced(&rules, clone, ends, (compare.sides(), &made))?;
                    let touched = compare.sides().map(|(_, path)| path).collect();
                    Linter::by_compiler(
                        (&shelf, &rules, (origin, &built)),
                        &asked,
                        (&touched, &made),
                        &mut linted,
                    );
                    linted.origin = origin;
                    linted.unread_code = rules.unread_code(touched.iter().copied());
                    made.tell(&mut linted.finds);
                    // The line of ours goes on last, past the cut of those whose number somebody else chooses.
                    let mut linted = linted.cut();
                    linted.leave_guards(&rules, &touched, &Linter::no_tests(origin));
                    Ok::<Linted, LintError>(linted)
                })??;
        Ok(linted)
    }

    /// Where the head of `ask`, whose author may have written what its base says of its files, left the default branch; none
    /// where neither its base nor, by an `origin` of ours, its head says that a program writes one of them. The fetch waits
    /// for whoever reads another request.
    fn left_main(&self, ask: &LintAsk, origin: Origin) -> Result<Option<Sha>, LintError> {
        let (repo, head) = (&ask.repo, &ask.head);
        let ends = (&ask.base, head);
        let made = self.copies.reading(repo, ends, |clone, start, compare| {
            let own = origin.is_ours().then_some(head);
            Written::of(clone, (Some(start), own), compare.sides())
        })??;
        if made.by_base.is_empty() && made.by_change.is_empty() {
            return Ok(None);
        }
        Ok(self.copies.left_main(repo, head)?)
    }

    /// Reads the files of `linted` anew in which a lint that reads one file at a time found something, where `asked` holds
    /// one of the commits that `below` tells: the last ones of other requests of ours, where that is asked. The texts are
    /// parsed outside of the fence.
    fn without_below(
        (rules, reader): (&LintRules, &Reader),
        asked: &Asked<'_>,
        compare: &Compare,
        below: impl FnOnce() -> Result<BTreeSet<Sha>, LintError>,
        linted: &mut Linted,
    ) -> Result<(), LintError> {
        let by_text = rules.by_text();
        let found = |find: &&Found| by_text.contains(&find.lint);
        let files: BTreeSet<String> = linted
            .finds
            .iter()
            .filter(found)
            .map(|find| find.file.clone())
            .collect();
        if files.is_empty() {
            return Ok(());
        }
        let runner = System::default();
        let mut below = below()?;
        if below.is_empty() {
            return Ok(());
        }
        // One of the same commit brings nothing that this change does not, and what its start holds is no part of it.
        let since: BTreeSet<Sha> = asked.commits(&runner)?.into_iter().collect();
        below.retain(|commit| *commit != asked.head && since.contains(commit));
        if below.is_empty() {
            return Ok(());
        }
        let texts = |commit, paths: &mut dyn Iterator<Item = &str>| {
            Files {
                clone: asked.clone,
                commit,
                runner: &runner,
            }
            .texts(paths)
        };
        let sides = compare.sides().filter(|(_, new)| files.contains(*new));
        let sides: Vec<(&str, &str)> = sides.collect();
        let mut under: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for commit in &below {
            let mut told = texts(commit, &mut sides.iter().map(|(_, new)| *new))?;
            for (_, new) in &sides {
                under.entry(new).or_default().extend(told.remove(*new));
            }
        }
        let before = texts(&asked.base, &mut sides.iter().map(|(old, _)| *old))?;
        let after = texts(&asked.head, &mut sides.iter().map(|(_, new)| *new))?;
        let edited: Vec<Edited<'_>> = sides
            .iter()
            .map(|(old, new)| Edited {
                path: new,
                before: before.get(*old).map(String::as_str),
                after: after.get(*new).map(String::as_str),
                below: under.get(new).map_or(&[], Vec::as_slice),
            })
            .collect();
        let added = reader.added(&edited, by_text.clone(), rules.bounds())?;
        // Of a file that does not read this time the first answer stands.
        let unread: BTreeSet<&str> =
            added.unread.iter().map(|(path, _)| path.as_str()).collect();
        linted
            .finds
            .retain(|find| !found(&find) || unread.contains(find.file.as_str()));
        linted.finds.extend(added.found);
        Ok(())
    }

    /// Why no test tried the guards of the contracts of a change of `origin`, which is not known to be ours.
    fn no_tests(origin: Origin) -> String {
        match origin {
            Origin::NotKnown => format!("{NO_TESTS}: {ASK_AGAIN}"),
            Origin::Ours | Origin::Outside => NO_TESTS.to_owned(),
        }
    }

    /// What the lints of `rules` say of `asked`, a change of ours to the files of `compare`: `reader` parses their texts, and the
    /// indexes on `shelf` tell the rest, as its build is `built`. What a function grew by in another request that it stands on is
    /// asked about there alone: `below` tells the last commits of those that may be.
    pub fn of_ours(
        (rules, reader, (shelf, built)): (&LintRules, &Reader, (&Shelf, &HeadBuild)),
        asked: &Asked<'_>,
        (compare, made): (&Compare, &Written),
        below: impl FnOnce() -> Result<BTreeSet<Sha>, LintError>,
    ) -> Result<Linted, LintError> {
        let ends = (&asked.base, &asked.head);
        let of = (compare.sides(), made);
        let mut linted = Linter::read((rules, reader), asked.clone, ends, of)?;
        Linter::without_below((rules, reader), asked, compare, below, &mut linted)?;
        let touched = compare.sides().map(|(_, path)| path).collect();
        let by = (shelf, rules, (Origin::Ours, built));
        Linter::by_compiler(by, asked, (&touched, made), &mut linted);
        linted.unread_code = rules.unread_code(touched);
        made.tell(&mut linted.finds);
        Ok(linted)
    }

    /// What they say of that change while nobody reads it, for `gap`: each file that one of them is due at.
    fn unlooked(
        &self,
        repo: &Repo,
        ends: (&Sha, &Sha),
        (origin, gap): (Origin, &Gap),
    ) -> Result<Linted, LintError> {
        let rules = LintRules::of(&self.build)?;
        self.copies.reading(repo, ends, |_, _, compare| {
            let touched: BTreeSet<&str> = compare.sides().map(|(_, path)| path).collect();
            let mut linted = Linted {
                origin,
                unread_code: rules.unread_code(touched.iter().copied()),
                ..Linted::default()
            };
            for path in &touched {
                linted.miss_text(&rules, path, gap);
            }
            let unseen = touched.iter().map(|file| (*file, Unseen::ByAll));
            linted.miss_compiled(&rules, &unseen.collect(), gap);
            let mut linted = linted.cut();
            linted.leave_guards(&rules, &touched, &Linter::no_tests(origin));
            Ok(linted)
        })?
    }

    /// The same as [`Linter::read`] of a change by somebody else, whose texts are parsed in a fence. Without one no text is.
    fn read_fenced<'p>(
        &self,
        rules: &LintRules,
        clone: &Path,
        ends: (&Sha, &Sha),
        (sides, made): (impl IntoIterator<Item = (&'p str, &'p str)>, &Written),
    ) -> Result<Linted, LintError> {
        let sides: Vec<_> = sides
            .into_iter()
            .filter(|(_, new)| rules.read(new))
            .collect();
        if sides.is_empty() {
            return Ok(Linted::default());
        }
        let read = |reader: &Reader| {
            Linter::read((rules, reader), clone, ends, (sides.iter().copied(), made))
        };
        self.guests.one(read).unwrap_or_else(|error| {
            let why = "the text of somebody else's change is read in a sandbox alone";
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

    /// What the lints that parse texts say of the change between two commits of `clone`, a copy of what a member handed over:
    /// nobody knows who wrote it, so it is parsed in the fence. Whoever joins it to the rest of the answer says of a copy when
    /// the change's own mark counts.
    pub(crate) fn of_copy(
        &self,
        clone: &Path,
        ends: (&Sha, &Sha),
    ) -> Result<Linted, LintError> {
        let rules = LintRules::of(&self.build)?;
        let compare = Compare::listed(clone, ends, &System::default())?;
        let made = Written::of(clone, (Some(ends.0), None), compare.sides())?;
        let mut linted =
            self.read_fenced(&rules, clone, ends, (compare.sides(), &made))?;
        linted.origin = Origin::NotKnown;
        Ok(linted.cut())
    }

    /// What the lints of `rules` say of `asked`, a change to the files `touched` in a clone that a member stands in: those
    /// that a compiler reads files for, by the indexes on `shelf` and as its build is `built`. The others said `texts`; where
    /// nobody parsed them, each file has that gap.
    pub fn in_clone(
        (shelf, rules, built): (&Shelf, &LintRules, &HeadBuild),
        asked: &Asked<'_>,
        (touched, made): (&BTreeSet<&str>, &Written),
        texts: Result<Linted, Gap>,
    ) -> Linted {
        let mut linted = Linted {
            origin: Origin::NotKnown,
            unread_code: rules.unread_code(touched.iter().copied()),
            ..Linted::default()
        };
        if let Err(gap) = &texts {
            for path in touched {
                linted.miss_text(rules, path, gap);
            }
        }
        Linter::by_compiler(
            (shelf, rules, (Origin::NotKnown, built)),
            asked,
            (touched, made),
            &mut linted,
        );
        // The daemon cut the texts' own answer.
        let mut linted = linted.cut().join(texts.unwrap_or_default());
        made.tell(&mut linted.finds);
        linted.leave_guards(rules, touched, NO_GUARDS);
        linted
    }

    /// Adds to `linted` what `asked`, a change to the files `touched`, brings by the lints of `rules` that a compiler reads files for: the
    /// indexes on `shelf` tell. While its head waits for its build they have not looked. A change of files that no compiler
    /// reads brings nothing.
    fn by_compiler(
        (shelf, rules, (origin, built)): (&Shelf, &LintRules, (Origin, &HeadBuild)),
        asked: &Asked<'_>,
        (touched, made): (&BTreeSet<&str>, &Written),
        linted: &mut Linted,
    ) {
        let reads = |lint: &Lint| touched.iter().any(|path| lint.reads_compiled(path));
        if !rules.compiled().any(reads) {
            return;
        }
        // What does not build in the fence may lack a thing that the fence keeps from it.
        let by_change = match origin.is_ours() {
            true => Gap::Author,
            false => Gap::Tool,
        };
        let marked = made.by_base.iter().map(String::as_str).collect();
        let all = Touched {
            files: touched,
            made: Some(&marked),
            words: rules.bounds().words,
        };
        let gap = match shelf.brings(asked, all, &System::default()) {
            Ok(Brought::Looked {
                finds,
                unread,
                before,
                fault,
            }) => {
                for lint in rules.compiled() {
                    let own = finds.iter().filter(|find| {
                        // What it did not see before the change may have stood there.
                        let unseen = unread.get(&find.file);
                        find.lint == lint.name && !unseen.is_some_and(|by| by.has(lint))
                    });
                    linted.by_index(lint, own.cloned());
                }
                if rules.compiled().any(|lint| lint.name == IN_LOOP) {
                    linted
                        .by_hand
                        .extend(NotKnown::among(&finds).map(|one| one.to_string()));
                }
                let mut files: BTreeMap<&str, Unseen> = unread
                    .iter()
                    .map(|(file, by)| (file.as_str(), *by))
                    .collect();
                let gap = match fault {
                    Some(why) => {
                        // What a change breaks may stand in a file that it leaves alone.
                        if files.is_empty() {
                            files.extend(
                                touched.iter().map(|file| (*file, Unseen::ByTypes)),
                            );
                        }
                        by_change(why)
                    }
                    None => {
                        for (file, why) in &before {
                            let own = files.remove_entry(file.as_str());
                            let own = own.into_iter().collect();
                            linted.miss_compiled(rules, &own, &Gap::Base(why.clone()));
                        }
                        Gap::Tool(NOT_READ.to_owned())
                    }
                };
                return linted.miss_compiled(rules, &files, &gap);
            }
            Ok(Brought::Nothing) => {
                for lint in rules.compiled() {
                    linted.by_index(lint, []);
                }
                return;
            }
            Ok(Brought::NoBase)
                if !matches!(built, HeadBuild::Pointed | HeadBuild::Behind(_)) =>
            {
                Gap::Tool(format!("the compiler's lints did not look: {NO_BASE}"))
            }
            Ok(Brought::NotYet | Brought::NoBase) => match built {
                HeadBuild::Soon => Gap::NotYet(NOT_YET.to_owned()),
                HeadBuild::Pointed => Gap::NotYet(POINTED.to_owned()),
                HeadBuild::Behind(before) => Gap::NotYet(format!(
                    "the compiler's lints have not looked yet: the daemon builds the change {before}"
                )),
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
        let unseen = touched.iter().map(|file| (*file, Unseen::ByAll));
        linted.miss_compiled(rules, &unseen.collect(), &gap);
    }

    /// What the lints say of the change of `repo` in `clone` from `start` to `head`, by `sides`: the path of each changed
    /// file before and after. Files that no lint reads are passed over, and `rules` tell which run. Those of the whole
    /// repository are read where a lint runs that compares the change with them. A change or a repository that is too large,
    /// or whose comparison fails, is a gap at each file that a lint was due at, and so is a path that git can't be asked for.
    pub fn read<'p>(
        (rules, reader): (&LintRules, &Reader),
        clone: &Path,
        (start, head): (&Sha, &Sha),
        (sides, made): (impl IntoIterator<Item = (&'p str, &'p str)>, &Written),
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
                below: &[],
            })
            .collect();
        let mut linted = reader
            .added(&edited, rules.by_text(), rules.bounds())?
            .linted();
        let too_long = Gap::Tool(format!("it has over {} bytes", Tree::LONGEST));
        for (_, path) in &long {
            linted.miss_text(rules, path, &too_long);
        }
        for (_, path) in &unasked {
            linted.miss_text(rules, path, &Gap::Tool(UNASKED.to_owned()));
        }
        let paths_changed: Vec<&str> = edited.iter().map(|file| file.path).collect();
        let mut over_tree = rules.over_tree(&paths_changed);
        over_tree.made.clone_from(&made.by_base);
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

/// The files among those of a change that a program writes, by what `.gitattributes` declares.
#[derive(Clone, Debug, Default)]
pub struct Written {
    /// By that of the commit where the change left the default branch. Nobody is asked about a copy in one.
    by_base: BTreeSet<String>,
    /// By that of the change alone, whose author may have written it; none where its last commit was not asked.
    by_change: BTreeSet<String>,
}

impl Written {
    /// Those of a change in `clone` that left the default branch at `main`, by its `sides`: the path of each changed file
    /// before and after. Where it never stood on that branch, nothing there marks one. `own` is its last commit where its
    /// author is trusted with git's time: a stranger's file may hold as many patterns as they like, each of which git
    /// compares with each path.
    pub fn of<'p>(
        clone: &Path,
        (main, own): (Option<&Sha>, Option<&Sha>),
        sides: impl IntoIterator<Item = (&'p str, &'p str)>,
    ) -> Result<Written, RunError> {
        let files: Vec<&str> = sides.into_iter().map(|(_, path)| path).collect();
        let runner = System::default();
        let by = |commit| -> Result<BTreeSet<String>, RunError> {
            let at = Files {
                clone,
                commit,
                runner: &runner,
            };
            let made = at.generated(files.iter().copied())?;
            Ok(made.into_iter().map(str::to_owned).collect())
        };
        let by_base = main.map(by).transpose()?.unwrap_or_default();
        let mut by_change = own.map(by).transpose()?.unwrap_or_default();
        by_change.retain(|file| !by_base.contains(file));
        Ok(Written { by_base, by_change })
    }

    /// Has each copy among `finds` that stands in a file which the change alone marks say when the mark counts.
    fn tell(&self, finds: &mut [Found]) {
        for found in finds {
            if found.lint.as_str() == COPIED && self.by_change.contains(&found.file) {
                found.find.says += MARKED_LATE;
            }
        }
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
    /// The request; none for a change that no request shows, and from a version that did not name it.
    #[serde(default)]
    pub pr: Option<PullRequestRef>,
}

impl LintAsk {
    /// The last commits of the other ones among the `open` that its change may stand on.
    fn below(&self, open: &[UnderReview]) -> BTreeSet<Sha> {
        let is_own = |one: &UnderReview| one.name.pull_request() == self.pr.as_ref();
        let is_draft = open
            .iter()
            .find(|one| is_own(one))
            .is_some_and(|own| own.draft);
        UnderReview::below(open, is_own, is_draft)
    }

    /// Its request or change among the `open` ones. A change that no request shows is known by its last commit.
    fn among<'o>(&self, open: &'o [UnderReview]) -> Option<&'o UnderReview> {
        open.iter().find(|one| match &self.pr {
            Some(pr) => one.name.pull_request() == Some(pr),
            None => one.name.pull_request().is_none() && one.head == self.head,
        })
    }

    /// That of `pr`; none where its base was not read.
    pub fn of(pr: &PullRequest) -> Option<LintAsk> {
        Some(LintAsk {
            repo: pr.reference.repo.clone(),
            base: pr.base_sha.clone()?,
            head: pr.head_sha.clone(),
            pr: Some(pr.reference.clone()),
        })
    }

    /// That of the change that a member `opened`.
    pub fn of_change(opened: &ChangeOpened) -> LintAsk {
        LintAsk {
            repo: opened.repo.clone(),
            base: opened.base.clone(),
            head: opened.head.clone(),
            pr: None,
        }
    }
}

/// Where a commit is about to be pushed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushedTo {
    /// The repository.
    pub repo: Repo,
    /// The refs that it sets there.
    pub refs: BTreeSet<String>,
}

/// `pr.below`: the last commits of the open requests that a commit about to be pushed may stand on; none while nobody read
/// which are open.
pub struct BelowRoute;

impl Route for BelowRoute {
    const NAME: &'static str = "pr.below";
    type Ask = PushedTo;
    type Answer = Option<BTreeSet<Sha>>;
    const WRITES: bool = false;
}

/// Answers [`BelowRoute`].
pub struct BelowServed(pub Arc<dyn Reviewed>);

impl Serves for BelowServed {
    type Route = BelowRoute;
    type Error = Infallible;

    fn serve(&self, pushed: PushedTo) -> Result<Option<BTreeSet<Sha>>, Infallible> {
        let is_own = |one: &UnderReview| {
            let own = one.branch.as_ref();
            own.is_some_and(|own| pushed.refs.contains(&format!("refs/heads/{own}")))
        };
        let open = self.0.under_review(&pushed.repo);
        Ok(open.map(|open| {
            // A branch without a request gets a draft.
            let is_draft = open.iter().filter(|one| is_own(one)).all(|own| own.draft);
            UnderReview::below(&open, is_own, is_draft)
        }))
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
    /// Never, as far as whoever asks waits for it.
    Never,
    /// It is built now, as a change of a clone: nobody knows who wrote it.
    Pointed,
    /// As a change of a clone too, once these builds ended.
    Behind(Before),
    /// Not by itself, for this reason, in one sentence.
    Not(String),
}

impl HeadBuild {
    /// When that of `request` is.
    fn of(request: &UnderReview) -> HeadBuild {
        match request.ours {
            true => HeadBuild::Soon,
            false => HeadBuild::Not(OUTSIDE.to_owned()),
        }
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

impl Serves for LintsServed {
    type Route = LintRoute;
    type Error = LintError;

    /// One from outside has the one answer that its merge waits for too.
    fn serve(&self, ask: LintAsk) -> Result<Linted, LintError> {
        let ends = (&ask.base, &ask.head);
        let unlooked = |origin: Origin, why: String| {
            let gap = Gap::NotYet(why);
            self.linter.unlooked(&ask.repo, ends, (origin, &gap))
        };
        let Some(open) = self.reviewed.under_review(&ask.repo) else {
            return unlooked(Origin::NotKnown, UNKNOWN.to_owned());
        };
        let asked = ask.among(&open);
        let whose = asked.map_or((Origin::NotKnown, HeadBuild::Never), |one| {
            (one.origin(), HeadBuild::of(one))
        });
        match asked {
            Some(one) if !one.ours => {
                let told = self.looks.told(&one.name, &ask.head);
                told.or_else(|why| unlooked(one.origin(), why))
            }
            _ => self.linter.linted(&ask, &open, whose),
        }
    }
}

/// Turns a request that is open to its reviewers back into a draft, where one more may be.
pub trait ToDraft: Send + Sync {
    /// Makes `pr` a draft; it stays ready beside as many as may be, and what stops its merge stands all the same.
    fn to_draft(&self, pr: &PullRequestRef) -> Result<(), Refusal>;
}

/// The duty: it keeps what the lints say of the last commit of each request and change, by which that merges or not, and by which its team
/// lead hears what the tool can't read, of a draft too. A ready one whose later push adds what they refuse, or what they can't read for its own fault, goes back to a draft at the pass
/// after the one that told its author why. One from outside is read after ours, and its merge asks the same: it is never made a
/// draft, and its author hears nothing.
pub struct Lints<G> {
    /// Tells the base's commit of a request.
    pub github: Arc<G>,
    /// Reads the change.
    pub linter: Linter,
    /// Tells the requests and the changes under review.
    pub reviewed: Arc<dyn Reviewed>,
    /// The repositories of this computer, whose changes it hears of as they are opened.
    pub here: Here,
    /// Where they are heard of.
    pub room: Arc<Room>,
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
    /// Keeps who asked for the merge of a change that waits for their look.
    pub turns: Arc<TurnServed>,
    /// Whether the last pass could not read a head.
    pub again: bool,
    /// After how long a pass begins with no other head from outside than its first, so that ours wait for no more.
    pub outside: Duration,
}

/// The last commit of each open request and change of which its author heard all that the lints refuse, by its name. By
/// `found in` and the name of a change, the one of which they heard what the lints found and did not refuse.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintsTold(pub BTreeMap<String, Sha>);

impl LintsTold {
    const FOUND: &str = "found in ";

    /// The key for what was found in the change `link`, beside its own: a later look may still refuse.
    fn found(link: &str) -> String {
        format!("{}{link}", Self::FOUND)
    }
}

impl<G: GitHub> Lints<G> {
    /// Turns back each of the `ready` requests whose author was `told` at its last commit, while that still stops it. So the
    /// message always goes first, and a try that failed is made again at the next pass.
    fn turn_back(&self, ready: &[UnderReview], told: &LintsTold) {
        for UnderReview { name, head, .. } in ready {
            let is_told = told.0.get(&name.to_string()) == Some(head);
            let stop = self
                .looks
                .stops(&name.change(), head, &UnreadFiles::default());
            if is_told
                && let Some(Gap::Author(_)) = stop
                && let Some(pr) = name.pull_request()
                && let Err(error) = self.drafts.to_draft(pr)
            {
                tracing::warn!(%pr, %error, "lints: it was not made a draft");
            }
        }
    }

    /// Where the base of each request of `due` stands. While GitHub does not tell, the changes among them are looked at all the
    /// same, and the requests at the next pass.
    fn tips(
        &self,
        due: &[(UnderReview, Builds)],
    ) -> Result<BTreeMap<PullRequestRef, Tips>, PassError> {
        let prs: Vec<PullRequestRef> = due
            .iter()
            .filter_map(|(request, _)| request.name.pull_request().cloned())
            .collect();
        if prs.is_empty() {
            return Ok(BTreeMap::new());
        }
        let read = self.github.tips(&prs);
        let tips = match prs.len() < due.len() {
            true => Answers::of(read, &prs),
            false => Answers::past_limit(read, &prs)?,
        };
        Ok(tips.apart().0)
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
                    tracing::warn!(name = %request.name, %error, "lints: the builds of the head do not read");
                    self.looks.failed(&request.name, &error, now);
                    self.again = true;
                }
            }
        }
        due
    }

    /// What its author hears of `name`, which has a place that a lint refuses at `head`, why, and what the lints `asked` there
    /// beside it.
    fn refused(
        name: &ReviewName,
        head: &Sha,
        why: &str,
        asked: Option<String>,
    ) -> String {
        let mend = match name {
            ReviewName::Request(pr) => {
                format!(
                    "{pr} does not merge until you mend it. It goes back to a draft: once it is mended, run `gh pr ready \
                     {pr}`. Beside as many drafts as may be it stays ready."
                )
            }
            ReviewName::Change(..) => {
                format!(
                    "{name} does not merge. Mend it, then open it again: `co change open`."
                )
            }
        };
        let refused = format!("**{mend}** At {head}, {why}");
        match asked {
            Some(asked) => format!("{}\n\nThey also ask:\n{asked}", refused.trim_end()),
            None => refused,
        }
    }

    /// What `author` hears of `linted` at `head` of a change that no request shows, where the lints keep nothing of it; none
    /// before each of them has looked, and where they found nothing. A request's author hears it from `co pr link`.
    fn found(
        Head { name, sha }: &Head,
        linted: &Linted,
        rules: &LintRules,
        author: &str,
    ) -> Option<Tell> {
        let ReviewName::Change(..) = name else {
            return None;
        };
        let asked = linted.asked(rules).filter(|_| linted.is_whole())?;
        let text = |go_on: &str| {
            format!("**The lints ask about {name}.** {go_on}\nAt {sha}:\n{asked}")
        };
        let to = To::piece(author, [name.change()]);
        Some(match linted.asks(rules) {
            true => {
                let text = text(
                    "Mend it, then open it again: `co change open`. Where the code is right as it is, tell its reviewers why.",
                );
                Tell::act(to, text, Wake::Now)
            }
            false => {
                let text = text(
                    "Where they are right, mend it, then open it again: `co change open`. Its merge waits for no answer.",
                );
                Tell::notice(to, text, Wake::Now)
            }
        })
    }

    /// What whoever asked for the merge of a change hears once that, which was refused before they had read `head`, goes.
    fn merges_now(Head { name, sha }: &Head) -> String {
        format!(
            "**{name} merges now: run `co change merge {}`.** The lints let {sha} go, which they had not read when its merge \
             was asked for.",
            name.change()
        )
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

    /// A push shows at the next look at GitHub, so none is counted here.
    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let open = (Arc::clone(&self.reviewed), self.here.clone());
        Ok(Some(Box::new(HeadNews::of(
            &self.room,
            Arc::default(),
            open,
        ))))
    }

    fn pass(
        &mut self,
        told: &mut LintsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let mut tells = self.read_heads(told, now)?;
        // The looks are kept before the asks are read, and a merge asks before it reads the look: one of them sees the other.
        match self.answered() {
            Ok(answers) => tells.extend(answers),
            // The asks stand for the next pass.
            Err(error) => {
                tracing::warn!(%error, "lints: the asks of merges can't be read")
            }
        }
        Ok(tells)
    }
}

impl<G: GitHub> Lints<G> {
    /// What whoever asked for the merge of a change hears once nothing that they said keeps it back, a file that the team lead
    /// let pass left out.
    fn answered(&self) -> Result<Vec<Tell>, PassError> {
        let mut asked = self.turns.changes_asked().map_err(Refusal::of)?;
        if asked.is_empty() {
            return Ok(Vec::new());
        }
        self.staff.read(|index, _| {
            asked.retain(|head| {
                let change = head.name.change();
                let task = index.task_of(&change.subject()).ok().flatten();
                let passed = task.and_then(|task| task.lints_passed.get(&change));
                let passed = passed
                    .map(|passed| passed.at(&head.sha))
                    .unwrap_or_default();
                self.looks.stops(&change, &head.sha, &passed).is_none()
            });
        })?;
        let mut tells = Vec::new();
        for head in asked {
            match self.turns.answers(&head) {
                Ok(sessions) => tells.extend(sessions.into_iter().map(|session| {
                    let to = To::piece(session.to_string(), [head.name.change()]);
                    Tell::act(to, Self::merges_now(&head), Wake::Now)
                })),
                // The ask stands for the next pass.
                Err(error) => {
                    tracing::warn!(name = %head.name, %error, "lints: nobody is told that it merges");
                }
            }
        }
        Ok(tells)
    }

    /// A head that can't be read keeps none of the others back, and is read at a later pass, as is one of which they did not
    /// read all, once that may have changed. A repository whose requests are not known yet keeps none of the others back
    /// either: its own wait. Those from outside have their time at each, and the rest their turn at the next.
    fn read_heads(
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
        let mut due = open.clone();
        // Among those from outside one that fails again and again keeps no other from its turn.
        due.sort_by_cached_key(|request| {
            let outside = || (self.looks.tried(&request.name), request.draft);
            (!request.ours).then(outside)
        });
        let ready: Vec<UnderReview> = due
            .iter()
            .filter(|request| request.ours && !request.draft)
            .cloned()
            .collect();
        let links: Vec<String> = ready
            .iter()
            .map(|request| request.name.to_string())
            .collect();
        told.0.retain(|key, _| {
            let link = key.strip_prefix(LintsTold::FOUND).unwrap_or(key);
            let of_unknown = |name: ReviewName| unknown.contains(name.repo());
            links.iter().any(|one| one == link) || link.parse().is_ok_and(of_unknown)
        });
        self.turn_back(&ready, told);
        let due = self.due(due, now);
        if due.is_empty() {
            return Ok(Vec::new());
        }
        let tips = self.tips(&due)?;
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
            let pr = request.name.pull_request();
            let base = match &request.base {
                ReviewBase::Commit(base) => Some(base),
                ReviewBase::Branch(_) => {
                    pr.and_then(|pr| tips.get(pr)).map(|tips| &tips.base.tip)
                }
            };
            let Some(base) = base else {
                self.again = true;
                continue;
            };
            let ask = LintAsk {
                repo: request.name.repo().clone(),
                base: base.clone(),
                head: request.head.clone(),
                pr: pr.cloned(),
            };
            let linted = self.linter.linted(
                &ask,
                &open,
                (request.origin(), HeadBuild::of(&request)),
            );
            let linted = match linted {
                Ok(linted) => linted,
                Err(error) => {
                    tracing::warn!(name = %request.name, %error, "lints: the head was not read");
                    self.looks.failed(&request.name, &error, now);
                    self.again = true;
                    continue;
                }
            };
            let link = request.name.to_string();
            let stop = linted.stops(&rules, &UnreadFiles::default());
            let is_told = |key: &str| told.0.get(key) == Some(&request.head);
            // One message says all of a commit, so it waits for the first build.
            let is_whole = !linted.waits(&rules);
            // The author of a draft hears it from `gh pr ready`.
            let is_new = request.ours && !request.draft && is_whole && !is_told(&link);
            // One that nobody can be told of stays ready, and its merge waits.
            if is_new && let Some(author) = authors.get(&request.name.change()) {
                let author = &author.session;
                let found = LintsTold::found(&link);
                let (tell, key) = match stop {
                    Some(Gap::Author(why)) => {
                        let beside = linted.asked(&rules).filter(|_| pr.is_none());
                        let text =
                            Self::refused(&request.name, &request.head, &why, beside);
                        let to = To::piece(author, [request.name.change()]);
                        (Some(Tell::act(to, text, Wake::Now)), link)
                    }
                    _ if is_told(&found) => (None, found),
                    _ => {
                        let head = Head {
                            name: request.name.clone(),
                            sha: request.head.clone(),
                        };
                        (Self::found(&head, &linted, &rules, author), found)
                    }
                };
                if let Some(tell) = tell {
                    tells.push(tell);
                    told.0.insert(key, request.head.clone());
                }
            }
            let said = Said {
                rules: rules.clone(),
                builds,
                at: now,
                again: false,
                draft: request.draft,
                linted,
            };
            if self.looks.look(&request, said)
                && !request.draft
                && let Some(pr) = pr
            {
                self.merges.moved(pr);
                self.judged.linted(pr);
            }
        }
        Ok(tells)
    }
}
