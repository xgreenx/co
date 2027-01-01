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
    word::Said,
};
use co_store::task::{
    Of,
    RowEnd,
    Task,
};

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

/// A word of the owner's in the talk that it belongs to.
#[derive(Clone)]
pub(crate) struct OwnWord<'p> {
    pub(crate) said: &'p Said,
    /// The row that it names, or that of the question or the word it is about.
    pub(crate) row: Option<RowName>,
}

/// One piece of a talk, before anybody judged it.
pub(crate) enum Piece<'p> {
    /// A word of the owner's from the page.
    Word {
        word: OwnWord<'p>,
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
    Answer { to: OwnWord<'p>, message: Box<Sent> },
    /// A note of a member that works on the task.
    Note {
        by: String,
        told: Told,
        /// The row that it is about, or for whose time it answers.
        row: Option<RowName>,
    },
    /// A question of the task that waits on the owner, as the item of their list.
    Question {
        item: Box<Awaited>,
        /// The row that it is about.
        row: Option<RowName>,
    },
    /// The pull requests that merged on one day, those the page may name.
    Merged(Vec<Merge>),
    /// The end of a row of the task's plan.
    Ended {
        row: RowName,
        end: RowEnd,
        /// The rows that its merged design split it into.
        into: Vec<RowName>,
        /// Its pull requests that merged.
        prs: Vec<PullRequestRef>,
    },
}

/// A pull request that merged.
#[derive(Clone)]
pub(crate) struct Merge {
    pub(crate) pr: PullRequestRef,
    /// When the task's log wrote it down.
    pub(crate) at: At,
    /// The rows that it is for.
    pub(crate) rows: Vec<RowName>,
}

impl Merge {
    /// Where it stands.
    pub(crate) fn place(&self) -> Place {
        Place::logged(self.at, Number::PullRequest(self.pr.clone()))
    }
}

impl<'p> Piece<'p> {
    /// The owner's word it is.
    pub(crate) fn word(&self) -> Option<&'p Said> {
        match self {
            Piece::Word { word, .. } => Some(word.said),
            Piece::Saying { .. }
            | Piece::Message { .. }
            | Piece::Decided { .. }
            | Piece::Answer { .. }
            | Piece::Note { .. }
            | Piece::Question { .. }
            | Piece::Merged(_)
            | Piece::Ended { .. } => None,
        }
    }

    /// The row in whose talk it stands beside that of the whole task; none for a day of merges, each of which may have several.
    pub(crate) fn row(&self) -> Option<&RowName> {
        match self {
            Piece::Word { word, .. } | Piece::Answer { to: word, .. } => {
                word.row.as_ref()
            }
            Piece::Note { row, .. } | Piece::Question { row, .. } => row.as_ref(),
            Piece::Ended { row, .. } => Some(row),
            Piece::Saying { .. }
            | Piece::Message { .. }
            | Piece::Decided { .. }
            | Piece::Merged(_) => None,
        }
    }

    /// Whether it is the saying `id`, by the messages that `ledger` knows its decisions to stand on.
    pub(crate) fn is(&self, id: &SaidId, ledger: &Ledger) -> bool {
        match (self, id) {
            (Piece::Word { word, .. }, SaidId::Word(id)) => word.said.id == *id,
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
            | Piece::Question { .. }
            | Piece::Merged(_)
            | Piece::Ended { .. } => None,
        }
    }

    /// Those of `merges` that are for `row`, all of them without one, by the day, each day at the last of them: who was
    /// shown the day was shown them all.
    pub(crate) fn by_day(
        merges: &[Merge],
        row: Option<&RowName>,
    ) -> Vec<(Place, Piece<'p>)> {
        let of_row = |merge: &&Merge| row.is_none_or(|row| merge.rows.contains(row));
        let placed = merges.iter().filter(of_row);
        let placed = placed.map(|merge| (merge.place(), merge.clone()));
        let mut days: Vec<(Place, Vec<Merge>)> = Vec::new();
        for (place, merge) in placed.collect::<BTreeMap<_, _>>() {
            match days.last_mut() {
                Some((last, merges)) if last.day() == place.day() => {
                    *last = place;
                    merges.push(merge);
                }
                _ => days.push((place, vec![merge])),
            }
        }
        let days = days.into_iter();
        days.map(|(last, merges)| (last, Piece::Merged(merges)))
            .collect()
    }

    /// `word`, without the decisions that rest on it.
    pub(crate) fn said(word: OwnWord<'p>) -> (Place, Piece<'p>) {
        let recorded = Vec::new();
        let place = Place::logged(word.said.at, Number::Word(word.said.id));
        (place, Piece::Word { word, recorded })
    }
}

/// What a task's own log has for its talk.
pub(crate) struct Logged<'p> {
    pub(crate) title: String,
    /// Each pull request that merged.
    pub(crate) merges: Vec<Merge>,
    /// The members' notes to the owner, and the end of each row that stands ended.
    pub(crate) entries: Vec<(Place, Piece<'p>)>,
}

impl Logged<'_> {
    pub(crate) fn of(task: &Task) -> Self {
        let notes = task.notes().map(|note| {
            let (by, told) = (note.by.to_owned(), note.told.clone());
            let row = told.row().and_then(|row| row.parse().ok());
            (
                Place::logged(note.at, Number::Note(note.line)),
                Piece::Note { by, told, row },
            )
        });
        let ends = task.ended_rows().into_iter().filter_map(|(row, ended)| {
            let merged = task.requests_of(row, Of::Any).filter(|pr| task.merged(*pr));
            let prs = merged.filter_map(|pr| task.shown_by(pr).cloned()).collect();
            let into = match ended.end {
                RowEnd::GivenUp => task.with_parts(row).split_off(1),
                RowEnd::Done => Vec::new(),
            };
            let piece = Piece::Ended {
                row: row.parse().ok()?,
                end: ended.end,
                into: into.iter().filter_map(|part| part.parse().ok()).collect(),
                prs,
            };
            Some((Place::logged(ended.at, Number::End(ended.line)), piece))
        });
        let merges = task.merges().into_iter().map(|(pr, at)| {
            let rows = task.rows_of(&pr, Of::Any).iter();
            Merge {
                rows: rows.filter_map(|row| row.parse().ok()).collect(),
                pr,
                at,
            }
        });
        Logged {
            title: task.title.clone(),
            merges: merges.collect(),
            entries: notes.chain(ends).collect(),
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
    pub(crate) words: Vec<OwnWord<'p>>,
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
            .map(|word| (word.said.id, Piece::said(word.clone()).0))
            .collect();
        let mut own: HashMap<(Moment, &str), Place> = HashMap::new();
        let mut pieces: BTreeMap<Place, Piece<'p>> =
            self.words.into_iter().map(Piece::said).collect();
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
