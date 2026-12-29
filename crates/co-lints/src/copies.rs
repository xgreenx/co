//! The blocks that a change adds and that stand somewhere else too, as jscpd finds them.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
    },
    hash::{
        DefaultHasher,
        Hash as _,
        Hasher as _,
    },
    iter,
};

use co_core::Made as _;
use co_facts::{
    Block,
    Blocks,
    Stands,
};
use cpd_core::{
    detect::{
        PathFilters,
        PreparedSource,
        detect_prepared,
    },
    hash::{
        base_pow,
        hash_window,
        roll,
    },
    models::{
        DetectionToken,
        Fragment,
        Location,
    },
};

use crate::{
    change::Edited,
    find::Find,
    tree::Tree,
    words::{
        Tongue,
        Word,
    },
};

/// How many words a copy has at least, as jscpd counts.
const WORDS: usize = 50;
/// How many lines a copy has at least. Shorter ones are mostly the first lines of two tests, which nobody would join.
const LINES: usize = 10;
impl Tongue {
    /// The words of `text` that a copy counts by: none of a generated file, and none of the lines that name what the
    /// file uses, which are alike wherever the same things are used.
    fn counted(self, text: &str) -> Vec<Word<'_>> {
        if text.is_made() {
            return Vec::new();
        }
        let (mut counted, mut skips, mut last) = (Vec::new(), false, 0);
        let mut words = self.words(text).into_iter().peekable();
        while let Some(word) = words.next() {
            let begins = word.line != last;
            last = word.line;
            // `import("./page")` and `import.meta` in a script bring no name in.
            let called = words
                .peek()
                .is_some_and(|next| ["(", "."].contains(&next.text));
            skips |= begins && word.text == "import" && !called;
            // A formatter puts a comma behind the last of a list that it breaks into lines.
            let closes = |next: &&Word<'_>| [")", "]", "}"].contains(&next.text);
            let trails = word.text == "," && words.peek().filter(closes).is_some();
            if !skips && !trails {
                counted.push(word);
            }
            let whence = word.text.starts_with(['"', '\'']);
            skips &= word.text != ";" && !whence;
        }
        counted
    }
}

/// The hashes of a file's words, in their order.
#[derive(Default)]
struct Hashes(Vec<u64>);

impl Hashes {
    /// The hash of each run of [`WORDS`] words.
    fn runs(&self) -> impl Iterator<Item = u64> {
        let power = base_pow(WORDS - 1);
        let first = self.0.get(..WORDS).map(hash_window);
        let mut now = first;
        let mut slides = self.0.iter().zip(self.0.iter().skip(WORDS));
        iter::from_fn(move || {
            let run = now?;
            now = slides.next().map(|(out, new)| roll(run, *out, *new, power));
            Some(run)
        })
    }

    /// The first word of each place where the words `block` stand in it.
    fn places(&self, block: &[u64]) -> impl Iterator<Item = usize> {
        let runs = self.0.windows(block.len().max(1)).enumerate();
        runs.filter(move |(_, run)| *run == block)
            .map(|(first, _)| first)
    }
}

/// The words of a file that is compared.
struct Compared<'t> {
    file: &'t str,
    hashes: Hashes,
    /// The line of each word, from 1.
    lines: Vec<usize>,
}

/// A number of a line, or of lines, as a find tells it.
trait Line {
    /// It.
    fn told(self) -> u32;
}

impl Line for usize {
    fn told(self) -> u32 {
        u32::try_from(self).unwrap_or(u32::MAX)
    }
}

/// One side of a copy.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Side<'c> {
    file: &'c str,
    /// Its first and last line, from 1.
    lines: (usize, usize),
    /// Its first and last word.
    words: (usize, usize),
}

impl<'c> Side<'c> {
    fn of(fragment: &'c Fragment) -> Side<'c> {
        let [first, last] = fragment.range.map(|word| word as usize);
        Side {
            file: &fragment.source_id,
            lines: (fragment.start.line as usize, fragment.end.line as usize),
            words: (first, last),
        }
    }

    /// How many lines it has.
    fn length(self) -> usize {
        self.lines.1 + 1 - self.lines.0
    }
}

/// The files that a change touches, as a copy is told new by them.
struct Touched<'c> {
    /// The lines that the change adds or edits, by file.
    added: BTreeMap<&'c str, BTreeSet<usize>>,
    /// The words before the change, a file each.
    before: Vec<Hashes>,
    /// The words after it, by file.
    after: BTreeMap<&'c str, Hashes>,
}

impl<'c> Touched<'c> {
    fn of(changed: &'c [Edited<'c>]) -> Touched<'c> {
        let mut touched = Touched {
            added: BTreeMap::new(),
            before: Vec::new(),
            after: BTreeMap::new(),
        };
        for file in changed {
            let Some(tongue) = Tongue::of(file.path) else {
                continue;
            };
            let hashes = |text: &str| {
                Hashes(tongue.counted(text).into_iter().map(Word::hash).collect())
            };
            touched.before.extend(file.before.map(hashes));
            if let Some(after) = file.after {
                touched.after.insert(file.path, hashes(after));
                touched.added.insert(file.path, file.added_lines());
            }
        }
        touched
    }

    /// Whether the change adds `side`: at least half of its lines are added or edited, and its words stand more often in
    /// the touched files than before. So a block that the change moves or formats anew is none.
    fn adds(&self, side: Side<'_>) -> bool {
        let (first, last) = side.lines;
        let half = self
            .added
            .get(side.file)
            .is_some_and(|added| added.range(first..=last).count() * 2 >= side.length());
        let (first, last) = side.words;
        let words = self.after.get(side.file);
        half && words
            .and_then(|file| file.0.get(first..=last))
            .is_some_and(|block| {
                let times = |files: &mut dyn Iterator<Item = &Hashes>| -> usize {
                    files.map(|file| file.places(block).count()).sum()
                };
                times(&mut self.after.values()) > times(&mut self.before.iter())
            })
    }
}

/// The files that are compared with one another, by their language.
struct Texts<'t>(BTreeMap<Tongue, Vec<Compared<'t>>>);

impl Texts<'_> {
    /// The files in the language of `side`.
    fn alike(&self, side: Side<'_>) -> impl Iterator<Item = &Compared<'_>> {
        let files = Tongue::of(side.file).and_then(|tongue| self.0.get(&tongue));
        files.into_iter().flatten()
    }

    /// The words of `side`.
    fn words(&self, side: Side<'_>) -> Option<&[u64]> {
        let (first, last) = side.words;
        let own = self.alike(side).find(|text| text.file == side.file)?;
        own.hashes.0.get(first..=last)
    }

    /// Each other place where `block`, the words of `side`, stands, those in other files first.
    fn stands(&self, side: Side<'_>, block: &[u64]) -> Vec<Stands> {
        let (first, _) = side.words;
        let mut stands = Vec::new();
        for text in self.alike(side) {
            // One that begins inside of the block, or of one before it, is no other one.
            let mut taken = 0;
            for at in text.hashes.places(block) {
                let is_own = text.file == side.file && at.abs_diff(first) < block.len();
                if is_own || at < taken {
                    continue;
                }
                taken = at + block.len();
                stands.extend(text.lines.get(at).map(|line| Stands {
                    file: text.file.to_owned(),
                    line: line.told(),
                }));
            }
        }
        Stands::sort(side.file, &mut stands);
        stands
    }
}

impl Tree<'_> {
    /// The blocks that the change adds and that stand somewhere else in the repository too, in the same language, each
    /// with its file and all its places: one find for those of a file that stand in the same others.
    pub(crate) fn copied(&self) -> Vec<(String, Find)> {
        let touched = Touched::of(self.changed);
        let runs: HashSet<u64> = touched.after.values().flat_map(Hashes::runs).collect();
        let mut sources: BTreeMap<Tongue, Vec<PreparedSource>> = BTreeMap::new();
        let mut texts = Texts(BTreeMap::new());
        for (path, text) in self.files {
            let Some(tongue) = Tongue::of(path).filter(|_| !runs.is_empty()) else {
                continue;
            };
            let words = tongue.counted(text);
            let hashes = Hashes(words.iter().copied().map(Word::hash).collect());
            if !hashes.runs().any(|run| runs.contains(&run)) {
                continue;
            }
            let lines = words.iter().map(|word| word.line).collect();
            let words: Vec<DetectionToken> = words
                .into_iter()
                .zip(&hashes.0)
                .map(|(word, hash)| word.token(*hash))
                .collect();
            let format = format!("{tongue:?}");
            sources.entry(tongue).or_default().push(
                PreparedSource::from_detection_tokens(path.clone(), format, &words),
            );
            texts.0.entry(tongue).or_default().push(Compared {
                file: path,
                hashes,
                lines,
            });
        }
        let groups = sources.into_values().collect();
        let copies = detect_prepared(groups, WORDS, LINES, &PathFilters::default());
        let new: BTreeSet<Side<'_>> = copies
            .iter()
            .filter_map(|copy| {
                let (one, other) =
                    (Side::of(&copy.fragment_a), Side::of(&copy.fragment_b));
                [other, one].into_iter().find(|side| touched.adds(*side))
            })
            .collect();
        let new: Vec<(Side<'_>, u64, Vec<Stands>)> = new
            .into_iter()
            .filter_map(|side| {
                let words = texts.words(side)?;
                let mut mark = DefaultHasher::new();
                words.hash(&mut mark);
                Some((side, mark.finish(), texts.stands(side, words)))
            })
            .collect();
        let blocks = new.iter().map(|(side, mark, stands)| {
            let block = Block {
                first: side.lines.0.told(),
                lines: side.length().told(),
                mark: *mark,
                stands,
            };
            (side.file, block)
        });
        let finds = Blocks::by_files(blocks).into_iter();
        finds
            .map(|(file, blocks)| {
                let find = Find {
                    line: blocks.first() as usize,
                    key: blocks.key(),
                    says: blocks.to_string(),
                };
                (file.to_owned(), find)
            })
            .collect()
    }
}

impl Word<'_> {
    fn hash(self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.text.hash(&mut hasher);
        hasher.finish()
    }

    /// It with its `hash` as jscpd's detection takes it, which reads that and the lines alone.
    fn token(self, hash: u64) -> DetectionToken {
        let on =
            |line: usize| Location::new(u32::try_from(line).unwrap_or(u32::MAX), 0, 0);
        DetectionToken {
            hash,
            raw_hash: hash,
            name: 0,
            start: on(self.line),
            end: on(self.line + self.text.matches('\n').count()),
            range: [0, 0],
        }
    }
}
