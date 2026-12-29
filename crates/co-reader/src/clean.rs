//! Whether a file shows a credential, before it goes on to people: a session that has no tool looks at each picture and
//! each PDF. It keeps an honest mistake from spreading; a file made to deceive it can.

use std::{
    collections::BTreeMap,
    time::Duration,
};

use co_core::Command;
use serde::Deserialize;

use crate::{
    asks::{
        Answerer,
        AskError,
    },
    files::{
        FileContent,
        GivenFile,
        LeftOut,
    },
    session::{
        Block,
        Bounds,
        Heard,
    },
};

/// The session's whole system prompt, and its answer's schema.
const PROMPT: &str = include_str!("clean.md");
const SCHEMA: &str = include_str!("clean.json");
/// How long it may take.
const DEADLINE: Duration = Duration::from_secs(90);

/// The session's answer.
#[derive(Deserialize)]
struct Looked {
    files: Vec<OneLooked>,
}

#[derive(Deserialize)]
struct OneLooked {
    /// The place of the file among those that were shown, from 1.
    file: usize,
    credential: Shows,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Shows {
    No,
    Unsure,
    Yes,
}

impl Answerer {
    /// Leaves out each of `files` that shows a credential, may show one, or that nobody looked at. A text is judged by its
    /// patterns when it is read. The session costs `dollars` at most; without a picture or a PDF there is none.
    pub fn clean(&self, files: &mut [GivenFile], dollars: f64) {
        let shown: Vec<&mut GivenFile> = files
            .iter_mut()
            .filter(|file| file.has_to_be_looked_at())
            .collect();
        if shown.is_empty() {
            return;
        }
        let looked = self.look_at(&shown, dollars).unwrap_or_else(|error| {
            tracing::warn!(%error, "co answerer: nobody looked at the files for a credential");
            BTreeMap::new()
        });
        for (file, place) in shown.into_iter().zip(1..) {
            let why = match looked.get(&place) {
                Some(Shows::No) => continue,
                Some(Shows::Unsure | Shows::Yes) => LeftOut::Credential,
                None => LeftOut::Unchecked,
            };
            file.content = FileContent::Left(why);
        }
    }

    /// What each of `files` shows, by its place among them.
    fn look_at(
        &self,
        files: &[&mut GivenFile],
        dollars: f64,
    ) -> Result<BTreeMap<usize, Shows>, AskError> {
        let blocks: Vec<Block<'_>> = files
            .iter()
            .filter_map(|file| file.block(0))
            .collect::<Result<_, _>>()?;
        let bounds = Bounds {
            schema: SCHEMA,
            dollars: Some(&dollars.to_string()),
            looks: None,
            blocks: true,
        };
        let command = Command::new(self.paid(PROMPT, &bounds), DEADLINE)
            .env(self.payer.session(&self.env))
            .cwd(&self.folder)
            .input(Block::line(&blocks)?);
        let done = self.runner.run(&command)?;
        let ending = Heard::<Looked>::of(&done.stdout)?.ending;
        let ending = ending.ok_or(AskError::Unanswered(done.code))?;
        tracing::info!(
            usd = ending.spent().usd,
            files = files.len(),
            "co answerer: looked for a credential"
        );
        let looked = ending
            .structured_output
            .ok_or(AskError::Unanswered(done.code))?;
        let mut shows = BTreeMap::new();
        for OneLooked { file, credential } in looked.files {
            let worst = shows.entry(file).or_insert(credential);
            *worst = credential.max(*worst);
        }
        Ok(shows)
    }
}
