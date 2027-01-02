//! The index: each piece of code that runs, and who names it.

use crate::{
    NoPart,
    flows::{
        CodeIn,
        CrateFlow,
        FlowName,
        Flows,
        Staged,
    },
    lints::Lints,
    missing::Missing,
    reader::Taken as _,
    remarks::Remarks,
    testcode::TestFiles,
    tests::Tests,
};
use co_core::{
    Sha,
    ShortSha as _,
};
use co_facts::{
    Given,
    Shape,
    ShapeField,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    io::Read,
    mem,
    ops::Not,
    path::PathBuf,
};

/// What makes an index, by a digest of its code: this crate without `apart`, the form of the facts and the clippies. It does not
/// cover the packages of other people, nor `co-core` and `co-sys` but for what tells deployed contracts from others: whoever has
/// an index made otherwise by a change there raises [`FORM`].
pub const MAKER: &str = env!("CO_CALLERS_CODE");

/// The number of the form in which a file holds an [`Index`]. An older version's file is read as long as its number is this.
pub(crate) const FORM: u32 = 10;

/// Who calls whom at one commit. Whoever renames, removes or adds a field here or in a type that it holds, or gives one
/// another sense, raises [`FORM`]: else an older file reads as if it held nothing there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    /// The commit.
    pub(crate) commit: Sha,
    /// Each function, constant and type, by its file and line.
    pub(crate) items: Vec<Item>,
    /// The files whose code was read, by the compiler where it is Rust; none where the indexer did not tell.
    #[serde(default)]
    pub(crate) files: Option<BTreeSet<String>>,
    /// What is missing from it wherever a change stands, a sentence each.
    #[serde(default)]
    pub(crate) gaps: Vec<String>,
    /// What the commit itself keeps the compiler from reading, a clause each, with why.
    #[serde(default)]
    pub(crate) unread: BTreeMap<String, String>,
    /// The same of what needs a folder that the commit's own `.gitignore` keeps out of it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) ignored: BTreeMap<String, String>,
    /// Where a program would stand that reads some of what is missing: nothing stands there.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) absent: BTreeSet<PathBuf>,
    /// Whether another try may give some of what is missing.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub(crate) later: bool,
    /// Whether that is for a loss of the machine that held it. The commit's [`Note`](crate::Note) keeps it.
    #[serde(skip)]
    pub(crate) is_lost: bool,
    /// The packages in the repository that are no members of its workspace, by their folders: none of their code was read.
    /// None where nothing was compiled.
    #[serde(default)]
    pub(crate) outside: Option<BTreeMap<String, String>>,
    /// Which files are tests by their place.
    #[serde(default)]
    pub(crate) test_files: TestFiles,
    /// What the lints find in its code; none where no compiler read any.
    #[serde(default)]
    pub(crate) lints: Option<Lints>,
    /// The types whose names clap or serde reads; none where nothing was compiled.
    #[serde(default)]
    pub(crate) shapes: Option<Vec<Shape>>,
    /// The code of its crates' functions, for the checks of it; none where nobody asked for it, as in an older version's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) flows: Option<Flows>,
    /// Its tests, until a shelf keeps them apart from it; none where nothing was compiled.
    #[serde(default, skip_serializing)]
    pub(crate) tests: Option<Tests>,
    /// What clippy says of the commit, until a shelf keeps it apart from it; none where no compiler looked at all of it.
    #[serde(default, skip_serializing)]
    pub(crate) remarks: Option<Remarks>,
    /// Where the build laid the files that `flows` names, until a shelf takes them.
    #[serde(skip)]
    pub(crate) staged: Option<Staged>,
    /// Who made it, by the place where it was kept.
    #[serde(skip)]
    pub(crate) source: Source,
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

/// An index with all that was found with it.
#[derive(Serialize)]
pub(crate) struct Whole<'i> {
    #[serde(flatten)]
    index: &'i Index,
    #[serde(skip_serializing_if = "Option::is_none")]
    tests: Option<&'i Tests>,
    #[serde(skip_serializing_if = "Option::is_none")]
    remarks: Option<&'i Remarks>,
}

impl<'i> Whole<'i> {
    /// That of `index`.
    pub(crate) fn of(index: &'i Index) -> Whole<'i> {
        Whole {
            index,
            tests: index.tests.as_ref(),
            remarks: index.remarks.as_ref(),
        }
    }
}

/// What an item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum What {
    /// A function or a method.
    Function,
    /// A type or a trait: whoever names it may meet a change of it.
    Type,
    /// A constant or a variable, which is read and not called.
    Value,
}

impl fmt::Display for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            What::Function => "function",
            What::Type => "type",
            What::Value => "value",
        })
    }
}

/// A function, a constant or a type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Item {
    /// Its name below its package.
    pub(crate) name: String,
    /// Where its name stands.
    pub(crate) at: Place,
    /// Its first line, its comment's.
    pub(crate) first: u32,
    /// Its last line.
    pub(crate) last: u32,
    /// What it is.
    pub(crate) what: What,
    /// Whether it is a test, or serves tests alone.
    pub(crate) test: bool,
    /// What a person or a program knows it as.
    pub(crate) entry: Option<(Kind, String)>,
    /// Whether the compiler left it out: it is for another system, or under a feature that is off.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub(crate) off: bool,
    /// Whether a test starts at this entry point.
    pub(crate) tested: bool,
    /// Who names it.
    pub(crate) callers: Vec<Call>,
    /// The variants and fields of a type, from the first line down; none of another item, of a type without any, and where the
    /// index does not tell, as an older version's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) parts: Option<Vec<TypePart>>,
}

/// A variant or a field of a type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypePart {
    /// Its name below its type, that of an enum's field behind the variant.
    pub name: String,
    /// The line of its name.
    pub line: u32,
    /// What it is.
    pub kind: PartKind,
    /// The items whose code names it, each by its number and the line.
    pub(crate) users: Vec<(u32, u32)>,
}

/// What a part of a type is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PartKind {
    /// A variant of an enum.
    Variant,
    /// A field that has a name.
    Field,
}

impl fmt::Display for PartKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PartKind::Variant => "variant",
            PartKind::Field => "field",
        })
    }
}

/// A place that names an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Call {
    /// The number of the item that does.
    pub(crate) by: u32,
    /// The line.
    pub(crate) line: u32,
    /// How sure it is that this item is meant.
    pub(crate) how: How,
}

/// How a caller names an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum How {
    /// By itself.
    Named,
    /// By the trait it belongs to, so that another type may be meant.
    Trait,
    /// By a type: that is what changed, or its trait is another repository's, whose code calls the function.
    Type,
    /// By a call of a contract whose code is chosen as that is deployed or called.
    Picked,
}

impl How {
    /// How far the caller stands from the item.
    pub(crate) fn steps(self) -> u32 {
        match self {
            How::Named | How::Trait | How::Picked => 1,
            How::Type => 3,
        }
    }

    /// Its place among several calls of one caller: the surest first.
    pub(crate) fn rank(self) -> (u32, bool) {
        (self.steps(), self != How::Named)
    }

    /// Whether a trait or a closure stands between, so that another code than the item, which is `what`, may be meant. Who names
    /// a changed type means it; who names the type of a function may run that by another repository's trait.
    pub(crate) fn unsure(self, what: What) -> bool {
        match self {
            How::Named => false,
            How::Trait | How::Picked => true,
            How::Type => what != What::Type,
        }
    }
}

/// The most places that are kept for programs which are not installed: contracts may name as many compilers as they like.
const MOST_ABSENT: usize = 60;

/// The most letters of a name that others wrote.
const LONGEST: usize = 240;
/// The most of what is said of a place of theirs.
const SAYS: usize = 1000;

/// A text that others wrote.
pub trait Cut {
    /// Its letters and the signs that stand in a name, a type, a route or a path, as many as a name may have.
    fn cut(&mut self);

    /// The same of a sentence on one line, which may have more of them and quotes code, backslashes too.
    fn cut_says(&mut self);
}

impl Cut for String {
    fn cut(&mut self) {
        let stays = |letter: &char| letter.is_seen() && *letter != '\\';
        if self.chars().count() > LONGEST || !self.chars().all(|letter| stays(&letter)) {
            *self = self.chars().filter(stays).take(LONGEST).collect();
        }
    }

    fn cut_says(&mut self) {
        // What stood on two lines stays two words.
        let on_one = self.chars().map(|letter| match letter {
            '\n' | '\r' | '\t' => ' ',
            letter => letter,
        });
        *self = on_one.filter(Seen::is_seen).take(SAYS).collect();
    }
}

/// A sign as a reader sees it.
trait Seen {
    /// Whether it is a letter, a digit or a sign of ASCII: any other may look like one of these, or like none.
    fn is_seen(&self) -> bool;
}

impl Seen for char {
    fn is_seen(&self) -> bool {
        self.is_alphanumeric() || (' '..='~').contains(self)
    }
}

/// What holds texts that others wrote.
pub(crate) trait EachText {
    /// Gives each of them to `mend`.
    fn each_text(&mut self, mend: &mut impl FnMut(&mut String));
}

impl EachText for Shape {
    fn each_text(&mut self, mend: &mut impl FnMut(&mut String)) {
        [&mut self.file, &mut self.name, &mut self.path]
            .into_iter()
            .chain(&mut self.derives)
            .for_each(&mut *mend);
        self.given.each_text(mend);
        self.fields.iter_mut().for_each(|one| one.each_text(mend));
        for variant in &mut self.variants {
            mend(&mut variant.name);
            variant.given.each_text(mend);
            let fields = variant.fields.iter_mut();
            fields.for_each(|one| one.each_text(mend));
        }
    }
}

impl EachText for ShapeField {
    fn each_text(&mut self, mend: &mut impl FnMut(&mut String)) {
        self.name.iter_mut().for_each(&mut *mend);
        mend(&mut self.of);
        self.holds.iter_mut().for_each(&mut *mend);
        self.given.each_text(mend);
    }
}

impl EachText for Vec<Given> {
    fn each_text(&mut self, mend: &mut impl FnMut(&mut String)) {
        for given in self {
            mend(&mut given.word);
            mend(&mut given.text);
            given.texts.iter_mut().for_each(&mut *mend);
            given.within.each_text(mend);
        }
    }
}

impl Index {
    /// Whether the compiler did not read `file`; not where the index does not tell.
    pub(crate) fn lacks(&self, file: &str) -> bool {
        self.files.as_ref().is_some_and(|read| !read.contains(file))
    }

    /// The index with each name cut: other people wrote them, and members read them in a question.
    pub(crate) fn cut(mut self) -> Index {
        let cut = |mut name: String| {
            name.cut();
            name
        };
        for item in &mut self.items {
            item.name.cut();
            item.at.file.cut();
            let parts = item.parts.iter_mut().flatten();
            parts.for_each(|part| part.name.cut());
            if let Some((_, known)) = &mut item.entry {
                known.cut();
            }
        }
        self.gaps.iter_mut().for_each(Cut::cut);
        for parts in [&mut self.unread, &mut self.ignored] {
            *parts = mem::take(parts)
                .into_iter()
                .map(|(part, why)| (cut(part), cut(why)))
                .collect();
        }
        self.files = self.files.map(|files| files.into_iter().map(cut).collect());
        self.outside = self.outside.map(|outside| {
            let outside = outside.into_iter();
            outside
                .map(|(folder, package)| (cut(folder), cut(package)))
                .collect()
        });
        self.tests = self.tests.map(Tests::cut);
        for CrateFlow {
            name,
            package,
            root,
            code,
            with_tests: _,
        } in self.flows.iter_mut().flatten()
        {
            [name, package, root].into_iter().for_each(Cut::cut);
            if let CodeIn::None(why) = code {
                why.cut_says();
            }
        }
        self
    }

    /// The files that hold the code of its crates.
    pub(crate) fn flow_names(&self) -> BTreeSet<FlowName> {
        let codes = self.flows.iter().flatten().map(|one| &one.code);
        codes
            .filter_map(|code| match code {
                CodeIn::File(name) => Some(name.clone()),
                CodeIn::None(_) => None,
            })
            .collect()
    }

    /// The index without the list of its tests, by which nobody is to pick any.
    pub fn without_tests(self) -> Index {
        Index {
            tests: None,
            ..self
        }
    }

    /// Tells that a part of the commit is missing: `what`, a sentence without its full stop, and `why`.
    pub(crate) fn leave_out(&mut self, what: String, why: NoPart) {
        self.gaps.push(format!("{what}: {why}."));
        self.miss(what, why);
    }

    /// Which of `files` something in its commit keeps from the compiler, each with why; none while another try may read more.
    pub(crate) fn keeps<'f>(
        &self,
        files: impl Iterator<Item = &'f String>,
    ) -> BTreeMap<String, String> {
        let keeps = |file: &String| {
            let mut unread = self.unread.iter();
            let (_, why) = unread.find(|(part, _)| {
                Missing::of(part).is_some_and(|part| part.covers(file))
            })?;
            let commit = self.commit.short_sha();
            let why = format!(
                "the compiler can't read it in {commit}, the commit before the change, by a fault of that commit: {why}"
            );
            Some((file.clone(), why))
        };
        match self.later {
            true => BTreeMap::new(),
            false => files.filter_map(keeps).collect(),
        }
    }

    /// The same without the line that tells it.
    pub(crate) fn miss(&mut self, what: String, why: NoPart) {
        match why {
            NoPart::InCommit(why) => {
                self.unread.insert(what, why);
            }
            NoPart::Ignored(why) => {
                self.ignored.insert(what, why);
            }
            NoPart::NotInstalled { absent, .. } => self.lack(absent),
            NoPart::NoNetwork(_) | NoPart::ForNow(_) => self.later = true,
        }
    }

    /// Notes that a program is not installed, which one of the paths `absent` would hold.
    fn lack(&mut self, absent: impl IntoIterator<Item = PathBuf>) {
        let room = MOST_ABSENT.saturating_sub(self.absent.len());
        self.absent.extend(absent.into_iter().take(room));
    }

    /// The same where it stays, since a later try gave less: it waits for the next one, and no more for a program that stands
    /// where it was looked for.
    pub(crate) fn waits_on(mut self) -> Index {
        self.later = true;
        self.absent.retain(|place| !place.is_taken());
        self
    }

    /// The same, where the machine was lost before all of it came.
    pub fn after_loss(mut self) -> Index {
        self.is_lost = true;
        self
    }

    /// Whether a part of it was lost for a cause that is not the commit's.
    pub fn is_lost(&self) -> bool {
        self.is_lost
    }

    /// Whether another try may give some of what is missing from it.
    pub fn may_grow(&self) -> bool {
        self.later
    }

    /// Whether it is made again: at a later try, or once a program is installed.
    pub(crate) fn is_part(&self) -> bool {
        self.later || !self.absent.is_empty()
    }

    /// What is missing from it, a sentence each, where it is made again.
    pub(crate) fn lacks_now(&self) -> Vec<String> {
        match self.is_part() {
            true => self.gaps.clone(),
            false => Vec::new(),
        }
    }

    /// Whether it read a file that `other` did not.
    pub(crate) fn reads_beyond(&self, other: &Index) -> bool {
        let read = self.files.iter().flatten();
        read.into_iter().any(|file| {
            !other
                .files
                .as_ref()
                .is_some_and(|files| files.contains(file))
        })
    }

    /// The commit it tells of.
    pub fn commit(&self) -> &Sha {
        &self.commit
    }

    /// Takes in `part`, what the reader of another language found in the same commit.
    pub(crate) fn join(&mut self, mut part: Index) {
        let before = u32::try_from(self.items.len()).unwrap_or(u32::MAX);
        self.items.extend(part.items.into_iter().map(|mut item| {
            for call in &mut item.callers {
                call.by = call.by.saturating_add(before);
            }
            item
        }));
        if let Some(files) = part.files {
            self.files.get_or_insert_default().extend(files);
        }
        if let Some(outside) = part.outside {
            self.outside.get_or_insert_default().extend(outside);
        }
        // Each reader tells of the settings that do not read.
        part.gaps.retain(|gap| !self.gaps.contains(gap));
        self.gaps.extend(part.gaps);
        self.unread.extend(part.unread);
        self.ignored.extend(part.ignored);
        self.lack(part.absent);
        self.later |= part.later;
        match (&mut self.lints, part.lints) {
            (Some(lints), Some(more)) => lints.join(more),
            (lints, more) => *lints = lints.take().or(more),
        }
        self.shapes = self.shapes.take().or(part.shapes);
        self.remarks = self.remarks.take().or(part.remarks);
        self.flows = self.flows.take().or(part.flows);
        self.staged = self.staged.take().or(part.staged);
    }

    /// The index as one file, with what a shelf keeps apart from it.
    pub fn written(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(&Whole::of(self))
    }

    /// The index that `file` holds. Its text is larger than the index itself, so it is parsed as it is read.
    pub fn read(file: impl Read) -> serde_json::Result<Index> {
        serde_json::from_reader(file)
    }
}
