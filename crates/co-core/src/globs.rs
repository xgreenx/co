//! The path globs a review rule of routing.toml names files by.

use std::sync::Arc;

use globset::{GlobBuilder, GlobMatcher};
use serde::Deserialize;

/// A path glob's matcher: `*` stays within one segment, and a backslash is a character.
fn matcher(glob: &str) -> Result<GlobMatcher, globset::Error> {
    GlobBuilder::new(glob)
        .literal_separator(true)
        .backslash_escape(false)
        .build()
        .map(|g| g.compile_matcher())
}

/// Path patterns: `*` stays within one segment and `**` spans any number of them. Each matches as written, a leading
/// `!` a literal character.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(try_from = "Vec<String>")]
pub struct Globs {
    /// The globs as written.
    pub globs: Vec<String>,
    /// Shared by its copies: each copy of a matcher would keep a search's memory of its own.
    held: Arc<[GlobMatcher]>,
}

impl Globs {
    /// The patterns `globs`; the first that is none is the error.
    pub fn new(globs: Vec<String>) -> Result<Globs, globset::Error> {
        let held = globs.iter().map(|g| matcher(g)).collect::<Result<_, _>>()?;
        Ok(Globs { globs, held })
    }

    /// Those of them that match one of `paths`, as written.
    pub fn matching<'g>(&'g self, paths: &[String]) -> impl Iterator<Item = &'g str> {
        let paths: Vec<String> = paths.iter().map(|path| posix(path)).collect();
        let written = self.globs.iter().zip(self.held.iter());
        written
            .filter(move |(_, held)| paths.iter().any(|path| held.is_match(path)))
            .map(|(glob, _)| glob.as_str())
    }

    /// Whether one of them matches `path`.
    pub fn holds(&self, path: &str) -> bool {
        let path = posix(path);
        self.held.iter().any(|g| g.is_match(&path))
    }
}

impl TryFrom<Vec<String>> for Globs {
    type Error = globset::Error;

    fn try_from(globs: Vec<String>) -> Result<Globs, globset::Error> {
        Globs::new(globs)
    }
}

/// Paths a row names: those one of its globs matches and none of its globs after a `!` does.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(try_from = "Vec<String>")]
pub(crate) struct Paths {
    held: Globs,
    left_out: Globs,
}

impl TryFrom<Vec<String>> for Paths {
    type Error = globset::Error;

    fn try_from(globs: Vec<String>) -> Result<Paths, globset::Error> {
        let (left_out, held): (Vec<String>, Vec<String>) = globs.into_iter().partition(|glob| glob.starts_with('!'));
        Ok(Paths {
            held: Globs::new(held)?,
            left_out: Globs::new(left_out.iter().map(|glob| glob[1..].to_owned()).collect())?,
        })
    }
}

impl Paths {
    /// Whether they hold `path`.
    pub(crate) fn hold(&self, path: &str) -> bool {
        self.held.holds(path) && !self.left_out.holds(path)
    }
}

/// A path as `PurePosixPath` reads it: no empty segments, no `.` segments, no trailing `/`.
fn posix(path: &str) -> String {
    let lead = if path.starts_with("//") && !path.starts_with("///") {
        "//"
    } else if path.starts_with('/') {
        "/"
    } else {
        ""
    };
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    format!("{lead}{}", segments.join("/"))
}
