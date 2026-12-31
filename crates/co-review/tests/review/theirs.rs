//! The task of a request that a person opened: what stands in it, that there is one, and how it goes to its end.

use co_core::{
    Decision,
    Mend,
    Pinned,
    PrState,
    Tags,
    Verdict,
};
use co_fixtures::{
    github::OWNER_LOGIN,
    tasks::{
        HEAD,
        commit_id,
        found,
        pull,
        subject,
        verdict_of,
    },
};
use co_review::{
    company::Company,
    step::Seen,
    theirs::TheirRequest,
};
use co_store::task::{
    Step,
    Task,
    Tasks as _,
};

use crate::fixture::{
    Desk,
    Outcome,
};

const LEAD: &str = "local_team-lead";
const NEW: &str = co_fixtures::pr!(31);

impl Desk {
    /// The task of the request that `author` opened with `title`; none where one links it already.
    fn reviews(&self, author: &str, title: &str) -> Outcome<Option<Task>> {
        let pr = pull(NEW);
        let theirs = TheirRequest {
            pr: &pr,
            title,
            author,
        };
        let build = co_core::Build::compiled();
        let mut watcher = Company::watcher(self.config(), &build, self.store());
        Ok(watcher.review_theirs(&theirs, (&self.task, LEAD))?)
    }
}

/// Breaks: make a second task at the second event; leave the request without its author's name, so that a member would review it as
/// their own; give the task no lead; let the new lines of the title into it; keep a task open whose review is over; or
/// keep it open for what its author has to mend.
#[test]
fn a_persons_request_gets_one_task_that_ends_with_its_review() -> Outcome {
    for author in ["bo", OWNER_LOGIN] {
        let desk = Desk::open()?;
        let commit = commit_id(HEAD);
        desk.write_as("manager", Pinned { commit })?;
        let task = desk.reviews(author, "Keys\n- that turn")?.ok_or("a task")?;
        assert!(desk.reviews(author, "Keys")?.is_none(), "a task links it");
        assert_eq!(task.title, "Review: Keys - that turn");
        assert_eq!(
            task.outside.get(&pull(NEW)).map(String::as_str),
            Some(author)
        );
        assert!(task.is_coworkers(&pull(NEW)));
        assert!(
            task.self_reviewer(&pull(NEW)).is_none(),
            "nobody here wrote it"
        );
        assert_eq!(
            task.members.get(LEAD).map(String::as_str),
            Some("team-lead")
        );
        assert_eq!(task.step(), Step::Execution);
        assert!(task.pin.is_some());

        let found = Verdict {
            subject: subject(NEW).into(),
            findings: vec![Tags {
                mend: Some(Mend::Now),
                ..found()
            }],
            ..verdict_of("developer", Decision::Changes)
        };
        desk.write_to(&task.id, "peer", found)?;
        let merged = Seen::reported(&task, [(&pull(NEW), PrState::Merged)]);
        let merged = merged.at(&pull(NEW), &commit_id(HEAD));
        let build = co_core::Build::compiled();
        let watcher = Company::watcher(desk.config(), &build, desk.store());
        let task = watcher.advance(&task.id, &merged)?;
        assert_eq!(task.step(), Step::Execution, "its review goes on");
        watcher.ends_review(&task, &pull(NEW))?;
        let task = desk.store().load(&task.id)?;
        assert_ne!(task.step(), Step::Execution, "its review is over");
        assert!(task.left_for_now().is_empty(), "its author mends it");
        let closed = desk.co("manager").advance(&task.id, &Seen::default())?;
        assert_eq!(closed.step(), Step::Done);
    }
    Ok(())
}

/// Break: refuse the request for what its author wrote, and nobody reads it.
#[test]
fn a_credential_in_the_title_keeps_no_request_unread() -> Outcome {
    let desk = Desk::open()?;
    let commit = commit_id(HEAD);
    desk.write_as("manager", Pinned { commit })?;
    let secret = format!("ghp_{}", "a1B2".repeat(9));
    let task = desk.reviews("bo", &secret)?.ok_or("a task")?;
    assert_eq!(task.title, format!("Review: {NEW}"));
    Ok(())
}
