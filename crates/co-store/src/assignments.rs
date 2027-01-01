//! Who has which piece of work, and which of them its chat goes on with next, by the logs alone. The task logs tell of rows, and
//! the staff log of the seats of reviews and designs. The verdict, the merge or the row's end that ends one is in its task's log.

use std::{
    collections::BTreeSet,
    ops::Not,
    sync::Arc,
};

use co_core::{
    At,
    ChangeName,
    CompanyRoles,
    DEVELOPER,
    Group,
    MANAGER,
    NamesChange as _,
    TEAM_LEAD,
    TaskId,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    Plan,
    Row,
    action::{
        Act,
        Action,
        Endings,
    },
    order::Subtask,
    roster::{
        Member,
        Released,
        Roster,
        SeatOf,
        Why,
    },
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Of,
        Task,
        Tasks,
    },
};

/// A piece of work that a member has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    /// What the member does. A change stands under its request where one shows it.
    pub action: Action,
    /// The member's session, or the manager's role.
    pub session: String,
    /// Since when.
    pub since: At,
    /// When it was last taken: a take again brings its chat to it.
    pub took: At,
    /// The roles that fill the seat; none for a row.
    pub group: Option<Group>,
    /// The same, by the name under which a conversation was given it: that conversation is kept by this one.
    pub kept_by: Action,
    /// Whether it waits for others: a design that its writer handed in.
    pub rests: bool,
    /// How the member's chat gets to it; none where the conversation that it runs is the one for it.
    pub goes: Option<Goes>,
}

/// Which conversation a piece of work goes on in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredRoom", into = "StoredRoom")]
pub enum Room {
    /// Any that knows it.
    #[default]
    Any,
    /// One that knows nothing else: who wrote a change reviews it apart from the work, and a research is answered apart from any.
    Apart,
    /// The one that was begun for it, whatever the cache holds of that: the review of a coworker's request.
    Own,
}

/// The same on disk, where a version that does not know the last one takes it for the one before.
#[derive(Serialize, Deserialize)]
struct StoredRoom {
    #[serde(default, skip_serializing_if = "Not::not")]
    apart: bool,
    #[serde(default, skip_serializing_if = "Not::not")]
    own: bool,
}

impl From<StoredRoom> for Room {
    fn from(StoredRoom { apart, own }: StoredRoom) -> Room {
        match (apart, own) {
            (_, true) => Room::Own,
            (true, false) => Room::Apart,
            (false, false) => Room::Any,
        }
    }
}

impl From<Room> for StoredRoom {
    fn from(room: Room) -> StoredRoom {
        StoredRoom {
            apart: room != Room::Any,
            own: room == Room::Own,
        }
    }
}

/// How a chat gets to a piece of work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Goes {
    /// In its own conversation.
    Itself {
        /// Which one that is.
        room: Room,
    },
    /// With the row that it was taken with.
    Along,
}

/// Who has which piece of work.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assignments {
    all: Vec<Assignment>,
    /// The sessions of those whose chats change their conversation.
    chats: BTreeSet<String>,
    /// The sessions of those at rest, whose rows wait until it ends.
    resting: BTreeSet<String>,
}

impl Assignments {
    /// The rows that members of `roster` have by the logs `tasks` and the plans of `store`. `chats` are the sessions of those whose
    /// chats change their conversation.
    pub fn rows(
        store: &impl Tasks,
        tasks: &[Arc<Task>],
        (roster, chats): (&Roster, &BTreeSet<String>),
    ) -> Result<Assignments, StoreError> {
        let mut all = Vec::new();
        let taken = tasks
            .iter()
            .filter(|task| task.open() && !task.row_takes.is_empty());
        for task in taken {
            let Ok(id) = task.id.parse::<TaskId>() else {
                continue;
            };
            let plan = store.plan(&task.id)?;
            for row in &plan.open_rows() {
                all.extend(Assignment::of_row((task, &id), (&plan, row), roster));
            }
        }
        Ok(Assignments {
            all,
            chats: chats.clone(),
            resting: roster.resting(),
        })
    }

    /// All that members have by the logs of `store`, whose staff is `roster`. `chats` are the sessions of those whose chats change
    /// their conversation.
    pub fn of(
        store: &ReadStore,
        (roster, chats): (&Roster, &BTreeSet<String>),
    ) -> Result<Assignments, StoreError> {
        let mut all = Assignments::rows(store, &store.tasks()?.tasks, (roster, chats))?;
        all.all
            .extend(Assignments::seats(store, (roster, chats))?.all);
        Ok(all)
    }

    /// The seats alone that members of `roster` have by the logs of `store`, whose plans are read for these alone.
    pub fn seats(
        store: &ReadStore,
        (roster, chats): (&Roster, &BTreeSet<String>),
    ) -> Result<Assignments, StoreError> {
        let listing = store.tasks()?;
        let mut seats = Vec::new();
        let mut endings = Endings::of(store);
        let given = roster.seats().under(|action| endings.shown(action))?;
        for (group, seat) in given {
            if endings.is_over(&seat.action)? {
                continue;
            }
            let mut at = seat.at;
            let mut room = Room::Any;
            let rests = match &seat.action.act {
                Act::Draft { row, .. } => listing
                    .iter()
                    .find(|task| task.id == row.task.as_str())
                    .is_some_and(|task| task.has_handed_in(&row.row, &seat.session)),
                _ => false,
            };
            if let Some(change) = seat.action.act.change() {
                // Without a task nothing tells how far it is.
                let Some(task) = listing.task_of(&change.subject()) else {
                    continue;
                };
                let thread = task.thread(&change.subject());
                if let Some((_, judged)) = task.gave((change, &group), &thread).next() {
                    at.retain(|at| *at >= judged);
                }
                let has_written = || -> Result<bool, StoreError> {
                    let by_log = task
                        .names_of(change)
                        .iter()
                        .any(|name| listing.has_written(name, &seat.session));
                    Ok(by_log
                        || store
                            .plan(&task.id)?
                            .workers_on(task.rows_of(change, Of::Any), roster)
                            .any(|member| member.session == seat.session))
                };
                room = match task.is_coworkers(change) {
                    true => Room::Own,
                    false if has_written()? => Room::Apart,
                    false => Room::Any,
                };
            }
            let (Some(since), Some(took)) = (at.first(), at.last()) else {
                continue;
            };
            let (since, took) = (*since, *took);
            let names = endings.names(&seat.action)?;
            let names = names.iter().filter_map(|name| name.act.change());
            seats.push(HasSeat {
                names: names.cloned().collect(),
                action: seat.action,
                session: seat.session,
                group,
                room,
                rests,
                since,
                took,
            });
        }
        let all = seats.iter().map(|has| {
            let (kept_by, goes) = has.place(roster, &seats);
            Assignment {
                kept_by: kept_by.clone(),
                goes: goes.filter(|_| chats.contains(&has.session)),
                action: has.action.clone(),
                session: has.session.clone(),
                since: has.since,
                took: has.took,
                group: Some(has.group.clone()),
                rests: has.rests,
            }
        });
        Ok(Assignments {
            all: all.collect(),
            chats: chats.clone(),
            resting: roster.resting(),
        })
    }

    /// Each of them: the rows by their tasks, then the seats.
    pub fn iter(&self) -> impl Iterator<Item = &Assignment> {
        self.all.iter()
    }

    /// Who has the seat of `group` on `of`.
    pub fn seat(&self, of: &SeatOf, group: &Group) -> Option<&Assignment> {
        self.iter().find(|one| {
            one.group.as_ref() == Some(group)
                && SeatOf::act(&one.action.act).as_ref() == Some(of)
        })
    }

    /// Whether the member of `session` has a seat with something to do.
    pub fn reads(&self, session: &str) -> bool {
        let mut seats = self.iter().filter(|one| one.group.is_some() && !one.rests);
        seats.any(|one| one.session == session)
    }

    /// What the chat of `session` goes on with in another conversation than it runs. A row goes before any review: once another
    /// conversation began, nothing tells that the row was to have its own. Of several the one that was taken last. A member at rest
    /// ends its reviews, and goes on with its rows once the rest is over.
    pub fn next(&self, session: &str) -> Option<&Assignment> {
        let own = self.iter().filter(|one| self.chats.contains(&one.session));
        let own = own.filter(|one| {
            one.session == session
                && matches!(one.goes, Some(Goes::Itself { .. }))
                && (one.group.is_some() || !self.resting.contains(session))
        });
        own.max_by_key(|one| (one.group.is_none(), one.took))
    }
}

impl Assignment {
    /// The `row` of `plan`, which is that of `task`, called `id`; none where nobody of `roster` took it.
    fn of_row(
        (task, id): (&Task, &TaskId),
        (plan, row): (&Plan, &Row),
        roster: &Roster,
    ) -> Option<Assignment> {
        let take = task.take_of(row)?;
        let taker = roster.member(&take.name)?;
        let work = Subtask {
            task: id.clone(),
            row: row.id().to_owned(),
        };
        let action = task.work_on(row, work, roster);
        let running = roster.running.get(&taker.session);
        let left = running.and_then(|running| task.left_for(row.id(), running));
        let along = || {
            let leaves =
                running.is_some_and(|running| task.leaves_for(plan, row.id(), running));
            leaves.then_some(Goes::Along)
        };
        let itself = left.map(|_| Goes::Itself { room: Room::Any });
        Some(Assignment {
            goes: itself.or_else(along),
            kept_by: action.clone(),
            action,
            session: taker.session.clone(),
            since: take.at,
            took: left.unwrap_or(take.at),
            group: None,
            rests: false,
        })
    }

    /// The line that ends the seat at `at`, because of `why`; none for a row.
    pub fn released(&self, at: At, why: Why) -> Option<Released> {
        Some(Released {
            at,
            action: self.action.clone(),
            session: self.session.clone(),
            group: self.group.clone()?,
            why,
        })
    }
}

/// How a member has a seat.
struct HasSeat {
    /// What it does there.
    action: Action,
    /// The names of the change.
    names: Vec<ChangeName>,
    /// The member's session.
    session: String,
    /// The positions that the seat is for.
    group: Group,
    /// Which conversation it goes on in.
    room: Room,
    /// Whether it waits for others.
    rests: bool,
    /// Since when it has the seat.
    since: At,
    /// When it took the seat last.
    took: At,
}

impl HasSeat {
    /// Whether `one` is its review, under any name of the change.
    fn is(&self, one: &Action) -> bool {
        one.reviewed().is_some_and(|(change, role)| {
            self.names.contains(change) && *role == self.action.role
        })
    }

    /// Its review, by the name under which a conversation was given it, and how the chat of its member gets to it: one that ran its conversation before the seat was taken last goes on in one that knows the review, or
    /// for who wrote a part of the change in one that knows nothing else, and has the review laid there. An exchange dates the
    /// conversation anew, also where the chat stays in its own. One that began since is the one that the chat came to, or that its
    /// member chose; where it came there for another review, it goes on from there once its member has that one, by `seats`, no more.
    fn place<'a>(
        &'a self,
        roster: &'a Roster,
        seats: &[HasSeat],
    ) -> (&'a Action, Option<Goes>) {
        let (member, action) = (self.session.as_str(), &self.action);
        if action.reviewed().is_none() {
            return (action, None);
        }
        let is_it = |one: &&Action| self.is(one);
        let running = roster.running.get(member);
        let known = running.map(|running| roster.known_to(member, &running.conversation));
        let all = known.unwrap_or_default();
        let known = all.iter().find(is_it);
        let given = roster.given();
        let given = match given.contains(action) {
            true => None,
            false => given.into_iter().find(is_it),
        };
        let kept_by = known.or(given).unwrap_or(action);
        let is_over = |one: &&Action| {
            let mut own = seats.iter().filter(|seat| seat.session == self.session);
            one.reviewed().is_some() && !self.is(one) && !own.any(|seat| seat.is(one))
        };
        let came_for = roster.came_for(member);
        let goes = running.is_some_and(|running| running.since < self.took)
            || !came_for.is_empty() && came_for.iter().all(is_over);
        let itself = Goes::Itself { room: self.room };
        (kept_by, goes.then_some(itself))
    }
}

impl Task {
    /// Who has `row`: who took it, else the first member that it is meant for.
    pub fn holder<'r>(&self, row: &Row, roster: &'r Roster) -> Option<&'r Member> {
        match self.take_of(row) {
            Some(take) => roster.member(&take.name),
            None => row
                .meant_for()
                .into_iter()
                .find_map(|name| roster.member(name)),
        }
    }

    /// Where a word about `planned`, which is open and called `row`, is read: with the team lead or manager who has it, by
    /// session, since no message waits at a lead's row; else at the row.
    pub fn reader_of(&self, planned: &Row, row: &str, roster: &Roster) -> String {
        let holder = self.holder(planned, roster);
        let lead =
            holder.filter(|holder| [MANAGER, TEAM_LEAD].contains(&holder.role.as_str()));
        lead.map_or_else(|| row.to_owned(), |lead| lead.session.clone())
    }

    /// The work on `planned`, called `row`: in the role of whoever has it, else in the one that it is free for; a
    /// developer's where the plan tells neither.
    pub fn work_on(&self, planned: &Row, row: Subtask, roster: &Roster) -> Action {
        let holder = self.holder(planned, roster);
        let role = holder.map(|member| member.role.as_str());
        let role = role.or_else(|| planned.free_for()).unwrap_or(DEVELOPER);
        Action::work(CompanyRoles::position_of(role), row)
    }
}

impl Plan {
    /// The members of `roster` whom its open `rows` name, by a cell that is theirs alone.
    pub fn workers_on<'r>(
        &self,
        rows: &[String],
        roster: &'r Roster,
    ) -> impl Iterator<Item = &'r Member> {
        let open: Vec<Row> = rows.iter().filter_map(|row| self.open_row(row)).collect();
        let named = open.iter().flat_map(Row::workers);
        let members = named.filter_map(|name| roster.member(name));
        members.collect::<Vec<_>>().into_iter()
    }
}
