//! Who the daemon's callers and recipients are: the store's tasks and roster, read with no mailroom lock held, the
//! member each caller runs as, and the closed tasks each member still owes its answer on.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    path::Path,
    sync::{
        Arc,
        Mutex,
        MutexGuard,
        TryLockError,
    },
    time::Instant,
};

use co_core::{
    At,
    Body,
    Build,
    CompanyRoles,
    CompanySession,
    Event,
    FileStamp,
    Pid,
    Refusal,
    Repo,
    RoleNames,
    Subject,
    TEAM_LEAD,
    Taken,
    TaskId,
    Whole as _,
    daemon::Caller,
};
use co_ledger::{
    Reminders,
    decisions::RowName,
};
use co_store::{
    Row,
    action::{
        Act,
        Action,
        Endings,
        NamedAction,
    },
    assignments::Assignments,
    exchanges::Exchanges,
    index::Index,
    order::Subtask,
    roster::{
        Callers,
        Directory,
        Roster,
        Session,
    },
    settings::SettingsSet,
    store::ReadStore,
    task::{
        Of,
        Task,
        Tasks,
    },
};
use co_sys::Process;

use crate::{
    answer::{
        Asking,
        Identify,
    },
    awaited::{
        BlockerRef,
        OwnersBlocker,
    },
    messages::mailroom::Runners,
    msg::{
        acted::{
            Acts,
            OwedAct,
        },
        awaited::Blockers,
        traffic::{
            Judgements,
            Works,
        },
    },
    queue::Owing,
    word::{
        GoesTo,
        NoPiece,
    },
};

/// Who a message can reach at one instant: the members the tasks and the roster name.
#[derive(Clone, Debug, Default)]
pub struct Reach {
    /// The members.
    pub directory: Arc<Directory>,
}

/// How an action stands, for a message to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// It goes on, or somebody may still take it.
    Open,
    /// Its row or its request is over.
    Over,
    /// No plan holds its row, or no task its request.
    Unknown,
}

/// An action as the tasks tell of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    /// How it stands.
    pub standing: Standing,
    /// The team lead of its task, by its session.
    pub lead: Option<String>,
    /// Who is written to by name in its place: the lead that has the row, or who gave the last verdict of its role on the
    /// change.
    pub instead: Option<String>,
}

/// Where the daemon reads who its callers and recipients are.
pub trait Staff: Send + Sync {
    /// Who a message can reach now.
    fn reach(&self) -> Result<Reach, Refusal>;

    /// The action that a person's `typed` means; none for a row that nobody has and that is free for no role. A staff that
    /// reads no tasks knows none.
    fn key(&self, _typed: NamedAction) -> Result<Option<Action>, Refusal> {
        Ok(None)
    }

    /// The members whose chats hold a conversation that is lent to them for a summary, by session, each since when. A staff that
    /// reads no roster knows none.
    fn lent(&self) -> Result<BTreeMap<String, At>, Refusal> {
        Ok(BTreeMap::new())
    }

    /// How `action` stands now, and who leads its task by the settings `set`. A staff that reads no tasks knows none.
    fn told(&self, _action: &Action, _set: &SettingsSet) -> Result<Told, Refusal> {
        Ok(Told {
            standing: Standing::Unknown,
            lead: None,
            instead: None,
        })
    }

    /// What the conversation that the chat of `member` runs is on, as [`Roster::works_on`] tells it. A staff that reads no staff
    /// log knows none.
    fn works_on(&self, _member: &str) -> Result<Vec<Action>, Refusal> {
        Ok(Vec::new())
    }

    /// The researches that conversations were given. A staff that reads no staff log knows none.
    fn researches(&self) -> Result<BTreeSet<Action>, Refusal> {
        Ok(BTreeSet::new())
    }

    /// The names of the rows of `task`. A staff that reads no tasks knows none.
    fn rows(&self, _task: &TaskId) -> Result<Vec<String>, Refusal> {
        Ok(Vec::new())
    }

    /// The sessions whose chats change their conversation by the settings `set`, as [`Exchanges::chats`] tells. A staff that
    /// reads no staff log knows none.
    fn exchanged(&self, _set: &SettingsSet) -> Result<BTreeSet<String>, Refusal> {
        Ok(BTreeSet::new())
    }
}

impl Staff for ReadStore {
    /// The store's readable tasks and its roster, read again for each ask, so a member hired a moment ago counts.
    fn reach(&self) -> Result<Reach, Refusal> {
        let roster = self.roster().map_err(Reach::unread)?;
        let listing = self.tasks().map_err(Reach::unread)?;
        Ok(Reach {
            directory: Arc::new(Directory::of(listing.iter(), &roster)),
        })
    }

    fn researches(&self) -> Result<BTreeSet<Action>, Refusal> {
        let roster = self.roster().map_err(Reach::unread)?;
        Ok(roster.researches().cloned().collect())
    }

    fn exchanged(&self, set: &SettingsSet) -> Result<BTreeSet<String>, Refusal> {
        let roster = self.roster().map_err(Reach::unread)?;
        Exchanges::chats(set, &roster).map_err(Refusal::of)
    }
}

/// The store's staff kept between asks: an ask takes the store's index anew once the store's journal changed, and the
/// roster when its file changed, so it counts a member hired a moment ago, as a read of the whole store would, at
/// the cost of a look at the journal. A log changed outside the store's writes counts at the first ask after the next
/// write. An ask of the members while another ask reads the store takes what the last finished members ask found, with
/// no wait for that one. [`KeptStaff::read`] lends the same tasks and roster to any other reader; the tasks are those
/// of the store's index, so a daemon holds one fold of its store.
pub struct KeptStaff {
    store: Arc<ReadStore>,
    called: RoleNames,
    kept: Mutex<Kept>,
    /// The members and the roster the last finished members ask found; none before the first.
    found: Mutex<Option<Members>>,
}

/// The members the tasks and the roster name, and the roster, as one members ask found them.
#[derive(Clone)]
pub struct Members {
    /// The members the tasks and the roster name.
    pub directory: Arc<Directory>,
    /// The roster.
    pub roster: Arc<Roster>,
}

/// What the asks so far read of the store.
#[derive(Default)]
struct Kept {
    /// The store's own index, as the last look took it.
    index: Arc<Index>,
    /// How the store's journal stood at the last look; none before the first.
    written: Option<Option<FileStamp>>,
    /// The store's own roster, as the last look took it.
    roster: Arc<Roster>,
    /// The members the index and the roster name; none once either changed.
    directory: Option<Arc<Directory>>,
}

impl KeptStaff {
    /// The staff of `store`, read whole at the first ask.
    pub fn of(store: Arc<ReadStore>) -> KeptStaff {
        KeptStaff {
            store,
            called: RoleNames::default(),
            kept: Mutex::default(),
            found: Mutex::default(),
        }
    }

    /// This staff, in a company that calls its roles as `called` says.
    pub fn calling(self, called: RoleNames) -> KeptStaff {
        KeptStaff { called, ..self }
    }

    /// The store that the staff stands in.
    pub fn store(&self) -> &Arc<ReadStore> {
        &self.store
    }

    /// The store's folder.
    pub fn root(&self) -> &Path {
        self.store.root()
    }

    /// The members and the roster as the store holds them now: the store's index taken anew when the journal
    /// changed since the last look, the roster read again when its file changed. The journal and a file are
    /// looked at before what they name is read. While another ask reads the store, the members and the roster the last
    /// finished members ask found, with no wait for that ask: a write is in the answer to every ask that starts after a
    /// members ask that read it finished. A write that [`KeptStaff::read`] took in reaches such an answer once a
    /// members ask has read the store again.
    pub fn members(&self) -> Result<Members, Refusal> {
        let kept = match self.kept.try_lock() {
            Ok(kept) => kept,
            Err(TryLockError::Poisoned(poisoned)) => Err(poisoned).whole(),
            Err(TryLockError::WouldBlock) => {
                let found = self.found.lock().whole().clone();
                match found {
                    Some(found) => return Ok(found),
                    None => self.kept.lock().whole(),
                }
            }
        };
        self.finds(kept)
    }

    /// The members and the roster as the store holds them now, also where another ask reads the store: it waits for that one.
    /// For an answer that a write of a moment ago may turn, such as where a chat is.
    pub fn members_now(&self) -> Result<Members, Refusal> {
        self.finds(self.kept.lock().whole())
    }

    /// What a members ask that has `kept` finds, and keeps for those that come meanwhile.
    fn finds(&self, mut kept: MutexGuard<'_, Kept>) -> Result<Members, Refusal> {
        kept.refresh(&self.store)?;
        let roster = kept.roster(&self.store)?;
        let Kept {
            index, directory, ..
        } = &mut *kept;
        let directory = match directory.as_ref() {
            Some(members) => Arc::clone(members),
            None => {
                let members = Arc::new(
                    Directory::of(index.tasks(), &roster).calling(self.called.clone()),
                );
                *directory = Some(Arc::clone(&members));
                members
            }
        };
        let found = Members { directory, roster };
        *self.found.lock().whole() = Some(found.clone());
        Ok(found)
    }

    /// What `read` takes from the tasks and the roster as the store holds them now, refreshed as [`KeptStaff::members`]
    /// refreshes them. It runs with the staff locked, so every other read waits for it.
    pub fn read<T>(&self, read: impl FnOnce(&Index, &Roster) -> T) -> Result<T, Refusal> {
        let mut kept = self.kept.lock().whole();
        kept.refresh(&self.store)?;
        let roster = kept.roster(&self.store)?;
        Ok(read(&kept.index, &roster))
    }
}

/// The open blockers to the owner in the tasks a [`KeptStaff`] keeps.
pub struct KeptBlockers {
    /// The tasks and who is on them.
    pub staff: Arc<KeptStaff>,
    /// Names the tasks whose texts stay with their members.
    pub build: Build,
}

impl Blockers for KeptBlockers {
    fn to_owner(&self, reader: &Asking) -> Result<Vec<OwnersBlocker>, Refusal> {
        let closed = self.build.closed_tasks()?;
        let Members { directory, .. } = self.staff.members()?;
        let reader = Session {
            id: reader.member.as_str().to_owned(),
            claude: None,
        };
        self.staff.read(|index, _| {
            let mut blockers = Vec::new();
            for task in index.tasks().filter(|task| task.open()) {
                let told = directory.shows(task, &reader, &closed);
                for raised in task.owners_blockers() {
                    let words = told.then_some(&raised.body);
                    blockers.push(OwnersBlocker {
                        blocker: BlockerRef {
                            task: task
                                .id
                                .parse()
                                .map_err(|e| Refusal::new(format!("{}: {e}", task.id)))?,
                            id: raised.body.id.clone(),
                        },
                        what: words.map(|body| body.what.clone()),
                        recommend: words
                            .map(|body| body.recommend.clone())
                            .unwrap_or_default(),
                        since: raised.at,
                        details: words.and_then(|body| body.details.clone()),
                    });
                }
            }
            Ok(blockers)
        })?
    }
}

impl Kept {
    /// Takes the index of `store` as it is now when the journal changed since the last look, or where there is none.
    fn refresh(&mut self, store: &ReadStore) -> Result<(), Refusal> {
        let written = store.written().map_err(Reach::unread)?;
        if written.is_some() && self.written.as_ref() == Some(&written) {
            return Ok(());
        }
        let index = store.index().map_err(Reach::unread)?;
        if !Arc::ptr_eq(&index, &self.index) {
            self.index = index;
            self.directory = None;
        }
        self.written = Some(written);
        Ok(())
    }

    /// The roster of `store`, as its file stands now.
    fn roster(&mut self, store: &ReadStore) -> Result<Arc<Roster>, Refusal> {
        let roster = store.roster().map_err(Reach::unread)?;
        if !Arc::ptr_eq(&roster, &self.roster) {
            self.roster = Arc::clone(&roster);
            self.directory = None;
        }
        Ok(roster)
    }
}

impl Owing for KeptStaff {
    /// Each closed task whose close left `member` owing its answer and whose log holds none since, in the index's
    /// order.
    fn learned(&self, member: &str) -> Result<Vec<TaskId>, Refusal> {
        let mut kept = self.kept.lock().whole();
        kept.refresh(&self.store)?;
        let owed = kept.index.tasks().filter(|task| task.left_owing(member));
        owed.map(|task| {
            let unread = |error| {
                Refusal::new(format!(
                    "the daemon cannot read a closed task's id: {error}"
                ))
            };
            task.id.parse().map_err(unread)
        })
        .collect()
    }

    fn acts(&self, owed: &[OwedAct]) -> Result<Acts, Refusal> {
        self.read(|index, _| Acts::of(index, owed))
    }
}

impl Works for KeptStaff {
    /// A task whose id is none is left out.
    fn repos(&self) -> Result<BTreeMap<TaskId, Vec<Repo>>, Refusal> {
        self.read(|index, _| {
            let of = |task: &Task| Some((task.id.parse().ok()?, task.repos.clone()));
            index.tasks().filter_map(of).collect()
        })
    }

    fn held(&self) -> Result<BTreeSet<Repo>, Refusal> {
        let tasks: Vec<Arc<Task>> = self.read(|index, _| {
            let held = |task: &Arc<Task>| task.open() && !task.row_takes.is_empty();
            index.shared().into_iter().filter(held).collect()
        })?;
        let mut repos = BTreeSet::new();
        for task in tasks {
            let rows = self.store.plan(&task.id).map_err(Refusal::of)?.open_rows();
            let taken = rows.iter().filter_map(|row| task.take_of(row));
            repos.extend(taken.flat_map(|take| take.repos.iter().cloned()));
        }
        Ok(repos)
    }

    fn judged(&self) -> Result<BTreeMap<Repo, BTreeMap<u64, Judgements>>, Refusal> {
        let tasks = self.read(|index, _| index.shared())?;
        let mut judged: BTreeMap<Repo, BTreeMap<u64, Judgements>> = BTreeMap::new();
        for task in tasks {
            for given in task.verdicts() {
                let subject = given.body.subject.of(&*task).first();
                let Some(head) = &given.body.sha else {
                    continue;
                };
                let (repo, number) = match (task.request_of(&subject), &*subject) {
                    (Some(pr), _) => (&pr.repo, pr.number),
                    (None, Subject::Change(id)) => match task.changes.get(id) {
                        Some(change) => (&change.repo, id.number().into()),
                        None => continue,
                    },
                    _ => continue,
                };
                let ended = subject.change().and_then(|name| task.settled.get(&name));
                let last = ended.map_or(given.at, |end| end.at.max(given.at));
                let of_repo = judged.entry(repo.clone()).or_default();
                let one = of_repo.entry(number).or_insert_with(|| Judgements {
                    heads: BTreeSet::new(),
                    last,
                });
                one.heads.insert(head.clone());
                one.last = one.last.max(last);
            }
        }
        Ok(judged)
    }
}

impl Staff for KeptStaff {
    fn reach(&self) -> Result<Reach, Refusal> {
        let Members { directory, .. } = self.members()?;
        Ok(Reach { directory })
    }

    fn exchanged(&self, set: &SettingsSet) -> Result<BTreeSet<String>, Refusal> {
        // The staff log alone tells it: no task is looked at.
        self.store.exchanged(set)
    }

    fn works_on(&self, member: &str) -> Result<Vec<Action>, Refusal> {
        let roster = self.members()?.roster;
        Ok(roster.works_on(member).cloned().collect())
    }

    fn researches(&self) -> Result<BTreeSet<Action>, Refusal> {
        let roster = self.members()?.roster;
        Ok(roster.researches().cloned().collect())
    }

    fn rows(&self, task: &TaskId) -> Result<Vec<String>, Refusal> {
        let plan = self.store.plan(task.as_str()).map_err(Refusal::of)?;
        Ok(plan.rows().iter().map(|row| row.id().to_owned()).collect())
    }

    fn lent(&self) -> Result<BTreeMap<String, At>, Refusal> {
        let roster = self.members()?.roster;
        let lent = roster.lent.iter();
        Ok(lent
            .map(|(session, lent)| (session.clone(), lent.at))
            .collect())
    }

    /// The work on a row is in the role of whoever has it, whichever one is typed; a change stands under its one name.
    fn key(&self, typed: NamedAction) -> Result<Option<Action>, Refusal> {
        let row = match typed {
            NamedAction::Key(Action {
                act: Act::Work(row),
                ..
            })
            | NamedAction::Row(row) => row,
            NamedAction::Key(mut action) => {
                action.role = CompanyRoles::position_of(action.role.as_str()).into();
                let shown = Endings::of(&self.store).shown(&action);
                return shown.map(Some).map_err(Refusal::of);
            }
        };
        let roster = self.members()?.roster;
        let planned = self.planned(&row)?;
        Ok(planned.map(|(task, planned)| {
            let row = Subtask {
                row: planned.id().to_owned(),
                ..row
            };
            task.work_on(&planned, row, &roster)
        }))
    }

    fn told(&self, action: &Action, set: &SettingsSet) -> Result<Told, Refusal> {
        let mut endings = Endings::of(&self.store);
        let action = &endings.shown(action).map_err(Refusal::of)?;
        let of = |task: &&Arc<Task>| match &action.act {
            Act::Agree(id) => task.id == id.as_str(),
            act => {
                act.row().is_some_and(|row| task.id == row.task.as_str())
                    || act
                        .change()
                        .is_some_and(|change| task.prs.contains_key(change))
            }
        };
        let task =
            self.read(|index, _| index.shared().iter().find(of).map(Arc::clone))?;
        let over = match &action.act {
            Act::Look(_) => !self.later_looks()?.iter().any(|(look, _)| look == action),
            _ => endings.is_over(action).map_err(Refusal::of)?,
        };
        let known = match &action.act {
            Act::Work(_)
            | Act::Draft { .. }
            | Act::Review { .. }
            | Act::Cover(_)
            | Act::Agree(_)
            | Act::Look(_)
            | Act::Research(_) => task.is_some(),
            Act::Other { .. } => true,
        };
        // A look comes after the end of its row, and often of its task.
        let closed = !matches!(action.act, Act::Look(_))
            && task.as_ref().is_some_and(|task| !task.open());
        let standing = match (known, closed || over) {
            (false, _) => Standing::Unknown,
            (true, true) => Standing::Over,
            (true, false) => Standing::Open,
        };
        let gone = self.members()?.roster.gone(&set.limits);
        let lead = task.and_then(|task| task.lead(&gone).map(str::to_owned));
        let instead = self.instead_of(action, &mut endings)?;
        Ok(Told {
            standing,
            lead,
            instead,
        })
    }
}

/// What the log of a task tells of who had a row.
pub(crate) trait Takes {
    /// The take of `row` that stands at the end of the log.
    fn last_take(&self, row: &str) -> Option<&Taken>;

    /// Whether `session` had `row` until, at `since` or later, a word of the owner's cancelled it or gave it to somebody else.
    fn is_taken_off(&self, row: &str, session: &str, since: At) -> bool;
}

impl Takes for [Arc<Event>] {
    fn last_take(&self, row: &str) -> Option<&Taken> {
        let row = Row::id_of(row);
        self.iter().fold(None, |holder, event| match &event.body {
            Body::Taken(taken) if Row::id_of(&taken.row) == row => Some(taken),
            Body::Left(left) if Row::id_of(&left.row) == row => None,
            Body::Unassigned(ended) => {
                holder.filter(|holder: &&Taken| holder.member != ended.member)
            }
            _ => holder,
        })
    }

    fn is_taken_off(&self, row: &str, session: &str, since: At) -> bool {
        let row = Row::id_of(row);
        let newest = self.iter().enumerate().rev();
        let mut newest = newest.take_while(|(_, event)| event.at >= since);
        let last = newest.find_map(|(i, event)| {
            let by_word = match &event.body {
                Body::RowCancelled(cancelled) if Row::id_of(&cancelled.row) == row => {
                    cancelled.state.is_some()
                }
                Body::Taken(taken) if Row::id_of(&taken.row) == row => {
                    taken.word.is_some() && taken.member != session
                }
                Body::Left(left) if Row::id_of(&left.row) == row => false,
                _ => return None,
            };
            Some((i, by_word))
        });
        last.is_some_and(|(i, by_word)| {
            let before = self[..i].last_take(row);
            by_word && before.is_some_and(|before| before.member == session)
        })
    }
}

/// An action that a member has.
struct Has {
    action: Action,
    /// The member's.
    session: String,
    /// Whether its chat has yet to go to the conversation that it goes on in with it.
    ahead: bool,
}

/// The requests of a task as they tell of its work.
trait Building {
    /// Notes each open request of `task` as of the first row's work that it is for, where `have` has that.
    fn builds_all(&mut self, task: &Task, have: &Assignments);
}

impl Building for Runners {
    fn builds_all(&mut self, task: &Task, have: &Assignments) {
        for (change, _) in task.unsettled_links() {
            let row = task.rows_of(change, Of::Any).first();
            let is_its = |work: &&Action| matches!(&work.act, Act::Work(of) if of.task.as_str() == task.id && Some(&of.row) == row);
            let Some(work) = have.iter().map(|one| &one.action).find(is_its) else {
                continue;
            };
            for name in task.names_of(change) {
                self.builds(name, work.clone());
            }
        }
    }
}

/// Which conversations were given what, by the place of each action.
struct Known<'r> {
    roster: &'r Roster,
    given: BTreeMap<String, Vec<&'r Action>>,
}

impl<'r> Known<'r> {
    fn of(roster: &'r Roster) -> Known<'r> {
        let mut given: BTreeMap<String, Vec<&Action>> = BTreeMap::new();
        for action in roster.given() {
            given.entry(action.place()).or_default().push(action);
        }
        Known { roster, given }
    }

    /// Whether the chat of `session` has the conversation of an action open, which `names` calls: it runs one that was given
    /// it, or nobody wrote down for any conversation that it was.
    fn is_open(&self, names: &[Action], session: &str) -> bool {
        let given = names
            .iter()
            .filter_map(|name| self.given.get(&name.place()));
        let mut given = given.flatten().peekable();
        given.peek().is_none()
            || given
                .flat_map(|action| self.roster.holding(action))
                .any(|one| one.session == session && one.runs)
    }
}

impl KeptStaff {
    /// The task of `row`, and the row as its plan holds it; none where no plan does.
    fn planned(&self, row: &Subtask) -> Result<Option<(Arc<Task>, Row)>, Refusal> {
        let id = row.task.as_str();
        let task = |task: &&Arc<Task>| task.id == id;
        let task =
            self.read(|index, _| index.shared().iter().find(task).map(Arc::clone))?;
        let plan = self.store.plan(id).map_err(Refusal::of)?;
        let planned = plan.named(&[&row.row]).into_iter().next();
        Ok(task.zip(planned))
    }

    /// Whether `task` is open, and the session of the team lead at work on it by the settings `set`: none where a manager runs
    /// it.
    pub fn led(
        &self,
        task: &TaskId,
        set: &SettingsSet,
    ) -> Result<(bool, Option<String>), Refusal> {
        let found = self.read(|index, roster| {
            let gone = roster.gone(&set.limits);
            let found = index.task(task)?;
            let is_lead = |lead: &&str| {
                found
                    .members
                    .get(*lead)
                    .is_some_and(|role| role == TEAM_LEAD)
            };
            let lead = found.lead(&gone).filter(is_lead);
            Some((found.open(), lead.map(str::to_owned)))
        })?;
        Ok(found.unwrap_or_default())
    }

    /// Whom a comment of the owner's about `task`, or about its `row`, asks by the settings `set`: of a task with a single
    /// piece that one, though it names none.
    pub fn goes_to(
        &self,
        task: &TaskId,
        row: Option<&RowName>,
        set: &SettingsSet,
    ) -> Result<GoesTo, Refusal> {
        let (is_open, lead) = self.led(task, set)?;
        if !is_open {
            let why = NoPiece::Closed;
            return Ok(GoesTo::Member { lead, why });
        }
        let row = match row {
            Some(row) => row.to_string(),
            None => {
                let plan = self.store.plan(task.as_str()).map_err(Refusal::of)?;
                let rows = plan.rows();
                let mut pieces = rows.iter().filter(|row| !row.dropped());
                match (pieces.next(), pieces.next()) {
                    (Some(only), None) => only.id().to_owned(),
                    _ => {
                        let why = NoPiece::Epic;
                        return Ok(GoesTo::Member { lead, why });
                    }
                }
            }
        };
        let row = Subtask {
            task: task.clone(),
            row,
        };
        let Some(action) = self.key(NamedAction::Row(row.clone()))? else {
            let why = NoPiece::Unplanned;
            return Ok(GoesTo::Member { lead, why });
        };
        if self.told(&action, set)?.standing != Standing::Open {
            let why = NoPiece::Over;
            return Ok(GoesTo::Member { lead, why });
        }
        let roster = self.members()?.roster;
        let planned = self.planned(&row)?;
        let holder =
            planned.and_then(|(task, planned)| task.holder(&planned, &roster).cloned());
        Ok(match holder.is_some_and(|holder| holder.is_launched()) {
            true => GoesTo::Member {
                lead,
                why: NoPiece::OtherProgram,
            },
            false => GoesTo::Piece { action, lead },
        })
    }

    /// The later looks that nobody took yet, each with the name of who wrote it, who looks.
    fn later_looks(&self) -> Result<Vec<(Action, String)>, Refusal> {
        let reminders = Reminders::of(&*self.store).map_err(Refusal::of)?;
        let looks = reminders.looks().into_iter();
        let looks = looks.map(|(_, look)| (look.action(), look.by.clone()));
        Ok(looks.collect())
    }

    /// The tasks that are open.
    fn open_tasks(&self) -> Result<Vec<Arc<Task>>, Refusal> {
        self.read(|index, _| {
            let open = |task: &Arc<Task>| task.open();
            index.shared().into_iter().filter(open).collect()
        })
    }

    /// Who is written to by name in the place of `action`, by [`Told::instead`].
    fn instead_of(
        &self,
        action: &Action,
        endings: &mut Endings<'_>,
    ) -> Result<Option<String>, Refusal> {
        let Members { directory, roster } = self.members()?;
        let session = match &action.act {
            Act::Work(row) => {
                let planned = self.planned(row)?;
                let holder =
                    planned.and_then(|(task, planned)| task.holder(&planned, &roster));
                let holder = holder.map(|member| member.session.clone());
                holder.filter(|session| directory.leads_work(session))
            }
            Act::Review { .. } => {
                let mut judges =
                    endings.judges(&self.open_tasks()?).map_err(Refusal::of)?;
                judges.remove(action)
            }
            _ => None,
        };
        Ok(session.map(|session| directory.label(&session).to_owned()))
    }

    /// Who has which seat, as the store holds it now; by the settings `set` whose chats change their conversation.
    pub fn seats(&self, set: &SettingsSet) -> Result<Assignments, Refusal> {
        let roster = self.members_now()?.roster;
        let chats = Exchanges::chats(set, &roster).map_err(Refusal::of)?;
        Assignments::seats(&self.store, (&roster, &chats)).map_err(Refusal::of)
    }

    /// Who has which row and which seat, by the same.
    pub fn assignments(&self, set: &SettingsSet) -> Result<Assignments, Refusal> {
        self.assignments_of(&self.members_now()?.roster, set)
    }

    /// The same by the staff of `roster`.
    pub fn assignments_of(
        &self,
        roster: &Roster,
        set: &SettingsSet,
    ) -> Result<Assignments, Refusal> {
        let chats = Exchanges::chats(set, roster).map_err(Refusal::of)?;
        Assignments::of(&self.store, (roster, &chats)).map_err(Refusal::of)
    }

    /// Whose chat runs each open row, review and research: who has the row or the seat, or gave the last verdict
    /// of a role that has no seat there now, or whose conversation the daemon began for the research; unless its chat went on to a conversation that does not know the action, or has yet
    /// to go to the one that it goes on in with it: what waits there is read in that one. What the
    /// staff log says of a conversation gives an action to nobody: any member writes such a line of its own chat. A lead
    /// and a manager run no review: they are written to by name. `free` is what the seats that nobody has are for; without it, who judged a change is not known to read there.
    /// The workers are those whose chats change their conversation by the settings `set`.
    /// A row that a word of the owner's cancelled is run by the chat that was on it until that goes on with something else: it
    /// hears there that it stops. Of one that went to another worker it is known which chat is still on it.
    pub fn runs(
        &self,
        free: Option<&[Action]>,
        set: &SettingsSet,
    ) -> Result<Runners, Refusal> {
        let Members { directory, roster } = self.members_now()?;
        let open = self.open_tasks()?;
        let mut endings = Endings::of(&self.store);
        let mut runners = Runners::default();
        let mut has: Vec<Has> = Vec::new();
        for session in Exchanges::chats(set, &roster).map_err(Refusal::of)? {
            if !directory.leads_work(&session) {
                runners.is_worker(session);
            }
        }
        // What is for a lead goes to one at work, else to a manager who is.
        let gone = roster.gone(&set.limits);
        let leads = directory.resolve(TEAM_LEAD).unwrap_or_default();
        let (resting, mut at_work): (Vec<String>, Vec<String>) =
            leads.into_iter().partition(|lead| gone.runs_nothing(lead));
        if at_work.is_empty() {
            at_work.extend(roster.managers_at_work(&gone).next().map(str::to_owned));
        }
        runners.all_leads(match at_work.is_empty() {
            true => resting,
            false => at_work,
        });
        for task in &open {
            if let (Ok(id), Some(lead)) = (task.id.parse(), task.lead(&gone)) {
                runners.leads(id, lead);
            }
        }
        let have = self.assignments_of(&roster, set)?;
        for task in open.iter().filter(|task| !task.row_takes.is_empty()) {
            runners.builds_all(task, &have);
        }
        for one in have.iter() {
            // The manager's role alone may have a seat, and reads no mail at one.
            if roster.by_session(&one.session).is_some() {
                has.push(Has {
                    action: one.action.clone(),
                    session: one.session.clone(),
                    ahead: one.goes.is_some(),
                });
            }
        }
        for (look, by) in self.later_looks()? {
            match roster.member(&by) {
                Some(member) => has.push(Has {
                    action: look,
                    session: member.session.clone(),
                    ahead: false,
                }),
                None => runners.opens(&look),
            }
        }
        if let Some(free) = free {
            let mut judges = endings.judges(&open).map_err(Refusal::of)?;
            let taken = have.iter().filter(|one| one.group.is_some());
            for action in taken.map(|one| &one.action).chain(free) {
                for name in endings.names(action).map_err(Refusal::of)? {
                    judges.remove(&name);
                }
            }
            for action in free {
                let names = endings.names(action).map_err(Refusal::of)?;
                names.iter().for_each(|name| runners.opens(name));
            }
            has.extend(judges.into_iter().map(|(action, session)| Has {
                action,
                session,
                ahead: false,
            }));
        }
        // By the daemon's own word alone, which no member's line of its chat says.
        for member in roster.members() {
            // Another one of the role answers while it rests.
            if roster.rest_of(&member.name).is_some() {
                continue;
            }
            let role = CompanyRoles::position_of(&member.role);
            let own = roster.answers(&member.session);
            for action in own.filter(|action| action.role.as_str() == role) {
                if !endings.is_over(action).map_err(Refusal::of)? {
                    has.push(Has {
                        action: action.clone(),
                        session: member.session.clone(),
                        ahead: false,
                    });
                }
            }
        }
        let known = Known::of(&roster);
        let (leads, workers): (Vec<Has>, Vec<Has>) = has
            .into_iter()
            .partition(|one| directory.leads_work(&one.session));
        for one in workers {
            let Has {
                action,
                session,
                ahead,
            } = one;
            runners.has(action.clone(), session.clone());
            let names = endings.names(&action).map_err(Refusal::of)?;
            if ahead {
                for name in &names {
                    runners.comes(name, session.clone());
                }
            } else if known.is_open(&names, &session) {
                for name in names {
                    runners.runs(name, session.clone());
                }
            }
        }
        // Behind the workers, who read alone at a row that they have now. Before the leads, who hear the owner's words by name.
        for (session, actions) in roster.in_chats() {
            // What was taken off before its newest action is of a piece that the chat went on from.
            let Some(since) = roster.given_last(session) else {
                continue;
            };
            if directory.leads_work(session) {
                continue;
            }
            for action in actions {
                if let Act::Work(row) = &action.act
                    && let Some(task) =
                        open.iter().find(|task| task.id == row.task.as_str())
                    && task.events.is_taken_off(&row.row, session, since)
                {
                    runners.leaves(action.clone(), session);
                }
            }
        }
        // A lead takes no message at a review, and reads what waited at a row before its take. No take of a lead's is written
        // down as given.
        for one in leads {
            if !matches!(one.action.act, Act::Work(_)) {
                continue;
            }
            for name in endings.names(&one.action).map_err(Refusal::of)? {
                if one.ahead {
                    runners.comes(&name, one.session.clone());
                }
                runners.runs(name, one.session.clone());
            }
        }
        Ok(runners)
    }
}

impl Reach {
    fn unread(error: impl fmt::Display) -> Refusal {
        Refusal::new(format!("the daemon cannot read the staff: {error}"))
    }

    /// The asking member a session runs as, by its own id or a Claude session that joined as it.
    pub fn asking(&self, session: &Session) -> Result<Asking, Refusal> {
        let member = self.directory.member(session).ok_or_else(|| {
            self.directory.left(&session.id).map_or_else(
                || {
                    Refusal::new(format!(
                        "session {} is no member of any task, so it has no inbox.",
                        session.id
                    ))
                },
                |left| left.refusal(),
            )
        })?;
        let member: CompanySession = member.parse().map_err(|e| {
            Refusal::new(format!("member {member} has no session id: {e}"))
        })?;
        Ok(Asking {
            name: self.directory.name_of(&member),
            member,
            session: session.id.parse().map_err(|e| {
                Refusal::new(format!("session {} has no session id: {e}", session.id))
            })?,
        })
    }
}

/// Names a caller's member: the Claude Code session above its process, as Claude Code's records name it, else the
/// harness member whose launcher launchd runs above it, then the member that session runs as. The kernel names the
/// process, so a caller cannot pose as another member by its variables.
pub struct Walk {
    callers: Callers,
    staff: Arc<dyn Staff>,
}

impl Walk {
    /// A walk over `callers`, naming members from `staff`.
    pub fn of(callers: Callers, staff: Arc<dyn Staff>) -> Walk {
        Walk { callers, staff }
    }
}

impl Identify for Walk {
    fn asking(&self, caller: &Caller) -> Result<Asking, Refusal> {
        let began = Instant::now();
        let (id, claude) = self.callers.session(&Pid(caller.pid).ancestors()).ok_or_else(|| {
            Refusal::new("no Claude Code process runs above the caller: run co inside a Claude Code session")
        })?;
        // The chain just read is the caller's only while its pid still holds the version the kernel named: a pid
        // that another process took since the connect holds another.
        if Process(caller.pid).version() != Some(caller.pid_version) {
            return Err(Refusal::new(format!(
                "the asking process {} ended before the daemon named it: ask again",
                caller.pid
            )));
        }
        let walked = began.elapsed();
        let asking = self.staff.reach()?.asking(&Session { id, claude });
        tracing::debug!(
            pid = caller.pid,
            walk_ms = walked.as_millis(),
            reach_ms = (began.elapsed() - walked).as_millis(),
            "co daemon: named a caller"
        );
        asking
    }

    fn conversation(&self, caller: &Caller, roster: &Roster) -> Option<String> {
        let chain = Pid(caller.pid).ancestors();
        // As for its member: the pid may be another process's by now.
        let same = Process(caller.pid).version() == Some(caller.pid_version);
        let named = roster.conversation(&self.callers.records, &chain);
        named.filter(|_| same)
    }
}
