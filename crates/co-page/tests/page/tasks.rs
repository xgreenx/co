//! `page.tasks`: what it says of each open task, and what it keeps off the page.

use std::{
    fs::{
        self,
        File,
    },
    sync::Arc,
};

use co_core::{
    Body,
    Build,
    MergesWithoutOwner,
    Moved,
    Orbit,
    Paused,
    PointAnswered,
    Resumed,
    daemon::Serves as _,
};
use co_fixtures::{
    movers::none_carried,
    orders::Orders as _,
    store::{
        GitStore,
        command,
    },
    tasks::{
        linked,
        step,
    },
};
use co_github::Size;
use co_ledger::gripes::Minutes;
use co_page::{
    stream::ReadsAhead as _,
    tasks::{
        Bases,
        Chain,
        Filled,
        OpenRow,
        OpenTask,
        OpenTasks,
        Stand,
        Work,
    },
};
use co_shown::Line;
use co_store::{
    log::LogRow as _,
    order::Base,
    roster::{
        Change,
        FOLDER as STAFF,
    },
    store::{
        CURRENT,
        Store,
    },
    task::Step,
};
use jiff::Timestamp;

use crate::day::{
    Page,
    at,
    created,
    taken,
};

/// A plan of `rows`, each `task | owner | state`.
pub(crate) fn plan(rows: &[&str]) -> String {
    let head = "| task | owner | state |\n|---|---|---|\n";
    let rows: String = rows.iter().map(|row| format!("| {row} |\n")).collect();
    format!("# Plan\n\n{head}{rows}")
}

fn moved(to: Orbit) -> Body {
    Moved { to, word: None }.into()
}

impl Page {
    pub(crate) fn write(&self, task: &str, file: &str, text: &str) {
        fs::write(self.home.path().join("tasks").join(task).join(file), text)
            .expect("a file of the task");
    }

    /// `session` on the staff as the developer `name`.
    pub(crate) fn hire(&self, session: &str, name: &str) {
        let hired = Change::Hired {
            at: at(0),
            session: session.into(),
            name: name.into(),
            role: "developer".into(),
            harness: "claude".into(),
        };
        let folder = self.home.path().join("tasks").join(STAFF);
        fs::create_dir_all(&folder).expect("a folder");
        let line = hired.line().expect("a line");
        fs::write(folder.join(CURRENT), format!("{line}\n")).expect("the staff's log");
    }

    pub(crate) fn store(&self) -> Arc<Store> {
        Arc::new(Store::folder(self.home.path().join("tasks")))
    }

    pub(crate) fn standing(&self) -> Vec<OpenTask> {
        self.tasks().serve(()).expect("an answer").tasks
    }

    /// The route over this company.
    pub(crate) fn tasks(&self) -> OpenTasks {
        OpenTasks {
            questions: self.questions.clone(),
            store: Arc::clone(self.store().reading()),
            staff: Arc::clone(&self.days.staff),
            screens: Arc::clone(&self.days.screens),
            build: Build::at(self.home.path().join("build")),
            written: Arc::default(),
            ledger: self.ledger(),
            sizes: self.sizes.clone(),
            movers: self.movers.clone(),
            carried: none_carried(),
        }
    }
}

/// The text of each of `lines`, or `-` for none.
pub(crate) fn texts<'l>(
    lines: impl IntoIterator<Item = &'l Option<Line>>,
) -> Vec<&'l str> {
    let text = |line: &'l Option<Line>| line.as_ref().map_or("-", Line::as_str);
    lines.into_iter().map(text).collect()
}

/// What a plan writes behind `done` or `dropped` leaves nothing to do. Break: read the bare word alone.
#[test]
fn a_piece_that_is_done_with_a_note_is_done() {
    let page = Page::open();
    let rows = [
        "Cart | dev-1 | done (live since noon)",
        "Till | dev-1 | dropped (no need)",
        "Sign | dev-1 | open",
    ];
    page.write("T-0001", "plan.md", &plan(&rows));

    let task = page.standing().remove(0);

    assert_eq!(texts(task.rows.iter().map(|row| &row.id)), ["Sign"]);
    assert_eq!(task.more.filled, Some(Filled { done: 1, all: 2 }));
}

const OPEN_REQUEST: &str = "https://github.com/acme/shop/pull/41";

/// Breaks: leave the size out, say one before GitHub told it, or show the size of an earlier head.
#[test]
fn an_open_request_has_the_size_github_last_told() {
    let page = Page::open();
    page.log("T-0001", 1, "local_dev", linked(OPEN_REQUEST));
    let size = || page.standing().remove(0).lists.prs[0].size;
    assert_eq!(size(), None);
    let four = Size {
        files: 4,
        added: 523,
        removed: 160,
    };
    page.sizes.tells(OPEN_REQUEST, four);
    assert_eq!(size(), Some(four));
    let five = Size { files: 5, ..four };
    page.sizes.tells(OPEN_REQUEST, five);
    assert_eq!(size(), Some(five));
}

/// Breaks: add up all pieces as one; count a dropped one, or one that names what is listed; or call a piece that waits
/// one to begin.
#[test]
fn a_task_says_how_much_work_it_is_and_where_each_piece_stands() {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    let rows = [
        "Cart | dev-1 | any | 3 | done",
        "Bell | dev-1 | any | | done",
        "Till | dev-1 (took; was free (developer)) | any | 5 | open",
        "Sign | dev-1 | Till | 8 | open",
        "Shelf | free (developer) | any | | open",
        "Oven | dev-1 | any | 2 | held (the paint dries)",
        "Lamp of T-0008 | dev-1 | any | 13 | open",
        "Attic | dev-1 | any | 21 | dropped",
    ];
    let rows = rows.map(|row| format!("| {row} |\n")).concat();
    let head = "| task | owner | after | points | state |\n|---|---|---|---|---|\n";
    page.write("T-0001", "plan.md", &format!("{head}{rows}"));

    let task = page.standing().remove(0);

    assert_eq!(
        task.more.points,
        Some(Work {
            open: 15,
            done: 3,
            open_without: 1,
            done_without: 1
        })
    );
    let rows: Vec<_> = task
        .rows
        .iter()
        .map(|row| (row.points.map(u8::from), row.more.state))
        .collect();
    assert_eq!(
        rows,
        [
            (Some(5), Stand::Taken),
            (Some(8), Stand::Waits),
            (None, Stand::Open),
            (Some(2), Stand::Held)
        ]
    );
}

/// A plan whose `rows` say what each comes after and its points.
fn pointed_plan(rows: &[&str]) -> String {
    let rows: String = rows.iter().map(|row| format!("| {row} |\n")).collect();
    format!("| task | owner | after | points | state |\n|---|---|---|---|---|\n{rows}")
}

/// A company with T-0001 and T-0002, whose plans have `shop` and `town`, and the longest chain of each. A piece of 3
/// points takes 40 minutes, one of 5 takes 55.
fn chains(shop: &[&str], town: &[&str]) -> [Option<Chain>; 2] {
    Page::open().chains(shop, town)
}

trait Chained {
    /// The same in this company.
    fn chains(&self, shop: &[&str], town: &[&str]) -> [Option<Chain>; 2];
}

impl Chained for Page {
    fn chains(&self, shop: &[&str], town: &[&str]) -> [Option<Chain>; 2] {
        fs::write(
            self.home.path().join("build/times.toml"),
            "[points]\n3 = \"40m\"\n5 = \"55m\"\n",
        )
        .expect("the times");
        self.log("T-0002", 0, "local_manager", created());
        self.write("T-0001", "plan.md", &pointed_plan(shop));
        self.write("T-0002", "plan.md", &pointed_plan(town));
        let tasks = self.standing();
        ["T-0001", "T-0002"].map(|id| {
            let task = tasks.iter().find(|task| task.id.as_str() == id);
            task.expect("the task").more.chain
        })
    }
}

/// Breaks: add up all pieces; count one that is done; end the chain at the epic's own pieces; or give an epic the chain of
/// another that waits for it.
#[test]
fn an_epic_takes_as_long_as_its_longest_chain_over_other_epics_too() {
    let shop = [
        "Cart | dev-1 | any | 5 | done",
        "Till | dev-1 | Cart | 3 | open",
        "Sign | dev-1 | Till | 3 | open",
        "Lamp | dev-1 | any | 5 | open",
    ];
    let town = [
        "Road | dev-1 | T-0001 Sign | 5 | open",
        "Park | dev-1 | any | 5 | open",
    ];
    assert_eq!(
        chains(&shop, &town),
        [
            Some(Chain {
                pieces: 2,
                minutes: Minutes(80),
                ..Chain::default()
            }),
            Some(Chain {
                pieces: 3,
                elsewhere: 2,
                minutes: Minutes(135),
                ..Chain::default()
            })
        ]
    );
}

/// Breaks: go round a ring for ever; or give a time to an epic whose pieces never begin: those of a ring, over two epics
/// too, one behind it, and one that waits for what was dropped.
#[test]
fn pieces_that_never_begin_are_counted_and_stand_in_no_chain() {
    let shop = [
        "Till | dev-1 | T-0002 Road | 3 | open",
        "Sign | dev-1 | Till | 3 | open",
        "Attic | dev-1 | any | 3 | dropped",
        "Roof | dev-1 | Attic | 5 | open",
        "Lamp | dev-1 | any | 3 | open",
    ];
    let town = ["Road | dev-1 | T-0001 Till | 5 | open"];
    assert_eq!(
        chains(&shop, &town),
        [
            Some(Chain {
                pieces: 1,
                minutes: Minutes(40),
                at_least: true,
                stuck: 3,
                ..Chain::default()
            }),
            Some(Chain {
                at_least: true,
                stuck: 1,
                ..Chain::default()
            })
        ]
    );
}

/// Breaks: choose the chain among the pieces with a time alone and say nothing of the others; show a chain of pieces
/// without a time as one piece; or say a chain for an epic whose pieces are all done.
#[test]
fn a_chain_says_where_nobody_can_tell_the_whole_time() {
    let none = ["Road | dev-1 | any | 5 | done"];
    let whole = Chain {
        pieces: 1,
        minutes: Minutes(55),
        ..Chain::default()
    };
    let open = Chain {
        at_least: true,
        ..whole
    };
    let long = "Lamp | dev-1 | any | 5 | open";
    for (beside, chain) in [
        ("Cart | dev-1 | any | 3 | open", whole),
        // Each may take longer than the chain.
        ("Cart | dev-1 | any | | open", open),
        ("Cart | dev-1 | any | 21 | open", open),
        ("Cart | dev-1 | any | 3 | held (the paint dries)", open),
        ("Cart | dev-1 | run 128 | 3 | open", open),
        ("Cart of T-0008 | dev-1 | any | 3 | open", open),
    ] {
        assert_eq!(
            chains(&[long, beside], &none),
            [Some(chain), None],
            "{beside}"
        );
    }
    // Another epic's piece that it waits for counts as its own, one that waits for it does not.
    let bare = [
        "Cart | dev-1 | any | | open",
        "Till | dev-1 | Cart | | open",
    ];
    let untimed = Chain {
        pieces: 2,
        minutes: Minutes(0),
        ..open
    };
    let behind = ["Road | dev-1 | T-0001 Till | 5 | open"];
    let after = Chain {
        pieces: 3,
        elsewhere: 2,
        ..open
    };
    assert_eq!(chains(&bare, &behind), [Some(untimed), Some(after)]);
    let untold = ["Road | dev-1 | T-0001 Lamp | | open"];
    assert_eq!(chains(&[long], &untold)[0], Some(whole));
}

/// Breaks: tell a time by a piece that nobody is offered, as its epic is paused, or by one that rests until the owner is asked
/// about a point; or let the pause of an epic count at one that waits for none of its pieces.
#[test]
fn a_piece_that_rests_has_no_time_that_anybody_can_tell() {
    let shop = ["Lamp | dev-1 | any | 5 | open"];
    let behind = ["Road | dev-1 | T-0001 Lamp | 5 | open"];
    let beside = ["Road | dev-1 | any | 5 | open"];
    let at_least = |page: &Page, shop: &[&str], town: &[&str]| {
        page.chains(shop, town)
            .map(|chain| chain.expect("a chain").at_least)
    };
    assert_eq!(at_least(&Page::open(), &shop, &behind), [false, false]);
    let paused = || {
        let page = Page::open();
        let word = "W-0001".parse().expect("a word");
        let pause = Paused { word };
        page.log("T-0001", 5, "local_manager", pause.into());
        page
    };
    assert_eq!(at_least(&paused(), &shop, &behind), [true, true]);
    assert_eq!(at_least(&paused(), &shop, &beside), [true, false]);

    let taken = ["Lamp | dev-1 (took; was free (developer)) | any | 5 | open"];
    let asks = Page::open();
    let otherwise = PointAnswered {
        row: "Lamp".into(),
        answered: "P-0001.1=changed: a count; why: a list is long"
            .parse()
            .expect("an answer"),
        asked: None,
        difference: None,
    };
    asks.log("T-0001", 5, "local_dev", otherwise.into());
    assert_eq!(at_least(&asks, &taken, &behind), [true, true]);
}

/// The name of a piece and the sentence on it are whole, and a piece that names what is listed is missing. Break: show the
/// label as it is written.
#[test]
fn a_piece_has_a_name_and_a_whole_sentence() {
    let page = Page::open();
    let rows = [
        "D8 **The cart keeps its goods.** Reads `cart.md` first. Then more | dev-1 | open",
        "D9 **The till is loud.** After T-0008 | dev-1 | open",
    ];
    page.write("T-0001", "plan.md", &plan(&rows));

    let task = page.standing().remove(0);

    assert_eq!(
        texts(task.rows.iter().map(|row| &row.label)),
        ["The cart keeps its goods"]
    );
    assert_eq!(
        texts(task.rows.iter().map(|row| &row.more.says)),
        ["Reads cart.md first."]
    );
}

/// Break: take the whole goal, count the dropped row, give a row its first take, or give the second `Cart` the first one's id; leave
/// the marks of bold or code in the goal or a state.
#[test]
fn a_task_says_what_it_is_for_and_how_full_it_is() {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    page.write(
        "T-0001",
        "intake.md",
        "# Shop\n\n- **Goal**: Sell `post` cards. Later books.\n",
    );
    let rows = [
        "Cart the first | dev-1 | done",
        "**Cart** again | dev-1 (reader: dev-2) | open",
        "Till | dev-1 (took; was free (developer)) | open",
        "Shelf | free (developer) | open",
        "Sign | dev-10 | held (until **spring** and `cart.md`)",
        "Attic | dev-1 | dropped",
    ];
    page.write("T-0001", "plan.md", &plan(&rows));
    for (hour, row) in [(1, "Cart"), (2, "Till"), (3, "Till")] {
        page.log("T-0001", hour, "local_dev", taken(row));
    }
    page.log("T-0001", 9, "local_manager", moved(Orbit::Next));

    let tasks = page.standing();
    let [task] = tasks.as_slice() else {
        panic!("one task: {tasks:?}");
    };

    assert_eq!(
        texts([&task.title, &task.more.goal]),
        ["Shop", "Sell post cards."]
    );
    assert_eq!(
        (task.step, task.more.orbit, task.more.placed),
        (Step::Intake, Some(Orbit::Next), Some(at(9)))
    );
    assert_eq!(task.more.filled, Some(Filled { done: 1, all: 5 }));
    assert_eq!(
        texts(task.rows.iter().map(|row| &row.id)),
        ["Cart~2", "Till", "Shelf", "Sign"]
    );
    assert_eq!(
        texts(task.rows.iter().map(|row| &row.free_for)),
        ["-", "-", "developer", "-"]
    );
    assert_eq!(
        texts(task.rows.iter().map(|row| &row.more.on_hold)),
        ["-", "-", "-", "held (until spring and cart.md)"]
    );
    let owners: Vec<usize> = task.rows.iter().map(|row| row.owners.len()).collect();
    assert_eq!(owners, [1, 1, 0, 0]);
    let since: Vec<_> = task.rows.iter().map(|row| row.more.taken).collect();
    assert_eq!(since, [None, Some(at(3)), None, None]);
}

/// The placed tasks come first; a closed one is missing, and one without a plan is neither empty nor full. Break: list
/// the closed task, answer 0 of 0, or take the first event's time for the last one's.
#[test]
fn the_open_tasks_come_by_orbit() {
    let page = Page::open();
    for task in ["T-0002", "T-0003"] {
        page.log(task, 0, "local_manager", created());
    }
    page.log(
        "T-0002",
        1,
        "local_manager",
        step(Step::Done, "stopped: test"),
    );
    page.log("T-0003", 1, "local_manager", moved(Orbit::Later));

    let tasks = page.standing();

    let ids: Vec<&str> = tasks.iter().map(|task| task.id.as_str()).collect();
    assert_eq!(ids, ["T-0003", "T-0001"]);
    assert!(
        tasks
            .iter()
            .all(|task| task.more.filled.is_none() && task.more.goal.is_none())
    );
    let last: Vec<_> = tasks.iter().map(|task| task.last).collect();
    assert_eq!(last, [at(1), at(0)]);
}

/// Break: count the pause from its second word, or answer a task nobody set as one whose merges need the owner.
#[test]
fn a_task_says_since_when_it_is_paused_and_whether_it_merges_without_the_owner() {
    let word = |id: &str| id.parse().expect("a word");
    let paused = |id| -> Body { Paused { word: word(id) }.into() };
    let resumed = || -> Body {
        Resumed {
            word: word("W-0003"),
        }
        .into()
    };
    let set = |on| -> Body {
        MergesWithoutOwner {
            on,
            decision: None,
            word: None,
        }
        .into()
    };
    let after = |bodies: Vec<Body>| {
        let page = Page::open();
        for (second, body) in (1..).zip(bodies) {
            page.log("T-0001", second, "local_manager", body);
        }
        let task = page.standing().remove(0);
        (task.paused, task.more.merges_without_owner)
    };

    assert_eq!(after(Vec::new()), (None, true));
    let twice = || vec![paused("W-0001"), paused("W-0002"), set(false)];
    assert_eq!(after(twice()), (Some(at(1)), false));
    let on_again = [twice(), vec![resumed(), set(true)]].concat();
    assert_eq!(after(on_again), (None, true));
}

/// A listed task, a listed row and a row that names either leave no trace, not in the counts either. Break: count a row
/// before it is judged, or judge its label alone.
#[test]
fn what_the_list_holds_is_missing_and_uncounted() {
    let page = Page::open();
    page.log("T-0004", 0, "local_manager", created());
    page.write(
        "T-0001",
        "intake.md",
        "- **Goal**: What T-0008 needs. More.\n",
    );
    let rows = ["Cart | dev-1 | open", "Till | dev-1 | held (after T-0008)"];
    page.write("T-0001", "plan.md", &plan(&rows));
    page.write(
        "T-0004",
        "plan.md",
        &plan(&["Prices | dev-1 | done", "Shelf | dev-1 | open"]),
    );

    let tasks = page.standing();

    let ids: Vec<&str> = tasks.iter().map(|task| task.id.as_str()).collect();
    assert_eq!(ids, ["T-0001", "T-0004"]);
    let one = Some(Filled { done: 0, all: 1 });
    assert_eq!((tasks[0].more.filled, tasks[1].more.filled), (one, one));
    assert_eq!(
        texts(tasks.iter().flat_map(|task| &task.rows).map(|row| &row.id)),
        ["Cart", "Shelf"]
    );
    assert_eq!(tasks[0].more.goal, None);
}

/// A goal is judged whole before its first sentence is taken, together with its task: one that names a listed task or
/// row only later is none. Break: judge the first sentence, or judge it without the task.
#[test]
fn a_goal_that_names_a_listed_thing_later_is_missing() {
    let page = Page::open();
    page.log("T-0004", 0, "local_manager", created());
    let goal = |text: &str| format!("- **Goal**: The shop gets a second till. {text}\n");
    page.write("T-0001", "intake.md", &goal("First use: T-0008."));
    page.write("T-0004", "intake.md", &goal("Then its row Prices."));

    let tasks = page.standing();

    assert_eq!(texts(tasks.iter().map(|task| &task.more.goal)), ["-", "-"]);
}

/// A goal runs over its item's lines: its first sentence is shown whole, and a listed task named on a later line, past a
/// blank one too, holds it back. Break: read the item's first line alone, or end it at the blank line.
#[test]
fn a_goal_is_read_over_all_its_lines() {
    let page = Page::open();
    page.log("T-0004", 0, "local_manager", created());
    page.log("T-0005", 0, "local_manager", created());
    let goal = |text: &str| {
        format!(
            "# Shop\n\n- **Goal**: The shop gets\n  a second till. {text}\n- **Repos**: T-0008\n"
        )
    };
    page.write("T-0001", "intake.md", &goal("Then a third."));
    page.write("T-0004", "intake.md", &goal("Its first\n  use is T-0008."));
    page.write(
        "T-0005",
        "intake.md",
        &goal("Then a third.\n\n  After T-0008."),
    );

    let tasks = page.standing();

    assert_eq!(
        texts(tasks.iter().map(|task| &task.more.goal)),
        ["The shop gets a second till.", "-", "-"]
    );
}

/// git tells it, which takes long for many plans. Break: read none of them ahead, and the first answer waits for git.
#[test]
fn what_is_read_ahead_says_when_a_line_was_written() {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    page.log("T-0001", 1, "local_manager", created());
    let git = GitStore::open();
    let route = OpenTasks {
        store: Arc::clone(git.store().reading()),
        ..page.tasks()
    };
    let root = git.root();
    fs::create_dir_all(root.join("T-0001")).expect("the folder");
    fs::write(root.join("T-0001/plan.md"), plan(&["Cart | dev-1 | open"]))
        .expect("the plan");
    let day = "2026-05-01T01:00:00+00:00";
    for args in [
        &["add", "T-0001/plan.md"][..],
        &["commit", "-q", "-m", "plan"],
    ] {
        let done = command(root)
            .args(args)
            .env("GIT_COMMITTER_DATE", day)
            .status();
        assert!(done.expect("git").success());
    }
    fs::create_dir(root.join("order")).expect("the folder");
    fs::write(root.join("order/events.jsonl"), "").expect("no order yet");

    route.read_ahead();
    fs::rename(root.join(".git"), root.join("away")).expect("no history");
    let tasks = route.serve(()).expect("an answer").tasks;
    let day = day.parse().expect("a moment");
    assert_eq!(tasks[0].rows[0].more.written, Some(day));
}

/// Once a plan was read, a line that is new in it was written as the file changed, and git is asked no more. Break: keep
/// the lines of a plan for good, or read a changed plan from the history again.
#[test]
fn a_row_says_when_its_line_was_last_written() {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    page.log("T-0001", 1, "local_manager", created());
    let git = GitStore::open();
    let route = OpenTasks {
        store: Arc::clone(git.store().reading()),
        ..page.tasks()
    };
    let file = git.root().join("T-0001/plan.md");
    let written = || {
        let tasks = route.serve(()).expect("an answer").tasks;
        tasks[0]
            .rows
            .iter()
            .map(|row| row.more.written)
            .collect::<Vec<_>>()
    };
    fs::create_dir_all(git.root().join("T-0001")).expect("the folder");
    fs::write(
        &file,
        plan(&["Cart | dev-1 | open", "Till | free (developer) | open"]),
    )
    .expect("the plan");
    let days = ["2026-05-01T01:00:00+00:00", "2026-05-02T01:00:00+00:00"];
    for args in [
        &["add", "T-0001/plan.md"][..],
        &["commit", "-q", "-m", "plan"],
    ] {
        let done = command(git.root())
            .args(args)
            .env("GIT_COMMITTER_DATE", days[0])
            .status();
        assert!(done.expect("git").success());
    }

    fs::create_dir(git.root().join("order")).expect("the folder");
    fs::write(git.root().join("order/events.jsonl"), "").expect("no order yet");

    let first = written();
    fs::rename(git.root().join(".git"), git.root().join("away")).expect("no history");
    fs::write(&file, plan(&["Cart | dev-1 | open", "Till | dev-1 | open"]))
        .expect("the plan");
    let plan = File::options().write(true).open(&file).expect("the plan");
    let changed: Timestamp = days[1].parse().expect("a moment");
    plan.set_modified(changed.into()).expect("its last change");

    let days = days.map(|day| Some(day.parse().expect("a moment")));
    assert_eq!(first, [days[0], days[0]]);
    assert_eq!(written(), days);
}

/// A plan of `rows`, each `task | owner | after | state`.
fn waiting_plan(rows: &[&str]) -> String {
    let head = "| task | owner | after | state |\n|---|---|---|---|\n";
    let rows: String = rows.iter().map(|row| format!("| {row} |\n")).collect();
    format!("# Plan\n\n{head}{rows}")
}

/// What the page is to show of the orders it takes from the answer and works out none itself. Breaks: count a place from
/// 0; number the second row of one word; say a row is set for its place alone; answer the base of another order; or call
/// a row that waits an open one.
#[test]
fn each_task_and_each_row_says_where_it_stands() {
    let page = Page::open();
    page.hire("local_dev", "dev-1");
    for task in ["T-0002", "T-0003"] {
        page.log(task, 0, "local_manager", created());
    }
    let rows = [
        "Menu | free (developer) | any | open",
        "Till | dev-1 (took; was free (developer)) | any | open",
        "Till again | dev-1 | any | open",
        "Sign | dev-1 | Menu | open",
        "Gate | dev-1 | any | held (the owner thinks it over)",
        "Attic | dev-1 | any | done",
    ];
    page.write("T-0001", "plan.md", &waiting_plan(&rows));
    page.write(
        "T-0002",
        "plan.md",
        &waiting_plan(&["Core | dev-1 | any | open"]),
    );

    let before = page.tasks().serve(()).expect("an answer");
    assert_eq!(before.bases, Bases::default());
    assert!(
        before
            .tasks
            .iter()
            .all(|task| !task.new && task.rows.iter().all(|row| !row.new))
    );

    let store = page.store();
    store.order_tasks(&["T-0002", "T-0001"]);
    store.order_rows("T-0001", &["Till", "Menu", "Sign"]);
    store.put_first("T-0001", "Sign");
    let standing = page.tasks().serve(()).expect("an answer");

    let one: Base = "1".parse().expect("a base");
    assert_eq!((standing.bases.board, standing.bases.global), (one, one));
    let tasks = standing
        .tasks
        .iter()
        .map(|task| (task.id.as_str(), task.place, task.new, task.base));
    let none = Base::default();
    assert_eq!(
        tasks.collect::<Vec<_>>(),
        [
            ("T-0002", Some(1), false, none),
            ("T-0001", Some(2), false, one),
            ("T-0003", Some(3), true, none)
        ]
    );
    let rows = standing.tasks.iter().flat_map(|task| &task.rows);
    let rows = rows.map(|row| {
        let key = row.key.as_ref().map(ToString::to_string);
        (key, row.place, row.global, row.set, row.new, row.more.state)
    });
    let key = |key: &str| Some(key.to_owned());
    assert_eq!(
        rows.collect::<Vec<_>>(),
        [
            (
                key("T-0002/Core"),
                Some(1),
                Some(2),
                false,
                false,
                Stand::Open
            ),
            (
                key("T-0001/Menu"),
                Some(2),
                Some(4),
                false,
                false,
                Stand::Open
            ),
            (
                key("T-0001/Till"),
                Some(1),
                Some(3),
                false,
                false,
                Stand::Taken
            ),
            (None, None, None, false, false, Stand::Open),
            (
                key("T-0001/Sign"),
                Some(3),
                Some(1),
                true,
                false,
                Stand::Waits
            ),
            (
                key("T-0001/Gate"),
                Some(4),
                Some(5),
                false,
                true,
                Stand::Held
            ),
        ]
    );
}

/// A page and a daemon of two versions stand side by side for a while. Break: refuse a state this version does not know,
/// or an answer from before the orders.
#[test]
fn an_answer_of_another_version_still_reads() {
    let page = Page::open();
    page.write("T-0001", "plan.md", &plan(&["Menu | dev-1 | open"]));
    let text = serde_json::to_string(&page.standing()[0].rows[0]).expect("a row");
    let newer = text.replace(r#""state":"open""#, r#""state":"asleep""#);
    let read: OpenRow = serde_json::from_str(&newer).expect("a state of a newer version");
    assert_eq!(read.more.state, Stand::Other);
}
