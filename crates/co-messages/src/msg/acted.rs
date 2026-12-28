//! An ask that its reader's own writes take: once each change and row it names has one, the ask leaves the reader's
//! queue as by `co msg taken`, and its sender reads which writes took it.

use std::{
    collections::BTreeSet,
    fmt,
    str::FromStr,
    sync::LazyLock,
};

use co_core::{
    At,
    Body,
    ChangeName,
    Event,
    PullRequestRef,
    Stored,
    WATCHER,
    pattern,
    regex::Regex,
};
use co_store::{
    Row,
    index::Index,
    order::Subtask,
    task::Task,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    envelope::MessageId,
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        record::{
            Record,
            Sent,
        },
        taken::Taken,
    },
    msg::notices::{
        NoticeError,
        WatcherSends,
    },
};

/// A row across all tasks, `T-0001/Menu`, that stands in no path before it.
static ROW: LazyLock<Regex> = pattern!(r"(?:^|[^\w/.-])(T-\d{4,}/[A-Za-z0-9][\w-]*)");

/// A change by its number, `C-0001`, that stands in no path before it.
static NUMBER: LazyLock<Regex> = pattern!(r"(?:^|[^\w/.-])(C-\d{4,}[\w-]*)");

/// What an ask names that a member writes on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Named {
    /// A change, by its number or by the link of its pull request.
    Request(ChangeName),
    /// A plan row, by its task and its id.
    Row(Subtask),
}

impl Named {
    /// Each change and row `text` names. A file in a task's folder, `T-0001/plan.md`, is no row.
    pub fn in_text(text: &str) -> BTreeSet<Named> {
        let linked = PullRequestRef::linked(text).map(ChangeName::PullRequest);
        let numbered = Named::words(&NUMBER, text).map(ChangeName::Number);
        let changes = linked.chain(numbered).map(Named::Request);
        changes
            .chain(Named::words(&ROW, text).map(Named::Row))
            .collect()
    }

    /// What `pattern` finds in `text` that reads as a `T` and begins no path.
    fn words<T: FromStr>(pattern: &Regex, text: &str) -> impl Iterator<Item = T> {
        pattern.captures_iter(text).filter_map(|found| {
            let found = found.get(1)?;
            let mut after = text[found.end()..].chars();
            let in_path = match after.next() {
                Some('/') => true,
                Some('.') => after.next().is_some_and(char::is_alphanumeric),
                _ => false,
            };
            (!in_path).then(|| found.as_str().parse().ok())?
        })
    }

    /// `name` of a change of `task`, and each other name that it has there.
    fn of_change(task: &Task, name: &ChangeName) -> Vec<Named> {
        let number = match name {
            ChangeName::Number(number) => Some(*number),
            ChangeName::PullRequest(pr) => task.shown.get(pr).copied(),
        };
        let shows = task.shown.iter().filter(|(_, of)| Some(**of) == number);
        let links = shows.map(|(pr, _)| ChangeName::from(pr.clone()));
        let names: BTreeSet<ChangeName> = [name.clone()]
            .into_iter()
            .chain(number.map(ChangeName::Number))
            .chain(links)
            .collect();
        names.into_iter().map(Named::Request).collect()
    }
}

impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Named::Request(change) => change.fmt(f),
            Named::Row(row) => row.fmt(f),
        }
    }
}

/// What is left of a partly done ask, after its line: `; left: https://…, T-0001/Menu`. Nothing for any other.
pub struct LeftOf<'a>(pub &'a [Named]);

impl fmt::Display for LeftOf<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, named) in self.0.iter().enumerate() {
            write!(f, "{} {named}", if n == 0 { "; left:" } else { "," })?;
        }
        Ok(())
    }
}

/// A write that takes an ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Deed {
    /// A verdict on a request.
    Verdict,
    /// The link of a request, or of a row to one.
    Link,
    /// The join of rows into a request.
    Join,
    /// The take of a row.
    Take,
    /// The end of a row.
    End,
}

impl fmt::Display for Deed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Deed::Verdict => "verdict on",
            Deed::Link => "link of",
            Deed::Join => "join of",
            Deed::Take => "take of",
            Deed::End => "end of",
        })
    }
}

/// A write on one named thing: `the verdict on https://…`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Act {
    /// What the write is.
    pub deed: Deed,
    /// What it is on.
    pub on: Named,
}

impl fmt::Display for Act {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the {} {}", self.deed, self.on)
    }
}

/// An act as the store holds it.
#[derive(Clone, Debug)]
struct Done {
    /// The member whose session wrote it.
    member: String,
    at: At,
    act: Act,
    /// For a verdict, the member that linked the request.
    author: Option<String>,
}

/// The acts of all members since a moment.
#[derive(Clone, Debug, Default)]
pub struct Acts(Vec<Done>);

impl Acts {
    /// Those the tasks of `index` hold at `since` or later.
    pub fn since(index: &Index, since: At) -> Acts {
        let done = index.tasks().flat_map(|task| {
            let new = task.events.iter().rev();
            let new = new.take_while(move |event| event.at >= since);
            new.flat_map(move |event| Done::of(task, event))
        });
        Acts(done.collect())
    }

    /// The act that `owed`'s reader did on `named` since the ask was in its hands. The verdict on the one request its
    /// author asked about is none: `co verdict` ends that ask, with its decision for the author.
    fn on(&self, owed: &OwedAct, named: &Named) -> Option<&Act> {
        let answers = |done: &Done| {
            owed.names.len() == 1 && done.author.as_ref() == Some(&owed.sender)
        };
        self.0
            .iter()
            .find(|done| {
                done.member == owed.member
                    && done.at >= owed.since
                    && done.act.on == *named
                    && !answers(done)
            })
            .map(|done| &done.act)
    }

    /// One act on each thing `owed` names; none while a thing has none.
    fn all(&self, owed: &OwedAct) -> Option<Vec<Act>> {
        let acts = owed.names.iter().map(|named| self.on(owed, named).cloned());
        acts.collect()
    }

    /// What `owed` names that has no act yet; nothing before the first one.
    pub(crate) fn left(&self, owed: &OwedAct) -> Vec<Named> {
        let names = owed.names.iter();
        let left: Vec<Named> = names
            .filter(|named| self.on(owed, named).is_none())
            .cloned()
            .collect();
        match left.len() == owed.names.len() {
            true => Vec::new(),
            false => left,
        }
    }
}

impl Done {
    /// The acts that `event` of `task` is.
    fn of(task: &Task, event: &Event) -> Vec<Done> {
        let row = |row: &str| {
            let task = task.id.parse().ok()?;
            let row = Row::id_of(row).to_owned();
            Some(Named::Row(Subtask { task, row }))
        };
        let change =
            |name: &Stored<ChangeName>| Named::of_change(task, &name.of(task).first());
        let mut author = None;
        let (deed, on): (Deed, Vec<Named>) = match &event.body {
            Body::Verdict(verdict) => {
                let Some(name) = verdict.subject.of(task).first().change() else {
                    return Vec::new();
                };
                let by = task.prs.get(&name);
                author = by.map(|author| task.member_id(author).to_owned());
                (Deed::Verdict, Named::of_change(task, &name))
            }
            Body::PrLinked(linked) => (Deed::Link, change(&linked.url)),
            Body::ChangeShown(shown) => (Deed::Link, change(&shown.change.into())),
            Body::PrRow(linked) => {
                let rows = [&linked.row].into_iter().chain(&linked.beside);
                let mut on = change(&linked.url);
                on.extend(rows.filter_map(|name| row(name)));
                (Deed::Link, on)
            }
            Body::PrJoined(joined) => {
                let mut on = change(&joined.url);
                on.extend(joined.rows.iter().filter_map(|name| row(name)));
                (Deed::Join, on)
            }
            Body::Taken(taken) => (Deed::Take, row(&taken.row).into_iter().collect()),
            Body::Finished(finished) => {
                (Deed::End, row(&finished.row).into_iter().collect())
            }
            _ => return Vec::new(),
        };
        on.into_iter()
            .map(|on| Done {
                member: task.member_id(&event.session).to_owned(),
                at: event.at,
                act: Act { deed, on },
                author: author.clone(),
            })
            .collect()
    }
}

/// An ask in a member's hands that its writes can take.
#[derive(Clone, Debug)]
pub(crate) struct OwedAct {
    /// The ask.
    pub(crate) id: MessageId,
    /// The member that holds it.
    member: String,
    /// Who sent it.
    sender: String,
    /// What it names.
    names: BTreeSet<Named>,
    /// Since when the member holds it.
    pub(crate) since: At,
}

impl Mailroom {
    /// Whether words alone answer `ask`: its sender asked for them, it carries a question, or it comes from the owner, a
    /// chat or a meeting.
    pub(crate) fn asks_for_words(&self, ask: &Sent) -> bool {
        ask.wants_words()
            || ask.word().is_some()
            || ask.is_from_chat()
            || ask.meeting.is_some()
            || self.question_of(ask.id).is_some()
    }

    /// Whether no write of its reader's ends `ask`: words answer it, a merge line waits for its merge, and the watcher takes
    /// back its own.
    fn waits(&self, ask: &Sent) -> bool {
        self.asks_for_words(ask) || ask.sender == WATCHER || self.ends_merge_line(ask.id)
    }

    /// Each ask in its member's hands that names a request or a row, and that a write takes.
    pub(crate) fn owed_acts(&self) -> Vec<OwedAct> {
        let owed = |(member, ask, since): (&str, &Sent, At)| {
            let names = Named::in_text(&ask.text);
            (!names.is_empty() && !self.waits(ask)).then(|| OwedAct {
                id: ask.id,
                member: member.to_owned(),
                sender: ask.sender.clone(),
                names,
                since,
            })
        };
        self.in_hands().filter_map(owed).collect()
    }

    /// Those of `member` that name more than one thing.
    pub(crate) fn owed_in_parts(&self, member: &str) -> Vec<OwedAct> {
        let mut owed = self.owed_acts();
        owed.retain(|owed| owed.member == member && owed.names.len() > 1);
        owed
    }
}

impl WatcherSends {
    /// Marks each ask taken whose reader wrote on all it names, as the tasks of `staff` hold it.
    pub fn take_acted(&self, staff: &KeptStaff) -> Result<(), NoticeError> {
        let owed = self.room.read(Mailroom::owed_acts);
        let Some(since) = owed.iter().map(|owed| owed.since).min() else {
            return Ok(());
        };
        let acts = staff.read(|index, _| Acts::since(index, since))?;
        let done: Vec<(&OwedAct, Vec<Act>)> = owed
            .iter()
            .filter_map(|owed| Some((owed, acts.all(owed)?)))
            .collect();
        if done.is_empty() {
            return Ok(());
        }
        let directory = staff.members()?.directory;
        let at: At = self.clock.now().into();
        let records = |mailroom: &Mailroom| -> Vec<Record> {
            let open = done
                .iter()
                .filter(|(owed, _)| mailroom.inbox(&owed.member).ask(owed.id).is_some());
            open.map(|(owed, acts)| {
                Record::Taken(Taken {
                    id: owed.id,
                    by: owed.member.clone(),
                    to: directory.heir(&owed.sender).to_owned(),
                    at,
                    acts: acts.clone(),
                })
            })
            .collect()
        };
        self.room
            .append(
                |mailroom| Ok::<_, NoticeError>((records(mailroom), ())),
                |_, ()| (),
            )
            .map_err(|e| e.or(NoticeError::from))
    }
}
