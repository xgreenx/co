//! The index of JavaScript and TypeScript and what our lints find in them. A script of ours asks the compiler of TypeScript,
//! which starts nothing of the project and needs none of its packages.

use crate::{
    BuildError,
    Files,
    Index,
    NoPart,
    Reader,
    Whose,
    checkout::{
        CHECKOUT,
        CheckoutError,
    },
    fence::{
        Fence,
        May,
    },
    index::Cut as _,
    lints::{
        Lints,
        Module,
        Place,
        Places,
    },
    rules::Rules,
    scip::{
        Document,
        Occurrence,
    },
    script::{
        holds_code,
        is_script,
    },
    testcode::TestFiles,
};
use co_core::{
    Command,
    CommandRunner as _,
    IfThere as _,
    RunError,
};
use rustix::process::Signal;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::BTreeSet,
    env,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    time::{
        Duration,
        Instant,
    },
};

/// The script.
const SCRIPT: &str = include_str!("typescript.mjs");
/// How long it may take: 5 seconds for a project of 300 files.
const LONGEST: Duration = Duration::from_secs(5 * 60);
/// The signals by which others stop a program. By any other it ends itself, as `node` does whose memory is full, and would
/// again.
const STOPS: [i32; 4] = [
    Signal::HUP.as_raw(),
    Signal::INT.as_raw(),
    Signal::KILL.as_raw(),
    Signal::TERM.as_raw(),
];
/// The files that make the scripts below them one project.
const PROJECT: [&str; 2] = ["package.json", "tsconfig.json"];
/// The most bytes that the script may tell.
const MOST_TOLD: u64 = 64 << 20;
/// Where Homebrew keeps its packages.
const HOMEBREW: [&str; 2] = ["/opt/homebrew/Cellar", "/opt/homebrew/opt"];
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
    pub const VERSION: &str = "7.1.2";

    /// The folder that holds `node` and `node_modules/typescript`: the one that `CO_TYPESCRIPT` names, else the one of the
    /// user whose home is `home`.
    pub fn place(home: &Path) -> PathBuf {
        env::var_os(PLACE)
            .map_or_else(|| home.join(".local/share/co-typescript"), PathBuf::from)
    }

    /// That `why`, for want of one of `absent`, with the command that brings all of them to `place`.
    fn lacking<const N: usize>(place: &Path, why: &str, absent: [PathBuf; N]) -> NoPart {
        let at = place.display();
        let version = ScriptPrograms::VERSION;
        NoPart::not_installed(
            format!(
                "{why}; `npm install --prefix \"{at}\" --ignore-scripts typescript@{version} && ln -sfn \"$(command -v node)\" \
                 \"{at}/node\"` brings it"
            ),
            absent,
        )
    }

    /// What of them is not in `place`, in a sentence without its full stop; none where all are.
    pub fn lacks(place: &Path) -> Result<Option<String>, NoPart> {
        let found = ScriptPrograms::found(place)
            .and_then(|(_, typescript)| ScriptPrograms::own(place, &typescript));
        match found {
            Ok(_) => Ok(None),
            Err(NoPart::NotInstalled { why, .. }) => Ok(Some(why)),
            Err(why) => Err(why),
        }
    }

    /// `node` and the package `typescript` of `place`.
    fn found(place: &Path) -> Result<(PathBuf, PathBuf), NoPart> {
        let found = |name: &str| {
            let path = place.join(name);
            let found = path.canonicalize().if_there().map_err(failed(&path))?;
            found.ok_or_else(|| {
                let why = format!("{} is not there", path.display());
                ScriptPrograms::lacking(place, &why, [path])
            })
        };
        let node = found("node")?;
        let typescript = found("node_modules/typescript")?;
        let says = typescript.join("package.json");
        let text = fs::read(&says).map_err(failed(&says))?;
        let Package { version } = serde_json::from_slice(&text)
            .map_err(|error| NoPart::ForNow(format!("{}: {error}", says.display())))?;
        if version != ScriptPrograms::VERSION {
            let why = format!(
                "`typescript` {} is not there: {} holds {version}",
                ScriptPrograms::VERSION,
                place.display()
            );
            return Err(ScriptPrograms::lacking(place, &why, []));
        }
        Ok((node, typescript))
    }

    /// The folder of TypeScript's own program, a package for each kind of machine, beside the package `typescript` of `place`.
    fn own(place: &Path, typescript: &Path) -> Result<PathBuf, NoPart> {
        let beside = typescript.with_file_name("@typescript");
        beside.canonicalize().map_err(|error| {
            let why = format!("{}: {error}", beside.display());
            ScriptPrograms::lacking(place, &why, [beside.clone()])
        })
    }

    /// Those of `place`, with the script in `folder`.
    fn of(place: &Path, folder: &Path) -> Result<ScriptPrograms, NoPart> {
        let (node, typescript) = ScriptPrograms::found(place)?;
        let script = folder.join("typescript.mjs");
        fs::write(&script, SCRIPT).map_err(failed(&script))?;
        Ok(ScriptPrograms {
            node,
            typescript,
            script,
        })
    }

    /// What starts: `node`, and TypeScript's own program, both of `place`.
    fn started(&self, place: &Path) -> Result<Vec<PathBuf>, NoPart> {
        let beside = ScriptPrograms::own(place, &self.typescript)?;
        let mut starts = vec![self.node.clone(), beside];
        // Homebrew's `node` has its libraries in other packages.
        if self.node.starts_with(HOMEBREW[0]) {
            starts.extend(HOMEBREW.map(PathBuf::from));
        }
        Ok(starts)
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
        let folder = self.folder.canonicalize().map_err(failed(self.folder))?;
        let programs = ScriptPrograms::of(self.place, &folder)?;
        let code = folder.join(CHECKOUT);
        at.lay(&code, self.whose).map_err(|error| match error {
            CheckoutError::Git(refused) => refused.into(),
            error => NoPart::ForNow(error.to_string()),
        })?;
        let paths = at.paths()?;
        let told = folder.join("told");
        fs::remove_dir_all(&told)
            .if_there()
            .map_err(failed(&told))?;
        fs::create_dir(&told).map_err(failed(&told))?;
        let facts = told.join("scripts.json");
        let words = [
            &programs.node,
            &programs.script,
            &programs.typescript,
            &code,
            &facts,
        ];
        let words = words.map(|word| word.display().to_string());
        // The error may quote a file of theirs.
        let unquoted = |error| match error {
            NoPart::InCommit(_) if self.whose.is_others() => {
                NoPart::InCommit("its names and rules make no index".to_owned())
            }
            error => error,
        };
        let rules = Rules::at(at).map_err(|error| unquoted(error.into()))?;
        let tests = TestFiles::of(&rules);
        let given = Given {
            paths: &paths,
            tests: paths.iter().filter(|path| tests.hold(path)).collect(),
            modules: [&rules.module, Module::public()],
        };
        let given = serde_json::to_vec(&given)
            .map_err(|error| NoPart::ForNow(format!("the paths: {error}")))?;
        let command = Command::new(words, LONGEST).cwd(&folder).input(given);
        let ran = match self.whose.bounds() {
            None => at.runner.run(&command),
            Some(bounds) => {
                let reads = vec![
                    programs.typescript.clone(),
                    programs.script.clone(),
                    code.clone(),
                ];
                let within = (self.whose.wall(), bounds, Instant::now());
                let fence = Fence::around(&folder, reads, within, at.runner)
                    .map_err(|error| NoPart::ForNow(error.to_string()))?;
                let may = May {
                    starts: programs.started(self.place)?,
                    writes: vec![told],
                    ..May::default()
                };
                let mut env = fence.env(&[]);
                // Else `node` ends at the settings of its OpenSSL, which the fence keeps closed.
                env.0.insert("OPENSSL_CONF".into(), "/dev/null".into());
                let command = command.env(env);
                fence.lets(may, at.runner).run(&command)
            }
        };
        let ended = ran.map_err(|error| match error {
            RunError::Spawn { .. } => NoPart::ForNow(error.to_string()),
            // It took too long, and would again.
            error => NoPart::InCommit(error.to_string()),
        })?;
        if ended.signal.is_some_and(|signal| STOPS.contains(&signal)) {
            return Err(NoPart::ForNow("`node` was stopped".to_owned()));
        }
        if !ended.succeeded() {
            let said = ended.said();
            // `node` prints the place in the script before the error, and what starts it says one line of its own.
            let mut lines = said.lines().filter(|line| !line.trim().is_empty());
            let why = lines
                .clone()
                .find(|line| line.contains("Error") || line.contains("FATAL ERROR"))
                .or_else(|| lines.next_back());
            let mut why = why.unwrap_or("`node` ended without a word").to_owned();
            if self.whose.is_others() {
                why.cut();
            }
            return Err(NoPart::InCommit(why));
        }
        // A link would have a file of ours read in its place.
        let is_told = fs::symlink_metadata(&facts)
            .is_ok_and(|facts| facts.is_file() && facts.len() <= MOST_TOLD);
        if !is_told {
            return Err(NoPart::InCommit(
                "the script told nothing, or too much".to_owned(),
            ));
        }
        let text = fs::read(&facts).map_err(failed(&facts))?;
        let told: Told = serde_json::from_slice(&text).map_err(|error| {
            let error = format!("{}: {error}", facts.display());
            match self.whose.is_others() {
                true => NoPart::InCommit("the script told another form".to_owned()),
                false => NoPart::ForNow(error),
            }
        })?;
        let read = paths.into_iter().filter(|path| !told.unread.contains(path));
        let read: BTreeSet<String> = read.filter(|path| is_script(path)).collect();
        let documents = told.documents(&read).map_err(unquoted)?;
        let made = Index::of_documents(at.clone, at.commit.clone(), documents, at.runner);
        let mut index = made.map_err(|error| match error {
            BuildError::TooMuch => error.into(),
            error => unquoted(error.into()),
        })?;
        index.gaps.extend(told.gap());
        let linted = read.iter().filter(|path| holds_code(path)).cloned();
        index.lints = Some(Lints::of_scripts(Places::of(told.finds, linted.collect())));
        index.files = Some(read);
        Ok(index)
    }
}

/// What the script reads.
#[derive(Debug, Serialize)]
struct Given<'g> {
    /// Each path of the commit.
    paths: &'g [String],
    /// Those among them that are tests.
    tests: Vec<&'g String>,
    /// The packages that are known: the project's own rows, which go first, and ours.
    modules: [&'g [Module]; 2],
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
    /// The settings files that do not read whole.
    broken: BTreeSet<String>,
}

impl Told {
    /// What the settings that do not read whole may cost, in one line for them all.
    fn gap(&self) -> Option<String> {
        let first = self.broken.first()?;
        let more = match self.broken.len() - 1 {
            0 => String::new(),
            1 => ", nor does one more".to_owned(),
            more => format!(", nor do {more} more"),
        };
        Some(format!(
            "In JavaScript and TypeScript a call through an import may be missing: `{first}` does not read whole{more}."
        ))
    }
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
    /// The files that were `read` and their names, as an index is made of them.
    fn documents(&self, read: &BTreeSet<String>) -> Result<Vec<Document<'_>>, NoPart> {
        let named = |name: &Name| {
            let (line, column, symbol, defines) = match *name {
                Name::Declares(line, column, symbol, first, last) => {
                    (line, column, symbol, Some(first..=last))
                }
                Name::Means(line, column, symbol) => (line, column, symbol, None),
            };
            let symbol = self.symbols.get(symbol).ok_or_else(|| {
                NoPart::InCommit(format!("the script told no name {symbol}"))
            })?;
            Ok(Occurrence {
                line,
                column,
                symbol,
                defines,
            })
        };
        let files = self.files.iter().filter(|named| read.contains(&named.file));
        let files = files.map(|Named { file, names }| {
            let names = names.iter().map(named).collect::<Result<_, NoPart>>()?;
            Ok(Document {
                file,
                names,
                parts: Vec::new(),
            })
        });
        files.collect()
    }
}
