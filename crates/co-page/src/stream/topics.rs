//! What the page's state is about: each topic with what it comes from and the entries it is made of.

use std::str::FromStr;
use std::sync::Arc;
use std::thread;

use co_core::daemon::{Route, Serves};
use co_core::{Refusal, ScopedAnswer as _};
use co_messages::messages::mailroom::Mailroom;
use co_messages::messages::room::{Part, Room};
use serde::de::IntoDeserializer as _;
use serde::de::value::Error;
use serde::{Deserialize, Serialize};

use crate::mail::{Mail, MailRoute};
use crate::members::{Crew, MembersRoute};
use crate::merges::{Merges, MergesRoute};
use crate::runs::{RunsRoute, TestRuns, TestedRequest};
use crate::stream::{Entry, MergesHead, RunsHead, TestsRead};
use crate::table::TableRoute;
use crate::tasks::TasksRoute;

/// What some entries are about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    /// The open tasks and their rows.
    Table,
    /// The standing members.
    Staff,
    /// The tests, on GitHub and in this machine's queue.
    Runs,
    /// The requests on hold, and those that merged by themselves.
    Merges,
    /// What the owner has not read.
    Mail,
}

impl FromStr for Topic {
    type Err = Error;

    fn from_str(name: &str) -> Result<Topic, Error> {
        Topic::deserialize(name.into_deserializer())
    }
}

/// A route whose answer is a topic.
pub trait Topical: Route<Ask = ()> {
    /// Which.
    const TOPIC: Topic;
    /// What it comes from, beside what the page never shows, which moves every topic.
    const PARTS: &'static [Part];
    /// Whether it comes from the messages too.
    const MAIL: bool;

    /// The entries of `answer`.
    fn entries(answer: Self::Answer) -> Vec<Entry>;
}

impl Topical for RunsRoute {
    const TOPIC: Topic = Topic::Runs;
    /// The title and the owner of a request come from its task.
    const PARTS: &'static [Part] = &[Part::Runs, Part::Store];
    const MAIL: bool = false;

    fn entries(TestRuns { requests, here, .. }: TestRuns) -> Vec<Entry> {
        let head = RunsHead {
            hours: TestRuns::HOURS,
            queue: here.is_some(),
        };
        let read = requests.iter().map(|TestedRequest { tested, read }| TestsRead {
            pr: tested.pr.clone(),
            read: *read,
        });
        let mut entries = vec![Entry::Runs(head), Entry::TestsRead(read.collect())];
        entries.extend(
            requests
                .into_iter()
                .map(|request| Entry::Tested(Box::new(request.tested))),
        );
        entries.extend(here.into_iter().flatten().map(|run| Entry::Run(Box::new(run))));
        entries
    }
}

impl Topical for MergesRoute {
    const TOPIC: Topic = Topic::Merges;
    /// Which requests settled, and the settings.
    const PARTS: &'static [Part] = &[Part::Store];
    const MAIL: bool = true;

    fn entries(merges: Merges) -> Vec<Entry> {
        let head = MergesHead {
            switched: merges.switched,
            repos: merges.repos,
            hidden: merges.hidden,
            merged_days: merges.merged_days,
            merged_more: merges.merged_more,
            merged_hidden: merges.merged_hidden,
        };
        let holds = merges.holds.into_iter().map(Entry::Hold);
        let merged = merges.merged.into_iter().map(Entry::Merged);
        [Entry::Merges(head)].into_iter().chain(holds).chain(merged).collect()
    }
}

impl Topical for MailRoute {
    const TOPIC: Topic = Topic::Mail;
    const PARTS: &'static [Part] = &[Part::Store, Part::Answers];
    const MAIL: bool = true;

    fn entries(Mail { tasks }: Mail) -> Vec<Entry> {
        tasks.into_iter().map(Entry::Mail).collect()
    }
}

impl Topical for MembersRoute {
    const TOPIC: Topic = Topic::Staff;
    /// An ask between members and its answer begin and end a turn, which the sessions tell.
    const PARTS: &'static [Part] = &[Part::Staff, Part::Store, Part::Runs];
    const MAIL: bool = false;

    fn entries(Crew { members }: Crew) -> Vec<Entry> {
        let staff = Entry::Staff(members.iter().map(|member| member.name.clone()).collect());
        let each = members.into_iter().map(|member| Entry::Member(Box::new(member)));
        [staff].into_iter().chain(each).collect()
    }
}

/// How often each thing moved that a topic comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved(Vec<u64>);

impl Moved {
    /// That of `parts`, and of the messages with `mail`.
    fn of(room: &Room, mailroom: &Mailroom, parts: &[Part], mail: bool) -> Moved {
        let mail = mail.then(|| mailroom.seq().0);
        Moved(parts.iter().map(|part| room.moves(*part)).chain(mail).collect())
    }
}

/// What tells a topic: the handler of a [`Topical`] route.
pub trait Source: Send + Sync {
    /// Which.
    fn topic(&self) -> Topic;

    /// How often each thing moved in `room` that it comes from.
    fn moved(&self, room: &Room, mailroom: &Mailroom) -> Moved;

    /// Its entries now.
    fn entries(&self) -> Result<Vec<Entry>, Refusal>;
}

impl<H> Source for H
where
    H: Serves<Error = Refusal, Route: Topical>,
{
    fn topic(&self) -> Topic {
        <H::Route as Topical>::TOPIC
    }

    fn moved(&self, room: &Room, mailroom: &Mailroom) -> Moved {
        Moved::of(
            room,
            mailroom,
            <H::Route as Topical>::PARTS,
            <H::Route as Topical>::MAIL,
        )
    }

    fn entries(&self) -> Result<Vec<Entry>, Refusal> {
        self.serve(()).map(<H::Route as Topical>::entries)
    }
}

/// Tells [`Topic::Table`]: the table, and what the list of the open tasks says beyond it.
pub struct OpenWork<T, O> {
    /// The handler of the table.
    pub table: Arc<T>,
    /// The handler of the open tasks.
    pub open: Arc<O>,
}

impl<T, O> OpenWork<T, O> {
    const PARTS: &'static [Part] = &[
        Part::Store,
        Part::Prs,
        Part::Looks,
        Part::Served,
        Part::Line,
        Part::Answers,
    ];
}

impl<T, O> Source for OpenWork<T, O>
where
    T: Serves<Route = TableRoute, Error = Refusal>,
    O: Serves<Route = TasksRoute, Error = Refusal>,
{
    fn topic(&self) -> Topic {
        Topic::Table
    }

    /// The questions a row waits for stand in the messages.
    fn moved(&self, room: &Room, mailroom: &Mailroom) -> Moved {
        Moved::of(room, mailroom, Self::PARTS, true)
    }

    fn entries(&self) -> Result<Vec<Entry>, Refusal> {
        let (table, open) = thread::scope(|scope| {
            let open = scope.spawn(|| self.open.serve(()));
            (self.table.serve(()), open.joined())
        });
        Ok(Entry::of_table(table?, open?))
    }
}
