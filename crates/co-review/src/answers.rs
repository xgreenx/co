//! `answers/<owner>-<repo>-<n>.jsonl` in a task's folder, one file for each pull request: what its author was asked at
//! each head, what it answered, and how a reviewer judged each answer; and what each reviewer was asked for its role,
//! with its answers. [`AnswerLog`] tells from it what is open at a head. `answers.jsonl` holds the lines that an older
//! co wrote for all pull requests of the task; it is read for a pull request without a file of its own, and the first
//! line written for one brings its older lines into its own file.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    fmt,
};

use co_core::{
    AnsweredPoint,
    At,
    DifferenceId,
    InScope,
    PointAnswer,
    PointAnswered,
    PointId,
    PullRequestRef,
    QuestionId,
    RoleKey,
    ScopeName,
    Sha,
    VerdictAct,
    checked_text,
};
use co_ledger::LogError;
use co_lints::LintName;
use co_store::{
    log::TaskRow,
    store::Write,
    task::{
        TaskFile,
        Tasks,
    },
};
use indexmap::IndexSet;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    company::CompanyError,
    outside::{
        CallId,
        CallKind,
        OutsideCall,
        QuestionName,
    },
};

mod asking;
mod bonded;
mod changed;
mod given;
pub(crate) mod kept;
mod linted;
mod pointed;
mod traces;
mod uses;
mod ways;

pub use asking::{
    AskedAt,
    AskedTask,
    ByContent,
    CodeChecks,
    Looked,
    ToAuthor,
    ToReview,
    ToldAuthor,
    Weighed,
};
pub(crate) use asking::{
    AuthorPut,
    Picked,
};
pub(crate) use bonded::Unfitting;
pub use bonded::{
    AskedBond,
    AuthorsSides,
    Compares,
};
use bonded::{
    Moved,
    SideAnswered,
};
pub(crate) use changed::PointsWait;
pub use changed::{
    Answering,
    AsksOwner,
    ChangedPoint,
    StillAsks,
};
pub(crate) use given::{
    Entry,
    Places,
    UNBUILT,
};
pub use given::{
    Given,
    GivenAnswers,
    GivenAnswersError,
    GivenBond,
    GivenGrounds,
    GivenTrace,
    Own,
};
use kept::KeptHead;
pub use linted::{
    CountsLints,
    LintCount,
    LintCounts,
};
pub use pointed::OwnerPoint;
pub(crate) use pointed::PointJudge;
use traces::{
    TraceAnswered,
    Traced,
};
use uses::ToldUses;
use ways::Followed;
pub use ways::{
    AskedWay,
    Callers,
    NoCallers,
};

/// How many of the lines that put a change in a scope stand beside its questions.
const SHOWN: usize = 3;
/// How many characters of a removed line stand there.
const TEXT_SHOWN: usize = 60;

/// The name of a set of questions.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct SetName(String);

checked_text!(
    SetName,
    |text| !text.is_empty() && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
    String,
    |text| format!("a set's name is lower-case letters and `-`: {text:?}")
);

impl SetName {
    /// The set asked once for each call to another service.
    pub(crate) fn calls() -> SetName {
        SetName("calls".to_owned())
    }

    /// The set asked once for each way up from the change that no test goes through.
    pub(crate) fn ways() -> SetName {
        SetName("ways".to_owned())
    }

    /// The set asked once for each trace of the change.
    pub(crate) fn traces() -> SetName {
        SetName("traces".to_owned())
    }

    /// The set asked once for each other side of a bond of the change's rows.
    pub(crate) fn bonds() -> SetName {
        SetName("bonds".to_owned())
    }

    /// The set asked once for each point of the owner that a row of the change builds.
    pub(crate) fn points() -> SetName {
        SetName("points".to_owned())
    }

    /// The set asked once for each place that a lint finds: its questions have the lints' names.
    pub(crate) fn lints() -> SetName {
        SetName("lints".to_owned())
    }

    /// The set asked once for each place that a check which the repository keeps finds: its questions have the checks' names.
    pub(crate) fn kept() -> SetName {
        SetName("kept".to_owned())
    }

    /// Whether its questions are about what a program finds: a mend ends one, and only a reason in words answers it.
    pub(crate) fn is_found(&self) -> bool {
        [SetName::lints(), SetName::kept()].contains(self)
    }
}

/// A line of the file.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AnswerRow {
    at: At,
    session: String,
    url: PullRequestRef,
    sha: Sha,
    /// The act that a reviewer's verdict names, in the line of what they answered with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    act: Option<VerdictAct>,
    #[serde(flatten)]
    body: RowBody,
}

impl AnswerRow {
    /// Who wrote it.
    pub(crate) fn session(&self) -> &str {
        &self.session
    }

    /// Whether this version writes its kind.
    pub(crate) fn is_known(&self) -> bool {
        self.body != RowBody::Unknown
    }

    /// Whether `answers.jsonl` of the task `task_id` holds it.
    pub(crate) fn is_shared(
        &self,
        tasks: &(impl Tasks + ?Sized),
        task_id: &str,
    ) -> Result<bool, LogError> {
        Ok(AnswerLog::shared(tasks, task_id, &[&self.url])?.contains(self))
    }

    /// The change and the role of a reviewer's answers that say they are a review apart from any work on it.
    pub(crate) fn reviews_apart(&self) -> Option<(&PullRequestRef, &RoleKey)> {
        let role = self.role()?;
        (self.act == Some(VerdictAct::Review)).then_some((&self.url, role))
    }

    /// The role that a reviewer is asked or answers in; none in an author's line.
    pub(crate) fn role(&self) -> Option<&RoleKey> {
        match &self.body {
            RowBody::ReviewAsked { role, .. }
            | RowBody::ReviewAnswered { role, .. }
            | RowBody::TracesPut { role, .. }
            | RowBody::TracesAnswered { role, .. }
            | RowBody::SidesPut { role, .. }
            | RowBody::SidesAnswered { role, .. } => Some(role),
            RowBody::Asked(_)
            | RowBody::Answered { .. }
            | RowBody::Refused(_)
            | RowBody::Judged { .. }
            | RowBody::Stricter { .. }
            | RowBody::Unknown => None,
        }
    }
}

impl TaskRow for AnswerRow {
    const FILE: TaskFile = TaskFile::Answers;

    fn file(&self) -> String {
        AnswerLog::file(&self.url)
    }
}

/// Who answers what a reviewer is asked: a session by the act that its verdict names. What it answered by the one act says
/// nothing of the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Answerer<'a> {
    pub(crate) session: &'a str,
    pub(crate) act: Option<VerdictAct>,
}

impl Answerer<'_> {
    /// Whether `row` holds its own answers, or what was put to it.
    pub(crate) fn wrote(self, row: &AnswerRow) -> bool {
        row.session == self.session && row.act == self.act
    }
}

/// The name of the files of single pull requests, as an error names them.
pub(crate) const OWN_FILES: &str = "answers/";

/// Writes the lines of a pull request's questions and answers.
pub(crate) trait AddAnswers {
    /// Appends `rows` to their pull requests' files; `kind` names the part in the commit. The first line into the file of
    /// a pull request brings that pull request's lines of `answers.jsonl` there before it.
    fn add_answers(
        &mut self,
        task_id: &str,
        rows: &[AnswerRow],
        kind: &str,
    ) -> Result<(), CompanyError>;
}

impl AddAnswers for Write<'_> {
    fn add_answers(
        &mut self,
        task_id: &str,
        rows: &[AnswerRow],
        kind: &str,
    ) -> Result<(), CompanyError> {
        let urls: IndexSet<&PullRequestRef> = rows.iter().map(|row| &row.url).collect();
        for url in urls {
            if self.listed(&format!("{task_id}/{}", AnswerLog::file(url)))? {
                continue;
            }
            let older = AnswerLog::shared(&*self, task_id, &[url])?;
            self.add_task_rows(task_id, &older, "answers by pull request")?;
        }
        Ok(self.add_task_rows(task_id, rows, kind)?)
    }
}

/// What a line records.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum RowBody {
    /// What the change at the head asks, once per head.
    Asked(AskedHere),
    /// The author's answers.
    Answered { answers: Vec<Answered> },
    /// An approve refused, and the questions it waits for.
    Refused(Waiting),
    /// The reviewer's judgements.
    Judged { judgements: Vec<Judged> },
    /// The questions of its role put to a reviewer, once per head.
    #[serde(rename = "review-asked")]
    ReviewAsked {
        role: RoleKey,
        questions: Vec<QuestionName>,
    },
    /// The reviewer's answers to them, given with its verdict.
    #[serde(rename = "review-answered")]
    ReviewAnswered {
        role: RoleKey,
        answers: Vec<OwnAnswered>,
    },
    /// The changed functions whose rule got stricter or whose answer is another one, by their author's word.
    Stricter { functions: Vec<String> },
    /// The traces of the change put to a reviewer, once per head.
    #[serde(rename = "traces-put")]
    TracesPut {
        role: RoleKey,
        #[serde(flatten)]
        traced: Traced,
    },
    /// The reviewer's answers about them, given with its verdict.
    #[serde(rename = "traces-answered")]
    TracesAnswered {
        role: RoleKey,
        answers: Vec<TraceAnswered>,
    },
    /// The other sides of the change's bonds put to a reviewer, each at its newest commit then.
    #[serde(rename = "sides-put")]
    SidesPut {
        role: RoleKey,
        points: Vec<AskedPoint>,
    },
    /// What the reviewer compared of them, given with its verdict.
    #[serde(rename = "sides-answered")]
    SidesAnswered {
        role: RoleKey,
        answers: Vec<SideAnswered>,
    },
    /// A kind of a later version.
    #[serde(other)]
    Unknown,
}

/// What a change asks at one head.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
struct AskedHere {
    points: Vec<AskedPoint>,
    /// How many different questions, from the first, stand before the author at one time; none for all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    limit: Option<usize>,
    /// The answers given before that ended: the shown line stands no longer in its file, or the change has a new line
    /// in the scopes its set asks about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    lost: Vec<Question>,
    /// The files GitHub gives no patch of, which nobody read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unread: Vec<String>,
    /// The scopes the change is in, by which a reviewer's questions fit it; none in a line of an earlier version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scopes: Option<Vec<InScope>>,
    /// What following the change up its callers came to; none where nobody could.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    followed: Option<Followed>,
    /// The lints that looked at the change: every place that one of them finds is among the points.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    lints: BTreeSet<LintName>,
}

/// One place of a change and the questions it is asked.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AskedPoint {
    /// The set the questions are of.
    pub set: SetName,
    /// The place.
    pub place: AskedPlace,
    /// The questions.
    pub questions: Vec<QuestionName>,
}

/// What a question is asked about.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(untagged)]
pub enum AskedPlace {
    /// A way from the change up to an entry point; it holds all that a line does, so it is tried first.
    Way(AskedWay),
    /// The other side of a bond, tried before a line for the same reason.
    Bond(AskedBond),
    /// A point of the owner that a row of the change builds, tried before a line for the same reason.
    Point(OwnerPoint),
    /// A line.
    Line(AskedLine),
    /// The whole change.
    Change {
        /// The scopes of the set that it is in; none for a set asked of any change.
        scopes: Vec<ScopeName>,
        /// The lines that put it there, but for those an earlier head was asked with.
        touched: Vec<TouchedLine>,
        /// How many lines put it there, the earlier ones too.
        lines: usize,
    },
}

/// An added or removed line that puts a change in a scope.
#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct TouchedLine {
    /// The line, whichever number it has.
    #[serde(flatten)]
    pub id: CallId,
    /// Its number; none for a removed line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

/// The line a question is asked about, with its number at the head it was asked at.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct AskedLine {
    /// The line, whichever number it has.
    #[serde(flatten)]
    pub id: CallId,
    /// What it calls.
    pub of: CallKind,
    /// Its number.
    pub line: usize,
    /// What a lint says of it; none for a call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub says: Option<String>,
}

impl From<OutsideCall> for AskedPlace {
    fn from(OutsideCall { id, kind, line }: OutsideCall) -> AskedPlace {
        AskedPlace::Line(AskedLine {
            id,
            of: kind,
            line,
            says: None,
        })
    }
}

impl AskedPlace {
    /// What it is known by at a later head.
    fn id(&self) -> PlaceId {
        match self {
            AskedPlace::Way(way) => PlaceId::Line(way.id().clone()),
            AskedPlace::Bond(bond) => PlaceId::Line(bond.id().clone()),
            AskedPlace::Point(point) => PlaceId::Line(point.id().clone()),
            AskedPlace::Line(line) => PlaceId::Line(line.id.clone()),
            AskedPlace::Change { .. } => PlaceId::Change,
        }
    }

    /// The lines it keeps of those that put the change in its scopes.
    fn touched(&self) -> &[TouchedLine] {
        match self {
            AskedPlace::Way(_)
            | AskedPlace::Bond(_)
            | AskedPlace::Point(_)
            | AskedPlace::Line(_) => &[],
            AskedPlace::Change { touched, .. } => touched,
        }
    }

    /// Keeps the lines that are not in `known`: a line stands once in the log, however many heads have it.
    fn keep_new(&mut self, known: &HashSet<&CallId>) {
        if let AskedPlace::Change { touched, .. } = self {
            touched.retain(|line| !known.contains(&line.id));
        }
    }
}

impl fmt::Display for AskedPlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AskedPlace::Way(way) => way.fmt(f),
            AskedPlace::Bond(bond) => bond.fmt(f),
            AskedPlace::Point(point) => point.fmt(f),
            AskedPlace::Line(AskedLine { id, of, line, says }) => match says {
                Some(says) => write!(f, "{}:{line} {says}", id.file),
                None => write!(f, "{}:{line} `{}` ({of})", id.file, id.text),
            },
            AskedPlace::Change {
                scopes,
                touched,
                lines,
            } => {
                f.write_str("the change")?;
                if scopes.is_empty() {
                    return Ok(());
                }
                let scopes: Vec<String> =
                    scopes.iter().map(ScopeName::to_string).collect();
                write!(f, " ({}", scopes.join(", "))?;
                if touched.is_empty() {
                    return write!(f, ": {lines} line(s), none new)");
                }
                let shown = touched.len().min(SHOWN);
                for (at, TouchedLine { id, line }) in
                    touched.iter().take(shown).enumerate()
                {
                    write!(f, "{} {}", if at == 0 { ":" } else { "," }, id.file)?;
                    match line {
                        Some(line) => write!(f, ":{line}")?,
                        None if id.text.chars().count() > TEXT_SHOWN => {
                            let text: String = id.text.chars().take(TEXT_SHOWN).collect();
                            write!(f, " without `{text}…`")?;
                        }
                        None => write!(f, " without `{}`", id.text)?,
                    }
                }
                match lines.saturating_sub(shown) {
                    0 => f.write_str(")"),
                    more => write!(f, " and {more} more)"),
                }
            }
        }
    }
}

/// What a question is about, found again at a later head.
#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(untagged)]
enum PlaceId {
    /// A line, by its text.
    Line(CallId),
    /// The whole change.
    Change,
}

/// A question about one place, which it stays as long as the place is found.
#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub(crate) struct Question {
    set: SetName,
    place: PlaceId,
    question: QuestionName,
}

impl Question {
    /// Whether a reviewer judges its answer.
    fn is_judged(&self) -> bool {
        self.set.is_found() || [SetName::calls(), SetName::points()].contains(&self.set)
    }
}

/// An answer to one question.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Answered {
    #[serde(flatten)]
    to: Question,
    #[serde(flatten)]
    grounds: Grounds,
    /// The commit it led to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mended: Option<Sha>,
    /// The commit of a bond's other side that it was compared with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    compared: Option<Sha>,
    /// What it says of a point of the owner; its grounds hold the same in words for an earlier co.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    point: Option<PointAnswer>,
    /// The question by which a point that was changed was put to the owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asked: Option<QuestionId>,
    /// The difference from the owner's order that the change is, which asks him by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    difference: Option<DifferenceId>,
}

/// A reviewer's answer to a question of its role.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct OwnAnswered {
    question: QuestionName,
    #[serde(flatten)]
    grounds: Grounds,
    /// The number of the review's finding it led to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    finding: Option<usize>,
}

/// What an answer rests on.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Grounds {
    /// The line that does what the question asks for, or a test of it.
    Shown {
        /// The line, found by its text at a later head.
        #[serde(flatten)]
        at: CallId,
        /// Its number when it was given.
        line: usize,
    },
    /// Why the question can't arise; about a bond, what was compared.
    Cannot(String),
}

impl fmt::Display for Grounds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Grounds::Shown { at, line } => {
                write!(f, "shown at {}:{line} `{}`", at.file, at.text)
            }
            Grounds::Cannot(why) => write!(f, "cannot: {why:?}"),
        }
    }
}

/// How the reviewer judged one answer.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Judged {
    #[serde(flatten)]
    of: Question,
    judgement: Judgement,
}

/// A reviewer's judgement of an answer.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Judgement {
    /// It holds.
    Held,
    /// It doesn't: the number of the review's finding that says so.
    Finding(usize),
}

/// What an approve waits for.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Waiting {
    /// The author's answers to these.
    Unanswered(Vec<Question>),
    /// The reviewer's judgement of these.
    Unjudged(Vec<Question>),
}

/// How a question stands at a head.
#[derive(Clone, Debug, PartialEq)]
enum Standing {
    Open,
    Answered(Grounds),
    Judged,
}

/// Names the files that hold a pull request's lines.
pub(crate) trait OfRequest {
    /// Its own file in `folder`, which ends with a slash.
    fn file_in(&self, folder: &str) -> String;
}

impl OfRequest for PullRequestRef {
    fn file_in(&self, folder: &str) -> String {
        let repo = self.repo.as_str().replace('/', "-");
        format!("{folder}{repo}-{}.jsonl", self.number)
    }
}

/// The lines of one pull request, in the order they were written.
#[derive(Clone, Debug)]
struct AnswerLog(Vec<AnswerRow>);

impl AnswerLog {
    /// The file of the lines on `pr` in its task's folder.
    fn file(pr: &PullRequestRef) -> String {
        pr.file_in(OWN_FILES)
    }

    /// The lines on `pr` in the folder of `task_id`, without a last line cut short: its own file's, else those of
    /// `answers.jsonl`.
    fn of(
        tasks: &(impl Tasks + ?Sized),
        task_id: &str,
        pr: &PullRequestRef,
    ) -> Result<AnswerLog, LogError> {
        Ok(AnswerLog(AnswerLog::on(tasks, task_id, [pr])?))
    }

    /// The lines on each of `prs` and on no other, each pull request's as [`AnswerLog::of`] reads them, one behind the other.
    fn on<'p>(
        tasks: &(impl Tasks + ?Sized),
        task_id: &str,
        prs: impl IntoIterator<Item = &'p PullRequestRef>,
    ) -> Result<Vec<AnswerRow>, LogError> {
        let prs: IndexSet<&PullRequestRef> = prs.into_iter().collect();
        let paths = prs
            .iter()
            .map(|pr| format!("{task_id}/{}", AnswerLog::file(pr)));
        let files = tasks.read_many(&paths.collect::<Vec<_>>())?;
        let mut rows = Vec::new();
        let mut without = Vec::new();
        for (pr, file) in prs.into_iter().zip(files) {
            let Some(file) = file else {
                without.push(pr);
                continue;
            };
            let own = AnswerLog::parse(&String::from_utf8_lossy(&file), OWN_FILES)?;
            rows.extend(own.into_iter().filter(|row| row.url == *pr));
        }
        // The other file holds every pull request of its time, so it is read only where one has none of its own.
        if !without.is_empty() {
            rows.extend(AnswerLog::shared(tasks, task_id, &without)?);
        }
        Ok(rows)
    }

    /// The lines on `prs` in `answers.jsonl`, which an older co wrote for every pull request of the task.
    fn shared(
        tasks: &(impl Tasks + ?Sized),
        task_id: &str,
        prs: &[&PullRequestRef],
    ) -> Result<Vec<AnswerRow>, LogError> {
        let text = tasks.text(task_id, TaskFile::Answers)?;
        // It may hold tens of megabytes: a line that has none of the links is not parsed.
        let ends: Vec<String> =
            prs.iter().map(|pr| format!("/{}\"", pr.number)).collect();
        let names = |line: &str| ends.iter().any(|end| line.contains(end));
        let mut rows = AnswerLog::parsed(&text, TaskFile::Answers.name(), names)?;
        rows.retain(|row| prs.contains(&&row.url));
        Ok(rows)
    }

    /// The rows of `text`, without a last line cut short; `folder` names it in an error.
    fn parse(text: &str, folder: &'static str) -> Result<Vec<AnswerRow>, LogError> {
        AnswerLog::parsed(text, folder, |_| true)
    }

    /// The same of the lines that are `wanted`.
    fn parsed(
        text: &str,
        folder: &'static str,
        wanted: impl Fn(&str) -> bool,
    ) -> Result<Vec<AnswerRow>, LogError> {
        let whole = text.rfind('\n').map_or("", |end| &text[..end]);
        let mut rows = Vec::new();
        let lines = (1..).zip(whole.lines());
        for (number, line) in lines.filter(|(_, line)| wanted(line)) {
            rows.push(
                serde_json::from_str(line).map_err(|source| LogError::Unread {
                    folder,
                    line: number,
                    source,
                })?,
            );
        }
        Ok(rows)
    }

    /// Each question with an answer that stands at `sha`, and whether it is judged. A new answer ends the judgement of
    /// the one before it; a finding speaks of the head it was found at alone.
    fn answers(&self, sha: &Sha) -> HashMap<&Question, (&Grounds, bool)> {
        let mut answers = HashMap::new();
        for row in &self.0 {
            match &row.body {
                RowBody::Asked(asked) => asked.lost.iter().for_each(|lost| {
                    answers.remove(lost);
                }),
                RowBody::Answered { answers: given } => {
                    answers.extend(
                        given
                            .iter()
                            .map(|answer| (&answer.to, (&answer.grounds, false))),
                    );
                }
                RowBody::Judged { judgements } => {
                    for judged in judgements {
                        if let Some((_, settled)) = answers.get_mut(&judged.of) {
                            *settled =
                                judged.judgement == Judgement::Held || row.sha == *sha;
                        }
                    }
                }
                RowBody::Refused(_)
                | RowBody::ReviewAsked { .. }
                | RowBody::ReviewAnswered { .. }
                | RowBody::Stricter { .. }
                | RowBody::TracesPut { .. }
                | RowBody::TracesAnswered { .. }
                | RowBody::SidesPut { .. }
                | RowBody::SidesAnswered { .. }
                | RowBody::Unknown => {}
            }
        }
        answers
    }

    /// The points among `asked` whose answers that stand at `sha` say they were changed.
    fn changed(&self, asked: &AskedHere, sha: &Sha) -> Vec<ChangedPoint> {
        let stand = self.answers(sha);
        let points = asked.points.iter().filter_map(|asked| match &asked.place {
            AskedPlace::Point(point) => Some((asked, point)),
            _ => None,
        });
        points
            .flat_map(|(asked, point)| {
                let questions = asked.questions.iter().map(|name| asked.question(name));
                questions.map(move |question| (question, point))
            })
            .filter(|(question, _)| stand.contains_key(question))
            .filter_map(|(question, point)| {
                let given = self.0.iter().rev().find_map(|row| match &row.body {
                    RowBody::Answered { answers } => {
                        answers.iter().find(|answer| answer.to == question)
                    }
                    _ => None,
                })?;
                match &given.point {
                    Some(PointAnswer::Changed(changed)) => Some(ChangedPoint {
                        point: point.clone(),
                        changed: changed.clone(),
                        asked: given.asked,
                        difference: given.difference,
                    }),
                    _ => None,
                }
            })
            .collect()
    }

    /// The newest answer to each point of the owner, at any head, as the answers of the row `row`.
    fn points_said(self, row: &str) -> BTreeMap<PointId, PointAnswered> {
        let given = self.0.into_iter().filter_map(|line| match line.body {
            RowBody::Answered { answers } => Some(answers),
            _ => None,
        });
        let said = given.flatten().filter_map(|answer| {
            let (Some(said), PlaceId::Line(place)) = (answer.point, answer.to.place)
            else {
                return None;
            };
            let point: PointId = place.file.parse().ok()?;
            let said = PointAnswered {
                row: row.to_owned(),
                answered: AnsweredPoint {
                    point,
                    answer: said,
                },
                asked: answer.asked,
                difference: answer.difference,
            };
            Some((point, said))
        });
        said.collect()
    }

    /// The question by which `proposed`, in an answer to `question` at any head, was put to the owner.
    fn put_to_owner(&self, question: &Question, proposed: &str) -> Option<QuestionId> {
        let given = self.0.iter().rev().filter_map(|row| match &row.body {
            RowBody::Answered { answers } => Some(answers),
            _ => None,
        });
        given.flatten().find_map(|answer| match &answer.point {
            Some(PointAnswer::Changed(changed))
                if answer.to == *question && changed.proposed == proposed =>
            {
                answer.asked
            }
            _ => None,
        })
    }

    /// Whether the author answered `question` at any head.
    fn has_answer(&self, question: &Question) -> bool {
        self.0.iter().any(|row| match &row.body {
            RowBody::Answered { answers } => {
                answers.iter().any(|one| one.to == *question)
            }
            _ => false,
        })
    }

    /// Each question that put an answer to `question`, at any head, to the owner.
    fn asked_about<'a>(
        &'a self,
        question: &'a Question,
    ) -> impl Iterator<Item = QuestionId> + 'a {
        let given = self.0.iter().filter_map(|row| match &row.body {
            RowBody::Answered { answers } => Some(answers),
            _ => None,
        });
        given
            .flatten()
            .filter_map(move |answer| answer.asked.filter(|_| answer.to == *question))
    }

    /// What the change was found to ask at `sha`; none where nobody asked there yet.
    fn here(&self, sha: &Sha) -> Option<&AskedHere> {
        self.0.iter().rev().find_map(|row| match &row.body {
            RowBody::Asked(asked) if row.sha == *sha => Some(asked),
            _ => None,
        })
    }

    /// When each place of [`AnswerLog::here`] was asked about at `sha` first: a later line has more, behind those before.
    fn since(&self, sha: &Sha) -> Vec<At> {
        let mut since = Vec::new();
        for row in self.0.iter().filter(|row| row.sha == *sha) {
            if let RowBody::Asked(asked) = &row.body {
                since.resize(asked.points.len(), row.at);
            }
        }
        since
    }

    /// The same with how each question stands.
    fn at(&self, sha: &Sha) -> Option<AskedHead> {
        let asked = self.here(sha)?;
        let answers = self.answers(sha);
        let points = asked.points.iter().map(|point| {
            let stands = |name: &QuestionName| {
                let question = point.question(name);
                match answers.get(&question) {
                    None => (question, Standing::Open),
                    Some((_, true)) => (question, Standing::Judged),
                    Some((grounds, false)) => {
                        (question, Standing::Answered((*grounds).clone()))
                    }
                }
            };
            (
                point.place.clone(),
                point.questions.iter().map(stands).collect(),
            )
        });
        // The ways have a number of their own, what the lints find is mended rather than answered, and each bond and each
        // point of the owner is asked.
        let past = [
            SetName::ways(),
            SetName::lints(),
            SetName::bonds(),
            SetName::points(),
        ];
        let limited = asked
            .points
            .iter()
            .filter(|point| !past.contains(&point.set));
        let names: IndexSet<&QuestionName> =
            limited.flat_map(|point| &point.questions).collect();
        let later = names.into_iter().skip(asked.limit.unwrap_or(usize::MAX));
        Some(AskedHead {
            points: points.collect(),
            later: later.cloned().collect(),
            unread: asked.unread.clone(),
            followed: asked.followed.clone(),
            lints: asked.lints.clone(),
            moved: self.moved(asked),
            changed: self.changed(asked, sha),
            marked: self.stricter().is_some(),
            kept: KeptHead::default(),
        })
    }

    /// The answers of `who` that stand at `sha` for the questions `put` to it, the newest of each: one to a question
    /// for each review stands at its own head alone, any other at each later head too.
    fn own(
        &self,
        who: Answerer<'_>,
        sha: &Sha,
        put: &[Picked<'_>],
    ) -> HashMap<&QuestionName, &OwnAnswered> {
        let each: HashSet<&QuestionName> = put
            .iter()
            .filter(|picked| picked.question.each_review)
            .map(|picked| picked.question.name)
            .collect();
        let mine = self.0.iter().filter(|row| who.wrote(row));
        let answers = mine.filter_map(|row| match &row.body {
            RowBody::ReviewAnswered { answers, .. } => Some((row, answers)),
            _ => None,
        });
        answers
            .flat_map(|(row, answers)| answers.iter().map(move |answer| (row, answer)))
            .filter(|(row, answer)| row.sha == *sha || !each.contains(&answer.question))
            .map(|(_, answer)| (&answer.question, answer))
            .collect()
    }

    /// The functions its author named as stricter, by its newest word; none where it said nothing.
    fn stricter(&self) -> Option<&[String]> {
        self.0.iter().rev().find_map(|row| match &row.body {
            RowBody::Stricter { functions } => Some(functions.as_slice()),
            _ => None,
        })
    }

    /// The traces put to `who` at `sha`; none where nobody put them yet.
    fn traced(&self, who: Answerer<'_>, sha: &Sha) -> Option<&Traced> {
        self.0.iter().rev().find_map(|row| match &row.body {
            RowBody::TracesPut { traced, .. } if who.wrote(row) && row.sha == *sha => {
                Some(traced)
            }
            _ => None,
        })
    }

    /// The lines that put the change in the scopes of `set` at any head it was asked at.
    fn touched(&self, set: &SetName) -> HashSet<&CallId> {
        let asked = self.0.iter().filter_map(|row| match &row.body {
            RowBody::Asked(asked) => Some(&asked.points),
            _ => None,
        });
        let points = asked.flatten().filter(|point| point.set == *set);
        points
            .flat_map(|point| point.place.touched())
            .map(|line| &line.id)
            .collect()
    }
}

impl AskedPoint {
    /// Its question `name`.
    fn question(&self, name: &QuestionName) -> Question {
        Question {
            set: self.set.clone(),
            place: self.place.id(),
            question: name.clone(),
        }
    }
}

/// What a change is asked at one head, and how each question stands. A place's number is its order here, from 1.
#[derive(Clone, Debug)]
pub(crate) struct AskedHead {
    points: Vec<(AskedPlace, Vec<(Question, Standing)>)>,
    /// The questions past the limit, whichever of those before them are answered.
    later: Vec<QuestionName>,
    unread: Vec<String>,
    followed: Option<Followed>,
    /// The lints that looked at the change.
    lints: BTreeSet<LintName>,
    /// The answers about bonds whose other side moved since.
    moved: Vec<Moved>,
    /// The points of the owner that its author says were changed.
    changed: Vec<ChangedPoint>,
    /// Whether the author said which functions got stricter.
    marked: bool,
    /// What the checks say that the repository keeps.
    kept: KeptHead,
}

impl AskedHead {
    /// The questions that stand as `stands` says.
    fn questions(&self, stands: impl Fn(&Standing) -> bool) -> Vec<Question> {
        let all = self.points.iter().flat_map(|(_, questions)| questions);
        all.filter(|(_, standing)| stands(standing))
            .map(|(question, _)| question.clone())
            .collect()
    }

    /// Whether `question` is past the limit.
    fn is_later(&self, question: &Question) -> bool {
        !question.set.is_found() && self.later.contains(&question.question)
    }

    /// The open questions about calls that are past the limit: no approve waits for them.
    fn unasked(&self) -> IndexSet<QuestionName> {
        let mut open = self.questions(|standing| *standing == Standing::Open);
        open.retain(|question| {
            question.set == SetName::calls() && self.is_later(question)
        });
        open.into_iter().map(|question| question.question).collect()
    }

    /// What waits, of the questions within the limit that `counts` takes: the author's answers first, then the
    /// reviewer's judgements; none where each is judged.
    fn waits(&self, counts: impl Fn(&Question) -> bool) -> Option<Waiting> {
        let within = |stands: fn(&Standing) -> bool| {
            let mut open = self.questions(stands);
            open.retain(|question| counts(question) && !self.is_later(question));
            open
        };
        let unanswered = within(|standing| *standing == Standing::Open);
        if !unanswered.is_empty() {
            return Some(Waiting::Unanswered(unanswered));
        }
        let unjudged = within(|standing| matches!(standing, Standing::Answered(_)));
        (!unjudged.is_empty()).then_some(Waiting::Unjudged(unjudged))
    }

    /// The place `given` names by its number; none where this head has no such one.
    fn place_of(&self, given: &Given) -> Option<&AskedPlace> {
        let at = given.place.checked_sub(1)?;
        self.points.get(at).map(|(place, _)| place)
    }

    /// The question `given` names by the number of its place; refused where this head asks no such one.
    fn named(&self, given: &Given) -> Result<&(Question, Standing), String> {
        let (_, questions) = given
            .place
            .checked_sub(1)
            .and_then(|at| self.points.get(at))
            .ok_or_else(|| {
                format!("{given}: the places are 1 to {}", self.points.len())
            })?;
        questions
            .iter()
            .find(|(question, _)| {
                question.set == given.set && question.question == given.question
            })
            .ok_or_else(|| {
                let asked: Vec<String> = questions
                    .iter()
                    .map(|(question, _)| {
                        format!("{} of {}", question.question, question.set)
                    })
                    .collect();
                format!(
                    "{given}: place {} is asked {}",
                    given.place,
                    asked.join(", ")
                )
            })
    }
}
