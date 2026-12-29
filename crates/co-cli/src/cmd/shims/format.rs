//! `co git` formats the files that a commit takes before git makes it, by the repository's own settings. Whatever keeps a
//! file from its format is said, and the commit goes on.

use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_command::git::{
    GitCall,
    GitShim,
};
use co_core::{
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
    ProgramFolders,
};

use super::formatters::{
    Formatted,
    Formatters,
};
use crate::{
    Company,
    cmd::hook::shelltoml::ShellToml,
};

/// The options of `git commit` with which it tells what it would do and commits nothing.
const TELLS: [&str; 4] = ["--dry-run", "--short", "--porcelain", "--long"];

/// The files that a commit takes and a formatter may format, by their paths in the repository.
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
                .filter(|path| Formatters::may_format(path) && b"MARCT".contains(index));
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

/// The format of the files that `commit` takes.
pub(crate) struct Format<'a> {
    company: &'a Company<'a>,
    git: GitShim<'a>,
    commit: &'a GitCall,
    /// The commit's own options of git, in the folder `root`.
    there: GitCall,
    root: PathBuf,
    /// The commits that a merge joins to the branch, where this commit ends one.
    joined: Vec<String>,
    toolchain: Option<String>,
    /// The home and the folders in it where the formatters are looked for.
    home: Home,
    folders: ProgramFolders,
}

impl<'a> Format<'a> {
    /// The format of what `commit` commits from `cwd`; none where it is no commit or keeps its hooks out.
    /// The settings of `company` name the toolchain that formats the repository's Rust, and the folders of programs.
    pub(crate) fn before(
        company: &'a Company<'a>,
        git: GitShim<'a>,
        commit: &'a GitCall,
        cwd: &Path,
    ) -> Result<Option<Format<'a>>, Refusal> {
        let tells =
            |word: &OsString| word == "-n" || TELLS.iter().any(|tells| word == tells);
        if commit.command().is_none_or(|command| command != "commit")
            || commit.skips_hooks()
            || commit.rest().iter().any(tells)
        {
            return Ok(None);
        }
        let (build, home) = (company.build(), company.records_home()?);
        let repo = GitDir::of(&commit.folder(cwd))
            .and_then(|git| git.repository(places(), &home));
        let toolchain = match repo {
            Some(repo) => Lanes::of(build)?.formatter(&repo).map(str::to_owned),
            None => None,
        };
        let question = git.question(commit, &["rev-parse", "--show-toplevel"])?;
        let root = System::default().run(&question)?.checked()?;
        let root = String::from_utf8_lossy(&root.stdout).trim_end().to_owned();
        let own = commit.own().iter().cloned();
        let there = GitCall::of(own.chain(["-C".into(), root.clone().into()]));
        let joined = GitDir::of(Path::new(&root))
            .and_then(|git| fs::read_to_string(git.own().join("MERGE_HEAD")).ok())
            .unwrap_or_default();
        Ok(Some(Format {
            company,
            git,
            commit,
            there,
            root: root.into(),
            joined: joined.lines().map(str::to_owned).collect(),
            toolchain,
            home,
            folders: ShellToml::folders(build),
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
        let whole = self.whole(&self.own(taken.whole, &[])?)?;
        let parted = self.parted(&self.own(taken.parted, &["--cached"])?)?;
        let files: Vec<String> = whole.files.into_iter().chain(parted.files).collect();
        let formatted = (!files.is_empty())
            .then(|| format!("formatted for this commit: {}", files.join(", ")));
        let left = whole.why.or(parted.why);
        let left =
            left.map(|why| format!("a file of this commit keeps its format: {why}"));
        let said: Vec<String> = formatted.into_iter().chain(left).collect();
        Ok((!said.is_empty()).then(|| said.join("; ")))
    }

    /// Those of `files` that no side of a merge brought as they are: the others are not this commit's to format. `place` has
    /// git look at the index in place of the folder.
    fn own(&self, files: Vec<String>, place: &[&str]) -> Result<Vec<String>, Refusal> {
        let mut own = files;
        for side in &self.joined {
            if own.is_empty() {
                break;
            }
            let names = ["--no-renames", "--name-only", "-z", side, "--"];
            let told = self.told(&[&["diff"], place, &names].concat(), "")?;
            let changed: BTreeSet<&[u8]> = told.stdout.split(|byte| *byte == 0).collect();
            own.retain(|file| changed.contains(file.as_bytes()));
        }
        Ok(own)
    }

    fn formatters(&self) -> Formatters<'_> {
        Formatters::new(
            self.company,
            self.git.env,
            (&self.home, &self.folders),
            self.toolchain.as_deref(),
        )
    }

    /// Formats `files` where they stand.
    fn whole(&self, files: &[String]) -> Result<Formatted, Refusal> {
        let formatted = self.formatters().run(&self.root, files);
        if !formatted.files.is_empty() {
            self.takes(&self.there, &formatted.files)?;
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
        let settings = self.told(
            &[&["ls-files", "-z", "--"], &Formatters::SETTINGS[..]].concat(),
            "",
        )?;
        let paths = [settings.stdout, files.join("\0").into_bytes()].concat();
        let prefix = format!("--prefix={}/", folder.display());
        self.told(&["checkout-index", "-z", "--stdin", &prefix], paths)?;
        let formatted = self.formatters().run(&folder, files);
        if formatted.files.is_empty() {
            return Ok(formatted);
        }
        // Taken from the copies as from the folder, a file goes through the filters that its attributes name.
        let own = self.there.own().iter().cloned();
        let copied = GitCall::of(own.chain(["--work-tree".into(), folder.into()]));
        self.takes(&copied, &formatted.files)?;
        Ok(formatted)
    }

    /// Puts `files` into the index as they stand in the folder of `call`.
    fn takes(&self, call: &GitCall, files: &BTreeSet<String>) -> Result<(), Refusal> {
        let paths: Vec<&str> = files.iter().map(String::as_str).collect();
        let words = ["update-index", "-z", "--stdin"];
        let question = self.git.question(call, &words)?.input(paths.join("\0"));
        System::default().run(&question)?.checked()?;
        Ok(())
    }

    /// What git answers `words` with in the repository's folder, given `input`.
    fn told(&self, words: &[&str], input: impl Into<Vec<u8>>) -> Result<Done, Refusal> {
        let question = self.git.question(&self.there, words)?.input(input);
        Ok(System::default().run(&question)?.checked()?)
    }
}
