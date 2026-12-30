//! The list both sides write: the author's answers to `co pr link --answers`, and the reviewer's judgements in the
//! findings of `co verdict`.
//!
//! ```json
//! {"answers": [{"set": "calls", "place": [1, 2], "question": "silent", "shown": "crates/x/src/net.rs:88",
//!               "mended": "<commit>"},
//!              {"set": "calls", "place": 1, "question": "refusing", "cannot": "the caller sends nothing"}]}
//! {"answers": [{"set": "calls", "place": 1, "question": "silent", "held": true},
//!              {"set": "calls", "place": 1, "question": "refusing", "finding": 2}]}
//! ```
//!
//! `shown` takes a reason in words too, where no line fits: it says the same as in `cannot`. Places alone are no reason:
//! one line goes into each entry.
//!
//! An entry of the set `bonds` holds `compared` instead: what of the other side its author compared. One of the set
//! `points` holds `shown` where the owner's point is built as he asked, `"changed": {"proposed": "…", "why": "…"}`, or
//! `"in": {"row": "…", "why": "…"}` where another row builds it.
//!
//! An entry with several places speaks of each. `mended` names the commit an answer led to.
//!
//! A reviewer's own answers to the questions of its role stand beside them, with the number of the finding one led to:
//!
//! ```json
//! {"own": [{"question": "gap", "shown": "crates/x/src/net.rs:88", "finding": 1},
//!          {"question": "blank", "cannot": "the change reads no guard"}]}
//! ```
//!
//! So do its answers about the traces of the change, by the numbers they were put with:
//!
//! ```json
//! {"traces": [{"trace": 1, "shown": "crates/x/src/cmd.rs:40", "finding": 1}, {"trace": [2, 3], "cannot": "it hands down its table"}]}
//! ```
//!
//! And what it compared of the other sides of the change's bonds:
//!
//! ```json
//! {"bonds": [{"bond": 1, "compared": "the fields of both", "finding": 1}]}
//! ```
//!
//! An author names in `stricter` the functions that refuse more than before or answer otherwise, beside its answers.

use std::{
    fmt,
    slice,
    str::FromStr,
};

use co_core::{
    Elsewhere,
    Instead,
    PointAnswer,
    PullRequestRef,
    Refusal,
    Sha,
};
use co_github::GitHub;
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
    de::IgnoredAny,
};
use thiserror::Error;

use super::{
    Judgement,
    SetName,
};
use crate::{
    company::CompanyError,
    findings::Line,
    outside::QuestionName,
};

/// Why a file of answers does not read.
#[derive(Debug, Error)]
#[error("{0}")]
pub struct GivenAnswersError(#[from] serde_path_to_error::Error<serde_json::Error>);

/// The author's file.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GivenAnswers {
    #[serde(default, deserialize_with = "Entry::list")]
    pub(crate) answers: Vec<Given>,
    /// The changed functions whose rule got stricter or whose answer is another one; none where the file is silent.
    #[serde(default)]
    pub(crate) stricter: Option<Vec<Line>>,
}

impl FromStr for GivenAnswers {
    type Err = GivenAnswersError;

    fn from_str(text: &str) -> Result<GivenAnswers, GivenAnswersError> {
        let mut json = serde_json::Deserializer::from_str(text);
        Ok(serde_path_to_error::deserialize(&mut json)?)
    }
}

/// An entry of the list: one answer or judgement for each place it names.
#[derive(Deserialize)]
#[serde(try_from = "Fields")]
pub(crate) struct Entry(Vec<Given>);

impl Entry {
    /// What the entries of a list say, place by place.
    pub(crate) fn list<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Vec<Given>, D::Error> {
        let entries = Vec::<Entry>::deserialize(from)?;
        Ok(entries.into_iter().flat_map(Entry::given).collect())
    }

    /// What it says, place by place.
    pub(crate) fn given(self) -> Vec<Given> {
        let Entry(given) = self;
        given
    }
}

/// What is said of one question: by its set, the number of its place and its name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Given {
    pub(crate) set: SetName,
    pub(crate) place: usize,
    pub(crate) question: QuestionName,
    pub(crate) says: Says,
    /// The commit an answer led to.
    pub(crate) mended: Option<Named>,
}

/// A commit of a pull request as a member names it: its full name, or how that begins.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(try_from = "String")]
pub(crate) struct Named(String);

impl Named {
    /// The fewest digits that name a commit, as git shortens one.
    const FEWEST: usize = 7;

    /// The commit. A short name is looked up among those of `pr` alone: an outsider can make a commit elsewhere whose
    /// name begins as it likes.
    pub(crate) fn of(
        &self,
        github: &impl GitHub,
        pr: &PullRequestRef,
    ) -> Result<Sha, CompanyError> {
        let Named(name) = self;
        if let Ok(commit) = name.parse() {
            return Ok(commit);
        }
        let commits = github.pr_commits(pr)?;
        let mut begin = commits
            .into_iter()
            .filter(|commit| commit.as_str().starts_with(name));
        match (begin.next(), begin.next()) {
            (Some(commit), None) => Ok(commit),
            (None, _) => Err(Refusal::new(format!(
                "mended: no commit of {pr} begins with {name}"
            ))
            .into()),
            (Some(_), Some(_)) => Err(Refusal::new(format!(
                "mended: several commits of {pr} begin with {name}"
            ))
            .into()),
        }
    }
}

impl TryFrom<String> for Named {
    type Error = String;

    fn try_from(name: String) -> Result<Named, String> {
        let digits = name.bytes().all(|byte| byte.is_ascii_hexdigit());
        if !digits || !(Named::FEWEST..=40).contains(&name.len()) {
            return Err(format!(
                "mended names no commit: {} to 40 hex digits",
                Named::FEWEST
            ));
        }
        Ok(Named(name.to_ascii_lowercase()))
    }
}

/// What an entry says: an author's grounds, or a reviewer's judgement.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Says {
    Answer(GivenGrounds),
    Judgement(Judgement),
}

/// An answer's grounds as they are written.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GivenGrounds {
    /// `file:line` at the head.
    Shown {
        /// The file.
        file: String,
        /// The line's number, from 1.
        line: usize,
    },
    /// Why the question can't arise.
    Cannot(Line),
    /// Of a point of the owner: changed, or left to another row.
    Point(PointAnswer),
}

/// A reviewer's answer to a question of its role.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(try_from = "OwnFields")]
pub struct Own {
    pub(crate) question: QuestionName,
    pub(crate) grounds: GivenGrounds,
    /// The number of the review's finding it led to.
    pub(crate) finding: Option<usize>,
}

/// Its fields as JSON holds them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnFields {
    question: QuestionName,
    /// The question's words, for who reads the file.
    #[serde(default, rename = "asks")]
    _asks: IgnoredAny,
    /// The decision that alone waits for the answer.
    #[serde(default, rename = "only")]
    _only: IgnoredAny,
    shown: Option<Line>,
    cannot: Option<Line>,
    finding: Option<usize>,
}

impl TryFrom<OwnFields> for Own {
    type Error = String;

    fn try_from(fields: OwnFields) -> Result<Own, String> {
        let grounds = GivenGrounds::either(fields.shown, fields.cannot);
        Ok(Own {
            question: fields.question,
            grounds: grounds.ok_or("an own answer holds one of shown and cannot")??,
            finding: fields.finding,
        })
    }
}

/// A reviewer's answer about traces of the change, by their numbers.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(try_from = "TraceFields")]
pub struct GivenTrace {
    pub(crate) traces: Vec<usize>,
    /// The words of the trace, where the entry holds them.
    pub(crate) asks: Option<String>,
    pub(crate) grounds: GivenGrounds,
    /// The number of the review's finding it led to.
    pub(crate) finding: Option<usize>,
}

/// Its fields as JSON holds them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TraceFields {
    trace: Places,
    asks: Option<String>,
    shown: Option<Line>,
    cannot: Option<Line>,
    finding: Option<usize>,
}

impl TryFrom<TraceFields> for GivenTrace {
    type Error = String;

    fn try_from(fields: TraceFields) -> Result<GivenTrace, String> {
        let grounds = GivenGrounds::either(fields.shown, fields.cannot);
        Ok(GivenTrace {
            traces: fields.trace.all()?,
            asks: fields.asks,
            grounds: grounds
                .ok_or("an answer about a trace holds one of shown and cannot")??,
            finding: fields.finding,
        })
    }
}

/// What a reviewer compared of other sides of the change's bonds, by their numbers.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(try_from = "BondFields")]
pub struct GivenBond {
    pub(crate) bonds: Vec<usize>,
    /// The words of the other side, where the entry holds them.
    pub(crate) asks: Option<String>,
    pub(crate) compared: Line,
    /// The number of the review's finding it led to.
    pub(crate) finding: Option<usize>,
}

/// Its fields as JSON holds them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BondFields {
    bond: Places,
    asks: Option<String>,
    compared: Line,
    finding: Option<usize>,
}

impl TryFrom<BondFields> for GivenBond {
    type Error = String;

    fn try_from(fields: BondFields) -> Result<GivenBond, String> {
        Ok(GivenBond {
            bonds: fields.bond.all()?,
            asks: fields.asks,
            compared: fields.compared,
            finding: fields.finding,
        })
    }
}

/// Why an entry about a point of the owner is refused that gives a reason alone.
pub(crate) const UNBUILT: &str = "an entry of `points` answers with shown, one `file:line`, where it is built as asked, changed with \
                       proposed and why, or in with row and why; not with cannot, nor with a reason alone";

impl GivenGrounds {
    /// The words that join places or stand before the number of a line, and give no reason.
    const BESIDE_PLACES: [&str; 5] = ["and", "or", "&", "line", "lines"];

    const BRACKETS: [char; 6] = ['(', ')', '[', ']', '{', '}'];

    /// Those that `text`, the field `shown` of an entry, gives: a line, or a reason of several words. One word that is no
    /// `file:line` is a line written wrong, and so are several words that hold places alone.
    fn shown(text: Line) -> Result<GivenGrounds, String> {
        let said = text.as_str();
        if let Some(place) = GivenGrounds::place(said) {
            return Ok(place);
        }
        if said.split_whitespace().nth(1).is_none() {
            return Err(format!(
                "shown is one `file:line`, or a reason in words where no line fits, not {said:?}"
            ));
        }
        if GivenGrounds::names_places_alone(said) {
            return Err(format!(
                "shown is one `file:line` without a space, or a reason in words where no line fits, not {said:?}: one line \
                 goes into each entry"
            ));
        }
        Ok(GivenGrounds::Cannot(text))
    }

    /// The line that `text` names, where it is one `file:line` and nothing else.
    fn place(text: &str) -> Option<GivenGrounds> {
        let (file, line) = text.rsplit_once(':')?;
        let line = line.parse().ok().filter(|line| *line > 0)?;
        let is_path = !file.is_empty() && !file.contains(char::is_whitespace);
        is_path.then(|| GivenGrounds::Shown {
            file: file.to_owned(),
            line,
        })
    }

    /// Whether each word of `text` is a `file:line`, a path, a number, a range of them or one of
    /// [`GivenGrounds::BESIDE_PLACES`], also in brackets or where a space stands beside a colon. A bracket inside a word
    /// belongs to its path, as in `app/(marketing)/page.tsx`.
    fn names_places_alone(text: &str) -> bool {
        let is_bracket = |letter: char| GivenGrounds::BRACKETS.contains(&letter);
        let is_edge = |letter: char| letter.is_whitespace() || is_bracket(letter);
        let parts: Vec<&str> = text
            .split(':')
            .map(|part| part.trim_matches(is_edge))
            .collect();
        let joined = parts.join(":");
        let mut words =
            joined.split(|letter: char| letter.is_whitespace() || ",;".contains(letter));
        words.all(|word| {
            let word = word
                .trim_start_matches(is_bracket)
                .trim_end_matches(|letter| is_bracket(letter) || letter == '.');
            GivenGrounds::place(word).is_some()
                || word.contains(['/', '.'])
                || word
                    .chars()
                    .all(|letter| letter.is_ascii_digit() || letter == '-')
                || GivenGrounds::BESIDE_PLACES
                    .iter()
                    .any(|beside| word.eq_ignore_ascii_case(beside))
        })
    }

    /// Those of an entry with one of the two fields; none for both or neither.
    fn either(
        shown: Option<Line>,
        cannot: Option<Line>,
    ) -> Option<Result<GivenGrounds, String>> {
        match (shown, cannot) {
            (Some(shown), None) => Some(GivenGrounds::shown(shown)),
            (None, Some(why)) => Some(Ok(GivenGrounds::Cannot(why))),
            _ => None,
        }
    }
}

/// An entry's fields as JSON holds them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    /// Its number in the form, for who names it in a call.
    #[serde(default, rename = "number")]
    _number: IgnoredAny,
    set: SetName,
    place: Places,
    /// The place, the question and its answer, for who reads the file.
    #[serde(default, rename = "asks")]
    _asks: IgnoredAny,
    question: QuestionName,
    shown: Option<Line>,
    cannot: Option<Line>,
    compared: Option<Line>,
    changed: Option<Instead>,
    #[serde(rename = "in")]
    elsewhere: Option<Elsewhere>,
    held: Option<bool>,
    finding: Option<usize>,
    mended: Option<Named>,
}

/// The places of an entry, by their numbers.
#[derive(Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub(crate) enum Places {
    One(usize),
    Several(Vec<usize>),
}

impl Places {
    /// Their numbers, as they are written.
    pub(crate) fn each(&self) -> &[usize] {
        match self {
            Places::One(place) => slice::from_ref(place),
            Places::Several(places) => places,
        }
    }

    /// Their numbers, one at least.
    fn all(self) -> Result<Vec<usize>, String> {
        match self {
            Places::One(place) => Ok(vec![place]),
            Places::Several(places) if places.is_empty() => {
                Err("an entry names a place".to_owned())
            }
            Places::Several(places) => Ok(places),
        }
    }
}

impl TryFrom<Fields> for Entry {
    type Error = String;

    fn try_from(fields: Fields) -> Result<Entry, String> {
        if (fields.set == SetName::bonds()) != fields.compared.is_some() {
            return Err(
                "an entry of `bonds` holds `compared`, what you compared in words, and no other does"
                    .to_owned(),
            );
        }
        let points = fields.set == SetName::points();
        let point = match (fields.changed, fields.elsewhere) {
            (None, None) => None,
            _ if !points => {
                return Err("only an entry of `points` holds changed or in".to_owned());
            }
            (Some(changed), None) => Some(PointAnswer::Changed(changed).said()?),
            (None, Some(elsewhere)) => Some(PointAnswer::In(elsewhere).said()?),
            (Some(_), Some(_)) => {
                return Err("an entry holds one of changed and in".to_owned());
            }
        };
        if points && fields.cannot.is_some() {
            return Err(UNBUILT.to_owned());
        }
        let words = fields.cannot.or(fields.compared);
        let says = match (fields.shown, words, point, fields.held, fields.finding) {
            (Some(shown), None, None, None, None) => match GivenGrounds::shown(shown)? {
                GivenGrounds::Cannot(_) if points => return Err(UNBUILT.to_owned()),
                grounds => Says::Answer(grounds),
            },
            (None, Some(why), None, None, None) => {
                Says::Answer(GivenGrounds::Cannot(why))
            }
            (None, None, Some(point), None, None) => {
                Says::Answer(GivenGrounds::Point(point))
            }
            (None, None, None, Some(true), None) => Says::Judgement(Judgement::Held),
            (None, None, None, None | Some(false), Some(finding)) => {
                Says::Judgement(Judgement::Finding(finding))
            }
            _ => {
                return Err(
                    "an entry holds one of shown, cannot, changed, in, held (true) and finding (the number of your \
                     finding)"
                        .to_owned(),
                );
            }
        };
        if fields.mended.is_some() && matches!(says, Says::Judgement(_)) {
            return Err("mended goes with an answer, not with a judgement".to_owned());
        }
        let places = fields.place.all()?;
        let of = |place| Given {
            set: fields.set.clone(),
            place,
            question: fields.question.clone(),
            says: says.clone(),
            mended: fields.mended.clone(),
        };
        Ok(Entry(places.into_iter().map(of).collect()))
    }
}

impl GivenGrounds {
    /// What they say of a point of the owner: built as asked where a line shows it; none for words alone.
    pub(crate) fn point(&self) -> Option<PointAnswer> {
        match self {
            GivenGrounds::Shown { .. } => Some(PointAnswer::Asked),
            GivenGrounds::Point(answer) => Some(answer.clone()),
            GivenGrounds::Cannot(_) => None,
        }
    }
}

impl fmt::Display for Given {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "place {}, {} of {}", self.place, self.question, self.set)
    }
}
