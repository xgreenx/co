//! `consents.toml`: the lists in a repository whose new entries somebody agrees to before they merge.

use std::collections::BTreeMap;

use co_core::{
    Build,
    ConfigError,
    MANAGER,
    PullRequestRef,
    Repo,
    Routing,
};
use co_github::{
    GitHub,
    GitHubError,
};
use serde::{
    Deserialize,
    de::IgnoredAny,
};
use shlex::QuoteError;
use toml::de::Error as TomlError;

/// The file's name in the build folder.
const FILE: &str = "consents.toml";

/// The branch a repository's pull requests merge into, as git names it for any of them.
const TRUNK: &str = "HEAD";

/// A list whose new entries need a yes, and the question about them.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Consent {
    /// The repository.
    repo: Repo,
    /// The TOML file that holds the list, from the repository's root.
    path: String,
    /// The list's key at the top of the file.
    list: String,
    /// The topic of `routing.toml` whose owner answers.
    topic: String,
    /// The question, which the entries follow.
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

/// A value at the top of a file.
#[derive(Deserialize)]
#[serde(untagged)]
enum Value {
    List(Vec<String>),
    Other(IgnoredAny),
}

/// Why the entries of a pull request that need a yes are not known.
#[derive(Debug, thiserror::Error)]
pub enum ConsentError {
    /// The table did not read.
    #[error(transparent)]
    Table(#[from] ConfigError),
    /// GitHub did not give the files.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// The file with the list is no TOML.
    #[error("{path} does not read: {source}")]
    Toml {
        /// The file.
        path: String,
        /// What is wrong with it.
        source: Box<TomlError>,
    },
    /// The file holds no such list of texts.
    #[error("{path} holds no list `{list}`")]
    NoList {
        /// The file.
        path: String,
        /// The key of the list.
        list: String,
    },
    /// An entry cannot stand in a command.
    #[error(transparent)]
    Quote(#[from] QuoteError),
}

impl Consent {
    /// Each list in `build`; none without the table.
    fn all(build: &Build) -> Result<Vec<Consent>, ConfigError> {
        Ok(build
            .read_if_there::<ConsentsToml>(FILE)?
            .unwrap_or_default()
            .file)
    }

    /// Whether the table in `build` reads and `routing` has an owner for each of its topics.
    pub fn check(build: &Build, routing: &Routing) -> Result<(), ConfigError> {
        for consent in Consent::all(build)? {
            routing.escalate(MANAGER, Some(&consent.topic))?;
        }
        Ok(())
    }

    /// What the author of `pr`, linked to `task`, is told of each list it adds entries to that need a yes: the entries,
    /// and the command that asks about them. The table in `build` is read live, and GitHub is asked for a repository it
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
        consents.retain(|consent| files.iter().any(|file| file.filename == consent.path));
        let mut questions = Vec::new();
        for consent in &consents {
            let entries = consent.added(github, pr)?;
            if !entries.is_empty() {
                questions.push(consent.question(pr, task, &entries.join(", "))?);
            }
        }
        Ok(questions)
    }

    /// The entries the list holds at the head of `pr` and not where it merges into.
    fn added(
        &self,
        github: &impl GitHub,
        pr: &PullRequestRef,
    ) -> Result<Vec<String>, ConsentError> {
        let head = format!("refs/pull/{}/head", pr.number);
        let Some(mut entries) = self.entries(github, &head)? else {
            return Ok(Vec::new());
        };
        let agreed = self.entries(github, TRUNK)?.unwrap_or_default();
        entries.retain(|entry| !agreed.contains(entry));
        Ok(entries)
    }

    /// The entries of the list at `at`; none where the file is not there.
    fn entries(
        &self,
        github: &impl GitHub,
        at: &str,
    ) -> Result<Option<Vec<String>>, ConsentError> {
        let Some(text) = github.file_text(&self.repo, &self.path, at)? else {
            return Ok(None);
        };
        let mut file: BTreeMap<String, Value> =
            toml::from_str(&text).map_err(|source| ConsentError::Toml {
                path: self.path.clone(),
                source: Box::new(source),
            })?;
        match file.remove(&self.list) {
            Some(Value::List(entries)) => Ok(Some(entries)),
            Some(Value::Other(_)) | None => Err(ConsentError::NoList {
                path: self.path.clone(),
                list: self.list.clone(),
            }),
        }
    }

    /// The question about `entries`, which `pr` adds, and the command that asks it for `task`.
    fn question(
        &self,
        pr: &PullRequestRef,
        task: &str,
        entries: &str,
    ) -> Result<String, QuoteError> {
        let path = &self.path;
        let words = [
            "co",
            "ask",
            task,
            &format!("{} {entries}", self.ask),
            "--why",
            &format!("{pr} adds {entries} to {path}."),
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
            "{task}: {pr} adds {entries} to {path}, which needs a yes before it merges. Unless the same is asked \
             already, ask now, with `--recommend` and `--because` in your own words:\n  {call}"
        ))
    }
}
