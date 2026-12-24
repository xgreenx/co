//! `outside.toml`: how a call to another service is told in a changed file, which kinds there are, and what each kind's
//! author is asked. A call is a statement that the change touches and one of its language's patterns matches.

use std::collections::{HashMap, HashSet};
use std::mem;
use std::ops::Range;

use co_core::{Build, ConfigError, Refuses, checked_text};
use indexmap::IndexMap;
use regex::{Regex, RegexSet};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The settings' name in the build folder.
const OUTSIDE: &str = "outside.toml";

/// A kind of call, as the settings name it: `chain-read`.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct CallKind(String);

checked_text!(CallKind, is_name, String, |text| format!(
    "a kind is lower-case words joined by `-`: {text:?}"
));

/// A question about a call, as the settings name it: `silent`.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct QuestionName(String);

checked_text!(QuestionName, is_name, String, |text| format!(
    "a question's name is lower-case words joined by `-`: {text:?}"
));

/// Whether `text` is lower-case words joined by `-`.
fn is_name(text: &str) -> bool {
    text.split('-')
        .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase()))
}

/// What the questions about calls do.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Nobody is asked.
    #[default]
    Off,
    /// The questions are printed.
    Told,
    /// An approve without the answers is refused.
    Held,
}

/// `outside.toml`, whose patterns name only its kinds, and its kinds only its questions.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutsideCalls {
    /// What the questions do.
    #[serde(default)]
    pub mode: Mode,
    /// What an author reads above the questions.
    pub author: String,
    /// What a reviewer reads above the author's answers.
    pub reviewer: String,
    /// Each question's words.
    pub question: IndexMap<QuestionName, String>,
    /// Each kind of call.
    pub kind: IndexMap<CallKind, CallAsks>,
    /// An answer that holds and one that doesn't.
    pub example: Example,
    /// The files that are read for no call, by their path.
    skip: AnyOf,
    /// Each language's files and calls.
    language: IndexMap<String, Language>,
}

/// A kind of call to another service.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallAsks {
    /// What the call does, in words.
    pub what: String,
    /// The questions its author answers.
    pub asks: Vec<QuestionName>,
}

/// One call with a good and a bad answer to a question.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Example {
    /// The call, in words.
    pub call: String,
    /// The question answered.
    pub question: QuestionName,
    /// An answer that holds.
    pub good: String,
    /// One that doesn't.
    pub bad: String,
    /// Why it doesn't.
    pub why: String,
}

/// How a language's files are told, and the calls in them.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Language {
    /// How its files' names end.
    files: Vec<String>,
    /// A line that is a comment.
    comment: Regexp,
    /// A line that declares or imports a name, and calls nothing.
    #[serde(default)]
    names: AnyOf,
    /// The line above an item that only tests hold.
    #[serde(default)]
    tests: AnyOf,
    /// Its calls; the first in this order that matches a line of a statement gives the call's kind.
    call: Vec<CallPattern>,
}

/// A line that calls another service.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CallPattern {
    /// The call's kind.
    kind: CallKind,
    /// The line holds one of these.
    find: AnyOf,
    /// And none of these.
    #[serde(default)]
    unless: AnyOf,
}

/// A regular expression.
#[derive(Debug, Deserialize)]
#[serde(try_from = "String")]
struct Regexp(Regex);

impl TryFrom<String> for Regexp {
    type Error = regex::Error;

    fn try_from(text: String) -> Result<Regexp, regex::Error> {
        Regex::new(&text).map(Regexp)
    }
}

/// Regular expressions of which one match is enough; none matches nothing.
#[derive(Debug, Default, Deserialize)]
#[serde(try_from = "Vec<String>")]
struct AnyOf(RegexSet);

impl TryFrom<Vec<String>> for AnyOf {
    type Error = regex::Error;

    fn try_from(texts: Vec<String>) -> Result<AnyOf, regex::Error> {
        RegexSet::new(texts).map(AnyOf)
    }
}

/// Settings that are no table of kinds, questions and patterns, or that name one they don't hold.
#[derive(Debug, Error)]
pub enum OutsideCallsError {
    /// The build folder holds no such file, or it does not parse.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A pattern gives a kind that is not there.
    #[error("{OUTSIDE}: a call of {language} has the kind {kind}, which [kind] does not hold")]
    NoKind {
        /// The pattern's language.
        language: String,
        /// The kind it gives.
        kind: CallKind,
    },
    /// A kind or the example asks a question that is not there.
    #[error("{OUTSIDE}: {by} asks {question}, which [question] does not hold")]
    NoQuestion {
        /// The kind, or `[example]`.
        by: String,
        /// The question it asks.
        question: QuestionName,
    },
}

impl Refuses for OutsideCallsError {}

/// A file of a change.
#[derive(Clone, Copy, Debug)]
pub struct ChangedFile<'f> {
    /// Its path at the head.
    pub path: &'f str,
    /// Its patch, as GitHub gives it.
    pub patch: &'f str,
    /// Its whole text at the head.
    pub text: &'f str,
}

/// What a call is known by at a later head: its line's number may move.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct CallId {
    /// The file.
    pub file: String,
    /// Its first matching line, without the white space around it.
    pub text: String,
    /// Which of the file's lines with that text it is, from 1.
    pub nth: usize,
}

/// A call to another service that a change adds or changes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutsideCall {
    /// What it is known by.
    pub id: CallId,
    /// Its kind.
    pub kind: CallKind,
    /// Its line's number at this head, from 1.
    pub line: usize,
}

impl CallId {
    /// Line `number` of `text`, the content of `file`; none past its end and for a blank line.
    pub(crate) fn of(file: &str, text: &str, number: usize) -> Option<CallId> {
        let line = text.lines().nth(number.checked_sub(1)?)?.trim();
        let before = text.lines().take(number);
        (!line.is_empty()).then(|| CallId {
            file: file.to_owned(),
            text: line.to_owned(),
            nth: before.filter(|other| other.trim() == line).count(),
        })
    }

    /// Whether `text`, the content of its file, holds the line still.
    pub(crate) fn stands_in(&self, text: &str) -> bool {
        text.lines().filter(|line| line.trim() == self.text).count() >= self.nth
    }
}

impl OutsideCalls {
    /// The settings of the build folder; none where it has no such file.
    pub fn of(build: &Build) -> Result<Option<OutsideCalls>, OutsideCallsError> {
        let outside = build.read_if_there::<OutsideCalls>(OUTSIDE)?;
        if let Some(outside) = &outside {
            outside.holds_its_names()?;
        }
        Ok(outside)
    }

    /// Refuses a pattern's kind, or a question asked, that the settings don't hold.
    fn holds_its_names(&self) -> Result<(), OutsideCallsError> {
        for (language, Language { call, .. }) in &self.language {
            if let Some(CallPattern { kind, .. }) = call.iter().find(|call| !self.kind.contains_key(&call.kind)) {
                return Err(OutsideCallsError::NoKind {
                    language: language.clone(),
                    kind: kind.clone(),
                });
            }
        }
        let missing = |question: &&QuestionName| !self.question.contains_key(*question);
        let by_kind = self.kind.iter().find_map(|(name, kind)| {
            let question = kind.asks.iter().find(missing)?;
            Some((name.to_string(), question.clone()))
        });
        let by_example = || {
            Some(&self.example.question)
                .filter(missing)
                .map(|q| ("[example]".to_owned(), q.clone()))
        };
        match by_kind.or_else(by_example) {
            Some((by, question)) => Err(OutsideCallsError::NoQuestion { by, question }),
            None => Ok(()),
        }
    }

    /// Whether the file at `path` is read for calls: a language's file that is no test, example or generated code.
    pub fn reads(&self, path: &str) -> bool {
        self.language_of(path).is_some()
    }

    /// The calls that `file`'s change adds or changes, in its lines' order.
    pub fn calls(&self, file: &ChangedFile<'_>) -> Vec<OutsideCall> {
        let Some(language) = self.language_of(file.path) else {
            return Vec::new();
        };
        let lines: Vec<&str> = file.text.lines().collect();
        let changed = Patch(file.patch).changed();
        let tests = language.only_tests(&lines);
        let mut seen: HashMap<&str, usize> = HashMap::new();
        let mut statement = Statement::default();
        let mut found = Vec::new();
        for (at, line) in lines.iter().enumerate() {
            let text = line.trim();
            let number = at + 1;
            let nth = seen.entry(text).and_modify(|n| *n += 1).or_insert(1);
            statement.loses(changed.removed_before(number), language);
            if language.comment.0.is_match(line) {
                continue;
            }
            if !statement.goes_on_with(line) {
                found.push(mem::replace(&mut statement, Statement::open(line)));
            }
            statement.reads(line, number, &changed);
            let Some(rank) = language.rank_of(line) else {
                continue;
            };
            statement.rank = Some(statement.rank.map_or(rank, |before| before.min(rank)));
            if statement.call.is_none() && !tests.iter().any(|tests| tests.contains(&at)) {
                let id = CallId {
                    file: file.path.to_owned(),
                    text: text.to_owned(),
                    nth: *nth,
                };
                statement.call = Some((id, number));
            }
        }
        statement.loses(changed.removed_before(lines.len() + 1), language);
        found.push(statement);
        let called = |statement: Statement<'_>| {
            let kind = language.call.get(statement.rank?)?.kind.clone();
            let changed = statement.changed();
            let (id, line) = statement.call.filter(|_| changed)?;
            Some(OutsideCall { id, kind, line })
        };
        found.into_iter().filter_map(called).collect()
    }

    /// The questions the author of a call of `kind` answers; none for a kind the settings no longer hold.
    pub fn asks(&self, kind: &CallKind) -> &[QuestionName] {
        self.kind.get(kind).map_or(&[], |kind| &kind.asks)
    }

    fn language_of(&self, path: &str) -> Option<&Language> {
        let ends = |language: &&Language| language.files.iter().any(|end| path.ends_with(end.as_str()));
        self.language
            .values()
            .find(ends)
            .filter(|_| !self.skip.0.is_match(path))
    }
}

impl Language {
    /// Which of its patterns, from 0, is the first to match `line`.
    fn rank_of(&self, line: &str) -> Option<usize> {
        let calls = |call: &CallPattern| call.find.0.is_match(line) && !call.unless.0.is_match(line);
        self.call
            .iter()
            .position(calls)
            .filter(|_| !self.names.0.is_match(line))
    }

    /// The lines, from 0, of the items that only tests hold: each from its mark to the line that closes it, no deeper
    /// than the mark.
    fn only_tests(&self, lines: &[&str]) -> Vec<Range<usize>> {
        let mut items: Vec<Range<usize>> = Vec::new();
        for (at, mark) in lines.iter().enumerate().filter(|(_, line)| self.tests.0.is_match(line)) {
            if items.last().is_some_and(|item| item.contains(&at)) {
                continue;
            }
            let closes = |line: &&str| indent(line) == indent(mark) && line.trim_end().ends_with(['}', ';', ',']);
            let length = lines.iter().skip(at).position(closes).unwrap_or(lines.len());
            items.push(at..at + length + 1);
        }
        items
    }
}

/// The statement that a file's lines are read in.
#[derive(Default)]
struct Statement<'t> {
    /// How deep its first line stands; none between two statements.
    depth: Option<usize>,
    /// Whether the line before ended it.
    ended: bool,
    /// The first of its language's patterns that a line of it matches.
    rank: Option<usize>,
    /// The first line of it that calls, outside the items that only tests hold, with its number at the head.
    call: Option<(CallId, usize)>,
    /// Whether the change adds a line to it.
    added: bool,
    /// The lines the change takes from it.
    lost: Vec<&'t str>,
    /// The lines the change moves within it or into it.
    moved: Vec<&'t str>,
}

impl<'t> Statement<'t> {
    /// The statement that `line` opens.
    fn open(line: &str) -> Statement<'t> {
        Statement {
            depth: (!line.trim().is_empty()).then(|| indent(line)),
            ..Statement::default()
        }
    }

    /// Whether `line` goes on with it.
    fn goes_on_with(&self, line: &str) -> bool {
        let text = line.trim();
        let goes_on = |depth| indent(line) > depth || text.starts_with(['.', ')', ']', '}', '?']);
        !self.ended && !text.is_empty() && self.depth.is_some_and(goes_on)
    }

    /// Reads its next line, `number` of the head.
    fn reads(&mut self, line: &'t str, number: usize, changed: &ChangedLines<'_>) {
        let text = line.trim();
        self.added |= changed.added.contains(&number);
        if changed.moved.contains(&number) {
            self.moved.push(text);
        }
        // An object or a struct among a call's arguments goes on with the call.
        let opens_argument = |before: &str| before.trim_end().ends_with(['(', ',', ':', '=']);
        self.ended = text.ends_with([';', '}']) || text.strip_suffix('{').is_some_and(|before| !opens_argument(before));
    }

    /// Takes those of `removed` that stood in it, up to the first that didn't.
    fn loses(&mut self, removed: &[&'t str], language: &Language) {
        let held = removed.iter().take_while(|line| self.goes_on_with(line));
        let code = held.filter(|line| !language.comment.0.is_match(line));
        let lost: Vec<&str> = code.map(|line| line.trim()).collect();
        self.lost.extend(lost);
    }

    /// Whether the change adds a line to it, or takes one that it doesn't put back, above or below.
    fn changed(&self) -> bool {
        let times = |lines: &[&str], text: &str| lines.iter().filter(|line| **line == text).count();
        let gone = |text: &&str| times(&self.lost, text) > times(&self.moved, text);
        self.added || self.lost.iter().any(gone)
    }
}

/// How many characters of white space `line` opens with.
fn indent(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).count()
}

/// A file's hunks, as GitHub gives them.
struct Patch<'p>(&'p str);

/// The lines that a change adds to a file and takes from it.
#[derive(Default)]
struct ChangedLines<'p> {
    /// The numbers at the head, from 1, of those it adds. A line that it only moves or indents is none.
    added: HashSet<usize>,
    /// The numbers of those it moves or indents.
    moved: HashSet<usize>,
    /// Those it removes, by the number at the head of the line after them.
    removed: HashMap<usize, Vec<&'p str>>,
}

impl<'p> ChangedLines<'p> {
    /// The lines that stood right before line `number` of the head.
    fn removed_before(&self, number: usize) -> &[&'p str] {
        self.removed.get(&number).map_or(&[], Vec::as_slice)
    }
}

impl<'p> Patch<'p> {
    /// What it changes.
    fn changed(&self) -> ChangedLines<'p> {
        let mut left: HashMap<&str, usize> = HashMap::new();
        for text in self.0.lines().filter_map(|line| line.strip_prefix('-')) {
            *left.entry(text.trim()).or_default() += 1;
        }
        let mut changed = ChangedLines::default();
        let mut next = 0;
        for line in self.0.lines() {
            if let Some(hunk) = line.strip_prefix("@@ ") {
                next = Patch::head_start(hunk).unwrap_or(next);
            } else if let Some(text) = line.strip_prefix('+') {
                match left.get_mut(text.trim()).filter(|left| **left > 0) {
                    Some(left) => {
                        *left -= 1;
                        changed.moved.insert(next);
                    }
                    None => _ = changed.added.insert(next),
                }
                next += 1;
            } else if let Some(text) = line.strip_prefix('-') {
                changed.removed.entry(next).or_default().push(text);
            } else if !line.starts_with('\\') {
                next += 1;
            }
        }
        changed
    }

    /// Where a hunk starts at the head, by its header without the leading `@@`: `-1,4 +1,6 @@`.
    fn head_start(hunk: &str) -> Option<usize> {
        let (_, head) = hunk.split_once('+')?;
        head.split([',', ' ']).next()?.parse().ok()
    }
}
