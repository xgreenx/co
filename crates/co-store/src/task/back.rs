//! The files that an approve names, whose change brings the request back to its reviewer.

use co_core::Globs;

/// Those files, as the approve writes them: each entry the path of a file or a pattern.
#[derive(Clone, Debug)]
pub struct BackFiles<'v> {
    written: &'v [String],
    /// None where one of them no longer reads as a pattern: every file is meant then.
    globs: Option<Globs>,
}

impl<'v> BackFiles<'v> {
    /// The files that `written` names.
    pub fn of(written: &'v [String]) -> BackFiles<'v> {
        BackFiles {
            written,
            globs: Globs::new(written.to_vec()).ok(),
        }
    }

    /// Whether `file` is one of them: by its own path, which may hold a pattern's characters, or by a pattern.
    pub fn hold(&self, file: &str) -> bool {
        self.written.iter().any(|entry| entry == file)
            || self.globs.as_ref().is_none_or(|globs| globs.holds(file))
    }
}
