//! A source of the settings: a repository that answers may draw on, at which version, and whose questions its files
//! answer.

use std::{
    fmt::{
        self,
        Formatter,
    },
    path::{
        Component,
        Path,
        PathBuf,
    },
};

use co_core::{
    HttpsAddress,
    Repo,
};
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
    de::{
        self,
        IntoDeserializer as _,
        MapAccess,
        Visitor,
        value::MapAccessDeserializer,
    },
};

/// A repository that an answer may draw on.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Written")]
pub struct SlackSource {
    /// The repository.
    pub repository: Repo,
    /// The version that is read.
    pub at: SlackRevision,
    /// Whether it is private: only then somebody signs in to fetch it.
    pub private: bool,
    /// What of it is open.
    pub open: Vec<SlackOpen>,
}

/// A `[[source]]` as it is written: what it opens stands in `open`, or as one opening on its own row.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    repository: Repo,
    at: SlackRevision,
    #[serde(default)]
    private: bool,
    open: Option<Vec<SlackOpen>>,
    paths: Option<Vec<PathBuf>>,
    level: Option<SlackLevel>,
    requests: Option<bool>,
}

/// A source that says in both ways what it opens, or in neither.
#[derive(Debug, thiserror::Error)]
#[error(
    "the source {0} opens nothing that is clear: write `open = [{{ paths = [\"docs\"], level = \"company\" }}]`, and no \
     `paths`, `level` or `requests` beside it"
)]
struct Unclear(Repo);

impl TryFrom<Written> for SlackSource {
    type Error = Unclear;

    fn try_from(written: Written) -> Result<SlackSource, Unclear> {
        let Written {
            repository,
            at,
            private,
            open,
            paths,
            level,
            requests,
        } = written;
        let open = match (open, paths, level, requests) {
            (Some(open), None, None, None) => open,
            (None, Some(paths), Some(level), requests) => vec![SlackOpen {
                paths,
                level,
                requests: requests.unwrap_or_default(),
            }],
            _ => return Err(Unclear(repository)),
        };
        Ok(SlackSource {
            repository,
            at,
            private,
            open,
        })
    }
}

/// Files of a repository that are open to the questions of one level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlackOpen {
    /// The files and folders, `.` for all of it.
    pub paths: Vec<PathBuf>,
    /// Whose questions they answer.
    pub level: SlackLevel,
    /// Whether the repository's pull requests may be told of too.
    #[serde(default)]
    pub requests: bool,
}

impl SlackOpen {
    /// Whether `path` is one of its files.
    pub fn holds(&self, path: &Path) -> bool {
        inside(path)
            && self
                .paths
                .iter()
                .any(|open| path.starts_with(open.strip_prefix(".").unwrap_or(open)))
    }

    /// The first of its paths that is none in the repository.
    pub fn stray(&self) -> Option<&Path> {
        self.paths
            .iter()
            .map(PathBuf::as_path)
            .find(|path| !inside(path))
    }
}

/// Whether `path` names something in the repository, and no way out of it.
fn inside(path: &Path) -> bool {
    path.components().next().is_some()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}

/// The version of a repository that is read: `main`, or `{ live = { site = "https://example.com" } }`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlackRevision {
    /// Its main branch.
    Main,
    /// What its users have now: the commit that the scripts of their site name.
    Live {
        /// The site's page; none where the settings say `"live"` alone, and then nobody knows the commit.
        site: Option<HttpsAddress>,
    },
}

impl<'de> Deserialize<'de> for SlackRevision {
    fn deserialize<D: Deserializer<'de>>(given: D) -> Result<SlackRevision, D::Error> {
        given.deserialize_any(RevisionWritten)
    }
}

/// Reads a [`SlackRevision`]: a word or a table.
struct RevisionWritten;

/// A version that a word names.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Word {
    Main,
    Live,
}

/// The table of a version that a site tells.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ByLive {
    live: BySite,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BySite {
    site: HttpsAddress,
}

impl<'de> Visitor<'de> for RevisionWritten {
    type Value = SlackRevision;

    fn expecting(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(r#"`main`, `live` or { live = { site = "https://example.com" } }"#)
    }

    fn visit_str<E: de::Error>(self, word: &str) -> Result<SlackRevision, E> {
        Ok(match Word::deserialize(word.into_deserializer())? {
            Word::Main => SlackRevision::Main,
            Word::Live => SlackRevision::Live { site: None },
        })
    }

    fn visit_map<A: MapAccess<'de>>(self, table: A) -> Result<SlackRevision, A::Error> {
        let ByLive {
            live: BySite { site },
        } = ByLive::deserialize(MapAccessDeserializer::new(table))?;
        Ok(SlackRevision::Live { site: Some(site) })
    }
}

/// Whose questions a source answers, each with what stands before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackLevel {
    /// Everybody's in a channel of the company.
    Company,
    /// A direct message of somebody who gives tasks.
    Work,
}
