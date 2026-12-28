//! How a read of GitHub or of the local checkout fails, one variant per remedy.

use co_core::{
    Refuses,
    Repo,
    RunError,
    Sha,
    Wording,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    io::ErrorKind,
    sync::Arc,
    time::Duration,
};
use thiserror::Error;

use crate::github::connection::ConnectionError;

/// What GitHub says where a rate limit is used up.
pub(crate) const RATE_LIMIT: Wording = Wording::new(
    "rate limit",
    "`gh` ends with 1 whatever GitHub refused, and a 403 is no limit alone",
);

/// A read that failed. A caller retries a call that failed or timed out; any other variant is an answer the gate
/// never judges on.
#[derive(Debug, Error)]
pub enum GitHubError {
    /// The command ran and exited non-zero.
    #[error("`{command}` failed: {stderr}")]
    Failed {
        /// The command line, as typed.
        command: String,
        /// What it printed on stderr, trimmed.
        stderr: String,
    },
    /// Nobody is signed in to `gh`, so it asked nothing.
    #[error("`{command}` asked nothing: nobody is signed in to `gh` here")]
    SignedOut {
        /// The command line, as typed.
        command: String,
    },
    /// The command gave no answer: it did not start, or ran past its deadline and was ended.
    #[error("`{command}` failed: {source}")]
    Run {
        /// The command line, as typed.
        command: String,
        /// Why it gave no answer.
        #[source]
        source: RunError,
    },
    /// A connection to GitHub gave no answer.
    #[error("{what} got no answer: {source}")]
    Connection {
        /// What was asked.
        what: String,
        /// Why there is none.
        #[source]
        source: ConnectionError,
    },
    /// GitHub refused a read on a connection.
    #[error("GitHub refused {what}: {message} (HTTP {status})")]
    Refused {
        /// What was asked.
        what: String,
        /// The answer's HTTP status.
        status: u16,
        /// GitHub's words.
        message: String,
    },
    /// GitHub refused a read on a connection for a limit that is used up.
    #[error("GitHub refused {what}: {message} (HTTP {status})")]
    Limited {
        /// What was asked.
        what: String,
        /// The answer's HTTP status: a used-up limit of GraphQL comes with 200.
        status: u16,
        /// GitHub's words.
        message: String,
        /// When it says to ask again.
        until: Option<Timestamp>,
    },
    /// Not asked: GitHub refused a call for a rate limit a moment ago.
    #[error("GitHub's rate limit is used up; nothing is asked of it for another {} s", left.as_secs())]
    Paused {
        /// How long the pause lasts from here.
        left: Duration,
    },
    /// Not asked yet, so whoever answers from what it keeps has no word on it, or left empty in GitHub's answer.
    #[error("GitHub has not told it yet")]
    Unasked,
    /// Not fetched: the last fetch of the repository's copy ran past its time a moment ago.
    #[error("the copy of {repo} fetches nothing for another {} s: its last fetch ran past its time", left.as_secs())]
    Resting {
        /// The repository.
        repo: Repo,
        /// How long the rest lasts from here.
        left: Duration,
    },
    /// GitHub answered with a shape this crate does not read.
    #[error("{what} read as {answer:?}")]
    Shape {
        /// What was read.
        what: String,
        /// The answer, or its first part.
        answer: String,
    },
    /// Files that one read does not give together, for their length.
    #[error("{what} hold {bytes} bytes, and one read gives {most} at most")]
    TooLong {
        /// The files.
        what: String,
        /// How many bytes they hold.
        bytes: u64,
        /// How many one read gives.
        most: u64,
    },
    /// More commits than a list of them holds.
    #[error("{what} has more than {most} commits, and a list holds that many at most")]
    TooMany {
        /// The range.
        what: String,
        /// How many a list holds.
        most: usize,
    },
    /// A list at GitHub's cap, which may be cut short with no page to follow.
    #[error(
        "{what} lists {listed} files, and GitHub lists at most {cap}: the list may be cut short."
    )]
    Capped {
        /// The list.
        what: String,
        /// How many it listed.
        listed: usize,
        /// GitHub's cap.
        cap: usize,
    },
    /// A list that holds more than one read of it shows.
    #[error("GitHub shows {shown} of {all} in {what}.")]
    Cut {
        /// The list.
        what: String,
        /// How many it showed.
        shown: usize,
        /// How many there are.
        all: usize,
    },
    /// A merged PR's list whose length is not the count read with its head.
    #[error(
        "{url} at {head} changes {counted} files as GitHub counts them, and {source_list} lists {listed}."
    )]
    Miscounted {
        /// The PR's link.
        url: String,
        /// The head the count was read at.
        head: Sha,
        /// GitHub's count.
        counted: u64,
        /// The list read.
        source_list: String,
        /// Its length.
        listed: usize,
    },
    /// The PR's head moved while its files or pages were read, so the list may be another head's.
    #[error("{url} moved from {head} to {now} while its files were read")]
    Moved {
        /// The PR's link.
        url: String,
        /// The head asked for.
        head: Sha,
        /// The head GitHub holds now.
        now: Sha,
    },
    /// Refs GitHub cannot resolve, or a repo it does not show.
    #[error("{repo} has no {refs}")]
    NoRef {
        /// The repository.
        repo: Repo,
        /// The refs, comma separated.
        refs: String,
    },
    /// A repository GitHub does not show.
    #[error("{repo} cannot be read")]
    Unreadable {
        /// The repository.
        repo: Repo,
    },
    /// A path whose text GitHub does not give: a folder, or a binary or too large file.
    #[error("GitHub gives no text of {path} in {repo}")]
    NoText {
        /// The repository.
        repo: Repo,
        /// The path.
        path: String,
    },
    /// A compare that gives no patch for a file that is not only renamed: binary, a mode change, or too large for GitHub.
    #[error("the compare gives no patch for {files}")]
    NoPatch {
        /// Up to five of the files, comma separated.
        files: String,
    },
    /// A compare whose patch has fewer `+` and `-` lines than its count: GitHub cut it short.
    #[error("GitHub's compare cuts the patch of {files} short")]
    CutPatch {
        /// Up to five of the files, comma separated.
        files: String,
    },
    /// The failure of an earlier read that this one would repeat.
    #[error(transparent)]
    Kept(Arc<GitHubError>),
    /// co's daemon, which reads it for the commands, did not tell it.
    #[error("co's daemon did not tell it: {0}")]
    Untold(String),
    /// co's daemon did not answer in its time.
    #[error("co's daemon did not tell it: {0}")]
    Late(String),
    /// A read that co's daemon made for this process failed.
    #[error("{}", .0.why)]
    Told(Cause),
    /// Not asked: it takes the owner's login of GitHub, which this process does not use.
    #[error("it takes the owner's login of GitHub, which is closed to this process")]
    OwnersLogin,
}

impl GitHubError {
    /// Whether GitHub answered, so asking again brings the same: anything but a call that failed, timed out or was not
    /// made, and a call it refused because it holds no such commit, PR, repo or log, or no longer.
    pub fn answered(&self) -> bool {
        match self {
            Self::Failed { .. } | Self::Refused { .. } => {
                self.refused(|status| matches!(status, 404 | 410 | 422))
            }
            Self::Kept(error) => error.answered(),
            Self::Told(cause) => cause.answered,
            Self::Run { .. }
            | Self::Connection { .. }
            | Self::Limited { .. }
            | Self::Paused { .. }
            | Self::Resting { .. }
            | Self::Untold(_)
            | Self::Late(_)
            | Self::OwnersLogin
            | Self::SignedOut { .. }
            | Self::Unasked => false,
            _ => true,
        }
    }
}

impl GitHubError {
    /// Whether this machine has nobody to ask GitHub as: no `gh`, or nobody who is signed in to it.
    pub fn nobody_signed_in(&self) -> bool {
        match self {
            Self::SignedOut { .. } => true,
            Self::Run {
                source: RunError::Spawn { source, .. },
                ..
            } => source.kind() == ErrorKind::NotFound,
            _ => false,
        }
    }

    /// Whether GitHub does not show what was asked, or does not know the login that asked: it says neither which of
    /// the two, nor whether another login would see it.
    pub(crate) fn hidden(&self) -> bool {
        self.refused(|status| matches!(status, 401 | 404))
    }

    /// Whether it is an answer of GitHub's whose HTTP status is one of `statuses`.
    pub(crate) fn refused(&self, statuses: impl Fn(u16) -> bool) -> bool {
        let stderr = match self {
            Self::Failed { stderr, .. } => stderr,
            Self::Refused { status, .. } | Self::Limited { status, .. } => {
                return statuses(*status)
            }
            _ => return false,
        };
        let named = stderr.split("(HTTP ").skip(1);
        named
            .filter_map(|rest| rest.get(..3)?.parse().ok())
            .any(statuses)
    }

    /// When GitHub said to ask again; none where it named no time.
    pub(crate) fn until(&self) -> Option<Timestamp> {
        match self {
            Self::Limited { until, .. } => *until,
            _ => None,
        }
    }

    /// Whether a rate limit is used up, as GitHub said just now or a moment ago.
    pub fn limited(&self) -> bool {
        match self {
            Self::Failed { stderr, .. } => RATE_LIMIT.is_in(stderr),
            Self::Limited { .. } | Self::Paused { .. } => true,
            Self::Kept(error) => error.limited(),
            Self::Told(cause) => cause.limited,
            _ => false,
        }
    }

    /// Whether no answer came in its time.
    pub fn late(&self) -> bool {
        match self {
            Self::Late(_)
            | Self::Run {
                source: RunError::Timeout { .. },
                ..
            } => true,
            Self::Connection {
                source: ConnectionError::Io(error),
                ..
            } => matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock),
            Self::Kept(error) => error.late(),
            Self::Told(cause) => cause.late,
            _ => false,
        }
    }

    /// Whether it was not asked, since it takes the owner's login, which this process does not use.
    pub(crate) fn closed(&self) -> bool {
        match self {
            Self::OwnersLogin => true,
            Self::Kept(error) => error.closed(),
            _ => false,
        }
    }
}

/// Why a read failed, as one process tells it to another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cause {
    /// In words.
    pub why: String,
    /// Whether another try brings the same, as [`GitHubError::answered`] says.
    pub answered: bool,
    /// Whether a rate limit is used up, as [`GitHubError::limited`] says.
    pub limited: bool,
    /// Whether no answer came in its time, as [`GitHubError::late`] says; not said by an older daemon.
    #[serde(default)]
    pub late: bool,
}

impl From<&GitHubError> for Cause {
    fn from(error: &GitHubError) -> Cause {
        Cause {
            why: error.to_string(),
            answered: error.answered(),
            limited: error.limited(),
            late: error.late(),
        }
    }
}

impl Refuses for GitHubError {}
