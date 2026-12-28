//! The blocks of code that stand in two places.

use co_facts::{
    Find,
    Piece,
    Run,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    hash::{
        DefaultHasher,
        Hash as _,
        Hasher as _,
    },
};

/// The lint's name.
const LINT: &str = "copied-block";
/// How many words a copy has at least.
const WORDS: u32 = 50;
/// How many lines a copy has at least. Shorter ones are mostly the first lines of two tests, which nobody would join.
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
    /// The file of the other one.
    other: String,
    /// The other one's first line.
    stands: u32,
    /// What two blocks of the same words have in common.
    mark: u64,
}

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

    /// The block of `count` pieces at `at`, which stands at `other` too; none where it is a short one.
    fn copied(&self, at: At, other: At, count: usize) -> Option<Copied> {
        let block = self.from(at).get(..count)?;
        let (first, last) = (block.first()?.first, block.last()?.last);
        let lines = last + 1 - first;
        let words: u32 = block.iter().map(|piece| piece.words).sum();
        if lines < LINES || words < WORDS {
            return None;
        }
        let mut mark = DefaultHasher::new();
        block.iter().for_each(|piece| piece.mark.hash(&mut mark));
        Some(Copied {
            file: self.0.get(at.0)?.file.clone(),
            first,
            lines,
            other: self.0.get(other.0)?.file.clone(),
            stands: self.from(other).first()?.first,
            mark: mark.finish(),
        })
    }
}

impl Copied {
    /// The longest block at each place of `runs` that stands somewhere else in them too, but for one inside another.
    pub(crate) fn among(runs: &[&Run]) -> Vec<Copied> {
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
        let mut best: BTreeMap<At, (usize, At)> = BTreeMap::new();
        for pair in places.windows(2) {
            let &[one, other] = pair else { continue };
            let count = runs.same(one, other);
            for (at, other) in [(one, other), (other, one)] {
                let longest = best.entry(at).or_insert((0, other));
                if count > longest.0 {
                    *longest = (count, other);
                }
            }
        }
        let mut found: Vec<Copied> = Vec::new();
        let mut covered = (0, 0);
        for (at, (count, other)) in best {
            if at.0 == covered.0 && at.1 + count <= covered.1 {
                continue;
            }
            if let Some(copied) = runs.copied(at, other, count) {
                covered = (at.0, at.1 + count);
                found.push(copied);
            }
        }
        // A block inside a copied one is no copy of its own.
        found.sort_by(|one, other| {
            (&one.file, one.first, other.lines).cmp(&(
                &other.file,
                other.first,
                one.lines,
            ))
        });
        let mut outermost: Vec<Copied> = Vec::new();
        for one in found {
            let within = outermost.last().is_some_and(|last| {
                last.file == one.file && one.first + one.lines <= last.first + last.lines
            });
            if !within {
                outermost.push(one);
            }
        }
        outermost
    }

    /// The blocks that a change adds, where `before` stood without it and `after` with it: one between the same two files,
    /// the longest. The other file has to be one that `is_known`.
    pub(crate) fn added(
        before: &[Copied],
        after: &[Copied],
        is_known: &dyn Fn(&str) -> bool,
    ) -> Vec<Find> {
        let times = |all: &[Copied]| {
            let mut times: HashMap<u64, u32> = HashMap::new();
            for one in all {
                *times.entry(one.mark).or_default() += 1;
            }
            times
        };
        let (had, has) = (times(before), times(after));
        let paired: BTreeSet<(&str, &str)> = before
            .iter()
            .map(|one| (one.file.as_str(), one.other.as_str()))
            .collect();
        let mut pairs: BTreeMap<(&str, &str), Vec<&Copied>> = BTreeMap::new();
        for one in after.iter().filter(|one| is_known(&one.other)) {
            let pair = (one.file.as_str(), one.other.as_str());
            if has.get(&one.mark) > had.get(&one.mark) && !paired.contains(&pair) {
                pairs.entry(pair).or_default().push(one);
            }
        }
        let longest = pairs.values().filter_map(|blocks| {
            let longest = blocks.iter().max_by_key(|one| one.lines)?;
            Some((longest, blocks.len()))
        });
        longest
            .map(|(one, count)| {
                let more = match count {
                    1 => String::new(),
                    _ => format!(", and {} more blocks of the two files", count - 1),
                };
                Find {
                    file: one.file.clone(),
                    line: one.first,
                    lint: LINT.to_owned(),
                    key: format!("copy of {}", one.other),
                    says: format!(
                        "{} lines stand at {}:{} too{more}",
                        one.lines, one.other, one.stands
                    ),
                }
            })
            .collect()
    }
}
