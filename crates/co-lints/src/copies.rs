//! The blocks that a change adds and that stand somewhere else too, as jscpd finds them.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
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
    /// The hash of each run of so many `words`.
    fn runs(&self, words: usize) -> impl Iterator<Item = u64> {
        let first = self.0.get(..words).map(hash_window);
        // It takes a step for each word, and the file may have fewer.
        let power = first.map_or(1, |_| base_pow(words.saturating_sub(1)));
        let mut now = first;
        let mut slides = self.0.iter().zip(self.0.iter().skip(words));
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

    /// Each place where `block`, the words of `side`, stands, in their order.
    fn stands(&self, side: Side<'_>, block: &[u64]) -> Vec<Stands> {
        let mut stands = Vec::new();
        for text in self.alike(side) {
            // One that begins inside of the one before it is no other one.
            let mut taken = 0;
            for at in text.hashes.places(block) {
                if at < taken {
                    continue;
                }
                taken = at + block.len();
                stands.extend(text.lines.get(at).map(|line| Stands {
                    file: text.file.to_owned(),
                    line: line.told(),
                }));
            }
        }
        stands.sort();
        stands
    }
}

impl Tree<'_> {
    /// The blocks that the change adds and that stand somewhere else in the repository too, in the same language, each
    /// with its file and all its places: one find for those of a file that stand in the same others. One in a file that a
    /// program writes is none, but a block elsewhere may be a copy of it.
    pub(crate) fn copied(&self) -> Vec<(String, Find)> {
        let touched = Touched::of(self.changed);
        let (least, after) = (self.bounds.words, touched.after.values());
        let runs: HashSet<u64> = after.flat_map(|file| file.runs(least)).collect();
        let mut sources: BTreeMap<Tongue, Vec<PreparedSource>> = BTreeMap::new();
        let mut texts = Texts(BTreeMap::new());
        for (path, text) in self.files {
            let Some(tongue) = Tongue::of(path).filter(|_| !runs.is_empty()) else {
                continue;
            };
            let words = tongue.counted(text);
            let hashes = Hashes(words.iter().copied().map(Word::hash).collect());
            if !hashes.runs(least).any(|run| runs.contains(&run)) {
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
        let copies = detect_prepared(groups, least, LINES, &PathFilters::default());
        let new: BTreeSet<Side<'_>> = copies
            .iter()
            .flat_map(|copy| [&copy.fragment_a, &copy.fragment_b].map(Side::of))
            .filter(|side| !self.made.contains(side.file) && touched.adds(*side))
            .collect();
        // Blocks of the same words share their places.
        let mut stands: HashMap<&[u64], Vec<Stands>> = HashMap::new();
        for side in &new {
            if let Some(words) = texts.words(*side) {
                stands
                    .entry(words)
                    .or_insert_with(|| texts.stands(*side, words));
            }
        }
        let blocks = new.iter().filter_map(|side| {
            Some(Block {
                file: side.file,
                first: side.lines.0.told(),
                lines: side.length().told(),
                stands: stands.get(texts.words(*side)?)?,
            })
        });
        let finds = Blocks::by_files(blocks).into_iter();
        finds
            .map(|blocks| {
                let find = Find {
                    line: blocks.first() as usize,
                    key: blocks.key(),
                    says: blocks.to_string(),
                };
                (blocks.file().to_owned(), find)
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
