//! test_task.py's AutoSteps cases: co takes the steps a task's events decide, a linked PR and its merge, which closes
//! the task recording who still owes a lessons row, and records what GitHub says of its PRs; test_write.py's
//! case of the lessons and the step their write takes landing in one commit. A PR is linked by its event here, as
//! `co pr link` writes it before it advances.

use std::collections::{BTreeSet, HashMap};
use std::fs;

use co_core::{Assigned, Blocker, Decision, PrLinked, Resolved, RouteName, Standing, Verdict};
use co_fixtures::pr;
use co_fixtures::tasks::{URL, verdict_of};
use co_github::PrState;
use co_review::step::Seen;
use co_review::verdict::Judgment;
use co_store::task::{Step, Tasks};

use crate::fixture::{Desk, Outcome, Tree};

/// The second PR the cases link.
const OTHER: &str = pr!(10);

/// GitHub's word on the PRs: each link's state.
fn states(states: &[(&str, &str)]) -> Seen {
    Seen {
        states: states
            .iter()
            .map(|(url, state)| ((*url).to_owned(), (*state).to_owned()))
            .collect(),
        openers: HashMap::new(),
    }
}

impl Desk {
    /// The task's steps, as `(step, note)`.
    pub(crate) fn steps(&self, task_id: &str) -> Outcome<Vec<(String, String)>> {
        let task = self.store().load(task_id)?;
        Ok(task
            .steps
            .iter()
            .map(|entry| (entry.step.name().to_owned(), entry.note.clone()))
            .collect())
    }

    /// The task's step now.
    fn step_of(&self, task_id: &str) -> Outcome<Step> {
        Ok(self.store().load(task_id)?.step())
    }

    /// A new task with a developer, and each of `agree` under its key.
    pub(crate) fn fresh(&self, agree: &[&str]) -> Outcome<String> {
        let task_id = self.open_task("Auto")?;
        for key in ["developer"].iter().chain(agree) {
            let assigned = Assigned {
                role: (*key).to_owned(),
                member: format!("local_{key}"),
                name: format!("dry-{key}"),
                repo: None,
                reviews: String::new(),
            };
            self.write_to(&task_id, "manager", assigned)?;
        }
        Ok(task_id)
    }

    /// `url` linked to `task_id` by the developer, and the steps that link decides.
    fn link(&self, task_id: &str, url: &str) -> Outcome {
        let linked = PrLinked {
            url: url.to_owned(),
            author: String::new(),
        };
        self.write_to(task_id, "developer", linked)?;
        self.co("developer").advance(task_id, &Seen::default())?;
        Ok(())
    }

    /// `key`'s `none` in the staffed task's lessons, each.
    fn none_from(&self, keys: &[&str]) -> Outcome {
        for key in keys {
            self.co(key).lessons(&self.task, "none", None, "")?;
        }
        Ok(())
    }

    /// The staffed task's `plan.md`: a header and `rows` under its rule.
    fn plan_rows(&self, header: &str, rows: &[&str]) -> Outcome {
        let rule = format!("|{}", "---|".repeat(header.matches('|').count() - 1));
        fs::write(
            self.path("plan.md"),
            format!("# Plan\n\n{header}\n{rule}\n{}\n", rows.join("\n")),
        )?;
        Ok(())
    }
}

/// test_a_linked_pr_moves_a_task_from_intake_to_execution_on_the_direct_route. Break: drop the `Routed` arm, and the
/// task stays at triage.
#[test]
fn a_linked_pr_moves_a_task_from_intake_to_execution_on_the_direct_route() -> Outcome {
    let desk = Desk::open()?;
    let task_id = desk.fresh(&[])?;
    desk.link(&task_id, OTHER)?;
    let linked = format!("auto: {OTHER} linked");
    let steps = [
        ("intake", ""),
        ("triage", linked.as_str()),
        ("execution", linked.as_str()),
    ];
    assert_eq!(
        desk.steps(&task_id)?,
        steps.map(|(step, note)| (step.to_owned(), note.to_owned()))
    );
    let route = desk.store().load(&task_id)?.route.ok_or("a route")?;
    assert_eq!((route.name, route.agree.len()), (RouteName::Direct, 0));
    Ok(())
}

/// `_decided`'s note names every PR the task links, in the order they were linked, joined by ", ". Break: join them
/// without the space, and the note reads `9,https://…/10`.
#[test]
fn a_linked_note_names_every_pr_the_task_links() -> Outcome {
    let desk = Desk::open()?;
    let task_id = desk.fresh(&[])?;
    let first = PrLinked {
        url: URL.to_owned(),
        author: String::new(),
    };
    desk.write_to(&task_id, "developer", first)?;
    desk.link(&task_id, OTHER)?;
    let steps = desk.steps(&task_id)?;
    assert_eq!(steps[1], ("triage".to_owned(), format!("auto: {URL}, {OTHER} linked")));
    Ok(())
}

/// test_a_linked_pr_waits_at_triage_for_the_routes_agreement_then_goes_on, and
/// test_a_linked_pr_leaves_a_discovery_task_at_triage. Breaks: drop the pending-agreement test, and the task goes on
/// before the auditor agrees; record a route agreement without advancing, and the task waits at triage after it.
#[test]
fn a_linked_pr_waits_at_triage_for_the_routes_agreement_and_leaves_discovery_there() -> Outcome {
    let desk = Desk::open()?;
    let task_id = desk.fresh(&["security-auditor"])?;
    desk.co("manager").step(&task_id, Step::Triage, "")?;
    desk.co("manager")
        .route(&task_id, &BTreeSet::from(["security".to_owned()]))?;
    desk.link(&task_id, OTHER)?;
    assert_eq!(desk.step_of(&task_id)?, Step::Triage);
    let agreed = desk.co("security-auditor").verdict(&Judgment {
        task_id: &task_id,
        subject: "route",
        decision: Some(Decision::Approve),
        sha: None,
        checks: &[],
        note: "",
        on_behalf: None,
        name: "",
        text: None,
        live: None,
        typed: None,
        clone: None,
    })?;
    assert_eq!(agreed.step(), Step::Execution);
    assert_eq!(desk.step_of(&task_id)?, Step::Execution);
    let discovery = desk.fresh(&[])?;
    desk.co("manager").step(&discovery, Step::Triage, "")?;
    desk.co("manager")
        .route(&discovery, &BTreeSet::from(["multi-repo".to_owned()]))?;
    desk.link(&discovery, OTHER)?;
    assert_eq!(desk.step_of(&discovery)?, Step::Triage);
    Ok(())
}

/// test_every_linked_pr_settled_and_one_merged_moves_execution_through_knowledge_to_learning, which now closes the
/// task. Break: move on once one PR merged, and the first state moves the task with PR 10 open.
#[test]
fn every_linked_pr_settled_and_one_merged_moves_execution_through_knowledge_and_learning_to_done() -> Outcome {
    let desk = Desk::open()?;
    desk.link(&desk.task, OTHER)?;
    for seen in [
        states(&[(URL, "merged"), (OTHER, "open")]),
        states(&[(URL, "closed"), (OTHER, "closed")]),
        states(&[(URL, "merged")]),
    ] {
        assert_eq!(
            desk.co("manager").advance(&desk.task, &seen)?.step(),
            Step::Execution,
            "{seen:?}"
        );
    }
    let task = desk
        .co("team-lead")
        .advance(&desk.task, &states(&[(URL, "merged"), (OTHER, "closed")]))?;
    assert_eq!(task.step(), Step::Done);
    let merged = format!("auto: {URL} merged");
    let steps = desk.steps(&desk.task)?;
    assert_eq!(
        steps[steps.len() - 3..],
        [
            ("knowledge".to_owned(), merged.clone()),
            ("learning".to_owned(), merged),
            ("done".to_owned(), "auto: the work is done".to_owned()),
        ]
    );
    Ok(())
}

/// GitHub read for a task's last open PR alone, beside the settles the task records, moves it on as a read of every
/// PR does. Break: build the reported states from the read alone, and PR 9's recorded merge holds the task at
/// execution.
#[test]
fn the_last_pr_reported_merged_moves_a_task_whose_others_it_records_settled() -> Outcome {
    let desk = Desk::open()?;
    desk.link(&desk.task, OTHER)?;
    let task = desk
        .co("manager")
        .advance(&desk.task, &states(&[(URL, "merged"), (OTHER, "open")]))?;
    assert_eq!(task.step(), Step::Execution);
    let seen = Seen::reported(&task, [(OTHER, PrState::Closed)]);
    let task = desk.co("manager").advance(&desk.task, &seen)?;
    assert_eq!(task.step(), Step::Done);
    let settled: Vec<(&str, &str)> = task
        .settled
        .iter()
        .map(|(url, settled)| (url.as_str(), settled.body.state.as_str()))
        .collect();
    assert_eq!(settled, [(URL, "merged"), (OTHER, "closed")]);
    Ok(())
}

/// test_a_merge_with_an_open_plan_row_stays_at_execution_until_the_row_closes, and
/// test_a_plan_without_a_state_column_holds_a_merge_while_a_row_has_an_owner. Break: drop the open-row test, and the
/// open release row lets the merge move the task.
#[test]
fn a_merge_with_an_open_plan_row_stays_at_execution_until_the_row_closes() -> Outcome {
    let merged = states(&[(URL, "merged")]);
    let header = "| task | owner | files it owns | state |";
    for (held, closed) in [
        (
            (
                header,
                [
                    "| A. Change | dry-developer | `build/co/` | done |",
                    "| B. Release | dry-developer | the tag | open |",
                ],
            ),
            [
                "| A. Change | dry-developer | `build/co/` | done |",
                "| B. Release | dry-developer | the tag | dropped |",
            ],
        ),
        (
            (
                "| task | owner | files it owns |",
                ["| A. Change | dry-developer | `build/co/` |", "| E. Dropped | — | — |"],
            ),
            [
                "| A. Change | dry-developer | `build/co/` | done |",
                "| E. Dropped | — | — | dropped |",
            ],
        ),
    ] {
        let desk = Desk::open()?;
        desk.plan_rows(held.0, &held.1)?;
        assert_eq!(desk.co("manager").advance(&desk.task, &merged)?.step(), Step::Execution);
        desk.plan_rows(header, &closed)?;
        assert_eq!(desk.co("manager").advance(&desk.task, &merged)?.step(), Step::Done);
    }
    Ok(())
}

/// test_a_second_sync_of_the_same_merge_writes_nothing_even_from_a_session_outside_the_task. Break: record the merge
/// again whatever the task holds, and the second pass adds an event.
#[test]
fn a_second_sync_of_the_same_merge_writes_nothing_even_from_a_session_outside_the_task() -> Outcome {
    let desk = Desk::open()?;
    let merged = states(&[(URL, "merged")]);
    desk.co("manager").advance(&desk.task, &merged)?;
    let events = desk.store().load(&desk.task)?.events.len();
    assert_eq!(desk.co("board").advance(&desk.task, &merged)?.step(), Step::Done);
    assert_eq!(desk.store().load(&desk.task)?.events.len(), events);
    Ok(())
}

/// test_a_pr_linked_after_the_merge_moves_the_task_back_until_it_merges_too: a PR linked at learning moves the task
/// back to execution. Break: drop the linked-since-step arm, and the task closes with PR 10 open.
#[test]
fn a_pr_linked_at_learning_moves_the_task_back_until_it_merges_too() -> Outcome {
    let desk = Desk::open()?;
    for step in [Step::Knowledge, Step::Learning] {
        desk.co("manager").step(&desk.task, step, "")?;
    }
    desk.link(&desk.task, OTHER)?;
    let steps = desk.steps(&desk.task)?;
    assert_eq!(
        steps.last(),
        Some(&("execution".to_owned(), format!("auto: {OTHER} linked")))
    );
    desk.co("manager")
        .advance(&desk.task, &states(&[(URL, "merged"), (OTHER, "merged")]))?;
    let merged = format!("auto: {URL}, {OTHER} merged");
    let steps = desk.steps(&desk.task)?;
    assert_eq!(
        steps[steps.len() - 3..],
        [
            ("knowledge".to_owned(), merged.clone()),
            ("learning".to_owned(), merged),
            ("done".to_owned(), "auto: the work is done".to_owned()),
        ]
    );
    Ok(())
}

/// A quiet task closes at its merge owing the manager's row alone, which the manager writes after the close,
/// as a member still adds its rows; a `changes` on its next PR makes every member owe. Break: drop the quiet-task
/// exemption from the close's record, and the quiet close names every member.
#[test]
fn a_quiet_task_closes_at_its_merge_owing_the_managers_row_and_one_sent_back_makes_every_member_owe() -> Outcome {
    for sent_back in [false, true] {
        let desk = Desk::open()?;
        desk.co("developer")
            .lessons(&desk.task, "late | Audit. | link", None, "")?;
        desk.link(&desk.task, OTHER)?;
        if sent_back {
            let changes = Verdict {
                subject: OTHER.to_owned(),
                ..verdict_of("architect", Decision::Changes)
            };
            desk.write_as("architect", changes)?;
        }
        let one = states(&[(URL, "merged"), (OTHER, "open")]);
        assert_eq!(desk.co("manager").advance(&desk.task, &one)?.step(), Step::Execution);
        let both = states(&[(URL, "merged"), (OTHER, "merged")]);
        let task = desk.co("manager").advance(&desk.task, &both)?;
        let owed: &[&str] = match sent_back {
            false => &["manager"],
            true => &["manager", "peer", "team-lead", "security-auditor", "architect"],
        };
        let owed: Vec<String> = owed.iter().map(|key| format!("local_{key}")).collect();
        assert_eq!(
            (task.step(), task.lessons_owed),
            (Step::Done, Some(owed)),
            "{sent_back}"
        );
    }
    let desk = Desk::open()?;
    desk.co("manager").advance(&desk.task, &states(&[(URL, "merged")]))?;
    desk.none_from(&["manager"])?;
    desk.co("peer").lessons(&desk.task, "soon | Ask. | link", None, "")?;
    let members: Vec<String> = desk.rows().into_iter().map(|row| row.member).collect();
    assert_eq!(members, ["manager", "dry-peer"]);
    assert_eq!(desk.step_of(&desk.task)?, Step::Done);
    Ok(())
}

/// test_a_standing_team_lead_owes_no_lessons: a close at learning records each member still owing a row, a standing
/// team lead assigned to merge never. Break: count a standing member as owing, and the record names the team lead.
#[test]
fn a_close_records_the_members_still_owing_and_a_standing_team_lead_owes_none() -> Outcome {
    for standing in [false, true] {
        let desk = Desk::open()?;
        if standing {
            desk.hire("team-lead", "team-lead", "claude")?;
        }
        desk.write_as("architect", verdict_of("architect", Decision::Changes))?;
        desk.none_from(&["manager", "developer", "peer", "security-auditor"])?;
        for step in [Step::Knowledge, Step::Learning] {
            desk.co("manager").step(&desk.task, step, "")?;
        }
        let owed: &[&str] = match standing {
            false => &["local_team-lead", "local_architect"],
            true => &["local_architect"],
        };
        let task = desk.co("manager").advance(&desk.task, &Seen::default())?;
        assert_eq!(
            (task.step(), task.lessons_owed),
            (Step::Done, Some(owed.iter().map(|o| (*o).to_owned()).collect()))
        );
        let steps = desk.steps(&desk.task)?;
        assert_eq!(
            steps.last(),
            Some(&("done".to_owned(), "auto: the work is done".to_owned()))
        );
    }
    Ok(())
}

/// test_a_merged_task_waits_at_learning_for_lessons_and_an_open_blocker. Break: drop the open-blocker test, and the
/// merge closes the task past the open B1.
#[test]
fn a_merged_task_waits_at_learning_for_an_open_blocker() -> Outcome {
    let desk = Desk::open()?;
    desk.none_from(&[
        "manager",
        "developer",
        "peer",
        "team-lead",
        "security-auditor",
        "architect",
    ])?;
    let blocker = Blocker {
        id: "B1".to_owned(),
        role: "developer".to_owned(),
        what: "Which lock?".to_owned(),
        to: "manager".to_owned(),
        options: Vec::new(),
        recommend: String::new(),
    };
    desk.write_as("developer", blocker)?;
    let task = desk.co("manager").advance(&desk.task, &states(&[(URL, "merged")]))?;
    assert_eq!(task.step(), Step::Learning);
    let resolved = Resolved {
        blocker: "B1".to_owned(),
        decision: "none needed".to_owned(),
    };
    desk.write_as("manager", resolved)?;
    assert_eq!(
        desk.co("manager").advance(&desk.task, &Seen::default())?.step(),
        Step::Done
    );
    Ok(())
}

/// test_a_standing_task_stays_at_execution_with_every_pr_merged_and_its_lessons_in. Break: drop the standing arm,
/// and the merge walks the task to learning.
#[test]
fn a_standing_task_stays_at_execution_with_every_pr_merged_and_its_lessons_in() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("team-lead", Standing {})?;
    desk.none_from(&["manager"])?;
    let task = desk.co("manager").advance(&desk.task, &states(&[(URL, "merged")]))?;
    let settled: Vec<&str> = task.settled.keys().map(String::as_str).collect();
    assert_eq!(
        (task.step(), task.standing, settled),
        (Step::Execution, true, vec![URL])
    );
    assert!(desk.file("status.md").contains("- **Standing**: yes"));
    let closed = desk
        .co("manager")
        .step(&desk.task, Step::Done, "finished: the alerts are retired")?;
    assert_eq!(closed.step(), Step::Done);
    Ok(())
}

/// test_the_watcher_settles_one_of_a_tasks_prs_and_a_reopened_one_counts_again: a closed PR is recorded settled, and
/// once open again on GitHub, reopened. Break: drop the reopen test, and PR 9 stays settled when it opens again.
#[test]
fn a_settled_pr_open_again_counts_again() -> Outcome {
    let desk = Desk::open()?;
    desk.link(&desk.task, OTHER)?;
    for (state, settled) in [("closed", vec![URL]), ("open", vec![])] {
        let task = desk
            .co("manager")
            .advance(&desk.task, &states(&[(URL, state), (OTHER, "open")]))?;
        assert_eq!(
            task.settled.keys().map(String::as_str).collect::<Vec<_>>(),
            settled,
            "{state}"
        );
    }
    Ok(())
}

/// test_gate.py's sync cases of an outside opener: the login of an open PR's opener outside the company is recorded
/// once, and none for a PR merged or closed, or for an empty login, which `_decided`'s truth test reads as none. Break:
/// drop the settled test of the opener arm, and the merged PR 10 records its opener; drop the empty-login test, and
/// `""` is recorded as PR 10's opener.
#[test]
fn an_open_prs_outside_opener_is_recorded_once_and_a_settled_ones_never() -> Outcome {
    let desk = Desk::open()?;
    desk.link(&desk.task, OTHER)?;
    for (state, login) in [("merged", "Bo"), ("closed", "Bo"), ("open", "")] {
        let seen = Seen {
            openers: HashMap::from([(OTHER.to_owned(), login.to_owned())]),
            ..states(&[(URL, "open"), (OTHER, state)])
        };
        let probe = Desk::open()?;
        probe.link(&probe.task, OTHER)?;
        assert!(
            probe.co("manager").advance(&probe.task, &seen)?.outside.is_empty(),
            "{state} {login:?}"
        );
    }
    let seen = Seen {
        openers: HashMap::from([(OTHER.to_owned(), "Bo".to_owned())]),
        ..states(&[(URL, "open"), (OTHER, "open")])
    };
    let task = desk.co("manager").advance(&desk.task, &seen)?;
    let outside: Vec<(&str, &str)> = task
        .outside
        .iter()
        .map(|(url, who)| (url.as_str(), who.as_str()))
        .collect();
    assert_eq!(outside, [(OTHER, "Bo")]);
    let events = task.events.len();
    assert_eq!(desk.co("manager").advance(&desk.task, &seen)?.events.len(), events);
    Ok(())
}

/// test_write.py's test_lessons_and_the_step_they_decide_are_one_commit: a lessons write at learning and the close its
/// advance takes land in one commit. Break: advance in a write of its own after the rows, and they land in two.
#[test]
fn lessons_and_the_step_they_decide_are_one_commit() -> Outcome {
    let desk = Desk::committed()?;
    desk.co("manager").step(&desk.task, Step::Triage, "")?;
    desk.co("manager").route(&desk.task, &BTreeSet::new())?;
    for step in [Step::Execution, Step::Knowledge, Step::Learning] {
        desk.co("manager").step(&desk.task, step, "")?;
    }
    let root = desk.store().root().to_owned();
    let before = root.git(&["rev-list", "--count", "HEAD"])?;
    desk.co("manager")
        .lessons(&desk.task, "late | Audit. | link\n", None, "")?;
    assert_eq!(desk.step_of(&desk.task)?, Step::Done);
    let after = root.git(&["rev-list", "--count", "HEAD"])?;
    assert_eq!(after.parse::<usize>()?, before.parse::<usize>()? + 1);
    let subject = root.git(&["log", "-1", "--format=%s"])?;
    assert_eq!(subject, format!("{0}: lessons; {0}: step", desk.task));
    Ok(())
}
