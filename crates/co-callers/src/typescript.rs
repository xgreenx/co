//! The index of JavaScript and TypeScript, by `scip-typescript`, which starts nothing of the project and needs none of its
//! packages. It runs in the fence where the system has one; other people's code is read there alone.

use crate::{
    Bounds,
    Files,
    Index,
    Reader,
    Whose,
    fence::{
        Fence,
        FenceError,
        May,
        Runs,
    },
    fenced::Written as _,
    script::is_script,
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    Refusal,
    RunError,
};
use serde::Serialize;
use std::{
    fs::{
        self,
        File,
    },
    io::{
        self,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
    time::{
        Duration,
        Instant,
    },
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

/// The program where it is installed, each path without links.
struct Installed {
    /// What runs it.
    node: PathBuf,
    /// Its script.
    script: PathBuf,
}

impl Installed {
    /// The one that the `PATH` of this process finds; none where it has not both. A relative entry starts at `folder`.
    fn find(folder: &Path) -> Option<Installed> {
        let env = Env::current();
        let find = |name| env.which_real(name, folder)?.canonicalize().ok();
        Some(Installed {
            node: find("node")?,
            script: find(INDEXER)?,
        })
    }

    /// The folders that hold node and the script with the packages it needs.
    fn folders(&self) -> Vec<PathBuf> {
        let node = self.node.ancestors().nth(2);
        let packages = self
            .script
            .ancestors()
            .find(|folder| folder.ends_with("node_modules"))
            .or_else(|| self.script.parent());
        node.into_iter()
            .chain(packages)
            .map(Path::to_owned)
            .collect()
    }
}

/// What runs the program in a fence.
struct Inside<'f> {
    installed: &'f Installed,
    runs: Runs<'f>,
}

impl CommandRunner for Inside<'_> {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let path = |path: &Path| path.to_string_lossy().into_owned();
        let words = command.argv().iter().skip(1).cloned();
        let lead = [path(&self.installed.node), path(&self.installed.script)];
        self.runs
            .run(&command.clone().with_argv(lead.into_iter().chain(words)))
    }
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
    /// The fence around the program and where that lies. None where our own code is read and there is no fence, or no
    /// program that it could go around.
    fn fence(&self, at: &Files<'_>) -> Result<Option<(Fence, Installed)>, Refusal> {
        let bounds = match self.whose {
            Whose::Ours => Bounds::default(),
            Whose::Others(bounds) => bounds,
        };
        let refused = |error: FenceError| Refusal::new(error.to_string());
        let Some(installed) = Installed::find(self.folder) else {
            return match self.whose {
                Whose::Ours => Ok(None),
                Whose::Others(_) => {
                    Err(Refusal::new(format!("`{INDEXER}` is not installed")))
                }
            };
        };
        let real = |path: &Path| {
            path.canonicalize()
                .map_err(|error| Refusal::new(format!("{}: {error}", path.display())))
        };
        let (folder, code) = (real(self.folder)?, real(at.clone)?);
        let stands =
            Fence::around(&folder, vec![code], (bounds, Instant::now()), at.runner);
        match stands {
            Ok(fence) => Ok(Some((fence, installed))),
            Err(FenceError::NoSandbox(_)) if self.whose == Whose::Ours => Ok(None),
            Err(error) => Err(refused(error)),
        }
    }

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
        // The project may have a link of this name, which leads anywhere.
        ours.leave().map_err(failed(&ours))?;
        File::create_new(&ours)
            .and_then(|mut file| file.write_all(&text))
            .map_err(failed(&ours))?;
        let scip = self.folder.join("scripts.scip");
        scip.leave().map_err(failed(&scip))?;
        let words = [
            INDEXER,
            "index",
            "--no-progress-bar",
            "--output",
            &scip.display().to_string(),
            OURS,
        ]
        .map(str::to_owned);
        let command = Command::new(words, LONGEST).cwd(at.clone);
        let ran = match self.fence(at)? {
            None => at.runner.run(&command),
            Some((fence, installed)) => {
                let may = May {
                    starts: installed.folders(),
                    file: Some(scip.clone()),
                    ..May::default()
                };
                let inside = Inside {
                    installed: &installed,
                    runs: fence.lets(may, at.runner),
                };
                inside.run(&command.env(fence.env(&[])))
            }
        };
        fs::remove_file(&ours).map_err(failed(&ours))?;
        let ended = ran.map_err(|error| match error {
            RunError::Spawn { .. } => {
                Refusal::new(format!("`{INDEXER}` is not installed"))
            }
            error => error.into(),
        })?;
        let written = scip.bytes();
        if !ended.succeeded() && !with_own && self.whose != Whose::Ours {
            return Err(Refusal::new(format!("`{INDEXER}` does not read them")));
        }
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

    fn heads_whole(&self) -> bool {
        false
    }

    fn index(&self, at: &Files<'_>) -> Result<Index, Refusal> {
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
