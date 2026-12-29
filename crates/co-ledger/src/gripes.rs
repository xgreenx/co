//! Gripes: what cost the members time or was bad in their work, each named as often as it was met. One log outside every
//! task, `gripes/events.jsonl` on the tasks branch.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    str::FromStr,
};

use co_core::{
    Approvals,
    At,
    DecisionId,
    Refuses,
    RowId,
};
use co_store::{
    RowState,
    log::LogRow,
    order::Subtask,
    store::StoreError,
    task::Tasks,
};
use jiff::{
    SignedDuration,
    SignedDurationRound,
    Unit,
};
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
    terms::Terms,
};

/// A gripe's id.
pub type GripeId = RowId<'G'>;

/// A time that a member names, such as one lost, in whole minutes.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Minutes(pub u32);

/// A text that is no such time.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is no time, such as 40m or 1h30m")]
pub struct MinutesError(String);

impl FromStr for Minutes {
    type Err = MinutesError;

    fn from_str(text: &str) -> Result<Minutes, MinutesError> {
        let refused = || MinutesError(text.to_owned());
        let span: SignedDuration = text.parse().map_err(|_| refused())?;
        let whole = span.round(SignedDurationRound::new().smallest(Unit::Minute));
        let minutes = whole.map_err(|_| refused())?.as_mins();
        u32::try_from(minutes)
            .ok()
            .filter(|minutes| *minutes > 0)
            .map(Minutes)
            .ok_or_else(refused)
    }
}

impl From<SignedDuration> for Minutes {
    /// Its whole minutes; none of a negative time.
    fn from(time: SignedDuration) -> Minutes {
        Minutes(u32::try_from(time.as_mins()).unwrap_or_default())
    }
}

impl From<Minutes> for SignedDuration {
    fn from(Minutes(minutes): Minutes) -> SignedDuration {
        SignedDuration::from_mins(minutes.into())
    }
}

impl fmt::Display for Minutes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.0 / 60, self.0 % 60) {
            (0, minutes) => write!(f, "{minutes} min"),
            (hours, 0) => write!(f, "{hours} h"),
            (hours, minutes) => write!(f, "{hours} h {minutes} min"),
        }
    }
}

/// What `co` counts on a gripe of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Counts {
    /// The time that runs waited in their queue.
    Queue,
}

/// One time a member named a gripe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Naming {
    /// When.
    pub at: At,
    /// The member.
    pub by: String,
    /// The subtask they worked on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<Subtask>,
    /// What it was, in their words.
    pub text: String,
    /// The time it cost them, where they know it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<Minutes>,
    /// What `co` counts there; none where a member names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<Counts>,
}

/// What a gripe ends by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "lowercase")]
pub enum End {
    /// The subtask that mends it: the gripe is over once that is done.
    Subtask {
        /// The subtask.
        subtask: Subtask,
    },
    /// The decision that settles it.
    Decision {
        /// The decision.
        decision: DecisionId,
    },
    /// Nothing is done about it.
    No {
        /// Why.
        reason: String,
    },
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            End::Subtask { subtask } => subtask.fmt(f),
            End::Decision { decision } => decision.fmt(f),
            End::No { reason } => write!(f, "no: {reason}"),
        }
    }
}

/// How the plan holds the subtask that mends a gripe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mend {
    /// Not done yet.
    Waits,
    /// Done.
    Done,
    /// Dropped, or not in the plan.
    Dropped,
}

impl Mend {
    /// How the plan of its task in `tasks` holds `subtask`.
    pub fn of(
        tasks: &(impl Tasks + ?Sized),
        subtask: &Subtask,
    ) -> Result<Mend, StoreError> {
        let plan = tasks.plan(subtask.task.as_str())?;
        let row = plan.rows().into_iter().find(|row| row.id() == subtask.row);
        let ended = row.as_ref().map(RowState::ended);
        Ok(match ended {
            Some(None) => Mend::Waits,
            Some(Some(RowState::Done)) => Mend::Done,
            Some(Some(_)) | None => Mend::Dropped,
        })
    }
}

/// Where a gripe stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing<'g> {
    /// Nobody has answered it, its subtask was dropped, or it was named again after it was over.
    Open,
    /// This subtask mends it and is not done yet.
    InMend(&'g Subtask),
    /// It is over.
    Ended(&'g End),
}

/// A gripe: each time it was named, and its last end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gripe {
    /// Its id.
    pub id: GripeId,
    /// Each time it was named, the first one first.
    pub named: Vec<Naming>,
    /// Its last end.
    pub end: Option<Ended>,
    /// Since when it is open: first named then, or named again after it was over.
    pub opened: At,
}

/// A gripe as a list prints it, two lines.
#[derive(Clone, Copy, Debug)]
pub struct Shown<'g> {
    /// The gripe.
    pub gripe: &'g Gripe,
    /// Where it stands.
    pub standing: Standing<'g>,
}

/// The end of a gripe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    /// What it ends by.
    pub end: End,
    /// Whether it was named again after it was over.
    opened: bool,
}

impl Gripe {
    /// What it is, in the words of whoever named it first.
    pub fn text(&self) -> &str {
        self.named.first().map_or("", |first| first.text.as_str())
    }

    /// The members who named it, each once, by name.
    pub fn members(&self) -> BTreeSet<&str> {
        self.named.iter().map(|naming| naming.by.as_str()).collect()
    }

    /// The time it cost all who said so.
    pub fn minutes(&self) -> Minutes {
        let said = self.named.iter().filter_map(|naming| naming.minutes);
        Minutes(said.fold(0, |sum, Minutes(minutes)| sum.saturating_add(minutes)))
    }

    /// Whether it was named in no task but those that `shows` lets through.
    pub fn shows(&self, shows: impl Fn(&str) -> bool) -> bool {
        let mut rows = self.named.iter().filter_map(|naming| naming.row.as_ref());
        rows.all(|row| shows(row.task.as_str()))
    }

    /// Where it stands, `mend` telling how the plan holds a subtask.
    pub fn standing(
        &self,
        mend: impl FnOnce(&Subtask) -> Result<Mend, StoreError>,
    ) -> Result<Standing<'_>, StoreError> {
        let Some(Ended { end, .. }) = self.end.as_ref().filter(|ended| !ended.opened)
        else {
            return Ok(Standing::Open);
        };
        Ok(match end {
            End::Subtask { subtask } => match mend(subtask)? {
                Mend::Waits => Standing::InMend(subtask),
                Mend::Done => Standing::Ended(end),
                Mend::Dropped => Standing::Open,
            },
            End::Decision { .. } | End::No { .. } => Standing::Ended(end),
        })
    }

    /// Named once more; `opens` where it was over by then.
    fn again(&mut self, naming: Naming, opens: bool) {
        if let Some(end) = self.end.as_mut().filter(|_| opens) {
            end.opened = true;
            self.opened = naming.at;
        }
        self.named.push(naming);
    }

    /// Its words, in all the ways it was named.
    fn terms(&self) -> Terms {
        let texts: Vec<&str> = self
            .named
            .iter()
            .map(|naming| naming.text.as_str())
            .collect();
        Terms::of(&texts.join(" "))
    }
}

impl From<(GripeId, Naming)> for Gripe {
    /// The gripe that a first naming makes.
    fn from((id, naming): (GripeId, Naming)) -> Gripe {
        Gripe {
            id,
            opened: naming.at,
            named: vec![naming],
            end: None,
        }
    }
}

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Shown { gripe, standing } = self;
        let members: Vec<&str> = gripe.members().into_iter().collect();
        write!(f, "{}: {}\n  named ", gripe.id, gripe.text())?;
        match gripe.named.len() {
            1 => write!(f, "once")?,
            times => write!(f, "{times} times")?,
        }
        write!(f, " by {}; ", members.join(", "))?;
        match gripe.minutes() {
            Minutes(0) => write!(f, "nobody said how long it took")?,
            lost => write!(f, "{lost} lost")?,
        }
        match standing {
            Standing::Open => match &gripe.end {
                Some(ended) => writeln!(f, "; open again after {}", ended.end),
                None => writeln!(f),
            },
            Standing::InMend(subtask) => writeln!(f, "; in mend: {subtask}"),
            Standing::Ended(end) => writeln!(f, "; ended by {end}"),
        }
    }
}

/// Which gripe a member means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// The member has not said it: where some are near, nothing is recorded.
    Unsaid,
    /// None of those there are.
    New,
    /// This one.
    Same(GripeId),
}

/// What came of naming a gripe.
#[derive(Debug)]
pub enum Named<'g> {
    /// It is recorded by the line.
    Recorded {
        /// The gripe with this naming.
        gripe: Box<Gripe>,
        /// The line.
        line: Line,
    },
    /// These share words with it, best first, and the member has not said which is meant.
    Near(Vec<&'g Gripe>),
}

/// Why a gripe is not recorded.
#[derive(Debug, Error)]
pub enum GripeError {
    /// It has no text.
    #[error("a gripe needs its text")]
    Empty,
    /// It is no single line.
    #[error("a gripe is one line, without a control character")]
    Control,
    /// It holds a credential.
    #[error("the text holds a credential ({0}): name its place, never the value")]
    Secret(String),
    /// No gripe has the id.
    #[error("{0} is no gripe: `co gripes --all` lists them")]
    Unknown(GripeId),
    /// The plan of the subtask that mends it could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Refuses for GripeError {}

/// The gripes, by id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gripes {
    held: BTreeMap<GripeId, Gripe>,
    added: u32,
}

/// A line of the gripes log, which only a change of the [`Gripes`] makes.
#[derive(Debug, Serialize, Deserialize)]
pub struct Line {
    v: Version,
    #[serde(flatten)]
    row: Row,
}

impl LogRow for Line {
    const FOLDER: &'static str = "gripes";
}

impl Rows for Line {
    const LOG: &'static str = Self::FOLDER;
}

/// What a line of the gripes log records.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Row {
    /// A gripe nobody had named.
    Added {
        id: GripeId,
        #[serde(flatten)]
        naming: Naming,
    },
    /// A gripe named once more.
    Again {
        id: GripeId,
        /// Whether it was over by then, and so is open again.
        #[serde(default)]
        opens: bool,
        #[serde(flatten)]
        naming: Naming,
    },
    /// A gripe ended.
    Ended {
        id: GripeId,
        at: At,
        by: String,
        #[serde(flatten)]
        end: End,
    },
}

impl From<Row> for Line {
    fn from(row: Row) -> Line {
        Line { v: Version, row }
    }
}

impl FromStr for Gripes {
    type Err = LogError;

    /// The gripes the log's text records.
    fn from_str(log: &str) -> Result<Self, Self::Err> {
        let mut gripes = Gripes::default();
        for Line { row, .. } in Line::rows(log)? {
            match row {
                Row::Added { id, naming } => {
                    gripes.added += 1;
                    let gripe = Gripe::from((id, naming));
                    if gripes.held.insert(id, gripe).is_some() {
                        return Err(LogError::Repeated {
                            folder: Line::LOG,
                            id: id.to_string(),
                        });
                    }
                }
                Row::Again { id, opens, naming } => {
                    if let Some(gripe) = gripes.held.get_mut(&id) {
                        gripe.again(naming, opens);
                    }
                }
                Row::Ended { id, end, .. } => {
                    if let Some(gripe) = gripes.held.get_mut(&id) {
                        gripe.end = Some(Ended { end, opened: false });
                    }
                }
            }
        }
        Ok(gripes)
    }
}

impl Gripes {
    /// The gripes the store's log records.
    pub fn of(tasks: &(impl Tasks + ?Sized)) -> Result<Gripes, LogError> {
        Line::log_text(tasks)?.parse()
    }

    /// The tasks they were named in.
    pub fn tasks(&self) -> impl Iterator<Item = &str> {
        let named = self.held.values().flat_map(|gripe| &gripe.named);
        named.filter_map(|naming| Some(naming.row.as_ref()?.task.as_str()))
    }

    /// Those named in no task but the ones that `shows` lets through. The others keep their ids.
    pub fn shown(mut self, shows: impl Fn(&str) -> bool) -> Gripes {
        self.held.retain(|_, gripe| gripe.shows(&shows));
        self
    }

    /// All of them: the one that cost the most time first, then the one named most often, then the oldest.
    pub fn by_cost(&self) -> Vec<&Gripe> {
        let mut all: Vec<&Gripe> = self.held.values().collect();
        all.sort_by_key(|gripe| {
            (
                Reverse(gripe.minutes()),
                Reverse(gripe.named.len()),
                gripe.id,
            )
        });
        all
    }

    /// Those that nobody has answered, or that are open again, in the same order.
    pub fn open(&self, tasks: &(impl Tasks + ?Sized)) -> Result<Vec<&Gripe>, StoreError> {
        let mut open = Vec::new();
        for gripe in self.by_cost() {
            if gripe.standing(|subtask| Mend::of(tasks, subtask))? == Standing::Open {
                open.push(gripe);
            }
        }
        Ok(open)
    }

    /// The gripes that share two words with `text`, or its only one, best first; the ended ones too.
    pub fn near(&self, text: &str) -> Vec<&Gripe> {
        let asked = Terms::of(text);
        let least = asked.count().min(2);
        let near = asked.nearest(
            self.held
                .values()
                .map(|gripe| (gripe.id, gripe, gripe.terms())),
        );
        near.into_iter()
            .filter(|(held, _)| *held >= least)
            .map(|(_, gripe)| gripe)
            .collect()
    }

    /// Records `naming` on the gripe `which` means, or answers those near it. One that was over is open again; one in mend,
    /// as `mend` tells, stays so. Refused where its text is none, or no line, or holds a credential as `approvals` tells
    /// one.
    pub fn name(
        &self,
        which: Which,
        mut naming: Naming,
        approvals: &Approvals,
        mend: impl FnOnce(&Subtask) -> Result<Mend, StoreError>,
    ) -> Result<Named<'_>, GripeError> {
        naming.text = Gripes::line(&naming.text, approvals)?;
        if let Which::Same(id) = which {
            let mut gripe = self.held.get(&id).ok_or(GripeError::Unknown(id))?.clone();
            let opens = gripe.end.is_some()
                && !matches!(gripe.standing(mend)?, Standing::InMend(_));
            gripe.again(naming.clone(), opens);
            let line = Row::Again { id, opens, naming }.into();
            return Ok(Named::Recorded {
                gripe: Box::new(gripe),
                line,
            });
        }
        if which == Which::Unsaid {
            let near = self.near(&naming.text);
            if !near.is_empty() {
                return Ok(Named::Near(near));
            }
        }
        let id = GripeId::after(self.added);
        let gripe = Gripe::from((id, naming.clone()));
        let line = Row::Added { id, naming }.into();
        Ok(Named::Recorded {
            gripe: Box::new(gripe),
            line,
        })
    }

    /// The gripe `id` ended by `end`, and the line that records it; an earlier end is replaced.
    pub fn end(
        &self,
        id: GripeId,
        mut end: End,
        signature: Signature<'_>,
        approvals: &Approvals,
    ) -> Result<(Gripe, Line), GripeError> {
        if let End::No { reason } = &mut end {
            *reason = Gripes::line(reason, approvals)?;
        }
        let mut gripe = self.held.get(&id).ok_or(GripeError::Unknown(id))?.clone();
        gripe.end = Some(Ended {
            end: end.clone(),
            opened: false,
        });
        let row = Row::Ended {
            id,
            at: signature.at,
            by: signature.by.to_owned(),
            end,
        };
        Ok((gripe, row.into()))
    }

    /// `text` as a line of the log holds it, trimmed.
    fn line(text: &str, approvals: &Approvals) -> Result<String, GripeError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(GripeError::Empty);
        }
        if text.contains(char::is_control) {
            return Err(GripeError::Control);
        }
        match approvals.secret(text) {
            Some(leak) => Err(GripeError::Secret(leak)),
            None => Ok(text.to_owned()),
        }
    }
}
