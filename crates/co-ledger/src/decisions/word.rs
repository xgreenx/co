//! The word on an order of the owner's, given before its work: a place for each sentence that the owner typed, and each
//! thing that will be otherwise than the words. What stands open, and on which rows a difference stands, is computed from the
//! log and never stored.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    str::FromStr,
    sync::Arc,
};

use co_core::{
    Approvals,
    At,
    DecisionId,
    DifferenceId,
    Instead,
    OneLine as _,
    Refusal,
    Refuses,
    TaskId,
    company::OWNER,
};
use co_store::{
    Plan,
    Row as PlanRow,
    order::Subtask,
    spec::FeatureName,
    store::StoreError,
    task::{
        Task,
        Tasks,
    },
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use super::{
    Clean as _,
    Decision,
    Hold,
    Ledger,
    Level,
    Line,
    Moment,
    Reach,
    Reader,
    Row,
    point::{
        self,
        Least,
        found,
    },
};
use crate::{
    log::Version,
    signature::Signature,
};

/// How the word that nothing will be otherwise reads.
const NOTHING: &str = "nothing";
/// What stands between what comes instead and why.
const WHY: &str = "; why: ";
/// What comes in place of a wish that gets no work.
const NO_WORK: &str = "it gets no work";

/// A sentence that the owner typed, by its number in the message: what is pasted there has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sentence<'w> {
    /// Its number, from 1.
    pub number: usize,
    /// Its words.
    pub text: &'w str,
}

impl Sentence<'_> {
    /// Each sentence of `words`.
    pub fn all(words: &str) -> Vec<Sentence<'_>> {
        let typed = point::sentences(words)
            .map(|at| words[at].trim())
            .filter(|text| text.contains(char::is_alphanumeric));
        (1..)
            .zip(typed)
            .map(|(number, text)| Sentence { number, text })
            .collect()
    }
}

/// Where a sentence goes that no feature builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// The line of its decision holds it.
    Settled,
    /// It asks for nothing.
    NoWish,
    /// It is a wish that gets no work, which this difference puts to the owner.
    NotBuilt(DifferenceId),
    /// A further decision on the same message takes it.
    Follows,
}

/// A sentence with its place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    /// The sentence, as the owner typed it: every one of the same words goes there.
    pub sentence: String,
    /// Its place.
    pub place: Place,
}

/// What of an order a difference is from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum On {
    /// A sentence, as the owner typed it.
    Sentence(String),
    /// The words that a feature answers.
    Feature(FeatureName),
}

/// One thing that will be otherwise than an order says. Its text never changes: another text is another difference.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difference {
    /// Its id.
    pub id: DifferenceId,
    /// What it is from.
    pub on: On,
    /// What comes instead, and why.
    pub instead: Instead,
    /// The rows that it was given for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<Subtask>,
    /// The features whose rows it stands on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<FeatureName>,
    /// Whether it is a wish that gets no work, which stands on no row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_built: bool,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Instead { proposed, why } = &self.instead;
        let on = match &self.on {
            On::Sentence(sentence) => format!("\"{}\"", sentence.one_line()),
            On::Feature(feature) => feature.to_string(),
        };
        write!(f, "{}, {on}: {proposed}{WHY}{why}", self.id)
    }
}

/// How a difference stands with the owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DifferenceState {
    /// No question asks about it: none went out, or it was taken back.
    NotAsked,
    /// The owner has the question.
    Waits,
    /// The owner said yes to it.
    Agreed,
    /// The owner said no, or something else.
    Refused,
}

impl fmt::Display for DifferenceState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DifferenceState::NotAsked => write!(f, "{OWNER} is not asked yet"),
            DifferenceState::Waits => write!(f, "it waits for {OWNER}"),
            DifferenceState::Agreed => write!(f, "{OWNER} agreed"),
            DifferenceState::Refused => write!(f, "{OWNER} did not agree"),
        }
    }
}

/// How each of some differences stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DifferenceStates(BTreeMap<DifferenceId, DifferenceState>);

impl FromIterator<(DifferenceId, DifferenceState)> for DifferenceStates {
    fn from_iter<I: IntoIterator<Item = (DifferenceId, DifferenceState)>>(
        states: I,
    ) -> DifferenceStates {
        DifferenceStates(states.into_iter().collect())
    }
}

impl DifferenceStates {
    /// That of `id`.
    pub fn of(&self, id: DifferenceId) -> DifferenceState {
        self.0
            .get(&id)
            .copied()
            .unwrap_or(DifferenceState::NotAsked)
    }
}

/// A row of a plan with the text that a word was given on: a changed one needs another word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowText {
    /// The row.
    pub row: Subtask,
    /// What it does.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub what: String,
    /// What it gives.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gives: String,
    /// The features it builds, each with its task.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub features: BTreeSet<String>,
}

impl RowText {
    /// That of `row` of `task` now.
    pub fn of(task: &TaskId, row: &PlanRow) -> RowText {
        let plain = row.plain.as_ref();
        RowText {
            row: Subtask {
                task: task.clone(),
                row: row.id().to_owned(),
            },
            what: plain.map(|plain| plain.what.clone()).unwrap_or_default(),
            gives: plain
                .and_then(|plain| plain.gives.clone())
                .unwrap_or_default(),
            features: row
                .features
                .iter()
                .map(|feature| feature.qualified(task.as_str()))
                .collect(),
        }
    }
}

/// The word that somebody gave on an order, as the log holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordGiven {
    /// The order.
    pub order: DecisionId,
    /// The places of sentences.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<Placed>,
    /// The differences that it gives first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub otherwise: Vec<Difference>,
    /// Those given before that stand on its rows too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub again: Vec<DifferenceId>,
    /// Those that stand on its rows no more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped: Vec<DifferenceId>,
    /// The rows that it was given for; none for one on the order itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<RowText>,
    /// Who gave it.
    pub by: String,
    /// When.
    pub at: At,
}

impl WordGiven {
    /// The line of the log that records it.
    pub fn line(&self) -> Line {
        Line {
            v: Version,
            row: Row::Said(Box::new(self.clone())),
        }
    }

    /// The sentences that it says ask for nothing or are held by the decision's line, for who confirms that: one on a line.
    pub fn without_work(&self) -> Vec<String> {
        let places = self.places.iter().filter_map(|placed| {
            let place = match placed.place {
                Place::Settled => "settled by its line",
                Place::NoWish => "asks for nothing",
                Place::NotBuilt(_) | Place::Follows => return None,
            };
            Some(format!("- {place}: {}", placed.sentence.one_line()))
        });
        places.collect()
    }

    fn is_for(&self, row: &Subtask) -> bool {
        self.rows.iter().any(|given| given.row == *row)
    }
}

/// What a word is given on.
#[derive(Clone, Copy, Debug)]
pub struct WordOn<'a> {
    /// The order.
    pub order: &'a Decision,
    /// The words that the owner typed there.
    pub typed: &'a str,
    /// The rows that it is for; none for a word on the order itself.
    pub rows: &'a [RowText],
}

/// Numbers of sentences, as a command takes them: `2,5-8`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Numbers(pub BTreeSet<usize>);

/// A text that is no part of a word on an order.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum SaysError {
    /// It names no sentences.
    #[error("`{0}` names no sentences: write their numbers, `2,5-8`")]
    Numbers(String),
    /// It is no wish without work.
    #[error("`{0}` is no wish without work: write `<number of its sentence>: <why>`")]
    NotBuilt(String),
    /// It names no difference.
    #[error("`{0}` names no difference: write `d1`, or with its order `P-0001/d1`")]
    Named(String),
    /// It is no difference.
    #[error(
        "`{0}` says not what will be otherwise: write `{NOTHING}`, `d1` for one that stands, or `<number of the sentence, or \
         feature>: <what comes instead>{WHY}<why>`"
    )]
    Otherwise(String),
}

impl Refuses for SaysError {}

impl FromStr for Numbers {
    type Err = SaysError;

    fn from_str(text: &str) -> Result<Numbers, SaysError> {
        let wrong = || SaysError::Numbers(text.to_owned());
        let mut numbers = BTreeSet::new();
        for part in text.split(',') {
            let (from, to) = part.split_once('-').unwrap_or((part, part));
            let read = |number: &str| number.trim().parse::<usize>().map_err(|_| wrong());
            let (from, to) = (read(from)?, read(to)?);
            // No message has more sentences, and a slip such as `1-99999999` is none that waits.
            if from == 0 || from > to || to > usize::from(u16::MAX) {
                return Err(wrong());
            }
            numbers.extend(from..=to);
        }
        Ok(Numbers(numbers))
    }
}

impl fmt::Display for Numbers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let numbers: Vec<String> = self.0.iter().map(ToString::to_string).collect();
        f.write_str(&numbers.join(","))
    }
}

/// A wish that gets no work, as a command takes it: `4: <why>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotBuilt {
    number: usize,
    why: String,
}

impl fmt::Display for NotBuilt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.number, self.why)
    }
}

impl FromStr for NotBuilt {
    type Err = SaysError;

    fn from_str(text: &str) -> Result<NotBuilt, SaysError> {
        let wrong = || SaysError::NotBuilt(text.to_owned());
        let (number, why) = text.split_once(':').ok_or_else(wrong)?;
        let number = number.trim().parse().map_err(|_| wrong())?;
        let why = why.one_line();
        match why.is_empty() {
            true => Err(wrong()),
            false => Ok(NotBuilt { number, why }),
        }
    }
}

/// A difference that stands, as a command names it: `d1`, or with its order `P-0001/d1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Named {
    order: Option<DecisionId>,
    number: usize,
}

impl FromStr for Named {
    type Err = SaysError;

    fn from_str(text: &str) -> Result<Named, SaysError> {
        let (order, rest) = of_order(text);
        let number = rest
            .strip_prefix('d')
            .and_then(|number| number.parse().ok());
        match number {
            Some(number) if number > 0 => Ok(Named { order, number }),
            _ => Err(SaysError::Named(text.to_owned())),
        }
    }
}

/// The order that `text` names before its first `/`, and the rest.
fn of_order(text: &str) -> (Option<DecisionId>, &str) {
    let text = text.trim();
    let named = text
        .split_once('/')
        .and_then(|(order, rest)| Some((order.parse().ok()?, rest.trim())));
    named.map_or((None, text), |(order, rest)| (Some(order), rest))
}

/// What will be otherwise, as a command takes it, each behind its order where several are spoken of: `P-0001/nothing`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Otherwise {
    order: Option<DecisionId>,
    what: OtherwiseWhat,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum OtherwiseWhat {
    /// Nothing.
    Nothing,
    /// One that stands already, by its number.
    Again(usize),
    /// A new one, from a sentence by its number or from a feature.
    New { on: String, instead: Instead },
}

impl fmt::Display for Otherwise {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(order) = self.order {
            write!(f, "{order}/")?;
        }
        match &self.what {
            OtherwiseWhat::Nothing => f.write_str(NOTHING),
            OtherwiseWhat::Again(number) => write!(f, "d{number}"),
            OtherwiseWhat::New {
                on,
                instead: Instead { proposed, why },
            } => write!(f, "{on}: {proposed}{WHY}{why}"),
        }
    }
}

impl FromStr for Otherwise {
    type Err = SaysError;

    fn from_str(text: &str) -> Result<Otherwise, SaysError> {
        let (order, rest) = of_order(text);
        if rest == NOTHING {
            return Ok(Otherwise {
                order,
                what: OtherwiseWhat::Nothing,
            });
        }
        if let Ok(named) = rest.parse::<Named>() {
            return Ok(Otherwise {
                order,
                what: OtherwiseWhat::Again(named.number),
            });
        }
        let new = || {
            let (on, said) = rest.split_once(':')?;
            let (proposed, why) = said.split_once(WHY)?;
            let [on, proposed, why] = [on, proposed, why].map(|text| text.one_line());
            let whole = ![&on, &proposed, &why].into_iter().any(String::is_empty);
            whole.then_some(OtherwiseWhat::New {
                on,
                instead: Instead { proposed, why },
            })
        };
        let what = new().ok_or_else(|| SaysError::Otherwise(text.to_owned()))?;
        Ok(Otherwise { order, what })
    }
}

/// A word on an order as a command gives it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Says {
    /// The sentences that the line of the decision holds.
    pub settled: Numbers,
    /// Those that ask for nothing.
    pub no_wish: Numbers,
    /// The wishes that get no work.
    pub not_built: Vec<NotBuilt>,
    /// The sentences that a further decision on the message takes.
    pub follows: Numbers,
    /// What will be otherwise.
    pub otherwise: Vec<Otherwise>,
    /// The differences that stand on the rows no more.
    pub dropped: Vec<Named>,
}

impl Says {
    /// Whether it says what will be otherwise.
    pub fn says_otherwise(&self) -> bool {
        !self.otherwise.is_empty()
            || !self.not_built.is_empty()
            || !self.dropped.is_empty()
    }

    /// Whether it says anything.
    pub fn is_empty(&self) -> bool {
        *self == Says::default()
    }

    /// What of it is on `order`, one of `among`: a part that names no order is on the only one, and `nothing` without one
    /// on each of which nothing else is said. Refused where a part names none of several, or an order that is not there.
    pub fn of(&self, order: DecisionId, among: &[DecisionId]) -> Result<Says, Refusal> {
        let only = among.len() == 1;
        let named = self
            .otherwise
            .iter()
            .filter_map(|one| one.order)
            .chain(self.dropped.iter().filter_map(|one| one.order));
        let named: BTreeSet<DecisionId> = named.collect();
        if let Some(stray) = named.iter().find(|named| !among.contains(named)) {
            return Err(Refusal::new(format!(
                "no row of this builds {stray}: leave it out"
            )));
        }
        let is_on =
            |named: Option<DecisionId>| named.map_or(only, |named| named == order);
        let bare = self
            .otherwise
            .iter()
            .any(|one| one.order.is_none() && one.what != OtherwiseWhat::Nothing)
            || self.dropped.iter().any(|one| one.order.is_none());
        if bare && !only {
            let among: Vec<String> = among.iter().map(ToString::to_string).collect();
            return Err(Refusal::new(format!(
                "these rows build several orders, {}: name the one before each difference, `{order}/d1` or `{order}/2: …`",
                among.join(", ")
            )));
        }
        let otherwise = self.otherwise.iter().filter(|one| match one.what {
            OtherwiseWhat::Nothing if one.order.is_none() => {
                only || !named.contains(&order)
            }
            _ => is_on(one.order),
        });
        Ok(Says {
            otherwise: otherwise.cloned().collect(),
            dropped: self
                .dropped
                .iter()
                .filter(|one| is_on(one.order))
                .copied()
                .collect(),
            ..self.clone()
        })
    }
}

/// A sentence of an order, or what the features leave of it, that has no place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenSentence<'w> {
    /// The number of its sentence.
    pub number: usize,
    /// What has no place.
    pub text: &'w str,
    /// Whether somebody said that a further decision takes it.
    pub follows: bool,
}

/// The plans on whose rows some differences can stand: those of the open tasks, and of each other task that one of the
/// differences names, where nothing is left to do.
#[derive(Clone, Debug, Default)]
pub struct DifferencePlans(Vec<(TaskId, bool, Arc<Plan>)>);

impl DifferencePlans {
    /// Those that `plan` reads of `tasks`, for `differences`.
    pub fn of<'d>(
        tasks: &[Arc<Task>],
        plan: impl Fn(&str) -> Result<Arc<Plan>, StoreError>,
        differences: impl IntoIterator<Item = &'d Difference>,
    ) -> Result<DifferencePlans, Refusal> {
        let named: BTreeSet<&TaskId> = differences
            .into_iter()
            .flat_map(|one| {
                let rows = one.rows.iter().map(|row| &row.task);
                rows.chain(one.features.iter().filter_map(|one| one.task.as_ref()))
            })
            .collect();
        let mut plans = Vec::new();
        for task in tasks {
            let id: TaskId = task.id.parse().map_err(Refusal::of)?;
            if task.open() || named.contains(&id) {
                plans.push((id, task.open(), plan(&task.id).map_err(Refusal::of)?));
            }
        }
        Ok(DifferencePlans(plans))
    }

    /// Whether `task` is one of the open ones.
    pub fn is_open(&self, task: &TaskId) -> bool {
        self.0.iter().any(|(id, open, _)| *open && id == task)
    }

    /// Each row, with whether something of it is left to do.
    fn rows(&self) -> impl Iterator<Item = (RowText, bool)> {
        self.0.iter().flat_map(|(task, open, plan)| {
            let rows = plan.every().iter();
            rows.map(move |row| (RowText::of(task, row), *open && row.open()))
        })
    }
}

impl Ledger {
    /// The words that the owner typed in the message, or on the line, that `order` stands on.
    pub fn typed(
        &self,
        order: &Decision,
        tasks: &(impl Tasks + ?Sized),
    ) -> Result<String, Refusal> {
        match (self.message_of(order), &order.word) {
            (Some(message), _) => Ok(message.own()),
            (None, Some(_)) => Ok(order.words.clone()),
            (None, None) => order.source.said(tasks, &order.words),
        }
    }

    /// The decisions in place now that stand on the same words as `order`, with `order` itself as it is given: on the same
    /// message, or on the same line of a task's file where no message is known of one of the two.
    pub(crate) fn beside_on_message<'l>(
        &'l self,
        order: &'l Decision,
    ) -> impl Iterator<Item = &'l Decision> {
        let same = move |other: &&Decision| {
            let known = [order, *other].map(|one| self.entry_of(one));
            let on_line = order.source.task().is_some()
                && other.source == order.source
                && known.contains(&None);
            other.id != order.id
                && (on_line || self.stands_on(other) == self.stands_on(order))
        };
        self.current().filter(same).chain([order])
    }

    /// The words on `order`, as they were given.
    pub fn words_on(&self, order: DecisionId) -> impl Iterator<Item = &WordGiven> {
        self.given.iter().filter(move |given| given.order == order)
    }

    /// The differences from `order`, as they were given.
    pub fn differences(&self, order: DecisionId) -> impl Iterator<Item = &Difference> {
        self.words_on(order).flat_map(|given| &given.otherwise)
    }

    /// The difference `id`.
    pub fn difference(&self, id: DifferenceId) -> Option<&Difference> {
        self.differences(id.order)
            .find(|difference| difference.id == id)
    }

    /// The owner's words that `difference` is from.
    pub fn words_behind<'l>(&'l self, difference: &'l Difference) -> Option<&'l str> {
        match &difference.on {
            On::Sentence(sentence) => Some(sentence),
            On::Feature(feature) => {
                let order = self.recorded(difference.id.order)?;
                Some(order.parts.get(feature).unwrap_or(&order.words))
            }
        }
    }

    /// Whether `reader` may have `difference`: their own text of the message holds the words that it is from.
    pub fn shows_difference(
        &self,
        difference: &Difference,
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> bool {
        let order = self.recorded(difference.id.order);
        let Some((order, words)) = order.zip(self.words_behind(difference)) else {
            return false;
        };
        let texts = self.texts(order, tasks, reader);
        texts.kept_by.is_none() && found(&texts.text, words).is_some()
    }

    /// `difference` on a line, as `reader` may have it: its id alone where the words that it is from are not theirs.
    pub fn difference_for(
        &self,
        difference: &Difference,
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> String {
        match self.shows_difference(difference, tasks, reader) {
            true => difference.to_string(),
            false => format!(
                "{}: it stays with those who may read the words that it is from",
                difference.id
            ),
        }
    }

    /// What of `typed`, the words that `order` stands on, no feature of a decision on them builds: each leftover, however
    /// short, since `not today` beside a wish changes it. A sentence that stands twice is built by one.
    fn leftover<'w>(
        &self,
        order: &Decision,
        typed: &'w str,
    ) -> Vec<(Sentence<'w>, &'w str)> {
        let points = self
            .beside_on_message(order)
            .flat_map(Decision::points)
            .filter_map(|point| point.words.map(str::to_owned));
        let parts: Vec<String> = points.collect();
        let parts = || parts.iter().map(String::as_str);
        let left = point::left(typed, parts(), Least::Any);
        let sentences = Sentence::all(typed);
        let pieces = |sentence: &Sentence<'_>| -> Vec<&'w str> {
            let at = sentence.text.as_ptr() as usize;
            let within = at..at + sentence.text.len();
            left.iter()
                .filter(|piece| within.contains(&(piece.as_ptr() as usize)))
                .copied()
                .collect()
        };
        let whole: BTreeSet<String> = sentences
            .iter()
            .filter(|sentence| pieces(sentence).is_empty())
            .map(|sentence| sentence.text.one_line())
            .collect();
        sentences
            .iter()
            .filter(|sentence| !whole.contains(&sentence.text.one_line()))
            .flat_map(|sentence| {
                pieces(sentence).into_iter().map(|piece| (*sentence, piece))
            })
            .collect()
    }

    /// The place that was given last to each sentence of the message that `order` stands on, by its words on one line.
    fn places(&self, order: &Decision) -> BTreeMap<String, Place> {
        let on: BTreeSet<DecisionId> =
            self.beside_on_message(order).map(|one| one.id).collect();
        let given = self.given.iter().filter(|given| on.contains(&given.order));
        given
            .flat_map(|given| &given.places)
            .map(|placed| (placed.sentence.one_line(), placed.place))
            .collect()
    }

    /// The sentences of `typed`, the words that `order` stands on, that have no place, with those that a further decision
    /// takes. `given` counts as said already. A wish that the owner wants built after all has lost its place.
    pub fn open_sentences<'w>(
        &self,
        order: &Decision,
        typed: &'w str,
        given: &[Placed],
        states: &DifferenceStates,
    ) -> Vec<OpenSentence<'w>> {
        let mut places = self.places(order);
        places.extend(
            given
                .iter()
                .map(|placed| (placed.sentence.one_line(), placed.place)),
        );
        let open = self.leftover(order, typed).into_iter();
        open.filter_map(|(sentence, text)| {
            let place = places.get(&sentence.text.one_line());
            let follows = match place {
                None => false,
                Some(Place::Settled | Place::NoWish) => return None,
                Some(Place::NotBuilt(id)) => match states.of(*id) {
                    DifferenceState::Refused => false,
                    _ => return None,
                },
                Some(Place::Follows) => true,
            };
            Some(OpenSentence {
                number: sentence.number,
                text,
                follows,
            })
        })
        .collect()
    }

    /// The orders that stand behind `row` at `moment`: each that names the row or one of its features.
    pub fn behind(
        &self,
        row: &RowText,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Vec<&Decision> {
        let names = |order: &&Decision| {
            let by_feature = order
                .points()
                .iter()
                .any(|point| row.features.contains(&point.feature.to_string()));
            by_feature
                || matches!(
                    order.reach.as_ref().map(Reach::level),
                    Some(Level::Task { task, rows })
                        if *task == row.row.task
                            && rows.iter().any(|name| name.to_string() == row.row.row)
                )
        };
        self.current()
            .filter(names)
            .filter(|order| !matches!(self.hold(order, moment), Hold::Over(_)))
            .collect()
    }

    /// Those of [`Ledger::behind`] that owe it a word, as they were recorded since one is asked for, and on which nobody gave a word for `row` with the text it has now.
    pub fn unsaid_on(
        &self,
        row: &RowText,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Vec<&Decision> {
        let mut orders = self.behind(row, moment);
        orders.retain(|order| {
            if !order.owes_word {
                return false;
            }
            let given = self.words_on(order.id).flat_map(|given| &given.rows);
            given.filter(|given| given.row == row.row).last() != Some(row)
        });
        orders
    }

    /// The differences from `order` that stand on `row`, whoever gave them, until a word for the row drops each.
    pub fn standing_on(&self, order: DecisionId, row: &RowText) -> Vec<&Difference> {
        self.differences(order)
            .filter(|difference| self.is_on(difference, row))
            .collect()
    }

    /// Whether `difference` stands on `row`.
    pub fn is_on(&self, difference: &Difference, row: &RowText) -> bool {
        let named = difference.rows.contains(&row.row)
            || difference
                .features
                .iter()
                .any(|feature| row.features.contains(&feature.to_string()));
        // The last word for the row that names it counts.
        self.words_on(difference.id.order)
            .filter(|given| given.is_for(&row.row))
            .fold(named, |stands, given| {
                let drops = given.dropped.contains(&difference.id);
                !drops && (stands || given.again.contains(&difference.id))
            })
    }

    /// The open rows of `plans` that `difference` stands on.
    pub fn touched(
        &self,
        difference: &Difference,
        plans: &DifferencePlans,
    ) -> Vec<Subtask> {
        let rows = plans
            .rows()
            .filter(|(row, open)| *open && self.is_on(difference, row));
        rows.map(|(row, _)| row.row).collect()
    }

    /// The typed words behind `order`, each sentence on a line with its number, as `reader` may have them.
    pub fn numbered_for(
        &self,
        order: &Decision,
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> Result<String, Refusal> {
        let typed = self.typed(order, tasks)?;
        let texts = self.texts(order, tasks, reader);
        let lines = Sentence::all(&typed).into_iter().map(|one| {
            let shown = match (&texts.kept_by, self.message_of(order)) {
                (None, Some(message)) => message.words_for(one.text, reader),
                (None, None) => one.text.to_owned(),
                (Some(_), _) if found(&texts.words, one.text).is_some() => {
                    one.text.to_owned()
                }
                (Some(task), _) => format!("[it stays with the members of {task}]"),
            };
            format!("{}. {}", one.number, shown.one_line())
        });
        Ok(lines.collect::<Vec<_>>().join("\n"))
    }

    /// Whether the owner's answer on `difference` still matters, by `plans`: a row that is over counts as one that dropped
    /// it, and one on a feature that no row names yet is needed by the first that will.
    pub fn is_needed(&self, difference: &Difference, plans: &DifferencePlans) -> bool {
        let Some(order) = self
            .recorded(difference.id.order)
            .filter(|order| self.stands(order.id) && !self.ended.contains_key(&order.id))
        else {
            return false;
        };
        if difference.not_built {
            let On::Sentence(sentence) = &difference.on else {
                return false;
            };
            let place = self.places(order).remove(&sentence.one_line());
            let parts = self.beside_on_message(order).flat_map(Decision::points);
            let parts: Vec<String> = parts
                .filter_map(|point| point.words.map(str::to_owned))
                .collect();
            let parts = parts.iter().map(String::as_str);
            let is_built = point::left(sentence, parts, Least::Any).is_empty();
            return place == Some(Place::NotBuilt(difference.id)) && !is_built;
        }
        if difference.rows.is_empty() && difference.features.is_empty() {
            return true;
        }
        let mut written = false;
        for (row, open) in plans.rows() {
            let features = difference.features.iter().map(ToString::to_string);
            let names = difference.rows.contains(&row.row)
                || features.into_iter().any(|one| row.features.contains(&one));
            written |= names;
            if open && self.is_on(difference, &row) {
                return true;
            }
        }
        !written && !difference.features.is_empty()
    }

    /// The word `says` on an order, signed `signature`. Refused where it names a sentence, a feature or a difference that is not there, leaves out one
    /// that stands on a row, gives one that stands already in the same words, or holds a credential.
    pub fn word(
        &self,
        WordOn { order, typed, rows }: WordOn<'_>,
        says: &Says,
        Signature { by, at }: Signature<'_>,
        approvals: &Approvals,
    ) -> Result<WordGiven, Refusal> {
        let sentences = Sentence::all(typed);
        let sentence = |number: usize| {
            let found = sentences.iter().find(|one| one.number == number);
            found.map(|one| one.text.to_owned()).ok_or_else(|| {
                Refusal::new(format!(
                    "{} has no sentence {number}: it has {}",
                    order.id,
                    sentences.len()
                ))
            })
        };
        let mut numbers = BTreeSet::new();
        let mut placed = |number: usize, place: Place| {
            if !numbers.insert(number) {
                return Err(Refusal::new(format!(
                    "sentence {number} gets two places: it has one"
                )));
            }
            let sentence = sentence(number)?;
            Ok(Placed { sentence, place })
        };
        let mut places = Vec::new();
        for (Numbers(numbers), place) in [
            (&says.settled, Place::Settled),
            (&says.no_wish, Place::NoWish),
            (&says.follows, Place::Follows),
        ] {
            for number in numbers {
                places.push(placed(*number, place)?);
            }
        }

        let mut next = self.differences(order.id).count();
        let mut id = || {
            next += 1;
            DifferenceId {
                order: order.id,
                number: next,
            }
        };
        let mut otherwise: Vec<Difference> = Vec::new();
        for NotBuilt { number, why } in &says.not_built {
            let id = id();
            let placed = placed(*number, Place::NotBuilt(id))?;
            otherwise.push(Difference {
                id,
                on: On::Sentence(placed.sentence.clone()),
                instead: Instead {
                    proposed: NO_WORK.to_owned(),
                    why: why.clone(),
                },
                rows: Vec::new(),
                features: Vec::new(),
                not_built: true,
            });
            places.push(placed);
        }
        let mut again = Vec::new();
        let mut nothing = false;
        for Otherwise { what, .. } in &says.otherwise {
            match what {
                OtherwiseWhat::Nothing => nothing = true,
                OtherwiseWhat::Again(number) => {
                    let difference = self.numbered(order.id, *number)?;
                    if rows.is_empty() {
                        return Err(Refusal::new(format!(
                            "{} stands already: a word names it again for a row alone",
                            difference.id
                        )));
                    }
                    again.push(difference.id);
                }
                OtherwiseWhat::New { on, instead } => {
                    let on = match on.parse() {
                        Ok(number) => On::Sentence(sentence(number)?),
                        Err(_) => On::Feature(order.feature_named(on)?),
                    };
                    otherwise.push(Difference {
                        id: id(),
                        features: match rows.is_empty() {
                            true => order.features_on(&on),
                            false => Vec::new(),
                        },
                        rows: rows.iter().map(|given| given.row.clone()).collect(),
                        on,
                        instead: instead.clone(),
                        not_built: false,
                    });
                }
            }
        }
        for new in &otherwise {
            let same = |old: &&Difference| {
                old.on == new.on
                    && old.instead.proposed.one_line() == new.instead.proposed.one_line()
            };
            if let Some(old) = self.differences(order.id).find(same) {
                // A wish that gets no work is asked once, so its second word says nothing new either.
                return Err(Refusal::new(format!(
                    "{} says so already. Name it, `--otherwise d{}`, or say it in other words where it is another",
                    old.id, old.id.number
                )));
            }
        }
        let dropped = says.dropped.iter().map(|named| {
            let difference = self.numbered(order.id, named.number)?;
            let stands = rows.iter().any(|row| self.is_on(difference, row));
            match stands {
                true => Ok(difference.id),
                false => Err(Refusal::new(format!(
                    "{} stands on none of the rows that this is for: name its row with `--row`",
                    difference.id
                ))),
            }
        });
        let dropped = dropped.collect::<Result<Vec<_>, Refusal>>()?;
        if let Some(both) = again.iter().find(|id| dropped.contains(id)) {
            return Err(Refusal::new(format!(
                "{both} is both named and dropped: it is one of them"
            )));
        }
        if nothing && !(otherwise.is_empty() && again.is_empty()) {
            return Err(Refusal::new(format!(
                "`{NOTHING}` stands alone: this names a difference too"
            )));
        }
        let unnamed: BTreeSet<DifferenceId> = rows
            .iter()
            .flat_map(|row| self.standing_on(order.id, row))
            .map(|one| one.id)
            .filter(|id| !again.contains(id) && !dropped.contains(id))
            .collect();
        if !unnamed.is_empty() {
            let unnamed: Vec<String> = unnamed.iter().map(ToString::to_string).collect();
            return Err(Refusal::new(format!(
                "{} stand on the rows, as `co decision show {} --said` prints. Name each: `--otherwise d1` where it stays, \
                 `--drop d1` where the row is built as {OWNER} said",
                unnamed.join(", "),
                order.id
            )));
        }
        for Difference { instead, .. } in &otherwise {
            approvals.clean(&format!("{}\n{}", instead.proposed, instead.why))?;
        }
        Ok(WordGiven {
            order: order.id,
            places,
            otherwise,
            again,
            dropped,
            rows: rows.to_vec(),
            by: by.to_owned(),
            at,
        })
    }

    fn numbered(&self, order: DecisionId, number: usize) -> Result<&Difference, Refusal> {
        let id = DifferenceId { order, number };
        self.difference(id)
            .ok_or_else(|| Refusal::new(format!("nobody gave a difference {id}")))
    }
}

impl Decision {
    /// The feature it asks for that `text` names, with its task or without.
    fn feature_named(&self, text: &str) -> Result<FeatureName, Refusal> {
        let named = FeatureName::from(text);
        let features = self.points().into_iter().map(|point| point.feature);
        let features = features
            .filter(|feature| match &named.task {
                Some(_) => **feature == named,
                None => feature.name == named.name,
            })
            .collect::<Vec<_>>();
        match features.as_slice() {
            [feature] => Ok((*feature).clone()),
            _ => Err(Refusal::new(format!(
                "`{text}` is neither the number of a sentence nor one feature that {} asks for",
                self.id
            ))),
        }
    }

    /// The features whose rows a difference on `on` stands on: those that build its words, else all that it asks for.
    fn features_on(&self, on: &On) -> Vec<FeatureName> {
        let all = || self.points().into_iter().map(|point| point.feature.clone());
        match on {
            On::Feature(feature) => vec![feature.clone()],
            On::Sentence(sentence) => {
                let touches = |feature: &FeatureName| {
                    self.parts.get(feature).is_some_and(|part| {
                        found(part, sentence).is_some()
                            || found(sentence, part).is_some()
                            || found(&self.words, part)
                                .zip(found(&self.words, sentence))
                                .is_some_and(|(a, b)| a.start < b.end && b.start < a.end)
                    })
                };
                let building: Vec<FeatureName> = all().filter(touches).collect();
                match building.is_empty() {
                    true => all().collect(),
                    false => building,
                }
            }
        }
    }
}
