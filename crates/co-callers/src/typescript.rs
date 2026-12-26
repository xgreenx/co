//! The index of JavaScript and TypeScript, by `scip-typescript`, which starts nothing of the project and needs none of its
//! packages.

use crate::{
    Files,
    Index,
    Reader,
    Whose,
    script::is_script,
};
use co_core::{
    Command,
    IfThere as _,
    Refusal,
    RunError,
};
use serde::Serialize;
use std::{
    fs,
    io,
    path::Path,
    time::Duration,
};

/// The program.
const INDEXER: &str = "scip-typescript";
/// How long it may take: 17 seconds for a project of 300 files.
const LONGEST: Duration = Duration::from_secs(10 * 60);
/// The project's own settings, at its top.
const SETTINGS: &str = "tsconfig.json";
/// Those that the program is given, beside them: paths in settings start at their folder.
const OURS: &str = "co-callers.tsconfig.json";

/// Reads scripts, with its files in a folder of its own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TypeScript<'t> {
    /// The folder.
    pub folder: &'t Path,
    /// Whose code it is.
    pub whose: Whose,
}

/// The settings that have the program read every script of a commit, where a project's own may leave some out.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Settings<'s> {
    /// The project's, which say how a name of a file is meant.
    #[serde(skip_serializing_if = "Option::is_none")]
    extends: Option<String>,
    compiler_options: Options,
    files: &'s [&'s str],
    include: [&'static str; 0],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    allow_js: bool,
    #[serde(flatten)]
    alone: Option<Alone>,
}

/// What a project says that has no settings.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Alone {
    jsx: &'static str,
    module: &'static str,
    module_resolution: &'static str,
    target: &'static str,
}

impl Alone {
    const USUAL: Alone = Alone {
        jsx: "preserve",
        module: "esnext",
        module_resolution: "bundler",
        target: "esnext",
    };
}

impl TypeScript<'_> {
    /// What the program writes of `files` in the checkout `code`, by the project's settings where `with_own`; none where it
    /// can't read those.
    fn written(
        &self,
        at: &Files<'_>,
        files: &[&str],
        with_own: bool,
    ) -> Result<Option<Vec<u8>>, Refusal> {
        let failed = |path: &Path| {
            let path = path.display().to_string();
            move |error: io::Error| Refusal::new(format!("{path}: {error}"))
        };
        let settings = Settings {
            extends: with_own.then(|| format!("./{SETTINGS}")),
            compiler_options: Options {
                allow_js: true,
                alone: (!with_own).then_some(Alone::USUAL),
            },
            files,
            include: [],
        };
        let ours = at.clone.join(OURS);
        let text = serde_json::to_vec(&settings)
            .map_err(|error| Refusal::new(format!("{OURS}: {error}")))?;
        fs::write(&ours, text).map_err(failed(&ours))?;
        let scip = self.folder.join("scripts.scip");
        fs::remove_file(&scip).if_there().map_err(failed(&scip))?;
        let words = [
            INDEXER,
            "index",
            "--no-progress-bar",
            "--output",
            &scip.display().to_string(),
            OURS,
        ]
        .map(str::to_owned);
        let ran = at.runner.run(&Command::new(words, LONGEST).cwd(at.clone));
        fs::remove_file(&ours).map_err(failed(&ours))?;
        let ended = ran.map_err(|error| match error {
            RunError::Spawn { .. } => {
                Refusal::new(format!("`{INDEXER}` is not installed"))
            }
            error => error.into(),
        })?;
        let written = fs::read(&scip).if_there().map_err(failed(&scip))?;
        if !ended.succeeded() && !with_own {
            let said = ended.said();
            let why = said.lines().next().unwrap_or("it ended without a word");
            return Err(Refusal::new(format!("`{INDEXER}`: {why}")));
        }
        Ok(written.filter(|bytes| ended.succeeded() && !bytes.is_empty()))
    }
}

impl Reader for TypeScript<'_> {
    fn reads(&self, paths: &[String]) -> bool {
        // A page or a tool of another project's has scripts too, and nothing that says how they belong together.
        paths
            .iter()
            .any(|path| path == SETTINGS || path == "package.json")
            && paths.iter().any(|path| is_script(path))
    }

    fn index(&self, at: &Files<'_>) -> Result<Index, Refusal> {
        if self.whose.is_others() {
            // The fence holds the toolchain of Rust alone.
            return Err(Refusal::new(
                "no fence is there for the scripts of other people",
            ));
        }
        let paths = at.paths()?;
        let files: Vec<&str> = paths
            .iter()
            .map(String::as_str)
            .filter(|path| is_script(path))
            .collect();
        let has_own = paths.iter().any(|path| path == SETTINGS);
        let own = match has_own {
            true => self.written(at, &files, true)?,
            false => None,
        };
        let scip = match own {
            Some(scip) => scip,
            None => self
                .written(at, &files, false)?
                .ok_or_else(|| Refusal::new(format!("`{INDEXER}` wrote nothing")))?,
        };
        Ok(Index::of(at.clone, at.commit.clone(), &scip, at.runner)?)
    }
}
