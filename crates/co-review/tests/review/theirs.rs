//! The task of a request that a person opened: what stands in it, that there is one, and how it goes to its end.

use co_core::{
    Decision,
    Mend,
    Pinned,
    PrCoworkers,
    PrLinked,
    PrState,
    Tags,
    Verdict,
};
use co_fixtures::{
    github::OWNER_LOGIN,
    tasks::{
        HEAD,
        assigned,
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

use crate::{
    fixture::{
        Desk,
        Outcome,
        Refused as _,
    },
    new::chatted,
};

/// How a review is called off.
const STOP: &str = "stopped: its author asks when they want it";
const LEAD: &str = "local_team-lead";
const NEW: &str = co_fixtures::pr!(31);

impl Desk {
    /// The task of the request that `author` opened with `title`; none where one links it already.
    pub(crate) fn reviews(&self, author: &str, title: &str) -> Outcome<Option<Task>> {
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

impl Desk {
    /// The task of a request that `co` opened, whose staff has a manager where `managed`.
    fn of_theirs(&self, managed: bool) -> Outcome<Task> {
        let commit = commit_id(HEAD);
        self.write_as("manager", Pinned { commit })?;
        let task = self.reviews("bo", "Keys")?.ok_or("a task")?;
        if managed {
            self.write_to(
                &task.id,
                "team-lead",
                assigned("manager", "local_manager", "dry-manager"),
            )?;
        }
        Ok(self.store().load(&task.id)?)
    }
}

/// Breaks: leave the end to a manager who is a member; take one without a reason; or let whoever reviews there end it.
#[test]
fn a_review_that_co_opened_is_ended_by_its_lead_or_a_manager_with_why() -> Outcome {
    for managed in [true, false] {
        for key in ["team-lead", "manager"] {
            let desk = Desk::open()?;
            desk.hire("manager", "manager", "claude")?;
            let id = desk.of_theirs(managed)?.id;
            let reads = assigned("developer", "local_peer", "dry-peer");
            desk.write_to(&id, "team-lead", reads)?;
            let ends = |key: &str, note: &str| desk.co(key).step(&id, Step::Done, note);
            for note in ["", " ", "stopped:", "finished: "] {
                assert_eq!(
                    ends(key, note).refused(),
                    format!(
                        "{id} ends with a note that says why: co step {id} done --note \"stopped: <why>\"."
                    ),
                    "{key}, {note:?}"
                );
            }
            assert_eq!(
                ends("peer", STOP).refused(),
                format!(
                    "this belongs to manager or team-lead; this session is developer in {id}."
                )
            );
            let refused = ends("architect", STOP).refused();
            assert!(refused.contains("is not a member of"), "{refused}");

            let task = ends(key, STOP)?;
            let last = task.steps.last().ok_or("a step")?;
            assert_eq!(
                (last.step, last.session.as_str(), last.note.as_str()),
                (Step::Done, format!("local_{key}").as_str(), STOP),
                "managed: {managed}"
            );
        }
    }
    Ok(())
}

/// Break: go by the coworker's request alone, and a lead ends any task that links one.
#[test]
fn a_task_that_links_a_coworkers_request_is_no_review_that_co_opened() -> Outcome {
    let desk = Desk::open()?;
    let linked = PrLinked {
        url: pull(NEW).into(),
        author: "bo".to_owned(),
    };
    desk.write_as("developer", linked)?;
    desk.write_as("developer", PrCoworkers { url: pull(NEW) })?;
    assert!(!desk.store().load(&desk.task)?.is_opened_for_review());
    assert_eq!(
        desk.co("team-lead")
            .step(&desk.task, Step::Done, STOP)
            .refused(),
        format!(
            "this belongs to manager; this session is team-lead in {}.",
            desk.task
        )
    );
    Ok(())
}

/// Break: go by who opened the task and linked the request, and a lead ends the work that a chat gave.
#[test]
fn a_task_that_a_chat_gave_is_no_review_that_co_opened() -> Outcome {
    let desk = Desk::open()?;
    let id = desk.of_theirs(false)?.id;
    assert!(desk.store().load(&id)?.is_opened_for_review());
    desk.write_to(&id, "manager", chatted("1766000003.000100")?)?;
    assert!(!desk.store().load(&id)?.is_opened_for_review());
    Ok(())
}
