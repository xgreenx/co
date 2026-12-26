//! What a round leaves behind: each answer under a number that says nothing of its arm, and one file that tells whose
//! each was, for after the scores.

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    IfThere as _,
    Refuses,
    Replace as _,
};
use co_staff::agent::AgentError;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    Name,
    Research,
    ResearchError,
};

/// Why a round did not run, or does not read.
#[derive(Debug, Error)]
pub enum RoundError {
    /// A file or folder of the research did not read, or was not written.
    #[error(transparent)]
    Research(#[from] ResearchError),
    /// A file of the round holds something else.
    #[error("{}: {source}", file.display())]
    Json {
        /// The file.
        file: PathBuf,
        /// Why.
        source: serde_json::Error,
    },
    /// Today's arm has a role that is asked nothing today.
    #[error(
        "the settings ask the role {0} nothing about the code of a case, so its arm can't ask what co asks today"
    )]
    Unasked(String),
    /// An arm has a role without a card.
    #[error("the role {0} has no card")]
    Cardless(String),
    /// An agent can't be given the code of a case.
    #[error(transparent)]
    Agent(#[from] AgentError),
}

impl Refuses for RoundError {}

impl RoundError {
    /// `file` holds something else.
    fn json(file: &Path) -> impl FnOnce(serde_json::Error) -> RoundError {
        let file = file.to_owned();
        |source| RoundError::Json { file, source }
    }
}

/// How the run of an agent ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ended {
    /// It answered its last step.
    Answered,
    /// It gave no answer.
    Failed(String),
    /// Its time was over.
    Late,
    /// Its money was spent.
    Over,
    /// Nobody let it end: it stands so from its start until it does.
    Killed,
}

impl Ended {
    /// Whether it says something of what was asked: one that claude failed or that was killed says nothing.
    pub fn tells(&self) -> bool {
        match self {
            Ended::Answered | Ended::Late | Ended::Over => true,
            Ended::Failed(_) | Ended::Killed => false,
        }
    }
}

/// One agent's run on one case.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// Its number, drawn at random, which names the file of its answer.
    pub number: usize,
    /// The arm that asked it.
    pub arm: Name,
    /// The case it was asked about.
    pub case: Name,
    /// The hash of what it was asked: today's questions are another text once the company changes them.
    pub asked: String,
    /// Which of the arm's runs on the case it was, from 1.
    pub run: usize,
    /// How long it took.
    pub seconds: u64,
    /// What its steps and its judges cost at list price; one that was cut off before it told counts as all it might spend.
    pub cents: u32,
    /// How it ended.
    pub ended: Ended,
}

/// Whose each answer of a round is. No judge sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drawn {
    /// Each run that started, by its number; one that has not ended is [`Ended::Killed`], with all it may spend.
    pub runs: Vec<Run>,
}

impl Drawn {
    /// The run `number`.
    pub(crate) fn run(&mut self, number: usize) -> Option<&mut Run> {
        self.runs.iter_mut().find(|run| run.number == number)
    }
}

/// The folder of one round.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundFolder(PathBuf);

impl Research {
    /// Makes the folder of its next round.
    pub fn next_round(&self) -> Result<RoundFolder, ResearchError> {
        let number = self.rounds()?.len() + 1;
        let round = self.round(number);
        let answers = round.0.join(RoundFolder::ANSWERS);
        // Refused where another run made it since.
        fs::create_dir(&round.0).map_err(ResearchError::unread(&round.0))?;
        fs::create_dir(&answers).map_err(ResearchError::unread(&answers))?;
        Ok(round)
    }

    /// The folder of each round it had, the first one first.
    pub fn rounds(&self) -> Result<Vec<RoundFolder>, ResearchError> {
        let mut rounds = Vec::new();
        loop {
            let round = self.round(rounds.len() + 1);
            let there = fs::metadata(&round.0).if_there();
            if there.map_err(ResearchError::unread(&round.0))?.is_none() {
                return Ok(rounds);
            }
            rounds.push(round);
        }
    }

    /// The number of its next round.
    pub fn next_number(&self) -> Result<usize, ResearchError> {
        Ok(self.rounds()?.len() + 1)
    }

    fn round(&self, number: usize) -> RoundFolder {
        RoundFolder(self.folder().join(format!("round-{number}")))
    }
}

impl RoundFolder {
    const ANSWERS: &str = "answers";
    const DRAWN: &str = "drawn.json";

    /// The folder.
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The file of the answer `number`.
    pub fn answer(&self, number: usize) -> PathBuf {
        self.0
            .join(RoundFolder::ANSWERS)
            .join(format!("{number}.md"))
    }

    /// Whose each answer is; none before the first agent starts.
    pub fn drawn(&self) -> Result<Option<Drawn>, RoundError> {
        let file = self.0.join(RoundFolder::DRAWN);
        let text = fs::read(&file).if_there();
        let text = text.map_err(ResearchError::unread(&file))?;
        text.map(|text| serde_json::from_slice(&text).map_err(RoundError::json(&file)))
            .transpose()
    }

    /// Writes whose each answer is, whole or not at all.
    pub fn tell(&self, drawn: &Drawn) -> Result<(), RoundError> {
        let file = self.0.join(RoundFolder::DRAWN);
        let text = serde_json::to_vec_pretty(drawn).map_err(RoundError::json(&file))?;
        file.replace_with(&text)
            .map_err(ResearchError::unread(&file))?;
        Ok(())
    }
}
