//! The form of a review: `co` writes it with all that it knows of the request, its reviewer fills in the rest, and
//! `co verdict <link>` hands it in. The type that writes the file reads it.
//!
//! Each entry is read by itself, so that one refusal names every gap, and one that its reviewer filled in is kept as they
//! wrote it. An entry that `co` writes names what it is about in full, and its judgement is empty: a forgotten one reads as a
//! gap and never as judged. The form of a request, [`RequestForm`], is one too.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    fs,
    io::{
        self,
        ErrorKind,
    },
    ops,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    Decision,
    Home,
    PullRequestRef,
    Refuses,
    RoleKey,
    Scope,
    Sha,
    TaskId,
    WordAnswered,
    replace::Replace as _,
};
use co_github::Spoken;
use co_store::task::{
    Earlier,
    Task,
    owed,
};
use serde::{
    Deserialize,
    Serialize,
    de::{
        DeserializeOwned,
        Error as _,
        IgnoredAny,
    },
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};
use thiserror::Error;

use crate::{
    answers::{
        Places,
        SetName,
    },
    findings::{
        COMPONENT,
        Findings,
        Place,
    },
    finish::MetAnswer,
    outside::QuestionName,
    reading::Reading,
};

mod beside;
mod draft;
mod line;
mod request;
mod rounds;
mod writing;

pub use beside::Beside;
pub use draft::DraftWords;
pub use line::{
    Answers,
    Approves,
};
pub use request::{
    Request,
    RequestAt,
    RequestForm,
    ToMerge,
    Unfilled,
};
use rounds::Rounds;
pub(crate) use rounds::TakenBack;
pub use writing::FormAt;

/// What a review is called where a field of it is wrong.
const FINDINGS: &str = "the findings";

/// A field that is missing, unknown or of another type.
#[derive(Debug, Error)]
#[error("{of}{at}: {source}")]
pub struct WrongField {
    /// The document, as its writer knows it.
    of: &'static str,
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
        WrongFields(vec![WrongField::under((FINDINGS, ""), error)])
    }
}

impl WrongField {
    /// The field that `error` names below `root` of the document `of`.
    fn under(
        (of, root): (&'static str, &str),
        error: serde_path_to_error::Error<serde_json::Error>,
    ) -> WrongField {
        let below = error.path().to_string();
        let at = match below.as_str() {
            "." => root.to_owned(),
            entry if entry.starts_with('[') => format!("{root}{entry}"),
            field => format!("{root}.{field}"),
        };
        WrongField {
            of,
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
    /// Whether the request was a draft when it was written: its reviewer hears once it is ready.
    #[serde(default, skip_serializing_if = "ops::Not::not")]
    pub draft: bool,
    /// What its reviewer said of the draft outside the fields below, which goes into them before the form is handed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    words: Option<String>,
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
    /// How often what its reviews missed had been numbered anew when the reviewer said that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    met_after: Option<usize>,
    /// How far it is, for a review that is asked in rounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rounds: Option<Rounds>,
    /// Whether its reviewer was shown what the company's memory holds on it, for a review that is not asked in rounds.
    #[serde(default, skip_serializing_if = "ops::Not::not")]
    pub remembered: bool,
    /// How much of the change its reviewer was given at an earlier head, each part of it printed, where no push changed a file
    /// since: an approve in one call at this one says the same of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    gave: Option<Scope>,
    /// The parts of the change that its reviewer did not have printed yet, as the change lay beside it when it was read.
    #[serde(skip)]
    unread: BTreeSet<usize>,
    /// Whether a coworker opened the request, so that each finding says whether it goes out.
    #[serde(skip)]
    pub is_coworkers: bool,
    /// What the coworker who opened the request wrote to the reviewer's role, each with the answer that the reviewer writes: a team
    /// lead reads it before it goes out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    coworker: Vec<WordPut>,
    /// The review.
    review: Entries,
}

/// Words of a coworker that wait for an answer.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct WordPut {
    page: String,
    since: At,
    says: String,
    #[serde(default)]
    answer: String,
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
    /// Its answers to the coworker who opened the request.
    pub answers: Vec<WordAnswered>,
}

impl Filled {
    /// What `review` says, with the checks and the words on what was missed; each that is empty or wrong goes to `gaps`.
    fn of(
        gaps: &mut Gaps,
        (checks, met): (&[Box<RawValue>], &[Box<RawValue>]),
        critical: &Option<String>,
        review: &Entries,
    ) -> Option<Filled> {
        let decision = review.decision();
        let mut passed = Vec::new();
        for (at, raw) in checks.iter().enumerate() {
            let at = format!(".checks[{at}]");
            // A `changes` merges nothing.
            match gaps.one::<Check>(&at, raw) {
                Some(check) if check.passed == Some(true) => passed.push(check.check),
                Some(check)
                    if check.passed.is_none() && decision != Some(Decision::Changes) =>
                {
                    gaps.empty(&format!("{at}.passed"), "true or false");
                }
                _ => {}
            }
        }
        let met = met.iter().enumerate().filter_map(|(at, raw)| {
            let at = format!(".met[{at}]");
            let said: String = gaps.one(&at, raw)?;
            said.parse().map_err(|why| gaps.wrong(&at, why)).ok()
        });
        let met = met.collect();
        let settled = review.clone().settled();
        let settled = settled.map_err(|why| gaps.wrong("", why)).ok()?;
        let findings = settled.findings(gaps);
        findings.map(|findings| Filled {
            findings,
            checks: passed,
            critical: critical.clone(),
            met,
            answers: Vec::new(),
        })
    }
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
    /// It is the form of another request.
    #[error("the form {} is of {holds}, not of {asked}: move it away", path.display())]
    Another {
        /// The file.
        path: PathBuf,
        /// The request that it names.
        holds: PullRequestRef,
        /// The request that was asked for.
        asked: PullRequestRef,
    },
    /// What it should hold does not write.
    #[error("the form is not written: {0}")]
    Unwritten(#[source] serde_json::Error),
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
    /// Whether its reviewer named it, and no file asks for it.
    #[serde(default, skip_serializing_if = "ops::Not::not")]
    named: bool,
    /// Whether it passed, which its reviewer says.
    passed: Option<bool>,
}

/// The name of a check, whatever else its entry says.
#[derive(Deserialize)]
struct CheckName {
    check: String,
}

impl Check {
    /// `blank`, the checks of which nobody said anything, each as `said` of the same head has it, and those that its reviewer
    /// named besides.
    fn kept(blank: Vec<Box<RawValue>>, said: &[Box<RawValue>]) -> Vec<Box<RawValue>> {
        let name = |raw: &RawValue| raw.says::<CheckName>().map(|one| one.check);
        let named = said.iter().filter(|raw| {
            let own = raw.says::<Check>().is_some_and(|one| one.named);
            own && !blank.iter().any(|blank| name(blank) == name(raw))
        });
        let named: Vec<Box<RawValue>> = named.cloned().collect();
        let kept = blank.into_iter().map(|blank| {
            let same = said.iter().find(|raw| name(raw) == name(&blank));
            same.cloned().unwrap_or(blank)
        });
        kept.chain(named).collect()
    }

    /// `blank`, the checks at another head than that of `said`, and those that its reviewer named there: each is asked again.
    fn again(
        blank: Vec<Box<RawValue>>,
        mut said: Vec<Box<RawValue>>,
    ) -> Result<Vec<Box<RawValue>>, serde_json::Error> {
        edited(&mut said, |_, check: &mut Check| {
            check.passed.take().is_some()
        })?;
        said.retain(|raw| {
            let check: Option<Check> = raw.says();
            check.is_some_and(|check| check.named)
        });
        Ok(Check::kept(blank, &said))
    }
}

/// A form in a file of its own.
pub trait Form: Serialize + DeserializeOwned {
    /// The request that it is of.
    fn request(&self) -> &PullRequestRef;

    /// The one of `request` at `path`; refused where it names another one.
    fn of(path: &Path, request: &PullRequestRef) -> Result<Self, FormError> {
        let mut form = Self::read(path)?;
        match form.request() == request {
            true => {
                form.takes_beside(path).map_err(|source| FormError::Io {
                    path: path.to_owned(),
                    source,
                })?;
                Ok(form)
            }
            false => Err(FormError::Another {
                path: path.to_owned(),
                holds: form.request().clone(),
                asked: request.clone(),
            }),
        }
    }

    /// Takes in what lies beside it, at `path`, and tells of it; most forms have nothing there.
    fn takes_beside(&mut self, _path: &Path) -> io::Result<()> {
        Ok(())
    }

    /// The one at `path`.
    fn read(path: &Path) -> Result<Self, FormError> {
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
    fn write(&self, path: &Path) -> Result<(), FormError> {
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
}

impl Form for ReviewForm {
    fn request(&self) -> &PullRequestRef {
        &self.request
    }

    /// Which parts of the change were not printed yet.
    fn takes_beside(&mut self, path: &Path) -> io::Result<()> {
        self.unread = Reading::unprinted(&ReviewForm::text(path))?;
        Ok(())
    }
}

impl ReviewForm {
    /// Where the member whose work folder is `folder` has the form of its review of `request`; its file names the `position`,
    /// where that review is one of several.
    pub fn path(
        folder: &Path,
        request: &PullRequestRef,
        position: Option<&str>,
    ) -> PathBuf {
        let repo = request.repo.as_str().replace('/', "-");
        let position = position.map(|position| format!("-{position}"));
        let position = position.unwrap_or_default();
        folder
            .join(Home::FORMS)
            .join(format!("{repo}-{}{position}.json", request.number))
    }

    /// The folder beside the form at `path` in which the change lies as its reviewer reads it.
    pub fn text(path: &Path) -> PathBuf {
        path.with_extension("")
    }

    /// This form, which nobody filled in and which asks `to_answer`, with what `old` holds and still stands after `moved`;
    /// none where both are of one head. The decision, what was read and the checks are asked again at another head.
    pub fn keeping(
        self,
        old: ReviewForm,
        to_answer: &ToAnswer,
        moved: Option<&Moved>,
    ) -> Result<ReviewForm, FormError> {
        let gave = match moved {
            // Where a file changed, or a part was not printed, nobody read the change as it is now.
            Some(moved) if moved.is_none() && old.unread.is_empty() => {
                old.review.read.says().or(old.gave)
            }
            Some(_) => None,
            None => old.gave,
        };
        let review = self.review.keeping(old.review, to_answer, moved);
        let mut review = review.map_err(FormError::Unwritten)?;
        // What the author answered since stands behind what was asked before.
        edited(&mut review.answers, |place, one: &mut JudgedAnswer| {
            one.number = place;
            true
        })
        .map_err(FormError::Unwritten)?;
        let checks = match moved {
            Some(_) => {
                Check::again(self.checks, old.checks).map_err(FormError::Unwritten)?
            }
            None => Check::kept(self.checks, &old.checks),
        };
        // At another head the change is read from the first round on.
        let rounds = match moved {
            Some(_) => self.rounds,
            None => self.rounds.map(|begun| old.rounds.unwrap_or(begun)),
        };
        let mut coworker = self.coworker;
        for one in &mut coworker {
            let same = |had: &&WordPut| (&had.page, had.since) == (&one.page, one.since);
            if let Some(had) = old.coworker.iter().find(same) {
                one.answer.clone_from(&had.answer);
            }
        }
        Ok(ReviewForm {
            coworker,
            rounds,
            gave,
            checks,
            clone: old.clone.or(self.clone),
            critical: old.critical,
            met: old.met,
            met_after: old.met_after,
            words: old.words,
            remembered: moved.is_none() && old.remembered,
            review,
            ..self
        })
    }

    /// The decision, once its reviewer wrote one.
    pub fn decision(&self) -> Option<Decision> {
        self.review.decision()
    }

    /// Its reviewer is given `scope` of the change.
    pub fn gives(&mut self, scope: Scope) -> Result<(), FormError> {
        self.review.read = to_raw_value(&scope).map_err(FormError::Unwritten)?;
        Ok(())
    }

    /// Whether it says how much of the change its reviewer was given.
    pub fn is_given(&self) -> bool {
        self.review.read.says::<Scope>().is_some()
    }

    /// The place of each finding whose file `moved` changed, with its number.
    pub fn moved(&self, moved: &Moved) -> Vec<(usize, String)> {
        let findings = (1..).zip(&self.review.findings);
        let places = findings.filter_map(|(number, raw)| {
            let found: FoundAt = raw.says()?;
            Some((number, found.place))
        });
        places.filter(|(_, place)| moved.touches(place)).collect()
    }

    /// What its reviewer filled in; refused naming every gap.
    pub fn filled(&self) -> Result<Filled, WrongFields> {
        let mut gaps = Gaps::default();
        let filled = Filled::of(
            &mut gaps,
            (&self.checks, &self.met),
            &self.critical,
            &self.review,
        );
        for part in &self.unread {
            gaps.wrong(
                ".unread",
                format_args!(
                    "part {part} of the change is not read: `co pr take {} --part {part}`",
                    self.request
                ),
            );
        }
        if self.review.components.is_empty() && self.decision() == Some(Decision::Approve)
        {
            gaps.no_component();
        }
        if self
            .words
            .as_deref()
            .is_some_and(|words| !words.trim().is_empty())
        {
            gaps.wrong(
                ".words",
                "put what still holds of it into the fields, then take it out",
            );
        }
        for (at, one) in self.coworker.iter().enumerate() {
            if one.answer.trim().is_empty() {
                gaps.empty(
                    &format!(".coworker[{at}].answer"),
                    "the answer to these words of the request's author, as they will read it",
                );
            }
        }
        let answers = self.coworker.iter().map(|one| WordAnswered {
            url: self.request.clone(),
            page: one.page.clone(),
            since: one.since,
            text: one.answer.clone(),
        });
        let filled = filled.map(|filled| Filled {
            answers: answers.collect(),
            ..filled
        });
        gaps.none_in(filled)
    }

    /// Puts to the reviewer in `role` what the coworker who opened the request wrote to that role, where people `spoke` there and
    /// `task` links it: each of their words that nobody of the role answered yet.
    pub fn puts_words(&mut self, task: &Task, role: &RoleKey, spoken: &[Spoken]) {
        let request = &self.request;
        let owed = task.owed(request, spoken).into_iter();
        let words = owed.filter_map(|one| {
            let is_open = task.word_answer(request, &one.item).is_none();
            let is_of_role = one.role.as_ref() == Some(role);
            match one.about {
                owed::About::Word(word) if is_open && is_of_role => Some(WordPut {
                    page: word.note.url.clone(),
                    since: word.note.since(),
                    says: word.note.text,
                    answer: String::new(),
                }),
                _ => None,
            }
        });
        self.coworker = words.collect();
        self.is_coworkers = true;
    }
}

/// What is put to a reviewer by its number: a trace of the change or the other side of a bond, and in its words.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Asks {
    pub(crate) number: usize,
    pub(crate) asks: String,
    /// The number it had at the head of the form that its reviewer began, where neither of its sides changed since.
    #[serde(skip)]
    pub(crate) before: Option<usize>,
}

impl Asks {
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
    /// Whether each review answers it at its own head.
    pub(crate) each_review: bool,
}

/// An answer of the author that waits for the reviewer's word.
#[derive(Clone, Debug)]
pub(crate) struct ToJudge {
    pub(crate) set: SetName,
    /// The number of its place.
    pub(crate) place: usize,
    pub(crate) question: QuestionName,
    /// The place, the question and the answer, in words.
    pub(crate) asks: String,
}

/// What a reviewer has yet to answer about a change.
#[derive(Debug, Default)]
pub struct ToAnswer {
    /// The questions of its role.
    pub(crate) own: Vec<OwnPut>,
    /// The traces of the change.
    pub(crate) traces: Vec<Asks>,
    /// The other sides of its bonds.
    pub(crate) bonds: Vec<Asks>,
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

/// The judgement of an answer of the author: `co` writes neither of the last two.
#[derive(Deserialize, Serialize)]
struct JudgedAnswer {
    /// Its place in the form from 1, by which a call names it; 0 in a form of an earlier version.
    #[serde(default)]
    number: usize,
    set: SetName,
    place: usize,
    question: QuestionName,
    asks: String,
    held: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    finding: Option<usize>,
}

/// The judgement of an earlier finding as `co` writes it.
#[derive(Deserialize, Serialize)]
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
            let says = found.map(|found| Asks::words(&found.place, &found.text));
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

/// The judgement of another member's verdict.
#[derive(Deserialize, Serialize)]
struct JudgedLift {
    by: String,
    given: At,
    prior: Vec<Box<RawValue>>,
}

/// Where a finding stands, whatever else it says.
#[derive(Deserialize)]
struct FoundAt {
    #[serde(rename = "where")]
    place: String,
}

/// An answer to a question of the role, by what is filled in of it.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct OwnAnswer {
    question: QuestionName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asks: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    only: Option<Decision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shown: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cannot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    finding: Option<usize>,
}

impl OwnAnswer {
    fn is_blank(&self) -> bool {
        let empty = |text: &Option<String>| text.as_deref().is_none_or(str::is_empty);
        empty(&self.shown) && empty(&self.cannot)
    }

    /// Whether it names a file that `moved` changed.
    fn is_moved(&self, moved: &Moved) -> bool {
        let mut texts = [&self.shown, &self.cannot].into_iter().flatten();
        texts.any(|text| moved.touches(text))
    }
}

/// What an entry answers, by the fields that `co` writes: the others are its writer's.
#[derive(Deserialize)]
struct Asked {
    set: Option<SetName>,
    place: Option<usize>,
    question: Option<QuestionName>,
    trace: Option<Places>,
    bond: Option<Places>,
    asks: Option<String>,
}

impl Asked {
    /// Whether it answers what `put`, an entry of `co`, asks. One that lacks the words is known by its numbers.
    fn covers(&self, put: &Asked) -> bool {
        let numbers = |own: &Option<Places>, put: &Option<Places>| match (own, put) {
            (Some(own), Some(put)) => put.each().iter().all(|n| own.each().contains(n)),
            (None, None) => true,
            _ => false,
        };
        (self.asks.is_none() || self.asks == put.asks)
            && (&self.set, self.place, &self.question)
                == (&put.set, put.place, &put.question)
            && numbers(&self.trace, &put.trace)
            && numbers(&self.bond, &put.bond)
    }

    /// The entries of `old`, a form of the same head, as their writer left them, but for those whose question is not asked
    /// any more; then those of `blank` that none of them answers. One that does not read stays, and is named as a gap.
    fn kept(blank: Vec<Box<RawValue>>, old: Vec<Box<RawValue>>) -> Vec<Box<RawValue>> {
        let put: Vec<Asked> = blank.iter().filter_map(|raw| raw.says()).collect();
        let mut kept = old;
        kept.retain(|raw| {
            let said: Option<Asked> = raw.says();
            said.is_none_or(|said| put.iter().any(|put| said.covers(put)))
        });
        let said: Vec<Asked> = kept.iter().filter_map(|raw| raw.says()).collect();
        let lacks = |raw: &RawValue| {
            let put: Option<Asked> = raw.says();
            put.is_none_or(|put| !said.iter().any(|said| said.covers(&put)))
        };
        kept.extend(blank.into_iter().filter(|raw| lacks(raw)));
        kept
    }
}

/// What a reviewer says of traces or of the other sides of bonds, with all that such an entry may hold.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SaidOf {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trace: Option<Places>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bond: Option<Places>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asks: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shown: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cannot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    compared: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    finding: Option<usize>,
}

impl SaidOf {
    /// Whether nobody answered it.
    fn is_blank(&self) -> bool {
        let texts = [&self.shown, &self.cannot, &self.compared];
        texts.into_iter().flatten().all(String::is_empty)
    }

    /// Whether it says something, and names no file that `moved` changed.
    fn stands(&self, moved: &Moved) -> bool {
        let texts = [&self.shown, &self.cannot, &self.compared];
        let mut texts = texts.into_iter().flatten().filter(|text| !text.is_empty());
        let Some(first) = texts.next() else {
            return false;
        };
        !moved.touches(first) && !texts.any(|text| moved.touches(text))
    }

    /// Whether it speaks of `put` by the number that this had before.
    fn is_of(&self, put: &Asks) -> bool {
        let mut numbers = [&self.trace, &self.bond].into_iter().flatten();
        let named = |before| numbers.any(|places| places.each().contains(&before));
        put.before.is_some_and(named)
            && self.asks.as_ref().is_none_or(|asks| *asks == put.asks)
    }

    /// The same of `put` alone, by the number that this has now.
    fn about(&self, put: &Asks) -> SaidOf {
        let now =
            |places: &Option<Places>| places.as_ref().map(|_| Places::One(put.number));
        SaidOf {
            trace: now(&self.trace),
            bond: now(&self.bond),
            asks: Some(put.asks.clone()),
            ..self.clone()
        }
    }

    /// `blank`, an entry for each of `put` in its order, each as `old` answers it where neither of its sides changed with
    /// `moved`.
    fn kept(
        put: &[Asks],
        blank: Vec<Box<RawValue>>,
        old: &[Box<RawValue>],
        moved: &Moved,
    ) -> Result<Vec<Box<RawValue>>, serde_json::Error> {
        let said = old.iter().filter_map(|raw| raw.says::<SaidOf>());
        let said: Vec<SaidOf> = said.filter(|said| said.stands(moved)).collect();
        let kept = blank.into_iter().zip(put).map(|(blank, put)| {
            let same = said.iter().find(|said| said.is_of(put));
            match same.filter(|_| !moved.touches(&put.asks)) {
                Some(same) => to_raw_value(&same.about(put)),
                None => Ok(blank),
            }
        });
        kept.collect()
    }
}

/// The finding that an entry is about, by who raised it where the entry says so, and whether it says more than `co` wrote.
#[derive(Deserialize)]
struct About {
    by: Option<String>,
    given: At,
    finding: usize,
    commit: Option<Box<RawValue>>,
    stays: Option<Box<RawValue>>,
}

impl About {
    /// Whether its author wrote something there: `co` leaves the fields empty.
    fn is_said(&self) -> bool {
        let mut said = [&self.commit, &self.stays].into_iter().flatten();
        said.any(|raw| raw.says::<String>().is_none_or(|text| !text.is_empty()))
    }

    fn is(&self, other: &About) -> bool {
        (&self.by, self.given, self.finding) == (&other.by, other.given, other.finding)
    }

    /// `blank`, the author's answers to findings, each as `old` has it where its author wrote one there: a push takes
    /// neither the commit that mends a finding nor the reason why it stays.
    fn kept(blank: Vec<Box<RawValue>>, old: &[Box<RawValue>]) -> Vec<Box<RawValue>> {
        let kept = blank.into_iter().map(|blank| {
            let Some(asks) = blank.says::<About>() else {
                return blank;
            };
            let same = old.iter().find(|raw| {
                let said: Option<About> = raw.says();
                said.is_some_and(|said| said.is(&asks) && said.is_said())
            });
            same.cloned().unwrap_or(blank)
        });
        kept.collect()
    }
}

/// A component as its reviewer wrote it.
#[derive(Deserialize, Serialize)]
struct Shows {
    name: String,
    held: bool,
    why: String,
    shown: Vec<String>,
}

/// What a push changed between the head of a form and the head now.
#[derive(Debug)]
pub enum Moved {
    /// These files, by each name that they had.
    Files(BTreeSet<String>),
    /// Nobody tells, so it may be each file.
    Unknown,
}

impl Moved {
    /// Whether it is known to have changed no file.
    fn is_none(&self) -> bool {
        matches!(self, Moved::Files(files) if files.is_empty())
    }

    /// Whether it changed a file that `text` names.
    fn touches(&self, text: &str) -> bool {
        match self {
            Moved::Files(files) => {
                files.iter().any(|file| Place(text).names(file).is_some())
            }
            Moved::Unknown => true,
        }
    }
}

/// What `co` knows of a review before its reviewer read the change.
pub(crate) struct Known<'k> {
    pub(crate) to_answer: &'k ToAnswer,
    /// The author's answers that it judges.
    pub(crate) to_judge: &'k [ToJudge],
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
        Ok(ReviewForm {
            request: request.clone(),
            task,
            head: head.clone(),
            position: position.map(str::to_owned),
            draft: false,
            words: None,
            coworker: Vec::new(),
            clone,
            checks: self.checks()?,
            critical: None,
            met: Vec::new(),
            met_after: None,
            rounds: None,
            remembered: false,
            gave: None,
            unread: BTreeSet::new(),
            is_coworkers: false,
            review: self.review()?,
        })
    }

    /// The checks, of which nobody said yet whether they passed.
    fn checks(&self) -> Result<Vec<Box<RawValue>>, serde_json::Error> {
        raw(self.checks.iter().map(|(check, files)| Check {
            check: (*check).to_owned(),
            files: files.iter().map(|file| (*file).to_owned()).collect(),
            named: false,
            passed: None,
        }))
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
        let answers = (1..).zip(self.to_judge).map(|(number, one)| JudgedAnswer {
            number,
            set: one.set.clone(),
            place: one.place,
            question: one.question.clone(),
            asks: one.asks.clone(),
            held: None,
            finding: None,
        });
        let lifts = self.theirs.iter().map(|one| {
            Ok(JudgedLift {
                by: one.by.clone(),
                given: one.left.at,
                prior: raw(BlankPrior::of(&one.left).into_iter())?,
            })
        });
        let lifts = lifts.collect::<Result<Vec<_>, serde_json::Error>>()?;
        let back = (!self.back.is_empty()).then(|| to_raw_value(self.back));
        Ok(Entries {
            prior: raw(self.own.iter().flat_map(BlankPrior::of))?,
            lifts: raw(lifts.into_iter())?,
            answers: raw(answers)?,
            own: raw(own)?,
            traces: raw(traces)?,
            bonds: raw(bonds)?,
            back: back.transpose()?,
            ..Entries::of(None)?
        })
    }
}

/// Writes each entry of `raw` anew that `edit` changes, which gets its place from 1 too, and says how many it did. One that
/// does not read stays as it is.
fn edited<T: DeserializeOwned + Serialize>(
    raw: &mut [Box<RawValue>],
    mut edit: impl FnMut(usize, &mut T) -> bool,
) -> Result<usize, serde_json::Error> {
    let mut changed = 0;
    for (place, raw) in (1..).zip(raw) {
        let Some(mut entry) = raw.says::<T>() else {
            continue;
        };
        if edit(place, &mut entry) {
            *raw = to_raw_value(&entry)?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// `entries` as a file holds them.
fn raw(
    entries: impl Iterator<Item = impl Serialize>,
) -> Result<Vec<Box<RawValue>>, serde_json::Error> {
    entries.map(|entry| to_raw_value(&entry)).collect()
}

impl Entries {
    /// Those of a review that says `decision` alone, or nothing yet.
    fn of(decision: Option<Decision>) -> Result<Entries, serde_json::Error> {
        Ok(Entries {
            decision: match decision {
                Some(decision) => to_raw_value(&decision)?,
                None => to_raw_value("")?,
            },
            read: to_raw_value("")?,
            findings: Vec::new(),
            components: Vec::new(),
            prior: Vec::new(),
            lifts: Vec::new(),
            answered: Vec::new(),
            answers: Vec::new(),
            own: Vec::new(),
            traces: Vec::new(),
            bonds: Vec::new(),
            back: None,
        })
    }

    /// The decision, once its reviewer wrote one.
    fn decision(&self) -> Option<Decision> {
        self.decision.says()
    }

    /// Without the blank entries that its decision and what it read ask for no answer to: on a `changes`, the questions that
    /// wait for an approve; in a review of what changed since, the verdicts of others.
    fn settled(mut self) -> Result<Entries, serde_json::Error> {
        // A reason beside the empty `shown` that `co` wrote is the whole answer.
        let reasoned = |shown: &mut Option<String>, cannot: &Option<String>| {
            let is_beside = shown.as_deref() == Some("")
                && cannot.as_deref().is_some_and(|why| !why.is_empty());
            if is_beside {
                *shown = None;
            }
            is_beside
        };
        edited(&mut self.own, |_, own: &mut OwnAnswer| {
            reasoned(&mut own.shown, &own.cannot)
        })?;
        edited(&mut self.traces, |_, said: &mut SaidOf| {
            reasoned(&mut said.shown, &said.cannot)
        })?;
        let decision = self.decision();
        let read: Option<Scope> = self.read.says();
        if decision == Some(Decision::Changes) {
            self.own.retain(|raw| {
                let entry: Option<OwnAnswer> = raw.says();
                !entry.is_some_and(|entry| {
                    entry.only == Some(Decision::Approve) && entry.is_blank()
                })
            });
            self.answers.retain(|raw| {
                let entry: Option<JudgedAnswer> = raw.says();
                !entry.is_some_and(|one| one.held.is_none() && one.finding.is_none())
            });
        }
        if read == Some(Scope::Since) {
            self.lifts.retain(|raw| {
                let lift: Option<JudgedLift> = raw.says();
                !lift.is_some_and(|lift| {
                    let mut asked = lift.prior.iter().map(|raw| raw.says::<BlankPrior>());
                    asked.all(|one| one.is_some_and(|one| one.fixed.is_none()))
                })
            });
        }
        Ok(self)
    }

    /// These, which nobody filled in, with what `old` holds and stands after `moved`; none where both are of one head, at
    /// which all stands whose question is still asked. At another one the answer about a trace or the other side of a bond
    /// goes with it to its new number, where neither of its sides changed.
    fn keeping(
        self,
        old: Entries,
        to_answer: &ToAnswer,
        moved: Option<&Moved>,
    ) -> Result<Entries, serde_json::Error> {
        let Some(moved) = moved else {
            return self.again(old);
        };
        let stands = |question: &QuestionName| {
            let mut own = to_answer.own.iter();
            own.any(|put| put.question == *question && !put.each_review)
        };
        let own = self.own.into_iter().map(|blank| {
            let asks = blank.says().map(|one: OwnAnswer| one.question);
            let Some(question) = asks.filter(stands) else {
                return blank;
            };
            let mut old = old.own.iter();
            let said = old.find(|raw| {
                let one: Option<OwnAnswer> = raw.says();
                one.is_some_and(|one| {
                    one.question == question && !one.is_blank() && !one.is_moved(moved)
                })
            });
            said.cloned().unwrap_or(blank)
        });
        let judged: Vec<JudgedAnswer> =
            old.answers.iter().filter_map(|raw| raw.says()).collect();
        let answers = self.answers.iter().filter_map(|raw| {
            let blank: JudgedAnswer = raw.says()?;
            let said = judged.iter().find(|one| {
                (&one.set, &one.question, &one.asks)
                    == (&blank.set, &blank.question, &blank.asks)
            });
            let said = said.filter(|_| !moved.touches(&blank.asks));
            Some(JudgedAnswer {
                held: said.and_then(|said| said.held),
                finding: said.and_then(|said| said.finding),
                ..blank
            })
        });
        let answers = raw(answers)?;
        let lifted: Vec<JudgedLift> =
            old.lifts.iter().filter_map(|raw| raw.says()).collect();
        let lifts = self.lifts.iter().filter_map(|raw| {
            let blank: JudgedLift = raw.says()?;
            let said = lifted
                .iter()
                .find(|one| (&one.by, one.given) == (&blank.by, blank.given));
            Some(JudgedLift {
                prior: match said {
                    Some(said) => BlankPrior::kept(blank.prior, &said.prior, Some(moved)),
                    None => blank.prior,
                },
                ..blank
            })
        });
        let lifts = raw(lifts)?;
        let components =
            old.components
                .into_iter()
                .map(|said| match said.says::<Shows>() {
                    Some(shows) if shows.shown.iter().any(|line| moved.touches(line)) => {
                        to_raw_value(&Shows {
                            shown: Vec::new(),
                            ..shows
                        })
                    }
                    _ => Ok(said),
                });
        Ok(Entries {
            findings: old.findings,
            components: components.collect::<Result<_, _>>()?,
            prior: BlankPrior::kept(self.prior, &old.prior, Some(moved)),
            lifts,
            answered: About::kept(self.answered, &old.answered),
            answers,
            own: own.collect(),
            traces: SaidOf::kept(&to_answer.traces, self.traces, &old.traces, moved)?,
            bonds: SaidOf::kept(&to_answer.bonds, self.bonds, &old.bonds, moved)?,
            back: old.back.or(self.back),
            decision: self.decision,
            read: self.read,
        })
    }

    /// These, which nobody filled in, with all that `old` of the same head holds and is still asked.
    fn again(self, old: Entries) -> Result<Entries, serde_json::Error> {
        // None is put where the callers can't be followed now, and what was answered of them stands.
        let numbered = |blank: Vec<_>, old: Vec<_>| match blank.is_empty() {
            true => old,
            false => Asked::kept(blank, old),
        };
        let lifts = self.lifts.into_iter().map(|raw| {
            let Some(blank) = raw.says::<JudgedLift>() else {
                return Ok(raw);
            };
            let mut lifted = old.lifts.iter().filter_map(|raw| raw.says::<JudgedLift>());
            let said =
                lifted.find(|one| (&one.by, one.given) == (&blank.by, blank.given));
            match said {
                Some(said) => to_raw_value(&JudgedLift {
                    prior: BlankPrior::kept(blank.prior, &said.prior, None),
                    ..said
                }),
                None => Ok(raw),
            }
        });
        Ok(Entries {
            decision: old.decision,
            read: old.read,
            findings: old.findings,
            components: old.components,
            prior: BlankPrior::kept(self.prior, &old.prior, None),
            lifts: lifts.collect::<Result<_, _>>()?,
            answered: About::kept(self.answered, &old.answered),
            answers: Asked::kept(self.answers, old.answers),
            own: Asked::kept(self.own, old.own),
            traces: numbered(self.traces, old.traces),
            bonds: numbered(self.bonds, old.bonds),
            back: old.back.or(self.back),
        })
    }
}

impl BlankPrior {
    /// `blank`, the judgements of earlier findings that nobody filled in, each as `said` has it: all of them at the same
    /// head, and after `moved` those that say it is mended and name no file that changed. A mend often stands in another
    /// file than its finding, so one that was not mended is asked again.
    fn kept(
        blank: Vec<Box<RawValue>>,
        said: &[Box<RawValue>],
        moved: Option<&Moved>,
    ) -> Vec<Box<RawValue>> {
        let kept = blank.into_iter().map(|blank| {
            let Some(asks) = blank.says::<BlankPrior>() else {
                return blank;
            };
            let same = said.iter().find(|raw| {
                let one: Option<BlankPrior> = raw.says();
                let one = one
                    .filter(|one| (one.finding, one.given) == (asks.finding, asks.given));
                one.is_some_and(|one| match moved {
                    Some(moved) => one.fixed == Some(true) && !moved.touches(&asks.says),
                    None => true,
                })
            });
            same.cloned().unwrap_or(blank)
        });
        kept.collect()
    }
}

/// An entry of a form that is not read yet.
trait Entry {
    /// What it says, where it reads as that.
    fn says<T: DeserializeOwned>(&self) -> Option<T>;
}

impl Entry for RawValue {
    fn says<T: DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_str(self.get()).ok()
    }
}

/// Reads entries, and gathers what is wrong with them.
#[derive(Debug)]
pub(crate) struct Gaps {
    of: &'static str,
    wrong: Vec<WrongField>,
}

impl Default for Gaps {
    fn default() -> Gaps {
        Gaps::of(FINDINGS)
    }
}

impl Gaps {
    /// None yet, of the document that its writer knows as `of`.
    fn of(of: &'static str) -> Gaps {
        Gaps {
            of,
            wrong: Vec::new(),
        }
    }

    /// Those of `more` after these.
    fn join(&mut self, more: Gaps) {
        self.wrong.extend(more.wrong);
    }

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
                self.wrong.push(WrongField::under((self.of, at), error));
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
        self.each(name, raw, Gaps::one)
    }

    /// Those of the entries `raw` of the list `name` that `read` takes, each at its place.
    pub(crate) fn each<T>(
        &mut self,
        name: &str,
        raw: &[Box<RawValue>],
        read: impl Fn(&mut Gaps, &str, &RawValue) -> Option<T>,
    ) -> Vec<T> {
        let entries = raw.iter().enumerate();
        entries
            .filter_map(|(at, raw)| read(self, &format!(".{name}[{at}]"), raw))
            .collect()
    }

    /// The review names no component.
    fn no_component(&mut self) {
        let wanted = format!("each component that the change can affect: {COMPONENT}");
        self.empty(".components", &wanted);
    }

    /// The field at `at` holds none of `wanted`.
    fn empty(&mut self, at: &str, wanted: &str) {
        self.wrong(at, format_args!("is empty: {wanted}"));
    }

    /// The entry at `at` is wrong, as `why` says.
    pub(crate) fn wrong(&mut self, at: &str, why: impl fmt::Display) {
        self.wrong.push(WrongField {
            of: self.of,
            at: at.to_owned(),
            source: serde_json::Error::custom(why),
        });
    }

    /// `whole`, where no entry is wrong.
    pub(crate) fn none_in<T>(self, whole: Option<T>) -> Result<T, WrongFields> {
        match whole.filter(|_| self.wrong.is_empty()) {
            Some(whole) => Ok(whole),
            None => Err(WrongFields(self.wrong)),
        }
    }
}

/// Reads the fields of one entry, each by itself, and gathers what is wrong with them.
pub(crate) struct Fields<'g> {
    gaps: &'g mut Gaps,
    /// The entry, from the document's root.
    at: &'g str,
    /// Those that it has to have and has not.
    lacks: Vec<&'static str>,
}

impl<'g> Fields<'g> {
    /// Those of the entry at `at`.
    pub(crate) fn of(gaps: &'g mut Gaps, at: &'g str) -> Fields<'g> {
        Fields {
            gaps,
            at,
            lacks: Vec::new(),
        }
    }

    /// The field `name`, which the entry has to have.
    pub(crate) fn one<T: DeserializeOwned>(
        &mut self,
        name: &'static str,
        raw: Option<&RawValue>,
    ) -> Option<T> {
        if raw.is_none() {
            self.lacks.push(name);
        }
        self.given(name, raw)
    }

    /// The field `name`, where the entry has it.
    pub(crate) fn given<T: DeserializeOwned>(
        &mut self,
        name: &str,
        raw: Option<&RawValue>,
    ) -> Option<T> {
        self.gaps.one(&format!("{}.{name}", self.at), raw?)
    }

    /// Those of the list `name` that read, none where the entry has no such list.
    pub(crate) fn list<T: DeserializeOwned>(
        &mut self,
        name: &str,
        raw: Option<&RawValue>,
    ) -> Vec<T> {
        let raw: Vec<Box<RawValue>> = self.given(name, raw).unwrap_or_default();
        let name = format!("{}.{name}", self.at.trim_start_matches('.'));
        self.gaps.list(&name, &raw)
    }

    /// Names the keys of the entry that are none of its fields, `unknown`, and what it lacks, once each field was read;
    /// `takes` is how one is written.
    pub(crate) fn end(self, unknown: &BTreeMap<String, IgnoredAny>, takes: &str) {
        let unknown: Vec<&str> = unknown.keys().map(String::as_str).collect();
        let named = [("unknown", unknown), ("missing", self.lacks)];
        let named: Vec<String> = named
            .into_iter()
            .filter(|(_, names)| !names.is_empty())
            .map(|(what, names)| format!("{what} field `{}`", names.join("`, `")))
            .collect();
        if !named.is_empty() {
            let named = named.join(", ");
            self.gaps.wrong(self.at, format_args!("{named} of {takes}"));
        }
    }
}
