//! `page.waits`: what waits on the owner as it stands now.

use std::{
    collections::{
        BTreeMap,
        HashMap,
    },
    ops::Not,
    sync::Arc,
};

use co_core::{
    At,
    Blocker,
    Build,
    Clock,
    DecisionId,
    MemberName,
    PullRequestRef,
    Refusal,
    Repo,
    TaskId,
    daemon::{
        Route,
        Serves,
    },
    details::{
        Details,
        His,
        Hold,
    },
};
use co_ledger::{
    Projects,
    decisions::{
        Decision,
        KeptLedger,
        RowName,
    },
};
use co_messages::{
    awaited::{
        Item,
        Link,
    },
    button::Mark,
    members::KeptStaff,
    messages::{
        record::Awaited,
        room::Room,
    },
    msg::buttons::{
        KeptButtons,
        Standing,
    },
    word::{
        Answered,
        Words,
    },
};
use co_shown::{
    Held,
    Line,
    Screens,
};
use co_store::task::{
    Recorded,
    Task,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    decisions::Places,
    link::{
        SizedPr,
        Sizes,
    },
    reader::{
        Links as _,
        Reader,
    },
};

pub mod button;
pub mod list;

use button::WaitingStand;
pub use list::WaitingList;

/// `page.waits`: the items of the owner's list and the open blockers to the owner.
pub struct WaitsRoute;

impl Route for WaitsRoute {
    const NAME: &'static str = "page.waits";
    type Ask = ();
    type Answer = OnOwner;
    const WRITES: bool = false;
}

/// What waits on the owner. An item or a blocker with a text the page may not show is in `hidden` alone, and nowhere once
/// the owner answered it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnOwner {
    /// The items of the owner's list, in the order added. One that is answered waits on the owner no more.
    pub items: Vec<WaitingItem>,
    /// The open blockers to the owner, task by task.
    pub blockers: Vec<WaitingBlocker>,
    /// The lists of buttons that were pressed, in their order: each until it ended and another one is pressed, or one of
    /// its items alone.
    pub lists: Vec<WaitingList>,
    /// How many more items, blockers and lists there are.
    pub hidden: usize,
    /// The items the owner put off, the next to come back first. None of them waits, so none is in `items` or `hidden`.
    pub later: Vec<PutOff>,
    /// How many more items are put off.
    pub later_hidden: usize,
    /// How many tasks have a log that cannot be read, whose blockers are in none of these.
    pub unread: usize,
}

/// An item of the owner's list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingItem {
    /// Its number.
    pub n: u32,
    /// The member that added it, or whose question it asks.
    pub by: Option<MemberName>,
    /// What the owner is asked to do.
    pub what: Line,
    /// What that member recommends.
    pub recommend: Line,
    /// What ends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
    /// The pull requests that it merges or asks about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requests: Vec<SizedPr>,
    /// When it was added.
    pub since: At,
    /// What the owner needs to decide on it; none on an item older than the details.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<WaitingDetails>,
    /// The mark of the item as it is now: an answer in words to one that was written anew carries another.
    pub mark: Mark,
    /// Where its button stands; none for an item without one.
    pub stand: Option<WaitingStand>,
    /// Whether GitHub has yet to tell of the button, which then stands without what GitHub adds.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub unread: bool,
    /// Which of its answers the owner gave; none while it is open, as it is again once a manager writes it anew.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered: Option<WaitingAnswer>,
    /// The last thing the owner wrote to it that is none of its answers, such as a question back: it leaves the item
    /// open. None once an answer follows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrote: Option<WaitingAnswer>,
    /// Whether it asks a question of a task, which the owner's first answer ends: nothing is left to change then.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub question: bool,
    /// The row of its task's plan that the question is about; none for the whole task, and where the page may not show the
    /// row's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<RowName>,
}

/// What the owner said to an item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingAnswer {
    /// When.
    pub at: At,
    /// The words; none where the page may not show them.
    pub words: Option<Line>,
}

/// An item that the owner put off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutOff {
    /// It.
    #[serde(flatten)]
    pub item: WaitingItem,
    /// When it comes back.
    pub until: At,
}

/// An open blocker to the owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingBlocker {
    /// Which it is.
    pub blocker: WaitingRef,
    /// The member that raised it.
    pub by: Option<MemberName>,
    /// What blocks.
    pub what: Line,
    /// The answer its asker recommends; none where it recommends none.
    pub recommend: Option<Line>,
    /// The pull requests that it asks about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requests: Vec<SizedPr>,
    /// When it was raised.
    pub since: At,
    /// What the owner needs to decide on it; none on a blocker older than the details.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<WaitingDetails>,
}

/// Which blocker: its id counts within its task alone.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct WaitingRef {
    /// The task it blocks.
    pub task: TaskId,
    /// Its id there, `B1`.
    pub id: Line,
}

/// All the owner needs to decide, as the page shows [`Details`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingDetails {
    /// The task it belongs to; none for one of the whole company.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    /// Where the task stands.
    pub step: Line,
    /// The situation.
    pub why: Line,
    /// What the owner does, one entry a click.
    pub act: Vec<Line>,
    /// Why it is advised.
    pub because: Line,
    /// The answers the owner can give.
    pub choices: Vec<WaitingChoice>,
    /// What it takes of the owner.
    pub takes: Line,
    /// Until when an answer helps; none on an item older than this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Line>,
    /// How it is taken back, or that it can't be.
    pub undo: Line,
    /// What stands still until the owner answers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<WaitingHold>,
    /// What makes it the owner's to decide; none where a manager put it to the owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub his: Option<Owned>,
}

/// What makes a question the owner's to decide.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Owned {
    /// Its topic.
    Topic(Line),
    /// Its act, for this reason.
    Act(Line),
    /// A decision that the page may show.
    Decision {
        /// Its number.
        id: DecisionId,
        /// What it keeps for the owner.
        keeps: Line,
    },
    /// A decision that names what the page never shows, or that nobody recorded.
    Earlier,
}

/// An answer the owner can give.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingChoice {
    /// The answer.
    pub say: Line,
    /// What follows it.
    pub then: Line,
    /// The decision it ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends: Option<Ended>,
}

/// A decision that an answer ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    /// One that the page may show.
    Decision {
        /// Its number.
        id: DecisionId,
        /// What it says.
        settles: Line,
        /// What it kept for the owner, which ends with it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keeps: Option<Line>,
    },
    /// One that names what the page never shows, or that nobody recorded.
    Earlier,
}

/// What stands still until the owner answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitingHold {
    /// A member.
    Member(MemberName),
    /// A row of a task's plan.
    Row {
        /// The task.
        task: TaskId,
        /// The row's name.
        row: Line,
    },
    /// Another item on the owner's list, by its number.
    Wait(u32),
}

/// The `page.waits` route's handler.
pub struct OwnerWaits {
    /// The decisions, one of which an answer may end.
    pub ledger: Arc<KeptLedger>,
    /// The mailroom that holds the owner's list.
    pub room: Arc<Room>,
    /// The owner's words, for the answers to the items.
    pub words: Arc<Words>,
    /// Where the items' buttons stand; none where this daemon takes no press.
    pub buttons: Option<Arc<KeptButtons>>,
    /// The tasks and the members.
    pub staff: Arc<KeptStaff>,
    /// Where each ask gets the judge of what it answers.
    pub screens: Arc<dyn Screens>,
    /// What tells which items put off are back.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// The build, for the repositories of the projects a decision holds for.
    pub build: Build,
    /// How much the items' requests change.
    pub sizes: Arc<dyn Sizes>,
}

/// The decisions that an answer ends, or that keep a question for the owner.
type Settled = BTreeMap<DecisionId, Decision>;

/// A decision of `Settled` with the repositories its names are judged by, as the decisions page judges them: none
/// where that page hides it, or the log of a task it names does not read.
pub(crate) struct Placed {
    decision: Decision,
    repos: Option<Vec<Repo>>,
}

impl Placed {
    /// The decision and the repositories its lines are judged by, where an item of `task` may name it: one that another
    /// task holds stays unnamed, and so does one that the decisions page hides.
    fn named_for(&self, task: Option<&TaskId>) -> Option<(&Decision, &[Repo])> {
        let Placed { decision, repos } = self;
        let mut tasks = [decision.task.as_deref(), decision.source.task()]
            .into_iter()
            .flatten();
        let own = tasks.all(|other| task.is_some_and(|task| task.as_str() == other));
        own.then_some((decision, repos.as_deref()?))
    }
}

/// The decisions of `Settled`, each placed.
type Named = BTreeMap<DecisionId, Placed>;

impl OwnerWaits {
    /// The decisions that a choice of `awaited` ends, or that keep one of them for the owner.
    fn ended(&self, awaited: &[Marked]) -> Result<Settled, Refusal> {
        let details = awaited
            .iter()
            .filter_map(|marked| marked.awaited.details.as_ref());
        let mut ids = details
            .flat_map(|details| {
                let keeps = match details.his {
                    Some(His::Decision(id)) => Some(id),
                    Some(His::Topic(_) | His::Act(_)) | None => None,
                };
                details
                    .choices
                    .iter()
                    .filter_map(|choice| choice.replaces)
                    .chain(keeps)
            })
            .peekable();
        // Few items name a decision, and only those read the ledger.
        if ids.peek().is_none() {
            return Ok(Settled::new());
        }
        let ledger = self.ledger.read()?.ledger;
        Ok(ids
            .filter_map(|id| Some((id, ledger.recorded(id)?.clone())))
            .collect())
    }
}

impl Serves for OwnerWaits {
    type Route = WaitsRoute;
    type Error = Refusal;

    /// The items and the blockers. One that names what the list holds is in `hidden` alone.
    fn serve(&self, (): ()) -> Result<OnOwner, Refusal> {
        let reader = Reader::of(&self.staff, &*self.screens)?;
        let now = self.clock.now();
        // Words that do not read answer nothing, so each item stands as open.
        let mut answers = self.words.answers().unwrap_or_default();
        let (awaited, mut off, pressed) = self.room.read(|mailroom| {
            for (n, answers) in &mut answers {
                let asked = mailroom.asked_at(*n);
                answers.retain(|answer| asked.is_some_and(|asked| asked <= answer.at));
            }
            let awaited: Vec<(Awaited, Item, Option<RowName>)> = mailroom
                .awaited_items()
                .map(|awaited| {
                    let about = mailroom.questions().about_item(awaited.n);
                    let row = about.and_then(|about| about.row.clone());
                    (awaited.clone(), mailroom.item(awaited), row)
                })
                .collect();
            let off = mailroom.items().filter(|item| !item.waits(now));
            let off: Vec<(At, u32)> =
                off.filter_map(|item| Some((item.until?, item.n))).collect();
            let pressed: Vec<_> = mailroom.lists().cloned().collect();
            (awaited, off, pressed)
        });
        off.sort();
        // Where this daemon takes no press, none of them runs.
        let pressed = if self.buttons.is_some() {
            pressed
        } else {
            Vec::new()
        };
        // Outside a read of the staff, as each looks into the mailroom.
        let awaited: Vec<Marked> = awaited
            .into_iter()
            .map(|(awaited, item, row)| {
                Marked::of(awaited, &item, row, self.buttons.as_deref(), &mut answers)
            })
            .collect::<Result<_, _>>()
            .map_err(|error| Refusal::new(format!("an item gives no mark: {error}")))?;
        let ended = self.ended(&awaited)?;
        // Without the projects no decision can be judged; each reads as an earlier one, and the list still stands.
        let projects = Projects::of(&self.build)
            .inspect_err(|error| tracing::warn!(%error, "co-page: the waiting list names no decision"))
            .ok();
        let numbered = |n: u32| awaited.iter().find(|marked| marked.awaited.n == n);
        self.staff.read(|index, _| {
            let places = projects.map(|projects| Places::of(index, projects));
            let ended: Named = ended
                .into_iter()
                .map(|(id, decision)| {
                    (
                        id,
                        Placed {
                            repos: places
                                .as_ref()
                                .and_then(|places| reader.repos_of(&decision, places)),
                            decision,
                        },
                    )
                })
                .collect();
            let read = |marked: &Marked| {
                let named = marked
                    .awaited
                    .details
                    .as_ref()
                    .and_then(|details| details.task.as_ref());
                let task = named.and_then(|id| index.task(id));
                // A bare `#7` may be a pull request of any repository where no task that reads says which.
                let repos = match task {
                    Some(task) => task.repos(),
                    None => index.tasks().flat_map(Task::repos).collect(),
                };
                reader.awaited(marked, repos, &ended, &*self.sizes)
            };
            let waiting = awaited
                .iter()
                .filter(|marked| off.iter().all(|(_, n)| *n != marked.awaited.n));
            // One that is answered and may not be shown is no more to count.
            let waiting = waiting.map(|marked| (marked, read(marked)));
            let waiting = waiting
                .filter(|(marked, item)| marked.answered.is_none() || item.is_ok());
            let (items, hidden_items) = shown(waiting.map(|(_, item)| item));
            let (later, later_hidden) = shown(off.iter().filter_map(|(until, n)| {
                let item = read(numbered(*n)?);
                Some(item.map(|item| PutOff {
                    item,
                    until: *until,
                }))
            }));
            let (blockers, hidden_blockers) = shown(
                index
                    .open()
                    .flat_map(|task| reader.to_owner(task, &*self.sizes)),
            );
            let lists = pressed.iter().map(|kept| {
                // Until GitHub is read, a stopped list says why it stopped.
                let now = |n: u32| numbered(n)?.stand.as_ref().filter(|now| now.told);
                reader.pressed(kept, |n| now(n).map(|now| &now.stand))
            });
            let (lists, hidden_lists) = shown(lists);
            OnOwner {
                items,
                blockers,
                lists,
                hidden: hidden_items + hidden_blockers + hidden_lists,
                later,
                later_hidden,
                unread: reader.unread(index).count(),
            }
        })
    }
}

/// An item of the owner's list with what an answer or a press needs.
struct Marked {
    awaited: Awaited,
    /// Whether it asks a question of a task.
    question: bool,
    /// The row that the question is about.
    row: Option<RowName>,
    mark: Mark,
    /// Where its button stands; none without one.
    stand: Option<Standing>,
    /// The owner's answer to the item as it is now.
    answered: Option<Answered>,
    /// What the owner wrote to it since that is no answer.
    wrote: Option<Answered>,
}

impl Marked {
    /// `awaited`, which reads as `item` and asks about `row`, with its answer of `answers`, each given since its item was last written.
    fn of(
        awaited: Awaited,
        item: &Item,
        row: Option<RowName>,
        buttons: Option<&KeptButtons>,
        answers: &mut HashMap<u32, Vec<Answered>>,
    ) -> Result<Marked, serde_json::Error> {
        let mark = item.mark()?;
        let (mut answered, mut wrote) = (None, None);
        let said = answers.remove(&awaited.n).unwrap_or_default();
        for said in said.into_iter().filter(|said| said.mark == mark) {
            if said.asks_back {
                wrote = Some(said);
            } else if item.offers(&said.text) {
                (answered, wrote) = (Some(said), None);
            } else {
                (answered, wrote) = (None, Some(said));
            }
        }
        Ok(Marked {
            question: item.question.is_some(),
            row,
            answered,
            wrote,
            mark,
            stand: buttons.and_then(|buttons| buttons.stand(item)),
            awaited,
        })
    }
}

/// Those of `records` the page shows, and how many it does not.
fn shown<T>(records: impl Iterator<Item = Result<T, Held>>) -> (Vec<T>, usize) {
    let mut shown = Vec::new();
    let mut hidden = 0;
    for record in records {
        match record {
            Ok(record) => shown.push(record),
            Err(_) => hidden += 1,
        }
    }
    (shown, hidden)
}

impl Reader {
    /// `text` as the page shows it.
    fn shows(&self, text: &str, repos: &[Repo]) -> Result<Line, Held> {
        Line::of(text, &self.screen, repos)
    }

    /// Held where `texts`, all those of one record, name what the page never shows.
    fn nameless<'t>(
        &self,
        texts: impl IntoIterator<Item = &'t str>,
        repos: &[Repo],
    ) -> Result<(), Held> {
        match self.screen.names(texts, repos) {
            true => Err(Held::Unnamed),
            false => Ok(()),
        }
    }

    /// Held where `item`, or one of the texts `more` beside it, names what the page never shows. What it links and what its
    /// button is about join `repos`.
    pub(crate) fn item(
        &self,
        item: &Awaited,
        more: &[&str],
        repos: &mut Vec<Repo>,
    ) -> Result<(), Held> {
        let by = self.member(&item.by);
        let link = item.ends();
        let linked = link.as_ref().map(Link::to_string);
        repos.extend(link.as_ref().map(|link| match link {
            Link::PullRequest(pr) => pr.repo.clone(),
            Link::Run(run) => run.repo.clone(),
        }));
        repos.extend(item.button.as_ref().map(|act| act.repo().clone()));
        let texts = [item.what.as_str(), item.recommend.as_str()]
            .into_iter()
            .chain(linked.as_deref())
            .chain(by.as_ref().map(MemberName::as_str))
            .chain(item.details.iter().flat_map(Details::texts))
            .chain(more.iter().copied());
        self.nameless(texts, repos)
    }

    /// `marked` as the page shows it. A bare `#7` is a pull request of one of `repos`, of what the item links or of what
    /// its button is about. Its requests come with what `sizes` knows of them.
    fn awaited(
        &self,
        marked: &Marked,
        mut repos: Vec<Repo>,
        ended: &Named,
        sizes: &dyn Sizes,
    ) -> Result<WaitingItem, Held> {
        let Marked {
            awaited: item,
            question,
            row,
            mark,
            stand,
            answered,
            wrote,
        } = marked;
        let said = |said: &Answered, repos: &[Repo]| WaitingAnswer {
            at: said.at,
            words: self.words(&said.text, repos),
        };
        let by = self.member(&item.by);
        let link = item.ends();
        let stands: Vec<&str> = stand.iter().flat_map(|now| now.stand.texts()).collect();
        self.item(item, &stands, &mut repos)?;
        let details = item
            .details
            .as_ref()
            .map(|details| self.details(details, &repos, ended));
        let button = stand.as_ref().zip(item.button.as_ref());
        Ok(WaitingItem {
            n: item.n,
            by,
            what: self.shows(&item.what, &repos)?,
            recommend: self.shows(item.recommend.as_str(), &repos)?,
            link,
            requests: self.sized(item.requests(), sizes),
            since: item.at,
            details: details.transpose()?,
            mark: mark.clone(),
            stand: button
                .map(|(now, act)| self.stand(&now.stand, act, &repos))
                .transpose()?,
            unread: button.is_some_and(|(now, _)| !now.told),
            answered: answered.as_ref().map(|answer| said(answer, &repos)),
            wrote: wrote.as_ref().map(|wrote| said(wrote, &repos)),
            question: *question,
            row: row.as_ref().and_then(|row| self.row_name(row, &repos)),
        })
    }

    /// Those of `requests` that the page may link, with what `sizes` knows of them.
    fn sized(&self, requests: Vec<PullRequestRef>, sizes: &dyn Sizes) -> Vec<SizedPr> {
        let shown = requests.into_iter().filter(|pr| self.may_link(pr));
        shown.map(|pr| SizedPr::of(pr, sizes)).collect()
    }

    /// The owner's `text` as the page shows it; none where it may not.
    fn words(&self, text: &str, repos: &[Repo]) -> Option<Line> {
        self.nameless([text], repos).ok()?;
        self.shows(text, repos).ok()
    }

    /// Each open blocker of `task` to the owner, its requests with what `sizes` knows of them.
    fn to_owner(
        &self,
        task: &Task,
        sizes: &dyn Sizes,
    ) -> Vec<Result<WaitingBlocker, Held>> {
        let Ok(id) = task.id.parse::<TaskId>() else {
            return Vec::new();
        };
        let repos = task.repos();
        task.owners_blockers()
            .map(|raised| self.blocker(&id, raised, &repos, sizes))
            .collect()
    }

    /// The blocker `raised` in `task`, which has `repos`.
    fn blocker(
        &self,
        task: &TaskId,
        raised: &Recorded<Blocker>,
        repos: &[Repo],
        sizes: &dyn Sizes,
    ) -> Result<WaitingBlocker, Held> {
        let body = &raised.body;
        let by = self.member(&raised.session);
        let texts = [task.as_str()]
            .into_iter()
            .chain(body.texts())
            .chain(by.as_ref().map(MemberName::as_str));
        self.nameless(texts, repos)?;
        let recommend =
            Some(body.recommend.as_str()).filter(|text| !text.trim().is_empty());
        let details = body
            .details
            .as_ref()
            .map(|details| self.details(details, repos, &Named::new()));
        Ok(WaitingBlocker {
            blocker: WaitingRef {
                task: task.clone(),
                id: self.shows(&body.id, repos)?,
            },
            by,
            what: self.shows(&body.what, repos)?,
            recommend: recommend.map(|text| self.shows(text, repos)).transpose()?,
            requests: self.sized(body.requests(), sizes),
            since: raised.at,
            details: details.transpose()?,
        })
    }

    /// The `decision` that an answer to an item of `task` ends, as the page shows it.
    fn ends(&self, placed: Option<&Placed>, task: Option<&TaskId>) -> Ended {
        let shown = |(decision, repos): (&Decision, &[Repo])| {
            Some(Ended::Decision {
                id: decision.id,
                settles: self.shows(&decision.settles, repos).ok()?,
                keeps: decision
                    .keeps
                    .as_deref()
                    .map(|keeps| self.shows(keeps, repos))
                    .transpose()
                    .ok()?,
            })
        };
        placed
            .and_then(|placed| placed.named_for(task))
            .and_then(shown)
            .unwrap_or(Ended::Earlier)
    }

    /// The `decision` that keeps an item of `task` for the owner, as the page shows it.
    fn keeps(&self, placed: Option<&Placed>, task: Option<&TaskId>) -> Owned {
        let shown = |(decision, repos): (&Decision, &[Repo])| {
            Some(Owned::Decision {
                id: decision.id,
                keeps: self.shows(decision.keeps.as_deref()?, repos).ok()?,
            })
        };
        placed
            .and_then(|placed| placed.named_for(task))
            .and_then(shown)
            .unwrap_or(Owned::Earlier)
    }

    /// `details` as the page shows them, with those of the decisions `ended` that they name.
    fn details(
        &self,
        details: &Details,
        repos: &[Repo],
        ended: &Named,
    ) -> Result<WaitingDetails, Held> {
        let line = |text: &str| self.shows(text, repos);
        let choices = details.choices.iter().map(|choice| {
            Ok(WaitingChoice {
                say: line(choice.say.as_str())?,
                then: line(&choice.then)?,
                ends: choice
                    .replaces
                    .map(|id| self.ends(ended.get(&id), details.task.as_ref())),
            })
        });
        let holds = details.holds.iter().map(|hold| {
            Ok(match hold {
                Hold::Member(name) => WaitingHold::Member(name.clone()),
                Hold::Row { task, row } => WaitingHold::Row {
                    task: task.clone(),
                    row: line(row)?,
                },
                Hold::Wait(n) => WaitingHold::Wait(*n),
            })
        });
        let his = details.his.as_ref().map(|his| {
            Ok(match his {
                His::Topic(topic) => Owned::Topic(line(topic)?),
                His::Act(why) => Owned::Act(line(why)?),
                His::Decision(id) => self.keeps(ended.get(id), details.task.as_ref()),
            })
        });
        Ok(WaitingDetails {
            task: details.task.clone(),
            step: line(&details.step)?,
            why: line(&details.why)?,
            act: details
                .act
                .iter()
                .map(|step| line(step))
                .collect::<Result<_, _>>()?,
            because: line(&details.because)?,
            choices: choices.collect::<Result<_, _>>()?,
            takes: line(&details.takes)?,
            by: details.by.as_deref().map(line).transpose()?,
            undo: line(&details.undo)?,
            holds: holds.collect::<Result<_, _>>()?,
            his: his.transpose()?,
        })
    }
}
