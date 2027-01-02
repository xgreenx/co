//! A change as the text that its reviewer reads: what it is for, each changed function whole, who calls what it changes, its
//! tests, and what it rests on. What has no room so stands by its changed lines, or by a line that names it. The text stands in
//! parts, each of a size that one command prints whole.

use std::{
    borrow::Cow,
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
    },
    ffi::OsStr,
    fmt::{
        self,
        Write as _,
    },
    fs,
    io,
    mem,
    num::NonZeroUsize,
    ops::Range,
    path::{
        Path,
        PathBuf,
    },
};

use co_callers::{
    Answer,
    Changed,
    Files,
    Named,
    Namer,
    Place,
    Reaches,
};
use co_core::{
    CodeAt,
    Env,
    PullRequestRef,
    Refusal,
    ReviewLength,
    Sha,
    System,
    TestPath as _,
    WholeSteps,
};
use co_sys::OwnFolder as _;

use crate::{
    change::Checkout,
    kept::{
        Chunk,
        CodeAbove,
        Held,
        Known,
        KnownPiece,
        Lines,
        Patch,
        Said,
        Since,
        Text,
        code::{
            List,
            News,
            Printing,
        },
        mark,
    },
};

mod block;
mod by_name;
mod items;
mod left;
mod mixed;
mod outside;
mod runs;

pub use block::{
    Block,
    Blocks,
};
pub use by_name::{
    ByName,
    Level,
    ToldCode,
    Wanted,
};
use left::{
    Left,
    Prints,
};
use mixed::Mixed;
pub use mixed::Patches;
pub use outside::{
    Cuts,
    Outside,
};

/// The title of the callers that changed too and stand in the change.
const IN_CHANGE: &str = "Callers that changed too, whose code stands above in the change";
/// The title of the callers in changed files whose code the change leaves out, or shows in part.
const NOT_SHOWN: &str =
    "Callers that changed too, whose code does not stand whole in the change";
/// The most bytes that stand here of a line longer than a part.
const LINE: usize = 4000;
/// What the name of each part ends with, behind its number.
const ENDING: &str = "-of-the-change.md";
/// What the name of the file ends with that says of a part that it was printed: one for each, so that two calls that print
/// at once write no file together.
const PRINTED: &str = "-of-the-change.printed";
/// The bytes of an output that no part takes: a shell may greet before it, and a line before and behind it tells which part
/// it is.
const AROUND: usize = 2_000;
/// The most bytes that the files take which the change names and leaves as they are.
const NAMED: usize = 30_000;
/// The most bytes of a file that stands whole behind the change, and of the patch that takes a file away: its reader would
/// open the rest.
const SMALL: usize = 20_000;
/// The bytes that the first lines of a change longer than a review take, which say what of it is named and how the code around
/// it is read.
const FRAME: usize = 2_000;
/// How many names a line tells of those that its function uses.
const USES: usize = 4;
/// The title of what names the type of such a function: it may run that one.
const BY_TYPE: &str =
    "What names the type of a function that another repository's trait runs, as a `drop`";
/// The part of the room that lines take at most in the place of code, one of so many.
const LINES: usize = 8;
/// The least part of the room beside the changed lines, in hundredths, that the rest of the changed functions takes before
/// the code around the change does.
const FUNCTIONS: usize = 75;

/// How much one command prints into a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Printed {
    /// The most bytes that a program shows whole of a command's output.
    shown: usize,
}

impl Printed {
    /// The variable that says how many characters of an output a session shows. It stands under `env` in the settings that
    /// raise that, beside Claude Code's `bashOutputMaxChars`, so that a session has both or none. Claude Code's own variable
    /// `BASH_MAX_OUTPUT_LENGTH` raises nothing by itself, so it is no such word.
    pub const VARIABLE: &str = "CO_OUTPUT_SHOWN";
    /// What a session shows that does not say it.
    pub const LEAST: usize = 30_000;
    /// The most that Claude Code shows, whatever its settings say.
    pub const MOST: usize = 128_000;

    /// By what the session with the variables `env` says; the least where that is no number.
    pub fn of(env: &Env) -> Printed {
        let said = env.0.get(OsStr::new(Printed::VARIABLE));
        Printed::said(said.and_then(|said| said.to_str()))
    }

    /// By the text `said` of the variable; the least where that is no number.
    pub fn said(said: Option<&str>) -> Printed {
        let said = said.and_then(|said| said.trim().parse().ok());
        Printed {
            shown: said
                .unwrap_or(Printed::LEAST)
                .clamp(Printed::LEAST, Printed::MOST),
        }
    }

    /// The most of a command's output that the session shows whole.
    pub fn shown(self) -> usize {
        self.shown
    }

    /// Whether a session whose settings give `limit` as Claude Code's `bashOutputMaxChars` shows less than this.
    pub fn is_past(self, limit: Option<usize>) -> bool {
        self.shown > limit.unwrap_or(Printed::LEAST).min(Printed::MOST)
    }

    /// The bytes that `line` of a file takes, with its number before it and its end.
    pub fn line(line: &str) -> usize {
        line.len() + 9
    }

    /// The most bytes of one part.
    pub fn part(self) -> usize {
        self.shown.saturating_sub(AROUND)
    }

    /// The same once `taken` bytes of the output are given away.
    pub fn without(self, taken: usize) -> Printed {
        Printed {
            shown: self.shown.saturating_sub(taken),
        }
    }
}

/// What the names of files end with whose bytes nobody reads as text: pictures, fonts, sound, films, archives, what a compiler
/// wrote, and the keys and proofs of a circuit.
const NO_TEXT: [&str; 35] = [
    "7z", "avif", "bmp", "br", "bz2", "dylib", "eot", "gif", "gz", "heic", "icns", "ico",
    "jar", "jpeg", "jpg", "key", "mov", "mp3", "mp4", "otf", "pdf", "png", "proof", "so",
    "tar", "tiff", "ttf", "vk", "wasm", "wav", "webm", "webp", "woff", "woff2", "zip",
];

/// The text of a change, in its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    parts: Vec<String>,
}

/// How the changed functions stand in a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Functions {
    /// Each whole.
    #[default]
    Whole,
    /// Some by their changed lines alone.
    Some,
    /// All by their changed lines alone, since the change is longer than a review.
    Lines,
}

/// What a text is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    About,
    Left,
    Change,
    Plain,
    Lined,
    Called,
    Callers,
    Types,
    Heads,
    Tests,
    Named,
    Above,
    Lines,
}

impl fmt::Display for Section {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Section::About => "What it is for, and what was found before",
            Section::Left => {
                "What the change holds besides, named for its size: nothing below shows it"
            }
            Section::Change => {
                "The change, each changed function whole, deleted files too; each line behind its number in \
                 the file, for `file:line`"
            }
            Section::Plain => {
                "The change, its functions whole as far as there is room, deleted files too; each line behind its \
                 number in the file, for `file:line`"
            }
            Section::Lined => {
                "The change by its changed lines, deleted files too; each line behind its number in the file, for \
                 `file:line`"
            }
            Section::Called => "What the changed functions call, whole",
            Section::Callers => "Who calls what it changes, whole",
            Section::Types => {
                "The types that the changed functions and their callers name"
            }
            Section::Heads => {
                "The heads of the changed files"
            }
            Section::Tests => "Its tests and test data",
            Section::Named => "Files that it names and leaves as they are",
            Section::Above => "Further up the call stack",
            Section::Lines => "Told by a line each: open what you need",
        })
    }
}

/// A part of a text that lies in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// What stands in it.
    pub text: String,
    /// Which it is, from 1.
    pub number: usize,
    /// How many the text has.
    pub of: usize,
    /// How many bytes all of them take.
    pub size: u64,
}

/// The parts of a text as they are filled.
struct Parts {
    whole: Vec<String>,
    last: String,
    /// The most bytes of one.
    most: usize,
    /// The head of the section, until its first text stands behind it.
    head: String,
}

impl Parts {
    /// None yet, each to take `most` bytes.
    fn empty(most: usize) -> Parts {
        Parts {
            whole: Vec::new(),
            last: String::new(),
            most,
            head: String::new(),
        }
    }

    /// Begins another part.
    fn close(&mut self) {
        if !self.last.is_empty() {
            self.whole.push(mem::take(&mut self.last));
        }
    }

    /// Begins `section`.
    fn begin(&mut self, section: Section) {
        self.head = format!("\n## {section}\n\n");
    }

    /// Adds `text` to the last part.
    fn put(&mut self, text: &str) {
        self.last += &mem::take(&mut self.head);
        self.last += text;
    }

    /// Whether the last part takes `bytes` more.
    fn takes(&self, bytes: usize) -> bool {
        self.last.len() + self.head.len() + bytes <= self.most
    }

    /// Adds `text`, all of it in one part where it fits in one; a longer one is cut between two lines. Of a line that no
    /// part takes its beginning stands here.
    fn add(&mut self, text: &str) {
        if !self.takes(text.len()) {
            self.close();
        }
        if self.takes(text.len()) {
            return self.put(text);
        }
        for line in text.split_inclusive('\n') {
            if !self.takes(line.len()) {
                self.close();
            }
            if self.takes(line.len()) {
                self.put(line);
                continue;
            }
            let (begins, rest) = line.split_at(line.floor_char_boundary(LINE));
            let cut = format!(
                "{begins} … {} bytes more of this line in the file\n",
                rest.len()
            );
            self.put(&cut);
        }
    }

    /// Adds `texts` that belong together: they begin a part where the one before has no room for all and a part has.
    fn add_together(&mut self, texts: &[String]) {
        let size: usize = texts.iter().map(|text| text.len()).sum();
        if size <= self.most && !self.takes(size) {
            self.close();
        }
        for text in texts {
            self.add(text);
        }
    }

    /// The same texts line by line, so that each part but the last is full.
    fn filled(&self) -> Parts {
        let mut filled = Parts::empty(self.most);
        let texts = self.whole.iter().chain([&self.last]);
        for line in texts.flat_map(|text| text.split_inclusive('\n')) {
            filled.add(line);
        }
        filled
    }

    /// The one of the two that has fewer parts, `filled` where that saves one.
    fn or_fewer(self, filled: Parts) -> Parts {
        match filled.count() < self.count() {
            true => filled,
            false => self,
        }
    }

    /// How many there are.
    fn count(&self) -> usize {
        self.whole.len() + usize::from(!self.last.is_empty())
    }

    /// The texts of all, in the fewest parts: each reading of one is a call. A text that fits into a part stands in two only
    /// where that saves one.
    fn done(self) -> Vec<String> {
        let filled = self.filled();
        let mut fewest = self.or_fewer(filled);
        fewest.close();
        fewest.whole
    }
}

/// Git as a command begins with it, which finds the commit in the daemon's copy at this place, else in the clone where it is typed.
#[derive(Clone, Copy, Debug, Default)]
struct Git<'a>(Option<&'a Path>);

impl fmt::Display for Git<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let copy = self.0.map(|copy| copy.display().to_string());
        match copy.as_deref().and_then(|copy| shlex::try_quote(copy).ok()) {
            Some(copy) => write!(f, "git -C {copy}"),
            None => f.write_str("git"),
        }
    }
}

/// The patch of one file.
pub(crate) struct OfFile<'d> {
    path: &'d str,
    pub(crate) text: &'d str,
}

impl<'d> OfFile<'d> {
    /// Those of `diff` by folder.
    pub(crate) fn all(diff: &'d str) -> Vec<OfFile<'d>> {
        let mut starts: Vec<usize> = diff
            .match_indices("\ndiff --git ")
            .map(|(at, _)| at + 1)
            .collect();
        if diff.starts_with("diff --git ") {
            starts.insert(0, 0);
        }
        let ends = starts.iter().skip(1).copied().chain([diff.len()]);
        let texts = starts.iter().zip(ends);
        let texts = texts.filter_map(|(start, end)| diff.get(*start..end));
        let mut files: Vec<OfFile<'d>> = texts
            .map(|text| {
                let head = text.lines().next().unwrap_or_default();
                let file = OfFile { path: head, text };
                let path = Patch::path(text).or_else(|| file.said("rename to "));
                OfFile {
                    path: path.unwrap_or(head),
                    text,
                }
            })
            .collect();
        files.sort_by_key(OfFile::folder);
        files
    }

    /// The paths that `files` change: of a renamed one the path it had, too.
    fn touched<'a>(files: &'a [OfFile<'d>]) -> impl Iterator<Item = &'d str> + 'a {
        files.iter().flat_map(|file| {
            let old = file.said("rename from ");
            [file.path].into_iter().chain(old)
        })
    }

    fn folder(&self) -> &'d str {
        self.path.rsplit_once('/').map_or("", |(folder, _)| folder)
    }

    /// The patch as it is read: of a file of [`NO_TEXT`] that holds a zero byte, its head and how long the patch is. Code with
    /// such a byte still runs, whatever its name, so its reader sees all of any other file. Of a long file that goes, how many
    /// lines it had, and the command of `git` that prints them.
    fn shown(&self, git: Git<'_>) -> Cow<'d, str> {
        if self.says("deleted file mode") && self.text.len() > SMALL {
            let lines = self.text.lines().filter(|line| line.starts_with('-'));
            let blob = self.head().lines().find_map(|line| {
                let (blob, _) = line.strip_prefix("index ")?.split_once("..")?;
                Some(blob)
            });
            return Cow::Owned(format!(
                "{}the file goes, and its {} lines are left out: `{git} show {}` prints them\n",
                self.head(),
                // One of them names the file.
                lines.count().saturating_sub(1),
                blob.unwrap_or("<its blob>")
            ));
        }
        if !self.text.contains('\0') {
            return Cow::Borrowed(self.text);
        }
        if !self.is_no_text() {
            let code = self.text.replace('\0', "\\0");
            return Cow::Owned(format!(
                "this file holds a zero byte, written \\0 here:\n{code}"
            ));
        }
        Cow::Owned(format!(
            "{}a binary file, whose patch of {} bytes is left out: open {} in the clone\n",
            self.head(),
            self.text.len(),
            self.path
        ))
    }

    /// The same with the numbers of its lines, as it is printed.
    fn laid(&self, git: Git<'_>) -> String {
        Chunk::with_numbers(&self.shown(git))
    }

    /// Whether its name ends as that of a file of [`NO_TEXT`]. A name that git writes in quotes ends with one.
    fn is_no_text(&self) -> bool {
        let name = self.path.strip_suffix('"').unwrap_or(self.path);
        let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
        NO_TEXT.iter().any(|one| one.eq_ignore_ascii_case(ending))
    }

    /// What git says of the file before its first change.
    fn head(&self) -> &'d str {
        let ends = self.text.find("\n@@").map_or(self.text.len(), |at| at + 1);
        self.text.get(..ends).unwrap_or(self.text)
    }

    /// Whether a line of its head begins with `words`.
    fn says(&self, words: &str) -> bool {
        self.head().lines().any(|line| line.starts_with(words))
    }

    /// The path behind `words` in a line of its head; none where git writes it in quotes.
    fn said(&self, words: &str) -> Option<&'d str> {
        let mut lines = self.head().lines();
        let path = lines.find_map(|line| line.strip_prefix(words))?;
        (!path.starts_with('"')).then_some(path)
    }

    /// The words of the lines that stand in the file now, each a run of the signs that paths are made of.
    fn words(&self) -> impl Iterator<Item = &'d str> {
        let lines = self.text.get(self.head().len()..).unwrap_or_default();
        let lines = lines.lines().filter(|line| line.starts_with(['+', ' ']));
        let is_sign = |c: char| c.is_alphanumeric() || "._-/".contains(c);
        let words = lines.flat_map(move |line| line.split(move |c| !is_sign(c)));
        words.map(|word| word.trim_end_matches('.'))
    }

    /// The path in `paths` that `word` stands for in this file: from the top, from its folder, or by its last two names at
    /// least where one path alone ends so.
    fn named<'p>(&self, word: &str, paths: &'p Paths) -> Option<&'p str> {
        let word = word.trim_start_matches("../").trim_start_matches("./");
        if !word.contains(['.', '/']) {
            return None;
        }
        let beside = format!("{}/{word}", self.folder());
        let found = paths.all.get(word).or_else(|| paths.all.get(&beside));
        found.map(String::as_str).or_else(|| {
            let (_, name) = word.rsplit_once('/')?;
            let ending = format!("/{word}");
            let named = paths.by_name.get(name).into_iter().flatten();
            let mut ends = named.filter(|path| path.ends_with(&ending));
            let one = ends.next()?;
            ends.next().is_none().then_some(one.as_str())
        })
    }

    /// The patch as lines; none for one that is not read line by line, whose text [`OfFile::shown`] gives.
    fn lines(&self) -> Option<Patch<'d>> {
        // Git answers nothing about a path that is not read as git has it.
        let has = Patch::path(self.text).is_some()
            && self.text.contains("\n@@ ")
            && matches!(self.shown(Git::default()), Cow::Borrowed(_));
        has.then(|| self.patch())
    }

    fn patch(&self) -> Patch<'d> {
        Patch {
            path: self.path,
            head: self.head(),
            text: self.text,
        }
    }
}

/// The changed functions whose code stands in the patches of a change.
struct Patched<'d> {
    /// The files whose patches show each function that changed.
    files: HashSet<&'d str>,
    /// What the other patches show: those of files that are cut, and of renamed ones. To the index each function there is
    /// changed, also one that the rename leaves as it was.
    others: Lines,
}

impl<'d> Patched<'d> {
    /// By the patches of the `changed` files, of which something is `cut`.
    fn of(changed: &[OfFile<'d>], cut: &[(&str, usize)]) -> Patched<'d> {
        let is_cut = |file: &OfFile<'_>| cut.iter().any(|(path, _)| *path == file.path);
        let (others, files): (Vec<_>, Vec<_>) = changed
            .iter()
            .partition(|file| file.says("rename from ") || is_cut(file));
        let mut known = Known::default();
        others.iter().for_each(|file| known.shows(file.patch()));
        Patched {
            files: files.iter().map(|file| file.path).collect(),
            others: known.lines,
        }
    }

    fn shows(&self, one: &Changed) -> bool {
        let file = one.at.file.as_str();
        let mut lines = one.body.clone();
        let is_whole = !lines.is_empty()
            && lines.all(|line| {
                usize::try_from(line).is_ok_and(|line| self.others.has(file, line))
            });
        is_whole || self.files.contains(file)
    }
}

/// The paths of a commit.
struct Paths {
    all: BTreeSet<String>,
    by_name: BTreeMap<String, Vec<String>>,
}

impl Paths {
    fn of(listed: Vec<String>) -> Paths {
        let mut by_name: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for path in &listed {
            let name = path.rsplit_once('/').map_or(&**path, |(_, name)| name);
            by_name
                .entry(name.to_owned())
                .or_default()
                .push(path.clone());
        }
        Paths {
            all: listed.into_iter().collect(),
            by_name,
        }
    }
}

impl Reading {
    /// Of what is told `about` a change, its `diff`, and what stands `beside` it, in parts of what is `printed` at once.
    pub fn of(about: &str, diff: &str, beside: &Beside, printed: Printed) -> Reading {
        let mut parts = Parts::empty(printed.part());
        parts.begin(Section::About);
        parts.add(
            &[&beside.since, &beside.too_long, &beside.callers_here, about].concat(),
        );
        if !beside.left.is_empty() {
            parts.begin(Section::Left);
            beside.left.iter().for_each(|text| parts.add(text));
        }
        let diff = beside.change.as_deref().unwrap_or(diff);
        let git = Git(beside.copy.as_deref());
        let (tests, code): (Vec<OfFile<'_>>, Vec<OfFile<'_>>) = OfFile::all(diff)
            .into_iter()
            .partition(|file| file.path.is_test());
        let patches = |parts: &mut Parts, files: &[OfFile<'_>]| {
            for folder in files.chunk_by(|one, other| one.folder() == other.folder()) {
                let texts: Vec<String> =
                    folder.iter().map(|file| file.laid(git)).collect();
                parts.add_together(&texts);
            }
        };
        parts.begin(match beside.functions {
            Functions::Whole => Section::Change,
            Functions::Some => Section::Plain,
            Functions::Lines => Section::Lined,
        });
        patches(&mut parts, &code);
        let stands = |parts: &mut Parts, section, texts: &[String]| {
            if !texts.is_empty() {
                parts.begin(section);
                texts.iter().for_each(|text| parts.add(text));
            }
        };
        stands(&mut parts, Section::Called, &beside.called);
        stands(&mut parts, Section::Callers, &beside.callers);
        stands(&mut parts, Section::Types, &beside.types);
        stands(&mut parts, Section::Heads, &beside.heads);
        if !tests.is_empty() {
            parts.begin(Section::Tests);
            patches(&mut parts, &tests);
        }
        if !beside.named.is_empty() {
            parts.begin(Section::Named);
            for (path, code) in &beside.named {
                parts.add(&format!("### {path}\n\n{code}\n"));
            }
        }
        stands(&mut parts, Section::Above, &beside.above);
        stands(&mut parts, Section::Lines, &beside.lines);
        if !beside.left_out.is_empty() {
            parts.add(&format!(
                "\nLeft out here for their size:\n{}",
                beside.left_out
            ));
        }
        Reading {
            parts: parts.done(),
        }
    }

    /// Its parts, in the order they are read.
    pub fn parts(&self) -> &[String] {
        &self.parts
    }

    /// The same with `text` behind it, all in one part where it fits in one: it begins a part where the last has no room for it,
    /// and the parts before are filled where that saves it one.
    pub fn ending(mut self, text: &str, printed: Printed) -> Reading {
        let mut parts = Parts::empty(printed.part());
        parts.last = self.parts.pop().unwrap_or_default();
        parts.whole = self.parts;
        let mut filled = parts.filled();
        for parts in [&mut parts, &mut filled] {
            parts.add(text);
        }
        let mut parts = parts.or_fewer(filled);
        parts.close();
        Reading { parts: parts.whole }
    }

    /// The part `number`, from 1, of the text that lies in `folder`; none where it has none such.
    pub fn part(folder: &Path, number: NonZeroUsize) -> io::Result<Option<Part>> {
        let paths = Reading::files(folder)?;
        let parts = paths
            .iter()
            .filter(|path| Reading::number(path, ENDING).is_some());
        let sizes = parts
            .map(|path| Ok(path.metadata()?.len()))
            .collect::<io::Result<Vec<_>>>()?;
        if number.get() > sizes.len() {
            return Ok(None);
        }
        Ok(Some(Part {
            text: fs::read_to_string(folder.join(format!("{number}{ENDING}")))?,
            number: number.get(),
            of: sizes.len(),
            size: sizes.iter().sum(),
        }))
    }

    /// How the change itself begins in the text that lies in `folder`, at most `most` characters: behind what is told about it. Empty
    /// where no text lies there.
    pub fn change(folder: &Path, most: usize) -> io::Result<String> {
        let heads = [
            Section::Change,
            Section::Plain,
            Section::Lined,
            Section::Tests,
        ]
        .map(|section| format!("\n## {section}\n\n"));
        for number in (1..).map_while(NonZeroUsize::new) {
            let Some(Part { text, .. }) = Reading::part(folder, number)? else {
                break;
            };
            let begins = heads
                .iter()
                .filter_map(|head| Some(text.find(head)? + head.len()));
            if let Some(change) = begins.min().and_then(|at| text.get(at..)) {
                return Ok(change.chars().take(most).collect());
            }
        }
        Ok(String::new())
    }

    /// Writes each part to a file of `folder`, in place of those of another text, and gives the files in their order.
    pub fn write(&self, folder: &Path) -> io::Result<Vec<PathBuf>> {
        folder.make_own()?;
        Reading::clear(folder)?;
        let files = (1..).zip(&self.parts).map(|(number, part)| {
            let path = folder.join(format!("{number}{ENDING}"));
            fs::write(&path, part)?;
            Ok(path)
        });
        files.collect()
    }

    /// Takes a text away, `folder` too where nothing else lies in it. One that is not there is away already.
    pub fn remove(folder: &Path) -> io::Result<()> {
        let emptied = Reading::clear(folder).and_then(|()| fs::remove_dir(folder));
        emptied.or_else(|error| match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty => Ok(()),
            _ => Err(error),
        })
    }

    /// Writes down that the part `number` of the text in `folder` was printed.
    pub fn prints(folder: &Path, number: usize) -> io::Result<()> {
        fs::write(folder.join(format!("{number}{PRINTED}")), "")
    }

    /// The parts of the text in `folder` that were not printed yet; none where no text lies there.
    pub fn unprinted(folder: &Path) -> io::Result<BTreeSet<usize>> {
        let paths = Reading::files(folder)?;
        let of = |ending| {
            let numbers = paths
                .iter()
                .filter_map(|path| Reading::number(path, ending));
            numbers.collect::<BTreeSet<usize>>()
        };
        Ok(&of(ENDING) - &of(PRINTED))
    }

    /// The files in `folder`; none where there is no such folder.
    fn files(folder: &Path) -> io::Result<Vec<PathBuf>> {
        match fs::read_dir(folder) {
            Ok(files) => files.map(|file| Ok(file?.path())).collect(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    /// Takes the parts of a text out of `folder`, with what says that they were printed.
    fn clear(folder: &Path) -> io::Result<()> {
        for path in Reading::files(folder)? {
            if [ENDING, PRINTED]
                .iter()
                .any(|ending| Reading::number(&path, ending).is_some())
            {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    /// The number of the part whose file `path` is, by its `ending`: anything else in the folder is somebody's own.
    fn number(path: &Path, ending: &str) -> Option<usize> {
        let name = path.file_name()?.to_str()?;
        name.strip_suffix(ending)?.parse().ok()
    }
}

/// What stands beside a change in the commit it leads to. Each text of a list stands in one part where it fits in one and that
/// takes no part more.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Beside {
    /// For a reader who holds an earlier look: since when the text tells, and how it is read; else empty.
    pub since: String,
    /// What stands in place of the patches with each function whole: for such a reader what is new to them, else the patches
    /// with the functions whole that have room.
    pub change: Option<String>,
    /// The daemon's copy that holds the commit, as [`Head::copy`] has it.
    pub copy: Option<PathBuf>,
    /// What the reader of the text has of the commit.
    pub known: Known,
    /// How the changed functions stand in it.
    pub functions: Functions,
    /// That something of the change is left out for its length, and how much; else empty.
    pub too_long: String,
    /// What of such a change stands by its name alone, file by file, each with its size and what prints it.
    pub left: Vec<String>,
    /// Which changed names have all their callers here, and how many callers are left out for the length; empty where
    /// there is neither.
    pub callers_here: String,
    /// The functions that the changed ones call.
    pub called: Vec<String>,
    /// The functions that call what it touches, and what of that is not known.
    pub callers: Vec<String>,
    /// The types that the changed functions and their direct callers name.
    pub types: Vec<String>,
    /// The heads of the changed files, where the settings ask for them.
    pub heads: Vec<String>,
    /// The functions two steps up the call stack and more, each step with its types.
    pub above: Vec<String>,
    /// What is told by its place alone.
    pub lines: Vec<String>,
    /// The path and the lines of each small file that its lines name and it leaves as it is, such as a script.
    pub named: Vec<(String, String)>,
    /// Each file that was left out of these, since it is long: a line with its size and the command that prints it.
    pub left_out: String,
}

/// How long a review may be, and what of it is taken.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    /// The most of a whole review.
    pub length: ReviewLength,
    /// Up to which step up the call stack callers stand whole; none where the change stands alone, with nothing of the code
    /// around it.
    pub callers: Option<WholeSteps>,
    /// The bytes that its other texts take, such as the form.
    pub taken: usize,
}

impl Room {
    /// The bytes of `diff` as it is read, its commands typed with `git`, with the other texts.
    fn with(&self, diff: &str, git: Git<'_>) -> usize {
        let files = OfFile::all(diff);
        let own: usize = files.iter().map(|file| file.laid(git).len()).sum();
        own + self.taken
    }
}

/// The commit that a change leads to.
#[derive(Clone, Copy, Debug)]
pub struct Head<'a> {
    /// A clone that holds it.
    pub clone: &'a Checkout,
    /// The commit.
    pub commit: &'a Sha,
    /// The change's request.
    pub pr: &'a PullRequestRef,
    /// The daemon's copy that holds it, which git reads from any folder; none where that lacks it.
    pub copy: Option<&'a Path>,
}

impl Head<'_> {
    /// What stands there beside `diff`, by what `answer` says of its code. Where that lacks something the text says so: a name
    /// without callers may have some. The code beside it stands whole as far as `room` goes, what is nearest to the change first, and
    /// callers up to the step that it names; each caller further up is told by its place.
    /// Of its functions the most that have room stand whole.
    /// It is chosen the same for a reader who has what is `held`, and only what is new to them is told.
    pub fn beside<'d>(
        &self,
        diff: impl Into<Patches<'d>>,
        answer: Option<&Answer>,
        room: Room,
        held: Option<&Held>,
    ) -> Result<Beside, Refusal> {
        let patches: Patches<'d> = diff.into();
        let most = room.length.bytes();
        let git = Git(self.copy);
        // Beside a change whose changed lines alone take all of the room nothing has any.
        let is_long = room.with(patches.plain, git) > most;
        let is_alone = room.callers.is_none() || is_long;
        let changed = OfFile::all(patches.whole);
        let touched: BTreeSet<&str> = OfFile::touched(&changed).collect();
        let steps = room.callers.unwrap_or(WholeSteps::UpTo(0));
        let known = match answer {
            Some(Answer::Reaches(reaches)) => Some(reaches),
            Some(Answer::NoIndex { .. }) | None => None,
        };
        let at = Files {
            clone: self.clone.path(),
            commit: self.commit,
            runner: &System::default(),
        };
        let mut around = known.filter(|_| !is_alone).cloned();
        if let Some(around) = &mut around {
            around.cut(|files| at.texts(files).map_err(Refusal::of))?;
        }
        let reaches = around.as_ref();
        let groups = reaches
            .map(|reaches| {
                let mut groups = Group::all(reaches, steps);
                let heads = reaches.heads.iter().filter(|_| room.length.outline());
                let title = "Heads of the changed files";
                groups.push(Group::named(Section::Heads, title, heads));
                groups.retain(|group| !group.pieces.is_empty());
                groups
            })
            .unwrap_or_default();
        let (beyond, groups): (Vec<_>, Vec<_>) =
            groups.into_iter().partition(|group| group.is_beyond(steps));
        let calls = groups.iter().flat_map(|group| &group.pieces);
        let paths = Paths::of(at.paths().map_err(Refusal::of)?);
        let named = match is_alone {
            true => Vec::new(),
            false => Head::named(&changed, &paths),
        };
        let sizes = at.sizes(named.iter().copied()).map_err(Refusal::of)?;
        let mut small = NAMED;
        let (named, left_out): (Vec<&str>, Vec<&str>) =
            named.into_iter().partition(|path| {
                let size = sizes.get(path).and_then(|size| usize::try_from(*size).ok());
                let size = size.filter(|size| *size <= SMALL);
                let left = size.and_then(|size| small.checked_sub(size));
                small = left.unwrap_or(small);
                left.is_some()
            });
        let wanted: BTreeSet<&str> = calls
            .map(|piece| piece.at.file.as_str())
            .chain(named.iter().copied())
            .chain(held.into_iter().flat_map(Held::followed))
            .collect();
        let texts = at.texts(wanted).map_err(Refusal::of)?;
        let left_out = left_out.into_iter().map(|path| {
            let size = sizes.get(path).copied().unwrap_or_default();
            let command = self.prints(path, None);
            let command = command.map(|command| format!(": `{command}`"));
            format!("- {path}, {size} bytes{}\n", command.unwrap_or_default())
        });
        let left_out: Vec<String> = left_out.collect();

        let users = reaches.map(|reaches| Group::users(reaches, room.length));
        let users = users.unwrap_or_default();
        let named_size = NAMED - small;
        let mut mixed = Mixed::of(patches, self);
        let marked = mixed.text();
        let shown = Shown::of(&OfFile::all(&marked));
        let free = most.saturating_sub(room.with(&marked, git) + named_size);
        let around = groups.iter().map(|group| shown.size(group, &texts));
        let lines = users.iter().chain(&beyond).map(Group::size_of_lines);
        let around: usize = around.chain(lines).sum();
        if !is_long {
            // What the code around the change leaves goes to the functions too.
            mixed.fill((free / 100 * FUNCTIONS).max(free.saturating_sub(around)));
        }
        let cut = mixed.cut();
        let prints = Prints {
            head: self,
            git,
            from: patches.from,
        };
        let by_names = match is_long {
            true => Some(self.left(patches.plain, prints, room, held)?),
            false => None,
        };
        let diff: Cow<'_, str> = match (&by_names, cut.is_empty()) {
            (Some(left), _) => Cow::Owned(left.text()),
            (None, true) => Cow::Borrowed(patches.whole),
            (None, false) => Cow::Owned(mixed.text()),
        };
        let changed = OfFile::all(&diff);
        let own = room.with(&diff, git);
        let too_long = match &by_names {
            Some(left) => self.names_left(left, room.with(patches.plain, git), room),
            None => self.cut_told(&cut, held.is_some()),
        };
        let mut shown = Shown::of(&changed);
        let free = most.saturating_sub(own + named_size);
        let InLines {
            told: users,
            mut unnamed,
        } = Group::all_in_lines(&users, free / LINES);
        // The index knows the callers in generated files too, which `diff` leaves out.
        let patched = Patched::of(&changed, &cut);
        let changed_callers = |shown: bool| {
            let callers = reaches.map(|reaches| {
                reaches.changed_callers(|one| patched.shows(one) == shown)
            });
            callers.unwrap_or_default()
        };
        let (not_shown, in_change) = (changed_callers(false), changed_callers(true));
        let not_shown = Group::changed_callers(NOT_SHOWN, &not_shown);
        unnamed += not_shown
            .iter()
            .map(|group| group.unnamed(free / LINES))
            .sum::<usize>();
        let in_change = Group::changed_callers(IN_CHANGE, &in_change);
        let changed_callers: Vec<Group<'_>> =
            not_shown.into_iter().chain(in_change).collect();
        let changed_callers = Group::all_in_lines(&changed_callers, free / LINES).told;
        let complete = |stands: &dyn Fn(&Namer) -> bool| {
            let left = free / LINES;
            reaches.and_then(|reaches| Head::complete(reaches, &patched, stands, left))
        };
        let taken = users
            .iter()
            .chain(&changed_callers)
            .map(|one| one.text.len());
        let taken =
            taken.sum::<usize>() + complete(&|_| true).map_or(0, |told| told.len());
        let left = free.saturating_sub(taken);
        let is_near = |group: &&Group<'_>| group.step == Some(OfStep::Callers(1));
        // The direct callers and what stands before them take their room first, then the places of those further up, then all
        // other code.
        let lines_left = left / LINES;
        let lines: usize = groups.iter().map(Group::size_of_lines).sum();
        let further: Vec<&Group<'_>> = beyond
            .iter()
            .filter(|group| group.is_of_callers())
            .collect();
        let frames: usize = further.iter().map(|group| group.size_of_frame()).sum();
        let near = groups.iter().position(|group| is_near(&group));
        let near = groups.iter().take(near.map_or(0, |at| at + 1)).cloned();
        let near_left = left.saturating_sub(frames + lines.min(lines_left));
        let (near, _) = shown.whole(near.collect(), &texts, (near_left, lines_left));
        let near = near.iter().map(|group| shown.size(group, &texts));
        let first = near.sum::<usize>() + lines.min(lines_left);
        let left_places = left.saturating_sub(first + frames);
        let places = Group::all_in_lines(further.iter().copied(), left_places).told;
        let told: usize = places.iter().map(|one| one.text.len()).sum();
        let left_code = left.saturating_sub(told);
        let (whole, short) = shown.whole(groups, &texts, (left_code, lines_left));
        let (whole, short) = (Group::joined(whole), Group::joined(short));
        let near = short.iter().find(is_near);
        // The lines of the groups before it take their room first.
        let before = short.iter().take_while(|group| !is_near(group));
        let before = Group::all_in_lines(before, lines_left).told;
        let before: usize = before.iter().map(|one| one.text.len()).sum();
        let near_place = further.iter().copied().find(is_near);
        unnamed +=
            near.map_or(0, |group| group.unnamed(lines_left.saturating_sub(before)));
        unnamed += near_place.map_or(0, |group| group.unnamed(left_places));
        let count = |group: Option<&Group<'_>>| group.map_or(0, |one| one.pieces.len());
        let near_whole: HashSet<(&str, u32)> = whole
            .iter()
            .filter(is_near)
            .flat_map(|group| &group.pieces)
            .map(|piece| (piece.at.file.as_str(), piece.body.start))
            .collect();
        let stands = |one: &Namer| {
            // Of a script a part stands.
            !one.step.at.is_script_of(&one.step.name)
                && near_whole.contains(&(one.step.at.file.as_str(), one.step.body.start))
        };
        let callers_here = [
            is_alone.then(|| self.alone(known)),
            complete(&stands),
            Head::by_level(count(near_place)),
            self.cut(count(near), unnamed),
        ];
        let callers_here: Vec<String> = callers_here.into_iter().flatten().collect();

        let mut known = Known::default();
        let mut since = held.map(Since::of);
        let change = since.as_mut().map(|since| {
            let files = changed.iter().filter_map(|file| match file.lines() {
                Some(patch) => since.tells_patch(patch),
                None => (!since.knows(&file.shown(Git::default())))
                    .then(|| file.text.to_owned()),
            });
            files.collect::<String>()
        });
        let functions = match (&by_names, cut.is_empty()) {
            (Some(_), _) => Functions::Lines,
            (None, false) => Functions::Some,
            (None, true) => Functions::Whole,
        };
        let is_cut = functions != Functions::Whole;
        let change = change.or_else(|| is_cut.then(|| diff.to_string()));
        let named_left: Option<Vec<String>> = by_names.map(|left| {
            left.said().for_each(|said| shown.known.tells_of(&said));
            left.told(prints)
        });
        let named_left = named_left.unwrap_or_default();
        for file in &changed {
            match file.lines() {
                Some(patch) => known.shows(patch),
                None => {
                    known.told.insert(mark(&file.shown(Git::default())));
                }
            }
        }
        shown.since = since;

        // Each takes from the lines what those before it show, in the order of the text.
        let of = |section: Section, shown: &mut Shown| -> Vec<String> {
            let groups = whole.iter().filter(|group| group.section == section);
            let told = groups.flat_map(|group| group.told(&texts, shown, &short));
            told.collect()
        };
        let called = of(Section::Called, &mut shown);
        let callers = match (answer, reaches) {
            _ if is_alone => Vec::new(),
            (_, Some(reaches)) => Head::unknown(reaches),
            (Some(Answer::NoIndex { why: Some(why), .. }), None) => {
                vec![self.untold(why)]
            }
            (Some(_), None) => {
                vec![self.untold(&"the index of this commit is not built yet")]
            }
            (None, None) => vec![self.untold(&"nobody follows this repository's code")],
        };
        let callers = callers.into_iter().map(Text::from);
        let mut callers = shown.untold(callers.chain(changed_callers));
        callers.extend(of(Section::Callers, &mut shown));
        let types = of(Section::Types, &mut shown);
        let heads = of(Section::Heads, &mut shown);
        let named = named.into_iter().filter_map(|path| {
            let text = texts.get(path)?;
            let code = shown.adds(path, text, 1..text.lines().count() + 1)?;
            Some((path.to_owned(), code))
        });
        let named = named.collect();
        let above = of(Section::Above, &mut shown);
        let mut lines = users;
        if !short.is_empty() {
            let from = short.iter().find_map(|group| match group.step {
                Some(OfStep::Callers(step)) => Some(step),
                Some(OfStep::Types(_)) | None => None,
            });
            let from = from.map(|step| format!(", callers from step {step} up on"));
            lines.push(format!(
                "\nWith the code of what follows the review would be longer than {} tokens, so a line stands for each as far as \
                 there is room{}. `co callers of {}` prints the ways up.\n",
                room.length.tokens_in(most),
                from.unwrap_or_default(),
                self.pr
            )
            .into());
            lines.extend(Group::all_in_lines(&short, lines_left).told);
        }
        if let (WholeSteps::UpTo(last), false) = (steps, further.is_empty()) {
            let names = further.iter().flat_map(|group| &group.pieces);
            lines.push(format!(
                "\nCallers stand whole here up to step {last} by the level that is set, not for the length. Each one further up \
                 stands by the place of its call: {}, prints it whole.\n",
                self.code_of(names.map(|piece| piece.name))
            )
            .into());
            lines.extend(places);
        }
        let lines = shown.untold(lines);
        let callers_here = shown.untold(callers_here.into_iter().map(Text::from));
        let callers_here = callers_here.concat();
        let left_out = shown.untold(left_out.into_iter().map(Text::from)).concat();

        let pieces = |groups: &[Group<'_>]| -> Vec<KnownPiece> {
            let pieces = groups.iter().flat_map(|group| &group.pieces);
            let placed = pieces.filter(|piece| piece.body.start > 0);
            placed.map(KnownPiece::from).collect()
        };
        let whole_pieces = pieces(&whole);
        let view = [whole_pieces.clone(), pieces(&short), pieces(&beyond)].concat();
        known.pieces.extend(whole_pieces);
        known.told.extend(shown.known.told);
        known.placed = shown.known.placed;
        known.changed = touched.iter().map(|path| (*path).to_owned()).collect();
        let mut begins = String::new();
        if let Some(mut since) = shown.since {
            // Nothing is known here of what stands around a change that is shown alone.
            let around = (!is_alone).then_some(&*view);
            // What came into a file of the change stands in its patch, or is named for its size.
            let mut texts = texts;
            texts.retain(|file, _| {
                functions != Functions::Lines || !touched.contains(&**file)
            });
            callers.extend(since.follows(around, &texts, &mut shown.lines));
            callers.extend(since.taken_back(&touched));
            known.pieces = since.pieces(&view, known.pieces);
            for (path, lines) in &since.held().lines.0 {
                for line in &lines.0 {
                    shown.lines.add(path, *line);
                }
            }
            begins = since.begins(self.pr, !named_left.is_empty());
        }
        known.lines = shown.lines;
        Ok(Beside {
            since: begins,
            change,
            copy: self.copy.map(Path::to_owned),
            known,
            functions,
            too_long,
            left: named_left,
            callers_here,
            called,
            callers,
            types,
            heads,
            above,
            lines,
            named,
            left_out,
        })
    }

    /// What of the change `plain`, which is longer than `room`, stands by its changed lines and what by its name.
    fn left<'d>(
        &self,
        plain: &'d str,
        prints: Prints<'_>,
        room: Room,
        held: Option<&Held>,
    ) -> Result<Left<'d>, Refusal> {
        let files = OfFile::all(plain);
        let at = Files {
            clone: self.clone.path(),
            commit: self.commit,
            runner: &System::default(),
        };
        let texts = at.texts(Left::reads(&files)).map_err(Refusal::of)?;
        let most = room.length.bytes().saturating_sub(room.taken + FRAME);
        let count = files.len();
        Left::of(files, &texts, prints, held, most).ok_or_else(|| {
            Refusal::new(format!(
                "it is too huge for a review. It touches {count} files, and a review of {} tokens has no room for a line on each. So \
                 this tool can't be used for it: hand in no verdict, and tell the team lead by `co msg send {}#team-lead --ask \
                 --body-file -`",
                room.length.tokens_in(room.length.bytes()),
                self.pr
            ))
        })
    }

    /// What the first lines say of a change of `own` bytes with its other texts, of which something `left` for the length.
    fn names_left(&self, left: &Left<'_>, own: usize, room: Room) -> String {
        let tokens = |bytes| room.length.tokens_in(bytes);
        let named = match left.count() {
            (0, _) => String::new(),
            (files, size) => format!(
                " Of {files} files something stands by its name alone, about {} tokens in all: \"{}\" names each, and the \
                 commands there print it whole, {}. For one alone put its lines behind the path.",
                tokens(size),
                Section::Left,
                self.typed_in()
            ),
        };
        format!(
            "The change and its form alone take about {} tokens, more than the {} of one review. So its functions stand here by \
             their changed lines alone.{named}\n\n",
            tokens(own),
            tokens(room.length.bytes()),
        )
    }

    /// What the first lines say where something of the change is `cut` for the length; empty where nothing is.
    /// Whoever `knows` an earlier look reads new lines alone, whose heads name no command.
    fn cut_told(&self, cut: &[(&str, usize)], knows: bool) -> String {
        let pieces: usize = cut.iter().map(|(_, count)| count).sum();
        if pieces == 0 {
            return String::new();
        }
        let command = match knows {
            true => format!("For each `{}`", self.prints_any()),
            false => "The command in the head of each".to_owned(),
        };
        format!(
            "For the length of a review {pieces} changed places in {} files stand here by their changed lines alone. {command} \
             prints its functions whole, {}.\n\n",
            cut.len(),
            self.typed_in()
        )
    }

    /// What stands before the callers: what of them is not known, and which of the changed names have none.
    fn unknown(reaches: &Reaches) -> Vec<String> {
        let mut told: Vec<String> = reaches
            .lacks()
            .iter()
            .map(|lack| format!("- {lack}\n"))
            .collect();
        let alone = reaches.changed.iter().filter(|one| one.callers.is_empty());
        let alone: Vec<String> = alone
            .map(|one| format!("`{}` {}", one.name, one.at))
            .collect();
        if !alone.is_empty() {
            told.push(format!(
                "\nno caller outside tests is known of: {}\n",
                alone.join(", ")
            ));
        }
        told
    }

    /// Which changed names have all their callers here, in what is `patched` or, as `stands` says, one step up, as many as
    /// `left` bytes take; none where there is no such name or no room.
    fn complete(
        reaches: &Reaches,
        patched: &Patched<'_>,
        stands: impl Fn(&Namer) -> bool,
        mut left: usize,
    ) -> Option<String> {
        let all = reaches.with_all_callers(|one| patched.shows(one), stands);
        let names = all.iter().map_while(|one| {
            let name = format!("`{}`", one.name);
            left = left.checked_sub(name.len() + 2)?;
            Some(name)
        });
        let names: Vec<String> = names.collect();
        if names.is_empty() {
            return None;
        }
        let more = match all.len() - names.len() {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let lacks = match reaches.gaps.is_empty() {
            true => String::new(),
            false => format!(
                " What the index does not read is told under \"{}\".",
                Section::Callers
            ),
        };
        Some(format!(
            "Every caller outside tests that the index knows of these stands here with its code, so search for none: {}{more}.\
             {lacks}\n\n",
            names.join(", ")
        ))
    }

    /// The command that prints code of the commit, before its names and places: it needs no clone. Another commit may begin with
    /// the same signs, so it has the full id.
    fn code(&self) -> String {
        CodeAt {
            repo: &self.pr.repo,
            commit: self.commit,
        }
        .command()
    }

    /// Where a command that prints code at the commit is typed: without a copy there it reads a clone alone.
    fn typed_in(&self) -> String {
        match self.copy {
            Some(_) => "typed in any folder".to_owned(),
            None => format!("typed in a clone of {}", self.pr.repo),
        }
    }

    /// The command that prints the file at `path`: its `lines`, or where none are given all of it.
    /// The change named the file, so the shell gets it as one word; none where it can't be one.
    fn prints(&self, path: &str, lines: Option<&str>) -> Option<String> {
        let lines = lines.map(|lines| format!(":{lines}"));
        let place = format!("{path}{}", lines.unwrap_or_default());
        let place = shlex::try_quote(&place).ok()?;
        Some(format!("{} {place}", self.code()))
    }

    /// The same for a place that its reader fills in.
    fn prints_any(&self) -> String {
        format!("{} <file>:<line>", self.code())
    }

    /// The command that prints the code of the first of `names`, ready to run. The reviewed code chose them, so the shell gets
    /// each as one word; one that can't be a word is left out.
    fn code_of<'n>(&self, names: impl Iterator<Item = &'n str>) -> String {
        let names = names.filter_map(|name| shlex::try_quote(name).ok());
        let names: Vec<_> = names.take(USES).collect();
        let names = match names.is_empty() {
            true => "<name>".to_owned(),
            false => names.join(" "),
        };
        format!("`{} {names}`, {}", self.code(), self.typed_in())
    }

    /// That nothing of the code around the change stands here, and what prints it for the names that `known` has.
    fn alone(&self, known: Option<&Reaches>) -> String {
        let names = known.into_iter().flat_map(|reaches| &reaches.changed);
        format!(
            "The change stands here without the code around it: {}, prints a function whole with the places that call it, and \
             `--around` adds the callers whole, its types and its tests.\n\n",
            self.code_of(names.map(|one| one.name.as_str()))
        )
    }

    /// That so many direct callers stand by their places, since the level takes none whole.
    fn by_level(places: usize) -> Option<String> {
        (places > 0).then(|| {
            format!(
                "By the level that is set the code of {places} direct callers is left out: their places stand under \"{}\".\n\n",
                Section::Lines
            )
        })
    }

    /// That the code of so many callers is left out for the length, and that so many are not even named; none where all is
    /// here.
    fn cut(&self, without_code: usize, unnamed: usize) -> Option<String> {
        let code = format!("the code of {without_code} direct callers");
        let lines = format!("{unnamed} that call or use what changes, not even named");
        let left_out = [(without_code, code), (unnamed, lines)];
        let left_out = left_out.into_iter().filter(|(count, _)| *count > 0);
        let left_out: Vec<String> = left_out.map(|(_, told)| told).collect();
        (!left_out.is_empty()).then(|| {
            format!(
                "Left out for the length of a review: {}. `co callers of {} --names` prints all of them.\n\n",
                left_out.join("; "),
                self.pr
            )
        })
    }

    /// What stands in the place of the callers, `why` they are not known.
    fn untold(&self, why: &dyn fmt::Display) -> String {
        format!(
            "not known here: {why}. `co callers of {}` tells it later\n",
            self.pr
        )
    }

    /// The path of each file that a line of the `changed` code names and none of them is, each once, as it comes.
    fn named<'p>(changed: &[OfFile<'p>], paths: &'p Paths) -> Vec<&'p str> {
        let mut told: BTreeSet<&str> = changed.iter().map(|file| file.path).collect();
        let code = changed.iter().filter(|file| !file.path.is_test());
        let named =
            code.flat_map(|file| file.words().filter_map(|word| file.named(word, paths)));
        named.filter(|path| told.insert(*path)).collect()
    }
}

/// What a text shows of a commit already, so that it shows nothing twice.
struct Shown<'h> {
    /// The lines of its files.
    lines: Lines,
    /// What it told beside code.
    known: Known,
    /// What its reader holds of an earlier look.
    since: Option<Since<'h>>,
    /// What its reader holds of the code of a folder.
    above: Option<&'h CodeAbove>,
    /// What it printed of that.
    printing: Printing,
}

impl<'h> Shown<'h> {
    /// What the patches of the `changed` files show.
    fn of(changed: &[OfFile<'_>]) -> Shown<'h> {
        let mut known = Known::default();
        let patches = changed.iter().filter_map(OfFile::lines);
        patches.for_each(|patch| known.shows(patch));
        Shown {
            lines: known.lines,
            known: Known::default(),
            since: None,
            above: None,
            printing: Printing::default(),
        }
    }

    /// Those of `texts` that its reader was not told at an earlier look. They have all of them now.
    fn untold<'t>(&mut self, texts: impl IntoIterator<Item = Text<'t>>) -> Vec<String> {
        let texts: Vec<Text<'t>> = texts.into_iter().collect();
        for Text { text, of } in &texts {
            match of {
                Some(of) => self.known.tells_of(of),
                None => {
                    self.known.told.insert(mark(text));
                }
            }
        }
        match &self.since {
            Some(since) => since.untold(texts),
            None => texts.into_iter().map(|text| text.text).collect(),
        }
    }

    /// Whether its reader was told the head of `piece` in `section` at an earlier look. They are now.
    fn tells_again(&mut self, section: Section, piece: &Piece<'_>) -> bool {
        let mut head = piece.said();
        head.said.insert_str(0, &format!("{section}\n"));
        let again = self
            .since
            .as_ref()
            .is_some_and(|since| since.knows_of(&head));
        self.known.tells_of(&head);
        again
    }

    /// Those of `lines` of `text`, which the file at `path` holds, that stand nowhere before, each with its number: so no
    /// line of a file reads as a head of the text. A word tells where the others are left out; none where all are.
    fn adds(&mut self, path: &str, text: &str, lines: Range<usize>) -> Option<String> {
        if let Some(above) = self.above
            && let News::Since(news) = above.tells((path, text), &lines, &mut self.lines)
        {
            self.printing.spares = true;
            return news;
        }
        if let Some(since) = &mut self.since {
            return since.tells((path, text), lines, &mut self.lines);
        }
        let count = lines.len();
        let numbered = (1..).zip(text.lines()).skip(lines.start.saturating_sub(1));
        let mut code = String::new();
        let mut before = None;
        let above = |code: &mut String, last: Option<usize>| {
            if let Some(last) = last {
                let _ = writeln!(code, "        … up to line {last}, shown above");
            }
        };
        let mut adds = false;
        for (number, line) in numbered.take(count) {
            if !self.lines.add(path, number) {
                before = Some(number);
                continue;
            }
            above(&mut code, before.take());
            let _ = writeln!(code, "{number:>6}  {line}");
            adds = true;
        }
        above(&mut code, before);
        adds.then_some(code)
    }

    /// What of `groups` stands whole within `left` bytes, and the others, whose lines take `lines_left` of them. What has no
    /// room leaves it to those behind it. A step above the direct callers stands whole or not at all, and nothing of one above
    /// a step that does not: without the callers between it explains little. Of any other group each piece is taken by itself,
    /// in the order that the index has it.
    fn whole<'g>(
        &self,
        groups: Vec<Group<'g>>,
        texts: &BTreeMap<String, String>,
        (left, lines_left): (usize, usize),
    ) -> (Vec<Group<'g>>, Vec<Group<'g>>) {
        let mut lines: usize = groups.iter().map(Group::size_of_lines).sum();
        let mut taken = 0;
        let mut is_cut = false;
        let (mut whole, mut short) = (Vec::new(), Vec::new());
        for group in groups {
            let head = group.head().len();
            let is_near = matches!(group.step, Some(OfStep::Callers(1)));
            let is_step = group.step.is_some() && !is_near;
            let parts = match is_step {
                true => vec![group],
                false => group.split().collect(),
            };
            // The head stands once over those that stand whole, and once over the lines of the others.
            let (mut own_head, mut has_short) = (head, false);
            for part in parts {
                let own = part.head().len();
                let of_lines = part.size_of_lines();
                let others = match is_step {
                    true => lines - of_lines,
                    false => lines - (of_lines - own),
                };
                let with = taken + own_head + self.size(&part, texts) - own;
                let fits = with + others.min(lines_left) <= left;
                if fits && !(is_cut && is_step) {
                    (lines, taken, own_head) = (others, with, 0);
                    whole.push(part);
                } else {
                    is_cut |= is_step || is_near;
                    has_short = true;
                    short.push(part);
                }
            }
            if !has_short && !is_step {
                lines -= head;
            }
        }
        (whole, short)
    }

    /// The bytes that the code of `group` takes behind the change, with its heads.
    fn size(&self, group: &Group<'_>, texts: &BTreeMap<String, String>) -> usize {
        let code = |piece: &Piece<'_>| -> usize {
            let text = texts.get(&piece.at.file).map_or("", String::as_str);
            if let Some(above) = self.above {
                let at = (piece.at.file.as_str(), text);
                let mut shown = Lines::default();
                if let News::Since(news) = above.tells(at, &piece.lines(), &mut shown) {
                    return news.map_or(0, |news| news.len());
                }
            }
            let lines = (1..).zip(text.lines());
            let lines = lines.skip(piece.lines().start.saturating_sub(1));
            let lines = lines.take(piece.lines().len());
            let file = &piece.at.file;
            let new = lines.filter(|(number, _)| !self.lines.has(file, *number));
            new.map(|(_, line)| Printed::line(line)).sum()
        };
        group.size_of_lines() + group.pieces.iter().map(code).sum::<usize>()
    }
}

/// A function or a type that stands beside a change.
#[derive(Clone, Debug)]
struct Piece<'a> {
    name: &'a str,
    /// Where it is defined, or where it names what is nearer to the change.
    at: &'a Place,
    body: &'a Range<u32>,
    /// What it uses of that, as its head tells it.
    uses: String,
}

impl<'a> Piece<'a> {
    fn named(one: &'a Named) -> Piece<'a> {
        Piece {
            name: &one.name,
            at: &one.at,
            body: &one.body,
            uses: String::new(),
        }
    }

    fn namer(one: &'a Namer) -> Piece<'a> {
        let names: Vec<String> = one
            .uses
            .iter()
            .take(USES)
            .map(|name| format!("`{name}`"))
            .collect();
        let more = match one.uses.len().saturating_sub(USES) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let unsure = match one.step.unsure {
            true => ", by a trait or a closure",
            false => "",
        };
        Piece {
            name: &one.step.name,
            at: &one.step.at,
            body: &one.step.body,
            uses: format!(" uses {}{more}{unsure}", names.join(", ")),
        }
    }

    /// Its head without the number of its line.
    fn said(&self) -> Said<'a> {
        Said {
            path: &self.at.file,
            line: usize::try_from(self.at.line).unwrap_or_default(),
            said: format!("`{}`{}", self.name, self.uses),
        }
    }

    fn lines(&self) -> Range<usize> {
        Piece::lines_of(self.body)
    }

    fn lines_of(body: &Range<u32>) -> Range<usize> {
        let line = |line: u32| usize::try_from(line).unwrap_or_default();
        line(body.start)..line(body.end)
    }
}

impl From<&Piece<'_>> for KnownPiece {
    fn from(piece: &Piece<'_>) -> KnownPiece {
        KnownPiece {
            file: piece.at.file.clone(),
            name: piece.name.to_owned(),
            lines: piece.lines(),
            in_view: true,
        }
    }
}

/// Its name, its place and what it uses.
impl fmt::Display for Piece<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` {}{}", self.name, self.at, self.uses)
    }
}

/// What a group holds of the step that stands so many calls above a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OfStep {
    Callers(usize),
    Types(usize),
}

impl OfStep {
    fn number(self) -> usize {
        match self {
            OfStep::Callers(number) | OfStep::Types(number) => number,
        }
    }
}

/// Groups as they stand by lines.
#[derive(Default)]
struct InLines<'a> {
    /// Their heads and lines.
    told: Vec<Text<'a>>,
    /// How many pieces have no line, since there is no room.
    unnamed: usize,
}

/// What stands beside a change for one reason: all of it with its code, or each by a line.
#[derive(Clone, Debug)]
struct Group<'a> {
    /// Where its code stands.
    section: Section,
    title: String,
    /// What of a step up the call stack it holds; none where it stands at no step.
    step: Option<OfStep>,
    pieces: Vec<Piece<'a>>,
}

impl<'a> Group<'a> {
    fn named(
        section: Section,
        title: &str,
        named: impl IntoIterator<Item = &'a Named>,
    ) -> Group<'a> {
        Group {
            section,
            title: title.to_owned(),
            step: None,
            pieces: named.into_iter().map(Piece::named).collect(),
        }
    }

    /// Those whose code stands beside the change, the one that is kept the longest first; none of them is empty. Of what is
    /// further away the callers go before the types: there are few of them, and types without end. The types that the direct
    /// callers name stand by themselves where `callers` leaves those out.
    fn all(reaches: &'a Reaches, callers: WholeSteps) -> Vec<Group<'a>> {
        let types = |added: bool| {
            let named = reaches.named.iter();
            named.filter(move |one| one.is_type && one.added == added)
        };
        let called = |added: bool| {
            let named = reaches.named.iter();
            named.filter(move |one| !one.is_type && one.added == added)
        };
        let near = usize::from(callers.takes(1));
        let near_types = reaches.steps.iter().take(near);
        let near_types = near_types.flat_map(|step| &step.types);
        let mut steps = (1..).zip(&reaches.steps).map(|(number, step)| Group {
            section: match number {
                1 => Section::Callers,
                _ => Section::Above,
            },
            title: format!("Callers, step {number} up"),
            step: Some(OfStep::Callers(number)),
            pieces: step.callers.iter().map(Piece::namer).collect(),
        });
        // What readers of old reviews used most comes first.
        let mut groups = vec![Group::named(
            Section::Called,
            "What the added lines call",
            called(true),
        )];
        groups.extend(steps.by_ref().take(1));
        groups.extend([
            Group::named(
                Section::Types,
                "Types that the added lines name",
                types(true),
            ),
            Group::named(
                Section::Types,
                "Types that the direct callers name",
                near_types,
            ),
        ]);
        groups.extend(steps);
        // They used one of these in ten.
        groups.extend([
            Group::named(
                Section::Called,
                "What the other lines of the changed functions use",
                called(false),
            ),
            Group::named(
                Section::Types,
                "Types that the other lines of the changed functions name",
                types(false),
            ),
        ]);
        let far = (1..).zip(&reaches.steps).skip(near);
        groups.extend(far.map(|(number, step)| {
            let title = format!("Types that step {number} up names");
            Group {
                step: Some(OfStep::Types(number)),
                ..Group::named(Section::Above, &title, &step.types)
            }
        }));
        groups.retain(|group| !group.pieces.is_empty());
        groups
    }

    /// A group for each of its pieces.
    fn split(self) -> impl Iterator<Item = Group<'a>> {
        let Group {
            section,
            title,
            step,
            pieces,
        } = self;
        pieces.into_iter().map(move |piece| Group {
            section,
            title: title.clone(),
            step,
            pieces: vec![piece],
        })
    }

    /// `groups` with those of one title that follow one another as one.
    fn joined(groups: Vec<Group<'a>>) -> Vec<Group<'a>> {
        let mut joined: Vec<Group<'a>> = Vec::new();
        for mut group in groups {
            match joined.last_mut() {
                Some(last) if last.title == group.title => {
                    last.pieces.append(&mut mem::take(&mut group.pieces));
                }
                _ => joined.push(group),
            }
        }
        joined
    }

    /// Whether it stands further up than `callers` takes.
    fn is_beyond(&self, callers: WholeSteps) -> bool {
        self.step.is_some_and(|step| !callers.takes(step.number()))
    }

    /// Whether it holds the callers of a step.
    fn is_of_callers(&self) -> bool {
        matches!(self.step, Some(OfStep::Callers(_)))
    }

    /// What uses a changed type or constant, and what may run a changed function by its type, which lines alone tell, and
    /// what else the changed files hold where that is `asked` for; none of them is empty.
    fn users(reaches: &'a Reaches, asked: ReviewLength) -> Vec<Group<'a>> {
        let groups = [
            ("What uses a changed type or constant", &reaches.users),
            (BY_TYPE, &reaches.by_type),
        ];
        let groups = groups.map(|(title, namers)| Group {
            section: Section::Lines,
            title: title.to_owned(),
            step: None,
            pieces: namers.iter().map(Piece::namer).collect(),
        });
        let others = reaches.outline.iter().filter(|_| asked.outline());
        let others =
            Group::named(Section::Lines, "What else the changed files hold", others);
        let told = groups.into_iter().chain([others]);
        told.filter(|group| !group.pieces.is_empty()).collect()
    }

    /// The `callers` that changed too, under `title`; none where there are none.
    fn changed_callers(title: &str, callers: &'a [Namer]) -> Option<Group<'a>> {
        (!callers.is_empty()).then(|| Group {
            section: Section::Callers,
            title: title.to_owned(),
            step: None,
            pieces: callers.iter().map(Piece::namer).collect(),
        })
    }

    fn head(&self) -> String {
        format!("\n### {}: {}\n", self.title, self.pieces.len())
    }

    /// The bytes at most that it takes in lines beside those of its pieces: its head, and how many have none.
    fn size_of_frame(&self) -> usize {
        self.head().len() + List::more(self.pieces.len()).len()
    }

    /// The bytes that it takes with a line for each piece.
    fn size_of_lines(&self) -> usize {
        // With what stands around it each takes three bytes more.
        let lines = self.pieces.iter().map(|piece| piece.to_string().len() + 3);
        self.head().len() + lines.sum::<usize>()
    }

    /// Each piece with its code, which `shown` tells of the lines that stand before. Of one whose reader has all of it
    /// nothing is told, and nothing of a group of such. The head says how many pieces of the same title are `short`.
    fn told(
        &self,
        texts: &BTreeMap<String, String>,
        shown: &mut Shown<'_>,
        short: &[Group<'_>],
    ) -> Vec<String> {
        let mut told = Vec::new();
        for piece in &self.pieces {
            let text = texts.get(&piece.at.file);
            let lines = Some(piece.lines()).filter(|lines| lines.start > 0);
            let code = text.zip(lines);
            let reads = code.is_some();
            let code =
                code.and_then(|(text, lines)| shown.adds(&piece.at.file, text, lines));
            if reads {
                shown.printing.has(piece.into());
            }
            let again = shown.tells_again(self.section, piece);
            told.extend(match code {
                Some(code) => Some(format!("\n#### {piece}\n{code}")),
                None if again => None,
                None if !reads => {
                    Some(format!("\n#### {piece}, whose code does not read here\n"))
                }
                None if shown.since.is_some() => {
                    Some(format!("\n#### {piece}, whose code you have\n"))
                }
                None if shown.above.is_some() => {
                    Some(format!("\n#### {piece}: still the same as above\n"))
                }
                None => Some(format!("\n#### {piece}, shown above\n")),
            });
        }
        if !told.is_empty() {
            let others = short.iter().find(|other| other.title == self.title);
            told.insert(
                0,
                match others.map(|others| others.pieces.len()) {
                    Some(others) => format!(
                        "\n### {}: {} of {}, the others by a line below\n",
                        self.title,
                        self.pieces.len(),
                        self.pieces.len() + others
                    ),
                    None => self.head(),
                },
            );
        }
        told
    }

    /// Those of `groups`, one behind the other, within `left` bytes.
    fn all_in_lines<'g>(
        groups: impl IntoIterator<Item = &'g Group<'a>>,
        mut left: usize,
    ) -> InLines<'a>
    where
        'a: 'g,
    {
        let mut all = InLines::default();
        for group in groups {
            let InLines { told, unnamed } = group.in_lines(left);
            left = left.saturating_sub(told.iter().map(|one| one.text.len()).sum());
            all.told.extend(told);
            all.unnamed += unnamed;
        }
        all
    }

    /// A line for each piece, and how many further ones there are where they would take more than `left` bytes.
    fn in_lines(&self, left: usize) -> InLines<'a> {
        let mut told = vec![Text::from(self.head())];
        told.extend(self.lines(left));
        let unnamed = self.unnamed(left);
        if unnamed > 0 {
            told.push(List::more(unnamed).into());
        }
        InLines { told, unnamed }
    }

    /// A line for each piece, as many as `left` bytes take.
    fn lines(&self, mut left: usize) -> impl Iterator<Item = Text<'a>> {
        let lines = self.pieces.iter().map(|piece| Text {
            text: format!("- {piece}\n"),
            of: Some(piece.said()),
        });
        lines.map_while(move |line| {
            left = left.checked_sub(line.text.len())?;
            Some(line)
        })
    }

    /// How many pieces have no line within `left` bytes.
    fn unnamed(&self, left: usize) -> usize {
        self.pieces.len() - self.lines(left).count()
    }
}
