//! A review as typed fields, which `co verdict <task> <PR> --sha <head> --findings <file.json>` records: the decision,
//! each finding with its severity, what becomes of it, its trigger and its fix, the components the diff can affect and, after the reviewer's own
//! verdicts, its judgement of each finding still open there (`given` names the verdict where it is not the last of them):
//! `fixed`, `withdrawn` by who raised it, `wrong` by the team lead's word, left by the owner's `decision`, or, with none of
//! these, still open: one from before findings said a severity is then written as a finding of this review too, at the same
//! file. An approve holds no finding that is mended now. `lifts` judges the findings of other members of its role the
//! same way, and ends their `changes` ([`crate::lifts`]). The change's author answers each finding of the others in
//! `answered` ([`crate::answered`]). co checks the fields, renders the thread text and keeps the tags on the verdict.
//! `read` is the reviewer's own word on what it read: the whole change, or only the change since its own last verdict.
//! `answers` judges the author's answers to the questions its change was asked, `own` answers those of the reviewer's
//! role, `traces` those about the traces of the change, and `bonds` says what the reviewer compared of the other sides of
//! its bonds ([`crate::answers`]). An approve names in `back` the files whose change after it brings the request back to
//! its reviewer.
//!
//! The file is one JSON object:
//!
//! ```json
//! {"decision": "changes",
//!  "read": "whole",
//!  "findings": [{"where": "src/lib.rs:120", "text": "…", "severity": "medium", "mend": "now", "trigger": "realistic",
//!                "fix": "small",
//!                "rule": "AB-01"}],
//!  "components": [{"name": "co verdict's callers", "held": true, "why": "…", "shown": ["src/verdict.rs:40"]},
//!                 {"name": "the stored lines", "held": false, "finding": 1}],
//!  "prior": [{"finding": 1, "fixed": true}, {"finding": 2, "fixed": false},
//!            {"finding": 3, "fixed": false, "wrong": "M-0007"}, {"finding": 4, "fixed": false, "decision": "P-0001"},
//!            {"finding": 5, "fixed": false, "withdrawn": "…"}],
//!  "lifts": [{"by": "dev-2", "given": "2026-12-17T10:33:00+00:00", "prior": [{"finding": 1, "fixed": true}]}],
//!  "answered": [{"by": "dev-3", "given": "2026-12-17T10:33:00+00:00", "finding": 1, "commit": "…", "test": "…"},
//!               {"by": "dev-3", "given": "2026-12-17T10:33:00+00:00", "finding": 2, "stays": "…"}]}
//! ```

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    fs,
    io,
    num::NonZeroUsize,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    Became,
    Decision,
    DecisionId,
    Fix,
    GoesOut,
    Judged,
    Mend,
    Raised,
    Refusal,
    Scope,
    Severity,
    Sha,
    TEAM_LEAD,
    Tags,
    Trigger,
};
use co_store::{
    called::called,
    task::Earlier,
};
use serde::{
    Deserialize,
    Deserializer,
    de::{
        DeserializeOwned,
        IgnoredAny,
        IntoDeserializer,
    },
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};
use thiserror::Error;

use crate::{
    answered::GivenAnswer,
    answers::{
        Entry,
        Given,
        GivenBond,
        GivenTrace,
        Own,
    },
    back::Back,
    fence::VerdictText,
    form::{
        Entries,
        Fields,
        Gaps,
        TakenBack,
        WrongFields,
    },
    verdict::Said,
};

/// What separates the paths a `where` names, besides white space: `a.py:12, b.py:30 (its caller)`.
const SEPARATORS: &str = ",;()`'\"";
/// The characters after which Unicode begins a new line.
const BREAKS: [char; 7] = [
    '\n', '\u{b}', '\u{c}', '\r', '\u{85}', '\u{2028}', '\u{2029}',
];
/// A finding as its writer puts it into a review.
pub const FINDING: &str = r#"{"where": "path:line", "text": "…", "severity": "low|medium|high", "mend": "now|later|leave", "trigger": "realistic|crafted", "fix": "small|costly", "rule": "a rule's id, or none"}"#;
/// What each finding says besides on a request that a coworker opened.
pub const GOES_OUT: &str = "`goes_out`: `yes`; or `money` where somebody takes funds by it, `keys` for a key or a credential, `design` for a design \
                             that is not told yet, and it stays with us";
/// A component as its writer puts it into a review: one that holds, and one that does not.
pub const COMPONENT: &str = r#"{"name": "…", "held": true, "why": "…", "shown": ["path:line"]}, or {"name": "…", "held": false, "finding": 1}"#;
/// The tags the thread prints under a finding's text, which a line of the text must not forge.
const TAGS: [&str; 4] = ["Severity:", "Mend:", "Trigger:", "Fix:"];

/// Why a findings file cannot be read as one.
#[derive(Debug, Error)]
pub enum FindingsError {
    /// The file cannot be read.
    #[error("{}: {source}", .path.display())]
    Unreadable {
        /// The file.
        path: PathBuf,
        /// What reading it said.
        source: io::Error,
    },
    /// The file holds no JSON.
    #[error("{}: {source}", .path.display())]
    Json {
        /// The file.
        path: PathBuf,
        /// What parsing it said.
        source: serde_json::Error,
    },
    /// Fields that are missing, unknown or of another type.
    #[error(transparent)]
    Fields(#[from] WrongFields),
}

/// Why a text field cannot be taken.
#[derive(Debug, Error)]
pub enum TextError {
    /// White space alone.
    #[error("is blank: it is a text")]
    Blank,
    /// A line break where the thread prints the field on one line of its own.
    #[error("holds a line break: it is one line")]
    Break,
    /// A fence the text opens and never closes, which would quote the rest of the thread.
    #[error("opens a fence it never closes: {0:?}")]
    Unpaired(String),
    /// A line that reads as one of the finding's own tags.
    #[error("holds a line that reads as a tag: {0:?}")]
    Tag(String),
}

/// A text the thread prints on one line of its own, so a line break there, any of [`BREAKS`], would read as another
/// finding or tag.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Line(String);

impl TryFrom<String> for Line {
    type Error = TextError;

    fn try_from(value: String) -> Result<Line, TextError> {
        let Text(value) = Text::try_from(value)?;
        if value.contains(BREAKS) {
            return Err(TextError::Break);
        }
        Ok(Line(value))
    }
}

impl Line {
    /// The text.
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A text that holds more than white space and control characters.
struct Text(String);

impl TryFrom<String> for Text {
    type Error = TextError;

    fn try_from(value: String) -> Result<Text, TextError> {
        if value.chars().all(|c| c.is_whitespace() || c.is_control()) {
            return Err(TextError::Blank);
        }
        Ok(Text(value))
    }
}

/// A finding's free text, which the thread prints under its number, each line indented, with its tags after it:
/// every fence it opens is closed, and no line of it reads as a tag.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Body(String);

impl TryFrom<String> for Body {
    type Error = TextError;

    fn try_from(value: String) -> Result<Body, TextError> {
        let Text(value) = Text::try_from(value)?;
        if let Some(fence) = VerdictText::new(&value).unpaired() {
            return Err(TextError::Unpaired(fence.trim_end().to_owned()));
        }
        if let Some(line) = value
            .split(BREAKS)
            .find(|line| TAGS.iter().any(|tag| line.trim_start().starts_with(tag)))
        {
            return Err(TextError::Tag(line.to_owned()));
        }
        Ok(Body(value))
    }
}

impl Body {
    /// The text as the thread prints it: trimmed, each line after the first indented under the finding's number.
    fn indented(&self) -> String {
        let text = self.0.trim().replace("\r\n", "\n");
        text.split(BREAKS).collect::<Vec<_>>().join("\n   ")
    }
}

/// A field holding one of `T`'s words: a JSON string, so a list or object there is refused as no string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Word<T>(T);

impl<'de, T: DeserializeOwned> Deserialize<'de> for Word<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Word<T>, D::Error> {
        let word = String::deserialize(deserializer)?;
        T::deserialize(IntoDeserializer::<D::Error>::into_deserializer(word)).map(Word)
    }
}

/// A finding's `where`: the files of the diff it names at their lines, `a.py:12, b.py:30 (its caller)`.
pub(crate) struct Place<'a>(pub(crate) &'a str);

impl<'a> Place<'a> {
    /// Whether `c` stands between two paths.
    fn separates(c: char) -> bool {
        c.is_whitespace() || SEPARATORS.contains(c)
    }

    /// Where it first names `path` whole: at the start or after a separator, and before a `:`, a separator, the
    /// sentence's dots or the end, trying every place `path` starts, overlapping ones too. A path with parentheses,
    /// spaces or commas is matched as it stands; an empty path names nothing.
    pub(crate) fn names(&self, path: &str) -> Option<usize> {
        if path.is_empty() {
            return None;
        }
        let starts = self.0.char_indices().map(|(at, _)| at);
        starts
            .filter(|&at| self.0[at..].starts_with(path))
            .find(|&at| {
                let rest = self.0[at + path.len()..].trim_start_matches('.');
                self.0[..at].chars().next_back().is_none_or(Self::separates)
                    && rest
                        .chars()
                        .next()
                        .is_none_or(|c| c == ':' || Self::separates(c))
            })
    }

    /// The path before each `:line` of it.
    fn paths(self) -> impl Iterator<Item = &'a str> {
        self.0.split(Self::separates).filter_map(|word| {
            let (path, line) = word.split_once(':')?;
            let is_line = line.starts_with(|c: char| c.is_ascii_digit());
            (is_line && !path.is_empty()).then_some(path)
        })
    }

    /// The path and the line that its first word names.
    pub(crate) fn line(&self) -> Option<(&'a str, usize)> {
        let word = self
            .0
            .split(Self::separates)
            .find(|word| !word.is_empty())?;
        let (path, line) = word.split_once(':')?;
        let digits = line.find(|c: char| !c.is_ascii_digit());
        let line = &line[..digits.unwrap_or(line.len())];
        Some((path, line.parse().ok()?))
    }

    /// Its first word before a `:line`.
    pub(crate) fn word(&self) -> Option<&'a str> {
        let word = self
            .0
            .split(Self::separates)
            .find(|word| !word.is_empty())?;
        Some(
            word.split_once(':')
                .map_or(word, |(path, _)| path)
                .trim_end_matches('.'),
        )
    }
}

/// One finding: the `file:line` it is at, or the code it reaches through a cited caller, what is wrong there and what
/// the person sees, its severity, and its trigger and fix tags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Its number in the document, those that its reviewer took back counted too.
    number: usize,
    place: Line,
    text: Body,
    severity: Word<Severity>,
    /// What becomes of it; none until its reviewer sorts it.
    mend: Option<Word<Mend>>,
    /// Whether a coworker reads it on their request; none until its reviewer says.
    goes_out: Option<Word<GoesOut>>,
    trigger: Word<Trigger>,
    fix: Word<Fix>,
    rule: Line,
}

/// A finding as the file writes it, whose fields are not read yet.
#[derive(Deserialize)]
struct FindingFile {
    #[serde(rename = "where")]
    place: Option<Box<RawValue>>,
    text: Option<Box<RawValue>>,
    severity: Option<Box<RawValue>>,
    mend: Option<Box<RawValue>>,
    goes_out: Option<Box<RawValue>>,
    trigger: Option<Box<RawValue>>,
    fix: Option<Box<RawValue>>,
    rule: Option<Box<RawValue>>,
    /// Why its reviewer takes it back.
    withdrawn: Option<Box<RawValue>>,
    #[serde(flatten)]
    unknown: BTreeMap<String, IgnoredAny>,
}

/// Which findings of a document are taken back, and how the others are numbered without them.
struct Kept(Vec<Option<usize>>);

/// The finding that an entry names.
#[derive(Deserialize)]
struct NamesFinding {
    finding: Option<usize>,
}

impl Kept {
    /// Of `findings`. One without a reason is not taken back: it reads as a gap.
    fn of(findings: &[Box<RawValue>]) -> Kept {
        let mut number = 0;
        let numbers = findings.iter().map(|raw| {
            let said = serde_json::from_str::<TakenBack>(raw.get()).ok();
            let why = said.and_then(|said| said.withdrawn);
            let stays = why.is_none_or(|why| why.trim().is_empty());
            number += usize::from(stays);
            stays.then_some(number)
        });
        Kept(numbers.collect())
    }

    /// Whether none is taken back.
    fn is_whole(&self) -> bool {
        self.0.iter().all(Option::is_some)
    }

    /// The entries `raw` of the list `name`, each with the new number of the finding that it names. One that names a finding
    /// that is taken back is a gap.
    fn renumbered(&self, gaps: &mut Gaps, (name, raw): (&str, &mut [Box<RawValue>])) {
        for (at, raw) in raw.iter_mut().enumerate() {
            let names = serde_json::from_str::<NamesFinding>(raw.get()).ok();
            let Some(number) = names.and_then(|names| names.finding) else {
                continue;
            };
            let Some(kept) = number.checked_sub(1).and_then(|at| self.0.get(at)) else {
                continue;
            };
            let Some(kept) = kept else {
                gaps.wrong(
                    &format!(".{name}[{at}].finding"),
                    format_args!(
                        "finding {number} is withdrawn: say what holds without it"
                    ),
                );
                continue;
            };
            let entry =
                serde_json::from_str::<BTreeMap<String, Box<RawValue>>>(raw.get());
            let renumbered = entry.and_then(|mut entry| {
                entry.insert("finding".to_owned(), to_raw_value(kept)?);
                to_raw_value(&entry)
            });
            match renumbered {
                Ok(entry) => *raw = entry,
                Err(why) => gaps.wrong(&format!(".{name}[{at}]"), why),
            }
        }
    }
}

impl Finding {
    /// The finding `raw`, of this `number`; none where a field of it is wrong, each of which goes into `gaps`.
    fn read(gaps: &mut Gaps, number: usize, raw: &RawValue) -> Option<Finding> {
        let at = &format!(".findings[{}]", number.saturating_sub(1));
        let file: FindingFile = gaps.one(at, raw)?;
        let mut fields = Fields::of(gaps, at);
        let place = fields.one("where", file.place.as_deref());
        let text = fields.one("text", file.text.as_deref());
        let severity = fields.one("severity", file.severity.as_deref());
        let mend = fields.given("mend", file.mend.as_deref());
        let goes_out = fields.given("goes_out", file.goes_out.as_deref());
        let trigger = fields.one("trigger", file.trigger.as_deref());
        let fix = fields.one("fix", file.fix.as_deref());
        let rule = fields.one("rule", file.rule.as_deref());
        // One that is taken back is not read: what stands here lacks its reason.
        let _: Option<Line> = fields.given("withdrawn", file.withdrawn.as_deref());
        fields.end(&file.unknown, FINDING);
        if let (Some(Word(severity)), Some(Word(Mend::Later | Mend::Leave))) =
            (severity, mend)
            && severity > Severity::Low
        {
            gaps.wrong(
                &format!("{at}.mend"),
                format_args!(
                    "one of a {severity} severity is mended in this request: write `now`"
                ),
            );
            return None;
        }
        Some(Finding {
            number,
            place: place?,
            text: text?,
            mend,
            goes_out,
            severity: severity?,
            trigger: trigger?,
            fix: fix?,
            rule: rule?,
        })
    }

    /// The finding as the verdict's event keeps it.
    pub fn tags(&self) -> Tags {
        Tags {
            place: self.place.0.clone(),
            severity: Some(self.severity.0),
            mend: self.mend.map(|mend| mend.0),
            goes_out: self.goes_out.map(|out| out.0),
            trigger: self.trigger.0,
            fix: self.fix.0,
            rule: self.rule.0.clone(),
            text: self.text.0.clone(),
        }
    }

    /// Its number, where its reviewer does not say whether it goes out.
    fn unsaid(&self) -> Option<usize> {
        self.goes_out.is_none().then_some(self.number)
    }

    /// Whether `where` names a file of the diff, itself or as the caller it reaches the code through.
    fn reaches(&self, files: &[String]) -> bool {
        files
            .iter()
            .any(|file| Place(&self.place.0).names(file).is_some())
    }
}

/// A component as the file writes it, whose fields are not read yet.
#[derive(Deserialize)]
struct ComponentFile {
    name: Option<Box<RawValue>>,
    held: Option<Box<RawValue>>,
    why: Option<Box<RawValue>>,
    shown: Option<Box<RawValue>>,
    finding: Option<Box<RawValue>>,
    prior: Option<Box<RawValue>>,
    #[serde(flatten)]
    unknown: BTreeMap<String, IgnoredAny>,
}

/// A line of code or of a test, as `path:line`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
struct Shown(Line);

/// Why a component cannot be taken.
#[derive(Debug, Error)]
pub enum ComponentError {
    /// It shows a text that names no line.
    #[error("shown {0:?} names no line: write `path:line`")]
    Lineless(String),
    /// Its text cannot be taken.
    #[error(transparent)]
    Text(#[from] TextError),
    /// It holds, without why or without the line that shows it.
    #[error(
        "a component that holds says why, and names in shown the `path:line` that shows it"
    )]
    Unshown,
    /// It holds and names a finding.
    #[error("a component that holds names no finding")]
    Found,
    /// It does not hold, and names no finding or says more than that.
    #[error(
        "a component that does not hold names the number of its finding, and that alone"
    )]
    Unfound,
}

impl TryFrom<String> for Shown {
    type Error = ComponentError;

    fn try_from(value: String) -> Result<Shown, ComponentError> {
        let named = value.rsplit_once(':').is_some_and(|(path, line)| {
            !path.is_empty() && line.parse::<NonZeroUsize>().is_ok()
        });
        match named {
            true => Ok(Shown(value.try_into()?)),
            false => Err(ComponentError::Lineless(value)),
        }
    }
}

/// A component the diff can affect, and whether it held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    name: Line,
    state: State,
}

/// Whether a component held.
#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    /// Why it did, and the lines that show it.
    Held { why: Line, shown: Vec<Shown> },
    /// The number of the finding that it raised.
    Found(usize),
    /// The number of the reviewer's earlier finding that is still open there.
    Open(usize),
}

impl ComponentFile {
    /// Why its fields do not go together where it says `held`, whatever each of them holds.
    fn wrong(&self, held: bool) -> Vec<ComponentError> {
        let is_empty =
            |raw: &RawValue| serde_json::from_str::<[IgnoredAny; 0]>(raw.get()).is_ok();
        let is_shown = self.shown.as_deref().is_some_and(|raw| !is_empty(raw));
        let numbers = [&self.finding, &self.prior].into_iter().flatten().count();
        let has_why = self.why.is_some();
        let wrong = match held {
            true => [
                (numbers > 0).then_some(ComponentError::Found),
                (!has_why || !is_shown).then_some(ComponentError::Unshown),
            ],
            false => [
                (has_why || is_shown || numbers != 1).then_some(ComponentError::Unfound),
                None,
            ],
        };
        wrong.into_iter().flatten().collect()
    }
}

impl Component {
    /// The component `raw` at `at`; none where a field of it is wrong, each of which goes into `gaps`.
    fn read(gaps: &mut Gaps, at: &str, raw: &RawValue) -> Option<Component> {
        let file: ComponentFile = gaps.one(at, raw)?;
        let mut fields = Fields::of(gaps, at);
        let name = fields.one("name", file.name.as_deref());
        let held = fields.one("held", file.held.as_deref());
        let wrong = held.map(|held| file.wrong(held)).unwrap_or_default();
        let why = fields.given("why", file.why.as_deref());
        let shown = fields.list("shown", file.shown.as_deref());
        let finding = fields.given("finding", file.finding.as_deref());
        let prior = fields.given("prior", file.prior.as_deref());
        fields.end(&file.unknown, COMPONENT);
        if !wrong.is_empty() {
            wrong.into_iter().for_each(|wrong| gaps.wrong(at, wrong));
            return None;
        }
        let state = match held? {
            true => State::Held { why: why?, shown },
            false => finding.map(State::Found).or(prior.map(State::Open))?,
        };
        Some(Component { name: name?, state })
    }
}

impl fmt::Display for Component {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.state {
            State::Held { why, shown } => {
                let shown: Vec<String> = shown
                    .iter()
                    .map(|Shown(line)| format!("`{line}`"))
                    .collect();
                write!(
                    f,
                    "{}: held because {why} ({})",
                    self.name,
                    shown.join(", ")
                )
            }
            State::Found(finding) => {
                write!(f, "{}: not held: finding {finding}", self.name)
            }
            State::Open(finding) => {
                write!(f, "{}: not held: prior finding {finding}", self.name)
            }
        }
    }
}

/// The judgement of one earlier finding as the file writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PriorFile {
    finding: usize,
    fixed: bool,
    #[serde(default)]
    given: Option<At>,
    /// What the finding said, for who reads the file.
    #[serde(default, rename = "says")]
    _says: IgnoredAny,
    #[serde(default)]
    withdrawn: Option<Line>,
    #[serde(default)]
    wrong: Option<Line>,
    #[serde(default)]
    decision: Option<DecisionId>,
}

/// Why the judgement of an earlier finding cannot be taken.
#[derive(Debug, Error)]
pub enum PriorError {
    /// It is mended, and says more than that.
    #[error("finding {0} is fixed: it names nothing else")]
    Fixed(usize),
    /// It is not mended, and names two reasons why it ends.
    #[error(
        "finding {0} is not fixed: name one of `withdrawn`, why you were mistaken, `wrong`, the message in which the team \
         lead says that it is no fault, and `decision`, the owner's decision that leaves it as it is; or none, and it \
         stays open"
    )]
    Twofold(usize),
}

/// The judgement of finding `finding` of an earlier verdict on the PR, as its thread numbers it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "PriorFile")]
pub struct Prior {
    finding: usize,
    /// When the verdict that raised it was given; none for the last one that holds an open finding.
    given: Option<At>,
    /// What ended it; none while it is open.
    became: Option<Became>,
}

impl Prior {
    /// Whether the finding is open no more.
    pub(crate) fn ends(&self) -> bool {
        self.became.is_some()
    }
}

impl TryFrom<PriorFile> for Prior {
    type Error = PriorError;

    fn try_from(file: PriorFile) -> Result<Prior, PriorError> {
        let PriorFile {
            finding,
            fixed,
            given,
            withdrawn,
            wrong,
            decision,
            ..
        } = file;
        let became = match (fixed, withdrawn, wrong, decision) {
            (true, None, None, None) => Some(Became::Fixed),
            (true, ..) => return Err(PriorError::Fixed(finding)),
            (false, None, None, None) => None,
            (false, Some(why), None, None) => Some(Became::Withdrawn(why.0)),
            (false, None, Some(id), None) => Some(Became::Wrong(id.0)),
            (false, None, None, Some(id)) => Some(Became::Decided(id)),
            (false, ..) => return Err(PriorError::Twofold(finding)),
        };
        Ok(Prior {
            finding,
            given,
            became,
        })
    }
}

impl Prior {
    /// The messages that `these` name as the team lead's word that a finding is no fault.
    fn wrong(these: &[Prior]) -> impl Iterator<Item = &str> {
        these.iter().filter_map(|p| match &p.became {
            Some(Became::Wrong(id)) => Some(id.as_str()),
            _ => None,
        })
    }

    /// The findings of the verdicts `before` that `these` leave open, each with its number.
    fn left_open<'e>(
        these: &'e [Prior],
        before: &'e [Earlier<'_>],
    ) -> impl Iterator<Item = (usize, &'e Tags)> {
        let last = before.last().map(|one| one.at);
        let open = these.iter().filter(|p| p.became.is_none());
        open.filter_map(move |p| {
            let held = before.iter().find(|one| Some(one.at) == p.given.or(last))?;
            let tags = held.verdict.findings.get(p.finding.checked_sub(1)?)?;
            Some((p.finding, tags))
        })
    }

    /// The owner's decisions that `these` name.
    fn decisions(these: &[Prior]) -> impl Iterator<Item = DecisionId> {
        these.iter().filter_map(|p| match p.became {
            Some(Became::Decided(id)) => Some(id),
            _ => None,
        })
    }

    /// What ended each of `these` that is over, as the event keeps it, of verdicts of `by`: the one given at `last` where
    /// they name none.
    fn kept(these: &[Prior], by: &str, last: At) -> impl Iterator<Item = Judged> {
        these.iter().filter_map(move |p| {
            Some(Judged {
                raised: Raised {
                    by: by.to_owned(),
                    at: p.given.unwrap_or(last),
                    finding: p.finding,
                },
                became: p.became.clone()?,
            })
        })
    }

    /// `these` as the thread shows them, a line each. `said` holds the team lead's words that they name.
    fn judged(these: &[Prior], said: &[Said<'_>]) -> String {
        let judged = these.iter().map(|p| {
            let became = match &p.became {
                None => "still open".to_owned(),
                Some(Became::Fixed) => "fixed".to_owned(),
                Some(Became::Withdrawn(why)) => format!("withdrawn: {why}"),
                Some(Became::Wrong(id)) => {
                    let word = said.iter().find(|word| word.id() == id);
                    let title = word.map_or(called(TEAM_LEAD), Said::title);
                    let word = word.map_or_else(|| id.clone(), Said::to_string);
                    format!("no fault, the {title:#} says in {word}")
                }
                Some(Became::Decided(id)) => {
                    format!("not fixed, the owner's decision {id} leaves it as it is")
                }
            };
            let given = p.given.map(|at| format!(" of {at}"));
            format!("- {}{}: {became}", p.finding, given.unwrap_or_default())
        });
        judged.collect::<Vec<_>>().join("\n")
    }
}

/// The judgement of every finding of another member's verdict in the reviewer's role: it ends a `changes`, and closes what
/// an approve left open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lift {
    by: Line,
    given: At,
    prior: Vec<Prior>,
}

/// Its fields as JSON holds them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LiftFile {
    by: Line,
    given: At,
    prior: Vec<Box<RawValue>>,
}

impl Lift {
    /// Those of `raw` that read. What is wrong goes into `gaps`, each judgement of a finding by itself.
    fn list(gaps: &mut Gaps, raw: &[Box<RawValue>]) -> Vec<Lift> {
        let read = raw.iter().enumerate().filter_map(|(at, raw)| {
            let LiftFile { by, given, prior } =
                gaps.one(&format!(".lifts[{at}]"), raw)?;
            let prior = gaps.list(&format!("lifts[{at}].prior"), &prior);
            Some(Lift { by, given, prior })
        });
        read.collect()
    }

    /// The name of the member who asked for changes.
    pub(crate) fn by(&self) -> &str {
        &self.by.0
    }

    /// When the verdict that it judges was given, by which a newer one of the same member is told from it.
    pub(crate) fn given(&self) -> At {
        self.given
    }

    /// The messages it names as the team lead's word that a finding is no fault.
    pub(crate) fn wrong(&self) -> impl Iterator<Item = &str> {
        Prior::wrong(&self.prior)
    }

    /// What it says of each finding of the verdict that the member `by` gave, as the event keeps it.
    pub(crate) fn kept(&self, by: &str) -> impl Iterator<Item = Judged> {
        Prior::kept(&self.prior, by, self.given)
    }

    /// The finding that it withdraws, which nobody but who raised it does.
    pub(crate) fn withdraws(&self) -> Option<usize> {
        let mut prior = self.prior.iter();
        let withdrawn = prior.find(|p| matches!(p.became, Some(Became::Withdrawn(_))));
        withdrawn.map(|p| p.finding)
    }
}

/// A review as typed fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Findings {
    decision: Word<Decision>,
    read: Word<Scope>,
    findings: Vec<Finding>,
    components: Vec<Component>,
    prior: Vec<Prior>,
    lifts: Vec<Lift>,
    answered: Vec<GivenAnswer>,
    answers: Vec<Given>,
    own: Vec<Own>,
    traces: Vec<GivenTrace>,
    bonds: Vec<GivenBond>,
    back: Option<Back>,
}

impl TryFrom<Entries> for Findings {
    type Error = WrongFields;

    fn try_from(entries: Entries) -> Result<Findings, WrongFields> {
        let mut gaps = Gaps::default();
        let whole = entries.findings(&mut gaps);
        gaps.none_in(whole)
    }
}

impl Entries {
    /// The review of those that read; none without a decision or what was read. What is wrong goes into `gaps`.
    pub(crate) fn findings(&self, gaps: &mut Gaps) -> Option<Findings> {
        let decision = gaps.one(".decision", &self.decision);
        let read = gaps.one(".read", &self.read);
        let kept = Kept::of(&self.findings);
        let mut whole = self.clone();
        if !kept.is_whole() {
            for named in [
                ("components", &mut whole.components),
                ("answers", &mut whole.answers),
                ("own", &mut whole.own),
                ("traces", &mut whole.traces),
                ("bonds", &mut whole.bonds),
            ] {
                kept.renumbered(gaps, (named.0, named.1));
            }
        }
        let findings = (1..).zip(self.findings.iter().zip(&kept.0));
        let findings = findings.filter(|(_, (_, kept))| kept.is_some());
        let findings = findings
            .filter_map(|(number, (raw, _))| Finding::read(gaps, number, raw))
            .collect();
        let components = gaps.each("components", &whole.components, Component::read);
        let prior = gaps.list("prior", &self.prior);
        let lifts = Lift::list(gaps, &self.lifts);
        let answered = gaps.list("answered", &self.answered);
        let answers: Vec<Entry> = gaps.list("answers", &whole.answers);
        let own = gaps.list("own", &whole.own);
        let traces = gaps.list("traces", &whole.traces);
        let bonds = gaps.list("bonds", &whole.bonds);
        let back = self.back.as_ref();
        let back = back.and_then(|back| gaps.one(".back", back));
        decision.zip(read).map(|(decision, read)| Findings {
            decision,
            read,
            findings,
            components,
            prior,
            lifts,
            answered,
            answers: answers.into_iter().flat_map(Entry::given).collect(),
            own,
            traces,
            bonds,
            back,
        })
    }
}

impl Findings {
    /// The document at `path`; refused naming each entry with a field that is missing, unknown or of another type.
    pub fn load(path: &Path) -> Result<Findings, FindingsError> {
        let bytes = fs::read(path).map_err(|source| FindingsError::Unreadable {
            path: path.to_owned(),
            source,
        })?;
        let mut json = serde_json::Deserializer::from_slice(&bytes);
        let read = serde_path_to_error::deserialize::<_, Entries>(&mut json);
        let entries = read.map_err(|error| {
            let source = error.inner();
            match source.is_syntax() || source.is_eof() || source.is_io() {
                true => FindingsError::Json {
                    path: path.to_owned(),
                    source: error.into_inner(),
                },
                false => FindingsError::Fields(error.into()),
            }
        })?;
        json.end().map_err(|source| FindingsError::Json {
            path: path.to_owned(),
            source,
        })?;
        Ok(Findings::try_from(entries)?)
    }

    /// The decision.
    pub fn decision(&self) -> Decision {
        self.decision.0
    }

    /// What the review read.
    pub fn read(&self) -> Scope {
        self.read.0
    }

    /// What the author of the change says of each finding of the others.
    pub(crate) fn answered(&self) -> &[GivenAnswer] {
        &self.answered
    }

    /// Its judgements of the author's answers.
    pub(crate) fn answers(&self) -> &[Given] {
        &self.answers
    }

    /// What it compared of the other sides of the change's bonds.
    pub(crate) fn bonds(&self) -> &[GivenBond] {
        &self.bonds
    }

    /// Its answers about the traces of the change.
    pub(crate) fn traces(&self) -> &[GivenTrace] {
        &self.traces
    }

    /// Its answers to the questions of the reviewer's role.
    pub(crate) fn own(&self) -> &[Own] {
        &self.own
    }

    /// The globs of the files whose change after it brings the request back to its reviewer; none where it names none.
    pub(crate) fn back(&self) -> Option<&[String]> {
        self.back.as_ref().map(Back::globs)
    }

    /// Whether `text` names a file that a finding stands at.
    pub fn stand_at(&self, text: &str) -> bool {
        let mut paths = self
            .findings
            .iter()
            .flat_map(|finding| Place(&finding.place.0).paths());
        paths.any(|path| Place(text).names(path).is_some())
    }

    /// Each finding as the verdict's event keeps it, in the order the thread numbers them.
    pub fn tags(&self) -> Vec<Tags> {
        self.findings.iter().map(Finding::tags).collect()
    }

    /// The messages `prior` names as the team lead's word that a finding is no fault.
    pub(crate) fn wrong(&self) -> impl Iterator<Item = &str> {
        Prior::wrong(&self.prior)
    }

    /// Every message it names as the team lead's word, over a finding of the reviewer's own or of another member.
    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.wrong().chain(self.lifts.iter().flat_map(Lift::wrong))
    }

    /// Every decision of the owner that it names over a finding, of the reviewer's own or of another member.
    pub(crate) fn decisions(&self) -> impl Iterator<Item = DecisionId> {
        let theirs = self
            .lifts
            .iter()
            .flat_map(|lift| Prior::decisions(&lift.prior));
        Prior::decisions(&self.prior).chain(theirs)
    }

    /// What `prior` says of each finding of the verdict that the member `by` gave at `at`, as the event keeps it.
    pub(crate) fn kept(&self, by: &str, at: At) -> impl Iterator<Item = Judged> {
        Prior::kept(&self.prior, by, at)
    }

    /// The verdicts of other members that it judges.
    pub(crate) fn lifts(&self) -> &[Lift] {
        &self.lifts
    }

    /// Each reason why these findings cannot be recorded on a diff changing `files`, where the reviewer's own verdicts
    /// `before` still hold open findings, or none.
    pub fn refusal(&self, files: &[String], before: &[Earlier<'_>]) -> Option<Refusal> {
        let mut why = Vec::new();
        if self.components.is_empty() {
            why.push(Refusal::new(
                "components is empty: list each component the diff can affect",
            ));
        }
        if let Some(fence) = VerdictText::new(&self.text(None, &[])).unpaired() {
            why.push(Refusal::new(format!(
                "the thread text opens a fence it never closes: {:?}: close it in the finding or component that \
                 opens it",
                fence.trim_end()
            )));
        }
        for finding in &self.findings {
            if !finding.reaches(files) {
                let number = finding.number;
                why.push(Refusal::new(format!(
                    "finding {number}: where {:?} names no file of the diff: name the file:line, or the file of the \
                     diff whose caller reaches the code",
                    finding.place.0
                )));
            }
        }
        why.extend(self.unjudged(&self.prior, "your own", before));
        let stays = |number: usize| {
            let mut prior = self.prior.iter();
            prior.any(|p| p.finding == number && p.became.is_none())
        };
        for one in &self.components {
            let missing = match one.state {
                State::Found(number) if !(1..=self.findings.len()).contains(&number) => {
                    format!(
                        "finding {number}, and this review holds {}",
                        self.findings.len()
                    )
                }
                State::Open(number) if !stays(number) => {
                    format!(
                        "prior {number}, and `prior` leaves no finding of that number open"
                    )
                }
                _ => continue,
            };
            why.push(Refusal::new(format!(
                "component {} names {missing}",
                one.name
            )));
        }
        let unsorted = self.findings.iter().filter(|one| one.mend.is_none());
        let unsorted = Numbers::distinct(unsorted.map(|one| one.number));
        if !unsorted.is_empty() {
            why.push(Refusal::new(format!(
                "finding(s) {unsorted} have no `mend`: `now` for what is mended before the merge, `later` for what somebody \
                 comes back to, `leave` for what is true and stays as it is",
            )));
        }
        let now = self.findings.iter();
        let now = now.filter(|one| one.tags().mends() == Some(Mend::Now));
        let now = Numbers::distinct(now.map(|one| one.number));
        match self.decision.0 {
            Decision::Approve if !now.is_empty() => why.push(Refusal::new(format!(
                "approve with finding(s) {now} to be mended now: that is in this request, so the decision is changes. An \
                 approve holds those for later alone, of which co makes rows, and those that stay as they are",
            ))),
            // One without its `mend` may be for now.
            Decision::Changes
                if now.is_empty() && unsorted.is_empty() && !self.leaves_open(before) =>
            {
                why.push(Refusal::new(
                    "changes with no finding to be mended now, and no earlier one that stays open: name one, or the decision is \
                     approve. What is for later or stays as it is stops no merge",
                ));
            }
            _ => {}
        }
        why.into_iter().reduce(Refusal::and)
    }

    /// Whether it leaves an earlier finding open that stops the merge: one of another member, or one of the reviewer's own
    /// verdicts `before` that is not for later.
    fn leaves_open(&self, before: &[Earlier<'_>]) -> bool {
        let mut theirs = self.lifts.iter().flat_map(|lift| &lift.prior);
        let mut own = Prior::left_open(&self.prior, before);
        theirs.any(|p| p.became.is_none())
            || own.any(|(_, tags)| tags.mends() != Some(Mend::Later))
    }

    /// Why `lift` does not judge each open finding of `before`, the verdict of the member it names, as `prior` has to
    /// judge the reviewer's own.
    pub(crate) fn unlifted(&self, lift: &Lift, before: Earlier<'_>) -> Option<Refusal> {
        self.unjudged(&lift.prior, &format!("{}'s", lift.by()), &[before])
    }

    /// Why `prior` does not judge each open finding of `before`, verdicts which are `whose`, once; or one that says no
    /// severity stays open and no finding of this review at the same file takes its place, one for each.
    fn unjudged(
        &self,
        prior: &[Prior],
        whose: &str,
        before: &[Earlier<'_>],
    ) -> Option<Refusal> {
        let last = before.last().map(|one| one.at);
        let named: Vec<(Option<At>, usize)> = prior
            .iter()
            .map(|p| (p.given.or(last), p.finding))
            .collect();
        let open: Vec<(Option<At>, usize)> = before
            .iter()
            .flat_map(|one| one.open.iter().map(|number| (Some(one.at), *number)))
            .collect();
        let list = |these: &[(Option<At>, usize)]| {
            let each = these.iter().map(|(at, number)| match at {
                Some(at) if *at != last.unwrap_or(*at) => format!("{number} of {at}"),
                _ => number.to_string(),
            });
            each.collect::<Vec<_>>().join(", ")
        };
        let (mut stray, mut unjudged) = (named.clone(), open.clone());
        stray.retain(|one| !open.contains(one));
        unjudged.retain(|one| !named.contains(one));
        if !stray.is_empty() {
            let open = match open.is_empty() {
                true => "none is open".to_owned(),
                false => format!("those open are {}", list(&open)),
            };
            return Some(Refusal::new(format!(
                "prior names finding(s) {} of {whose} verdicts on the PR, and {open}",
                list(&stray)
            )));
        }
        let mut seen = BTreeSet::new();
        let twice: Vec<_> = named.into_iter().filter(|one| !seen.insert(*one)).collect();
        if !twice.is_empty() {
            return Some(Refusal::new(format!(
                "prior judges finding(s) {} more than once",
                list(&twice)
            )));
        }
        if !unjudged.is_empty() {
            return Some(Refusal::new(format!(
                "prior does not judge finding(s) {} of {whose} verdicts: one entry each, fixed or not",
                list(&unjudged)
            )));
        }
        let old = Prior::left_open(prior, before);
        let old = old.filter(|(_, tags)| tags.severity.is_none());
        let mut files: Vec<Option<&str>> = self
            .findings
            .iter()
            .map(|finding| Place(&finding.place.0).word())
            .collect();
        for (number, tags) in old {
            let file = Place(&tags.place).word();
            let Some(at) = files.iter().position(|named| *named == file) else {
                return Some(Refusal::new(format!(
                    "finding {number} of {whose} verdicts stays open and says no severity, so nobody would hear of it \
                     again: write it as a finding of this review with one, at {}",
                    file.unwrap_or("its file")
                )));
            };
            files.swap_remove(at);
        }
        None
    }

    /// Why a verdict on a coworker's request can't be taken with them: whoever sends them to the author has to know of each
    /// whether it goes out.
    pub(crate) fn may_go_out(&self) -> Result<(), Refusal> {
        let unsaid: Vec<String> = self
            .findings
            .iter()
            .filter_map(Finding::unsaid)
            .map(|number| number.to_string())
            .collect();
        match unsaid.is_empty() {
            true => Ok(()),
            false => Err(Refusal::new(format!(
                "a coworker opened this request, and a team lead sends them your findings: give finding {} the field {GOES_OUT}.",
                unsaid.join(", ")
            ))),
        }
    }

    /// The verdict's thread message: each finding numbered with its tags, the components, then the judgements of earlier
    /// ones; for a read of the change since `since`, a line naming it first. `said` holds the team lead's words that it
    /// names.
    pub fn text(&self, since: Option<&Sha>, said: &[Said<'_>]) -> String {
        let mut parts = Vec::new();
        if let Some(since) = since {
            parts.push(format!(
                "Since: {since}, the head of my last verdict; this review read the change from there"
            ));
        }
        for (number, f) in (1..).zip(&self.findings) {
            parts.push(format!(
                "{number}. {}\n   Where: {}\n   Severity: {}\n{}   Trigger: {}\n   Fix: {}\n   Rule: {}",
                f.text.indented(),
                f.place,
                f.severity.0,
                f.mend
                    .map(|mend| format!("   Mend: {}\n", mend.0))
                    .unwrap_or_default(),
                f.trigger.0,
                f.fix.0,
                f.rule
            ));
        }
        let components = self.components.iter().map(|one| format!("- {one}"));
        parts.push(format!(
            "Components:\n{}",
            components.collect::<Vec<_>>().join("\n")
        ));
        if !self.prior.is_empty() {
            parts.push(format!(
                "Prior findings:\n{}",
                Prior::judged(&self.prior, said)
            ));
        }
        for lift in &self.lifts {
            let judged = Prior::judged(&lift.prior, said);
            parts.push(format!("Judges the findings of {}:\n{judged}", lift.by()));
        }
        if !self.answered.is_empty() {
            let answered: Vec<String> =
                self.answered.iter().map(GivenAnswer::told).collect();
            parts.push(format!("Answers to the findings:\n{}", answered.join("\n")));
        }
        if let Some(back) = &self.back {
            parts.push(format!(
                "Back to me when one of these changes: `{}`",
                back.globs().join("`, `")
            ));
        }
        parts.join("\n\n")
    }
}

/// Finding numbers as a refusal lists them: each once, in order, printed `1, 2`.
struct Numbers(Vec<usize>);

impl Numbers {
    /// Each of `numbers` once.
    fn distinct(numbers: impl Iterator<Item = usize>) -> Numbers {
        let numbers: BTreeSet<usize> = numbers.collect();
        Numbers(numbers.into_iter().collect())
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Display for Numbers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let words: Vec<String> = self.0.iter().map(usize::to_string).collect();
        f.write_str(&words.join(", "))
    }
}
