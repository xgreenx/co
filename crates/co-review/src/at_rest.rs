//! What a member that comes to rest left with nobody: a row it began that nothing moves on.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    fmt,
};

use co_core::{
    At,
    TaskId,
    daemon::Route,
};
use co_messages::messages::{
    mailroom::OpenAsk,
    record::MessageId,
};
use co_store::{
    Label,
    exchanges::Exchanges,
    order::Subtask,
    roster::{
        InHand,
        Member,
        Roster,
    },
    task::Tasks as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    allowance::InWork,
    company::{
        Company,
        CompanyError,
    },
    free::FreeRow,
    fresh::FreshStart,
    last_row::Board,
};

/// So long nothing already said to a member is said again: what held its row may be another thing by then.
const SAID: SignedDuration = SignedDuration::from_hours(1);

/// `turn.rest`: what the caller, whose turn ends, left with nobody; none where there is nothing to say.
pub struct RestRoute;

impl Route for RestRoute {
    const NAME: &'static str = "turn.rest";
    type Ask = ();
    type Answer = Option<GivenRest>;
}

/// What a member left with nobody, on its way to that member.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GivenRest {
    /// The member's session.
    pub member: String,
    /// The rows it names, each behind the id of its task.
    pub rows: BTreeSet<(String, String)>,
    /// The lines the member reads.
    pub line: String,
}

/// What each member heard of what it left, by its session.
#[derive(Debug, Default)]
pub struct Heard(HashMap<String, Said>);

/// When one member heard of each row.
#[derive(Debug, Default)]
struct Said {
    rows: HashMap<(String, String), Timestamp>,
}

impl Heard {
    /// What of `rest` is new to `member` at `now`: a row again only after [`SAID`].
    pub fn new_to(&self, member: &Member, rest: AtRest, now: Timestamp) -> AtRest {
        let Some(said) = self.0.get(&member.session) else {
            return rest;
        };
        let AtRest {
            mut rows,
            elsewhere,
        } = rest;
        rows.retain(|one| {
            let at = said.rows.get(&(one.task.clone(), one.row.id().to_owned()));
            at.is_none_or(|at| now.duration_since(*at) >= SAID)
        });
        AtRest { rows, elsewhere }
    }

    /// Its member has `given`, since `now`.
    pub fn reached(&mut self, given: GivenRest, now: Timestamp) {
        let said = self.0.entry(given.member).or_default();
        said.rows.retain(|_, at| now.duration_since(*at) < SAID);
        said.rows
            .extend(given.rows.into_iter().map(|row| (row, now)));
    }
}

/// What a member that comes to rest left with nobody.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AtRest {
    /// The rows it began that nothing moves on.
    pub rows: Vec<FreeRow>,
    /// Those of them that go on in another conversation than its chat runs: [`Company::elsewhere`].
    pub elsewhere: BTreeSet<Subtask>,
}

impl AtRest {
    /// Whether it left nothing.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// It for `member`; none where it left nothing.
    pub fn given(&self, member: &Member) -> Option<GivenRest> {
        let row = |one: &FreeRow| (one.task.clone(), one.row.id().to_owned());
        (!self.is_empty()).then(|| GivenRest {
            member: member.session.clone(),
            rows: self.rows.iter().map(row).collect(),
            line: self.to_string(),
        })
    }
}

impl fmt::Display for AtRest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for FreeRow { task, row, .. } in &self.rows {
            let label = Label::from(row.label.as_str());
            let is_it = |elsewhere: &Subtask| {
                elsewhere.task.as_str() == task && elsewhere.row == row.id()
            };
            let go_on = match self.elsewhere.iter().find(|elsewhere| is_it(elsewhere)) {
                Some(elsewhere) => GoesBack(elsewhere).to_string(),
                None => "Go on with it".to_owned(),
            };
            writeln!(
                f,
                "{task} {}, which you took, has no open request, no run and nothing it waits for: {}. {go_on}, or \
                 say what holds it: send that with `--ask`, or let the row go with `co leave {task}/{id} \"<question>\"`. If \
                 you can't get to it, give it back: `co leave {task}/{id} --back \"<why>\"`.",
                row.id(),
                label.name,
                id = row.id()
            )?;
        }
        f.write_str("If neither fits, or a command of yours still works on it, end your turn: it ends then.")
    }
}

/// How a member goes on with a row of its own whose conversation its chat does not run.
pub(crate) struct GoesBack<'a>(pub(crate) &'a Subtask);

impl fmt::Display for GoesBack<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Subtask { task, row } = self.0;
        write!(
            f,
            "Do nothing for it here: `co take {task} {row}` goes on with it in its own conversation and ends your turn"
        )
    }
}

/// `turn.moves`: what moves the caller's rows on beside its own work, as a take counts them.
pub struct MovesRoute;

impl Route for MovesRoute {
    const NAME: &'static str = "turn.moves";
    type Ask = ();
    type Answer = Moves;
    const WRITES: bool = false;
}

/// What moves a member's rows on beside its own work, so none of them is its to start.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moves {
    /// What its runs that wait or go on are for: a task, and one row of it where they name one. They excuse a row from a
    /// reminder and free nobody.
    #[serde(default)]
    pub runs: BTreeSet<(TaskId, Option<String>)>,
    /// The open questions it asked.
    #[serde(default)]
    pub questions: BTreeSet<OpenQuestion>,
    /// Its asks that somebody owes it an answer to.
    pub asks: BTreeSet<OpenAsk>,
}

/// A question that a member asked and nobody ended.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct OpenQuestion {
    /// The task it is for.
    pub task: TaskId,
    /// The row of it, where it names one.
    pub row: Option<String>,
    /// When it was asked.
    pub at: At,
}

/// What moves one row on beside its member's own work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Moved {
    /// The answer to this ask, which is about the row.
    Answer(MessageId),
    /// A question for it.
    Question,
    /// Perhaps the answer to this ask, which tells no row. It excuses the row from a reminder, and lets its member take no
    /// other.
    PerhapsAnswer(MessageId),
    /// Perhaps a question for its task, which names none of the rows that the member holds there. It excuses the row as far
    /// as such an ask does.
    PerhapsQuestion,
    /// A run, for it or for its task. Its member stays with the row.
    Run,
}

impl Moved {
    /// Whether it is known to be for the row, so that its member may take another one.
    fn is_known(self) -> bool {
        match self {
            Moved::Answer(_) | Moved::Question => true,
            Moved::PerhapsAnswer(_) | Moved::PerhapsQuestion | Moved::Run => false,
        }
    }
}

impl fmt::Display for Moved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Moved::Answer(id) | Moved::PerhapsAnswer(id) => {
                write!(f, "the answer to {id}")
            }
            Moved::Question | Moved::PerhapsQuestion => {
                f.write_str("a question of yours")
            }
            Moved::Run => f.write_str("a run"),
        }
    }
}

/// `turn.each_moves`: what moves the rows of each standing member on beside its own work.
pub struct EachMovesRoute;

impl Route for EachMovesRoute {
    const NAME: &'static str = "turn.each_moves";
    type Ask = ();
    type Answer = EachMoves;
    const WRITES: bool = false;
}

/// What moves the rows of the members on, by session.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EachMoves(pub BTreeMap<String, Moves>);

impl EachMoves {
    /// That of `member`; nothing where none is told.
    pub fn of(&self, member: &Member) -> Moves {
        self.0.get(&member.session).cloned().unwrap_or_default()
    }
}

impl Moves {
    /// What moves on `one`, which its member took at `taken`, none for a row nobody took: whoever owes the member an
    /// answer to an ask since then does. What names its task alone is for the rows that the member holds there, `held` of
    /// them, and is known to be for it where it is the only one; where it holds none, perhaps for each that is meant for it.
    fn on(&self, one: &FreeRow, (taken, held): (Option<At>, usize)) -> Option<Moved> {
        let row = one.row.id();
        let is = |task: &TaskId, of: &str| task.as_str() == one.task && of == row;
        let since = |ask: &&OpenAsk| taken.is_some_and(|taken| taken <= ask.at);
        let about = |ask: &&OpenAsk| {
            let about = ask.about.as_ref();
            about.is_some_and(|about| is(&about.task, &about.row))
        };
        let asks = || self.asks.iter().filter(since);
        let works = |task: &TaskId, of: &Option<String>| match of {
            Some(of) => is(task, of),
            None => taken.is_some() && held == 1 && is(task, row),
        };
        let perhaps = |task: &TaskId, of: &Option<String>| {
            (taken.is_some() || held == 0) && of.is_none() && is(task, row)
        };
        if self.runs.iter().any(|(task, of)| works(task, of)) {
            return Some(Moved::Run);
        }
        let waits = asks()
            .filter(about)
            .map(|ask| (ask.at, Moved::Answer(ask.id)));
        let questions = self
            .questions
            .iter()
            .filter(|one| works(&one.task, &one.row));
        let waits = waits.chain(questions.map(|one| (one.at, Moved::Question)));
        if let Some((_, moved)) = waits.min_by_key(|(at, _)| *at) {
            return Some(moved);
        }
        if let Some(ask) = asks().find(|ask| ask.about.is_none()) {
            return Some(Moved::PerhapsAnswer(ask.id));
        }
        if self
            .questions
            .iter()
            .any(|one| perhaps(&one.task, &one.row))
        {
            return Some(Moved::PerhapsQuestion);
        }
        let runs = self.runs.iter().any(|(task, of)| perhaps(task, of));
        runs.then_some(Moved::Run)
    }
}

impl Board<'_> {
    /// What of `moves` goes on with `one` beside the work of its `member`; none where the member does itself.
    pub(crate) fn moved(
        &self,
        one: &FreeRow,
        member: &Member,
        moves: &Moves,
    ) -> Option<Moved> {
        let take = self.take(one).filter(|take| take.name == member.name);
        let held = self.held(member).into_iter();
        let there = held.filter(|row| row.task.as_str() == one.task).count();
        let taken = (take.map(|take| take.at), there);
        moves.on(one, taken)
    }

    /// What `member` has in work, without the rows that `moves` goes on with.
    pub(crate) fn in_hand(&self, member: &Member, moves: &Moves) -> InWork {
        let mut work = self.now(member).in_work();
        work.rows
            .retain(|one| !self.goes_on_alone(one, member, moves));
        work
    }

    /// Whether `moves` is known to go on with `one`, so that its `member` may take another row.
    pub(crate) fn goes_on_alone(
        &self,
        one: &FreeRow,
        member: &Member,
        moves: &Moves,
    ) -> bool {
        self.moved(one, member, moves).is_some_and(Moved::is_known)
    }

    /// What `member`, refused a row for `work`, reads of what may be about one of those and tells no row; empty without any.
    pub(crate) fn unnamed(
        &self,
        work: &InWork,
        member: &Member,
        moves: &Moves,
    ) -> String {
        let mut each = work.rows.iter().filter_map(|one| {
            let (task, row) = (&one.task, one.row.id());
            match self.moved(one, member, moves)? {
                Moved::PerhapsAnswer(id) => Some(format!(
                    " {id} waits for an answer and tells no row: if {task} {row} waits for it, send it again with \
                     `--row {task}/{row}`."
                )),
                Moved::PerhapsQuestion => Some(format!(
                    " A question of yours for {task} names no row: one that names {row} says what it waits for."
                )),
                Moved::Answer(_) | Moved::Question | Moved::Run => None,
            }
        });
        each.next().unwrap_or_default()
    }
}

impl Company<'_> {
    /// The sessions of those of `roster` with a row of their own that they can work on now, or an open pull request.
    pub fn with_rows(&self, roster: &Roster) -> Result<BTreeSet<String>, CompanyError> {
        let board = self.board(roster)?;
        let members = roster.members().iter();
        let busy = members.filter(|member| {
            let now = board.now(member);
            now.has_request() || now.to_start().next().is_some()
        });
        Ok(busy.map(|member| member.session.clone()).collect())
    }

    /// The sessions of those of `roster` with no row that they can go on with now, and none that they stay with. A row that waits
    /// for others is none.
    pub fn with_nothing_in_hand(
        &self,
        roster: &Roster,
    ) -> Result<BTreeSet<String>, CompanyError> {
        let board = self.board(roster)?;
        let moves = self.moves.moves();
        let idle = roster
            .members()
            .iter()
            .filter(|member| board.in_hand(member, &moves.of(member)).rows.is_empty());
        Ok(idle.map(|member| member.session.clone()).collect())
    }

    /// What the plans and the requests say that each member of `roster` has in hand, by its session, and what a plan means
    /// for it.
    pub fn in_hand(
        &self,
        roster: &Roster,
    ) -> Result<BTreeMap<String, InHand>, CompanyError> {
        let board = self.board(roster)?;
        let members = roster.members().iter().map(|member| {
            let now = board.now(member);
            let mut hand = InHand {
                request: now.has_request(),
                ..InHand::default()
            };
            for row in now.remembered() {
                let took = board.take(row).is_some_and(|take| take.name == member.name);
                let one = row.subtask()?;
                match took {
                    true => hand.rows.push(one),
                    false => hand.meant.push(one),
                }
            }
            Ok((member.session.clone(), hand))
        });
        members.collect()
    }

    /// Those of `rows`, which `member` took, that its chat runs another conversation than theirs beside, each with the one that the
    /// chat leaves for it: another take of the row brings its own back, or begins it. A row is at home with those it was taken with.
    pub fn elsewhere(
        &self,
        (member, roster): (&Member, &Roster),
        rows: impl IntoIterator<Item = Subtask>,
    ) -> Result<BTreeMap<Subtask, String>, CompanyError> {
        let exchanges = Exchanges::of(self.build)?;
        let fresh = FreshStart {
            roster,
            exchanges: exchanges.as_ref(),
        };
        if !fresh.is_exchanged(member) {
            return Ok(BTreeMap::new());
        }
        let mut strange = Vec::new();
        for row in rows {
            let task = self.store.shared(row.task.as_str())?;
            let piece = task.piece_of(&row.row).into_iter().map(|one| Subtask {
                task: row.task.clone(),
                row: one.to_owned(),
            });
            if fresh.is_strange_to(member, &piece.collect()) {
                strange.push(row);
            }
        }
        // Only then the logs of all tasks matter.
        if strange.is_empty() {
            return Ok(BTreeMap::new());
        }
        let session = &member.session;
        let tasks = self.store.tasks()?.tasks;
        let store = self.store.as_ref();
        // One that leaves its conversation for another row goes there first.
        if fresh.next(store, &tasks, session)?.is_some() {
            return Ok(BTreeMap::new());
        }
        let worked = fresh.worked_in(&tasks, Some(session)).remove(session);
        let worked = worked.unwrap_or_default();
        let elsewhere = strange.into_iter().filter_map(|row| {
            let left = fresh.goes_back((member, &worked), &row)?;
            Some((row, left))
        });
        Ok(elsewhere.collect())
    }

    /// The rows `member` took that it can work on now and that nothing moves on: none with an open request or a wait, and
    /// none that one of `moves` is for. One put to rest has none: its rows wait until its rest ends.
    pub fn standing_still(
        &self,
        member: &Member,
        roster: &Roster,
        moves: &Moves,
    ) -> Result<Vec<FreeRow>, CompanyError> {
        if roster.rest_of(&member.name).is_some() {
            return Ok(Vec::new());
        }
        let board = self.board(roster)?;
        let mut rows = board.to_start(&board.now(member));
        rows.retain(|begun| {
            if board.has_open_request(begun) {
                return false;
            }
            let take = board.take(begun);
            take.is_some_and(|take| take.name == member.name)
                && board.moved(begun, member, moves).is_none()
        });
        Ok(rows)
    }

    /// What `member` left with nobody: `rows`, which stand still.
    pub fn left_by(
        &self,
        member: &Member,
        roster: &Roster,
        rows: Vec<FreeRow>,
    ) -> Result<AtRest, CompanyError> {
        let own = rows
            .iter()
            .map(FreeRow::subtask)
            .collect::<Result<Vec<_>, _>>()?;
        let elsewhere = self.elsewhere((member, roster), own)?.into_keys().collect();
        Ok(AtRest { rows, elsewhere })
    }
}
