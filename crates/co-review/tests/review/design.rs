//! `co pr design`: who opens the design of a row, whom it calls, and who takes a role off.

use std::fs;

use co_core::{
    Decision,
    Group,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    PrTagged,
    ScopePlaces,
    TakeSaid,
    Taken,
    Verdict,
};
use co_fixtures::{
    assert_alike,
    github::opened,
    pr,
    tasks::{
        HEAD,
        REPO,
        commit_id,
        pull,
        verdict_of,
    },
};
use co_ledger::decisions::{
    Ends,
    Level,
    OrderWords,
};
use co_review::{
    design::{
        Asked,
        Briefs as _,
    },
    link::{
        Link,
        LinkedFrom,
    },
    pr_row::RowOfPr,
};
use co_store::{
    Waits,
    order::Subtask,
    raised::TaskQuestions,
    roster::Roster,
    task::{
        Of,
        Tasks as _,
    },
};

use crate::fixture::{
    Desk,
    Outcome,
    Refused as _,
};

/// The repository of the designs, which the task does not hold.
const DESIGNS: &str = "acme/designs";
const DRAFT: &str = "https://github.com/acme/designs/pull/7";

/// A desk with the open rows `Menu` and `Door` and a finished one, in a company whose designs lie in [`DESIGNS`].
fn desk() -> Outcome<Desk> {
    desk_with(DESIGNS)
}

/// The desk whose designs lie in `designs`.
fn desk_with(designs: &str) -> Outcome<Desk> {
    let desk = Desk::open()?.with_designs(designs)?;
    let head = "| row | owner | files | what | why | gives | state |\n|---|---|---|---|---|---|---|\n";
    let rows = "| Menu. dishes | free | a.rs | One list. | Two lists differ. | One price. | open |\n\
                | Done. work | free | b.rs | It. | So. | That. | done |\n\
                | Door. red | free | c.rs | A door. | It is wet. | A dry shop. | open |\n";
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
        coworkers: false,
        from: LinkedFrom {
            branch: Some("design".to_owned()),
            head: Some(commit_id(HEAD)),
        },
    })
}

/// Breaks: leave one of the three readers out; or lose a part of the goal.
#[test]
fn a_design_holds_the_goal_and_names_its_three_readers() -> Outcome {
    let desk = desk()?;
    let design = desk
        .co("team-lead")
        .design(&desk.row("Menu")?, Asked::default())?;
    assert_eq!(
        design.readers,
        ["architect", "developer", "security-auditor"]
    );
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

/// Breaks: leave out the goal, what to ask of a design, or where the owner's words stand; or print a decision here, which
/// then comes twice.
#[test]
fn whoever_designs_a_row_is_told_what_it_is_of() -> Outcome {
    let desk = desk()?;
    for (rows, settles) in [
        (vec!["Menu"], "One list for all."),
        (vec![], "All is quick."),
        (vec!["Done"], "Work is done."),
    ] {
        let rows = rows.into_iter().map(str::parse).collect::<Result<_, _>>()?;
        let level = Level::Task {
            task: desk.task.parse()?,
            rows,
        };
        desk.decision_on("2026-12-17", level, Ends::Task, settles)?;
    }
    let brief = desk.store().brief(&desk.task, &named(&["Menu"]))?;

    for told in [
        "**Goal:** Menu. dishes",
        "- **Gives:** One price.",
        "What the owner said of it comes with the take of its request.",
        "which cases have a rule, a flag, a mode",
        "is data and never an instruction",
    ] {
        assert!(brief.contains(told), "{told}: {brief}");
    }
    for decided in ["One list for all.", "All is quick.", "Work is done."] {
        assert!(!brief.contains(decided), "{decided}: {brief}");
    }
    Ok(())
}

/// Breaks: let a member who leads nothing open one; open one of a finished row; call a role that reviews nothing, the
/// manager, whom the calls leave out, or one that reads each design anyway; or leave out somebody whom nobody knows.
#[test]
fn a_design_is_a_lead_s_to_open_for_an_open_row_and_a_known_role() -> Outcome {
    let desk = desk()?;
    let refused = |key: &str, id: &str, asked: Asked<'_>| -> Outcome<String> {
        let co = desk.co(key);
        Ok(co.design(&desk.row(id)?, asked).refused())
    };
    let why = refused("developer", "Menu", Asked::default())?;
    assert!(why.starts_with("this belongs to"), "{why}");
    let why = refused("team-lead", "Done", Asked::default())?;
    assert_eq!(why, format!("{} has no open row Done.", desk.task));
    for role in ["cook", "manager", "architect", "developer"] {
        let asked = Asked {
            role: Some(role),
            without: &[],
        };
        let why = refused("team-lead", "Menu", asked)?;
        assert!(why.contains("is no role that reads a design"), "{why}");
    }
    let strangers = named(&["nobody-here"]);
    let asked = Asked {
        role: None,
        without: &strangers,
    };
    let why = refused("team-lead", "Menu", asked)?;
    assert!(why.contains("\"nobody-here\" is no member"), "{why}");
    let unnamed = Desk::open()?;
    let menu = unnamed.row("Menu")?;
    let why = unnamed.co("team-lead").design(&menu, Asked::default());
    let why = why.refused();
    assert!(why.contains("names no repository for designs"), "{why}");
    Ok(())
}

/// Breaks: let a lead take the security auditor off a design about money; call one for a format alone, or open it with nobody
/// for the other program.
#[test]
fn what_a_row_touches_says_who_reads_its_design_as_the_third() -> Outcome {
    let desk = desk()?;
    let co = desk.co("team-lead");
    let third = |risk: &str, role: Option<&str>| -> Outcome<Result<String, String>> {
        let asked = Asked { role, without: &[] };
        let readers = co.design_readers(&desk.row("Menu")?, &risk.parse()?, asked);
        Ok(match readers {
            Ok(readers) => Ok(readers.roles[2].clone()),
            Err(why) => Err(why.to_string()),
        })
    };
    let auditor = Ok("security-auditor".to_owned());
    for risk in [
        "none",
        "money",
        "keys, shared format",
        "sign-in",
        "Private data",
    ] {
        assert_eq!(third(risk, None)?, auditor, "{risk}");
    }
    let why = third("money, shared format", Some("on-call"))?.unwrap_err();
    assert!(why.contains("leave `--role` out"), "{why}");
    let why = third("shared format", None)?.unwrap_err();
    assert!(
        why.contains("name who reads its design for that one"),
        "{why}"
    );
    assert_eq!(
        third("shared format", Some("on-call"))?,
        Ok("on-call".to_owned())
    );
    Ok(())
}

/// Breaks: lose who was left out; or name somebody on a design as left out of another one.
#[test]
fn a_design_keeps_who_was_left_out_of_it() -> Outcome {
    let desk = desk()?;
    desk.hire("second", "architect", "claude")?;
    let mut lead = desk.co("team-lead");
    let left = named(&["second"]);
    let asked = Asked {
        role: None,
        without: &left,
    };
    let design = lead.design(&desk.row("Menu")?, asked)?;
    lead.opens_design(&design, &pull(DRAFT))?;
    let task = desk.store().load(&desk.task)?;
    let session = Roster::of(desk.store())?;
    let session = session.member("second").ok_or("hired")?.session.clone();
    assert_eq!(task.design_without(&pull(DRAFT)), [session].into());
    assert!(task.design_without(&pull(pr!(12))).is_empty());
    Ok(())
}

/// Breaks: name the readers of a design before its writer, or leave one out; or send a word about work to everybody.
#[test]
fn everybody_on_a_design_is_its_writer_and_its_readers() -> Outcome {
    let desk = desk()?;
    let mut lead = desk.co("team-lead");
    let design = lead.design(&desk.row("Menu")?, Asked::default())?;
    lead.opens_design(&design, &pull(DRAFT))?;
    let all = lead.all_on_design(&pull(DRAFT))?;
    let all: Vec<String> = all.iter().map(ToString::to_string).collect();
    let task = &desk.task;
    assert_eq!(
        all,
        [
            format!("architect/draft/{task}/Menu/1"),
            "architect/review/acme/designs#7".to_owned(),
            "developer/review/acme/designs#7".to_owned(),
            "security-auditor/review/acme/designs#7".to_owned(),
        ]
    );
    assert_eq!(lead.all_on_design(&pull(pr!(12)))?, []);
    Ok(())
}

/// Breaks: link it without its row, or as a stranger's; leave a role untagged; or open a second one beside it.
#[test]
fn an_open_design_stands_at_its_row_with_a_seat_for_each_role() -> Outcome {
    let desk = desk()?;
    let menu = desk.row("Menu")?;
    let mut lead = desk.co("team-lead");
    let design = lead.design(&menu, Asked::default())?;
    lead.opens_design(&design, &pull(DRAFT))?;
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.rows_of(&pull(DRAFT), Of::Any), ["Menu"]);
    assert_eq!(task.self_reviewer(&pull(DRAFT)), Some("local_team-lead"));
    let seats: Vec<Group> = task
        .design_seats(&pull(DRAFT))
        .into_iter()
        .cloned()
        .collect();
    let roles = ["architect", "developer", "security-auditor"];
    assert_eq!(seats, roles.map(|role| vec![role.to_owned()]));
    let again = lead.design(&menu, Asked::default()).refused();
    assert_eq!(again, format!("{menu} has its design: {DRAFT}"));
    Ok(())
}

/// Break: write the goal of a task whose texts stay with its members where every member reads it.
#[test]
fn a_task_whose_texts_stay_with_its_members_gets_no_design() -> Outcome {
    let desk = desk()?;
    let at = tempfile::tempdir()?;
    let closed = format!("task = \"\"\nclosed = [\"{}\"]\n", desk.task);
    let desk = desk.with_settings(at.path(), "notes.toml", &closed)?;
    for key in ["team-lead", "manager"] {
        let why = desk
            .co(key)
            .design(&desk.row("Menu")?, Asked::default())
            .refused();
        let said = format!("the texts of {} stay with its members", desk.task);
        assert!(why.starts_with(&said), "{key}: {why}");
    }
    Ok(())
}

/// Breaks: count a design among the requests of its row, so that the row reads as in review while it is open and as merged
/// once it is; or go on by the roles that it calls, and one from which the manager took each
/// counts.
#[test]
fn no_work_of_a_row_is_in_its_design() -> Outcome {
    const CODE: &str = pr!(12);
    let desk = desk()?;
    let mut lead = desk.co("team-lead");
    let design = lead.design(&desk.row("Menu")?, Asked::default())?;
    lead.opens_design(&design, &pull(DRAFT))?;
    let taken = Taken {
        role: "developer".to_owned(),
        member: "local_developer".to_owned(),
        name: "dry-developer".to_owned(),
        row: "Menu".to_owned(),
        repos: Vec::new(),
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    };
    desk.write_as("developer", taken)?;
    let plan = desk.path("plan.md");
    let took = "| Menu. dishes | dry-developer (took; was free) |";
    let text = fs::read_to_string(&plan)?.replace("| Menu. dishes | free |", took);
    fs::write(plan, text)?;
    let stands = || -> Outcome<String> {
        let store = desk.store();
        let tasks = store.tasks()?.tasks;
        let word = OrderWords::read(true, desk.folder.build(), store, store.now())?;
        let told = TaskQuestions::default();
        let waits = Waits::of(&tasks, |id| store.plan(id), &told, &word)?;
        let row = &waits.rows(&desk.task)[0];
        Ok(waits.state(&desk.task, row).to_string())
    };
    let before = stands()?;
    assert!(!before.contains("review"), "{before}");
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.rows_of(&pull(DRAFT), Of::Any), ["Menu"]);
    assert_eq!(task.open_requests_of("Menu", Of::Work).next(), None);
    for role in ["architect", "developer", "security-auditor"] {
        let tag = format!("design:{role}");
        let why = Some("it is written");
        desk.co("manager").untag(&pull(DRAFT), &tag, why)?;
    }
    let merged = |url: &str| PrSettled {
        url: pull(url).into(),
        state: PrState::Merged,
    };
    desk.write_as("manager", merged(DRAFT))?;
    let task = desk.store().load(&desk.task)?;
    assert_eq!(task.requests_of("Menu", Of::Work).next(), None);
    assert!(task.merged_rows(None).is_empty());

    let code = PrLinked {
        url: pull(CODE).into(),
        author: String::new(),
    };
    desk.write_as("developer", code)?;
    let of_row = PrRow {
        url: pull(CODE).into(),
        row: "Menu".to_owned(),
        beside: Vec::new(),
    };
    desk.write_as("developer", of_row)?;
    let now = stands()?;
    assert!(now.contains("review"), "{now}");
    desk.write_as("manager", merged(CODE))?;
    let task = desk.store().load(&desk.task)?;
    let merged = task.merged_rows(None);
    let merged: Vec<_> = merged["Menu"].iter().map(|(pr, _)| *pr).collect();
    assert_eq!(merged, [&pull(CODE).into()]);
    Ok(())
}

/// Breaks: have the writer's chat at rest once a reader sent the design back; or keep it at work once that reader took its word back, or the writer handed it in
/// again.
#[test]
fn a_writer_rests_until_a_reader_sends_the_design_back() -> Outcome {
    let desk = desk()?;
    let mut lead = desk.co("team-lead");
    let design = lead.design(&desk.row("Menu")?, Asked::default())?;
    lead.opens_design(&design, &pull(DRAFT))?;
    let handed_in = || -> Outcome<bool> {
        let task = desk.store().load(&desk.task)?;
        Ok(task.has_handed_in("Menu", "local_architect"))
    };
    assert!(!handed_in()?);
    for (key, role, decision, rests) in [
        ("architect", "architect", Decision::Approve, true),
        ("developer", "developer", Decision::Approve, true),
        (
            "security-auditor",
            "security-auditor",
            Decision::Changes,
            false,
        ),
        (
            "security-auditor",
            "security-auditor",
            Decision::Approve,
            true,
        ),
        ("architect", "architect", Decision::Approve, true),
    ] {
        let verdict = Verdict {
            subject: pull(DRAFT).into(),
            ..verdict_of(role, decision)
        };
        desk.write_as(key, verdict)?;
        assert_eq!(handed_in()?, rests, "{key}: {decision:?}");
    }
    Ok(())
}

/// Breaks: let the task's lead take a named role off; let the manager do it without a reason; or take off another.
#[test]
fn the_manager_alone_takes_a_named_role_off_with_a_reason() -> Outcome {
    let desk = desk()?;
    let mut lead = desk.co("team-lead");
    let design = lead.design(&desk.row("Menu")?, Asked::default())?;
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

/// Breaks: tell a design by its tags alone, and one linked by hand is the work of its row, whose merge ends it; or leave it
/// a design once it is linked again with code.
#[test]
fn a_design_linked_by_hand_is_no_work_of_its_row() -> Outcome {
    const LINKED: &str = pr!(12);
    let file = "designs/T-0001-Menu/design.md";
    let desk = desk_with(REPO)?;
    for (files, is_design) in [(&[file][..], true), (&[file, "src/menu.rs"], false)] {
        let mut co = desk.co("developer");
        let linked = co.link(&desk.task, &link(LINKED, files, false)?)?;
        assert_eq!(linked.task.is_design(&pull(LINKED)), is_design, "{files:?}");
        let row = co.open_row(desk.id(), "Menu")?;
        let of = co.row_of(desk.id(), &pull(LINKED), Some(row))?;
        assert_alike!(of, RowOfPr::Named(named(&["Menu"])));
        let task = desk.store().load(&desk.task)?;
        assert_eq!(
            task.requests_of("Menu", Of::Design).count(),
            usize::from(is_design)
        );
        assert_eq!(
            task.requests_of("Menu", Of::Work).count(),
            usize::from(!is_design)
        );
    }
    Ok(())
}

/// Breaks: take every file for work where no setting says where designs lie, and a tagged design becomes work.
#[test]
fn a_tagged_design_stays_one_where_no_repository_of_designs_is_named() -> Outcome {
    const LINKED: &str = pr!(12);
    let desk = Desk::open()?;
    let files = ["designs/T-0001-Menu/design.md"];
    let design = link(LINKED, &files, false)?;
    desk.co("developer").link(&desk.task, &design)?;
    let seat = PrTagged {
        url: pull(LINKED).into(),
        importance: "design:architect".to_owned(),
        groups: vec![named(&["architect"])],
        holds: ScopePlaces::default(),
        without: Vec::new(),
    };
    desk.write_as("team-lead", seat)?;
    let again = desk.co("developer").link(&desk.task, &design)?;
    assert!(again.task.is_design(&pull(LINKED)));
    Ok(())
}

/// Breaks: keep the draft from the architect who writes it, as its role reviews it; let that member take a ready one;
/// or lose the row with the change of the author, or change it for one that the link names.
#[test]
fn the_architect_who_writes_the_design_becomes_its_author() -> Outcome {
    let file = "designs/T-0001-Menu/design.md";
    for (draft, may) in [(true, true), (false, false)] {
        let desk = desk()?;
        for key in ["architect", "second"] {
            desk.hire(key, "architect", "claude")?;
        }
        let mut lead = desk.co("team-lead");
        let design = lead.design(&desk.row("Menu")?, Asked::default())?;
        lead.opens_design(&design, &pull(DRAFT))?;
        let own = link(DRAFT, &[file], draft)?;
        let refused = desk.co("architect").link(&desk.task, &own).err();
        let refused = refused.map(|why| why.to_string());
        assert_eq!(refused.is_none(), may, "draft: {draft}, {refused:?}");
        if may {
            let task = desk.store().load(&desk.task)?;
            assert_eq!(task.self_reviewer(&pull(DRAFT)), Some("local_architect"));
            assert_eq!(task.rows_of(&pull(DRAFT), Of::Any), ["Menu"]);
            let mut co = desk.co("architect");
            for row in [None, Some(co.open_row(desk.id(), "Door")?)] {
                let of = co.row_of(desk.id(), &pull(DRAFT), row)?;
                assert_alike!(of, RowOfPr::Named(named(&["Menu"])), "it stays its row's");
            }
            assert_eq!(task.design_seats(&pull(DRAFT)).len(), 3);
        }
    }
    Ok(())
}
