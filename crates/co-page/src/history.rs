//! `page.history`: what was done in one task: its merges and the owner's decisions, each with its time.

use std::collections::BTreeMap;
use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{At, Build, DecisionId, Line, PrState, PullRequestRef, Refusal, Repo, Screens, TaskId};
use co_ledger::Day;
use co_ledger::decisions::{Decision, Ledger};
use co_messages::members::KeptStaff;
use co_store::store::Store;
use co_store::task::Task;
use serde::{Deserialize, Serialize};

use crate::decisions::{Places, concerns};
use crate::place::{Number, Place};
use crate::reader::Reader;

/// `page.history`: what was done in a task, the newest first.
pub struct HistoryRoute;

impl HistoryRoute {
    /// The most entries in one answer.
    pub const MOST: usize = 50;
}

impl Route for HistoryRoute {
    const NAME: &'static str = "page.history";
    type Ask = Ask;
    type Answer = Past;
    const WRITES: bool = false;
}

/// Which part of which task's history is asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// The task.
    pub task: TaskId,
    /// The entry below which the answer starts; the newest without one.
    pub before: Option<Place>,
}

/// A part of a task's history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Past {
    /// Its entries, the newest first.
    pub entries: Vec<Done>,
    /// The `before` of the ask that goes on where this part ends; none at the first entry.
    pub next: Option<Place>,
    /// How many more entries this part has that the page may not show.
    pub hidden: usize,
}

/// One thing that was done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Done {
    /// Its key in the order.
    pub place: Place,
    /// Its day, in UTC.
    pub day: Day,
    /// Its moment; none where only the day was written down.
    pub at: Option<At>,
    /// What was done, its kind and fields beside the ones above.
    #[serde(flatten)]
    pub what: What,
}

/// What an entry holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum What {
    /// A pull request of the task was merged.
    Merged {
        /// The pull request.
        pr: PullRequestRef,
    },
    /// The owner decided something.
    Decided {
        /// Its id.
        id: DecisionId,
        /// The line it settles.
        text: Option<Line>,
        /// The decision that replaced it.
        replaced_by: Option<DecisionId>,
    },
}

/// One thing that was done, before anybody judged it.
enum Piece<'p> {
    Merged {
        pr: &'p PullRequestRef,
        at: At,
    },
    Decided {
        decision: &'p Decision,
        by: Option<&'p Decision>,
    },
}

/// The `page.history` route's handler.
pub struct TaskHistory {
    /// The store, for the decisions.
    pub store: Arc<Store>,
    /// The tasks and the members.
    pub staff: Arc<KeptStaff>,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
    /// The company's settings, for the repositories of a project.
    pub build: Build,
}

impl Serves for TaskHistory {
    type Route = HistoryRoute;
    type Error = Refusal;

    /// A part of the history. An entry with any text that names what the page never shows is in `hidden` alone, and a
    /// task the page never shows is refused in the words of one that does not exist.
    fn serve(&self, Ask { task, before }: Ask) -> Result<Past, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let projects = self.build.projects()?;
        let (known, places) = self.staff.read(|index, _| {
            let known = index.tasks().find(|known| known.id == task.as_str());
            let known = known.map(|known| (known.title.clone(), merges(known)));
            (known, Places::of(index, projects))
        })?;
        let (title, merges) = known.unzip();
        let repos = places.of_task(task.as_str()).unwrap_or_default();
        reader.may_show(HistoryRoute::NAME, &task, title.as_deref(), repos)?;

        let ledger = Ledger::of(&*self.store)?;
        let merges = merges.unwrap_or_default();
        let merged = merges.iter().map(|(pr, at)| {
            let place = Place::logged(*at, Number::PullRequest(pr.clone()));
            (place, Piece::Merged { pr, at: *at })
        });
        let history = ledger.history().into_iter();
        let decided = history
            .filter(|(decision, _)| concerns(decision, &task))
            .map(|(decision, by)| {
                let place = Place::new(decision.said.civil(), Number::Decision(decision.id));
                (place, Piece::Decided { decision, by })
            });
        let all: BTreeMap<Place, Piece<'_>> = merged.chain(decided).collect();

        let (part, next) = Place::part(all, before.as_ref(), HistoryRoute::MOST);
        let of = part.len();
        let judged = part.into_iter().filter_map(|(place, piece)| {
            let (at, what) = reader.done(&piece, &places, repos)?;
            Some(Done {
                day: place.day(),
                place,
                at,
                what,
            })
        });
        let entries: Vec<Done> = judged.collect();
        Ok(Past {
            hidden: of - entries.len(),
            entries,
            next,
        })
    }
}

/// Each pull request that `task` links and that merged, with when it did.
fn merges(task: &Task) -> Vec<(PullRequestRef, At)> {
    let settled = task.settled.values();
    let merged = settled.filter(|settled| settled.body.state == PrState::Merged);
    merged
        .filter_map(|settled| Some((settled.body.url.parse().ok()?, settled.at)))
        .collect()
}

impl Reader {
    /// `piece` of a task with the repositories `repos` as the page shows it, with its moment; none where it may not, and
    /// for a decision whose replacement it may not show: it would stand as one that holds.
    fn done(&self, piece: &Piece<'_>, places: &Places, repos: &[Repo]) -> Option<(Option<At>, What)> {
        match *piece {
            Piece::Merged { pr, at } => {
                let named = self.screen.names([pr.to_string().as_str()], repos);
                (!named).then(|| (Some(at), What::Merged { pr: pr.clone() }))
            }
            Piece::Decided { decision, by } => {
                let repos = self.repos_of(decision, places)?;
                if let Some(by) = by {
                    self.repos_of(by, places)?;
                }
                let what = What::Decided {
                    id: decision.id,
                    text: self.line(&decision.settles, &repos),
                    replaced_by: by.map(|by| by.id),
                };
                Some((decision.said.moment(), what))
            }
        }
    }
}
