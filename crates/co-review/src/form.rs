//! The form of a review: `co` writes it with all that it knows of the request, its reviewer fills in the rest, and
//! `co verdict <link>` hands it in. The type that writes the file reads it.
//!
//! Each entry is read by itself, so that one refusal names every gap, and one that its reviewer filled in is kept as they
//! wrote it. An entry that `co` writes names what it is about in full, and its judgement is empty: a forgotten one reads as a
//! gap and never as judged.

use std::{
    collections::BTreeMap,
    fmt,
    fs,
    io::{
        self,
        ErrorKind,
    },
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    Decision,
    PullRequestRef,
    Refuses,
    Scope,
    Sha,
    TaskId,
    replace::Replace as _,
};
use co_store::task::Earlier;
use serde::{
    Deserialize,
    Serialize,
    de::{
        DeserializeOwned,
        Error as _,
    },
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};
use thiserror::Error;

use crate::{
    findings::Findings,
    finish::MetAnswer,
    outside::QuestionName,
};

mod writing;

pub use writing::FormAt;

/// The folder of a member's forms, in its work folder.
const FOLDER: &str = "forms";

/// A field that is missing, unknown or of another type.
#[derive(Debug, Error)]
#[error("the findings{at}: {source}")]
pub struct WrongField {
    /// The field, from the document's root: `.findings[0].fix`, or empty for the document.
    at: String,
    /// What reading it said.
    source: serde_json::Error,
}

/// Every wrong field of a document, a line each.
#[derive(Debug, Error)]
pub struct WrongFields(Vec<WrongField>);

impl fmt::Display for WrongFields {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let each: Vec<String> = self.0.iter().map(ToString::to_string).collect();
        f.write_str(&each.join("\n"))
    }
}

impl From<serde_path_to_error::Error<serde_json::Error>> for WrongFields {
    fn from(error: serde_path_to_error::Error<serde_json::Error>) -> WrongFields {
        WrongFields(vec![WrongField::under("", error)])
    }
}

impl WrongField {
    /// The field that `error` names below `root`.
    fn under(
        root: &str,
        error: serde_path_to_error::Error<serde_json::Error>,
    ) -> WrongField {
        let below = error.path().to_string();
        let at = match below.as_str() {
            "." => root.to_owned(),
            entry if entry.starts_with('[') => format!("{root}{entry}"),
            field => format!("{root}.{field}"),
        };
        WrongField {
            at,
            source: error.into_inner(),
        }
    }
}

/// The document of a review, whose entries are not read yet.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entries {
    pub(crate) decision: Box<RawValue>,
    pub(crate) read: Box<RawValue>,
    pub(crate) findings: Vec<Box<RawValue>>,
    pub(crate) components: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) prior: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) lifts: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) answered: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) answers: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) own: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) traces: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) bonds: Vec<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) back: Option<Box<RawValue>>,
}

/// The form of one reviewer's review of a pull request at one head.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewForm {
    /// The request.
    pub request: PullRequestRef,
    /// The task that links it.
    pub task: TaskId,
    /// The commit that the review judges.
    pub head: Sha,
    /// The position that the reviewer gives the review for; none for its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<String>,
    /// A clone of its repository, where the review was read; none where it is the folder that hands the form in.
    #[serde(default)]
    pub clone: Option<PathBuf>,
    /// The checks that the merge asks an approve of the reviewer's role for.
    #[serde(default)]
    checks: Vec<Box<RawValue>>,
    /// Why the company does not merge it, where a check of an approve did not pass.
    #[serde(default)]
    critical: Option<String>,
    /// What the reviewer says of each thing that its earlier reviews missed.
    #[serde(default)]
    met: Vec<Box<RawValue>>,
    /// The review.
    review: Entries,
}

/// A form that its reviewer filled in.
#[derive(Debug)]
pub struct Filled {
    /// The review.
    pub findings: Findings,
    /// The checks that passed.
    pub checks: Vec<String>,
    /// Why the company does not merge the request.
    pub critical: Option<String>,
    /// What the reviewer says of each thing that its earlier reviews missed.
    pub met: Vec<MetAnswer>,
}

/// Why a form does not read.
#[derive(Debug, Error)]
pub enum FormError {
    /// There is none.
    #[error("no form at {}: `co pr take <link>` writes it", .0.display())]
    Absent(PathBuf),
    /// Its file does not read or write.
    #[error("the form {}: {source}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// What the system said.
        source: io::Error,
    },
    /// It is no form.
    #[error("the form {}: {source}", path.display())]
    Json {
        /// The file.
        path: PathBuf,
        /// What reading it said, with the field.
        source: serde_path_to_error::Error<serde_json::Error>,
    },
}

impl Refuses for FormError {}

/// A check that the merge asks for, and whether it passed.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Check {
    check: String,
    /// The files that ask for it, for who reads the form.
    #[serde(default)]
    files: Vec<String>,
    /// Whether it passed, which its reviewer says.
    passed: Option<bool>,
}

impl ReviewForm {
    /// Where the member whose work folder is `folder` has the form of its review of `request`, for `position` where it gives
    /// it for one.
    pub fn path(
        folder: &Path,
        request: &PullRequestRef,
        position: Option<&str>,
    ) -> PathBuf {
        let repo = request.repo.as_str().replace('/', "-");
        let position = position.map(|position| format!("-{position}"));
        let position = position.unwrap_or_default();
        folder
            .join(FOLDER)
            .join(format!("{repo}-{}{position}.json", request.number))
    }

    /// The one at `path`.
    pub fn read(path: &Path) -> Result<ReviewForm, FormError> {
        let bytes = fs::read(path).map_err(|source| match source.kind() {
            ErrorKind::NotFound => FormError::Absent(path.to_owned()),
            _ => FormError::Io {
                path: path.to_owned(),
                source,
            },
        })?;
        let mut json = serde_json::Deserializer::from_slice(&bytes);
        serde_path_to_error::deserialize(&mut json).map_err(|source| FormError::Json {
            path: path.to_owned(),
            source,
        })
    }

    /// Writes it to `path`, whole or not at all.
    pub fn write(&self, path: &Path) -> Result<(), FormError> {
        let written = || {
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            let mut text = serde_json::to_vec_pretty(self)?;
            text.push(b'\n');
            path.replace_with(&text)
        };
        written().map_err(|source| FormError::Io {
            path: path.to_owned(),
            source,
        })
    }

    /// The decision, once its reviewer wrote one.
    pub fn decision(&self) -> Option<Decision> {
        serde_json::from_str(self.review.decision.get()).ok()
    }

    /// What its reviewer filled in; refused naming every gap.
    pub fn filled(&self) -> Result<Filled, WrongFields> {
        let mut gaps = Gaps::default();
        let decision = self.decision();
        let mut checks = Vec::new();
        for (at, raw) in self.checks.iter().enumerate() {
            let at = format!(".checks[{at}]");
            // A `changes` merges nothing.
            match gaps.one::<Check>(&at, raw) {
                Some(check) if check.passed == Some(true) => checks.push(check.check),
                Some(check)
                    if check.passed.is_none() && decision != Some(Decision::Changes) =>
                {
                    gaps.empty(&format!("{at}.passed"), "true or false");
                }
                _ => {}
            }
        }
        let met = self.met.iter().enumerate().filter_map(|(at, raw)| {
            let at = format!(".met[{at}]");
            let said: String = gaps.one(&at, raw)?;
            match said.parse() {
                Ok(met) => Some(met),
                Err(why) => {
                    gaps.wrong(&at, why);
                    None
                }
            }
        });
        let met = met.collect();
        let findings = self.review.clone().settled().findings(&mut gaps);
        gaps.none_in(findings.map(|findings| Filled {
            findings,
            checks,
            critical: self.critical.clone(),
            met,
        }))
    }
}

/// What is put to a reviewer by its number: a trace of the change or the other side of a bond, and in its words.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Put {
    pub(crate) number: usize,
    pub(crate) asks: String,
}

impl Put {
    /// `what` and the `question` about it on one line. The entry that answers it holds the same words, by which it is known
    /// that its number still means the same.
    pub(crate) fn words(what: impl fmt::Display, question: &str) -> String {
        let text = format!("{what} {question}");
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }
}

/// A question of the reviewer's role.
#[derive(Clone, Debug)]
pub(crate) struct OwnPut {
    pub(crate) question: QuestionName,
    pub(crate) asks: String,
    /// Whether an approve alone waits for its answer.
    pub(crate) approve: bool,
}

/// What a reviewer has yet to answer about a change.
#[derive(Debug, Default)]
pub struct ToAnswer {
    /// The questions of its role.
    pub(crate) own: Vec<OwnPut>,
    /// The traces of the change.
    pub(crate) traces: Vec<Put>,
    /// The other sides of its bonds.
    pub(crate) bonds: Vec<Put>,
}

/// An earlier verdict whose open findings a review judges, by the name of the member who gave it.
pub(crate) struct Theirs<'t> {
    pub(crate) by: String,
    pub(crate) left: Earlier<'t>,
}

/// An answer about a question of the role, a trace or a bond, as `co` writes it.
#[derive(Serialize)]
#[serde(untagged)]
enum BlankAnswer<'q> {
    Own {
        question: &'q QuestionName,
        asks: &'q str,
        #[serde(skip_serializing_if = "Option::is_none")]
        only: Option<Decision>,
        shown: &'static str,
    },
    Trace {
        trace: usize,
        asks: &'q str,
        shown: &'static str,
    },
    Bond {
        bond: usize,
        asks: &'q str,
        compared: &'static str,
    },
}

/// The judgement of an earlier finding as `co` writes it.
#[derive(Serialize)]
struct BlankPrior {
    finding: usize,
    given: At,
    says: String,
    /// Whether it is mended, which its reviewer says.
    fixed: Option<bool>,
}

impl BlankPrior {
    /// One for each finding that `earlier` leaves open.
    fn of(earlier: &Earlier<'_>) -> Vec<BlankPrior> {
        let blank = |number: &usize| {
            let found = earlier.verdict.findings.get(number.checked_sub(1)?);
            let says = found.map(|found| Put::words(&found.place, &found.text));
            Some(BlankPrior {
                finding: *number,
                given: earlier.at,
                says: says.unwrap_or_default(),
                fixed: None,
            })
        };
        earlier.open.iter().filter_map(blank).collect()
    }
}

/// The judgement of another member's verdict as `co` writes it.
#[derive(Serialize)]
struct BlankLift<'t> {
    by: &'t str,
    given: At,
    prior: Vec<BlankPrior>,
}

/// An answer to a question that an approve alone waits for, where nothing is filled in.
#[derive(Deserialize)]
struct Unanswered {
    only: Option<Decision>,
    shown: Option<String>,
    cannot: Option<String>,
}

/// A judgement of another member's verdict, by what is filled in of it.
#[derive(Deserialize)]
struct Unjudged {
    prior: Vec<Unfixed>,
}

#[derive(Deserialize)]
struct Unfixed {
    fixed: Option<bool>,
}

/// What `co` knows of a review before its reviewer read the change.
pub(crate) struct Known<'k> {
    pub(crate) to_answer: &'k ToAnswer,
    /// The reviewer's own verdicts that hold an open finding.
    pub(crate) own: &'k [Earlier<'k>],
    /// Those of others that it judges.
    pub(crate) theirs: &'k [Theirs<'k>],
    /// The files that `co` offers as the ones to come back for; empty for none.
    pub(crate) back: &'k [String],
    /// The checks that the merge asks for, each with the files that ask for it.
    pub(crate) checks: BTreeMap<&'k str, Vec<&'k str>>,
}

impl Known<'_> {
    /// The form of the review of `request`, which `task` links, at `head`.
    pub(crate) fn form(
        &self,
        task: TaskId,
        (request, head): (&PullRequestRef, &Sha),
        position: Option<&str>,
        clone: Option<PathBuf>,
    ) -> Result<ReviewForm, serde_json::Error> {
        let checks = self.checks.iter().map(|(check, files)| {
            to_raw_value(&Check {
                check: (*check).to_owned(),
                files: files.iter().map(|file| (*file).to_owned()).collect(),
                passed: None,
            })
        });
        Ok(ReviewForm {
            request: request.clone(),
            task,
            head: head.clone(),
            position: position.map(str::to_owned),
            clone,
            checks: checks.collect::<Result<_, _>>()?,
            critical: None,
            met: Vec::new(),
            review: self.review()?,
        })
    }

    fn review(&self) -> Result<Entries, serde_json::Error> {
        let ToAnswer { own, traces, bonds } = self.to_answer;
        let own = own.iter().map(|put| BlankAnswer::Own {
            question: &put.question,
            asks: &put.asks,
            only: put.approve.then_some(Decision::Approve),
            shown: "",
        });
        let traces = traces.iter().map(|put| BlankAnswer::Trace {
            trace: put.number,
            asks: &put.asks,
            shown: "",
        });
        let bonds = bonds.iter().map(|put| BlankAnswer::Bond {
            bond: put.number,
            asks: &put.asks,
            compared: "",
        });
        let lifts = self.theirs.iter().map(|one| BlankLift {
            by: &one.by,
            given: one.left.at,
            prior: BlankPrior::of(&one.left),
        });
        let back = (!self.back.is_empty()).then(|| to_raw_value(self.back));
        Ok(Entries {
            decision: to_raw_value("")?,
            read: to_raw_value("")?,
            findings: Vec::new(),
            components: Vec::new(),
            prior: raw(self.own.iter().flat_map(BlankPrior::of))?,
            lifts: raw(lifts)?,
            answered: Vec::new(),
            answers: Vec::new(),
            own: raw(own)?,
            traces: raw(traces)?,
            bonds: raw(bonds)?,
            back: back.transpose()?,
        })
    }
}

/// `entries` as a file holds them.
fn raw(
    entries: impl Iterator<Item = impl Serialize>,
) -> Result<Vec<Box<RawValue>>, serde_json::Error> {
    entries.map(|entry| to_raw_value(&entry)).collect()
}

impl Entries {
    /// Without the blank entries that its decision and what it read ask for no answer to: on a `changes`, the questions that
    /// wait for an approve; in a review of what changed since, the verdicts of others.
    fn settled(mut self) -> Entries {
        let decision: Option<Decision> = serde_json::from_str(self.decision.get()).ok();
        let read: Option<Scope> = serde_json::from_str(self.read.get()).ok();
        let empty = |text: &Option<String>| text.as_deref().is_none_or(str::is_empty);
        if decision == Some(Decision::Changes) {
            self.own.retain(|raw| {
                let entry = serde_json::from_str::<Unanswered>(raw.get());
                !entry.is_ok_and(|entry| {
                    entry.only == Some(Decision::Approve)
                        && empty(&entry.shown)
                        && empty(&entry.cannot)
                })
            });
        }
        if read == Some(Scope::Since) {
            self.lifts.retain(|raw| {
                let entry = serde_json::from_str::<Unjudged>(raw.get());
                !entry.is_ok_and(|lift| lift.prior.iter().all(|one| one.fixed.is_none()))
            });
        }
        self
    }
}

/// Reads entries, and gathers what is wrong with them.
#[derive(Debug, Default)]
pub(crate) struct Gaps(Vec<WrongField>);

impl Gaps {
    /// The entry `raw` at `at`; none where it is wrong.
    pub(crate) fn one<T: DeserializeOwned>(
        &mut self,
        at: &str,
        raw: &RawValue,
    ) -> Option<T> {
        let mut json = serde_json::Deserializer::from_str(raw.get());
        match serde_path_to_error::deserialize(&mut json) {
            Ok(entry) => Some(entry),
            Err(error) => {
                self.0.push(WrongField::under(at, error));
                None
            }
        }
    }

    /// Those of the entries `raw` of the list `name` that read.
    pub(crate) fn list<T: DeserializeOwned>(
        &mut self,
        name: &str,
        raw: &[Box<RawValue>],
    ) -> Vec<T> {
        let entries = raw.iter().enumerate();
        entries
            .filter_map(|(at, raw)| self.one(&format!(".{name}[{at}]"), raw))
            .collect()
    }

    /// The field at `at` holds none of `wanted`.
    fn empty(&mut self, at: &str, wanted: &str) {
        self.wrong(at, format_args!("is empty: {wanted}"));
    }

    /// The entry at `at` is wrong, as `why` says.
    fn wrong(&mut self, at: &str, why: impl fmt::Display) {
        self.0.push(WrongField {
            at: at.to_owned(),
            source: serde_json::Error::custom(why),
        });
    }

    /// `whole`, where no entry is wrong.
    pub(crate) fn none_in<T>(self, whole: Option<T>) -> Result<T, WrongFields> {
        match whole.filter(|_| self.0.is_empty()) {
            Some(whole) => Ok(whole),
            None => Err(WrongFields(self.0)),
        }
    }
}
