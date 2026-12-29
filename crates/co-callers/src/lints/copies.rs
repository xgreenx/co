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
    /// Each other place where it stands, those in other files first.
    stands: Vec<Stands>,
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

    /// Whether the `count` pieces from `one` on stand at `other` too.
    fn begins(&self, one: At, other: At, count: usize) -> bool {
        let same = self.marks(one).take(count).zip(self.marks(other));
        same.filter(|(one, other)| one == other).count() == count
    }

    /// The block of `count` pieces that stands at the one of `places` with the number `nth`, and wherever else in them;
    /// whatever begins alike stands side by side there. None where it is a short one.
    fn copied(&self, places: &[At], nth: usize, count: usize) -> Option<Copied> {
        let at = *places.get(nth)?;
        let block = self.from(at).get(..count)?;
        let (first, last) = (block.first()?.first, block.last()?.last);
        let lines = last + 1 - first;
        let given: u32 = block.iter().map(|piece| piece.head).sum();
        let words: u32 = block.iter().map(|piece| piece.words).sum();
        if lines.saturating_sub(given) < LINES || words < WORDS {
            return None;
        }
        let file = &self.0.get(at.0)?.file;
        let (before, behind) = (places.get(..nth)?, places.get(nth + 1..)?);
        let alike = |other: &&At| self.begins(at, **other, count);
        let others = before.iter().rev().take_while(alike);
        let others = others.chain(behind.iter().take_while(alike));
        // One that begins inside the block is no second one.
        let others = others.filter(|other| self.same(at, **other) >= count);
        let mut stands: Vec<Stands> = others
            .filter_map(|other| {
                Some(Stands {
                    file: self.0.get(other.0)?.file.clone(),
                    line: self.from(*other).first()?.first,
                })
            })
            .collect();
        Stands::sort(file, &mut stands);
        let mut mark = DefaultHasher::new();
        block.iter().for_each(|piece| piece.mark.hash(&mut mark));
        Some(Copied {
            file: file.clone(),
            first,
            lines,
            stands,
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
        let mut found: Vec<Copied> = Vec::new();
        let mut covered = (0, 0);
        for (at, (nth, count)) in best {
            if at.0 == covered.0 && at.1 + count <= covered.1 {
                continue;
            }
            if let Some(copied) = runs.copied(&places, nth, count) {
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

    /// The blocks that a change adds, where `before` stood without it and `after` with it: one find for those of a file that
    /// stand in the same others. One between two files that shared a block before is an edit of that. Another file has to be
    /// one that `is_known`.
    pub(crate) fn added(
        before: &[Copied],
        after: &[Copied],
        is_known: &dyn Fn(&str) -> bool,
    ) -> Vec<Find> {
        // How often each block stands, in all files and in each.
        let times = |all: &[Copied]| {
            let mut times: HashMap<(Option<String>, u64), u32> = HashMap::new();
            for one in all {
                for file in [None, Some(one.file.clone())] {
                    *times.entry((file, one.mark)).or_default() += 1;
                }
            }
            times
        };
        let (had, has) = (times(before), times(after));
        let grew = |file: Option<String>, one: &Copied| {
            let of = (file, one.mark);
            has.get(&of) > had.get(&of)
        };
        let shares = |one: &'_ Copied, of: &Stands| (one.file.clone(), of.file.clone());
        let shared: BTreeSet<(String, String)> = before
            .iter()
            .flat_map(|one| one.stands.iter().map(move |of| shares(one, of)))
            .collect();
        let new = after.iter().filter(|one| {
            let mut stands = one.stands.iter();
            grew(None, one)
                && grew(Some(one.file.clone()), one)
                && stands
                    .any(|of| is_known(&of.file) && !shared.contains(&shares(one, of)))
        });
        let blocks = new.map(|one| {
            let block = Block {
                first: one.first,
                lines: one.lines,
                mark: one.mark,
                stands: &one.stands,
            };
            (one.file.as_str(), block)
        });
        let finds = Blocks::by_files(blocks).into_iter();
        finds
            .map(|(file, blocks)| Find {
                file: file.to_owned(),
                line: blocks.first(),
                lint: LINT.to_owned(),
                key: blocks.key(),
                says: blocks.to_string(),
            })
            .collect()
    }
}
