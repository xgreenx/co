//! An ask that writes in the store end: once each act its sender named is done, or can't come any more, the ask leaves
//! its reader's queue as by `co msg taken`, and its sender reads which.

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
    PrState,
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
use thiserror::Error;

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

/// What a member writes on.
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
        let names = Named::names_of(task, name).into_iter();
        names.map(Named::Request).collect()
    }

    /// The names of that change, each once.
    fn names_of(task: &Task, name: &ChangeName) -> BTreeSet<ChangeName> {
        let number = match name {
            ChangeName::Number(number) => Some(*number),
            ChangeName::PullRequest(pr) => task.shown.get(pr).copied(),
        };
        let shows = task.shown.iter().filter(|(_, of)| Some(**of) == number);
        let links = shows.map(|(pr, _)| ChangeName::from(pr.clone()));
        [name.clone()]
            .into_iter()
            .chain(number.map(ChangeName::Number))
            .chain(links)
            .collect()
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

impl FromStr for Named {
    type Err = NamedError;

    fn from_str(text: &str) -> Result<Named, NamedError> {
        text.parse()
            .map(Named::Row)
            .or_else(|_| text.parse().map(Named::Request))
            .map_err(|_| NamedError(text.to_owned()))
    }
}

/// A text that names neither a change nor a row.
#[derive(Debug, Error)]
#[error(
    "{0:?} names no request and no row: give a pull request's link, a change (C-0001) or a row (T-0001/Name)"
)]
pub struct NamedError(String);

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

/// A write that an ask waits for, as its sender names it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskedAct {
    /// Its reader's verdict on a change.
    Verdict(ChangeName),
    /// The link of a change, or of a row to one, by its reader; a join of rows into a request counts.
    Link(Named),
    /// The take of a row by its reader.
    Take(Subtask),
    /// The end of a row, whoever writes it: the end after a merge or a look is not its builder's.
    End(Subtask),
}

impl AskedAct {
    /// What it is on.
    pub fn on(&self) -> Named {
        match self {
            AskedAct::Verdict(change) => Named::Request(change.clone()),
            AskedAct::Link(named) => named.clone(),
            AskedAct::Take(row) | AskedAct::End(row) => Named::Row(row.clone()),
        }
    }

    /// The pull request that it is a verdict on.
    pub(crate) fn judged(&self) -> Option<&PullRequestRef> {
        match self {
            AskedAct::Verdict(ChangeName::PullRequest(pr)) => Some(pr),
            _ => None,
        }
    }

    /// The pull request whose verdict is all that `acts` are.
    pub(crate) fn sole_verdict(acts: &[AskedAct]) -> Option<&PullRequestRef> {
        match acts {
            [act] => act.judged(),
            _ => None,
        }
    }

    /// Whether `deed`, by the ask's reader or by somebody else, is this one where it is on the same thing.
    fn is(&self, deed: Deed, by_reader: bool) -> bool {
        match self {
            AskedAct::Verdict(_) => by_reader && deed == Deed::Verdict,
            AskedAct::Link(_) => by_reader && matches!(deed, Deed::Link | Deed::Join),
            AskedAct::Take(_) => by_reader && deed == Deed::Take,
            AskedAct::End(_) => deed == Deed::End,
        }
    }
}

impl fmt::Display for AskedAct {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let deed = match self {
            AskedAct::Verdict(_) => Deed::Verdict,
            AskedAct::Link(_) => Deed::Link,
            AskedAct::Take(_) => Deed::Take,
            AskedAct::End(_) => Deed::End,
        };
        let on = self.on();
        Act { deed, on }.fmt(f)
    }
}

/// Acts as a list: `the verdict on https://… and the end of T-0001/Menu`.
pub struct Listed<'a>(pub &'a [AskedAct]);

impl fmt::Display for Listed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (n, act) in self.0.iter().enumerate() {
            write!(f, "{}{act}", if n == 0 { "" } else { " and " })?;
        }
        Ok(())
    }
}

/// Why an act that an ask waits for can't come any more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The request merged.
    Merged,
    /// The request closed unmerged.
    Closed,
    /// The row ended.
    Ended,
    /// The row was given up.
    GivenUp,
    /// The member of this name took the row.
    TakenBy(String),
    /// Whoever it was asked of holds the row already.
    Held,
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Why::Merged => f.write_str("it merged"),
            Why::Closed => f.write_str("it closed unmerged"),
            Why::Ended => f.write_str("it ended"),
            Why::GivenUp => f.write_str("it was given up"),
            Why::TakenBy(name) => write!(f, "{name} took it"),
            Why::Held => f.write_str("it was taken before"),
        }
    }
}

/// An act that an ask waited for and that can't come any more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missed {
    /// The act.
    pub act: AskedAct,
    /// Why.
    pub why: Why,
}

impl Missed {
    /// What became of the request that `change` names, once it merged or closed.
    fn settled(index: &Index, change: &ChangeName) -> Option<Why> {
        index.tasks().find_map(|task| {
            let names = Named::names_of(task, change);
            let mut states = names.iter().filter_map(|name| task.settled.get(name));
            states.find_map(|settled| match settled.body.state {
                PrState::Merged => Some(Why::Merged),
                PrState::Closed => Some(Why::Closed),
                PrState::Open => None,
            })
        })
    }

    /// `act`, one of those that `owed` waits for, where `index` holds that it can't come any more.
    fn of(index: &Index, act: &AskedAct, owed: &OwedAct) -> Option<Missed> {
        let why = match act {
            AskedAct::Verdict(change) | AskedAct::Link(Named::Request(change)) => {
                Missed::settled(index, change)?
            }
            AskedAct::Take(row)
            | AskedAct::End(row)
            | AskedAct::Link(Named::Row(row)) => {
                let task = index.task(&row.task)?;
                let events = task.row_events.get(&row.row)?.iter().rev();
                let mut events = events.filter_map(|&event| task.events.get(event));
                // A look at an ended row leaves it ended.
                let last =
                    events.find(|event| !matches!(event.body, Body::LookEnded(_)))?;
                let holds = |member: &str| task.member_id(member) == owed.member;
                match (&last.body, act) {
                    (Body::Finished(end), _) if end.dropped.is_some() => Why::GivenUp,
                    (Body::Finished(_), _) => Why::Ended,
                    (Body::Taken(taken), AskedAct::Take(_)) if holds(&taken.member) => {
                        Why::Held
                    }
                    (Body::Taken(taken), AskedAct::Take(_)) => {
                        Why::TakenBy(taken.name.clone())
                    }
                    // Whoever holds a request may link a row to it that somebody else held before the ask.
                    (Body::Taken(taken), AskedAct::Link(_))
                        if !holds(&taken.member) && last.at >= owed.since =>
                    {
                        Why::TakenBy(taken.name.clone())
                    }
                    _ => return None,
                }
            }
        };
        let act = act.clone();
        Some(Missed { act, why })
    }
}

impl fmt::Display for Missed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "without {}: {}", self.act, self.why)
    }
}

/// What came of all that an ask waited for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Came {
    acts: Vec<Act>,
    missed: Vec<Missed>,
}

/// How the wait for one act ended.
enum End<'a> {
    /// The act came.
    Done(&'a Act),
    /// It can't come any more.
    Missed(&'a Missed),
}

/// The acts of all members since a moment on what the asks they are read for wait for, and what those wait for in vain.
#[derive(Clone, Debug, Default)]
pub struct Acts {
    done: Vec<Done>,
    /// Each with the member it was asked of.
    missed: Vec<(String, Missed)>,
}

impl Acts {
    /// Those that the tasks of `index` hold for `owed`, since the first of them was in its reader's hands.
    pub(crate) fn of(index: &Index, owed: &[OwedAct]) -> Acts {
        let Some(since) = owed.iter().map(|owed| owed.since).min() else {
            return Acts::default();
        };
        let waited = &owed.iter().flat_map(OwedAct::on).collect();
        let done = index.tasks().flat_map(|task| {
            let new = task.events.iter().rev();
            let new = new.take_while(move |event| event.at >= since);
            new.flat_map(move |event| Done::of(task, event, waited))
        });
        let missed = owed.iter().flat_map(|owed| {
            let acts = match &owed.owes {
                Owes::Acts(acts) => acts.as_slice(),
                Owes::Any(_) => &[],
            };
            let missed = acts.iter().filter_map(|act| Missed::of(index, act, owed));
            missed.map(|missed| (owed.member.clone(), missed))
        });
        Acts {
            done: done.collect(),
            missed: missed.collect(),
        }
    }

    /// The first act on `named` since `owed` was in its reader's hands that `counts`. The verdict on the one request its
    /// author asked about is none: `co verdict` ends that ask, with its decision for the author.
    fn on(
        &self,
        owed: &OwedAct,
        named: &Named,
        counts: impl Fn(&Done) -> bool,
    ) -> Option<&Act> {
        let answers = |done: &Done| {
            done.author.as_ref() == Some(&owed.sender) && owed.is_one_verdict()
        };
        self.done
            .iter()
            .find(|done| {
                done.at >= owed.since
                    && done.act.on == *named
                    && counts(done)
                    && !answers(done)
            })
            .map(|done| &done.act)
    }

    /// What ended `act`, which `owed` waits for: that its row was given up, else the act, else why it can't come.
    fn end(&self, owed: &OwedAct, act: &AskedAct) -> Option<End<'_>> {
        let is = |done: &Done| act.is(done.act.deed, done.member == owed.member);
        let mut missed = self.missed.iter();
        let missed = missed
            .find(|(member, missed)| *member == owed.member && missed.act == *act)
            .map(|(_, missed)| missed);
        let given_up = missed.filter(|missed| missed.why == Why::GivenUp);
        given_up
            .map(End::Missed)
            .or_else(|| self.on(owed, &act.on(), is).map(End::Done))
            .or_else(|| missed.map(End::Missed))
    }

    /// What `owed` waits for that has not come, and what came of the rest.
    fn split(&self, owed: &OwedAct) -> (Vec<Named>, Came) {
        let by_reader = |done: &Done| done.member == owed.member;
        let ends: Vec<(Named, Option<End<'_>>)> = match &owed.owes {
            Owes::Any(names) => names
                .iter()
                .map(|on| (on.clone(), self.on(owed, on, by_reader).map(End::Done)))
                .collect(),
            Owes::Acts(acts) => acts
                .iter()
                .map(|act| (act.on(), self.end(owed, act)))
                .collect(),
        };
        let (mut left, mut came) = (Vec::new(), Came::default());
        for (on, end) in ends {
            match end {
                Some(End::Done(act)) => came.acts.push(act.clone()),
                Some(End::Missed(missed)) => came.missed.push(missed.clone()),
                None => left.push(on),
            }
        }
        (left, came)
    }

    /// What came of all that `owed` waits for; none while a part has not come.
    fn all(&self, owed: &OwedAct) -> Option<Came> {
        let (left, came) = self.split(owed);
        left.is_empty().then_some(came)
    }

    /// What `owed` waits for still; nothing before the first of its acts.
    pub(crate) fn left(&self, owed: &OwedAct) -> Vec<Named> {
        let (left, came) = self.split(owed);
        match came == Came::default() {
            true => Vec::new(),
            false => left,
        }
    }
}

impl Done {
    /// The acts that `event` of `task` is on what is `waited` for.
    fn of(task: &Task, event: &Event, waited: &BTreeSet<Named>) -> Vec<Done> {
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
                author = by.map(|author| task.member_id(author));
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
            .filter(|on| waited.contains(on))
            .map(|on| Done {
                member: task.member_id(&event.session).to_owned(),
                at: event.at,
                act: Act { deed, on },
                author: author.map(str::to_owned),
            })
            .collect()
    }
}

/// What ends an ask.
#[derive(Clone, Debug)]
enum Owes {
    /// Each of these.
    Acts(Vec<AskedAct>),
    /// Any write of its reader's on each of these, which its text names: the ask is from before an ask said its acts.
    Any(BTreeSet<Named>),
}

/// An ask in a member's hands that writes can end.
#[derive(Clone, Debug)]
pub struct OwedAct {
    /// The ask.
    pub(crate) id: MessageId,
    /// The member that holds it.
    member: String,
    /// Who sent it.
    sender: String,
    /// What ends it.
    owes: Owes,
    /// Since when the member holds it.
    since: At,
}

impl OwedAct {
    /// Whether the verdict on one pull request is all it waits for.
    fn is_one_verdict(&self) -> bool {
        match &self.owes {
            Owes::Acts(acts) => AskedAct::sole_verdict(acts).is_some(),
            Owes::Any(names) => names.len() == 1,
        }
    }

    /// Each thing it waits for.
    fn on(&self) -> BTreeSet<Named> {
        match &self.owes {
            Owes::Acts(acts) => acts.iter().map(AskedAct::on).collect(),
            Owes::Any(names) => names.clone(),
        }
    }

    /// How many things it waits for.
    fn parts(&self) -> usize {
        match &self.owes {
            Owes::Acts(acts) => acts.len(),
            Owes::Any(names) => names.len(),
        }
    }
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

    /// Whether no write ends `ask`: words answer it, a merge line waits for its merge, and the watcher takes back its own.
    fn waits(&self, ask: &Sent) -> bool {
        self.asks_for_words(ask) || ask.sender == WATCHER || self.ends_merge_line(ask.id)
    }

    /// Each ask in its member's hands that writes end.
    pub(crate) fn owed_acts(&self) -> Vec<OwedAct> {
        let owed = |(member, ask, since): (&str, &Sent, At)| {
            let owes = match ask.acts.is_empty() {
                true => Owes::Any(Named::in_text(&ask.text)),
                false => Owes::Acts(ask.acts.clone()),
            };
            let owed = OwedAct {
                id: ask.id,
                member: member.to_owned(),
                sender: ask.sender.clone(),
                owes,
                since,
            };
            (owed.parts() > 0 && !self.waits(ask)).then_some(owed)
        };
        self.in_hands().filter_map(owed).collect()
    }

    /// Those of `member` that wait for more than one thing.
    pub(crate) fn owed_in_parts(&self, member: &str) -> Vec<OwedAct> {
        let mut owed = self.owed_acts();
        owed.retain(|owed| owed.member == member && owed.parts() > 1);
        owed
    }
}

impl WatcherSends {
    /// Marks each ask taken whose acts are all done or can't come any more, as the tasks of `staff` hold it.
    pub fn take_acted(&self, staff: &KeptStaff) -> Result<(), NoticeError> {
        let owed = self.room.read(Mailroom::owed_acts);
        if owed.is_empty() {
            return Ok(());
        }
        let acts = staff.read(|index, _| Acts::of(index, &owed))?;
        let done: Vec<(&OwedAct, Came)> = owed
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
            open.map(|(owed, came)| {
                Record::Taken(Taken {
                    id: owed.id,
                    by: owed.member.clone(),
                    to: directory.heir(&owed.sender).to_owned(),
                    at,
                    acts: came.acts.clone(),
                    missed: came.missed.clone(),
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
