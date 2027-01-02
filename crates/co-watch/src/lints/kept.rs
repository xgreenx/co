//! The kept checks of a repository on one change of it: a process of its own runs them on the facts of both ends, which the
//! builds of those commits left.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
        VecDeque,
    },
    io::{
        self,
        Read,
        Write,
    },
    path::{
        Path,
        PathBuf,
    },
    slice,
    sync::{
        Arc,
        Mutex,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_callers::{
    CodeFiles,
    CodeShelves,
    CommitCode,
    NO_BASE,
    RustItems,
    Shelf,
    ShelfError,
};
use co_core::{
    Command,
    CommandRunner as _,
    Done,
    Repo,
    RunError,
    Sha,
    SteadyGit,
    System,
    Whole as _,
    attached::Sum,
    daemon::{
        Route,
        Serves,
    },
};
use co_intents::{
    Bound,
    Check,
    CrateFacts,
    Differs,
    Groups,
    Program,
    Stands,
    Touched,
    Truth,
};
use co_lints::{
    Answers,
    Gap,
    Kept,
    KeptAnswer,
    KeptName,
    KeptPlace,
    KeptRules,
    KeptSaid,
    KeptStands,
    Origin,
    PlaceIn,
    RepoChecks,
};
use co_run::{
    LentError,
    LentRepo,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    HeadBuild,
    LintAsk,
    LintError,
    Linter,
    NOBODY,
    OUTSIDE,
    UNKNOWN,
};
use crate::{
    callersindex::Reviewed,
    codechange::{
        Between as _,
        Misses as _,
    },
};

/// How long git has for the texts of the lines that the checks tell of.
const GIT: Duration = Duration::from_secs(10);
/// The most bytes of those texts.
const MOST_TEXTS: u64 = 64 * 1024 * 1024;
/// How much longer than its checks the process may live: it ends by itself, and this ends one that does not.
const GRACE: Duration = Duration::from_secs(5);
/// How many answers are kept in memory.
const ANSWERS: usize = 64;
/// What is said while a head has no facts yet.
const NOT_YET: &str = "the kept checks have not looked yet: the head waits for its build, which takes a minute or two";
/// The same of a change of a clone that is built now.
const POINTED: &str = "the kept checks have not looked yet: the daemon builds the change now, which takes minutes";

/// One end of a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct End {
    commit: Sha,
    files: CodeFiles,
}

/// A check as the process gets it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct HandedCheck {
    name: KeptName,
    sum: Sum,
    text: String,
}

/// What the process that runs kept checks is handed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptHanded {
    /// The repository that holds both commits.
    clone: PathBuf,
    base: End,
    head: End,
    /// The checks, in the order in which they run.
    checks: Vec<HandedCheck>,
    /// The names that they have for some steps.
    groups: String,
    /// How long all may take, from the start of the process.
    time: Duration,
}

/// The facts of both ends, and what lies between them.
struct Ends {
    base: CommitCode,
    head: CommitCode,
    touched: Touched,
}

impl Ends {
    /// Why no check can tell what the change did: a crate without facts at one end, which the other end has or the change
    /// touches.
    fn gap(&self) -> Option<Gap> {
        let known: BTreeSet<&str> =
            self.base.crates.iter().map(CrateFacts::root).collect();
        let lost =
            self.head.missing.iter().find(|one| {
                known.contains(one.root.as_str()) || self.is_touched(&one.root)
            });
        if let Some(lost) = lost {
            return Some(Gap::Tool(format!(
                "the crate of {} has no facts: {}",
                lost.root, lost.why
            )));
        }
        let known: BTreeSet<&str> =
            self.head.crates.iter().map(CrateFacts::root).collect();
        let lost = self.base.missing.iter();
        let lost = lost
            .filter(|one| known.contains(one.root.as_str()))
            .map(|one| {
                Gap::Base(format!(
                    "the crate of {} has no facts at the commit before the change: {}",
                    one.root, one.why
                ))
            });
        lost.into_iter().next()
    }

    /// Whether the change touches a file of the crate that starts at `root`.
    fn is_touched(&self, root: &str) -> bool {
        let root = Path::new(root);
        // Its modules lie beside such a file, and a build script stands alone among the package's folders.
        let folder = root
            .file_name()
            .filter(|name| *name == "lib.rs" || *name == "main.rs")
            .and_then(|_| root.parent());
        self.touched.files.keys().map(Path::new).any(|file| {
            file == root || folder.is_some_and(|folder| file.starts_with(folder))
        })
    }
}

/// A file's lines, and where its items stand.
struct Lines {
    lines: Vec<String>,
    items: RustItems,
}

impl Lines {
    fn of(text: &str) -> Lines {
        Lines {
            lines: text.lines().map(|line| line.trim().to_owned()).collect(),
            items: RustItems::of(text),
        }
    }

    /// The text of `line`, and which one of the lines with that text it is in the smallest item around it.
    fn at(&self, line: u32) -> (&str, usize) {
        let text = |line: u32| {
            let at = (line as usize).checked_sub(1);
            at.and_then(|at| self.lines.get(at))
                .map_or("", String::as_str)
        };
        let around = self.items.0.iter().filter(|item| item.contains(&line));
        let item = around.min_by_key(|item| item.end() - item.start());
        let from = item.map_or(1, |item| *item.start());
        let same = (from..=line).filter(|other| text(*other) == text(line));
        (text(line), same.count().max(1))
    }
}

/// The texts of the files that the checks tell of, by the commit, each read once.
struct Texts<'r> {
    lent: LentRepo<'r>,
    read: BTreeMap<(Sha, String), Lines>,
}

impl Texts<'_> {
    /// Reads those of `asked` that were not read before.
    fn load<'f>(
        &mut self,
        asked: impl IntoIterator<Item = (&'f Sha, &'f str)>,
    ) -> Result<(), LentError> {
        let asked: BTreeSet<(&Sha, &str)> = asked.into_iter().collect();
        let new = asked.into_iter().filter(|(commit, file)| {
            !self
                .read
                .contains_key(&((*commit).clone(), (*file).to_owned()))
        });
        let new: Vec<(&Sha, &str)> = new.collect();
        if new.is_empty() {
            return Ok(());
        }
        let texts = self.lent.texts(&new)?;
        for ((commit, file), text) in new.into_iter().zip(texts) {
            let lines = Lines::of(&text.unwrap_or_default());
            self.read.insert((commit.clone(), file.to_owned()), lines);
        }
        Ok(())
    }

    fn place(&self, commit: &Sha, (file, function): (&str, &str), line: u32) -> PlaceIn {
        let lines = self.read.get(&(commit.clone(), file.to_owned()));
        let (text, nth) = lines.map_or(("", 1), |lines| lines.at(line));
        PlaceIn {
            file: file.to_owned(),
            function: function.to_owned(),
            text: text.to_owned(),
            nth,
        }
    }
}

/// What a place's answer means for whoever is asked about it.
trait Tells {
    /// How it stands; none where it is gone.
    fn stands(&self) -> Option<KeptStands>;
    /// Whether the change is a reason to ask about it: it says no now and did not before, or stands on a line that the change
    /// touched; or it said yes before, and can't tell now.
    fn is_asked(&self) -> bool;
    /// What the check says of it.
    fn why(&self) -> &str;
}

impl Tells for Differs {
    fn stands(&self) -> Option<KeptStands> {
        match &self.is {
            Stands::Absent => None,
            _ if self.is_no() => Some(KeptStands::No),
            Stands::NotMeant | Stands::Untouched | Stands::Is(Truth::Holds) => {
                Some(KeptStands::Fine)
            }
            _ => Some(KeptStands::Open),
        }
    }

    fn is_asked(&self) -> bool {
        let turned = self.is_open()
            && matches!(self.was, Stands::Is(Truth::Holds))
            && !matches!(self.is, Stands::NotRead(_));
        self.is_no() || turned
    }

    fn why(&self) -> &str {
        match &self.is {
            Stands::Unclear(why)
            | Stands::NotRead(why)
            | Stands::Is(
                Truth::DoesNotHold(why)
                | Truth::NotKnown(why)
                | Truth::HoldsUnless(why)
                | Truth::DoesNotHoldUnless(why),
            ) => why,
            Stands::Absent
            | Stands::NotMeant
            | Stands::Untouched
            | Stands::Is(Truth::Holds) => "",
        }
    }
}

/// How one check ended.
enum Ran {
    Said(KeptSaid),
    /// Its time was over before.
    Late,
}

/// What the checks run on.
struct Running<'p, 'r> {
    base: &'p Program<'p>,
    head: &'p Program<'p>,
    groups: &'p Groups,
    commits: (&'p Sha, &'p Sha),
    texts: Texts<'r>,
}

impl Running<'_, '_> {
    /// Runs the check of this text, which has `time` left.
    fn run(&mut self, text: &str, time: Duration) -> Result<Ran, LentError> {
        let not = |gap: Gap| Ok(Ran::Said(KeptSaid::Not(gap)));
        let checks = match Check::read_with(text, self.groups) {
            Ok(checks) => checks,
            Err(why) => return not(Gap::Tool(why.to_string())),
        };
        let [check] = checks.as_slice() else {
            let many = checks.len();
            return not(Gap::Tool(format!("its file holds {many} checks, not one")));
        };
        let bound = Bound {
            time,
            ..Bound::default()
        };
        let since = Instant::now();
        let answer = match check.run_since_within(self.base, self.head, bound) {
            Ok(answer) => answer,
            // Where it runs on the code before the change, that took away what it names.
            Err(why) => {
                let bound = Bound {
                    time: time.saturating_sub(since.elapsed()),
                    ..bound
                };
                let why = why.to_string();
                return not(match check.run_within(self.base, bound) {
                    Ok(_) => Gap::Author(why),
                    Err(_) => Gap::Tool(why),
                });
            }
        };
        if !answer.finished {
            return Ok(Ran::Late);
        }
        if answer.lists {
            return not(Gap::Tool("it has no line `must`".to_owned()));
        }
        let change = match &answer.change {
            Some(Ok(change)) => change,
            Some(Err(why)) => {
                return not(Gap::Base(format!("before the change: {why}")));
            }
            None => return not(Gap::Tool("it compares with no commit".to_owned())),
        };
        let (base, head) = self.commits;
        let differs: Vec<(&Differs, KeptStands, &Sha)> = change
            .differs
            .iter()
            .filter_map(|one| {
                let commit = match one.is {
                    Stands::NotRead(_) => base,
                    _ => head,
                };
                Some((one, one.stands()?, commit))
            })
            .collect();
        let wrong: BTreeSet<(&str, &str)> = differs
            .iter()
            .filter(|(_, stands, _)| *stands != KeptStands::Fine)
            .map(|(one, ..)| (one.file.as_str(), one.function.as_str()))
            .collect();
        // Beside one that is wrong, whoever compares two heads has to know which ones are fine.
        let differs = differs.into_iter().filter(|(one, ..)| {
            wrong.contains(&(one.file.as_str(), one.function.as_str()))
        });
        let differs: Vec<_> = differs.collect();
        let fine = answer.places.iter().filter(|one| {
            one.truth == Truth::Holds
                && wrong.contains(&(one.file.as_str(), one.function.as_str()))
        });
        let fine: Vec<_> = fine.collect();
        let files = differs
            .iter()
            .map(|(one, _, commit)| (*commit, one.file.as_str()))
            .chain(fine.iter().map(|one| (head, one.file.as_str())));
        self.texts.load(files)?;
        let mut places: BTreeMap<PlaceIn, KeptPlace> = BTreeMap::new();
        let differs = differs.into_iter().map(|(one, stands, commit)| KeptPlace {
            at: self
                .texts
                .place(commit, (&one.file, &one.function), one.line),
            line: one.line as usize,
            stands,
            asked: one.is_asked(),
            why: one.why().to_owned(),
        });
        let fine = fine.into_iter().map(|one| KeptPlace {
            at: self.texts.place(head, (&one.file, &one.function), one.line),
            line: one.line as usize,
            stands: KeptStands::Fine,
            asked: false,
            why: String::new(),
        });
        // Two places of one line are one to whoever reads it, and the worse one tells how it stands.
        for one in differs.chain(fine) {
            let asked = one.asked;
            let place = places.entry(one.at.clone()).or_insert_with(|| one.clone());
            if one.stands > place.stands {
                *place = KeptPlace {
                    asked: place.asked,
                    ..one
                };
            }
            place.asked |= asked;
        }
        Ok(Ran::Said(KeptSaid::Looked(places.into_values().collect())))
    }
}

impl KeptHanded {
    /// Reads one from `input`, and writes the [`KeptAnswer`] of each check on a line of `output` as it ends. One that the
    /// time does not reach has no line. Its clock starts before it loads the facts.
    pub fn answer(input: impl Read, mut output: impl Write) -> io::Result<()> {
        let since = Instant::now();
        let handed: KeptHanded = serde_json::from_reader(input)?;
        let KeptHanded {
            clone,
            base,
            head,
            checks,
            groups,
            time,
        } = handed;
        let mut tell = |check: &HandedCheck, said: KeptSaid| -> io::Result<()> {
            let answer = KeptAnswer {
                name: check.name.clone(),
                sum: check.sum.clone(),
                said,
            };
            serde_json::to_writer(&mut output, &answer)?;
            output.write_all(b"\n")?;
            output.flush()
        };
        let groups = match Groups::read(&groups) {
            Ok(groups) => groups,
            Err(why) => {
                let gap = Gap::Tool(format!("the groups of its repository: {why}"));
                return checks
                    .iter()
                    .try_for_each(|check| tell(check, KeptSaid::Not(gap.clone())));
            }
        };
        let (before, now) = (base.files.read(), head.files.read());
        let (base, head) = (base.commit, head.commit);
        let touched = Touched::between((&base, &before), (&head, &now), &clone)
            .map_err(io::Error::other)?;
        let ends = Ends {
            base: before,
            head: now,
            touched,
        };
        if let Some(gap) = ends.gap() {
            return checks
                .iter()
                .try_for_each(|check| tell(check, KeptSaid::Not(gap.clone())));
        }
        let runner = SteadyGit::default();
        let lent = LentRepo::empty(&runner, GIT)
            .and_then(|lent| lent.borrows_of(&clone))
            .map_err(io::Error::other)?;
        let mut running = Running {
            base: &Program::new(&ends.base.crates).lacking(ends.base.unseen()),
            head: &Program::new(&ends.head.crates)
                .lacking(ends.head.unseen())
                .changed_by(&ends.touched),
            groups: &groups,
            commits: (&base, &head),
            texts: Texts {
                lent: lent
                    .0
                    .at_most("the lines that the checks tell of", MOST_TEXTS),
                read: BTreeMap::new(),
            },
        };
        for check in &checks {
            let left = time.saturating_sub(since.elapsed());
            if left.is_zero() {
                break;
            }
            match running.run(&check.text, left).map_err(io::Error::other)? {
                Ran::Said(said) => tell(check, said)?,
                Ran::Late => {}
            }
        }
        Ok(())
    }

    /// What names what it answers: the order in which the checks run changes nothing of it.
    fn key(&self) -> serde_json::Result<Sum> {
        let mut same = self.clone();
        same.checks.sort_by(|one, other| one.name.cmp(&other.name));
        Ok(Sum::of(serde_json::to_vec(&same)?))
    }
}

/// The program that answers with [`KeptHanded::answer`], and its words.
#[derive(Clone, Debug)]
pub struct KeptProgram(pub Vec<String>);

impl Answers for KeptProgram {
    fn answer(&self, handed: Vec<u8>) -> Result<Done, RunError> {
        let within = KeptRuns::TIME + GRACE;
        let command = Command::new(self.0.iter().cloned(), within);
        System::default().run(&command.input(handed))
    }
}

/// What the daemon remembers of the runs of kept checks.
#[derive(Default)]
struct Memory {
    /// The answers in which each check ended, by what they were asked; the newest last.
    answers: VecDeque<(Sum, Vec<KeptAnswer>)>,
    /// The checks of a repository that the last run did not reach.
    late: BTreeMap<Repo, BTreeSet<KeptName>>,
}

impl Memory {
    fn told(&self, key: &Sum) -> Option<Vec<KeptAnswer>> {
        let same = self.answers.iter().find(|(of, _)| of == key);
        same.map(|(_, answers)| answers.clone())
    }
}

/// Runs kept checks, one process at a time.
pub struct KeptRuns {
    /// Starts the process.
    program: Arc<dyn Answers>,
    /// How long the checks of one change have together.
    time: Duration,
    memory: Mutex<Memory>,
    /// Whoever holds it runs the process.
    turn: Mutex<()>,
}

impl KeptRuns {
    /// How long the checks of one change have together, the load of the facts among it.
    pub const TIME: Duration = Duration::from_secs(20);

    /// Those of `program`, whose checks have `time` for one change.
    pub fn by(program: Arc<dyn Answers>, time: Duration) -> KeptRuns {
        KeptRuns {
            program,
            time,
            memory: Mutex::default(),
            turn: Mutex::default(),
        }
    }

    /// The code of `commit`, or why there is none; no reason where it waits for its build.
    fn end(
        (shelves, shelf): (&CodeShelves, &Shelf),
        commit: &Sha,
    ) -> Result<Result<End, Option<String>>, ShelfError> {
        // Of one that touches no code it is that of the commit that it starts from.
        let commit = shelves.coded_as(commit)?;
        if let Some(files) = shelves.files(&commit)? {
            return Ok(Ok(End { commit, files }));
        }
        let why = shelf.why(&commit)?;
        Ok(Err(why.map(|why| why.to_string())))
    }

    /// What each of the checks `of` the repository says of a change of ours from `start` to `last`, whose commits the clone
    /// has and whose code lies on the shelf. Where none could look, the gap says why; no gap where the last commit waits for
    /// its build.
    pub fn looks(
        &self,
        (repo, of): (&Repo, &RepoChecks),
        (clone, shelf): (&Path, &Shelf),
        (start, last): (&Sha, &Sha),
    ) -> Result<Result<Vec<KeptAnswer>, Option<Gap>>, LintError> {
        let shelves = CodeShelves::of(slice::from_ref(shelf))?;
        let by = (&shelves, shelf);
        let head = match KeptRuns::end(by, last)? {
            Ok(head) => head,
            Err(why) => {
                // What a change breaks is for its author to mend, whoever else can't build a head.
                let gap = match shelf.fault(last, Some(start))? {
                    Some(_) => Gap::Author,
                    None => Gap::Tool,
                };
                return Ok(Err(why.map(gap)));
            }
        };
        let base = match KeptRuns::end(by, start)? {
            Ok(base) => base,
            Err(why) => {
                let why = why.unwrap_or_else(|| NO_BASE.to_owned());
                return Ok(Err(Some(Gap::Base(why))));
            }
        };
        if head.commit == base.commit {
            // Nothing that a check reads differs.
            let looked = of.checks.iter().map(|check| KeptAnswer {
                name: check.name.clone(),
                sum: check.sum(),
                said: KeptSaid::Looked(Vec::new()),
            });
            return Ok(Ok(looked.collect()));
        }
        let answers = self.answers((repo, of), clone.to_owned(), (base, head));
        Ok(answers
            .map_err(|why| Some(Gap::Tool(format!("the process that runs it: {why}")))))
    }

    /// What the checks `of` the repository say of the change between `base` and `head`, which the one at `clone` holds.
    fn answers(
        &self,
        (repo, of): (&Repo, &RepoChecks),
        clone: PathBuf,
        (base, head): (End, End),
    ) -> Result<Vec<KeptAnswer>, serde_json::Error> {
        let late = self.memory.lock().whole().late.get(repo).cloned();
        let late = late.unwrap_or_default();
        let mut checks: Vec<_> = of.checks.iter().collect();
        checks.sort_by_key(|check| {
            let first = !late.contains(&check.name);
            (Reverse(check.strength), first)
        });
        let handed = KeptHanded {
            clone,
            base,
            head,
            checks: checks
                .into_iter()
                .map(|check| HandedCheck {
                    name: check.name.clone(),
                    sum: check.sum(),
                    text: check.text.clone(),
                })
                .collect(),
            groups: of.groups.clone(),
            time: self.time,
        };
        let key = handed.key()?;
        if let Some(told) = self.memory.lock().whole().told(&key) {
            return Ok(told);
        }
        let turn = self.turn.lock().whole();
        // Whoever had the turn before may have asked the same.
        if let Some(told) = self.memory.lock().whole().told(&key) {
            return Ok(told);
        }
        let done = self.program.answer(serde_json::to_vec(&handed)?);
        let (mut told, why) = match &done {
            Ok(done) => {
                // A line cut short is no answer.
                let lines = done.stdout.split_inclusive(|byte| *byte == b'\n');
                let whole = lines.filter(|line| line.ends_with(b"\n"));
                let told: Result<Vec<KeptAnswer>, _> =
                    whole.map(serde_json::from_slice).collect();
                let why = match done.clone().checked() {
                    Ok(_) => format!(
                        "the {} s that all kept checks have together ended before it did",
                        self.time.as_secs()
                    ),
                    Err(why) => format!("the process that runs it: {why}"),
                };
                (told?, why)
            }
            Err(why) => (Vec::new(), format!("the process that runs it: {why}")),
        };
        let reached: BTreeSet<&KeptName> = told.iter().map(|one| &one.name).collect();
        let missed = handed.checks.iter();
        let missed = missed.filter(|check| !reached.contains(&check.name));
        let missed: Vec<KeptAnswer> = missed
            .map(|check| KeptAnswer {
                name: check.name.clone(),
                sum: check.sum.clone(),
                said: KeptSaid::Not(Gap::Tool(why.clone())),
            })
            .collect();
        let mut memory = self.memory.lock().whole();
        let late = missed.iter().map(|one| one.name.clone()).collect();
        memory.late.insert(repo.clone(), late);
        let all_ended = missed.is_empty();
        told.extend(missed);
        if all_ended {
            memory.answers.push_back((key, told.clone()));
            if memory.answers.len() > ANSWERS {
                memory.answers.pop_front();
            }
        }
        drop(memory);
        drop(turn);
        Ok(told)
    }
}

/// `pr.kept`: what the kept checks of its repository say of the change between two commits.
pub struct KeptRoute;

impl Route for KeptRoute {
    const NAME: &'static str = "pr.kept";
    type Ask = LintAsk;
    type Answer = Kept;
    const WRITES: bool = false;
}

/// Answers [`KeptRoute`].
pub struct KeptServed {
    /// Has the copies, the indexes and the settings.
    pub linter: Linter,
    /// Tells whose the change is.
    pub reviewed: Arc<dyn Reviewed>,
    /// Runs the checks.
    pub runs: Arc<KeptRuns>,
}

impl Serves for KeptServed {
    type Route = KeptRoute;
    type Error = LintError;

    fn serve(&self, ask: LintAsk) -> Result<Kept, LintError> {
        let rules = KeptRules::of(&self.linter.build)?;
        let none = RepoChecks::default();
        let of = rules.of_repo(&ask.repo).unwrap_or(&none);
        let not = |origin: Origin, gap: Gap| Ok(Kept::none_of(of, origin, &gap));
        if of.checks.is_empty() {
            return not(Origin::NotKnown, Gap::NotYet(UNKNOWN.to_owned()));
        }
        let Some(open) = self.reviewed.under_review(&ask.repo) else {
            return not(Origin::NotKnown, Gap::NotYet(UNKNOWN.to_owned()));
        };
        let Some(asked) = ask.among(&open) else {
            return not(Origin::NotKnown, Gap::Tool(NOBODY.to_owned()));
        };
        let origin = asked.origin();
        if !origin.is_ours() {
            return not(origin, Gap::Tool(OUTSIDE.to_owned()));
        }
        let ends = (&ask.base, &ask.head);
        let copies = &self.linter.copies;
        let (clone, start) = copies.reading(&ask.repo, ends, |clone, start, _| {
            (clone.to_owned(), start.clone())
        })?;
        let shelf = Shelf::of(&self.linter.state, &ask.repo);
        let here = (&*clone, &shelf);
        let looked = self
            .runs
            .looks((&ask.repo, of), here, (&start, &ask.head))?;
        let checks = match looked {
            Ok(checks) => checks,
            Err(Some(gap)) => return not(origin, gap),
            Err(None) => {
                let gap = match HeadBuild::of(asked) {
                    HeadBuild::Soon => Gap::NotYet(NOT_YET.to_owned()),
                    HeadBuild::Pointed => Gap::NotYet(POINTED.to_owned()),
                    HeadBuild::Behind(before) => Gap::NotYet(format!(
                        "the kept checks have not looked yet: the daemon builds the change {before}"
                    )),
                    HeadBuild::Never => Gap::Tool(NOBODY.to_owned()),
                    HeadBuild::Not(why) => Gap::Tool(why),
                };
                return not(origin, gap);
            }
        };
        Ok(Kept {
            origin,
            checks,
            told: of.told(),
        })
    }
}
