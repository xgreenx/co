//! What a member is shown of the owner's decisions: in its brief, on the task's page and as the board's count.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    path::Path,
};

use co_core::{
    PrSettled,
    PrState,
    company::OWNER,
};
use co_fixtures::{
    github::FakeGitHub,
    logs::Warnings,
    pr,
    tasks::{
        REPO,
        pull,
    },
};
use co_ledger::{
    Projects,
    decisions::{
        Decision,
        Ends,
        Level,
        PAGE,
        Reach,
    },
};
use co_review::{
    decided::Holdings as _,
    finish::{
        Done,
        How,
        Proof,
    },
    plan::HandFile,
};
use co_store::{
    log::LogRow as _,
    task::Step,
};

use crate::fixture::{
    Desk,
    Outcome,
};

const PLAN: &str = "| task | owner | state |\n|---|---|---|\n| A. the lock | dry-developer | open |\n\
| B. the door | dry-peer | open |\n";
const ROW_A: &str = "| A. the lock | dry-developer | open |";

/// A store's folder, for the owner's decisions in it.
pub(crate) trait Decided {
    /// Records a decision of `task` per `(id, settles, reach)`, no reach for one nobody sorted; the owner's words of each
    /// are `words of <id>`.
    fn decide(&self, task: &str, decisions: &[(&str, &str, Option<Reach>)]) -> Outcome;
}

impl Decided for Path {
    fn decide(&self, task: &str, decisions: &[(&str, &str, Option<Reach>)]) -> Outcome {
        let folder = self.join("decisions");
        fs::create_dir_all(&folder)?;
        let mut lines = String::new();
        for (id, settles, reach) in decisions {
            let decision = Decision {
                id: id.parse()?,
                at: "2026-12-01T10:00:00+00:00".parse()?,
                said: "2026-12-01".parse()?,
                words: format!("words of {id}"),
                settles: (*settles).to_owned(),
                task: Some(task.to_owned()),
                source: format!(".tasks/{task}/intake.md:1").parse()?,
                supersedes: None,
                owes_word: false,
                reach: reach.clone(),
                keeps: None,
                wanted: None,
                parts: BTreeMap::new(),
                named: Vec::new(),
                word: None,
                message: None,
                question: None,
                by: None,
                asked: None,
            };
            lines += &(decision.log_line().line()? + "\n");
        }
        fs::write(folder.join("events.jsonl"), lines)?;
        Ok(())
    }
}

impl Desk {
    /// Records decisions of its task, as [`Decided::decide`] takes them.
    fn decided(&self, decisions: &[(&str, &str, Option<Reach>)]) -> Outcome {
        self.store().root().decide(&self.task, decisions)
    }

    /// The reach of a decision for `rows` of the task, or all of it for none, until `ends`.
    fn reach(&self, rows: &[&str], ends: Ends) -> Outcome<Reach> {
        let level = Level::Task {
            task: self.task.parse()?,
            rows: rows
                .iter()
                .map(|row| row.parse())
                .collect::<Result<_, _>>()?,
        };
        Ok(Reach::of(level, ends)?)
    }

    /// The staffed task with its plan of two rows, a decision for each, one for the whole task, one for its
    /// repository, one for the company and one nobody sorted.
    fn with_decisions() -> Outcome<Desk> {
        let desk = Desk::open()?;
        fs::write(desk.path("plan.md"), PLAN)?;
        desk.decided(&[
            (
                "P-0001",
                "the lock is brass",
                Some(desk.reach(&["A"], Ends::Rows)?),
            ),
            (
                "P-0002",
                "the door is open",
                Some(desk.reach(&["B"], Ends::Rows)?),
            ),
            (
                "P-0003",
                "no key leaves the shop",
                Some(desk.reach(&[], Ends::Task)?),
            ),
            (
                "P-0004",
                "a tag before each release",
                Some(Reach::of(Level::Repository(REPO.parse()?), Ends::Replaced)?),
            ),
            (
                "P-0005",
                "nobody works on Sunday",
                Some(Reach::of(Level::Company, Ends::Replaced)?),
            ),
            ("P-0006", "the shop is blue", None),
        ])?;
        Ok(desk)
    }
}

/// A brief says that the decisions for the member's rows come with its next turn, and counts the wider ones. Break: drop
/// the counts, and a member hears of no wider one.
#[test]
fn a_brief_counts_the_wider_decisions() -> Outcome {
    let desk = Desk::with_decisions()?;
    let brief = desk
        .co("manager")
        .brief(desk.id(), "local_developer", None)?
        .text;
    let shown = format!(
        "{ROW_A}\n{OWNER}'s decisions for your open rows come with your next turn. Beside them: 1 for {REPO} \
         (`co decision list --for {REPO}`), 1 for the company (`co decision list --for company`), 1 not sorted yet \
         (`co recall` finds them).\n`co` tells you once"
    );
    assert!(brief.contains(&shown), "{brief}");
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
    let mut co = desk.co("manager");
    let (url, state) = (pull(pr!(9)), PrState::Merged);
    desk.write_as(
        "manager",
        PrSettled {
            url: url.into(),
            state,
        },
    )?;
    let left = [Proof::Link(pr!(9).to_owned())];
    let seen = "the page on the installed program: it opens".parse()?;
    let parts = ["1=done".parse()?];
    co.finish(
        desk.id(),
        "A",
        How::Done(Done {
            results: &left,
            seen: Some(&seen),
            parts: &parts,
            ..Done::default()
        }),
        None::<&FakeGitHub>,
    )?;
    assert_eq!(over(&desk.file(PAGE.name())), ["P-0001"]);
    let counts = || {
        Ok::<_, Box<dyn Error>>(desk.store().holding_counts(&Projects::of(co.build)?)?)
    };
    assert_eq!(counts()?, BTreeMap::from([(desk.task.clone(), 2)]));
    desk.co("manager")
        .step(&desk.task, Step::Done, "stopped: dry run")?;
    assert_eq!(
        over(&desk.file(PAGE.name())),
        ["P-0001", "P-0002", "P-0003"]
    );
    assert_eq!(counts()?, BTreeMap::new());
    Ok(())
}

/// Break: hold an end against the machine's day, and the one that ends on the store's day is over too.
#[test]
fn a_decision_ends_by_the_day_the_store_tells() -> Outcome {
    let desk = Desk::open()?;
    let until = |day: &str| desk.reach(&[], Ends::On(day.parse()?));
    desk.decided(&[
        ("P-0001", "the lock is brass", Some(until("2026-12-16")?)),
        ("P-0002", "the door is open", Some(until("2026-12-17")?)),
    ])?;
    let projects = Projects::of(desk.co("manager").build)?;
    assert_eq!(
        desk.store().holding_counts(&projects)?,
        BTreeMap::from([(desk.task.clone(), 1)])
    );
    Ok(())
}

/// Break: let the log's error through, and one damaged line refuses every plan write and every brief.
#[test]
fn a_log_that_does_not_read_stops_no_plan_write_and_no_brief() -> Outcome {
    let desk = Desk::with_decisions()?;
    let mut co = desk.co("manager");
    let dropped = PLAN.replace("| dry-developer | open |", "| dry-developer | dropped |");
    co.plan(&desk.rewrite(HandFile::Plan, &dropped, Some(PLAN)))?;
    let page = desk.file(PAGE.name());
    fs::write(
        desk.store().root().join("decisions/events.jsonl"),
        "{\"v\": 2}\n",
    )?;
    let (wrote, said) =
        Warnings::during(|| co.plan(&desk.rewrite(HandFile::Plan, PLAN, Some(&dropped))));
    wrote?;
    assert!(said.contains("the decision log does not read"), "{said}");
    assert_eq!(
        (desk.file("plan.md").as_str(), desk.file(PAGE.name())),
        (PLAN, page)
    );
    let brief = co.brief(desk.id(), "local_developer", None)?.text;
    let left_out = format!(
        "{OWNER}'s decisions are not counted here: their log does not read now.\n`co` tells you once"
    );
    assert!(brief.contains(&left_out), "{brief}");
    Ok(())
}
