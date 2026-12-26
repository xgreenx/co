//! What the owner reads before a press, the mark that ties the press to it, and an act as it is stored.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_github::MergeMethod;
use co_messages::button::{
    Act,
    Meaning,
    Press,
    Ready,
    Sent,
    Shown,
    ShownPart,
    Stand,
    WorkflowFile,
    list::{
        ListPress,
        MOST,
        NoList,
        Pick,
    },
};
use serde::Deserialize;

const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";
const LATER: &str = "5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d";

/// The merge of a request that ends at `head`.
fn merge(head: &str, how: MergeMethod, approves: bool) -> Act {
    Act::Merge {
        pr: "https://github.com/acme/site/pull/12"
            .parse()
            .expect("a pull request"),
        head: head.parse().expect("a sha"),
        base: "main".to_owned(),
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
        title: "Spring".to_owned(),
        prerelease,
        text: "Seeds by weight.".to_owned(),
        files: BTreeMap::from([("site.tar.gz".to_owned(), digest.to_owned())]),
    }
}

/// `act` with nothing else to read.
fn alone(act: Act) -> Shown {
    Shown::of(act, Vec::new(), None, Vec::new())
}

/// Break: leave any part of the act out of the mark, and a press runs what the owner did not read; or take a note into
/// it, and a check that ends refuses the press.
#[test]
fn a_mark_is_another_one_as_soon_as_the_act_differs() {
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
    ];
    let marks = all
        .iter()
        .map(|shown| shown.mark().expect("a mark").to_string());
    assert_eq!(marks.collect::<BTreeSet<String>>().len(), all.len());
    let told = Shown::of(
        act(),
        vec![ShownPart::new("Files", 3)],
        Some(Meaning {
            says: "This changes the shop.".to_owned(),
            passkey: false,
        }),
        vec!["A check is red.".to_owned()],
    );
    assert_eq!(told.mark().expect("a mark"), all[0].mark().expect("a mark"));
}

/// Break: leave a part of an act out of its facts, and a page that knows no act does not show it.
#[test]
fn the_facts_say_every_part_of_an_act() {
    let texts = |shown: &Shown| -> Vec<String> {
        shown.facts.iter().map(|fact| fact.text.clone()).collect()
    };
    let shown = Shown::of(
        publish("sha256:5c", true),
        vec![ShownPart::new("By", "ada")],
        Some(Meaning {
            says: "The shop gets it.".to_owned(),
            passkey: false,
        }),
        Vec::new(),
    );
    assert_eq!(shown.words, "Publish the release");
    let expected = [
        "acme/site",
        "7",
        "v1.4.0",
        HEAD,
        "Spring",
        "a pre-release",
        "Seeds by weight.",
        "sha256:5c",
        "ada",
        "The shop gets it.",
    ];
    assert_eq!(texts(&shown), expected);
    let unknown = "We have no description of what this does. Ask before you press.";
    let expected = ["acme/site", "release.yml", "main", HEAD, "a", unknown];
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
        let item: Item =
            serde_json::from_str(&format!(r#"{{"what":"Look.","act":{act}}}"#))
                .expect("the item reads");
        assert_eq!(item.what, "Look.");
        item.act
    };
    let known = start("env", "a");
    assert_eq!(
        read(&serde_json::to_string(&known).expect("its JSON")),
        Some(known)
    );
    assert_eq!(read(r#"{"does":"paint","wall":"north"}"#), None);
    let more = format!(
        r#"{{"does":"approve","pr":"https://github.com/acme/site/pull/12","head":"{HEAD}","as":"bob"}}"#
    );
    assert_eq!(read(&more), None);
    assert_eq!(read("null"), None);
}

/// Break: take any text for a workflow's file, and the address it stands in leads to another call.
#[test]
fn a_workflow_s_file_is_a_bare_name() {
    for name in ["release.yml", "ci-2.main_x.yaml"] {
        assert_eq!(
            name.parse::<WorkflowFile>()
                .expect("a workflow's file")
                .to_string(),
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

/// Break: take an item twice, and one press runs its act twice.
#[test]
fn a_list_holds_each_item_once_and_not_too_many() {
    let mark = alone(start("network", "test")).mark().expect("a mark");
    let list = |items: Vec<u32>| {
        let picks = items.into_iter().map(|item| Pick {
            item,
            mark: mark.clone(),
        });
        ListPress {
            items: picks.collect(),
        }
        .check()
    };
    let most = u32::try_from(MOST).expect("a small number");
    assert_eq!(list(vec![1, 2, 1]), Err(NoList::Twice(1)));
    assert_eq!(list(Vec::new()), Err(NoList::Empty));
    assert_eq!(list((1..=most).collect()), Ok(()));
    assert_eq!(list((0..=most).collect()), Err(NoList::Many(MOST + 1)));
}

/// Break: name the inner type on the wire, and a page finds no `shown` beside `is`.
#[test]
fn a_button_that_can_be_pressed_says_so_beside_what_is_read() {
    let shown = Box::new(alone(start("network", "test")));
    let mark = shown.mark().expect("a mark");
    let stand = Stand::Ready(Ready {
        shown,
        mark: mark.clone(),
    });
    let wire = serde_json::to_string(&stand).expect("its JSON");
    assert!(
        wire.starts_with(r#"{"is":"ready","shown":{"act":{"does":"#),
        "{wire}"
    );
    assert!(wire.ends_with(&format!(r#""mark":"{mark}"}}"#)), "{wire}");
    assert_eq!(
        serde_json::from_str::<Stand>(&wire).expect("it reads"),
        stand
    );
}

/// Break: let one kind of press read as another, or take a field nobody reads, and a page starts what it did not ask.
#[test]
fn a_page_sends_one_press_of_a_known_kind() {
    let read = |wire: &str| serde_json::from_str::<Sent>(wire);
    let mark = alone(start("network", "test")).mark().expect("a mark");
    let press = Press {
        item: 4,
        mark: mark.clone(),
        again: false,
    };
    let one = format!(r#"{{"send":"press","item":4,"mark":"{mark}"}}"#);
    assert_eq!(read(&one).expect("a press"), Sent::Press(press.clone()));
    let older = format!(r#"{{"send":"press","item":4,"mark":"{mark}","again":true}}"#);
    assert!(
        matches!(read(&older).expect("a press"), Sent::Press(press) if press.item == 4)
    );
    let list = format!(
        r#"{{"send":"press_list","items":[{{"item":4,"mark":"{mark}"}},{{"item":2,"mark":"{mark}"}}]}}"#
    );
    let items = [4, 2].map(|item| Pick {
        item,
        mark: mark.clone(),
    });
    let expected = ListPress {
        items: items.into(),
    };
    assert_eq!(read(&list).expect("a list"), Sent::PressList(expected));
    let on =
        format!(r#"{{"send":"go_on","list":1,"press":{{"item":4,"mark":"{mark}"}}}}"#);
    assert_eq!(read(&on).expect("a step"), Sent::GoOn { list: 1, press });
    let skip = r#"{"send":"skip","list":1,"item":4}"#;
    assert_eq!(read(skip).expect("a step"), Sent::Skip { list: 1, item: 4 });
    let back = read(r#"{"send":"take_back","item":4}"#).expect("a step");
    assert_eq!(back, Sent::TakeBack { item: 4 });
    assert_eq!(back.mark().expect("a mark"), None, "a click is enough");
    for wrong in [
        format!(r#"{{"item":4,"mark":"{mark}"}}"#),
        r#"{"send":"press","item":4}"#.to_owned(),
        r#"{"send":"press_list","items":[4,2]}"#.to_owned(),
        format!(r#"{{"send":"press","item":4,"mark":"{mark}","act":"merge"}}"#),
        r#"{"send":"skip","list":1}"#.to_owned(),
        r#"{"send":"run","item":4}"#.to_owned(),
    ] {
        assert!(read(&wrong).is_err(), "{wrong}");
    }
}
