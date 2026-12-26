//! What the page's state is about: each topic with what it comes from and the entries it is made of.

use std::str::FromStr;

use co_core::Refusal;
use co_core::daemon::{Route, Serves};
use co_messages::messages::mailroom::Mailroom;
use co_messages::messages::room::{Part, Room};
use serde::de::IntoDeserializer as _;
use serde::de::value::Error;
use serde::{Deserialize, Serialize};

use crate::members::{Crew, MembersRoute};
use crate::stream::Entry;
use crate::table::{Table, TableRoute};

/// What some entries are about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    /// The open tasks and their rows.
    Table,
    /// The standing members.
    Staff,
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

impl Topical for TableRoute {
    const TOPIC: Topic = Topic::Table;
    const PARTS: &'static [Part] = &[
        Part::Store,
        Part::Prs,
        Part::Looks,
        Part::Served,
        Part::Line,
        Part::Answers,
    ];
    const MAIL: bool = true;

    fn entries(table: Table) -> Vec<Entry> {
        Entry::of_table(table)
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
        let mail = <H::Route as Topical>::MAIL.then(|| mailroom.seq().0);
        let parts = <H::Route as Topical>::PARTS.iter().map(|part| room.moves(*part));
        Moved(parts.chain(mail).collect())
    }

    fn entries(&self) -> Result<Vec<Entry>, Refusal> {
        self.serve(()).map(<H::Route as Topical>::entries)
    }
}
