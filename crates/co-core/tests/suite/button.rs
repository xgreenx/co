//! What the owner reads before a press, and the mark that ties the press to it.

use std::collections::{BTreeMap, BTreeSet};

use co_core::button::{Act, Request, Shown};

/// The merge of a request, as the owner reads it.
fn merge() -> Shown {
    Shown {
        act: Act::Merge {
            pr: "https://github.com/acme/site/pull/12".parse().expect("a pull request"),
            head: "5c".repeat(20).parse().expect("a sha"),
        },
        request: Some(Request {
            author: "ada".to_owned(),
            title: "Sell seeds".to_owned(),
            base: "main".to_owned(),
        }),
        notes: vec!["The check `links` is red.".to_owned()],
        again: Some("This changes the shop that customers see.".to_owned()),
    }
}

/// The start of a workflow with `inputs`, by name.
fn start(inputs: &[(&str, &str)]) -> Shown {
    let inputs = inputs.iter().map(|(name, value)| (name.to_string(), value.to_string()));
    Shown {
        act: Act::StartWorkflow {
            repo: "acme/site".parse().expect("a repository"),
            workflow: "release.yml".to_owned(),
            branch: "main".to_owned(),
            head: "5c".repeat(20).parse().expect("a sha"),
            inputs: inputs.collect::<BTreeMap<String, String>>(),
        },
        request: None,
        notes: Vec::new(),
        again: None,
    }
}

/// Break: leave any part out of the mark, and a press runs what the owner did not read.
#[test]
fn a_mark_is_another_one_as_soon_as_any_part_differs() {
    let mut all = vec![
        merge(),
        start(&[]),
        start(&[("env", "a")]),
        start(&[("env", "b")]),
        start(&[("en", "va")]),
    ];
    let mut changed = |change: fn(&mut Shown)| {
        let mut shown = merge();
        change(&mut shown);
        all.push(shown);
    };
    changed(|shown| {
        if let Act::Merge { head, .. } = &mut shown.act {
            *head = "5d".repeat(20).parse().expect("a sha");
        }
    });
    changed(|shown| {
        if let Act::Merge { pr, head } = shown.act.clone() {
            shown.act = Act::Approve { pr, head };
        }
    });
    changed(|shown| shown.request.as_mut().expect("a request").base = "next".to_owned());
    changed(|shown| shown.request.as_mut().expect("a request").title = "Sell trees".to_owned());
    changed(|shown| shown.request.as_mut().expect("a request").author = "bob".to_owned());
    changed(|shown| shown.notes.clear());
    changed(|shown| shown.again = None);

    let marks = all.iter().map(|shown| shown.mark().expect("a mark"));
    let marks: BTreeSet<String> = marks.map(|mark| mark.to_string()).collect();
    assert_eq!(marks.len(), all.len());
    assert_eq!(merge().mark().expect("a mark"), merge().mark().expect("a mark"));
}
