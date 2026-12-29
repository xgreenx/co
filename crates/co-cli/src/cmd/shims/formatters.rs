//! The formatters of a repository's files, each by the settings that the repository itself holds and in the release that it
//! names: another one lays out the same file in its own way. None of them starts a program that the repository brings.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsStr,
    fs,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner as _,
    Done,
    Env,
    Home,
    Refusal,
    System,
};
use co_run::{
    KeptPrograms,
    PastBuilds as _,
    ProgramFolders,
    Toolchain,
};
use serde::{
    Deserialize,
    de::IgnoredAny,
};

use super::workflow::SolidityCheck;
use crate::cmd::run::start::RUSTUP;

/// How long one of them has for the files of a commit.
const TIMEOUT: Duration = Duration::from_secs(60);
/// The settings of rustfmt.
const RUSTFMT: [&str; 2] = ["rustfmt.toml", ".rustfmt.toml"];
/// The settings of Foundry.
const FOUNDRY: [&str; 1] = ["foundry.toml"];
/// The settings of Biome.
const BIOME: [&str; 2] = ["biome.json", "biome.jsonc"];
/// The folder below the user's home with a folder for each release of Biome.
const BIOMES: &str = ".local/share/co-biome";
/// The lockfile that names Biome's release, and how.
const LOCKFILE: [&str; 1] = ["pnpm-lock.yaml"];
const LOCKED: &str = "@biomejs/biome@";
/// The folder below the user's home where Foundry keeps its releases, each in a folder with a `v` before its number.
const FOUNDRIES: &str = ".foundry/versions";
/// The files that Biome formats; its settings may leave some of them out.
const BIOME_READS: [&str; 11] = [
    "ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "css", "json", "jsonc",
];
/// How Biome marks a fault.
const FAULT: &str = "×";
/// The edition of a crate that names none.
const OLDEST: &str = "2015";

/// What a `Cargo.toml` says of editions.
#[derive(Debug, Deserialize)]
struct Manifest {
    package: Option<Package>,
    workspace: Option<Workspace>,
}

#[derive(Debug, Deserialize)]
struct Workspace {
    package: Option<Package>,
}

#[derive(Debug, Deserialize)]
struct Package {
    edition: Option<Edition>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Edition {
    Named(String),
    /// `edition.workspace = true`.
    OfWorkspace {},
}

impl Manifest {
    /// The one in `folder`; none where there is none or it does not read.
    fn read(folder: &Path) -> Option<Manifest> {
        let text = fs::read_to_string(folder.join("Cargo.toml")).ok()?;
        toml::from_str(&text).ok()
    }

    /// The edition of the crate that the files in `folder` of the repository in `root` belong to, which `cargo fmt` hands
    /// to rustfmt; none where they belong to none, and rustfmt goes by its settings.
    fn edition(root: &Path, folder: &Path) -> Option<String> {
        let above: Vec<Manifest> = folder
            .ancestors()
            .filter_map(|folder| Manifest::read(&root.join(folder)))
            .collect();
        let own = above.iter().position(|one| one.package.is_some())?;
        let above = above.get(own..)?;
        let package = above.first()?.package.as_ref()?;
        match &package.edition {
            None => Some(OLDEST.to_owned()),
            Some(Edition::Named(edition)) => Some(edition.clone()),
            Some(Edition::OfWorkspace {}) => {
                let workspace = above.iter().find_map(|one| one.workspace.as_ref())?;
                match workspace.package.as_ref()?.edition.as_ref()? {
                    Edition::Named(edition) => Some(edition.clone()),
                    Edition::OfWorkspace {} => None,
                }
            }
        }
    }
}

/// The release of a formatter that a repository names: three numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Release(String);

impl Release {
    /// The one that stands right behind the first `name` of `text`.
    fn behind(name: &str, text: &str) -> Option<Release> {
        text.split_once(name)
            .and_then(|(_, behind)| Release::leading(behind))
    }

    /// The one that `text` begins with, with or without a `v`; none where it goes on to a version before a release.
    fn leading(text: &str) -> Option<Release> {
        let text = text.strip_prefix('v').unwrap_or(text);
        let is_its = |letter: char| letter.is_ascii_digit() || letter == '.';
        let (release, rest) =
            text.split_at(text.find(|letter| !is_its(letter)).unwrap_or(text.len()));
        let parts: Vec<&str> = release.split('.').collect();
        (parts.len() == 3
            && parts.iter().all(|part| !part.is_empty())
            && !rest.starts_with('-'))
        .then(|| Release(release.to_owned()))
    }
}

/// What formatters did to the files they got.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Formatted {
    /// Those they changed.
    pub(crate) files: BTreeSet<String>,
    /// Why one stays as it is.
    pub(crate) why: Option<String>,
}

impl Formatted {
    /// None of them, and why.
    fn not(why: impl Into<String>) -> Formatted {
        Formatted {
            files: BTreeSet::new(),
            why: Some(why.into()),
        }
    }

    /// `files`, which a formatter changed that ended with `done`.
    fn by((files, done): (BTreeSet<String>, Done)) -> Formatted {
        Formatted {
            files,
            why: (!done.succeeded()).then(|| Formatted::first_lines(&done)),
        }
    }

    /// Adds what `other` says of other files.
    fn join(&mut self, other: Formatted) {
        self.files.extend(other.files);
        self.why = self.why.take().or(other.why);
    }

    /// The first two lines of what `done` told of a fault; of Biome's words, the first two that it marks as one.
    fn first_lines(done: &Done) -> String {
        let told = String::from_utf8_lossy(&done.stderr);
        let is_marked = told.lines().any(|line| line.trim().starts_with(FAULT));
        told.lines()
            .map(str::trim)
            .filter(|line| !is_marked || line.starts_with(FAULT))
            .take(2)
            .collect::<Vec<&str>>()
            .join(" ")
    }
}

/// The formatter of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Formatter {
    Rustfmt,
    Forge,
    Biome,
}

/// Those of one repository.
pub(crate) struct Formatters<'a> {
    env: Env,
    /// The toolchain whose rustfmt formats, whatever the settings; none for the one that the repository builds with, where
    /// a `rustfmt.toml` stands.
    toolchain: Option<&'a str>,
    /// The user's home and the folders of programs in it, which hold rustup.
    home: &'a Home,
    folders: &'a ProgramFolders,
}

impl<'a> Formatters<'a> {
    /// The files that say how a file is formatted, in any folder: the formatters' settings, cargo's, which name the
    /// edition, and those that name a formatter's release.
    pub(crate) const SETTINGS: [&'static str; 10] = [
        ":(glob)**/rustfmt.toml",
        ":(glob)**/.rustfmt.toml",
        ":(glob)**/Cargo.toml",
        ":(glob)**/rust-toolchain",
        ":(glob)**/rust-toolchain.toml",
        ":(glob)**/foundry.toml",
        ":(glob)**/biome.json",
        ":(glob)**/biome.jsonc",
        ":(glob)**/pnpm-lock.yaml",
        ":(glob).github/workflows/*",
    ];

    /// Those with the variables of `env`, looked for in the `folders` of `home` too.
    pub(crate) fn new(
        env: &Env,
        (home, folders): (&'a Home, &'a ProgramFolders),
        toolchain: Option<&'a str>,
    ) -> Formatters<'a> {
        Formatters {
            env: env.clone().without_builds().with_programs(folders),
            toolchain,
            home,
            folders,
        }
    }

    /// Whether one of them may format the file at `path`.
    pub(crate) fn may_format(path: &str) -> bool {
        Formatter::of(Path::new(path)).is_some()
    }

    /// Formats `files` of the repository in `root`, each by the settings nearest to it; one that no settings speak of stays.
    /// What one of them says or lacks keeps nothing of the others' work back.
    pub(crate) fn run(&self, root: &Path, files: &[String]) -> Formatted {
        let is_file = |file: &&String| {
            fs::symlink_metadata(root.join(file)).is_ok_and(|found| found.is_file())
        };
        let mut work: BTreeMap<(Formatter, PathBuf), Vec<String>> = BTreeMap::new();
        for file in files.iter().filter(is_file) {
            let path = Path::new(file);
            if let Some(by) = Formatter::of(path)
                && let Some(settings) = self.settings(root, by, path)
            {
                work.entry((by, settings)).or_default().push(file.clone());
            }
        }
        let mut formatted = Formatted::default();
        for ((by, settings), files) in work {
            formatted.join(match by {
                Formatter::Rustfmt => self.rust(root, &settings, &files),
                Formatter::Forge => self.solidity(root, &settings, &files),
                Formatter::Biome => self.scripts(root, &settings, &files),
            });
        }
        formatted
    }

    /// The folder below `root` whose settings have `by` format `file`; none where the repository leaves its format open.
    fn settings(&self, root: &Path, by: Formatter, file: &Path) -> Option<PathBuf> {
        match by {
            // rustfmt finds the settings of each file by itself.
            Formatter::Rustfmt if self.toolchain.is_some() => Some(PathBuf::new()),
            Formatter::Rustfmt => Formatters::nearest(root, file, &RUSTFMT),
            Formatter::Forge => Formatters::nearest(root, file, &FOUNDRY),
            Formatter::Biome => Formatters::nearest(root, file, &BIOME),
        }
    }

    /// The folder nearest above `path`, below `root`, that holds a file with one of `names`.
    fn nearest(root: &Path, path: &Path, names: &[&str]) -> Option<PathBuf> {
        let mut above = path.ancestors().skip(1);
        above
            .find(|folder| {
                let folder = root.join(folder);
                names.iter().any(|name| folder.join(name).is_file())
            })
            .map(Path::to_owned)
    }

    /// The program at `below` the user's home; else what to say.
    fn program(&self, below: &Path) -> Result<String, Formatted> {
        let home = self.env.0.get(OsStr::new("HOME")).map(Path::new);
        let program = home.unwrap_or(Path::new("/")).join(below);
        if !program.is_file() {
            let why = format!("{} is not there", program.display());
            return Err(Formatted::not(why));
        }
        Ok(program.display().to_string())
    }

    /// Has rustfmt format `files` of the folder `root`, each by the edition of its crate.
    fn rust(&self, root: &Path, settings: &Path, files: &[String]) -> Formatted {
        let toolchain = match self.toolchain {
            Some(named) => named.to_owned(),
            None => {
                let folder = root.join(settings);
                let own = match self.toolchain_of(&folder) {
                    Ok(own) => own.to_string(),
                    Err(why) => return Formatted::not(why),
                };
                match self.passes_over(&folder, &own) {
                    Ok(None) => {}
                    Ok(Some(why)) => return Formatted::not(why),
                    Err(error) => return Formatted::not(error.to_string()),
                }
                own
            }
        };
        let mut folders: BTreeMap<&Path, Vec<&String>> = BTreeMap::new();
        for file in files {
            let folder = Path::new(file).parent().unwrap_or(Path::new(""));
            folders.entry(folder).or_default().push(file);
        }
        let mut editions: BTreeMap<Option<String>, Vec<&String>> = BTreeMap::new();
        for (folder, files) in folders {
            let edition = Manifest::edition(root, folder);
            editions.entry(edition).or_default().extend(files);
        }
        let mut formatted = Formatted::default();
        for (edition, files) in editions {
            formatted.join(self.rustfmt(
                (root, settings),
                &toolchain,
                edition.as_deref(),
                &files,
            ));
        }
        formatted
    }

    /// The toolchain that the repository names for `folder`, one of rustup's own; else why none of its programs is started.
    fn toolchain_of(&self, folder: &Path) -> Result<Toolchain, String> {
        let home = self.home.path();
        let holding = self.folders.holding(RUSTUP, home).next();
        let rustup = holding
            .map(|folder| folder.join(RUSTUP))
            .ok_or("no folder of programs below the home holds rustup")?;
        let toolchains = KeptPrograms::toolchains_of(self.home);
        Toolchain::of(&rustup, &toolchains, (folder, None))
            .map_err(|error| error.to_string())
    }

    /// What to say where the settings in `folder` hold one that the rustfmt of `toolchain` does not know: it would lay the
    /// files out without it. None where it knows them all.
    fn passes_over(
        &self,
        folder: &Path,
        toolchain: &str,
    ) -> Result<Option<String>, Refusal> {
        let words = [
            "rustfmt".to_owned(),
            format!("+{toolchain}"),
            "--help=config".to_owned(),
        ];
        let told = System::default().run(&self.rustup(folder, words))?;
        if !told.succeeded() {
            return Ok(Some(Formatted::first_lines(&told)));
        }
        let told = String::from_utf8_lossy(&told.stdout);
        let known: BTreeSet<&str> = told
            .lines()
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        let named = RUSTFMT
            .iter()
            .find_map(|name| fs::read_to_string(folder.join(name)).ok());
        let named: BTreeMap<String, IgnoredAny> =
            toml::from_str(&named.unwrap_or_default()).map_err(Refusal::of)?;
        let strange = named.keys().find(|key| !known.contains(key.as_str()));
        Ok(strange.map(|key| {
            format!(
                "the repository's toolchain does not know `{key}` of its `rustfmt.toml`, and `format` of `build/lanes.toml` \
                 names no other"
            )
        }))
    }

    /// The call of rustfmt's `words` in `folder`.
    fn rustup(
        &self,
        folder: &Path,
        words: impl IntoIterator<Item = String>,
    ) -> Command<'static> {
        let mut env = self.env.clone();
        // rustup says that a toolchain is not there, and fetches none.
        env.0.insert("RUSTUP_AUTO_INSTALL".into(), "0".into());
        Command::new(words, TIMEOUT).cwd(folder).env(env)
    }

    /// Has the rustfmt of `toolchain` format `files` of the folder `root` by `edition`, and none of the modules that one names in files of
    /// their own.
    fn rustfmt(
        &self,
        (root, settings): (&Path, &Path),
        toolchain: &str,
        edition: Option<&str>,
        files: &[&String],
    ) -> Formatted {
        let toolchain = format!("+{toolchain}");
        let edition = edition.map(|edition| ["--edition", edition]);
        let words = ["rustfmt"]
            .into_iter()
            .chain([toolchain.as_str()])
            .chain(["--config", "skip_children=true"])
            .chain(edition.into_iter().flatten())
            .chain(["--"])
            .map(str::to_owned)
            .chain(
                files
                    .iter()
                    .map(|file| root.join(file).display().to_string()),
            );
        let command = self.rustup(&root.join(settings), words);
        // It formats the others where one does not read as Rust, and names that one in its second line.
        Formatters::writes(root, &command, files).map_or_else(|not| not, Formatted::by)
    }

    /// Has forge format `files` of the folder `root` by the `foundry.toml` in `settings`, where a workflow has their format
    /// checked.
    fn solidity(&self, root: &Path, settings: &Path, files: &[String]) -> Formatted {
        let Some(check) = SolidityCheck::of(root) else {
            return Formatted::default();
        };
        let release = check.foundry.as_deref().and_then(Release::leading);
        let Some(Release(release)) = release else {
            return Formatted::not(
                "no `FOUNDRY_VERSION` of the workflow with `forge fmt --check` names Foundry's release",
            );
        };
        let below = Path::new(FOUNDRIES).join(format!("v{release}/forge"));
        let forge = match self.program(&below) {
            Ok(forge) => forge,
            Err(not) => return not,
        };
        let words = [forge, "fmt".to_owned()];
        let command = self.over((root, settings), &words, files);
        Formatters::writes(root, &command, files).map_or_else(|not| not, Formatted::by)
    }

    /// Has Biome mend what it calls safe to mend in `files` of the folder `root`, and format them, by its settings in
    /// `settings`.
    fn scripts(&self, root: &Path, settings: &Path, files: &[String]) -> Formatted {
        let lockfile = Formatters::nearest(root, &settings.join("_"), &LOCKFILE)
            .map(|folder| root.join(folder).join(LOCKFILE[0]))
            .and_then(|lockfile| fs::read_to_string(lockfile).ok())
            .unwrap_or_default();
        let Some(Release(release)) = Release::behind(LOCKED, &lockfile) else {
            return Formatted::not("no `pnpm-lock.yaml` names Biome's release");
        };
        let biome = match self.program(&Path::new(BIOMES).join(release).join("biome")) {
            Ok(biome) => biome,
            Err(not) => return not,
        };
        let writes = |verb: &str| {
            let words = [
                &biome,
                verb,
                "--write",
                "--no-errors-on-unmatched",
                "--files-ignore-unknown=true",
            ]
            .map(str::to_owned);
            Formatters::writes(root, &self.over((root, settings), &words, files), files)
        };
        // It fails for each find that it leaves to the author too, and the repository's checks tell those.
        let mended = match writes("lint") {
            Ok((mended, _)) => mended,
            Err(not) => return not,
        };
        let mut formatted = writes("format").map_or_else(|not| not, Formatted::by);
        formatted.files.extend(mended);
        formatted
    }

    /// The call of `words` with the paths of `files` of the folder `root`, in its folder `settings`.
    fn over(
        &self,
        (root, settings): (&Path, &Path),
        words: &[String],
        files: &[String],
    ) -> Command<'static> {
        let paths = files.iter().map(|file| root.join(file));
        let paths = paths.map(|path| path.display().to_string());
        Command::new(words.iter().cloned().chain(paths), TIMEOUT)
            .cwd(root.join(settings))
            .env(self.env.clone())
    }

    /// Runs `command`, which formats `files` of the folder `root` where they stand; which of them it wrote anew, and how it
    /// ended. One that comes to no end of its own may leave a file half written: each is put back, and why is said.
    fn writes(
        root: &Path,
        command: &Command<'_>,
        files: &[impl AsRef<str>],
    ) -> Result<(BTreeSet<String>, Done), Formatted> {
        let read = |file: &str| fs::read(root.join(file)).ok();
        let before = files.iter().map(AsRef::as_ref);
        let before: Vec<(&str, Option<Vec<u8>>)> =
            before.map(|file| (file, read(file))).collect();
        let ended = System::default().run(command);
        let changed = before.into_iter().filter(|(file, was)| read(file) != *was);
        let why = match ended {
            Ok(Done {
                signal: Some(signal),
                ..
            }) => format!("a signal ended its formatter, {signal}"),
            Ok(done) => {
                return Ok((changed.map(|(file, _)| file.to_owned()).collect(), done));
            }
            Err(error) => error.to_string(),
        };
        for (file, was) in changed {
            if let Some(was) = was
                && let Err(error) = fs::write(root.join(file), was)
            {
                tracing::warn!(%error, file, "co git: a file is not as it was before its formatter");
            }
        }
        Err(Formatted::not(why))
    }
}

impl Formatter {
    /// The one of the files with the ending of `path`.
    fn of(path: &Path) -> Option<Formatter> {
        match path.extension()?.to_str()? {
            "rs" => Some(Formatter::Rustfmt),
            "sol" => Some(Formatter::Forge),
            ending if BIOME_READS.contains(&ending) => Some(Formatter::Biome),
            _ => None,
        }
    }
}
