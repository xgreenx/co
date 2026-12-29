//! `co git` formats the Rust files that a commit takes before git makes it, where the settings of the queue name the
//! toolchain that formats the repository's code. Whatever keeps a file from its format is said, and the commit goes on.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::OsString,
    fs,
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_command::git::{
    GitCall,
    GitShim,
};
use co_core::{
    Command,
    CommandRunner as _,
    Done,
    GitDir,
    Home,
    Refusal,
    System,
    company::places,
};
use co_run::{
    Lanes,
    PastBuilds as _,
};
use serde::Deserialize;

/// How long rustfmt has for the files of a commit.
const TIMEOUT: Duration = Duration::from_secs(60);
/// The options of `git commit` with which it tells what it would do and commits nothing.
const TELLS: [&str; 4] = ["--dry-run", "--short", "--porcelain", "--long"];
/// The files that say how a file is formatted, in any folder: rustfmt's settings, and cargo's, which name the edition.
const SETTINGS: [&str; 3] = [
    ":(glob)**/rustfmt.toml",
    ":(glob)**/.rustfmt.toml",
    ":(glob)**/Cargo.toml",
];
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

/// The Rust files that a commit takes, by their paths in the repository.
#[derive(Debug, Default, PartialEq, Eq)]
struct Taken {
    /// Those it takes as the folder holds them.
    whole: Vec<String>,
    /// Those with changes beside, which stay out of it.
    parted: Vec<String>,
}

impl Taken {
    /// What git `told` with `git commit --dry-run --porcelain -z`.
    fn of(told: &[u8]) -> Taken {
        let mut taken = Taken::default();
        let mut entries = told.split(|byte| *byte == 0);
        while let Some(entry) = entries.next() {
            let [index, folder, b' ', path @ ..] = entry else {
                continue;
            };
            if matches!(index, b'R' | b'C') {
                // The path that it had before.
                entries.next();
            }
            let path = str::from_utf8(path)
                .ok()
                .filter(|path| path.ends_with(".rs") && b"MARCT".contains(index));
            let Some(path) = path else {
                continue;
            };
            match folder {
                b' ' => taken.whole.push(path.to_owned()),
                b'D' => {}
                _ => taken.parted.push(path.to_owned()),
            }
        }
        taken
    }
}

/// What rustfmt did to the files it got.
#[derive(Debug, Default, PartialEq, Eq)]
struct Formatted {
    /// Those it changed.
    files: BTreeSet<String>,
    /// Why it left one as it is.
    why: Option<String>,
}

/// The format of the files that `commit` takes.
pub(crate) struct Format<'a> {
    git: GitShim<'a>,
    commit: &'a GitCall,
    /// The commit's own options of git, in the folder `root`.
    there: GitCall,
    root: PathBuf,
    toolchain: String,
}

impl<'a> Format<'a> {
    /// The format of what `commit` commits from `cwd`; none where it is no commit, keeps its hooks out, or `lanes` names
    /// no toolchain for the repository.
    pub(crate) fn before(
        git: GitShim<'a>,
        commit: &'a GitCall,
        (cwd, home): (&Path, &Home),
        lanes: impl FnOnce() -> Result<Lanes, Refusal>,
    ) -> Result<Option<Format<'a>>, Refusal> {
        let tells =
            |word: &OsString| word == "-n" || TELLS.iter().any(|tells| word == tells);
        if commit.command().is_none_or(|command| command != "commit")
            || commit.skips_hooks()
            || commit.rest().iter().any(tells)
        {
            return Ok(None);
        }
        let repo = GitDir::of(&commit.folder(cwd))
            .and_then(|git| git.repository(places(), home));
        let Some(repo) = repo else {
            return Ok(None);
        };
        let lanes = lanes()?;
        let Some(toolchain) = lanes.formatter(&repo) else {
            return Ok(None);
        };
        let question = git.question(commit, &["rev-parse", "--show-toplevel"])?;
        let root = System::default().run(&question)?.checked()?;
        let root = String::from_utf8_lossy(&root.stdout).trim_end().to_owned();
        let own = commit.own().iter().cloned();
        let there = GitCall::of(own.chain(["-C".into(), root.clone().into()]));
        Ok(Some(Format {
            git,
            commit,
            there,
            root: root.into(),
            toolchain: toolchain.to_owned(),
        }))
    }

    /// Formats the files that the commit takes and puts them in the index; what is to say of it, if anything.
    pub(crate) fn run(&self) -> Result<Option<String>, Refusal> {
        let words = self.commit.rest().iter().map(|word| word.to_str());
        let Some(words) = words.collect::<Option<Vec<&str>>>() else {
            return Ok(None);
        };
        let asked = ["commit", "--dry-run", "--porcelain", "-z", "-uno"];
        let question = self
            .git
            .question(self.commit, &[&asked[..], &words].concat())?;
        // git says itself, as it commits, that there is nothing to commit or that a word is wrong.
        let told = System::default().run(&question)?;
        let taken = Taken::of(&told.stdout);
        let (whole, parted) = (self.whole(&taken.whole)?, self.parted(&taken.parted)?);
        let files: Vec<String> = whole.files.into_iter().chain(parted.files).collect();
        let formatted = (!files.is_empty())
            .then(|| format!("formatted for this commit: {}", files.join(", ")));
        let left = whole.why.or(parted.why);
        let left =
            left.map(|why| format!("a file of this commit keeps its format: {why}"));
        let said: Vec<String> = formatted.into_iter().chain(left).collect();
        Ok((!said.is_empty()).then(|| said.join("; ")))
    }

    /// Formats `files` where they stand.
    fn whole(&self, files: &[String]) -> Result<Formatted, Refusal> {
        let formatted = self.rustfmt(&self.root, files)?;
        if !formatted.files.is_empty() {
            let paths: Vec<&str> = formatted.files.iter().map(String::as_str).collect();
            self.told(&["update-index", "-z", "--stdin"], paths.join("\0"))?;
        }
        Ok(formatted)
    }

    /// Formats `files` as the index holds them; the folder keeps its own.
    fn parted(&self, files: &[String]) -> Result<Formatted, Refusal> {
        if files.is_empty() {
            return Ok(Formatted::default());
        }
        let copies = tempfile::tempdir().map_err(Refusal::of)?;
        let folder = fs::canonicalize(copies.path()).map_err(Refusal::of)?;
        let settings =
            self.told(&[&["ls-files", "-z", "--"], &SETTINGS[..]].concat(), "")?;
        let paths = [settings.stdout, files.join("\0").into_bytes()].concat();
        let prefix = format!("--prefix={}/", folder.display());
        self.told(&["checkout-index", "-z", "--stdin", &prefix], paths)?;
        let formatted = self.rustfmt(&folder, files)?;
        if formatted.files.is_empty() {
            return Ok(formatted);
        }
        let copies: Vec<String> = formatted
            .files
            .iter()
            .map(|path| folder.join(path).display().to_string())
            .collect();
        let write = ["hash-object", "-w", "--no-filters", "--stdin-paths"];
        let objects = self.told(&write, copies.join("\n"))?;
        let objects = String::from_utf8_lossy(&objects.stdout).into_owned();
        let named: Vec<String> = formatted
            .files
            .iter()
            .map(|path| format!(":(literal){path}"))
            .collect();
        let named: Vec<&str> = named.iter().map(String::as_str).collect();
        let stand =
            self.told(&[&["ls-files", "-s", "-z", "--"], &named[..]].concat(), "")?;
        let stand = String::from_utf8_lossy(&stand.stdout).into_owned();
        // Both go by the paths' order. An entry is `<mode> <object> <stage>`, a tab and the path.
        let entries: String = stand
            .split_terminator('\0')
            .zip(objects.lines())
            .filter_map(|(entry, object)| {
                let (fields, path) = entry.split_once('\t')?;
                let mode = fields.split(' ').next()?;
                Some(format!("{mode} {object}\t{path}\0"))
            })
            .collect();
        self.told(&["update-index", "-z", "--index-info"], entries)?;
        Ok(formatted)
    }

    /// Formats `files` of the folder `root`, each by the edition of its crate.
    fn rustfmt(&self, root: &Path, files: &[String]) -> Result<Formatted, Refusal> {
        let is_file = |file: &&String| {
            fs::symlink_metadata(root.join(file)).is_ok_and(|found| found.is_file())
        };
        let mut folders: BTreeMap<&Path, Vec<&String>> = BTreeMap::new();
        for file in files.iter().filter(is_file) {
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
            let one = self.rustfmt_by(root, edition.as_deref(), &files)?;
            formatted.files.extend(one.files);
            formatted.why = formatted.why.or(one.why);
        }
        Ok(formatted)
    }

    /// Formats `files` of the folder `root` by `edition`, and none of the modules that one names in files of their own.
    fn rustfmt_by(
        &self,
        root: &Path,
        edition: Option<&str>,
        files: &[&String],
    ) -> Result<Formatted, Refusal> {
        let toolchain = format!("+{}", self.toolchain);
        let edition = edition.map(|edition| ["--edition", edition]);
        let words = [
            "rustfmt",
            &toolchain,
            "-l",
            "--config",
            "skip_children=true",
        ]
        .into_iter()
        .chain(edition.into_iter().flatten())
        .chain(["--"])
        .map(str::to_owned)
        .chain(
            files
                .iter()
                .map(|file| root.join(file).display().to_string()),
        );
        let mut env = self.git.env.clone().without_builds();
        // rustup says that a toolchain is not there, and fetches none.
        env.0.insert("RUSTUP_AUTO_INSTALL".into(), "0".into());
        let done =
            System::default().run(&Command::new(words, TIMEOUT).cwd(root).env(env))?;
        let changed = String::from_utf8_lossy(&done.stdout)
            .lines()
            .filter_map(|line| Path::new(line).strip_prefix(root).ok())
            .map(|path| path.display().to_string())
            .collect();
        // It formats the others where one does not read as Rust, and names that one in its second line.
        let why = String::from_utf8_lossy(&done.stderr)
            .lines()
            .take(2)
            .map(str::trim)
            .collect::<Vec<&str>>()
            .join(" ");
        Ok(Formatted {
            files: changed,
            why: (!done.succeeded()).then_some(why),
        })
    }

    /// What git answers `words` with in the repository's folder, given `input`.
    fn told(&self, words: &[&str], input: impl Into<Vec<u8>>) -> Result<Done, Refusal> {
        let question = self.git.question(&self.there, words)?.input(input);
        Ok(System::default().run(&question)?.checked()?)
    }
}
