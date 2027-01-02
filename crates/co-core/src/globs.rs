//! The path globs a review rule of routing.toml names files by.

use std::sync::{
    Arc,
    OnceLock,
};

use globset::{
    Glob,
    GlobBuilder,
    GlobMatcher,
};
use serde::{
    Deserialize,
    Serialize,
};

/// A path glob: `*` stays within one segment, and a backslash is a character. Its matcher takes far longer to build than
/// the glob to read, so the first path that it is asked for builds it.
#[derive(Debug)]
struct Matcher {
    glob: Glob,
    built: OnceLock<GlobMatcher>,
}

impl Matcher {
    fn of(glob: &str) -> Result<Matcher, globset::Error> {
        let glob = GlobBuilder::new(glob)
            .literal_separator(true)
            .backslash_escape(false)
            .build()?;
        Ok(Matcher {
            glob,
            built: OnceLock::new(),
        })
    }

    fn holds(&self, path: &str) -> bool {
        self.built
            .get_or_init(|| self.glob.compile_matcher())
            .is_match(path)
    }
}

/// Path patterns: `*` stays within one segment and `**` spans any number of them. Each matches as written, a leading
/// `!` a literal character.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(try_from = "Vec<String>", into = "Vec<String>")]
pub struct Globs {
    /// The globs as written.
    pub globs: Vec<String>,
    /// Shared by its copies: each copy of a matcher would keep a search's memory of its own.
    held: Arc<[Matcher]>,
}

/// Two are the same as written.
impl PartialEq for Globs {
    fn eq(&self, other: &Globs) -> bool {
        self.globs == other.globs
    }
}

impl Eq for Globs {}

impl From<Globs> for Vec<String> {
    fn from(globs: Globs) -> Vec<String> {
        globs.globs
    }
}

impl Globs {
    /// The patterns `globs`; the first that is none is the error.
    pub fn new(globs: Vec<String>) -> Result<Globs, globset::Error> {
        let held = globs
            .iter()
            .map(|g| Matcher::of(g))
            .collect::<Result<_, _>>()?;
        Ok(Globs { globs, held })
    }

    /// Whether one of them matches `path`.
    pub fn holds(&self, path: &str) -> bool {
        let path = posix(path);
        self.held.iter().any(|glob| glob.holds(&path))
    }

    /// Whether one of them matches `path`, or can match a path below it where it is a folder.
    pub fn reach(&self, path: &str) -> bool {
        self.holds(path)
            || self
                .globs
                .iter()
                .any(|glob| reaches_into(glob, &posix(path)))
    }
}

/// Whether `glob` can match a path below `folder`. One whose braces hold a `/` is taken to.
fn reaches_into(glob: &str, folder: &str) -> bool {
    let mut globs = glob.split('/');
    for segment in folder.split('/').filter(|segment| !segment.is_empty()) {
        match globs.next() {
            None => return false,
            Some("**") => return true,
            Some(one) if !one.contains(['*', '?', '[', ']', '{', '}', '\\']) => {
                if one != segment {
                    return false;
                }
            }
            Some(one) => match Matcher::of(one) {
                Ok(one) if !one.holds(segment) => return false,
                Ok(_) => {}
                Err(_) => return true,
            },
        }
    }
    globs.next().is_some()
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
        let (left_out, held): (Vec<String>, Vec<String>) =
            globs.into_iter().partition(|glob| glob.starts_with('!'));
        Ok(Paths {
            held: Globs::new(held)?,
            left_out: Globs::new(
                left_out.iter().map(|glob| glob[1..].to_owned()).collect(),
            )?,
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
    let segments: Vec<&str> = path
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    format!("{lead}{}", segments.join("/"))
}
