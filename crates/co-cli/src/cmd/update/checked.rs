//! What a new binary must answer before it takes over: every command it lists, the settings and the acts.

use std::fs;
use std::io::Write;
use std::path::Path;

use co_core::company::Settings;
use co_core::{Acts, ActsError, Build, Command, CommandRunner as _, Done, System};
use sha2::{Digest, Sha256};
use thiserror::Error;

use super::{CHECK, CURRENT, CommandPath, START, Sources, Step, Stop, Tree, Update};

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
    pub(crate) fn serves(&self, binary: &Path, tree: &Tree, fresh: bool, err: &mut dyn Write) -> Result<(), Stop> {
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

    /// The digest of the settings the services read at their start, as the commit of `sources` holds them, once `binary`
    /// read each from the checkout; refused when one does not read. None for a binary that has no `co settings`.
    pub(crate) fn settings(&self, binary: &Path, sources: &Sources) -> Result<Option<String>, Stop> {
        let Sources { commit, tree, .. } = sources;
        let stopped = |fault: Unfit| {
            Stop::new(
                Some(tree),
                Step::Settings,
                format!("no service restarts: {} {fault}", tree.binary()),
            )
        };
        if !self.lists(binary, &["settings"]).map_err(stopped)? {
            return Ok(None);
        }
        let read = self.asked(binary, vec!["settings".to_owned()]).map_err(stopped)?;
        let files: Vec<String> = String::from_utf8_lossy(&read.stdout)
            .lines()
            .map(|file| format!("build/{file}"))
            .collect();
        let named = ["ls-tree", commit.as_str(), "--"]
            .into_iter()
            .chain(files.iter().map(String::as_str));
        let held = self.printed(&named.collect::<Vec<_>>())?;
        Ok(Some(hex::encode(Sha256::digest(held))))
    }

    /// The first of `binary`'s `--help`, `commands` and each listed command's `--help` that it does not answer, as
    /// "does not serve `co msg send --help` (exit 2)".
    fn answers(&self, binary: &Path) -> Result<(), Unfit> {
        self.asked(binary, CommandPath::default().help())?;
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
        let asked = format!("`co {}`", args.join(" "));
        let argv = [binary.display().to_string()].into_iter().chain(args);
        let why = match System::default().run(&Command::new(argv, START).env(self.env.clone())) {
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
