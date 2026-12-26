//! Whether a copy of some files still holds what they hold, as the program that makes the copy tells it.

use std::{
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    RunError,
};
use serde::Deserialize;

use crate::runwatch::COLOUR;

/// The program that compares a copy, and how the copy is made the same.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SameCopy {
    /// The folder it runs in, under the home.
    folder: PathBuf,
    /// The program and its words.
    run: Vec<String>,
    /// What it prints where nothing differs.
    same: String,
    /// How the copy is made the same, which ends what is told.
    mend: String,
}

impl SameCopy {
    /// What the program says of a copy that differs; empty where nothing does. One that fails is told without its words,
    /// since it may have stopped at a key and printed it.
    pub(crate) fn differing(
        &self,
        home: &Path,
        runner: &impl CommandRunner,
        env: &Env,
        deadline: Duration,
    ) -> Result<String, RunError> {
        let SameCopy {
            folder,
            run,
            same,
            mend,
        } = self;
        let place = home.join(folder);
        let command = Command::new(run.clone(), deadline)
            .cwd(&place)
            .env(env.clone());
        let done = runner.run(&command)?;
        let (place, run) = (place.display(), run.join(" "));
        if done.code != Some(0) {
            return Ok(format!(
                "`{run}` in {place} failed, so nobody knows whether the copy there is the same. Run it there and read why. \
                 {mend}"
            ));
        }
        let said = [&done.stdout, &done.stderr]
            .map(|out| String::from_utf8_lossy(out).trim().to_owned());
        let [stdout, stderr] = &said;
        if stdout.contains(same.as_str()) && stderr.is_empty() {
            return Ok(String::new());
        }
        let said = said.join("\n");
        let said = COLOUR.replace_all(said.trim(), "");
        Ok(format!("The copy in {place} differs. {mend}\n{said}"))
    }
}
