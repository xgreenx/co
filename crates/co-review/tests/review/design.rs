//! `co pr design`: who opens the design of a row, whom it calls, and who takes a role off.

use std::fs;

use co_core::Group;
use co_fixtures::{
    github::opened,
    tasks::{
        HEAD,
        commit_id,
        pull,
    },
};
use co_review::link::{
    Link,
    LinkedFrom,
};
use co_store::{
    order::Subtask,
    task::Tasks as _,
};

use crate::fixture::{
    Desk,
    Outcome,
    Refused as _,
};

/// The repository of the designs, which the task does not hold.
const DESIGNS: &str = "acme/designs";
const DRAFT: &str = "https://github.com/acme/designs/pull/7";

/// A desk with an open row `Menu` and a finished one, in a company whose designs lie in [`DESIGNS`].
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?.with_designs(DESIGNS)?;
    let head = "| row | owner | files | what | why | gives | state |\n|---|---|---|---|---|---|---|\n";
    let rows = "| Menu. dishes | free | a.rs | One list. | Two lists differ. | One price. | open |\n\
                | Done. work | free | b.rs | It. | So. | That. | done |\n";
    fs::write(desk.path("plan.md"), format!("{head}{rows}"))?;
    Ok(desk)
}

impl Desk {
    /// The row `id` of its task.
    fn row(&self, id: &str) -> Outcome<Subtask> {
        Ok(format!("{}/{id}", self.task).parse()?)
    }
}

fn named(roles: &[&str]) -> Vec<String> {
    roles.iter().map(|&role| role.to_owned()).collect()
}

/// The request at `url` that changes `files`, as its branch's checkout reads it.
fn link(url: &str, files: &[&str], draft: bool) -> Outcome<Link> {
    let mut pr = opened(url.parse()?, HEAD);
    pr.head_branch = "design".to_owned();
    pr.draft = draft;
    Ok(Link {
        pr,
        files: named(files),
        default: None,
        pushed: None,
        from: LinkedFrom {
            branch: Some("design".to_owned()),
            head: Some(commit_id(HEAD)),
        },
    })
}

/// Breaks: leave the architect or the developer out; take one role twice; or lose a part of the goal.
#[test]
fn a_design_holds_the_goal_and_calls_an_architect_and_a_developer_always() -> Outcome {
    let desk = desk()?;
    let roles = named(&["security-auditor", "architect"]);
    let design = desk.co("team-lead").design(&desk.row("Menu")?, &roles)?;
    assert_eq!(design.roles, ["architect", "developer", "security-auditor"]);
    assert_eq!(design.repository.as_str(), DESIGNS);
    assert_eq!(
        design.file(),
        format!("designs/{}-Menu/design.md", desk.task)
    );
    assert_eq!(
        design.goal,
        format!(
            "# The design of {}/Menu\n\n**Goal:** Menu. dishes\n\n- **What:** One list.\n- **Why:** Two lists differ.\n- \
             **Gives:** One price.\n",
            desk.task
        )
    );
    Ok(())
}

/// Breaks: let a member who leads nothing open one; open one of a finished row; call a role that reviews nothing, or the
/// manager, whom the calls leave out; or call six.
#[test]
fn a_design_is_a_lead_s_to_open_for_an_open_row_and_known_roles() -> Outcome {
    let desk = desk()?;
    let refused = |key: &str, id: &str, roles: &[&str]| -> Outcome<String> {
        let co = desk.co(key);
        Ok(co.design(&desk.row(id)?, &named(roles)).refused())
    };
    let why = refused("developer", "Menu", &[])?;
    assert!(why.starts_with("this belongs to"), "{why}");
    let why = refused("team-lead", "Done", &[])?;
    assert_eq!(why, format!("{} has no open row Done.", desk.task));
    for role in ["cook", "manager"] {
        let why = refused("team-lead", "Menu", &[role])?;
        assert!(why.contains("is no role that gives reviews"), "{why}");
    }
    let many = [
        "security-auditor",
        "performance-engineer",
        "release-operator",
        "team-lead",
    ];
    let why = refused("team-lead", "Menu", &many)?;
    assert!(why.starts_with("at most 5 roles"), "{why}");
    let unnamed = Desk::open()?;
    let menu = unnamed.row("Menu")?;
    let why = unnamed.co("team-lead").design(&menu, &[]).refused();
    assert!(why.contains("names no repository for designs"), "{why}");
    Ok(())
}

/// Breaks: link it without its row, or as a stranger's; leave a role untagged; or open a second one beside it.
#[test]
fn an_open_design_stands_at_its_row_with_a_seat_for_each_role() -> Outcome {
    let desk = desk()?;
    let menu = desk.row("Menu")?;
    let mut lead = desk.co("team-lead");
    let design = lead.design(&menu, &named(&["security-auditor"]))?;
    lead.opens_design(&design, &pull(DRAFT))?;
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.rows_of(&pull(DRAFT)), ["Menu"]);
    assert_eq!(task.self_reviewer(&pull(DRAFT)), Some("local_team-lead"));
    let seats: Vec<Group> = task
        .design_seats(&pull(DRAFT))
        .into_iter()
        .cloned()
        .collect();
    let roles = ["architect", "developer", "security-auditor"];
    assert_eq!(seats, roles.map(|role| vec![role.to_owned()]));
    let again = lead.design(&menu, &[]).refused();
    assert_eq!(again, format!("{menu} has its design: {DRAFT}"));
    Ok(())
}

/// Breaks: let the task's lead take a named role off; let the manager do it without a reason; or take off another.
#[test]
fn the_manager_alone_takes_a_named_role_off_with_a_reason() -> Outcome {
    let desk = desk()?;
    let mut lead = desk.co("team-lead");
    let design = lead.design(&desk.row("Menu")?, &named(&["security-auditor"]))?;
    lead.opens_design(&design, &pull(DRAFT))?;
    let tag = "design:security-auditor";
    let why = Some("no key is near it");
    for key in ["team-lead", "developer"] {
        let refused = desk.co(key).untag(&pull(DRAFT), tag, why).refused();
        assert!(refused.starts_with("this belongs to"), "{key}: {refused}");
    }
    let refused = desk.co("manager").untag(&pull(DRAFT), tag, None).refused();
    assert!(refused.contains("say why"), "{refused}");
    let task = desk.co("manager").untag(&pull(DRAFT), tag, why)?;
    let seats = task.design_seats(&pull(DRAFT));
    assert_eq!(
        seats,
        [&["architect".to_owned()], &["developer".to_owned()]]
    );
    Ok(())
}

/// Breaks: ask for the task's repositories of a design too; or let a change of more than designs in beside one.
#[test]
fn designs_alone_link_though_the_task_lacks_their_repository() -> Outcome {
    let desk = desk()?;
    let file = "designs/T-0001-Menu/design.md";
    for files in [&[file, "src/a.rs"][..], &[]] {
        let mixed = link(DRAFT, files, false)?;
        let refused = desk.co("developer").link(&desk.task, &mixed).refused();
        assert!(refused.contains("changes designs alone"), "{refused}");
    }
    let design = link(DRAFT, &[file, "designs/T-0001-Menu/rows.md"], false)?;
    let linked = desk.co("developer").link(&desk.task, &design)?;
    assert!(linked.task.prs.contains_key(&pull(DRAFT)));
    let elsewhere = link("https://github.com/acme/other/pull/7", &[file], false)?;
    let refused = desk.co("developer").link(&desk.task, &elsewhere).refused();
    assert!(refused.contains("is not a repo of"), "{refused}");
    Ok(())
}

/// Breaks: keep the draft from the architect who writes it, as its role reviews it; let that member take a ready one;
/// or lose the row with the change of the author.
#[test]
fn the_architect_who_writes_the_design_becomes_its_author() -> Outcome {
    let file = "designs/T-0001-Menu/design.md";
    for (draft, may) in [(true, true), (false, false)] {
        let desk = desk()?;
        for key in ["architect", "second"] {
            desk.hire(key, "architect", "claude")?;
        }
        let mut lead = desk.co("team-lead");
        let design = lead.design(&desk.row("Menu")?, &[])?;
        lead.opens_design(&design, &pull(DRAFT))?;
        let own = link(DRAFT, &[file], draft)?;
        let refused = desk.co("architect").link(&desk.task, &own).err();
        let refused = refused.map(|why| why.to_string());
        assert_eq!(refused.is_none(), may, "draft: {draft}, {refused:?}");
        if may {
            let task = desk.store().load(&desk.task)?;
            assert_eq!(task.self_reviewer(&pull(DRAFT)), Some("local_architect"));
            assert_eq!(task.rows_of(&pull(DRAFT)), ["Menu"]);
            assert_eq!(task.design_seats(&pull(DRAFT)).len(), 2);
        }
    }
    Ok(())
}
