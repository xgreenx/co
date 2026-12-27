//! The index of JavaScript and TypeScript, by `scip-typescript`, which starts nothing of the project and needs none of its
//! packages.

use crate::{
    Files,
    Index,
    NoPart,
    Reader,
    Whose,
    script::is_script,
};
use co_core::{
    Command,
    IfThere as _,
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
/// How `env` ends where it finds no program of the name.
const NO_PROGRAM: i32 = 127;
/// The project's own settings, at its top.
const SETTINGS: &str = "tsconfig.json";
/// The files that make the scripts below them one project.
const PROJECT: [&str; 2] = ["package.json", SETTINGS];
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
    /// Whether `paths`, those of a commit, hold a project of scripts, at the top or in a folder. A page or a tool of another
    /// project's has scripts too, and nothing that says how they belong together.
    pub(crate) fn is_among(paths: &[String]) -> bool {
        let folders = paths.iter().filter_map(|path| {
            let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
            PROJECT.contains(&name).then_some(folder)
        });
        let folders: Vec<&str> = folders.collect();
        paths.iter().filter(|path| is_script(path)).any(|path| {
            folders.iter().any(|folder| {
                folder.is_empty()
                    || path
                        .strip_prefix(folder)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
        })
    }

    /// What the program writes of `files` in the checkout `code`, by the project's settings where `with_own`; none where it
    /// can't read those.
    fn written(
        &self,
        at: &Files<'_>,
        files: &[&str],
        with_own: bool,
    ) -> Result<Option<Vec<u8>>, NoPart> {
        let failed = |path: &Path| {
            let path = path.display().to_string();
            move |error: io::Error| NoPart::ForNow(format!("{path}: {error}"))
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
            .map_err(|error| NoPart::ForNow(format!("{OURS}: {error}")))?;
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
                NoPart::NotInstalled(format!("`{INDEXER}` is not installed"))
            }
            // It took too long, and would again.
            error => NoPart::InCommit(error.to_string()),
        })?;
        match ended.code {
            // It is a script of `node`, which `env` looks for.
            Some(NO_PROGRAM) => {
                return Err(NoPart::NotInstalled("`node` is not installed".to_owned()));
            }
            None => return Err(NoPart::ForNow(format!("`{INDEXER}` was killed"))),
            Some(_) => {}
        }
        let written = fs::read(&scip).if_there().map_err(failed(&scip))?;
        if !ended.succeeded() && !with_own {
            let said = ended.said();
            let why = said.lines().next().unwrap_or("it ended without a word");
            return Err(NoPart::InCommit(format!("`{INDEXER}`: {why}")));
        }
        Ok(written.filter(|bytes| ended.succeeded() && !bytes.is_empty()))
    }
}

impl Reader for TypeScript<'_> {
    fn reads(&self, paths: &[String]) -> bool {
        TypeScript::is_among(paths)
    }

    fn index(&self, at: &Files<'_>) -> Result<Index, NoPart> {
        if self.whose.is_others() {
            // The fence holds the toolchain of Rust alone.
            return Err(NoPart::InCommit(
                "no fence is there for the scripts of other people".to_owned(),
            ));
        }
        let code = self.folder.join("code");
        at.lay(&code, self.whose)
            .map_err(|error| NoPart::ForNow(error.to_string()))?;
        let there = Files {
            clone: &code,
            ..*at
        };
        let paths = at.paths()?;
        let files: Vec<&str> = paths
            .iter()
            .map(String::as_str)
            .filter(|path| is_script(path))
            .collect();
        let has_own = paths.iter().any(|path| path == SETTINGS);
        let own = match has_own {
            true => self.written(&there, &files, true)?,
            false => None,
        };
        let scip = match own {
            Some(scip) => scip,
            None => self
                .written(&there, &files, false)?
                .ok_or_else(|| NoPart::InCommit(format!("`{INDEXER}` wrote nothing")))?,
        };
        let mut index = Index::of(at.clone, at.commit.clone(), &scip, at.runner)?;
        index.files = Some(files.into_iter().map(str::to_owned).collect());
        Ok(index)
    }
}
