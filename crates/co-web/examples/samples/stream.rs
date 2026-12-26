//! `page.stream`: the first answer, for what the samples of its topics' routes tell.

use std::{
    sync::Arc,
    time::Duration,
};

use co_core::daemon::Serves as _;
use co_messages::traffic::TrafficRoute;
use co_page::{
    disk::{
        DiskRoute,
        DiskStands,
    },
    mail::MailRoute,
    members::{
        Crew,
        MembersRoute,
    },
    merges::MergesRoute,
    runs::RunsRoute,
    stream::{
        Changes,
        OpenMail,
        OpenWork,
        Stream,
        Streams,
        Topic,
    },
    table::TableRoute,
    tasks::{
        Standing,
        TasksRoute,
    },
    waits::{
        OnOwner,
        WaitsRoute,
    },
};

use crate::{
    Company,
    Hand,
    MEMBERS,
    Outcome,
    Told,
    merges,
    runs,
    table,
    talk,
    traffic,
};

pub(crate) fn sample(
    crew: Crew,
    open: Standing,
    waits: OnOwner,
    disk: DiskStands,
) -> Outcome<Changes> {
    let company = Company::of(&MEMBERS)?;
    let work = OpenWork {
        table: Arc::new(Told::<TableRoute>(table::sample()?)),
        open: Arc::new(Told::<TasksRoute>(open)),
    };
    let staff = Arc::new(Told::<MembersRoute>(crew));
    let clock = Arc::new(Hand::at("2026-05-04T08:00:00+00:00")?);
    let mail = OpenMail {
        unread: Arc::new(Told::<MailRoute>(talk::mail()?)),
        messages: Arc::new(Told::<TrafficRoute>(traffic::sample()?)),
        clock: clock.clone(),
    };
    let route = Streams::of(
        vec![
            Arc::new(work),
            staff,
            Arc::new(Told::<RunsRoute>(runs::sample()?)),
            Arc::new(Told::<MergesRoute>(merges::sample()?)),
            Arc::new(mail),
            Arc::new(Told::<WaitsRoute>(waits)),
            Arc::new(Told::<DiskRoute>(disk)),
        ],
        company.room(Vec::new())?,
        clock,
    );
    Ok(route.serve(Stream {
        known: None,
        topics: [
            Topic::Table,
            Topic::Staff,
            Topic::Runs,
            Topic::Merges,
            Topic::Mail,
            Topic::Waits,
            Topic::Disk,
        ]
        .into(),
        poll: Duration::ZERO,
        anew: false,
    })?)
}
