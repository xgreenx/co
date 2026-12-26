//! What `co task show` and `co order` print, worked out over a store: in the daemon, whose store keeps every task read,
//! or in the command itself where no daemon answers.

use std::{
    fmt,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Build,
    Found,
    Refusal,
    TaskId,
    daemon::{
        Route,
        Serves,
        Unanswered,
        ask,
    },
};
use co_ledger::{
    Projects,
    Reminders,
    stages::{
        Ask,
        Stages,
    },
};
use co_messages::messages::room::Room;
use co_review::{
    bonds::Bonds,
    company::Company,
    decided::Holdings as _,
    order::{
        By,
        Sequence,
    },
    split::{
        Splits as _,
        UNREAD,
    },
};
use co_store::{
    order::Subtask,
    page::{
        Page,
        RowStages,
    },
    roster::Directory,
    settings::{
        Settings,
        SettingsSet,
    },
    store::ReadStore,
    task::{
        TaskFile,
        Tasks as _,
    },
};
use co_watch::stages::StageReads;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::cmd::daemon::pressing::ReadStages;

/// How long a command waits for the daemon before it works its answer out itself.
const ANSWER: Duration = Duration::from_secs(2);
/// How many looks that ended a task's page shows of each kind, the last ones.
const LOOKED_SHOWN: usize = 5;

/// `tasks.page`: the page of one task whose texts anybody may read.
pub struct PageRoute;

impl Route for PageRoute {
    const NAME: &'static str = "tasks.page";
    type Ask = TaskId;
    type Answer = String;
    const WRITES: bool = false;
}

/// `tasks.order`: an order by which work is offered.
pub struct OrderRoute;

impl Route for OrderRoute {
    const NAME: &'static str = "tasks.order";
    type Ask = Which;
    type Answer = Ordered;
    const WRITES: bool = false;
}

/// One of the orders.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    /// The open tasks among each other.
    Tasks,
    /// The open rows of a task.
    RowsOf(TaskId),
    /// The open rows of all tasks.
    AllRows,
}

/// An order as it is printed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ordered {
    /// Its lines, which a program reads too.
    pub text: String,
    /// What is not known of how far its rows are, or how old that is.
    pub untold: Option<String>,
}

/// The commands' answers over a store.
pub struct Pages<'a> {
    /// The company that only looks.
    pub company: Company<'a, ReadStore>,
    /// Tells how far the open rows are.
    pub stages: Box<dyn Fn(Ask) -> Result<Stages, Refusal> + 'a>,
}

impl Pages<'_> {
    /// The page of `task`, with the split of its rows and what the owner decided for all of it.
    pub fn page(&self, id: &TaskId) -> Result<String, Refusal> {
        let refused = |e: &dyn fmt::Display| Refusal::new(format!("co task show: {e}"));
        let Company {
            store,
            build,
            questions,
            ..
        } = &self.company;
        let index = store.index().map_err(|e| refused(&e))?;
        let read;
        let task = match index.task(id) {
            Some(kept) => kept,
            // The load says why there is none.
            None => {
                read = store.load(id.as_str()).map_err(|e| refused(&e))?;
                &read
            }
        };
        let questions = questions.of(std::slice::from_ref(id));
        let questions = questions
            .inspect_err(|error| tracing::warn!(%error, "co task show: the questions"));
        let now = Timestamp::now();
        let stages = (self.stages)(Ask {
            task: Some(id.clone()),
        });
        let stages = stages.inspect_err(
            |error| tracing::warn!(%error, "co task show: how far its rows are"),
        );
        let stages = stages.ok().map(|stages| RowStages {
            sum: stages.counted(id).to_string(),
            old: stages.old(now),
            untold: stages.failed.clone(),
            rows: stages
                .all_shown()
                .map(|(key, row)| (key.row.clone(), row.at(now).to_string()))
                .collect(),
        });
        let page = Page::of(
            store,
            &index,
            task,
            questions.as_ref().ok(),
            stages.as_ref(),
        )
        .map_err(|e| refused(&e))?;
        let projects = Projects::of(build).map_err(|e| refused(&e))?;
        let decided = store.whole_task(task, &projects).map_err(|e| refused(&e))?;
        let split = match task.last_split() {
            Some(last) => {
                let plan = store
                    .text(id.as_str(), TaskFile::Plan)
                    .map_err(|e| refused(&e))?;
                let split = self.company.split_of(id, &plan);
                let split = split.inspect_err(|error| tracing::warn!(%error, "co task show: the counts of its split"));
                let split = split.map_or(UNREAD.to_owned(), |split| split.to_string());
                let answer = match &last.answer {
                    Some(why) => {
                        let near = why.near.iter();
                        let near = near.map(|near| format!("- Near rows: {near}\n"));
                        format!(
                            "- First: {}\n- Side by side: {}\n- Tests: {}\n{}",
                            why.first,
                            why.beside,
                            why.tests,
                            near.collect::<String>()
                        )
                    }
                    None => {
                        "- Nobody said yet why no other split is faster.\n".to_owned()
                    }
                };
                format!(
                    "The split of its rows, as the plan stands:\n{split}What its planner said of it:\n{answer}"
                )
            }
            None => String::new(),
        };
        let closing = task.closing_looks().into_iter().take(LOOKED_SHOWN);
        let mut closed: String = closing
            .map(|(row, look)| format!("  {row}: {look}\n"))
            .collect();
        if !closed.is_empty() {
            closed.insert_str(0, "Last looks that closed a row:\n");
        }
        let reminders = Reminders::of(*store).map_err(|e| refused(&e))?;
        let mut looks = String::new();
        for (reminder, look) in reminders.looks() {
            if look.row.task == *id {
                looks += &format!(
                    "  {}, by {} on {}: {}\n",
                    look.row, look.by, reminder.due, reminder.text
                );
            }
        }
        for (look, found) in reminders.looked(id.as_str()).take(LOOKED_SHOWN) {
            let found = match found {
                Found::Works(seen) => format!("still works: {seen}"),
                Found::Fails(finding) => format!("works no more: {finding}"),
            };
            looks += &format!("  {} {found}\n", look.row);
        }
        if !looks.is_empty() {
            looks.insert_str(0, "Later looks at rows that ended:\n");
        }
        Ok(format!("{page}{closed}{looks}{split}{}", decided.page()))
    }

    /// Whether the texts of `task` stay with its members.
    fn stays_with_members(&self, task: &TaskId) -> Result<bool, Refusal> {
        let closed = self.company.build.closed_tasks();
        let closed = closed.map_err(|e| Refusal::new(format!("co order: {e}")))?;
        Ok(closed.named(task.as_str()).is_some())
    }

    /// The order `which`, each row with how far it is and, but for a task whose texts stay with its members, what it shares.
    pub fn order(&self, which: &Which) -> Result<Ordered, Refusal> {
        let (order, task) = match which {
            Which::Tasks => {
                return Ok(Ordered {
                    text: self.company.board_order()?.to_string(),
                    untold: None,
                });
            }
            Which::RowsOf(task) => (self.company.row_order(task)?, Some(task.clone())),
            Which::AllRows => (self.company.whole_order()?, None),
        };
        let short = task.is_none();
        let bonds = match &task {
            // An order asks nobody who they are, and what a row shares is a text of its task.
            Some(task) if !self.stays_with_members(task)? => {
                self.company.bonds_of(task)?
            }
            _ => Bonds::default(),
        };
        let now = Timestamp::now();
        let stages = (self.stages)(Ask { task });
        // Each line of the answer is a row, so a program reads it: what is not known stands beside it.
        let untold = match &stages {
            Err(why) => Some(why.to_string()),
            Ok(stages) => stages
                .failed
                .as_ref()
                .map(|why| format!("how far some rows are is not known: {why}"))
                .into_iter()
                .chain(
                    stages
                        .old(now)
                        .map(|old| format!("how far the rows are, {old}")),
                )
                .reduce(|one, other| format!("{one}; {other}")),
        };
        let with = |(key, by, about): (String, By, String)| {
            let row = key.parse::<Subtask>().ok();
            let bonds = row.iter().flat_map(|row| bonds.of(&row.row));
            let about = bonds.fold(about, |about, bond| format!("{about}; {bond}"));
            let stands = row.and_then(|row| stages.as_ref().ok()?.shown(&row));
            let about = match stands {
                Some(stands) if short => format!("{about} [{}]", stands.stage()),
                Some(stands) => format!("{about} [{}]", stands.at(now)),
                None => about,
            };
            (key, by, about)
        };
        let lines = order.lines.into_iter().map(with).collect();
        Ok(Ordered {
            text: Sequence { lines, ..order }.to_string(),
            untold,
        })
    }
}

impl crate::Company<'_> {
    /// The page of `task` for this caller; refused where its texts stay with its members and the caller is none.
    pub(crate) fn page_of(&self, task: &TaskId) -> Result<String, Refusal> {
        let refused = |e: &dyn fmt::Display| Refusal::new(format!("co task show: {e}"));
        let closed = self.build().closed_tasks().map_err(|e| refused(&e))?;
        if closed.named(task.as_str()).is_none() {
            return match self.told::<PageRoute>(task) {
                Some(page) => Ok(page),
                None => self.pages()?.page(task),
            };
        }
        let store = self.reader()?;
        let held = store.load(task.as_str()).map_err(|e| refused(&e))?;
        let roster = store.roster().map_err(|e| refused(&e))?;
        let staff = Directory::of(std::iter::empty(), &roster);
        match staff.shows(&held, self.session()?, &closed) {
            true => self.pages()?.page(task),
            false => Err(refused(&format!("{task} stays with its members"))),
        }
    }

    /// The order `which`.
    pub(crate) fn order_of(&self, which: &Which) -> Result<Ordered, Refusal> {
        match self.told::<OrderRoute>(which) {
            Some(order) => Ok(order),
            None => self.pages()?.order(which),
        }
    }

    /// The daemon's answer to `asked`; none where it gives none.
    fn told<R: Route>(&self, asked: &R::Ask) -> Option<R::Answer> {
        match ask::<R>(self.daemon().ok()?, asked, ANSWER) {
            Ok(answer) => Some(answer),
            // Worked out here, a refusal comes with the same words; one of a daemon without the route does not come.
            Err(Unanswered::Refused(why)) => {
                tracing::debug!(
                    route = R::NAME,
                    why,
                    "co: the daemon refuses, so the command reads the store"
                );
                None
            }
            Err(error) => {
                tracing::warn!(route = R::NAME, %error, "co: the command reads the store itself");
                None
            }
        }
    }

    fn pages(&self) -> Result<Pages<'_>, Refusal> {
        Ok(Pages {
            company: self.looking()?,
            stages: Box::new(|asked| self.stages(asked.task.as_ref())),
        })
    }
}

/// The daemon's own answers, over the store and the mailroom that it keeps.
pub struct KeptPages<G> {
    /// The settings that count now.
    pub settings: Settings,
    /// The company's build.
    pub build: Build,
    /// The tasks.
    pub store: Arc<ReadStore>,
    /// Holds the questions that keep a task from closing.
    pub room: Arc<Room>,
    /// How far each open row is.
    pub stages: Arc<StageReads<G>>,
}

impl<G: Send + Sync> KeptPages<G> {
    fn pages<'a>(&'a self, set: &'a SettingsSet) -> Pages<'a> {
        Pages {
            company: Company {
                questions: Box::new(&*self.room),
                stages: Box::new(ReadStages(&self.stages)),
                ..Company::watcher(&set.config, &set.build, &*self.store)
            },
            stages: Box::new(|asked| self.stages.serve(asked)),
        }
    }
}

/// Answers [`PageRoute`].
pub struct TellsPages<G>(pub Arc<KeptPages<G>>);

impl<G: Send + Sync> Serves for TellsPages<G> {
    type Route = PageRoute;
    type Error = Refusal;

    /// The route names no caller, so a task whose texts stay with its members has no page here.
    fn serve(&self, task: TaskId) -> Result<String, Refusal> {
        if self.0.build.closed_tasks()?.named(task.as_str()).is_some() {
            return Err(Refusal::new(format!(
                "co task show: {task} stays with its members"
            )));
        }
        self.0.pages(&self.0.settings.now()).page(&task)
    }
}

/// Answers [`OrderRoute`].
pub struct TellsOrders<G>(pub Arc<KeptPages<G>>);

impl<G: Send + Sync> Serves for TellsOrders<G> {
    type Route = OrderRoute;
    type Error = Refusal;

    fn serve(&self, which: Which) -> Result<Ordered, Refusal> {
        self.0.pages(&self.0.settings.now()).order(&which)
    }
}
