//! `page.history`: what was done in a task, in which order and parts, and what it keeps off the page.

use std::{
    fs,
    sync::Arc,
};

use co_core::{
    Build,
    ChangeId,
    PrSettled,
    PrState,
    Refusal,
    daemon::Serves as _,
};
use co_fixtures::tasks::{
    linked,
    numbered,
};
use co_ledger::decisions::Draft;
use co_messages::{
    button::Act,
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            Awaited,
            AwaitedDone,
            AwaitedRunDone,
            Ending,
            Record,
            RunEnding,
        },
        room::Room,
    },
};
use co_page::{
    history::{
        Ask,
        Done,
        HistoryRoute,
        TaskHistory,
        What,
    },
    place::PartOf,
};

use crate::{
    button::HEAD,
    day::{
        Page,
        at,
        created,
        settled,
    },
    decisions::cart,
    waits::{
        details,
        item,
    },
};

const DEV: &str = "local_dev";

fn pull(number: usize) -> String {
    format!("https://github.com/acme/shop/pull/{number}")
}

impl Page {
    fn history(&self, ask: Ask) -> Result<PartOf<Done>, Refusal> {
        self.history_with(Vec::new(), ask)
    }

    /// The history where the mailroom's log holds `records`.
    fn history_with(
        &self,
        records: Vec<Record>,
        ask: Ask,
    ) -> Result<PartOf<Done>, Refusal> {
        let folder = tempfile::tempdir().expect("a folder");
        let log = History {
            tasks: "0f1e2d".into(),
            log: Vec::new(),
        };
        let room = Room::of(
            Mailroom::start(&folder.path().join("messages"), &log, at(0))
                .expect("a start"),
        );
        room.add(records).expect("the owner's list");
        let build = self.home.path().join("build");
        fs::write(build.join("projects.toml"), "shop = [\"acme/shop\"]\n")
            .expect("the projects");
        let route = TaskHistory {
            room: Arc::new(room),
            ledger: self.ledger(),
            staff: Arc::clone(&self.days.staff),
            screens: Arc::clone(&self.days.screens),
            build: Build::at(build),
        };
        route.serve(ask)
    }

    /// The newest part of the history of `task`.
    fn past(&self, task: &str) -> PartOf<Done> {
        let task = task.parse().expect("a task");
        self.history(Ask { task, before: None }).expect("a history")
    }

    /// Links `url` to `task` and writes down that it merged at `second`.
    pub(crate) fn merges(&self, task: &str, second: u32, url: &str) {
        self.log(task, second, DEV, linked(url));
        self.log(task, second, DEV, settled(url, PrState::Merged));
    }
}

/// A part of the history in short.
trait Told {
    /// Each entry in short: a merge's link, or a decision's id with the one that replaced it.
    fn told(&self) -> Vec<String>;
}

impl Told for PartOf<Done> {
    fn told(&self) -> Vec<String> {
        let entries = self.entries.iter().map(|done| match &done.what {
            What::Merged { pr } => pr.to_string(),
            What::Decided {
                id, replaced_by, ..
            } => match replaced_by {
                Some(by) => format!("{id} by {by}"),
                None => id.to_string(),
            },
            What::Asked { n, ended, .. } => format!("{n} {ended:?}"),
        });
        entries.collect()
    }
}

/// Break: tell the oldest first, or leave out a request that another task links too.
#[test]
fn merges_and_decisions_stand_newest_first_each_with_its_time() {
    let page = Page::open();
    page.log("T-0002", 0, DEV, created());
    page.merges("T-0001", 60, &pull(1));
    page.merges("T-0001", 120, &pull(2));
    page.merges("T-0002", 120, &pull(2));
    let again = Draft {
        said: "2026-12-19".parse().expect("a day"),
        supersedes: Some("P-0001".parse().expect("an id")),
        ..cart()
    };
    page.says([cart(), again]);

    let past = page.past("T-0001");
    assert_eq!(
        past.told(),
        [
            "P-0002".to_owned(),
            pull(2),
            pull(1),
            "P-0001 by P-0002".to_owned()
        ]
    );
    let times: Vec<Option<String>> = past
        .entries
        .iter()
        .map(|done| done.at.map(|at| at.to_string()))
        .collect();
    let time = |time: &str| Some(time.to_owned());
    assert_eq!(
        times,
        [
            None,
            time("2026-12-18T00:02:00+00:00"),
            time("2026-12-18T00:01:00+00:00"),
            time("2026-12-17T09:30:00+00:00"),
        ]
    );
    let days: Vec<String> = past
        .entries
        .iter()
        .map(|done| done.day.to_string())
        .collect();
    assert_eq!(
        days,
        ["2026-12-19", "2026-12-18", "2026-12-18", "2026-12-17"]
    );
    assert_eq!((past.next, past.hidden), (None, 0));
    assert_eq!(page.past("T-0002").told(), [pull(2)]);
}

/// Break: count every line that a request settled, one that was closed, or one of another task that a row's change joined.
#[test]
fn a_request_is_told_once_and_only_while_it_is_merged() {
    let page = Page::open();
    page.merges("T-0001", 1, &pull(1));
    page.merges("T-0001", 5, &pull(1));
    page.merges("T-0001", 2, &pull(2));
    page.log("T-0001", 3, DEV, settled(&pull(2), PrState::Open));
    page.log("T-0001", 4, DEV, linked(&pull(3)));
    page.log("T-0001", 4, DEV, settled(&pull(3), PrState::Closed));
    page.log("T-0001", 4, DEV, settled(&pull(4), PrState::Merged));
    let past = page.past("T-0001");
    assert_eq!(past.told(), [pull(1)]);
    let at = past.entries[0].at.expect("a moment");
    assert_eq!(at.to_string(), "2026-12-18T00:00:05+00:00");
}

/// Break: take the link of a merge from its record, which names a numbered change by its number.
#[test]
fn a_merged_change_with_a_number_is_told_by_its_request() {
    let page = Page::open();
    for body in numbered(&pull(1)) {
        page.log("T-0001", 1, DEV, body);
    }
    let merged = PrSettled {
        url: ChangeId::after(0).into(),
        state: PrState::Merged,
    };
    page.log("T-0001", 2, DEV, merged.into());
    assert_eq!(page.past("T-0001").told(), [pull(1)]);
}

/// Breaks, each in turn: tell a merge of the task twice, by its pull request and by the item that waited on it; or show an
/// item whose details, or the input its button starts a workflow with, name what the page never shows.
#[test]
fn what_was_asked_of_the_owner_stands_with_how_it_ended() {
    let page = Page::open();
    page.merges("T-0001", 30, &pull(1));
    let asked = |n: u32, what: &str, link: Option<String>| Awaited {
        details: Some(details("Close it again.")),
        link: link.map(|link| link.parse().expect("a pull request")),
        ..item(n, what)
    };
    let ends = |n: u32, ending: Ending| {
        Record::AwaitedDone(AwaitedDone {
            n,
            at: at(20 + n),
            ending,
        })
    };
    let merged = || Ending::Merged("ada".into());
    let failed = AwaitedRunDone {
        n: 5,
        at: at(25),
        ending: RunEnding::Ended("failure".into()),
    };
    let starts = Act::StartWorkflow {
        repo: "acme/shop".parse().expect("a repository"),
        workflow: "bake.yml".parse().expect("a workflow"),
        branch: "main".into(),
        head: HEAD.parse().expect("a commit"),
        inputs: [("reason".to_owned(), "T-0008 is ready".to_owned())].into(),
    };
    let open = [
        asked(1, "Merge the menu", Some(pull(1))),
        asked(2, "Merge the shop", Some(pull(2))),
        asked(3, "Close the old menu", Some(pull(3))),
        asked(4, "As in T-0008", None),
        asked(5, "Look at the run", None),
        asked(6, "Pick a name", None),
        item(7, "Pick a colour"),
        Awaited {
            button: Some(starts),
            ..asked(8, "Start the bake", None)
        },
    ];
    let mut records: Vec<Record> = open.map(Record::from).into();
    records.extend([
        ends(1, merged()),
        ends(2, merged()),
        ends(3, Ending::Closed),
        ends(4, Ending::Removed("local_manager".into())),
        Record::AwaitedRunDone(failed),
        ends(7, Ending::Closed),
        ends(8, Ending::Removed("local_manager".into())),
    ]);
    let ask = Ask {
        task: "T-0001".parse().expect("a task"),
        before: None,
    };
    let past = page.history_with(records, ask).expect("a history");
    let ran = "5 Ran { conclusion: Some(Line(\"failure\")) }".to_owned();
    assert_eq!(
        past.told(),
        [pull(1), ran, "3 Closed".into(), "2 Merged".into()]
    );
    assert_eq!(past.hidden, 2);
    let wire = serde_json::to_string(&past.entries[2]).expect("its JSON");
    let place = r#"{"place":"2026-12-18T00:00:23/item-3","day":"2026-12-18","at":"2026-12-18T00:00:23+00:00","#;
    let what =
        r#""kind":"asked","n":3,"text":"Close the old menu","ended":{"how":"closed"}}"#;
    assert_eq!(wire, format!("{place}{what}"));
    assert_eq!(
        serde_json::from_str::<Done>(&wire).expect("it reads"),
        past.entries[2]
    );
}

/// Break: take the place of a part's last entry into the next part, or cut two merges of one moment.
#[test]
fn a_long_history_comes_in_parts() {
    let page = Page::open();
    for number in 0..=HistoryRoute::MOST {
        page.merges("T-0001", 1, &pull(100 + number));
    }
    let first = page.past("T-0001");
    assert_eq!(first.entries.len(), HistoryRoute::MOST);
    assert_eq!(first.told()[0], pull(100 + HistoryRoute::MOST));
    let place = first.next.expect("a next part").to_string();
    let rest = page.history(Ask {
        task: "T-0001".parse().expect("a task"),
        before: Some(place.parse().expect("a place")),
    });
    let rest = rest.expect("a history");
    assert_eq!((rest.told(), rest.next), (vec![pull(100)], None));
}

/// Break: end a part at its last entry, shown or not, and `next` names a request the page never shows.
#[test]
fn no_part_ends_at_what_the_page_never_shows() {
    let page = Page::open();
    let held = "https://github.com/acme/shop/pull/70";
    page.merges("T-0001", 1, &pull(1));
    page.merges("T-0001", 2, held);
    for number in 1..HistoryRoute::MOST {
        page.merges("T-0001", 3, &pull(100 + number));
    }
    page.merges("T-0001", 1, &pull(2));

    let first = page.past("T-0001");
    let mut seen = first.told();
    let mut hidden = first.hidden;
    let mut next = first.next;
    while let Some(place) = next {
        assert!(!place.to_string().contains(held), "{place}");
        let ask = Ask {
            task: "T-0001".parse().expect("a task"),
            before: Some(place),
        };
        let part = page.history(ask).expect("a history");
        seen.extend(part.told());
        hidden += part.hidden;
        next = part.next;
    }
    let shown = (1..HistoryRoute::MOST)
        .rev()
        .map(|number| pull(100 + number));
    assert_eq!(seen, shown.chain([pull(2), pull(1)]).collect::<Vec<_>>());
    assert_eq!(hidden, 1);
}

/// Break: show a decision whose replacement is held as one that holds, or drop what is held without a count.
#[test]
fn what_the_page_never_shows_is_counted_alone() {
    let page = Page::open();
    page.merges("T-0001", 1, &pull(1));
    let held = Draft {
        said: "2026-12-17T10:00Z".parse().expect("a time"),
        settles: "As in T-0008.".into(),
        supersedes: Some("P-0001".parse().expect("an id")),
        ..cart()
    };
    page.says([cart(), held]);
    let past = page.past("T-0001");
    assert_eq!((past.told(), past.hidden), (vec![pull(1)], 2));
}

/// Break: say that the page may not show the task, or answer an empty history for it.
#[test]
fn a_held_task_is_refused_like_none() {
    let page = Page::open();
    page.merges("T-0001", 1, &pull(1));
    page.merges("T-0008", 1, &pull(2));
    let refused = |id: &str| {
        let ask = Ask {
            task: id.parse().expect("a task"),
            before: None,
        };
        page.history(ask)
            .expect_err("no such task")
            .to_string()
            .replace(id, "<id>")
    };
    assert_eq!(refused("T-0008"), refused("T-0999"));
}
