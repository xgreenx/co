//! What the application may tell of the company's tasks, over a real store.

use std::{
    fs,
    sync::Arc,
};

use co_cli::cmd::slack::{
    released::ReleasedTasks,
    shelf::Pages as _,
};
use co_core::{
    Build,
    KeptBack,
    PrLinked,
    PullRequestRef,
    Released,
    StaffLimits,
};
use co_fixtures::{
    movers::{
        FoundLast,
        none_carried,
    },
    settings::settings,
    tasks::{
        URL,
        session,
    },
};
use co_github::Size;
use co_ledger::decisions::KeptLedger;
use co_page::{
    link::Sizes,
    tasks::OpenTasks,
};
use co_reader::SlackLevel;
use co_watch::unnamed::StoreScreens;

use crate::chat_tasks::{
    ADA,
    Office,
    Outcome,
    message,
    words,
};

impl Office {
    fn released(&self) -> Outcome<ReleasedTasks> {
        let (build, now) = (Build::compiled(), &self.tasks.now);
        let screens = StoreScreens::of(
            build.clone(),
            settings(StaffLimits::default()),
            Arc::clone(&now.staff),
            Arc::clone(self.company.shared().reading()),
            Arc::clone(&now.room),
        );
        Ok(ReleasedTasks(OpenTasks {
            store: Arc::clone(self.company.shared().reading()),
            staff: Arc::clone(&now.staff),
            questions: now.room.clone(),
            screens: Arc::new(screens),
            build,
            written: Arc::default(),
            ledger: Arc::new(KeptLedger::of(Arc::clone(self.company.shared().reading()))),
            sizes: Arc::new(Untold),
            movers: Arc::new(FoundLast::of(None)),
            carried: none_carried(),
        }))
    }
}

/// A GitHub that told no size yet.
struct Untold;

impl Sizes for Untold {
    fn size(&self, _: &PullRequestRef) -> Option<Size> {
        None
    }
}

/// Break: tell of a task that nobody released, or of every member and blocker of one that is.
#[test]
fn a_task_is_told_of_while_it_is_released() -> Outcome {
    let office = Office::open()?;
    office.tasks.hand(&words(ADA, 1, 1, "Paint the door"))?;
    let id = office.opens(&message(1))?;
    let folder = office.company.root().join(id.to_string());
    fs::write(
        folder.join("intake.md"),
        "- **Goal**: A red door. It costs little.\n",
    )?;
    let released = office.released()?;
    assert_eq!(released.pages()?, []);

    office.writes(&id.to_string(), Released {})?;
    office.writes(
        &id.to_string(),
        PrLinked {
            url: URL.parse::<PullRequestRef>()?.into(),
            author: String::new(),
        },
    )?;
    let pages = released.pages()?;
    let [page] = &pages[..] else {
        return Err(format!("{pages:?}").into());
    };
    assert_eq!(
        (page.name.clone(), page.level),
        (format!("tasks/{id}"), SlackLevel::Work)
    );
    let lines: Vec<&str> = page.text.lines().skip(1).collect();
    assert_eq!(
        lines,
        [
            "goal: A red door.",
            "step: intake",
            &format!("open change: {URL}")
        ]
    );

    office.writes(&id.to_string(), KeptBack::default())?;
    assert_eq!(released.pages()?, []);
    Ok(())
}

/// Break: tell a goal or a title as it stands, and it says that a task nobody released is there.
#[test]
fn a_text_that_names_a_task_nobody_released_is_not_told() -> Outcome {
    let office = Office::open()?;
    let manager = session("local_manager");
    let (goal, title) = (
        office.company.create("Paint the door", &manager).id,
        office
            .company
            .create("Paint what T-0001 built", &manager)
            .id,
    );
    let intake = office.company.root().join(&goal).join("intake.md");
    fs::write(intake, "- **Goal**: A red door once t-0001 is done.\n")?;
    for task in [&goal, &title] {
        office.writes(task, Released {})?;
    }
    let released = office.released()?;
    let told = || -> Outcome<Vec<String>> {
        Ok(released
            .pages()?
            .into_iter()
            .map(|page| page.text)
            .collect())
    };
    assert_eq!(told()?, [format!("{goal}: Paint the door\nstep: intake\n")]);

    office.writes("T-0001", Released {})?;
    let told = told()?;
    let whole = [
        format!(
            "{goal}: Paint the door\ngoal: A red door once t-0001 is done.\nstep: intake\n"
        ),
        format!("{title}: Paint what T-0001 built\nstep: intake\n"),
    ];
    assert!(whole.iter().all(|page| told.contains(page)), "{told:?}");
    Ok(())
}
