//! How the rows of a merged design come into the plan in the place of the row that was designed.

use std::{
    cell::Cell,
    fs,
    path::Path,
    sync::Arc,
};

use co_core::{
    Body,
    Event,
    PrRow,
    PrSettled,
    PrState,
    PrTagged,
    PullRequestRef,
    RowsDesigned,
    ScopePlaces,
    StaffLimits,
};
use co_fixtures::{
    github::FakeGitHub,
    tasks::{
        REPO,
        commit_id,
        linked,
        pull,
    },
};
use co_github::{
    Settlement,
    Size,
    Title,
};
use co_review::{
    company::CompanyError,
    design::{
        Asked,
        rows::Designed,
    },
    take::{
        Taker,
        Takes as _,
    },
    worded::WordAnswer,
};
use co_store::{
    Row,
    large_row::LargeRow,
    order::Subtask,
    roster::{
        Roster,
        Session,
    },
    task::{
        Task,
        Tasks as _,
    },
};

use crate::fixture::{
    Desk,
    Outcome,
    Refused as _,
};

const DESIGNS: &str = "acme/designs";
const DESIGN: &str = "https://github.com/acme/designs/pull/7";
/// A second design of the same row, whose link is before the first one's.
const ANEW: &str = "https://github.com/acme/designs/pull/5";
const WORK: &str = "https://github.com/ada/company/pull/41";
const LATER: &str = "https://github.com/acme/designs/pull/9";
const HEAD: &str =
    "| row | owner | files | after | points | state |\n|---|---|---|---|---|---|\n";
/// The plan: a row to design, one that waits for it and for another, and that other.
const PLAN: &str = "| Menu. dishes | free (developer) | a.rs | | 13 | open |\n\
                    | Fee. a price | free (developer) | b.rs | Menu, Door | 2 | open |\n\
                    | Door. red | free (developer) | c.rs | | 1 | open |\n";
/// The rows of the design.
const ROWS: &str = "| List: one list | free (developer) | a.rs | Door | 3 | open |\n\
                    | Page: it shows the list | free (developer) | p.rs | List | 5 | open |\n";
const BESIDE: &str = "\n## The split\n\n```toml\nfirst = \"List\"\nbeside = \"nothing\"\ntests = \"each author\"\n\
                      near = \"no other row is near\"\n```\n";
const STEPS: &str = "\n## The steps\n\nList\n- the list is read\n- the list is written\n- live: `shop list` prints it\n\n\
                     Page\n- the page reads it\n- the page shows it\n- live: the page is opened\n";

/// A desk whose plan is [`PLAN`], with the design of `Menu` merged, and the GitHub that holds its rows.
struct Case {
    desk: Desk,
    github: FakeGitHub,
}

impl Case {
    fn open(rows: &str) -> Outcome<Case> {
        let desk = Desk::open()?
            .with_designs(DESIGNS)?
            .asking_split()
            .asking_steps();
        fs::write(desk.path("plan.md"), format!("{HEAD}{PLAN}"))?;
        let mut case = Case {
            desk,
            github: FakeGitHub::new(),
        };
        let mut lead = case.desk.co("team-lead");
        let design = lead.design(&case.menu(), Asked::default())?;
        lead.opens_design(&design, &pull(DESIGN))?;
        drop(lead);
        case.merges(DESIGN, "aa", &format!("{HEAD}{rows}{BESIDE}{STEPS}"))?;
        Ok(case)
    }

    fn menu(&self) -> Subtask {
        format!("{}/Menu", self.desk.task).parse().expect("a row")
    }

    /// The request `url` merges as the commit of `letters`, where the design's `rows.md` is `text`.
    fn merges(&mut self, url: &str, letters: &str, text: &str) -> Outcome {
        let state = PrState::Merged;
        let settled = Settlement {
            state,
            title: Title {
                text: "The design".to_owned(),
                outside: false,
            },
            at: None,
            by: String::new(),
            base: "main".to_owned(),
            branch: "design".to_owned(),
            fork: false,
            head: commit_id("ee"),
            size: Some(Size {
                files: 1,
                added: 1,
                removed: 0,
            }),
            commit: Some(commit_id(letters)),
        };
        self.github.settled.insert(url.to_owned(), settled);
        let file = format!("designs/{}-Menu/rows.md", self.desk.task);
        let at = (DESIGNS.to_owned(), file, commit_id(letters).to_string());
        self.github.texts.insert(at, text.to_owned());
        let url = pull(url);
        self.desk.write_as(
            "manager",
            PrSettled {
                url: url.into(),
                state,
            },
        )
    }

    fn splits(
        &self,
        key: &str,
        request: Option<&PullRequestRef>,
    ) -> Result<Designed, CompanyError> {
        let mut co = self.desk.co(key);
        let design = co.merged_design(&self.github, &self.menu(), request)?;
        co.takes_design(&self.menu(), &design, WordAnswer::Missing)
    }

    fn plan(&self) -> Vec<String> {
        let plan = self.desk.file("plan.md");
        plan.lines().skip(2).map(str::to_owned).collect()
    }

    fn task(&self) -> Outcome<Task> {
        Ok(self.desk.store().load(&self.desk.task)?)
    }
}

/// Breaks: leave the large row open, or let it read as done; lose the order of the rows; let what waited start at once, or
/// wait for a part alone; lose the steps; or forget which design a row came from.
#[test]
fn the_rows_of_a_design_take_the_place_of_its_row() -> Outcome {
    let case = Case::open(ROWS)?;
    let designed = case.splits("team-lead", None)?;
    assert_eq!(designed.rows, ["List", "Page"]);
    assert_eq!(
        case.plan(),
        [
            "| Menu. dishes | free (developer) | a.rs | | 13 | dropped |",
            "| List: one list | free (developer) | a.rs | Door | 3 | open |",
            "| Page: it shows the list | free (developer) | p.rs | List | 5 | open |",
            "| Fee. a price | free (developer) | b.rs | List, Page, Door | 2 | open |",
            "| Door. red | free (developer) | c.rs | | 1 | open |",
        ]
    );
    let steps = case
        .desk
        .co("team-lead")
        .steps_of(&"T/Page".replace('T', &case.desk.task).parse()?)?;
    assert_eq!(steps.iter().count(), 3);
    let task = case.task()?;
    for row in ["List", "Page"] {
        let from = &task.designed[row];
        assert_eq!((&from.url, from.of.as_str()), (&pull(DESIGN), "Menu"));
        assert_eq!(from.commit, commit_id("aa"));
    }
    let ended = task.events.iter().any(|event| {
        matches!(&event.body, Body::Finished(end) if end.row == "Menu" && end.dropped.is_some())
    });
    assert!(ended);
    Ok(())
}

/// Breaks: let a developer write the plan; take the rows of a design that is not merged, or of a request of another
/// repository; take a part as large as the whole, one that waits for the whole, one given to a member or steps of a row
/// that is not there; or write one part of it and refuse the rest.
#[test]
fn a_design_whose_rows_do_not_fit_changes_nothing() -> Outcome {
    let is = |from: &str, to: &str| ROWS.replace(from, to);
    for (rows, why) in [
        (is("| 5 |", "| 13 |"), "has to have fewer points"),
        (is("| 5 |", "| |"), "has to have fewer points"),
        (is("| List | 5", "| Menu | 5"), "which ends with this"),
        (is("p.rs", "p.rs | x"), "cells differ"),
        (is("| Page: it", "| Pages: it"), "steps for Page"),
        (
            ROWS.replacen("free (developer)", "dry-developer", 1),
            "a design names a role alone",
        ),
        (String::new(), "no table of rows"),
        (is("| Page: it", "| Fee: it"), "steps for Page"),
        (is("p.rs | List", "p.rs | Nobody"), "Nobody"),
    ] {
        let case = Case::open(&rows)?;
        let (plan, events) = (case.plan(), case.task()?.events.len());
        let refused = case.splits("team-lead", None).refused();
        assert!(refused.contains(why), "{why}: {refused}");
        assert_eq!(case.plan(), plan, "{why}");
        assert_eq!(case.task()?.events.len(), events, "{why}");
    }
    let case = Case::open(ROWS)?;
    let plan = case.plan();
    let refused = case.splits("developer", None).refused();
    assert!(refused.contains("belongs to"), "{refused}");
    for other in [LATER, "https://github.com/acme/shop/pull/12"] {
        let refused = case.splits("team-lead", Some(&pull(other))).refused();
        assert!(refused.contains("no merged design"), "{refused}");
    }
    assert_eq!(case.plan(), plan);
    Ok(())
}

/// Break: pass over a design's row, as one that is there already, for a row of the plan that only has its name.
#[test]
fn a_design_s_row_with_the_name_of_another_changes_nothing() -> Outcome {
    let mut case = Case::open(ROWS)?;
    let named = |text: &str| text.replace("Page", "Fee");
    let text = format!("{HEAD}{}{BESIDE}{}", named(ROWS), named(STEPS));
    case.merges(DESIGN, "bb", &text)?;
    let plan = case.plan();
    let refused = case.splits("team-lead", None).refused();
    assert!(
        refused.contains("a row Fee that came from no design"),
        "{refused}"
    );
    assert_eq!(case.plan(), plan);
    Ok(())
}

/// Break: drop a row whose work stands in an open request.
#[test]
fn a_row_with_open_work_is_not_split() -> Outcome {
    let case = Case::open(ROWS)?;
    let of_menu = PrRow {
        url: pull(WORK).into(),
        row: "Menu".to_owned(),
        beside: Vec::new(),
    };
    case.desk.write_as("developer", linked(WORK))?;
    case.desk.write_as("developer", of_menu)?;
    let plan = case.plan();
    let refused = case.splits("team-lead", None).refused();
    assert!(refused.contains(&format!("stands in {WORK}")), "{refused}");
    assert_eq!(case.plan(), plan);
    Ok(())
}

/// Break: take the design that merged first, or the one whose link is the last.
#[test]
fn of_two_merged_designs_the_later_one_counts() -> Outcome {
    let mut case = Case::open(ROWS)?;
    let mut lead = case.desk.co("team-lead");
    let design = lead.design(&case.menu(), Asked::default())?;
    lead.opens_design(&design, &pull(ANEW))?;
    drop(lead);
    let rows = ROWS.replace("List", "Sheet");
    let steps = STEPS.replace("List", "Sheet");
    let beside = BESIDE.replace("List", "Sheet");
    case.merges(ANEW, "bb", &format!("{HEAD}{rows}{beside}{steps}"))?;
    let designed = case.splits("team-lead", None)?;
    assert_eq!(designed.rows, ["Sheet", "Page"]);
    assert_eq!(case.task()?.designed["Sheet"].url, pull(ANEW));
    Ok(())
}

/// Breaks: name the rows of this plan, which wait for the parts now; or none of another plan's.
#[test]
fn a_row_of_another_plan_that_waits_for_it_is_named() -> Outcome {
    let case = Case::open(ROWS)?;
    let other = case.desk.open_task("Another")?;
    let plan = case.desk.path("plan.md");
    let plans = plan.parent().and_then(Path::parent).ok_or("the tasks")?;
    let waits = format!(
        "{HEAD}| Sign: it hangs | free (developer) | s.rs | {} Menu | 1 | open |\n",
        case.desk.task
    );
    fs::write(plans.join(&other).join("plan.md"), waits)?;
    let designed = case.splits("team-lead", None)?;
    let waiting: Vec<(&str, &str)> = designed
        .waiting
        .iter()
        .map(|(task, row)| (task.as_str(), row.id()))
        .collect();
    assert_eq!(waiting, [(other.as_str(), "Sign")]);
    Ok(())
}

/// Breaks: change a row that is there; end the large row twice; or take the later request for the first.
#[test]
fn a_later_request_adds_its_new_rows_alone() -> Outcome {
    let mut case = Case::open(ROWS)?;
    case.splits("team-lead", None)?;
    let again = case.splits("team-lead", None).refused();
    assert!(again.contains("the plan has each row"), "{again}");

    let beside = BESIDE.replace("\"nothing\"", "\"Print beside Page\"");
    let more = "| Print: on paper | free (developer) | q.rs | Page | 2 | open |\n";
    let rows = format!(
        "{HEAD}{}{more}{beside}{STEPS}",
        ROWS.replace("one list", "two lists")
    );
    let rows =
        format!("{rows}\nPrint\n- it reads the page\n- it prints\n- live: one sheet\n");
    case.desk.write_as("team-lead", linked(LATER))?;
    case.merges(LATER, "bb", &rows)?;
    let before = case.plan();
    let designed = case.splits("team-lead", Some(&pull(LATER)))?;
    assert_eq!(designed.rows, ["Print"]);
    let mut after = case.plan();
    after.retain(|line| line != more.trim());
    assert_eq!(after, before, "no other row changed");
    let task = case.task()?;
    assert_eq!(task.designed["Print"].url, pull(LATER));
    assert_eq!(task.designed["List"].url, pull(DESIGN));
    let ends = task
        .events
        .iter()
        .filter(|event| matches!(&event.body, Body::Finished(_)));
    assert_eq!(ends.count(), 1);
    Ok(())
}

/// A desk whose plan is [`PLAN`], with the design of `Menu` open, where an auditor reads each change below `src/keys`.
fn keys_audited() -> Outcome<Desk> {
    let desk = Desk::open()?
        .with_designs(DESIGNS)?
        .with_path((REPO, "src/keys/**"), "secrets")?
        .reviewed_by("security-auditor", "secrets");
    fs::write(desk.path("plan.md"), format!("{HEAD}{PLAN}"))?;
    let menu: Subtask = format!("{}/Menu", desk.task).parse()?;
    let mut lead = desk.co("team-lead");
    let design = lead.design(&menu, Asked::default())?;
    lead.opens_design(&design, &pull(DESIGN))?;
    drop(lead);
    Ok(desk)
}

/// Breaks: tag a design for the files of its own change alone; keep the tag once no row names such a file; take the path of
/// another repository for it; or read the rows of a request that is no design.
#[test]
fn a_design_is_tagged_for_the_files_that_its_rows_name() -> Outcome {
    let desk = keys_audited()?;
    let mut github = FakeGitHub::new();
    let mut looked = |letters: &str, files: &str| -> Outcome<bool> {
        let head = commit_id(letters);
        let rows = ROWS.replace("a.rs", files);
        let file = format!("designs/{}-Menu/rows.md", desk.task);
        let at = (DESIGNS.to_owned(), file, head.to_string());
        github.texts.insert(at, format!("{HEAD}{rows}"));
        desk.co("manager")
            .tag_by_content(&github, &pull(DESIGN), &head)?;
        let task = desk.store().load(&desk.task)?;
        let groups = task.called_by_content(&pull(DESIGN), "secrets");
        Ok(groups.is_some_and(|groups| groups == [["security-auditor".to_owned()]]))
    };
    assert!(!looked("aa", "src/menu.rs")?);
    assert!(looked("bb", &format!("{REPO}: src/keys/sign.rs"))?);
    assert!(!looked("cc", "acme/other: src/keys/sign.rs")?);
    assert!(looked(
        "dd",
        &format!("{REPO}: src/menu.rs, src/keys/sign.rs")
    )?);
    Ok(())
}

/// Breaks: give a row of 13 points to whoever is free; refuse one of 8, one that somebody took, or each where no repository
/// holds designs; or leave out how far its design is.
#[test]
fn a_large_row_goes_to_nobody_before_it_is_split() -> Outcome {
    let desk = Desk::open()?.with_designs(DESIGNS)?;
    desk.hire("dev-a", "developer", "claude")?;
    let took =
        "| Roof. big | dev-b (took; was free (developer)) | d.rs | | 21 | open |\n";
    fs::write(desk.path("plan.md"), format!("{HEAD}{PLAN}{took}"))?;
    let roster = Roster::of(desk.store())?;
    let member = roster.member("dev-a").ok_or("dev-a is hired")?;
    let session = Session {
        id: member.session.clone(),
        claude: None,
    };
    let closed = Cell::new(false);
    let refused = |row: &str, designs_first: bool| -> Outcome<Option<String>> {
        let of_task = desk.task.parse()?;
        let limits = StaffLimits {
            designs_first,
            closed: closed.get().then_some(of_task).into_iter().collect(),
            ..StaffLimits::default()
        };
        let taker = Taker {
            member,
            session: &session,
            limits: &limits,
            staff: None,
        };
        let task = desk.store().load(&desk.task)?;
        let row = desk.store().plan(&desk.task)?.one_row(row)?;
        let refusal = task.take_refusal(&taker, &row);
        Ok(refusal.map(|why| why.reason().to_owned()))
    };
    let id = &desk.task;
    let says = |then: &str| {
        format!(
            "row Menu of {id} has 13 points, so it is designed before anybody builds it: {then}"
        )
    };
    let opens = says(&format!("`co pr design {id}/Menu` opens its design"));
    assert_eq!(refused("Menu", true)?, Some(opens.clone()));
    assert_eq!(refused("Menu", false)?, None);
    closed.set(true);
    assert_eq!(
        refused("Menu", true)?,
        None,
        "nobody else may read a design of it"
    );
    closed.set(false);
    assert_eq!(refused("Fee", true)?, None);
    let taken = refused("Roof", true)?.ok_or("it is dev-b's")?;
    assert!(taken.contains("is not free"), "{taken}");

    let mut lead = desk.co("team-lead");
    let design = lead.design(&format!("{id}/Menu").parse()?, Asked::default())?;
    lead.opens_design(&design, &pull(DESIGN))?;
    let open = says(&format!("{DESIGN} is its design, and is open"));
    assert_eq!(refused("Menu", true)?, Some(open));
    for (state, then) in [
        (PrState::Closed, opens),
        (
            PrState::Merged,
            says(&format!(
                "{DESIGN} is merged, and `co plan split {id}/Menu` writes its rows into the plan"
            )),
        ),
    ] {
        let url = pull(DESIGN).into();
        desk.write_as("manager", PrSettled { url, state })?;
        assert_eq!(refused("Menu", true)?, Some(then), "{state:?}");
    }
    let whole = |url: &str| RowsDesigned {
        rows: Vec::new(),
        of: "Menu".to_owned(),
        url: pull(url),
        commit: commit_id("aa"),
    };
    desk.write_as("team-lead", whole(ANEW))?;
    assert!(refused("Menu", true)?.is_some(), "another design's word");
    desk.write_as("team-lead", whole(DESIGN))?;
    assert_eq!(refused("Menu", true)?, None, "it lists no rows");
    Ok(())
}

/// Breaks: give a row of 8 points that touches money to whoever is free; refuse one that touches nothing, that says nothing, a
/// smaller one, or a part that a design made.
#[test]
fn a_risky_row_goes_to_nobody_before_its_design() -> Outcome {
    let desk = Desk::open()?.with_designs(DESIGNS)?;
    let head = "| row | owner | points | risk | state |\n|---|---|---|---|---|\n";
    let rows = "| Till. it pays | free (developer) | 8 | money | open |\n\
                | Key. it signs | free (developer) | 8 | Keys, shared format | open |\n\
                | Wall. a colour | free (developer) | 8 | none | open |\n\
                | Old. a door | free (developer) | 8 | | open |\n\
                | Coin. one | free (developer) | 5 | money | open |\n\
                | Part. of a till | free (developer) | 8 | money | open |\n";
    fs::write(desk.path("plan.md"), format!("{head}{rows}"))?;
    let split = RowsDesigned {
        rows: vec!["Part".to_owned()],
        of: "Shop".to_owned(),
        url: pull(DESIGN),
        commit: commit_id("aa"),
    };
    desk.write_as("team-lead", split)?;
    let task = desk.store().load(&desk.task)?;
    let plan = desk.store().plan(&desk.task)?;
    let rows = plan.every().iter();
    let first: Vec<&str> = rows
        .filter(|row| LargeRow::of(&task, row).is_some())
        .map(Row::id)
        .collect();
    assert_eq!(first, ["Till", "Key"]);
    Ok(())
}

/// Breaks: leave a row refused whose design lists no rows; free one whose design lists some; or write it twice.
#[test]
fn a_design_without_rows_leaves_its_row_whole() -> Outcome {
    let case = Case::open(ROWS)?;
    assert!(
        !case
            .desk
            .co("manager")
            .leaves_whole(&case.github, &case.menu())?
    );
    assert!(!case.task()?.is_left_whole("Menu"));

    let mut case = case;
    case.github.texts.clear();
    for _ in 0..2 {
        let mut co = case.desk.co("manager");
        assert!(co.leaves_whole(&case.github, &case.menu())?);
    }
    let task = case.task()?;
    assert!(task.is_left_whole("Menu"));
    let behind = task
        .design_behind("Menu")
        .ok_or("whoever takes it reads it")?;
    assert_eq!((behind.of.as_str(), &behind.url), ("Menu", &pull(DESIGN)));
    let told = |event: &&Arc<Event>| matches!(event.body, Body::RowsDesigned(_));
    assert_eq!(task.events.iter().filter(told).count(), 1);
    Ok(())
}

/// Menu is a part of Shop's design, and was designed again. Break: hand its taker the older design.
#[test]
fn a_part_that_was_designed_again_shows_its_own_design() -> Outcome {
    let mut case = Case::open(ROWS)?;
    let split = RowsDesigned {
        rows: vec!["Menu".to_owned()],
        of: "Shop".to_owned(),
        url: pull(ANEW),
        commit: commit_id("aa"),
    };
    case.desk.write_as("team-lead", split)?;
    let behind = |case: &Case| -> Outcome<String> {
        let task = case.task()?;
        Ok(task.design_behind("Menu").ok_or("one")?.url.to_string())
    };
    assert_eq!(behind(&case)?, ANEW);
    case.github.texts.clear();
    let whole = case
        .desk
        .co("manager")
        .leaves_whole(&case.github, &case.menu())?;
    assert!(whole);
    assert_eq!(behind(&case)?, DESIGN);
    Ok(())
}

/// Break: count a person's tag as one that a design's rows called for, and take it back with them.
#[test]
fn a_person_s_tag_of_a_design_stands_whatever_its_rows_name() -> Outcome {
    let desk = keys_audited()?;
    let by_person = PrTagged {
        url: pull(DESIGN).into(),
        importance: "secrets".to_owned(),
        groups: vec![vec!["security-auditor".to_owned()]],
        holds: ScopePlaces::default(),
        without: Vec::new(),
    };
    desk.write_as("manager", by_person)?;
    let mut github = FakeGitHub::new();
    for (letters, files) in [("aa", "src/keys/sign.rs"), ("bb", "src/menu.rs")] {
        let head = commit_id(letters);
        let rows = ROWS.replace("a.rs", &format!("{REPO}: {files}"));
        let file = format!("designs/{}-Menu/rows.md", desk.task);
        let at = (DESIGNS.to_owned(), file, head.to_string());
        github.texts.insert(at, format!("{HEAD}{rows}"));
        desk.co("manager")
            .tag_by_content(&github, &pull(DESIGN), &head)?;
        let task = desk.store().load(&desk.task)?;
        let tags = task.tags.get(&pull(DESIGN)).ok_or("no tags")?;
        assert!(tags.iter().any(|tag| tag == "secrets"), "{files}");
        let called = task.called_by_content(&pull(DESIGN), "secrets");
        assert_eq!(called, None, "{files}");
    }
    Ok(())
}
