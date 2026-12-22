//! The search's passages and BM25 against searchserve.py's math, on synthetic graphs.

use std::fs;

use co_memory::search::{Bm25, Terms};
use co_memory::{Export, FactId, FactParts, Passage, PassageOf};
use tempfile::TempDir;

/// A graph export and situations file written to a folder of their own.
struct Written {
    folder: TempDir,
}

impl Written {
    fn write(graph: &str, applies: &str) -> Written {
        let folder = TempDir::new().expect("a temporary folder");
        fs::write(folder.path().join("graph.jsonl"), graph).expect("the graph written");
        fs::write(folder.path().join("applies.jsonl"), applies).expect("the situations written");
        Written { folder }
    }

    fn passages(&self) -> Vec<Passage> {
        Export::read(
            &self.folder.path().join("graph.jsonl"),
            &self.folder.path().join("applies.jsonl"),
        )
        .expect("the export reads")
        .passages()
    }
}

const GRAPH: &str = r#"{"type": "entity", "id": 1, "name": "parser", "kind": "repository", "aliases": ["the parser"], "note": "Signs refunds"}
{"type": "entity", "id": 2, "name": "co", "kind": "tool", "aliases": [], "note": "The company's command line"}
{"type": "fact", "id": 7, "kind": "rule", "text": "Merge main, never rebase.", "because": "Reviews stay attached.", "about": [2, 1, 9]}
{"type": "fact", "id": 3, "kind": "lesson", "text": "Read the plan first.", "because": "", "about": []}
"#;

#[test]
fn a_fact_passage_carries_its_reason_entities_and_situations() {
    let export = Written::write(
        GRAPH,
        r#"{"id": 7, "situations": ["branch behind main", "a pushed branch"], "events": ["git push"]}"#,
    );
    let passages = export.passages();
    assert_eq!(
        passages[0],
        Passage {
            of: PassageOf::Fact(FactId(7)),
            text: "Merge main, never rebase. Because: Reviews stay attached. About: co, parser. Applies when: branch \
                   behind main | a pushed branch"
                .to_owned()
        }
    );
    assert_eq!(passages[1].text, "Read the plan first.");
}

#[test]
fn entities_follow_the_facts_in_the_exports_order() {
    let passages = Written::write(GRAPH, "").passages();
    let keys = passages.iter().map(|passage| passage.of.clone()).collect::<Vec<_>>();
    assert_eq!(
        keys,
        [
            PassageOf::Fact(FactId(7)),
            PassageOf::Fact(FactId(3)),
            PassageOf::Entity("parser".to_owned()),
            PassageOf::Entity("co".to_owned())
        ]
    );
    assert_eq!(passages[2].text, "parser (repository; also the parser): Signs refunds");
    assert_eq!(passages[3].text, "co (tool; also no alias): The company's command line");
}

#[test]
fn situations_for_an_unknown_fact_refuse() {
    let export = Written::write(GRAPH, r#"{"id": 99, "situations": ["x"], "events": ["y"]}"#);
    let refused = Export::read(
        &export.folder.path().join("graph.jsonl"),
        &export.folder.path().join("applies.jsonl"),
    );
    assert!(refused.is_err());
}

#[test]
fn a_new_fact_passage_is_built_like_the_exports() {
    let situations = ["a cargo build".to_owned()];
    let passage = Passage::from(FactParts {
        id: FactId(40),
        text: "Ask lead-2 for the cargo slot.",
        because: None,
        about: &["co"],
        situations: &situations,
    });
    assert_eq!(
        passage.text,
        "Ask lead-2 for the cargo slot. About: co. Applies when: a cargo build"
    );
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

#[test]
fn an_added_passage_reweighs_every_word() {
    let mut index = Bm25::of(["refund parser", "parser"]);
    let before = index.scored("parser", 10);
    index.add("parser again");
    let rebuilt = Bm25::of(["refund parser", "parser", "parser again"]);
    assert_ne!(index.scored("parser", 10)[..2], before[..]);
    assert_eq!(index.scored("parser", 10), rebuilt.scored("parser", 10));
}
