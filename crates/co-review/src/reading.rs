//! A change as the text that its reviewer reads: what it is for, each changed function whole, who calls what it changes, its
//! tests, and what a reader opens where that is not enough. It stands in parts, each of a size that one read takes whole.

use std::{
    borrow::Cow,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt::{
        self,
        Write as _,
    },
    fs,
    io,
    mem,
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

/// The most bytes of one part: a session's reader takes some 25,000 tokens at once, the numbers of the lines among them.
const PART: usize = 60_000;
/// The most bytes that stand here of a line longer than a part.
const LINE: usize = 4000;
/// The most bytes that the first part's list of the parts takes; it names no more than that.
const LIST: usize = 4000;
/// How many bytes a token stands for, about.
const TOKEN: usize = 3;
/// What the name of each part ends with, behind its number.
const ENDING: &str = "-of-the-change.md";
/// The most bytes that the code around the callers takes; each further one is a place alone.
const CODE: usize = 50_000;
/// The most bytes that the code of what the added lines use takes, told the same way.
const USED: usize = 15_000;
/// The most bytes of a changed code file that stands whole behind the change: its reader would open the rest.
const SMALL: usize = 20_000;
/// How many callers of one name stand with their code, of those that the change does not show itself.
const CALLERS: usize = 8;
/// How many lines stand before and behind a call.
const AROUND: usize = 3;
/// The most lines of a definition that the added lines use; the rest of a longer one is told by its place.
const DEFINITION: usize = 60;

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
    Files,
    Used,
}

impl fmt::Display for Section {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Section::About => "What it is for, and what was found before",
            Section::Change => {
                "The change, each changed function whole, a deleted file by its name"
            }
            Section::Callers => "Who calls what it changes",
            Section::Tests => "Its tests and test data",
            Section::Files => "Small changed files, whole as they are now",
            Section::Used => "What its added lines use and it leaves as it is",
        })
    }
}

/// A part of a text.
#[derive(Default)]
struct Part {
    text: String,
    /// The sections in it, each with the folders or files of it that stand here.
    holds: Vec<(Section, Vec<String>)>,
}

/// The parts of a text as they are filled.
struct Parts {
    whole: Vec<Part>,
    last: Part,
    /// How many bytes the last one takes yet.
    room: usize,
    section: Section,
    /// The head of the section, until its first text stands behind it.
    head: String,
}

impl Parts {
    /// None yet; the first keeps room for the list of all.
    fn empty() -> Parts {
        Parts {
            whole: Vec::new(),
            last: Part::default(),
            room: PART - LIST,
            section: Section::About,
            head: String::new(),
        }
    }

    /// Begins another part.
    fn close(&mut self) {
        if !self.last.text.is_empty() {
            self.whole.push(mem::take(&mut self.last));
            self.room = PART;
        }
    }

    /// Begins `section`.
    fn begin(&mut self, section: Section) {
        self.section = section;
        self.head = format!("\n## {section}\n\n");
    }

    /// Adds `text` to the last part, as of what `name` stands for.
    fn put(&mut self, text: &str, name: &str) {
        let head = mem::take(&mut self.head);
        self.last.text += &head;
        self.last.text += text;
        self.room = self.room.saturating_sub(head.len() + text.len());
        let holds = &mut self.last.holds;
        if holds
            .last()
            .is_none_or(|(section, _)| *section != self.section)
        {
            holds.push((self.section, Vec::new()));
        }
        if let Some((_, names)) = holds.last_mut()
            && !name.is_empty()
            && names.last().is_none_or(|last| last != name)
        {
            names.push(name.to_owned());
        }
    }

    /// Whether the last part takes `bytes` more.
    fn takes(&self, bytes: usize) -> bool {
        self.head.len() + bytes <= self.room
    }

    /// Adds `text`, all of it in one part where it fits in one; a longer one is cut between two lines. Of a line that no
    /// part takes its beginning stands here.
    fn add(&mut self, text: &str, name: &str) {
        if !self.takes(text.len()) {
            self.close();
        }
        if self.takes(text.len()) {
            return self.put(text, name);
        }
        for line in text.split_inclusive('\n') {
            if !self.takes(line.len()) {
                self.close();
            }
            if self.takes(line.len()) {
                self.put(line, name);
                continue;
            }
            let (begins, rest) = line.split_at(line.floor_char_boundary(LINE));
            let cut = format!(
                "{begins} … {} bytes more of this line in the file\n",
                rest.len()
            );
            self.put(&cut, name);
        }
    }

    /// Adds `texts` that belong together: they begin a part where the one before has no room for all and a part has.
    fn add_together(&mut self, texts: &[Cow<'_, str>], name: &str) {
        let size: usize = texts.iter().map(|text| text.len()).sum();
        if size <= PART && !self.takes(size) {
            self.close();
        }
        for text in texts {
            self.add(text, name);
        }
    }

    /// The texts of all, the list of them in the first.
    fn done(mut self) -> Vec<String> {
        self.close();
        let mut list = "# A change, in the order it is read\n\n".to_owned();
        for (number, part) in (1..).zip(&self.whole) {
            let tokens = (part.text.len() / TOKEN).div_ceil(1000);
            let holds: Vec<String> = part
                .holds
                .iter()
                .map(|(section, names)| match names.as_slice() {
                    [] => section.to_string(),
                    names => format!("{section}: {}", names.join(", ")),
                })
                .collect();
            let line = format!(
                "- `{number}{ENDING}`, some {tokens},000 tokens. {}\n",
                holds.join("; ")
            );
            if list.len() + line.len() > LIST {
                let _ =
                    writeln!(list, "- and so on, up to `{}{ENDING}`", self.whole.len());
                break;
            }
            list += &line;
        }
        let mut texts = self.whole.into_iter().map(|part| part.text);
        let first = list + &texts.next().unwrap_or_default();
        [first].into_iter().chain(texts).collect()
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
    /// holds one still runs, so its reader sees all of it.
    fn shown(&self) -> Cow<'d, str> {
        if !self.text.contains('\0') {
            return Cow::Borrowed(self.text);
        }
        if has_functions(self.path) {
            let code = self.text.replace('\0', "\\0");
            return Cow::Owned(format!(
                "this file holds a zero byte, written \\0 here:\n{code}"
            ));
        }
        let head = self.text.split_inclusive('\n');
        let head: String = head.take_while(|line| !line.starts_with("@@")).collect();
        Cow::Owned(format!(
            "{head}a binary file, whose patch of {} bytes is left out: open {} in the clone\n",
            self.text.len(),
            self.path
        ))
    }

    /// Whether the patch shows a part of a file that is still there.
    fn is_part(&self) -> bool {
        let mut head = self.text.lines().take_while(|line| !line.starts_with("@@"));
        !head.any(|line| {
            line.starts_with("new file mode") || line.starts_with("deleted file mode")
        })
    }
}

impl Reading {
    /// Of what is told `about` a change, its `diff`, and what stands `beside` it.
    pub fn of(about: &str, diff: &str, beside: &Beside) -> Reading {
        let mut parts = Parts::empty();
        parts.begin(Section::About);
        parts.add(about, "");
        let (tests, code): (Vec<OfFile<'_>>, Vec<OfFile<'_>>) = OfFile::all(diff)
            .into_iter()
            .partition(|file| file.path.is_test());
        let patches = |parts: &mut Parts, files: &[OfFile<'_>]| {
            for folder in files.chunk_by(|one, other| one.folder() == other.folder()) {
                let texts: Vec<Cow<'_, str>> = folder.iter().map(OfFile::shown).collect();
                let name = folder.first().map_or("", OfFile::folder);
                parts.add_together(&texts, name);
            }
        };
        parts.begin(Section::Change);
        patches(&mut parts, &code);
        if !beside.callers.is_empty() {
            parts.begin(Section::Callers);
            parts.add(&beside.callers, "");
        }
        if !tests.is_empty() {
            parts.begin(Section::Tests);
            patches(&mut parts, &tests);
        }
        // What only some readers open begins a part of its own.
        if !beside.files.is_empty() || !beside.used.is_empty() {
            parts.close();
        }
        if !beside.files.is_empty() {
            parts.begin(Section::Files);
            for (path, text) in &beside.files {
                // With its number no line of a file reads as a head of this text.
                let code: String = numbered(text, 1).collect();
                parts.add(&format!("### {path}\n\n{code}\n"), path);
            }
        }
        if !beside.used.is_empty() {
            parts.begin(Section::Used);
            parts.add(&beside.used, "");
        }
        Reading {
            parts: parts.done(),
        }
    }

    /// Its parts, in the order they are read.
    pub fn parts(&self) -> &[String] {
        &self.parts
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

    /// Takes the parts of a text out of `folder`.
    fn clear(folder: &Path) -> io::Result<()> {
        for file in fs::read_dir(folder)? {
            let path = file?.path();
            if Reading::is_part(&path) {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    /// Whether `path` is named as one of its parts: anything else in the folder is somebody's own.
    fn is_part(path: &Path) -> bool {
        let name = path.file_name().and_then(|name| name.to_str());
        let number = name.and_then(|name| name.strip_suffix(ENDING));
        number.is_some_and(|number| number.parse::<usize>().is_ok())
    }
}

/// What stands beside a change in the commit it leads to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Beside {
    /// Who calls what it touches, and what of that is not known.
    pub callers: String,
    /// What its added lines use.
    pub used: String,
    /// The path and the text of each small code file of which it shows a part.
    pub files: Vec<(String, String)>,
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
        let small = changed.iter().filter(|file| {
            has_functions(file.path) && !file.path.is_test() && file.is_part()
        });
        let small: Vec<&str> = small.map(|file| file.path).collect();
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
        let wanted: BTreeSet<&str> = calls
            .map(|at| at.file.as_str())
            .chain(small.iter().copied())
            .collect();
        let texts = at.texts(wanted).map_err(Refusal::of)?;
        let files = small.iter().filter_map(|path| {
            let text = texts.get(*path)?;
            (text.len() <= SMALL).then(|| ((*path).to_owned(), text.clone()))
        });
        let files = files.collect();
        let why = match (answer, reaches) {
            (_, Some(reaches)) => {
                let lacks = reaches.lacks();
                let lacks: String =
                    lacks.iter().map(|lack| format!("- {lack}\n")).collect();
                return Ok(Beside {
                    callers: lacks + &Calls::of(&reaches.changed, &texts).told(),
                    used: Code::of(&texts, USED).used(&reaches.named),
                    files,
                });
            }
            (Some(Answer::NoIndex { why: Some(why), .. }), None) => why.to_string(),
            (Some(_), None) => "the index of this commit is not built yet".to_owned(),
            (None, None) => "nobody follows this repository's code".to_owned(),
        };
        Ok(Beside {
            callers: format!(
                "not known here: {why}. `co callers of {}` tells it later\n",
                self.pr
            ),
            files,
            ..Beside::default()
        })
    }
}

/// The lines of `text` from `first` on, each with its number.
fn numbered(text: &str, first: usize) -> impl Iterator<Item = String> {
    let lines = (1..).zip(text.lines()).skip(first.saturating_sub(1));
    lines.map(|(number, line)| format!("{number:>6}  {line}\n"))
}

/// Lines of the code beside a change, up to a number of bytes.
struct Code<'a> {
    texts: &'a BTreeMap<String, String>,
    left: usize,
}

impl<'a> Code<'a> {
    fn of(texts: &'a BTreeMap<String, String>, left: usize) -> Code<'a> {
        Code { texts, left }
    }

    /// `count` lines of the file of `at` from `first` on; none where they stand nowhere here, or no room is left.
    fn lines(&mut self, at: &Place, first: usize, count: usize) -> Option<String> {
        first.checked_sub(1)?;
        let text = self.texts.get(&at.file)?;
        let code: String = numbered(text, first).take(count).collect();
        self.left = self.left.checked_sub(code.len())?;
        Some(code)
    }

    /// Each of `named` with its code.
    fn used(mut self, named: &[Named]) -> String {
        let mut text = String::new();
        for one in named {
            let _ = writeln!(text, "\n### `{}` {}", one.name, one.at);
            let lines = one.body.len();
            let Ok(first) = usize::try_from(one.body.start) else {
                continue;
            };
            let code = self.lines(&one.at, first, lines.min(DEFINITION));
            text += &code.unwrap_or_default();
            if lines > DEFINITION {
                let _ = writeln!(text, "        … up to line {}", one.body.end - 1);
            }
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
    fn of(changed: &'a [Changed], texts: &'a BTreeMap<String, String>) -> Calls<'a> {
        Calls {
            changed,
            code: Code::of(texts, CODE),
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
        self.code.lines(at, first, line + AROUND + 1 - first)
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
