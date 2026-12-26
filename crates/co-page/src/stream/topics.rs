//! What the page's state is about: each topic with what it comes from and the entries it is made of.

use std::{
    str::FromStr,
    sync::Arc,
    thread,
};

use co_core::{
    At,
    Clock,
    Refusal,
    ScopedAnswer as _,
    daemon::{
        Route,
        Serves,
    },
};
use co_github::Beside as _;
use co_messages::{
    messages::{
        mailroom::Mailroom,
        room::{
            Part,
            Room,
        },
    },
    traffic::{
        Start,
        TrafficRoute,
    },
};
use serde::{
    Deserialize,
    Serialize,
    de::{
        IntoDeserializer as _,
        value::Error,
    },
};

use crate::{
    disk::{
        DiskRoute,
        DiskStands,
    },
    mail::MailRoute,
    members::{
        Crew,
        MembersRoute,
    },
    merges::{
        Merges,
        MergesRoute,
    },
    runs::{
        RunsRoute,
        TestRuns,
        TestedRequest,
    },
    stream::{
        Entry,
        MergesHead,
        OffUntil,
        RunsHead,
        TestsRead,
        WaitsHead,
    },
    table::TableRoute,
    tasks::TasksRoute,
    waits::{
        OnOwner,
        WaitsRoute,
    },
};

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
    /// What the owner has not read, and who waits for whose answer.
    Mail,
    /// What waits for the owner.
    Waits,
    /// The machine's disk, as the last look found it.
    Disk,
}

impl Topic {
    /// Whether its entries hold a mark that a press must carry.
    pub fn grants(self) -> bool {
        match self {
            Topic::Waits | Topic::Disk => true,
            Topic::Table | Topic::Staff | Topic::Runs | Topic::Merges | Topic::Mail => {
                false
            }
        }
    }
}

impl FromStr for Topic {
    type Err = Error;

    fn from_str(name: &str) -> Result<Topic, Error> {
        Topic::deserialize(name.into_deserializer())
    }
}

/// A route whose answer to an ask that names nothing is a topic.
pub trait Topical: Route<Ask: Default> {
    /// Which.
    const TOPIC: Topic;
    /// What it comes from, beside what the page never shows, which moves every topic.
    const PARTS: &'static [Part];
    /// What it comes from in the messages.
    const MAIL: FromMail;

    /// The entries of `answer`.
    fn entries(answer: Self::Answer) -> Vec<Entry>;

    /// When `answer` becomes another one though nothing moves; none where time alone changes nothing.
    fn next(_: &Self::Answer) -> Option<At> {
        None
    }
}

/// What a topic comes from in the messages.
#[derive(Clone, Copy)]
pub enum FromMail {
    /// Nothing.
    Nothing,
    /// The owner's list.
    List,
    /// The questions of the tasks, and the owner's words with the answers to them.
    Rows,
    /// Any message.
    All,
}

impl Topical for RunsRoute {
    const TOPIC: Topic = Topic::Runs;
    /// The title and the owner of a request come from its task.
    const PARTS: &'static [Part] = &[Part::Runs, Part::Store];
    const MAIL: FromMail = FromMail::Nothing;

    fn entries(TestRuns { requests, here, .. }: TestRuns) -> Vec<Entry> {
        let head = RunsHead {
            hours: TestRuns::HOURS,
            queue: here.is_some(),
        };
        let read = requests
            .iter()
            .map(|TestedRequest { tested, read }| TestsRead {
                pr: tested.pr.clone(),
                read: *read,
            });
        let mut entries = vec![Entry::Runs(head), Entry::TestsRead(read.collect())];
        entries.extend(
            requests
                .into_iter()
                .map(|request| Entry::Tested(Box::new(request.tested))),
        );
        entries.extend(
            here.into_iter()
                .flatten()
                .map(|run| Entry::Run(Box::new(run))),
        );
        entries
    }
}

impl Topical for MergesRoute {
    const TOPIC: Topic = Topic::Merges;
    /// Which requests settled, and the settings.
    const PARTS: &'static [Part] = &[Part::Store];
    const MAIL: FromMail = FromMail::All;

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
        [Entry::Merges(head)]
            .into_iter()
            .chain(holds)
            .chain(merged)
            .collect()
    }
}

impl Topical for MembersRoute {
    const TOPIC: Topic = Topic::Staff;
    /// An ask between members and its answer begin and end a turn, which the sessions tell.
    const PARTS: &'static [Part] = &[Part::Staff, Part::Store, Part::Runs];
    const MAIL: FromMail = FromMail::Nothing;

    fn entries(Crew { members }: Crew) -> Vec<Entry> {
        let staff =
            Entry::Staff(members.iter().map(|member| member.name.clone()).collect());
        let each = members
            .into_iter()
            .map(|member| Entry::Member(Box::new(member)));
        [staff].into_iter().chain(each).collect()
    }
}

impl Topical for WaitsRoute {
    const TOPIC: Topic = Topic::Waits;
    /// A blocker and a decision stand in the store.
    const PARTS: &'static [Part] =
        &[Part::Store, Part::Buttons, Part::Conflicts, Part::Answers];
    const MAIL: FromMail = FromMail::List;

    fn entries(waits: OnOwner) -> Vec<Entry> {
        let head = WaitsHead {
            items: waits.items.iter().map(|item| item.n).collect(),
            blockers: waits
                .blockers
                .iter()
                .map(|waiting| waiting.blocker.clone())
                .collect(),
            lists: waits.lists.iter().map(|pressed| pressed.list).collect(),
            hidden: waits.hidden,
            later: waits
                .later
                .iter()
                .map(|off| OffUntil {
                    item: off.item.n,
                    until: off.until,
                })
                .collect(),
            later_hidden: waits.later_hidden,
            unread: waits.unread,
        };
        let off = waits.later.into_iter().map(|off| off.item);
        let items = waits.items.into_iter().chain(off);
        let blockers = waits.blockers.into_iter();
        [Entry::Waits(head)]
            .into_iter()
            .chain(items.map(|item| Entry::Item(Box::new(item))))
            .chain(blockers.map(|blocker| Entry::Blocker(Box::new(blocker))))
            .chain(waits.lists.into_iter().map(Entry::Pressed))
            .collect()
    }

    /// The next item that is put off comes back.
    fn next(waits: &OnOwner) -> Option<At> {
        waits.later.first().map(|off| off.until)
    }
}

impl Topical for DiskRoute {
    const TOPIC: Topic = Topic::Disk;
    const PARTS: &'static [Part] = &[Part::Disk];
    const MAIL: FromMail = FromMail::Nothing;

    fn entries(DiskStands { facts, kinds }: DiskStands) -> Vec<Entry> {
        let kinds = kinds
            .into_iter()
            .map(|kind| Entry::DiskKind(Box::new(kind)));
        [Entry::Disk(Box::new(facts))]
            .into_iter()
            .chain(kinds)
            .collect()
    }
}

/// How often each thing moved that a topic comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved(Vec<u64>);

impl Moved {
    /// That of `parts`, and of what `mail` names in the messages.
    fn of(room: &Room, mailroom: &Mailroom, parts: &[Part], mail: FromMail) -> Moved {
        let mail = match mail {
            FromMail::Nothing => vec![],
            FromMail::List => vec![mailroom.list_changes()],
            FromMail::Rows => {
                vec![mailroom.questions().changes(), mailroom.word_changes()]
            }
            FromMail::All => vec![mailroom.seq().0],
        };
        Moved(
            parts
                .iter()
                .map(|part| room.moves(*part))
                .chain(mail)
                .collect(),
        )
    }
}

/// What tells a topic: the handler of a [`Topical`] route.
pub trait Source: Send + Sync {
    /// Which.
    fn topic(&self) -> Topic;

    /// How often each thing moved in `room` that it comes from.
    fn moved(&self, room: &Room, mailroom: &Mailroom) -> Moved;

    /// What it is now.
    fn tell(&self) -> Result<Told, Refusal>;
}

/// What a source tells of its topic.
pub struct Told {
    /// Its entries.
    pub entries: Vec<Entry>,
    /// When they change though nothing moves.
    pub next: Option<At>,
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

    fn tell(&self) -> Result<Told, Refusal> {
        let answer = self.serve(<H::Route as Route>::Ask::default())?;
        Ok(Told {
            next: <H::Route as Topical>::next(&answer),
            entries: <H::Route as Topical>::entries(answer),
        })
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

    /// A row holds the questions it waits for, the owner's comments and the answers to them.
    fn moved(&self, room: &Room, mailroom: &Mailroom) -> Moved {
        Moved::of(room, mailroom, Self::PARTS, FromMail::Rows)
    }

    fn tell(&self) -> Result<Told, Refusal> {
        let (table, open) = thread::scope(|scope| {
            let open = scope.beside(|| self.open.serve(()));
            (self.table.serve(()), open.joined())
        });
        Ok(Told {
            entries: Entry::of_table(table?, open?),
            next: None,
        })
    }
}

/// Tells [`Topic::Mail`]: what the owner has not read, and the open asks between members.
pub struct OpenMail<U, M> {
    /// The handler of what is not read.
    pub unread: Arc<U>,
    /// The handler of the messages between members.
    pub messages: Arc<M>,
    /// The time.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl<U, M> OpenMail<U, M> {
    /// The members' names stand in the store.
    const PARTS: &'static [Part] = &[Part::Store, Part::Answers];
}

impl<U, M> Source for OpenMail<U, M>
where
    U: Serves<Route = MailRoute, Error = Refusal>,
    M: Serves<Route = TrafficRoute, Error = Refusal>,
{
    fn topic(&self) -> Topic {
        Topic::Mail
    }

    fn moved(&self, room: &Room, mailroom: &Mailroom) -> Moved {
        Moved::of(room, mailroom, Self::PARTS, FromMail::All)
    }

    fn tell(&self) -> Result<Told, Refusal> {
        let unread = self.unread.serve(())?.tasks;
        // Every ask, however old, and no message from before now.
        let asks = self
            .messages
            .serve(Start::Since(self.clock.now().into()))?
            .asks;
        let unread = unread.into_iter().map(Entry::Mail);
        Ok(Told {
            entries: unread.chain(asks.into_iter().map(Entry::Ask)).collect(),
            next: None,
        })
    }
}
