//! Which rows the separate reader holds against the owner's words: the large ones, and those whose files are of money, of keys or
//! of what users see.

use std::collections::BTreeMap;

use co_core::{
    Build,
    ConfigError,
    Globs,
    PathRule,
    Repo,
    Routing,
};
use co_store::{
    Points,
    Row as PlanRow,
};
use serde::Deserialize;

/// The file in the build folder that holds the separate reader's settings.
pub const READER_FILE: &str = "reader.toml";

/// `[order]` of `build/reader.toml`: which rows are held against the owner's words by a session of their own.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderToml {
    /// The most one reading may cost, in dollars at list price, out of `dollars_a_day`.
    pub dollars: f64,
    /// From how many points on a row is read, whatever its files are.
    pub points: Points,
    /// The paths of what users see, by repository: a row that names one is read.
    #[serde(default)]
    pub seen: BTreeMap<Repo, Globs>,
}

/// What of `build/reader.toml` says which rows are read. The reader itself checks the rest.
#[derive(Deserialize)]
struct Written {
    order: Option<OrderToml>,
}

/// Which rows are read: none without `[order]`.
#[derive(Clone, Debug, Default)]
pub struct ReadRule {
    order: Option<OrderToml>,
    /// The paths whose changes a security auditor reviews.
    audited: Vec<PathRule>,
}

impl ReadRule {
    /// That of `build`.
    pub fn of(build: &Build) -> Result<ReadRule, ConfigError> {
        let written = build.read_if_there::<Written>(READER_FILE)?;
        let Some(order) = written.and_then(|written| written.order) else {
            return Ok(ReadRule::default());
        };
        Ok(ReadRule {
            order: Some(order),
            audited: Routing::load(build)?.audited().cloned().collect(),
        })
    }

    /// Whether any row is read.
    pub fn is_on(&self) -> bool {
        self.order.is_some()
    }

    /// Whether `row` of a task that works in `repos` is read. A folder counts where such a path can lie in it, and a path whose
    /// repository the row leaves open counts for each of `repos`.
    pub fn is_due(&self, row: &PlanRow, repos: &[Repo]) -> bool {
        let Some(order) = &self.order else {
            return false;
        };
        if row.points.is_some_and(|points| points >= order.points) {
            return true;
        }
        let paths = row.paths_in(repos);
        paths.iter().any(|(named, path)| {
            let path = ReadRule::whole_part(path);
            let mut of = repos.iter().filter(|repo| {
                named
                    .as_ref()
                    .is_none_or(|named| repo.name().eq_ignore_ascii_case(named))
            });
            of.any(|repo| {
                let seen = order.seen.get(repo);
                seen.is_some_and(|seen| seen.reach(path))
                    || self
                        .audited
                        .iter()
                        .any(|rule| rule.covers(repo.as_str()) && rule.globs.reach(path))
            })
        })
    }

    /// `path` up to the first folder that a `*` leaves open.
    fn whole_part(path: &str) -> &str {
        match path.find('*') {
            Some(star) => path[..star].rfind('/').map_or("", |slash| &path[..slash]),
            None => path,
        }
    }
}
