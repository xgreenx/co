//! Whose work the commit of a run is: its runs find what the one before compiled.

use std::{
    path::Path,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    Repo,
    Sha,
};
use serde::{
    Deserialize,
    Serialize,
};

/// How long GitHub has to name its branches and requests.
const NAMES: Duration = Duration::from_secs(20);

/// What a commit is the head of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    /// The main branch.
    Main,
    /// The pull request of this number.
    Request(u64),
    /// Neither, or GitHub did not say.
    Other,
}

impl Line {
    /// That of `commit` of `repo`, as `address` names its branches and requests now.
    pub fn of(
        (repo, commit): (&Repo, &Sha),
        address: &str,
        runner: &dyn CommandRunner,
    ) -> Line {
        let from = format!("{address}/{repo}");
        let words = [
            "ls-remote",
            "--",
            &from,
            "refs/heads/main",
            "refs/pull/*/head",
        ];
        let ask = Command::git(words, NAMES)
            .cwd(Path::new("/"))
            .env(Env::current().real().for_repo());
        let named = match runner.run(&ask).and_then(|done| done.checked()) {
            Ok(done) => String::from_utf8_lossy(&done.stdout).into_owned(),
            Err(error) => {
                tracing::warn!(%repo, %error, "co run: whose the commit is was not told");
                return Line::Other;
            }
        };
        let heads = named
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .filter(|(head, _)| *head == commit.as_str());
        // The newest request where one commit is the head of two.
        let lines = heads.filter_map(|(_, name)| match name.strip_prefix("refs/pull/") {
            Some(request) => {
                let number = request.strip_suffix("/head")?.parse().ok()?;
                Some(Line::Request(number))
            }
            None => Some(Line::Main),
        });
        let mut lines: Vec<Line> = lines.collect();
        lines.sort();
        match lines.first() {
            Some(Line::Main) => Line::Main,
            _ => lines.pop().unwrap_or(Line::Other),
        }
    }

    /// The name of the folder of its runs.
    pub(crate) fn name(self) -> String {
        match self {
            Line::Main => "main".to_owned(),
            Line::Request(number) => format!("r{number}"),
            Line::Other => "other".to_owned(),
        }
    }

    /// That whose folder has this name.
    pub(crate) fn named(name: &str) -> Option<Line> {
        match name {
            "main" => Some(Line::Main),
            "other" => Some(Line::Other),
            _ => Some(Line::Request(name.strip_prefix('r')?.parse().ok()?)),
        }
    }
}
