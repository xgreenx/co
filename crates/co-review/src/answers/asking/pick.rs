//! Which of its role's questions a reviewer is asked, counted over the pull requests of one row of the plan, or over one
//! that is of no row: those that nobody was asked there come before those that somebody was. A question at a head that is not the newest counts as asked where
//! the reviewer gave its verdict there.

use co_store::task::Of;
use std::{
    collections::HashMap,
    fmt,
};

use co_core::{
    InScope,
    PullRequestRef,
    RoleKey,
    Sha,
    Verdict,
};
use co_store::task::Task;

use super::AskedAt;
use crate::{
    answers::{
        AnswerRow,
        OwnAnswered,
        RowBody,
    },
    outside::QuestionName,
    sets::{
        OfRole,
        RoleQuestion,
    },
};

/// The lines of a task that a pick for one review reads.
pub(crate) struct Past<'r> {
    /// Every line of the task, in the order they were written.
    pub(crate) rows: &'r [AnswerRow],
    /// The task, with its verdicts.
    pub(crate) task: &'r Task,
    pub(crate) role: &'r RoleKey,
    /// The review.
    pub(crate) at: AskedAt<'r>,
    pub(crate) session: &'r str,
}

/// The questions of one review.
#[derive(Debug, Default)]
pub(crate) struct Pick<'q> {
    pub(crate) questions: Vec<Picked<'q>>,
    /// No line holds that this reviewer is asked them here.
    pub(crate) new: bool,
}

/// A question that a review is asked.
#[derive(Clone, Debug)]
pub(crate) struct Picked<'q> {
    pub(crate) question: RoleQuestion<'q>,
    /// The finding it led to, where nobody was asked it since.
    pub(crate) led: Option<Led>,
}

/// A line that asks a reviewer in the role.
struct AskedLine<'r> {
    /// Its number among the task's.
    number: usize,
    row: &'r AnswerRow,
    names: &'r [QuestionName],
}

/// A finding that a question led to. A question that leads to one again at a later head comes back once more.
#[derive(Clone, Debug)]
pub(crate) struct Led {
    /// Who wrote it.
    by: String,
    /// Its first line.
    line: String,
    /// The head it was found at.
    sha: Sha,
}

impl fmt::Display for Led {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Led { by, line, sha } = self;
        write!(f, "by it {by} found {line:?} at {sha}: is it mended?")
    }
}

/// What the reviews before this one leave its pick to go by; the default is a first look, with none before it.
#[derive(Default)]
struct Before<'r> {
    /// The number of the last line that asked each question.
    asked: HashMap<&'r QuestionName, usize>,
    /// The questions that led to a finding and were not asked since.
    led: HashMap<&'r QuestionName, Led>,
    /// The scopes that the change was in when the role last looked.
    seen: &'r [InScope],
}

/// Where a question stands in the line, the first asked first; the file's order decides between equals.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Turn {
    /// Each review is asked it.
    Always,
    /// One of the role's first, in the first review of the row by the role.
    First,
    /// It led to a finding on this pull request at another head, and was not asked there since.
    Led,
    /// Nobody was asked it, and the change since the role last looked is in its scopes.
    Changed,
    /// Nobody was asked it.
    Unasked,
    /// Asked, last in the line of this number.
    Asked(usize),
    /// It does not fit the change: last in the line of this number, or never asked.
    Unfit(Option<usize>),
}

impl<'r> Past<'r> {
    /// The questions of `of_role` for this review: those it was asked before, else the ones whose turn it is, and the
    /// closing one.
    pub(crate) fn pick<'q>(&self, of_role: OfRole<'q>) -> Pick<'q> {
        if let Some((line, asked)) = self.asked_here() {
            let before = Past {
                rows: &self.rows[..line],
                ..*self
            };
            let led = before.led(&before.asked());
            let questions = of_role.all.iter().chain(&of_role.closing);
            let mut kept: Vec<(usize, Picked<'q>)> = questions
                .filter_map(|question| {
                    let place = asked.iter().position(|name| name == question.name)?;
                    Some((place, Picked::of(question, &led)))
                })
                .collect();
            kept.sort_by_key(|(place, _)| *place);
            if !kept.is_empty() {
                return Pick {
                    questions: kept.into_iter().map(|(_, picked)| picked).collect(),
                    new: false,
                };
            }
        }
        let lines = self.asked();
        let led = self.led(&lines);
        let seen = self.scopes_seen(&lines);
        let mut asked: HashMap<&QuestionName, usize> = HashMap::new();
        for line in &lines {
            asked.extend(line.names.iter().map(|name| (name, line.number)));
        }
        let questions = of_role.turns(&Before { asked, led, seen });
        Pick {
            new: !questions.is_empty(),
            questions,
        }
    }

    /// The questions this session was last asked in the role at this head, with their line's number.
    fn asked_here(&self) -> Option<(usize, &[QuestionName])> {
        let mut rows = self.rows.iter().enumerate().rev();
        rows.find_map(|(line, row)| match &row.body {
            RowBody::ReviewAsked { role, questions }
                if role == self.role
                    && row.session == self.session
                    && self.at_head(row) =>
            {
                Some((line, questions.as_slice()))
            }
            _ => None,
        })
    }

    /// Whether `row` is of this pull request at this head.
    fn at_head(&self, row: &AnswerRow) -> bool {
        row.url == *self.at.pr && row.sha == *self.at.sha
    }

    /// Whether the pull request `url` is this one or of a row of the plan that this one is of.
    fn counts(&self, url: &PullRequestRef) -> bool {
        let of_row = |row: &String| self.task.rows_of(url, Of::Any).contains(row);
        url == self.at.pr || self.task.rows_of(self.at.pr, Of::Any).iter().any(of_row)
    }

    /// The lines that ask a reviewer in the role about a pull request that counts: at the newest head of a pull request each, at any other where the
    /// reviewer gave its verdict.
    fn asked(&self) -> Vec<AskedLine<'r>> {
        let mut newest: HashMap<&PullRequestRef, &Sha> =
            self.rows.iter().map(|row| (&row.url, &row.sha)).collect();
        newest.insert(self.at.pr, self.at.sha);
        let rows = self.rows.iter().enumerate();
        let asked = rows.filter_map(|(number, row)| match &row.body {
            RowBody::ReviewAsked { role, questions }
                if role == self.role
                    && self.counts(&row.url)
                    && (newest.get(&row.url) == Some(&&row.sha)
                        || self.verdict(row).is_some()) =>
            {
                Some(AskedLine {
                    number,
                    row,
                    names: questions,
                })
            }
            _ => None,
        });
        asked.collect()
    }

    /// The verdict in the role that the session of `row` gave last at its head.
    fn verdict(&self, row: &AnswerRow) -> Option<(&str, &Verdict)> {
        let given = self.task.verdicts().rev().find(|given| {
            given.session == row.session
                && given.body.role == *self.role
                && given.body.sha.as_ref() == Some(&row.sha)
                && given.body.subject.of(self.task).link() == Some(&row.url)
        })?;
        Some((self.task.reviewer(given.session, given.body), given.body))
    }

    /// The questions that led to a finding on this pull request at another head and were not asked there since,
    /// by the lines `asked`.
    fn led(&self, asked: &[AskedLine<'_>]) -> HashMap<&'r QuestionName, Led> {
        let mut led = HashMap::new();
        for (number, row) in self.rows.iter().enumerate() {
            let RowBody::ReviewAnswered { role, answers } = &row.body else {
                continue;
            };
            if role != self.role || row.url != *self.at.pr || self.at_head(row) {
                continue;
            }
            for answer in answers {
                let since = asked.iter().any(|later| {
                    later.number > number
                        && later.row.url == row.url
                        && later.row.sha != row.sha
                        && later.names.contains(&answer.question)
                });
                if let Some(found) = self.finding(row, answer).filter(|_| !since) {
                    led.insert(&answer.question, found);
                }
            }
        }
        led
    }

    /// The finding that `answer`, of the line `row`, led to.
    fn finding(&self, row: &AnswerRow, answer: &OwnAnswered) -> Option<Led> {
        let (by, verdict) = self.verdict(row)?;
        let found = verdict.findings.get(answer.finding?.checked_sub(1)?)?;
        Some(Led {
            by: by.to_owned(),
            line: found.text.lines().next().unwrap_or_default().to_owned(),
            sha: row.sha.clone(),
        })
    }

    /// The scopes this pull request was in at the last other head that a line of `asked` is of; none where there is
    /// none.
    fn scopes_seen(&self, asked: &[AskedLine<'_>]) -> &'r [InScope] {
        let mut rows = asked.iter().rev().map(|line| line.row);
        let Some(last) = rows.find(|row| row.url == *self.at.pr && !self.at_head(row))
        else {
            return &[];
        };
        let at_last = self
            .rows
            .iter()
            .filter(|row| row.url == last.url && row.sha == last.sha);
        at_last
            .filter_map(|row| match &row.body {
                RowBody::Asked(asked) => asked.scopes.as_deref(),
                _ => None,
            })
            .next_back()
            .unwrap_or_default()
    }
}

impl<'q> OfRole<'q> {
    /// The questions of a review that nobody in the role gave before.
    pub(crate) fn first_look(&self) -> Vec<Picked<'q>> {
        self.turns(&Before::default())
    }

    /// The questions whose turn it is after the reviews `before`, and the closing one.
    fn turns(&self, before: &Before<'_>) -> Vec<Picked<'q>> {
        let changed = |scope: &&InScope| {
            !before
                .seen
                .iter()
                .any(|seen| seen.scope == scope.scope && seen.lines == scope.lines)
        };
        // Questions that the settings hold no longer make no later review of the role's first.
        let later = self
            .all
            .iter()
            .any(|question| before.asked.contains_key(question.name));
        let first = if later { 0 } else { self.first };
        let mut fitting = 0;
        let mut turns: Vec<(Turn, &RoleQuestion<'q>)> = Vec::new();
        for question in &self.all {
            let always = question.fits && question.each_review;
            fitting += usize::from(question.fits && !always);
            let turn = if always {
                Turn::Always
            } else if before.led.contains_key(question.name) {
                Turn::Led
            } else if !question.fits {
                if !self.filled {
                    continue;
                }
                Turn::Unfit(before.asked.get(question.name).copied())
            } else if fitting <= first {
                Turn::First
            } else if let Some(line) = before.asked.get(question.name) {
                Turn::Asked(*line)
            } else if question.scopes.iter().any(changed) {
                Turn::Changed
            } else {
                Turn::Unasked
            };
            turns.push((turn, question));
        }
        turns.sort_by_key(|(turn, _)| *turn);
        let picked = turns
            .into_iter()
            .map(|(_, question)| question)
            .take(self.places);
        picked
            .chain(&self.closing)
            .map(|question| Picked::of(question, &before.led))
            .collect()
    }
}

impl<'q> Picked<'q> {
    fn of(question: &RoleQuestion<'q>, led: &HashMap<&QuestionName, Led>) -> Picked<'q> {
        Picked {
            question: question.clone(),
            led: led.get(question.name).cloned(),
        }
    }
}
