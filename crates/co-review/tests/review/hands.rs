//! Which member may hand in which line, whatever the command that made it says.

use std::fs;

use co_core::{
    At,
    Body,
    Event,
    PANEL,
    PushLetGo,
    PushRef,
    Verdict,
    WATCHER,
    company::{
        OWNER,
        OWNER_LOGIN,
        OWNER_NAME_WORD,
        OWNER_WORD,
    },
};
use co_fixtures::tasks::{
    AT,
    assigned,
    commit_id,
    verdict_of,
};
use co_messages::answer::Asking;
use co_review::hands::{
    Giver,
    NotHanded,
};
use co_store::{
    roster::Directory,
    store::Handed,
};
use serde_json::to_string;

use crate::fixture::{
    Desk,
    Outcome,
};

/// The members of a staffed task.
struct Case {
    desk: Desk,
    directory: Directory,
}

impl Case {
    fn open() -> Outcome<Case> {
        let desk = Desk::open()?;
        desk.hire("aud-9", "security-auditor", "claude")?;
        let directory = Directory::load(desk.store().reading())?;
        Ok(Case { desk, directory })
    }

    /// Whether `key` may hand in `text` for the end of `path`.
    fn adds(&self, key: &str, path: &str, text: &str) -> Outcome<Result<(), NotHanded>> {
        let added = to_string(&[(path, format!("{text}\n"))])?;
        self.hands(key, &added, "[]")
    }

    /// Whether `key` may write the task's `name` whole.
    fn writes(&self, key: &str, name: &str) -> Outcome<Result<(), NotHanded>> {
        let path = format!("{}/{name}", self.desk.task);
        self.hands(key, "[]", &to_string(&[(path, "new")])?)
    }

    fn hands(
        &self,
        key: &str,
        added: &str,
        replaced: &str,
    ) -> Outcome<Result<(), NotHanded>> {
        let handed: Handed = serde_json::from_str(&format!(
            "{{\"read\":{{}},\"names\":null,\"added\":{added},\"replaced\":{replaced},\"kinds\":[]}}"
        ))?;
        let member = format!("local_{key}");
        let asking = Asking {
            name: self.directory.name_of(&member.parse()?),
            member: member.parse()?,
            session: member.parse()?,
        };
        let giver = Giver {
            asking: &asking,
            directory: &self.directory,
            store: self.desk.store().reading(),
        };
        Ok(giver.may(&handed))
    }

    /// The line of `body` in the task's log, by `key`.
    fn event(&self, key: &str, body: impl Into<Body>) -> Outcome<String> {
        let event = Event {
            at: AT.parse::<At>()?,
            session: format!("local_{key}"),
            body: body.into(),
        };
        Ok(event.to_json()?)
    }

    fn log(&self) -> String {
        format!("{}/events.jsonl", self.desk.task)
    }
}

fn verdict(role: &str) -> Verdict {
    verdict_of(role, co_core::Decision::Approve)
}

/// Break: go by the line's session alone, or by the role that it names.
#[test]
fn a_verdict_is_handed_in_by_its_giver_in_a_role_it_holds() -> Outcome {
    let case = Case::open()?;
    let own = case.event("developer", verdict("developer"))?;
    assert_eq!(case.adds("developer", &case.log(), &own)?, Ok(()));
    let posing = case.event("developer", verdict("security-auditor"))?;
    let refused = case.adds("developer", &case.log(), &posing)?;
    assert!(
        matches!(refused, Err(NotHanded::Role { .. })),
        "{refused:?}"
    );
    let theirs = case.event("aud-9", verdict("security-auditor"))?;
    let refused = case.adds("developer", &case.log(), &theirs)?;
    assert!(
        matches!(refused, Err(NotHanded::Another { .. })),
        "{refused:?}"
    );
    assert_eq!(case.adds("aud-9", &case.log(), &theirs)?, Ok(()));
    Ok(())
}

/// Breaks: let every member hand in each kind; or let a manager hand in what the daemon alone writes.
#[test]
fn a_kind_comes_from_the_roles_that_may_hand_it_in() -> Outcome {
    let case = Case::open()?;
    let cancelled = r#"{"v":1,"at":"2026-12-17T10:00:00+00:00","kind":"unplaced","session":"local_manager"}"#;
    for (key, may) in [
        ("developer", false),
        ("team-lead", false),
        ("manager", true),
    ] {
        let assigned = case.event(key, assigned("developer", "local_x", "dev-x"))?;
        // Its reviews count on the request of the branch, so nobody else says that a push may go.
        let gone = PushLetGo {
            push: PushRef {
                repo: "o/r".parse()?,
                branch: "fix".to_owned(),
            },
            sha: commit_id("a"),
            base: commit_id("b"),
        };
        for line in [assigned, case.event(key, gone)?] {
            let taken = case.adds(key, &case.log(), &line)?;
            assert_eq!(taken.is_ok(), may, "{key}: {taken:?}");
        }
    }
    let refused = case.adds("manager", &case.log(), cancelled)?;
    assert!(refused.is_err(), "{refused:?}");
    Ok(())
}

/// Breaks: read no line outside the tasks; take a member's name for a program's; or let the owner's name pass.
#[test]
fn a_line_of_another_log_names_nobody_else() -> Outcome {
    let case = Case::open()?;
    let lines = [
        (
            "developer",
            "notes",
            r#"{"kind":"added","by":"local_developer"}"#,
            true,
        ),
        (
            "developer",
            "notes",
            r#"{"kind":"added","by":"aud-9"}"#,
            false,
        ),
        (
            "developer",
            "notes",
            r#"{"kind":"moved","by":"reader"}"#,
            true,
        ),
        (
            "developer",
            "gripes",
            r#"{"kind":"again","by":"owner"}"#,
            false,
        ),
        (
            "developer",
            "decisions",
            r#"{"kind":"added","by":"manager"}"#,
            false,
        ),
        ("developer", "decisions", r#"{"kind":"added"}"#, false),
        ("team-lead", "decisions", r#"{"kind":"confirmed"}"#, true),
        (
            "manager",
            "decisions",
            r#"{"kind":"added","by":"manager"}"#,
            true,
        ),
        (
            "developer",
            "staff",
            r#"{"kind":"hired","session":"local_new","name":"x"}"#,
            false,
        ),
        (
            "manager",
            "staff",
            r#"{"kind":"hired","session":"local_new","name":"x"}"#,
            true,
        ),
        (
            "developer",
            "staff",
            r#"{"kind":"began","session":"local_developer"}"#,
            true,
        ),
        (
            "developer",
            "staff",
            r#"{"kind":"began","session":"local_manager"}"#,
            false,
        ),
        ("manager", "messages", r#"{"kind":"sent"}"#, false),
        ("developer", "notes", "no line", false),
    ];
    for (key, folder, line, may) in lines {
        let taken = case.adds(key, &format!("{folder}/events.jsonl"), line)?;
        assert_eq!(taken.is_ok(), may, "{key}, {folder}, {line}: {taken:?}");
    }
    let names: [&str; 6] = [
        OWNER_WORD,
        &OWNER,
        &OWNER_NAME_WORD,
        &OWNER_LOGIN,
        &PANEL,
        WATCHER,
    ];
    for by in names {
        let line = format!(r#"{{"kind":"again","by":"{by}"}}"#);
        let taken = case.adds("developer", "gripes/events.jsonl", &line)?;
        assert!(
            matches!(taken, Err(NotHanded::Another { .. })),
            "{by}: {taken:?}"
        );
    }
    Ok(())
}

/// Breaks: ask the table for the lines of a task's current log alone; take a kind that no version writes; or let a member
/// answer in a role that it does not hold.
#[test]
fn each_log_of_a_task_has_its_own_kinds() -> Outcome {
    let case = Case::open()?;
    let step = |key: &str, body: &str| {
        format!(r#"{{"at":"{AT}","session":"local_{key}","row":"One",{body}}}"#)
    };
    let done = r#""kind":"done","step":"Build it""#;
    let sha = "a".repeat(40);
    let answer = |key: &str, body: &str| {
        format!(
            r#"{{"at":"{AT}","session":"local_{key}","url":"https://github.com/o/r/pull/7","sha":"{sha}",{body}}}"#
        )
    };
    let refused = r#""kind":"stricter","functions":[]"#;
    let asked = r#""kind":"review-asked","role":"security-auditor","questions":[]"#;
    let later = r#""kind":"of-later""#;
    for (key, name, line, may) in [
        ("developer", "steps.jsonl", step("developer", done), true),
        ("developer", "steps.jsonl", step("manager", done), false),
        ("developer", "steps.jsonl", step("developer", later), false),
        (
            "developer",
            "answers/o-r-7.jsonl",
            answer("developer", refused),
            true,
        ),
        (
            "developer",
            "answers/o-r-7.jsonl",
            answer("manager", refused),
            false,
        ),
        (
            "developer",
            "answers/o-r-7.jsonl",
            answer("developer", later),
            false,
        ),
        (
            "developer",
            "answers/o-r-7.jsonl",
            answer("developer", asked),
            false,
        ),
        ("aud-9", "answers/o-r-7.jsonl", answer("aud-9", asked), true),
        (
            "manager",
            "answers/o-r-7.jsonl",
            answer("manager", asked),
            true,
        ),
        ("manager", "api-history.jsonl", "{}".to_owned(), false),
        (
            "developer",
            "threads/o-r-7.md",
            "A message.".to_owned(),
            true,
        ),
    ] {
        let path = format!("{}/{name}", case.desk.task);
        let taken = case.adds(key, &path, &line)?;
        assert_eq!(taken.is_ok(), may, "{key}, {name}, {line}: {taken:?}");
    }
    Ok(())
}

/// Breaks: refuse a line that a write only takes along, a mark of a row under its new name or an answer from the task's
/// older file; or take one that nobody wrote.
#[test]
fn a_line_of_another_member_goes_along_as_it_stands() -> Outcome {
    let case = Case::open()?;
    let task = &case.desk.task;
    let mark = |row: &str, at: &str| {
        format!(
            r#"{{"at":"{at}","session":"local_aud-9","row":"{row}","kind":"done","step":"Build it"}}"#
        )
    };
    let taken_over = |from: &str| {
        format!(
            r#"{{"at":"{AT}","session":"local_developer","row":"New","kind":"written","steps":["Build it"],"was":["{task}/{from}"]}}"#
        )
    };
    fs::write(case.desk.path("steps.jsonl"), mark("Old", AT) + "\n")?;
    for (from, at, may) in [
        ("Old", AT, true),
        ("Old", "2026-12-01T10:00:00+00:00", false),
        ("Other", AT, false),
    ] {
        let lines = format!("{}\n{}", taken_over(from), mark("New", at));
        let taken = case.adds("developer", &format!("{task}/steps.jsonl"), &lines)?;
        assert_eq!(taken.is_ok(), may, "{from}, {at}: {taken:?}");
    }

    let answer = |sha: &str| {
        format!(
            r#"{{"at":"{AT}","session":"local_aud-9","url":"https://github.com/o/r/pull/7","sha":"{}","kind":"stricter","functions":[]}}"#,
            sha.repeat(40)
        )
    };
    fs::write(case.desk.path("answers.jsonl"), answer("a") + "\n")?;
    for (sha, may) in [("a", true), ("b", false)] {
        let path = format!("{task}/answers/o-r-7.jsonl");
        let taken = case.adds("developer", &path, &answer(sha))?;
        assert_eq!(taken.is_ok(), may, "{sha}: {taken:?}");
    }
    Ok(())
}

/// Break: let every member have the company merge without the owner, or say that his word did.
#[test]
fn only_a_manager_has_the_company_merge_without_the_owner() -> Outcome {
    let case = Case::open()?;
    let line = |key: &str, more: &str| {
        format!(
            r#"{{"v":1,"at":"{AT}","kind":"merges-without-owner","session":"local_{key}",{more}}}"#
        )
    };
    for (key, more, may) in [
        ("developer", r#""on":false"#, true),
        ("developer", r#""on":true"#, false),
        ("team-lead", r#""on":true"#, false),
        ("manager", r#""on":true"#, true),
        ("manager", r#""on":true,"word":"W-0001""#, false),
    ] {
        let taken = case.adds(key, &case.log(), &line(key, more))?;
        let kind = matches!(taken, Err(NotHanded::Kind { .. }));
        assert_eq!(
            (taken.is_ok(), kind),
            (may, !may),
            "{key}, {more}: {taken:?}"
        );
    }
    Ok(())
}

/// Break: let every member write a task's files whole.
#[test]
fn the_intake_is_the_manager_s_and_the_spec_a_lead_s() -> Outcome {
    let case = Case::open()?;
    for (key, name, may) in [
        ("developer", "plan.md", true),
        ("developer", "spec.md", false),
        ("team-lead", "spec.md", true),
        ("team-lead", "intake.md", false),
        ("manager", "intake.md", true),
        ("developer", "decisions.md", true),
        ("manager", "questions.md", false),
    ] {
        let taken = case.writes(key, name)?;
        assert_eq!(taken.is_ok(), may, "{key}, {name}: {taken:?}");
    }
    Ok(())
}
