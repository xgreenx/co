//! A change as the text that its reviewer reads: what it is for, each changed function whole, who calls what it changes, its
//! tests, and what it rests on. It stands in parts, each of a size that one command prints whole.

use std::{
    borrow::Cow,
    collections::{
        BTreeMap,
        BTreeSet,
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
    Caller,
    Changed,
    Files,
    Named,
    Place,
};
use co_core::{
    Env,
    PullRequestRef,
    Refusal,
    Sha,
    System,
    TestPath as _,
};
use co_sys::OwnFolder as _;

use crate::change::{
    Checkout,
    has_functions,
};

/// The most bytes that stand here of a line longer than a part.
const LINE: usize = 4000;
/// What the name of each part ends with, behind its number.
const ENDING: &str = "-of-the-change.md";
/// What the name of the file ends with that says of a part that it was printed: one for each, so that two calls that print
/// at once write no file together.
const PRINTED: &str = "-of-the-change.printed";
/// The most bytes that the code around the callers takes; each further one is a place alone.
const CODE: usize = 50_000;
/// The most bytes that the code of what the added lines use takes, told the same way.
const USED: usize = 15_000;
/// The most bytes that the code of what the other lines of the changed functions use takes.
const KEPT: usize = 15_000;
/// The most bytes that the files take which the change names and leaves as they are.
const NAMED: usize = 30_000;
/// The most bytes of a file that stands whole behind the change, and of the patch that takes a file away: its reader would
/// open the rest.
const SMALL: usize = 20_000;
/// How many callers of one name stand with their code, of those that the change does not show itself.
const CALLERS: usize = 8;
/// How many lines stand before and behind a call.
const AROUND: usize = 3;
/// How many names are told by their places, where no room is left for their code.
const PLACES: usize = 40;
/// The most lines of a definition that the added lines use; the rest of a longer one is told by its place.
const DEFINITION: usize = 60;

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
    const MOST: usize = 128_000;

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

    /// Whether a session whose settings give `limit` as Claude Code's `bashOutputMaxChars` shows less than this.
    pub fn is_past(self, limit: Option<usize>) -> bool {
        self.shown > limit.unwrap_or(Printed::LEAST).min(Printed::MOST)
    }

    /// The most bytes of one part: a shell may greet before it, and a line before and behind it tells which part it is.
    pub fn part(self) -> usize {
        self.shown - self.shown / 16
    }
}

/// The text of a change, in its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    parts: Vec<String>,
}

/// What a text is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    About,
    Change,
    Callers,
    Tests,
    Named,
    Used,
    Kept,
}

impl fmt::Display for Section {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Section::About => "What it is for, and what was found before",
            Section::Change => {
                "The change, each changed function whole, deleted files too"
            }
            Section::Callers => "Who calls what it changes",
            Section::Tests => "Its tests and test data",
            Section::Named => "Files that it names and leaves as they are",
            Section::Used => "What its added lines use and it leaves as it is",
            Section::Kept => "What the other lines of the changed functions use",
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
    fn add_together(&mut self, texts: &[Cow<'_, str>]) {
        let size: usize = texts.iter().map(|text| text.len()).sum();
        if size <= self.most && !self.takes(size) {
            self.close();
        }
        for text in texts {
            self.add(text);
        }
    }

    /// The texts of all.
    fn done(mut self) -> Vec<String> {
        self.close();
        self.whole
    }
}

/// The patch of one file.
struct OfFile<'d> {
    path: &'d str,
    text: &'d str,
}

impl<'d> OfFile<'d> {
    /// Those of `diff` by folder.
    fn all(diff: &'d str) -> Vec<OfFile<'d>> {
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
                let path = head.rsplit_once(" b/").map_or(head, |(_, path)| path);
                OfFile { path, text }
            })
            .collect();
        files.sort_by_key(OfFile::folder);
        files
    }

    fn folder(&self) -> &'d str {
        self.path.rsplit_once('/').map_or("", |(folder, _)| folder)
    }

    /// The patch as it is read: of a binary file, which git tells by a zero byte, its head and how long the patch is. Code that
    /// holds one still runs, so its reader sees all of it. Of a long file that goes, how many lines it had.
    fn shown(&self) -> Cow<'d, str> {
        if self.says("deleted file mode") && self.text.len() > SMALL {
            let lines = self.text.lines().filter(|line| line.starts_with('-'));
            let blob = self.head().lines().find_map(|line| {
                let (blob, _) = line.strip_prefix("index ")?.split_once("..")?;
                Some(blob)
            });
            return Cow::Owned(format!(
                "{}the file goes, and its {} lines are left out: `git show {}` prints them\n",
                self.head(),
                // One of them names the file.
                lines.count().saturating_sub(1),
                blob.unwrap_or("<its blob>")
            ));
        }
        if !self.text.contains('\0') {
            return Cow::Borrowed(self.text);
        }
        if has_functions(self.path) {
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

    /// What git says of the file before its first change.
    fn head(&self) -> &'d str {
        let ends = self.text.find("\n@@").map_or(self.text.len(), |at| at + 1);
        self.text.get(..ends).unwrap_or(self.text)
    }

    /// Whether a line of its head begins with `words`.
    fn says(&self, words: &str) -> bool {
        self.head().lines().any(|line| line.starts_with(words))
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

    /// The number of each line that the patch shows of the file as it is now.
    fn numbers(&self) -> BTreeSet<usize> {
        let mut numbers = BTreeSet::new();
        let mut next = 0;
        let lines = self.text.get(self.head().len()..).unwrap_or_default();
        for line in lines.lines() {
            if let Some(place) = line.strip_prefix("@@ ") {
                let begins = place.split_once('+').and_then(|(_, now)| {
                    now.split([',', ' ']).next()?.parse::<usize>().ok()
                });
                next = begins.unwrap_or_default();
            } else if line.starts_with(['+', ' ']) {
                numbers.insert(next);
                next += 1;
            }
        }
        numbers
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
        parts.add(about);
        let (tests, code): (Vec<OfFile<'_>>, Vec<OfFile<'_>>) = OfFile::all(diff)
            .into_iter()
            .partition(|file| file.path.is_test());
        let patches = |parts: &mut Parts, files: &[OfFile<'_>]| {
            for folder in files.chunk_by(|one, other| one.folder() == other.folder()) {
                let texts: Vec<Cow<'_, str>> = folder.iter().map(OfFile::shown).collect();
                parts.add_together(&texts);
            }
        };
        parts.begin(Section::Change);
        patches(&mut parts, &code);
        if !beside.callers.is_empty() {
            parts.begin(Section::Callers);
            parts.add(&beside.callers);
        }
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
        for (section, text) in
            [(Section::Used, &beside.used), (Section::Kept, &beside.kept)]
        {
            if !text.is_empty() {
                parts.begin(section);
                parts.add(text);
            }
        }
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

    /// The same with `text` behind it, which begins a part where the last has no room for it.
    pub fn ending(mut self, text: &str, printed: Printed) -> Reading {
        let mut parts = Parts::empty(printed.part());
        parts.last = self.parts.pop().unwrap_or_default();
        parts.whole = self.parts;
        parts.add(text);
        Reading {
            parts: parts.done(),
        }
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

/// What stands beside a change in the commit it leads to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Beside {
    /// Who calls what it touches, and what of that is not known.
    pub callers: String,
    /// What its added lines use.
    pub used: String,
    /// What the other lines of the functions it changes use, such as a check before them.
    pub kept: String,
    /// The path and the lines of each small file that its lines name and it leaves as it is, such as a script.
    pub named: Vec<(String, String)>,
    /// Each file that was left out of these, since it is long: a line with its size and the command that prints it.
    pub left_out: String,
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
}

impl Head<'_> {
    /// What stands there beside `diff`, by what `answer` says of its code. Where that lacks something the text says so: a name
    /// without callers may have some.
    pub fn beside(&self, diff: &str, answer: Option<&Answer>) -> Result<Beside, Refusal> {
        let changed = OfFile::all(diff);
        let reaches = match answer {
            Some(Answer::Reaches(reaches)) => Some(reaches),
            Some(Answer::NoIndex { .. }) | None => None,
        };
        let calls = reaches.iter().flat_map(|reaches| {
            let callers = reaches.changed.iter().flat_map(|one| &one.callers);
            callers
                .map(|one| &one.step.at)
                .chain(reaches.named.iter().map(|one| &one.at))
        });
        let at = Files {
            clone: self.clone.path(),
            commit: self.commit,
            runner: &System::default(),
        };
        let paths = Paths::of(at.paths().map_err(Refusal::of)?);
        let named = Head::named(&changed, &paths);
        let sizes = at.sizes(named.iter().copied()).map_err(Refusal::of)?;
        let mut room = NAMED;
        let (named, left_out): (Vec<&str>, Vec<&str>) =
            named.into_iter().partition(|path| {
                let size = sizes.get(path).and_then(|size| usize::try_from(*size).ok());
                let size = size.filter(|size| *size <= SMALL);
                let left = size.and_then(|size| room.checked_sub(size));
                room = left.unwrap_or(room);
                left.is_some()
            });
        let wanted: BTreeSet<&str> = calls
            .map(|at| at.file.as_str())
            .chain(named.iter().copied())
            .collect();
        let texts = at.texts(wanted).map_err(Refusal::of)?;
        let left_out = left_out.into_iter().map(|path| {
            let size = sizes.get(path).copied().unwrap_or_default();
            format!(
                "- {path}, {size} bytes: `git show '{}:{path}'`\n",
                self.commit
            )
        });
        let left_out = left_out.collect();

        // Each takes from the lines what those before it show, in the order of the text.
        let mut shown = Shown::of(&changed);
        let callers = match (answer, reaches) {
            (_, Some(reaches)) => {
                let lacks = reaches.lacks();
                let lacks: String =
                    lacks.iter().map(|lack| format!("- {lack}\n")).collect();
                lacks + &Calls::of(&reaches.changed, &texts, &mut shown).told()
            }
            (Some(Answer::NoIndex { why: Some(why), .. }), None) => self.untold(why),
            (Some(_), None) => self.untold(&"the index of this commit is not built yet"),
            (None, None) => self.untold(&"nobody follows this repository's code"),
        };
        let named = named.into_iter().filter_map(|path| {
            let text = texts.get(path)?;
            let code = shown.adds(path, text, 1..text.lines().count() + 1)?;
            Some((path.to_owned(), code))
        });
        let named = named.collect();
        let (added, kept): (Vec<&Named>, Vec<&Named>) = reaches
            .iter()
            .flat_map(|reaches| &reaches.named)
            .partition(|one| one.added);
        Ok(Beside {
            callers,
            named,
            used: Code::of(&texts, USED, &mut shown).used(&added),
            kept: Code::of(&texts, KEPT, &mut shown).used(&kept),
            left_out,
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

/// The lines of the files of a commit that a text shows already, so that it shows none twice.
struct Shown(BTreeMap<String, BTreeSet<usize>>);

impl Shown {
    /// Those that the patches of the `changed` files show.
    fn of(changed: &[OfFile<'_>]) -> Shown {
        let files = changed.iter();
        Shown(
            files
                .map(|file| (file.path.to_owned(), file.numbers()))
                .collect(),
        )
    }

    /// Those of `lines` of `text`, which the file at `path` holds, that stand nowhere before, each with its number: so no
    /// line of a file reads as a head of the text. A word tells where the others are left out; none where all are.
    fn adds(&mut self, path: &str, text: &str, lines: Range<usize>) -> Option<String> {
        let shown = self.0.entry(path.to_owned()).or_default();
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
            if !shown.insert(number) {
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
}

/// What a text says of lines beside a change.
enum Lines {
    /// They stand here.
    Here(String),
    /// Each stands before.
    Above,
    /// They stand nowhere here, or no room is left.
    Out,
}

/// Lines of the code beside a change, up to a number of bytes.
struct Code<'a> {
    texts: &'a BTreeMap<String, String>,
    left: usize,
    shown: &'a mut Shown,
}

impl<'a> Code<'a> {
    fn of(
        texts: &'a BTreeMap<String, String>,
        left: usize,
        shown: &'a mut Shown,
    ) -> Code<'a> {
        Code { texts, left, shown }
    }

    /// `count` lines of the file of `at` from `first` on.
    fn lines(&mut self, at: &Place, first: usize, count: usize) -> Lines {
        let Some(text) = self.texts.get(&at.file).filter(|_| first > 0) else {
            return Lines::Out;
        };
        let lines = text.lines().skip(first - 1).take(count);
        // With its number and its end each takes nine bytes more.
        let size: usize = lines.map(|line| line.len() + 9).sum();
        let Some(left) = self.left.checked_sub(size) else {
            return Lines::Out;
        };
        let Some(code) = self.shown.adds(&at.file, text, first..first + count) else {
            return Lines::Above;
        };
        self.left = left;
        Lines::Here(code)
    }

    /// Each of `named` with its code, and the place alone of those for whose code no room is left.
    fn used(mut self, named: &[&Named]) -> String {
        let mut text = String::new();
        let mut places = Vec::new();
        for one in named {
            let lines = one.body.len();
            let first = usize::try_from(one.body.start).unwrap_or_default();
            let code = match self.lines(&one.at, first, lines.min(DEFINITION)) {
                Lines::Here(code) => code,
                Lines::Above => {
                    let _ =
                        writeln!(text, "\n### `{}` {}, shown above", one.name, one.at);
                    continue;
                }
                Lines::Out => {
                    places.push(format!("`{}` {}", one.name, one.at));
                    continue;
                }
            };
            let _ = writeln!(text, "\n### `{}` {}", one.name, one.at);
            text += &code;
            if lines > DEFINITION {
                let _ = writeln!(text, "        … up to line {}", one.body.end - 1);
            }
        }
        if !places.is_empty() {
            let more = places.len().saturating_sub(PLACES);
            places.truncate(PLACES);
            let _ = write!(text, "\nwithout their code here: {}", places.join(", "));
            if more > 0 {
                let _ = write!(text, " and {more} more");
            }
            text.push('\n');
        }
        text
    }
}

/// The code around the calls of what a change touches.
struct Calls<'a> {
    changed: &'a [Changed],
    code: Code<'a>,
    told: BTreeSet<(&'a str, u32)>,
}

impl<'a> Calls<'a> {
    fn of(
        changed: &'a [Changed],
        texts: &'a BTreeMap<String, String>,
        shown: &'a mut Shown,
    ) -> Calls<'a> {
        Calls {
            changed,
            code: Code::of(texts, CODE, shown),
            told: BTreeSet::new(),
        }
    }

    /// Whether the patch shows the call, since its function is changed too.
    fn is_shown(&self, caller: &Caller) -> bool {
        let at = &caller.step.at;
        self.changed
            .iter()
            .any(|one| one.at.file == at.file && one.body.contains(&at.line))
    }

    /// The lines around the call; none where they stand elsewhere, or no room is left.
    fn around(&mut self, caller: &'a Caller) -> Option<String> {
        let at = &caller.step.at;
        if !self.told.insert((&at.file, at.line)) {
            return None;
        }
        let line = usize::try_from(at.line).ok()?;
        let first = line.saturating_sub(AROUND).max(1);
        match self.code.lines(at, first, line + AROUND + 1 - first) {
            Lines::Here(code) => Some(code),
            Lines::Above | Lines::Out => None,
        }
    }

    /// Who calls each changed name, as a reader takes it.
    fn told(mut self) -> String {
        let mut text = String::new();
        let mut alone = Vec::new();
        for one in self.changed {
            if one.callers.is_empty() {
                alone.push(format!("`{}` {}", one.name, one.at));
                continue;
            }
            let _ = writeln!(
                text,
                "\n### `{}` {}: {} callers, {} names above it",
                one.name,
                one.at,
                one.callers.len(),
                one.above
            );
            let (shown, others): (Vec<&Caller>, Vec<&Caller>) =
                one.callers.iter().partition(|caller| self.is_shown(caller));
            for caller in others.iter().take(CALLERS) {
                let unsure = match caller.step.unsure {
                    true => ", by a trait or a closure",
                    false => "",
                };
                let _ =
                    writeln!(text, "- `{}` {}{unsure}", caller.step.name, caller.step.at);
                text += &self.around(caller).unwrap_or_default();
            }
            let more = others.len().saturating_sub(CALLERS);
            if more > 0 {
                let _ = writeln!(text, "- {more} more elsewhere");
            }
            if !shown.is_empty() {
                let _ = writeln!(text, "- {} in what the change shows", shown.len());
            }
        }
        if !alone.is_empty() {
            let _ = writeln!(
                text,
                "\nno caller outside tests is known of: {}",
                alone.join(", ")
            );
        }
        text
    }
}
