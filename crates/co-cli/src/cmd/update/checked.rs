//! What a new binary must answer before it takes over: every command it lists, the settings and the acts.

use std::{
    fs,
    io::Write,
    path::Path,
    time::Duration,
};

use co_core::{
    Acts,
    ActsError,
    Build,
    Command,
    CommandRunner as _,
    Done,
    System,
    company::Settings,
};
use thiserror::Error;

use super::{
    CHECK,
    CURRENT,
    CommandPath,
    Sources,
    Step,
    Stop,
    Tree,
    Update,
};

/// Why a new binary does not take over, said after its name.
#[derive(Debug, Error)]
pub(crate) enum Unfit {
    /// It does not answer a command.
    #[error("does not serve {asked} ({why})")]
    Unserved {
        /// The command, in backticks.
        asked: String,
        /// What it said, or how it ended.
        why: String,
    },
    /// The acts beside it do not read.
    #[error("does not read: {0}")]
    Unread(ActsError),
}

impl Update<'_> {
    /// Whether `binary` reads the acts in `staged`; this program reads them for one that has no command for it.
    pub(crate) fn reads(&self, binary: &Path, staged: &Path) -> Result<(), Unfit> {
        if self.lists(binary, &CHECK)? {
            let argv = CHECK
                .map(str::to_owned)
                .into_iter()
                .chain([staged.display().to_string()]);
            return self.asked(binary, argv.collect()).map(drop);
        }
        let build = Build::at(self.checkout.join("build"));
        Acts::of(staged, &build).map(drop).map_err(Unfit::Unread)
    }

    /// Refused unless `binary` answers `--help`, `commands` and the `--help` of each command `commands` lists; a
    /// binary this update built is then removed, one an earlier update left stays for the next try.
    pub(crate) fn serves(
        &self,
        binary: &Path,
        tree: &Tree,
        fresh: bool,
        err: &mut dyn Write,
    ) -> Result<(), Stop> {
        let Err(fault) = self.answers(binary) else {
            return Ok(());
        };
        if fresh {
            for file in [binary, &Settings::beside(binary)] {
                if let Err(e) = fs::remove_file(file) {
                    writeln!(err, "co update: {}: {e}", file.display()).ok();
                }
            }
        }
        Err(Stop::new(
            Some(tree),
            Step::Serve,
            format!("{} {fault}; {CURRENT} still serves", tree.binary()),
        ))
    }

    /// Refuses `binary` when a setting it reads at a start, as the commit of `sources` holds it, does not read. A binary
    /// without `co settings` is taken as it is.
    pub(crate) fn settings(&self, binary: &Path, sources: &Sources) -> Result<(), Stop> {
        let stopped = |fault: Unfit| {
            Stop::new(
                Some(&sources.tree),
                Step::Settings,
                format!("no service restarts: {} {fault}", sources.tree.binary()),
            )
        };
        if self.lists(binary, &["settings"]).map_err(stopped)? {
            self.asked(binary, vec!["settings".to_owned()])
                .map_err(stopped)?;
        }
        Ok(())
    }

    /// Has `binary`, which serves, lay the hooks that git runs in the main checkout, and tells what it said of them. A
    /// binary without `co settings lay` lays none. A hook that it could not lay stops no update: `co settings check`
    /// names one that is missing.
    pub(crate) fn hooks(&self, binary: &Path, err: &mut dyn Write) {
        let lay = || {
            if !self.lists(binary, &["settings", "lay"])? {
                return Ok(None);
            }
            let checkout = self.checkout.display().to_string();
            let args = ["settings", "lay", "--hooks", &checkout].map(str::to_owned);
            self.asked(binary, args.into()).map(Some)
        };
        match lay() {
            Ok(Some(done)) => {
                err.write_all(&done.stderr).ok();
            }
            Ok(None) => {}
            Err(fault) => {
                writeln!(
                    err,
                    "co update: git's hooks are not laid: {} {fault}",
                    binary.display()
                )
                .ok();
            }
        }
    }

    /// The first of `binary`'s `--help`, `commands` and each listed command's `--help` that it does not answer, as
    /// "does not serve `co msg send --help` (exit 2)".
    fn answers(&self, binary: &Path) -> Result<(), Unfit> {
        self.asked_within(self.waits.first, binary, CommandPath::default().help())?;
        let listed = self.asked(binary, vec!["commands".to_owned()])?;
        for line in String::from_utf8_lossy(&listed.stdout).lines() {
            let Ok(path) = line.parse::<CommandPath>();
            self.asked(binary, path.help())?;
        }
        Ok(())
    }

    /// Whether `binary` has the command of these `words`.
    pub(crate) fn lists(&self, binary: &Path, words: &[&str]) -> Result<bool, Unfit> {
        let listed = self.asked(binary, vec!["commands".to_owned()])?;
        let words = words.join(" ");
        Ok(String::from_utf8_lossy(&listed.stdout)
            .lines()
            .any(|line| line == words))
    }

    /// What `binary` answers to `args`; its failure in words, as "does not serve `co commands` (exit 2)".
    pub(crate) fn asked(&self, binary: &Path, args: Vec<String>) -> Result<Done, Unfit> {
        self.asked_within(self.waits.later, binary, args)
    }

    /// The same, given up on after `time`.
    fn asked_within(
        &self,
        time: Duration,
        binary: &Path,
        args: Vec<String>,
    ) -> Result<Done, Unfit> {
        let asked = format!("`co {}`", args.join(" "));
        let argv = [binary.display().to_string()].into_iter().chain(args);
        let why = match System::default()
            .run(&Command::new(argv, time).env(self.env.clone()))
        {
            Ok(done) if done.succeeded() => return Ok(done),
            Ok(done) => {
                let stderr = done.said();
                match (stderr.is_empty(), done.code) {
                    (false, _) => stderr,
                    (true, Some(code)) => format!("exit {code}"),
                    (true, None) => format!("signal {}", done.signal.unwrap_or_default()),
                }
            }
            Err(e) => e.to_string(),
        };
        Err(Unfit::Unserved { asked, why })
    }
}
