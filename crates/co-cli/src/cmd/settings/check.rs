//! `co settings check`: all that is wrong in a checkout's settings and texts, each on a line of its own.

use std::fmt;
use std::path::Path;

use co_core::{Build, Refusal};

use super::expected::{Expected, FILE, Ground};

/// What a check found; empty where all is well.
#[derive(Debug, Default)]
pub struct Found(Vec<String>);

impl Found {
    /// What is wrong in the checkout `root`.
    pub fn at(root: &Path) -> Result<Found, Refusal> {
        let root = root
            .canonicalize()
            .map_err(|e| Refusal::new(format!("{}: {e}", root.display())))?;
        let mut found = Found::default();
        found.expect(&root);
        Ok(found)
    }

    /// Whether nothing is wrong.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Asks each line of [`FILE`].
    fn expect(&mut self, root: &Path) {
        let lines: Expected = match Build::at(root.join("build")).read(FILE) {
            Ok(lines) => lines,
            Err(e) => return self.0.push(format!("build/{FILE}: {e}")),
        };
        match Ground::of(root) {
            Ok(ground) => self.0.extend(lines.unmet(&ground).iter().map(ToString::to_string)),
            Err(why) => self.0.push(why.to_string()),
        }
    }
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|line| writeln!(f, "- {line}"))
    }
}
