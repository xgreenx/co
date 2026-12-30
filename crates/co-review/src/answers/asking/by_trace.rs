//! The traces of a change put to its reviewers, and what a verdict answers about them.

use std::fmt;

use co_core::VerdictAct;
use co_github::GitHub;
use co_store::store::Store;
use indexmap::IndexMap;

use super::{
    AskedAt,
    HeadTexts,
    reviewing::{
        Asker,
        Numbered,
        Open,
        Part,
    },
};
use crate::{
    answers::{
        AddAnswers as _,
        AnswerLog,
        RowBody,
        traces::{
            Trace,
            TraceAnswered,
            Traced,
        },
        ways::Lacks,
    },
    company::{
        Company,
        CompanyError,
    },
    form::Asks,
    sets::Questions,
    verdict::Judgment,
};

/// How the answers are written.
const HOW: &str = r#"Answer each trace by its number in the findings file of your verdict: the line that shows it, or why it can't go wrong:
"traces": [{"trace": 1, "shown": "<file>:<line>", "finding": 1}, {"trace": [2, 3], "cannot": "<why>"}]"#;

/// The traces that a reviewer has still to answer about.
pub(crate) struct Traces<'q> {
    traced: Traced,
    /// The numbers of those it answered.
    answered: Vec<usize>,
    /// The question of each.
    text: &'q str,
}

impl Traces<'_> {
    /// Those without an answer, each with its number.
    fn open(&self) -> impl Iterator<Item = (usize, &Trace)> {
        let all = (1..).zip(&self.traced.traces);
        all.filter(|(number, _)| !self.answered.contains(number))
    }

    /// Those without an answer, as its form asks them.
    pub(crate) fn puts(&self) -> Vec<Asks> {
        let puts = self.open().map(|(number, trace)| Asks {
            number,
            asks: trace.words(self.text),
            before: None,
        });
        puts.collect()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.open().next().is_none()
    }

    /// Why no trace was put, where one may be missing; empty otherwise.
    pub(crate) fn untold(&self) -> String {
        match self.traced.traces.is_empty() {
            true => self.lacks(),
            false => String::new(),
        }
    }

    /// Why a trace may be missing, among those put too; empty where none is.
    pub(crate) fn lacks(&self) -> String {
        Lacks(&self.traced.lacks).to_string()
    }
}

impl fmt::Display for Traces<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (number, trace) in self.open() {
            writeln!(f, "{number}. {trace}   {}", trace.asked(self.text))?;
        }
        if self.traced.past > 0 {
            writeln!(
                f,
                "{} more traces are not put to you: `co callers traces --all` in a clone at this head prints all.",
                self.traced.past
            )?;
        }
        for wide in &self.traced.wide {
            writeln!(
                f,
                "`{}` leads to {} entry points, and its traces are not among these.",
                wide.name, wide.entries
            )?;
        }
        Lacks(&self.traced.lacks).fmt(f)?;
        writeln!(f, "{HOW}")
    }
}

impl Company<'_, Store> {
    /// The traces of the change at `texts` that this session has to answer about as `asker`: those put to it at this head,
    /// else its pick of them, recorded. None where nobody is asked about traces, and where the change can't be followed.
    pub(crate) fn put_traces<'q, G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        questions: &'q Questions,
        asker: &Asker,
    ) -> Result<Option<Traces<'q>>, CompanyError> {
        let Some(asked) = questions.traces() else {
            return Ok(None);
        };
        let at = texts.at;
        let log = AnswerLog::of(self.store, at.task_id, at.pr)?;
        if log.traced(&self.session.id, at.sha).is_none() {
            let Some(reaches) = texts.reaches(questions) else {
                return Ok(None);
            };
            let all = Traced::all(reaches, log.stricter().unwrap_or_default());
            let starts = all.starts(reaches);
            texts.fetch(starts.iter().map(|start| start.file.as_str()))?;
            let all = all.marked(&starts, |file| texts.read.get(file)?.as_deref());
            // It is picked in the write that records it, so two reviewers at one moment do not get the same.
            self.store.write(|write| {
                let log = AnswerLog::of(&*write, at.task_id, at.pr)?;
                let put = RowBody::TracesPut {
                    role: asker.role.clone(),
                    traced: all.clone().pick(
                        &log.0,
                        self.answerer(asker.act),
                        at.sha,
                        asked.most,
                    ),
                };
                write.add_answers(at.task_id, &[self.row(at, put)], "traces-put")
            })?;
        }
        let log = AnswerLog::of(self.store, at.task_id, at.pr)?;
        Ok(log.traced(&self.session.id, at.sha).map(|traced| Traces {
            answered: self.answered_traces(&log, at, (traced, asker.act)),
            traced: traced.clone(),
            text: &asked.question.text,
        }))
    }

    /// The numbers of those of `traced` that this session answered by `act` at the head of `at`.
    fn answered_traces(
        &self,
        log: &AnswerLog,
        at: AskedAt<'_>,
        (traced, act): (&Traced, Option<VerdictAct>),
    ) -> Vec<usize> {
        let here: Vec<_> = log
            .0
            .iter()
            .filter(|row| row.sha == *at.sha)
            .cloned()
            .collect();
        let answers = TraceAnswered::of(&here, self.answerer(act));
        let numbered = (1..).zip(&traced.traces);
        numbered
            .filter(|(_, trace)| answers.contains_key(&trace.id))
            .map(|(number, _)| number)
            .collect()
    }

    /// The answers of the verdict `asked` about the traces that were put to its reviewer.
    pub(crate) fn weighed_traces<G: GitHub>(
        &self,
        texts: &mut HeadTexts<'_, G>,
        asked: &Judgment<'_>,
        questions: &Questions,
        asker: &Asker,
    ) -> Result<Part, CompanyError> {
        let (at, mut part) = (texts.at, Part::default());
        let given = asked.typed.map_or(&[][..], |typed| typed.traces());
        let log = AnswerLog::of(self.store, at.task_id, at.pr)?;
        let (Some(settings), Some(traced)) =
            (questions.traces(), log.traced(&self.session.id, at.sha))
        else {
            if !given.is_empty() {
                part.said = "no trace was put to you at this head, so no answer about one is recorded\n".to_owned();
            }
            return Ok(part);
        };
        let mut answers: IndexMap<usize, TraceAnswered> = IndexMap::new();
        for given in given {
            for number in &given.traces {
                let named = Numbered {
                    what: "trace",
                    number: *number,
                    finding: given.finding,
                };
                let answer = named.among(&traced.traces, asked).and_then(|trace| {
                    let now = trace.words(&settings.question.text);
                    named.still(given.asks.as_deref(), &now)?;
                    let grounds = texts.grounds(&named, &given.grounds)?;
                    self.clean(&grounds.to_string())?;
                    Ok(TraceAnswered {
                        trace: trace.id.clone(),
                        grounds,
                        finding: given.finding,
                    })
                });
                part.takes(&mut answers, *number, answer);
            }
        }
        let mut answered = self.answered_traces(&log, at, (traced, asker.act));
        answered.extend(answers.keys());
        // A verdict given anew with the same file repeats its answers.
        let before = TraceAnswered::of(&log.0, self.answerer(asker.act));
        let answers: Vec<TraceAnswered> = answers
            .into_values()
            .filter(|answer| before.get(&answer.trace) != Some(&answer))
            .collect();
        if !answers.is_empty() {
            let role = asker.role.clone();
            let answered = RowBody::TracesAnswered { role, answers };
            part.rows.push(self.answer_row(at, asker, answered));
        }
        let put = Traces {
            answered,
            traced: traced.alone(),
            text: &settings.question.text,
        };
        part.open = (!put.is_empty()).then(|| Open {
            what: format!("{} trace(s) of the change", put.open().count()),
            list: put.to_string(),
        });
        Ok(part)
    }
}
