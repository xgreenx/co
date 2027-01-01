//! The owner's whole words behind rows of a task, as whoever designs, builds or reviews them reads it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    ops::Range,
};

use co_core::{
    DecisionId,
    EveryLine as _,
    company::OWNER,
};
use co_store::task::{
    Task,
    Tasks,
};

use super::{
    Decision,
    Holding,
    Ledger,
    Level,
    Moment,
    Proof,
    RowName,
    point::found,
};

/// How many characters of a message are printed whole. Of a longer one the sentences that the rows answer stand alone,
/// before the command that prints the rest: a hook hands on no more than some thousands at once.
const WHOLE: usize = 4_000;

/// What stands before and after the part that the rows answer.
const MARKS: [&str; 2] = ["⟪", "⟫"];

/// What the owner said that rows of a task answer: each message once, whole, with the decisions that stand on it. It shows
/// as nothing where no decision is for them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnWords(Vec<Heard>);

/// One message of the owner's.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Heard {
    /// When it was said, as the first decision on it has it.
    said: String,
    proof: Proof,
    /// The address on the page that opens it; none for one that nobody proved.
    link: Option<String>,
    text: String,
    /// The words of it that the rows answer.
    answered: Vec<String>,
    /// Each decision that stands on it, with the line that sums it up.
    decisions: Vec<(DecisionId, String)>,
}

impl Ledger {
    /// The owner's words behind `rows` of `task`, which name `features`: those of each decision of `holding` that names one of
    /// the rows, and of each that holds at `moment` and asks for one of the features.
    pub fn own_words(
        &self,
        (task, rows, features): (&Task, &[RowName], &BTreeSet<String>),
        (holding, moment): (&Holding<'_>, &Moment<'_, impl Tasks + ?Sized>),
        tasks: &(impl Tasks + ?Sized),
    ) -> OwnWords {
        let mut behind: BTreeMap<DecisionId, (&Decision, Vec<&str>)> = BTreeMap::new();
        let named = holding.for_rows(rows).filter(
            |held| matches!(held.reach.level(), Level::Task { rows, .. } if !rows.is_empty()),
        );
        for held in named {
            behind.insert(held.decision.id, (held.decision, Vec::new()));
        }
        for point in self.points_for(features, moment) {
            let Some(decision) = self.recorded(point.id.decision) else {
                continue;
            };
            let (_, answered) = behind
                .entry(decision.id)
                .or_insert_with(|| (decision, Vec::new()));
            answered.extend(point.words);
        }
        let mut heard: BTreeMap<String, Heard> = BTreeMap::new();
        for (id, (decision, answered)) in behind {
            let (message, proof) = self.message_of(decision);
            let (key, text, link) = match (message, &decision.word) {
                (Some(message), _) => {
                    let text = message.text_in(Some(&task.id));
                    (message.id.to_string(), text, Some(message.id.to_string()))
                }
                (None, Some(word)) => {
                    let text = word.way.tell(&word.sentence);
                    (word.id.to_string(), text, Some(word.id.to_string()))
                }
                (None, None) => {
                    let source = &decision.source;
                    let text = source.said(tasks, &decision.words).unwrap_or_else(|error| {
                        tracing::warn!(%id, %error, "co_ledger::decisions: the line of a decision does not read");
                        decision.words.clone()
                    });
                    (source.to_string(), text, None)
                }
            };
            let link = link.and_then(|said| {
                let of = decision.task.as_deref()?;
                Some(format!("#task/{of}/said/{said}"))
            });
            let one = heard.entry(key).or_insert_with(|| Heard {
                said: decision.said.short(),
                proof,
                link,
                text,
                answered: Vec::new(),
                decisions: Vec::new(),
            });
            // Without a part that somebody named, a decision is about the words it quotes.
            match answered.is_empty() {
                true => one.answered.push(decision.words.clone()),
                false => one.answered.extend(answered.into_iter().map(str::to_owned)),
            }
            one.decisions.push((id, decision.settles.clone()));
        }
        OwnWords(heard.into_values().collect())
    }
}

impl OwnWords {
    /// Whether no decision is for the rows.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Heard {
    /// Where the answered words stand in the text, in its order, those that touch as one.
    fn answered(&self) -> Vec<Range<usize>> {
        let places = self.answered.iter();
        let mut places: Vec<Range<usize>> = places
            .filter_map(|words| found(&self.text, words))
            .collect();
        places.sort_by_key(|place| place.start);
        places.dedup_by(|next, place| {
            let touches = next.start <= place.end;
            if touches {
                place.end = place.end.max(next.end);
            }
            touches
        });
        places
    }

    /// The text with the answered words between [`MARKS`]; as it is where they are all of it.
    fn marked(&self) -> String {
        let places = self.answered();
        if matches!(places.as_slice(), [all] if self.text[all.clone()].trim() == self.text.trim())
        {
            return self.text.clone();
        }
        let [before, after] = MARKS;
        let mut text = self.text.clone();
        for Range { start, end } in places.into_iter().rev() {
            text.insert_str(end, after);
            text.insert_str(start, before);
        }
        text
    }
}

impl fmt::Display for OwnWords {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return Ok(());
        }
        let [before, after] = MARKS;
        writeln!(
            f,
            "**What {OWNER} said, in full.** These words decide. {before}What this is to answer{after} stands between the \
             marks; a summary is somebody else's words."
        )?;
        for heard in &self.0 {
            heard.fmt(f)?;
        }
        Ok(())
    }
}

impl fmt::Display for Heard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "- {}, {}", self.said, self.proof)?;
        if let Some(link) = &self.link {
            write!(f, ", `{link}` on the page")?;
        }
        writeln!(f, ":")?;
        let whole = self.text.chars().count() <= WHOLE;
        let [before, after] = MARKS;
        let lines = match whole {
            true => self.marked(),
            false => {
                let places = self.answered().into_iter();
                let parts =
                    places.map(|place| format!("{before}{}{after}\n", &self.text[place]));
                parts.collect()
            }
        };
        for line in lines.every_line() {
            writeln!(f, "  > {line}")?;
        }
        if let Some((id, _)) = self.decisions.first().filter(|_| !whole) {
            writeln!(
                f,
                "  It is long: `co decision show {id}` prints all of it. Read it before you begin."
            )?;
        }
        for (id, settles) in &self.decisions {
            writeln!(f, "  Summary {id}: {settles}")?;
        }
        Ok(())
    }
}
