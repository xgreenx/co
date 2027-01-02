//! Task events: the versioned lines of a task's `events.jsonl`.
//!
//! A line is `{"v":…,"at":…,"kind":…,"session":…,<the body's fields in declaration order>}`, compact, with every
//! character outside the control range written as itself. Writers at newer commits share the log, so a reader skips a
//! kind it does not know and fields it does not know, and a field a line predates takes its default.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    ops::Not,
    str::FromStr,
    sync::Arc,
};

use indexmap::IndexMap;
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
    Serializer,
};

use crate::{
    Refuses,
    at::{
        At,
        AtError,
    },
    attached::Attached,
    blank,
    chat::{
        ChatMessage,
        ChatPerson,
    },
    company::read_role_or_owner,
    conclusion::Conclusion,
    config::Group,
    details::Details,
    ids::TaskId,
    named,
    orbit::Orbit,
    point::AnsweredPoint,
    pr_state::PrState,
    role::RoleKey,
    row_id::{
        ChangeId,
        DecisionId,
        NoteId,
        QuestionId,
        RowId,
        WordId,
    },
    scope::ScopePlaces,
    sha::Sha,
    stored::Stored,
    subject::{
        ChangeName,
        PullRequestRef,
        PushRef,
        ReleaseRef,
        Repo,
        RunRef,
        Subject,
    },
};

/// The lines of a JSON lines text. A value may hold a Unicode line break (U+2028) raw, so only `\n` splits.
pub fn json_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    text.strip_suffix('\n')
        .unwrap_or(text)
        .split('\n')
        .collect()
}

/// Why a line reads as no event.
#[derive(Debug, thiserror::Error)]
pub enum EventError {
    /// A line written by a newer co, in a format this one would misread.
    #[error("event version {found}, this co reads up to {max}: update the main checkout", max = Event::VERSION)]
    Newer {
        /// The line's version.
        found: u32,
    },
    /// A line without a version, or with one no co wrote.
    #[error("event version {found:?}, this co reads 1 to {max}", max = Event::VERSION)]
    Unversioned {
        /// The line's version, when it has a number there.
        found: Option<u32>,
    },
    /// A line of a known kind without its `at` or `session`.
    #[error("a {kind} event without its {field}")]
    Envelope {
        /// The line's kind.
        kind: String,
        /// The missing field.
        field: &'static str,
    },
    /// A decision other than `approve` and `changes`.
    #[error("no decision {found:?}: approve or changes")]
    Decision {
        /// The text given.
        found: String,
    },
    /// A text that names no part of a row's time.
    #[error("`{found}` is no part of a row's time: work, reviews or queues")]
    TimePart {
        /// The text given.
        found: String,
    },
    /// A line of a known kind whose `at` names no moment in co's form.
    #[error("a {kind} event at no moment: {source}")]
    At {
        /// The line's kind.
        kind: String,
        /// Why its `at` reads as none.
        source: Box<AtError>,
    },
    /// A line that is no JSON object of the shape its kind takes.
    #[error("unreadable event: {0}")]
    Json(#[from] serde_json::Error),
}

/// A review's decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    /// The change may go on.
    Approve,
    /// The change needs another round.
    Changes,
}

crate::named!(Decision);

impl FromStr for Decision {
    type Err = EventError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        named(text).ok_or_else(|| EventError::Decision {
            found: text.to_owned(),
        })
    }
}

/// Who can reach a finding: anyone an outsider can send or arrange, or only our own misuse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trigger {
    /// Anything an outsider can send or arrange.
    Realistic,
    /// Only our own misuse, or a setup no outsider can arrange.
    Crafted,
}

crate::named!(Trigger);

/// What a finding's fix costs: small, or costly (a lot of rework, a breaking change, code left inconsistent).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fix {
    /// A small fix.
    Small,
    /// A costly fix.
    Costly,
}

crate::named!(Fix);

/// What a finding costs whoever uses the change.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Little: it may be mended after the merge.
    Low,
    /// It costs the main function of the change, or somebody hits it in ordinary use.
    Medium,
    /// Funds, keys, access or data are lost, or what worked before stops.
    High,
}

crate::named!(Severity);

/// What becomes of a finding, as its reviewer sorts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mend {
    /// It is mended before the merge.
    Now,
    /// It is written down, and somebody comes back to it.
    Later,
    /// It is true, and stays as it is.
    Leave,
}

crate::named!(Mend);

/// How much of a PR a typed review read: the whole change, or the change since its reviewer's own last verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// The whole change.
    Whole,
    /// The change since the reviewer's own last verdict.
    Since,
}

/// What a verdict rests on, by what its reviewer's conversation held of the change as the verdict was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RestsOn {
    /// All that was laid or printed there of the change.
    Whole,
    /// A summary: the conversation was shortened behind the change.
    Summary,
    /// A part of it: the rest never stood whole there.
    Part,
}

impl RestsOn {
    /// What stands behind a decision that rests on this; nothing where that is the whole change.
    pub fn said(self) -> &'static str {
        match self {
            RestsOn::Whole => "",
            RestsOn::Summary => {
                ", from a summary: the chat was shortened behind the change"
            }
            RestsOn::Part => ", with a part of the change unread",
        }
    }
}

/// Whether a finding goes out to the coworker whose request it is about, as its reviewer says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GoesOut {
    /// It does.
    Yes,
    /// It stays with us: by it somebody takes funds.
    Money,
    /// It stays with us: it is about a key or a credential.
    Keys,
    /// It stays with us: it is about a design that is not told yet.
    Design,
}

crate::named!(GoesOut);

/// A finding of a typed verdict as its event keeps it: where it is, its tags and its text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tags {
    /// The `file:line` it is at, or the code it reaches through a cited caller.
    #[serde(rename = "where")]
    pub place: String,
    /// What it costs; none in a line of an earlier version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
    /// What becomes of it, as its reviewer said; none in a line of an earlier version, of which [`Tags::mends`] tells it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mend: Option<Mend>,
    /// Whether a coworker reads it on their request; none where its reviewer was not asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goes_out: Option<GoesOut>,
    /// Who can reach it.
    pub trigger: Trigger,
    /// What its fix costs.
    pub fix: Fix,
    /// The card or decision rule it breaks.
    pub rule: String,
    /// What is wrong there.
    #[serde(default)]
    pub text: String,
}

impl Tags {
    /// What becomes of the finding: what its reviewer said, else a medium or a high one is mended now and a low one later.
    /// None where it says no severity, as in a line of an earlier version.
    pub fn mends(&self) -> Option<Mend> {
        let by_severity = match self.severity? {
            Severity::Low => Mend::Later,
            Severity::Medium | Severity::High => Mend::Now,
        };
        Some(self.mend.unwrap_or(by_severity))
    }

    /// The files that its place names.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        let words = self.place_words();
        words.map(|word| word.split_once(':').map_or(word, |(file, _)| file))
    }

    /// The single places that its place names, each a file alone or with its line.
    pub fn places(&self) -> impl Iterator<Item = &str> {
        let words = self.place_words().map(|word| word.trim_end_matches('.'));
        words.filter(|word| word.contains(['/', '.', ':']))
    }

    fn place_words(&self) -> impl Iterator<Item = &str> {
        self.place
            .split(|c: char| c.is_whitespace() || ",;()`'\"".contains(c))
    }

    /// The finding as a list shows it under its `number`: its severity, what its reviewer said becomes of it, its place and
    /// its text, a later line of the text indented under the first.
    pub fn listed(&self, number: usize) -> String {
        let severity = self.severity.map(|severity| format!("{severity}, "));
        let mend = self.mend.map(|mend| format!("{mend}, "));
        format!(
            "{number}. {}{}{}: {}",
            severity.unwrap_or_default(),
            mend.unwrap_or_default(),
            self.place,
            self.text.trim().replace('\n', "\n   ")
        )
    }
}

/// Which finding of a change is meant: the member whose verdict raised it, when that was given, and its number there.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Raised {
    /// The member's id.
    pub by: String,
    /// When it gave the verdict.
    pub at: At,
    /// The finding's number, from 1.
    pub finding: usize,
}

/// What the coworker is owed whose request is reviewed.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OwedItem {
    /// To read this finding.
    Finding(Raised),
    /// To read that this one, which they were told of, is no longer asked for.
    TakenBack(Raised),
    /// To read that this one, which they were told of, is not mended yet.
    StillOpen {
        /// The finding.
        raised: Raised,
        /// When the verdict was given that leaves it open.
        judged: At,
    },
    /// An answer to what they wrote.
    Word {
        /// Its page.
        page: String,
        /// Since when it says what it says: an edited one is another.
        since: At,
    },
}

/// How an item that a coworker was owed ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OwedEnd {
    /// They read it at this link.
    Sent(String),
    /// It stays off the request: how they were told of it, or why not.
    Kept(String),
    /// It needs no answer, and why.
    NeedsNone(String),
}

impl OwedEnd {
    /// The link or the words that it holds.
    pub fn words(&self) -> &str {
        match self {
            OwedEnd::Sent(words) | OwedEnd::Kept(words) | OwedEnd::NeedsNone(words) => {
                words
            }
        }
    }
}

/// An item that a coworker was owed ended. Each has one end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwedEnded {
    /// Their request.
    pub url: PullRequestRef,
    /// The item.
    pub item: OwedItem,
    /// How it ended.
    pub end: OwedEnd,
}

/// A comment for a coworker is about to be posted: from here on it is looked for on GitHub, and never posted a second time by
/// itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyBegun {
    /// Their request.
    pub url: PullRequestRef,
    /// The commit that the review judged.
    pub head: Sha,
    /// What it tells.
    pub items: Vec<OwedItem>,
    /// The comment.
    pub text: String,
    /// GitHub's number of the newest comment there before it; none without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newest: Option<u64>,
}

/// The comment that was about to be posted is not on GitHub, so what it was to tell is owed as before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyUndone {
    /// The request.
    pub url: PullRequestRef,
    /// Why.
    pub why: String,
}

/// What a reviewer answers a coworker's words with: the team lead reads it before it is sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordAnswered {
    /// The coworker's request.
    pub url: PullRequestRef,
    /// The page of their words.
    pub page: String,
    /// Since when they say what they say.
    pub since: At,
    /// The answer.
    pub text: String,
}

/// What ended a finding, as a later verdict on its change says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Became {
    /// It is mended.
    Fixed,
    /// Who raised it was mistaken, and says why.
    Withdrawn(String),
    /// The team lead says in the message of this id that it is no fault.
    Wrong(String),
    /// The owner's decision leaves it as it is.
    Decided(DecisionId),
}

/// An earlier finding with what ended it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judged {
    /// The finding.
    #[serde(flatten)]
    pub raised: Raised,
    /// What it became.
    pub became: Became,
}

/// What a change's author says of a finding: nothing of it ends the finding, which a reviewer judges.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    /// It is mended.
    Mended {
        /// The commit that mends it.
        commit: Sha,
        /// The test that shows it; none where the author names none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        test: Option<String>,
    },
    /// It stays as it is, and why.
    Stays(String),
}

impl fmt::Display for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Answer::Mended { commit, test } => {
                write!(f, "mended in {commit}")?;
                match test {
                    Some(test) => write!(f, ", shown by the test `{test}`"),
                    None => Ok(()),
                }
            }
            Answer::Stays(why) => write!(f, "stays as it is: {why}"),
        }
    }
}

/// A finding with its author's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    /// The finding.
    #[serde(flatten)]
    pub raised: Raised,
    /// What its author says.
    pub answer: Answer,
}

/// The findings that a merged change left open are written down as a row of the task's plan.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Leftover {
    /// The change.
    pub url: Stored<ChangeName>,
    /// The task whose plan has the row, where that is another one than the change's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    /// The row's id.
    pub row: String,
    /// The findings.
    pub findings: Vec<Raised>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A task's creation: its title and the repos it starts in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Created {
    /// The task's title.
    pub title: String,
    /// The repos it works in, `owner/name`.
    pub repos: Vec<String>,
    /// What differs from the open tasks and rows that its goal is near to; none where none was near.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub differs: Option<String>,
}

/// A member bound to a role on the task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assigned {
    /// The role.
    pub role: String,
    /// The member's id.
    pub member: String,
    /// The member's session name.
    #[serde(default)]
    pub name: String,
    /// The one repo the binding covers; none for every repo of the task.
    #[serde(default)]
    pub repo: Option<String>,
    /// A peer developer's binding: the member whose PRs it reviews, so the turn wakes it and no other author.
    #[serde(default)]
    pub reviews: String,
}

/// A member's role on a task ends, as at a handover to another session; what it wrote stays its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unassigned {
    /// The member's id.
    pub member: String,
}

/// A standing member takes an open plan row marked free for its role, and with it that role on the task, in the
/// repos the row names: none when it names none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    /// The role.
    pub role: String,
    /// The member's id.
    pub member: String,
    /// The member's session name.
    pub name: String,
    /// The row's id.
    pub row: String,
    /// The repos the row names.
    #[serde(default)]
    pub repos: Vec<String>,
    /// The owner's word that put the member there; none for a take of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word: Option<WordId>,
    /// The conversation that its member leaves for it, by its name; none where it begins in the one that it was taken in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaves: Option<String>,
    /// What the member said with the take, where it was asked.
    #[serde(flatten)]
    pub said: TakeSaid,
}

/// Why a member takes the rows it takes, each where a take asks for it.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TakeSaid {
    /// Why it takes these alone, though others would fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alone: Option<String>,
    /// Why it takes several that go past the aim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub because: Option<String>,
    /// Why nobody else can do a part of a big one now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<String>,
    /// What of its own broke live, which it mends before the piece it has in work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mend: Option<String>,
    /// The row of its own whose request these go into, itself where the request stands already; none for another piece of
    /// work, which goes on in a conversation of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joins: Option<String>,
}

/// A member goes on with a plan row that it has still in the conversation of that row, which is stored. The row's take stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WentBack {
    /// The row's id.
    pub row: String,
    /// The conversation that it leaves for it, by its name.
    pub leaves: String,
}

/// How far a member came with a plan row, for its next conversation and for whoever goes on with the row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summed {
    /// The row's id.
    pub row: String,
    /// The text.
    pub text: String,
}

/// How far a member came with an action that is no work on a plan row, such as a review, for whoever goes on with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionSummed {
    /// The action's key.
    pub action: String,
    /// The text.
    pub text: String,
}

/// How a plan row builds a point of the owner: the newest answer of a row to a point holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointAnswered {
    /// The row's id.
    pub row: String,
    /// The point and its answer.
    #[serde(flatten)]
    pub answered: AnsweredPoint,
    /// The question that asks the owner whether it may be changed so; none for another answer, and until he is asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<QuestionId>,
}

/// A row of the task's plan ended.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finished {
    /// The row's id.
    pub row: String,
    /// What it leaves, as written: the link of a pull request or another page, a file, a message, a decision. None of a
    /// row that was given up.
    #[serde(default)]
    pub results: Vec<String>,
    /// Why it was given up; none for a row that is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped: Option<String>,
    /// What was run or looked at live, where, and what it showed; none of a row that changes no program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<String>,
    /// The sentences of its text, and which of them another row has now; none of a row that was given up.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<PartEnd>,
    /// What went wrong in its work, by the company's records, with what its owner said of each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub met: Vec<MetEnd>,
    /// The row whose builder says that its merged requests built this one too, as `T-0001/Menu`; none of a row that ended for
    /// itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beside: Option<String>,
    /// Whom this end asked what the next one would meet too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<RowAsked>,
}

/// A member whom the end of a row asked what the next one would meet too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowAsked {
    /// Its session.
    pub member: String,
    /// What its summary of the row says was tried and failed, each the draft of a note; none where it was asked for a sentence.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drafts: Vec<String>,
}

/// Something is said of a merged plan row: a `LookTaken` names who says it, and a `LookEnded` what they found.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LookOpened {
    /// The row's id.
    pub row: String,
    /// Its merged requests.
    pub requests: Stored<BTreeSet<ChangeName>>,
}

/// The builder of a plan row says that more is to come there, so what is merged does not end it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LookLater {
    /// The row's id.
    pub row: String,
    /// Its merged requests then.
    pub requests: Stored<BTreeSet<ChangeName>>,
    /// What comes.
    pub comes: String,
}

/// The member that wrote the line looks at a merged plan row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookTaken {
    /// The row's id.
    pub row: String,
    /// The member's session name.
    pub name: String,
}

/// A line of an earlier version: a member at rest was given the look at a plan row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookGiven {
    /// The row's id.
    pub row: String,
    /// The member's id.
    pub member: String,
    /// The member's session name.
    pub name: String,
}

/// A line of an earlier version: what a look at a plan row has to see had not happened yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookWaits {
    /// The row's id.
    pub row: String,
    /// What it waits for.
    pub on: String,
    /// When it can be seen; none where a line of an earlier version does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<SeenOnce>,
    /// The parts of the row that were seen already: the look goes on about the others alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shown: Vec<PartSeen>,
}

/// A part of a row that was seen live.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartSeen {
    /// The part, a sentence of the row's text.
    pub says: String,
    /// What it showed.
    pub saw: String,
}

/// When something can be seen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SeenOnce {
    /// At this moment.
    At(At),
    /// Once this happened.
    Event(String),
}

impl fmt::Display for SeenOnce {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SeenOnce::At(at) => write!(f, "at {at}"),
            SeenOnce::Event(event) => write!(f, "once this happened: {event}"),
        }
    }
}

/// The look at a plan row ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookEnded {
    /// The row's id.
    pub row: String,
    /// What was seen, all in all.
    pub found: Found,
    /// What each part of the row showed, also to an earlier holder of the look.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shown: Vec<PartSeen>,
    /// The parts of a row seen to work that nothing was said of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsaid: Vec<String>,
}

/// An agent with an architect's card and nothing else in mind was asked one question about the design of a plan row.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShapeAsked {
    /// The row's id.
    pub row: String,
    /// The request whose code it read; none where it read a shape in words, before the code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<Stored<ChangeName>>,
    /// The commit of that request; none where the version that wrote it kept none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<Sha>,
    /// Its answer; none where none came in time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// Why none came.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// How long it took.
    pub seconds: u64,
}

impl ShapeAsked {
    /// How the last line of an answer begins.
    const OBJECT: &str = "Another main object:";

    /// Another main object that the answer proposes for the row, with what falls away and what it costs. None where it has
    /// none to propose, or does not end with the line that says so.
    pub fn proposes(&self) -> Option<&str> {
        let marks = ['`', '*', ' '];
        let last = self.answer.as_deref()?.trim_end().lines().last()?;
        let object = last.trim_matches(marks).strip_prefix(ShapeAsked::OBJECT)?;
        let object = object.trim_matches(marks);
        (!object.trim_end_matches('.').eq_ignore_ascii_case("none")).then_some(object)
    }
}

/// Whoever has a plan row says what became of the answer about its design.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShapeSettled {
    /// The row's id.
    pub row: String,
    /// The request whose code was read; none for the shape in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<Stored<ChangeName>>,
    /// Why it is not taken; none where it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// What a look at something live found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Found {
    /// It works, and this was seen.
    Works(String),
    /// It does not: the finding.
    Fails(String),
}

impl Found {
    /// Whether it does not work.
    pub fn fails(&self) -> bool {
        matches!(self, Found::Fails(_))
    }
}

/// One thing that went wrong in a member's work, and what the member said of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetEnd {
    /// What it was, as the member read it.
    pub what: String,
    /// What the member said.
    pub said: MetSaid,
}

/// What a member says of a thing that went wrong.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MetSaid {
    /// It wrote this note for others.
    Note(NoteId),
    /// It is a fault, on the list of gripes by this id.
    Fault(RowId<'G'>),
    /// It was a single case, for this reason.
    Once(String),
}

/// A member said of its own reviews what keeps the next one from what they missed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewsJudged {
    /// Each thing they missed.
    pub met: Vec<MetEnd>,
}

/// How a sentence of a row's text stood when the row ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartEnd {
    /// The sentence.
    pub says: String,
    /// The row that has it now, one of another task as `T-0001/Menu`; none where it is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
}

/// A member let go of a row it had taken, with how far it came, for the member who goes on with it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Left {
    /// The member's session name.
    pub name: String,
    /// The row's id.
    pub row: String,
    /// What the row waits for since, as the cell `after` names it: `Q-0012`.
    pub waits: Vec<String>,
    /// The branch the work stands on, pushed; none for work in no clone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<PushRef>,
    /// What is done, and where: the branch, the request, the files.
    pub done: String,
    /// What is left, the next step first.
    pub left: String,
    /// What was tried and failed.
    pub tried: String,
    /// What only the one who worked on it knows.
    pub known: String,
    /// What each answer it waits for changes.
    pub changes: String,
    /// Why `co` gave the row back, its member's name before it; none where the member let go of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub because: Option<String>,
    /// Why its member gave the row back as it is; none for one that waits for an answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<String>,
    /// That member's open requests for the row, each with the name of the member asked first to go on with it; they go
    /// with the row to whoever takes it.
    #[serde(default, skip_serializing_if = "Stored::is_empty")]
    pub handed_on: Stored<BTreeMap<ChangeName, String>>,
}

impl Left {
    /// What is said of the work, each part after its name; none that is empty.
    pub fn parts(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [
            ("Done", &self.done),
            ("Left", &self.left),
            ("Tried and failed", &self.tried),
            ("Known from the work", &self.known),
            ("What each answer changes", &self.changes),
        ]
        .into_iter()
        .map(|(part, said)| (part, said.as_str()))
        .filter(|(_, said)| !said.is_empty())
    }

    /// The same as one text, a line or more for each part; empty where nothing is said.
    pub fn summed(&self) -> String {
        let parts = self.parts().map(|(part, said)| format!("{part}: {said}"));
        parts.collect::<Vec<_>>().join("\n")
    }
}

/// A member has no row to start after these, which it is told once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastRows {
    /// The member's session.
    pub member: String,
    /// The rows it held then or had just finished, each with its task: `T-0001 A`.
    pub rows: BTreeSet<String>,
}

/// A member heard of a row that it can start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PieceNamed {
    /// The member's session.
    pub member: String,
    /// The row's id.
    pub row: String,
    /// Why it leaves the row to others, in its words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// How the work of a task's plan is split: rows that a write opened or split anew, and why no other split delivers them
/// sooner in solid quality.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanSplit {
    /// The rows' ids.
    pub rows: Vec<String>,
    /// What the planner answered; none where a decision of the owner's opened them, whose planner still owes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<SplitWhy>,
}

/// Rows that came into the plan from the merged design of a larger one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowsDesigned {
    /// The rows' ids; none for a design that leaves its row one piece.
    pub rows: Vec<String>,
    /// The id of the row that was designed.
    pub of: String,
    /// The request of the design.
    pub url: PullRequestRef,
    /// The commit that its merge made.
    pub commit: Sha,
}

/// Why no other split of a plan delivers sooner in solid quality.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitWhy {
    /// The shared part that comes first.
    pub first: String,
    /// What then runs side by side.
    pub beside: String,
    /// Who tests while others write.
    pub tests: String,
    /// Which open row that is near a new one is extended, or what differs; none where no row was near.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<String>,
}

/// A member heard of the task's news up to this line's time, which it is to tell the owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewsNamed {
    /// The member's session.
    pub member: String,
}

/// The sentences of features in the task's `spec.md` changed in what they ask for: what was built before is no longer all
/// of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeatureSaid {
    /// The features, by their names there.
    pub names: BTreeSet<String>,
}

/// The task was placed on an orbit, last of those there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    /// The orbit it stands on since.
    pub to: Orbit,
    /// The owner's word that says so; none from a command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word: Option<WordId>,
}

/// The owner took back the task's first move: it stands on no orbit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unplaced {
    /// The owner's word that says so.
    pub word: WordId,
}

/// An open row of the task's plan was placed on an orbit, last of those there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowMoved {
    /// The row's id.
    pub row: String,
    /// The orbit it stands on since; none where the owner took back its first move, and it stands where the plan has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Orbit>,
    /// The owner's word that says so; none from a command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word: Option<WordId>,
}

/// The task got another title.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Titled {
    /// The title.
    pub title: String,
}

/// The owner cancelled a row of the task's plan, or took that back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowCancelled {
    /// The row's id.
    pub row: String,
    /// What its state cell read before, which the word that takes it back writes again; none where that word is this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// The owner's word that says so.
    pub word: WordId,
}

/// A row of the task's plan that was over is open again in the plan. The merges it ended with do not end it anew; after
/// a [`LookLater`] they do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowOpened {
    /// The row's id.
    pub row: String,
}

/// The owner paused the task: nothing new starts in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paused {
    /// The owner's word that says so.
    pub word: WordId,
}

/// The owner let the paused task go on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resumed {
    /// The owner's word that says so.
    pub word: WordId,
}

/// Whether a pull request of the task merges without the owner was set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergesWithoutOwner {
    /// Whether it does.
    pub on: bool,
    /// The owner's decision that it was set on, if one was named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<DecisionId>,
    /// The owner's word that says so; none from a command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word: Option<WordId>,
}

/// The task may be told of in a chat with people outside this tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Released {}

/// The task is told of in no chat.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptBack {
    /// The security auditor who says so, by name; none where the task's manager or its team lead does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auditor: Option<String>,
}

/// Whether an open task that nothing moves is still needed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Needed {
    /// Why it is, in the words of whoever says so; none where nobody of its leads can say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub because: Option<String>,
}

/// The task was given in a chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chatted {
    /// The message that gave it.
    pub message: ChatMessage,
    /// The first message of its thread.
    pub thread: ChatMessage,
    /// Who gave it.
    pub from: ChatPerson,
    /// The id of the plan row that does its work, of which alone its thread hears; none where nobody named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
}

/// A Claude session joined the task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joined {
    /// The Claude session's id.
    pub claude_session: String,
}

/// Which steps a triaged task walks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RouteName {
    /// Triage straight to execution.
    Direct,
    /// Every step.
    Discovery,
}

crate::named!(RouteName);

/// The task's route, from the triage answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routed {
    /// Its name.
    pub route: RouteName,
    /// Each triage question's answer, in the routing table's order.
    pub answers: IndexMap<String, bool>,
    /// The roles whose agreement the route needs.
    pub agree: Vec<String>,
    /// The note the route was taken with.
    #[serde(default)]
    pub note: String,
}

/// A flow step the task took.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepTaken {
    /// The step's name.
    pub step: String,
    /// Why; its prefix says who took it when co did.
    #[serde(default)]
    pub note: String,
}

/// What a member that works on a task tells the owner, in the task's talk on the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    /// The text.
    pub text: String,
    /// The files it carries, as the machine of the page holds them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Attached>,
    /// The id of the plan row it is about; none for the whole task, and beside `late`, which names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
    /// The row whose time ran out that it answers for, and the part of that time it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late: Option<Late>,
}

impl Told {
    /// The id of the plan row it is about, or for whose time it answers; none for the whole task.
    pub fn row(&self) -> Option<&str> {
        let late = || self.late.as_ref().map(|late| late.row.as_str());
        self.row.as_deref().or_else(late)
    }
}

/// A note's answer to why a row of the plan took longer than its time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Late {
    /// The row's short name.
    pub row: String,
    /// The part of its time that the note is about.
    pub part: TimePart,
}

/// A part of a row's time.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum TimePart {
    /// Its member's own work.
    Work,
    /// The wait for the reviews.
    Reviews,
    /// The wait for a run's turn and for the merge.
    Queues,
}

crate::named!(TimePart);

impl FromStr for TimePart {
    type Err = EventError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        named(text).ok_or_else(|| EventError::TimePart {
            found: text.to_owned(),
        })
    }
}

/// The members a task's close left owing their answer on what they learned, by session: each one's queue holds the
/// task until its [`Learned`] is in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearnedOwed {
    /// The members' sessions.
    pub members: Vec<String>,
}

/// What a member learned on a task or in one of its rows: a note it wrote, or nothing; of a row also a sentence that is no note yet.
/// On a command line, `N-0001` or `nothing`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learned {
    /// The note; none when it learned nothing, or has only said it so far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<NoteId>,
    /// The row whose end asked; none for an answer on the whole task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
    /// What it says of that row, in a sentence that is no note yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub says: Option<String>,
}

impl Learned {
    /// The word for no note.
    pub const NOTHING: &str = "nothing";
}

/// A text that is neither a note's id nor `nothing`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is neither a note's id, as N-0001, nor `nothing`")]
pub struct LearnedError(String);

impl Refuses for LearnedError {}

impl FromStr for Learned {
    type Err = LearnedError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text == Learned::NOTHING {
            return Ok(Learned::default());
        }
        let note = text.parse().map_err(|_| LearnedError(text.to_owned()))?;
        Ok(Learned {
            note: Some(note),
            ..Learned::default()
        })
    }
}

impl fmt::Display for Learned {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.note, &self.says) {
            (Some(note), _) => write!(f, "{note}"),
            (None, Some(says)) => write!(f, "{says:?}"),
            (None, None) => f.write_str(Learned::NOTHING),
        }
    }
}

/// A PR the member running `co pr link` linked.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrLinked {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// Its GitHub login when someone outside the company opened it, else empty.
    #[serde(default)]
    pub author: String,
}

/// A change that a member opened in the task store: a branch of a repository, from a base to a head.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeOpened {
    /// Its number.
    pub change: ChangeId,
    /// Its repository.
    pub repo: Repo,
    /// Its branch.
    pub branch: String,
    /// The commit that it goes from.
    pub base: Sha,
    /// Its newest commit.
    pub head: Sha,
}

/// A numbered change has a pull request, whose link is its second name from now on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeShown {
    /// Its number.
    pub change: ChangeId,
    /// The PR's link.
    pub url: PullRequestRef,
}

/// A reviewed push that nothing stopped any more, written ahead of it: the change that its reviews let go.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushLetGo {
    /// The branch it lands on.
    pub push: PushRef,
    /// The commit it lands.
    pub sha: Sha,
    /// The commit the change was shown from.
    pub base: Sha,
}

/// The verdicts on a push at one commit count on the PR opened from its branch at that commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushCounts {
    /// The PR's link.
    pub url: PullRequestRef,
    /// The push.
    pub push: PushRef,
    /// The commit.
    pub sha: Sha,
    /// The commit its reviewers read the change from.
    pub base: Sha,
}

/// The plan rows a linked PR is for, in place of those named before.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrRow {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// The row's id.
    pub row: String,
    /// The ids of its other rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub beside: Vec<String>,
}

/// A plan row that leaves a linked PR, which goes on for its other rows.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrRowLeft {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// The row's id.
    pub row: String,
}

/// Rows of this task whose change went into a PR that another task links: that one keeps its thread and its reviews.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrJoined {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// The ids of the rows, in place of those named before.
    pub rows: Vec<String>,
}

/// A linked PR whose commits went onto the branch of another, so that the other's merge is its own.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrWentInto {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// The link of the other one.
    pub into: Stored<ChangeName>,
}

/// What the files of a PR said it holds, read at its link and at each verdict on it, where the task took it for the other.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrHolds {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// Whether they are designs and nothing else; the work of its rows otherwise.
    pub design: bool,
}

/// A linked PR that repairs a merged one, for whose rows it is.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrMends {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// The link of the merged one.
    pub mends: Stored<ChangeName>,
}

/// The decision of the owner by which a linked PR is to merge, as whoever linked it, a team lead or a manager named
/// it. The newest one holds.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrDecided {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// The decision.
    pub decision: DecisionId,
}

/// Whether a manager has the owner decide on the merge of a linked PR, at whatever commit it stands. The newest one holds.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrHandedUp {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// Why it needs the owner; none once the manager took it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// How to see that what a linked PR brings for a row works once it is live, as the row's builder said before anybody
/// reviewed it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrLook {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// The row's id.
    pub row: String,
    /// The command to run, or where to look.
    pub how: String,
    /// What it has to show.
    pub shows: String,
}

/// What a member did for a PR of somebody else beside a review, such as a mend or a merge of main, as they said after it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrHelped {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// The help.
    #[serde(flatten)]
    pub help: HelpGiven,
}

/// Who helped with a PR, and how.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelpGiven {
    /// The helper's name.
    pub name: String,
    /// What they did, in one line.
    pub what: String,
    /// How many minutes it took them.
    pub minutes: u32,
}

impl fmt::Display for HelpGiven {
    /// `dry-peer, 10 min: merged main in`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}, {} min: {}", self.name, self.minutes, self.what)
    }
}

/// The GitHub login of someone outside the company who opened a PR, read from GitHub for a link that recorded no author,
/// whose linker the member who linked it stays, or for a row of the plan whose work is the PR's review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrOutside {
    /// The PR's link.
    pub url: PullRequestRef,
    /// The opener's login.
    pub author: String,
}

/// GitHub names whoever outside the company opened a PR one of the repository's own people: it is a coworker's, no stranger's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrCoworkers {
    /// The PR's link.
    pub url: PullRequestRef,
}

/// The state on GitHub of a PR, linked or joined, once it settles or reopens: merged or closed is no one's turn after
/// it; open is a closed PR reopened, whose turns start again.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrSettled {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// Merged or closed, or open again.
    pub state: PrState,
}

/// A coworker's PR is about to be settled, and its review goes on all the same: its seats stay open, and its author is still told
/// what was found. A settle that opens the PR again ends this too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewOwed {
    /// The PR's link.
    pub url: PullRequestRef,
    /// Its last commit, which the review judges.
    pub head: Sha,
}

/// The review of a coworker's PR that merged or closed before is over: each role judged it, and its author was told all of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewEnded {
    /// The PR's link.
    pub url: PullRequestRef,
    /// The commit that was judged.
    pub head: Sha,
}

/// A release that a row of the plan names is out on GitHub.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Published {
    /// The release.
    pub release: ReleaseRef,
}

/// A run of the machine's queue that a row of the plan names is over, or the queue has none of its number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunOver {
    /// The run's number.
    pub run: u64,
}

/// A linked PR that was to merge only once another linked PR settled, as logs of the past hold it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrHeld {
    /// The held PR's link.
    pub url: PullRequestRef,
    /// The PR it waits on.
    pub until: PullRequestRef,
}

/// A linked PR that carries an importance of routing.toml by a tag, of its team lead or for what its change holds: that
/// importance's review groups join the ones its paths name.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrTagged {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// The importance.
    pub importance: String,
    /// The importance's review groups when it was tagged.
    #[serde(default)]
    pub groups: Vec<Group>,
    /// Where its change is in the scopes that call for the importance; nowhere for a tag of a person.
    #[serde(default, skip_serializing_if = "ScopePlaces::is_empty")]
    pub holds: ScopePlaces,
    /// The sessions of those who get no seat by it: of a design, who was left out of its call.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<String>,
}

/// A tag taken back from a linked PR: that importance's review groups leave it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PrUntagged {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// The importance.
    pub importance: String,
    /// Why, in the words of whoever took it back. With it, no later push brings the tag again for the places it was there
    /// for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The files that lints did not read, each with the names of those lints.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UnreadFiles(pub BTreeMap<String, BTreeSet<String>>);

impl UnreadFiles {
    /// Whether the file at `path` is one that the lint called `lint` did not read.
    pub fn has(&self, path: &str, lint: &str) -> bool {
        self.0.get(path).is_some_and(|lints| lints.contains(lint))
    }

    /// Whether `other` has all of them.
    pub fn is_in(&self, other: &UnreadFiles) -> bool {
        let mut files = self.0.iter();
        files.all(|(path, lints)| lints.iter().all(|lint| other.has(path, lint)))
    }

    /// Adds those of `other`.
    pub fn join(&mut self, other: &UnreadFiles) {
        for (path, lints) in &other.0 {
            let ours = self.0.entry(path.clone()).or_default();
            ours.extend(lints.iter().cloned());
        }
    }

    /// Takes out those that `other` has too.
    pub fn leave(&mut self, other: &UnreadFiles) {
        self.0.retain(|path, lints| {
            lints.retain(|lint| !other.has(path, lint));
            !lints.is_empty()
        });
    }
}

/// Files of a linked PR that lints can't read for a fault of the tool: its merge waits for these lints there no longer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LintsPassed {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// The commit that they pass at alone, as those of a request from outside do; none where they pass at each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha: Option<Sha>,
    /// The files.
    pub files: UnreadFiles,
    /// Why, in the words of whoever let them pass.
    pub because: String,
}

/// A linked PR that moves the company to another version of `co` and nothing else, as the daemon made and tried it: at this
/// head it needs no review.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VersionTried {
    /// The PR's link.
    pub url: Stored<ChangeName>,
    /// The commit that the trial passed.
    pub head: Sha,
    /// From which version to which.
    #[serde(flatten)]
    pub moves: VersionMove,
    /// The fact that failed since, in words: it needs its reviews there after all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fails: Option<String>,
}

/// The company's move from one version of `co` to another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionMove {
    /// The repository of `co`.
    pub of: Repo,
    /// The commit of it that the company names before the move.
    pub from: Sha,
    /// The one that it names after it.
    pub to: Sha,
    /// Whether that is a version which served before, to which the company goes back.
    pub back: bool,
}

/// A message in a PR's review thread; its text is in the task's `threads/` file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    /// The subject the thread is about.
    pub subject: Stored<Subject>,
    /// The head it was written at.
    pub sha: Sha,
    /// The writer's role.
    pub role: RoleKey,
    /// The review groups the head needed.
    #[serde(default)]
    pub required: Arc<[Group]>,
    /// The writer's session name.
    #[serde(default)]
    pub name: String,
}

/// A review's verdict on a subject at a head.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Verdict {
    /// The subject: a PR link, a release, a push or `route`.
    pub subject: Stored<Subject>,
    /// The head it judged; none for the route.
    pub sha: Option<Sha>,
    /// The reviewer's role.
    pub role: RoleKey,
    /// The decision.
    pub decision: Decision,
    /// The checks it claims.
    #[serde(default)]
    pub checks: Vec<String>,
    /// The verdict's note.
    #[serde(default)]
    pub note: String,
    /// The review groups the head needed.
    #[serde(default)]
    pub required: Arc<[Group]>,
    /// The reviewer's session name.
    #[serde(default)]
    pub name: String,
    /// The commit of the base branch GitHub last compared a PR verdict's PR with, read with the head; it can lag behind
    /// the tip. None where not read.
    #[serde(
        default,
        deserialize_with = "none_when_empty",
        skip_serializing_if = "Option::is_none"
    )]
    pub base_sha: Option<Sha>,
    /// A typed verdict's findings (`co verdict --findings`), in the order the thread numbers them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<Tags>,
    /// What a typed review read; none for any other verdict.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<Scope>,
    /// The commit a typed since-read ran from: its reviewer's own last typed verdict's head; none for a whole read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_base: Option<Sha>,
    /// The commit a since-run ran from; none for a run of the whole change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Sha>,
    /// The length of the diff since that commit.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub since_bytes: u64,
    /// Whether the company had no team lead when it was given, so that the manager has the lead's part in the review.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub unled: bool,
    /// What kept its writer from a review seat as it was given, in words, a limit or a part of the change: it fills no place and holds no
    /// merge. None for a verdict that counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beside: Option<String>,
    /// The members whose `changes` in its role it lifts, each finding of theirs judged, with when each was given.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lifts: BTreeMap<String, At>,
    /// What became of each earlier finding that it ends; one that it leaves open is not named.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub judged: Vec<Judged>,
    /// What the change's author says in its own review of each finding that others raised.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answered: Vec<Answered>,
    /// The globs of the files whose change after this approve brings the request back to its reviewer; none for one that
    /// names none, which any change brings back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub back: Vec<String>,
    /// The act that speaks in it, where that is known for good. None for the review of one who wrote no
    /// part of the change: a row of theirs may go into it later, and their verdict counts no more then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub act: Option<VerdictAct>,
    /// Since when its writer had the review; none where nobody was called to it, or the daemon did not tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken: Option<At>,
    /// The rounds of the review, for one that was asked in rounds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<ReviewRound>,
    /// What it rests on; none where no conversation tells, as for an older one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rests_on: Option<RestsOn>,
}

/// One round of a review: from the answer to the one before it, or the take of the review, to its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRound {
    /// How many findings it added.
    pub found: usize,
    /// How many findings its reviewer took back in it.
    #[serde(default)]
    pub withdrawn: usize,
    /// How long it took.
    pub minutes: u64,
    /// What its reviewer did meanwhile; none where the conversation did not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worked: Option<Worked>,
}

/// What a member did in a stretch of its conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worked {
    /// How many steps it made: answers of its model.
    pub steps: usize,
    /// How often it read code by its name, with `co code`.
    pub code: usize,
    /// How often it searched files by hand.
    pub searched: usize,
}

/// Which act of a member speaks in a verdict on a change. One member may do both on one change, each in a conversation of
/// its own.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum VerdictAct {
    /// The work on it: the word of who wrote the change, or a part of it, on what they wrote.
    Work,
    /// The review of it, from a conversation that was begun for that alone.
    Review,
}

impl Verdict {
    /// The check by which an approve names the owner's decision that covers its change: this and the decision's id.
    pub const COVERS: &str = "covers:";
    /// The check by which an approve says that the owner's decision does not cover its change: this and the decision's id.
    pub const NOT_COVERED: &str = "not-covered:";

    /// Whether one of `checks` says that the decision `id` covers the change, whatever the others say.
    pub fn covers(checks: &[String], id: DecisionId) -> bool {
        Verdict::named(Self::COVERS, checks).any(|named| named == id)
    }

    /// Whether one of `checks` says that the decision `id` does not cover the change, whatever the others say.
    pub fn denies(checks: &[String], id: DecisionId) -> bool {
        Verdict::named(Self::NOT_COVERED, checks).any(|named| named == id)
    }

    /// The decision behind `word` in each of `checks` that begins with it; one whose text is no id is left out.
    fn named<'c>(
        word: &'c str,
        checks: &'c [String],
    ) -> impl Iterator<Item = DecisionId> + 'c {
        checks
            .iter()
            .filter_map(move |check| check.strip_prefix(word))
            .filter_map(|id| id.parse().ok())
    }

    /// The checks it claims as they stand behind its decision wherever that is shown, on one line: nothing without any.
    pub fn claims(checks: &[String]) -> String {
        if checks.is_empty() {
            return String::new();
        }
        format!(
            ", checks {}",
            checks.join(", ").replace(|c: char| c.is_control(), " ")
        )
    }

    /// What stands behind its decision wherever that is shown: nothing for a verdict that counts.
    pub fn place(&self) -> &'static str {
        match self.beside {
            Some(_) => ", beside the seats",
            None => "",
        }
    }

    /// The same of what it rests on.
    pub fn basis(&self) -> &'static str {
        self.rests_on.map_or("", RestsOn::said)
    }

    /// What stands behind it among the verdicts on a PR: the push it was given on, where it was not given on the PR.
    pub fn given_on(&self) -> String {
        let push = self.subject.push();
        push.map_or_else(String::new, |push| format!(", given on {push}"))
    }

    /// Whether it read only the change since an earlier commit of its reviewer's: a typed since-read, or a since-run a
    /// co from before `read` kept in `since`.
    pub fn read_since(&self) -> bool {
        self.since_base.is_some() || self.since.is_some()
    }
}

/// The commit a line names; none for an empty text, as a line says where there was none to name.
fn none_when_empty<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Sha>, D::Error> {
    blank::deserialize(d)
}

/// A question a member put to someone above it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blocker {
    /// The blocker's id.
    pub id: String,
    /// The asker's role.
    pub role: String,
    /// What blocks.
    pub what: String,
    /// Whom it goes to.
    #[serde(deserialize_with = "read_role_or_owner")]
    pub to: String,
    /// The options it names.
    #[serde(default)]
    pub options: Vec<String>,
    /// The option it recommends.
    #[serde(default)]
    pub recommend: String,
    /// What the owner needs to decide on it; none on one to a role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Details>,
}

impl Blocker {
    /// The pull requests that it asks about, by [`Details::requests`].
    pub fn requests(&self) -> Vec<PullRequestRef> {
        Details::requests([], &self.what, self.details.as_ref())
    }

    /// Each text it holds, those of its details too.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        // Every field is named: a new one does not build before its texts are here.
        let Blocker {
            id,
            role,
            what,
            to,
            options,
            recommend,
            details,
        } = self;
        let written = [id, role, what, to, recommend].into_iter().chain(options);
        written
            .map(String::as_str)
            .chain(details.iter().flat_map(Details::texts))
    }
}

/// The company's commit a task's prompts come from, for its whole life.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pinned {
    /// The commit.
    pub commit: Sha,
}

/// The task runs until the manager closes it: no merge or lessons write takes it past execution.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {}

/// Repos the manager added to a running task, after those its `created` event named.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReposAdded {
    /// The repos.
    pub repos: Vec<String>,
}

/// Repos the manager took off a running task: its PRs no longer link there, and its members' gh and git writes no
/// longer reach them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReposRemoved {
    /// The repos.
    pub repos: Vec<String>,
}

/// The answer to a blocker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolved {
    /// The blocker's id.
    pub blocker: String,
    /// The decision.
    pub decision: String,
}

/// The owner's grant to merge one PR at one head, in a repo the owner merges: the prompt typed into the manager's
/// session, by its entry's id, with its words, when it was sent, and the manager's conversation it is in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Granted {
    /// The PR's link, or the subject of a dispatch or a rerun.
    pub subject: String,
    /// The head; none for a dispatch or a rerun, whose line keeps an empty text.
    #[serde(with = "blank")]
    pub sha: Option<Sha>,
    /// The prompt's entry id.
    pub entry: String,
    /// The prompt's words.
    pub words: String,
    /// When it was sent.
    pub said: String,
    /// The manager's conversation.
    pub conversation: String,
}

/// The owner's grant to act on one PR opened outside the company as on the company's own: push to its branch and mark
/// it ready, with no head.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActGranted {
    /// The PR's link.
    pub subject: PullRequestRef,
    /// The prompt's entry id.
    pub entry: String,
    /// The prompt's words.
    pub words: String,
    /// When it was sent.
    pub said: String,
    /// The manager's conversation.
    pub conversation: String,
}

/// A dispatch the shim ran from the owner's account, recorded before gh runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dispatched {
    /// The dispatch's subject.
    pub subject: String,
    /// The entry of the grant it spends, so the grant runs once; empty for a free run or one under a window.
    pub entry: String,
    /// The entry of the window it ran under, which nothing spends.
    #[serde(default)]
    pub window: String,
}

/// The run a dispatch from the owner's account started, by the id gh printed after it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchStarted {
    /// The dispatch's subject.
    pub subject: String,
    /// The repository.
    pub repo: String,
    /// The workflow.
    pub workflow: String,
    /// The run's id.
    pub run: u64,
    /// The inputs the gate read, as name and value.
    pub inputs: Vec<(String, String)>,
    /// A window destroy's probe run.
    #[serde(default)]
    pub probe: u64,
    /// The deletes that probe printed.
    #[serde(default)]
    pub deletes: Vec<String>,
}

/// A run of a workflow that deploys something ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deployed {
    /// The run.
    pub run: RunRef,
    /// The attempt that ended, counted from 1.
    pub attempt: u64,
    /// What it deploys, in the owner's words.
    pub name: String,
    /// How it ended.
    pub how: Conclusion,
    /// When the attempt started.
    pub started: At,
    /// When it ended.
    pub ended: At,
}

/// A merge the shim ran from the owner's account, recorded before gh runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merged {
    /// The PR's link.
    pub subject: PullRequestRef,
    /// The head it merges.
    pub sha: Sha,
    /// The entry of the owner's grant it rests on; empty where none is needed.
    pub entry: String,
}

/// The owner's grant to run one command once from the manager's session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunGranted {
    /// The prompt's id and the command's place among those it granted, `<uuid>/<n>`.
    pub entry: String,
    /// The argv as `shlex.join` writes it.
    pub command: String,
    /// The directory it runs in.
    pub cwd: String,
    /// That directory's git HEAD, when it is a worktree; its line keeps an empty text else.
    #[serde(with = "blank")]
    pub head: Option<Sha>,
    /// A digest of its tracked edits, when it is a worktree.
    pub tree: String,
    /// Until when it holds.
    pub until: String,
    /// The prompt's words.
    pub words: String,
    /// When it was sent.
    pub said: String,
    /// The manager's conversation.
    pub conversation: String,
}

/// The owner's leave over `scopes`, each a repository or every repository of one owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGranted {
    /// The prompt's entry id.
    pub entry: String,
    /// The repositories or owners.
    pub scopes: Vec<String>,
    /// Until when it holds.
    pub until: String,
    /// The prompt's words.
    pub words: String,
    /// When it was sent.
    pub said: String,
    /// The manager's conversation.
    pub conversation: String,
    /// Only acting on outside PRs, with no `until`.
    #[serde(default)]
    pub acts_only: bool,
}

/// A granted command `co run` started, recorded before it runs, so its grant runs once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    /// The grant's entry.
    pub entry: String,
}

/// The fields every line carries before its body.
#[derive(Deserialize)]
struct Head {
    #[serde(default)]
    v: Option<u32>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    at: Option<String>,
    #[serde(default)]
    session: Option<String>,
}

/// What a line is on and the commits it names, as their texts.
#[derive(Deserialize)]
struct Named {
    change: Option<String>,
    url: Option<String>,
    until: Option<String>,
    mends: Option<String>,
    into: Option<String>,
    subject: Option<String>,
    sha: Option<String>,
    base_sha: Option<String>,
    base: Option<String>,
    since_base: Option<String>,
    since: Option<String>,
    commit: Option<String>,
    head: Option<String>,
    release: Option<String>,
    pr: Option<String>,
    #[serde(default)]
    requests: Vec<String>,
    #[serde(default)]
    handed_on: BTreeMap<String, String>,
}

impl Named {
    /// Whether `line` of `kind` holds a text that names no pull request, no release, no subject or no commit where it is to name
    /// one. An empty text names no commit either, but where the field may be without one.
    fn misnamed(kind: &str, line: &str) -> bool {
        fn names_no<T: FromStr>(text: &Option<String>) -> bool {
            text.as_ref().is_some_and(|text| text.parse::<T>().is_err())
        }
        fn is_no_change(text: &str) -> bool {
            text.parse::<ChangeName>().is_err()
        }
        fn names_no_commit(text: &Option<String>) -> bool {
            text.as_ref().is_some_and(|text| !text.is_empty()) && names_no::<Sha>(text)
        }
        serde_json::from_str(line).is_ok_and(|named: Named| match kind {
            "pr" | "pr-row" | "pr-row-left" | "pr-joined" | "pr-look" | "pr-helped"
            | "settled" | "tagged" | "untagged" | "lints-passed" => {
                names_no::<ChangeName>(&named.url)
            }
            "shape-asked" | "shape-settled" => names_no::<ChangeName>(&named.pr),
            "look-opened" | "look-later" => {
                named.requests.iter().any(|name| is_no_change(name))
            }
            "left" => named.handed_on.keys().any(|name| is_no_change(name)),
            "outside" => names_no::<PullRequestRef>(&named.url),
            "change-opened" => {
                names_no::<ChangeId>(&named.change)
                    || [&named.base, &named.head].into_iter().any(names_no::<Sha>)
            }
            "change-shown" => {
                names_no::<ChangeId>(&named.change)
                    || names_no::<PullRequestRef>(&named.url)
            }
            "held" => {
                names_no::<PullRequestRef>(&named.url)
                    || names_no::<PullRequestRef>(&named.until)
            }
            "pr-mends" => {
                names_no::<ChangeName>(&named.url) || names_no::<ChangeName>(&named.mends)
            }
            "pr-went-into" => {
                names_no::<ChangeName>(&named.url) || names_no::<ChangeName>(&named.into)
            }
            "push-let-go" | "push-counts" => {
                names_no::<PullRequestRef>(&named.url)
                    || [&named.sha, &named.base].into_iter().any(names_no::<Sha>)
            }
            "published" => names_no::<ReleaseRef>(&named.release),
            "act-granted" => names_no::<PullRequestRef>(&named.subject),
            "merged" => {
                names_no::<PullRequestRef>(&named.subject) || names_no::<Sha>(&named.sha)
            }
            "message" | "verdict" => {
                let commits = [&named.sha, &named.since_base, &named.since];
                names_no::<Subject>(&named.subject)
                    || commits.into_iter().any(names_no::<Sha>)
                    || names_no_commit(&named.base_sha)
            }
            "granted" => names_no_commit(&named.sha),
            "pinned" => names_no::<Sha>(&named.commit),
            "run-granted" => names_no_commit(&named.head),
            _ => false,
        })
    }
}

/// A line as written: the head, then the body's own fields.
#[derive(Serialize)]
struct Line<'a, B> {
    v: u32,
    at: At,
    kind: &'static str,
    session: &'a str,
    #[serde(flatten)]
    body: &'a B,
}

/// Declares [`Body`] from one list of its variants and their kinds: the enum, the kind of each, the reader and the
/// writer.
macro_rules! bodies {
    ($($variant:ident => $kind:literal,)*) => {
        /// What an event records: one variant per kind.
        #[derive(Clone, Debug)]
        pub enum Body {
            $(
                #[doc = concat!("A `", $kind, "` line.")]
                $variant(Box<$variant>),
            )*
        }

        impl Body {
            /// The kind its line names.
            pub fn kind(&self) -> &'static str {
                match self {
                    $(Body::$variant(_) => $kind,)*
                }
            }

            /// The body of a line of `kind`; none for a kind this version does not know.
            fn read(kind: &str, line: &str) -> Result<Option<Body>, serde_json::Error> {
                Ok(Some(match kind {
                    $($kind => Body::$variant(serde_json::from_str(line)?),)*
                    _ => return Ok(None),
                }))
            }

            fn write<S: Serializer>(&self, at: At, session: &str, s: S) -> Result<S::Ok, S::Error> {
                match self {
                    $(Body::$variant(body) => Line { v: Event::VERSION, at, kind: $kind, session, body }.serialize(s),)*
                }
            }
        }

        $(
            impl From<$variant> for Body {
                fn from(body: $variant) -> Body {
                    Body::$variant(Box::new(body))
                }
            }
        )*
    };
}

bodies! {
    Created => "created",
    Assigned => "assigned",
    Unassigned => "unassigned",
    Joined => "joined",
    Routed => "routed",
    StepTaken => "step",
    LearnedOwed => "learned-owed",
    Learned => "learned",
    ChangeOpened => "change-opened",
    ChangeShown => "change-shown",
    PrLinked => "pr",
    PrRow => "pr-row",
    PrRowLeft => "pr-row-left",
    PrJoined => "pr-joined",
    PrWentInto => "pr-went-into",
    PrHolds => "pr-holds",
    PrMends => "pr-mends",
    PrDecided => "pr-decided",
    PrHandedUp => "pr-handed-up",
    PushLetGo => "push-let-go",
    PushCounts => "push-counts",
    PrLook => "pr-look",
    PrHelped => "pr-helped",
    PrOutside => "outside",
    PrCoworkers => "coworkers",
    OwedEnded => "owed-ended",
    ReplyBegun => "reply-begun",
    ReplyUndone => "reply-undone",
    WordAnswered => "word-answered",
    PrSettled => "settled",
    ReviewOwed => "review-owed",
    ReviewEnded => "review-ended",
    Published => "published",
    RunOver => "run-over",
    PrHeld => "held",
    PrTagged => "tagged",
    PrUntagged => "untagged",
    LintsPassed => "lints-passed",
    VersionTried => "version-tried",
    Message => "message",
    Verdict => "verdict",
    Blocker => "blocker",
    Resolved => "resolved",
    Pinned => "pinned",
    Standing => "standing",
    ReposAdded => "repos",
    ReposRemoved => "repos-removed",
    Granted => "granted",
    Dispatched => "dispatched",
    Merged => "merged",
    RunGranted => "run-granted",
    Ran => "ran",
    WindowGranted => "window-granted",
    DispatchStarted => "dispatch-started",
    Deployed => "deployed",
    ActGranted => "act-granted",
    Taken => "taken",
    Finished => "finished",
    ReviewsJudged => "reviews-judged",
    Left => "left",
    LastRows => "last-rows",
    PieceNamed => "piece-named",
    RowsDesigned => "designed",
    PlanSplit => "plan-split",
    NewsNamed => "news-named",
    FeatureSaid => "feature-said",
    Moved => "moved",
    Paused => "paused",
    Resumed => "resumed",
    Unplaced => "unplaced",
    RowMoved => "row-moved",
    RowCancelled => "row-cancelled",
    RowOpened => "row-opened",
    LookOpened => "look-opened",
    Leftover => "leftover",
    LookLater => "look-later",
    WentBack => "went-back",
    Summed => "summed",
    ActionSummed => "action-summed",
    LookTaken => "look-taken",
    LookGiven => "look-given",
    LookWaits => "look-waits",
    LookEnded => "look-ended",
    ShapeAsked => "shape-asked",
    ShapeSettled => "shape-settled",
    PointAnswered => "point-answered",
    Titled => "titled",
    MergesWithoutOwner => "merges-without-owner",
    Released => "released",
    KeptBack => "kept-back",
    Needed => "needed",
    Chatted => "chatted",
    Told => "told",
}

/// One line of a task's log: when, by which session, and what.
#[derive(Clone, Debug)]
pub struct Event {
    /// When it was written.
    pub at: At,
    /// The writing session's member id.
    pub session: String,
    /// What it records.
    pub body: Body,
}

impl Body {
    /// It, with each change named by its first name: a link that `number_of` gives a number becomes that number.
    #[must_use]
    pub fn by_first_name(
        mut self,
        number_of: impl Fn(&PullRequestRef) -> Option<ChangeId>,
    ) -> Body {
        match &mut self {
            Body::PrLinked(body) => body.url.by_number(&number_of),
            Body::PrRow(body) => body.url.by_number(&number_of),
            Body::PrRowLeft(body) => body.url.by_number(&number_of),
            Body::PrJoined(body) => body.url.by_number(&number_of),
            Body::PrLook(body) => body.url.by_number(&number_of),
            Body::PrHelped(body) => body.url.by_number(&number_of),
            Body::PrSettled(body) => body.url.by_number(&number_of),
            Body::PrTagged(body) => body.url.by_number(&number_of),
            Body::PrUntagged(body) => body.url.by_number(&number_of),
            Body::LintsPassed(body) => body.url.by_number(&number_of),
            Body::VersionTried(body) => body.url.by_number(&number_of),
            Body::PrHolds(body) => body.url.by_number(&number_of),
            Body::PrMends(body) => {
                body.url.by_number(&number_of);
                body.mends.by_number(&number_of);
            }
            Body::PrWentInto(body) => {
                body.url.by_number(&number_of);
                body.into.by_number(&number_of);
            }
            Body::PrDecided(body) => body.url.by_number(&number_of),
            Body::PrHandedUp(body) => body.url.by_number(&number_of),
            Body::Message(body) => body.subject.by_number(&number_of),
            Body::Verdict(body) => body.subject.by_number(&number_of),
            Body::ShapeAsked(body) => {
                body.pr.iter_mut().for_each(|pr| pr.by_number(&number_of));
            }
            Body::ShapeSettled(body) => {
                body.pr.iter_mut().for_each(|pr| pr.by_number(&number_of));
            }
            Body::LookOpened(body) => body.requests.by_number(&number_of),
            Body::LookLater(body) => body.requests.by_number(&number_of),
            Body::Leftover(body) => body.url.by_number(&number_of),
            Body::Left(body) => body.handed_on.by_number(&number_of),
            _ => {}
        }
        self
    }
}

impl Event {
    /// The newest line format this reader reads.
    ///
    /// `v` grows when an existing field changes meaning, or a new field changes what the rest of the line means, so a
    /// reader that skipped it would misread the line. A reader reads every version up to its own, since the log keeps
    /// its oldest lines for good, and refuses a newer one ([`EventError::Newer`]) instead of guessing; a writer writes
    /// the lowest version that carries the line's meaning, so readers at older commits keep reading every line that
    /// needs nothing new.
    pub const VERSION: u32 = 1;

    /// The event on one line; none for a kind this version does not know, and for a line on a pull request or another
    /// subject whose link names none, or with a text for a commit that is no commit's name: it can be on nothing, and
    /// the rest of its log still reads.
    pub fn from_json(line: &str) -> Result<Option<Event>, EventError> {
        let head: Head = serde_json::from_str(line)?;
        match head.v {
            Some(v) if v > Event::VERSION => return Err(EventError::Newer { found: v }),
            Some(1..) => {}
            found => return Err(EventError::Unversioned { found }),
        }
        let Some(kind) = head.kind else {
            return Ok(None);
        };
        let body = match Body::read(&kind, line) {
            Ok(Some(body)) => body,
            Ok(None) => return Ok(None),
            Err(error) if Named::misnamed(&kind, line) => {
                tracing::warn!(%error, kind, "co_core::Event::from_json: a line whose link or commit names nothing is passed over");
                return Ok(None);
            }
            Err(error) => return Err(error.into()),
        };
        let missing = |field| EventError::Envelope {
            kind: kind.clone(),
            field,
        };
        let at = head.at.ok_or_else(|| missing("at"))?;
        let at = at.parse().map_err(|source| EventError::At {
            kind: kind.clone(),
            source: Box::new(source),
        })?;
        let session = head.session.ok_or_else(|| missing("session"))?;
        Ok(Some(Event { at, session, body }))
    }

    /// The event as its line, without the line end.
    pub fn to_json(&self) -> Result<String, EventError> {
        Ok(serde_json::to_string(self)?)
    }
}

impl Serialize for Event {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.body.write(self.at, &self.session, s)
    }
}
