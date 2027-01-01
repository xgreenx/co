//! Which task each turn and subagent served, by kind and member, and what each member does now.

use std::collections::BTreeMap;

use co_store::task::Step;
use co_usage::{
    Document,
    document::{
        Active,
        Live,
        RunningAgent,
        StepTime,
    },
};

use crate::fixture::{
    Company,
    Finished,
    Line,
    Meta,
    PR_7,
    PR_9,
    Tool,
    co,
    message,
};

/// A task's input tokens: in total, by kind, by member with its role, and its agents.
#[derive(Debug, PartialEq)]
struct Inputs<'a> {
    total: u64,
    kinds: Vec<(&'a str, u64)>,
    members: Vec<(&'a str, &'a str, u64)>,
    agents: u64,
}

impl Inputs<'_> {
    fn of<'a>(document: &'a Document, task: &str) -> Inputs<'a> {
        let spend = &document.tasks[task];
        Inputs {
            total: spend.total.input,
            kinds: spend
                .kinds
                .iter()
                .map(|(kind, tokens)| (kind.as_str(), tokens.input))
                .collect(),
            members: spend
                .members
                .iter()
                .map(|(key, member)| {
                    (key.as_str(), member.role.as_str(), member.tokens.input)
                })
                .collect(),
            agents: spend.agents,
        }
    }
}

/// The developer filed under two keys, the manager, a reviewer, and a standing reviewer prompted by message ids alone.
fn company() -> Document {
    let company = Company::new();
    // The developer's app id maps to its Claude id `cd` only through its process record.
    company.running("cd", "local_d", Some("busy"));
    company.transcript("cd").write(&[
        Line::user(
            "Start on T-0001.<system-reminder>T-0002 is open too</system-reminder>",
            "12:00",
        ),
        // One request written as two records: its usage counts once.
        Line::assistant("a1", 1, vec![], ""),
        Line::assistant("a1", 1, vec![Tool::agent("tu1", "PR 7 review")], ""),
        Line::result("x", "ok", "12:00"),
        Line::assistant("a2", 2, vec![], ""),
        Line::user(
            "<task-notification>the agent finished</task-notification>",
            "12:00",
        ),
        Line::assistant("a3", 4, vec![Tool::file("Read", "r")], ""),
        Line::user("Fix what PR 7 asks", "12:00"),
        Line::assistant("a4", 8, vec![Tool::agent("tu2", "follow-up")], ""),
        Line::user(
            "<task-notification>a command finished</task-notification>",
            "12:00",
        ),
        Line::assistant("a5", 16, vec![Tool::file("Edit", "e")], ""),
    ]);
    company.agent(
        "cd",
        "agent-a",
        &[
            Line::user("Review PR 7", "12:00"),
            Line::assistant("s1", 32, vec![], "12:30"),
        ],
        &Meta {
            tool_use_id: "tu1".to_owned(),
            description: Some("PR 7 review".to_owned()),
            spawn_depth: 1,
            finished: Some(Finished::Said(true)),
        },
    );
    company.agent(
        "cd",
        "agent-b",
        &[
            Line::user("Follow up", "12:00"),
            Line::assistant("s2", 64, vec![], ""),
        ],
        &Meta {
            tool_use_id: "tu2".to_owned(),
            description: Some("follow-up".to_owned()),
            spawn_depth: 1,
            finished: Some(Finished::Said(false)),
        },
    );
    company.transcript("m").write(&[
        Line::user("hello", "12:00"),
        Line::assistant("m1", 128, vec![], ""),
        Line::user("How is T-0002?", "12:00"),
        Line::assistant("m2", 256, vec![], ""),
        Line::user("next", "12:00"),
        Line::assistant("m3", 512, vec![], ""),
    ]);
    company.transcript("r").write(&[
        Line::user("Review PR 7", "12:00"),
        Line::assistant(
            "r1",
            1024,
            vec![Tool::bash(
                "b0",
                &format!("bin/co verdict T-0002 {PR_7} approve"),
            )],
            "",
        ),
    ]);
    // The standing reviewer, prompted by message ids alone: a turn that reads no request; an inbox read asking for PR
    // 9's review, then a log of another task grepped; a turn whose inbox read finds nothing new and whose read of the
    // history names a third; a verdict on the second; an inbox read whose message names no task.
    company.transcript("s").write(&[
        Line::user("1 unread company messages (M-0007)", "12:10"),
        Line::assistant("s9", 2048, vec![], "12:20"),
        Line::user("1 unread company messages (M-0008)", "12:30"),
        Line::assistant(
            "s10",
            4096,
            vec![Tool::bash(
                "b1",
                "PYTHONPATH=build python3 -m co msg inbox; co recall --all board",
            )],
            "12:31",
        ),
        Line::result(
            "b1",
            &message("M-0008", &format!("Review PR 9 ({PR_9}) at abc1234.")),
            "12:31",
        ),
        Line::assistant(
            "s11",
            8192,
            vec![Tool::bash("b2", "grep approve .tasks/T-0002/events.jsonl")],
            "12:32",
        ),
        Line::user(
            "<task-notification>the wait finished</task-notification>",
            "12:40",
        ),
        Line::assistant(
            "s12",
            16384,
            vec![
                Tool::inbox("b3"),
                Tool::bash("b3a", "bin/co msg inbox --all 2>&1 | tail -5"),
            ],
            "12:41",
        ),
        Line::result("b3", "no unread messages\n", "12:41"),
        Line::result("b3a", &message("M-0001", "Plan T-0001."), "12:41"),
        Line::user(
            "<task-notification>the wait finished</task-notification>",
            "12:50",
        ),
        Line::assistant(
            "s13",
            32768,
            vec![Tool::bash(
                "b4",
                &format!("bin/co verdict T-0002 {PR_7} approve"),
            )],
            "12:51",
        ),
        Line::user("1 unread company messages (M-0009)", "13:00"),
        Line::assistant("s14", 65536, vec![Tool::inbox("b5")], "13:01"),
        Line::result("b5", &message("M-0009", "Are you free?"), "13:02"),
    ]);
    company.verdict("local_r", "T-0002", "12:00");
    company.verdict("local_s", "T-0002", "12:51");
    company.answer(&co())
}

#[test]
fn a_turn_counts_for_the_task_its_prompt_names_and_its_agents_with_it() {
    // a1 once, a2; a3 woke on a notice and only read; the review agent tu1 launched from that turn.
    assert_eq!(
        Inputs::of(&company(), "T-0001"),
        Inputs {
            total: 39,
            kinds: vec![("work", 3), ("waiting", 4), ("review", 32)],
            members: vec![("local_d", "developer", 39)],
            agents: 1,
        }
    );
}

#[test]
fn a_pr_number_names_its_task_and_verdicts_count_as_reviews() {
    // The developer's a4, a5 (a notice woke it but it edited) and agent tu2; the manager's m2; the reviewer's verdict
    // r1; the standing reviewer's s13, though no task lists it.
    assert_eq!(
        Inputs::of(&company(), "T-0002"),
        Inputs {
            total: 8 + 16 + 64 + 256 + 1024 + 32768,
            kinds: vec![("work", 8 + 16 + 64 + 256), ("review", 1024 + 32768)],
            members: vec![
                ("local_m", "manager", 256),
                ("local_d", "developer", 88),
                ("local_r", "reviewer", 1024),
                ("local_s", "reviewer", 32768),
            ],
            agents: 1,
        }
    );
}

/// Break: look for a verdict in the words of a command, and telling of one makes the turn a review.
#[test]
fn a_verdict_that_a_message_quotes_makes_no_review() {
    let company = Company::new();
    let send =
        "co msg send dev-2 --body-file - <<'EOF'\nI ran:\nco verdict T-0002 approve\nEOF";
    let note = "co block T-0002 --reason 'run co verdict T-0002 approve first'";
    company.transcript("m").write(&[
        Line::user("Go on with T-0002", "12:00"),
        Line::assistant(
            "m1",
            1,
            vec![Tool::bash("b1", send), Tool::bash("b2", note)],
            "",
        ),
    ]);
    assert_eq!(
        Inputs::of(&company.answer(&co()), "T-0002").kinds,
        [("work", 1)]
    );
}

/// Breaks: count a listed member's review by the name of its role, and an architect's verdict is work; by any member's
/// verdict at that time; or by a verdict from before the turn.
#[test]
fn a_turn_with_a_verdict_is_a_review_on_its_task_whoever_gave_it() {
    let company = Company::new();
    company.transcript("m").write(&[
        Line::user("Go on with T-0001", "12:00"),
        Line::assistant(
            "m1",
            1,
            vec![Tool::bash("b1", "co thread T-0001 'the plan stands'")],
            "",
        ),
        Line::user(&format!("Read {PR_7} for T-0002"), "12:10"),
        Line::assistant(
            "m2",
            2,
            vec![Tool::bash(
                "b2",
                &format!("bin/co verdict T-0002 {PR_7} approve"),
            )],
            "",
        ),
        Line::user("Now T-0001 and T-0002", "12:20"),
        Line::assistant(
            "m3",
            4,
            vec![Tool::bash(
                "b3",
                &format!("C=~/bin/co; cd /tmp && $C verdict T-0002 {PR_7} approve"),
            )],
            "",
        ),
    ]);
    company.verdict("local_m", "T-0002", "12:10");
    company.verdict("local_m", "T-0002", "12:20");
    company.verdict("local_d", "T-0001", "12:00");
    company.verdict("local_m", "T-0001", "11:50");
    let spent = company.answer(&co());
    assert_eq!(Inputs::of(&spent, "T-0001").kinds, [("work", 3)]);
    assert_eq!(Inputs::of(&spent, "T-0002").kinds, [("review", 4)]);
}

#[test]
fn a_standing_members_turn_serves_the_task_its_inbox_request_names_until_the_next_request()
 {
    // s10 and s11 though s11 greps another task's log; s12, whose inbox read found nothing new.
    assert_eq!(
        Inputs::of(&company(), "T-0003"),
        Inputs {
            total: 4096 + 8192 + 16384,
            kinds: vec![("review", 4096 + 8192 + 16384)],
            members: vec![("local_s", "reviewer", 4096 + 8192 + 16384)],
            agents: 0,
        }
    );
}

#[test]
fn the_review_agent_ran_for_its_task_while_the_task_was_in_intake() {
    assert_eq!(
        company().tasks["T-0001"].active,
        Active {
            seconds: 1800,
            steps: vec![StepTime {
                step: Step::Intake,
                seconds: 1800,
            }],
        }
    );
}

#[test]
fn the_managers_turns_naming_no_task_and_a_standing_members_on_no_task_are_untied() {
    let untied: BTreeMap<String, u64> = company()
        .untied
        .into_iter()
        .map(|(key, tokens)| (key, tokens.input))
        .collect();
    assert_eq!(
        untied,
        BTreeMap::from([
            ("local_m".to_owned(), 640),
            ("local_s".to_owned(), 2048 + 65536)
        ])
    );
}

#[test]
fn a_session_filed_under_two_keys_counts_once_under_its_app_id() {
    let document = company();
    assert_eq!(
        document.merged.into_iter().collect::<Vec<_>>(),
        vec![("cd".to_owned(), "local_d".to_owned())]
    );
    assert!(!document.live.contains_key("cd"));
}

#[test]
fn a_meta_finished_as_a_zero_of_any_spelling_still_runs() {
    let company = Company::new();
    company.running("cd", "local_d", Some("busy"));
    company.transcript("cd").write(&[
        Line::user("Start on T-0001.", "12:00"),
        Line::assistant("a1", 1, vec![Tool::agent("tu1", "work")], ""),
    ]);
    company.agent(
        "cd",
        "agent-a",
        &[
            Line::user("Work", "12:00"),
            Line::assistant("s1", 1, vec![], ""),
        ],
        &Meta {
            tool_use_id: "tu1".to_owned(),
            description: Some("work".to_owned()),
            spawn_depth: 1,
            finished: Some(Finished::Counted(-0.0)),
        },
    );
    assert_eq!(
        company.answer(&co()).live["local_d"].agents,
        vec![RunningAgent {
            description: "work".to_owned(),
            tasks: vec!["T-0001".to_owned()],
        }]
    );
}

#[test]
fn live_state_is_the_process_status_the_last_task_the_unfinished_agents_and_since_when() {
    let document = company();
    // Busy since its last prompt; idle since its last record.
    assert_eq!(
        document.live["local_d"],
        Live {
            busy: true,
            focus: vec!["T-0002".to_owned()],
            agents: vec![RunningAgent {
                description: "follow-up".to_owned(),
                tasks: vec!["T-0002".to_owned()],
            }],
            since: Some("2026-11-01T12:00:00Z".to_owned()),
        }
    );
    assert_eq!(
        document.live["local_m"],
        Live {
            busy: false,
            focus: Vec::new(),
            agents: Vec::new(),
            since: Some("2026-11-01T12:00:00Z".to_owned()),
        }
    );
    assert_eq!(
        document.live["local_s"],
        Live {
            busy: false,
            focus: Vec::new(),
            agents: Vec::new(),
            since: Some("2026-11-01T13:02:00Z".to_owned()),
        }
    );
}
