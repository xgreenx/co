//! The words of a review that came while its request was a draft, kept until its reviewer gives a verdict on it.

use std::{
    fmt,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    Decision,
    IfThere as _,
    PullRequestRef,
    Refuses,
    Replace as _,
    Sha,
    daemon::Route,
};
use co_sys::OwnFolder as _;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

/// The folder of the kept words. The folder `early` of versions up to 0.8 is not read.
const FOLDER: &str = "draft-words";

/// What a reviewer wrote on a draft.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Early {
    /// When.
    pub at: At,
    /// The commit it judged.
    pub sha: Option<Sha>,
    /// What it decided; none where its findings hold that.
    pub decision: Option<Decision>,
    /// Its note.
    pub note: String,
    /// Its message for the thread.
    pub text: Option<String>,
    /// Its typed fields, as the file held them.
    pub findings: Option<String>,
}

impl Early {
    /// Whether it says anything that is not written in a moment.
    pub fn speaks(&self) -> bool {
        !self.note.is_empty() || self.text.is_some() || self.findings.is_some()
    }
}

/// The words, under what they were given with.
impl fmt::Display for Early {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "You wrote this at {}", self.at)?;
        if let Some(sha) = &self.sha {
            write!(f, " on {sha}")?;
        }
        writeln!(f, ", while it was a draft, and it is recorded nowhere:")?;
        if let Some(decision) = self.decision {
            writeln!(f, "{decision}")?;
        }
        let said = [
            Some(&self.note).filter(|note| !note.is_empty()),
            self.text.as_ref(),
        ];
        for text in said.into_iter().flatten() {
            writeln!(f, "{}", text.trim_end())?;
        }
        if let Some(findings) = &self.findings {
            writeln!(f, "its --findings file:\n{}", findings.trim_end())?;
        }
        writeln!(
            f,
            "Read it against the commit of today, then give your verdict with what still holds."
        )
    }
}

/// Why the kept words are not read or not written.
#[derive(Debug, Error)]
#[error("{}: {source}", .path.display())]
pub struct EarlyError {
    /// The file.
    path: PathBuf,
    /// Why.
    source: io::Error,
}

impl Refuses for EarlyError {}

/// `review.early`: what the caller wrote on a request while it was a draft. The daemon keeps it, under the name of the
/// session that asks.
pub struct EarlyRoute;

impl Route for EarlyRoute {
    const NAME: &'static str = "review.early";
    type Ask = EarlyAsk;
    type Answer = Option<Early>;
}

/// The caller's words on one request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EarlyAsk {
    /// The request.
    pub pr: PullRequestRef,
    /// The position that the caller reviews for, where it is not its own.
    pub on_behalf: Option<String>,
    /// What to do with them.
    pub does: EarlyDoes,
}

/// What a caller does with its words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EarlyDoes {
    /// Keeps these in place of what is kept.
    Keep(Early),
    /// Reads them.
    Read,
    /// Lets them go, as a verdict stands in their place.
    Done,
}

/// The folder of the words: a folder for each reviewer, a file in it for each position and request.
#[derive(Clone, Debug)]
pub struct EarlyWords(PathBuf);

impl EarlyWords {
    /// Those in the daemon's folder `state`.
    pub fn of(state: &Path) -> EarlyWords {
        EarlyWords(state.join(FOLDER))
    }

    /// Does what `ask` says for `reviewer`, and tells the words that are kept where it reads them.
    pub fn does(
        &self,
        reviewer: &str,
        ask: &EarlyAsk,
    ) -> Result<Option<Early>, EarlyError> {
        let file = self.file(reviewer, ask);
        let done = match &ask.does {
            EarlyDoes::Keep(early) => EarlyWords::keep(&file, early).map(|()| None),
            EarlyDoes::Read => EarlyWords::read(&file),
            EarlyDoes::Done => fs::remove_file(&file).if_there().map(|_| None),
        };
        done.map_err(|source| EarlyError { path: file, source })
    }

    /// Each reviewer has a folder, so the words of two whose names begin alike stay apart, whatever the position.
    fn file(&self, reviewer: &str, EarlyAsk { pr, on_behalf, .. }: &EarlyAsk) -> PathBuf {
        let position = on_behalf
            .iter()
            .map(|position| format!("{position}-"))
            .collect::<String>();
        let name = format!("{position}{}-{}.json", pr.repo, pr.number);
        let [reviewer, name] =
            [reviewer, &name].map(|part| part.replace(['/', ':'], "-"));
        self.0.join(reviewer).join(name)
    }

    fn keep(file: &Path, early: &Early) -> io::Result<()> {
        if let Some(folder) = file.parent() {
            folder.make_own()?;
        }
        file.replace_with(&serde_json::to_vec(early)?)
    }

    fn read(file: &Path) -> io::Result<Option<Early>> {
        let text = fs::read(file).if_there()?;
        Ok(text.map(|text| serde_json::from_slice(&text)).transpose()?)
    }
}
