//! The notices to those at work of what a word of the owner's changed for them, each told once: a pause of a task and
//! its end, the move or the cancel of a row that somebody has begun, and the member put on a row. Each lies at the row that
//! it is about, for whoever works on that, and goes to the team leads by name.

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Body,
    Clock,
    DEVELOPER,
    Refusal,
    TaskId,
    Whole as _,
    WordId,
    company::OWNER,
};
use co_store::{
    Row,
    action::{
        Action,
        NamedAction,
    },
    order::Subtask,
    roster::Directory,
    task::Task,
};

use super::{
    Applied,
    Said,
};
use crate::{
    envelope::SentTo,
    members::{
        Staff,
        Takes as _,
    },
    messages::{
        WatcherNotice,
        mailroom::Mailroom,
        record::Wake,
        room::Room,
    },
};

/// Tells at each row that a chat runs in a task that the owner paused that or let it go on, and at a row what the owner changed
/// of it.
pub struct WorkNotices {
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who the members are, and which of them manage.
    pub staff: Arc<dyn Staff>,
    /// The daemon's clock.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// One word at a time: nothing else logs these texts, so the log's answer stays true until the post.
    pub turn: Mutex<()>,
}

/// What a word changed for those at work.
struct News {
    /// Who hears it by name, in words.
    address: String,
    /// Their sessions, those that left among them.
    to: BTreeSet<String>,
    /// Who hears it at a row; none where nobody works on what it is about.
    at: Option<Lies>,
    text: String,
}

/// At which rows a word lies. A lead who has a row hears it by name.
enum Lies {
    /// At each row of the task that a chat runs.
    Running,
    /// At the row, for the member who has it, now or once their chat is on it.
    Kept { row: String, holder: String },
    /// At the row while the chat of the member who had it runs it: nobody goes on with it.
    Stops { row: String, holder: String },
    /// At the row, for the member who has it now. The chat of the one who had it hears it itself while it is still on the row:
    /// what it read there, the other one never would.
    Handed {
        row: String,
        to: String,
        from: Option<String>,
    },
}

/// Whom a word goes to under the key of a row.
struct AtRow {
    row: Action,
    /// The member whose chat is still on it though somebody else has it; none for whoever works on it.
    leaves: Option<String>,
}

impl AtRow {
    fn read_by(row: Action) -> AtRow {
        AtRow { row, leaves: None }
    }

    /// Where it lies.
    fn to(&self) -> String {
        self.leaves.clone().unwrap_or_else(|| self.row.to_string())
    }
}

impl WorkNotices {
    /// Tells those it concerns what `said` did, as `applied` has it, but where it was told already; none for a word that
    /// changed nothing for anybody at work.
    pub fn tell(&self, said: &Said, applied: &Applied) -> Result<Vec<SentTo>, Refusal> {
        let reach = self.staff.reach()?;
        let directory = &reach.directory;
        let (task, news) = match applied {
            Applied::Task(task) => (task, News::paused(said.id, task)),
            Applied::Row {
                task,
                row: Some(row),
                waiting,
            } => {
                let news = News::moved(said.id, task, row, directory)
                    .or_else(|| News::cancelled(said.id, task, row, waiting, directory));
                (task, news)
            }
            Applied::Put(task) => (task, News::put(said.id, task)),
            _ => return Ok(Vec::new()),
        };
        let Some(News {
            address,
            mut to,
            at,
            text,
        }) = news
        else {
            return Ok(Vec::new());
        };
        let rows = match at {
            Some(lies) => self.rows(&task.id, lies, directory, &mut to)?,
            None => Vec::new(),
        };
        let turn = self.turn.lock().whole();
        let told = self
            .room
            .read(|mailroom| mailroom.watcher_lines(said.at))
            .heard()
            .map_err(|e| Refusal::new(format!("the daemon cannot read its log: {e}")))?;
        // A row has one place, whatever role the key of it named then.
        let heard: BTreeSet<String> = told
            .into_iter()
            .filter(|(told, _)| told.starts_with(&text))
            .flat_map(|(_, to)| to)
            .map(|to| Action::place_of(&to))
            .collect();
        let working: BTreeSet<&String> = directory.roles.values().flatten().collect();
        to.retain(|member| working.contains(member) && !heard.contains(member));
        let notice = WatcherNotice {
            address,
            to: to.into_iter().collect(),
            text,
            at: self.clock.now().into(),
            wake: Wake::Now,
        };
        let rows = rows
            .iter()
            .filter(|at| !heard.contains(&Action::place_of(&at.to())));
        let at_rows = rows.map(|at| WatcherNotice {
            address: at.row.to_string(),
            to: vec![at.to()],
            ..notice.clone()
        });
        let mut notices: Vec<WatcherNotice> = at_rows.collect();
        if !notice.to.is_empty() {
            notices.push(notice);
        }
        let posted = notices
            .into_iter()
            .map(|notice| Ok(notice.post(&self.room, directory)?))
            .collect();
        drop(turn);
        posted
    }

    /// The rows of the task `id` that a word lies at by `lies`. Who hears it by name instead comes to `to`: a lead who has the
    /// row, and a member who stops and whose chat keeps one conversation, since nobody knows whether that is still on the row.
    fn rows(
        &self,
        id: &str,
        lies: Lies,
        directory: &Directory,
        to: &mut BTreeSet<String>,
    ) -> Result<Vec<AtRow>, Refusal> {
        let task: TaskId = id
            .parse()
            .map_err(|e| Refusal::new(format!("the task {id}: {e}")))?;
        let work = |row: String| -> Result<Action, Refusal> {
            let row = Subtask {
                task: task.clone(),
                row,
            };
            let known = self.staff.key(NamedAction::Row(row.clone()))?;
            Ok(known.unwrap_or_else(|| Action::work(DEVELOPER, row)))
        };
        let by_name = |member: &str| {
            directory.leads_work(member)
                || !self.room.read(|mailroom| mailroom.is_worker(member))
        };
        let while_run = |row: String| -> Result<Vec<AtRow>, Refusal> {
            let row = work(row)?;
            let runs = self.room.read(|mailroom| {
                let runner = mailroom.runner(&row);
                runner.is_some_and(|runner| !directory.leads_work(runner))
            });
            Ok(runs
                .then_some(row)
                .map(AtRow::read_by)
                .into_iter()
                .collect())
        };
        Ok(match lies {
            Lies::Running => self.room.read(|mailroom: &Mailroom| {
                let run = mailroom.run_in(&task);
                let run = run.filter(|(_, member)| !directory.leads_work(member));
                run.map(|(action, _)| AtRow::read_by(action.clone()))
                    .collect()
            }),
            Lies::Kept { holder, .. } if directory.leads_work(&holder) => {
                to.insert(holder);
                Vec::new()
            }
            Lies::Kept { row, .. } => vec![AtRow::read_by(work(row)?)],
            Lies::Stops { holder, .. } if by_name(&holder) => {
                to.insert(holder);
                Vec::new()
            }
            Lies::Stops { row, .. } => while_run(row)?,
            Lies::Handed {
                row,
                to: holder,
                from,
            } => {
                let (named, worker) = match from {
                    Some(from) if by_name(&from) => (Some(from), None),
                    from => (None, from),
                };
                to.extend(named);
                let row = work(row)?;
                let on = |from: &String| {
                    self.room.read(|mailroom| mailroom.is_still_on(&row, from))
                };
                let leaves = worker.filter(on).map(|from| AtRow {
                    row: row.clone(),
                    leaves: Some(from),
                });
                let holds = match directory.leads_work(&holder) {
                    true => {
                        to.insert(holder);
                        None
                    }
                    false => Some(AtRow::read_by(row.clone())),
                };
                leaves.into_iter().chain(holds).collect()
            }
        })
    }
}

impl News {
    /// What `word` did to the pause of `task`, for each row that a chat runs and the team leads; none where it did
    /// nothing to it. The managers read every word themselves.
    fn paused(word: WordId, task: &Task) -> Option<News> {
        let id = &task.id;
        let text = task.events.iter().find_map(|event| match &event.body {
            Body::Paused(paused) if paused.word == word => Some(format!(
                "{OWNER} paused {id} ({word}): nobody starts anything new in it until {OWNER} lets it go on. What runs \
                 goes on to its end, its reviews and merges too."
            )),
            Body::Resumed(resumed) if resumed.word == word => Some(format!(
                "{OWNER} lets {id} go on ({word}): its rows can be taken again."
            )),
            _ => None,
        })?;
        Some(News {
            address: format!("the team leads of {id}"),
            to: task.team_leads().map(str::to_owned).collect(),
            at: Some(Lies::Running),
            text,
        })
    }

    /// Whom `word` put on a row of `task`, for that member, the one who had the row and the team leads of the task.
    fn put(word: WordId, task: &Task) -> Option<News> {
        let (before, taken) =
            task.events
                .iter()
                .enumerate()
                .find_map(|(i, event)| match &event.body {
                    Body::Taken(taken) if taken.word == Some(word) => {
                        Some((&task.events[..i], taken))
                    }
                    _ => None,
                })?;
        let (id, name, row) = (&task.id, &taken.name, &taken.row);
        let holder = before.last_take(row);
        let holder = holder.filter(|holder| holder.member != taken.member);
        let over = holder.map(|holder| {
            format!(
                " {} had it: it commits and pushes what it has of it, and lets the row go.",
                holder.name
            )
        });
        Some(News {
            address: format!("those at work on {row} of {id}"),
            to: task.team_leads().map(str::to_owned).collect(),
            at: Some(Lies::Handed {
                row: row.clone(),
                to: taken.member.clone(),
                from: holder.map(|holder| holder.member.clone()),
            }),
            text: format!(
                "{OWNER} put {name} on row {row} of {id} ({word}). The plan says so, and {name} goes on with it now.{}",
                over.unwrap_or_default()
            ),
        })
    }

    /// Where `word` moved `row` of `task`, for the member who took it and the team leads of the task; none where nobody
    /// has taken it. The managers read every word themselves.
    fn moved(
        word: WordId,
        task: &Task,
        row: &Row,
        directory: &Directory,
    ) -> Option<News> {
        let take = task.take_of(row)?;
        let to = task.events.iter().find_map(|event| match &event.body {
            Body::RowMoved(moved) if moved.word == Some(word) => Some(moved.to),
            _ => None,
        })?;
        let (id, name) = (&task.id, row.id());
        let text = match to {
            Some(orbit) => {
                format!("{OWNER} moved row {name} of {id} to {orbit} ({word}).")
            }
            None => format!(
                "{OWNER} took back the move of row {name} of {id} ({word}): it stands as its plan has it."
            ),
        };
        let holder = directory.resolve(&take.name).unwrap_or_default();
        let holder = holder.into_iter().next();
        Some(News {
            address: format!("those at work on {name} of {id}"),
            to: task.team_leads().map(str::to_owned).collect(),
            at: holder.map(|holder| Lies::Kept {
                row: name.to_owned(),
                holder,
            }),
            text: format!("{text} It stays with {}: a move stops nobody.", take.name),
        })
    }

    /// Whether `word` cancelled `row` of `task`, for which `waiting` wait, or took that back: for the team leads of the task
    /// and the member who took it.
    fn cancelled(
        word: WordId,
        task: &Task,
        row: &Row,
        waiting: &[Subtask],
        directory: &Directory,
    ) -> Option<News> {
        let ends = task.events.iter().find_map(|event| match &event.body {
            Body::RowCancelled(cancelled) if cancelled.word == word => {
                Some(cancelled.state.is_some())
            }
            _ => None,
        })?;
        let (id, name) = (&task.id, row.id());
        let text = match ends {
            true => format!(
                "{OWNER} cancelled row {name} of {id} ({word}): nobody works on it any more."
            ),
            false => format!(
                "{OWNER} took back the cancel of row {name} of {id} ({word}): it goes on as before."
            ),
        };
        let waiting: Vec<String> = waiting.iter().map(ToString::to_string).collect();
        let text = match waiting.is_empty() {
            true => text,
            false => format!(
                "{text} These wait for it and never begin until their `after` names it no more: {}.",
                waiting.join(", ")
            ),
        };
        let holder = task
            .take_of(row)
            .and_then(|take| directory.resolve(&take.name).ok())
            .and_then(|holder| holder.into_iter().next());
        let row = name.to_owned();
        let at = holder.map(|holder| match ends {
            true => Lies::Stops { row, holder },
            false => Lies::Kept { row, holder },
        });
        Some(News {
            address: format!("those at work on {name} of {id}"),
            to: task.team_leads().map(str::to_owned).collect(),
            at,
            text,
        })
    }
}
