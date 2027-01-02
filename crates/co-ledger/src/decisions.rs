//! The owner's decisions, word for word, and the search that finds them before anyone asks again.
//!
//! The ledger is one log outside every task, `decisions/events.jsonl` on the tasks branch; `co decision add` appends a
//! decision to it, and `co decision fix` a corrected time that every read applies over the decision's own row. A later
//! row also says for whom a decision holds, or ends it; whether it holds is asked of a [`Moment`], never stored. `co
//! recall` prints the decision or `docs/decisions.md` entry a bare id names first, whole, then the best of the ledger,
//! `docs/decisions.md` and the rows of the task files and meetings, with `--all` of the messages and threads too, by
//! each term as a phrase and by its words: four with the owner's words, then one without.

mod asked_for;
mod asker;
mod before;
mod compared;
mod due;
mod kept;
mod lacking;
mod message;
mod near;
mod own_words;
mod page;
mod plain;
pub(crate) mod point;
mod reach;
mod reader;
mod recall;
mod said;
mod saying;
mod second;
mod source;
mod spoken;
mod tied;
mod unseen;
mod wanted;
mod word;

use asked_for::AskedFor;
pub use asked_for::EndedFeature;
pub use asker::{
    Asker,
    Work,
};
pub use before::{
    Before,
    Case,
    Fits,
    Quoted,
    RowWork,
    Scales,
};
pub use co_store::difference::{
    DifferenceStand,
    DifferenceState,
    DifferenceStates,
};
pub use compared::{
    Claim,
    Compared,
    Explained,
    Finding,
    HeldRow,
    Met,
    Second,
    Seconded,
};
pub use due::{
    OrderToml,
    READER_FILE,
    ReadRule,
};
pub use kept::{
    KeptLedger,
    ReadLedger,
};
pub use lacking::{
    OpenOrder,
    OrderWords,
};
pub use message::{
    Cuts,
    EntryId,
    EntryIdError,
    Kept,
    Message,
    OwnerAsked,
    Proof,
};
pub use own_words::{
    OwnWords,
    Piece,
    ToldWords,
};
pub use page::{
    Held,
    Holding,
    PAGE,
    WORDS_DECIDE,
};
pub use plain::{
    Because,
    BecauseError,
    Mark,
};
pub use point::{
    Part,
    PartError,
    Point,
};
pub use reach::{
    Ends,
    EndsError,
    Hold,
    Level,
    LevelError,
    Moment,
    Over,
    Reach,
    ReachError,
    RowName,
    RowNameError,
};
pub use reader::{
    Reader,
    Texts,
};
pub use recall::{
    Hits,
    Numbered,
    Recall,
    Relay,
    Tier,
    Unit,
};
pub use said::{
    Said,
    SaidError,
};
pub use saying::Saying;
pub use second::People;
pub use source::{
    Source,
    SourceError,
};
pub use spoken::Spoken;
pub use tied::Tie;
use unseen::Told;
pub use unseen::{
    Heard,
    OwnRows,
    Since,
};
pub use wanted::Wanted;
pub use word::{
    Difference,
    DifferencePlans,
    Explains,
    Named,
    NotBuilt,
    Numbers,
    On,
    OpenSentence,
    Otherwise,
    Place,
    Placed,
    RowText,
    Says,
    SaysError,
    Sentence,
    Settled,
    TypedFor,
    WordFor,
    WordGiven,
    WordOn,
};

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    mem,
    str::FromStr,
};

use co_core::{
    Approvals,
    At,
    ClosedTasks,
    DecisionId,
    NoteId,
    OneLine as _,
    PointId,
    PullRequestRef,
    Refusal,
    Refuses,
    TaskId,
    WordId,
    blank,
    company::OWNER,
};
use co_store::{
    log::LogRow,
    spec::FeatureName,
    store::StoreError,
    task::{
        Task,
        Tasks,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    log::{
        LogError,
        Rows,
        Version,
    },
    signature::Signature,
    text::Words,
};

/// One decision: the owner's words verbatim, when they were said, the one line it
/// settles in a re-ask's words, the task and
/// the line that record it, and the decision it replaces.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    /// Its id.
    pub id: DecisionId,
    /// When the ledger recorded it.
    pub at: At,
    /// When the owner said it.
    pub said: Said,
    /// His words, verbatim.
    pub words: String,
    /// The one line it settles, in the words a re-ask would use.
    pub settles: String,
    /// The task that records it.
    #[serde(default, with = "blank")]
    pub task: Option<String>,
    /// The line that quotes the words.
    pub source: Source,
    /// The decision it replaces.
    #[serde(default, with = "blank")]
    pub supersedes: Option<DecisionId>,
    /// For whom it holds and what ends it; none until somebody sorts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<Reach>,
    /// What stays the owner's to decide where it holds, in one line: a question about it goes straight to the owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeps: Option<String>,
    /// What the words ask to be built; none where nobody was asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wanted: Option<Wanted>,
    /// The part of the owner's words that each of its features answers, as he said them, where whoever named the
    /// feature gave one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<FeatureName, String>,
    /// Each feature it has asked for, in the order it was first named: a point's number is its place here, from 1. No
    /// row holds it.
    #[serde(skip)]
    pub named: Vec<FeatureName>,
    /// The word from the owner's page that holds the words; none for words the owner said elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word: Option<Spoken>,
    /// The message of the manager's chat that `co` took the words from; none for words that somebody copied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<EntryId>,
    /// What the owner was asked, where the words alone say too little. No check of a yes reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<OwnerAsked>,
    /// The member that recorded it; none where the owner's own answer did, and in lines written before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Whether the work on it waits for a word: a place for each sentence, and what will be otherwise. Not one that was
    /// recorded before that was asked, nor the owner's choice of an answer that was offered.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owes_word: bool,
    /// The line it was recorded with, where a later row gave it a new `settles`: often the question as it was asked,
    /// which a search finds it by. No row holds it.
    #[serde(skip)]
    pub asked: Option<String>,
}

impl Decision {
    /// Whether the owner's words or the line they settle link `pr`.
    pub fn links(&self, pr: &PullRequestRef) -> bool {
        let texts = [&self.words, &self.settles];
        texts
            .iter()
            .any(|text| PullRequestRef::linked(text).any(|linked| linked == *pr))
    }

    /// The features it asks for now, each a point with its number and the part of the owner's words it answers, by
    /// number.
    pub fn points(&self) -> Vec<Point<'_>> {
        let Some(Wanted::Features(features)) = &self.wanted else {
            return Vec::new();
        };
        let among = features.len();
        let mut points: Vec<Point<'_>> = features
            .iter()
            .filter_map(|feature| {
                let at = self.named.iter().position(|named| named == feature)?;
                Some(Point {
                    id: PointId {
                        decision: self.id,
                        number: at + 1,
                    },
                    feature,
                    words: self.parts.get(feature).map(String::as_str),
                    whole: &self.words,
                    among,
                })
            })
            .collect();
        points.sort_by_key(|point| point.id.number);
        points
    }

    /// It asking for `wanted`, with the `parts` of the owner's words that features answer where they changed: the
    /// features it had not named before are numbered after those it had.
    fn wanting(&mut self, wanted: Wanted, parts: BTreeMap<FeatureName, String>) {
        if let Wanted::Features(features) = &wanted {
            for feature in features {
                if !self.named.contains(feature) {
                    self.named.push(feature.clone());
                }
            }
        }
        self.parts.extend(parts);
        self.wanted = Some(wanted);
    }

    /// The owner said the words before this moment: before the end of the minute or the day the decision names, and before
    /// the ledger recorded it.
    pub fn said_before(&self) -> Timestamp {
        let recorded = Timestamp::from(self.at);
        self.said.end().map_or(recorded, |end| end.min(recorded))
    }
}

/// A decision as `co decision add` takes it, before it has an id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    /// When the owner said it.
    pub said: Said,
    /// His words, verbatim.
    pub words: String,
    /// The line it settles.
    pub settles: String,
    /// The task that records it.
    pub task: Option<String>,
    /// The line that quotes the words.
    pub source: Source,
    /// The decision it replaces.
    pub supersedes: Option<DecisionId>,
    /// For whom it holds and what ends it, as [`Reach::check`] let it through.
    pub reach: Option<Reach>,
    /// What stays the owner's to decide where it holds.
    pub keeps: Option<String>,
    /// What the words ask to be built.
    pub wanted: Option<Wanted>,
    /// The word from the owner's page that holds the words, looked up in this Mac's own log.
    pub word: Option<Spoken>,
    /// The message of the manager's chat that holds them, which the log has or gets in the same write.
    pub message: Option<EntryId>,
    /// What the owner was asked.
    pub question: Option<OwnerAsked>,
    /// Whether the work on it waits for a word.
    pub owes_word: bool,
}

/// What a later row says of a recorded decision: for whom it holds and what ends it, and what it settles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sorting {
    /// For whom it holds and what ends it.
    pub reach: Reach,
    /// What it settles, in place of the line it was recorded with; none keeps that line.
    pub settles: Option<String>,
}

/// What a model said of a decision that was done.
#[derive(Clone, Copy, Debug)]
pub struct Judged<'a> {
    /// The note by which somebody can use it again; none where nobody can.
    pub note: Option<NoteId>,
    /// Why.
    pub why: &'a str,
}

/// A decision that is to be judged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToJudge<'d> {
    /// The decision.
    pub decision: &'d Decision,
    /// The line that says last for whom it holds or names a feature for the first time.
    pub line: u64,
    /// What became of each feature it asks for.
    pub features: Vec<EndedFeature>,
}

/// A draft whose words and settles line are trimmed, present and free of credentials, whose task is a folder of the
/// store and whose store source quotes its words: the one form `Ledger::add` takes. The checks that may print the
/// source run after the credential check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    draft: Draft,
    by: Option<String>,
    parts: BTreeMap<FeatureName, String>,
}

impl Checked {
    /// It with the parts `given` of the owner's words `said`, the whole line its source cites, that each of its
    /// features answers. Refused where a part names a feature it does not ask for, or words that `said` does not hold.
    pub fn answering(self, said: &str, given: &[Part]) -> Result<Checked, Refusal> {
        let parts = point::parted(said, self.draft.wanted.as_ref(), given)?;
        Ok(Checked { parts, ..self })
    }

    /// It as `member` records it.
    #[must_use]
    pub fn by(self, member: String) -> Checked {
        Checked {
            by: Some(member),
            ..self
        }
    }
}

/// The current decisions by id, each superseded one under the id that replaced it and with the id of its successor, and
/// how many were ever added.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    current: BTreeMap<DecisionId, Decision>,
    replaced: BTreeMap<DecisionId, Vec<Decision>>,
    successors: BTreeMap<DecisionId, DecisionId>,
    ended: BTreeMap<DecisionId, String>,
    /// Those of `ended` whose place others took.
    displaced: BTreeSet<DecisionId>,
    added: u32,
    /// The last line that recorded or sorted each decision.
    told: BTreeMap<DecisionId, Told>,
    /// The last line that named a feature for each decision which it had not asked for before.
    named: BTreeMap<DecisionId, u64>,
    /// The last line that judged each decision.
    judged: BTreeMap<DecisionId, u64>,
    lines: u64,
    /// Each decision that asks for nothing to be built and waits for a second person to confirm it: who said so, none
    /// where a line written before the recorder was kept says so.
    nothing: BTreeMap<DecisionId, Option<String>>,
    /// The lines of the owner's words that somebody said hold no decision; the last word on a line counts.
    plain: BTreeMap<Source, Mark>,
    /// Those of `plain` that a second person confirmed.
    agreed: BTreeSet<Source>,
    /// The owner's messages by their ids.
    messages: BTreeMap<EntryId, Message>,
    /// The message each decision was found to stand on that was recorded from a copy.
    tied: BTreeMap<DecisionId, Tie>,
    /// Those whose found message was called the wrong one.
    untied: BTreeSet<DecisionId>,
    /// The words on orders, in the order given.
    given: Vec<WordGiven>,
    /// What second persons said of older decisions that are to settle differences.
    fits: Vec<Fits>,
    /// The readings of rows against orders, in the order read.
    read: Vec<Compared>,
    /// What second persons said of findings that are called no difference.
    seconded: Vec<Seconded>,
}

/// A line of the decisions log.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    v: Version,
    #[serde(flatten)]
    row: Row,
}

impl LogRow for Line {
    const FOLDER: &'static str = "decisions";
}

impl Rows for Line {
    const LOG: &'static str = Self::FOLDER;
}

/// What a line of the decisions log records.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Row {
    /// A decision added.
    Added(Box<Decision>),
    /// When the owner said decision `id`, corrected: the decision's own row stays as written.
    Corrected { at: At, id: DecisionId, said: Said },
    /// For whom decision `id` holds and what ends it, and what it settles where its own line does not say so. The last
    /// one counts, and takes back an end written before it.
    Sorted {
        id: DecisionId,
        reach: Reach,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        settles: Option<String>,
        by: String,
        at: At,
    },
    /// What the words of decision `id` ask to be built, said after it was recorded. The last one counts.
    Wanted {
        id: DecisionId,
        wanted: Wanted,
        /// The part of the owner's words that features answer, each where it changed.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        parts: BTreeMap<FeatureName, String>,
        by: String,
        at: At,
    },
    /// That decision `id` asks for nothing to be built, confirmed by a second person.
    Confirmed { id: DecisionId, by: String, at: At },
    /// That the line `source` of the owner's words holds no decision, and why.
    Plain {
        source: Source,
        because: Because,
        by: String,
        at: At,
    },
    /// That the line `source` of the owner's words holds no decision, confirmed by a second person.
    Agreed { source: Source, by: String, at: At },
    /// Decision `id` over, because its event happened or it fell away.
    Ended {
        id: DecisionId,
        why: String,
        /// The decisions that took its place, where it ended so without naming it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        replaced_by: Vec<DecisionId>,
        by: String,
        at: At,
    },
    /// Whether somebody can use decision `id` again, as a model judged it once it was done: by `note`, or not, and why.
    Judged {
        id: DecisionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<NoteId>,
        why: String,
        by: String,
        at: At,
    },
    /// A message of the owner's, once, whatever stands on it. A later row for it says what of it stays with a task's members.
    Message(Message),
    /// That decision `id`, recorded from a copy, was found to stand on a message.
    Tied {
        id: DecisionId,
        to: Tie,
        by: String,
        at: At,
    },
    /// That `message`, which decision `id` was tied to, is the wrong one.
    Untied {
        id: DecisionId,
        message: EntryId,
        by: String,
        at: At,
    },
    /// The word on an order: places for its sentences, and what will be otherwise than it says.
    Said(Box<WordGiven>),
    /// What a second person said of an older decision that is to settle a difference.
    Fits(Fits),
    /// A row held against an order by the separate reader.
    Read(Box<Compared>),
    /// What a second person said of a finding that is called no difference.
    Seconded(Seconded),
    /// A kind this version does not know.
    #[serde(other)]
    Other,
}

/// Why a draft or a decision's source does not check against the store.
#[derive(Debug, Error)]
pub enum CheckError {
    /// A check refused it.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// The store could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Refuses for CheckError {}

impl Decision {
    /// The log's line that records it.
    pub fn log_line(&self) -> Line {
        Line {
            v: Version,
            row: Row::Added(Box::new(self.clone())),
        }
    }

    /// Puts a mark in its words and in the part of each feature where `message`, which holds them, keeps some with a task's
    /// members: a later decision may have marked them. Those of the closed task that records it for itself alone stay, since
    /// nobody else reads it.
    fn hide(&mut self, message: &Message) {
        let own = self.task.as_deref();
        let own = own.filter(|own| self.reaches_only() == Some(*own));
        let kept = message.kept.iter();
        let hidden: Vec<&Kept> = kept
            .filter(|kept| Some(kept.task.as_str()) != own)
            .collect();
        for words in [&mut self.words].into_iter().chain(self.parts.values_mut()) {
            *words = message.without(words, &hidden);
        }
    }

    /// The one task it holds for, which is the one that records it until somebody sorts it; none for one that reaches
    /// further.
    pub fn reaches_only(&self) -> Option<&str> {
        match self.reach.as_ref().map(Reach::level) {
            Some(Level::Task { task, .. }) => Some(task.as_str()),
            Some(Level::Repository(_) | Level::Project(_) | Level::Company) => None,
            None => self.task.as_deref(),
        }
    }

    /// Whether nothing but another decision ends it.
    pub fn is_endless(&self) -> bool {
        self.reach
            .as_ref()
            .is_some_and(|reach| *reach.ends() == Ends::Replaced)
    }

    /// Whether it was recorded in `task` or holds for it alone.
    pub fn concerns(&self, task: &TaskId) -> bool {
        self.task.as_deref() == Some(task.as_str())
            || self.reaches_only() == Some(task.as_str())
    }

    /// The task of `closed` whose members alone read it; none for one that anybody may read.
    pub fn kept_by<'c>(&self, closed: &'c ClosedTasks) -> Option<&'c TaskId> {
        closed.named(self.reaches_only()?)
    }

    /// The ledger line `co recall` prints.
    pub fn line(&self) -> String {
        format!(
            "{} {} {} \"{}\" — settles: {} ({})",
            self.id,
            self.said.short(),
            self.task.as_deref().unwrap_or("-"),
            first(&self.words),
            self.settles,
            self.source
        )
    }
}

impl Draft {
    /// The draft with the owner's words trimmed and its settles line on one line.
    /// Refused when either is empty, when the
    /// text holds a credential, when its task is no folder of `tasks` spelt as task folders are, or when its store
    /// source does not quote the words ([`Source::check`]).
    pub fn checked(
        self,
        approvals: &Approvals,
        tasks: &(impl Tasks + ?Sized),
    ) -> Result<Checked, CheckError> {
        let words = self.words.trim().to_owned();
        let settles = self.settles.one_line();
        if words.is_empty() || settles.is_empty() {
            return Err(Refusal::new(format!(
                "a decision needs {OWNER}'s words and the line it settles"
            ))
            .into());
        }
        let keeps = self.keeps.as_deref().map(|keeps| keeps.one_line());
        if keeps.as_deref() == Some("") {
            return Err(Refusal::new(format!(
                "say what the decision keeps for {OWNER}, or leave it out"
            ))
            .into());
        }
        let ends = self.reach.as_ref().map(|reach| reach.ends().to_string());
        approvals.clean(&format!(
            "{words}\n{settles}\n{}\n{}\n{}\n{}\n{}",
            keeps.as_deref().unwrap_or_default(),
            self.source,
            ends.unwrap_or_default(),
            self.word.as_ref().map_or("", |word| &word.sentence),
            self.question.as_ref().map_or("", |question| &question.text)
        ))?;
        if let Some(task) = &self.task
            && !(Task::is_id(task) && tasks.folders()?.contains(task))
        {
            return Err(Refusal::new(format!("{task} is no task")).into());
        }
        self.source.check(tasks, &words)?;
        let draft = Draft {
            words,
            settles,
            keeps,
            ..self
        };
        Ok(Checked {
            draft,
            by: None,
            parts: BTreeMap::new(),
        })
    }
}

impl FromStr for Ledger {
    type Err = LogError;

    /// The decisions the log's text records.
    fn from_str(log: &str) -> Result<Self, Self::Err> {
        let mut every: BTreeMap<DecisionId, Decision> = BTreeMap::new();
        let mut ended: BTreeMap<DecisionId, String> = BTreeMap::new();
        let mut displaced: BTreeSet<DecisionId> = BTreeSet::new();
        let mut told: BTreeMap<DecisionId, Told> = BTreeMap::new();
        let mut named: BTreeMap<DecisionId, u64> = BTreeMap::new();
        let mut judged: BTreeMap<DecisionId, u64> = BTreeMap::new();
        let mut nothing: BTreeMap<DecisionId, Option<String>> = BTreeMap::new();
        let mut plain: BTreeMap<Source, Mark> = BTreeMap::new();
        let mut agreed: BTreeSet<Source> = BTreeSet::new();
        let mut messages: BTreeMap<EntryId, Message> = BTreeMap::new();
        let mut tied: BTreeMap<DecisionId, Tie> = BTreeMap::new();
        let mut untied: BTreeSet<DecisionId> = BTreeSet::new();
        let mut given = Vec::new();
        let mut fits = Vec::new();
        let mut read = Vec::new();
        let mut seconded = Vec::new();
        let mut lines = 0;
        for Line { row, .. } in Line::rows(log)? {
            lines += 1;
            match row {
                Row::Added(decision) => {
                    let by = decision.by.clone();
                    if decision.wanted == Some(Wanted::Nothing) {
                        nothing.insert(decision.id, by.clone());
                    }
                    told.insert(decision.id, Told { line: lines, by });
                    let mut decision = *decision;
                    if let Some(wanted) = decision.wanted.take() {
                        let parts = mem::take(&mut decision.parts);
                        decision.wanting(wanted, parts);
                    }
                    every.insert(decision.id, decision);
                }
                Row::Corrected { id, said, .. } => {
                    if let Some(decision) = every.get_mut(&id) {
                        decision.said = said;
                    }
                }
                Row::Sorted {
                    id,
                    reach,
                    settles,
                    by,
                    ..
                } => {
                    let by = Some(by);
                    told.insert(id, Told { line: lines, by });
                    if let Some(decision) = every.get_mut(&id) {
                        decision.reach = Some(reach);
                        if let Some(settles) = settles {
                            let before = mem::replace(&mut decision.settles, settles);
                            decision.asked.get_or_insert(before);
                        }
                        ended.remove(&id);
                        displaced.remove(&id);
                    }
                }
                Row::Wanted {
                    id,
                    wanted,
                    parts,
                    by,
                    ..
                } => {
                    match wanted == Wanted::Nothing {
                        true => nothing.insert(id, Some(by)),
                        false => nothing.remove(&id),
                    };
                    if let Some(decision) = every.get_mut(&id) {
                        let before = decision.named.len();
                        decision.wanting(wanted, parts);
                        if decision.named.len() > before {
                            named.insert(id, lines);
                        }
                    }
                }
                Row::Confirmed { id, .. } => {
                    nothing.remove(&id);
                }
                Row::Plain {
                    source,
                    because,
                    by,
                    ..
                } => {
                    agreed.remove(&source);
                    plain.insert(source, Mark { because, by });
                }
                Row::Agreed { source, .. } => {
                    agreed.insert(source);
                }
                Row::Ended {
                    id,
                    why,
                    replaced_by,
                    ..
                } => {
                    if !replaced_by.is_empty() {
                        displaced.insert(id);
                    }
                    ended.insert(id, why);
                }
                Row::Judged { id, .. } => {
                    judged.insert(id, lines);
                }
                Row::Message(message) => {
                    messages.insert(message.id.clone(), message);
                }
                Row::Tied { id, to, .. } => {
                    tied.insert(id, to);
                }
                Row::Untied { id, .. } => {
                    tied.remove(&id);
                    untied.insert(id);
                }
                Row::Said(word) => given.push(*word),
                Row::Fits(said) => fits.push(said),
                Row::Read(one) => read.push(*one),
                Row::Seconded(said) => seconded.push(said),
                Row::Other => {
                    tracing::warn!(
                        row = lines,
                        "co_ledger::decisions: a row of a kind this version does not know"
                    );
                }
            }
        }
        for decision in every.values_mut() {
            let found = tied.get(&decision.id).map(|tie| &tie.message);
            let message = decision.message.as_ref().or(found);
            if let Some(message) = message.and_then(|id| messages.get(id)) {
                decision.hide(message);
            }
        }
        let mut replaced: BTreeMap<DecisionId, Vec<Decision>> = BTreeMap::new();
        for decision in every.values() {
            if let Some(older) = decision.supersedes.and_then(|id| every.get(&id)) {
                let chain = [older.clone()]
                    .into_iter()
                    .chain(replaced.get(&older.id).into_iter().flatten().cloned())
                    .collect();
                replaced.insert(decision.id, chain);
            }
        }
        let successors: BTreeMap<DecisionId, DecisionId> = every
            .values()
            .filter_map(|d| Some((d.supersedes?, d.id)))
            .collect();
        #[expect(clippy::expect_used, reason = "no ledger holds 2^32 decisions")]
        let added =
            u32::try_from(every.len()).expect("a ledger holds fewer than 2^32 decisions");
        let current = every
            .into_iter()
            .filter(|(id, _)| !successors.contains_key(id))
            .collect();
        Ok(Ledger {
            current,
            replaced,
            successors,
            ended,
            displaced,
            added,
            told,
            named,
            judged,
            lines,
            nothing,
            plain,
            agreed,
            messages,
            tied,
            untied,
            given,
            fits,
            read,
            seconded,
        })
    }
}

impl Ledger {
    /// The decisions the store's log records.
    pub fn of(tasks: &(impl Tasks + ?Sized)) -> Result<Ledger, LogError> {
        Line::log_text(tasks)?.parse()
    }

    /// It without the decisions, current or replaced, that reach only a task `shows` refuses. One that such a
    /// decision replaced stays over.
    pub fn shown(mut self, shows: impl Fn(&str) -> bool) -> Ledger {
        let kept = |decision: &Decision| decision.reaches_only().is_none_or(&shows);
        self.current.retain(|_, decision| kept(decision));
        for older in self.replaced.values_mut() {
            older.retain(kept);
        }
        self
    }

    /// The current decisions, in the order they were added.
    pub fn current(&self) -> impl Iterator<Item = &Decision> {
        self.current.values()
    }

    /// The message that `decision` stands on; none where its words came from the page, or where the log keeps no message that
    /// they were copied from.
    pub fn message_of(&self, decision: &Decision) -> Option<&Message> {
        self.messages.get(self.entry_of(decision)?)
    }

    /// How sure it is that the owner typed the words of `decision`.
    pub fn proof(&self, decision: &Decision) -> Proof {
        let kept = self.message_of(decision);
        if let Some(tie) = self.tied.get(&decision.id) {
            let longer = kept.is_none().then_some(tie.longer);
            return Proof::Found { longer };
        }
        let first = kept.and_then(|message| {
            // One that was tied to it was recorded without a look at it.
            let on = self.on_message(&message.id);
            let read = on.filter(|on| on.message.is_some()).map(|on| on.at);
            read.min_by_key(|at| Timestamp::from(*at))
        });
        match (first, &decision.word) {
            (Some(read), _) => Proof::Typed(read),
            (None, Some(_)) => Proof::Page,
            (None, None) => Proof::Unknown,
        }
    }

    /// Each decision that stands on the message `id`, those that are over too.
    pub fn on_message(&self, id: &EntryId) -> impl Iterator<Item = &Decision> {
        let every = self.every().into_values();
        every.filter(move |decision| self.entry_of(decision) == Some(id))
    }

    /// The message that the log keeps for `read`, which is read anew and cut by `approvals`: its text stays as it was kept
    /// first, and the marks of both stand on it. Refused where the conversation says something else by now.
    pub fn kept(&self, read: Message, approvals: &Approvals) -> Result<Message, Refusal> {
        let Some(known) = self.messages.get(&read.id) else {
            return Ok(read);
        };
        if !known.says(&read.text, approvals) {
            return Err(Refusal::new(format!(
                "the conversation says something else by now than what was kept of the message {}: `co decision show` of a \
                 decision on it prints that",
                read.id
            )));
        }
        let mut message = known.clone();
        for kept in read.kept {
            if !message.kept.contains(&kept) {
                message.kept.push(kept);
            }
        }
        Ok(message)
    }

    /// The line that keeps `message` as [`Ledger::kept`] has it; none where the log holds it so already.
    pub fn keep(&self, message: &Message) -> Option<Line> {
        let known = self.messages.get(&message.id) == Some(message);
        (!known).then(|| Line {
            v: Version,
            row: Row::Message(message.clone()),
        })
    }

    /// Whether `id` is recorded and nothing replaced it.
    pub fn stands(&self, id: DecisionId) -> bool {
        self.current.contains_key(&id)
    }

    /// The decisions `id` replaced, the one it superseded first, then the one that one superseded, and so on.
    pub fn replaced(&self, id: DecisionId) -> &[Decision] {
        self.replaced.get(&id).map_or(&[], Vec::as_slice)
    }

    /// The decisions that replaced `id`: the one that superseded it first, then the one that superseded that one, and
    /// so on to the current one; none for a current decision or one the ledger lacks.
    pub fn replacing(&self, id: DecisionId) -> Vec<&Decision> {
        self.current()
            .find_map(|head| {
                let chain = self.replaced(head.id);
                let at = chain.iter().position(|older| older.id == id)?;
                Some(chain[..at].iter().rev().chain([head]).collect())
            })
            .unwrap_or_default()
    }

    /// Every decision ever recorded, the last recorded first, each with the one that replaced it.
    pub fn history(&self) -> Vec<(&Decision, Option<&Decision>)> {
        let mut history: Vec<_> = self
            .current()
            .flat_map(|head| {
                let older = self.replaced(head.id);
                let by = [head].into_iter().chain(older).map(Some);
                [head]
                    .into_iter()
                    .chain(older)
                    .zip([None].into_iter().chain(by))
            })
            .collect();
        history.sort_by_key(|(decision, _)| Reverse(decision.id));
        history
    }

    /// Each recorded quote, folded, to the current decision that holds it or replaced the one that did.
    pub fn quotes(&self) -> HashMap<String, DecisionId> {
        let mut held: HashMap<String, DecisionId> =
            self.current().map(|d| (d.words.folded(), d.id)).collect();
        for (id, older) in &self.replaced {
            if self.current.contains_key(id) {
                held.extend(older.iter().map(|o| (o.words.folded(), *id)));
            }
        }
        held
    }

    /// The current decisions, the one the owner said last first.
    pub fn newest(&self) -> Vec<&Decision> {
        let mut newest: Vec<&Decision> = self.current().collect();
        // The forms `--said` takes order as their text, as the ledger has always ordered them.
        newest.sort_by_cached_key(|d| Reverse(d.said.to_string()));
        newest
    }

    /// The decision `draft` adds at `now`, and the line that records it; its id counts every decision ever added, so
    /// ids never change. A `supersedes` that is no current decision is refused.
    pub fn add(
        &self,
        Checked { draft, by, parts }: Checked,
        now: At,
    ) -> Result<(Decision, Line), Refusal> {
        if let Some(older) = draft.supersedes.filter(|id| !self.current.contains_key(id))
        {
            let current: Vec<String> =
                self.current.keys().map(ToString::to_string).collect();
            let current = match current.is_empty() {
                true => "none".to_owned(),
                false => current.join(", "),
            };
            return Err(Refusal::new(format!(
                "{older} is superseded or unknown; current: {current}"
            )));
        }
        if let Some(word) = &draft.word {
            let older = draft.supersedes.into_iter();
            let anew = older.flat_map(|id| {
                self.replaced(id).iter().map(|older| older.id).chain([id])
            });
            word.unused(self.every().into_values(), &anew.collect())?;
        }
        let mut decision = Decision {
            id: DecisionId::after(self.added),
            at: now,
            said: draft.said,
            words: draft.words,
            settles: draft.settles,
            task: draft.task,
            source: draft.source,
            supersedes: draft.supersedes,
            reach: draft.reach,
            keeps: draft.keeps,
            wanted: None,
            parts: BTreeMap::new(),
            named: Vec::new(),
            word: draft.word,
            message: draft.message,
            question: draft.question,
            by,
            owes_word: draft.owes_word,
            asked: None,
        };
        if let Some(wanted) = draft.wanted {
            decision.wanting(wanted, parts);
        }
        let line = decision.log_line();
        Ok((decision, line))
    }

    /// Decision `id` said at `said`, corrected at `now`, and the line that records the correction. Refused when the
    /// ledger records no decision `id`, or when `said` is already its time.
    pub fn correct(
        &self,
        id: DecisionId,
        said: Said,
        now: At,
    ) -> Result<(Decision, Line), Refusal> {
        let mut decision = self.known(id)?.clone();
        if decision.said == said {
            return Err(Refusal::new(format!("{id} already reads said {said}")));
        }
        decision.said = said;
        let line = Line {
            v: Version,
            row: Row::Corrected { at: now, id, said },
        };
        Ok((decision, line))
    }

    /// The line that records `sorting` for decision `id`, signed `signature`. Refused when the ledger records no
    /// decision `id`, when it reads so already, or when the sorting holds a credential or an empty `settles`.
    /// [`Reach::check`] comes before.
    pub fn sort(
        &self,
        id: DecisionId,
        sorting: Sorting,
        signature: Signature<'_>,
        approvals: &Approvals,
    ) -> Result<Line, Refusal> {
        let decision = self.known(id)?;
        let Sorting { reach, settles } = sorting;
        let settles = settles.map(|settles| settles.one_line());
        if settles.as_deref() == Some("") {
            return Err(Refusal::new(format!(
                "say what {id} settles, or leave its line as it is"
            )));
        }
        let same = settles
            .as_ref()
            .is_none_or(|settles| *settles == decision.settles);
        if same
            && decision.reach.as_ref() == Some(&reach)
            && !self.ended.contains_key(&id)
        {
            return Err(Refusal::new(format!(
                "{id} already reads {}, {}",
                reach.level(),
                reach.ends()
            )));
        }
        approvals.clean(&format!(
            "{}\n{}",
            reach.ends(),
            settles.as_deref().unwrap_or_default()
        ))?;
        Ok(Line {
            v: Version,
            row: Row::Sorted {
                id,
                reach,
                settles,
                by: signature.by.to_owned(),
                at: signature.at,
            },
        })
    }

    /// The line that says `wanted`, what the words of decision `id` ask to be built, with the parts `given` of the
    /// owner's words `said` that its features answer, signed `signature`. `said` is the whole line its source cites.
    /// The decision as it reads after the line, and the line. Refused when the ledger records no decision `id`, when a
    /// part names a feature `wanted` does not hold or words that `said` does not, or when it reads so already.
    pub fn want(
        &self,
        id: DecisionId,
        (wanted, given): (Wanted, &[Part]),
        said: &str,
        signature: Signature<'_>,
    ) -> Result<(Decision, Line), Refusal> {
        let mut decision = self.known(id)?.clone();
        let mut parts = point::parted(said, Some(&wanted), given)?;
        parts.retain(|feature, words| decision.parts.get(feature) != Some(words));
        if decision.wanted.as_ref() == Some(&wanted) && parts.is_empty() {
            return Err(Refusal::new(format!("{id} says so already")));
        }
        decision.wanting(wanted.clone(), parts.clone());
        let line = Line {
            v: Version,
            row: Row::Wanted {
                id,
                wanted,
                parts,
                by: signature.by.to_owned(),
                at: signature.at,
            },
        };
        Ok((decision, line))
    }

    /// What of `said`, the owner's whole line that `decision`'s source cites, no point of it or of another decision from
    /// that line takes up: each sentence no point touches, and the longer pieces of one that a point leaves. `decision`
    /// counts as it is given, not as the ledger holds it.
    pub fn untaken<'s>(&self, decision: &Decision, said: &'s str) -> Vec<&'s str> {
        let others = self
            .current
            .values()
            .filter(|other| other.source == decision.source && other.id != decision.id);
        // The words of a feature that it no longer asks for are taken up by none.
        let points: Vec<Point<'_>> = others
            .chain([decision])
            .flat_map(Decision::points)
            .collect();
        point::untaken(said, points.iter().filter_map(|point| point.words))
    }

    /// The decisions `task` recorded of which nobody has said yet what they ask to be built; none that is over.
    pub fn unsaid<'l>(&'l self, task: &'l str) -> impl Iterator<Item = &'l Decision> {
        self.current.values().filter(move |decision| {
            decision.task.as_deref() == Some(task)
                && decision.wanted == Some(Wanted::Unsaid)
                && !self.ended.contains_key(&decision.id)
        })
    }

    /// The decisions `task` recorded that ask for nothing to be built and wait for a second person to confirm it, each
    /// with who said so: none in a line older than the recorder. None that is replaced or over.
    pub fn unconfirmed<'l>(
        &'l self,
        task: &'l str,
    ) -> impl Iterator<Item = (&'l Decision, Option<&'l str>)> {
        self.nothing.iter().filter_map(move |(id, by)| {
            let decision = self.current.get(id)?;
            let open =
                decision.task.as_deref() == Some(task) && !self.ended.contains_key(id);
            open.then_some((decision, by.as_deref()))
        })
    }

    /// The lines of `sayings`, the owner's words in the intake of `task`, that hold no decision and that two people did
    /// not call plain: no decision cites the line or has its words there, and a mark waits for its second person.
    pub fn undecided<'s>(&self, task: &str, sayings: &'s [Saying]) -> Vec<&'s Saying> {
        let every = self.every();
        let held: BTreeSet<&Source> = every
            .values()
            .map(|d| &d.source)
            .chain(&self.agreed)
            .collect();
        let worded: BTreeSet<usize> = every
            .values()
            .filter(|decision| decision.task.as_deref() == Some(task))
            .filter_map(|decision| Saying::of_decision(sayings, decision))
            .collect();
        (0..sayings.len())
            .filter(|at| !worded.contains(at))
            .map(|at| &sayings[at])
            .filter(|saying| {
                Source::intake(task, saying.number)
                    .is_none_or(|source| !held.contains(&&source))
            })
            .collect()
    }

    /// The line that says the line `source` of the owner's words holds no decision, `because`, signed `signature`.
    /// Refused where a decision cites the line, where the log says so already, or where `because` confirms a decision
    /// the ledger does not hold.
    pub fn plain(
        &self,
        source: Source,
        because: Because,
        signature: Signature<'_>,
    ) -> Result<Line, Refusal> {
        self.uncited(&source)?;
        if self
            .plain
            .get(&source)
            .is_some_and(|mark| mark.because == because)
        {
            return Err(Refusal::new(format!("{source} is {because} already")));
        }
        if let Because::Confirms(id) = &because {
            self.known(*id)?;
        }
        Ok(Line {
            v: Version,
            row: Row::Plain {
                source,
                because,
                by: signature.by.to_owned(),
                at: signature.at,
            },
        })
    }

    /// The word that the line `source` holds no decision, while it waits for a second person to confirm it.
    pub fn mark(&self, source: &Source) -> Option<&Mark> {
        self.plain
            .get(source)
            .filter(|_| !self.agreed.contains(source))
    }

    /// Whether a line of `task` said to hold no decision waits for a second person to confirm it.
    pub fn waits(&self, task: &str) -> bool {
        self.plain
            .keys()
            .any(|source| source.task() == Some(task) && !self.agreed.contains(source))
    }

    /// The decision that `mark`, on a line of `task`, says the line confirms, for the members of `task` to read beside
    /// it; none where it names none, or one that holds for another task alone, whose members may be the only ones to
    /// read it.
    pub fn beside(&self, mark: &Mark, task: &str) -> Option<&Decision> {
        let Because::Confirms(id) = mark.because else {
            return None;
        };
        self.recorded(id)
            .filter(|decision| decision.reaches_only().is_none_or(|only| only == task))
    }

    /// The word that the line `source` holds no decision. Refused where a decision cites the line, or where no word on
    /// it waits for a second person.
    pub fn waiting(&self, source: &Source) -> Result<&Mark, Refusal> {
        self.uncited(source)?;
        self.mark(source).ok_or_else(|| {
            Refusal::new(format!(
                "{source} waits for no confirmation: nobody said that it holds no decision, or somebody confirmed it \
                 already"
            ))
        })
    }

    /// Refused where a decision cites the line `source`.
    fn uncited(&self, source: &Source) -> Result<(), Refusal> {
        match self.every().values().find(|d| d.source == *source) {
            Some(decision) => {
                Err(Refusal::new(format!("{source} holds {}", decision.id)))
            }
            None => Ok(()),
        }
    }

    /// The line that confirms, signed `signature`, that the line `source` of the owner's words holds no decision.
    /// Refused as [`Ledger::waiting`] is.
    pub fn agree(
        &self,
        source: &Source,
        signature: Signature<'_>,
    ) -> Result<Line, Refusal> {
        self.waiting(source)?;
        Ok(Line {
            v: Version,
            row: Row::Agreed {
                source: source.clone(),
                by: signature.by.to_owned(),
                at: signature.at,
            },
        })
    }

    /// Who said that decision `id` asks for nothing to be built: none in a line older than the recorder. Refused unless it waits
    /// for a second person to confirm it.
    pub fn said_nothing(&self, id: DecisionId) -> Result<Option<&str>, Refusal> {
        self.known(id)?;
        if let Some(newer) = self.successors.get(&id) {
            return Err(Refusal::new(format!("{id} is replaced by {newer}")));
        }
        match (self.nothing.get(&id), self.ended.get(&id)) {
            (_, Some(why)) => Err(Refusal::new(format!("{id} is over: {why}"))),
            (Some(by), None) => Ok(by.as_deref()),
            (None, None) => Err(Refusal::new(format!(
                "{id} waits for no confirmation: it asks for something to be built, or somebody confirmed it already"
            ))),
        }
    }

    /// The line that confirms, signed `signature`, that decision `id` asks for nothing to be built. Refused as
    /// [`Ledger::said_nothing`] is.
    pub fn confirm(
        &self,
        id: DecisionId,
        signature: Signature<'_>,
    ) -> Result<Line, Refusal> {
        self.said_nothing(id)?;
        Ok(Line {
            v: Version,
            row: Row::Confirmed {
                id,
                by: signature.by.to_owned(),
                at: signature.at,
            },
        })
    }

    /// The line that ends decision `id` because of `why`, signed `signature`. Refused when the ledger records no
    /// decision `id`, when it is replaced or ended already, or when `why` is empty or holds a credential.
    pub fn end(
        &self,
        id: DecisionId,
        why: &str,
        signature: Signature<'_>,
        approvals: &Approvals,
    ) -> Result<Line, Refusal> {
        self.known(id)?;
        if let Some(new) = self.replacing(id).first() {
            return Err(Refusal::new(format!(
                "{id} is over: {} replaced it",
                new.id
            )));
        }
        if let Some(why) = self.ended.get(&id) {
            return Err(Refusal::new(format!("{id} is over: {why}")));
        }
        let why = why.one_line();
        if why.is_empty() {
            return Err(Refusal::new(format!("say why {id} is over")));
        }
        approvals.clean(&why)?;
        Ok(Line {
            v: Version,
            row: Row::Ended {
                id,
                why,
                by: signature.by.to_owned(),
                at: signature.at,
                replaced_by: Vec::new(),
            },
        })
    }

    /// Whether `decision` holds at `moment`, or why it is over.
    pub fn hold(
        &self,
        decision: &Decision,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Hold {
        if let Some(new) = self.successors.get(&decision.id) {
            return Hold::Over(Over::Replaced(*new));
        }
        if let Some(why) = self.ended.get(&decision.id) {
            return Hold::Over(Over::Ended(why.clone()));
        }
        let Some(reach) = &decision.reach else {
            return Hold::Unsorted;
        };
        moment.over(reach).map_or(Hold::Holds, Hold::Over)
    }

    /// Those of `decisions` that are done at `moment`, whose features are each built or given up, and that nobody judged since
    /// the line that says last for whom they hold or that names a feature for the first time.
    pub fn to_judge<'d>(
        &self,
        decisions: impl IntoIterator<Item = &'d Decision>,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Result<Vec<ToJudge<'d>>, StoreError> {
        let done = decisions.into_iter().filter_map(|decision| {
            Some((decision, self.done_unjudged(decision, moment)?))
        });
        let done: Vec<(&Decision, u64)> = done.collect();
        let decisions: Vec<&Decision> =
            done.iter().map(|(decision, _)| *decision).collect();
        let asked = AskedFor::of(&decisions, moment.tasks())?;
        let due = done.into_iter().filter_map(|(decision, line)| {
            Some(ToJudge {
                decision,
                line,
                features: asked.ended(decision)?,
            })
        });
        Ok(due.collect())
    }

    /// The line since which nobody judged `decision`, where it is done at `moment`. One that holds until another replaces it is
    /// done as it is recorded, any other once it is over. None whose place others took.
    fn done_unjudged(
        &self,
        decision: &Decision,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Option<u64> {
        let told = self.told.get(&decision.id)?.line;
        let said = self
            .named
            .get(&decision.id)
            .map_or(told, |line| told.max(*line));
        if self
            .judged
            .get(&decision.id)
            .is_some_and(|judged| *judged > said)
        {
            return None;
        }
        if self.displaced.contains(&decision.id) {
            return None;
        }
        let is_endless = decision.is_endless();
        let is_done = match self.hold(decision, moment) {
            Hold::Holds => is_endless,
            Hold::Over(Over::Replaced(_)) | Hold::Unsorted => false,
            Hold::Over(_) => !is_endless,
        };
        is_done.then_some(said)
    }

    /// The line that ends decision `id` because each of `news` took a part of its place. Refused as [`Ledger::end`] is.
    pub fn end_replaced(
        &self,
        id: DecisionId,
        news: &[DecisionId],
        signature: Signature<'_>,
        approvals: &Approvals,
    ) -> Result<Line, Refusal> {
        let names: Vec<String> = news.iter().map(ToString::to_string).collect();
        let why = format!("replaced by {}", names.join(", "));
        let mut line = self.end(id, &why, signature, approvals)?;
        if let Row::Ended { replaced_by, .. } = &mut line.row {
            *replaced_by = news.to_vec();
        }
        Ok(line)
    }

    /// The line that says what decision `id` was judged to be. Refused when its reason holds a credential.
    pub fn judge(
        &self,
        id: DecisionId,
        Judged { note, why }: Judged<'_>,
        Signature { by, at }: Signature<'_>,
        approvals: &Approvals,
    ) -> Result<Line, Refusal> {
        self.known(id)?;
        approvals.clean(why)?;
        Ok(Line {
            v: Version,
            row: Row::Judged {
                id,
                note,
                why: why.one_line(),
                by: by.to_owned(),
                at,
            },
        })
    }

    /// Refused unless the decision `id` holds at `moment` for the whole of `task` and for nothing else.
    pub fn whole_task(
        &self,
        id: DecisionId,
        task: &TaskId,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Result<&Decision, Refusal> {
        let level = self.known(id)?.reach.as_ref().map(Reach::level);
        if !matches!(level, Some(Level::Task { task: named, rows }) if named == task && rows.is_empty())
        {
            return Err(Refusal::new(format!(
                "{id} is no decision for the whole of {task}"
            )));
        }
        self.in_force(id, moment)
    }

    /// The decision `id`, sorted or not; refused where it is over at `moment`.
    pub fn in_force(
        &self,
        id: DecisionId,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Result<&Decision, Refusal> {
        let decision = self.known(id)?;
        match self.hold(decision, moment) {
            Hold::Over(over) => Err(Refusal::new(format!("{id} is over: {over}"))),
            Hold::Holds | Hold::Unsorted => Ok(decision),
        }
    }

    /// The newest decision that stands on the word `id` of the owner's page.
    pub fn on_word(&self, id: WordId) -> Option<DecisionId> {
        let stands = |decision: &&Decision| {
            decision.word.as_ref().is_some_and(|word| word.id == id)
        };
        self.every()
            .into_values()
            .rfind(stands)
            .map(|decision| decision.id)
    }

    /// Every decision ever added, by id.
    fn every(&self) -> BTreeMap<DecisionId, &Decision> {
        let older = self.replaced.values().flatten();
        self.current().chain(older).map(|d| (d.id, d)).collect()
    }

    /// Decision `id`, or a refusal when the ledger records none.
    fn known(&self, id: DecisionId) -> Result<&Decision, Refusal> {
        self.recorded(id)
            .ok_or_else(|| Refusal::new(format!("{id} is no decision of the ledger")))
    }

    /// Decision `id`, current or replaced.
    pub fn recorded(&self, id: DecisionId) -> Option<&Decision> {
        self.current.get(&id).or_else(|| {
            self.replaced
                .values()
                .flatten()
                .find(|older| older.id == id)
        })
    }
}

/// What the ledger asks of a text before it writes it down.
trait Clean {
    /// Refused when `text`, of a decision or of what a later row says of it, holds a credential.
    fn clean(&self, text: &str) -> Result<(), Refusal>;
}

impl Clean for Approvals {
    fn clean(&self, text: &str) -> Result<(), Refusal> {
        self.secret(text).map_or(Ok(()), |leak| {
            Err(Refusal::new(format!(
                "the decision holds a credential ({leak}): record its task id, never the value"
            )))
        })
    }
}

/// The first line of the owner's words, trimmed and without the quotes around it: what a source line must hold.
fn first(words: &str) -> &str {
    words
        .trim()
        .lines()
        .next()
        .map_or("", |line| line.trim())
        .trim_matches(['"', '“', '”'])
}
