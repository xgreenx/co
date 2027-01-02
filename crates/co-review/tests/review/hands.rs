//! Which member may hand in which line, whatever the command that made it says.

use std::{
    collections::BTreeSet,
    fs,
};

use co_core::{
    At,
    Body,
    ChangeName,
    ChangeOpened,
    ChangeShown,
    Event,
    InScope,
    Joined,
    LookOpened,
    LookTaken,
    Needed,
    PANEL,
    Pinned,
    PrHandedUp,
    PrRow,
    PrSettled,
    PrState,
    PrTagged,
    PrUntagged,
    PushLetGo,
    PushRef,
    ReviewEnded,
    ScopePlaces,
    StepTaken,
    TakeSaid,
    Taken,
    Verdict,
    VerdictAct,
    VersionMove,
    VersionTried,
    WATCHER,
    company::{
        OWNER,
        OWNER_NAME_WORD,
        OWNER_WORD,
    },
};
use co_fixtures::{
    github::OWNER_LOGIN,
    tasks::{
        AT,
        HEAD,
        REPO,
        URL,
        assigned,
        blocker,
        commit_id,
        pull,
        takes,
        verdict_of,
    },
};
use co_messages::answer::Asking;
use co_review::{
    company::{
        Company,
        CompanyError,
    },
    hands::{
        Giver,
        NotHanded,
    },
};
use co_store::{
    action::Action,
    log::LogRow as _,
    roster::{
        Answers,
        Assigned,
        Began,
        Change,
        Directory,
        Holds,
        Lent,
        Released,
        Session,
        Why,
    },
    store::Handed,
    task::{
        Task,
        Tasks as _,
        Telling,
    },
};
use serde_json::to_string;

use crate::fixture::{
    Desk,
    Outcome,
    Runs,
};

/// The members of a staffed task.
pub(crate) struct Case {
    pub(crate) desk: Desk,
    directory: Directory,
    /// The conversation that each asks from; none for the one that the staff log says.
    pub(crate) runs: Option<&'static str>,
}

impl Case {
    fn open() -> Outcome<Case> {
        let desk = Desk::open()?;
        desk.hire("aud-9", "security-auditor", "claude")?;
        desk.hire("arch-9", "architect", "claude")?;
        Case::of(desk)
    }

    /// The members that `desk` has now.
    pub(crate) fn of(desk: Desk) -> Outcome<Case> {
        let directory = Directory::load(desk.store().reading())?;
        Ok(Case {
            desk,
            directory,
            runs: None,
        })
    }

    /// Whether `key` may hand in `text` for the end of `path`.
    pub(crate) fn adds(
        &self,
        key: &str,
        path: &str,
        text: &str,
    ) -> Outcome<Result<(), NotHanded>> {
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
        self.hands_from(&format!("local_{key}"), key, added, replaced)
    }

    /// The same where `key` asks from the session `from`.
    fn hands_from(
        &self,
        from: &str,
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
            session: from.parse()?,
        };
        let giver = Giver {
            asking: &asking,
            directory: &self.directory,
            store: self.desk.store().reading(),
            conversation: &Runs(Session {
                id: member,
                claude: self.runs.map(str::to_owned),
            }),
        };
        Ok(giver.may(&handed))
    }

    /// The line of `body` in the task's log, by `key`.
    pub(crate) fn event(&self, key: &str, body: impl Into<Body>) -> Outcome<String> {
        let event = Event {
            at: AT.parse::<At>()?,
            session: format!("local_{key}"),
            body: body.into(),
        };
        Ok(event.to_json()?)
    }

    pub(crate) fn log(&self) -> String {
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

/// Break: go by who gives a verdict in every other role, and a manager writes the owner's as a subagent's.
#[test]
fn no_member_hands_in_the_owners_verdict() -> Outcome {
    let case = Case::open()?;
    for key in ["developer", "manager"] {
        for by in [key.to_owned(), "owner".to_owned()] {
            let yes = Verdict {
                name: "Ada".to_owned(),
                ..verdict("owner")
            };
            let line = Event {
                at: AT.parse::<At>()?,
                session: match by == key {
                    true => format!("local_{key}"),
                    false => by,
                },
                body: yes.into(),
            };
            let refused = case.adds(key, &case.log(), &line.to_json()?)?;
            assert!(refused.is_err(), "{key}");
        }
    }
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
        let handed = PrHandedUp {
            url: URL.parse::<ChangeName>()?.into(),
            why: Some("it decides how names work".to_owned()),
        };
        for line in [assigned, case.event(key, gone)?, case.event(key, handed)?] {
            let taken = case.adds(key, &case.log(), &line)?;
            assert_eq!(taken.is_ok(), may, "{key}: {taken:?}");
        }
    }
    let ended = ReviewEnded {
        url: pull(URL),
        head: commit_id(HEAD),
    };
    // It takes the place of every review.
    let tried = VersionTried {
        url: URL.parse::<ChangeName>()?.into(),
        head: commit_id(HEAD),
        moves: VersionMove {
            of: "acme/co".parse()?,
            from: commit_id("a"),
            to: commit_id("b"),
            back: false,
        },
        fails: None,
    };
    for line in [
        cancelled.to_owned(),
        case.event("manager", ended)?,
        case.event("manager", tried)?,
    ] {
        let refused = case.adds("manager", &case.log(), &line)?;
        assert!(refused.is_err(), "{refused:?}");
    }
    Ok(())
}

/// Each command that a task's team lead may give beside its manager, as the daemon applies it. Break: name a manager alone for
/// a kind whose command takes a lead's word, and the daemon refuses what the command let pass.
#[test]
fn the_daemon_takes_what_a_command_lets_a_lead_say_of_a_task() -> Outcome {
    type Says = fn(&mut Company<'_>, &str) -> Result<Task, CompanyError>;
    let commands: [(&str, Says); 5] = [
        ("title", |co, task| co.retitle(task, "Buy seeds")),
        ("released", |co, task| co.tell(task, Telling::Released)),
        ("kept back", |co, task| co.tell(task, Telling::KeptBack)),
        ("needed", |co, task| {
            co.needed(task, Some("the row Menu asks for it".to_owned()))
        }),
        ("unsure", |co, task| co.needed(task, None)),
    ];
    for (key, giver) in [
        ("team-lead", "local_team-lead"),
        ("manager", "local_manager"),
    ] {
        for (name, says) in commands {
            let mut desk = Desk::open()?;
            desk.applied_for(giver)?;
            let said = says(&mut desk.co(key), &desk.task);
            assert!(said.is_ok(), "{key}, {name}: {:?}", said.err());
        }
    }
    let case = Case::open()?;
    let line = case.event("developer", Needed { because: None })?;
    let refused = case.adds("developer", &case.log(), &line)?;
    assert!(
        matches!(refused, Err(NotHanded::Kind { .. })),
        "{refused:?}"
    );
    Ok(())
}

/// Breaks: read no line outside the tasks; take a member's name for a program's; let the owner's name pass; or take the
/// conversation that the owner typed a message in for who hands it in.
#[test]
fn a_line_of_another_log_names_nobody_else() -> Outcome {
    let mut case = Case::open()?;
    case.desk.write_as("developer", takes("Menu"))?;
    case.runs = Some("c-1");
    let moved = |by: &str| {
        format!(
            r#"{{"v":1,"kind":"moved","id":"N-0001","at":"{AT}","by":"{by}","to":{{"kind":"ended","why":"refused"}},"because":"It is over."}}"#
        )
    };
    let again = |by: &str| {
        format!(
            r#"{{"v":1,"kind":"again","id":"G-0001","opens":false,"at":"{AT}","by":"{by}","text":"The queue is long."}}"#
        )
    };
    let over = format!(
        r#"{{"v":1,"kind":"ended","id":"G-0001","at":"{AT}","by":"manager","how":"no","reason":"It is over."}}"#
    );
    let confirmed = |by: &str| {
        format!(r#"{{"v":1,"kind":"confirmed","id":"P-0001","by":"{by}","at":"{AT}"}}"#)
    };
    let agreed = |by: &str| {
        format!(
            r#"{{"v":1,"kind":"agreed","source":".tasks/T-0001/intake.md:1","by":"{by}","at":"{AT}"}}"#
        )
    };
    let corrected = format!(
        r#"{{"v":1,"kind":"corrected","id":"P-0001","at":"{AT}","said":"2026-12-17T10:00Z"}}"#
    );
    let tied = |by: &str| {
        format!(
            r#"{{"v":1,"kind":"tied","id":"P-0001","to":{{"message":"0a1b2c3d-0000-4000-8000-000000000001","session":"c-1","sent":"{AT}","longer":3}},"by":"{by}","at":"{AT}"}}"#
        )
    };
    let message = |more: &str| {
        format!(
            r#"{{"v":1,"kind":"message","id":"0a1b2c3d-0000-4000-8000-000000000001","session":"5e6f7a8b-9c0d-4e1f-8a2b-3c4d5e6f7a8b","at":"{AT}","text":"Sell tea."{more}}}"#
        )
    };
    let hired = format!(
        r#"{{"v":1,"kind":"hired","at":"{AT}","session":"local_new","name":"x","role":"developer","harness":"claude"}}"#
    );
    let began = |key: &str| {
        format!(
            r#"{{"v":1,"kind":"began","at":"{AT}","session":"local_{key}","conversation":"c-1","empty":true}}"#
        )
    };
    let holds = |key: &str| {
        format!(
            r#"{{"v":1,"kind":"holds","at":"{AT}","session":"local_{key}","conversation":"c-1","actions":["developer/work/T-0001/Menu"]}}"#
        )
    };
    let rest = |by: &str| {
        format!(
            r#"{{"v":1,"kind":"rest","at":"{AT}","name":"dev-x","by":"{by}","why":"Its plan is used up."}}"#
        )
    };
    let called = |by: &str| {
        format!(r#"{{"v":1,"kind":"rest-end","at":"{AT}","name":"dev-x","by":"{by}"}}"#)
    };
    let judged = format!(
        r#"{{"v":1,"kind":"judged","id":"P-0001","why":"built","by":"judge","at":"{AT}"}}"#
    );
    let fits = |by: &str| {
        format!(
            r#"{{"v":1,"kind":"fits","difference":"P-0001/d1","decision":"P-0002","by":"{by}","at":"{AT}"}}"#
        )
    };
    let seconded = |by: &str| {
        format!(
            r#"{{"v":1,"kind":"seconded","finding":"P-0001/f1","by":"{by}","at":"{AT}"}}"#
        )
    };
    let read = format!(
        r#"{{"v":1,"kind":"read","order":"P-0001","row":{{"row":"T-0001/Menu"}},"at":"{AT}"}}"#
    );
    let lines = [
        // What a reader found of a row is the daemon's word alone.
        ("team-lead", "decisions", read.clone(), false),
        ("manager", "decisions", read, false),
        ("developer", "decisions", seconded("developer"), false),
        ("team-lead", "decisions", seconded("team-lead"), true),
        ("team-lead", "decisions", seconded("manager"), false),
        ("developer", "decisions", fits("developer"), false),
        ("team-lead", "decisions", fits("team-lead"), true),
        ("team-lead", "decisions", fits("manager"), false),
        // What a decision was judged to be is the daemon's word alone.
        ("developer", "decisions", judged.clone(), false),
        ("manager", "decisions", judged, false),
        ("developer", "notes", moved("local_developer"), true),
        ("developer", "notes", moved("aud-9"), false),
        ("developer", "notes", moved("reader"), true),
        ("developer", "gripes", again("local_developer"), true),
        ("developer", "gripes", again("owner"), false),
        ("manager", "gripes", over.clone(), true),
        ("developer", "gripes", over, false),
        ("developer", "decisions", confirmed("manager"), false),
        ("developer", "decisions", confirmed("developer"), false),
        ("team-lead", "decisions", confirmed("team-lead"), true),
        ("developer", "decisions", agreed("developer"), false),
        ("team-lead", "decisions", agreed("team-lead"), true),
        ("team-lead", "decisions", corrected.clone(), false),
        ("manager", "decisions", corrected, true),
        ("team-lead", "decisions", tied("team-lead"), false),
        ("manager", "decisions", tied("manager"), true),
        ("developer", "decisions", message(""), false),
        ("team-lead", "decisions", message(""), false),
        ("manager", "decisions", message(""), true),
        ("manager", "decisions", message(r#","by":"aud-9""#), false),
        ("developer", "staff", hired.clone(), false),
        ("manager", "staff", hired, true),
        ("team-lead", "staff", rest("team-lead"), true),
        ("team-lead", "staff", called("team-lead"), true),
        ("manager", "staff", rest("manager"), true),
        ("manager", "staff", called("manager"), true),
        ("team-lead", "staff", rest("aud-9"), false),
        ("team-lead", "staff", called("aud-9"), false),
        ("developer", "staff", rest("developer"), false),
        ("developer", "staff", called("developer"), false),
        ("developer", "staff", began("developer"), true),
        ("developer", "staff", began("manager"), false),
        ("developer", "staff", holds("developer"), true),
        ("developer", "staff", holds("manager"), false),
        ("manager", "messages", again("manager"), false),
        ("developer", "notes", "no line".to_owned(), false),
    ];
    for (key, folder, line, may) in lines {
        let taken = case.adds(key, &format!("{folder}/events.jsonl"), &line)?;
        assert_eq!(taken.is_ok(), may, "{key}, {folder}, {line}: {taken:?}");
    }
    let names: [&str; 6] = [
        OWNER_WORD,
        &OWNER,
        &OWNER_NAME_WORD,
        OWNER_LOGIN,
        &PANEL,
        WATCHER,
    ];
    for by in names {
        let taken = case.adds("developer", "gripes/events.jsonl", &again(by))?;
        assert!(
            matches!(taken, Err(NotHanded::Another { .. })),
            "{by}: {taken:?}"
        );
    }
    Ok(())
}

/// Breaks: ask the table for the lines of a task's current log alone; take a kind that no version writes; let a member
/// answer in a role that it does not hold; or take a reason about a kept check by another member.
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
    let reason = r#""kind":"answered","answers":[]"#;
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
        (
            "developer",
            "kept-answers/o-r-7.jsonl",
            answer("developer", reason),
            true,
        ),
        (
            "developer",
            "kept-answers/o-r-7.jsonl",
            answer("manager", reason),
            false,
        ),
        (
            "developer",
            "kept-answers/o-r-7.jsonl",
            answer("developer", later),
            false,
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

/// Break: take a line by its kind and its writer alone; the log then reads for nobody any more.
#[test]
fn a_line_that_its_log_cannot_read_is_taken_from_nobody() -> Outcome {
    let case = Case::open()?;
    for (key, folder, line) in [
        (
            "developer",
            "staff",
            r#"{"kind":"began","session":"local_developer"}"#,
        ),
        ("manager", "staff", r#"{"v":1,"kind":"of-later"}"#),
        ("manager", "order", r#"{"v":1,"kind":"of-later"}"#),
        (
            "developer",
            "notes",
            r#"{"v":1,"kind":"moved","by":"reader"}"#,
        ),
        (
            "developer",
            "gripes",
            r#"{"v":1,"kind":"again","by":"developer"}"#,
        ),
        ("developer", "reminders", r#"{"v":1,"kind":"done"}"#),
        ("team-lead", "decisions", r#"{"v":1,"kind":"confirmed"}"#),
    ] {
        let taken = case.adds(key, &format!("{folder}/events.jsonl"), line)?;
        assert!(
            matches!(taken, Err(NotHanded::Unread { .. })),
            "{folder}, {line}: {taken:?}"
        );
    }
    Ok(())
}

/// Breaks: let a member hand in a tag for what a change holds; let its author, or a role it did not call, take such a tag
/// back, or a reviewer one of a team lead; or refuse the reviewer it called.
#[test]
fn a_tag_for_what_a_change_holds_is_the_daemon_s_and_whom_it_called_takes_it_back()
-> Outcome {
    let case = Case::open()?;
    let tag = |importance: &str, role: &str, holds: ScopePlaces| PrTagged {
        url: pull(URL).into(),
        importance: importance.to_owned(),
        groups: vec![vec![role.to_owned()]],
        holds,
        without: Vec::new(),
    };
    let untag = |importance: &str| PrUntagged {
        url: pull(URL).into(),
        importance: importance.to_owned(),
        reason: Some("a test's own row".to_owned()),
    };
    let places = ScopePlaces(vec![InScope {
        scope: "stored-shape".parse()?,
        file: "src/net.rs".to_owned(),
        line: Some(1),
        lines: 1,
        texts: None,
    }]);
    let held = tag("guarded", "security-auditor", places.clone());
    for key in ["developer", "team-lead", "manager"] {
        let line = case.event(key, held.clone())?;
        let handed = case.adds(key, &case.log(), &line)?;
        assert!(
            matches!(handed, Err(NotHanded::Kind { .. })),
            "{key}: {handed:?}"
        );
    }
    case.desk.write_as("manager", held)?;
    case.desk
        .write_as("manager", tag("peer", "developer", places))?;
    let of_lead = tag("security", "security-auditor", ScopePlaces::default());
    case.desk.write_as("manager", of_lead)?;
    for (key, importance, may) in [
        ("aud-9", "guarded", true),
        ("team-lead", "guarded", true),
        ("developer", "guarded", false),
        ("peer", "guarded", false),
        // Its author, though of the role.
        ("developer", "peer", false),
        ("aud-9", "security", false),
        ("team-lead", "security", true),
    ] {
        let line = case.event(key, untag(importance))?;
        let handed = case.adds(key, &case.log(), &line)?;
        assert!(
            match may {
                true => handed.is_ok(),
                false => matches!(handed, Err(NotHanded::Theirs { .. })),
            },
            "{key}, {importance}: {handed:?}"
        );
    }
    Ok(())
}

/// Break: let a member of a lead's role hand in what takes a role off a design.
#[test]
fn a_role_that_a_design_calls_goes_by_the_manager_s_hand_alone() -> Outcome {
    let case = Case::open()?;
    let seat = "design:security-auditor";
    let tagged = PrTagged {
        url: pull(URL).into(),
        importance: seat.to_owned(),
        groups: vec![vec!["security-auditor".to_owned()]],
        holds: ScopePlaces::default(),
        without: Vec::new(),
    };
    case.desk.write_as("manager", tagged)?;
    for reason in [None, Some("no key is near it".to_owned())] {
        let untagged = PrUntagged {
            url: pull(URL).into(),
            importance: seat.to_owned(),
            reason,
        };
        for key in ["manager", "team-lead", "aud-9", "developer"] {
            let line = case.event(key, untagged.clone())?;
            let handed = case.adds(key, &case.log(), &line)?;
            assert_eq!(handed.is_ok(), key == "manager", "{key}: {handed:?}");
        }
    }
    Ok(())
}

/// Breaks: let a lead write the tag of a design's role anew with no role, another one or one more, and the named one is
/// gone or need not come; or refuse the tag that names its own.
#[test]
fn the_tag_of_a_design_s_role_calls_that_role_and_no_other() -> Outcome {
    let case = Case::open()?;
    let group = |roles: &[&str]| -> Vec<String> {
        roles.iter().map(|&role| role.to_owned()).collect()
    };
    let (own, other) = ("security-auditor", "developer");
    for (groups, may) in [
        (vec![group(&[own])], true),
        (vec![], false),
        (vec![group(&[other])], false),
        (vec![group(&[own, other])], false),
        (vec![group(&[own]), group(&[other])], false),
    ] {
        let tagged = PrTagged {
            url: pull(URL).into(),
            importance: format!("design:{own}"),
            groups,
            holds: ScopePlaces::default(),
            without: Vec::new(),
        };
        let line = case.event("team-lead", tagged.clone())?;
        let handed = case.adds("team-lead", &case.log(), &line)?;
        assert_eq!(handed.is_ok(), may, "{:?}: {handed:?}", tagged.groups);
    }
    Ok(())
}

/// Breaks: let a member end or let go another's row, or settle what an architect said of it; end a blocker that is another
/// role's; or refuse the row's own member.
#[test]
fn a_row_and_a_blocker_are_ended_by_whose_they_are() -> Outcome {
    let case = Case::open()?;
    fs::write(
        case.desk.path("plan.md"),
        "| row | owner | files | after | state |\n|---|---|---|---|---|\n\
         | One: a row | local_developer | o/r | | open |\n",
    )?;
    case.desk.write_as("manager", blocker("B1", "a key"))?;
    let to = case.desk.store().load(&case.desk.task)?;
    let to = to.blockers["B1"].body.to.clone();
    let finished = r#""kind":"finished","row":"One","results":[]"#;
    let left = r#""kind":"left","name":"x","row":"One","waits":[],"done":"","left":"","tried":"","known":"","changes":"""#;
    let resolved = r#""kind":"resolved","blocker":"B1","decision":"Go.""#;
    let unknown = r#""kind":"resolved","blocker":"B9","decision":"Go.""#;
    let shape = r#""kind":"shape-settled","row":"One""#;
    for (key, rest, may) in [
        ("aud-9", shape, false),
        ("arch-9", shape, true),
        ("arch-9", finished, false),
        ("aud-9", finished, false),
        ("team-lead", finished, true),
        ("aud-9", left, false),
        ("aud-9", resolved, to == "security-auditor"),
        ("manager", resolved, true),
        ("manager", unknown, false),
    ] {
        let line = format!(r#"{{"v":1,"at":"{AT}","session":"local_{key}",{rest}}}"#);
        let handed = case.adds(key, &case.log(), &line)?;
        assert_eq!(handed.is_ok(), may, "{key}, {rest}: {handed:?}");
        assert!(
            may || matches!(handed, Err(NotHanded::Theirs { .. })),
            "{key}, {rest}: {handed:?}"
        );
    }
    let look = LookOpened {
        row: "One".to_owned(),
        requests: BTreeSet::from(["https://github.com/o/r/pull/7".parse()?]).into(),
    };
    case.desk.write_as("manager", look)?;
    let look = LookTaken {
        row: "One".to_owned(),
        name: "aud-9".to_owned(),
    };
    case.desk.write_as("aud-9", look)?;
    for rest in [finished, left] {
        let line = format!(r#"{{"v":1,"at":"{AT}","session":"local_aud-9",{rest}}}"#);
        let handed = case.adds("aud-9", &case.log(), &line)?;
        assert!(
            handed.is_err(),
            "a look of an older log gives no row: {rest}"
        );
    }
    let owner = case.directory.name_of(&"local_developer".parse()?);
    let plan = case
        .desk
        .file("plan.md")
        .replace("local_developer", &owner.to_string());
    fs::write(case.desk.path("plan.md"), plan)?;
    for rest in [finished, left] {
        let line = format!(r#"{{"v":1,"at":"{AT}","session":"local_developer",{rest}}}"#);
        assert_eq!(
            case.adds("developer", &case.log(), &line)?,
            Ok(()),
            "{rest}"
        );
    }
    Ok(())
}

/// Breaks: let a line make its giver a task's manager, or somebody else; put a member off its task; take a step that a lead
/// takes; or take a line that no command writes.
#[test]
fn no_line_gives_its_giver_a_role() -> Outcome {
    let case = Case::open()?;
    let created = r#""kind":"created","title":"Mine","repos":["o/r"]"#;
    let unassigned = r#""kind":"unassigned","member":"local_team-lead""#;
    let taken = |role: &str, member: &str| {
        format!(
            r#""kind":"taken","role":"{role}","member":"local_{member}","name":"{member}","row":"One""#
        )
    };
    let step = |step: &str, note: &str| {
        format!(r#""kind":"step","step":"{step}","note":"{note}""#)
    };
    let feature = r#""kind":"feature-said","names":[]"#;
    let offered = |member: &str| {
        format!(r#""kind":"piece-named","member":"local_{member}","row":"One""#)
    };
    let helped = |name: &str| {
        format!(
            r#""kind":"pr-helped","url":"https://github.com/o/r/pull/7","name":"{name}","what":"merged main in","minutes":10"#
        )
    };
    let kept = |auditor: &str| format!(r#""kind":"kept-back","auditor":"{auditor}""#);
    for (key, rest, may) in [
        ("developer", created.to_owned(), false),
        ("manager", created.to_owned(), true),
        ("team-lead", unassigned.to_owned(), false),
        ("manager", unassigned.to_owned(), true),
        ("developer", taken("developer", "developer"), true),
        ("developer", taken("manager", "developer"), false),
        (
            "developer",
            taken("developer", "developer") + r#","word":"W-0009""#,
            false,
        ),
        ("developer", taken("developer", "aud-9"), false),
        ("aud-9", taken("security-auditor", "aud-9"), true),
        ("developer", step("execution", "auto: linked"), true),
        ("developer", step("execution", "go"), false),
        ("team-lead", step("execution", "go"), true),
        ("team-lead", step("done", "over"), false),
        ("manager", step("done", "over"), true),
        ("developer", kept("aud-9"), false),
        ("aud-9", kept("aud-9"), true),
        ("team-lead", kept("aud-9"), false),
        ("manager", r#""kind":"standing""#.to_owned(), false),
        ("developer", offered("developer"), true),
        (
            "developer",
            r#""kind":"learned-owed","members":[]"#.to_owned(),
            true,
        ),
        ("developer", feature.to_owned(), false),
        ("team-lead", feature.to_owned(), true),
        ("developer", offered("aud-9"), false),
        ("aud-9", helped("aud-9"), true),
        ("developer", helped("aud-9"), false),
    ] {
        let line = format!(r#"{{"v":1,"at":"{AT}","session":"local_{key}",{rest}}}"#);
        let handed = case.adds(key, &case.log(), &line)?;
        assert_eq!(handed.is_ok(), may, "{key}, {rest}: {handed:?}");
    }
    Ok(())
}

/// Breaks: leave the end of such a task to a manager, whatever the command says; take one that does not say why; or let a lead
/// of another task end it, or this one's a task that somebody opened.
#[test]
fn a_lead_hands_in_the_end_of_a_review_that_co_opened() -> Outcome {
    let desk = Desk::open()?;
    let commit = commit_id(HEAD);
    desk.write_as("manager", Pinned { commit })?;
    desk.hire("lead-9", "team-lead", "claude")?;
    let review = desk.reviews("bo", "Keys")?.ok_or("a task")?.id;
    let case = Case::of(desk)?;
    for (key, task, note, may) in [
        ("team-lead", &review, "stopped: not now", true),
        ("manager", &review, "stopped: not now", true),
        ("team-lead", &review, "stopped: ", false),
        ("team-lead", &review, "", false),
        ("lead-9", &review, "stopped: not now", false),
        ("developer", &review, "stopped: not now", false),
        ("team-lead", &case.desk.task, "stopped: not now", false),
    ] {
        let taken = StepTaken {
            step: "done".to_owned(),
            note: note.to_owned(),
        };
        let line = case.event(key, taken)?;
        let handed = case.adds(key, &format!("{task}/events.jsonl"), &line)?;
        assert_eq!(handed.is_ok(), may, "{key}, {task}, {note:?}: {handed:?}");
    }
    Ok(())
}

/// Breaks: refuse the conversations that a handover keeps for the manager before; or let another member write them.
#[test]
fn a_manager_alone_keeps_a_conversation_of_another() -> Outcome {
    let case = Case::open()?;
    let line = |by: &str| {
        format!(
            r#"{{"v":1,"at":"{AT}","session":"local_{by}","kind":"joined","claude_session":"0b2f4c1e-0000-4000-8000-000000000001"}}"#
        )
    };
    for (key, by, may) in [
        ("manager", "aud-9", true),
        ("manager", "manager", true),
        ("developer", "developer", false),
        ("developer", "manager", false),
    ] {
        let handed = case.adds(key, &case.log(), &line(by))?;
        assert_eq!(handed.is_ok(), may, "{key}, {by}: {handed:?}");
    }
    Ok(())
}

/// Breaks: refuse a company its first task; or give a new task's texts to every member.
#[test]
fn a_task_and_its_texts_are_a_manager_s_but_in_a_new_company() -> Outcome {
    let mut case = Case::open()?;
    let text = |case: &Case, key: &str| case.adds(key, "T-0009/intake.md", "His words.");
    assert!(text(&case, "developer")?.is_err());
    assert_eq!(text(&case, "manager")?, Ok(()));
    let line = format!(
        r#"{{"v":1,"at":"{AT}","session":"local_new","kind":"created","title":"First","repos":["o/r"]}}"#
    );
    let first = |case: &Case| case.adds("new", "T-0001/events.jsonl", &line);
    case.directory = Directory::default();
    assert!(first(&case)?.is_err(), "a task stands, whoever manages it");
    case.desk = Desk::empty()?;
    assert_eq!(first(&case)?, Ok(()));
    assert_eq!(text(&case, "new")?, Ok(()));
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

/// A change that a pull request shows ends by either of its names. Breaks: let a member say that a change is merged, which
/// moves no main branch; or refuse each that is named by its number.
#[test]
fn a_change_without_a_pull_request_ends_by_the_daemon_alone() -> Outcome {
    let case = Case::open()?;
    let hands = |key: &str, url: ChangeName| {
        let state = PrState::Merged;
        case.adds(
            key,
            &case.log(),
            &case.event(
                key,
                PrSettled {
                    url: url.into(),
                    state,
                },
            )?,
        )
    };
    for key in ["developer", "team-lead", "manager"] {
        let taken = hands(key, "C-0001".parse()?)?;
        assert!(matches!(taken, Err(NotHanded::Kind { .. })), "{taken:?}");
        hands(key, URL.parse()?)??;
    }
    let change = "C-0001".parse()?;
    let opened = ChangeOpened {
        change,
        repo: REPO.parse()?,
        branch: "brakes".to_owned(),
        base: commit_id("b"),
        head: commit_id(HEAD),
    };
    case.desk.write_as("developer", opened)?;
    let url = pull(&format!("https://github.com/{REPO}/pull/4"));
    case.desk
        .write_as("developer", ChangeShown { change, url })?;
    hands("developer", "C-0001".parse()?)??;
    Ok(())
}

/// The daemon takes the record of a change by the rules of the command, whoever wrote the line. Breaks: take one of either
/// kind unread; or drop any one of the checks.
#[test]
fn a_change_is_opened_and_shown_by_its_author_alone() -> Outcome {
    let case = Case::open()?;
    let opened = |number: &str, branch: &str| -> Outcome<ChangeOpened> {
        Ok(ChangeOpened {
            change: number.parse()?,
            repo: REPO.parse()?,
            branch: branch.to_owned(),
            base: commit_id("b"),
            head: commit_id(HEAD),
        })
    };
    let hands =
        |key: &str, body: Body| case.adds(key, &case.log(), &case.event(key, body)?);
    let why = |taken: Result<(), NotHanded>| match taken {
        Err(NotHanded::Change { why }) => why,
        other => format!("{other:?}"),
    };
    hands("developer", opened("C-0001", "brakes")?.into())??;
    assert_eq!(
        why(hands("developer", opened("C-0002", "brakes")?.into())?),
        "branch brakes is C-0001, and not C-0002."
    );
    assert!(why(hands("developer", opened("C-0001", "main")?.into())?).contains("main"));
    case.desk
        .write_as("developer", opened("C-0001", "brakes")?)?;
    let author = case.directory.name_of(&"local_developer".parse()?);
    assert_eq!(
        why(hands("peer", opened("C-0001", "brakes")?.into())?),
        format!(
            "branch brakes is C-0001, which {author} opened: its author alone opens it again. Your own branch needs another name: `git branch -m <name>`."
        )
    );

    let shows = |number: &str, url: &str| -> Outcome<Body> {
        Ok(ChangeShown {
            change: number.parse()?,
            url: pull(url),
        }
        .into())
    };
    let link = format!("https://github.com/{REPO}/pull/4");
    hands("developer", shows("C-0001", &link)?)??;
    assert_eq!(
        why(hands("peer", shows("C-0001", &link)?)?),
        format!("{author} opened C-0001: its author alone links its pull request.")
    );
    let away = "https://github.com/o/r/pull/4";
    assert_eq!(
        why(hands("developer", shows("C-0001", away)?)?),
        format!("{away} is not in {REPO}, the repository of C-0001.")
    );
    assert_eq!(
        why(hands("developer", shows("C-0002", &link)?)?),
        format!("C-0002 is no open change of {}.", case.desk.task)
    );
    case.desk.write_as("developer", shows("C-0001", &link)?)?;
    let second = format!("https://github.com/{REPO}/pull/5");
    assert_eq!(
        why(hands("developer", shows("C-0001", &second)?)?),
        format!("{link} shows C-0001: a change has one pull request.")
    );
    Ok(())
}

/// A Claude session that joined as a member writes its own id into its lines. Breaks: know the asking member by its own id
/// alone, or by its session alone; or take the line of a joined session from another member.
#[test]
fn an_author_hands_in_from_a_session_that_joined_as_it() -> Outcome {
    let second = "0b2f4c1e-0000-4000-8000-000000000002";
    let desk = Desk::open()?;
    let joined = Joined {
        claude_session: second.to_owned(),
    };
    desk.write_as("developer", joined)?;
    let case = Case::of(desk)?;
    let opened = || -> Outcome<ChangeOpened> {
        Ok(ChangeOpened {
            change: "C-0001".parse()?,
            repo: REPO.parse()?,
            branch: "brakes".to_owned(),
            base: commit_id("b"),
            head: commit_id(HEAD),
        })
    };
    let line = |by: &str| -> Outcome<String> {
        let event = Event {
            at: AT.parse::<At>()?,
            session: by.to_owned(),
            body: opened()?.into(),
        };
        Ok(to_string(&[(
            case.log(),
            format!("{}\n", event.to_json()?),
        )])?)
    };
    for by in [second, "local_developer"] {
        let taken = case.hands_from(second, "developer", &line(by)?, "[]")?;
        assert_eq!(taken, Ok(()), "{by}");
    }
    let refused = case.hands("peer", &line(second)?, "[]")?;
    assert!(
        matches!(refused, Err(NotHanded::Another { .. })),
        "{refused:?}"
    );

    // The author that opened it from its first session is the same one in the second.
    case.desk.write_as("developer", opened()?)?;
    let again = case.hands_from(second, "developer", &line(second)?, "[]")?;
    assert_eq!(again, Ok(()));
    Ok(())
}

/// Breaks: take a member's word that its conversation begins later than now, or that the daemon laid one in its chat, which ends a
/// person's stop, or lent it one, by which it speaks of the pieces of others.
#[test]
fn a_member_hands_in_no_moment_to_come_and_no_word_of_the_daemon() -> Outcome {
    let case = Case::open()?;
    let line = r#"{"at":"2099-01-01T00:00:00+00:00","kind":"began","session":"local_developer","conversation":"00000000-0000-4000-8000-00000000c1ea","empty":true}"#;
    let taken = case.adds("developer", "staff/events.jsonl", line)?;
    assert!(taken.is_err(), "{taken:?}");
    let laid =
        r#"{"at":"2026-12-17T10:00:00+00:00","kind":"laid","session":"local_developer"}"#;
    let lent = r#"{"at":"2026-12-17T10:00:00+00:00","kind":"lent","session":"local_developer","folder":"/dev","actions":["developer/work/T-0001/A"]}"#;
    for line in [laid, lent] {
        let taken = case.adds("developer", "staff/events.jsonl", line)?;
        assert!(taken.is_err(), "{taken:?}");
    }
    Ok(())
}

/// Breaks: take the word of the command that it is a review apart from the work; or let a conversation give it that knows more
/// than the review.
#[test]
fn a_review_is_handed_in_from_a_conversation_without_the_work() -> Outcome {
    let desk = Desk::open()?;
    desk.write_as("developer", takes("Menu"))?;
    let named = PrRow {
        url: pull(URL).into(),
        row: "Menu".into(),
        beside: Vec::new(),
    };
    desk.write_as("developer", named)?;
    let of_row = format!("developer/work/{}/Menu", desk.task);
    let of_review = Action::review("developer", pull(URL).into()).to_string();
    let case = Case::of(desk)?;
    let given = |act| Verdict {
        act: Some(act),
        ..verdict("developer")
    };
    let hands = |key: &str, act| -> Outcome<Result<(), NotHanded>> {
        case.adds(key, &case.log(), &case.event(key, given(act))?)
    };
    let knows = |conversation: &str, actions: &[&str], begun| -> Outcome {
        let (at, session) = (AT.parse::<At>()?, "local_developer".to_owned());
        let began = Began {
            at,
            session: session.clone(),
            conversation: conversation.to_owned(),
            empty: true,
        };
        case.desk.staff(Change::Began(began))?;
        let actions = actions.iter().map(|action| action.parse());
        case.desk.staff(Change::Holds(Holds {
            at,
            session,
            conversation: conversation.to_owned(),
            actions: actions.collect::<Result<_, _>>()?,
            begun,
            given: Vec::new(),
        }))
    };
    let own = Err(NotHanded::NotApart(URL.to_owned()));
    assert_eq!(
        hands("developer", VerdictAct::Review)?,
        own,
        "none is known"
    );
    knows("c-1", &[&of_row], true)?;
    assert_eq!(hands("developer", VerdictAct::Review)?, own);
    assert_eq!(
        hands("developer", VerdictAct::Work)?,
        Ok(()),
        "a self-review"
    );
    knows("c-1", &[&of_row, &of_review], true)?;
    assert_eq!(
        hands("developer", VerdictAct::Review)?,
        own,
        "it knows both"
    );
    knows("c-2", &[&of_review], false)?;
    assert_eq!(
        hands("developer", VerdictAct::Review)?,
        own,
        "a take says nothing of what it held"
    );
    let head = "a".repeat(40);
    let compared = format!(
        r#"{{"at":"{AT}","session":"local_developer","url":"{URL}","sha":"{head}","kind":"sides-answered","role":"developer","act":"review","answers":[]}}"#
    );
    let answers = format!("{}/answers/acme-shop-9.jsonl", case.desk.task);
    assert_eq!(case.adds("developer", &answers, &compared)?, own);
    knows("c-3", &[&of_review], true)?;
    assert_eq!(hands("developer", VerdictAct::Review)?, Ok(()));
    assert_eq!(case.adds("developer", &answers, &compared)?, Ok(()));
    case.desk.staff(Change::Lent(Lent {
        at: AT.parse()?,
        session: "local_developer".to_owned(),
        folder: "/dev".to_owned(),
        actions: vec![of_row.parse()?],
    }))?;
    assert_eq!(
        hands("developer", VerdictAct::Review)?,
        own,
        "the lent conversation knows the work"
    );
    Ok(())
}

/// Breaks: go by the conversation that the log names, whose line each member hands in for its own chat; or leave the daemon's word
/// with a conversation that another chat took over.
#[test]
fn an_author_points_at_no_conversation_that_was_begun_for_a_review() -> Outcome {
    for (whose, runs) in [
        ("local_developer", "c-work"),
        ("local_peer", "c-work"),
        ("local_peer", "c-review"),
    ] {
        let desk = Desk::open()?;
        desk.write_as("developer", takes("Menu"))?;
        let named = PrRow {
            url: pull(URL).into(),
            row: "Menu".into(),
            beside: Vec::new(),
        };
        desk.write_as("developer", named)?;
        let mut case = Case::of(desk)?;
        case.runs = Some(runs);
        case.desk.begins_review(
            whose.trim_start_matches("local_"),
            "developer",
            &pull(URL),
        )?;
        let points = Change::Began(Began {
            at: AT.parse::<At>()?,
            session: "local_developer".to_owned(),
            conversation: "c-review".to_owned(),
            empty: false,
        });
        let line = points.line()?;
        let taken = case.adds("developer", "staff/events.jsonl", &line)?;
        assert_eq!(taken.is_ok(), runs == "c-review", "{runs}: {taken:?}");
        // One of a line that an older version took.
        case.desk.staff(points)?;
        let review = Verdict {
            act: Some(VerdictAct::Review),
            ..verdict("developer")
        };
        let review = case.event("developer", review)?;
        assert_eq!(
            case.adds("developer", &case.log(), &review)?,
            Err(NotHanded::NotApart(URL.to_owned())),
            "{whose} {runs}"
        );
    }
    Ok(())
}

/// Breaks: take a member's word on what another conversation knows, such as one that a person closed; or on a row that another
/// member took last, or nobody did, and whoever goes on with it gets this one's conversation.
#[test]
fn a_member_tells_of_its_own_rows_in_the_conversation_that_it_runs() -> Outcome {
    let desk = Desk::open()?;
    for row in ["Menu", "Bell"] {
        desk.write_as("developer", takes(row))?;
    }
    let anothers = Taken {
        role: "developer".to_owned(),
        member: "local_peer".to_owned(),
        name: "dry-peer".to_owned(),
        row: "Bell".to_owned(),
        repos: Vec::new(),
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    };
    desk.write_as("peer", anothers)?;
    let mut case = Case::of(desk)?;
    let hands = |case: &Case, conversation: &str, rows: &[&str]| -> Outcome<bool> {
        let of = |row: &&str| format!("developer/work/{}/{row}", case.desk.task).parse();
        let holds = Change::Holds(Holds {
            at: AT.parse::<At>()?,
            session: "local_developer".to_owned(),
            conversation: conversation.to_owned(),
            actions: rows.iter().map(of).collect::<Result<_, _>>()?,
            begun: false,
            given: Vec::new(),
        });
        let taken = case.adds("developer", "staff/events.jsonl", &holds.line()?)?;
        Ok(taken.is_ok())
    };
    assert!(
        !hands(&case, "c-1", &["Menu"])?,
        "nobody knows what it runs"
    );
    case.runs = Some("c-1");
    assert!(hands(&case, "c-1", &["Menu"])?);
    assert!(
        !hands(&case, "c-person", &["Menu"])?,
        "another conversation"
    );
    assert!(!hands(&case, "c-1", &["Bell", "Menu"])?, "taken by another");
    assert!(!hands(&case, "c-1", &["Menu", "Roof"])?, "taken by nobody");
    Ok(())
}

/// Breaks: look at the member that a line names alone, and one takes the conversation of another, whose row nobody reads the
/// mail of then; go by who named a conversation first, and the member whose chat runs it can't write that down; or let one
/// name a conversation that nobody runs yet.
#[test]
fn a_member_names_the_conversation_that_its_own_chat_runs_alone() -> Outcome {
    let desk = Desk::open()?;
    for key in ["dev-one", "dev-two"] {
        desk.hire(key, "developer", "claude")?;
    }
    let taken = Taken {
        role: "developer".to_owned(),
        member: "local_dev-one".to_owned(),
        name: "dev-one".to_owned(),
        row: "Menu".to_owned(),
        repos: Vec::new(),
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    };
    desk.write_as("dev-one", taken)?;
    let menu: Action = format!("developer/work/{}/Menu", desk.task).parse()?;
    let line = |key: &str, begins: bool| -> Outcome<Change> {
        let (at, session) = (AT.parse::<At>()?, format!("local_{key}"));
        let conversation = "c-new".to_owned();
        Ok(match begins {
            true => Change::Began(Began {
                at,
                session,
                conversation,
                empty: true,
            }),
            false => Change::Holds(Holds {
                at,
                session,
                conversation,
                actions: vec![menu.clone()],
                begun: false,
                given: Vec::new(),
            }),
        })
    };
    let mut case = Case::of(desk)?;
    let adds = |case: &Case, key: &str, begins| -> Outcome<Result<(), NotHanded>> {
        case.adds(key, "staff/events.jsonl", &line(key, begins)?.line()?)
    };
    for begins in [true, false] {
        case.runs = Some("c-two");
        let refused = adds(&case, "dev-two", begins)?;
        assert!(
            matches!(refused, Err(NotHanded::Conversation { .. })),
            "{begins}: {refused:?}"
        );
    }
    // An older line of the other one stands in nobody's way.
    case.desk.staff(line("dev-two", false)?)?;
    case.runs = Some("c-new");
    for begins in [true, false] {
        assert_eq!(adds(&case, "dev-one", begins)?, Ok(()), "{begins}");
    }
    Ok(())
}

/// Breaks: let a member hand in the daemon's word that it began their conversation, or that they answer a question beside other
/// work, and they write their own proof; or that they
/// have a review, or that their conversation knows one that nobody gave them, and they read its mail.
#[test]
fn the_daemon_alone_says_what_it_began_and_who_has_a_review() -> Outcome {
    let mut case = Case::open()?;
    case.runs = Some("c-1");
    let line = |begun| -> Outcome<String> {
        let holds = Holds {
            at: AT.parse::<At>()?,
            session: "local_developer".to_owned(),
            conversation: "c-1".to_owned(),
            actions: vec![Action::review("developer", pull(URL).into())],
            begun,
            given: Vec::new(),
        };
        Ok(Change::Holds(holds).line()?)
    };
    let path = "staff/events.jsonl";
    let refuses = |case: &Case, line: &str| -> Outcome {
        let refused = case.adds("developer", path, line)?;
        assert!(
            matches!(refused, Err(NotHanded::Kind { .. })),
            "{line}: {refused:?}"
        );
        Ok(())
    };
    refuses(&case, &line(false)?)?;
    let assigned = Assigned {
        at: AT.parse::<At>()?,
        action: Action::review("developer", pull(URL).into()),
        session: "local_developer".to_owned(),
        group: vec!["developer".to_owned()],
    };
    refuses(&case, &Change::from(assigned.clone()).line()?)?;
    let released = Released {
        at: assigned.at,
        action: assigned.action.clone(),
        session: assigned.session.clone(),
        group: assigned.group.clone(),
        why: Why::GivenBack,
    };
    refuses(&case, &Change::from(released).line()?)?;
    case.desk.staff(assigned.into())?;
    assert_eq!(case.adds("developer", path, &line(false)?)?, Ok(()));
    refuses(&case, &line(true)?)?;
    let answers = Change::Answers(Answers {
        at: AT.parse()?,
        session: "local_developer".to_owned(),
        conversation: "c-1".to_owned(),
        researches: vec!["developer/research/T-0001/Fees".parse()?],
    });
    refuses(&case, &answers.line()?)
}

/// Break: go by the date that a member writes, and its take stays the newest whoever takes the row after it.
#[test]
fn no_take_is_dated_ahead() -> Outcome {
    let case = Case::open()?;
    let now = case.event("developer", takes("Menu"))?;
    assert_eq!(case.adds("developer", &case.log(), &now)?, Ok(()));
    let ahead = now.replace(AT, "2099-01-01T00:00:00+00:00");
    assert_ne!(ahead, now);
    let refused = case.adds("developer", &case.log(), &ahead)?;
    assert!(
        matches!(refused, Err(NotHanded::Ahead { .. })),
        "{refused:?}"
    );
    Ok(())
}
