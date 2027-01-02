//! How the new binary takes over: the link turns to it, the launchd jobs restart onto it, and what no link
//! needs any more is removed.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ffi::{
        OsStr,
        OsString,
    },
    fmt,
    fs::{
        self,
        OpenOptions,
    },
    io::{
        self,
        Write,
    },
    iter,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    thread,
    time::Duration,
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    Done,
    Env,
    IfThere as _,
    LaunchdJob,
    Loaded,
    Pid,
    RunError,
    System,
    company::LAUNCHD_PREFIX,
};
use co_sys::Process;

use super::{
    Found,
    Noted,
    Source,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use super::{
    BUILT,
    CURRENT,
    Failed,
    LAUNCH,
    Step,
    Stop,
    Tree,
    Update,
    duties::{
        Handover,
        Sandbox,
    },
};
use crate::cmd::settings::{
    Read,
    Setting,
};

/// The files that no [`Setting`] names and the daemon reads at each use, in the checkout.
const AT_EACH_USE: [&str; 3] =
    ["build/compiles.toml", "build/expected.toml", "docs/org.md"];

/// What an update writes in `bin`: a binary, its settings, its acts, the link to its page, or the staging copy a killed
/// update leaves.
enum Built {
    /// `co-<tree>`, and `co-<tree>.toml`, `co-<tree>.acts` and `co-<tree>.web` beside it.
    Binary,
    /// `.co-<tree>`, `.co-<tree>.acts` and `.co-<tree>.web`.
    Staged,
}

impl Built {
    /// What the file `name` of `bin` is; none for any other file, the symlink, the lock and the markers included.
    fn of(name: &str) -> Option<Built> {
        let (built, rest) = match name.strip_prefix('.') {
            Some(rest) => (Built::Staged, rest),
            None => (Built::Binary, name),
        };
        let tree = Built::binary(rest).strip_prefix("co-")?;
        tree.parse::<Tree>().ok().map(|_| built)
    }

    /// The binary that `name` belongs to: itself, or the one whose settings, acts or page it holds.
    fn binary(name: &str) -> &str {
        [".toml", ".acts", ".web"]
            .iter()
            .find_map(|suffix| name.strip_suffix(suffix))
            .unwrap_or(name)
    }
}

/// A launchd job that runs `bin/co-current`, restarted once the symlink moves, so it serves the new binary, and once
/// the settings it read at its start change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Job {
    /// `co webhook`, which hands GitHub's deliveries to the daemon.
    Webhook,
    /// `co page`, the server of the owner's page.
    Page,
    /// `co slack`, the company's application in Slack.
    Slack,
    /// `co daemon`.
    Daemon,
}

impl Job {
    /// Every job, in restart order. The daemon answers only a client of its own tree, so it restarts last: the
    /// managers hear of another job's failed restart through the daemon the update started with.
    pub(crate) const ALL: [Job; 4] = [Job::Webhook, Job::Page, Job::Slack, Job::Daemon];

    /// Its launchd label.
    fn label(self) -> String {
        let job = match self {
            Job::Webhook => "webhook",
            Job::Page => "page",
            Job::Slack => "slack",
            Job::Daemon => "daemon",
        };
        format!("{LAUNCHD_PREFIX}.{job}")
    }

    /// Its restart marker in `bin`: written before the symlink moves or once a setting it noted changed, and
    /// removed once the job restarted or launchd has it unloaded, so a restart that a kill or a failed kickstart cut is
    /// tried by the next update. It names the job's plist while an update loads the job again.
    pub(crate) fn marker(self) -> &'static str {
        match self {
            Job::Webhook => ".co-restart-webhook",
            Job::Page => ".co-restart-page",
            Job::Slack => ".co-restart-slack",
            Job::Daemon => ".co-restart-daemon",
        }
    }

    /// Its notes in `bin`: the settings it read since its start, each with what it found. It writes them as it reads, but
    /// for one whose sandbox keeps it from that, for which the update does ([`Job::opened`]).
    pub fn notes(self) -> &'static str {
        match self {
            Job::Webhook => ".co-settings-webhook",
            Job::Page => ".co-settings-page",
            Job::Slack => ".co-settings-slack",
            Job::Daemon => ".co-settings-daemon",
        }
    }

    /// The files of `build` that it goes by from its start, where its sandbox lets it write nothing in `bin`: those that the
    /// sandbox opens to it, and the sandbox itself. None for a job that writes its own notes.
    pub fn opened(self) -> Option<&'static [&'static str]> {
        match self {
            Job::Slack => Some(&[
                "approvals.toml",
                "roles.toml",
                "routing.toml",
                "slack/sandbox",
            ]),
            Job::Webhook | Job::Page | Job::Daemon => None,
        }
    }

    /// The paths of all that it goes by from its start in `checkout`, where [`Job::opened`] names files: those, and the
    /// settings beside the program that serves, which its sandbox opens by that program's own path.
    fn goes_by(self, checkout: &Path) -> Option<BTreeSet<PathBuf>> {
        let build = checkout.join(BUILT);
        let opened = self.opened()?.iter().map(|file| build.join(file));
        let serves = checkout.join("bin").join(CURRENT).canonicalize().ok();
        let beside = serves.map(|serves| {
            let mut beside = serves.into_os_string();
            beside.push(".toml");
            PathBuf::from(beside)
        });
        Some(opened.chain(beside).collect())
    }

    /// Writes the notes of a job that can't, before an update starts it in `checkout`. A file that changes before the job
    /// reads it costs one restart more. A start by launchd itself leaves the notes as they are.
    pub fn note_ahead(self, checkout: &Path) -> io::Result<()> {
        match self.goes_by(checkout) {
            Some(paths) => Noted::ahead(checkout.join("bin").join(self.notes()), paths),
            None => Ok(()),
        }
    }

    /// Its notes in `bin`; none that read, or that name other files than [`Job::goes_by`] has: the version that wrote those
    /// opened others to it.
    fn noted(self, bin: &Path) -> Option<Noted> {
        let noted = Noted::of(&bin.join(self.notes()))?;
        let paths = bin.parent().and_then(|checkout| self.goes_by(checkout));
        let is_whole = paths.is_none_or(|paths| noted.disk.keys().eq(&paths));
        is_whole.then_some(noted)
    }

    /// Begins this job's notes in the `bin` of `build`'s checkout. Notes that cannot begin are logged: with none, every
    /// update starts the job anew.
    pub fn begin(self, build: &Build) {
        let file = build.checkout().join("bin").join(self.notes());
        if let Err(error) = Noted::begin(file.clone()) {
            tracing::warn!(file = %file.display(), %error, "co: the settings this job reads are not written down");
        }
    }

    /// When this job reads a change of the file at `path`: only the daemon does so before its next start.
    fn read(self, path: &Path) -> Read {
        let its =
            |setting: &Setting| path.ends_with(Path::new("build").join(setting.file()));
        if self != Job::Daemon {
            return Read::AtTheStart;
        }
        if AT_EACH_USE.iter().any(|file| path.ends_with(file)) {
            return Read::AtEachUse;
        }
        let setting = Setting::ALL.into_iter().find(its);
        setting.map_or(Read::AtTheStart, Setting::when_read)
    }

    /// What brings this job the settings that stand, where a find that it noted in `bin` now reads otherwise, and why;
    /// none where each reads the same or is read at each use. A job without notes that read has to start anew. `now` says
    /// what a read of a path from a source finds now, in the kind of the note; none where it cannot tell.
    pub(crate) fn unsettled(
        self,
        bin: &Path,
        now: impl Fn(Source, &Path, &Found) -> Option<Found>,
    ) -> Option<Unsettled> {
        let Some(noted) = self.noted(bin) else {
            return Some(Unsettled {
                job: self,
                read: Read::AtTheStart,
                why: Why::NoNotes,
            });
        };
        let changed = |kind, source, read: &BTreeMap<PathBuf, BTreeSet<Found>>| {
            let mut finds = read
                .iter()
                .filter(|(path, _)| self.read(path) == kind)
                .flat_map(|(path, finds)| finds.iter().map(move |found| (path, found)));
            finds.find_map(|(path, found)| match now(source, path, found) {
                Some(now) if now == *found => None,
                Some(_) => Some(Why::Changed(path.clone())),
                None => Some(Why::Untold(path.clone())),
            })
        };
        [Read::AtTheStart, Read::AsItRuns]
            .into_iter()
            .find_map(|read| {
                let why = changed(read, Source::Disk, &noted.disk)
                    .or_else(|| changed(read, Source::Main, &noted.main))?;
                Some(Unsettled {
                    job: self,
                    read,
                    why,
                })
            })
    }

    /// Whether launchd has it loaded; never on a machine without launchd.
    pub(crate) fn loaded(self, env: &Env) -> bool {
        let label = self.label();
        let launchctl = Launchctl {
            env,
            within: LAUNCH,
        };
        let loaded = LaunchdJob { label: &label }.loaded(&launchctl);
        loaded.is_ok_and(|loaded| loaded.is_some())
    }
}

/// Runs each call of `launchctl` in `env`, with the program that its PATH names.
struct Launchctl<'e> {
    env: &'e Env,
    /// How long each may take.
    within: Duration,
}

impl CommandRunner for Launchctl<'_> {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let words = command.argv().iter().skip(1).cloned();
        let argv = iter::once("launchctl".to_owned()).chain(words);
        System::default().run(&Command::new(argv, self.within).env(self.env.clone()))
    }
}

/// A job that goes by other settings than those that stand.
pub(crate) struct Unsettled {
    /// The job.
    pub(crate) job: Job,
    /// When it reads the change by itself.
    pub(crate) read: Read,
    /// What shows it.
    why: Why,
}

/// What shows that a job goes by other settings.
enum Why {
    /// It has no notes that read, or they name other files than it goes by.
    NoNotes,
    /// This file reads otherwise than it noted.
    Changed(PathBuf),
    /// Neither git nor the disk told what this file holds now.
    Untold(PathBuf),
}

impl fmt::Display for Unsettled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let job = self.job;
        match &self.why {
            Why::NoNotes => write!(f, "{job} has no notes of all that it read"),
            Why::Changed(path) => {
                write!(f, "{job} read {} as it no longer is", path.display())
            }
            Why::Untold(path) => write!(
                f,
                "what {} holds now is not known, which {job} read",
                path.display()
            ),
        }
    }
}

impl fmt::Display for Job {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

/// Why a job did not restart.
#[derive(Debug, Error)]
enum KickError {
    /// launchctl did not run, or refused.
    #[error(transparent)]
    Launchctl(#[from] RunError),
    /// The job's marker was not read or written.
    #[error("its marker: {0}")]
    Marker(#[from] io::Error),
    /// launchd has to load it from its plist, and refuses that to a program inside a sandbox.
    #[error(
        "it has to be loaded again, which no program under a lock can do, so it stays as it is: run `co update` from a \
         session or a terminal outside the lock"
    )]
    Within,
    /// launchctl ran out of its time, and what launchd runs for the job now is not its new process.
    #[error("launchctl ran out of its time, and {0}")]
    Late(Late),
}

/// What is wrong with a job once launchctl ran out of its time.
#[derive(Debug, Error)]
enum Late {
    /// It runs no process.
    #[error("no process of it runs")]
    Stopped,
    /// The process from before goes on.
    #[error("its process {} from before still runs", .0.0)]
    Before(Pid),
    /// Its new process runs another program than the one that serves.
    #[error("its new process {} runs {}", .pid.0, .file.display())]
    Another {
        /// The process.
        pid: Pid,
        /// The program.
        file: PathBuf,
    },
    /// Its new process runs no program of `bin` yet: what starts it, as a shell, turns into that.
    #[error("its new process {} still starts and runs {}", .pid.0, .file.display())]
    Starting {
        /// The process.
        pid: Pid,
        /// What it runs.
        file: PathBuf,
    },
}

impl Update<'_> {
    /// Turns `bin/co-current` to `tree`'s binary with a rename, so no served binary is ever written over (macOS
    /// kills a signed executable rewritten in place), after writing every job's restart marker.
    pub(crate) fn swap(bin: &Path, tree: &Tree) -> Result<(), Stop> {
        let link = bin.join(format!(".{CURRENT}"));
        fs::remove_file(&link)
            .if_there()
            .map_err(Stop::file(Some(tree), &link))?;
        symlink(tree.binary(), &link).map_err(Stop::file(Some(tree), &link))?;
        Update::mark(bin, tree, &Job::ALL)?;
        let current = bin.join(CURRENT);
        fs::rename(&link, &current).map_err(Stop::file(Some(tree), &current))
    }

    /// Writes the restart marker of each of `jobs`; one that stands keeps the plist it names.
    pub(crate) fn mark(bin: &Path, tree: &Tree, jobs: &[Job]) -> Result<(), Stop> {
        for job in jobs {
            let marker = bin.join(job.marker());
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&marker)
                .map_err(Stop::file(Some(tree), &marker))?;
        }
        Ok(())
    }

    /// Restarts each job whose marker stands and launchd has loaded, loads the one an update left unloaded, and
    /// removes the marker of each job restarted or not loaded. A job that did not restart keeps its marker for the next update, and the managers are told.
    /// Answers those it restarted.
    pub(crate) fn restart(
        &self,
        bin: &Path,
        tree: &Tree,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Vec<Job> {
        let mut all = Vec::new();
        for job in Job::ALL {
            let marker = bin.join(job.marker());
            if !marker.exists() {
                continue;
            }
            let label = job.label();
            let target = LaunchdJob { label: &label }.target();
            match self.kick(job, &marker) {
                Ok(restarted) => {
                    if let Err(e) = fs::remove_file(&marker) {
                        writeln!(
                            err,
                            "co update: {}: {e}; the next update restarts {job} again",
                            marker.display()
                        )
                        .ok();
                    }
                    if restarted {
                        all.push(job);
                        writeln!(out, "co update: restarted {target}").ok();
                    }
                }
                Err(e) => {
                    writeln!(
                        err,
                        "co update: {target} did not restart as it should ({e}); the next update tries again"
                    )
                    .ok();
                    let failed = Failed {
                        tree: Some(tree.clone()),
                        step: Step::Restart(job),
                    };
                    self.told(&failed, err);
                }
            }
        }
        all
    }

    /// Restarts `job` if launchd has it loaded: whether it restarted. Where launchctl runs out of its time, what launchd
    /// runs for the job then decides.
    fn kick(&self, job: Job, marker: &Path) -> Result<bool, KickError> {
        let launchctl = Launchctl {
            env: self.env,
            within: self.waits.launchd,
        };
        let label = job.label();
        let launched = LaunchdJob { label: &label };
        let loaded = launched.loaded(&launchctl)?;
        // An empty marker names no plist that an update left unloaded.
        if loaded.is_none() && fs::metadata(marker)?.len() == 0 {
            return Ok(false);
        }
        if let Err(error) = job.note_ahead(&self.checkout) {
            tracing::warn!(%job, %error, "co update: the settings this job is to read are not written down");
        }
        let before = loaded.as_ref().and_then(|loaded| loaded.pid);
        match Update::start(&launchctl, launched, loaded, marker) {
            Err(KickError::Launchctl(RunError::Timeout { .. })) => {
                let mut took = self.took_over(before, launched.pid(&launchctl)?);
                if matches!(took, Err(Late::Starting { .. })) {
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "nothing announces that a process became another program"
                    )]
                    thread::sleep(self.waits.begins);
                    took = self.took_over(before, launched.pid(&launchctl)?);
                }
                took.map_err(KickError::Late)?;
            }
            ended => ended?,
        }
        Ok(true)
    }

    /// Whether `now`, the process that launchd runs for a job, began since `before` ran and runs the program that serves.
    fn took_over(&self, before: Option<Pid>, now: Option<Pid>) -> Result<(), Late> {
        let pid = now.ok_or(Late::Stopped)?;
        if before == Some(pid) {
            return Err(Late::Before(pid));
        }
        let file = Process(pid.0).file().ok_or(Late::Stopped)?;
        let bin = self.checkout.join("bin");
        if bin
            .join(CURRENT)
            .canonicalize()
            .is_ok_and(|serves| serves == file)
        {
            return Ok(());
        }
        let is_ours = bin
            .canonicalize()
            .is_ok_and(|bin| file.parent() == Some(&bin));
        Err(match is_ours {
            true => Late::Another { pid, file },
            false => Late::Starting { pid, file },
        })
    }

    /// Starts `job` anew as launchd has it `loaded`, or loads it from the plist that `marker` names. A job whose pinned
    /// code requirement is stale is loaded again from its plist, as a kickstart would spawn the new binary against the old
    /// requirement and launchd would refuse it with EX_CONFIG on every respawn. `marker` names that plist from before the
    /// job is unloaded, so the next update loads a job that this one left unloaded. Where it could not be loaded again, it
    /// is not unloaded.
    fn start(
        launchctl: &Launchctl<'_>,
        job: LaunchdJob<'_>,
        loaded: Option<Loaded>,
        marker: &Path,
    ) -> Result<(), KickError> {
        let loads = || match Handover::sandbox()? {
            Sandbox::Within => Err(KickError::Within),
            Sandbox::Starts | Sandbox::Unknown => Ok(()),
        };
        let Some(loaded) = loaded else {
            let plist = fs::read_to_string(marker)?;
            loads()?;
            LaunchdJob::load(launchctl, &plist)?;
            return Ok(());
        };
        match loaded {
            Loaded {
                stale: true,
                plist: Some(plist),
                ..
            } => {
                loads()?;
                fs::write(marker, &plist)?;
                job.unload(launchctl)?;
                LaunchdJob::load(launchctl, &plist)?;
            }
            Loaded { .. } => job.restart(launchctl)?,
        }
        Ok(())
    }

    /// The names of the programs in `bin` that run now.
    fn running(bin: &Path) -> io::Result<BTreeSet<OsString>> {
        let bin = bin.canonicalize()?;
        let files = Process::of_user()?.into_iter().filter_map(Process::file);
        Ok(files
            .filter(|file| file.parent() == Some(&bin))
            .filter_map(|file| file.file_name().map(OsStr::to_owned))
            .collect())
    }

    /// Removes each staging copy and, when the link moved from `previous`, each binary other than `tree`'s and
    /// `previous`, with its settings, its acts and its link to a page; then each page that no link leads to. One that still
    /// runs stays until the next time: a build of an index starts its program again for each crate.
    pub(crate) fn prune(
        bin: &Path,
        tree: &Tree,
        moved: Option<Option<&Path>>,
        err: &mut dyn Write,
    ) {
        let entries = match fs::read_dir(bin) {
            Ok(entries) => entries,
            Err(e) => {
                writeln!(err, "co update: {}: {e}", bin.display()).ok();
                return;
            }
        };
        let current = tree.binary();
        let (moved, running) = match moved.map(|_| Update::running(bin)) {
            None => (None, BTreeSet::new()),
            Some(Ok(running)) => (moved, running),
            Some(Err(e)) => {
                writeln!(err, "co update: each old program stays: {e}").ok();
                (None, BTreeSet::new())
            }
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let stale = match (Built::of(name), moved) {
                (Some(Built::Staged), _) => true,
                (Some(Built::Binary), Some(previous)) => {
                    let binary = Built::binary(name);
                    binary != current
                        && previous != Some(Path::new(binary))
                        && !running.contains(OsStr::new(binary))
                }
                (Some(Built::Binary), None) | (None, _) => false,
            };
            if !stale {
                continue;
            }
            let removed = match entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                true => fs::remove_dir_all(entry.path()),
                false => fs::remove_file(entry.path()),
            };
            if let Err(e) = removed {
                writeln!(err, "co update: {}: {e}", entry.path().display()).ok();
            }
        }
        if let Err(e) = Update::prune_pages(bin) {
            writeln!(
                err,
                "co update: an old page stays in {}: {e}",
                bin.display()
            )
            .ok();
        }
    }
}
