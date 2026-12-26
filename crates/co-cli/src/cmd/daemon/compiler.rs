//! Makes an index of who calls whom on this machine: by this program itself, started as a child of the lowest priority
//! that has cargo compile the code.

use std::{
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
    CodeOf,
    Compiles,
};

/// How long one may take: cargo ends its own steps before.
const LONGEST: Duration = Duration::from_secs(90 * 60);
/// A GB, as the settings count it.
const GB: u64 = 1_000_000_000;
/// From this many GB on, what the builds of one repository left goes: cargo removes none of it.
const MOST_GB: u64 = 12;
/// This many GB beyond what a run of the queue needs stay free, or what a build left goes at once.
const BEYOND_GB: u64 = 5;
/// The variables that a build gets. The code it compiles starts programs of its own, which would read a token here.
const KEPT: [&str; 5] = ["PATH", "HOME", "TMPDIR", "CARGO_HOME", "RUSTUP_HOME"];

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

    fn index(
        &self,
        repo: &Repo,
        whose: CodeOf,
        copy: &Path,
        commit: &Sha,
    ) -> Result<Index, String> {
        let folder = self.folder.join(repo.to_string());
        let made = self
            .make(&folder, whose, copy, commit)
            .map_err(|error| error.to_string());
        if let Err(error) = self.give_back(&folder) {
            tracing::warn!(%repo, %error, "what the build of an index left stays");
        }
        made
    }
}

impl OwnCompiler {
    fn make(
        &self,
        folder: &Path,
        whose: CodeOf,
        copy: &Path,
        commit: &Sha,
    ) -> Result<Index, Refusal> {
        let failed =
            |error: io::Error| Refusal::new(format!("{}: {error}", folder.display()));
        fs::create_dir_all(folder).map_err(failed)?;
        let (free, least) = (folder.free_space().map_err(failed)? / GB, self.least()?);
        if free < least {
            return Err(Refusal::new(format!(
                "{free} GB are free on the disk, and no build starts with fewer than {least}"
            )));
        }
        let began = Instant::now();
        let file = folder.join("index.json");
        let lead = ["nice", "-n", "19"].map(str::to_owned).into_iter().chain([
            self.program.display().to_string(),
            "callers".to_owned(),
            "make".to_owned(),
        ]);
        let words = lead
            .chain((whose == CodeOf::Others).then(|| "--others".to_owned()))
            .chain([
                folder.display().to_string(),
                commit.to_string(),
                file.display().to_string(),
            ]);
        let command = Command::new(words, LONGEST).cwd(copy).env(self.env());
        let done = System::default().run(&command)?;
        if !done.succeeded() {
            // Its log may stand before what it says at its end.
            let said = String::from_utf8_lossy(&done.stderr).into_owned();
            let last = said.lines().rfind(|line| !line.trim().is_empty());
            let why = last.unwrap_or("the build ended without a word");
            return Err(Refusal::new(why.strip_prefix("co: ").unwrap_or(why)));
        }
        let index = Index::read(&fs::read(&file).map_err(failed)?)
            .map_err(|error| Refusal::new(format!("{}: {error}", file.display())))?;
        fs::remove_file(&file).map_err(failed)?;
        let left = Size::of(slice::from_ref(&folder.to_path_buf())).map_err(failed)?;
        tracing::info!(copy = %copy.display(), %commit, took = ?began.elapsed(), left_mb = left / 1_000_000, "compiled an index of callers");
        Ok(index)
    }

    /// What of this program's own a build needs, with the folder where rustup puts cargo: launchd starts it without.
    fn env(&self) -> Env {
        let mut env = self.env.clone().without_builds();
        env.0.retain(|name, _| KEPT.iter().any(|kept| name == kept));
        let cargo = self.home.path().join(".cargo/bin");
        let path = env
            .0
            .get(OsStr::new("PATH"))
            .map(|path| std::env::split_paths(path).collect::<Vec<_>>())
            .unwrap_or_default();
        if let Ok(path) = std::env::join_paths(path.into_iter().chain([cargo])) {
            env.0.insert("PATH".into(), path);
        }
        env
    }

    /// The GB that have to be free; none without a setting.
    fn least(&self) -> Result<u64, Refusal> {
        let lanes = Lanes::if_there(&self.build)?;
        Ok(lanes
            .and_then(|lanes| lanes.programs_need_gb())
            .unwrap_or_default())
    }

    /// Removes what the build in `folder` left where it is too much, or where the queue's runs need the room.
    fn give_back(&self, folder: &Path) -> Result<(), Refusal> {
        let failed =
            |error: io::Error| Refusal::new(format!("{}: {error}", folder.display()));
        let left = Size::of(slice::from_ref(&folder.to_path_buf())).map_err(failed)?;
        let least = self.least()?;
        let short =
            least > 0 && folder.free_space().map_err(failed)? / GB < least + BEYOND_GB;
        if short || left / GB >= MOST_GB {
            fs::remove_dir_all(folder).if_there().map_err(failed)?;
        }
        Ok(())
    }
}
