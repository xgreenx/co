//! The search's words, BM25, against searchserve.py's math, and which texts a search has its model read.

use std::cell::RefCell;
use std::error::Error;

use co_memory::search::{Bm25, Terms, WIDTH};
use co_memory::{Encodes, Passage, Search, SearchError};
use tempfile::TempDir;

/// A model for which a text means its first letter; it keeps the texts it was given.
#[derive(Default)]
struct Letters(RefCell<Vec<String>>);

impl Encodes for Letters {
    fn encode(&self, texts: &[&str]) -> Result<Vec<f32>, SearchError> {
        let mut vectors = vec![0.0; texts.len() * WIDTH];
        for (vector, text) in vectors.chunks_mut(WIDTH).zip(texts) {
            let letter = text.bytes().next().unwrap_or_default();
            vector[usize::from(letter)] = 1.0;
            self.0.borrow_mut().push((*text).to_owned());
        }
        Ok(vectors)
    }
}

/// Breaks: rank by the words alone; or have the model read a passage whose vector is kept.
#[test]
fn a_search_ranks_by_meaning_and_reads_each_passage_once() -> Result<(), Box<dyn Error>> {
    let kept = TempDir::new()?;
    let passages = |texts: &[&str]| -> Vec<Passage> {
        let numbered = texts.iter().enumerate();
        numbered
            .map(|(number, text)| Passage {
                number,
                text: (*text).to_owned(),
            })
            .collect()
    };
    let letters = Letters::default();
    let two = passages(&["apple", "banana"]);
    let found = Search::open(&two, kept.path(), &letters)?.search(&["berry".to_owned()], 1)?;
    assert_eq!(found[0].0[0].number, 1);
    assert_eq!(letters.0.take(), ["apple", "banana", "berry"]);

    let three = passages(&["apple", "banana", "cherry"]);
    let found = Search::open(&three, kept.path(), &letters)?.search(&["corn".to_owned()], 1)?;
    assert_eq!(found[0].0[0].number, 2);
    assert_eq!(letters.0.take(), ["cherry", "corn"]);
    Ok(())
}

#[test]
fn terms_are_lowercase_ascii_runs_less_stop_words() {
    assert_eq!(
        Terms::from("The PR-893 merged with main; it's DONE"),
        Terms::from("pr 893 merged main s done")
    );
}

#[test]
fn bm25_weights_are_searchserves_doubles() {
    let index = Bm25::of(["alpha beta", "alpha"]);
    let idf = (1.0_f64 + (1.0 + 0.5) / (1.0 + 0.5)).ln();
    let expected = idf * 1.0 * (1.5 + 1.0) / (1.0 + 1.5 * (1.0 - 0.75 + 0.75 * 2.0 / 1.5));
    assert_eq!(index.scored("beta", 10), [(0, expected)]);
}

#[test]
fn bm25_ties_go_to_the_later_passage() {
    let index = Bm25::of(["refund parser", "unrelated words", "refund parser"]);
    let places = index
        .scored("parser refund", 10)
        .into_iter()
        .map(|(place, _)| place)
        .collect::<Vec<_>>();
    assert_eq!(places, [2, 0]);
}

#[test]
fn bm25_counts_a_repeated_query_word_once() {
    let index = Bm25::of(["refund parser", "parser"]);
    assert_eq!(
        index.scored("parser parser refund", 10),
        index.scored("parser refund", 10)
    );
}
