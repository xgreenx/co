//! `co git` formats the Rust files that a commit takes before git makes it, where the settings of the queue name the
//! toolchain that formats the repository's code. Whatever keeps a file from its format is said, and the commit goes on.

use std::{
    collections::BTreeSet,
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
    Refusal,
    System,
};
use co_run::{
    Lanes,
    PastBuilds as _,
};

/// How long rustfmt has for the files of a commit.
const TIMEOUT: Duration = Duration::from_secs(60);
/// The options of `git commit` with which it tells what it would do and commits nothing.
const TELLS: [&str; 4] = ["--dry-run", "--short", "--porcelain", "--long"];
/// The files of rustfmt's settings, in any folder.
const SETTINGS: [&str; 2] = [":(glob)**/rustfmt.toml", ":(glob)**/.rustfmt.toml"];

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
        cwd: &Path,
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
        let repo = GitDir::of(&commit.folder(cwd)).and_then(|git| git.origin());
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

    /// Formats `files` of the folder `root`, and none of the modules that one names in files of their own.
    fn rustfmt(&self, root: &Path, files: &[String]) -> Result<Formatted, Refusal> {
        let is_file = |path: &PathBuf| {
            fs::symlink_metadata(path).is_ok_and(|found| found.is_file())
        };
        let files: Vec<String> = files
            .iter()
            .map(|file| root.join(file))
            .filter(is_file)
            .map(|file| file.display().to_string())
            .collect();
        if files.is_empty() {
            return Ok(Formatted::default());
        }
        let toolchain = format!("+{}", self.toolchain);
        let words = [
            "rustfmt",
            &toolchain,
            "-l",
            "--config",
            "skip_children=true",
            "--",
        ];
        let words = words.map(str::to_owned).into_iter().chain(files);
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
