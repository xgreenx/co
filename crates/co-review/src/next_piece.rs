//! The piece of work a member starts next, named to it once: a row of its own that nothing holds, else a free one.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use co_core::{
    Body,
    PieceNamed,
    daemon::Route,
};
use co_store::{
    Label,
    order::Subtask,
    roster::Member,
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
    at_rest::{
        GoesBack,
        Moves,
    },
    at_work::{
        AtRest,
        SENT_BACK,
    },
    company::{
        Company,
        CompanyError,
    },
    decided::WholeTask,
    free::FreeRow,
    last_row::Board,
    untaken::OfferedRow,
};

/// So long a piece is not named to a member again.
pub(crate) const NAMED: SignedDuration = SignedDuration::from_hours(24);
/// So long who heard of a free row has to take it before the next member hears of it, by an offer or as a turn ends, and
/// before its task's lead does where nobody is left.
pub const OFFERED: SignedDuration = SignedDuration::from_mins(3);

/// `piece.next`: the caller's next piece, as the line it reads; none where there is none to name.
pub struct PieceRoute;

impl Route for PieceRoute {
    const NAME: &'static str = "piece.next";
    type Ask = PieceAsk;
    type Answer = Option<GivenPiece>;
}

/// A piece on its way to its member.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GivenPiece {
    /// The id of its task.
    pub task: String,
    /// What the task's log records once the member has it.
    pub named: PieceNamed,
    /// The line the member reads.
    pub line: String,
}

/// The pieces handed out whose members don't have them yet, so that no log tells of them. One that never reaches its member
/// counts no longer than a named one.
#[derive(Debug, Default)]
pub struct OnTheWay(Vec<(GivenPiece, Timestamp)>);

impl OnTheWay {
    /// Counts `piece`, handed out at `now`.
    pub fn add(&mut self, piece: GivenPiece, now: Timestamp) {
        let lately = now.checked_sub(OFFERED).unwrap_or(Timestamp::MIN);
        self.0
            .retain(|(other, at)| *at >= lately && *other != piece);
        self.0.push((piece, now));
    }

    /// Counts `piece` no more: its task's log tells of it.
    pub fn reached(&mut self, piece: &GivenPiece) {
        self.0.retain(|(other, _)| other != piece);
    }

    /// Those handed out since `from`.
    fn since(&self, from: Timestamp) -> impl Iterator<Item = Named<'_>> {
        let given = self.0.iter().filter(move |(_, at)| *at >= from);
        given.map(|(piece, at)| Named {
            member: &piece.named.member,
            task: &piece.task,
            row: &piece.named.row,
            at: *at,
        })
    }
}

/// When a member asks for its next piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PieceAsk {
    /// As a row or a turn of its own ends.
    Ended,
    /// As a turn ends that such a piece kept going: another one is named only once that one is taken up.
    KeptGoing,
}

/// Whose next piece is looked for, and by what.
#[derive(Clone, Copy, Debug)]
pub struct Looking<'a> {
    /// The member.
    pub member: &'a Member,
    /// When it asks.
    pub ask: PieceAsk,
    /// What moves its own rows on without it.
    pub moves: &'a Moves,
    /// The pieces that other members are about to hear of.
    pub on_the_way: &'a OnTheWay,
    /// Now.
    pub now: Timestamp,
}

/// A member's next piece.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextPiece {
    /// The row with its task.
    pub free: FreeRow,
    /// What the owner decided for the whole of its task.
    pub decided: WholeTask,
    /// Why its member is free.
    pub rest: AtRest,
    /// The row, where its member has it already and its chat runs another conversation than the row's own.
    pub elsewhere: Option<Subtask>,
}

impl NextPiece {
    /// It for `member`.
    pub fn given(&self, member: &Member) -> GivenPiece {
        GivenPiece {
            task: self.free.task.clone(),
            named: PieceNamed {
                member: member.session.clone(),
                row: self.free.row.id().to_owned(),
                why: None,
            },
            line: self.to_string(),
        }
    }
}

impl fmt::Display for NextPiece {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let NextPiece {
            free,
            decided,
            rest,
            elsewhere,
        } = self;
        let FreeRow { task, row, .. } = free;
        write!(f, "{rest}\nYour next piece, which nothing holds: ")?;
        match row.taker() {
            Some(_) => {
                let label = Label::from(row.label.as_str());
                write!(f, "{task} {}, which you took: {}", row.id(), label.name)?;
            }
            None => write!(f, "{free}")?,
        }
        write!(f, "\n{decided}")?;
        let go_on = elsewhere.as_ref().map_or_else(
            || "Go on with it now".to_owned(),
            |row| GoesBack(row).to_string(),
        );
        write!(
            f,
            "{go_on}. If it can't start, tell your team lead what it waits for and end the turn: it is not \
             named again today. {SENT_BACK}"
        )
    }
}

/// A piece that somebody heard of.
#[derive(Clone, Copy)]
pub(crate) struct Named<'b> {
    /// The member's session.
    pub(crate) member: &'b str,
    /// The id of its task.
    pub(crate) task: &'b str,
    /// The row's id.
    pub(crate) row: &'b str,
    /// When.
    pub(crate) at: Timestamp,
}

impl Named<'_> {
    fn is(&self, piece: &FreeRow) -> bool {
        self.task == piece.task && self.row == piece.row.id()
    }
}

impl Board<'_> {
    /// The rows, each after its task, that do not join `first` when `member` takes it at `now`: others heard of them a
    /// moment ago, and neither `member` nor anybody who heard of `first` did. `told` are offers of this moment that the
    /// store does not hold yet.
    pub(crate) fn on_offer(
        &self,
        member: &Member,
        first: (&str, &str),
        now: Timestamp,
        told: &[OfferedRow],
    ) -> BTreeSet<(String, String)> {
        let lately = now.checked_sub(OFFERED).unwrap_or(Timestamp::MIN);
        let named = self.named(lately);
        let mut hearers: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
        for one in &named {
            hearers
                .entry((one.task, one.row))
                .or_default()
                .insert(one.member);
        }
        for one in told {
            hearers
                .entry((&one.task, &one.row))
                .or_default()
                .insert(&one.member);
        }
        let mut with = hearers.get(&first).cloned().unwrap_or_default();
        with.insert(&member.session);
        let others = hearers.iter().filter(|(_, heard)| heard.is_disjoint(&with));
        others
            .map(|((task, row), _)| ((*task).to_owned(), (*row).to_owned()))
            .collect()
    }

    /// The pieces named since `from`, oldest first.
    pub(crate) fn named(&self, from: Timestamp) -> Vec<Named<'_>> {
        let mut named: Vec<Named<'_>> = self
            .events()
            .filter_map(|(task, event)| match &event.body {
                Body::PieceNamed(piece) if Timestamp::from(event.at) >= from => {
                    Some(Named {
                        member: &piece.member,
                        task,
                        row: &piece.row,
                        at: Timestamp::from(event.at),
                    })
                }
                _ => None,
            })
            .collect();
        named.sort_by_key(|one| one.at);
        named
    }
}

impl Company<'_> {
    /// The next piece of the member that `looking` names, which [`Company::piece_reached`] records once the member has
    /// it. Only for a member the company names next pieces to, and none under the owner's hold: its own rows that it can start and that
    /// `co take` does not refuse it, else those that `co take` gives it, but for one it gave back, the free ones before
    /// those that name another member; of each, in the one order that rows are offered in. A free one is left out while as
    /// many others as the settings let hear at a time heard of it in the last [`OFFERED`].
    pub fn next_piece(
        &self,
        looking: &Looking<'_>,
    ) -> Result<Option<NextPiece>, CompanyError> {
        let Looking {
            member,
            ask,
            moves,
            on_the_way,
            now,
        } = *looking;
        if !self
            .config
            .routing
            .next_piece
            .serves(&member.name, &member.role)
        {
            return Ok(None);
        }
        let (roster, limits) =
            (self.staff()?, self.build.limits_by(&self.config.routing)?);
        let board = self.board(&roster)?;
        let stands = board.now(member);
        if stands.put_to_rest.is_some() {
            return Ok(None);
        }
        let named = board.named(now.checked_sub(NAMED).unwrap_or(Timestamp::MIN));
        let mine: Vec<&Named<'_>> = named
            .iter()
            .filter(|one| one.member == member.session)
            .collect();
        let mut own = board.to_start(&stands);
        let mut rest = stands.at_rest();
        own.retain(|piece| {
            let moved = board.moved(piece, member, moves);
            rest.0
                .extend(moved.map(|by| (piece.row.id().to_owned(), by.to_string())));
            moved.is_none()
        });
        // A take refuses one that is not begun yet as it does here.
        let work = board.in_hand(member, moves);
        own.retain(|piece| {
            piece.row.taker().is_some()
                || board.planned(&piece.task).is_some_and(|(task, _)| {
                    let work = work.clone().without(&piece.task, &piece.row);
                    work.refuses(task, &piece.row).is_none()
                })
        });
        let mut free = board.free(member, &limits, self.sharing(&roster, now), moves);
        if ask == PieceAsk::KeptGoing {
            let last = mine.last();
            if last.is_none_or(|last| own.iter().chain(&free).any(|piece| last.is(piece)))
            {
                return Ok(None);
            }
        }
        // A take of its own begins a piece anew: what named it before counts for the take before.
        let new = |piece: &FreeRow| {
            let take = board.take(piece).filter(|take| take.name == member.name);
            let since = take.map(|take| Timestamp::from(take.at));
            !mine
                .iter()
                .any(|one| one.is(piece) && since.is_none_or(|since| one.at >= since))
        };
        let lately = now.checked_sub(OFFERED).unwrap_or(Timestamp::MIN);
        let hearers = named.iter().filter(|one| one.at >= lately).copied();
        let hearers: Vec<Named<'_>> = hearers.chain(on_the_way.since(lately)).collect();
        let at_once = self.config.routing.calls_at_once.get();
        let offered = |piece: &FreeRow| {
            let others = hearers.iter().filter(|one| one.member != member.session);
            let others: BTreeSet<&str> = others
                .filter(|one| one.is(piece))
                .map(|one| one.member)
                .collect();
            others.len()
        };
        free.retain(|piece| {
            new(piece) && !board.gave_back(piece, member) && offered(piece) < at_once
        });
        free.sort_by_key(|piece| (piece.meant_for().is_some(), offered(piece)));
        let next = own
            .into_iter()
            .find(new)
            .or_else(|| free.into_iter().next());
        let Some(free) = next else {
            return Ok(None);
        };
        let taken = free.row.taker().map(|_| free.subtask()).transpose()?;
        let elsewhere = self.elsewhere((member, &roster), taken)?.into_keys().next();
        let task = self.store.shared(&free.task)?;
        let decided = self.decided_for_all(&task);
        Ok(Some(NextPiece {
            free,
            decided,
            rest,
            elsewhere,
        }))
    }

    /// Records that its member has `piece`, so it is named to that member no more today.
    pub fn piece_reached(&mut self, piece: &GivenPiece) -> Result<(), CompanyError> {
        let GivenPiece { task, named, .. } = piece;
        let store = self.store;
        store.write(|write| self.append(write, task, named.clone().into(), None))?;
        Ok(())
    }
}
