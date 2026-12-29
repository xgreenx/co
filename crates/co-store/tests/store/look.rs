//! The look at a plan row whose work is merged, as the task's log tells it.

use std::{
    collections::BTreeSet,
    fs,
};

use co_core::{
    Body,
    ChangeName,
    Finished,
    Found,
    LookEnded,
    LookGiven,
    LookOpened,
    LookTaken,
    LookWaits,
    PartEnd,
    PartSeen,
    TakeSaid,
    Taken,
};
use co_fixtures::{
    assert_alike,
    tasks::{
        TaskFolder,
        pull,
        session,
    },
};
use co_store::{
    Plan,
    page::Page,
    task::Task,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

const ONE: &str = "https://github.com/acme/site/pull/7";
const TWO: &str = "https://github.com/acme/site/pull/8";

/// The table of the task's plan.
const PLAN: &str = "| row | owner | state |\n|---|---|---|\n| Menu | dev-1 | done |\n";

/// A task whose row `Menu` its builder took.
struct Case {
    folder: TaskFolder,
    id: String,
}

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        let id = folder.create("Menu", &session("local_manager")).id;
        let case = Case { folder, id };
        case.taken("local_builder", "dev-1");
        case
    }

    /// The task once `member` wrote `body`.
    fn after(&self, member: &str, body: impl Into<Body>) -> Task {
        let written = self
            .folder
            .append(&self.id, &session(member), body.into(), None);
        written.expect("the line")
    }

    fn taken(&self, member: &str, name: &str) -> Task {
        let taken = Taken {
            role: "developer".into(),
            member: member.into(),
            name: name.into(),
            row: "Menu".into(),
            repos: Vec::new(),
            word: None,
            said: TakeSaid::default(),
        };
        self.after(member, taken)
    }

    fn opened(&self, prs: &[&str]) -> Task {
        let opened = LookOpened {
            row: "Menu".into(),
            requests: about(prs).into(),
        };
        self.after("local_manager", opened)
    }

    fn ended(&self, found: Found) -> Task {
        let ended = LookEnded {
            row: "Menu".into(),
            found,
            shown: Vec::new(),
            unsaid: Vec::new(),
        };
        self.after("local_other", ended)
    }
}

fn about(prs: &[&str]) -> BTreeSet<ChangeName> {
    prs.iter().map(|pr| pull(pr).into()).collect()
}

/// Breaks: leave the look with whoever said that it waits; forget who built the row; or take the watcher for the member that
/// it gives the look to.
#[test]
fn a_look_keeps_who_has_it_until_it_waits() {
    let case = Case::new();
    let task = case.opened(&[ONE]);
    let look = task.open_look("Menu").expect("a look");
    assert_eq!(look.requests, about(&[ONE]));
    assert_eq!((&look.holder, &look.waits), (&None, &None));

    let took = LookTaken {
        row: "Menu".into(),
        name: "rel-1".into(),
    };
    let task = case.after("local_other", took);
    let look = task.open_look("Menu").expect("the same look");
    let holder = look.holder.as_ref().expect("a holder");
    assert_eq!((&*holder.member, &*holder.name), ("local_other", "rel-1"));

    // As earlier versions wrote it: a day after it somebody looks again.
    let waits: LookWaits =
        serde_json::from_str(r#"{"row":"Menu","on":"the next refused push"}"#)
            .expect("a line");
    let task = case.after("local_other", waits);
    let look = task.open_look("Menu").expect("the same look");
    let wait = look.waits.as_ref().expect("a wait");
    assert_eq!(wait.on, "the next refused push");
    let said = Timestamp::from(wait.at);
    assert_eq!(wait.due(), said + SignedDuration::from_hours(24));
    assert_eq!(look.holder, None);
    assert!(task.row_takes.contains_key("Menu"), "its builder is known");

    let given = LookGiven {
        row: "Menu".into(),
        member: "local_third".into(),
        name: "dev-3".into(),
    };
    let task = case.after("co-watch", given);
    let look = task.open_look("Menu").expect("the same look");
    let holder = look.holder.as_ref().expect("a holder");
    assert_eq!((&*holder.member, holder.given), ("local_third", true));
}

/// Breaks: open a look at each pass over the same merges; or none for a merge that came later.
#[test]
fn the_same_merges_open_one_look_and_another_merge_opens_the_next() {
    let case = Case::new();
    let task = case.opened(&[ONE]);
    assert_alike!(task.opens_look("Menu", about(&[ONE])), None);
    let task = case.ended(Found::Works("both rows show".into()));
    assert_eq!(task.open_look("Menu"), None);
    assert_alike!(task.opens_look("Menu", about(&[ONE])), None, "it was seen");
    let next = task.opens_look("Menu", about(&[ONE, TWO]));
    assert_alike!(
        next.expect("another merge").requests,
        about(&[ONE, TWO]).into()
    );
}

/// Break: leave the row its builder's after a look that failed, or take it from them after one that did not.
#[test]
fn a_row_that_does_not_work_is_nobodys_and_one_that_works_keeps_its_builder() {
    for (found, kept) in [
        (Found::Works("both rows show".into()), true),
        (Found::Fails("the second is missing".into()), false),
    ] {
        let case = Case::new();
        case.opened(&[ONE]);
        let task = case.ended(found);
        assert_eq!(task.open_look("Menu"), None);
        assert_eq!(task.row_takes.contains_key("Menu"), kept);
    }
}

/// Breaks: keep a look open at a row that somebody works on again, or that is given up; or end it with a row that is done.
#[test]
fn a_look_goes_with_a_new_take_and_stays_beside_a_done_row() {
    let case = Case::new();
    case.opened(&[ONE]);
    let task = case.taken("local_other", "dev-2");
    assert_eq!(task.open_look("Menu"), None);

    for (dropped, stays) in [(None, true), (Some("nobody needs it".to_owned()), false)] {
        let case = Case::new();
        case.opened(&[ONE]);
        let finished = Finished {
            row: "Menu".into(),
            results: vec![ONE.into()],
            dropped,
            seen: None,
            parts: Vec::new(),
            met: Vec::new(),
            beside: None,
        };
        let task = case.after("local_builder", finished);
        assert_eq!(task.open_look("Menu").is_some(), stays);
    }
}

/// Breaks: forget what a look saw once somebody mends the row; print it on two lines; call it unmended beside a new request, or one that nobody
/// found broken; or name among the closed rows one that was mended.
#[test]
fn what_a_look_saw_stands_after_it() {
    let case = Case::new();
    let task = case.opened(&[ONE]);
    assert!(!task.is_unmended("Menu", &about(&[ONE])), "nobody looked");
    let looks = LookTaken {
        row: "Menu".into(),
        name: "rel-1".into(),
    };
    case.after("local_other", looks);
    case.ended(Found::Fails("the second\nis missing".into()));

    let task = case.taken("local_third", "dev-3");
    let tells = task.look_tells("Menu").expect("the last look");
    assert!(tells.starts_with("rel-1 saw at "), "{tells}");
    let fails = "that it does not work: the second is missing";
    assert!(tells.ends_with(fails), "{tells}");
    assert!(task.is_unmended("Menu", &about(&[ONE])));
    assert!(!task.is_unmended("Menu", &about(&[ONE, TWO])), "a mend");
    assert_eq!(task.closing_looks(), []);

    case.opened(&[ONE, TWO]);
    let task = case.ended(Found::Works("both rows show".into()));
    assert!(!task.is_unmended("Menu", &about(&[ONE, TWO])));
    let closed: Vec<String> = task
        .closing_looks()
        .into_iter()
        .map(|(row, look)| format!("{row}: {look}"))
        .collect();
    let [closed] = closed.as_slice() else {
        panic!("one row: {closed:?}");
    };
    assert!(closed.starts_with("Menu: somebody saw at "), "{closed}");
    assert!(
        closed.ends_with("that it works: both rows show"),
        "{closed}"
    );
}

/// Breaks: say of a row that is done at its merge that it changes no program, while its look is open or once it ended; tell
/// of one row twice; or leave out what a sentence showed, or that nothing was said of it.
#[test]
fn the_task_s_page_tells_what_the_look_at_a_done_row_saw() {
    let case = Case::new();
    let plan = case.folder.root().join(&case.id).join("plan.md");
    fs::write(plan, PLAN).expect("the plan");
    let done = || Finished {
        row: "Menu".into(),
        results: vec![ONE.into()],
        dropped: None,
        seen: None,
        parts: ["The page shows it.", "It prints."]
            .map(|says| PartEnd {
                says: says.into(),
                row: None,
            })
            .into(),
        met: Vec::new(),
        beside: None,
    };
    let page = |task: &Task| {
        let store = case.folder.store();
        let store = store.reading();
        let index = store.index().expect("the index");
        let page = Page::of(store, &index, task, None, None).expect("the page");
        page.to_string()
    };
    let told = |task: &Task| {
        let page = page(task);
        let lines = page.lines().filter(|line| line.starts_with("  Menu: "));
        lines.map(str::to_owned).collect::<Vec<_>>()
    };

    case.after("local_manager", done());
    case.opened(&[ONE]);
    let task = case.after("local_manager", done());
    let open = told(&task);
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(open[0].contains("its last look is free since"), "{open:?}");

    let looked = LookEnded {
        row: "Menu".into(),
        found: Found::Works("a guest read it".into()),
        shown: vec![PartSeen {
            says: "The page shows it.".into(),
            saw: "both rows".into(),
        }],
        unsaid: vec!["It prints.".into()],
    };
    let task = case.after("local_other", looked);
    let page = page(&task);
    for part in [
        "done: The page shows it.; seen: both rows\n",
        "done: It prints.; nothing was said of it live\n",
    ] {
        assert!(page.contains(part), "{part}: {page}");
    }
    let seen = told(&task);
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(
        seen[0].ends_with("that it works: a guest read it"),
        "{seen:?}"
    );
}

/// Break: compare the requests as one set, and a look opens at what a failed one covered already.
#[test]
fn a_failed_look_is_outdated_by_a_request_that_it_did_not_cover() {
    let case = Case::new();
    case.opened(&[ONE, TWO]);
    let task = case.ended(Found::Fails("the second is missing".into()));
    assert_alike!(task.opens_look("Menu", about(&[TWO])), None);
    let three = "https://github.com/acme/site/pull/9";
    assert!(task.opens_look("Menu", about(&[TWO, three])).is_some());
}

/// Break: ask whoever looks for a sentence that another row has now, or by the plan's text once the row ended.
#[test]
fn a_look_answers_for_the_sentences_that_the_row_ended_with() {
    let case = Case::new();
    let part = |says: &str, row: Option<&str>| PartEnd {
        says: says.to_owned(),
        row: row.map(str::to_owned),
    };
    let finished = Finished {
        row: "Menu".into(),
        results: vec![ONE.to_owned()],
        dropped: None,
        seen: None,
        parts: vec![
            part("It lists both.", None),
            part("It prints.", Some("Print")),
        ],
        met: Vec::new(),
        beside: None,
    };
    let task = case.after("local_builder", finished);
    let plan = Plan::from(PLAN);
    let row = plan.of_id("Menu").next().expect("the row");
    assert_eq!(task.looked_parts(row), ["It lists both."]);
    let open = Plan::from(PLAN.replace("done", "open").as_str());
    let row = open.of_id("Menu").next().expect("the row");
    assert_eq!(task.looked_parts(row), ["Menu"]);
}

/// Breaks: ask for a part again that the last look saw; go on so after a further merge, or after a look that saw the row
/// work whole; or number the parts that are left anew.
#[test]
fn a_look_at_the_same_requests_goes_on_about_what_the_last_did_not_see() {
    let plan = Plan::from(
        PLAN.replace("Menu", "Menu. It opens. It lists. It prints.")
            .as_str(),
    );
    let row = plan.of_id("Menu").next().expect("the row");
    let left = |unsaid: &[&str], found: Found, prs: &[&str]| {
        let case = Case::new();
        case.opened(&[ONE]);
        let ended = LookEnded {
            row: "Menu".into(),
            found,
            shown: vec![PartSeen {
                says: "It lists.".to_owned(),
                saw: "two dishes".to_owned(),
            }],
            unsaid: unsaid.iter().map(|says| (*says).to_owned()).collect(),
        };
        case.after("local_other", ended);
        let left = case.opened(prs).parts_left(row);
        (left.to_string(), left.options())
    };
    let works = || Found::Works("it opens".to_owned());
    let fails = Found::Fails("no printer".to_owned());
    let some = "1. It opens.\n3. It prints.\n".to_owned();
    let options = " --seen \"1=<what it showed>\" --seen \"3=<what it showed>\"";
    let missing = ["It opens.", "It prints."];
    assert_eq!(
        left(&missing, works(), &[ONE]),
        (some.clone(), options.to_owned())
    );
    assert_eq!(left(&[], fails, &[ONE]).0, some);
    let all = "1. It opens.\n2. It lists.\n3. It prints.\n";
    assert_eq!(left(&missing, works(), &[ONE, TWO]).0, all);
    assert_eq!(left(&[], works(), &[ONE]).0, all);
}
