//! `co verdict … changes`: whom the findings of a round reach, and when.

use super::*;

/// test_one_write_one_wake_up_named_subagent. Breaks: print no `thread:` line, and the writer cannot name the thread
/// it wrote; print no sent line, and it does not know the developer heard.
#[test]
fn a_subagents_changes_is_one_event_that_tells_the_developer_and_wakes_no_one_else() {
    let desk = Desk::new();
    desk.approve(&["developer", "peer", "security-auditor", "architect"]);
    let before = desk
        .case
        .folder
        .store()
        .load(&desk.case.task)
        .expect("the task")
        .events
        .len();
    let body = desk.case.saved("finding.md", "## Finding\nThe lock leaks.");
    let args = [
        URL,
        "changes",
        "--sha",
        HEAD,
        "--for",
        "team-lead",
        "--name",
        "arch-58",
        "--note",
        "lock order",
        "--body-file",
        &body,
    ];
    let out = desk.verdict("manager", &args).expect("recorded");
    let task = desk
        .case
        .folder
        .store()
        .load(&desk.case.task)
        .expect("the task");
    assert_eq!(
        task.events.len(),
        before + 1,
        "one event carries the verdict and the message"
    );
    assert_eq!(
        out,
        format!(
            "recorded: team-lead (arch-58) changes on {URL} at {HEAD}\nthread: {}\n\
             sent M-0001 to local_developer: dry-developer; rang the session of dry-developer\n",
            desk.thread().display()
        ),
        "the message woke the developer; nobody is left to notify"
    );
    let thread = fs::read_to_string(desk.thread()).expect("the thread");
    assert!(
        thread.contains(&format!(
            "· team-lead (arch-58) at {} · changes\n\n## Finding\nThe lock leaks.\n",
            &HEAD[..7]
        )),
        "{thread}"
    );
    assert!(
        !thread.contains("lock order"),
        "the note stays in status.md when a message is given"
    );
}

/// test_changes_reach_the_developer_once_every_seat_has_answered_the_head. Break: drop the `unanswered`
/// check from `send_back`, and the auditor's changes reach the developer before the peer has read the head; send them
/// as any notice, and the developer's session sleeps on.
#[test]
fn changes_reach_the_developer_once_every_seat_has_answered_the_head() {
    let desk = Desk::new();
    desk.approve(&["developer", "architect"]);
    desk.judge("security-auditor", &["changes", "--note", "lock order"]);
    assert_eq!(
        desk.inbox("developer"),
        Vec::<String>::new(),
        "the peer has not answered the head"
    );
    desk.judge("peer", &["changes", "--note", "a race"]);
    assert_eq!(
        desk.inbox("developer"),
        Vec::<String>::new(),
        "the team lead has not answered the head"
    );
    desk.judge("team-lead", &["changes", "--note", "both"]);
    let fold = desk.fold("security-auditor (dry-security-auditor), developer (dry-peer), team-lead (dry-team-lead)");
    assert_eq!(desk.sent.mail("developer"), [(Kind::Prompt, fold)]);
    assert_eq!(
        desk.inbox("team-lead"),
        Vec::<String>::new(),
        "changes go to the developer alone"
    );
}

/// test_an_approve_after_the_round_ended_sends_nothing_again. Break: drop the check of the task before the approve in `send_back`, and the developer is told to fold
/// the same changes twice.
#[test]
fn the_changes_go_back_once_however_many_approves_follow() {
    let desk = Desk::new();
    desk.approve(&["developer", "security-auditor", "architect"]);
    desk.judge("peer", &["changes", "--note", "a race"]);
    assert_eq!(
        desk.inbox("developer"),
        Vec::<String>::new(),
        "the team lead has not answered the head"
    );
    desk.judge("team-lead", &["changes", "--note", "the race stands"]);
    assert_eq!(desk.inbox("developer").len(), 1);
    desk.approve(&["security-auditor", "architect"]);
    assert_eq!(
        desk.inbox("developer"),
        Vec::<String>::new(),
        "the same changes are not sent twice"
    );
}

/// test_changes_the_team_lead_approved_over_reach_nobody. Break: drop the lead's approve check in
/// `send_back`, and the developer is told to fold findings the lead dropped.
#[test]
fn changes_the_team_lead_approved_over_reach_nobody() {
    let desk = Desk::new();
    desk.approve(&["developer"]);
    desk.judge("security-auditor", &["changes", "--note", "lock order"]);
    desk.approve(&["team-lead", "architect", "peer"]);
    assert_eq!(desk.inbox("developer"), Vec::<String>::new());
}

/// test_the_last_seats_approve_sends_the_changes_back. Break: return early on an approve in `send_back`, and the
/// changes given first never reach the developer.
#[test]
fn the_last_seats_approve_sends_the_changes_back() {
    let desk = Desk::new();
    desk.approve(&["developer", "architect"]);
    desk.judge("team-lead", &["changes", "--note", "a name"]);
    desk.judge("security-auditor", &["changes", "--note", "lock order"]);
    desk.approve(&["peer"]);
    assert_eq!(
        desk.inbox("developer"),
        [
            desk.fold(
                "team-lead (dry-team-lead), security-auditor (dry-security-auditor)"
            )
        ]
    );
}

/// test_an_approve_verdict_messages_nobody and test_the_authors_own_changes_verdict_messages_nobody. Break: drop the
/// self-reviewer check in `send_back`, and the author's own `changes` after the round tells it the round's findings
/// again.
#[test]
fn an_approve_and_the_authors_own_changes_message_nobody() {
    let desk = Desk::new();
    let out = desk.judge("developer", &["changes", "--note", "not yet"]);
    assert!(!out.contains("sent M-"), "{out}");
    desk.approve(&["developer"]);
    let out = desk.approve(&["security-auditor"]);
    assert!(!out.contains("sent M-"), "{out}");
    assert_eq!(desk.sent.waiting(), 0);
    desk.approve(&["architect"]);
    desk.judge("peer", &["changes", "--note", "a race"]);
    desk.judge("team-lead", &["changes", "--note", "it stands"]);
    assert_eq!(desk.inbox("developer").len(), 1);
    let out = desk.judge("developer", &["changes", "--note", "folding"]);
    assert!(!out.contains("sent M-"), "{out}");
    assert_eq!(desk.inbox("developer"), Vec::<String>::new());
}

/// The one asked to fold knows its own findings: with the author fired, the team lead's lone `changes` tells nobody.
/// Break: send whenever any seat objects, and the lead is told to fold its own findings.
#[test]
fn the_one_asked_to_fold_hears_nothing_of_its_own_changes() {
    let desk = Desk::new();
    desk.fire("developer");
    desk.approve(&["peer", "security-auditor", "architect"]);
    let out = desk.judge("team-lead", &["changes", "--note", "a name"]);
    assert!(!out.contains("sent M-"), "{out}");
    assert_eq!(desk.sent.waiting(), 0);
}

/// test_a_changes_verdict_on_a_fired_authors_pr_messages_the_team_lead. Break: send to the author's member id
/// whatever the staff says, and a fired developer gets the findings.
#[test]
fn a_changes_on_a_fired_authors_pr_goes_to_the_team_lead() {
    let desk = Desk::new();
    desk.fire("developer");
    desk.approve(&["peer", "security-auditor", "team-lead"]);
    desk.judge("architect", &["changes", "--note", "lock order"]);
    assert_eq!(
        desk.inbox("team-lead"),
        [desk.fold("architect (dry-architect)")]
    );
}

/// test_with_the_author_and_the_team_lead_fired_the_manager_hears and test_a_manager_completing_the_head_for_another
/// _seat_hears_the_changes. Break: return early when the writer is the one asked, and the peer's findings reach
/// nobody.
#[test]
fn with_the_author_and_the_team_lead_fired_the_manager_hears_the_changes() {
    let desk = Desk::new();
    desk.approve(&["security-auditor", "team-lead", "architect"]);
    desk.fire("developer");
    desk.fire("team-lead");
    desk.judge("peer", &["changes", "--note", "a race"]);
    assert_eq!(desk.inbox("manager"), [desk.fold("developer (dry-peer)")]);
    desk.judge("manager", &["changes", "--for", "team-lead"]);
    assert_eq!(
        desk.inbox("manager"),
        [desk.fold("developer (dry-peer), team-lead")]
    );
    assert_eq!(desk.inbox("team-lead"), Vec::<String>::new());
}

/// The team lead's approve rules on the changes given before it alone. Break: let any approve of the lead at the head keep
/// the message back, and the author waits with nobody telling it of the auditor's findings.
#[test]
fn a_changes_after_the_team_leads_approve_reaches_the_developer() {
    let desk = Desk::new();
    desk.approve(&[
        "developer",
        "peer",
        "security-auditor",
        "team-lead",
        "architect",
    ]);
    desk.judge("security-auditor", &["changes", "--note", "lock order"]);
    assert_eq!(
        desk.inbox("developer"),
        [desk.fold("security-auditor (dry-security-auditor)")]
    );
    desk.approve(&["team-lead", "peer"]);
    assert_eq!(
        desk.inbox("developer"),
        Vec::<String>::new(),
        "the lead approved over it"
    );
}

/// Break: name each member that objects, and the developer is told to fold what the lead dropped.
#[test]
fn a_changes_after_the_team_leads_approve_names_none_that_it_approved_over() {
    let desk = Desk::new();
    desk.approve(&["developer", "architect"]);
    desk.judge("security-auditor", &["changes", "--note", "lock order"]);
    desk.approve(&["team-lead"]);
    desk.judge("peer", &["changes", "--note", "a race"]);
    assert_eq!(desk.inbox("developer"), [desk.fold("developer (dry-peer)")]);
}

/// Break: look at the lead's approve only on a `changes`, and one given while a seat was silent is told to nobody.
#[test]
fn a_changes_after_the_team_leads_approve_waits_for_the_last_seat() {
    let desk = Desk::new();
    desk.approve(&["developer", "architect", "team-lead"]);
    desk.judge("security-auditor", &["changes", "--note", "lock order"]);
    assert_eq!(
        desk.inbox("developer"),
        Vec::<String>::new(),
        "the peer has not answered the head"
    );
    desk.approve(&["peer"]);
    assert_eq!(
        desk.inbox("developer"),
        [desk.fold("security-auditor (dry-security-auditor)")]
    );
}

/// Break: read no settle of the PR in `send_back`, and the developer is told to push to a merged one.
#[test]
fn a_changes_on_a_merged_pr_asks_for_no_push() {
    let mut desk = Desk::new();
    desk.approve(&[
        "developer",
        "peer",
        "security-auditor",
        "team-lead",
        "architect",
    ]);
    desk.github.prs.get_mut(URL).expect("the PR").state = PrState::Merged;
    let out = desk.judge("security-auditor", &["changes", "--note", "lock order"]);
    assert!(out.contains("\nmerged: no one to wake\n"), "{out}");
    assert_eq!(desk.inbox("developer"), Vec::<String>::new());
}

/// Break: record the verdict without it, and the own rows of whoever reviewed run on.
#[test]
fn a_verdict_keeps_since_when_its_writer_had_the_review() {
    let desk = Desk::new();
    desk.judge("peer", &["changes", "--note", "a race"]);
    let task = desk.case.folder.store().load(&desk.case.task).expect("it");
    let given = task.verdicts().next_back().expect("a verdict").body;
    let taken = given.taken.map(|at| at.to_string());
    assert_eq!(taken.as_deref(), Some(READ_SINCE));
}
