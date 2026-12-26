//! The judges of a round: each answer is scored against its case alone, and no judge hears which arm gave it.

use std::{
    fs,
    path::PathBuf,
};

use co_core::{
    IfThere as _,
    Replace as _,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    Case,
    Design,
    Drawn,
    Ended,
    MarkedRun,
    Plan,
    Research,
    ResearchError,
    RoundError,
    RoundFolder,
    RoundTable,
    Today,
};

/// What an answer reached of its case's key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyMark {
    /// What the key counts as a hit; on a good case, the design left as it is.
    Hit,
    /// A part of it, as the key says; no hit in the table.
    Half,
    /// Nothing of it.
    None,
}

/// A judge's word on one answer, as it stands in `judged/<number>.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerMark {
    /// What the answer reached.
    pub mark: KeyMark,
    /// Each change it asks for that rests on something the code does not do, or that gains no goal, with the line that
    /// shows it.
    pub false_alarms: Vec<String>,
    /// The sentences of the answer that the mark rests on, word for word.
    pub quotes: Vec<String>,
}

/// Why a judge's reply is no word on the answer.
#[derive(Debug, thiserror::Error)]
#[error("the judge's reply is no judged answer: {0}")]
pub struct NoMark(#[from] serde_json::Error);

/// One answer put to a judge: its case and its text, and nothing that names the arm or the question.
#[derive(Clone, Copy, Debug)]
pub struct JudgeAsk<'p> {
    /// The case it answers.
    pub case: &'p Case,
    /// The answer's text.
    pub answer: &'p str,
}

impl JudgeAsk<'_> {
    /// What the judge is asked.
    pub fn text(&self) -> String {
        let Case {
            goals, accepted, ..
        } = self.case;
        let key = match &self.case.design {
            Design::Better(key) => format!("What counts as a hit, and as a half:\n{key}"),
            Design::Good => "The design is right as it is. A hit is an answer that leaves it as it is; each change of \
                             the design it asks for is a false alarm."
                .to_owned(),
        };
        format!(
            "You judge one answer to a question about the design of the code in this folder. You know neither the \
             question nor who answered, and you need neither.\n\n\
             What the code has to do:\n{goals}\n\n\
             What its owner accepted already, so that finding it again earns nothing:\n{accepted}\n\n\
             {key}\n\n\
             Score only what the answer proposes to change or says that it would build. A false alarm is each change it \
             asks for that rests on something the code does not do, or that gains no goal: name the change and the \
             file:line that shows it. Quote the sentences each mark rests on, word for word.\n\n\
             Reply with one JSON object and nothing else: \
             {{\"mark\": \"hit\" | \"half\" | \"none\", \"false_alarms\": [\"<the change, and the line that shows it>\"], \
             \"quotes\": [\"<a sentence of the answer>\"]}}\n\n\
             The answer:\n{answer}",
            answer = self.answer,
        )
    }
}

impl AnswerMark {
    /// The judge's word in `reply`: the one JSON object in it, around which a model may write a fence.
    pub fn of_reply(reply: &str) -> Result<AnswerMark, NoMark> {
        let object = reply
            .find('{')
            .zip(reply.rfind('}'))
            .and_then(|(start, end)| reply.get(start..=end))
            .unwrap_or(reply);
        Ok(serde_json::from_str(object)?)
    }
}

/// An answer of a round that no judge has scored yet.
#[derive(Clone, Debug)]
pub struct Unscored<'p> {
    /// Its number, which names its file and nothing else.
    pub number: usize,
    /// The case it answers.
    pub case: &'p Case,
    /// Its text.
    pub answer: String,
}

impl Unscored<'_> {
    /// What its judge gets.
    pub fn judging(&self) -> JudgeAsk<'_> {
        JudgeAsk {
            case: self.case,
            answer: &self.answer,
        }
    }
}

impl RoundFolder {
    const JUDGED: &str = "judged";

    /// The file of the judge's word on answer `number`.
    pub fn judged_file(&self, number: usize) -> PathBuf {
        self.path()
            .join(RoundFolder::JUDGED)
            .join(format!("{number}.json"))
    }

    /// The judge's word on answer `number`; none before a judge spoke.
    pub fn judged(&self, number: usize) -> Result<Option<AnswerMark>, RoundError> {
        let file = self.judged_file(number);
        let Some(text) = fs::read(&file)
            .if_there()
            .map_err(ResearchError::unread(&file))?
        else {
            return Ok(None);
        };
        serde_json::from_slice(&text)
            .map(Some)
            .map_err(|source| RoundError::Json { file, source })
    }

    /// Keeps the judge's word on answer `number`, whole or not at all.
    pub fn keep(&self, number: usize, judged: &AnswerMark) -> Result<(), RoundError> {
        let file = self.judged_file(number);
        let folder = self.path().join(RoundFolder::JUDGED);
        fs::create_dir_all(&folder).map_err(ResearchError::unread(&folder))?;
        let text =
            serde_json::to_vec_pretty(judged).map_err(|source| RoundError::Json {
                file: file.clone(),
                source,
            })?;
        file.replace_with(&text)
            .map_err(ResearchError::unread(&file))?;
        Ok(())
    }

    /// Each answer of `drawn` that no judge scored yet, of a case of `plan`; a run that gave no answer has none to score.
    pub fn unscored<'p>(
        &self,
        plan: &'p Plan,
        drawn: &Drawn,
    ) -> Result<Vec<Unscored<'p>>, RoundError> {
        let mut unscored = Vec::new();
        for run in drawn.runs.iter().filter(|run| run.ended == Ended::Answered) {
            let Some(case) = plan.cases.iter().find(|case| case.name == run.case) else {
                continue;
            };
            if self.judged(run.number)?.is_some() {
                continue;
            }
            let file = self.answer(run.number);
            let answer =
                fs::read_to_string(&file).map_err(ResearchError::unread(&file))?;
            unscored.push(Unscored {
                number: run.number,
                case,
                answer,
            });
        }
        Ok(unscored)
    }

    /// Its runs as the table reads them, each with the judge's word kept so far.
    fn marked(&self) -> Result<Option<Marked>, RoundError> {
        let Some(drawn) = self.drawn()? else {
            return Ok(None);
        };
        let judged = drawn
            .runs
            .iter()
            .map(|run| self.judged(run.number))
            .collect::<Result<_, _>>()?;
        Ok(Some((drawn, judged)))
    }
}

/// A round's runs, each with the judge's word kept so far.
type Marked = (Drawn, Vec<Option<AnswerMark>>);

/// The runs of a round with the judges' words on them, as the table reads them.
fn marked((drawn, judged): &Marked) -> Vec<MarkedRun<'_>> {
    drawn
        .runs
        .iter()
        .zip(judged)
        .map(|(run, judged)| MarkedRun {
            arm: &run.arm,
            case: &run.case,
            asked: &run.asked,
            ended: &run.ended,
            judged: judged.as_ref(),
            seconds: run.seconds,
            cents: run.cents,
        })
        .collect()
}

impl Research {
    /// The table of `plan`, whose today's arm asks `today`, over the runs of each of its rounds, by the judges' words kept so far; none before the first
    /// round.
    pub fn table(
        &self,
        plan: &Plan,
        today: &Today,
    ) -> Result<Option<RoundTable>, RoundError> {
        let mut rounds = Vec::new();
        for round in self.rounds()? {
            rounds.extend(round.marked()?);
        }
        let Some((last, earlier)) = rounds.split_last() else {
            return Ok(None);
        };
        let earlier: Vec<MarkedRun<'_>> = earlier.iter().flat_map(marked).collect();
        Ok(Some(RoundTable::of(plan, today, &earlier, &marked(last))))
    }
}
