//! `steps.jsonl` in a task's folder: in which steps each row of its plan is built, and which of them are done.

use crate::task::Of;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    mem,
    ops::RangeInclusive,
    slice,
    str::FromStr,
    sync::{
        Arc,
        LazyLock,
    },
};

use co_core::{
    At,
    Body,
    ChangeName,
    Event,
    PrState,
    PullRequestRef,
    checked_text,
    pattern,
};
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    Points,
    log::TaskRow,
    order::Subtask,
    store::StoreError,
    task::{
        LoadError,
        Task,
        TaskFile,
        Tasks,
    },
};

/// How many characters a step has at most where it is written: one line of a list. A stored one reads at any length.
const LONGEST: usize = 200;

/// A length of time in the words of a step, such as `a full hour`, `the same ten minutes` or `the day's`.
static SPAN: LazyLock<Regex> = pattern!(
    r"(?ix)\b (?:
        (?: half\ an | an? | one | two | three | four | five | six | seven | ten | twelve | \d+ )
            (?: \s+ (?: same | first | full | busy | whole | half | live | next ) )* \s+ (?: hour | day | night | week )s?
      | (?: (?: the | its | a ) \s+ )? (?: (?: same | first | full | busy | whole | half | live | next ) \s+ )+
            (?: hour | day | night | week )s?
      | the \s+ day's
      | (?: (?: the | its ) \s+ )? (?: (?: same | first | next ) \s+ )*
            (?: two | three | five | ten | fifteen | twenty | thirty | \d+ ) \s+ (?P<minutes> minutes )
    ) \b"
);
/// The words before a length of time that make it a limit or a rate: `within an hour`, `under a second an hour`.
const LIMIT_OR_RATE: [&str; 13] = [
    "within", "under", "below", "against", "than", "by", "every", "second", "seconds",
    "minute", "minutes", "once", "times",
];

/// What one step does, in a line.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct StepText(String);

/// A text that is no step.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("a step is one line of text: {0:?}")]
pub struct NoStep(String);

checked_text!(
    StepText,
    |text| !text.is_empty() && text.trim() == text && !text.contains(char::is_control),
    NoStep,
    NoStep
);

/// What `co` sees of a row by itself, and marks each step with that begins with its word: `merged: the reader`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    /// `request:`: a request is linked to the row.
    Request,
    /// `merged:`: a request of the row merged.
    Merged,
    /// `live:`: a look saw the row work, or its member ended it with what was seen of it live.
    Live,
}

impl Sight {
    const ALL: [Sight; 3] = [Sight::Request, Sight::Merged, Sight::Live];

    fn word(self) -> &'static str {
        match self {
            Sight::Request => "request",
            Sight::Merged => "merged",
            Sight::Live => "live",
        }
    }

    /// Each time it was seen of a row under any of its `names`, the first one first; a request once.
    fn seen<'t>(self, names: &[(&'t Task, &str)]) -> Vec<Sighted<'t>> {
        let mut seen: Vec<_> = names
            .iter()
            .flat_map(|(task, row)| self.seen_as(task, row))
            .collect();
        seen.sort_by_key(|seen| seen.mark.at);
        let mut told = BTreeSet::new();
        seen.retain(|seen| seen.change.is_none_or(|change| told.insert(change)));
        seen
    }

    /// Each time it was seen of `row` in `task`.
    fn seen_as<'t>(self, task: &'t Task, row: &str) -> Vec<Sighted<'t>> {
        match self {
            Sight::Request => {
                let stands = |pr: &&ChangeName| {
                    let settled = task.settled.get(*pr);
                    settled.is_none_or(|settled| settled.body.state != PrState::Closed)
                };
                let links = task.requests_of(row, Of::Work).filter(stands);
                let mark = |pr: &'t ChangeName| {
                    let mark = match task.prs.get(pr) {
                        Some(author) => Mark {
                            at: task.linked_at(pr)?,
                            session: author.clone(),
                        },
                        None => task.join_of(pr, row)?.clone(),
                    };
                    Some(Sighted {
                        change: Some(pr),
                        pr: task.shown_by(pr),
                        mark,
                        over: task.settled.get(pr).map(|settled| settled.at),
                    })
                };
                links.filter_map(mark).collect()
            }
            Sight::Merged => {
                let merges = task
                    .requests_of(row, Of::Work)
                    .filter(|pr| task.merged(*pr));
                let mark = |pr: &'t ChangeName| {
                    let settled = task.settled.get(pr)?;
                    let mark = Mark {
                        at: settled.at,
                        session: settled.session.clone(),
                    };
                    Some(Sighted {
                        change: Some(pr),
                        pr: task.shown_by(pr),
                        mark,
                        over: Some(settled.at),
                    })
                };
                merges.filter_map(mark).collect()
            }
            Sight::Live => {
                // A look that ends its row writes both, and saw it once.
                let mut by_look = false;
                let ends = task.events_of(row).filter(|(_, event)| {
                    let before = mem::take(&mut by_look);
                    match &event.body {
                        Body::LookEnded(ended) => {
                            by_look = !ended.found.fails();
                            by_look
                        }
                        Body::Finished(finished) => finished.seen.is_some() && !before,
                        _ => false,
                    }
                });
                let mark = |(_, event): (usize, &Event)| {
                    let mark = Mark {
                        at: event.at,
                        session: event.session.clone(),
                    };
                    Sighted {
                        change: None,
                        pr: None,
                        mark,
                        over: None,
                    }
                };
                ends.map(mark).collect()
            }
        }
    }
}

/// One time that `co` saw a row's request, its merge or the row's live end.
struct Sighted<'t> {
    /// The change.
    change: Option<&'t ChangeName>,
    /// The request that it is or that shows it.
    pr: Option<&'t PullRequestRef>,
    /// Who did it, and when.
    mark: Mark,
    /// When the request merged or closed.
    over: Option<At>,
}

impl StepText {
    /// The one request it names by its link, whose sight alone marks it.
    fn request(&self) -> Option<PullRequestRef> {
        PullRequestRef::sole_link(&self.0)
    }

    /// What `co` has to see for it to be done; none for a step that a member marks.
    pub fn sight(&self) -> Option<Sight> {
        let (word, _) = self.0.split_once(':')?;
        Sight::ALL
            .into_iter()
            .find(|sight| word.eq_ignore_ascii_case(sight.word()))
    }

    /// The length of time, in its own words, that has to pass while it is done: `an hour` in `live: the calls of an hour`.
    /// Of a step that also builds something only the part behind `live:` counts.
    pub fn lasts(&self) -> Option<&str> {
        let look = self.0.to_ascii_lowercase().rfind("live:");
        let look = &self.0[look.unwrap_or(0)..];
        SPAN.captures_iter(look).find_map(|found| {
            let span = found.get(0)?;
            let before = look[..span.start()].split_whitespace().next_back();
            let before = before.unwrap_or_default().to_ascii_lowercase();
            // Minutes from one event to the next, or an answer's time, are read in one look.
            let rest = &look[span.end()..];
            let between = found.name("minutes").is_some()
                && (before == "in"
                    || rest.starts_with(" after")
                    || rest.starts_with(" before"));
            (!between && !LIMIT_OR_RATE.contains(&before.as_str()))
                .then_some(span.as_str())
        })
    }
}

/// The steps of one row as their writer gives them, in the order they are done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepList(Vec<StepText>);

/// A text that is no list of steps.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum NoSteps {
    /// A line is no step.
    #[error(transparent)]
    Step(#[from] NoStep),
    /// A line is too long.
    #[error("a step has at most {LONGEST} characters: {0}")]
    Long(StepText),
    /// Two lines say the same.
    #[error("two steps say the same: {0}")]
    Twice(StepText),
    /// A step stands above the first row's name.
    #[error("name the row on a line of its own above its steps: {0}")]
    Rowless(StepText),
    /// Two lists name one row.
    #[error("the steps of `{0}` are given twice")]
    RowTwice(String),
}

impl TryFrom<Vec<StepText>> for StepList {
    type Error = NoSteps;

    fn try_from(steps: Vec<StepText>) -> Result<StepList, NoSteps> {
        if let Some(long) = steps.iter().find(|step| step.0.chars().count() > LONGEST) {
            return Err(NoSteps::Long(long.clone()));
        }
        let again = |(at, step): &(usize, &StepText)| steps[..*at].contains(step);
        match steps.iter().enumerate().find(again) {
            Some((_, step)) => Err(NoSteps::Twice(step.clone())),
            None => Ok(StepList(steps)),
        }
    }
}

/// The steps that a writer gives a row: a list of its own, or `from T-0001/Page`, those of the row it was before.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<StepText>")]
pub enum GivenSteps {
    /// A list.
    List(StepList),
    /// The steps of this row with their marks.
    From(Subtask),
}

impl TryFrom<Vec<StepText>> for GivenSteps {
    type Error = NoSteps;

    fn try_from(steps: Vec<StepText>) -> Result<GivenSteps, NoSteps> {
        if let [one] = steps.as_slice()
            && let Some(from) = one.0.strip_prefix("from ")
            && let Ok(from) = from.trim().parse()
        {
            return Ok(GivenSteps::From(from));
        }
        steps.try_into().map(GivenSteps::List)
    }
}

impl FromStr for GivenSteps {
    type Err = NoSteps;

    /// A step for each line that is not empty, a list's `- ` before it left out.
    fn from_str(text: &str) -> Result<GivenSteps, NoSteps> {
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let steps = lines.map(|line| {
            line.strip_prefix("- ")
                .unwrap_or(line)
                .trim_start()
                .parse::<StepText>()
        });
        steps.collect::<Result<Vec<_>, _>>()?.try_into()
    }
}

/// The steps given for one row of a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowList {
    /// The row, by its short name.
    pub row: String,
    /// Its steps.
    pub steps: GivenSteps,
}

/// The steps given for several rows of a plan: each row's name on a line, and below it its steps, each behind `- `.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowLists(pub Vec<RowList>);

impl FromStr for RowLists {
    type Err = NoSteps;

    fn from_str(text: &str) -> Result<RowLists, NoSteps> {
        let mut rows: Vec<(String, Vec<StepText>)> = Vec::new();
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let Some(step) = line.strip_prefix("- ") else {
                let row = line.trim_end_matches(':').to_owned();
                if rows.iter().any(|(named, _)| *named == row) {
                    return Err(NoSteps::RowTwice(row));
                }
                rows.push((row, Vec::new()));
                continue;
            };
            let step: StepText = step.trim_start().parse()?;
            match rows.last_mut() {
                Some((_, steps)) => steps.push(step),
                None => return Err(NoSteps::Rowless(step)),
            }
        }
        let list = |(row, steps): (String, Vec<StepText>)| {
            Ok(RowList {
                row,
                steps: steps.try_into()?,
            })
        };
        Ok(RowLists(
            rows.into_iter().map(list).collect::<Result<_, NoSteps>>()?,
        ))
    }
}

impl StepList {
    /// How many steps a row of `points` has: one is enough for the smallest, the one that says how it is seen to work.
    pub fn wanted(points: Option<Points>) -> RangeInclusive<usize> {
        match points.map(u8::from) {
            Some(0 | 1) => 1..=7,
            _ => 3..=7,
        }
    }

    /// Each step.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &StepText> {
        self.0.iter()
    }

    /// The last step, which says how one sees that the row works.
    pub fn look(&self) -> Option<&StepText> {
        self.0.last()
    }
}

/// A line of the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StepRow {
    at: At,
    /// Who wrote it.
    session: String,
    /// The plan's row, by its short name.
    row: String,
    #[serde(flatten)]
    body: StepBody,
}

impl TaskRow for StepRow {
    const FILE: TaskFile = TaskFile::Steps;
}

/// What a line records.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum StepBody {
    /// The row's steps, in place of those before.
    Written {
        steps: Vec<StepText>,
        /// The rows it was before, whose requests are its own too.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        was: Vec<Subtask>,
        /// When the first list of the row it was before was written.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<At>,
    },
    /// One of them is done.
    Done { step: StepText },
    /// One of them is open again.
    Reopened { step: StepText },
    /// A kind of a later version.
    #[serde(other)]
    Unknown,
}

impl StepRow {
    /// Those of the file of the task `task_id`, without a last line cut short.
    pub fn all(
        tasks: &(impl Tasks + ?Sized),
        task_id: &str,
    ) -> Result<Vec<StepRow>, StepsError> {
        let text = tasks.text(task_id, TaskFile::Steps)?;
        let whole = text.rfind('\n').map_or("", |end| &text[..end]);
        let read = |(line, written)| {
            serde_json::from_str(written).map_err(|source| StepsError::Unread {
                task: task_id.to_owned(),
                line,
                source,
            })
        };
        (1..).zip(whole.lines()).map(read).collect()
    }

    /// Who wrote it.
    pub fn session(&self) -> &str {
        &self.session
    }

    /// Whether this version writes its kind.
    pub fn is_known(&self) -> bool {
        self.body != StepBody::Unknown
    }

    /// The rows whose steps it takes over.
    pub fn was(&self) -> &[Subtask] {
        match &self.body {
            StepBody::Written { was, .. } => was,
            StepBody::Done { .. } | StepBody::Reopened { .. } | StepBody::Unknown => &[],
        }
    }

    /// Whether it is the mark `standing`, which stands at the row `was`.
    pub fn repeats(&self, standing: &StepRow, was: &Subtask) -> bool {
        let marks =
            matches!(self.body, StepBody::Done { .. } | StepBody::Reopened { .. });
        marks
            && standing.row == was.row
            && (self.at, &self.session, &self.body)
                == (standing.at, &standing.session, &standing.body)
    }

    /// `steps` for the row named `row`, written by `session`.
    pub fn written(at: At, session: &str, row: &str, steps: StepList) -> StepRow {
        StepRow {
            at,
            session: session.to_owned(),
            row: row.to_owned(),
            body: StepBody::Written {
                steps: steps.0,
                was: Vec::new(),
                since: None,
            },
        }
    }

    /// `steps`, those of `from`, for the row named `row`, which it is now, written by `session`; each mark of a member
    /// goes along as it was set.
    pub fn moved(
        at: At,
        session: &str,
        row: &str,
        from: &Subtask,
        steps: &Steps,
    ) -> Vec<StepRow> {
        let written = StepRow {
            at,
            session: session.to_owned(),
            row: row.to_owned(),
            body: StepBody::Written {
                steps: steps.iter().map(|step| step.text.clone()).collect(),
                was: [slice::from_ref(from), &steps.was].concat(),
                since: steps.since,
            },
        };
        let marks = steps.iter().flat_map(|step| {
            let opened = step.opened.iter();
            let opened = opened
                .map(|mark| StepRow::reopened(mark.at, &mark.session, row, &step.text));
            let done = step.mark.iter();
            opened.chain(
                done.map(|mark| StepRow::done(mark.at, &mark.session, row, &step.text)),
            )
        });
        [written].into_iter().chain(marks).collect()
    }

    /// The mark of `session` on `step` of the row named `row`.
    pub fn done(at: At, session: &str, row: &str, step: &StepText) -> StepRow {
        StepRow {
            at,
            session: session.to_owned(),
            row: row.to_owned(),
            body: StepBody::Done { step: step.clone() },
        }
    }

    /// The word of `session` that `step` of the row named `row` is not done after all.
    pub fn reopened(at: At, session: &str, row: &str, step: &StepText) -> StepRow {
        StepRow {
            at,
            session: session.to_owned(),
            row: row.to_owned(),
            body: StepBody::Reopened { step: step.clone() },
        }
    }
}

/// When a step was done, and which session said so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    /// When.
    pub at: At,
    /// The session.
    pub session: String,
}

/// One step of a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowStep {
    /// What it does.
    pub text: StepText,
    /// Its mark; none while it is not done.
    pub mark: Option<Mark>,
    /// The step of `co`'s that shows it done: itself, or one that stands behind it. Its mark is not a member's to take.
    pub shown: Option<StepText>,
    /// When it was last opened again. A look at the row live counts for it only after that.
    opened: Option<Mark>,
}

impl RowStep {
    /// Whether it was opened again since `at`, or in that same moment.
    fn opened_since(&self, at: At) -> bool {
        self.opened.as_ref().is_some_and(|opened| opened.at >= at)
    }
}

/// A step that nobody has built yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenStep {
    /// Its number among them, from 1.
    pub number: usize,
    /// How many steps its row has.
    pub all: usize,
    /// What it builds.
    pub text: StepText,
}

/// The steps of one row, in their order. Printed as `3 of 5`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Steps {
    list: Vec<RowStep>,
    /// The rows it was before, the last one first.
    was: Vec<Subtask>,
    /// When the first list was written: a request that was over by then is no part of it. None where nobody noted it.
    since: Option<At>,
    /// Of each sight, how many requests that were over by then no member's mark stands for yet.
    earlier: Vec<(Sight, usize)>,
}

impl Steps {
    /// Each step.
    pub fn iter(&self) -> impl Iterator<Item = &RowStep> {
        self.list.iter()
    }

    /// Whether they came from the row `from`.
    pub fn came_from(&self, from: &Subtask) -> bool {
        self.was.contains(from)
    }

    /// The step that a reader counts as `number`, from 1.
    pub fn numbered(&self, number: usize) -> Option<&RowStep> {
        self.list.get(number.checked_sub(1)?)
    }

    /// Whether a member marks `step`, one that `co` marks: a request that was over before the first list stands for it.
    pub fn takes_by_hand(&self, step: &RowStep) -> bool {
        step.text.request().is_none()
            && step.text.sight().is_some_and(|sight| self.left(sight) > 0)
    }

    /// How many requests that merged before the first list a member can still mark an open step for.
    pub fn merged_before(&self) -> usize {
        let open = |step: &&RowStep| {
            step.mark.is_none() && step.text.sight() == Some(Sight::Merged)
        };
        let open = self
            .list
            .iter()
            .filter(open)
            .filter(|step| self.takes_by_hand(step));
        open.count().min(self.left(Sight::Merged))
    }

    fn left(&self, sight: Sight) -> usize {
        let earlier = self.earlier.iter().find(|(of, _)| *of == sight);
        earlier.map_or(0, |(_, left)| *left)
    }

    /// How many are done.
    pub fn done(&self) -> usize {
        self.list.iter().filter(|step| step.mark.is_some()).count()
    }

    /// How many there are.
    pub fn all(&self) -> usize {
        self.list.len()
    }

    /// How many merges of them are still to come, without those that were over before the first list was written.
    pub fn merges_left(&self) -> usize {
        let to_come = |step: &&RowStep| {
            step.mark.is_none() && step.text.sight() == Some(Sight::Merged)
        };
        let open = self.list.iter().filter(to_come).count();
        open.saturating_sub(self.merged_before())
    }

    /// The first open step that builds something: neither the last one, which says how one sees that it works, nor one
    /// that such a look marks.
    pub fn to_build(&self) -> Option<OpenStep> {
        let (_, before) = self.list.split_last()?;
        let builds = |step: &&RowStep| {
            step.mark.is_none() && step.text.sight() != Some(Sight::Live)
        };
        let (number, step) = (1..).zip(before).find(|(_, step)| builds(step))?;
        Some(OpenStep {
            number,
            all: self.all(),
            text: step.text.clone(),
        })
    }

    /// The first open step of a member's own that stands before a merge or a look at it live: while there is one, a request
    /// that waits holds only a part.
    pub fn to_write(&self) -> Option<&StepText> {
        let over = |step: &RowStep| {
            step.mark.is_none()
                && matches!(step.text.sight(), Some(Sight::Merged | Sight::Live))
        };
        let last = self.list.len().saturating_sub(1);
        let until = self.list.iter().position(over).unwrap_or(last);
        let mut open = self
            .list
            .iter()
            .take(until)
            .filter(|step| step.mark.is_none());
        open.find(|step| step.text.sight().is_none())
            .map(|step| &step.text)
    }

    /// The steps that are done and that `now` does not have, so that their marks go with them.
    pub fn undone_by(&self, now: &Steps) -> impl Iterator<Item = &RowStep> {
        let done = self.list.iter().filter(|step| step.mark.is_some());
        done.filter(|step| now.iter().all(|kept| kept.text != step.text))
    }

    /// The steps `texts` of a list written `at`, each with the mark that the same text has here; a row that was others
    /// `was` before, with a first list from `since`, or that was some already, stays theirs.
    fn rewritten(
        &self,
        at: At,
        texts: Vec<StepText>,
        was: Vec<Subtask>,
        since: Option<At>,
    ) -> Steps {
        let step = |text: StepText| {
            let held = self.list.iter().find(|step| step.text == text);
            RowStep {
                mark: held.and_then(|step| step.mark.clone()),
                opened: held.and_then(|step| step.opened.clone()),
                text,
                shown: None,
            }
        };
        let first = self.list.is_empty();
        Steps {
            list: texts.into_iter().map(step).collect(),
            since: match was.is_empty() {
                true if first => Some(at),
                true => self.since,
                false => since,
            },
            was: if was.is_empty() {
                self.was.clone()
            } else {
                was
            },
            earlier: Vec::new(),
        }
    }

    /// Marks what `co` sees of the row under each of its `names`, a task and a row of it. A step that names a request
    /// waits for that one; of the others the first one open that waits for a merge gets the first merge, the second one
    /// the second, and likewise for each sight. A request that was over before the first list counts for none of them.
    /// The steps stand in the order they are done, so a member's own before such a step is done as well, and with the
    /// row's live end each one is.
    fn see(&mut self, names: &[(&Task, &str)]) {
        for sight in Sight::ALL {
            let waiting: Vec<usize> = (0..self.list.len())
                .filter(|at| self.list[*at].text.sight() == Some(sight))
                .collect();
            if waiting.is_empty() {
                continue;
            }
            let named: Vec<PullRequestRef> = waiting
                .iter()
                .filter_map(|at| self.list[*at].text.request())
                .collect();
            let (of_named, others): (Vec<_>, Vec<_>) = sight
                .seen(names)
                .into_iter()
                .partition(|seen| seen.pr.is_some_and(|pr| named.contains(pr)));
            let (earlier, mut others): (Vec<_>, Vec<_>) =
                others.into_iter().partition(|seen| self.begun_after(seen));
            others.reverse();
            let mut by_hand = 0;
            for at in waiting {
                let step = &self.list[at];
                let seen = match step.text.request() {
                    Some(pr) => of_named
                        .iter()
                        .find(|seen| seen.pr == Some(&pr))
                        .map(|seen| &seen.mark)
                        .cloned(),
                    None if step.mark.is_some() => {
                        by_hand += 1;
                        None
                    }
                    None if sight == Sight::Live => Steps::look(step, &mut others),
                    None => others.pop().map(|seen| seen.mark),
                };
                if let Some(mark) = seen {
                    self.show(at, sight, &mark);
                }
            }
            self.earlier
                .push((sight, earlier.len().saturating_sub(by_hand)));
        }
    }

    /// The first of `looks`, the latest of which stands first, that came after `step` was opened again; else the last one
    /// before it.
    fn look(step: &RowStep, looks: &mut Vec<Sighted<'_>>) -> Option<Mark> {
        let mut look = looks.pop()?.mark;
        while step.opened_since(look.at)
            && let Some(later) = looks.pop()
        {
            look = later.mark;
        }
        Some(look)
    }

    /// Whether the row's first list was begun after the request that `seen` tells of was over.
    fn begun_after(&self, seen: &Sighted<'_>) -> bool {
        self.since
            .zip(seen.over)
            .is_some_and(|(since, over)| over < since)
    }

    /// Marks the step at `at`, which `co` saw done, and those before it that are done with it. A look at the row live from
    /// before that step was opened again marks those before it alone.
    fn show(&mut self, at: usize, sight: Sight, mark: &Mark) {
        let shown = self.list[at].text.clone();
        self.list[at].mark = Some(mark.clone());
        for step in &mut self.list[..=at] {
            if sight == Sight::Live || step.text.sight().is_none() || step.text == shown {
                step.mark.get_or_insert_with(|| mark.clone());
                step.shown = Some(shown.clone());
            }
        }
        let step = &mut self.list[at];
        if sight == Sight::Live && step.opened_since(mark.at) {
            step.mark = None;
            step.shown = None;
        }
    }

    fn marked(&mut self, text: &StepText, mark: Mark) {
        // The first mark tells when it was done.
        if let Some(step) = self.list.iter_mut().find(|step| step.text == *text) {
            step.mark.get_or_insert(mark);
        }
    }
}

impl fmt::Display for Steps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} of {}", self.done(), self.all())
    }
}

/// Why a task's steps do not read.
#[derive(Debug, Error)]
pub enum StepsError {
    /// The store could not be read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The task's log does not read.
    #[error(transparent)]
    Task(#[from] LoadError),
    /// A line is no row of the file.
    #[error("{task}/{} line {line}: {source}", TaskFile::Steps)]
    Unread {
        /// The task.
        task: String,
        /// The line's number, from 1.
        line: usize,
        /// Why it reads as no row.
        source: serde_json::Error,
    },
}

/// Which rows have steps, where a company offers no row without them.
#[derive(Clone, Debug, Default)]
pub struct Listed(BTreeMap<String, Arc<RowSteps>>);

impl Listed {
    /// Those of the open ones of `open`, tasks of `tasks`. A task whose steps do not read is left out.
    pub fn of<'t>(
        tasks: &(impl Tasks + ?Sized),
        open: impl IntoIterator<Item = &'t Task>,
    ) -> Listed {
        let read = open.into_iter().filter(|task| task.open()).filter_map(|task| {
            let steps = tasks.steps(&task.id);
            let steps = steps.inspect_err(|error| {
                tracing::warn!(task = task.id, %error, "its rows are offered whether they have steps or not");
            });
            Some((task.id.clone(), steps.ok()?))
        });
        Listed(read.collect())
    }

    /// Whether the row `row` of `task` has steps, or its task's steps do not read.
    pub fn has(&self, task: &str, row: &str) -> bool {
        self.0
            .get(task)
            .is_none_or(|steps| steps.of_row(row).is_some())
    }
}

/// The steps of a task's rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowSteps(BTreeMap<String, Steps>);

impl RowSteps {
    /// Those of the task `task_id`, with the marks of their members and those that `co` sees by itself.
    pub fn of(
        tasks: &(impl Tasks + ?Sized),
        task_id: &str,
    ) -> Result<RowSteps, StepsError> {
        let rows = Arc::unwrap_or_clone(tasks.steps(task_id)?);
        if rows.0.is_empty() {
            return Ok(rows);
        }
        let mut held = vec![Arc::new(tasks.load(task_id)?)];
        for was in rows.0.values().flat_map(|steps| &steps.was) {
            if held.iter().any(|task| task.id == was.task.as_str()) {
                continue;
            }
            match tasks.load(was.task.as_str()) {
                Ok(task) => held.push(Arc::new(task)),
                // Only what `co` saw of the row there is then missing.
                Err(error) => {
                    tracing::warn!(%was, %error, "a row's steps are read without the task it came from")
                }
            }
        }
        Ok(rows.seen(&held[0], &held))
    }

    /// The same of `task`, whose log and those of the tasks its rows came from are read already: they are of `held`.
    pub fn among(
        tasks: &(impl Tasks + ?Sized),
        task: &Task,
        held: &[Arc<Task>],
    ) -> Result<RowSteps, StepsError> {
        Ok(Arc::unwrap_or_clone(tasks.steps(&task.id)?).seen(task, held))
    }

    /// These of `task` with what `co` sees by itself, in it and in the tasks of `held` that its rows came from.
    fn seen(mut self, task: &Task, held: &[Arc<Task>]) -> RowSteps {
        for (row, steps) in &mut self.0 {
            let was = steps.was.clone();
            let before = was.iter().filter_map(|was| {
                let from = held.iter().find(|task| task.id == was.task.as_str())?;
                Some((&**from, was.row.as_str()))
            });
            let names: Vec<(&Task, &str)> =
                [(task, row.as_str())].into_iter().chain(before).collect();
            steps.see(&names);
        }
        self
    }

    /// Those of the task `task_id` with the marks of its members alone, read from their file without a last line cut
    /// short.
    pub(crate) fn read(
        tasks: &(impl Tasks + ?Sized),
        task_id: &str,
    ) -> Result<RowSteps, StepsError> {
        let mut rows = RowSteps::default();
        for row in StepRow::all(tasks, task_id)? {
            rows.add(row);
        }
        Ok(rows)
    }

    /// These once `lines` are written.
    pub fn with(&self, lines: &[StepRow]) -> RowSteps {
        let mut rows = self.clone();
        lines.iter().cloned().for_each(|line| rows.add(line));
        rows
    }

    /// The steps that are done here and that their row does not have in `after`, each with its row.
    pub fn lost_in(&self, after: &RowSteps) -> Vec<(String, RowStep)> {
        let lost = |(row, steps): (&String, &Steps)| {
            let now = after.0.get(row).cloned().unwrap_or_default();
            let lost: Vec<_> = steps
                .undone_by(&now)
                .map(|step| (row.clone(), step.clone()))
                .collect();
            lost
        };
        self.0.iter().flat_map(lost).collect()
    }

    fn add(&mut self, row: StepRow) {
        let steps = self.0.entry(row.row).or_default();
        match row.body {
            StepBody::Written {
                steps: texts,
                was,
                since,
            } => *steps = steps.rewritten(row.at, texts, was, since),
            StepBody::Done { step } => {
                let mark = Mark {
                    at: row.at,
                    session: row.session,
                };
                steps.marked(&step, mark);
            }
            StepBody::Reopened { step } => {
                let opened = Mark {
                    at: row.at,
                    session: row.session,
                };
                for held in steps.list.iter_mut().filter(|held| held.text == step) {
                    held.mark = None;
                    held.opened = Some(opened.clone());
                }
            }
            StepBody::Unknown => {}
        }
    }

    /// Those of the row with the short name `row`; none where nobody wrote any.
    pub fn of_row(&self, row: &str) -> Option<&Steps> {
        self.0.get(row).filter(|steps| steps.all() > 0)
    }
}
