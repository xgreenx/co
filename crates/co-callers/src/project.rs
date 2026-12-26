//! What scip-typescript is given to read every script of a commit: a `tsconfig.json` of its own names some alone.

use crate::{
    script,
    texts::Files,
};
use co_core::RunError;
use serde::Serialize;

/// The settings that the repository's compiler reads.
const OWN: &str = "tsconfig.json";

/// The settings of an indexer that reads each script of a commit.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    /// The repository's own settings, for how its paths and types are found.
    #[serde(skip_serializing_if = "Option::is_none")]
    extends: Option<String>,
    compiler_options: Options,
    files: Vec<String>,
    include: [String; 0],
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    allow_js: bool,
    jsx: &'static str,
}

impl Project {
    /// The one for the commit of `files`, which stands in a file at the top of the clone.
    pub fn of(files: &Files<'_>) -> Result<Project, RunError> {
        let paths = files.paths()?;
        let own = paths.iter().any(|path| path == OWN);
        let scripts = paths.into_iter().filter(|path| script::is_script(path));
        Ok(Project {
            extends: own.then(|| format!("./{OWN}")),
            compiler_options: Options {
                allow_js: true,
                jsx: "preserve",
            },
            files: scripts.map(|path| format!("./{path}")).collect(),
            include: [],
        })
    }
}
