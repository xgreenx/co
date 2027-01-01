//! `page.work` of a review, and the same for an older page as `page.review`.

use std::{
    fs,
    sync::Arc,
};

use co_core::{
    Refusal,
    WATCHER,
    daemon::Serves as _,
};
use co_messages::messages::record::Record;
use co_page::{
    review::{
        Review,
        Reviews,
    },
    work::{
        Ask,
        Lain,
        LastRead,
        Lie,
        Lies,
        OfReview,
        Seats,
        TakenSeat,
        Work,
        Works,
    },
};
use co_store::{
    action::Action,
    log::LogRow as _,
    roster::{
        Change,
        FOLDER,
        Holds,
        Roster,
    },
    store::CURRENT,
};

use crate::{
    Company,
    MEMBERS,
    Mail,
    Outcome,
    TASKS,
};

const REV: &str = "local_rev";
const CONVERSATION: &str = "01234567-89ab-4cde-8f01-23456789abcd";
const SINCE: &str = "2026-05-04T10:00:00+00:00";

struct One(TakenSeat);

impl Seats for One {
    fn taken(&self) -> Result<Vec<TakenSeat>, Refusal> {
        Ok(vec![self.0.clone()])
    }
}

/// Where the one conversation lies.
struct Here(Lain);

impl Lies for Here {
    fn of(&self, _: &Roster, _: &[Action]) -> Result<Lie, Refusal> {
        Ok(Lie::Here(self.0.clone()))
    }
}

/// A review with its call, a line of each kind, a message about other work and a text that is held back.
pub(crate) fn sample() -> Outcome<(Work, Review)> {
    let company = Company::of(&MEMBERS)?;
    company.open(&TASKS[0], 0)?;
    let began = Change::Holds(Holds {
        at: SINCE.parse()?,
        session: REV.into(),
        conversation: CONVERSATION.into(),
        actions: vec!["reviewer/review/acme/site#12".parse()?],
        begun: true,
        given: Vec::new(),
    });
    let staff = company.tasks().join(FOLDER).join(CURRENT);
    let log = fs::read_to_string(&staff)?;
    fs::write(&staff, format!("{log}{}\n", began.line()?))?;

    let call = "Please read https://github.com/acme/site/pull/12 of T-0001.";
    let ask = |n: u32, at: &str, from, text| {
        let mail = Mail {
            at: &format!("2026-05-04T{at}+00:00"),
            from,
            to: REV,
            text,
        };
        Ok::<_, Box<dyn std::error::Error>>(Record::Sent(
            mail.sent(format!("M-{}", 200_000 + n).parse()?)?,
        ))
    };
    let dev = ("local_dev", "dev-1");
    let room = company.room(vec![
        ask(1, "10:00:00", (WATCHER, WATCHER), call)?,
        ask(2, "10:04:00", dev, "T-0001 now sells by weight too.")?,
        ask(
            3,
            "10:05:00",
            ("local_dev2", "dev-2"),
            "When is the map ready?",
        )?,
    ])?;

    let blocks = [
        r#"{"type":"text","text":"I read the basket first."}"#,
        r#"{"type":"tool_use","name":"Bash","input":{"command":"git diff","description":"Show the change"}}"#,
        r#"{"type":"tool_use","name":"Read","input":{"file_path":"/site/basket.rs"}}"#,
        r#"{"type":"tool_use","name":"Grep","input":{}}"#,
        r#"{"type":"tool_use","name":"WebFetch","input":{}}"#,
        r#"{"type":"tool_use","name":"Agent","input":{}}"#,
        r#"{"type":"tool_use","name":"Write","input":{"file_path":"/notes/findings.md"}}"#,
        r#"{"type":"tool_use","name":"Skill","input":{}}"#,
        r#"{"type":"tool_use","name":"Bash","input":{"command":"ls"}}"#,
        r#"{"type":"text","text":"Ask ada@example.org."}"#,
        r#"{"type":"text","text":"The weight is rounded twice."}"#,
    ];
    let lines = blocks.iter().zip(1..).map(|(block, minute)| {
        format!(
            "{{\"type\":\"assistant\",\"timestamp\":\"2026-05-04T10:{minute:02}:30.000Z\",\"message\":{{\"content\":[{block}]}}}}\n"
        )
    });
    let file = company.home.path().join(format!("{CONVERSATION}.jsonl"));
    fs::write(&file, lines.collect::<String>())?;
    let here = Lain {
        file,
        inode: 1,
        session: REV.into(),
        runs: Some(SINCE.parse()?),
        laid: None,
        began: Some(SINCE.parse()?),
    };

    let seat = TakenSeat {
        change: "https://github.com/acme/site/pull/12".parse()?,
        task: "T-0001".into(),
        to: REV.into(),
        name: Some("rev-1".into()),
        since: SINCE.parse()?,
        text: call.into(),
    };
    let of = OfReview {
        change: seat.change.clone(),
        reader: "rev-1".parse()?,
    };
    let works = Arc::new(Works {
        seats: Arc::new(One(seat)),
        lies: Arc::new(Here(here)),
        staff: company.staff(),
        room,
        screens: company.screens(),
        build: company.build(),
        read: LastRead::default(),
    });
    let work = works.serve(Ask::Review(of.clone()))?;
    Ok((work, Reviews(works).serve(of)?))
}
