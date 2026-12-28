//! Code that stands in several places, and how a lint tells of it.

use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt::{
        self,
        Display,
        Formatter,
    },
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
    pub fn listed(places: &[impl Display]) -> String {
        let named = places.iter().take(PLACES).map(ToString::to_string);
        let left = places.len().saturating_sub(PLACES);
        let more = (left > 0).then(|| format!("{left} more"));
        let places: Vec<String> = named.chain(more).collect();
        match places.split_last() {
            Some((last, [])) => last.clone(),
            Some((last, most)) => format!("{} and {last}", most.join(", ")),
            None => String::new(),
        }
    }

    /// Brings `places`, where a block of `file` stands too, into the order in which they are told: those in other files
    /// first.
    pub fn sort(file: &str, places: &mut [Stands]) {
        places.sort_by(|one, other| {
            (one.file == file, one).cmp(&(other.file == file, other))
        });
    }
}

/// A block of a file that stands elsewhere too.
#[derive(Clone, Copy, Debug)]
pub struct Block<'b> {
    /// Its first line, from 1.
    pub first: u32,
    /// How many lines it has.
    pub lines: u32,
    /// What two blocks of the same words have in common.
    pub mark: u64,
    /// Each other place where it stands.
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
    /// Whether it lies in `outer`, a block of the same file.
    fn is_in(&self, outer: &Block<'_>) -> bool {
        outer.first <= self.first && self.first + self.lines <= outer.first + outer.lines
    }

    /// Whether `outer`, a block of the same file, tells of it by its own places: this one lies in it there and at each other
    /// place.
    fn is_told_by(&self, outer: &Block<'_>) -> bool {
        self.is_in(outer)
            && self.stands.iter().all(|one| {
                let mut outers = outer.stands.iter();
                outers.any(|of| {
                    of.file == one.file
                        && (of.line..of.line + outer.lines).contains(&one.line)
                })
            })
    }

    /// The files other than its own, `file`, in which it stands.
    fn others(&self, file: &str) -> BTreeSet<&'b str> {
        let files = self.stands.iter().map(|one| one.file.as_str());
        files.filter(|other| *other != file).collect()
    }
}

impl<'b> Blocks<'b> {
    /// Those of `blocks`, each with its file, together where they are of one file and stand in the same others, or where
    /// one lies in the other.
    pub fn by_files<'f>(
        blocks: impl IntoIterator<Item = (&'f str, Block<'b>)>,
    ) -> Vec<(&'f str, Blocks<'b>)> {
        let mut by_file: BTreeMap<&str, Vec<Block<'b>>> = BTreeMap::new();
        for (file, block) in blocks {
            by_file.entry(file).or_default().push(block);
        }
        let mut all: Vec<(&str, Blocks<'b>)> = Vec::new();
        for (file, mut blocks) in by_file {
            blocks.sort_by(|one, other| {
                (other.lines, one.first).cmp(&(one.lines, other.first))
            });
            let mut of_file: Vec<Blocks<'b>> = Vec::new();
            for block in blocks {
                let is_told = of_file
                    .iter()
                    .flat_map(Blocks::all)
                    .any(|outer| block.is_told_by(outer));
                if is_told {
                    continue;
                }
                let others = block.others(file);
                let around = of_file
                    .iter()
                    .position(|of| of.all().any(|outer| block.is_in(outer)));
                let at = around.or_else(|| {
                    of_file
                        .iter()
                        .position(|of| of.longest.others(file) == others)
                });
                match at.and_then(|at| of_file.get_mut(at)) {
                    Some(of) => of.more.push(block),
                    None => of_file.push(Blocks {
                        longest: block,
                        more: Vec::new(),
                    }),
                }
            }
            all.extend(of_file.into_iter().map(|of| (file, of)));
        }
        all
    }

    /// Each of them.
    fn all(&self) -> impl Iterator<Item = &Block<'b>> {
        [&self.longest].into_iter().chain(&self.more)
    }

    /// The first line of the longest.
    pub fn first(&self) -> u32 {
        self.longest.first
    }

    /// What they are known by: the words of the longest, wherever else those stand.
    pub fn key(&self) -> String {
        format!("copy {:016x}", self.longest.mark)
    }
}

impl Display for Blocks<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let Blocks { longest, more } = self;
        write!(
            f,
            "{} lines stand at {} too",
            longest.lines,
            Stands::listed(longest.stands)
        )?;
        for one in more.iter().take(NAMED - 1) {
            write!(
                f,
                "; {} from line {} at {}",
                one.lines,
                one.first,
                Stands::listed(one.stands)
            )?;
        }
        match more.len().saturating_sub(NAMED - 1) {
            0 => Ok(()),
            left => write!(f, "; and {left} more blocks"),
        }
    }
}
