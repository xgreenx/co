//! What a talk is made of, each piece at its place.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};

use co_core::{TaskId, WordId};
use co_ledger::decisions::{Decision, Said as Moment, Saying};
use co_messages::messages::record::Sent;
use co_messages::word::Said;

use crate::place::{Number, Place};

/// A decision and the one that replaced it.
pub(crate) type Recorded<'p> = (&'p Decision, Option<&'p Decision>);

/// One piece of a talk, before anybody judged it.
pub(crate) enum Piece<'p> {
    /// A word of the owner's from the page.
    Word {
        said: &'p Said,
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
    Answer { to: &'p Said, message: Box<Sent> },
}

impl<'p> Piece<'p> {
    /// The owner's word it is.
    pub(crate) fn word(&self) -> Option<&'p Said> {
        match self {
            Piece::Word { said, .. } => Some(said),
            Piece::Saying { .. } | Piece::Decided { .. } | Piece::Answer { .. } => None,
        }
    }

    fn recorded(&mut self) -> Option<&mut Vec<Recorded<'p>>> {
        match self {
            Piece::Word { recorded, .. } | Piece::Saying { recorded, .. } | Piece::Decided { recorded, .. } => {
                Some(recorded)
            }
            Piece::Answer { .. } => None,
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
    /// Every decision, the last recorded first.
    pub(crate) history: Vec<Recorded<'p>>,
}

impl<'p> Pieces<'p> {
    /// Each piece at its place, with the decisions that stand on it. A decision goes to the word it was recorded from,
    /// else, in the task it was recorded in, to the saying that holds its words, else to a piece of its own with every
    /// other of the same words and moment.
    pub(crate) fn placed(self) -> BTreeMap<Place, Piece<'p>> {
        let of_word = |said: &Said| Place::logged(said.at, Number::Word(said.id));
        let of_saying = |saying: &Saying| Place::new(saying.said.civil(), Number::Line(saying.number));
        let words: HashMap<WordId, Place> = self.words.iter().map(|said| (said.id, of_word(said))).collect();
        let mut own: HashMap<(Moment, &str), Place> = HashMap::new();
        let mut pieces = BTreeMap::new();
        for said in self.words {
            let recorded = Vec::new();
            pieces.insert(of_word(said), Piece::Word { said, recorded });
        }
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
