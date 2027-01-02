//! `page.tasks`: a task's pull requests, decisions and blockers, and what it says when a file cannot be read.

use std::{
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
    sync::Arc,
};

use co_core::{
    Blocker,
    Body,
    Build,
    Config,
    Decision,
    PrRow,
    PrState,
    PullRequestRef,
    TaskId,
    Verdict,
    daemon::Serves as _,
};
use co_fixtures::{
    carry::MainMerge,
    tasks::{
        assigned,
        commit_id,
        linked,
        pull,
    },
};
use co_ledger::decisions::{
    Draft,
    Ends,
    Ledger,
    Level,
    Line,
    Reach,
};
use co_page::tasks::{
    Next,
    OpenTask,
    OpenTasks,
    Standing,
};
use co_store::{
    Comes,
    Does,
    LastMover,
    Mover,
    log::LogRow as _,
    raised::{
        Raised,
        RaisedId,
        Stands,
    },
    store::CURRENT,
};

use crate::{
    day::{
        OPEN,
        Page,
        at,
        blocker,
        created,
        resolved,
        settled,
        verdict,
    },
    tasks::texts,
};

/// The commit each verdict is on.
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

/// The commit before it.
const OLD: &str = "fedcba9876543210fedcba9876543210fedcba98";

pub(crate) fn approve(role: &str) -> Body {
    approve_at(HEAD, role)
}

/// The approve of `role` at `sha`.
fn approve_at(sha: &str, role: &str) -> Body {
    Verdict {
        sha: Some(commit_id(sha)),
        role: role.into(),
        decision: Decision::Approve,
        required: vec![vec!["reviewer".to_owned()]].into(),
        ..verdict(OPEN)
    }
    .into()
}

fn held(task: &str, rows: &[&str]) -> Reach {
    let rows: Vec<_> = rows.iter().map(|row| row.parse().expect("a row")).collect();
    let task: TaskId = task.parse().expect("a task");
    let ends = if rows.is_empty() {
        Ends::Task
    } else {
        Ends::Rows
    };
    Reach::of(Level::Task { task, rows }, ends).expect("a reach")
}

impl Page {
    fn decide(&self, said: &str, settles: &str, reach: Reach) {
        self.record(None, said, settles, Some(reach));
    }

    /// A decision recorded in `task`, whose reach nobody has said where `reach` is none.
    fn record(
        &self,
        task: Option<&str>,
        said: &str,
        settles: &str,
        reach: Option<Reach>,
    ) {
        let folder = self.home.path().join("tasks").join(Line::FOLDER);
        fs::create_dir_all(&folder).expect("a folder");
        let log = folder.join(CURRENT);
        let text = fs::read_to_string(&log).unwrap_or_default();
        let draft = Draft {
            said: said.parse().expect("a day"),
            words: "Yes.".into(),
            settles: settles.into(),
            task: task.map(Into::into),
            source: "chat:1".parse().expect("a source"),
            supersedes: None,
            owes_word: false,
            reach,
            word: None,
            message: None,
            question: None,
            keeps: None,
            wanted: None,
        };
        let approvals = Config::load(&Build::compiled())
            .expect("the settings")
            .approvals;
        let checked = draft
            .checked(&approvals, &*self.store())
            .expect("a decision");
        let ledger: Ledger = text.parse().expect("the log");
        let (_, line) = ledger.add(checked, at(0)).expect("a line");
        fs::write(log, format!("{text}{}\n", line.line().expect("a line")))
            .expect("the log");
    }

    fn whole(&self) -> Standing {
        self.tasks().serve(()).expect("an answer")
    }

    fn first(&self) -> OpenTask {
        self.whole().tasks.into_iter().next().expect("a task")
    }

    /// Shuts `file` of `task` to every reader.
    fn shut(&self, task: &str, file: &str) {
        let path = self.home.path().join("tasks").join(task).join(file);
        fs::set_permissions(path, Permissions::from_mode(0o000)).expect("a file shut");
    }
}

/// Whose move a pull request is follows its verdicts, and a merged one is gone. It names every row it is for. Break:
/// list the settled one, name the last row alone, or answer `author` always.
#[test]
fn an_open_pull_request_says_whose_move_it_is() {
    // A page of its own each time: the staff reads a log written past the store once.
    let prs = |after: Vec<Body>| {
        let page = Page::open();
        page.log("T-0001", 1, "local_dev", linked(OPEN));
        for (second, body) in (2..).zip(after) {
            page.log("T-0001", second, "local_dev", body);
        }
        page.first().lists.prs
    };

    let [pr] = prs(Vec::new()).try_into().expect("one pull request");
    assert_eq!(
        (pr.owner.as_str(), pr.repo.as_str(), pr.number),
        ("acme", "shop", 9)
    );
    assert_eq!(
        pr.registered_by.as_ref().map(|name| name.as_str()),
        Some("dev-1")
    );
    assert_eq!((pr.next, pr.since), (Next::Author, None));
    assert_eq!(pr.rows, Vec::<String>::new());

    let named = PrRow {
        url: OPEN.parse::<PullRequestRef>().expect("a link").into(),
        row: "Cart".into(),
        beside: vec!["Shelf".into()],
    };
    let [pr] = prs(vec![named.into()])
        .try_into()
        .expect("one pull request");
    assert_eq!(pr.rows, ["Shelf", "Cart"]);

    let [pr] = prs(vec![approve("developer")])
        .try_into()
        .expect("one pull request");
    assert_eq!((pr.next, pr.since), (Next::Reviewers, None));

    assert_eq!(prs(vec![settled(OPEN, PrState::Merged)]), []);
}

/// A merge of the base keeps the approves, on the page as on the board. Break: count an approve at its own commit alone.
#[test]
fn an_approve_that_a_merge_of_the_base_carries_is_not_asked_again() {
    let page = Page::open();
    page.log("T-0001", 1, "local_dev", linked(OPEN));
    for (second, by, role) in [
        (2, "local_dev", "developer"),
        (3, "local_rev", "reviewer"),
        (4, "local_lead", "team-lead"),
    ] {
        page.log("T-0001", second, by, approve_at(OLD, role));
    }
    page.log("T-0001", 5, "local_dev", approve("developer"));
    let next = |tasks: OpenTasks| {
        let standing = tasks.serve(()).expect("an answer");
        standing.tasks[0].lists.prs[0].next
    };
    assert_eq!(next(page.tasks()), Next::Reviewers);
    let carried = OpenTasks {
        carried: Box::new(|| {
            let merge = MainMerge {
                pr: pull(OPEN),
                merged: commit_id(HEAD),
                reviewed: commit_id(OLD),
            };
            Arc::new(merge.recorded())
        }),
        ..page.tasks()
    };
    assert_eq!(next(carried), Next::Merge);
}

/// Breaks: keep a judgement that something changed since; or show whose move the log alone tells, and the page names the reviewers where the board names the author.
#[test]
fn a_judged_request_shows_the_move_it_was_judged_to_wait_for() {
    let page = Page::open();
    page.log("T-0001", 1, "local_dev", linked(OPEN));
    page.log("T-0001", 2, "local_dev", approve("developer"));
    let shown = |mover| {
        page.movers.finds(Some(mover));
        page.first().lists.prs.remove(0).next
    };
    for (mover, next) in [
        (Mover::Author(Does::Solve), Next::Author),
        (Mover::Reviewers(Vec::new()), Next::Reviewers),
        (Mover::Lead, Next::Reviewers),
        (Mover::Owner, Next::Merge),
        (Mover::Nobody(Comes::Checks), Next::Merge),
    ] {
        assert_eq!(shown(mover.clone()), next, "{mover:?}");
    }
    let changed = LastMover {
        mover: Mover::Author(Does::Solve),
        old: true,
    };
    page.movers.finds_last(Some(changed));
    let next = page.first().lists.prs.remove(0).next;
    assert_eq!(next, Next::Reviewers, "the log tells it");
}

/// A pull request on the list is missing. Break: judge the task alone.
#[test]
fn a_listed_pull_request_is_missing() {
    let page = Page::open();
    page.log(
        "T-0001",
        1,
        "local_dev",
        linked("https://github.com/acme/shop/pull/70"),
    );
    page.log("T-0001", 1, "local_dev", linked(OPEN));

    let numbers: Vec<u64> = page.first().lists.prs.iter().map(|pr| pr.number).collect();

    assert_eq!(numbers, [9]);
}

/// A blocker stays until it is resolved, and one whose options alone name a listed task is missing. Break: list a
/// resolved one, or judge `what` alone.
#[test]
fn an_open_blocker_says_what_blocks_and_whom_it_waits_for() {
    let page = Page::open();
    let raised = |id: &str, what: &str, options: &[&str]| -> Body {
        Blocker {
            id: id.into(),
            ..blocker(what, options)
        }
        .into()
    };
    page.log("T-0001", 1, "local_dev", raised("B1", "Which name?", &[]));
    page.log(
        "T-0001",
        2,
        "local_dev",
        raised("B2", "Which colour?", &["red"]),
    );
    page.log(
        "T-0001",
        3,
        "local_dev",
        raised("B3", "Which first?", &["after T-0008"]),
    );
    page.log("T-0001", 4, "local_manager", resolved("Shop"));

    let [blocker] = page.first().more.blockers.try_into().expect("one blocker");

    assert_eq!(
        texts([&blocker.id, &blocker.what, &blocker.to]),
        ["B2", "Which colour?", "team-lead"]
    );
    assert_eq!(blocker.by.as_ref().map(|name| name.as_str()), Some("dev-1"));
    assert_eq!(blocker.since, at(2));
}

/// A question that blocks stands beside the blockers until it ends, and one whose answers alone name a listed task is
/// missing. Break: list each open question, or judge `what` alone.
#[test]
fn an_open_question_that_blocks_stands_among_the_blockers() {
    let page = Page::open();
    let open = |beside: &[&str]| Stands::Open {
        asker: "local_dev".to_owned(),
        what: "Which size?".to_owned(),
        beside: beside.iter().map(|text| (*text).to_owned()).collect(),
    };
    for (id, blocks, stands) in [
        ("Q-0001", true, open(&["large"])),
        ("Q-0002", false, open(&[])),
        ("Q-0003", true, open(&["after T-0008"])),
        ("Q-0004", true, Stands::Ended(at(3))),
    ] {
        let asked = Raised {
            id: RaisedId::Question(id.parse().expect("an id")),
            to: "team-lead".to_owned(),
            since: at(2),
            blocks,
            stands,
        };
        page.questions.add("T-0001", asked);
    }

    let [blocker] = page.first().more.blockers.try_into().expect("one question");

    assert_eq!(
        texts([&blocker.id, &blocker.what, &blocker.to]),
        ["Q-0001", "Which size?", "team-lead"]
    );
    assert_eq!(blocker.by.as_ref().map(|name| name.as_str()), Some("dev-1"));
}

/// The member that raised a blocker or linked a pull request is judged by its name too. Break: judge the texts alone.
#[test]
fn what_a_member_named_after_a_listed_task_wrote_is_missing() {
    let page = Page::open();
    page.log(
        "T-0001",
        1,
        "local_manager",
        assigned("developer", "local_fix", "t8-fix"),
    );
    page.log("T-0001", 2, "local_fix", linked(OPEN));
    page.log(
        "T-0001",
        3,
        "local_fix",
        blocker("Which colour?", &[]).into(),
    );

    let task = page.first();

    assert_eq!(
        (task.lists.prs, task.more.blockers),
        (Vec::new(), Vec::new())
    );
}

/// A task's decisions are those that hold for it, the last said first. Break: leave out the sort, list one whose row is
/// done, or judge the text alone.
#[test]
fn a_task_lists_the_decisions_that_hold_for_it() {
    let page = Page::open();
    page.log("T-0004", 0, "local_manager", created());
    let rows = |rows: &str| format!("| task | owner | state |\n|---|---|---|\n{rows}");
    page.write(
        "T-0001",
        "plan.md",
        &rows("| Cart | dev-1 | open |\n| Till | dev-1 | open |\n"),
    );
    page.write("T-0004", "plan.md", &rows("| Prices | dev-1 | open |\n"));
    page.decide(
        "2026-12-17T09:30Z",
        "The cart is red.",
        held("T-0001", &["Cart"]),
    );
    page.decide("2026-12-16", "The shop sells cards.", held("T-0001", &[]));
    page.decide("2026-12-17", "The till is loud.", held("T-0001", &["Till"]));
    page.decide(
        "2026-12-18",
        "Everybody writes tests.",
        Reach::of(Level::Company, Ends::Replaced).expect("a reach"),
    );
    page.decide(
        "2026-12-18",
        "Prices are round.",
        held("T-0004", &["Prices"]),
    );
    page.write(
        "T-0001",
        "plan.md",
        &rows("| Cart | dev-1 | open |\n| Till | dev-1 | done |\n"),
    );

    let tasks = page.whole().tasks;

    let [shop, other] = tasks.as_slice() else {
        panic!("two tasks: {tasks:?}");
    };
    assert_eq!(
        texts(shop.lists.decisions.iter().map(|decision| &decision.text)),
        ["The cart is red.", "The shop sells cards."]
    );
    let days: Vec<String> = shop
        .lists
        .decisions
        .iter()
        .map(|decision| decision.day.to_string())
        .collect();
    assert_eq!(days, ["2026-12-17", "2026-12-16"]);
    assert_eq!(other.lists.decisions, []);
}

/// A decision names its rows in the list of the task whose plan has them. Breaks: leave the rows out, or name them in the list
/// of the task that it was recorded in, whose plan may have a row of the same name.
#[test]
fn a_decision_names_its_rows_where_they_are() {
    let page = Page::open();
    page.log("T-0004", 0, "local_manager", created());
    let plan = "| task | owner | state |\n|---|---|---|\n| Cart | dev-1 | open |\n| Till | dev-1 | open |\n";
    page.write("T-0001", "plan.md", plan);
    page.write("T-0004", "plan.md", plan);
    let both = Some(held("T-0004", &["Cart", "Till"]));
    page.record(Some("T-0001"), "2026-12-17", "The cart is red.", both);
    page.decide("2026-12-16", "The shop sells cards.", held("T-0004", &[]));

    let rows = page.whole().tasks.into_iter().map(|task| {
        let decisions = task.lists.decisions.into_iter();
        let rows = decisions.map(|decided| {
            let rows = decided.rows.iter().map(ToString::to_string);
            rows.collect::<Vec<_>>().join("+")
        });
        rows.collect::<Vec<_>>()
    });
    assert_eq!(rows.collect::<Vec<_>>(), [vec![""], vec!["Cart+Till", ""]]);
}

/// What was decided in a task stands in it also where it holds for more, or where nobody has said for whom. Break: list
/// those alone that hold for the task and nothing else.
#[test]
fn a_task_lists_what_was_decided_in_it() {
    let page = Page::open();
    let company = || Reach::of(Level::Company, Ends::Replaced).expect("a reach");
    page.record(
        Some("T-0001"),
        "2026-12-17",
        "Everybody writes tests.",
        Some(company()),
    );
    page.record(Some("T-0001"), "2026-12-16", "The sign is blue.", None);
    page.decide("2026-12-18", "Prices are round.", company());
    page.record(
        Some("T-0001"),
        "2026-12-15",
        "The cart is red.",
        Some(held("T-0001", &[])),
    );

    let task = page.first();

    assert_eq!(
        texts(task.lists.decisions.iter().map(|decision| &decision.text)),
        [
            "Everybody writes tests.",
            "The sign is blue.",
            "The cart is red."
        ]
    );
}

/// The event that ends a decision is one of its texts. Break: leave it out of what is judged.
#[test]
fn a_decision_that_ends_with_a_listed_thing_is_missing() {
    let page = Page::open();
    let until = |event: &str| {
        let task: TaskId = "T-0001".parse().expect("a task");
        let level = Level::Task {
            task,
            rows: Vec::new(),
        };
        Reach::of(level, Ends::When(event.into())).expect("a reach")
    };
    page.decide("2026-12-17", "The till is loud.", until("T-0008 is done"));
    page.decide("2026-12-16", "The cart is red.", until("the paint is out"));

    let task = page.first();

    assert_eq!(
        texts(task.lists.decisions.iter().map(|decision| &decision.text)),
        ["The cart is red."]
    );
}

/// A plan nobody can read costs its rows, not the answer, and `unread_in` names its task, but never a listed one. Break:
/// refuse the answer.
#[test]
fn a_task_whose_plan_cannot_be_read_comes_without_rows() {
    let page = Page::open();
    page.write("T-0001", "intake.md", "- **Goal**: Sell cards.\n");
    for task in ["T-0001", "T-0008"] {
        page.write(
            task,
            "plan.md",
            "| row | owner | state |\n|---|---|---|\n| Cart | dev-1 | open |\n",
        );
        page.shut(task, "plan.md");
    }

    let Standing {
        tasks,
        unread,
        unread_in,
        ..
    } = page.whole();

    let [task] = tasks.as_slice() else {
        panic!("one task: {tasks:?}");
    };
    assert_eq!(
        (texts([&task.more.goal]), task.more.filled, unread),
        (vec!["Sell cards."], None, 1)
    );
    assert_eq!(unread_in.as_slice(), std::slice::from_ref(&task.id));
}

/// A task whose log does not read is missing, and only its id tells of it; a listed one leaves none. Break: name those
/// alone that the answer holds.
#[test]
fn a_task_whose_log_does_not_read_is_named() {
    let page = Page::open();
    page.line("T-0003", "no event");
    page.line("T-0008", "no event");

    let Standing {
        tasks,
        unread,
        unread_in,
        ..
    } = page.whole();

    assert_eq!((tasks.len(), unread), (1, 1));
    assert_eq!(unread_in, ["T-0003".parse().expect("a task")]);
}

/// The projects say which repositories a decision's texts may name: without them each task lacks its decisions. Break:
/// refuse the answer.
#[test]
fn tasks_come_without_decisions_when_the_projects_cannot_be_read() {
    let page = Page::open();
    page.decide("2026-12-17", "The cart is red.", held("T-0001", &[]));
    fs::remove_file(page.home.path().join("build").join("projects.toml"))
        .expect("the projects");

    let Standing { tasks, unread, .. } = page.whole();

    assert_eq!((tasks.len(), unread), (1, 1));
    assert_eq!(tasks[0].lists.decisions, []);
}

/// The same for the decisions: each task then lacks them. Break: count none of them.
#[test]
fn tasks_come_without_decisions_when_their_log_cannot_be_read() {
    let page = Page::open();
    let folder = page.home.path().join("tasks").join(Line::FOLDER);
    fs::create_dir_all(&folder).expect("a folder");
    fs::write(folder.join(CURRENT), "{\"v\": 1, \"kind\": \"\n{}\n").expect("a log");

    let Standing { tasks, unread, .. } = page.whole();

    assert_eq!((tasks.len(), unread), (1, 1));
    assert_eq!(tasks[0].lists.decisions, []);
}
