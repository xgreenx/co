//! `msg.traffic`: who waits for whom, and who wrote to whom.

use std::sync::{
    Arc,
    Mutex,
};

use co_core::{
    At,
    Clock as _,
    daemon::Serves as _,
};
use co_messages::{
    messages::record::{
        Read,
        Record,
        Sent,
        Switch,
    },
    msg::traffic::Carried,
    traffic::{
        Moves,
        Start,
        TrafficRoute,
    },
};

use crate::{
    Company,
    Hand,
    LEAD,
    MEMBERS,
    Mail,
    NOW,
    Outcome,
};

const DEV: (&str, &str) = ("local_dev", "dev-1");
const DEV2: (&str, &str) = ("local_dev2", "dev-2");
const REV: (&str, &str) = ("local_rev", "rev-1");

/// An ask from before the gate, then a review asked for, a question that was read, and two messages that ask nothing.
pub(crate) fn sample() -> Outcome<Moves> {
    let company = Company::of(&MEMBERS)?;
    let answer = |sent: Sent| Sent {
        answer: true,
        ..sent
    };
    let send = |n: u32, at: &str, from, to: (&str, &str), text| {
        let mail = Mail {
            at: &format!("{at}:00+00:00"),
            from,
            to: to.0,
            text,
        };
        mail.sent(format!("M-{}", 200_000 + n).parse()?)
    };
    let gate = Switch {
        by: LEAD.into(),
        at: "2026-05-03T08:00:00+00:00".parse()?,
    };
    let question = send(
        14,
        "2026-05-04T10:15",
        DEV2,
        DEV,
        "Which year is on the first map of T-0004?",
    )?;
    let read = Read {
        id: question.id,
        reader: DEV.0.into(),
        at: "2026-05-04T10:16:00+00:00".parse()?,
    };
    let review = "Please read https://github.com/acme/site/pull/12 of T-0001.";
    let room = company.room(vec![
        Record::Sent(send(
            3,
            "2026-05-02T10:00",
            REV,
            DEV2,
            "Which room is dry?",
        )?),
        Record::Gated(gate),
        Record::Sent(answer(send(
            11,
            "2026-05-04T10:11",
            REV,
            DEV2,
            "The cellar is dry.",
        )?)),
        Record::Sent(send(12, "2026-05-04T10:12", DEV, REV, review)?),
        Record::Sent(answer(send(
            13,
            "2026-05-04T10:13",
            REV,
            DEV,
            "T-0001 comes next.",
        )?)),
        Record::Sent(question),
        Record::Read(read),
    ])?;
    let now = Hand::at(NOW)?;
    let since = At::from(now.now()) - TrafficRoute::WINDOW;
    let staff = company.staff();
    let route = Carried {
        room,
        works: staff.clone(),
        staff,
        screens: company.screens(),
        clock: Arc::new(now),
        judged: Mutex::default(),
    };
    Ok(route.serve(Start::Since(since))?)
}
