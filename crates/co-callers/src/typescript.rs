//! The index of JavaScript and TypeScript and what our lints find in them. A script of ours asks the compiler of TypeScript,
//! which starts nothing of the project and needs none of its packages.

use crate::{
    Files,
    Index,
    NoPart,
    Reader,
    Whose,
    lints::{
        Lints,
        Place,
        Scripts,
    },
    scip::{
        Document,
        Occurrence,
    },
    script::{
        holds_code,
        is_script,
    },
};
use co_core::{
    Command,
    IfThere as _,
    RunError,
};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    env,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

/// The script.
const SCRIPT: &str = include_str!("typescript.mjs");
/// How long it may take: 5 seconds for a project of 300 files.
const LONGEST: Duration = Duration::from_secs(5 * 60);
/// The files that make the scripts below them one project.
const PROJECT: [&str; 2] = ["package.json", "tsconfig.json"];
/// The variable that names the folder of the programs.
const PLACE: &str = "CO_TYPESCRIPT";

/// The programs that read scripts, each at a path without links.
#[derive(Clone, Debug)]
pub struct ScriptPrograms {
    /// `node`.
    node: PathBuf,
    /// The folder of the package `typescript`. Its own program stands in `@typescript/` beside it.
    typescript: PathBuf,
    /// Our script.
    script: PathBuf,
}

/// What a package says of itself.
#[derive(Deserialize)]
struct Package {
    version: String,
}

impl ScriptPrograms {
    /// The only version of `typescript` whose answers the script knows.
    const VERSION: &str = "7.1.2";

    /// The folder that holds `node` and `node_modules/typescript`: the one that `CO_TYPESCRIPT` names, else the one of the
    /// user whose home is `home`.
    pub fn place(home: &Path) -> PathBuf {
        env::var_os(PLACE)
            .map_or_else(|| home.join(".local/share/co-typescript"), PathBuf::from)
    }

    /// Those of `place`, with the script in `folder`.
    fn of(place: &Path, folder: &Path) -> Result<ScriptPrograms, NoPart> {
        let found = |name: &str| {
            let path = place.join(name);
            let found = path.canonicalize().if_there().map_err(failed(&path))?;
            found.ok_or_else(|| {
                NoPart::NotInstalled(format!("{} is not there", path.display()))
            })
        };
        let node = found("node")?;
        let typescript = found("node_modules/typescript")?;
        let says = typescript.join("package.json");
        let text = fs::read(&says).map_err(failed(&says))?;
        let Package { version } = serde_json::from_slice(&text)
            .map_err(|error| NoPart::ForNow(format!("{}: {error}", says.display())))?;
        if version != ScriptPrograms::VERSION {
            return Err(NoPart::NotInstalled(format!(
                "`typescript` {} is not there: {} holds {version}",
                ScriptPrograms::VERSION,
                place.display()
            )));
        }
        let script = folder.join("typescript.mjs");
        fs::write(&script, SCRIPT).map_err(failed(&script))?;
        Ok(ScriptPrograms {
            node,
            typescript,
            script,
        })
    }
}

/// Of a path, what its error hinders now.
fn failed(path: &Path) -> impl FnOnce(io::Error) -> NoPart {
    let path = path.display().to_string();
    move |error| NoPart::ForNow(format!("{path}: {error}"))
}

/// Reads scripts, with its files in a folder of its own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TypeScript<'t> {
    /// The folder.
    pub(crate) folder: &'t Path,
    /// Where its programs are.
    pub(crate) place: &'t Path,
    /// Whose code it is.
    pub(crate) whose: Whose,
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
        let programs = ScriptPrograms::of(self.place, self.folder)?;
        let code = self.folder.join("code");
        at.lay(&code, self.whose)
            .map_err(|error| NoPart::ForNow(error.to_string()))?;
        let paths = at.paths()?;
        let facts = self.folder.join("scripts.json");
        fs::remove_file(&facts).if_there().map_err(failed(&facts))?;
        let words = [
            &programs.node,
            &programs.script,
            &programs.typescript,
            &code,
            &facts,
        ];
        let words = words.map(|word| word.display().to_string());
        let given = serde_json::to_vec(&paths)
            .map_err(|error| NoPart::ForNow(format!("the paths: {error}")))?;
        let command = Command::new(words, LONGEST).cwd(self.folder).input(given);
        let ended = at.runner.run(&command).map_err(|error| match error {
            RunError::Spawn { .. } => NoPart::ForNow(error.to_string()),
            // It took too long, and would again.
            error => NoPart::InCommit(error.to_string()),
        })?;
        if ended.code.is_none() {
            return Err(NoPart::ForNow("`node` was killed".to_owned()));
        }
        if !ended.succeeded() {
            let said = ended.said();
            // `node` prints the place in the script before the error.
            let mut lines = said.lines();
            let why = lines.find(|line| line.contains("Error"));
            return Err(NoPart::InCommit(
                why.unwrap_or("`node` ended without a word").to_owned(),
            ));
        }
        let text = fs::read(&facts).map_err(failed(&facts))?;
        let told: Told = serde_json::from_slice(&text)
            .map_err(|error| NoPart::ForNow(format!("{}: {error}", facts.display())))?;
        let read = paths.into_iter().filter(|path| !told.unread.contains(path));
        let read: BTreeSet<String> = read.filter(|path| is_script(path)).collect();
        let mut index = Index::of_documents(
            at.clone,
            at.commit.clone(),
            told.documents()?,
            at.runner,
        )?;
        let linted = read.iter().filter(|path| holds_code(path)).cloned();
        index.lints = Some(Lints::of_scripts(Scripts::of(told.finds, linted.collect())));
        index.files = Some(read);
        Ok(index)
    }
}

/// What the script writes.
#[derive(Debug, Deserialize)]
struct Told {
    /// What the names mean, each as SCIP writes it.
    symbols: Vec<String>,
    files: Vec<Named>,
    finds: Vec<Place>,
    /// The scripts that the compiler gave nothing of.
    unread: BTreeSet<String>,
}

/// The names in a script.
#[derive(Debug, Deserialize)]
struct Named {
    file: String,
    names: Vec<Name>,
}

/// A name: its line, from 1, its column, from 0, and the number of what it means.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
enum Name {
    /// With the first and the last line of what it declares.
    Declares(u32, u32, usize, u32, u32),
    Means(u32, u32, usize),
}

impl Told {
    /// The files and their names, as an index is made of them.
    fn documents(&self) -> Result<Vec<Document<'_>>, NoPart> {
        let named = |name: &Name| {
            let (line, column, symbol, defines) = match *name {
                Name::Declares(line, column, symbol, first, last) => {
                    (line, column, symbol, Some(first..=last))
                }
                Name::Means(line, column, symbol) => (line, column, symbol, None),
            };
            let symbol = self.symbols.get(symbol).ok_or_else(|| {
                NoPart::ForNow(format!("the script told no name {symbol}"))
            })?;
            Ok(Occurrence {
                line,
                column,
                symbol,
                defines,
            })
        };
        let files = self.files.iter().map(|Named { file, names }| {
            let names = names.iter().map(named).collect::<Result<_, NoPart>>()?;
            Ok(Document { file, names })
        });
        files.collect()
    }
}
