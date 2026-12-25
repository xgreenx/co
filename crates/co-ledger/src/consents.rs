//! `consents.toml`: the files of a repository whose new lines somebody agrees to before they merge.

use co_core::{Build, ConfigError, PullRequestRef, Repo};
use co_github::{FileDiff, GitHub, GitHubError};
use serde::Deserialize;
use shlex::QuoteError;

/// The file's name in the build folder.
const FILE: &str = "consents.toml";

/// A file whose new lines need a yes, and the question about them.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Consent {
    /// The repository.
    repo: Repo,
    /// The file, from the repository's root.
    path: String,
    /// The topic of `routing.toml` whose owner answers.
    topic: String,
    /// The question, which the lines follow.
    ask: String,
    /// What a yes settles.
    yes: String,
    /// What a no settles.
    no: String,
    /// How a yes is taken back.
    undo: String,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConsentsToml {
    file: Vec<Consent>,
}

/// Why the lines of a pull request that need a yes are not known.
#[derive(Debug, thiserror::Error)]
pub enum ConsentError {
    /// The table did not read.
    #[error(transparent)]
    Table(#[from] ConfigError),
    /// GitHub did not give the files.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// A line cannot stand in a command.
    #[error(transparent)]
    Quote(#[from] QuoteError),
}

impl Consent {
    /// Each file in `build`; none without the table.
    pub fn all(build: &Build) -> Result<Vec<Consent>, ConfigError> {
        Ok(build.read_if_there::<ConsentsToml>(FILE)?.unwrap_or_default().file)
    }

    /// What the author of `pr`, linked to `task`, is told of each file it adds lines to that need a yes: the lines, and
    /// the command that asks about them. The table in `build` is read live, and GitHub is asked for a repository it
    /// names alone.
    pub fn questions(
        build: &Build,
        github: &impl GitHub,
        pr: &PullRequestRef,
        task: &str,
    ) -> Result<Vec<String>, ConsentError> {
        let mut consents = Consent::all(build)?;
        consents.retain(|consent| consent.repo == pr.repo);
        if consents.is_empty() {
            return Ok(Vec::new());
        }
        let files = github.pr_files(pr)?;
        let mut questions = Vec::new();
        for consent in &consents {
            let file = files.iter().find(|file| file.filename == consent.path);
            let lines = file.map(Consent::added).unwrap_or_default();
            if !lines.is_empty() {
                questions.push(consent.question(pr, task, &lines.join(", "))?);
            }
        }
        Ok(questions)
    }

    /// The question about `lines`, which `pr` adds, and the command that asks it for `task`.
    fn question(&self, pr: &PullRequestRef, task: &str, lines: &str) -> Result<String, QuoteError> {
        let path = &self.path;
        let words = [
            "co",
            "ask",
            task,
            &format!("{} {lines}", self.ask),
            "--why",
            &format!("{pr} adds {lines} to {path}."),
            "--choice",
            &format!("yes: {}", self.yes),
            "--choice",
            &format!("no: {}", self.no),
            "--topic",
            &self.topic,
            "--step",
            &format!("{pr} is open."),
            "--by",
            &format!("before {pr} merges"),
            "--undo",
            &self.undo,
        ];
        let call = shlex::try_join(words)?;
        Ok(format!(
            "{task}: {pr} adds {lines} to {path}, which needs a yes before it merges. Unless the same is asked \
             already, ask now, with `--recommend` and `--because` in your own words:\n  {call}"
        ))
    }

    /// The lines `file` holds now and did not before: no comment, no line that only opens or closes a list, and none
    /// that moved. A file too large for GitHub to give its patch gives none.
    fn added(file: &FileDiff) -> Vec<String> {
        let patch = file.patch.as_deref().unwrap_or_default();
        let lines = |sign: char| {
            patch
                .lines()
                .filter_map(move |line| line.strip_prefix(sign))
                .map(|line| line.trim().trim_end_matches(','))
        };
        lines('+')
            .filter(|line| !line.starts_with('#') && line.contains(char::is_alphanumeric))
            .filter(|line| !lines('-').any(|gone| gone == *line))
            .map(str::to_owned)
            .collect()
    }
}
