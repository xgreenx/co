//! Where the words a note rests on stand.

use co_core::{
    At,
    DecisionId,
    PullRequestRef,
    Repo,
    UrlPath,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

/// An entry of a session's transcript and the words in it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Place {
    /// The session, by the uuid that names its transcript.
    pub session: String,
    /// The entry's uuid.
    pub entry: String,
    /// Words that stand there.
    pub quote: String,
}

/// What says that a note is true.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Source {
    /// The owner's decision.
    Decision {
        /// Its id.
        id: DecisionId,
    },
    /// An entry of `docs/decisions.md`.
    Ruling {
        /// Its id, `D-001`.
        id: String,
    },
    /// A company message.
    Message {
        /// Its id, `M-000001`.
        id: String,
        /// Words of it.
        quote: String,
    },
    /// A file. It has no line number, since lines move: the quote finds it.
    File {
        /// Its repository.
        repository: Repo,
        /// Its path there.
        path: String,
        /// Words of it.
        quote: String,
    },
    /// A pull request.
    Pull {
        /// Its link.
        link: PullRequestRef,
        /// Words of it.
        quote: String,
    },
    /// Something a member ran.
    Session(Place),
}

impl Place {
    /// Its three texts.
    pub(crate) fn texts(&self) -> Vec<&str> {
        vec![&self.session, &self.entry, &self.quote]
    }
}

impl Source {
    /// Whether both stand in the same decision, message, file, pull request or entry, whatever words each quotes.
    pub(crate) fn same_place(&self, other: &Source) -> bool {
        match (self, other) {
            (Source::Decision { id }, Source::Decision { id: other }) => id == other,
            (Source::Ruling { id }, Source::Ruling { id: other })
            | (Source::Message { id, .. }, Source::Message { id: other, .. }) => {
                id == other
            }
            (
                Source::File {
                    repository, path, ..
                },
                Source::File {
                    repository: other_repository,
                    path: other_path,
                    ..
                },
            ) => (repository, path) == (other_repository, other_path),
            (Source::Pull { link, .. }, Source::Pull { link: other, .. }) => {
                link == other
            }
            (Source::Session(place), Source::Session(other)) => {
                (&place.session, &place.entry) == (&other.session, &other.entry)
            }
            _ => false,
        }
    }

    /// The repository of a file or a pull request.
    pub(crate) fn repo(&self) -> Option<&Repo> {
        match self {
            Source::File { repository, .. } => Some(repository),
            Source::Pull { link, .. } => Some(&link.repo),
            Source::Decision { .. }
            | Source::Ruling { .. }
            | Source::Message { .. }
            | Source::Session(_) => None,
        }
    }

    /// The decision or pull request it is, which [`Source::texts`] leaves out.
    pub(crate) fn link(&self) -> Option<String> {
        match self {
            Source::Decision { id } => Some(id.to_string()),
            Source::Pull { link, .. } => Some(link.to_string()),
            Source::Ruling { .. }
            | Source::Message { .. }
            | Source::File { .. }
            | Source::Session(_) => None,
        }
    }

    /// Where a person finds it: a link, or the id of a decision or a ruling. None for a message or a session, which
    /// only the members read. A file as it was at `written`, when the note was: files move and go, and GitHub takes a
    /// moment in the place of a commit.
    pub fn found_at(&self, written: At) -> Option<String> {
        match self {
            Source::File {
                repository, path, ..
            } => {
                let written = Timestamp::from(written);
                Some(format!(
                    "https://github.com/{repository}/blob/HEAD@%7B{written}%7D/{}",
                    UrlPath(path)
                ))
            }
            Source::Ruling { id } => Some(id.clone()),
            Source::Decision { .. }
            | Source::Pull { .. }
            | Source::Message { .. }
            | Source::Session(_) => self.link(),
        }
    }

    /// Its texts, each of which it needs.
    pub(crate) fn texts(&self) -> Vec<&str> {
        match self {
            Source::Decision { .. } => Vec::new(),
            Source::Ruling { id } => vec![id],
            Source::Message { id, quote } => vec![id, quote],
            Source::File {
                repository,
                path,
                quote,
            } => vec![repository.as_str(), path, quote],
            Source::Pull { quote, .. } => vec![quote],
            Source::Session(place) => place.texts(),
        }
    }
}
