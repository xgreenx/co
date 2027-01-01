//! `co verdict … changes`: what is recorded, and what its writer reads of who hears it.

use std::error::Error;

use co_core::MANAGER;
use co_fixtures::staff::{
    NOON,
    hired,
    nobody_at_work,
};

use super::*;

impl Desk {
    /// The author left the staff, and the team lead and the manager of the task rest.
    fn is_left_alone(&self) -> Result<(), Box<dyn Error>> {
        let store = self.case.folder.store();
        store.log(FOLDER, "staff", |_| Ok::<_, StoreError>(nobody_at_work()))?;
        Ok(())
    }
}

/// Breaks: print no `thread:` line, and the writer cannot name the thread it wrote; print no word of when the developer
/// hears, or ask the writer to wake it, and the same findings reach it twice; or send them before the round is over.
#[test]
fn a_subagents_changes_is_one_event_and_its_developer_hears_of_it_by_itself() {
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
             local_developer (dry-developer) hears of your changes by itself: once every seat has its verdict, or 15 minutes \
             after the first changes at this commit, and 2 minutes after yours at the earliest\n",
            desk.thread().display()
        ),
        "nobody is left to notify"
    );
    assert_eq!(desk.sent.waiting(), 0);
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

/// Break: tell the author when it hears of its own `changes`.
#[test]
fn the_authors_own_changes_message_nobody() {
    let desk = Desk::new();
    let out = desk.judge("developer", &["changes", "--note", "not yet"]);
    assert!(
        !out.contains("sent M-") && !out.contains("hears of"),
        "{out}"
    );
    assert_eq!(desk.sent.waiting(), 0);
}

/// Breaks: name nobody, and the reviewer does not learn who hears; or mark the ask of an author whom the round does not tell
/// taken without a word.
#[test]
fn the_managers_hear_of_a_changes_while_nobody_of_the_task_is_at_work()
-> Result<(), Box<dyn Error>> {
    let desk = Desk::new();
    desk.is_left_alone()?;
    desk.sent.1.lock().expect("the queue").open =
        vec![review_ask("M-0011", "developer", URL)];
    let out = desk.judge("peer", &["changes", "--note", "a race"]);
    let hears = format!("\n{MANAGER} hears of your changes by itself: once every seat");
    assert!(out.contains(&hears), "{out}");
    let queue = desk.sent.1.lock().expect("the queue");
    let [Resolve::Re { to, text, .. }] = queue.resolved.as_slice() else {
        panic!("{:?}", queue.resolved)
    };
    let told = format!(
        "{}: recorded: developer changes on {URL} at {HEAD}",
        desk.task()
    );
    assert_eq!((to.as_str(), text), ("local_developer", &told));
    Ok(())
}

/// Breaks: print nothing, and the reviewer does not learn that nobody heard; or say that it leaves nothing, and `--last` ends the
/// turn before the reviewer writes.
#[test]
fn a_changes_beside_the_seats_names_the_managers_to_write_to_while_nobody_of_the_task_is_at_work()
-> Result<(), Box<dyn Error>> {
    let desk = Desk::new();
    desk.is_left_alone()?;
    // The shipped limits keep this member from every review seat.
    let store = desk.case.folder.store();
    let peer = hired(NOON, "local_peer", "dev-7", "developer");
    store.log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![peer.clone()]))?;
    let mut out = Vec::new();
    let line = [URL, "changes", "--note", "a race", "--sha", HEAD];
    let leaves = desk.verdict_into(&mut out, "peer", &line)?;
    let out = String::from_utf8(out)?;
    let untold = format!(
        "\n{MANAGER} was not told of your changes: write to it with `co msg send {MANAGER} --ask --body-file -`\n"
    );
    assert!(out.contains(&untold), "{out}");
    assert_eq!(leaves, Leaves::More, "a message is owed");
    assert_eq!(desk.sent.waiting(), 0);
    Ok(())
}

/// Break: read no settle of the PR, and the reviewer reads that the developer of a merged one hears.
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
    assert!(!out.contains("hears of"), "{out}");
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
