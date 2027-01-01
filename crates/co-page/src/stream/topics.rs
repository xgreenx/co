//! What the page's state is about: each topic with what it comes from and the entries it is made of.

use std::{
    collections::BTreeMap,
    str::FromStr,
    sync::Arc,
    thread,
    time::Duration,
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
        Moves,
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
    day::{
        Ask as DayAsk,
        Day,
        DayRoute,
    },
    disk::{
        DiskRoute,
        DiskStands,
    },
    gripes::{
        Griped,
        GripesRoute,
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
    notes::{
        Learned,
        NotesRoute,
    },
    roles::{
        RolesRoute,
        Setups,
    },
    runs::{
        RunsRoute,
        TestRuns,
        TestedRequest,
    },
    stream::{
        DayEvent,
        DayHead,
        Entry,
        MergesHead,
        MessagesHead,
        NotesHead,
        OffUntil,
        RolesHead,
        RunsHead,
        TestsRead,
        WaitsHead,
        WishKey,
        WishesHead,
    },
    switches::{
        Switches,
        SwitchesRoute,
    },
    table::TableRoute,
    tasks::TasksRoute,
    waits::{
        OnOwner,
        WaitsRoute,
    },
    wishes::{
        Wishes,
        WishesRoute,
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
    /// Whether all work is stopped, and whether this machine builds quietly.
    Switches,
    /// The notes in force.
    Notes,
    /// What cost the members time.
    Gripes,
    /// The owner's wishes.
    Wishes,
    /// How the roles are set up.
    Roles,
    /// The messages between members of the last [`Lately::WINDOW`].
    Messages,
    /// The tasks' events of the last [`RecentDay::WINDOW`].
    Day,
}

impl Topic {
    /// Whether its entries hold a mark that a press must carry.
    pub fn grants(self) -> bool {
        match self {
            Topic::Waits | Topic::Disk => true,
            Topic::Table
            | Topic::Staff
            | Topic::Runs
            | Topic::Merges
            | Topic::Mail
            | Topic::Switches
            | Topic::Notes
            | Topic::Gripes
            | Topic::Wishes
            | Topic::Roles
            | Topic::Messages
            | Topic::Day => false,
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
    /// Which requests settled, and the settings. The size of an open one comes with a look at GitHub, that of a settled
    /// one with its title.
    const PARTS: &'static [Part] = &[Part::Store, Part::Looks, Part::Prs];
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
    const PARTS: &'static [Part] = &[Part::Staff, Part::Store, Part::Runs, Part::Movers];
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
    /// A blocker and a decision stand in the store, and a look at GitHub tells the requests' sizes.
    const PARTS: &'static [Part] = &[
        Part::Store,
        Part::Buttons,
        Part::Conflicts,
        Part::Answers,
        Part::Looks,
    ];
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

impl Topical for SwitchesRoute {
    const TOPIC: Topic = Topic::Switches;
    /// The owner's stop stands in the store; the quiet builds in a file of their own.
    const PARTS: &'static [Part] = &[Part::Store, Part::Quiet];
    const MAIL: FromMail = FromMail::Nothing;

    fn entries(switches: Switches) -> Vec<Entry> {
        vec![Entry::Switches(switches)]
    }
}

impl Topical for NotesRoute {
    const TOPIC: Topic = Topic::Notes;
    /// A note's `shown` comes from the log of showings, which no part tells of: a new showing comes with the store's
    /// next move.
    const PARTS: &'static [Part] = &[Part::Store];
    const MAIL: FromMail = FromMail::Nothing;

    fn entries(learned: Learned) -> Vec<Entry> {
        let head = NotesHead {
            notes: learned.notes.iter().map(|note| note.id).collect(),
            waiting: learned.waiting,
            unread: learned.unread,
        };
        let notes = learned.notes.into_iter();
        [Entry::Notes(head)]
            .into_iter()
            .chain(notes.map(|note| Entry::Note(Box::new(note))))
            .collect()
    }
}

impl Topical for GripesRoute {
    const TOPIC: Topic = Topic::Gripes;
    const PARTS: &'static [Part] = &[Part::Store];
    const MAIL: FromMail = FromMail::Nothing;

    fn entries(Griped { gripes }: Griped) -> Vec<Entry> {
        let order = Entry::Gripes(gripes.iter().map(|gripe| gripe.id).collect());
        let gripes = gripes.into_iter();
        [order]
            .into_iter()
            .chain(gripes.map(|gripe| Entry::Gripe(Box::new(gripe))))
            .collect()
    }
}

impl Topical for WishesRoute {
    const TOPIC: Topic = Topic::Wishes;
    /// A wish's state comes from the plans of its rows.
    const PARTS: &'static [Part] = &[Part::Store];
    const MAIL: FromMail = FromMail::Nothing;

    fn entries(Wishes { wishes, unread }: Wishes) -> Vec<Entry> {
        let head = WishesHead {
            wishes: wishes.iter().map(WishKey::of).collect(),
            unread,
        };
        let wishes = wishes.into_iter();
        [Entry::Wishes(head)]
            .into_iter()
            .chain(wishes.map(|wish| Entry::Wish(Box::new(wish))))
            .collect()
    }
}

impl Topical for RolesRoute {
    const TOPIC: Topic = Topic::Roles;
    /// Who holds a role comes from the sessions. A role's prompt comes from `main` and its effort from the settings, of
    /// which no part tells: a change of them comes with the sessions' next move.
    const PARTS: &'static [Part] = &[Part::Staff];
    const MAIL: FromMail = FromMail::Nothing;

    fn entries(Setups { roles, unread }: Setups) -> Vec<Entry> {
        let head = RolesHead {
            roles: roles.iter().map(|role| role.id.clone()).collect(),
            unread,
        };
        let roles = roles.into_iter();
        [Entry::Roles(head)]
            .into_iter()
            .chain(roles.map(|role| Entry::Role(Box::new(role))))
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

    /// Reads what [`Source::tell`] will need and no message tells: before its first answer, as the messages may still be
    /// opened then.
    fn begin(&self) {}

    /// What it is now.
    fn tell(&self) -> Result<Told, Refusal>;
}

/// A handler that can read a part of its answer ahead.
pub trait ReadsAhead {
    /// Reads what takes long and no message tells, and keeps it for the answers.
    fn read_ahead(&self);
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
        Part::Movers,
        Part::Served,
        Part::Line,
        Part::Seats,
        Part::Answers,
    ];
}

impl<T, O> Source for OpenWork<T, O>
where
    T: Serves<Route = TableRoute, Error = Refusal>,
    O: Serves<Route = TasksRoute, Error = Refusal> + ReadsAhead,
{
    fn topic(&self) -> Topic {
        Topic::Table
    }

    fn begin(&self) {
        self.open.read_ahead();
    }

    /// A row holds the questions it waits for and how many comments the owner made; an answer to one moves the same count.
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

/// How long the oldest entry of a window stays in the answer once the window passed it: `since` and the entries'
/// moments are to the second, and an entry at `since` is in.
const LAST_SECOND: Duration = Duration::from_secs(1);

/// Tells [`Topic::Messages`]: the messages between members of the last [`Lately::WINDOW`], each once.
pub struct Lately<M> {
    /// The handler of the messages between members.
    pub messages: Arc<M>,
    /// The time.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl<M> Lately<M> {
    /// How far back the messages go.
    pub const WINDOW: Duration = Duration::from_secs(30 * 60);
}

impl<M> Source for Lately<M>
where
    M: Serves<Route = TrafficRoute, Error = Refusal>,
{
    fn topic(&self) -> Topic {
        Topic::Messages
    }

    /// A message names its members as the staff does now.
    fn moved(&self, room: &Room, mailroom: &Mailroom) -> Moved {
        Moved::of(room, mailroom, &[Part::Staff], FromMail::All)
    }

    /// Again once the oldest is out of the window.
    fn tell(&self) -> Result<Told, Refusal> {
        let since = At::from(self.clock.now()) - Self::WINDOW;
        let Moves { messages, more, .. } =
            self.messages.serve(Start::MessagesSince(since))?;
        let next = messages
            .first()
            .map(|oldest| oldest.at + Self::WINDOW + LAST_SECOND);
        let head = Entry::Messages(MessagesHead { more });
        let messages = messages
            .into_iter()
            .map(|message| Entry::Message(Box::new(message)));
        Ok(Told {
            entries: [head].into_iter().chain(messages).collect(),
            next,
        })
    }
}

/// Tells [`Topic::Day`]: the tasks' events of the last [`RecentDay::WINDOW`], each once.
pub struct RecentDay<D> {
    /// The handler of the tasks' events.
    pub days: Arc<D>,
    /// The time.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl<D> RecentDay<D> {
    /// How far back the events go.
    pub const WINDOW: Duration = Duration::from_secs(60);
}

impl<D> Source for RecentDay<D>
where
    D: Serves<Route = DayRoute, Error = Refusal>,
{
    fn topic(&self) -> Topic {
        Topic::Day
    }

    fn moved(&self, room: &Room, mailroom: &Mailroom) -> Moved {
        Moved::of(room, mailroom, &[Part::Store], FromMail::Nothing)
    }

    /// Again once the oldest is out of the window.
    fn tell(&self) -> Result<Told, Refusal> {
        let since = At::from(self.clock.now()) - Self::WINDOW;
        let Day {
            events,
            titles,
            next,
            unread,
        } = self.days.serve(DayAsk {
            task: None,
            since: Some(since),
        })?;
        let again = events
            .first()
            .map(|oldest| oldest.at + Self::WINDOW + LAST_SECOND);
        let head = Entry::Day(DayHead {
            titles,
            more: next.is_some(),
            unread,
        });
        let mut seen = BTreeMap::new();
        let events = events.into_iter().map(|happened| {
            let n = seen
                .entry((happened.task.clone(), happened.at))
                .or_insert(0);
            let event = DayEvent { n: *n, happened };
            *n += 1;
            Entry::Happened(Box::new(event))
        });
        Ok(Told {
            entries: [head].into_iter().chain(events).collect(),
            next: again,
        })
    }
}
