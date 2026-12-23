//! What the owner reads before a press, the mark that ties the press to it, and an act as it is stored.

use std::collections::{BTreeMap, BTreeSet};

use co_github::MergeMethod;
use co_messages::button::{Act, Shown, ShownPart, WorkflowFile};
use serde::Deserialize;

const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";
const LATER: &str = "5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d";

/// The merge of a request that ends at `head`.
fn merge(head: &str, how: MergeMethod, approves: bool) -> Act {
    Act::Merge {
        pr: "https://github.com/acme/site/pull/12".parse().expect("a pull request"),
        head: head.parse().expect("a sha"),
        how,
        approves,
    }
}

/// The start of a workflow with one input.
fn start(input: &str, value: &str) -> Act {
    Act::StartWorkflow {
        repo: "acme/site".parse().expect("a repository"),
        workflow: "release.yml".parse().expect("a workflow's file"),
        branch: "main".to_owned(),
        head: HEAD.parse().expect("a sha"),
        inputs: BTreeMap::from([(input.to_owned(), value.to_owned())]),
    }
}

/// A release's draft with one file of `digest`.
fn publish(digest: &str, prerelease: bool) -> Act {
    Act::PublishRelease {
        repo: "acme/site".parse().expect("a repository"),
        release: 7,
        tag: "v1.4.0".to_owned(),
        head: HEAD.parse().expect("a sha"),
        prerelease,
        text: "Seeds by weight.".to_owned(),
        files: BTreeMap::from([("site.tar.gz".to_owned(), digest.to_owned())]),
    }
}

/// `act` with nothing else to read.
fn alone(act: Act) -> Shown {
    Shown::of(act, Vec::new(), Vec::new(), None)
}

/// Break: leave any part out of the mark, and a press runs what the owner did not read.
#[test]
fn a_mark_is_another_one_as_soon_as_any_part_differs() {
    let act = || merge(HEAD, MergeMethod::Squash, true);
    let all = [
        alone(act()),
        alone(merge(LATER, MergeMethod::Squash, true)),
        alone(merge(HEAD, MergeMethod::Rebase, true)),
        alone(merge(HEAD, MergeMethod::Squash, false)),
        alone(start("env", "a")),
        alone(start("env", "b")),
        alone(start("en", "va")),
        alone(publish("sha256:5c", false)),
        alone(publish("sha256:5d", false)),
        alone(publish("sha256:5c", true)),
        Shown::of(act(), vec![ShownPart::new("Into", "main")], Vec::new(), None),
        Shown::of(act(), vec![ShownPart::new("Into", "next")], Vec::new(), None),
        Shown::of(act(), Vec::new(), vec!["A check is red.".to_owned()], None),
        Shown::of(act(), Vec::new(), Vec::new(), Some("This changes the shop.".to_owned())),
    ];
    let marks = all.iter().map(|shown| shown.mark().expect("a mark").to_string());
    assert_eq!(marks.collect::<BTreeSet<String>>().len(), all.len());
    assert_eq!(alone(act()).mark().expect("a mark"), all[0].mark().expect("a mark"));
}

/// Break: leave a part of an act out of its facts, and a page that knows no act does not show it.
#[test]
fn the_facts_say_every_part_of_an_act() {
    let texts = |shown: &Shown| -> Vec<String> { shown.facts.iter().map(|fact| fact.text.clone()).collect() };
    let shown = Shown::of(
        publish("sha256:5c", true),
        vec![ShownPart::new("By", "ada")],
        Vec::new(),
        None,
    );
    assert_eq!(shown.words, "Publish the release");
    let expected = [
        "acme/site",
        "7",
        "v1.4.0",
        HEAD,
        "a pre-release",
        "Seeds by weight.",
        "sha256:5c",
        "ada",
    ];
    assert_eq!(texts(&shown), expected);
    let expected = ["acme/site", "release.yml", "main", HEAD, "a"];
    assert_eq!(texts(&alone(start("env", "a"))), expected);
}

/// An item that may hold an act.
#[derive(Debug, PartialEq, Deserialize)]
struct Item {
    what: String,
    #[serde(default, deserialize_with = "Act::known")]
    act: Option<Act>,
}

/// Break: read the act strictly, and an item a newer `co` wrote takes the whole list with it.
#[test]
fn an_act_nobody_here_knows_leaves_its_item_without_a_button() {
    let read = |act: &str| -> Option<Act> {
        let item: Item = serde_json::from_str(&format!(r#"{{"what":"Look.","act":{act}}}"#)).expect("the item reads");
        assert_eq!(item.what, "Look.");
        item.act
    };
    let known = start("env", "a");
    assert_eq!(read(&serde_json::to_string(&known).expect("its JSON")), Some(known));
    assert_eq!(read(r#"{"does":"paint","wall":"north"}"#), None);
    let more =
        format!(r#"{{"does":"approve","pr":"https://github.com/acme/site/pull/12","head":"{HEAD}","as":"bob"}}"#);
    assert_eq!(read(&more), None);
    assert_eq!(read("null"), None);
}

/// Break: take any text for a workflow's file, and the address it stands in leads to another call.
#[test]
fn a_workflow_s_file_is_a_bare_name() {
    for name in ["release.yml", "ci-2.main_x.yaml"] {
        assert_eq!(
            name.parse::<WorkflowFile>().expect("a workflow's file").to_string(),
            name
        );
    }
    for name in [
        "",
        ".yml",
        "..yml",
        "../release.yml",
        "a/b.yml",
        "a%2fb.yml",
        "a.yml?x=.yml",
        "a b.yml",
        "a\n.yml",
        "release",
        "7",
    ] {
        assert!(name.parse::<WorkflowFile>().is_err(), "{name:?}");
    }
    assert!(serde_json::from_str::<WorkflowFile>(r#""../release.yml""#).is_err());
}
