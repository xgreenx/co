//! The tests that start a fence, run on this machine for the newest commit of main whose checks passed. Nobody names a
//! commit or a test, and nothing waits for the result.

use std::{
    fs,
    io::Write,
    path::{
        Path,
        PathBuf,
    },
};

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

/// What a call holds until its end, in the folder of the versions.
const LOCK: &str = "fence-tests.lock";
/// How far the last one came, which the daemon follows.
const LAST_CALL: &str = "fence-tests.json";
/// What the last one says, beside it.
const LOG: &str = "fence-tests.log";
/// The folder that the tests are built in.
const FOLDER: &str = "fence-tests";

impl Way<'_> {
    /// Where a call writes how far it came, in the update's folder `builds`.
    pub(crate) fn fence_tests_end(builds: &Path) -> PathBuf {
        Proofs::folder_in(builds).join(LAST_CALL)
    }

    /// What a call says that the daemon starts.
    pub(crate) fn fence_tests_log(builds: &Path) -> PathBuf {
        Proofs::folder_in(builds).join(LOG)
    }

    /// Runs the tests of the newest commit whose checks passed and writes what came of them, unless they ran at it already or
    /// another call goes on.
    pub fn tests_fence(&self, out: &mut dyn Write) -> Result<(), Refusal> {
        let lock = self.folder().join(LOCK);
        let unlocked = |e| Refusal::new(format!("{}: {e}", lock.display()));
        fs::create_dir_all(self.folder()).map_err(unlocked)?;
        let Some(_lock) = FileLock::try_open(&lock).map_err(unlocked)? else {
            return Ok(());
        };
        let file = Way::fence_tests_end(&self.update.builds);
        let unkept = |e| Refusal::new(format!("{}: {e}", file.display()));
        let ran = match LastCall::read(&file).map_err(unkept)? {
            Some(LastCall {
                end: End::Ran { commit, .. },
                ..
            }) => Some(commit),
            _ => None,
        };
        let mut found = None;
        let end = match self.tested(ran.as_ref(), &mut found, out) {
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
        ran: Option<&Sha>,
        found: &mut Option<Sha>,
        out: &mut dyn Write,
    ) -> Result<Option<End>, Refusal> {
        let named = self.stands()?.named;
        let folder = self.folder().join(FOLDER);
        let apart = |wanted: Wanted| Wanted {
            folder: folder.clone(),
            ..wanted
        };
        let mut wanted = apart(match self.passed_since(&named)? {
            Some(newest) => newest,
            None => self.wanted(named)?,
        });
        if ran == Some(&wanted.commit.rev) {
            return Ok(None);
        }
        let newer = |than: &Commit| Ok(self.passed_since(than)?.map(apart));
        let results = self.builds.tests(&mut wanted, &newer);
        let commit = wanted.commit.rev;
        *found = Some(commit.clone());
        if let Err(error) = fs::remove_dir_all(&folder).if_there() {
            tracing::warn!(folder = %folder.display(), %error, "co version: the files of the tests stay");
        }
        let results = results?;
        let mut said = format!(
            "The tests of {commit} that start a fence:\n{}",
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
        let file = LastCall::said(&Way::fence_tests_end(&self.update.builds));
        file.replace_with(said.as_bytes())
            .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))?;
        Ok(Some(End::Ran {
            commit,
            red: results.red,
            left: results.left,
        }))
    }
}
