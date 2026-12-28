//! A review as typed fields, which `co verdict <task> <PR> --sha <head> --findings <file.json>` records: the decision,
//! each finding with its trigger and fix tags, the components the diff can affect and, after the reviewer's own
//! `changes`, its judgement of each finding there. `lifts` judges the findings of other members of its role the same way, and
//! ends their `changes` ([`crate::lifts`]). co checks the fields, renders the thread text and keeps the tags
//! on the verdict. `read` is the reviewer's own word on what it read: the whole change, or only the change since its
//! own last verdict. `answers` judges the author's answers to the questions its change was asked, `own` answers those
//! of the reviewer's role, `traces` those about the traces of the change, and `bonds` says what the reviewer compared of
//! the other sides of its bonds ([`crate::answers`]). An approve names in
//! `back` the files whose change after it brings the request back to its reviewer.
//!
//! The file is one JSON object:
//!
//! ```json
//! {"decision": "changes",
//!  "read": "whole",
//!  "findings": [{"where": "src/lib.rs:120", "text": "…", "trigger": "realistic", "fix": "small", "rule": "AB-01"}],
//!  "components": [{"name": "co verdict's callers", "held": true, "why": "…"}],
//!  "prior": [{"finding": 1, "fixed": true}, {"finding": 2, "fixed": false, "again": 1},
//!            {"finding": 3, "fixed": false, "decided": "M-0007"}],
//!  "lifts": [{"by": "dev-2", "given": "2026-12-17T10:33:00+00:00", "prior": [{"finding": 1, "fixed": true}]}]}
//! ```

use std::{
    collections::BTreeMap,
    fmt,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    Decision,
    Fix,
    Refusal,
    Scope,
    Sha,
    TEAM_LEAD,
    Tags,
    Trigger,
};
use co_store::called::called;
use serde::{
    Deserialize,
    Deserializer,
    de::{
        DeserializeOwned,
        IntoDeserializer,
    },
};
use thiserror::Error;

use crate::{
    answers::{
        Entry,
        Given,
        GivenBond,
        GivenTrace,
        Own,
    },
    back::Back,
    fence::VerdictText,
    verdict::Said,
};

/// What separates the paths a `where` names, besides white space: `a.py:12, b.py:30 (its caller)`.
const SEPARATORS: &str = ",;()`'\"";
/// The characters after which Unicode begins a new line.
const BREAKS: [char; 7] = [
    '\n', '\u{b}', '\u{c}', '\r', '\u{85}', '\u{2028}', '\u{2029}',
];
/// The tags the thread prints under a finding's text, which a line of the text must not forge.
const TAGS: [&str; 2] = ["Trigger:", "Fix:"];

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
    /// A field that is missing, unknown or of another type.
    #[error("the findings{at}: {source}")]
    Field {
        /// The field, from the document's root: `.findings[0].fix`, or empty for the document.
        at: String,
        /// What reading it said.
        source: serde_json::Error,
    },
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

impl Place<'_> {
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

    /// The first file it names: of `files`, the one it names earliest; else its first word before a `:line`.
    fn first<'f>(&self, files: &'f [String]) -> Option<&'f str> {
        let named = files
            .iter()
            .filter_map(|file| Some((self.names(file)?, file.as_str())));
        named.min_by_key(|(at, _)| *at).map(|(_, file)| file)
    }

    /// Its first word before a `:line`.
    fn word(&self) -> Option<&str> {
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
/// the person sees, and its trigger and fix tags.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    #[serde(rename = "where")]
    place: Line,
    text: Body,
    trigger: Word<Trigger>,
    fix: Word<Fix>,
    rule: Line,
}

impl Finding {
    /// The finding as the verdict's event keeps it.
    pub fn tags(&self) -> Tags {
        Tags {
            place: self.place.0.clone(),
            trigger: self.trigger.0,
            fix: self.fix.0,
            rule: self.rule.0.clone(),
            text: self.text.0.clone(),
        }
    }

    /// Whether `where` names a file of the diff, itself or as the caller it reaches the code through.
    fn reaches(&self, files: &[String]) -> bool {
        files
            .iter()
            .any(|file| Place(&self.place.0).names(file).is_some())
    }
}

/// A component the diff can affect, and whether it held: why, or the number of the finding it raised.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    name: Line,
    held: bool,
    why: Line,
}

/// The judgement of finding `finding` of the reviewer's own last `changes` on the PR, as the thread numbers it; an
/// unfixed one names the finding of this review that carries it on, `again`, or the message in which the team lead
/// leaves it open, `decided`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prior {
    finding: usize,
    fixed: bool,
    #[serde(default)]
    again: Option<usize>,
    #[serde(default)]
    decided: Option<Line>,
}

impl Prior {
    /// The messages that `these` name as the team lead's word on a finding they leave open.
    fn decided(these: &[Prior]) -> impl Iterator<Item = &str> {
        these
            .iter()
            .filter_map(|p| p.decided.as_ref())
            .map(|id| id.0.as_str())
    }

    /// `these` as the thread shows them, a line each. `said` holds the team lead's words that they name.
    fn judged(these: &[Prior], said: &[Said<'_>]) -> String {
        let judged = these.iter().map(|p| match (p.fixed, p.again, &p.decided) {
            (true, ..) => format!("- {}: fixed", p.finding),
            (false, Some(again), _) => {
                format!("- {}: not fixed, finding {again} carries it on", p.finding)
            }
            (false, None, Some(id)) => {
                let word = said.iter().find(|word| word.id() == id.0);
                let title = word.map_or(called(TEAM_LEAD), Said::title);
                let word = word.map_or_else(|| id.to_string(), Said::to_string);
                format!(
                    "- {}: not fixed, the {title:#} leaves it open in {word}",
                    p.finding
                )
            }
            (false, None, None) => format!("- {}: not fixed", p.finding),
        });
        judged.collect::<Vec<_>>().join("\n")
    }
}

/// The judgement of every finding of another member's `changes` in the reviewer's role, which ends it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lift {
    by: Line,
    given: At,
    prior: Vec<Prior>,
}

impl Lift {
    /// The name of the member who asked for changes.
    pub(crate) fn by(&self) -> &str {
        &self.by.0
    }

    /// When the `changes` that it judges was given, by which a newer one of the same member is told from it.
    pub(crate) fn given(&self) -> At {
        self.given
    }

    /// The messages it names as the team lead's word on a finding it leaves open.
    pub(crate) fn decided(&self) -> impl Iterator<Item = &str> {
        Prior::decided(&self.prior)
    }
}

/// A review as typed fields.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Findings {
    decision: Word<Decision>,
    read: Word<Scope>,
    findings: Vec<Finding>,
    components: Vec<Component>,
    #[serde(default)]
    prior: Vec<Prior>,
    #[serde(default)]
    lifts: Vec<Lift>,
    #[serde(default, deserialize_with = "Entry::list")]
    answers: Vec<Given>,
    #[serde(default)]
    own: Vec<Own>,
    #[serde(default)]
    traces: Vec<GivenTrace>,
    #[serde(default)]
    bonds: Vec<GivenBond>,
    #[serde(default)]
    back: Option<Back>,
}

impl Findings {
    /// The document at `path`; refused naming the first field that is missing, unknown or of another type.
    pub fn load(path: &Path) -> Result<Findings, FindingsError> {
        let bytes = fs::read(path).map_err(|source| FindingsError::Unreadable {
            path: path.to_owned(),
            source,
        })?;
        let mut json = serde_json::Deserializer::from_slice(&bytes);
        let findings = serde_path_to_error::deserialize(&mut json).map_err(|error| {
            let at = error.path().to_string();
            let source = error.into_inner();
            if source.is_syntax() || source.is_eof() || source.is_io() {
                return FindingsError::Json {
                    path: path.to_owned(),
                    source,
                };
            }
            let at = if at == "." {
                String::new()
            } else {
                format!(".{at}")
            };
            FindingsError::Field { at, source }
        })?;
        json.end().map_err(|source| FindingsError::Json {
            path: path.to_owned(),
            source,
        })?;
        Ok(findings)
    }

    /// The decision.
    pub fn decision(&self) -> Decision {
        self.decision.0
    }

    /// What the review read.
    pub fn read(&self) -> Scope {
        self.read.0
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

    /// Each finding as the verdict's event keeps it, in the order the thread numbers them.
    pub fn tags(&self) -> Vec<Tags> {
        self.findings.iter().map(Finding::tags).collect()
    }

    /// The messages `prior` names as the team lead's word on a finding it leaves open.
    pub(crate) fn decided(&self) -> impl Iterator<Item = &str> {
        Prior::decided(&self.prior)
    }

    /// Every message it names as the team lead's word, over a finding of the reviewer's own or of another member.
    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.decided()
            .chain(self.lifts.iter().flat_map(Lift::decided))
    }

    /// The `changes` of other members that it ends.
    pub(crate) fn lifts(&self) -> &[Lift] {
        &self.lifts
    }

    /// Each reason why these findings cannot be recorded on a diff changing `files`, after the reviewer's own last verdict held
    /// the findings `before` (none unless it was a `changes`), or none.
    pub fn refusal(&self, files: &[String], before: &[Tags]) -> Option<Refusal> {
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
        for (number, finding) in (1..).zip(&self.findings) {
            if !finding.reaches(files) {
                why.push(Refusal::new(format!(
                    "finding {number}: where {:?} names no file of the diff: name the file:line, or the file of the \
                     diff whose caller reaches the code",
                    finding.place.0
                )));
            }
        }
        why.extend(self.unjudged(&self.prior, "your own", files, before));
        let kept = self
            .findings
            .iter()
            .filter(|finding| finding.tags().kept())
            .count();
        match self.decision.0 {
            Decision::Approve if kept > 0 => why.push(Refusal::new(format!(
                "approve with {kept} finding(s) that count (realistic, or a small fix): the decision is changes"
            ))),
            Decision::Changes if kept == 0 => why.push(Refusal::new(
                "changes with no finding that counts (realistic, or a small fix): name one, or the decision is approve",
            )),
            _ => {}
        }
        why.into_iter().reduce(Refusal::and)
    }

    /// Why `lift` does not judge each finding of `before`, the last `changes` of the member it names, as `prior` has to
    /// judge the reviewer's own.
    pub(crate) fn unlifted(
        &self,
        lift: &Lift,
        files: &[String],
        before: &[Tags],
    ) -> Option<Refusal> {
        self.unjudged(&lift.prior, &format!("{}'s", lift.by()), files, before)
    }

    /// Why `prior` does not judge each finding of `before`, which is `whose`, once, or an open one is carried on by no
    /// finding of this review in its file, or two by one.
    fn unjudged(
        &self,
        prior: &[Prior],
        whose: &str,
        files: &[String],
        before: &[Tags],
    ) -> Option<Refusal> {
        let numbers: Vec<usize> = prior.iter().map(|p| p.finding).collect();
        let stray = Numbers::distinct(
            numbers
                .iter()
                .copied()
                .filter(|n| !(1..=before.len()).contains(n)),
        );
        if !stray.is_empty() {
            return Some(Refusal::new(format!(
                "prior names finding(s) {}, and {whose} last verdict on the PR holds {} typed finding(s)",
                stray,
                before.len()
            )));
        }
        let twice = Numbers::repeated(numbers.iter().copied());
        if !twice.is_empty() {
            return Some(Refusal::new(format!(
                "prior judges finding(s) {twice} more than once"
            )));
        }
        let unjudged = Numbers(
            (1..=before.len())
                .filter(|n| !numbers.contains(n))
                .collect(),
        );
        if !unjudged.is_empty() {
            return Some(Refusal::new(format!(
                "prior does not judge finding(s) {unjudged} of {whose} last changes: one entry each, fixed or not"
            )));
        }
        for p in prior {
            if p.fixed && p.again.is_some() {
                return Some(Refusal::new(format!(
                    "prior finding {} is fixed: it names no finding again",
                    p.finding
                )));
            }
            if p.decided.is_some() && (p.fixed || p.again.is_some()) {
                return Some(Refusal::new(format!(
                    "prior finding {} is decided: it is not fixed, and names no finding again",
                    p.finding
                )));
            }
            if p.fixed || p.decided.is_some() {
                continue;
            }
            let Some(again) = p
                .again
                .filter(|again| (1..=self.findings.len()).contains(again))
            else {
                return Some(Refusal::new(format!(
                    "prior finding {} is not fixed: name the finding of this review that carries it on, again: 1 to \
                     {}, or the message in which the team lead leaves it open, decided",
                    p.finding,
                    self.findings.len()
                )));
            };
            let old = Place(&before[p.finding - 1].place);
            let file = old.first(files).or_else(|| old.word());
            let carried = Place(&self.findings[again - 1].place.0);
            if let Some(file) = file
                && carried.names(file).is_none()
            {
                return Some(Refusal::new(format!(
                    "prior finding {} was in {file}, and finding {again} names no place there: name the finding \
                     that carries it on",
                    p.finding
                )));
            }
        }
        let twice =
            Numbers::repeated(prior.iter().filter(|p| !p.fixed).filter_map(|p| p.again));
        if !twice.is_empty() {
            return Some(Refusal::new(format!(
                "prior carries more than one finding on as finding(s) {twice}"
            )));
        }
        None
    }

    /// The verdict's thread message: each finding numbered with its tags, the components, then the prior judgements;
    /// for a read of the change since `since`, a line naming it first. `said` holds the team lead's words that `prior`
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
                "{number}. {}\n   Where: {}\n   Trigger: {}\n   Fix: {}\n   Rule: {}",
                f.text.indented(),
                f.place,
                f.trigger.0,
                f.fix.0,
                f.rule
            ));
        }
        let components = self.components.iter().map(|c| {
            let held = if c.held { "held because" } else { "not held:" };
            format!("- {}: {held} {}", c.name, c.why)
        });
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
            parts.push(format!("Lifts the changes of {}:\n{judged}", lift.by()));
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
        Numbers(Numbers::counted(numbers).into_keys().collect())
    }

    /// Those of `numbers` that come more than once.
    fn repeated(numbers: impl Iterator<Item = usize>) -> Numbers {
        let counts = Numbers::counted(numbers);
        Numbers(
            counts
                .into_iter()
                .filter(|(_, count)| *count > 1)
                .map(|(n, _)| n)
                .collect(),
        )
    }

    fn counted(numbers: impl Iterator<Item = usize>) -> BTreeMap<usize, usize> {
        let mut counts = BTreeMap::new();
        for n in numbers {
            *counts.entry(n).or_insert(0) += 1;
        }
        counts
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
