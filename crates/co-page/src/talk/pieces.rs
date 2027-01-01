//! What a talk is made of, each piece at its place.

use std::collections::{
    BTreeMap,
    HashMap,
    hash_map::Entry,
};

use co_core::{
    At,
    PullRequestRef,
    TaskId,
    Told,
    WordId,
};
use co_ledger::decisions::{
    Decision,
    Ledger,
    Message,
    RowName,
    Said as Moment,
    Saying,
    Source,
};
use co_messages::{
    messages::record::{
        Awaited,
        Sent,
    },
    word::{
        Said,
        Word,
    },
};
use co_store::task::Task;

use crate::{
    place::{
        Number,
        Place,
    },
    reader::Links as _,
    talk::SaidId,
};

/// A decision and the one that replaced it.
pub(crate) type Recorded<'p> = (&'p Decision, Option<&'p Decision>);

/// One piece of a talk, before anybody judged it.
pub(crate) enum Piece<'p> {
    /// A word of the owner's from the page.
    Word {
        said: &'p Said,
        /// The row that it is said at, or that the word which it hands on is.
        row: Option<&'p RowName>,
        recorded: Vec<Recorded<'p>>,
    },
    /// A line of the task's `intake.md`.
    Saying {
        saying: &'p Saying,
        recorded: Vec<Recorded<'p>>,
    },
    /// A message of a chat.
    Message {
        message: &'p Message,
        recorded: Vec<Recorded<'p>>,
    },
    /// Words that only the decisions on them hold.
    Decided {
        first: &'p Decision,
        recorded: Vec<Recorded<'p>>,
    },
    /// An answer to a word.
    Answer { to: &'p Said, message: Box<Sent> },
    /// A note of a member that works on the task.
    Note { by: String, told: Told },
    /// A question of the task that waits on the owner, as the item of their list.
    Question(Box<Awaited>),
    /// The pull requests of the task that merged on one day, those the page may name.
    Merged(Vec<PullRequestRef>),
}

impl<'p> Piece<'p> {
    /// The owner's word it is.
    pub(crate) fn word(&self) -> Option<&'p Said> {
        match self {
            Piece::Word { said, .. } => Some(said),
            Piece::Saying { .. }
            | Piece::Message { .. }
            | Piece::Decided { .. }
            | Piece::Answer { .. }
            | Piece::Note { .. }
            | Piece::Question(_)
            | Piece::Merged(_) => None,
        }
    }

    /// The row that it is said at: that of the owner's word, or of the word it answers.
    pub(crate) fn row(&self) -> Option<&'p RowName> {
        match self {
            Piece::Word { row, .. } => *row,
            Piece::Answer { to, .. } => to.word.as_ref().and_then(Word::at_row),
            Piece::Saying { .. }
            | Piece::Message { .. }
            | Piece::Decided { .. }
            | Piece::Note { .. }
            | Piece::Question(_)
            | Piece::Merged(_) => None,
        }
    }

    /// Whether it is the saying `id`, by the messages that `ledger` knows its decisions to stand on.
    pub(crate) fn is(&self, id: &SaidId, ledger: &Ledger) -> bool {
        match (self, id) {
            (Piece::Word { said, .. }, SaidId::Word(id)) => said.id == *id,
            (Piece::Message { message, .. }, SaidId::Message(id)) => message.id == *id,
            // A word of another talk stands here by the decision that was recorded from it.
            (
                Piece::Saying { recorded, .. } | Piece::Decided { recorded, .. },
                SaidId::Word(id),
            ) => recorded.iter().any(|(decision, _)| {
                decision.word.as_ref().is_some_and(|word| word.id == *id)
            }),
            // So does a copied line whose message the log does not keep.
            (
                Piece::Saying { recorded, .. } | Piece::Decided { recorded, .. },
                SaidId::Message(id),
            ) => recorded
                .iter()
                .any(|(decision, _)| ledger.entry_of(decision) == Some(id)),
            _ => false,
        }
    }

    fn recorded(&mut self) -> Option<&mut Vec<Recorded<'p>>> {
        match self {
            Piece::Word { recorded, .. }
            | Piece::Saying { recorded, .. }
            | Piece::Message { recorded, .. }
            | Piece::Decided { recorded, .. } => Some(recorded),
            Piece::Answer { .. }
            | Piece::Note { .. }
            | Piece::Question(_)
            | Piece::Merged(_) => None,
        }
    }

    /// `merges` by the day, each day at its first merge.
    pub(crate) fn by_day(merges: Vec<(PullRequestRef, At)>) -> Vec<(Place, Piece<'p>)> {
        let placed = merges.into_iter().map(|(pr, at)| {
            let place = Place::logged(at, Number::PullRequest(pr.clone()));
            (place, pr)
        });
        let mut days: Vec<(Place, Vec<PullRequestRef>)> = Vec::new();
        for (place, pr) in placed.collect::<BTreeMap<_, _>>() {
            match days.last_mut() {
                Some((first, prs)) if first.day() == place.day() => prs.push(pr),
                _ => days.push((place, vec![pr])),
            }
        }
        let days = days
            .into_iter()
            .map(|(first, prs)| (first, Piece::Merged(prs)));
        days.collect()
    }

    /// The word `said`, without the decisions that rest on it.
    pub(crate) fn said(said: &'p Said) -> (Place, Piece<'p>) {
        let recorded = Vec::new();
        let place = Place::logged(said.at, Number::Word(said.id));
        let row = said.word.as_ref().and_then(Word::at_row);
        (
            place,
            Piece::Word {
                said,
                row,
                recorded,
            },
        )
    }
}

/// What a task's own log has for its talk.
pub(crate) struct Logged<'p> {
    pub(crate) title: String,
    /// Each pull request that merged, with when.
    pub(crate) merges: Vec<(PullRequestRef, At)>,
    /// The members' notes to the owner.
    pub(crate) notes: Vec<(Place, Piece<'p>)>,
}

impl Logged<'_> {
    pub(crate) fn of(task: &Task) -> Self {
        let notes = task.notes().map(|note| {
            let (by, told) = (note.by.to_owned(), note.told.clone());
            (
                Place::logged(note.at, Number::Note(note.line)),
                Piece::Note { by, told },
            )
        });
        Logged {
            title: task.title.clone(),
            merges: task.merges(),
            notes: notes.collect(),
        }
    }
}

/// What one talk is read from.
pub(crate) struct Pieces<'p> {
    /// The task; none for the general talk.
    pub(crate) task: Option<&'p TaskId>,
    /// What its `intake.md` quotes.
    pub(crate) sayings: &'p [Saying],
    /// The owner's words that belong to it.
    pub(crate) words: Vec<&'p Said>,
    /// The decisions.
    pub(crate) ledger: &'p Ledger,
}

impl<'p> Pieces<'p> {
    /// Each piece at its place, with the decisions that stand on it. A decision goes to the word it was recorded from,
    /// else, in the task it was recorded in, to the message it stands on, which takes the place of the saying that copies its
    /// words, else to that saying, else to a piece of its own with every other of the same words and moment.
    pub(crate) fn placed(self) -> BTreeMap<Place, Piece<'p>> {
        let of_saying = |saying: &Saying| {
            Place::new(saying.said.civil(), Number::Line(saying.number))
        };
        let words: HashMap<WordId, Place> = self
            .words
            .iter()
            .map(|said| (said.id, Piece::said(said).0))
            .collect();
        let mut own: HashMap<(Moment, &str), Place> = HashMap::new();
        let mut pieces: BTreeMap<Place, Piece<'p>> =
            self.words.into_iter().map(Piece::said).collect();
        // A press stands in the chat of the row whose comment it hands on.
        let handed = |piece: &Piece<'p>| {
            let named = piece.word()?.word.as_ref()?.names()?;
            pieces.get(words.get(&named)?)?.row()
        };
        let pressed = pieces
            .iter()
            .filter_map(|(place, piece)| handed(piece).map(|row| (place.clone(), row)));
        for (place, at) in pressed.collect::<Vec<_>>() {
            if let Some(Piece::Word { row, .. }) = pieces.get_mut(&place) {
                *row = Some(at);
            }
        }
        for saying in self.sayings {
            let recorded = Vec::new();
            pieces.insert(of_saying(saying), Piece::Saying { saying, recorded });
        }
        // Gone at the end alone, since a decision of an older line may stand on a copy whose message another one names.
        let mut copies = Vec::new();
        for (decision, by) in self.ledger.history().into_iter().rev() {
            let word = decision
                .word
                .as_ref()
                .and_then(|word| words.get(&word.id))
                .cloned();
            let place = match word {
                Some(place) => place,
                None if decision.task.as_deref() != self.task.map(TaskId::as_str) => {
                    continue
                }
                None => match (
                    self.ledger.message_of(decision),
                    Saying::of_decision(self.sayings, decision),
                ) {
                    (Some(message), _) => {
                        // The line that it cites is its copy; another may hold the same words.
                        let is_cited = |saying: &&Saying| {
                            let task = self.task.map(TaskId::as_str).unwrap_or_default();
                            Source::intake(task, saying.number).as_ref()
                                == Some(&decision.source)
                        };
                        copies.extend(self.sayings.iter().find(is_cited).map(of_saying));
                        let number = Number::Said(message.id.clone());
                        let place = Place::logged(message.at, number);
                        pieces.entry(place.clone()).or_insert_with(|| {
                            let recorded = Vec::new();
                            Piece::Message { message, recorded }
                        });
                        place
                    }
                    (None, Some(at)) => of_saying(&self.sayings[at]),
                    (None, None) => match own.entry((decision.said, &decision.words)) {
                        Entry::Occupied(place) => place.get().clone(),
                        Entry::Vacant(free) => {
                            let place = Place::new(
                                decision.said.civil(),
                                Number::Decision(decision.id),
                            );
                            let recorded = Vec::new();
                            let first = decision;
                            pieces.insert(
                                place.clone(),
                                Piece::Decided { first, recorded },
                            );
                            free.insert(place).clone()
                        }
                    },
                },
            };
            if let Some(recorded) = pieces.get_mut(&place).and_then(Piece::recorded) {
                recorded.push((decision, by));
            }
        }
        for copy in copies {
            let bare =
                |piece: &mut Piece<'_>| piece.recorded().is_some_and(|on| on.is_empty());
            if pieces.get_mut(&copy).is_some_and(bare) {
                pieces.remove(&copy);
            }
        }
        pieces
    }
}
