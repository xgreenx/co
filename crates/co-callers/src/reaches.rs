//! What a change reaches.

use crate::Why;
use co_core::Sha;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::{
        BTreeMap,
        HashMap,
        HashSet,
    },
    fmt,
    ops::Range,
    path::Path,
};

/// A change, from `base` to `head` in the clone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked<'a> {
    /// The clone that holds both commits.
    pub clone: &'a Path,
    /// Where the change left `main`.
    pub base: Sha,
    /// The change's last commit.
    pub head: Sha,
}

/// What the index answers for a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The names it changes and who calls them.
    Reaches(Reaches),
    /// There is no index of the change's head.
    NoIndex {
        /// The head.
        head: Sha,
        /// Why, where that is known; else it waits for its build.
        why: Option<Why>,
    },
}

/// Who made an index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// The daemon, from the main branch.
    #[default]
    Run,
    /// A member, by hand.
    Member,
}

impl Source {
    pub(crate) fn is_run(&self) -> bool {
        *self == Source::Run
    }
}

/// The names a change changes and who calls them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaches {
    /// The commit whose index served.
    pub index: Sha,
    /// Who made that index.
    pub source: Source,
    /// The changed names.
    pub changed: Vec<Changed>,
    /// What the changed functions name and the change leaves as it is, each once.
    pub named: Vec<Named>,
    /// The functions that call the changed ones, those that call these behind them, and so on up the call stack, each once
    /// and none that the change alters itself.
    pub steps: Vec<Upward>,
    /// What names a changed type or reads a changed constant, and is not changed itself.
    pub users: Vec<Namer>,
    /// What names the type of a changed function that another repository's trait runs, as a `drop`: it may run that one, and is
    /// not changed itself.
    pub by_type: Vec<Namer>,
    /// What each changed file holds beside the changed names, by file and line, tests left out. First of each file stands what
    /// comes before its first item, such as its imports.
    pub outline: Vec<Named>,
    /// For each function that an added line calls one more that uses it, the shortest, each once: none that the change alters
    /// or that calls what it changes.
    pub other_users: Vec<Namer>,
    /// What is missing from the index for this change, a sentence each.
    pub gaps: Vec<String>,
}

impl Reaches {
    /// Why a way up may be missing here, a sentence each: the gaps, and each changed name whose callers are not known.
    pub fn lacks(&self) -> Vec<String> {
        let off = self
            .changed
            .iter()
            .filter(|one| one.off && one.ways.is_empty());
        let off = off.map(|one| {
            format!(
                "`{}` was not compiled where the index was made, so its callers are not known.",
                one.name
            )
        });
        self.gaps.iter().cloned().chain(off).collect()
    }

    /// The changed functions and types that are `among` those asked for.
    fn changed_among(&self, among: impl Fn(&Changed) -> bool) -> HashSet<Code<'_>> {
        let changed = self.changed.iter().filter(|one| among(one));
        changed.map(Changed::code).collect()
    }

    /// The callers of changed names that changed too and are `among` those asked for, which [`Reaches::steps`] leaves out, by
    /// file and line, each with those of the names that it uses. What calls itself alone is none.
    pub fn changed_callers(&self, among: impl Fn(&Changed) -> bool) -> Vec<Namer> {
        let changed = self.changed_among(among);
        let mut callers: HashMap<Code<'_>, Namer> = HashMap::new();
        for one in &self.changed {
            let others = one.callers.iter().map(|caller| &caller.step);
            for step in others.filter(|step| step.code() != one.code()) {
                if !changed.contains(&step.code()) {
                    continue;
                }
                let known = callers.entry(step.code()).or_insert_with(|| Namer {
                    step: step.clone(),
                    uses: Vec::new(),
                });
                known.joins(step.clone(), [one.name.clone()]);
            }
        }
        let mut callers: Vec<Namer> = callers.into_values().collect();
        callers.sort_by(|one, other| one.step.at.cmp(&other.step.at));
        callers
    }

    /// The changed names that have callers, each of which changed too and is `among` those asked for, or is one step up and
    /// `stands`. None is told whose callers are not known.
    pub fn with_all_callers(
        &self,
        among: impl Fn(&Changed) -> bool,
        stands: impl Fn(&Namer) -> bool,
    ) -> Vec<&Changed> {
        let near = self.steps.first().into_iter();
        let near = near.flat_map(|step| &step.callers);
        let near = near.filter(|one| stands(one));
        let mut stands = self.changed_among(among);
        stands.extend(near.map(|one| one.step.code()));
        let changed = self.changed.iter();
        let known = changed.filter(|one| !one.off && !one.callers.is_empty());
        known
            .filter(|one| {
                let mut callers = one.callers.iter();
                callers.all(|caller| stands.contains(&caller.step.code()))
            })
            .collect()
    }
}

/// What tells one function from all others: its file, its name and its first line. Two may have one name.
type Code<'a> = (&'a str, &'a str, u32);

/// A changed name that reaches more entry points than this has no trace of its own: it tells nothing of any one.
pub const WIDE: usize = 40;

/// The entry points that reach a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entries<'r> {
    /// Each once. First come those that a changed name with few entry points leads to, then old code before new, then the
    /// shorter trace.
    pub of: Vec<EntryTraces<'r>>,
    /// The changed names that more than [`WIDE`] of them reach, each with how many, those with a trace left out.
    pub wide: Vec<(&'r Changed, usize)>,
    /// How many further ones there are, at which no trace begins.
    pub elsewhere: usize,
}

/// An entry point with its traces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryTraces<'r> {
    /// The entry point.
    pub entry: &'r Entry,
    /// The shortest trace to each changed name that has one, in the order of [`Entries::of`].
    pub traces: Vec<Trace<'r>>,
    /// How many further changed names it reaches.
    pub others: usize,
}

/// The shortest way between an entry point and a changed name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace<'r> {
    /// The changed name.
    pub to: &'r Changed,
    /// The way.
    pub way: &'r Way,
}

impl Trace<'_> {
    /// Its place among others: the smaller, the more it tells.
    pub fn order(&self) -> (usize, bool, usize) {
        (self.to.ways.len(), self.to.new, self.way.through.len())
    }
}

impl Reaches {
    /// The entry points, with a trace to each of the names `stricter`; where it is empty, to each that is not
    /// [`WIDE`].
    pub fn entries(&self, stricter: &[String]) -> Entries<'_> {
        let has_trace = |changed: &Changed| match stricter {
            [] => changed.ways.len() <= WIDE,
            named => named.contains(&changed.name),
        };
        let mut reached: BTreeMap<(Kind, &str), EntryTraces<'_>> = BTreeMap::new();
        for to in &self.changed {
            for way in &to.ways {
                let one = reached
                    .entry((way.entry.kind, &way.entry.name))
                    .or_insert_with(|| EntryTraces {
                        entry: &way.entry,
                        traces: Vec::new(),
                        others: 0,
                    });
                if has_trace(to) {
                    one.traces.push(Trace { to, way });
                } else {
                    one.others += 1;
                }
            }
        }
        let all = reached.len();
        let mut of: Vec<EntryTraces<'_>> = reached
            .into_values()
            .filter(|one| !one.traces.is_empty())
            .collect();
        for one in &mut of {
            one.traces.sort_by_key(Trace::order);
        }
        of.sort_by_key(|one| one.traces.first().map(Trace::order));
        let wide = self
            .changed
            .iter()
            .filter(|changed| changed.ways.len() > WIDE && !has_trace(changed));
        Entries {
            elsewhere: all - of.len(),
            of,
            wide: wide.map(|changed| (changed, changed.ways.len())).collect(),
        }
    }
}

/// A name whose code changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    /// The name, below its crate: `duty::Duties::start`.
    pub name: String,
    /// Whether the change adds it.
    pub new: bool,
    /// Whether it is for another system or under a feature that was off where the index was made, so that who calls it is
    /// not known.
    pub off: bool,
    /// Where it stands at the change's head.
    pub at: Place,
    /// Its lines there, its comment and attributes included.
    pub body: Range<u32>,
    /// Everything that names it outside tests, each with its own way; none where no caller is known.
    pub callers: Vec<Caller>,
    /// How many functions and constants stand above it in all.
    pub above: usize,
    /// The shortest way up to each entry point, the shortest first; none where no entry point is known.
    pub ways: Vec<Way>,
}

impl Changed {
    fn code(&self) -> Code<'_> {
        (&self.at.file, &self.name, self.body.start)
    }
}

/// A name that a changed function uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// The name, below its crate.
    pub name: String,
    /// Where it stands at the change's head.
    pub at: Place,
    /// Its lines there, its comment and attributes included.
    pub body: Range<u32>,
    /// Whether a line that the change adds uses it; else only lines that stood there before.
    pub added: bool,
    /// Whether it is a type or a trait.
    pub is_type: bool,
}

impl Named {
    /// The name of what comes before the first item of a file.
    pub(crate) const HEAD: &str = "the head of the file";

    /// Whether it is what comes before the first item of its file.
    pub fn is_head(&self) -> bool {
        self.name == Named::HEAD
    }
}

/// One step up the call stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upward {
    /// The functions of this step, by file and line.
    pub callers: Vec<Namer>,
    /// The types that they name and nothing nearer to the change does.
    pub types: Vec<Named>,
}

/// What names others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Namer {
    /// It, at the first line that names one of them, and unsure where it is so for any of them.
    pub step: Step,
    /// The names that it uses, of those one step nearer to the change.
    pub uses: Vec<String>,
}

impl Namer {
    /// Adds that it uses `uses` too, as `step` tells of it.
    pub(crate) fn joins(&mut self, step: Step, uses: impl IntoIterator<Item = String>) {
        let unsure = self.step.unsure || step.unsure;
        self.uses.extend(uses);
        if step.at.line < self.step.at.line {
            self.step = step;
        }
        self.step.unsure = unsure;
    }
}

/// What names a changed name by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    /// Where.
    pub step: Step,
    /// The shortest way through it to an entry point; none where no entry point is known above it.
    pub way: Option<Way>,
}

/// One way from a changed name up to an entry point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    /// Where it ends.
    pub entry: Entry,
    /// Each caller from the changed name up to the entry point, that one last; none where the changed name is the entry
    /// point.
    pub through: Vec<Step>,
    /// Whether a test goes through it.
    pub tested: bool,
}

impl Way {
    /// Whether one of its steps is unsure.
    pub fn unsure(&self) -> bool {
        self.through.iter().any(|step| step.unsure)
    }
}

/// Where a person or a program comes into the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// What it is.
    pub kind: Kind,
    /// Its name.
    pub name: String,
    /// Where it stands.
    pub at: Place,
}

/// The kinds of entry points.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// A command that is typed.
    Command,
    /// A hook that another program starts.
    Hook,
    /// Work that is done at its hour.
    Duty,
    /// A question that a daemon or a server answers.
    Route,
    /// A button of a page.
    Button,
    /// A file whose form is read.
    FileForm,
    /// Work that goes on beside the rest, on a thread or a task of its own.
    Task,
    /// What a library calls by its trait, such as with a message, an event or a request.
    Handler,
    /// A function that a program in another language calls.
    Export,
    /// A public function of a library, whose callers are elsewhere.
    Public,
    /// What a contract does once, as it is deployed.
    Deployment,
}

/// As a sentence names it, before the entry point's name.
impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Kind::Command => "command",
            Kind::Hook => "hook",
            Kind::Duty => "duty",
            Kind::Route => "route",
            Kind::Button => "button",
            Kind::FileForm => "file read by",
            Kind::Task => "task",
            Kind::Handler => "handler",
            Kind::Export => "exported function",
            Kind::Public => "public function",
            Kind::Deployment => "deployment by",
        })
    }
}

/// A caller on a way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The caller's name, below its crate.
    pub name: String,
    /// Where it calls the step before it.
    pub at: Place,
    /// Its lines at the change's head, its comment and attributes included.
    pub body: Range<u32>,
    /// Whether the call goes through a trait or a closure, so that another code may be meant.
    pub unsure: bool,
}

impl Step {
    fn code(&self) -> Code<'_> {
        (&self.at.file, &self.name, self.body.start)
    }
}

/// A line of a file.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Place {
    /// The file's path in the repository.
    pub file: String,
    /// The line, counted from 1.
    pub line: u32,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A path may hold a line break: it stays on the line of its place.
        write!(f, "{}:{}", self.file.escape_debug(), self.line)
    }
}
