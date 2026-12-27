//! Makes an index of who calls whom on this machine: by this program itself, started as a child of the lowest priority
//! that has cargo compile the code in a sandbox.

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
    slice,
    time::{
        Duration,
        Instant,
    },
};

use co_callers::Index;
use co_core::{
    Build,
    Command,
    CommandRunner as _,
    Env,
    Home,
    IfThere as _,
    Refusal,
    Repo,
    Sha,
    System,
};
use co_run::{
    Lane,
    Lanes,
    PastBuilds as _,
    Runs,
    State,
};
use co_sys::{
    FreeSpace as _,
    Size,
};
use co_watch::callersindex::{
    Compiles,
    Unmade,
};

use crate::NO;

/// How long one may take: cargo ends its own steps before.
const LONGEST: Duration = Duration::from_secs(90 * 60);
/// A GB, as the settings count it.
const GB: u64 = 1_000_000_000;
/// From this many GB on, what the builds of one repository left goes: cargo removes none of it.
const MOST_GB: u64 = 12;
/// This many GB beyond what a run of the queue needs are free where one starts: a build of 24 crates keeps 1.2 GB.
const BEYOND_GB: u64 = 2;
/// What starts a program behind all others: on macOS it gets the slow cores and the disk's leisure alone.
const BEHIND: &[&str] = if cfg!(target_os = "macos") {
    &["/usr/sbin/taskpolicy", "-b"]
} else {
    &["nice", "-n", "19"]
};

/// Compiles in a folder for each repository, which holds the build for its next commit.
#[derive(Debug)]
pub struct OwnCompiler {
    /// The folder of those.
    pub folder: PathBuf,
    /// This program.
    pub program: PathBuf,
    /// Whose queue goes first.
    pub home: Home,
    /// The settings, which say what stays free on the disk.
    pub build: Build,
    /// The environment of this program.
    pub env: Env,
}

impl Compiles for OwnCompiler {
    fn is_busy(&self) -> bool {
        let seen = Runs::home(&self.home).and_then(|runs| runs.unsettled());
        match seen {
            Ok(seen) => seen.iter().any(|run| {
                run.entry.what.lane != Lane::Away
                    && matches!(
                        run.state,
                        State::Waiting | State::AtLock | State::Running
                    )
            }),
            Err(error) => {
                tracing::warn!(%error, "the queue of runs does not read, so no build waits for it");
                false
            }
        }
    }

    fn index(&self, repo: &Repo, copy: &Path, commit: &Sha) -> Result<Index, Unmade> {
        let folder = self.folder.join(repo.to_string());
        let give_back = || {
            if let Err(error) = self.give_back(&folder) {
                tracing::warn!(%repo, %error, "what the build of an index left stays");
            }
        };
        // What the last build left may be what the disk lacks for this one.
        give_back();
        let made = self
            .has_room(&folder)
            .and_then(|()| self.make(&folder, copy, commit))
            .unwrap_or_else(|error| Err(Unmade::ForNow(error.to_string())));
        give_back();
        made
    }

    fn keep_only(&self, repos: &BTreeSet<Repo>) {
        let let_go = || -> io::Result<()> {
            for (name, folder) in self.left()? {
                if !repos.iter().any(|repo| repo.to_string() == name) {
                    fs::remove_dir_all(folder).if_there()?;
                }
            }
            Ok(())
        };
        if let Err(error) = let_go() {
            tracing::warn!(%error, "what the builds of repositories out of work left stays");
        }
    }
}

impl OwnCompiler {
    /// That a build may begin in `folder`, which it makes.
    fn has_room(&self, folder: &Path) -> Result<(), Refusal> {
        let failed =
            |error: io::Error| Refusal::new(format!("{}: {error}", folder.display()));
        fs::create_dir_all(folder).map_err(failed)?;
        let (free, least) = (folder.free_space().map_err(failed)? / GB, self.least()?);
        if free < least {
            return Err(Refusal::new(format!(
                "{free} GB are free on the disk, and no build starts with fewer than {least}"
            )));
        }
        Ok(())
    }

    /// The index of `commit`, or why the commit gives none; refused where something else stands in the way.
    fn make(
        &self,
        folder: &Path,
        copy: &Path,
        commit: &Sha,
    ) -> Result<Result<Index, Unmade>, Refusal> {
        let failed =
            |error: io::Error| Refusal::new(format!("{}: {error}", folder.display()));
        let began = Instant::now();
        let file = folder.join("index.json");
        let words = BEHIND.iter().map(|word| (*word).to_owned()).chain([
            self.program.display().to_string(),
            "callers".to_owned(),
            "make".to_owned(),
            folder.display().to_string(),
            commit.to_string(),
            file.display().to_string(),
        ]);
        let command = Command::new(words, LONGEST).cwd(copy).env(self.env());
        let done = System::default().run(&command)?;
        let said = String::from_utf8_lossy(&done.stderr);
        for line in said
            .lines()
            .filter(|line| line.contains(" INFO co_callers"))
        {
            tracing::info!(copy = %copy.display(), %commit, line, "a step of an index");
        }
        if done.code == Some(NO.into()) {
            let why = String::from_utf8_lossy(&done.stdout).trim().to_owned();
            return Ok(Err(Unmade::ByCommit(why)));
        }
        if !done.succeeded() {
            // Its log may stand before what it says at its end.
            let last = said.lines().rfind(|line| !line.trim().is_empty());
            let why = last.unwrap_or("the build ended without a word");
            return Err(Refusal::new(why.strip_prefix("co: ").unwrap_or(why)));
        }
        let index = Index::read(&fs::read(&file).map_err(failed)?)
            .map_err(|error| Refusal::new(format!("{}: {error}", file.display())))?;
        fs::remove_file(&file).map_err(failed)?;
        let left = Size::of(slice::from_ref(&folder.to_path_buf())).map_err(failed)?;
        tracing::info!(copy = %copy.display(), %commit, took = ?began.elapsed(), left_mb = left / 1_000_000, "compiled an index of callers");
        Ok(Ok(index))
    }

    /// This program's own with the folder where rustup puts cargo, which launchd leaves out. What the code starts gets one of
    /// the fence's own.
    fn env(&self) -> Env {
        let mut env = self.env.clone().without_builds();
        let cargo = self.home.path().join(".cargo/bin");
        let path = env
            .0
            .get(OsStr::new("PATH"))
            .map(|path| std::env::split_paths(path).collect::<Vec<_>>())
            .unwrap_or_default();
        if let Ok(path) = std::env::join_paths(path.into_iter().chain([cargo])) {
            env.0.insert("PATH".into(), path);
        }
        env.0
            .insert("RUST_LOG".into(), "warn,co_callers=info".into());
        env
    }

    /// The GB that have to be free: what the setting keeps for the queue, and room for the build itself.
    pub fn least(&self) -> Result<u64, Refusal> {
        let lanes = Lanes::if_there(&self.build)?;
        Ok(lanes
            .and_then(|lanes| lanes.programs_need_gb())
            .unwrap_or_default()
            .saturating_add(BEYOND_GB))
    }

    /// The folder of each repository that was built, with its name.
    fn left(&self) -> io::Result<Vec<(String, PathBuf)>> {
        let mut left = Vec::new();
        for owner in Folders::of(&self.folder)? {
            for folder in Folders::of(&owner)? {
                let name = folder.strip_prefix(&self.folder).unwrap_or(&folder);
                left.push((name.display().to_string(), folder));
            }
        }
        Ok(left)
    }

    /// Removes what the build in `folder` left where it is too much, and what each left where the queue's runs need the
    /// room.
    fn give_back(&self, folder: &Path) -> Result<(), Refusal> {
        if !self.folder.exists() {
            return Ok(());
        }
        let failed =
            |error: io::Error| Refusal::new(format!("{}: {error}", folder.display()));
        if self.folder.free_space().map_err(failed)? / GB < self.least()? {
            for (_, folder) in self.left().map_err(failed)? {
                fs::remove_dir_all(folder).if_there().map_err(failed)?;
            }
        } else if folder.exists() {
            let left =
                Size::of(slice::from_ref(&folder.to_path_buf())).map_err(failed)?;
            if left / GB >= MOST_GB {
                fs::remove_dir_all(folder).if_there().map_err(failed)?;
            }
        }
        Ok(())
    }
}

/// The folders in a folder; none where that is not there.
struct Folders;

impl Folders {
    fn of(folder: &Path) -> io::Result<Vec<PathBuf>> {
        let Some(entries) = fs::read_dir(folder).if_there()? else {
            return Ok(Vec::new());
        };
        let entries = entries.collect::<io::Result<Vec<_>>>()?;
        let paths = entries.into_iter().map(|entry| entry.path());
        Ok(paths.filter(|path| path.is_dir()).collect())
    }
}
