//! `page.history`: what was done in one task: its merges, the owner's decisions and what was asked of the owner, each
//! with its time.

use std::collections::BTreeMap;
use std::sync::Arc;

use co_core::daemon::{Route, Serves};
use co_core::{At, Build, DecisionId, PrState, PullRequestRef, Refusal, Repo, TaskId};
use co_ledger::decisions::{Decision, Ledger};
use co_ledger::{Day, Projects};
use co_messages::button::{Act, Shown};
use co_messages::members::KeptStaff;
use co_messages::messages::ended::{EndedBy, EndedItem};
use co_messages::messages::record::{Ending, RunEnding};
use co_messages::messages::room::Room;
use co_shown::{Line, Screens};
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
    /// Its moment, for a merge the one its log wrote it down at; none where only the day was written down.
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
    /// What the owner was asked to do is over.
    Asked {
        /// Its number on the owner's list.
        n: u32,
        /// What was asked.
        text: Option<Line>,
        /// How it ended.
        ended: Outcome,
    },
}

/// How what was asked of the owner ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum Outcome {
    /// Its pull request was merged.
    Merged,
    /// Its pull request was closed unmerged.
    Closed,
    /// It was approved.
    Approved,
    /// Its workflow run was rejected.
    Rejected,
    /// A manager took it off the list.
    Removed,
    /// The workflow it was about was started.
    Started,
    /// The release it was about was published.
    Published,
    /// Its workflow run ended.
    Ran {
        /// So, in GitHub's word.
        conclusion: Option<Line>,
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
    Asked(&'p EndedItem),
}

/// The `page.history` route's handler.
pub struct TaskHistory {
    /// The store, for the decisions.
    pub store: Arc<Store>,
    /// The mailroom, for what was asked of the owner.
    pub room: Arc<Room>,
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
        let projects = Projects::of(&self.build)?;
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
        let asked: Vec<EndedItem> = self
            .room
            .read(|mailroom| mailroom.ended_items(&task).cloned().collect());
        // The merge of the task's own pull request says it.
        let own = |ended: &&EndedItem| ended.merged().is_none_or(|by| merges.iter().all(|(pr, _)| pr != by));
        let asked = asked.iter().filter(own).map(|ended| {
            let place = Place::logged(ended.at, Number::Item(ended.item.n));
            (place, Piece::Asked(ended))
        });
        let all: BTreeMap<Place, Piece<'_>> = merged.chain(decided).chain(asked).collect();

        let part = Place::part(all, before.as_ref(), HistoryRoute::MOST, |place, piece| {
            let done = reader.done(&piece, &places, repos);
            Ok(done.map(|(at, what)| Done {
                place: place.clone(),
                day: place.day(),
                at,
                what,
            }))
        })?;
        Ok(Past {
            entries: part.entries,
            next: part.next,
            hidden: part.hidden,
        })
    }
}

/// Each pull request that `task` links and that merged, with when its log wrote that down.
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
            Piece::Asked(ended) => {
                let mut repos = repos.to_vec();
                // What its button did hides it here as it did on the list.
                let button = ended.item.button.clone().map(Shown::unread);
                let more: Vec<&str> = button.iter().flat_map(Shown::texts).chain(ended.conclusion()).collect();
                self.item(&ended.item, &more, &mut repos).ok()?;
                let what = What::Asked {
                    n: ended.item.n,
                    text: self.line(&ended.item.what, &repos),
                    ended: self.outcome(&ended.by, &repos),
                };
                Some((Some(ended.at), what))
            }
        }
    }

    fn outcome(&self, by: &EndedBy, repos: &[Repo]) -> Outcome {
        match by {
            EndedBy::Item(Ending::Merged(_)) | EndedBy::Press(Act::Merge { .. }) => Outcome::Merged,
            EndedBy::Item(Ending::Closed) => Outcome::Closed,
            EndedBy::Item(Ending::Approved(_))
            | EndedBy::Run(RunEnding::Approved(_))
            | EndedBy::Press(Act::Approve { .. } | Act::ApproveRun { .. }) => Outcome::Approved,
            EndedBy::Run(RunEnding::Rejected(_)) => Outcome::Rejected,
            EndedBy::Item(Ending::Removed(_)) => Outcome::Removed,
            EndedBy::Press(Act::StartWorkflow { .. } | Act::Rerun { .. }) => Outcome::Started,
            EndedBy::Press(Act::PublishRelease { .. }) => Outcome::Published,
            EndedBy::Run(RunEnding::Ended(how)) => Outcome::Ran {
                conclusion: self.line(how, repos),
            },
        }
    }
}
