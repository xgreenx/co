//! What the tasks of a store tell of actions: which one a person names, and whether it is over.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::Arc,
};

use co_core::{
    At,
    ChangeName,
    CompanyRoles,
    RoleKey,
    TaskId,
};

use super::{
    Act,
    Action,
    NamedAction,
};
use crate::{
    Plan,
    Row,
    order::Subtask,
    roster::{
        Holding,
        Roster,
        TellsConversation,
    },
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        LoadError,
        Task,
        Tasks,
    },
};

/// Which actions are over, as the tasks of a store tell.
pub struct Endings<'s> {
    store: &'s ReadStore,
    /// The plans read so far, by task.
    plans: BTreeMap<String, Arc<Plan>>,
    /// What they tell of changes; none before one is asked for.
    changes: Option<Changes>,
}

/// What the tasks tell of changes.
struct Changes {
    /// Those that are merged or closed, each as a request shows it, else by its number.
    settled: BTreeSet<ChangeName>,
    /// The request that shows each number.
    links: BTreeMap<ChangeName, ChangeName>,
}

impl<'s> Endings<'s> {
    /// Those that `store` tells.
    pub fn of(store: &'s ReadStore) -> Endings<'s> {
        Endings {
            store,
            plans: BTreeMap::new(),
            changes: None,
        }
    }

    /// Whether a task tells that `action` is over: a row by its plan, what is done on a request by its merge or close and the
    /// end of a review that outlives it, a research
    /// by the end of the row that has its name, else by that of its task.
    pub fn is_over(&mut self, action: &Action) -> Result<bool, StoreError> {
        Ok(match self.shown(action)?.act {
            // One that its plan has no more is over too.
            Act::Work(row) | Act::Draft { row, .. } => {
                self.row_ended(&row)?.unwrap_or(true)
            }
            Act::Research(on) => {
                let tasks = self.store.tasks()?;
                let task = tasks.iter().find(|task| task.id == on.task.as_str());
                let is_open = task.is_some_and(|task| task.open());
                !is_open || self.row_ended(&on)?.unwrap_or(false)
            }
            Act::Review { change, .. } | Act::Cover(change) => {
                self.changes()?.settled.contains(&change)
            }
            Act::Agree(_) | Act::Look(_) | Act::Other { .. } => false,
        })
    }

    /// The action that a command of the member `name`, which may name a `row`, is started from: the work on that row, else the work
    /// that the conversation of its chat was given last, by `roster`, each where the row goes on and is theirs. Without one it is
    /// the other action given last, such as a review: that may be over, since no log of a task is read. None where nobody can tell.
    pub fn started_from(
        &mut self,
        roster: &Roster,
        name: &str,
        row: Option<(&TaskId, &str)>,
    ) -> Result<Option<Action>, StoreError> {
        let Some(member) = roster.member(name) else {
            return Ok(None);
        };
        let named = row.map(|(task, row)| Subtask {
            task: task.clone(),
            row: row.to_owned(),
        });
        if let Some(row) = &named
            && self.goes_on(row, name)?
        {
            let position = CompanyRoles::position_of(&member.role);
            return Ok(Some(Action::work(position, row.clone())));
        }
        let mut other = None;
        for action in roster.may_start(&member.session) {
            match &action.act {
                Act::Work(row) if named.is_none() && self.goes_on(row, name)? => {
                    return Ok(Some(action.clone()));
                }
                Act::Work(_) => {}
                _ => other = other.or(Some(action)),
            }
        }
        Ok(other.cloned())
    }

    /// Whether `row` has not ended and is the member's `name`, by its plan.
    fn goes_on(&mut self, row: &Subtask, name: &str) -> Result<bool, StoreError> {
        let row = self.planned(row)?;
        Ok(row.is_some_and(|row| !row.ended() && row.owned_by(name)))
    }

    /// Whether `row` is over by its plan; none where that has no such row.
    fn row_ended(&mut self, row: &Subtask) -> Result<Option<bool>, StoreError> {
        Ok(self.planned(row)?.map(|row| row.ended()))
    }

    /// `row` as its plan has it; none where that has no such row.
    fn planned(&mut self, row: &Subtask) -> Result<Option<Row>, StoreError> {
        let task = row.task.as_str();
        if !self.plans.contains_key(task) {
            self.plans.insert(task.to_owned(), self.store.plan(task)?);
        }
        let plan = self.plans.get(task);
        let rows = plan.map(|plan| plan.named(&[&row.row])).unwrap_or_default();
        Ok(rows.into_iter().next())
    }

    /// `action` under its one name: a change has a number before a request shows it, and the link of that after.
    pub fn shown(&mut self, action: &Action) -> Result<Action, StoreError> {
        let mut shown = action.clone();
        if let Act::Review { change, .. } | Act::Cover(change) = &mut shown.act
            && let Some(link) = self.changes()?.links.get(change)
        {
            *change = link.clone();
        }
        Ok(shown)
    }

    /// Each name of `action`, the one that it is [`shown`](Endings::shown) under first: a message or a line of the staff log
    /// from before a request showed its change has the number.
    pub fn names(&mut self, action: &Action) -> Result<Vec<Action>, StoreError> {
        let shown = self.shown(action)?;
        let mut names = vec![shown.clone()];
        if let Some(change) = shown.act.change() {
            let links = self.changes()?.links.iter();
            let numbers = links.filter(|(_, link)| *link == change);
            names.extend(numbers.map(|(number, _)| {
                let mut named = shown.clone();
                if let Act::Review { change, .. } | Act::Cover(change) = &mut named.act {
                    *change = number.clone();
                }
                named
            }));
        }
        Ok(names)
    }

    /// Who speaks for each role on each change of `tasks` that is not over, by [`Task::reader_at`], as the session.
    pub fn judges(
        &mut self,
        tasks: &[Arc<Task>],
    ) -> Result<BTreeMap<Action, String>, StoreError> {
        let mut judges: BTreeMap<Action, (At, String)> = BTreeMap::new();
        for task in tasks {
            let mut judged: BTreeMap<(ChangeName, &RoleKey), At> = BTreeMap::new();
            for given in task.verdicts() {
                if let Some(change) = given.body.subject.of(task).first().change() {
                    judged.insert((change, &given.body.role), given.at);
                }
            }
            for ((change, role), at) in judged {
                let position = CompanyRoles::position_of(role.as_str());
                let review = self.shown(&Action::review(position, change.clone()))?;
                if self.is_over(&review)? {
                    continue;
                }
                let Some((reader, _)) = task.reader_at(&change, role, None) else {
                    continue;
                };
                let by = (at, reader.to_owned());
                let last = judges.entry(review).or_insert_with(|| by.clone());
                if last.0 <= by.0 {
                    *last = by;
                }
            }
        }
        Ok(judges.into_iter().map(|(on, (_, by))| (on, by)).collect())
    }

    /// Whether the member with `session` may say how far `action` is, whose log is that of `task`: `roster` tells
    /// that its chat was given that last, and it is an act of the member's position. Of a row only who took it last says it, also
    /// once that member let it go until an answer; of a change nobody who wrote a part of that, but from the conversation, as
    /// `runs` tells, that was begun for its review.
    pub fn lets_sum_up(
        &mut self,
        (roster, (session, runs)): (&Roster, (&str, &dyn TellsConversation)),
        task: &Task,
        action: &Action,
    ) -> Result<bool, StoreError> {
        let Some(member) = roster.by_session(session) else {
            return Ok(false);
        };
        let position = CompanyRoles::position_of(&member.role);
        let action = self.positioned(action)?;
        if let Some(lent) = roster.lent.get(session) {
            for one in &lent.actions {
                if self.positioned(one)? == action {
                    return Ok(true);
                }
            }
        }
        let mut last: Option<Holding<'_>> = None;
        for name in roster.given() {
            if self.shown(name)? == action
                && let Some(one) = roster.holding(name).into_iter().next()
                && last.is_none_or(|last| last.since <= one.since)
            {
                last = Some(one);
            }
        }
        if action.role.as_str() != position
            || last.is_none_or(|last| last.session != session)
        {
            return Ok(false);
        }
        Ok(match &action.act {
            // A member writes down by itself what it was given, so the take tells whose the row is.
            Act::Work(row) => {
                let own = task.name_of(task.member_id(session), roster);
                let names = [own, &member.name];
                let take = task.row_takes.get(&row.row);
                take.is_some_and(|take| names.contains(&&*take.name))
                    || names.iter().any(|name| task.is_let_go_by(&row.row, name))
            }
            Act::Review { change, .. } | Act::Cover(change) => {
                let own = task.member_id(session);
                // A row of another task may have brought a part of it.
                !self.store.tasks()?.has_written(change, own)
                    || roster.reviews_apart(
                        (session, runs),
                        task,
                        (change, action.role.as_str()),
                    )
            }
            _ => true,
        })
    }

    /// `action` as it is [`shown`](Endings::shown), in the position of the role that it names.
    fn positioned(&mut self, action: &Action) -> Result<Action, StoreError> {
        let mut shown = self.shown(action)?;
        shown.role = CompanyRoles::position_of(shown.role.as_str()).into();
        Ok(shown)
    }

    fn changes(&mut self) -> Result<&Changes, StoreError> {
        let changes = match self.changes.take() {
            Some(changes) => changes,
            None => {
                let listing = self.store.tasks()?;
                let tasks = listing.tasks.iter();
                let links = tasks.clone().flat_map(|task| &task.shown);
                let links = links.map(|(link, number)| {
                    (ChangeName::Number(*number), ChangeName::from(link.clone()))
                });
                let links: BTreeMap<ChangeName, ChangeName> = links.collect();
                let named =
                    |change: &ChangeName| links.get(change).unwrap_or(change).clone();
                // One that opened again is reviewed in another task than the one that closed over it.
                let reviewed: BTreeSet<ChangeName> = tasks
                    .clone()
                    .filter(|task| task.open())
                    .flat_map(|task| {
                        let links = task.prs.keys();
                        links.filter(|change| task.is_reviewed_on(*change))
                    })
                    .map(named)
                    .collect();
                let settled = tasks.flat_map(|task| task.settled.keys()).map(named);
                let settled: BTreeSet<ChangeName> = settled
                    .filter(|change| !reviewed.contains(change))
                    .collect();
                Changes { settled, links }
            }
        };
        Ok(self.changes.insert(changes))
    }
}

impl Action {
    /// The task whose log holds what is said of it: that of its row, or the one that links its change. None for a change that no
    /// task links.
    pub fn task(&self, store: &ReadStore) -> Result<Option<Arc<Task>>, LoadError> {
        let id = match &self.act {
            Act::Work(row)
            | Act::Look(row)
            | Act::Draft { row, .. }
            | Act::Research(row) => row.task.to_string(),
            Act::Agree(task) => task.to_string(),
            Act::Review { change, .. } | Act::Cover(change) => {
                let listing = store.tasks()?;
                let Some(task) = listing.task_of(&change.into()) else {
                    return Ok(None);
                };
                task.id.clone()
            }
            Act::Other { .. } => return Ok(None),
        };
        store.shared(&id).map(Some)
    }

    /// Whether it is the work on a row that another member than that of `session` took last: what they know of it counts, and
    /// no longer what this one knew.
    pub fn is_anothers(
        &self,
        tasks: &impl Tasks,
        session: &str,
    ) -> Result<bool, LoadError> {
        let Act::Work(row) = &self.act else {
            return Ok(false);
        };
        let task = match tasks.shared(row.task.as_str()) {
            Err(LoadError::NoTask { .. }) => return Ok(false),
            task => task?,
        };
        let taker = task.last_taker(&row.row);
        Ok(taker.is_some_and(|taker| taker != task.member_id(session)))
    }
}

impl NamedAction {
    /// The actions that it names: of a row alone the work on it in each role whose conversation was given that, as `roster`
    /// tells.
    pub fn all(
        &self,
        endings: &mut Endings<'_>,
        roster: &Roster,
    ) -> Result<Vec<Action>, StoreError> {
        Ok(match self {
            NamedAction::Key(action) => vec![endings.positioned(action)?],
            NamedAction::Row(row) => {
                let work = |one: &&Action| matches!(&one.act, Act::Work(of) if of == row);
                roster.given().into_iter().filter(work).cloned().collect()
            }
        })
    }
}
