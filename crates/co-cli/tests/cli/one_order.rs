//! The board's order of the open tasks and each task's order of its open rows: who writes them, what a new, a finished
//! and a left out one do to them, and that a question is asked of a row, never of a task.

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
const HEAD: &str = "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n";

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
        ["plan", task, "plan.md", "--body-file", &body, "--base-file", &base]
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
        assert_eq!(case.order(of), (base, before), "a refused order was written");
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
    let why = case.refused("manager", &case.sets(of, &case.ones(["Page", "Fee", "Docs"]), "none"));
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
        &(row("Fee", "1") + &row("Page", "1") + &row("Docs", "1").replace("| open |", "| done |")),
    );
    let of = Some(case.first.as_str());
    let before = (case.order(None), case.order(of));
    let till = format!("{}/Till", case.second);
    // A row of no plan, a finished one, another task's and a whole task; on the board a row and a task of none.
    let rows = [case.one("Menu"), case.one("Docs"), till.clone(), case.second.clone()];
    let tasks = [till, "T-0999".to_owned()];
    for (of, right, wrong) in [(of, case.one("Fee"), &rows[..]), (None, case.first.clone(), &tasks[..])] {
        let list: Vec<String> = [right].into_iter().chain(wrong.iter().cloned()).collect();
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
    let rows =
        row("Menu", "3") + &row("Fee", "1").replace("| open |", "| done |") + &row("Page", "1") + &row("Docs", "1");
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
    assert_eq!((case.order(None).1, case.rows()), (tasks.to_vec(), rows.to_vec()));

    case.co("manager", &["task", "move", &case.first, "now"]);
    assert_eq!(case.order(None).1, [case.first.clone(), case.second.clone()]);
    case.co("manager", &["task", "move", &case.first, "later"]);
    for key in [&case.first, &rows[0]] {
        case.refused("manager", &["task", "move", key, "next"]);
    }
    assert_eq!((case.order(None).1, case.rows()), (tasks.to_vec(), rows.to_vec()));
}

/// Breaks: ask a question of a whole task, from a member, from the manager or on the owner's list; or refuse it without
/// the rows it can be asked of.
#[test]
fn a_question_is_never_asked_of_a_whole_task() {
    let case = Case::new();
    let ask = |about: &str| ["ask", about, "Which colour?", "--why", "Both fit."].map(str::to_owned);
    let wait = |about: &str| {
        let words = [
            "wait",
            "add",
            "Choose a colour",
            "--task",
            about,
            "--step",
            "Building",
            "--why",
            "Both fit.",
        ];
        words.map(str::to_owned)
    };
    for (member, args) in [
        ("dev-1", ask(&case.first).to_vec()),
        ("manager", wait(&case.first).to_vec()),
    ] {
        let why = case.refused(member, &args);
        for key in ["Fee", "Page", "Docs"].map(|row| case.one(row)) {
            assert!(why.contains(&key), "{member}: {key} is not named: {why}");
        }
    }
}

/// Breaks: take an open row without points; or refuse a plan for a row that had none before and stays as it was.
#[test]
fn a_new_or_changed_row_needs_its_points_and_an_old_one_does_not() {
    let case = Case::new();
    let old = row("Fee", "") + &row("Page", "1");
    case.holds(&case.first, &old);

    let args = case.plans(&case.first, &(old.clone() + &row("Menu", "")));
    let why = case.refused("team-lead", &args);
    assert!(
        why.contains("Menu") && why.contains("points") && !why.contains("Fee"),
        "{why}"
    );
    case.co(
        "team-lead",
        &case.plans(&case.first, &(old.clone() + &row("Menu", "3"))),
    );

    let changed = old.replace("Fee: its part", "Fee: its other part") + &row("Menu", "3");
    let why = case.refused("team-lead", &case.plans(&case.first, &changed));
    assert!(why.contains("Fee") && !why.contains("Menu"), "{why}");
}
