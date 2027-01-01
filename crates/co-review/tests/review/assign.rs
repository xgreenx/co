//! `co assign`: the manager gives a session a role on a task, and a refusal writes nothing.

use co_core::{
    ARCHITECT,
    CODE_OWNER,
    DEVELOPER,
    Paused,
    PrSettled,
    PrState,
    TEAM_LEAD,
};
use co_fixtures::tasks::{
    REPO,
    URL,
    pull,
    repositories,
};
use co_review::{
    company::Assignment,
    plan::HandFile,
};
use co_store::task::Tasks;
use tempfile::TempDir;

use crate::fixture::{
    Desk,
    Outcome,
    Refused,
    SECOND_REPO,
};

impl Desk {
    /// `member`, named `name`, given `role` on the task.
    fn assignment<'a>(
        &'a self,
        role: &'a str,
        member: &'a str,
        name: &'a str,
    ) -> Assignment<'a> {
        Assignment {
            task_id: self.id(),
            role,
            member,
            name,
            repo: None,
            reviews: None,
        }
    }
}

/// An assigned team lead holds the role under its name, and its `co plan` write lands. Break: drop the `Assigned`
/// append, and the lead's plan write is refused as from no member.
#[test]
fn the_manager_assigns_a_team_lead_whose_plan_write_lands() -> Outcome {
    let desk = Desk::open()?;
    let task =
        desk.co("manager")
            .assign(&desk.assignment(TEAM_LEAD, "local_lead", "lead-x"))?;
    assert_eq!(
        task.members.get("local_lead").map(String::as_str),
        Some(TEAM_LEAD)
    );
    assert_eq!(
        task.names.get("local_lead").map(String::as_str),
        Some("lead-x")
    );
    let base = desk.held("plan.md")?;
    let plan = "# plan\n\n| a |\n";
    desk.co("lead")
        .plan(&desk.rewrite(HandFile::Plan, plan, Some(&base)))?;
    assert_eq!(desk.file("plan.md"), plan);
    Ok(())
}

/// A company assigns by what it calls a role and frees a plan's row for it so; the task and the plan hold its key, and
/// only a free cell names a role. Break: write either down as it was typed.
#[test]
fn a_role_called_otherwise_is_assigned_and_planned_under_its_key() -> Outcome {
    let build = TempDir::new()?;
    let desk = Desk::open()?.calling(build.path(), TEAM_LEAD, "captain")?;
    let task =
        desk.co("manager")
            .assign(&desk.assignment("captain", "local_lead", "lead-x"))?;
    assert_eq!(
        task.members.get("local_lead").map(String::as_str),
        Some(TEAM_LEAD)
    );
    let plan = |owner: &str| {
        format!(
            "| task | owner | state |\n|---|---|---|\n| A free (captain) in {REPO} | {owner} | open |\n"
        )
    };
    for (typed, kept) in [
        ("free (captain)", "free (team-lead)"),
        ("lead-x, captain", "lead-x, captain"),
    ] {
        let base = desk.held("plan.md")?;
        desk.co("lead")
            .plan(&desk.rewrite(HandFile::Plan, &plan(typed), Some(&base)))?;
        assert_eq!(desk.file("plan.md"), plan(kept));
    }
    Ok(())
}

/// Only the manager assigns. Break: drop the manager check, and a developer assigns a lead.
#[test]
fn a_member_who_is_not_the_manager_assigns_no_one() -> Outcome {
    let desk = Desk::open()?;
    assert_eq!(
        desk.co("developer")
            .assign(&desk.assignment(TEAM_LEAD, "local_lead", "lead-x"))
            .refused(),
        format!(
            "this belongs to manager; this session is developer in {}.",
            desk.task
        )
    );
    assert!(
        !desk
            .store()
            .load(&desk.task)?
            .members
            .contains_key("local_lead")
    );
    Ok(())
}

/// A session id, name or role out of form is refused, and nobody joins. Break: skip the session id check, and `lead`
/// joins the task.
#[test]
fn a_session_name_or_role_out_of_form_is_refused() -> Outcome {
    let desk = Desk::open()?;
    let manager = || desk.co("manager");
    assert_eq!(
        manager()
            .assign(&desk.assignment(TEAM_LEAD, "lead", "lead-x"))
            .refused(),
        "\"lead\" is no session id: a local_… id from the desktop app or a headless Claude session's id"
    );
    assert_eq!(
        manager()
            .assign(&desk.assignment(TEAM_LEAD, "local_lead", "Lead X"))
            .refused(),
        "session name \"Lead X\": lowercase letters, digits and dashes, as in the sidebar"
    );
    for role in ["manager", "boss"] {
        let refused = manager()
            .assign(&desk.assignment(role, "local_lead", "lead-x"))
            .refused();
        assert!(
            refused.starts_with(&format!(
                "no assignable role {role:?}; roles: [\"architect\", "
            )),
            "{refused}"
        );
        assert!(!refused.contains("'manager',"), "{refused}");
    }
    let task = desk.store().load(&desk.task)?;
    assert!(
        !task.members.contains_key("lead") && !task.members.contains_key("local_lead")
    );
    Ok(())
}

/// A code owner names one repo of the task, which it then holds alone; a session on the task takes no second role.
/// Break: drop the repo-of-the-task check, and the code owner holds a repo the task lacks.
#[test]
fn a_code_owner_names_a_repo_of_the_task_and_a_member_holds_one_role() -> Outcome {
    let desk = Desk::open()?;
    let owner = |repo| Assignment {
        repo,
        ..desk.assignment(CODE_OWNER, "local_owner", "owner-x")
    };
    assert_eq!(
        desk.co("manager").assign(&owner(None)).refused(),
        "a code owner owns one repo: --repo <owner/name>"
    );
    assert_eq!(
        desk.co("manager")
            .assign(&owner(Some(SECOND_REPO)))
            .refused(),
        format!("{SECOND_REPO} is not a repo of {} ({REPO}).", desk.task)
    );
    let upper = REPO.to_uppercase();
    let task = desk.co("manager").assign(&owner(Some(&upper)))?;
    assert_eq!(task.scopes.get("local_owner"), Some(&repositories(&[REPO])));
    assert_eq!(
        desk.co("manager")
            .assign(&desk.assignment(ARCHITECT, "local_developer", "dev-x"))
            .refused(),
        format!(
            "local_developer is already developer in {}; one role per session per task.",
            desk.task
        )
    );
    Ok(())
}

/// A peer developer is bound to the author it reviews, by that author's name; a name that links no PR, or a role
/// other than developer, is refused. Break: bind the name instead of its session, and the bind misses the author.
#[test]
fn a_peer_developer_is_bound_to_an_author_by_name() -> Outcome {
    let desk = Desk::open()?;
    let peer = |role, reviews| Assignment {
        reviews: Some(reviews),
        ..desk.assignment(role, "local_peer2", "peer-x")
    };
    let none = format!(
        "--reviews binds a peer developer to a member of {} that links PRs, by name; ",
        desk.task
    );
    let linking =
        r#"["dry-architect", "dry-developer", "dry-peer", "dry-security-auditor"]"#;
    assert_eq!(
        desk.co("manager")
            .assign(&peer(DEVELOPER, "dry-team-lead"))
            .refused(),
        format!("{none}\"dry-team-lead\" is none of {linking}")
    );
    assert_eq!(
        desk.co("manager")
            .assign(&peer(ARCHITECT, "dry-developer"))
            .refused(),
        format!("{none}\"dry-developer\" is none of {linking}")
    );
    let task = desk
        .co("manager")
        .assign(&peer(DEVELOPER, "dry-developer"))?;
    assert_eq!(
        task.binds.get("local_peer2").map(String::as_str),
        Some("local_developer")
    );
    Ok(())
}

/// A pull request open when the pause began gets its reviews. Breaks: drop the check, and a paused task gets a new
/// developer; ask for no open pull request, and it gets a reviewer with nothing to read.
#[test]
fn a_paused_task_takes_a_reviewer_alone_while_a_pull_request_is_open() -> Outcome {
    let desk = Desk::open()?;
    let word = "W-0001".parse()?;
    desk.write_as("manager", Paused { word })?;
    let assign = |role, member, name| {
        desk.co("manager")
            .assign(&desk.assignment(role, member, name))
    };
    let refused = assign(DEVELOPER, "local_writer", "writer-x").refused();
    assert!(refused.contains("W-0001"), "{refused}");
    let task = assign(ARCHITECT, "local_reader", "reader-x")?;
    assert!(
        task.members.contains_key("local_reader")
            && !task.members.contains_key("local_writer")
    );

    let (url, state) = (pull(URL), PrState::Merged);
    desk.write_as(
        "developer",
        PrSettled {
            url: url.into(),
            state,
        },
    )?;
    let refused = assign(ARCHITECT, "local_late", "late-x").refused();
    assert!(refused.contains("W-0001"), "{refused}");
    Ok(())
}
