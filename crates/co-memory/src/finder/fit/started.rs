//! What the worker was started with, such as the card of its role: the passages of it that are nearest to some texts.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_session::transcript::Transcript;

use super::{
    WorkState,
    words_of,
};

/// The most passages for one text: a text may say in one place what the start says in several.
const PASSAGES: usize = 6;
/// The fewest words of a passage: a shorter line is mostly a heading or a part of a table's frame.
const FEWEST: usize = 4;
/// The most characters of a line that count: a file of instructions may hold data in one line without an end.
const LONGEST: usize = 3_000;

/// A line of a start.
struct Line {
    text: String,
    /// Its words; empty for one that is too short to be a passage.
    words: BTreeSet<String>,
    /// The places of the headings that it stands under, the widest first.
    under: Vec<usize>,
}

/// The lines of a start.
pub(crate) struct Started {
    lines: Vec<Line>,
    /// In how many of them each word stands.
    held: BTreeMap<String, usize>,
    /// How many of them are passages.
    passages: usize,
}

/// A line of Markdown.
trait Heads {
    fn level(&self) -> Option<usize>;
}

impl Heads for str {
    /// How deep a heading it is, one that is bold as a whole deeper than any with `#`; none for another line.
    fn level(&self) -> Option<usize> {
        let signs = self.chars().take_while(|sign| *sign == '#').count();
        if (1..=6).contains(&signs) && self[signs..].starts_with(' ') {
            return Some(signs);
        }
        let bold = self.strip_prefix("**")?.strip_suffix("**")?;
        (!bold.is_empty() && !bold.contains("**")).then_some(7)
    }
}

impl WorkState {
    /// What its worker was started with, as its transcript tells by now: at a conversation's first prompt that is written down only
    /// after the step. A transcript that does not read tells of nothing.
    pub(crate) fn started(&self) -> Started {
        let transcript = self.transcript.clone().map(Transcript::at);
        let texts = transcript.map(|transcript| transcript.started_with());
        let texts = texts.transpose().unwrap_or_else(|error| {
            tracing::warn!(%error, "co memory: what the worker was started with does not read");
            None
        });
        Started::of(&texts.unwrap_or_default())
    }
}

impl Started {
    fn words(text: &str) -> BTreeSet<String> {
        words_of(text).into_iter().map(|(word, ..)| word).collect()
    }

    fn of(texts: &[String]) -> Started {
        let mut lines: Vec<Line> = Vec::new();
        for text in texts {
            // The headings above, each with its level and its place.
            let mut above: Vec<(usize, usize)> = Vec::new();
            let mut is_code = false;
            for line in text.lines().map(str::trim) {
                let end = line.char_indices().nth(LONGEST);
                let line = end.map_or(line, |(end, _)| &line[..end]);
                if line.starts_with("```") {
                    is_code = !is_code;
                }
                let level = line.level().filter(|_| !is_code);
                if let Some(level) = level {
                    above.retain(|(wider, _)| *wider < level);
                }
                let under = above.iter().map(|(_, place)| *place).collect();
                above.extend(level.map(|level| (level, lines.len())));
                let is_passage = line.split_whitespace().count() >= FEWEST;
                lines.push(Line {
                    text: line.to_owned(),
                    words: match is_passage {
                        true => Started::words(line),
                        false => BTreeSet::new(),
                    },
                    under,
                });
            }
        }
        let mut held = BTreeMap::new();
        for word in lines.iter().flat_map(|line| &line.words) {
            *held.entry(word.clone()).or_default() += 1;
        }
        let passages = lines.iter().filter(|line| !line.words.is_empty());
        let passages = passages.count();
        Started {
            lines,
            held,
            passages,
        }
    }

    /// How much a passage that shares `words` says of a text: a word that stands in few lines says more.
    fn weight<'w>(&self, words: impl Iterator<Item = &'w String>) -> f64 {
        let all = self.passages as f64;
        words
            .filter_map(|word| self.held.get(word))
            .map(|held| (all / *held as f64).ln())
            .sum()
    }

    /// The places of the lines nearest to `text`, the nearest first: each next one shares the most of the words that those before it
    /// lack.
    fn near(&self, text: &str) -> Vec<usize> {
        let mut left = Started::words(text);
        let mut near = Vec::new();
        while near.len() < PASSAGES {
            let weighed = self.lines.iter().enumerate();
            let weighed = weighed.map(|(place, line)| {
                (place, self.weight(line.words.intersection(&left)))
            });
            let Some((place, weight)) = weighed.max_by(|(_, a), (_, b)| a.total_cmp(b))
            else {
                break;
            };
            if weight <= 0.0 {
                break;
            }
            near.push(place);
            left.retain(|word| !self.lines[place].words.contains(word));
        }
        near
    }

    /// The lines that are nearest to any of `texts` with the headings that they stand under, each once and in the order of the start: a
    /// heading such as `Never` turns what stands below it around.
    pub(crate) fn passages<'t>(&self, texts: impl Iterator<Item = &'t str>) -> Vec<&str> {
        let near: BTreeSet<usize> = texts.flat_map(|text| self.near(text)).collect();
        let lines = near.iter().filter_map(|place| self.lines.get(*place));
        let under = lines.flat_map(|line| line.under.iter().copied());
        let places: BTreeSet<usize> = under.chain(near.iter().copied()).collect();
        let lines = places.into_iter().filter_map(|place| self.lines.get(place));
        lines.map(|line| line.text.as_str()).collect()
    }
}
