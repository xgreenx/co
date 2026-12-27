//! The board's order of the open tasks and each task's order of its open rows: who writes them, what a new, a finished
//! and a left out one do to them, and how one moves. Then the order over the rows of all tasks, which follows from both
//! but for the rows the owner set to a place.

use std::fs;

use crate::held_but::Case as Staffed;

/// Two open tasks with a lead and two developers: the first plans `Fee`, `Page` and `Docs`, the second `Till`, each with a
/// point.
struct Case {
    staffed: Staffed,
    first: String,
    second: String,
}

/// The head of a plan's rows.
const HEAD: &str =
    "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n";

/// A free row `key` of `points`.
fn row(key: &str, points: &str) -> String {
    format!("| {key}: its part | free (developer) |  | {points} |  | open |\n")
}

impl Case {
    fn new() -> Case {
        let staffed = Staffed::new();
        staffed.plans();
        let second = staffed.folder.staffed().id;
        let case = Case {
            first: staffed.task.clone(),
            second,
            staffed,
        };
        case.co("team-lead", &case.plans(&case.second, &row("Till", "1")));
        case
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.staffed.home.path().join(name);
        fs::write(&path, text).expect("a file");
        path.display().to_string()
    }

    /// `co plan` that writes `rows` as the plan of `task`.
    fn plans(&self, task: &str, rows: &str) -> Vec<String> {
        let base = self.file("base.md", &self.staffed.folder.file(task, "plan.md"));
        let body = self.file("plan.md", &format!("{HEAD}{rows}"));
        [
            "plan",
            task,
            "plan.md",
            "--body-file",
            &body,
            "--base-file",
            &base,
        ]
        .map(str::to_owned)
        .to_vec()
    }

    /// The plan of `task` as `rows`, past the command: a row that ended, which `co finish` writes, or one of before.
    fn holds(&self, task: &str, rows: &str) {
        let path = self.staffed.folder.root().join(task).join("plan.md");
        fs::write(path, format!("{HEAD}{rows}")).expect("a plan");
    }

    #[track_caller]
    fn co<S: AsRef<str>>(&self, name: &str, args: &[S]) -> String {
        let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
        self.staffed.co(name, &args)
    }

    #[track_caller]
    fn refused<S: AsRef<str>>(&self, name: &str, args: &[S]) -> String {
        let args: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
        self.staffed.refused(name, &args)
    }

    /// The key of the first task's `row`.
    fn one(&self, row: &str) -> String {
        format!("{}/{row}", self.first)
    }

    /// The keys of the first task's `rows`.
    fn ones<const N: usize>(&self, rows: [&str; N]) -> [String; N] {
        rows.map(|row| self.one(row))
    }

    /// `co order set` with the list `keys`, read at `base`: the board's, or `of` a task.
    fn sets(&self, of: Option<&str>, keys: &[String], base: &str) -> Vec<String> {
        let list = self.file("list", &(keys.join("\n") + "\n"));
        let set = ["order", "set"].into_iter().chain(of);
        set.chain(["--file", &list, "--base", base])
            .map(str::to_owned)
            .collect()
    }

    /// The base that `co order` prints, and its lines, each with ` new` behind its key where no order named it: the
    /// board's, or those `of` a task.
    #[track_caller]
    fn order(&self, of: Option<&str>) -> (String, Vec<String>) {
        let args: Vec<&str> = ["order"].into_iter().chain(of).collect();
        let said = self.co("dev-1", &args);
        let mut lines = said.lines();
        let base = lines
            .next()
            .and_then(|line| line.strip_prefix("base "))
            .expect("a base");
        let keys = lines.map(|line| {
            let mut words = line.split_whitespace();
            let key = words.next().expect("a key").to_owned();
            match words.next() {
                Some("new") => key + " new",
                _ => key,
            }
        });
        (base.to_owned(), keys.collect())
    }

    /// The first task's rows alone.
    #[track_caller]
    fn rows(&self) -> Vec<String> {
        self.order(Some(&self.first)).1
    }

    /// Sets the first task's rows as they stand now to `rows`.
    #[track_caller]
    fn puts(&self, rows: &[String]) -> String {
        let base = self.order(Some(&self.first)).0;
        self.co("manager", &self.sets(Some(&self.first), rows, &base))
    }
}

/// Breaks: let any member write; or write one list where the other was named.
#[test]
fn the_manager_orders_the_tasks_and_the_rows_of_each() {
    let case = Case::new();
    let tasks = [case.second.clone(), case.first.clone()];
    let rows = case.ones(["Docs", "Fee", "Page"]);
    for (of, list) in [(None, &tasks[..]), (Some(case.first.as_str()), &rows[..])] {
        let (base, before) = case.order(of);
        assert_eq!(base, "none");
        for member in ["dev-1", "team-lead"] {
            let why = case.refused(member, &case.sets(of, list, "none"));
            assert!(why.contains("manager"), "{why}");
        }
        assert_eq!(
            case.order(of),
            (base, before),
            "a refused order was written"
        );
        case.co("manager", &case.sets(of, list, "none"));
        assert_eq!(case.order(of).1, list);
    }
    assert_eq!(case.order(None).1, tasks, "the rows' order moved the board");
}

/// Breaks: write over an order set meanwhile; name no base to go on from; or count one base for all lists.
#[test]
fn an_order_read_before_another_of_its_list_was_set_is_refused() {
    let case = Case::new();
    let of = Some(case.first.as_str());
    let rows = case.ones(["Docs", "Fee", "Page"]);
    case.puts(&rows);
    let (base, _) = case.order(of);
    let why = case.refused(
        "manager",
        &case.sets(of, &case.ones(["Page", "Fee", "Docs"]), "none"),
    );
    assert!(why.contains(&base), "{why}");
    assert_eq!(case.order(of), (base, rows.to_vec()));
    let tasks = [case.second.clone(), case.first.clone()];
    case.co("manager", &case.sets(None, &tasks, "none"));
}

/// Breaks: drop what is not open and write the rest; name the first wrong key alone; or count a key twice.
#[test]
fn an_order_with_a_wrong_key_writes_nothing_and_names_each() {
    let case = Case::new();
    case.holds(
        &case.first,
        &(row("Fee", "1")
            + &row("Page", "1")
            + &row("Docs", "1").replace("| open |", "| done |")),
    );
    let of = Some(case.first.as_str());
    let before = (case.order(None), case.order(of));
    let till = format!("{}/Till", case.second);
    // A row of no plan, a finished one, another task's and a whole task; on the board a row and a task of none.
    let rows = [
        case.one("Menu"),
        case.one("Docs"),
        till.clone(),
        case.second.clone(),
    ];
    let tasks = [till, "T-0009".to_owned()];
    for (of, right, wrong) in [
        (of, case.one("Fee"), &rows[..]),
        (None, case.first.clone(), &tasks[..]),
    ] {
        let list: Vec<String> =
            [right].into_iter().chain(wrong.iter().cloned()).collect();
        let why = case.refused("manager", &case.sets(of, &list, "none"));
        for key in wrong {
            assert!(why.contains(key.as_str()), "{key} is not named: {why}");
        }
    }
    let twice = case.ones(["Fee", "Page", "Fee"]);
    let why = case.refused("manager", &case.sets(of, &twice, "none"));
    assert!(why.contains(&twice[0]) && !why.contains(&twice[1]), "{why}");
    assert_eq!((case.order(None), case.order(of)), before);
}

/// Breaks: lose what a list leaves out; put it before the named ones; or say nothing of it.
#[test]
fn what_a_list_leaves_out_stands_behind_it_as_it_stood_before() {
    let case = Case::new();
    case.puts(&case.ones(["Docs", "Fee", "Page"]));
    let said = case.puts(&case.ones(["Page"]));
    for key in case.ones(["Docs", "Fee"]) {
        assert!(said.contains(&key), "{key} is not named: {said}");
    }
    assert_eq!(case.rows(), case.ones(["Page", "Docs", "Fee"]));
}

/// Breaks: put a new row at its place in the plan, or a new task before the others; keep a finished row; or call one new
/// that a list has named.
#[test]
fn a_new_row_or_task_stands_last_until_a_list_names_it_and_a_finished_row_goes() {
    let case = Case::new();
    case.puts(&case.ones(["Docs", "Fee", "Page"]));
    let rows = row("Menu", "3")
        + &row("Fee", "1").replace("| open |", "| done |")
        + &row("Page", "1")
        + &row("Docs", "1");
    case.holds(&case.first, &rows);
    let new = format!("{} new", case.one("Menu"));
    assert_eq!(case.rows(), [case.one("Docs"), case.one("Page"), new]);
    let named = case.ones(["Menu", "Docs", "Page"]);
    case.puts(&named);
    assert_eq!(case.rows(), named);

    let tasks = [case.second.clone(), case.first.clone()];
    case.co("manager", &case.sets(None, &tasks, "none"));
    let third = case.staffed.folder.staffed().id;
    let [second, first] = tasks;
    assert_eq!(case.order(None).1, [second, first, format!("{third} new")]);
}

/// Breaks: move the task where its row is named, or the row where the task is; take `next`; or drop the rest of a list.
#[test]
fn a_task_moves_on_the_board_and_a_row_in_its_task() {
    let case = Case::new();
    let tasks = [case.second.clone(), case.first.clone()];
    case.co("manager", &case.sets(None, &tasks, "none"));
    case.puts(&case.ones(["Docs", "Fee", "Page"]));

    case.co("manager", &["task", "move", &case.one("Page"), "now"]);
    case.co("manager", &["task", "move", &case.one("Docs"), "later"]);
    let rows = case.ones(["Page", "Fee", "Docs"]);
    assert_eq!(
        (case.order(None).1, case.rows()),
        (tasks.to_vec(), rows.to_vec())
    );

    case.co("manager", &["task", "move", &case.first, "now"]);
    assert_eq!(
        case.order(None).1,
        [case.first.clone(), case.second.clone()]
    );
    case.co("manager", &["task", "move", &case.first, "later"]);
    for key in [&case.first, &rows[0]] {
        case.staffed
            .misused("manager", &["task", "move", key, "next"]);
    }
    assert_eq!(
        (case.order(None).1, case.rows()),
        (tasks.to_vec(), rows.to_vec())
    );
}

/// [`Case`] with three rows in each task, `A1` to `A3` in the first and `B1` to `B3` in the second.
struct Global(Case);

impl Global {
    fn new() -> Global {
        let global = Global(Case::new());
        global.opens(&["A1", "A2", "A3", "B1", "B2", "B3"]);
        let tasks = [global.0.first.clone(), global.0.second.clone()];
        global.0.co("manager", &global.0.sets(None, &tasks, "none"));
        global
    }

    /// The plans hold every row of `open` open, and the others of the six done.
    fn opens(&self, open: &[&str]) {
        for (task, name) in [(&self.0.first, "A"), (&self.0.second, "B")] {
            let mut keys: Vec<String> = (1..=3).map(|n| format!("{name}{n}")).collect();
            keys.extend(
                open.iter()
                    .filter(|key| key.starts_with(name) && key[1..] > *"3")
                    .map(|key| (*key).to_owned()),
            );
            let line = |key: &String| match open.contains(&key.as_str()) {
                true => row(key, "1"),
                false => row(key, "1").replace("| open |", "| done |"),
            };
            self.0
                .holds(task, &keys.iter().map(line).collect::<String>());
        }
    }

    fn key(&self, row: &str) -> String {
        let task = if row.starts_with('A') {
            &self.0.first
        } else {
            &self.0.second
        };
        format!("{task}/{row}")
    }

    /// Sets `row` to the place `at`.
    #[track_caller]
    fn set(&self, row: &str, at: &str) {
        let (base, _) = self.0.order(Some("--all"));
        self.0.co(
            "manager",
            &["order", "set", &self.key(row), "--at", at, "--base", &base],
        );
    }

    /// `co order --all`: the rows in one line, each set one with a star.
    #[track_caller]
    fn reads(&self) -> String {
        let said = self.0.co("dev-1", &["order", "--all"]);
        let rows = said.lines().skip(1).map(|line| {
            let mut words = line.split_whitespace();
            let (_, row) = words
                .next()
                .and_then(|key| key.split_once('/'))
                .expect("a row's key");
            match words.next() {
                Some("set") => format!("{row}*"),
                _ => row.to_owned(),
            }
        });
        rows.collect::<Vec<_>>().join(" ")
    }
}

/// Breaks: go by the rows' places in their tasks before the tasks'; or let a set row's task decide its place.
#[test]
fn a_row_is_set_to_a_place_among_all_and_taken_back() {
    let global = Global::new();
    assert_eq!(global.reads(), "A1 A2 A3 B1 B2 B3");
    global.set("B2", "1");
    assert_eq!(global.reads(), "B2* A1 A2 A3 B1 B3");
    global.set("B2", "3");
    assert_eq!(global.reads(), "A1 A2 B2* A3 B1 B3");
    global.set("A1", "99");
    assert_eq!(
        global.reads(),
        "A2 A3 B2* B1 B3 A1*",
        "past the end is last, and B2 stays third"
    );
    for row in ["A1", "B2"] {
        let (base, _) = global.0.order(Some("--all"));
        global.0.co(
            "manager",
            &["order", "unset", &global.key(row), "--base", &base],
        );
    }
    assert_eq!(global.reads(), "A1 A2 A3 B1 B2 B3");
}

/// Breaks: keep the number itself, and the row falls behind as work ahead of it ends; count what ends behind it too; or
/// hold a place for a set row that is done.
#[test]
fn a_set_row_moves_up_as_work_ahead_of_it_ends() {
    let global = Global::new();
    global.set("B2", "3");
    global.opens(&["A1", "A2", "B1", "B2", "B3"]);
    assert_eq!(global.reads(), "A1 A2 B2* B1 B3", "A3 stood behind it");
    global.opens(&["A2", "B1", "B2", "B3"]);
    assert_eq!(global.reads(), "A2 B2* B1 B3");
    global.opens(&["A2", "A4", "B1", "B2", "B3"]);
    assert_eq!(
        global.reads(),
        "A2 B2* A4 B1 B3",
        "a new row stands last in its task"
    );
    global.opens(&["A2", "A4", "B1", "B3"]);
    assert_eq!(global.reads(), "A2 A4 B1 B3");
}

/// Breaks: put a set row back beside its neighbours when they move; or move it with its task.
#[test]
fn a_set_row_keeps_its_place_as_tasks_and_rows_move() {
    let global = Global::new();
    global.set("B2", "3");
    global
        .0
        .co("manager", &["task", "move", &global.0.second, "now"]);
    assert_eq!(global.reads(), "B1 B3 B2* A1 A2 A3");
    global
        .0
        .co("manager", &["task", "move", &global.key("B2"), "now"]);
    global
        .0
        .co("manager", &["task", "move", &global.key("A3"), "now"]);
    assert_eq!(global.reads(), "B1 B3 B2* A3 A1 A2");
}

/// Break: put the row set first before the one set later.
#[test]
fn of_two_rows_set_to_one_place_the_later_stands_first() {
    let global = Global::new();
    global.set("B2", "1");
    global.set("B3", "1");
    assert_eq!(global.reads(), "B3* B2* A1 A2 A3 B1");
    global.set("B2", "1");
    assert_eq!(global.reads(), "B2* B3* A1 A2 A3 B1");
}

/// Break: let two rows that wait for one place push down a row set behind them later.
#[test]
fn a_row_stands_where_it_was_set_last_whatever_was_set_before() {
    let global = Global::new();
    global.set("B2", "1");
    global.set("B3", "1");
    global.set("A3", "2");
    assert_eq!(global.reads(), "B3* A3* B2* A1 A2 B1");
}

/// Break: in `weave`, let the one set last stand first behind the end too.
#[test]
fn of_two_rows_set_past_the_end_the_later_is_the_last() {
    let global = Global::new();
    global.set("A1", "99");
    global.set("A2", "99");
    assert_eq!(global.reads(), "A3 B1 B2 B3 A1* A2*");
}

/// Breaks: let any member set a place; take a place of none, a wrong key or an old base.
#[test]
fn a_wrong_place_key_or_base_sets_nothing() {
    let global = Global::new();
    let (base, _) = global.0.order(Some("--all"));
    let set = |by: &str, key: &str, at: &str, base: &str| {
        let list = ["order", "set", key, "--at", at, "--base", base].map(str::to_owned);
        global.0.refused(by, &list)
    };
    let (b2, gone) = (global.key("B2"), global.key("B9"));
    set("dev-1", &b2, "1", &base);
    let none = ["order", "set", &b2, "--at", "0", "--base", &base];
    global.0.staffed.misused("manager", &none);
    let why = set("manager", &gone, "1", &base);
    assert!(why.contains(&gone), "{why}");
    assert_eq!(global.reads(), "A1 A2 A3 B1 B2 B3");
    global.set("B2", "1");
    set("manager", &global.key("B3"), "1", &base);
    assert_eq!(global.reads(), "B2* A1 A2 A3 B1 B3");
}

/// `Till` of the second task shares the prices with `Fee` of the first. Breaks: print a bond at the row alone whose cell
/// names it; or leave it out where a write of that row prints what it did.
#[test]
fn a_row_that_shares_with_another_task_s_row_is_shown_so_at_both() {
    let case = Case::new();
    let head =
        "| task | owner | after | points | shares | state |\n|---|---|---|---|---|---|\n";
    let shares = format!(
        "| Till: its part | free (developer) |  | 1 | {}: the prices | open |\n",
        case.one("Fee")
    );
    let path = case.staffed.folder.root().join(&case.second);
    fs::write(path.join("plan.md"), format!("{head}{shares}")).expect("a plan");
    let till = format!("{}/Till", case.second);
    let bond = |with: &str| format!("shares the prices with {with}");

    let first = case.co("dev-1", &["order", &case.first]);
    let fee = first
        .lines()
        .find(|line| line.starts_with(&case.one("Fee")));
    assert!(fee.expect("the row").contains(&bond(&till)), "{first}");
    assert_eq!(first.matches("shares").count(), 1, "{first}");
    let second = case.co("dev-1", &["order", &case.second]);
    assert!(second.contains(&bond(&case.one("Fee"))), "{second}");

    let said = case.co(
        "team-lead",
        &["plan", "row", &case.one("Fee"), "--set", "points=2"],
    );
    let line = format!("{} {}\n", case.one("Fee"), bond(&till));
    assert!(said.contains(&line), "{said}");
}
