//! Okapi BM25 over the passages, k1 1.5 and b 0.75, on lowercase ASCII letter and digit runs less a few stop words.

use std::collections::HashMap;

/// Term frequency saturation.
const K1: f64 = 1.5;
/// Length normalisation.
const B: f64 = 0.75;
/// Words too common to rank by.
const STOP: [&str; 27] = [
    "a", "an", "and", "are", "as", "at", "be", "by", "for", "from", "has", "have", "in", "is", "it", "its", "of", "on",
    "or", "that", "the", "this", "to", "was", "were", "will", "with",
];

/// A text's search terms, in the order written: each lowercase run of `a-z` and `0-9`, stop words left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Terms(Vec<String>);

impl From<&str> for Terms {
    fn from(text: &str) -> Terms {
        Terms(
            text.to_lowercase()
                .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
                .filter(|run| !run.is_empty() && !STOP.contains(run))
                .map(str::to_owned)
                .collect(),
        )
    }
}

/// One word's postings: each passage it occurs in, with its count there.
#[derive(Clone, Debug, Default)]
struct Postings {
    /// Passages, ascending.
    passages: Vec<usize>,
    /// The word's count in each.
    counts: Vec<u32>,
    /// Each passage's share of the score, from the counts, the lengths and the word's passage count.
    weights: Vec<f64>,
}

/// The passages' BM25 index; adding a passage weighs every word again, since the weights hang on every passage's
/// length and each word's passage count.
#[derive(Clone, Debug, Default)]
pub struct Bm25 {
    /// Each passage's term count.
    lengths: Vec<u32>,
    /// Each word's postings.
    words: HashMap<String, Postings>,
}

impl Bm25 {
    /// The index of `passages`.
    pub fn of<'a>(passages: impl IntoIterator<Item = &'a str>) -> Bm25 {
        let mut index = Bm25::default();
        for passage in passages {
            index.count(passage);
        }
        index.weigh();
        index
    }

    /// One more passage, at the next place.
    pub fn add(&mut self, passage: &str) {
        self.count(passage);
        self.weigh();
    }

    /// The passages scoring above 0 for `query`, best first, at most `depth`; a tie goes to the later passage.
    pub fn scored(&self, query: &str, depth: usize) -> Vec<(usize, f64)> {
        let mut scores = vec![0.0_f64; self.lengths.len()];
        let mut seen = Vec::new();
        for word in Terms::from(query).0 {
            if seen.contains(&word) {
                continue;
            }
            if let Some(postings) = self.words.get(&word) {
                for (&passage, &weight) in postings.passages.iter().zip(&postings.weights) {
                    scores[passage] += weight;
                }
            }
            seen.push(word);
        }
        let mut hits = scores
            .into_iter()
            .enumerate()
            .filter(|&(_, score)| score > 0.0)
            .collect::<Vec<_>>();
        hits.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.0.cmp(&a.0)));
        hits.truncate(depth);
        hits
    }

    fn count(&mut self, passage: &str) {
        let place = self.lengths.len();
        let mut counts: Vec<(String, u32)> = Vec::new();
        for word in Terms::from(passage).0 {
            match counts.iter_mut().find(|(seen, _)| *seen == word) {
                Some((_, count)) => *count += 1,
                None => counts.push((word, 1)),
            }
        }
        self.lengths.push(counts.iter().map(|(_, count)| count).sum());
        for (word, count) in counts {
            let postings = self.words.entry(word).or_default();
            postings.passages.push(place);
            postings.counts.push(count);
        }
    }

    /// Every word's weights, in searchserve.py's order of operations, so each weight is the same double.
    fn weigh(&mut self) {
        let n = self.lengths.len();
        let average = self.lengths.iter().map(|&length| f64::from(length)).sum::<f64>() / n.max(1) as f64;
        for postings in self.words.values_mut() {
            let found = postings.passages.len();
            let idf = (1.0 + ((n - found) as f64 + 0.5) / (found as f64 + 0.5)).ln();
            postings.weights = postings
                .passages
                .iter()
                .zip(&postings.counts)
                .map(|(&passage, &count)| {
                    let count = f64::from(count);
                    let length = f64::from(self.lengths[passage]);
                    idf * count * (K1 + 1.0) / (count + K1 * (1.0 - B + B * length / average))
                })
                .collect();
        }
    }
}
