//! The search's words, BM25, against searchserve.py's math.

use co_memory::search::{Bm25, Terms};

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

#[test]
fn an_added_passage_reweighs_every_word() {
    let mut index = Bm25::of(["refund parser", "parser"]);
    let before = index.scored("parser", 10);
    index.add("parser again");
    let rebuilt = Bm25::of(["refund parser", "parser", "parser again"]);
    assert_ne!(index.scored("parser", 10)[..2], before[..]);
    assert_eq!(index.scored("parser", 10), rebuilt.scored("parser", 10));
}
