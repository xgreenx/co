//! The path globs a review rule of routing.toml names files by.

use globset::{GlobBuilder, GlobMatcher};

/// A path glob's matcher: `*` stays within one segment, and a backslash is a character.
fn matcher(glob: &str) -> Result<GlobMatcher, globset::Error> {
    GlobBuilder::new(glob)
        .literal_separator(true)
        .backslash_escape(false)
        .build()
        .map(|g| g.compile_matcher())
}

/// Path patterns: `*` stays within one segment and `**` spans any number of them. Each matches as written, a leading
/// `!` a literal character, as Python's `PurePosixPath.full_match` reads it.
#[derive(Clone, Debug, Default)]
pub struct Globs {
    /// The globs as written.
    pub globs: Vec<String>,
    held: Vec<GlobMatcher>,
}

impl Globs {
    pub(crate) fn new(globs: Vec<String>) -> Result<Globs, globset::Error> {
        let held = globs.iter().map(|g| matcher(g)).collect::<Result<_, _>>()?;
        Ok(Globs { globs, held })
    }

    /// Whether one of them matches `path`.
    pub fn holds(&self, path: &str) -> bool {
        let path = posix(path);
        self.held.iter().any(|g| g.is_match(&path))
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
