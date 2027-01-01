//! `page.table`: all unfinished work as one table, each epic with its subtasks in the owner's order.

use std::{
    cmp::Reverse,
    collections::BTreeMap,
    sync::Arc,
};

use co_core::{
    At,
    Decision,
    MemberName,
    PullRequestRef,
    QuestionId,
    Refusal,
    Repo,
    RoleKey,
    TaskId,
    TimePart,
    WordId,
    daemon::{
        Route,
        Serves,
    },
};
use co_ledger::{
    Projects,
    decisions::RowName,
    reviews::{
        NeededReview,
        ReviewStands,
        TellsReviews,
    },
    stages::{
        self,
        LateAnswer,
        Stages,
        StagesRoute,
        Standing,
        StepsDone,
        TimeUsed,
    },
};
use co_messages::word::{
    Said,
    Word,
};
use co_shown::Line;
use co_store::{
    Need,
    Points,
    Row,
    Stage,
    What,
    order::{
        Base,
        Orders,
        Subtask,
    },
    raised::{
        self,
        RaisedId,
        TaskQuestions,
        TellsQuestions as _,
    },
    task::{
        Step,
        Task,
    },
};
use indexmap::IndexMap;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    decisions::Places,
    link::PrLink,
    reader::{
        Links as _,
        Reader,
    },
    seen::{
        Seen,
        Upto,
    },
    talk::{
        Judge,
        TaskTalk,
        pieces::{
            OwnWord,
            Piece,
        },
    },
    tasks::{
        Bases,
        lineup::Lineup,
    },
};

/// `page.table`: the open tasks with their open rows.
pub struct TableRoute;

impl Route for TableRoute {
    const NAME: &'static str = "page.table";
    type Ask = ();
    type Answer = Table;
    const WRITES: bool = false;
}

/// All unfinished work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    /// The open tasks, in the order of the board.
    pub epics: Vec<Epic>,
    /// How much work they are.
    pub sum: Sum,
    /// How many more rows there are that the page never shows.
    pub hidden: usize,
    /// Which orders their places are of.
    pub bases: Bases,
    /// When GitHub was last looked at for the stages; none while it is still being read.
    pub stages_at: Option<At>,
    /// Why some rows have no stage.
    pub stages_missing: Option<Line>,
    /// The tasks that are missing, as their logs cannot be read.
    pub unread_in: Vec<TaskId>,
}

/// An open task, where it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Epic {
    /// What it is.
    #[serde(flatten)]
    pub facts: EpicFacts,
    /// Its place on the board, counted from 1.
    pub place: Option<usize>,
    /// How much work it is.
    pub sum: Sum,
    /// Its unfinished rows, in their order.
    pub rows: Vec<TableRow>,
}

/// What an open task is, wherever it stands. A text the page may not show is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpicFacts {
    /// Its id.
    pub id: TaskId,
    /// Its title.
    pub title: Option<Line>,
    /// Whether it came after the board's order was written.
    pub new: bool,
    /// Which order of its rows their places are of.
    pub base: Base,
    /// The step it is at.
    pub step: Step,
    /// Since when the owner has it paused; none while it goes on.
    pub paused: Option<At>,
    /// The rows the owner cancelled and can take back, the last one first. They count in no sum.
    pub cancelled: Vec<CancelledRow>,
}

/// A row that the owner cancelled. A text the page may not show is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelledRow {
    /// Its key.
    pub key: Subtask,
    /// Its id.
    pub id: Line,
    /// Its name, as its label gives it.
    pub label: Option<Line>,
    /// How much work it was; none where its plan says not.
    pub points: Option<Points>,
    /// What it is in plain words; none where nobody wrote them.
    pub plain: Option<Plain>,
    /// When it was cancelled.
    pub at: At,
    /// The word that cancelled it, which an undo names.
    pub word: WordId,
}

/// How much work some rows are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sum {
    /// How many they are.
    pub rows: usize,
    /// Their points.
    pub points: u32,
    /// How many of them say no points.
    pub without_points: usize,
    /// How many are at each stage; one whose stage is not known is in none.
    pub stages: BTreeMap<Stage, usize>,
}

/// An unfinished row of a plan, where it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableRow {
    /// What it is.
    #[serde(flatten)]
    pub facts: RowFacts,
    /// Its place in its task, counted from 1.
    pub place: Option<usize>,
    /// Its place among the rows of all tasks, counted from 1: work is offered in this order.
    pub global: Option<usize>,
}

/// What an unfinished row is, wherever it stands. A text the page may not show is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowFacts {
    /// How the orders name it, `T-0001/Menu`.
    pub key: Subtask,
    /// Its id.
    pub id: Line,
    /// Its name, as its label gives it.
    pub label: Option<Line>,
    /// Whether it came after the order of its task was written.
    pub new: bool,
    /// Whether it was set to its place among the rows of all tasks, whatever the place of its task.
    pub set: bool,
    /// How much work it is; none where its plan says not.
    pub points: Option<Points>,
    /// The standing members that own it.
    pub owners: Vec<MemberName>,
    /// The role it is free for.
    pub free_for: Option<Line>,
    /// What it comes after.
    pub after: Vec<Line>,
    /// How far it is; none where GitHub never told of a request of it.
    pub stage: Option<Stage>,
    /// Whether that and what follows from it is what was last known, as GitHub has not told of its requests anew yet.
    pub last_known: bool,
    /// What comes next, and who does it. Where `waits` is some, a sentence that this list ends.
    pub next: Option<Line>,
    /// What it waits for, less what the page never shows; none where it waits for nothing that its plan names.
    pub waits: Option<Vec<Awaited>>,
    /// How many of its steps are done; none for a row without steps.
    pub steps: Option<StepsDone>,
    /// Its time, what that went to, and the wait since its last merge; none for one that nobody took or whose points give
    /// no time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<TimeUsed>,
    /// The newest answer in its talk to why its time ran out; none while there is none, or where the page may not show it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late: Option<LateLine>,
    /// When something of it last changed.
    pub moved: Option<At>,
    /// Its requests that are open or merged, the open ones first.
    pub requests: Vec<Requested>,
    /// What it is in plain words; none where nobody wrote them.
    pub plain: Option<Plain>,
    /// What was said at it.
    #[serde(flatten)]
    pub said: SaidAt,
}

/// One thing that a row waits for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Awaited {
    /// What it is.
    #[serde(flatten)]
    pub what: Awaits,
    /// Whether it never comes as things stand, so that the plan has to change.
    pub never: bool,
}

/// What a row waits for. A text the page may not show is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Awaits {
    /// Another row.
    Piece {
        /// Its key.
        key: Subtask,
        /// What it is in plain words, else its label; none for one that no open plan has.
        name: Option<Line>,
    },
    /// The merge of a request.
    Request(PrLink),
    /// The answer to a question.
    Question {
        /// The question.
        id: QuestionId,
        /// Its line.
        what: Option<Line>,
        /// Who answers it: a role, or the owner.
        to: Option<Line>,
    },
    /// A release.
    Release {
        /// Its repository.
        repo: Line,
        /// Its tag; none for a draft, which has none yet.
        tag: Option<Line>,
    },
    /// The end of a test run.
    Run {
        /// Its number.
        id: u64,
    },
}

/// How much was said at a row, by what the page may show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaidAt {
    /// The owner's comments.
    pub comments: usize,
    /// The answers to them that the owner has not read.
    pub unseen: usize,
}

/// A request of a row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requested {
    /// Its link.
    #[serde(flatten)]
    pub link: PrLink,
    /// How far it is.
    pub state: RequestState,
    /// The reviews that it needs, those that wait first; none where `co` calls nobody for it, or has not looked yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviews: Option<Vec<Review>>,
}

/// A review that a request needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    /// The roles, any of which gives it.
    pub group: Vec<Line>,
    /// How it stands.
    #[serde(flatten)]
    pub stands: Stands,
    /// What each reviewer answered last in it before that, oldest first.
    pub before: Vec<Answered>,
}

/// How a review stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stands", rename_all = "snake_case")]
pub enum Stands {
    /// It is in, and counts at the newest commit.
    Given(Answered),
    /// Somebody reads.
    Read {
        /// Who.
        by: Named,
        /// Since when.
        since: At,
    },
    /// Whoever of the role is free may take it.
    Free {
        /// Since when.
        since: At,
    },
    /// The work on the request is stopped.
    Stopped,
    /// It begins once the question about the design is answered.
    WaitsForDesign,
    /// Nobody can take it as things stand.
    NobodyCan,
}

/// A member, where the page may name them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Named {
    /// Their name.
    Known(MemberName),
    /// The page does not name them.
    Held,
}

/// A reviewer's answer on a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    /// Who.
    pub by: Named,
    /// Approve or changes.
    pub decision: Decision,
    /// When.
    pub at: At,
}

/// How far a request is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestState {
    /// Its author still writes it.
    Draft,
    /// It is open for its reviewers.
    Open,
    /// It merged.
    Merged,
}

/// A member's answer in a row's talk to why its time ran out, as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LateLine {
    /// The part of the time it is about.
    pub part: TimePart,
    /// What it says.
    pub text: Line,
    /// When it was written.
    pub at: At,
}

/// What a row is, for a reader who does not work on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plain {
    /// What it does.
    pub what: Line,
    /// What was wrong without it.
    pub why: Option<Line>,
    /// What it gives.
    pub gives: Option<Line>,
}

impl<'r> FromIterator<&'r TableRow> for Sum {
    fn from_iter<I: IntoIterator<Item = &'r TableRow>>(rows: I) -> Sum {
        let mut sum = Sum::default();
        for row in rows {
            sum.rows += 1;
            match row.facts.points {
                Some(points) => sum.points += u32::from(u8::from(points)),
                None => sum.without_points += 1,
            }
            if let Some(stage) = row.facts.stage {
                *sum.stages.entry(stage).or_default() += 1;
            }
        }
        sum
    }
}

/// The `page.table` route's handler, over the handler of the stages and the talk of each task.
pub struct WorkTable<S, A> {
    /// The talk, and with it the store, the staff and the questions a row may wait for.
    pub talk: Arc<TaskTalk<A>>,
    /// How far the owner read each talk.
    pub seen: Arc<Seen>,
    /// Who tells how far each row is.
    pub stages: Arc<S>,
    /// Who tells how the requests' reviews stand.
    pub reviews: Arc<dyn TellsReviews>,
}

impl<S, A> Serves for WorkTable<S, A>
where
    S: Serves<Route = StagesRoute, Error = Refusal>,
    A: Send + Sync,
{
    type Route = TableRoute;
    type Error = Refusal;

    /// The table. A task or a row that names what the page never shows is missing. Without the stages the rest stands.
    fn serve(&self, (): ()) -> Result<Table, Refusal> {
        let TaskTalk {
            store, staff, room, ..
        } = &*self.talk;
        let reader = Reader::of(staff, &*self.talk.screens)?;
        // The questions and the stages take locks of their own, so neither is asked while the staff is held.
        let ids = staff.read(|index, _| index.ids())?;
        let questions = room.of(&ids)?;
        let orders = Orders::of(&**store).map_err(Refusal::of)?;
        let projects = Projects::of(&self.talk.build)?;
        let (mut tasks, missing, places) = staff.read(|index, _| {
            let missing = reader
                .unread(index)
                .filter_map(|id| id.parse().ok())
                .collect();
            (index.shared(), missing, Places::of(index, projects))
        })?;
        tasks.sort_by(|one, other| orders.by_task(one, other));
        let lineup = Lineup::of(store, orders, &tasks, &questions)?;
        let (stages, untold) = match self.stages.serve(stages::Ask::default()) {
            Ok(stages) => (Some(stages), None),
            Err(refusal) => (None, Some(refusal.to_string())),
        };
        let reviews = self.reviews.reviews();
        let words = self.talk.words.all()?;
        let upto = self.seen.upto()?;
        let open = tasks.iter().filter(|task| task.open());
        let epics = open
            .filter_map(|task| {
                Open::of(
                    task,
                    Told {
                        reader: &reader,
                        lineup: &lineup,
                        stages: stages.as_ref(),
                        reviews: &reviews,
                        questions: &questions,
                        places: &places,
                    },
                )
            })
            .map(|open| Ok(open.epic(&self.said(&open, &words, &upto)?)))
            .collect::<Result<Vec<Epic>, Refusal>>()?;
        let untold = untold.or_else(|| stages.as_ref()?.failed.clone());
        let sum: Sum = epics.iter().flat_map(|epic| &epic.rows).collect();
        Ok(Table {
            hidden: lineup.open_rows().saturating_sub(sum.rows),
            sum,
            epics,
            bases: Bases {
                board: lineup.orders.tasks.base,
                global: lineup.orders.set.base,
            },
            stages_at: stages.and_then(|stages| stages.at),
            stages_missing: untold.and_then(|untold| reader.line(&untold, &[])),
            unread_in: missing,
        })
    }
}

impl<S, A> WorkTable<S, A> {
    /// What `words`, those of all tasks, and their answers say at each row of `open`, read up to `upto`.
    fn said(
        &self,
        open: &Open<'_>,
        words: &[Said],
        upto: &Upto,
    ) -> Result<BTreeMap<RowName, SaidAt>, Refusal> {
        let judge = Judge {
            reader: open.told.reader,
            staff: &[],
            places: open.told.places,
            repos: &open.repos,
            task: Some(&open.id),
        };
        let at_rows = words.iter().filter(|said| {
            let word = said.word.as_ref();
            word.is_some_and(|word| {
                word.at_row().is_some() && word.task() == Some(&open.id)
            })
        });
        let at_rows = at_rows.map(|said| OwnWord {
            said,
            row: said.word.as_ref().and_then(Word::at_row).cloned(),
        });
        let mut pieces: BTreeMap<_, _> = at_rows.map(Piece::said).collect();
        self.talk.add_answers(&mut pieces)?;
        let mut rows: BTreeMap<RowName, SaidAt> = BTreeMap::new();
        for (place, piece) in &pieces {
            let Some(row) = piece.row() else { continue };
            let said = rows.entry(row.clone()).or_default();
            said.comments +=
                usize::from(piece.word().is_some_and(|word| judge.word(word).is_some()));
            said.unseen += usize::from(
                upto.leaves(&open.id, place, piece) && judge.mail(piece).is_some(),
            );
        }
        Ok(rows)
    }
}

/// What the rows of the open tasks are read from.
#[derive(Clone, Copy)]
struct Told<'t> {
    reader: &'t Reader,
    lineup: &'t Lineup,
    /// None where nobody tells them.
    stages: Option<&'t Stages>,
    reviews: &'t BTreeMap<PullRequestRef, Vec<NeededReview>>,
    questions: &'t TaskQuestions,
    places: &'t Places,
}

/// An open task that the page shows, with what its rows are read from.
struct Open<'t> {
    task: &'t Task,
    id: TaskId,
    /// The repositories a bare `#7` in its texts may mean.
    repos: Vec<Repo>,
    told: Told<'t>,
}

impl<'t> Open<'t> {
    /// That of `task`; none where the page never shows it.
    fn of(task: &'t Task, told: Told<'t>) -> Option<Open<'t>> {
        let repos = task.repos();
        let names = told
            .reader
            .screen
            .names([task.id.as_str(), &task.title], &repos);
        Some(Open {
            id: task.id.parse().ok().filter(|_| !names)?,
            task,
            repos,
            told,
        })
    }

    /// `text` as the page shows it.
    fn line(&self, text: &str) -> Option<Line> {
        self.told.reader.line(text, &self.repos)
    }

    /// The task with its unfinished rows, in their order, and what was `said` at each.
    fn epic(&self, said: &BTreeMap<RowName, SaidAt>) -> Epic {
        let mut rows: Vec<TableRow> = Vec::new();
        let plan = self.told.lineup.now.rows(&self.task.id);
        for row in plan.iter().filter(|row| row.open()) {
            // The orders name the first of two rows of one word alone.
            if rows.iter().all(|other| other.facts.key.row != row.id()) {
                rows.extend(self.row(row, said));
            }
        }
        rows.sort_by_key(|row| row.place);
        let dropped = plan.iter().filter(|row| row.dropped());
        let mut cancelled: Vec<CancelledRow> =
            dropped.filter_map(|row| self.cancelled(row)).collect();
        cancelled.sort_by_key(|row| Reverse(row.word));
        let spot = self.told.lineup.task(&self.id);
        Epic {
            facts: EpicFacts {
                id: self.id.clone(),
                title: self.line(&self.task.title),
                new: spot.is_some_and(|spot| spot.new),
                base: self.told.lineup.base(&self.id),
                step: self.task.step(),
                paused: self.task.paused.map(|pause| pause.since),
                cancelled,
            },
            place: spot.map(|spot| spot.place),
            sum: rows.iter().collect(),
            rows,
        }
    }

    /// A dropped row that the owner cancelled; none for one that somebody else dropped, and where the page never shows it.
    fn cancelled(&self, row: &Row) -> Option<CancelledRow> {
        let by = self.task.cancelled.get(row.id())?;
        if self
            .told
            .reader
            .screen
            .names([self.id.as_str(), &row.line], &self.repos)
        {
            return None;
        }
        let label = self.told.reader.label(row, &self.repos);
        Some(CancelledRow {
            key: self.key(row),
            id: self.line(row.id())?,
            label: label.and_then(|label| self.line(&label.name)),
            points: row.points,
            plain: row.plain.as_ref().and_then(|plain| self.plain(plain)),
            at: by.at,
            word: by.word,
        })
    }

    /// How the orders name `row`.
    fn key(&self, row: &Row) -> Subtask {
        Subtask {
            task: self.id.clone(),
            row: row.id().to_owned(),
        }
    }

    /// One row; none where the page never shows it.
    fn row(&self, row: &Row, said: &BTreeMap<RowName, SaidAt>) -> Option<TableRow> {
        if self
            .told
            .reader
            .screen
            .names([self.id.as_str(), &row.line], &self.repos)
        {
            return None;
        }
        let key = self.key(row);
        let spot = self.told.lineup.row(&key);
        let label = self.told.reader.label(row, &self.repos);
        let shown = self.told.stages.and_then(|stages| stages.shown(&key));
        let standing = shown.map(|shown| shown.standing);
        let words = standing.and_then(|standing| standing.for_owner.as_ref());
        let place = spot.map(|spot| spot.place);
        let global = self.told.lineup.global(&key);
        let facts = RowFacts {
            id: self.line(row.id())?,
            label: label.and_then(|label| self.line(&label.name)),
            new: spot.is_some_and(|spot| spot.new),
            set: self.told.lineup.orders.set.holds(&key),
            points: row.points,
            owners: self.told.reader.owners(row),
            free_for: row.free_for().and_then(|role| self.line(role)),
            after: row
                .needs
                .iter()
                .filter_map(|need| self.line(&need.text))
                .collect(),
            stage: standing.map(|standing| standing.stage),
            last_known: shown.is_some_and(|shown| shown.last_known),
            next: standing.and_then(|standing| {
                self.line(words.map_or(&standing.next, |words| &words.says))
            }),
            waits: words.filter(|words| words.lists).map(|_| self.awaited(row)),
            steps: standing.and_then(|standing| standing.steps),
            time: standing.and_then(|standing| standing.time),
            late: standing
                .and_then(|standing| standing.late.as_ref())
                .and_then(|late| self.late(late)),
            moved: standing.and_then(|standing| standing.moved),
            requests: standing.map_or_else(Vec::new, |standing| self.requests(standing)),
            plain: row.plain.as_ref().and_then(|plain| self.plain(plain)),
            said: row
                .id()
                .parse()
                .ok()
                .and_then(|name: RowName| said.get(&name).copied())
                .unwrap_or_default(),
            key,
        };
        Some(TableRow {
            facts,
            place,
            global,
        })
    }

    /// What `row` waits for, less what the page never shows.
    fn awaited(&self, row: &Row) -> Vec<Awaited> {
        let needed = self.told.lineup.now.awaited(&self.id, row);
        let shown = needed.iter().filter_map(|one| {
            Some(Awaited {
                what: self.awaits(&one.need)?,
                never: one.stands.never(),
            })
        });
        shown.collect()
    }

    /// `need` of a row that the page shows, as it shows it; none for another row that it never does. A request that it
    /// never names stands in no row that it shows.
    fn awaits(&self, need: &Need) -> Option<Awaits> {
        let Told {
            reader,
            lineup,
            questions,
            places,
            ..
        } = self.told;
        Some(match &need.what {
            What::Row { task, id } => {
                let task = task.as_ref().unwrap_or(&self.id);
                let repos = places.of_task(task.as_str()).unwrap_or_default();
                let row = lineup
                    .now
                    .rows(task.as_str())
                    .iter()
                    .find(|row| row.id() == id);
                let line = row.map_or(id.as_str(), |row| &row.line);
                if reader.screen.names([task.as_str(), line], repos) {
                    return None;
                }
                let plain = |row: &Row| reader.line(&row.plain.as_ref()?.what, repos);
                let label =
                    |row: &Row| reader.line(&reader.label(row, repos)?.name, repos);
                Awaits::Piece {
                    key: Subtask {
                        task: task.clone(),
                        row: id.clone(),
                    },
                    name: row.and_then(|row| plain(row).or_else(|| label(row))),
                }
            }
            What::Request(pr) => Awaits::Request(pr.clone().into()),
            What::Question { id, .. } => {
                let raised = questions.all().find(
                    |raised| matches!(&raised.id, RaisedId::Question(one) if one == id),
                );
                let what = raised.and_then(|raised| match &raised.stands {
                    raised::Stands::Open { what, beside, .. } => {
                        let hidden = reader
                            .screen
                            .names(beside.iter().map(String::as_str), &self.repos);
                        self.line(what).filter(|_| !hidden)
                    }
                    raised::Stands::Ended(_) => None,
                });
                Awaits::Question {
                    id: *id,
                    to: raised
                        .filter(|_| what.is_some())
                        .and_then(|raised| self.line(&raised.to)),
                    what,
                }
            }
            What::Release(release) => Awaits::Release {
                repo: self.line(&release.repo.to_string())?,
                tag: Some(self.line(&release.tag)?),
            },
            What::Draft(repo) => Awaits::Release {
                repo: self.line(&repo.to_string())?,
                tag: None,
            },
            What::Run(id) => Awaits::Run { id: *id },
        })
    }

    /// The requests of the row that stands as `standing`, less those the page never names.
    fn requests(&self, standing: &Standing) -> Vec<Requested> {
        let requests = standing.requests.iter();
        let shown = requests.filter(|pr| {
            !self
                .told
                .reader
                .screen
                .names([pr.to_string().as_str()], &[])
        });
        let requested = shown.map(|pr| {
            let state = match standing.drafts.contains(pr) {
                true => RequestState::Draft,
                false if self.task.merged(pr) => RequestState::Merged,
                false => RequestState::Open,
            };
            let reviews = match state {
                RequestState::Merged => None,
                RequestState::Draft | RequestState::Open => self.reviews(pr),
            };
            Requested {
                link: pr.clone().into(),
                state,
                reviews,
            }
        });
        requested.collect()
    }

    /// The reviews that `pr` needs, those that wait first, each with what was answered in it before.
    fn reviews(&self, pr: &PullRequestRef) -> Option<Vec<Review>> {
        let told = self.told.reviews.get(pr)?;
        let author = self.task.self_reviewer(pr);
        let thread = self.task.thread(&pr.into());
        let mut last: IndexMap<(&str, &RoleKey), (Decision, At)> = IndexMap::new();
        for entry in &thread {
            let voice = self.task.voice(entry);
            if let Some(verdict) = entry.counted().filter(|_| !voice.is_authors(author)) {
                let seat = (voice.member, &verdict.role);
                last.shift_remove(&seat);
                last.insert(seat, (verdict.decision, entry.event.at));
            }
        }
        let named = |session: &str| {
            let member = self.told.reader.named(session);
            member.map_or(Named::Held, Named::Known)
        };
        let reviews = told.iter().filter_map(|told| {
            let answers = || {
                let of_it = last.iter().filter(|((_, role), _)| role.meets(&told.group));
                of_it.map(|(&(member, _), &(decision, at))| (member, decision, at))
            };
            let answered = |(member, decision, at): (&str, Decision, At)| Answered {
                by: named(member),
                decision,
                at,
            };
            let stands = match &told.stands {
                ReviewStands::Given { by, decision, at } => {
                    Stands::Given(answered((by, *decision, *at)))
                }
                // The store has a verdict at once, and who calls the reviewers at its next look.
                ReviewStands::Read { by, since } => {
                    match answers().find(|(member, _, at)| member == by && at >= since) {
                        Some(given) => Stands::Given(answered(given)),
                        None => Stands::Read {
                            by: named(by),
                            since: *since,
                        },
                    }
                }
                ReviewStands::Free { since } => Stands::Free { since: *since },
                ReviewStands::Stopped => Stands::Stopped,
                ReviewStands::WaitsForDesign => Stands::WaitsForDesign,
                ReviewStands::NobodyCan => Stands::NobodyCan,
            };
            let before = answers().map(answered);
            let before = before.filter(|one| stands != Stands::Given(one.clone()));
            Some(Review {
                group: told
                    .group
                    .iter()
                    .map(|role| self.line(role))
                    .collect::<Option<_>>()?,
                before: before.collect(),
                stands,
            })
        });
        Some(reviews.collect())
    }

    /// `late` as the page shows it; none where its text may not be shown.
    fn late(&self, late: &LateAnswer) -> Option<LateLine> {
        Some(LateLine {
            part: late.part,
            text: self.line(&late.text)?,
            at: late.at,
        })
    }

    fn plain(&self, plain: &co_store::Plain) -> Option<Plain> {
        let line = |text: &Option<String>| text.as_ref().and_then(|text| self.line(text));
        Some(Plain {
            what: self.line(&plain.what)?,
            why: line(&plain.why),
            gives: line(&plain.gives),
        })
    }
}
