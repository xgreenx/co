//! The tests of `co` that run on this machine: those that start a fence, for the newest commit of main whose checks passed,
//! and the whole suite, for the newest numbered version. Nobody names a commit or a test, and nothing waits for the result.

use std::{
    fs,
    io::Write,
    path::{
        Path,
        PathBuf,
    },
};

use co_callers::Tested;
use co_core::{
    IfThere as _,
    Refusal,
    Replace as _,
    Sha,
};
use co_github::Commit;
use co_sys::FileLock;
use co_watch::fencetests::{
    End,
    LastCall,
};
use jiff::Timestamp;

use super::{
    own::Wanted,
    proofs::Proofs,
    version::{
        Tail,
        Way,
    },
};
use crate::cmd::msg::Print as _;

/// Where a call keeps what it makes of its tests.
trait Kept {
    /// The folder that they are built in, in that of the versions. The other files of the call have its name.
    fn folder(self) -> &'static str;
}

impl Kept for Tested {
    fn folder(self) -> &'static str {
        match self {
            Tested::Fenced => "fence-tests",
            Tested::All => "whole-suite",
        }
    }
}

impl Way<'_> {
    /// Where a call writes how far it came, in the update's folder `builds`: the daemon follows it.
    pub(crate) fn tests_end(builds: &Path, tested: Tested) -> PathBuf {
        Proofs::folder_in(builds)
            .join(tested.folder())
            .with_extension("json")
    }

    /// What a call says that the daemon starts.
    pub(crate) fn tests_log(builds: &Path, tested: Tested) -> PathBuf {
        Proofs::folder_in(builds)
            .join(tested.folder())
            .with_extension("log")
    }

    /// Runs the tests `tested` of their newest commit and writes what came of them, unless they ran at it already or another
    /// call goes on.
    pub fn tests(&self, tested: Tested, out: &mut dyn Write) -> Result<(), Refusal> {
        let lock = self.folder().join(tested.folder()).with_extension("lock");
        let unlocked = |e| Refusal::new(format!("{}: {e}", lock.display()));
        fs::create_dir_all(self.folder()).map_err(unlocked)?;
        let Some(_lock) = FileLock::try_open(&lock).map_err(unlocked)? else {
            return Ok(());
        };
        let file = Way::tests_end(&self.update.builds, tested);
        let unkept = |e| Refusal::new(format!("{}: {e}", file.display()));
        let ran = match LastCall::read(&file).map_err(unkept)? {
            Some(LastCall {
                end: End::Ran { commit, .. },
                ..
            }) => Some(commit),
            _ => None,
        };
        let mut found = None;
        let end = match self.tested(tested, ran.as_ref(), &mut found, out) {
            Ok(None) => return Ok(()),
            Ok(Some(end)) => end,
            Err(why) => {
                out.print(format_args!("{why}\n"))?;
                End::NotRun {
                    commit: found,
                    why: Tail(&why.to_string()).to_string(),
                }
            }
        };
        let last = LastCall {
            at: Timestamp::now(),
            end,
        };
        last.keep(&file).map_err(unkept)
    }

    /// What came of the tests, at the commit `found`; none where that is the one they `ran` at before.
    fn tested(
        &self,
        tested: Tested,
        ran: Option<&Sha>,
        found: &mut Option<Sha>,
        out: &mut dyn Write,
    ) -> Result<Option<End>, Refusal> {
        let named = self.stands()?.named;
        let folder = self.folder().join(tested.folder());
        let apart = |wanted: Wanted| Wanted {
            folder: folder.clone(),
            ..wanted
        };
        let newest = |than: &Commit| match tested {
            Tested::Fenced => self.passed_since(than),
            Tested::All => self.numbered(than),
        };
        let mut wanted = apart(match (newest(&named)?, tested) {
            (Some(newest), _) => newest,
            (None, Tested::Fenced) => self.wanted(named)?,
            (None, Tested::All) => return Ok(None),
        });
        if ran == Some(&wanted.commit.rev) {
            return Ok(None);
        }
        let newer = |than: &Commit| Ok(newest(than)?.map(apart));
        let results = self.builds.tests(tested, &mut wanted, &newer);
        let commit = wanted.commit.rev;
        *found = Some(commit.clone());
        if let Err(error) = fs::remove_dir_all(&folder).if_there() {
            tracing::warn!(folder = %folder.display(), %error, "co version: the files of the tests stay");
        }
        let results = results?;
        let mut said = format!(
            "The tests of {commit}{}:\n{}",
            match tested {
                Tested::Fenced => " that start a fence",
                Tested::All => "",
            },
            results.said
        );
        for test in &results.left {
            said.push_str(&format!(
                "not run, for this machine has no `node`: {test}\n"
            ));
        }
        for test in &results.red {
            said.push_str(&format!("failed: {test}\n"));
        }
        out.print(format_args!("{said}"))?;
        let file = LastCall::said(&Way::tests_end(&self.update.builds, tested));
        file.replace_with(said.as_bytes())
            .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))?;
        Ok(Some(End::Ran {
            commit,
            red: results.red,
            left: results.left,
        }))
    }
}
