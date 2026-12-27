//! How the new binary takes over: the link turns to it, the launchd jobs restart onto it, and what no link
//! needs any more is removed.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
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
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    Build,
    Command,
    CommandRunner as _,
    IfThere as _,
    RunError,
    System,
    company::LAUNCHD_PREFIX,
};

use super::{
    Found,
    Noted,
    Source,
};
use co_watch::ends::{
    Builds,
    Halted,
    Waited,
};
use jiff::SignedDuration;
use rustix::process::getuid;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use super::{
    CURRENT,
    Failed,
    START,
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
const AT_EACH_USE: [&str; 2] = ["build/expected.toml", "docs/org.md"];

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
    /// `co msg ring`, which rings members who are down.
    Ring,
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
    pub(crate) const ALL: [Job; 5] =
        [Job::Webhook, Job::Ring, Job::Page, Job::Slack, Job::Daemon];

    /// Its launchd label.
    fn label(self) -> String {
        let job = match self {
            Job::Webhook => "webhook",
            Job::Ring => "ring",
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
            Job::Ring => ".co-restart-ring",
            Job::Page => ".co-restart-page",
            Job::Slack => ".co-restart-slack",
            Job::Daemon => ".co-restart-daemon",
        }
    }

    /// Its notes in `bin`: the settings it read since its start, each with what it found, written as it reads them.
    pub fn notes(self) -> &'static str {
        match self {
            Job::Webhook => ".co-settings-webhook",
            Job::Ring => ".co-settings-ring",
            Job::Page => ".co-settings-page",
            Job::Slack => ".co-settings-slack",
            Job::Daemon => ".co-settings-daemon",
        }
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
        let Some(noted) = Noted::of(&bin.join(self.notes())) else {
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

    /// This user's GUI domain, where launchd loads the job.
    fn domain() -> String {
        format!("gui/{}", getuid().as_raw())
    }

    /// The job in this user's GUI domain, as `launchctl` names it.
    fn target(self) -> String {
        format!("{}/{}", Job::domain(), self.label())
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
    /// It has no notes that read.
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
            Why::NoNotes => write!(f, "{job} has no notes of what it read"),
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

/// What `launchctl print` says of a loaded job that decides its restart.
#[derive(Debug, PartialEq, Eq)]
struct Printed {
    /// launchd pinned a code requirement for the job's program that the binary now at its path no longer meets
    /// (`needs LWCR update` among its properties).
    stale: bool,
    /// The plist launchd loaded the job from.
    plist: Option<String>,
}

impl Printed {
    /// The print's text read for the job's own properties and path, its first of each.
    fn of(text: &str) -> Printed {
        let field = |name: &str| {
            text.lines()
                .find_map(|line| line.trim().strip_prefix(name)?.strip_prefix(" = "))
                .map(str::to_owned)
        };
        Printed {
            stale: field("properties").is_some_and(|properties| {
                properties
                    .split(" | ")
                    .any(|property| property == "needs LWCR update")
            }),
            plist: field("path"),
        }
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
            let target = job.target();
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
                        "co update: {target} did not restart ({e}); the next update tries again"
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

    /// Lets the builds that the daemon has going end, for they end with it, and no other begin until what this gives is
    /// dropped. It says on `out` which it waits for. Where that cannot be told, the restart goes on.
    pub(crate) fn builds_end(
        &self,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Option<Halted> {
        let indexing = self.indexing.as_ref()?;
        self.waited(indexing, out)
            .inspect_err(|e| {
                writeln!(
                    err,
                    "co update: the restart of {} waits for no build: {e}",
                    Job::Daemon
                )
                .ok();
            })
            .ok()
    }

    fn waited(&self, indexing: &Builds, out: &mut dyn Write) -> io::Result<Halted> {
        let halted = indexing.halt()?;
        let builds = halted.under_way()?.join(" and ");
        if builds.is_empty() {
            return Ok(halted);
        }
        let (daemon, longest) =
            (Job::Daemon, SignedDuration::try_from(self.longest_wait));
        let longest = longest.map_err(io::Error::other)?;
        writeln!(
            out,
            "co update: the restart of {daemon} waits for the build of {builds}, {longest:#} at most"
        )?;
        let why = match halted.ended_within(self.longest_wait)? {
            Waited::Ended => return Ok(halted),
            Waited::TooLong => "it took too long",
            Waited::AtOnce => "the version before comes back at once",
        };
        writeln!(
            out,
            "co update: the restart of {daemon} cuts off the build of {builds}: {why}"
        )?;
        Ok(halted)
    }

    /// Restarts `job` if launchd has it loaded: whether it restarted. A job whose pinned code requirement is stale
    /// is loaded again from its plist, as a kickstart would spawn the new binary against the old requirement and
    /// launchd would refuse it with EX_CONFIG on every respawn. `marker` names that plist from before the job is
    /// unloaded, so the next update loads a job that this one left unloaded. Where it could not be loaded again, it is not
    /// unloaded.
    fn kick(&self, job: Job, marker: &Path) -> Result<bool, KickError> {
        let launchctl = |args: &[&str]| {
            let argv = ["launchctl"]
                .iter()
                .chain(args)
                .map(|arg| (*arg).to_owned());
            System::default().run(&Command::new(argv, START).env(self.env.clone()))
        };
        let loads = || match Handover::sandbox()? {
            Sandbox::Within => Err(KickError::Within),
            Sandbox::Starts | Sandbox::Unknown => Ok(()),
        };
        let target = job.target();
        let printed = launchctl(&["print", &target])?;
        if !printed.succeeded() {
            let plist = fs::read_to_string(marker)?;
            if plist.is_empty() {
                return Ok(false);
            }
            loads()?;
            launchctl(&["bootstrap", &Job::domain(), &plist])?.checked()?;
            return Ok(true);
        }
        match Printed::of(&String::from_utf8_lossy(&printed.stdout)) {
            Printed {
                stale: true,
                plist: Some(plist),
            } => {
                loads()?;
                fs::write(marker, &plist)?;
                launchctl(&["bootout", &target])?.checked()?;
                launchctl(&["bootstrap", &Job::domain(), &plist])?.checked()?;
            }
            Printed { .. } => {
                launchctl(&["kickstart", "-k", &target])?.checked()?;
            }
        }
        Ok(true)
    }

    /// Removes each staging copy and, when the link moved from `previous`, each binary other than `tree`'s and
    /// `previous`, with its settings, its acts and its link to a page; then each page that no link leads to.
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
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let stale = match (Built::of(name), moved) {
                (Some(Built::Staged), _) => true,
                (Some(Built::Binary), Some(previous)) => {
                    let binary = Built::binary(name);
                    binary != current && previous != Some(Path::new(binary))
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
