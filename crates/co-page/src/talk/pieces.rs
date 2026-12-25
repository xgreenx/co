//! What a talk is made of, each piece at its place.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};

use co_core::{At, PullRequestRef, TaskId, Told, WordId};
use co_ledger::decisions::{Decision, RowName, Said as Moment, Saying};
use co_messages::messages::record::{Awaited, Sent};
use co_messages::word::Said;
use co_store::task::Task;

use crate::place::{Number, Place};
use crate::reader::Links as _;

/// A decision and the one that replaced it.
pub(crate) type Recorded<'p> = (&'p Decision, Option<&'p Decision>);

/// One piece of a talk, before anybody judged it.
pub(crate) enum Piece<'p> {
    /// A word of the owner's from the page.
    Word {
        said: &'p Said,
        /// The row it is about.
        row: Option<RowName>,
        recorded: Vec<Recorded<'p>>,
    },
    /// A line of the task's `intake.md`.
    Saying {
        saying: &'p Saying,
        recorded: Vec<Recorded<'p>>,
    },
    /// Words that only the decisions on them hold.
    Decided {
        first: &'p Decision,
        recorded: Vec<Recorded<'p>>,
    },
    /// An answer to a word.
    Answer {
        to: &'p Said,
        /// The row the word is about.
        row: Option<RowName>,
        message: Box<Sent>,
    },
    /// A note of a member that works on the task.
    Note { by: String, told: Told },
    /// A question of the task, or of a row of it, that waits on the owner, as the item of their list.
    Question { item: Box<Awaited>, row: Option<RowName> },
    /// The pull requests of the task that merged on one day, those the page may name, each at its own place.
    Merged(Vec<(Place, PullRequestRef)>),
}

impl<'p> Piece<'p> {
    /// The owner's word it is.
    pub(crate) fn word(&self) -> Option<&'p Said> {
        match self {
            Piece::Word { said, .. } => Some(said),
            Piece::Saying { .. }
            | Piece::Decided { .. }
            | Piece::Answer { .. }
            | Piece::Note { .. }
            | Piece::Question { .. }
            | Piece::Merged(_) => None,
        }
    }

    /// The row it is about by itself; none for one of the whole task, and for the merges of a day, which may be of
    /// several rows.
    pub(crate) fn row(&self) -> Option<RowName> {
        match self {
            Piece::Word { row, .. } | Piece::Answer { row, .. } | Piece::Question { row, .. } => row.clone(),
            Piece::Note { told, .. } => told.row.as_ref()?.parse().ok(),
            Piece::Saying { .. } | Piece::Decided { .. } | Piece::Merged(_) => None,
        }
    }

    /// Whether it stands in the talk of the `row` of `task`: it is about it, or a decision that holds for the row stands
    /// on it.
    pub(crate) fn concerns(&self, task: &TaskId, row: &RowName) -> bool {
        let settled = match self {
            Piece::Word { recorded, .. } | Piece::Saying { recorded, .. } | Piece::Decided { recorded, .. } => recorded
                .iter()
                .any(|(decision, _)| decision.rows_of(task).contains(row)),
            Piece::Answer { .. } | Piece::Note { .. } | Piece::Question { .. } | Piece::Merged(_) => false,
        };
        settled || self.row().as_ref() == Some(row)
    }

    /// The place at which it stands in the talk of each row it is about, `rows` naming the row of a pull request, and at
    /// none for what is of no row. In its task's talk it stands at `place`.
    pub(crate) fn parts<'s>(
        &'s self,
        place: &'s Place,
        rows: &BTreeMap<PullRequestRef, RowName>,
    ) -> BTreeMap<Option<RowName>, &'s Place> {
        let Piece::Merged(prs) = self else {
            return BTreeMap::from([(self.row(), place)]);
        };
        let mut parts = BTreeMap::new();
        for (place, pr) in prs {
            parts.entry(rows.get(pr).cloned()).or_insert(place);
        }
        parts
    }

    fn recorded(&mut self) -> Option<&mut Vec<Recorded<'p>>> {
        match self {
            Piece::Word { recorded, .. } | Piece::Saying { recorded, .. } | Piece::Decided { recorded, .. } => {
                Some(recorded)
            }
            Piece::Answer { .. } | Piece::Note { .. } | Piece::Question { .. } | Piece::Merged(_) => None,
        }
    }

    /// `merges` by the day, each day at its first merge.
    pub(crate) fn by_day(merges: Vec<(PullRequestRef, At)>) -> Vec<(Place, Piece<'p>)> {
        let placed = merges.into_iter().map(|(pr, at)| {
            let place = Place::logged(at, Number::PullRequest(pr.clone()));
            (place, pr)
        });
        let mut days: Vec<(Place, Vec<(Place, PullRequestRef)>)> = Vec::new();
        for (place, pr) in placed.collect::<BTreeMap<_, _>>() {
            match days.last_mut() {
                Some((first, prs)) if first.day() == place.day() => prs.push((place, pr)),
                _ => days.push((place.clone(), vec![(place, pr)])),
            }
        }
        let days = days.into_iter().map(|(first, prs)| (first, Piece::Merged(prs)));
        days.collect()
    }

    /// The word `said` about `row`, without the decisions that rest on it.
    pub(crate) fn said((said, row): (&'p Said, Option<RowName>)) -> (Place, Piece<'p>) {
        let recorded = Vec::new();
        let place = Place::logged(said.at, Number::Word(said.id));
        (place, Piece::Word { said, row, recorded })
    }
}

/// What a task's own log has for its talk.
pub(crate) struct Logged<'p> {
    pub(crate) title: String,
    /// Each pull request that merged, with when.
    pub(crate) merges: Vec<(PullRequestRef, At)>,
    /// The row of each pull request linked for one.
    pub(crate) rows: BTreeMap<PullRequestRef, RowName>,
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
        let rows = task.pr_rows.iter();
        let rows = rows.filter_map(|(pr, row)| Some((pr.clone(), row.parse().ok()?)));
        Logged {
            title: task.title.clone(),
            merges: task.merges(),
            rows: rows.collect(),
            notes: notes.collect(),
        }
    }

    /// The pull requests of `merges` that were linked for `row`.
    pub(crate) fn of_row(&self, merges: &[(PullRequestRef, At)], row: &RowName) -> Vec<(PullRequestRef, At)> {
        let own = merges.iter().filter(|(pr, _)| self.rows.get(pr) == Some(row));
        own.cloned().collect()
    }
}

/// What one talk is read from.
pub(crate) struct Pieces<'p> {
    /// The task; none for the general talk.
    pub(crate) task: Option<&'p TaskId>,
    /// What its `intake.md` quotes.
    pub(crate) sayings: &'p [Saying],
    /// The owner's words that belong to it, each with the row it is about.
    pub(crate) words: Vec<(&'p Said, Option<RowName>)>,
    /// Every decision, the last recorded first.
    pub(crate) history: Vec<Recorded<'p>>,
}

impl<'p> Pieces<'p> {
    /// Each piece at its place, with the decisions that stand on it. A decision goes to the word it was recorded from,
    /// else, in the task it was recorded in, to the saying that holds its words, else to a piece of its own with every
    /// other of the same words and moment.
    pub(crate) fn placed(self) -> BTreeMap<Place, Piece<'p>> {
        let of_saying = |saying: &Saying| Place::new(saying.said.civil(), Number::Line(saying.number));
        let words: HashMap<WordId, Place> = self
            .words
            .iter()
            .map(|(said, _)| (said.id, Piece::said((said, None)).0))
            .collect();
        let mut own: HashMap<(Moment, &str), Place> = HashMap::new();
        let mut pieces: BTreeMap<Place, Piece<'p>> = self.words.into_iter().map(Piece::said).collect();
        for saying in self.sayings {
            let recorded = Vec::new();
            pieces.insert(of_saying(saying), Piece::Saying { saying, recorded });
        }
        for (decision, by) in self.history.into_iter().rev() {
            let word = decision.word.as_ref().and_then(|word| words.get(&word.id)).cloned();
            let place = match word {
                Some(place) => place,
                None if decision.task.as_deref() != self.task.map(TaskId::as_str) => continue,
                None => match Saying::of_decision(self.sayings, decision) {
                    Some(at) => of_saying(&self.sayings[at]),
                    None => match own.entry((decision.said, &decision.words)) {
                        Entry::Occupied(place) => place.get().clone(),
                        Entry::Vacant(free) => {
                            let place = Place::new(decision.said.civil(), Number::Decision(decision.id));
                            let recorded = Vec::new();
                            let first = decision;
                            pieces.insert(place.clone(), Piece::Decided { first, recorded });
                            free.insert(place).clone()
                        }
                    },
                },
            };
            if let Some(recorded) = pieces.get_mut(&place).and_then(Piece::recorded) {
                recorded.push((decision, by));
            }
        }
        pieces
    }
}
