//! With which merges a plan row ended and what was found of it afterwards, as the task's log tells it.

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
    LookLater,
    LookOpened,
    LookTaken,
    PartEnd,
    PartSeen,
    RowOpened,
    TakeSaid,
    Taken,
};
use co_fixtures::tasks::{
    TaskFolder,
    linked,
    pull,
    session,
};
use co_store::{
    page::{
        Page,
        Told,
    },
    task::Task,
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
            leaves: None,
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

    /// `member` ends the row, or gives it up because of `dropped`.
    fn finished(&self, member: &str, dropped: Option<&str>) -> Task {
        let finished = Finished {
            row: "Menu".into(),
            results: match dropped {
                Some(_) => Vec::new(),
                None => vec![ONE.into()],
            },
            dropped: dropped.map(str::to_owned),
            seen: None,
            parts: ["The page shows it.", "It prints."]
                .map(|says| PartEnd {
                    says: says.into(),
                    row: None,
                })
                .into(),
            met: Vec::new(),
            beside: None,
            asked: Vec::new(),
        };
        self.after(member, finished)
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

/// Breaks: end a row twice with the merges that it ended with, or that a member found not to do; end none with another merge,
/// or with the same ones once its builder said that more was to come; or take a row for ended that was given up.
#[test]
fn the_merges_that_a_row_ended_with_end_it_once() {
    let case = Case::new();
    let task = case.after("local_builder", linked(ONE));
    assert!(task.ends_by("Menu", &about(&[ONE])));
    let task = case.finished("local_builder", None);
    assert!(!task.ends_by("Menu", &about(&[ONE])));
    assert!(task.ends_by("Menu", &about(&[ONE, TWO])));
    let opened = RowOpened { row: "Menu".into() };
    let task = case.after("local_builder", opened);
    assert!(!task.ends_by("Menu", &about(&[ONE])), "opened in the plan");

    let later = LookLater {
        row: "Menu".into(),
        requests: about(&[ONE]).into(),
        comes: "the printer".into(),
    };
    let task = case.after("local_builder", later);
    assert!(task.ends_by("Menu", &about(&[ONE])));

    case.opened(&[ONE, TWO]);
    let task = case.ended(Found::Fails("the second is missing".into()));
    assert!(!task.ends_by("Menu", &about(&[TWO])));

    let task = Case::new().finished("local_builder", Some("nobody needs it"));
    assert!(task.ends_by("Menu", &about(&[ONE])));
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
        assert_eq!(task.row_takes.contains_key("Menu"), kept);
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

/// Breaks: say of a row that is done at its merge that it changes no program; tell of one row twice; or leave out what a look
/// of an older log showed of a sentence, or that nothing was said of it.
#[test]
fn the_task_s_page_tells_with_what_a_row_ended_and_what_was_seen_of_it() {
    let case = Case::new();
    let plan = case.folder.root().join(&case.id).join("plan.md");
    fs::write(plan, PLAN).expect("the plan");
    let page = |task: &Task| {
        let store = case.folder.store();
        let store = store.reading();
        let index = store.index().expect("the index");
        let page = Page::of(store, &index, task, Told::default()).expect("the page");
        page.to_string()
    };
    let told = |task: &Task| {
        let page = page(task);
        let lines = page.lines().filter(|line| line.starts_with("  Menu: "));
        lines.map(str::to_owned).collect::<Vec<_>>()
    };

    let task = case.finished("local_manager", None);
    assert_eq!(told(&task), [format!("  Menu: ended with {ONE}")]);

    case.opened(&[ONE]);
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
