//! The blocks of code that stand in two places.

use co_facts::{
    Block,
    Blocks,
    Find,
    Piece,
    Run,
    Stands,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::{
        BTreeMap,
        HashMap,
        hash_map::Entry,
    },
    hash::{
        DefaultHasher,
        Hash as _,
        Hasher as _,
    },
    ops::Range,
};

/// The lint's name.
const LINT: &str = "copied-block";
/// How many lines a copy has at least, without those that a trait gives. Shorter ones are mostly the first lines of two tests, which nobody would join.
const LINES: u32 = 10;

/// A block that stands somewhere else too: statements or items that follow one another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Copied {
    /// Its file.
    file: String,
    /// Its first line, from 1.
    first: u32,
    /// How many lines it has.
    lines: u32,
}

/// Blocks of the same words. They share one list of their places.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Alike {
    /// What two blocks of the same words have in common.
    mark: u64,
    /// How many words each has.
    words: usize,
    /// Each place where one stands, in their order.
    stands: Vec<Stands>,
    /// Each of them that lies in no other copied block.
    blocks: Vec<Copied>,
}

/// The blocks of a repository that stand in several places.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Copies(Vec<Alike>);

/// A place in the runs: the number of the run, then that of the piece.
type At = (usize, usize);

/// The runs of a repository's code.
struct Runs<'r>(&'r [&'r Run]);

impl<'r> Runs<'r> {
    /// The pieces from `at` to the end of their run.
    fn from(&self, (run, piece): At) -> &'r [Piece] {
        let run = self.0.get(run);
        run.and_then(|run| run.pieces.get(piece..))
            .unwrap_or_default()
    }

    /// The marks of the pieces from `at` on.
    fn marks(&self, at: At) -> impl Iterator<Item = u64> + use<'r> {
        self.from(at).iter().map(|piece| piece.mark)
    }

    /// How many pieces are the same from both places on. A block ends before the other one begins.
    fn same(&self, one: At, other: At) -> usize {
        let same = self
            .marks(one)
            .zip(self.marks(other))
            .take_while(|(one, other)| one == other);
        let apart = if one.0 == other.0 {
            one.1.abs_diff(other.1)
        } else {
            usize::MAX
        };
        same.count().min(apart)
    }

    /// Whether the `count` pieces from `one` on stand at `other` too.
    fn begins(&self, one: At, other: At, count: usize) -> bool {
        let marks = |at| self.marks(at).take(count);
        marks(one).eq(marks(other))
    }

    /// The block of `count` pieces at `at`: its file, its first line and how many it has. None where it is a short one.
    fn block(&self, at: At, count: usize) -> Option<(&'r str, u32, u32)> {
        let block = self.from(at).get(..count)?;
        let (first, last) = (block.first()?.first, block.last()?.last);
        let lines = last + 1 - first;
        let given: u32 = block.iter().map(|piece| piece.head).sum();
        if lines.saturating_sub(given) < LINES || self.words(at, count) < Block::WORDS {
            return None;
        }
        Some((&self.0.get(at.0)?.file, first, lines))
    }

    /// How many words the `count` pieces from `at` on have.
    fn words(&self, at: At, count: usize) -> usize {
        let pieces = self.from(at).iter().take(count);
        pieces.map(|piece| piece.words as usize).sum()
    }

    /// Where among `places` those stand that begin with the `count` pieces of the one with the number `nth`: whatever begins
    /// alike stands side by side there.
    fn alike(&self, places: &[At], nth: usize, count: usize) -> Option<Range<usize>> {
        let at = *places.get(nth)?;
        let begins = |other: &At| self.begins(at, *other, count);
        let start = places.get(..nth)?.partition_point(|other| !begins(other));
        let behind = places.get(nth..)?.partition_point(begins);
        Some(start..nth + behind)
    }

    /// The `count` pieces from each of `places` on, which are the same.
    fn shared(&self, places: &[At], count: usize) -> Alike {
        let mut mark = DefaultHasher::new();
        let words = places.first().map_or(0, |at| self.words(*at, count));
        let first = places.first().into_iter();
        first
            .flat_map(|at| self.marks(*at).take(count))
            .for_each(|piece| piece.hash(&mut mark));
        let mut places = places.to_vec();
        places.sort_unstable();
        // One that begins inside the one before it is no second one.
        let mut taken = (0, 0);
        places.retain(|at| {
            let is_apart = *at >= taken;
            if is_apart {
                taken = (at.0, at.1 + count);
            }
            is_apart
        });
        let stands = places.iter().filter_map(|at| {
            Some(Stands {
                file: self.0.get(at.0)?.file.clone(),
                line: self.from(*at).first()?.first,
            })
        });
        let mut stands: Vec<Stands> = stands.collect();
        stands.sort();
        Alike {
            mark: mark.finish(),
            words,
            stands,
            blocks: Vec::new(),
        }
    }
}

/// How much of a file stands in another one too.
#[derive(Clone, Copy, Debug, Default)]
struct Extent {
    blocks: u32,
    lines: u32,
}

impl Extent {
    /// Whether it holds a block that `before` lacked. An edit inside a block cuts it in two, which makes more blocks of no
    /// more lines.
    fn outgrew(self, before: Extent) -> bool {
        self.blocks > before.blocks && self.lines > before.lines
    }
}

impl Alike {
    /// Whether one of the file `one` and another one of the file `other` are among them.
    fn joins(&self, one: &str, other: &str) -> bool {
        let has = |file: &str, more: usize| {
            let first = self
                .stands
                .partition_point(|place| place.file.as_str() < file);
            let last = self.stands.get(first + more);
            last.is_some_and(|place| place.file == file)
        };
        has(one, 0) && has(other, usize::from(one == other))
    }
}

/// The copied blocks of each file, each with those of the same words.
#[derive(Default)]
struct ByFile<'c>(HashMap<&'c str, Vec<(&'c Copied, &'c Alike)>>);

impl ByFile<'_> {
    /// How much of the file `one` stands in the file `other` too, or twice in it where both are the same.
    fn extent(&self, one: &str, other: &str) -> Extent {
        tracing::trace!(one, other, "what two files share is counted");
        let blocks = self.0.get(one).into_iter().flatten();
        let shared = blocks.filter(|(_, alike)| alike.joins(one, other));
        shared.fold(Extent::default(), |extent, (block, _)| Extent {
            blocks: extent.blocks + 1,
            lines: extent.lines + block.lines,
        })
    }
}

impl Copies {
    /// Each file that holds one.
    pub(crate) fn files(&self) -> impl Iterator<Item = &str> {
        self.0.iter().flat_map(|alike| {
            let stands = alike.stands.iter().map(|one| one.file.as_str());
            stands.chain(alike.blocks.iter().map(|one| one.file.as_str()))
        })
    }

    /// The longest block at each place of `runs` that stands somewhere else in them too, but for one inside another.
    pub(crate) fn among(runs: &[&Run]) -> Copies {
        let runs = Runs(runs);
        let mut places: Vec<At> = (0..runs.0.len())
            .flat_map(|run| (0..runs.from((run, 0)).len()).map(move |piece| (run, piece)))
            .collect();
        // Whatever begins alike stands side by side then.
        places.sort_by(|one, other| {
            runs.marks(*one)
                .cmp(runs.marks(*other))
                .then(one.cmp(other))
        });
        // The number of each place there, and how many pieces from it on stand somewhere else.
        let mut best: BTreeMap<At, (usize, usize)> = BTreeMap::new();
        for (nth, pair) in places.windows(2).enumerate() {
            let &[one, other] = pair else { continue };
            let count = runs.same(one, other);
            for (at, nth) in [(one, nth), (other, nth + 1)] {
                let (_, longest) = best.entry(at).or_insert((nth, 0));
                *longest = count.max(*longest);
            }
        }
        let mut found = Vec::new();
        let mut covered = (0, 0);
        for (at, (nth, count)) in best {
            if at.0 == covered.0 && at.1 + count <= covered.1 {
                continue;
            }
            if let Some(block) = runs.block(at, count) {
                covered = (at.0, at.1 + count);
                found.push((block, nth, count));
            }
        }
        // A block inside a copied one is no copy of its own.
        found.sort_by(|((file, first, lines), ..), ((other, from, long), ..)| {
            (file, first, long).cmp(&(other, from, lines))
        });
        let mut all: Vec<Alike> = Vec::new();
        let mut numbers: HashMap<(usize, usize), usize> = HashMap::new();
        let mut outermost: Option<(&str, u32)> = None;
        for ((file, first, lines), nth, count) in found {
            let end = first + lines;
            if outermost.is_some_and(|(of, last)| of == file && end <= last) {
                continue;
            }
            let Some(range) = runs.alike(&places, nth, count) else {
                continue;
            };
            let number = match numbers.entry((range.start, count)) {
                Entry::Occupied(number) => *number.get(),
                Entry::Vacant(number) => {
                    let places = places.get(range).unwrap_or_default();
                    let number = *number.insert(all.len());
                    all.push(runs.shared(places, count));
                    number
                }
            };
            if let Some(alike) = all.get_mut(number) {
                outermost = Some((file, end));
                alike.blocks.push(Copied {
                    file: file.to_owned(),
                    first,
                    lines,
                });
            }
        }
        Copies(all)
    }

    /// Takes in those of other code, which was compared by itself.
    pub(crate) fn extend(&mut self, more: Copies) {
        self.0.extend(more.0);
    }

    /// Each block of at least so many `words`, with those of the same words.
    fn each(&self, words: usize) -> impl Iterator<Item = (&Copied, &Alike)> {
        let all = self.0.iter().filter(move |alike| alike.words >= words);
        all.flat_map(|alike| alike.blocks.iter().map(move |one| (one, alike)))
    }

    /// How often each block of at least so many `words` stands, in all files and in each.
    fn times(&self, words: usize) -> HashMap<(Option<&str>, u64), u32> {
        let mut times = HashMap::new();
        for (one, alike) in self.each(words) {
            for file in [None, Some(one.file.as_str())] {
                *times.entry((file, alike.mark)).or_default() += 1;
            }
        }
        times
    }

    /// The blocks of each file that have at least so many `words`, each with those of the same ones.
    fn by_file(&self, words: usize) -> ByFile<'_> {
        let mut by_file = ByFile::default();
        for (one, alike) in self.each(words) {
            by_file.0.entry(&one.file).or_default().push((one, alike));
        }
        by_file
    }

    /// Those of the blocks of at least so many `words` that a change adds, where `before` stood without it: one find for those of a file that
    /// stand in the same others. One between two files that share no more than before is an edit of what they shared. Another
    /// file has to be one that `is_known`, and its own one that `is_asked` about.
    pub(crate) fn added(
        &self,
        before: &Copies,
        words: usize,
        is_known: &dyn Fn(&str) -> bool,
        is_asked: &dyn Fn(&str) -> bool,
    ) -> Vec<Find> {
        let (had, has) = (before.times(words), self.times(words));
        let grew = |file: Option<&str>, mark: u64| {
            has.get(&(file, mark)) > had.get(&(file, mark))
        };
        let new = self.each(words).filter(|(one, alike)| {
            is_asked(&one.file)
                && grew(None, alike.mark)
                && grew(Some(&one.file), alike.mark)
        });
        let mut new_of: BTreeMap<&str, Vec<Block<'_>>> = BTreeMap::new();
        for (one, alike) in new {
            new_of.entry(&one.file).or_default().push(Block {
                file: &one.file,
                first: one.first,
                lines: one.lines,
                stands: &alike.stands,
            });
        }
        let (shared, shares) = (before.by_file(words), self.by_file(words));
        // Only the pairs of one file at a time are kept: those of all files that share a block would be too many.
        let new = new_of.into_iter().flat_map(|(file, mut blocks)| {
            let mut asked: HashMap<&str, bool> = HashMap::new();
            let mut shares_more = |other| {
                *asked.entry(other).or_insert_with(|| {
                    let before = shared.extent(file, other);
                    shares.extent(file, other).outgrew(before)
                })
            };
            blocks.retain(|block| {
                block
                    .elsewhere()
                    .any(|of| is_known(&of.file) && shares_more(of.file.as_str()))
            });
            blocks
        });
        let finds = Blocks::by_files(new).into_iter();
        finds
            .map(|blocks| Find {
                file: blocks.file().to_owned(),
                line: blocks.first(),
                lint: LINT.to_owned(),
                key: blocks.key(),
                says: blocks.to_string(),
            })
            .collect()
    }
}
