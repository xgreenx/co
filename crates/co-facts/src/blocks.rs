//! Code that stands in several places, and how a lint tells of it.

use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::BTreeMap,
    fmt::{
        self,
        Display,
        Formatter,
    },
    hash::{
        DefaultHasher,
        Hash as _,
        Hasher as _,
    },
    ptr,
};

/// How many blocks of one file a sentence names with their places. A file that is a copy of another has any number.
const NAMED: usize = 10;
/// How many places of one block it names.
const PLACES: usize = 12;

/// A place in the code.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Stands {
    /// The file.
    pub file: String,
    /// The line, from 1.
    pub line: u32,
}

impl Display for Stands {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.file, self.line)
    }
}

impl Stands {
    /// The texts of `places`, one after the other: `a.rs:1, b.rs:5 and c.rs:9`. Of many the last are counted.
    pub fn listed(places: impl IntoIterator<Item = impl Display>) -> String {
        let mut places = places.into_iter();
        let named: Vec<String> = places
            .by_ref()
            .take(PLACES)
            .map(|place| place.to_string())
            .collect();
        let left = places.count();
        let more = (left > 0).then(|| format!("{left} more"));
        let places: Vec<String> = named.into_iter().chain(more).collect();
        match places.split_last() {
            Some((last, [])) => last.clone(),
            Some((last, most)) => format!("{} and {last}", most.join(", ")),
            None => String::new(),
        }
    }
}

/// A block of a file that stands elsewhere too.
#[derive(Clone, Copy, Debug)]
pub struct Block<'b> {
    /// Its file.
    pub file: &'b str,
    /// Its first line, from 1.
    pub first: u32,
    /// How many lines it has.
    pub lines: u32,
    /// Each place where it stands, its own among them, in their order. Equal blocks share them.
    pub stands: &'b [Stands],
}

/// Blocks of one file that one question is about, as one sentence tells of them: each with all its places, the longest
/// first.
#[derive(Clone, Debug)]
pub struct Blocks<'b> {
    longest: Block<'b>,
    more: Vec<Block<'b>>,
}

impl<'b> Block<'b> {
    /// How many words a block that stands twice has at least: no index knows of a shorter one.
    pub const WORDS: usize = 50;

    /// Whether it lies in `outer`, a block of the same file.
    fn is_in(&self, outer: &Block<'_>) -> bool {
        outer.first <= self.first && self.first + self.lines <= outer.first + outer.lines
    }

    /// Whether `outer` tells of it by its own places, in whichever file the two stand: each place of this one lies whole in
    /// another one of that. The places of both stand in their order, so one walk along them tells.
    fn is_told_by(&self, outer: &Block<'_>) -> bool {
        // Equal blocks share their places.
        if ptr::eq(self.stands, outer.stands) {
            return true;
        }
        let Some(spare) = outer.lines.checked_sub(self.lines) else {
            return false;
        };
        let mut left = outer.stands.iter();
        self.stands.iter().all(|one| {
            let ends_behind =
                |of: &&Stands| (&of.file, of.line + spare) >= (&one.file, one.line);
            left.find(ends_behind)
                .is_some_and(|of| of.file == one.file && of.line <= one.line)
        })
    }

    /// Each other place where it stands, those in other files first.
    pub fn elsewhere(&self) -> impl Iterator<Item = &'b Stands> + use<'b> {
        let Block {
            file,
            first,
            stands,
            ..
        } = *self;
        let others = stands.iter().filter(move |one| one.file != file);
        let own = stands
            .iter()
            .filter(move |one| one.file == file && one.line != first);
        others.chain(own)
    }

    /// The files other than its own in which it stands, each once.
    fn others(&self) -> impl Iterator<Item = &'b str> + use<'b> {
        let own = self.file;
        let files = self.stands.chunk_by(|one, other| one.file == other.file);
        files
            .filter_map(|of_file| Some(of_file.first()?.file.as_str()))
            .filter(move |file| *file != own)
    }
}

impl<'b> Blocks<'b> {
    /// Those of `blocks` that stand somewhere else, together where they are of one file and stand in the same others, or
    /// where one lies in the other. A copy is told once: at the first of the files, and there at the first of its places.
    pub fn by_files(blocks: impl IntoIterator<Item = Block<'b>>) -> Vec<Blocks<'b>> {
        let mut by_file: BTreeMap<&str, Vec<Block<'b>>> = BTreeMap::new();
        for block in blocks {
            if block.elsewhere().next().is_some() {
                by_file.entry(block.file).or_default().push(block);
            }
        }
        let mut all: Vec<Blocks<'b>> = Vec::new();
        for mut blocks in by_file.into_values() {
            blocks.sort_by(|one, other| {
                (other.lines, one.first).cmp(&(one.lines, other.first))
            });
            let mut of_file: Vec<Blocks<'b>> = Vec::new();
            for block in blocks {
                let is_told = all
                    .iter()
                    .chain(&of_file)
                    .flat_map(Blocks::all)
                    .any(|outer| block.is_told_by(outer));
                if is_told {
                    continue;
                }
                let around = of_file
                    .iter()
                    .position(|of| of.all().any(|outer| block.is_in(outer)));
                let at = around.or_else(|| {
                    of_file
                        .iter()
                        .position(|of| of.longest.others().eq(block.others()))
                });
                match at.and_then(|at| of_file.get_mut(at)) {
                    Some(of) => of.more.push(block),
                    None => of_file.push(Blocks {
                        longest: block,
                        more: Vec::new(),
                    }),
                }
            }
            all.append(&mut of_file);
        }
        all
    }

    /// Each of them.
    fn all(&self) -> impl Iterator<Item = &Block<'b>> {
        [&self.longest].into_iter().chain(&self.more)
    }

    /// Their file.
    pub fn file(&self) -> &'b str {
        self.longest.file
    }

    /// The first line of the longest.
    pub fn first(&self) -> u32 {
        self.longest.first
    }

    /// What they are known by: the other files in which the longest stands, so an edit of its words leaves an answer as it is.
    pub fn key(&self) -> String {
        let Block { file, .. } = self.longest;
        let mut others = self.longest.others();
        match (others.next(), others.next()) {
            (None, _) => format!("copy of {file}"),
            (Some(other), None) => format!("copy of {other}"),
            (Some(_), Some(_)) => {
                let mut files = DefaultHasher::new();
                self.longest
                    .others()
                    .for_each(|other| other.hash(&mut files));
                format!("copy of {:016x}", files.finish())
            }
        }
    }
}

impl Display for Blocks<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let Blocks { longest, more } = self;
        write!(
            f,
            "{} lines stand at {} too",
            longest.lines,
            Stands::listed(longest.elsewhere())
        )?;
        for one in more.iter().take(NAMED - 1) {
            write!(
                f,
                "; {} from line {} at {}",
                one.lines,
                one.first,
                Stands::listed(one.elsewhere())
            )?;
        }
        match more.len().saturating_sub(NAMED - 1) {
            0 => Ok(()),
            left => write!(f, "; and {left} more blocks"),
        }
    }
}
