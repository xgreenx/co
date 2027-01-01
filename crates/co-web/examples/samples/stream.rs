//! `page.stream`: the first answer, for what the samples of its topics' routes tell.

use std::{
    sync::Arc,
    time::Duration,
};

use co_core::daemon::Serves as _;
use co_messages::traffic::TrafficRoute;
use co_page::{
    day::DayRoute,
    disk::{
        DiskRoute,
        DiskStands,
    },
    gripes::GripesRoute,
    mail::MailRoute,
    members::{
        Crew,
        MembersRoute,
    },
    merges::MergesRoute,
    notes::{
        Learned,
        NotesRoute,
    },
    roles::RolesRoute,
    runs::RunsRoute,
    stream::{
        Changes,
        Lately,
        OpenMail,
        OpenWork,
        ReadsAhead,
        RecentDay,
        Stream,
        Streams,
        Topic,
    },
    switches::{
        Switches,
        SwitchesRoute,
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
    wishes::WishesRoute,
};

use crate::{
    Company,
    Hand,
    MEMBERS,
    Outcome,
    Told,
    day,
    gripes,
    merges,
    roles,
    runs,
    table,
    talk,
    traffic,
    wishes,
};

impl ReadsAhead for Told<TasksRoute> {
    fn read_ahead(&self) {}
}

/// The answers of the routes whose samples come from the sample company itself.
pub(crate) struct Sampled {
    pub(crate) crew: Crew,
    pub(crate) open: Standing,
    pub(crate) waits: OnOwner,
    pub(crate) disk: DiskStands,
    pub(crate) learned: Learned,
    pub(crate) switches: Switches,
}

pub(crate) fn sample(
    Sampled {
        crew,
        open,
        waits,
        disk,
        learned,
        switches,
    }: Sampled,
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
            Arc::new(Told::<SwitchesRoute>(switches)),
            Arc::new(Told::<NotesRoute>(learned)),
            Arc::new(Told::<GripesRoute>(gripes::sample()?)),
            Arc::new(Told::<WishesRoute>(wishes::sample()?)),
            Arc::new(Told::<RolesRoute>(roles::sample()?)),
            Arc::new(Lately {
                messages: Arc::new(Told::<TrafficRoute>(traffic::sample()?)),
                clock: clock.clone(),
            }),
            Arc::new(RecentDay {
                days: Arc::new(Told::<DayRoute>(day::sample()?)),
                clock: clock.clone(),
            }),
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
            Topic::Switches,
            Topic::Notes,
            Topic::Gripes,
            Topic::Wishes,
            Topic::Roles,
            Topic::Messages,
            Topic::Day,
        ]
        .into(),
        poll: Duration::ZERO,
        anew: false,
    })?)
}
