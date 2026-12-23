//! What a member is shown of the owner's decisions: in its brief, in a changed row's message, on the task's page and as
//! the board's count.

use std::collections::BTreeMap;
use std::fs;

use co_core::company::OWNER;
use co_fixtures::logs::Warnings;
use co_fixtures::tasks::REPO;
use co_ledger::decisions::{PAGE, WORDS_DECIDE};
use co_review::decided::holding_counts;
use co_review::plan::HandFile;
use co_store::task::{Step, Tasks};

use crate::fixture::{Desk, Outcome};

const PLAN: &str = "| task | owner | state |\n|---|---|---|\n| A. the lock | dry-developer | open |\n\
| B. the door | dry-peer | open |\n";
const ROW_A: &str = "| A. the lock | dry-developer | open |";

impl Desk {
    /// Records a decision per `(id, settles, reach)`, a reach as the log writes it and none for one nobody sorted; the
    /// owner's words of each are `words of <id>`.
    fn decided(&self, decisions: &[(&str, &str, Option<&str>)]) -> Outcome {
        let folder = self.store().root().join("decisions");
        fs::create_dir_all(&folder)?;
        let lines = decisions.iter().map(|(id, settles, reach)| {
            let reach = reach.map_or_else(String::new, |reach| format!(r#", "reach": {reach}"#));
            format!(
                r#"{{"v": 1, "kind": "added", "id": "{id}", "at": "2026-12-01T10:00:00+00:00", "said": "2026-12-01", "words": "words of {id}", "settles": "{settles}", "task": "{task}", "source": ".tasks/{task}/intake.md:1", "supersedes": ""{reach}}}
"#,
                task = self.task,
            )
        });
        fs::write(folder.join("events.jsonl"), lines.collect::<String>())?;
        Ok(())
    }

    /// The staffed task with its plan of two rows, a decision for each, one for the whole task, one for its
    /// repository, one for the company and one nobody sorted.
    fn with_decisions() -> Outcome<Desk> {
        let desk = Desk::open()?;
        fs::write(desk.path("plan.md"), PLAN)?;
        let task = &desk.task;
        let of = |rows: &str, ends: &str| {
            format!(r#"{{"level": {{"task": {{"task": "{task}", "rows": [{rows}]}}}}, "ends": "{ends}"}}"#)
        };
        desk.decided(&[
            ("P-0001", "the lock is brass", Some(&of(r#""A""#, "rows"))),
            ("P-0002", "the door is open", Some(&of(r#""B""#, "rows"))),
            ("P-0003", "no key leaves the shop", Some(&of("", "task"))),
            (
                "P-0004",
                "a tag before each release",
                Some(&format!(
                    r#"{{"level": {{"repository": "{REPO}"}}, "ends": "replaced"}}"#
                )),
            ),
            (
                "P-0005",
                "nobody works on Sunday",
                Some(r#"{"level": "company", "ends": "replaced"}"#),
            ),
            ("P-0006", "the shop is blue", None),
        ])?;
        Ok(desk)
    }
}

/// Breaks: give a brief every decision of the task, and the other row's is in it; print the owner's words, and they
/// are; or drop the counts, and a member hears of no wider one.
#[test]
fn a_brief_holds_the_rows_and_the_tasks_decisions_and_counts_the_rest() -> Outcome {
    let desk = Desk::with_decisions()?;
    let task = &desk.task;
    let brief = desk.co("manager").brief(task, "local_developer", None)?;
    let shown = format!(
        "{ROW_A}\n{OWNER}'s decisions that hold for your part. {words}\n\
         - P-0001 2026-12-01: the lock is brass (row A; until its rows are done)\n\
         - P-0003 2026-12-01: no key leaves the shop (whole task; until the task closes)\n\
         More of {OWNER}'s decisions: 1 for other rows (`co decision list {task}`), 1 for {REPO} \
         (`co decision list --for {REPO}`), 1 for the company (`co decision list --for company`), 1 not sorted yet \
         (`co recall` finds them).\nAnswer in a line",
        words = *WORDS_DECIDE
    );
    assert!(brief.contains(&shown), "{brief}");
    assert!(!brief.contains("words of"), "{brief}");
    Ok(())
}

/// Break: name the whole task's decisions with a changed row, and P-0003 is there.
#[test]
fn a_changed_row_comes_with_its_own_decisions_alone() -> Outcome {
    let desk = Desk::with_decisions()?;
    let co = desk.co("manager");
    let task = co.store.load(&desk.task)?;
    let told = co.rows_changed(&task, &[ROW_A.to_owned()])?;
    let own = format!(
        "{ROW_A}\n{OWNER}'s decisions that hold for them. {words}\n\
         - P-0001 2026-12-01: the lock is brass (row A; until its rows are done)\n",
        words = *WORDS_DECIDE
    );
    assert!(told.ends_with(&own), "{told}");
    desk.decided(&[])?;
    assert!(
        co.rows_changed(&task, &[ROW_A.to_owned()])?
            .ends_with(&format!("{ROW_A}\n"))
    );
    Ok(())
}

/// Breaks: print the page before the plan is written, and P-0001 still holds on it; or leave the print out of the
/// close, and P-0003 does.
#[test]
fn the_page_moves_a_decision_to_over_as_its_row_and_its_task_close() -> Outcome {
    let desk = Desk::with_decisions()?;
    let over = |page: &str| -> Vec<String> {
        let part = page.split_once("## Over").map_or("", |(_, part)| part);
        let ids = part.lines().filter_map(|line| line.strip_prefix("- "));
        ids.filter_map(|line| Some(line.split_once(' ')?.0.to_owned()))
            .collect()
    };
    let co = desk.co("manager");
    let done = PLAN.replace("| dry-developer | open |", "| dry-developer | done |");
    co.plan(&desk.rewrite(HandFile::Plan, &done, Some(PLAN)))?;
    assert_eq!(over(&desk.file(PAGE.name())), ["P-0001"]);
    let counts = || Ok::<_, Box<dyn std::error::Error>>(holding_counts(desk.store(), &co.build.projects()?)?);
    assert_eq!(counts()?, BTreeMap::from([(desk.task.clone(), 2)]));
    desk.co("manager").step(&desk.task, Step::Done, "stopped: dry run")?;
    assert_eq!(over(&desk.file(PAGE.name())), ["P-0001", "P-0002", "P-0003"]);
    assert_eq!(counts()?, BTreeMap::new());
    Ok(())
}

/// Break: hold an end against the machine's day, and the one that ends on the store's day is over too.
#[test]
fn a_decision_ends_by_the_day_the_store_tells() -> Outcome {
    let desk = Desk::open()?;
    let until = |day: &str| {
        format!(
            r#"{{"level": {{"task": {{"task": "{}", "rows": []}}}}, "ends": {{"on": "{day}"}}}}"#,
            desk.task
        )
    };
    desk.decided(&[
        ("P-0001", "the lock is brass", Some(&until("2026-12-16"))),
        ("P-0002", "the door is open", Some(&until("2026-12-17"))),
    ])?;
    let projects = desk.co("manager").build.projects()?;
    assert_eq!(
        holding_counts(desk.store(), &projects)?,
        BTreeMap::from([(desk.task.clone(), 1)])
    );
    Ok(())
}

/// Break: let the log's error through, and one damaged line refuses every plan write and every brief.
#[test]
fn a_log_that_does_not_read_stops_no_plan_write_and_no_brief() -> Outcome {
    let desk = Desk::with_decisions()?;
    let co = desk.co("manager");
    let done = PLAN.replace("| dry-developer | open |", "| dry-developer | done |");
    co.plan(&desk.rewrite(HandFile::Plan, &done, Some(PLAN)))?;
    let page = desk.file(PAGE.name());
    fs::write(desk.store().root().join("decisions/events.jsonl"), "{\"v\": 2}\n")?;
    let (wrote, said) = Warnings::during(|| co.plan(&desk.rewrite(HandFile::Plan, PLAN, Some(&done))));
    wrote?;
    assert!(said.contains("the decision log does not read"), "{said}");
    assert_eq!((desk.file("plan.md").as_str(), desk.file(PAGE.name())), (PLAN, page));
    let brief = co.brief(&desk.task, "local_developer", None)?;
    let left_out = format!("{OWNER}'s decisions are not listed here: their log does not read now.\nAnswer in a line");
    assert!(brief.contains(&left_out), "{brief}");
    let task = co.store.load(&desk.task)?;
    assert!(
        co.rows_changed(&task, &[ROW_A.to_owned()])?
            .ends_with(&format!("{ROW_A}\n"))
    );
    Ok(())
}

/// Break: list the whole task's decisions however many they are, and a member's hook hands on only the brief's start.
#[test]
fn a_brief_counts_the_whole_tasks_decisions_that_do_not_fit() -> Outcome {
    let desk = Desk::with_decisions()?;
    let task = &desk.task;
    let settles = "a".repeat(200);
    let of = |rows: &str| format!(r#"{{"level": {{"task": {{"task": "{task}", "rows": [{rows}]}}}}, "ends": "task"}}"#);
    let whole = of("");
    let ids: Vec<String> = (2..=41).map(|n| format!("P-{n:04}")).collect();
    let row = of(r#""A""#);
    let mut decisions = vec![("P-0001", "the lock is brass", Some(row.as_str()))];
    decisions.extend(
        ids.iter()
            .map(|id| (id.as_str(), settles.as_str(), Some(whole.as_str()))),
    );
    desk.decided(&decisions)?;
    let brief = desk.co("manager").brief(task, "local_developer", None)?;
    let shown = format!(
        "- P-0001 2026-12-01: the lock is brass (row A; until the task closes)\n\
         More of {OWNER}'s decisions: 40 for the whole task (`co decision list {task}`).\nAnswer in a line"
    );
    assert!(brief.contains(&shown), "{brief}");
    Ok(())
}
