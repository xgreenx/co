//! The author's answer to each finding of its change, which its own review gives in `answered`: the commit that mends it,
//! with the test that shows it where there is one, or why it stays.

use std::fmt;

use co_core::{
    Answer,
    Answered,
    At,
    ChangeName,
    Refusal,
    Sha,
};
use co_store::task::{
    OpenFinding,
    Task,
};
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
    de::Error as _,
};
use thiserror::Error;

use crate::{
    change::Checkout,
    findings::Line,
};

/// An answer as the file writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerFile {
    by: Line,
    given: At,
    finding: usize,
    #[serde(default, deserialize_with = "Unfilled::or")]
    commit: Option<Sha>,
    #[serde(default, deserialize_with = "Unfilled::or")]
    test: Option<Line>,
    #[serde(default, deserialize_with = "Unfilled::or")]
    stays: Option<Line>,
}

/// A field that `co` wrote empty and its author left so.
struct Unfilled;

impl Unfilled {
    /// The field's value; none where it is empty.
    fn or<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
    where
        D: Deserializer<'de>,
        T: TryFrom<String, Error: fmt::Display>,
    {
        let text = Option::<String>::deserialize(deserializer)?;
        let text = text.filter(|text| !text.is_empty());
        text.map(T::try_from).transpose().map_err(D::Error::custom)
    }
}

/// Why an answer cannot be taken.
#[derive(Debug, Error)]
pub(crate) enum AnswerError {
    /// It names neither a commit nor a reason, or both.
    #[error(
        "the answer to finding {0} names the `commit` that mends it, with a `test` where one shows it, or `stays`, why it \
         stays as it is"
    )]
    Grounds(usize),
    /// Its test is a line of a file.
    #[error(
        "the answer to finding {0} gives in `test` the name of a test, as `a_page_is_read_once`, not the place {1:?}"
    )]
    Placed(usize, String),
}

/// The author's answer to a finding, which it names by who raised it, when, and its number there.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "AnswerFile")]
pub(crate) struct GivenAnswer {
    by: Line,
    given: At,
    finding: usize,
    answer: Answer,
}

impl TryFrom<AnswerFile> for GivenAnswer {
    type Error = AnswerError;

    fn try_from(file: AnswerFile) -> Result<GivenAnswer, AnswerError> {
        let AnswerFile {
            by,
            given,
            finding,
            commit,
            test,
            stays,
        } = file;
        if let Some(place) = test.as_ref().map(Line::as_str).filter(|test| {
            test.rsplit_once(':')
                .is_some_and(|(_, line)| line.parse::<usize>().is_ok())
        }) {
            return Err(AnswerError::Placed(finding, place.to_owned()));
        }
        let answer = match (commit, test, stays) {
            (Some(commit), test, None) => Answer::Mended {
                commit,
                test: test.map(|test| test.to_string()),
            },
            (None, None, Some(why)) => Answer::Stays(why.to_string()),
            _ => return Err(AnswerError::Grounds(finding)),
        };
        Ok(GivenAnswer {
            by,
            given,
            finding,
            answer,
        })
    }
}

impl GivenAnswer {
    /// The answer as the thread shows it.
    pub(crate) fn told(&self) -> String {
        format!(
            "- {} of {} at {}: {}",
            self.finding, self.by, self.given, self.answer
        )
    }

    /// Whether it means `one`.
    fn names(&self, task: &Task, one: &OpenFinding<'_>) -> bool {
        task.reviewer(&one.raised.by, one.verdict) == self.by.as_str()
            && one.raised.at == self.given
            && one.raised.finding == self.finding
    }
}

/// An answer as the author writes it into its file, with the last one that it gave; each field is empty where it gave none.
#[derive(Serialize)]
pub(crate) struct ToAnswer<'t> {
    by: &'t str,
    given: At,
    finding: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    commit: Option<&'t str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    test: Option<&'t str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stays: Option<&'t str>,
}

impl<'t> ToAnswer<'t> {
    /// The answer to `one`, a finding on `change`.
    pub(crate) fn of(
        task: &'t Task,
        change: &ChangeName,
        one: &'t OpenFinding<'_>,
    ) -> ToAnswer<'t> {
        let (commit, test, stays) = match task.last_answer_to(change, one) {
            Some(Answer::Mended { commit, test }) => {
                (Some(commit.as_str()), test.as_deref(), None)
            }
            Some(Answer::Stays(why)) => (None, None, Some(why.as_str())),
            None => (Some(""), Some(""), Some("")),
        };
        ToAnswer {
            by: task.reviewer(&one.raised.by, one.verdict),
            given: one.raised.at,
            finding: one.raised.finding,
            commit,
            test,
            stays,
        }
    }

    /// It as JSON on one line.
    pub(crate) fn line(&self) -> Result<String, Refusal> {
        serde_json::to_string(self).map_err(Refusal::of)
    }
}

/// The author's own review of a change at a commit.
pub(crate) struct Answering<'a> {
    pub(crate) task: &'a Task,
    pub(crate) change: &'a ChangeName,
    /// The commit that it judges.
    pub(crate) head: &'a Sha,
    /// The clone that holds the commits; none where the author stands in none.
    pub(crate) clone: Option<&'a Checkout>,
}

impl Answering<'_> {
    /// Each of `given` with the finding that it means, as the event keeps it.
    pub(crate) fn kept(&self, given: &[GivenAnswer]) -> Result<Vec<Answered>, Refusal> {
        let author = self.task.self_reviewer(self.change);
        let mut open = self.task.kept_findings(self.change);
        open.retain(|one| !one.voice().is_authors(author));
        let mut kept: Vec<Answered> = Vec::new();
        for answer in given {
            let Some(one) = open.iter().find(|one| answer.names(self.task, one)) else {
                return Err(Refusal::new(format!(
                    "finding {} of {} at {} is not open on {}: {}",
                    answer.finding,
                    answer.by,
                    answer.given,
                    self.change,
                    self.listed(&open)
                )));
            };
            if kept.iter().any(|before| before.raised == one.raised) {
                return Err(Refusal::new(format!(
                    "finding {} of {} at {} is answered twice",
                    answer.finding, answer.by, answer.given
                )));
            }
            if let Answer::Mended { commit, test } = &answer.answer {
                self.mends(one, commit, test.as_deref())?;
            }
            kept.push(Answered {
                raised: one.raised.clone(),
                answer: answer.answer.clone(),
            });
        }
        Ok(kept)
    }

    /// Refused where `commit` is not in the change, or the finding was raised with it, or no file holds `test`.
    fn mends(
        &self,
        one: &OpenFinding<'_>,
        commit: &Sha,
        test: Option<&str>,
    ) -> Result<(), Refusal> {
        let number = one.raised.finding;
        let Some(clone) = self.clone else {
            return Err(Refusal::new(format!(
                "the commit that mends finding {number} is looked up in a clone that holds it: --clone <path>"
            )));
        };
        let head = self.head.as_str();
        if !clone.ancestor(commit.as_str(), head).map_err(Refusal::of)? {
            return Err(Refusal::new(format!(
                "finding {number} is mended in {commit}, which {head} does not hold: name the commit as it is there"
            )));
        }
        // A clone may lack the commit that was judged, once a branch began anew: its commits are none of this one's then.
        if let Some(judged) = &one.verdict.sha
            && clone
                .ancestor(commit.as_str(), judged.as_str())
                .unwrap_or(false)
        {
            return Err(Refusal::new(format!(
                "finding {number} was raised at {judged}, which holds {commit} already: name the commit that mends it"
            )));
        }
        match test {
            Some(test) if !clone.has_word(head, test).map_err(Refusal::of)? => {
                Err(Refusal::new(format!(
                    "no file of {head} holds the test `{test}` that finding {number} is answered with"
                )))
            }
            _ => Ok(()),
        }
    }

    /// Refused where the author approves and leaves a finding of a medium or high severity without an answer in `now`.
    pub(crate) fn whole(&self, now: &[Answered]) -> Result<(), Refusal> {
        let mut open = self.task.faults_to_answer(self.change);
        open.retain(|one| now.iter().all(|said| said.raised != one.raised));
        if open.is_empty() {
            return Ok(());
        }
        let lines = open
            .iter()
            .map(|one| ToAnswer::of(self.task, self.change, one).line());
        let lines: Vec<String> = lines.collect::<Result<_, _>>()?;
        Err(Refusal::new(format!(
            "your own review answers each finding of the others of a medium or high severity, and these have no answer: {}. Write \
             under `answered`, each with the full id of the `commit` that mends it, and a `test` where one shows it, or with \
             `stays`, why it is left as it is: [{}]",
            self.listed(&open),
            lines.join(", ")
        )))
    }

    /// `open` as a refusal lists them.
    fn listed(&self, open: &[OpenFinding<'_>]) -> String {
        let each = open.iter().map(|one| {
            format!(
                "{} of {} at {} ({}, {})",
                one.raised.finding,
                self.task.reviewer(&one.raised.by, one.verdict),
                one.raised.at,
                one.severity,
                one.tags.place
            )
        });
        match open {
            [] => "none is".to_owned(),
            _ => each.collect::<Vec<_>>().join("; "),
        }
    }
}
