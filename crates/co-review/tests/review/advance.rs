//! co takes the steps a task's events decide, a linked PR and its merge, which closes
//! the task recording who has not said what it learned, and records what GitHub says of its PRs. A PR is linked by its event here, as
//! `co pr link` writes it before it advances.

use std::{
    collections::BTreeSet,
    error::Error,
    fs,
};

use co_core::{
    Assigned,
    Blocker,
    ChangeName,
    Decision,
    Learned,
    LearnedOwed,
    OwedEnd,
    OwedEnded,
    PrCoworkers,
    PrJoined,
    PrLinked,
    PrState,
    PullRequestRef,
    Resolved,
    RouteName,
    Standing,
    Verdict,
};
use co_fixtures::{
    pr,
    tasks::{
        HEAD,
        URL,
        commit_id,
        found,
        numbered,
        pull,
        subject,
        verdict_of,
    },
};
use co_review::{
    step::Seen,
    verdict::Judgment,
};
use co_store::task::{
    Step,
    Task,
    Tasks,
};

use crate::fixture::{
    Desk,
    Outcome,
    question,
    unanswered,
};

/// The second PR the cases link.
const OTHER: &str = pr!(10);

/// GitHub's word on the PRs: each link's state.
fn states(states: &[(&str, PrState)]) -> Seen {
    let states: Vec<(PullRequestRef, PrState)> = states
        .iter()
        .map(|(url, state)| (pull(url), *state))
        .collect();
    Seen::reported(
        &Task::default(),
        states.iter().map(|(pr, state)| (pr, *state)),
    )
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
            url: pull(url).into(),
            author: String::new(),
        };
        self.write_to(task_id, "developer", linked)?;
        self.co("developer").advance(task_id, &Seen::default())?;
        Ok(())
    }

    /// `nothing` learned on the staffed task from each of `keys`.
    fn nothing_from(&self, keys: &[&str]) -> Outcome {
        for key in keys {
            self.co(key).learned(&self.task, Learned { note: None })?;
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

/// A linked pr moves a task from intake to execution on the direct route. Break: drop the `Routed` arm, and the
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

/// Breaks: close the task of a coworker's request at its merge or its close, before its review is over; leave it open for ever after a
/// close; write either end twice; end the review over what came since it was looked at; or keep it going once the request
/// opened again.
#[test]
fn a_coworkers_task_waits_for_the_end_of_the_review_and_not_of_the_request() -> Outcome {
    for state in [PrState::Merged, PrState::Closed] {
        let desk = Desk::open()?;
        let task_id = desk.fresh(&[])?;
        let theirs = PrLinked {
            url: pull(OTHER).into(),
            author: "ada".to_owned(),
        };
        desk.write_to(&task_id, "developer", theirs)?;
        desk.write_to(&task_id, "developer", PrCoworkers { url: pull(OTHER) })?;
        let load = || desk.store().load(&task_id);
        let shows = |state: PrState| -> Outcome<Task> {
            let seen = Seen::reported(&load()?, [(&pull(OTHER), state)]);
            let seen = seen.at(&pull(OTHER), &commit_id(HEAD));
            Ok(desk.co("developer").advance(&task_id, &seen)?)
        };
        let task = shows(state)?;
        assert_eq!(task.recorded_state(&pull(OTHER)), state);
        assert_eq!(task.goes_on(&pull(OTHER)), Some(&commit_id(HEAD)));
        assert_eq!(task.step(), Step::Execution, "{state}");
        assert_eq!(shows(state)?.events.len(), task.events.len());

        let changes = Verdict {
            subject: subject(OTHER).into(),
            findings: vec![found()],
            ..verdict_of("developer", Decision::Changes)
        };
        desk.write_to(&task_id, "developer", changes)?;
        desk.co("developer").ends_review(&task, &pull(OTHER))?;
        assert!(load()?.goes_on(&pull(OTHER)).is_some(), "it came since");

        assert!(shows(PrState::Open)?.goes_on(&pull(OTHER)).is_none());
        let again = shows(state)?;
        desk.co("developer").ends_review(&again, &pull(OTHER))?;
        let over = load()?;
        assert!(over.goes_on(&pull(OTHER)).is_none());
        assert_eq!(over.recorded_state(&pull(OTHER)), state);
        assert_ne!(over.step(), Step::Execution, "{state}");
        assert_eq!(shows(state)?.events.len(), over.events.len());
    }
    Ok(())
}

/// The note names every PR the task links, in the order they were linked, joined by ", ". Break: join them
/// without the space, and the note reads `9,https://…/10`.
#[test]
fn a_linked_note_names_every_pr_the_task_links() -> Outcome {
    let desk = Desk::open()?;
    let task_id = desk.fresh(&[])?;
    let first = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    desk.write_to(&task_id, "developer", first)?;
    desk.link(&task_id, OTHER)?;
    let steps = desk.steps(&task_id)?;
    assert_eq!(
        steps[1],
        ("triage".to_owned(), format!("auto: {URL}, {OTHER} linked"))
    );
    Ok(())
}

/// A linked pr waits at triage for the routes agreement then goes on, and
/// A linked pr leaves a discovery task at triage. Breaks: drop the pending-agreement test, and the task goes on
/// before the auditor agrees; record a route agreement without advancing, and the task waits at triage after it.
#[test]
fn a_linked_pr_waits_at_triage_for_the_routes_agreement_and_leaves_discovery_there()
-> Outcome {
    let desk = Desk::open()?;
    let task_id = desk.fresh(&["security-auditor"])?;
    desk.co("manager").step(&task_id, Step::Triage, "")?;
    desk.co("manager")
        .route(&task_id, &BTreeSet::from(["security".to_owned()]))?;
    desk.link(&task_id, OTHER)?;
    assert_eq!(desk.step_of(&task_id)?, Step::Triage);
    let agreed = desk.co("security-auditor").verdict(&Judgment {
        task_id: &task_id,
        subject: &subject("route"),
        decision: Some(Decision::Approve),
        sha: None,
        checks: &[],
        note: "",
        on_behalf: None,
        name: "",
        text: None,
        live: None,
        typed: None,
        words: &[],
        judged: &[],
        answers: &[],
        clone: None,
        taken: None,
        rounds: &[],
        reading: &[],
        tasks: None,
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

/// Every linked pr settled and one merged moves execution through knowledge to learning, which now closes the
/// task. Break: move on once one PR merged, and the first state moves the task with PR 10 open.
#[test]
fn every_linked_pr_settled_and_one_merged_moves_execution_through_knowledge_and_learning_to_done()
-> Outcome {
    let desk = Desk::open()?;
    desk.link(&desk.task, OTHER)?;
    for seen in [
        states(&[(URL, PrState::Merged), (OTHER, PrState::Open)]),
        states(&[(URL, PrState::Closed), (OTHER, PrState::Closed)]),
        states(&[(URL, PrState::Merged)]),
    ] {
        assert_eq!(
            desk.co("manager").advance(&desk.task, &seen)?.step(),
            Step::Execution,
            "{seen:?}"
        );
    }
    let task = desk.co("team-lead").advance(
        &desk.task,
        &states(&[(URL, PrState::Merged), (OTHER, PrState::Closed)]),
    )?;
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
    let task = desk.co("manager").advance(
        &desk.task,
        &states(&[(URL, PrState::Merged), (OTHER, PrState::Open)]),
    )?;
    assert_eq!(task.step(), Step::Execution);
    let seen = Seen::reported(&task, [(&pull(OTHER), PrState::Closed)]);
    let task = desk.co("manager").advance(&desk.task, &seen)?;
    assert_eq!(task.step(), Step::Done);
    let settled: Vec<(PullRequestRef, PrState)> = task
        .settled
        .iter()
        .filter_map(|(name, settled)| {
            Some((name.pull_request()?.clone(), settled.body.state))
        })
        .collect();
    assert_eq!(
        settled,
        [(pull(URL), PrState::Merged), (pull(OTHER), PrState::Closed)]
    );
    Ok(())
}

/// A merge with an open plan row stays at execution until the row closes, and
/// A plan without a state column holds a merge while a row has an owner. Breaks: drop the open-row test, and the
/// open release row lets the merge move the task; or take a row for open that is dropped with a note behind it.
#[test]
fn a_merge_with_an_open_plan_row_stays_at_execution_until_the_row_closes() -> Outcome {
    let merged = states(&[(URL, PrState::Merged)]);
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
                "| B. Release | dry-developer | the tag | dropped (it moved) |",
            ],
        ),
        (
            (
                "| task | owner | files it owns |",
                [
                    "| A. Change | dry-developer | `build/co/` |",
                    "| E. Dropped | — | — |",
                ],
            ),
            [
                "| A. Change | dry-developer | `build/co/` | done |",
                "| E. Dropped | — | — | dropped |",
            ],
        ),
    ] {
        let desk = Desk::open()?;
        desk.plan_rows(held.0, &held.1)?;
        assert_eq!(
            desk.co("manager").advance(&desk.task, &merged)?.step(),
            Step::Execution
        );
        desk.plan_rows(header, &closed)?;
        assert_eq!(
            desk.co("manager").advance(&desk.task, &merged)?.step(),
            Step::Done
        );
    }
    Ok(())
}

/// Breaks: look at the linked PRs alone, and the task closes while its row's change waits in another's request; or record
/// the merge of that one nowhere.
#[test]
fn a_task_stays_open_until_the_request_its_row_joined_merged_too() -> Outcome {
    let desk = Desk::open()?;
    let joined = PrJoined {
        url: pull(OTHER).into(),
        rows: vec!["A".to_owned()],
    };
    desk.write_as("developer", joined)?;
    let own = states(&[(URL, PrState::Merged)]);
    let task = desk.co("manager").advance(&desk.task, &own)?;
    assert_eq!(task.step(), Step::Execution);
    let task = desk.store().load(&desk.task)?;
    let seen = Seen::reported(&task, [(&pull(OTHER), PrState::Merged)]);
    let task = desk.co("manager").advance(&desk.task, &seen)?;
    assert_eq!(task.step(), Step::Done);
    assert!(task.merged(&pull(OTHER)));
    Ok(())
}

/// A second sync of the same merge writes nothing even from a session outside the task. Break: record the merge
/// again whatever the task holds, and the second pass adds an event.
#[test]
fn a_second_sync_of_the_same_merge_writes_nothing_even_from_a_session_outside_the_task()
-> Outcome {
    let desk = Desk::open()?;
    let merged = states(&[(URL, PrState::Merged)]);
    desk.co("manager").advance(&desk.task, &merged)?;
    let events = desk.store().load(&desk.task)?.events.len();
    assert_eq!(
        desk.co("board").advance(&desk.task, &merged)?.step(),
        Step::Done
    );
    assert_eq!(desk.store().load(&desk.task)?.events.len(), events);
    Ok(())
}

/// A PR linked at learning moves the task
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
    desk.co("manager").advance(
        &desk.task,
        &states(&[(URL, PrState::Merged), (OTHER, PrState::Merged)]),
    )?;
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

/// A quiet task closes at its merge owing the manager's answer alone, which the manager gives after the close; a `changes` on its next PR makes every member owe. Break: drop the quiet-task
/// exemption from the close's record, and the quiet close names every member.
#[test]
fn a_quiet_task_closes_at_its_merge_owing_the_managers_answer_and_one_sent_back_makes_every_member_owe()
-> Outcome {
    for sent_back in [false, true] {
        let desk = Desk::open()?;
        desk.nothing_from(&["developer"])?;
        desk.link(&desk.task, OTHER)?;
        if sent_back {
            let changes = Verdict {
                subject: subject(OTHER).into(),
                ..verdict_of("architect", Decision::Changes)
            };
            desk.write_as("architect", changes)?;
        }
        let one = states(&[(URL, PrState::Merged), (OTHER, PrState::Open)]);
        assert_eq!(
            desk.co("manager").advance(&desk.task, &one)?.step(),
            Step::Execution
        );
        let both = states(&[(URL, PrState::Merged), (OTHER, PrState::Merged)]);
        let task = desk.co("manager").advance(&desk.task, &both)?;
        let owed: &[&str] = match sent_back {
            false => &["manager"],
            true => &[
                "manager",
                "peer",
                "team-lead",
                "security-auditor",
                "architect",
            ],
        };
        let owed: Vec<String> = owed.iter().map(|key| format!("local_{key}")).collect();
        assert_eq!(
            (task.step(), task.learned_owed),
            (Step::Done, Some(owed)),
            "{sent_back}"
        );
    }
    let desk = Desk::open()?;
    desk.co("manager")
        .advance(&desk.task, &states(&[(URL, PrState::Merged)]))?;
    desk.nothing_from(&["manager"])?;
    assert_eq!(desk.step_of(&desk.task)?, Step::Done);
    Ok(())
}

/// A change opened at learning, or shown there by its request, moves the task back to execution. Breaks: look for a link
/// alone; or for the opening alone.
#[test]
fn a_change_opened_or_shown_at_learning_moves_the_task_back() -> Outcome {
    for shown_later in [false, true] {
        let desk = Desk::open()?;
        let [opened, shown] = numbered(OTHER);
        let (before, after) = match shown_later {
            true => (Some(opened), shown),
            false => (None, opened),
        };
        if let Some(body) = before {
            desk.write_as("developer", body)?;
        }
        for step in [Step::Knowledge, Step::Learning] {
            desk.co("manager").step(&desk.task, step, "")?;
        }
        desk.write_as("developer", after)?;
        let task = desk.co("manager").advance(&desk.task, &Seen::default())?;
        assert_eq!(task.step(), Step::Execution, "shown later: {shown_later}");
        let steps = desk.steps(&desk.task)?;
        assert_eq!(
            steps.last(),
            Some(&("execution".to_owned(), "auto: C-0001 linked".to_owned()))
        );
    }
    Ok(())
}

/// A close at learning records each member still owing an answer, a standing
/// team lead assigned to merge never. Break: count a standing member as owing, and the record names the team lead.
#[test]
fn a_close_records_the_members_still_owing_and_a_standing_team_lead_owes_none() -> Outcome
{
    for standing in [false, true] {
        let desk = Desk::open()?;
        if standing {
            desk.hire("team-lead", "team-lead", "claude")?;
        }
        desk.write_as("architect", verdict_of("architect", Decision::Changes))?;
        desk.nothing_from(&["manager", "developer", "peer", "security-auditor"])?;
        for step in [Step::Knowledge, Step::Learning] {
            desk.co("manager").step(&desk.task, step, "")?;
        }
        let owed: &[&str] = match standing {
            false => &["local_team-lead", "local_architect"],
            true => &["local_architect"],
        };
        let task = desk.co("manager").advance(&desk.task, &Seen::default())?;
        assert_eq!(
            (task.step(), task.learned_owed),
            (
                Step::Done,
                Some(owed.iter().map(|o| (*o).to_owned()).collect())
            )
        );
        let steps = desk.steps(&desk.task)?;
        assert_eq!(
            steps.last(),
            Some(&("done".to_owned(), "auto: the work is done".to_owned()))
        );
    }
    Ok(())
}

/// A task that went back to execution after its close named who owes an answer names them anew at its next close: a
/// member of a task sent back since owes one too. Break: keep the first close's names past a step, and only the
/// manager is asked.
#[test]
fn a_task_that_went_back_names_anew_who_owes_an_answer() -> Outcome {
    let desk = Desk::open()?;
    for step in [Step::Knowledge, Step::Learning] {
        desk.co("manager").step(&desk.task, step, "")?;
    }
    let owed = LearnedOwed {
        members: vec!["local_manager".to_owned()],
    };
    desk.write_as("manager", owed)?;
    desk.link(&desk.task, OTHER)?;
    assert_eq!(
        desk.co("manager")
            .advance(&desk.task, &Seen::default())?
            .step(),
        Step::Execution
    );
    let changes = Verdict {
        subject: subject(OTHER).into(),
        ..verdict_of("architect", Decision::Changes)
    };
    desk.write_as("architect", changes)?;
    let merged = states(&[(URL, PrState::Merged), (OTHER, PrState::Merged)]);
    let task = desk.co("manager").advance(&desk.task, &merged)?;
    let owing = [
        "manager",
        "developer",
        "peer",
        "team-lead",
        "security-auditor",
        "architect",
    ];
    assert_eq!(
        (task.step(), task.learned_owed),
        (
            Step::Done,
            Some(owing.map(|key| format!("local_{key}")).to_vec())
        )
    );
    Ok(())
}

/// A merged task waits at learning for lessons and an open blocker. Break: drop the open-blocker test, and the
/// merge closes the task past the open B1.
#[test]
fn a_merged_task_waits_at_learning_for_an_open_blocker() -> Outcome {
    let desk = Desk::open()?;
    desk.nothing_from(&[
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
        details: None,
    };
    desk.write_as("developer", blocker)?;
    let task = desk
        .co("manager")
        .advance(&desk.task, &states(&[(URL, PrState::Merged)]))?;
    assert_eq!(task.step(), Step::Learning);
    let resolved = Resolved {
        blocker: "B1".to_owned(),
        decision: "none needed".to_owned(),
    };
    desk.write_as("manager", resolved)?;
    assert_eq!(
        desk.co("manager")
            .advance(&desk.task, &Seen::default())?
            .step(),
        Step::Done
    );
    Ok(())
}

/// A standing task stays at execution with every pr merged and its lessons in. Break: drop the standing arm,
/// and the merge walks the task to learning.
#[test]
fn a_standing_task_stays_at_execution_with_every_pr_merged() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("team-lead", Standing {})?;
    desk.nothing_from(&["manager"])?;
    let task = desk
        .co("manager")
        .advance(&desk.task, &states(&[(URL, PrState::Merged)]))?;
    let settled: Vec<&ChangeName> = task.settled.keys().collect();
    assert_eq!(
        (task.step(), task.standing, settled),
        (Step::Execution, true, vec![&pull(URL).into()])
    );
    assert!(desk.file("status.md").contains("- **Standing**: yes"));
    let closed = desk.co("manager").step(
        &desk.task,
        Step::Done,
        "finished: the alerts are retired",
    )?;
    assert_eq!(closed.step(), Step::Done);
    Ok(())
}

/// A closed PR is recorded settled, and
/// once open again on GitHub, reopened. Break: drop the reopen test, and PR 9 stays settled when it opens again.
#[test]
fn a_settled_pr_open_again_counts_again() -> Outcome {
    let desk = Desk::open()?;
    desk.link(&desk.task, OTHER)?;
    for (state, settled) in [
        (PrState::Closed, vec![pull(URL).into()]),
        (PrState::Open, vec![]),
    ] {
        let task = desk
            .co("manager")
            .advance(&desk.task, &states(&[(URL, state), (OTHER, PrState::Open)]))?;
        assert_eq!(
            task.settled.keys().cloned().collect::<Vec<_>>(),
            settled,
            "{state}"
        );
    }
    Ok(())
}

/// Closed, opened again unseen, then merged. Break: ask only whether an end is recorded, and the task keeps the close.
#[test]
fn a_merge_is_recorded_over_a_close() -> Outcome {
    let desk = Desk::open()?;
    desk.link(&desk.task, OTHER)?;
    for state in [PrState::Closed, PrState::Merged] {
        let task = desk
            .co("manager")
            .advance(&desk.task, &states(&[(URL, state), (OTHER, PrState::Open)]))?;
        let settled: Vec<PrState> =
            task.settled.values().map(|end| end.body.state).collect();
        assert_eq!(settled, [state]);
    }
    Ok(())
}

/// Break: close the task at learning by its events alone, and the question's answer finds it closed.
#[test]
fn a_task_at_learning_stays_there_until_its_question_ended() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("architect", verdict_of("architect", Decision::Changes))?;
    desk.nothing_from(&["manager", "developer", "peer", "security-auditor"])?;
    for step in [Step::Knowledge, Step::Learning] {
        desk.co("manager").step(&desk.task, step, "")?;
    }
    for told in [Some(vec![question("Q-0007", unanswered())?]), None] {
        desk.questions.0.replace(told);
        let task = desk.co("manager").advance(&desk.task, &Seen::default())?;
        assert_eq!(task.step(), Step::Learning);
    }
    desk.questions.0.replace(Some(Vec::new()));
    let task = desk.co("manager").advance(&desk.task, &Seen::default())?;
    assert_eq!(task.step(), Step::Done);
    Ok(())
}
