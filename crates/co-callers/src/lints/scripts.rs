//! What our lints find in JavaScript and TypeScript. A script of ours asks the compiler of TypeScript, which starts nothing
//! of the project and needs none of its packages.

use crate::{
    Files,
    Index,
    NoPart,
    Reader,
    Whose,
    fence::{
        Fence,
        May,
    },
    index::Cut as _,
    lints::Lints,
    script::holds_code,
    typescript::TypeScript,
};
use co_core::{
    Command,
    CommandRunner as _,
    IfThere as _,
    RunError,
};
use co_facts::Find;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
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
const SCRIPT: &str = include_str!("scripts.mjs");
/// How long it may take: 5 seconds for a project of 300 files.
const LONGEST: Duration = Duration::from_secs(5 * 60);
/// The lint whose place may stand in a file that the change leaves alone: the last use went from another one.
const UNUSED: &str = "unused-code";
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
        let script = folder.join("lints.mjs");
        fs::write(&script, SCRIPT).map_err(failed(&script))?;
        Ok(ScriptPrograms {
            node,
            typescript,
            script,
        })
    }

    /// What starts: `node`, and TypeScript's own program, which stands in a package for each kind of machine.
    fn started(&self) -> Result<Vec<PathBuf>, NoPart> {
        let beside = self.typescript.with_file_name("@typescript");
        let beside = beside.canonicalize().map_err(|error| {
            NoPart::NotInstalled(format!("{}: {error}", beside.display()))
        })?;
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

/// Reads scripts for the lints, with its files in a folder of its own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ScriptLints<'t> {
    /// The folder.
    pub(crate) folder: &'t Path,
    /// Where its programs are.
    pub(crate) place: &'t Path,
    /// Whose code it is.
    pub(crate) whose: Whose,
}

impl Reader for ScriptLints<'_> {
    fn reads(&self, paths: &[String]) -> bool {
        TypeScript::is_among(paths)
    }

    fn index(&self, at: &Files<'_>) -> Result<Index, NoPart> {
        let folder = self.folder.canonicalize().map_err(failed(self.folder))?;
        let programs = ScriptPrograms::of(self.place, &folder)?;
        let code = folder.join("code");
        at.lay(&code, self.whose)
            .map_err(|error| NoPart::ForNow(error.to_string()))?;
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
        let given = serde_json::to_vec(&paths)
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
                let within = (bounds, Instant::now());
                let fence = Fence::around(&folder, reads, within, at.runner)
                    .map_err(|error| NoPart::ForNow(error.to_string()))?;
                let may = May {
                    starts: programs.started()?,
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
        if ended.code.is_none() {
            return Err(NoPart::ForNow("`node` was killed".to_owned()));
        }
        if !ended.succeeded() {
            let said = ended.said();
            // `node` prints the place in the script before the error, and what starts it says one line of its own.
            let mut lines = said.lines().filter(|line| !line.trim().is_empty());
            let why = lines
                .clone()
                .find(|line| line.contains("Error"))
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
        Ok(Index::of_lints(
            at.commit.clone(),
            Lints::of_scripts(Scripts::of(told, &paths)),
        ))
    }
}

/// What the script writes.
#[derive(Debug, Deserialize)]
struct Told {
    finds: Vec<Place>,
    /// The scripts that the compiler gave nothing of.
    unread: BTreeSet<String>,
}

/// A place that a lint asks about, as the script tells it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Place {
    file: String,
    line: u32,
    lint: String,
    /// The names that it is about, such as the flags that stand for one state.
    of: Vec<String>,
    /// How large it is, such as the branches of a chain; none where its names say it all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    size: Option<u32>,
    says: String,
}

/// What the lints find in the scripts of a commit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Scripts {
    /// The files that were read.
    read: BTreeSet<String>,
    places: Vec<Place>,
}

impl Place {
    /// Whether it is no worse than `stood`, a place of the same lint: all its names were there, and it did not grow.
    fn is_within(&self, stood: &Place) -> bool {
        self.lint == stood.lint
            && self.size <= stood.size
            && self.of.iter().all(|name| stood.of.contains(name))
    }

    /// What it is known by in its file, the `times`th of its kind there.
    fn key(&self, times: u32) -> String {
        let mut key = self.of.join(" ");
        if let Some(size) = self.size {
            key.push_str(&format!(":{size}"));
        }
        if times > 1 {
            key.push_str(&format!(" {times}"));
        }
        key
    }
}

impl Scripts {
    fn of(told: Told, paths: &[String]) -> Scripts {
        let Told { mut finds, unread } = told;
        finds.sort_unstable();
        let read = paths
            .iter()
            .filter(|path| holds_code(path) && !unread.contains(*path));
        Scripts {
            read: read.cloned().collect(),
            places: finds,
        }
    }

    /// Whether the compiler read `file`.
    pub(crate) fn has_read(&self, file: &str) -> bool {
        self.read.contains(file)
    }

    /// What a change to the files `touched` brings, where the lints found `before` without it. A place that lost a branch or a
    /// flag, or that moved to another file, is none.
    pub(crate) fn since(&self, before: &Scripts, touched: &BTreeSet<&str>) -> Vec<Find> {
        let mut met: BTreeMap<(&str, &str, String), u32> = BTreeMap::new();
        let mut new: Vec<(&Place, String)> = Vec::new();
        for place in &self.places {
            let own = (place.file.as_str(), place.lint.as_str(), place.key(1));
            let times = met.entry(own).or_default();
            *times += 1;
            new.push((place, place.key(*times)));
        }
        // The largest first: a small new one must not take the place of a large one that stood.
        new.sort_by_key(|(place, _)| Reverse(place.size));
        let mut stood: Vec<&Place> = before.places.iter().collect();
        for in_its_file in [true, false] {
            new.retain(|(place, _)| {
                let same = stood.iter().position(|stood| {
                    (!in_its_file || place.file == stood.file) && place.is_within(stood)
                });
                same.map(|at| stood.swap_remove(at)).is_none()
            });
        }
        let new = new.into_iter().filter(|(place, _)| {
            place.lint == UNUSED || touched.contains(place.file.as_str())
        });
        let mut finds: Vec<Find> = new
            .map(|(place, key)| Find {
                file: place.file.clone(),
                line: place.line,
                lint: place.lint.clone(),
                key,
                says: place.says.clone(),
            })
            .collect();
        finds.sort_unstable();
        finds
    }
}
