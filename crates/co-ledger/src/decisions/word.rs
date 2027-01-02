//! The word on an order of the owner's, given before its work: a place for each sentence that the owner typed, and each
//! thing that will be otherwise than the words. What stands open, and on which rows a difference stands, is computed from the
//! log and never stored.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    iter,
    str::FromStr,
    sync::Arc,
};

use co_core::{
    Approvals,
    At,
    ClosedTasks,
    DecisionId,
    DifferenceId,
    FindingId,
    Instead,
    OneLine as _,
    PointId,
    Refusal,
    Refuses,
    TaskId,
    company::OWNER,
};
use co_store::{
    Plan,
    Row as PlanRow,
    difference::{
        DifferenceStand,
        DifferenceState,
        DifferenceStates,
    },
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
    Before,
    Clean as _,
    Decision,
    Explained,
    Hold,
    Ledger,
    Level,
    Line,
    Met,
    Moment,
    Reach,
    Reader,
    Reply,
    Row,
    RowWork,
    Texts,
    message::{
        Kept,
        Message,
    },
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
    /// What no feature built of it then, which the place covers: more that is left later is open.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
}

impl Placed {
    fn covers(&self, text: &str) -> bool {
        self.left.iter().any(|left| found(left, text).is_some())
    }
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
    /// The rows that it was given for; none for one on the order itself, which stands on the rows of its features.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<Subtask>,
    /// Whether it is a wish that gets no work, which stands on no row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_built: bool,
    /// The older decision that is said to settle it in the place of a question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Before>,
    /// The reader's finding in whose place it stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finding: Option<FindingId>,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Instead { proposed, why } = &self.instead;
        let on = match &self.on {
            On::Sentence(sentence) => format!("\"{}\"", sentence.one_line()),
            On::Feature(feature) => feature.to_string(),
        };
        write!(f, "{}, {on}: {proposed}{WHY}{why}", self.id)?;
        match &self.by {
            Some(before) => write!(f, "; by {before}"),
            None => Ok(()),
        }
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
    /// The reader's findings that it calls no difference.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub same: Vec<Explained>,
    /// The findings that a difference which stood there already answers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub met: Vec<Met>,
    /// The rows that it was given for; none for one on the order itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<RowText>,
    /// Who gave it.
    pub by: String,
    /// When.
    pub at: At,
}

impl WordGiven {
    /// The findings that it answers: by a difference given in their place, as no difference, and by one that stood there already.
    pub fn answered(&self) -> impl Iterator<Item = FindingId> {
        let given = self.otherwise.iter().filter_map(|one| one.finding);
        given.chain(self.replies().map(|(finding, _)| finding))
    }

    /// The findings that it answers without a difference in their place, each with what it says of it.
    pub fn replies(&self) -> impl Iterator<Item = (FindingId, Reply<'_>)> {
        let same = self.same.iter();
        let same = same.map(|one| (one.finding, Reply::Same(&one.why)));
        let met = self.met.iter();
        same.chain(met.map(|one| (one.finding, Reply::Met(one.difference))))
    }

    /// A word on `order` that says nothing yet.
    pub(crate) fn on(
        order: DecisionId,
        Signature { by, at }: Signature<'_>,
    ) -> WordGiven {
        WordGiven {
            order,
            places: Vec::new(),
            otherwise: Vec::new(),
            again: Vec::new(),
            dropped: Vec::new(),
            same: Vec::new(),
            met: Vec::new(),
            rows: Vec::new(),
            by: by.to_owned(),
            at,
        }
    }

    /// The line of the log that records it.
    pub fn line(&self) -> Line {
        Line {
            v: Version,
            row: Row::Said(Box::new(self.clone())),
        }
    }

    /// The sentences that it says ask for nothing or are held by the decision's line, for who confirms that and reads `typed`: one on
    /// a line.
    pub fn without_work(&self, typed: &TypedFor<'_, '_>) -> Vec<String> {
        let places = self.places.iter().filter_map(|placed| {
            let place = match placed.place {
                Place::Settled => "settled by its line",
                Place::NoWish => "asks for nothing",
                Place::NotBuilt(_) | Place::Follows => return None,
            };
            Some(format!("- {place}: {}", typed.shown(&placed.sentence)))
        });
        places.collect()
    }

    /// Whether `difference`, which `stands` before it, stands after it.
    fn leaves(&self, difference: DifferenceId, stands: bool) -> bool {
        !self.dropped.contains(&difference)
            && (stands || self.again.contains(&difference))
    }

    /// What of it is on `row` alone: of the differences that it names, those which stand there in `ledger`.
    fn on_row(&self, ledger: &Ledger, row: &RowText) -> WordGiven {
        let on_row = |ids: &[DifferenceId]| {
            let ids = ids.iter().copied();
            ids.filter(|id| ledger.has_on(*id, row)).collect()
        };
        WordGiven {
            places: Vec::new(),
            otherwise: Vec::new(),
            again: on_row(&self.again),
            dropped: on_row(&self.dropped),
            same: Vec::new(),
            met: Vec::new(),
            rows: vec![row.clone()],
            ..self.clone()
        }
    }

    /// The words that a write records for it, one on the order itself beside `built`, the rows of `ledger` that are written with it: its
    /// own, then one for each of these with what of it is on that row. What is dropped on one of them stays for the others.
    pub fn with_rows(&self, ledger: &Ledger, built: &[RowText]) -> Vec<WordGiven> {
        let on_rows = built.iter().map(|row| self.on_row(ledger, row));
        let on_none =
            |id: &DifferenceId| !built.iter().any(|row| ledger.has_on(*id, row));
        let own = WordGiven {
            dropped: self.dropped.iter().copied().filter(on_none).collect(),
            ..self.clone()
        };
        iter::once(own).chain(on_rows).collect()
    }

    /// The words that a write of its rows records for it, where nobody named the row that each difference is meant for: one for each row,
    /// with those that stand there. Of a single row it is the word as given. Refused where one stands on none of several rows.
    pub fn by_row(self, ledger: &Ledger) -> Result<Vec<WordGiven>, Refusal> {
        if self.rows.len() < 2 {
            return Ok(vec![self]);
        }
        let rows = self.rows.iter().map(|row| self.on_row(ledger, row));
        let mut words: Vec<WordGiven> = rows.collect();
        let is_lost =
            |id: &&DifferenceId| !words.iter().any(|word| word.again.contains(id));
        if let Some(id) = self.again.iter().find(is_lost) {
            return Err(Refusal::new(format!(
                "{id} stands on none of these {} rows: leave it out here, then name its row, `co decision word {} --row <task/row> \
                 --otherwise d{}`",
                words.len(),
                id.order,
                id.number
            )));
        }
        if let Some(first) = words.first_mut() {
            first.places = self.places;
            first.otherwise = self.otherwise;
            first.same = self.same;
            first.met = self.met;
        }
        Ok(words)
    }

    pub(crate) fn is_for(&self, row: &Subtask) -> bool {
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
    /// What of it the word is for.
    pub part: WordFor<'a>,
    /// How the order's differences stand with the owner; none where nobody told it here.
    pub told: Option<&'a DifferenceStates>,
}

/// What of an order a word is for.
#[derive(Clone, Copy, Debug)]
pub enum WordFor<'a> {
    /// These rows of it.
    Rows(&'a [RowText]),
    /// The order itself, and the rows to come.
    Order {
        /// The rows that are written with the word, whose differences it names too.
        built: &'a [RowText],
        /// The plans on whose rows the order's differences can stand.
        plans: &'a DifferencePlans,
    },
}

impl<'a> WordFor<'a> {
    /// The rows that it is for alone; none for the order itself.
    fn rows(self) -> &'a [RowText] {
        match self {
            WordFor::Rows(rows) => rows,
            WordFor::Order { .. } => &[],
        }
    }

    /// The rows whose differences it names.
    fn named(self) -> &'a [RowText] {
        match self {
            WordFor::Rows(rows) => rows,
            WordFor::Order { built, .. } => built,
        }
    }
}

/// The words that the owner typed behind an order, as one reader may have them.
pub struct TypedFor<'a, 'r> {
    message: Option<&'a Message>,
    texts: Texts,
    reader: &'a Reader<'r>,
}

impl TypedFor<'_, '_> {
    /// `words`, a part of them, on one line.
    pub fn shown(&self, words: &str) -> String {
        let shown = match (&self.texts.kept_by, self.message) {
            (None, Some(message)) => message.words_for(words, self.reader),
            (None, None) => words.to_owned(),
            (Some(_), _) if found(&self.texts.words, words).is_some() => words.to_owned(),
            (Some(task), _) => format!("[it stays with the members of {task}]"),
        };
        shown.one_line()
    }

    /// What `open` leaves, or its whole sentence where the reader may not have that.
    pub fn open(&self, open: &OpenSentence<'_>) -> String {
        let (whole, text) = (self.shown(open.whole), open.text.one_line());
        match whole.contains(&text) {
            true => text,
            false => whole,
        }
    }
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
        "`{0}` says not what will be otherwise: write `{NOTHING}`, `d1` for one that stands, `f1: d1` where that says what the reader found, or \
         `<number of the sentence, or feature>: <what comes instead>{WHY}<why>`"
    )]
    Otherwise(String),
    /// It names no older decision with its words.
    #[error(
        "`{0}` names no older decision: write `P-0001=<the owner's words there>; fits: <why they fit>`"
    )]
    Before(String),
    /// It answers no finding.
    #[error(
        "`{0}` answers no finding: write `f1: <why it is no difference>`, or with its order `P-0001/f1: …`"
    )]
    Explains(String),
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
    by: Option<Before>,
}

/// Sentences that are settled, as a command takes them: `1,3` by the line of their decision, `1,3=P-0001: <its words>; fits: <why>`
/// by an older one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settled {
    numbers: Numbers,
    by: Option<Before>,
}

impl fmt::Display for Settled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.numbers.fmt(f)?;
        match &self.by {
            Some(before) => write!(f, "={}", before.to_string().replacen('=', ": ", 1)),
            None => Ok(()),
        }
    }
}

impl FromStr for Settled {
    type Err = SaysError;

    fn from_str(text: &str) -> Result<Settled, SaysError> {
        let (numbers, by) = match text.split_once('=') {
            Some((numbers, by)) => (numbers, Some(by)),
            None => (text, None),
        };
        // The numbers took the `=`, so a colon stands behind the decision.
        let by = by.map(|by| by.replacen(':', "=", 1).parse()).transpose()?;
        Ok(Settled {
            numbers: numbers.parse()?,
            by,
        })
    }
}

impl fmt::Display for NotBuilt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.number, self.why)?;
        match &self.by {
            Some(before) => write!(f, "; by {before}"),
            None => Ok(()),
        }
    }
}

impl FromStr for NotBuilt {
    type Err = SaysError;

    fn from_str(text: &str) -> Result<NotBuilt, SaysError> {
        let wrong = || SaysError::NotBuilt(text.to_owned());
        let (text, by) = Before::behind(text)?;
        let (number, why) = text.split_once(':').ok_or_else(wrong)?;
        let number = number.trim().parse().map_err(|_| wrong())?;
        let why = why.one_line();
        match why.is_empty() {
            true => Err(wrong()),
            false => Ok(NotBuilt { number, why, by }),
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
        match numbered('d', rest) {
            Some(number) => Ok(Named { order, number }),
            None => Err(SaysError::Named(text.to_owned())),
        }
    }
}

/// The number behind `mark` in `text`, which holds nothing else: `d1`.
fn numbered(mark: char, text: &str) -> Option<usize> {
    let number = text.trim().strip_prefix(mark)?.parse().ok()?;
    (number > 0).then_some(number)
}

/// That a finding of the reader's is no difference, as a command takes it: `f1: <why>`, or with its order `P-0001/f1: <why>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Explains {
    order: Option<DecisionId>,
    pub(crate) number: usize,
    pub(crate) why: String,
}

impl fmt::Display for Explains {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(order) = self.order {
            write!(f, "{order}/")?;
        }
        write!(f, "f{}: {}", self.number, self.why)
    }
}

impl FromStr for Explains {
    type Err = SaysError;

    fn from_str(text: &str) -> Result<Explains, SaysError> {
        let (order, rest) = of_order(text);
        let read = || {
            let (number, why) = rest.split_once(':')?;
            let why = why.one_line();
            let number = numbered('f', number)?;
            (!why.is_empty()).then_some(Explains { order, number, why })
        };
        read().ok_or_else(|| SaysError::Explains(text.to_owned()))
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
    /// That one which stands already, by its number, says what the reader found.
    Meets {
        /// The finding, by its number.
        finding: usize,
        /// The difference, by its number.
        difference: usize,
    },
    /// A new one, from a sentence by its number or from a feature.
    New {
        on: String,
        instead: Instead,
        by: Option<Before>,
    },
}

impl fmt::Display for Otherwise {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(order) = self.order {
            write!(f, "{order}/")?;
        }
        match &self.what {
            OtherwiseWhat::Nothing => f.write_str(NOTHING),
            OtherwiseWhat::Again(number) => write!(f, "d{number}"),
            OtherwiseWhat::Meets {
                finding,
                difference,
            } => write!(f, "f{finding}: d{difference}"),
            OtherwiseWhat::New {
                on,
                instead: Instead { proposed, why },
                by,
            } => {
                write!(f, "{on}: {proposed}{WHY}{why}")?;
                match by {
                    Some(before) => write!(f, "; by {before}"),
                    None => Ok(()),
                }
            }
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
        let meets = || {
            let (finding, difference) = rest.split_once(':')?;
            Some(OtherwiseWhat::Meets {
                finding: numbered('f', finding)?,
                difference: numbered('d', difference)?,
            })
        };
        if let Some(what) = meets() {
            return Ok(Otherwise { order, what });
        }
        let (rest, by) = Before::behind(rest)?;
        let new = || {
            let (on, said) = rest.split_once(':')?;
            let (proposed, why) = said.split_once(WHY)?;
            let [on, proposed, why] = [on, proposed, why].map(|text| text.one_line());
            let whole = ![&on, &proposed, &why].into_iter().any(String::is_empty);
            whole.then_some(OtherwiseWhat::New {
                on,
                instead: Instead { proposed, why },
                by,
            })
        };
        let what = new().ok_or_else(|| SaysError::Otherwise(text.to_owned()))?;
        Ok(Otherwise { order, what })
    }
}

/// A word on an order as a command gives it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Says {
    /// The sentences that the line of the decision holds, or an older decision that is named.
    pub settled: Vec<Settled>,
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
    /// The reader's findings that are no difference.
    pub same: Vec<Explains>,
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
            .chain(self.dropped.iter().filter_map(|one| one.order))
            .chain(self.same.iter().filter_map(|one| one.order));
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
            || self.dropped.iter().any(|one| one.order.is_none())
            || self.same.iter().any(|one| one.order.is_none());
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
            same: self
                .same
                .iter()
                .filter(|one| is_on(one.order))
                .cloned()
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
    /// Its sentence.
    pub whole: &'w str,
    /// What has no place.
    pub text: &'w str,
    /// Whether somebody said that a further decision takes it.
    pub follows: bool,
    /// The difference that gave it its place, where an older decision is said to settle it and does not yet or no more.
    pub unsettled: Option<DifferenceId>,
}

/// The plans on whose rows some differences can stand: those of the open tasks, and of each other task that one of the
/// differences names, where nothing is left to do.
#[derive(Clone, Debug, Default)]
pub struct DifferencePlans(Vec<(Arc<Task>, TaskId, Arc<Plan>)>);

impl DifferencePlans {
    /// Those that `plan` reads of `tasks`, for `differences` of `ledger`.
    pub fn of<'d>(
        ledger: &Ledger,
        tasks: &[Arc<Task>],
        plan: impl Fn(&str) -> Result<Arc<Plan>, StoreError>,
        differences: impl IntoIterator<Item = &'d Difference>,
    ) -> Result<DifferencePlans, Refusal> {
        let named: BTreeSet<TaskId> = differences
            .into_iter()
            .flat_map(|one| {
                let rows = one.rows.iter().map(|row| row.task.clone());
                let features = ledger.features_of(one).into_iter();
                rows.chain(features.filter_map(|one| one.task))
            })
            .collect();
        let mut plans = Vec::new();
        for task in tasks {
            let id: TaskId = task.id.parse().map_err(Refusal::of)?;
            if task.open() || named.contains(&id) {
                plans.push((Arc::clone(task), id, plan(&task.id).map_err(Refusal::of)?));
            }
        }
        Ok(DifferencePlans(plans))
    }

    /// Whether `task` is one of the open ones.
    pub fn is_open(&self, task: &TaskId) -> bool {
        self.0.iter().any(|(one, id, _)| one.open() && id == task)
    }

    /// Each row, with whether something of it is left to do.
    fn rows(&self) -> impl Iterator<Item = (RowText, bool)> {
        self.0.iter().flat_map(|(task, id, plan)| {
            let rows = plan.every().iter();
            rows.map(move |row| (RowText::of(id, row), task.open() && row.open()))
        })
    }

    /// Those that `is_on` picks. The repositories of one cost a look at every request of its task.
    fn works(&self, is_on: impl Fn(&RowText) -> bool) -> Works {
        let mut works = Works::default();
        for (task, id, plan) in &self.0 {
            let rows = plan.every().iter();
            for row in rows.filter(|row| is_on(&RowText::of(id, row))) {
                match task.open() && row.open() {
                    true => works.open.push(RowWork::of(id, task, row)),
                    false => works.done = true,
                }
            }
        }
        works
    }
}

/// The rows that a difference stands on.
#[derive(Clone, Debug, Default)]
pub(crate) struct Works {
    /// Those with something left to do.
    pub(crate) open: Vec<RowWork>,
    /// Whether there are others, those of a closed task among them.
    pub(crate) done: bool,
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

    /// The sentences of `order` that a word on it placed, in the order first named, each with its last place.
    pub fn placed(&self, order: DecisionId) -> Vec<(&str, Place)> {
        let mut placed: Vec<(&str, Place)> = Vec::new();
        for Placed {
            sentence, place, ..
        } in self.words_on(order).flat_map(|given| &given.places)
        {
            match placed
                .iter_mut()
                .find(|(known, _)| *known == sentence.as_str())
            {
                Some((_, last)) => *last = *place,
                None => placed.push((sentence, *place)),
            }
        }
        placed
    }

    /// The differences from `order`, as they were given.
    pub fn differences(&self, order: DecisionId) -> impl Iterator<Item = &Difference> {
        self.words_on(order).flat_map(|given| &given.otherwise)
    }

    /// Whether somebody gave a difference from an order in place, so that how it stands has to be known.
    pub fn has_differences(&self) -> bool {
        let differs = |given: &&WordGiven| !given.otherwise.is_empty();
        self.given
            .iter()
            .filter(differs)
            .any(|given| self.stands(given.order))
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

    /// Whether `reader` may have `difference`: their own texts of the messages hold the words that it is from, and those of the
    /// older decision that is said to settle it. One in the place of a finding is theirs where that is.
    pub fn shows_difference(
        &self,
        difference: &Difference,
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> bool {
        !self
            .hidden_from([difference.id], tasks, reader)
            .contains(&difference.id)
    }

    /// Those of `differences` that `reader` may not have, or that nobody gave.
    pub fn hidden_from(
        &self,
        differences: impl IntoIterator<Item = DifferenceId>,
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> BTreeSet<DifferenceId> {
        let mut texts: BTreeMap<DecisionId, Texts> = BTreeMap::new();
        let is_hidden = |id: &DifferenceId| {
            // In the place of a finding it says what the row's plan does.
            let of_finding = self.difference(*id).and_then(|one| one.finding);
            if of_finding.is_some_and(|finding| {
                let found = self.finding(finding);
                found.is_none_or(|(_, one)| !self.shows_finding(one, tasks, reader))
            }) {
                return true;
            }
            let words = self.difference(*id).and_then(|one| self.words_behind(one));
            let Some((order, words)) = self.recorded(id.order).zip(words) else {
                return true;
            };
            let mut lacks = |decision: &Decision, words: &str| {
                let texts = texts
                    .entry(decision.id)
                    .or_insert_with(|| self.texts(decision, tasks, reader));
                texts.kept_by.is_some() || found(&texts.text, words).is_none()
            };
            let older = self.difference(*id).and_then(|one| {
                let before = one.by.as_ref()?;
                Some((self.recorded(before.decision)?, before.words.as_str()))
            });
            lacks(order, words) || older.is_some_and(|(older, words)| lacks(older, words))
        };
        differences.into_iter().filter(is_hidden).collect()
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
    fn places(&self, order: &Decision) -> BTreeMap<String, &Placed> {
        let on: BTreeSet<DecisionId> =
            self.beside_on_message(order).map(|one| one.id).collect();
        let given = self.given.iter().filter(|given| on.contains(&given.order));
        given
            .flat_map(|given| &given.places)
            .map(|placed| (placed.sentence.one_line(), placed))
            .collect()
    }

    /// The differences from `order` and from each other order on its message: what a word on it is held against.
    pub fn differences_beside<'l>(
        &'l self,
        order: &'l Decision,
    ) -> impl Iterator<Item = &'l Difference> {
        self.beside_on_message(order)
            .flat_map(|one| self.differences(one.id))
    }

    /// Why what `old` proposes is not proposed anew with an older decision behind it, where the owner's answers are `told`; none
    /// while the owner was not asked about it and no second person doubts it.
    fn keeps_answer(
        &self,
        old: &Difference,
        told: Option<&DifferenceStates>,
    ) -> Option<String> {
        let id = old.id;
        if self.fits_of(id).is_some_and(|fits| fits.doubt.is_some()) {
            return Some(format!(
                "{id} says so already, and a second person doubts it"
            ));
        }
        match told.map(|told| told.of(id)) {
            Some(DifferenceState::NotAsked) => None,
            Some(state) => Some(format!("{id} says so already: {state}")),
            None => Some(format!(
                "{id} says so already, and whether {OWNER} is asked about it is not known here: `co decision word {}` takes an older \
                 decision for it while the daemon answers",
                id.order
            )),
        }
    }

    /// Whether `difference` is a wish without work whose sentence was given another place since.
    pub fn is_replaced(&self, difference: &Difference) -> bool {
        let (true, On::Sentence(sentence), Some(order)) = (
            difference.not_built,
            &difference.on,
            self.recorded(difference.id.order),
        ) else {
            return false;
        };
        let placed = self.places(order).remove(&sentence.one_line());
        placed.is_some_and(|placed| placed.place != Place::NotBuilt(difference.id))
    }

    /// Why sentence `number` keeps the place that `held` gives it, where the owner's answers are `told`; none where another may take
    /// it: an older decision was named for it, and the owner has no question about that or gave no yes.
    fn keeps_place(
        &self,
        number: usize,
        held: DifferenceId,
        new: Place,
        told: Option<&DifferenceStates>,
    ) -> Option<String> {
        let by_older = self.difference(held).is_some_and(|one| one.by.is_some());
        match (by_older, told.map(|told| told.of(held))) {
            (false, _) => Some(match new {
                // A wish that gets no work is asked once, and its place stands.
                Place::NotBuilt(_) => {
                    format!("{held} says so already: leave sentence {number} out")
                }
                _ => format!(
                    "sentence {number} is a wish, and {held} asks {OWNER} whether it stays without work: only a feature that builds it \
                     takes that back"
                ),
            }),
            (true, None) => Some(format!(
                "sentence {number} has its place by {held}, and whether {OWNER} is asked about that is not known here: `co decision \
                 word {}` gives it another while the daemon answers",
                held.order
            )),
            (true, Some(DifferenceState::NotAsked | DifferenceState::Refused)) => None,
            (true, Some(state)) => Some(format!(
                "sentence {number} keeps its place by {held}: {state}"
            )),
        }
    }

    /// The sentences of `typed`, the words that `order` stands on, that have no place, with those that a further decision
    /// takes. A place covers what was left of its sentence when it was given. `given` counts as said already, and `stands` tells how
    /// each difference stands. A wish that the owner wants built after all has lost its place.
    pub fn open_sentences<'w>(
        &self,
        order: &Decision,
        typed: &'w str,
        given: &[Placed],
        stands: impl Fn(DifferenceId) -> DifferenceStand,
    ) -> Vec<OpenSentence<'w>> {
        let mut places = self.places(order);
        places.extend(
            given
                .iter()
                .map(|placed| (placed.sentence.one_line(), placed)),
        );
        let open = self.leftover(order, typed).into_iter();
        open.filter_map(|(sentence, text)| {
            let placed = places.get(&sentence.text.one_line());
            let covers = placed.filter(|placed| placed.covers(text));
            let (follows, unsettled) = match covers.map(|placed| placed.place) {
                None => (false, None),
                Some(Place::Settled | Place::NoWish) => return None,
                Some(Place::NotBuilt(id)) => {
                    match stands(id) {
                        DifferenceStand::Asked(DifferenceState::Refused) => (false, None),
                        // An older decision gives a place only once it goes ahead. A wish without work holds no row while the owner is asked.
                        DifferenceStand::Unconfirmed | DifferenceStand::Lapsed => {
                            (false, Some(id))
                        }
                        DifferenceStand::Asked(_) | DifferenceStand::Settled => {
                            return None
                        }
                    }
                }
                Some(Place::Follows) => (true, None),
            };
            Some(OpenSentence {
                number: sentence.number,
                whole: sentence.text,
                text,
                follows,
                unsettled,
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
        self.current()
            .filter(|order| order.is_behind(row))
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
        orders.retain(|order| self.owes(order, row));
        orders
    }

    /// Whether `order` owes `row` a word on the text that it has now.
    pub(crate) fn owes(&self, order: &Decision, row: &RowText) -> bool {
        let given = self.words_on(order.id).flat_map(|given| &given.rows);
        order.owes_word && given.filter(|given| given.row == row.row).last() != Some(row)
    }

    /// The differences from `order` that stand on `row`, whoever gave them, until a word for the row drops each.
    pub fn standing_on(&self, order: DecisionId, row: &RowText) -> Vec<&Difference> {
        self.differences(order)
            .filter(|difference| self.is_on(difference, row))
            .collect()
    }

    /// The features on whose rows `difference` stands, as its order asks for them now; none for one that was given for certain rows,
    /// for a wish without work, for one on a feature that the order asks for no more, and for one that a word on the order dropped.
    fn features_of(&self, difference: &Difference) -> Vec<FeatureName> {
        if difference.not_built || !difference.rows.is_empty() {
            return Vec::new();
        }
        // The last word on the order itself that names it counts for the rows to come.
        let on_order = self
            .words_on(difference.id.order)
            .filter(|given| given.rows.is_empty());
        if !on_order.fold(true, |stands, given| given.leaves(difference.id, stands)) {
            return Vec::new();
        }
        let order = self.recorded(difference.id.order);
        order.map_or_else(Vec::new, |order| order.features_on(&difference.on))
    }

    /// The points of its order that `difference` is about: those whose features build its words.
    pub(crate) fn points_about(&self, difference: &Difference) -> Vec<PointId> {
        let Some(order) = self.recorded(difference.id.order) else {
            return Vec::new();
        };
        let features = order.features_on(&difference.on);
        let points = order.points().into_iter();
        points
            .filter(|point| features.contains(point.feature))
            .map(|point| point.id)
            .collect()
    }

    /// Whether `difference` stands on `row`.
    pub fn is_on(&self, difference: &Difference, row: &RowText) -> bool {
        self.is_named_on(difference, &self.features_of(difference), row)
    }

    /// Whether the difference `id` is there and stands on `row`.
    pub(crate) fn has_on(&self, id: DifferenceId, row: &RowText) -> bool {
        self.difference(id).is_some_and(|one| self.is_on(one, row))
    }

    /// Whether `difference` stands on `row`, `features` being those on whose rows it stands.
    fn is_named_on(
        &self,
        difference: &Difference,
        features: &[FeatureName],
        row: &RowText,
    ) -> bool {
        let named = difference.names(features, row);
        // The last word for the row that names it counts.
        self.words_on(difference.id.order)
            .filter(|given| given.is_for(&row.row))
            .fold(named, |stands, given| given.leaves(difference.id, stands))
    }

    /// Whether something rests on `difference`: an open row of `plans` that it stands on, or one still to come, where no row builds its
    /// features yet.
    fn is_rested_on(&self, difference: &Difference, plans: &DifferencePlans) -> bool {
        let features = self.features_of(difference);
        let mut written = false;
        for (row, open) in plans.rows() {
            written |= difference.names(&features, &row);
            if open && self.is_named_on(difference, &features, &row) {
                return true;
            }
        }
        !written && !features.is_empty()
    }

    /// The open rows of `plans` that `difference` stands on.
    pub fn touched(
        &self,
        difference: &Difference,
        plans: &DifferencePlans,
    ) -> Vec<Subtask> {
        let rows = self.touched_works(difference, plans).into_iter();
        rows.map(|row| row.text.row).collect()
    }

    /// The same, each row with its text and its repositories.
    pub fn touched_works(
        &self,
        difference: &Difference,
        plans: &DifferencePlans,
    ) -> Vec<RowWork> {
        self.works_of(difference, plans).open
    }

    /// The rows of `plans` that `difference` stands on.
    pub(crate) fn works_of(
        &self,
        difference: &Difference,
        plans: &DifferencePlans,
    ) -> Works {
        let features = self.features_of(difference);
        plans.works(|row| self.is_named_on(difference, &features, row))
    }

    /// Whether `difference` was given for rows, or from an order that ever asked for a feature: without a row it then stands nowhere.
    pub(crate) fn is_for_rows(&self, difference: &Difference) -> bool {
        let order = self.recorded(difference.id.order);
        !difference.not_built
            && (!difference.rows.is_empty()
                || order.is_some_and(|order| !order.named.is_empty()))
    }

    /// Every difference that an older decision is said to settle.
    pub fn all_by_older(&self) -> impl Iterator<Item = &Difference> {
        let all = self.given.iter().flat_map(|given| &given.otherwise);
        all.filter(|one| one.by.is_some())
    }

    /// The words that the owner typed behind `order`, for `reader`.
    pub fn typed_for<'a, 'r>(
        &'a self,
        order: &'a Decision,
        tasks: &(impl Tasks + ?Sized),
        reader: &'a Reader<'r>,
    ) -> TypedFor<'a, 'r> {
        TypedFor {
            message: self.message_of(order),
            texts: self.texts(order, tasks, reader),
            reader,
        }
    }

    /// The marks on `text`, which tells of `difference`, for each task of `closed` with whose members the words that it is from stay, or
    /// the finding in whose place it is.
    pub fn kept_about(
        &self,
        difference: &Difference,
        text: &str,
        tasks: &(impl Tasks + ?Sized),
        closed: ClosedTasks,
    ) -> Vec<Kept> {
        let anybody = Reader::anybody(closed);
        let order = self.recorded(difference.id.order);
        let older = difference.by.as_ref().and_then(|before| {
            Some((self.recorded(before.decision)?, before.words.as_str()))
        });
        let behind = order.zip(self.words_behind(difference)).into_iter();
        let found = difference.finding.and_then(|id| self.finding(id));
        let found = found.map(|(read, _)| read.row.row.task.as_str());
        let of: BTreeSet<TaskId> = behind
            .chain(older)
            .flat_map(|(decision, words)| {
                let marked = self.message_of(decision).into_iter().flat_map(|message| {
                    let hidden = anybody.hidden(&message.kept);
                    hidden.filter(|kept| message.without(words, &[*kept]) != words)
                });
                let mut of: Vec<TaskId> = marked.map(|kept| kept.task.clone()).collect();
                of.extend(self.texts(decision, tasks, &anybody).kept_by);
                of
            })
            .chain(anybody.kept_from(found))
            .collect();
        of.into_iter()
            .map(|task| Kept {
                task,
                words: text.to_owned(),
            })
            .collect()
    }

    /// The typed words behind `order`, each sentence on a line with its number, as `reader` may have them.
    pub fn numbered_for(
        &self,
        order: &Decision,
        tasks: &(impl Tasks + ?Sized),
        reader: &Reader<'_>,
    ) -> Result<String, Refusal> {
        let typed = self.typed(order, tasks)?;
        let shown = self.typed_for(order, tasks, reader);
        let lines = Sentence::all(&typed)
            .into_iter()
            .map(|one| format!("{}. {}", one.number, shown.shown(one.text)));
        Ok(lines.collect::<Vec<_>>().join("\n"))
    }

    /// Whether the owner's answer on `difference` still matters at `moment`, by `plans`: nothing of an order that is over does, a row
    /// that is over counts as one that dropped it, and one on a feature that no row names yet is needed by the first that will.
    pub fn is_needed(
        &self,
        difference: &Difference,
        plans: &DifferencePlans,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> bool {
        let Some(order) = self
            .recorded(difference.id.order)
            .filter(|order| !matches!(self.hold(order, moment), Hold::Over(_)))
        else {
            return false;
        };
        if difference.not_built {
            let On::Sentence(sentence) = &difference.on else {
                return false;
            };
            let sentence = sentence.one_line();
            let placed = self.places(order).remove(&sentence);
            let is_open = match self.typed(order, moment.tasks()) {
                Ok(typed) => self
                    .leftover(order, &typed)
                    .iter()
                    .any(|(left, _)| left.text.one_line() == sentence),
                Err(error) => {
                    tracing::warn!(%error, id = %difference.id, "co_ledger::decisions: the words that a difference is from do not read");
                    true
                }
            };
            return is_open
                && placed
                    .is_some_and(|placed| placed.place == Place::NotBuilt(difference.id));
        }
        // One on an order that never asked for a feature waits for no row.
        difference.rows.is_empty() && order.named.is_empty()
            || self.is_rested_on(difference, plans)
    }

    /// The word `says` on an order, signed `signature`. Refused where it names a sentence, a feature or a difference that is not
    /// there, leaves out one that stands, gives one that stands already in the same words, takes the place of a wish away that the
    /// owner is asked about, or holds a credential. A sentence whose older decision did not settle it may get another place.
    pub fn word(
        &self,
        WordOn {
            order,
            typed,
            part,
            told,
        }: WordOn<'_>,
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
        let left = self.leftover(order, typed);
        let held = self.places(order);
        let mut numbers = BTreeSet::new();
        let mut placed = |number: usize, place: Place| {
            if !numbers.insert(number) {
                return Err(Refusal::new(format!(
                    "sentence {number} gets two places: it has one"
                )));
            }
            let sentence = sentence(number)?;
            let line = sentence.one_line();
            if let Some(Place::NotBuilt(id)) = held.get(&line).map(|placed| placed.place)
                && place != Place::NotBuilt(id)
                && let Some(why) = self.keeps_place(number, id, place, told)
            {
                return Err(Refusal::new(why));
            }
            let left = match place {
                // The owner is asked about the whole sentence.
                Place::NotBuilt(_) => vec![sentence.clone()],
                _ => left
                    .iter()
                    .filter(|(one, _)| one.text.one_line() == line)
                    .map(|(_, text)| (*text).to_owned())
                    .collect(),
            };
            Ok(Placed {
                sentence,
                place,
                left,
            })
        };
        let mut places = Vec::new();
        let by_its_line = says.settled.iter().filter(|one| one.by.is_none());
        let by_its_line = by_its_line.map(|one| (&one.numbers, Place::Settled));
        for (Numbers(numbers), place) in by_its_line.chain([
            (&says.no_wish, Place::NoWish),
            (&says.follows, Place::Follows),
        ]) {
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
        // What an older decision settles waits for a second person, as each difference that names one does.
        let by_older = says.settled.iter().filter_map(|Settled { numbers, by }| {
            let by = by.as_ref()?;
            let instead = Instead {
                proposed: format!("{} settles it", by.decision),
                why: by.fits.clone(),
            };
            let numbers = numbers.0.iter();
            Some(numbers.map(move |number| (*number, instead.clone(), Some(by))))
        });
        let not_built = says.not_built.iter().map(|NotBuilt { number, why, by }| {
            let instead = Instead {
                proposed: NO_WORK.to_owned(),
                why: why.clone(),
            };
            (*number, instead, by.as_ref())
        });
        for (number, instead, by) in by_older.flatten().chain(not_built) {
            let line = sentence(number)?.one_line();
            // The same word once more changes nothing while its older decision stands there.
            let same = |one: &&Difference| {
                by.is_some_and(|by| self.stands(by.decision))
                    && one.by.as_ref() == by
                    && one.instead == instead
                    && self.fits_of(one.id).is_none_or(|fits| fits.doubt.is_none())
                    && told.is_none_or(|told| told.of(one.id) != DifferenceState::Refused)
            };
            let stands = match held.get(&line).map(|placed| placed.place) {
                Some(Place::NotBuilt(id)) => self.difference(id).filter(same),
                _ => None,
            };
            if let Some(stands) = stands {
                places.push(placed(number, Place::NotBuilt(stands.id))?);
                continue;
            }
            let id = id();
            let placed = placed(number, Place::NotBuilt(id))?;
            otherwise.push(Difference {
                id,
                on: On::Sentence(placed.sentence.clone()),
                instead,
                rows: Vec::new(),
                not_built: true,
                by: by.cloned(),
                finding: None,
            });
            places.push(placed);
        }
        let mut again = Vec::new();
        let mut met = Vec::new();
        let mut nothing = false;
        for Otherwise { what, .. } in &says.otherwise {
            match what {
                OtherwiseWhat::Nothing => nothing = true,
                OtherwiseWhat::Again(number) => {
                    again.push(self.numbered(order.id, *number)?.id);
                }
                OtherwiseWhat::Meets {
                    finding,
                    difference,
                } => {
                    let finding = FindingId {
                        order: order.id,
                        number: *finding,
                    };
                    let one = self.meets((finding, *difference), part.rows())?;
                    met.push(one);
                    // It stays on the rows that this names.
                    if !part.rows().is_empty() && !again.contains(&one.difference) {
                        again.push(one.difference);
                    }
                }
                OtherwiseWhat::New { on, instead, by } => {
                    if let Some(number) = numbered('f', on) {
                        let order = order.id;
                        let finding = FindingId { order, number };
                        let (read, finding) = self.open_finding(finding)?;
                        otherwise.push(Difference {
                            by: by.clone(),
                            ..finding.as_difference(id(), instead.clone(), &read.row.row)
                        });
                        continue;
                    }
                    let on = match on.parse() {
                        Ok(number) => On::Sentence(sentence(number)?),
                        Err(_) => On::Feature(order.feature_named(on)?),
                    };
                    otherwise.push(Difference {
                        id: id(),
                        rows: part.rows().iter().map(|given| given.row.clone()).collect(),
                        on,
                        instead: instead.clone(),
                        not_built: false,
                        by: by.clone(),
                        finding: None,
                    });
                }
            }
        }
        for new in &otherwise {
            // In other words it would come back past the doubt or the no that it got here.
            let by = |one: &Difference| one.by.as_ref().map(|by| by.decision);
            let mut held = self.differences_beside(order);
            let named = held.find(|old| {
                old.not_built && new.not_built && old.on == new.on && by(old) == by(new)
            });
            if let (Some(old), Some(before)) = (named, &new.by) {
                return Err(Refusal::new(format!(
                    "{} named {} for this sentence already, and it is not taken there again: name another, or give the sentence \
                     another place",
                    old.id, before.decision
                )));
            }
            let proposes_same = |old: &Difference| {
                old.on == new.on
                    && old.instead.proposed.one_line() == new.instead.proposed.one_line()
            };
            // The owner's own answer is newer than any older decision.
            let answered = self
                .differences_beside(order)
                .filter(|old| new.by.is_some() && proposes_same(old));
            if let Some(why) = answered
                .filter_map(|old| self.keeps_answer(old, told))
                .next()
            {
                return Err(Refusal::new(why));
            }
            // Another older decision is another reason, and a wish whose place was taken stands no more.
            let same = |old: &&Difference| {
                proposes_same(old)
                    && (new.by.is_none() || new.by == old.by)
                    && !self.is_replaced(old)
            };
            if let Some(old) = self.differences(order.id).find(same) {
                return Err(Refusal::new(match old.not_built {
                    true => format!("{} says so already: leave its sentence out", old.id),
                    false => format!(
                        "{} says so already. Name it, `--otherwise d{}`, or say it in other words where it is another",
                        old.id, old.id.number
                    ),
                }));
            }
        }
        let dropped = says.dropped.iter().map(|named| {
            let difference = self.numbered(order.id, named.number)?;
            let stands = part.named().iter().any(|row| self.is_on(difference, row));
            // Dropped for the rows to come, it leaves no row that holds it.
            let is_over = match part {
                WordFor::Rows(_) => false,
                WordFor::Order { plans, .. } => {
                    !difference.not_built && self.touched(difference, plans).is_empty()
                }
            };
            match stands || is_over {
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
        // What older words of the owner's are said to settle is no difference beside them.
        let is_other = |one: &Difference| !(one.not_built && one.by.is_some());
        let names_one = !again.is_empty() || !met.is_empty();
        if nothing && (otherwise.iter().any(is_other) || names_one) {
            return Err(Refusal::new(format!(
                "`{NOTHING}` stands alone: this names a difference too"
            )));
        }
        // A word on the order itself speaks for the rows to come, too.
        let to_come = self.differences(order.id).filter(|one| {
            let WordFor::Order { plans, .. } = part else {
                return false;
            };
            nothing && !self.features_of(one).is_empty() && self.is_rested_on(one, plans)
        });
        let unnamed: BTreeSet<DifferenceId> = part
            .named()
            .iter()
            .flat_map(|row| self.standing_on(order.id, row))
            .chain(to_come)
            .map(|one| one.id)
            .filter(|id| !again.contains(id) && !dropped.contains(id))
            .collect();
        if !unnamed.is_empty() {
            let unnamed: Vec<String> = unnamed.iter().map(ToString::to_string).collect();
            return Err(Refusal::new(format!(
                "{} stand on its rows, as `co decision show {} --said` prints. Name each: `--otherwise d1` where it stays, \
                 `--drop d1` where the row is built as {OWNER} said. Another row drops it first, by `co decision word {} --row … --drop d1`",
                unnamed.join(", "),
                order.id,
                order.id
            )));
        }
        for Difference { instead, by, .. } in &otherwise {
            let fits = by.as_ref().map_or("", |before| &before.fits);
            approvals.clean(&format!("{}\n{}\n{fits}", instead.proposed, instead.why))?;
        }
        let same = says.same.iter().map(|one| {
            approvals.clean(&one.why)?;
            self.explains(order.id, one)
        });
        let same = same.collect::<Result<Vec<_>, Refusal>>()?;
        Ok(WordGiven {
            places,
            otherwise,
            again,
            dropped,
            same,
            met,
            rows: part.rows().to_vec(),
            ..WordGiven::on(order.id, Signature { by, at })
        })
    }

    /// The difference `number` from `order`.
    pub(crate) fn numbered(
        &self,
        order: DecisionId,
        number: usize,
    ) -> Result<&Difference, Refusal> {
        let id = DifferenceId { order, number };
        self.difference(id)
            .ok_or_else(|| Refusal::new(format!("nobody gave a difference {id}")))
    }
}

impl Difference {
    /// Whether it was given for `row`, or stands on one of `features` that the row builds.
    fn names(&self, features: &[FeatureName], row: &RowText) -> bool {
        self.rows.contains(&row.row)
            || features
                .iter()
                .any(|feature| row.features.contains(&feature.to_string()))
    }
}

impl Decision {
    /// Whether it stands behind `row`: it names the row or one of its features.
    pub(crate) fn is_behind(&self, row: &RowText) -> bool {
        let by_feature = self
            .points()
            .iter()
            .any(|point| row.features.contains(&point.feature.to_string()));
        by_feature
            || matches!(
                self.reach.as_ref().map(Reach::level),
                Some(Level::Task { task, rows })
                    if *task == row.row.task
                        && rows.iter().any(|name| name.to_string() == row.row.row)
            )
    }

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
            On::Feature(feature) => all().filter(|one| one == feature).collect(),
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
