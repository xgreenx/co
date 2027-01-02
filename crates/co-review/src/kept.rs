//! What a reviewer has read of a change at one commit, and what of it still stands at a later one.

use std::{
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
    ops::Range,
    path::Path,
};

use co_core::{
    PullRequestRef,
    Replace as _,
    Sha,
};
use co_sys::OwnFolder as _;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest as _,
    Sha256,
};
use thiserror::Error;

use crate::{
    change::{
        ChangeError,
        Checkout,
    },
    reading::OfFile,
};

pub(crate) mod code;

use code::Moves as _;
pub use code::{
    CodeAbove,
    CodeLook,
    List,
};

/// The most lines of a run that went and that its reader had: of a longer one the first stands for all.
const RUN: usize = 6;
/// The most bytes of a line that names a change.
const NAME: usize = 80;

/// The mark of a text: whoever holds the text can tell it by this. The blanks at its end count for nothing, since a
/// conversation does not keep them.
pub fn mark(text: &str) -> String {
    hex::encode(Sha256::digest(text.trim_end().as_bytes()))
}

/// Numbers of lines, written down as ranges.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<[usize; 2]>", into = "Vec<[usize; 2]>")]
pub(crate) struct Numbers(pub(crate) BTreeSet<usize>);

impl From<Vec<[usize; 2]>> for Numbers {
    fn from(ranges: Vec<[usize; 2]>) -> Numbers {
        Numbers(ranges.into_iter().flat_map(|[from, to]| from..to).collect())
    }
}

impl From<Numbers> for Vec<[usize; 2]> {
    fn from(numbers: Numbers) -> Vec<[usize; 2]> {
        let mut ranges: Vec<[usize; 2]> = Vec::new();
        for number in numbers.0 {
            match ranges.last_mut() {
                Some([_, to]) if *to == number => *to += 1,
                _ => ranges.push([number, number + 1]),
            }
        }
        ranges
    }
}

/// Lines of files, by the path of each.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Lines(pub(crate) BTreeMap<String, Numbers>);

impl Lines {
    pub(crate) fn has(&self, path: &str, line: usize) -> bool {
        self.0
            .get(path)
            .is_some_and(|lines| lines.0.contains(&line))
    }

    /// Whether it had `line` not yet, which it has now.
    pub(crate) fn add(&mut self, path: &str, line: usize) -> bool {
        match self.0.get_mut(path) {
            Some(lines) => lines.0.insert(line),
            None => {
                let lines = Numbers([line].into());
                self.0.insert(path.to_owned(), lines);
                true
            }
        }
    }
}

/// A function or a type that was read with its code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KnownPiece {
    pub(crate) file: String,
    pub(crate) name: String,
    pub(crate) lines: Range<usize>,
    /// Whether it stood around the change at that look; else it did at one before.
    pub(crate) in_view: bool,
}

impl KnownPiece {
    /// Whether it has one of the `lines` of the file at `path`.
    fn meets(&self, path: &str, lines: &Range<usize>) -> bool {
        self.lines.start < lines.end && lines.start < self.lines.end && self.file == path
    }
}

/// What a text showed of a commit, together with what its reader had of it before.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    /// The lines of the commit.
    pub(crate) lines: Lines,
    /// Those of them that the change adds.
    pub(crate) added: Lines,
    /// The lines that the change takes away, by their numbers where it began.
    pub(crate) removed: Lines,
    pub(crate) pieces: Vec<KnownPiece>,
    /// The marks of what it told beside code.
    pub(crate) told: BTreeSet<String>,
    /// The marks of what it told of a line of a file, by the path of each.
    pub(crate) placed: BTreeMap<String, BTreeSet<String>>,
    /// The files that the change touches, those too whose lines it does not tell.
    pub(crate) changed: BTreeSet<String>,
}

/// What a text tells of a line of a file.
#[derive(Clone, Debug)]
pub(crate) struct Said<'a> {
    pub(crate) path: &'a str,
    pub(crate) line: usize,
    /// What it tells, without the number of the line: that moves, and functions of one name stand at others.
    pub(crate) said: String,
}

impl Said<'_> {
    /// The mark of it where it stands at `line`.
    fn mark_at(&self, line: usize) -> String {
        mark(&format!("{line}\n{}", self.said))
    }
}

/// A text beside code.
#[derive(Clone, Debug)]
pub(crate) struct Text<'a> {
    pub(crate) text: String,
    /// The line of a file that it is of; none where it is of none.
    pub(crate) of: Option<Said<'a>>,
}

impl From<String> for Text<'_> {
    fn from(text: String) -> Self {
        Text { text, of: None }
    }
}

/// How a look came to its reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Given {
    /// By its own take, when the transcript had so many bytes. Its text may have gone into a file.
    At(u64),
    /// For a compaction under way, which may put it into the conversation or not: the transcript alone tells.
    Relaid,
}

/// A look at a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    /// The commit that the change led to.
    pub head: Sha,
    /// The commit that it began at.
    pub base: Sha,
    /// What its reader has of it.
    pub known: Known,
    /// The marks of each part of its text, as it is printed first and again, and those of the looks that it rests on: who
    /// had one mark of each has read all of it.
    pub parts: Vec<BTreeSet<String>>,
    /// The marks of the owner's messages that stand in it and in the looks that its reader had before.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub words: BTreeSet<String>,
    /// How it was given; none for one that the daemon laid at the start, whose parts are noted, or of an older version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given: Option<Given>,
}

impl Look {
    /// Says that the whole change is told, though its reader has this look, and `why`.
    pub fn told_whole(&self, why: &dyn fmt::Display) -> String {
        format!(
            "The whole change stands here, though you read it at {}: {why}.\n\n",
            self.head
        )
    }

    /// The same, resting on the look `before` it.
    pub fn resting_on(self, before: &Look) -> Look {
        Look {
            parts: before.parts.iter().cloned().chain(self.parts).collect(),
            ..self
        }
    }
}

/// The looks of one conversation at one request, in a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Written")]
pub struct Kept {
    /// Each in the order in which it was printed. Some parts of one may not be read, or be compacted away.
    pub looks: Vec<Look>,
}

/// The file, also as it was written before it held more than two looks.
#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    All {
        looks: Vec<Look>,
    },
    Two {
        before: Option<Box<Look>>,
        last: Box<Look>,
    },
}

impl From<Written> for Kept {
    fn from(written: Written) -> Kept {
        Kept {
            looks: match written {
                Written::All { looks } => looks,
                Written::Two { before, last } => {
                    let both = before.into_iter().chain([last]);
                    both.map(|look| *look).collect()
                }
            },
        }
    }
}

impl Kept {
    /// What the file at `path` holds; none where there is none, or where it does not read, which is logged.
    pub fn read(path: &Path) -> Option<Kept> {
        Kept::known(path).unwrap_or_else(|error| {
            tracing::warn!(path = %path.display(), %error, "an earlier look does not read");
            None
        })
    }

    /// The same, for who has to know that it does not read.
    pub fn known(path: &Path) -> io::Result<Option<Kept>> {
        match fs::read(path) {
            Ok(text) => Ok(Some(serde_json::from_slice(&text)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Writes it to the file at `path`, whole or not at all.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            folder.make_own()?;
        }
        path.replace_with(&serde_json::to_vec(self).map_err(io::Error::other)?)
    }
}

/// Why an earlier look says nothing of a later commit.
#[derive(Debug, Error)]
pub enum NotCarried {
    /// Git does not tell the lines between the two.
    #[error("git does not tell what changed since then: {0}")]
    Git(#[from] ChangeError),
    /// A path is written in a way that is not read here.
    #[error("the path of a file that changed since then does not read")]
    Path,
}

/// Lines that stand together in a patch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Chunk {
    /// The numbers of its lines before.
    pub(crate) old: Range<usize>,
    /// Their numbers after.
    pub(crate) new: Range<usize>,
    /// Each with its sign: `-`, `+` or a blank.
    pub(crate) lines: Vec<(char, String)>,
}

impl Chunk {
    /// Those of the `patch` of one file, and what stands behind the last one.
    pub(crate) fn all(patch: &str) -> (Vec<Chunk>, &str) {
        let (chunks, behind) = Chunk::placed(patch);
        (chunks.into_iter().map(|(chunk, _)| chunk).collect(), behind)
    }

    /// The same, each with the bytes of `patch` that it takes, its head included.
    pub(crate) fn placed(patch: &str) -> (Vec<(Chunk, Range<usize>)>, &str) {
        let mut chunks: Vec<(Chunk, Range<usize>)> = Vec::new();
        // How many lines of the last one are still to come: a line of code may look like a head.
        let mut left = (0, 0);
        let (mut at, mut end) = (0, patch.len());
        for line in patch.split_inclusive('\n') {
            let start = at;
            at += line.len();
            let line = line.strip_suffix('\n').unwrap_or(line);
            let sign = line.chars().next();
            match (chunks.last_mut(), sign) {
                (Some((chunk, place)), Some(sign @ ('-' | '+' | ' ')))
                    if left != (0, 0) =>
                {
                    chunk.lines.push((sign, line[1..].to_owned()));
                    left.0 -= usize::from(sign != '+' && left.0 > 0);
                    left.1 -= usize::from(sign != '-' && left.1 > 0);
                    end = at;
                    place.end = at;
                }
                // It says that the file has no end of line.
                (Some((_, place)), Some('\\')) if end + line.len() + 1 >= at => {
                    end = at;
                    place.end = at;
                }
                _ if left == (0, 0) => {
                    if let Some(chunk) = Chunk::head(line) {
                        left = (chunk.old.len(), chunk.new.len());
                        chunks.push((chunk, start..at));
                        end = at;
                    }
                }
                _ => {}
            }
        }
        (chunks, patch.get(end..).unwrap_or_default())
    }

    /// The one that `line`, `@@ -<from>,<count> +<from>,<count> @@`, begins.
    fn head(line: &str) -> Option<Chunk> {
        let (old, rest) = line.strip_prefix("@@ -")?.split_once(" +")?;
        let (new, _) = rest.split_once(" @@")?;
        let lines = |said: &str| -> Option<Range<usize>> {
            let (from, count) = said.split_once(',').unwrap_or((said, "1"));
            let (from, count): (usize, usize) = (from.parse().ok()?, count.parse().ok()?);
            // Of no lines git names the one before them.
            let from = from + usize::from(count == 0);
            Some(from..from + count)
        };
        Some(Chunk {
            old: lines(old)?,
            new: lines(new)?,
            lines: Vec::new(),
        })
    }

    /// Each line with its sign and its number, that before for one that goes and that after for any other, and the number
    /// after it at which it stands.
    pub(crate) fn numbered(&self) -> impl Iterator<Item = (char, usize, usize, &str)> {
        let (mut old, mut new) = (self.old.start, self.new.start);
        self.lines.iter().map(move |(sign, text)| {
            let at = new;
            let number = if *sign == '-' { old } else { new };
            old += usize::from(*sign != '+');
            new += usize::from(*sign != '-');
            (*sign, number, at, text.as_str())
        })
    }

    /// The `patch` with each line that stands after it behind its number there, right before its sign. One that goes has none.
    pub(crate) fn with_numbers(patch: &str) -> String {
        let mut text = String::with_capacity(patch.len());
        let mut copied = 0;
        for (chunk, place) in Chunk::placed(patch).0 {
            text.push_str(&patch[copied..place.start]);
            copied = place.end;
            let mut number = chunk.new.start;
            let mut lines = patch[place].split_inclusive('\n');
            text.extend(lines.next());
            for line in lines {
                if line.starts_with(['+', ' ']) {
                    let _ = write!(text, "{number}");
                    number += 1;
                }
                text.push_str(line);
            }
        }
        text.push_str(&patch[copied..]);
        text
    }

    /// Its first line that begins with a word, as the head of a function does below its comments.
    fn names(&self) -> &str {
        let lines = self.lines.iter().map(|(_, text)| text.trim());
        let mut words = lines.filter(|text| text.starts_with(char::is_alphabetic));
        let line = words.next().unwrap_or("a change");
        &line[..line.floor_char_boundary(NAME)]
    }
}

/// The patch of a file.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Patch<'p> {
    pub(crate) path: &'p str,
    /// What stands before its first chunk.
    pub(crate) head: &'p str,
    /// All of it.
    pub(crate) text: &'p str,
}

impl Patch<'_> {
    /// The path in the first line of `patch`, `diff --git a/<path> b/<path>`: without renames both are one, and a path may hold
    /// ` b/` itself. None for one that git writes in quotes.
    pub(crate) fn path(patch: &str) -> Option<&str> {
        let both = patch.lines().next()?.strip_prefix("diff --git a/")?;
        let (path, other) = both.split_at_checked(both.len().checked_sub(3)? / 2)?;
        (other.strip_prefix(" b/")? == path).then_some(path)
    }

    /// What it says beside lines: of the file, such as that it is new, and behind the last chunk.
    fn says(&self, behind: &str) -> [String; 2] {
        let lines = self.head.split_inclusive('\n').skip(1);
        let said = lines.filter(|line| {
            let names = ["index ", "--- ", "+++ "];
            !names.iter().any(|name| line.starts_with(name))
        });
        [said.collect(), behind.to_owned()]
    }

    /// The mark of what it `said` of its file.
    fn key(&self, said: &str) -> String {
        mark(&format!("{}\n{said}", self.path))
    }
}

impl Known {
    /// Adds what a text tells `of` a line.
    pub(crate) fn tells_of(&mut self, of: &Said<'_>) {
        let told = self.placed.entry(of.path.to_owned()).or_default();
        told.insert(of.mark_at(of.line));
    }

    /// Adds what `patch` shows, each chunk as a piece.
    pub(crate) fn shows(&mut self, patch: Patch<'_>) {
        let path = patch.path;
        let (chunks, behind) = Chunk::all(patch.text);
        self.told
            .extend(patch.says(behind).map(|said| patch.key(&said)));
        for chunk in chunks {
            for (sign, number, ..) in chunk.numbered() {
                match sign {
                    '-' => self.removed.add(path, number),
                    '+' => {
                        self.added.add(path, number);
                        self.lines.add(path, number)
                    }
                    _ => self.lines.add(path, number),
                };
            }
            if !chunk.new.is_empty() {
                self.pieces.push(KnownPiece {
                    file: path.to_owned(),
                    name: chunk.names().to_owned(),
                    lines: chunk.new,
                    in_view: true,
                });
            }
        }
    }
}

/// What is known of a commit by a look at an earlier one.
#[derive(Clone, Debug)]
pub struct Held {
    /// The commit of that look.
    pub from: Sha,
    known: Known,
    /// Whether the change begins where it began then, so that a line that it takes away has the same number.
    same_base: bool,
    /// The lines of that look that still stand, each by its number now.
    pub(crate) lines: Lines,
    /// Those of them that the change added then.
    added: Lines,
    /// What changed since in each file.
    hunks: BTreeMap<String, Vec<Chunk>>,
    /// The files that changed in a way that has no lines: nothing of them is known.
    lost: BTreeSet<String>,
}

impl Held {
    /// What `look` still says of the change `diff` from `base` to `head`, by what git in `clone` tells between the two
    /// heads.
    pub fn at(
        look: &Look,
        clone: &Checkout,
        (base, head): (&Sha, &Sha),
        diff: &str,
    ) -> Result<Held, NotCarried> {
        let known = &look.known;
        let lines = known.lines.0.keys().chain(known.removed.0.keys());
        let known = lines.chain(known.placed.keys());
        let changed = OfFile::all(diff).into_iter();
        let changed = changed.filter_map(|file| Patch::path(file.text));
        let paths: BTreeSet<&str> = known.map(String::as_str).chain(changed).collect();
        let patch = match look.head == *head || paths.is_empty() {
            true => String::new(),
            false => clone.lines_between(&look.head, head, &paths)?,
        };
        let mut hunks = BTreeMap::new();
        let mut lost = BTreeSet::new();
        for OfFile { text: file, .. } in OfFile::all(&patch) {
            let path = Patch::path(file);
            let path = path.filter(|path| paths.contains(path));
            let path = path.ok_or(NotCarried::Path)?;
            let (changed, _) = Chunk::all(file);
            if changed.is_empty() {
                lost.insert(path.to_owned());
            }
            hunks.insert(path.to_owned(), changed);
        }
        let mut held = Held {
            from: look.head.clone(),
            known: look.known.clone(),
            same_base: look.base == *base,
            lines: Lines::default(),
            added: Lines::default(),
            hunks,
            lost,
        };
        held.lines = held.carried(&held.known.lines);
        held.added = held.carried(&held.known.added);
        Ok(held)
    }

    /// Those of `lines` that still stand, each by its number now.
    fn carried(&self, lines: &Lines) -> Lines {
        let lines = lines.0.iter().map(|(file, Numbers(lines))| {
            let now = lines.iter().filter_map(|line| self.now(file, *line));
            (file.clone(), Numbers(now.collect()))
        });
        Lines(lines.collect())
    }

    /// What changed since in the file at `path`.
    fn hunks(&self, path: &str) -> &[Chunk] {
        self.hunks.get(path).map(Vec::as_slice).unwrap_or_default()
    }

    /// The number that the line `line` of the file at `path` has now; none where it went.
    fn now(&self, path: &str, line: usize) -> Option<usize> {
        match self.lost.contains(path) {
            true => None,
            false => self.hunks(path).moved(line),
        }
    }

    /// The number that the line `line` of the file at `path` had then; none where it came since.
    fn then(&self, path: &str, line: usize) -> Option<usize> {
        if self.lost.contains(path) || self.came(path, line) {
            return None;
        }
        let hunks = self.hunks(path).iter().rev();
        let before = hunks.clone().find(|hunk| hunk.new.end <= line);
        Some(before.map_or(line, |hunk| line - hunk.new.end + hunk.old.end))
    }

    /// Whether the line `line` of the file at `path` came since.
    fn came(&self, path: &str, line: usize) -> bool {
        self.hunks(path).iter().any(|hunk| hunk.new.contains(&line))
    }

    /// Whether something of `lines` of the file at `path` came since, or went from among them.
    pub(crate) fn changed(&self, path: &str, lines: &Range<usize>) -> bool {
        let meets = |hunk: &Chunk| {
            let new = &hunk.new;
            let begins_inside = lines.start < new.start && new.start < lines.end;
            begins_inside || (new.start <= lines.start && lines.start < new.end)
        };
        self.lost.contains(path) || self.hunks(path).iter().any(meets)
    }

    /// Whether its reader has the line `line` of the file at `path`.
    pub(crate) fn has(&self, path: &str, line: usize) -> bool {
        self.lines.has(path, line)
    }

    /// Whether its reader was told that the line `line` of the file at `path` went, by its number where the change begins.
    pub(crate) fn has_gone(&self, path: &str, line: usize) -> bool {
        self.same_base && self.known.removed.has(path, line)
    }

    /// Where `piece` stands now, with what took the place of its lines; none where all of it went.
    fn place(&self, piece: &KnownPiece) -> Option<Range<usize>> {
        match self.lost.contains(&piece.file) {
            true => None,
            false => self.hunks(&piece.file).place(&piece.lines),
        }
    }

    /// Whether its reader was told `of` its place, wherever that stood then.
    pub(crate) fn knows_of(&self, of: &Said<'_>) -> bool {
        let then = self.then(of.path, of.line);
        let told = self.known.placed.get(of.path);
        then.zip(told)
            .is_some_and(|(then, told)| told.contains(&of.mark_at(then)))
    }

    /// The paths of the read functions and types whose files changed since.
    pub(crate) fn followed(&self) -> impl Iterator<Item = &str> {
        let files = self.known.pieces.iter().map(|piece| piece.file.as_str());
        files.filter(|file| !self.hunks(file).is_empty())
    }
}

/// Lines of a file as they are told, each with its number and its sign.
#[derive(Debug, Default)]
struct Told {
    text: String,
    /// The number of the last one that stands now, or behind which one went.
    last: Option<usize>,
}

impl Told {
    /// Says where lines are left out before the one that stands at `at`.
    fn reaches(&mut self, at: usize) {
        if self.last.is_some_and(|last| last + 1 < at) {
            self.text.push_str("        …\n");
        }
    }

    fn stands(&mut self, number: usize, sign: char, line: &str) {
        self.reaches(number);
        self.last = Some(number);
        let _ = writeln!(self.text, "{number:>6} {sign}{line}");
    }

    /// The line that had the `number` before went from before the one at `at`.
    fn went(&mut self, number: usize, at: usize, line: &str) {
        self.reaches(at);
        self.last = Some(at.saturating_sub(1));
        let _ = writeln!(self.text, "{number:>6} -{line}");
    }

    /// The lines of `run`, one behind the other, went from before the one at `at`: of a long one the first is told.
    fn run(&mut self, run: Vec<(usize, &str)>, at: usize) {
        if let [(number, line), .., (last, _)] = run[..]
            && run.len() > RUN
        {
            self.went(number, at, line);
            let _ = writeln!(self.text, "        … up to line {last} of then, gone too");
            return;
        }
        for (number, line) in run {
            self.went(number, at, line);
        }
    }

    fn done(self) -> Option<String> {
        (!self.text.is_empty()).then_some(self.text)
    }
}

/// A text for a reader who holds an earlier look: it tells what is new to them.
#[derive(Clone, Debug)]
pub(crate) struct Since<'h> {
    held: &'h Held,
    /// The files whose patch is told by lines, so that it tells which lines of where the change began went.
    patched: BTreeSet<String>,
    /// The lines that went, as far as they are told, by their numbers then.
    gone: Lines,
    /// How many lines it told that its reader had not read.
    came: usize,
    /// How many lines went that its reader had.
    went: usize,
}

impl<'h> Since<'h> {
    pub(crate) fn of(held: &'h Held) -> Since<'h> {
        Since {
            held,
            patched: BTreeSet::new(),
            gone: Lines::default(),
            came: 0,
            went: 0,
        }
    }

    /// What its reader holds.
    pub(crate) fn held(&self) -> &'h Held {
        self.held
    }

    /// Whether its reader was told `text`.
    pub(crate) fn knows(&self, text: &str) -> bool {
        self.held.known.told.contains(&mark(text))
    }

    /// Whether its reader was told `of` its place, wherever that stood then.
    pub(crate) fn knows_of(&self, of: &Said<'_>) -> bool {
        self.held.knows_of(of)
    }

    /// Tells the lines that went from before the line `at` of the file at `path` and that its reader had, where nothing
    /// told them yet; those too that went where a change began that holds `at`, for the `first` line of what is told.
    fn tells_gone(&mut self, path: &str, (at, first): (usize, bool), told: &mut Told) {
        let held = self.held;
        let here = held
            .hunks(path)
            .iter()
            .filter(|hunk| hunk.new.start == at || (first && hunk.new.contains(&at)));
        for hunk in here {
            let gone = hunk.numbered().filter(|(sign, ..)| *sign == '-');
            let mut run: Vec<(usize, &str)> = Vec::new();
            for (_, number, _, line) in gone {
                // The patch of the change tells it.
                let in_patch = held.same_base
                    && self.patched.contains(path)
                    && !held.known.added.has(path, number);
                if held.known.lines.has(path, number)
                    && !in_patch
                    && self.gone.add(path, number)
                {
                    run.push((number, line));
                }
            }
            self.went += run.len();
            told.run(run, at);
        }
    }

    /// Those of `lines` of `text`, which the file at `path` holds now, that are neither `shown` nor known to its reader, and
    /// between them those that went; none where there are none.
    pub(crate) fn tells(
        &mut self,
        (path, text): (&str, &str),
        lines: Range<usize>,
        shown: &mut Lines,
    ) -> Option<String> {
        let mut told = Told::default();
        let numbered = (1..).zip(text.lines());
        let numbered = numbered
            .skip(lines.start.saturating_sub(1))
            .take(lines.len());
        for (number, line) in numbered {
            self.tells_gone(path, (number, number == lines.start), &mut told);
            if shown.add(path, number) && !self.held.lines.has(path, number) {
                let came = self.held.came(path, number);
                told.stands(number, if came { '+' } else { ' ' }, line);
                self.came += 1;
            }
        }
        let ends = self.held.hunks(path).iter();
        let mut ends = ends.filter(|hunk| hunk.new.is_empty());
        if ends.any(|hunk| hunk.new.start == lines.end) {
            self.tells_gone(path, (lines.end, false), &mut told);
        }
        told.done()
    }

    /// What is new in `chunk` of the patch of the file at `path`; none where nothing is.
    fn tells_chunk(&mut self, path: &str, chunk: &Chunk) -> Option<String> {
        let held = self.held;
        let mut told = Told::default();
        let mut first = true;
        for (sign, number, at, line) in chunk.numbered() {
            if sign == '-' {
                if !(held.same_base && held.known.removed.has(path, number)) {
                    told.went(number, at, line);
                    self.went += 1;
                }
                continue;
            }
            self.tells_gone(path, (number, first), &mut told);
            first = false;
            // The base may have taken out a line that the change keeps, which adds it now.
            let adds = sign == '+' && !held.same_base && !held.added.has(path, number);
            if adds || !held.lines.has(path, number) {
                let came = adds || held.came(path, number);
                told.stands(number, if came { '+' } else { ' ' }, line);
                self.came += 1;
            }
        }
        self.tells_gone(path, (chunk.new.end, false), &mut told);
        told.done()
    }

    /// What is new in `patch`; none where nothing is.
    pub(crate) fn tells_patch(&mut self, patch: Patch<'_>) -> Option<String> {
        let held = self.held;
        let path = patch.path;
        let (chunks, behind) = Chunk::all(patch.text);
        self.patched.insert(path.to_owned());
        let mut body = String::new();
        let [said, behind] = patch.says(behind).map(|said| {
            let is_new = !held.known.told.contains(&patch.key(&said));
            if is_new { said } else { String::new() }
        });
        // The head of a file that goes would have a long text left out, which is told here by its lines.
        body.push_str(&said.replace("deleted file mode", "the file goes, of mode"));
        for chunk in &chunks {
            if let Some(told) = self.tells_chunk(path, chunk) {
                let _ = writeln!(
                    body,
                    "@@ from line {}: {}\n{told}",
                    chunk.new.start,
                    chunk.names()
                );
            }
        }
        body.push_str(&behind);
        if !body.is_empty() && !body.ends_with('\n') {
            body.push('\n');
        }
        (!body.is_empty()).then(|| format!("diff --git a/{path} b/{path}\n{body}"))
    }

    /// The files that the change touched then and that are none of the `changed` ones now.
    pub(crate) fn taken_back(&self, changed: &BTreeSet<&str>) -> Option<String> {
        let files = self.held.known.changed.iter();
        let files: BTreeSet<&str> = files.map(String::as_str).collect();
        let back: Vec<&str> = files.difference(changed).copied().collect();
        (!back.is_empty()).then(|| {
            format!(
                "\nThe change leaves these files as they were again: {}\n",
                back.join(", ")
            )
        })
    }

    /// Those of `texts` that its reader was not told, each head only where one of them stands below it.
    pub(crate) fn untold(&self, texts: Vec<Text<'_>>) -> Vec<String> {
        let mut head = None;
        let mut left = Vec::new();
        for Text { text, of } in texts {
            let knows = match &of {
                Some(of) => self.knows_of(of),
                None => self.knows(&text),
            };
            if text.starts_with("\n### ") {
                head = Some(text);
            } else if !knows {
                left.extend(head.take());
                left.push(text);
            }
        }
        left
    }

    /// What became of the functions and types that its reader had and that no text above tells: the lines that changed, and
    /// the names of those that went, that stand around the change no longer, or that moved. `view` has those that stand around
    /// the change, none where nobody looked at that, `texts` the files that changed.
    pub(crate) fn follows(
        &mut self,
        view: Option<&[KnownPiece]>,
        texts: &BTreeMap<String, String>,
        shown: &mut Lines,
    ) -> Vec<String> {
        let held = self.held;
        let mut changed = Vec::new();
        let (mut gone, mut left, mut moved) = (Vec::new(), Vec::new(), Vec::new());
        for piece in &held.known.pieces {
            let KnownPiece {
                file,
                name,
                lines,
                in_view,
            } = piece;
            let Some(now) = held.place(piece) else {
                gone.push(format!("`{name}` {file}"));
                continue;
            };
            let is_here =
                view.is_none_or(|view| view.iter().any(|one| one.meets(file, &now)));
            let is_above = shown.has(file, now.start);
            let text = texts.get(file).filter(|_| !held.hunks(file).is_empty());
            let new = text.and_then(|text| self.tells((file, text), now.clone(), shown));
            if let Some(new) = new {
                changed.push(format!("\n#### `{name}` {file}:{}\n{new}", now.start));
            } else if *in_view && !is_here && !is_above {
                left.push(format!("`{name}` {file}"));
            }
            if *in_view && now.start != lines.start {
                moved.push(format!(
                    "`{name}` {file}:{} is at {}",
                    lines.start, now.start
                ));
            }
        }
        if !changed.is_empty() {
            let head =
                format!("\n### Read before, and changed since: {}\n", changed.len());
            changed.insert(0, head);
        }
        let named = [
            ("Gone from the code", gone),
            ("No longer around the change, else as you read it", left),
            ("Moved in its file", moved),
        ];
        let named = named.into_iter().filter(|(_, names)| !names.is_empty());
        changed.extend(
            named.map(|(said, names)| format!("\n{said}: {}\n", names.join("; "))),
        );
        changed
    }

    /// The functions and types that its reader has now beside those `told` them with this text.
    pub(crate) fn pieces(
        &self,
        view: &[KnownPiece],
        mut told: Vec<KnownPiece>,
    ) -> Vec<KnownPiece> {
        let places: BTreeSet<(String, usize)> = told
            .iter()
            .map(|piece| (piece.file.clone(), piece.lines.start))
            .collect();
        let before = self.held.known.pieces.iter().filter_map(|piece| {
            let lines = self.held.place(piece)?;
            Some(KnownPiece {
                in_view: view.iter().any(|one| one.meets(&piece.file, &lines)),
                lines,
                ..piece.clone()
            })
        });
        told.extend(
            before.filter(|one| !places.contains(&(one.file.clone(), one.lines.start))),
        );
        told
    }

    /// The first words of the text of `pr`: since when it tells, how much, how it is read, and what a reader does who has not
    /// read that look. A subagent has the conversation of its session, though it read nothing of it. With `names` something of
    /// the change stands by its name alone.
    pub(crate) fn begins(&self, pr: &PullRequestRef, names: bool) -> String {
        let (but, whole) = match names {
            true => (
                ", but for what stands by its name alone, which you were not shown",
                "the change as at a first look, with the list of what is left out",
            ),
            false => ("", "all of the change"),
        };
        format!(
            "Since your look at {}: only what is new to you stands here, {} lines, and {} that went. All else is as you read it{but}. \
             `+` came since, `-` went, by its number then, and a line without a sign you had not read yet. Did you not read that \
             look yourself, as a subagent that was handed this one? `co pr take {pr} --whole` prints {whole}.\n\n",
            self.held.from, self.came, self.went
        )
    }
}
