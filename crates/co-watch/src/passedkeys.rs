//! Settings that the serving version leaves out, since a later one brings them: the manager and a team lead hear of each
//! once, for nobody can see from the older version whether such a key guards something.

use std::{
    collections::BTreeSet,
    path::PathBuf,
    time::Duration,
};

use co_core::{
    Build,
    ConfigError,
    SettingsReader,
    WaitingKey,
};
use jiff::Timestamp;

use crate::duty::{
    Duty,
    Tell,
};

/// How long after a pass the next one looks, where no change of the folder brings it sooner.
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// The duty over the settings `files` of `build`.
pub struct PassedKeys {
    /// The company's build folder.
    pub build: Build,
    /// The files' names in it.
    pub files: Vec<&'static str>,
    /// The version that serves.
    pub reader: SettingsReader,
}

impl Duty for PassedKeys {
    const NAME: &'static str = "passed-keys";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;

    /// The keys told of, each with its file, for as long as they are passed over.
    type Told = BTreeSet<(String, WaitingKey)>;
    type Error = ConfigError;

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.build.path().to_owned()]
    }

    /// A file that does not read keeps what was told of it, and holds up no other file's keys.
    fn pass(
        &mut self,
        told: &mut Self::Told,
        _: Timestamp,
    ) -> Result<Vec<Tell>, ConfigError> {
        let mut fresh = Vec::new();
        for &file in &self.files {
            let passed = match self.build.waiting(file, self.reader) {
                Ok(waiting) => waiting.passed,
                Err(error) => {
                    tracing::warn!(file, %error, "the keys that a settings file has for a later version are not read");
                    continue;
                }
            };
            let passed: BTreeSet<(String, WaitingKey)> = passed
                .into_iter()
                .map(|key| (file.to_owned(), key))
                .collect();
            told.retain(|key| key.0 != file || passed.contains(key));
            for (file, key) in passed.difference(told) {
                fresh.push(format!("- `build/{file}`: {key}"));
            }
            told.extend(passed);
        }
        if fresh.is_empty() {
            return Ok(Vec::new());
        }
        let text = format!(
            "**The co that serves passes over these settings until a later version serves.** What they switch on or \
             close does not hold yet.\n\n{}",
            fresh.join("\n")
        );
        Ok(Tell::leads(&text).into())
    }
}
