//! `page.waits`: what waits on the owner.

use std::{
    path::Path,
    sync::Arc,
};

use co_core::{
    Acts,
    Blocker,
    Doer,
    PullRequestRef,
    Refusal,
    Sha,
    StaffLimits,
    daemon::Serves as _,
    details::Details,
};
use co_fixtures::settings::settings;
use co_github::{
    ActError,
    Acting,
    Before,
    HeldBack,
    MergeMethod,
    Seen,
};
use co_messages::{
    button::{
        Act,
        Buttons,
        Doing,
        Shown,
        ShownPart,
        fixed::Look,
    },
    messages::{
        mailroom::Mailroom,
        record::{
            Awaited,
            Record,
        },
        room::Room,
    },
    msg::{
        buttons::KeptButtons,
        press::{
            Busy,
            Looks,
            Pressing,
            Waiting,
        },
        requests::{
            Asked,
            KeptRequests,
            Stood,
        },
    },
    send::Secrets,
    word::Words,
};
use co_page::waits::{
    OnOwner,
    OwnerWaits,
};

use crate::{
    Build,
    Company,
    Counted,
    HEAD,
    Hand,
    LEAD,
    MEMBERS,
    NOW,
    Outcome,
    TASKS,
    talk::{
        self,
        Led,
    },
};

/// GitHub as the button finds it: the pull request can be merged. Nobody presses, and no credential is known.
struct Ready;

impl Looks for Ready {
    fn look(&self, act: &Act) -> Result<Look, Refusal> {
        let Act::Merge { pr, base, .. } = act else {
            return Err(Refusal::new("the one button merges"));
        };
        let buttons = Buttons::of(&Build::compiled())?;
        let meaning = buttons.meaning(Doing::Merge {
            repo: &pr.repo,
            branch: base,
            paths: &["calendar.ts".to_owned()],
        });
        let title = ShownPart::new("Title", "A calendar of the days without delivery");
        let shown = Shown::of(act.clone(), vec![title], meaning, Vec::new());
        Ok(Look::Ready(Box::new(shown)))
    }

    fn mended(&self, _: &Act) -> Result<Option<Sha>, Refusal> {
        Ok(None)
    }
}

impl KeptRequests for Ready {
    fn stood(&self, _: &PullRequestRef) -> Option<Stood> {
        let told = NOW.parse().ok()?;
        Some(Stood {
            since: told,
            read: told,
        })
    }

    fn look(&self, act: &Act) -> Result<Option<Look>, Refusal> {
        Looks::look(self, act).map(Some)
    }

    fn ask(&self, _: &PullRequestRef) {}

    fn moves(&self) -> u64 {
        0
    }
}

impl Acting for Ready {
    fn before(&self, _: &Act, _: &Doer, _: bool) -> Result<Before, ActError> {
        unreachable!("nobody presses")
    }

    fn start(&self, _: &Act, _: &Doer, _: &Before) -> Seen {
        unreachable!("nobody presses")
    }

    fn seen(&self, _: &Act, _: &Before, _: Option<&str>) -> Seen {
        unreachable!("nobody presses")
    }

    fn waits(&self, _: &Act, _: &Before) -> Option<HeldBack> {
        None
    }
}

impl Secrets for Ready {
    fn secret(&self, _: &str) -> Option<String> {
        None
    }
}

impl Company {
    /// The buttons of the list in `room`, each looked at once.
    fn buttons(&self, room: &Arc<Room>) -> Outcome<Arc<KeptButtons>> {
        let buttons = KeptButtons::of(Pressing {
            room: Arc::clone(room),
            staff: self.staff(),
            store: Arc::clone(self.store().reading()),
            clock: Arc::new(Hand::at(NOW)?),
            acts: Arc::new(Acts::read(Path::new("no such file"), false)?),
            looks: Arc::new(Ready),
            requests: Arc::new(Ready),
            asked: Asked::default(),
            acting: Arc::new(Ready),
            secrets: Arc::new(Ready),
            busy: Busy::default(),
            waiting: Waiting::open(self.home.path().join(Waiting::FILE)),
        });
        buttons.read_due();
        Ok(Arc::new(buttons))
    }
}

/// Item `n` of the list, which `by` put there at `at`.
fn item(n: u32, by: &str, at: &str, what: &str) -> Outcome<Awaited> {
    Ok(Awaited {
        n,
        by: by.into(),
        at: at.parse()?,
        what: what.into(),
        recommend: "yes".parse()?,
        link: None,
        run: None,
        details: None,
        button: None,
    })
}

fn sundays() -> Outcome<Awaited> {
    Ok(Awaited {
        details: Some(Details {
            task: Some("T-0001".parse()?),
            step: "The calendar is built; Sunday is its last open day.".into(),
            why: "One in five orders asks for a Sunday.".into(),
            act: vec!["Say yes or no to the manager".into()],
            because: "It costs one more driver and brings more than that.".into(),
            choices: vec![
                "yes: The calendar opens Sundays from June.".parse()?,
                "no: Sunday stays grey in the calendar.".parse()?,
            ],
            takes: "one answer".into(),
            by: Some("before June".into()),
            undo: "Close Sundays again; orders already placed are still driven.".into(),
            holds: vec!["T-0001/Calendar".parse()?, "dev-1".parse()?],
            his: None,
        }),
        ..item(
            1,
            LEAD,
            "2026-05-04T09:30:00+00:00",
            "Offer delivery on Sundays?",
        )?
    })
}

fn calendar() -> Outcome<Awaited> {
    let url = "https://github.com/acme/site/pull/12";
    Ok(Awaited {
        link: Some(url.parse()?),
        details: Some(Details {
            task: Some("T-0001".parse()?),
            step: "Written and reviewed.".into(),
            why: "Customers choose a day in it.".into(),
            act: vec![format!("Open {url} and press \"Merge\"")],
            because: "Every check has passed and rev-1 has approved it.".into(),
            choices: vec![
                "yes: The shop shows it within the hour.".parse()?,
                "no: dev-1 changes what you name.".parse()?,
            ],
            takes: "two presses".into(),
            by: None,
            undo: "Merge the change that takes it out again.".into(),
            holds: Vec::new(),
            his: None,
        }),
        button: Some(Act::Merge {
            pr: url.parse()?,
            head: HEAD.parse()?,
            base: "main".into(),
            how: MergeMethod::Squash,
            approves: true,
        }),
        ..item(2, LEAD, "2026-05-04T10:00:00+00:00", "Merge the calendar")?
    })
}

/// A question, a merge with its button, an item of nobody the page knows, one it does not show, and a task's question.
pub(crate) fn sample() -> Outcome<OnOwner> {
    let company = Company::of(&MEMBERS)?;
    company.set("page.toml", "unnamed = [\"T-0008\"]\n")?;
    for (nth, task) in TASKS[..2].iter().enumerate() {
        company.open(task, nth)?;
    }
    let town = Blocker {
        id: "B1".into(),
        role: "developer".into(),
        what: "Which town comes second?".into(),
        to: "owner".into(),
        options: Vec::new(),
        recommend: "the one by the sea".into(),
        details: None,
    };
    company.log(
        "T-0002",
        "2026-05-04T10:30:00+00:00",
        "local_dev",
        town.into(),
    )?;
    let room = company.room(vec![
        Record::Awaited(calendar()?),
        Record::Awaited(item(
            3,
            "local_gone",
            "2026-05-03T10:00:00+00:00",
            "Order new paper",
        )?),
        Record::Awaited(item(
            4,
            LEAD,
            "2026-05-03T11:00:00+00:00",
            "Open the shop of T-0008?",
        )?),
    ])?;
    room.add(talk::asked(sundays()?, room.read(Mailroom::next_id))?)?;
    let clock = Arc::new(Hand::at(NOW)?);
    let words = Words::open(
        &company.home.path().join("words"),
        Arc::new(Led),
        settings(StaffLimits::default()),
        clock.clone(),
    );
    let route = OwnerWaits {
        ledger: company.ledger(),
        buttons: Some(company.buttons(&room)?),
        room,
        words: Arc::new(words),
        staff: company.staff(),
        screens: company.screens(),
        clock,
        build: company.build(),
        sizes: Arc::new(Counted),
    };
    Ok(route.serve(())?)
}
