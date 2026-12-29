//! What a member that comes to rest left with nobody: a question that holds no reader, and a row it began that nothing
//! moves on.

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
    roster::{
        Member,
        Roster,
    },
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
    /// The message it names.
    pub unheld: Option<MessageId>,
    /// The rows it names, each behind the id of its task.
    pub rows: BTreeSet<(String, String)>,
    /// The lines the member reads.
    pub line: String,
}

/// What each member heard of what it left, by its session.
#[derive(Debug, Default)]
pub struct Heard(HashMap<String, Said>);

/// What one member heard: its message last named, and when each row was.
#[derive(Debug, Default)]
struct Said {
    unheld: Option<MessageId>,
    rows: HashMap<(String, String), Timestamp>,
}

impl Heard {
    /// What of `rest` is new to `member` at `now`: no message a second time, and a row again only after [`SAID`].
    pub fn new_to(&self, member: &Member, rest: AtRest, now: Timestamp) -> AtRest {
        let Some(said) = self.0.get(&member.session) else {
            return rest;
        };
        let AtRest { unheld, mut rows } = rest;
        rows.retain(|one| {
            let at = said.rows.get(&(one.task.clone(), one.row.id().to_owned()));
            at.is_none_or(|at| now.duration_since(*at) >= SAID)
        });
        AtRest {
            unheld: unheld.filter(|one| said.unheld != Some(one.id)),
            rows,
        }
    }

    /// Its member has `given`, since `now`.
    pub fn reached(&mut self, given: GivenRest, now: Timestamp) {
        let said = self.0.entry(given.member).or_default();
        said.unheld = given.unheld.or(said.unheld);
        said.rows.retain(|_, at| now.duration_since(*at) < SAID);
        said.rows
            .extend(given.rows.into_iter().map(|row| (row, now)));
    }
}

/// A message that asks its readers something and holds none of them to an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unheld {
    /// The message.
    pub id: MessageId,
    /// The name of the one it asks.
    pub to: String,
}

/// What a member that comes to rest left with nobody.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AtRest {
    /// Its last message, where that asks somebody who is not held to it.
    pub unheld: Option<Unheld>,
    /// The rows it began that nothing moves on.
    pub rows: Vec<FreeRow>,
}

impl AtRest {
    /// Whether it left nothing.
    pub fn is_empty(&self) -> bool {
        self.unheld.is_none() && self.rows.is_empty()
    }

    /// It for `member`; none where it left nothing.
    pub fn given(&self, member: &Member) -> Option<GivenRest> {
        let row = |one: &FreeRow| (one.task.clone(), one.row.id().to_owned());
        (!self.is_empty()).then(|| GivenRest {
            member: member.session.clone(),
            unheld: self.unheld.as_ref().map(|one| one.id),
            rows: self.rows.iter().map(row).collect(),
            line: self.to_string(),
        })
    }
}

impl fmt::Display for AtRest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(Unheld { id, to }) = &self.unheld {
            writeln!(
                f,
                "{id} asks {to} something, and nothing holds them to it. If you wait for it, send it again as an ask: \
                 `co msg send {to} --ask --body-file -`."
            )?;
        }
        for FreeRow { task, row, .. } in &self.rows {
            let label = Label::from(row.label.as_str());
            writeln!(
                f,
                "{task} {}, which you took, has no open request, no run and nothing it waits for: {}. Go on with it, or \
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
    /// What its runs that wait or go on, and the open questions it asked, are for: a task, and one row of it where they
    /// name one.
    pub work: BTreeSet<(TaskId, Option<String>)>,
    /// Its asks that somebody owes it an answer to.
    pub asks: BTreeSet<OpenAsk>,
}

/// What moves one row on beside its member's own work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Moved {
    /// The answer to this ask, which is about the row.
    Answer(MessageId),
    /// A run or a question for it.
    Work,
    /// Perhaps the answer to this ask, which tells no row. It excuses the row from a reminder, and lets its member take no
    /// other.
    PerhapsAnswer(MessageId),
    /// Perhaps a run or a question for its task, which names none of the rows that the member holds there. It excuses the
    /// row as far as such an ask does.
    PerhapsWork,
}

impl Moved {
    /// Whether it is known to be for the row, so that its member may take another one.
    fn is_known(self) -> bool {
        match self {
            Moved::Answer(_) | Moved::Work => true,
            Moved::PerhapsAnswer(_) | Moved::PerhapsWork => false,
        }
    }
}

impl fmt::Display for Moved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Moved::Answer(id) | Moved::PerhapsAnswer(id) => {
                write!(f, "the answer to {id}")
            }
            Moved::Work | Moved::PerhapsWork => {
                f.write_str("a run or a question of yours")
            }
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
    fn on(&self, one: &FreeRow, taken: Option<At>, held: usize) -> Option<Moved> {
        let row = one.row.id();
        let is = |task: &TaskId, of: &str| task.as_str() == one.task && of == row;
        let since = |ask: &&OpenAsk| taken.is_some_and(|taken| taken <= ask.at);
        let about = |ask: &&OpenAsk| {
            let about = ask.about.as_ref();
            about.is_some_and(|about| is(&about.task, &about.row))
        };
        let asks = || self.asks.iter().filter(since);
        let works = |(task, of): &(TaskId, Option<String>)| match of {
            Some(of) => is(task, of),
            None => taken.is_some() && held == 1 && is(task, row),
        };
        let perhaps = |(task, of): &(TaskId, Option<String>)| {
            (taken.is_some() || held == 0) && of.is_none() && is(task, row)
        };
        if let Some(ask) = asks().find(about) {
            return Some(Moved::Answer(ask.id));
        }
        if self.work.iter().any(works) {
            return Some(Moved::Work);
        }
        if let Some(ask) = asks().find(|ask| ask.about.is_none()) {
            return Some(Moved::PerhapsAnswer(ask.id));
        }
        let unnamed = self.work.iter().any(perhaps);
        unnamed.then_some(Moved::PerhapsWork)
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
        moves.on(one, take.map(|take| take.at), there)
    }

    /// What `member` has in work, without the rows that `moves` goes on with.
    pub(crate) fn in_hand(&self, member: &Member, moves: &Moves) -> InWork {
        let mut work = self.now(member).in_work();
        work.rows.retain(|one| {
            let moved = self.moved(one, member, moves);
            !moved.is_some_and(Moved::is_known)
        });
        work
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
                Moved::PerhapsWork => Some(format!(
                    " A run or a question of yours for {task} names no row: one that names {row} lets you take another \
                     meanwhile."
                )),
                Moved::Answer(_) | Moved::Work => None,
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

    /// The rows `member` took that it can work on now and that nothing moves on: none with an open request or a wait, and
    /// none that one of `moves` is for.
    pub fn standing_still(
        &self,
        member: &Member,
        roster: &Roster,
        moves: &Moves,
    ) -> Result<Vec<FreeRow>, CompanyError> {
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
}
