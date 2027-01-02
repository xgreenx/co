//! The tests for macOS alone, run on this machine for the newest commit of main whose checks passed, once a change since
//! they ran touches them or the code of the sandbox. Nobody names a commit or a test, and nothing waits for the result.

use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{
        Path,
        PathBuf,
    },
};

use co_callers::Suite;
use co_core::{
    MAC_TESTED,
    Refusal,
    Replace as _,
    SANDBOX_WORDS,
    Sha,
};
use co_github::Commit;
use co_watch::fencetests::{
    Asked,
    End,
    LastCall,
};
use jiff::Timestamp;

use super::{
    own::{
        Unbuilt,
        Wanted,
    },
    proofs::Proofs,
    version::{
        Tail,
        Way,
    },
};
use crate::{
    cmd::msg::Print as _,
    git_in::GitIn,
};

/// What a call holds until its end, in the folder of the versions.
pub(crate) const LOCK: &str = "fence-tests.lock";
/// How far the last one came, which the daemon follows.
const LAST_CALL: &str = "fence-tests.json";
/// What the last one says, beside it.
const LOG: &str = "fence-tests.log";
/// The folder that the tests are built in.
pub(crate) const FOLDER: &str = "fence-tests";

impl Way<'_> {
    /// Where a call writes how far it came, in the update's folder `builds`.
    pub(crate) fn fence_tests_end(builds: &Path) -> PathBuf {
        Proofs::folder_in(builds).join(LAST_CALL)
    }

    /// What a call says that the daemon starts.
    pub(crate) fn fence_tests_log(builds: &Path) -> PathBuf {
        Proofs::folder_in(builds).join(LOG)
    }

    /// Has the daemon run them anew, also at a commit that they ran at before, and says where their result will stand. They
    /// start sandboxes, which start in no session.
    pub fn asks_tests(&self, out: &mut dyn Write) -> Result<(), Refusal> {
        if !self.daemon()?.is_some_and(|next| next.here) {
            return Err(Refusal::new(
                "no daemon runs the tests for macOS alone here: `build/version.toml` has this machine build no version",
            ));
        }
        let folder = self.folder();
        fs::create_dir_all(&folder)
            .map_err(|e| Refusal::new(format!("{}: {e}", folder.display())))?;
        let file = Way::fence_tests_end(&self.update.builds);
        let asked = Asked {
            at: Timestamp::now(),
        };
        asked
            .keep(&file)
            .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))?;
        out.print(format_args!(
            "The daemon runs the tests for macOS alone, at the newest commit of main whose checks passed: this call starts \
             none. `co run list` shows them.\nHow they end: {}\nWhat they say: {}\n",
            file.display(),
            LastCall::said(&file).display()
        ))
    }

    /// Runs the tests of the newest commit whose checks passed and writes what came of them, unless another call goes on, or
    /// no change since they ran touches them and nobody asked for them.
    pub fn tests_fence(&self, out: &mut dyn Write) -> Result<(), Refusal> {
        let folder = self.folder();
        let unmade = |e| Refusal::new(format!("{}: {e}", folder.display()));
        fs::create_dir_all(&folder).map_err(unmade)?;
        let Some(_lock) = self.locks_free(LOCK)? else {
            return Ok(());
        };
        let file = Way::fence_tests_end(&self.update.builds);
        let unkept = |e| Refusal::new(format!("{}: {e}", file.display()));
        let last = LastCall::read(&file).map_err(unkept)?.map(|last| last.end);
        let asked = Asked::open(&file).map_err(unkept)?;
        let (ran, waits) = match last {
            Some(End::Ran { .. }) if asked.is_some() => (None, None),
            Some(End::Ran { commit, .. }) => (Some(commit), None),
            Some(End::GaveWay { since }) => (None, Some(since)),
            Some(End::NotRun { .. }) | None => (None, None),
        };
        let mut found = None;
        let end = match self.tested((ran.as_ref(), waits), &mut found, out) {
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
        last.keep(&file).map_err(unkept)?;
        match (&last.end, asked) {
            (End::Ran { .. }, Some(asked)) => asked.meet(&file).map_err(unkept),
            _ => Ok(()),
        }
    }

    /// What came of the tests, at the commit `found`; none where no change touches them since they `ran`, whatever came of
    /// them then. They have given way to the builds of versions since `waits`, where the call before did.
    fn tested(
        &self,
        (ran, waits): (Option<&Sha>, Option<Timestamp>),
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
            None => self.proven(named)?,
        });
        if let Some(ran) = ran
            && (*ran == wanted.commit.rev || !self.touches_tests(&wanted, ran)?)
        {
            return Ok(None);
        }
        let newer = |than: &Commit| Ok(self.passed_since(than)?.map(apart));
        let results = self.builds.tests(&mut wanted, &newer);
        if matches!(results, Err(Unbuilt::GivesWay)) {
            let since = waits.unwrap_or_else(Timestamp::now);
            return Ok(Some(End::GaveWay { since }));
        }
        let commit = wanted.commit.rev;
        *found = Some(commit.clone());
        let results = results?;
        let mut said =
            format!("The tests of {commit} for macOS alone:\n{}", results.said);
        for test in &results.left {
            said.push_str(&format!(
                "not run, for this machine has no `node`: {test}\n"
            ));
        }
        for test in &results.red {
            said.push_str(&format!("failed: {test}\n"));
        }
        for test in &results.late {
            said.push_str(&format!("not ended when the time was over: {test}\n"));
        }
        out.print(format_args!("{said}"))?;
        let file = LastCall::said(&Way::fence_tests_end(&self.update.builds));
        file.replace_with(said.as_bytes())
            .map_err(|e| Refusal::new(format!("{}: {e}", file.display())))?;
        Ok(Some(End::Ran {
            commit,
            red: results.red.into_iter().chain(results.late).collect(),
            left: results.left,
        }))
    }

    /// Whether the commit of `wanted` differs from the one that they `ran` at in one of the tests, in the [`MAC_TESTED`], or in
    /// a file that holds one of the [`SANDBOX_WORDS`] at either.
    fn touches_tests(&self, wanted: &Wanted, ran: &Sha) -> Result<bool, Refusal> {
        let there = GitIn::of(&wanted.history, self.update.env);
        let commits = [ran.as_str(), wanted.commit.rev.as_str()];
        let names = ["diff", "--name-only", "--no-renames", "-z"];
        let changed = there.git(&[&names[..], &commits, &["--"]].concat())?;
        let changed: BTreeSet<&str> = changed.split_terminator('\0').collect();
        let is_tested = |file: &str| {
            let file = Path::new(file);
            MAC_TESTED.iter().any(|tested| file.starts_with(tested))
        };
        if changed
            .iter()
            .any(|file| Suite::of(file).is_some() || is_tested(file))
        {
            return Ok(true);
        }
        let words = SANDBOX_WORDS.iter().flat_map(|word| ["-e", *word]);
        let search = [
            "grep",
            "--files-with-matches",
            "--fixed-strings",
            "-I",
            "-z",
        ];
        let search: Vec<&str> = search.into_iter().chain(words).chain(commits).collect();
        let found = there.ended(&search, "")?;
        // It exits 1 where no file holds any.
        if !matches!(found.code, Some(0 | 1)) {
            return Err(Refusal::new(format!(
                "what the sandbox of {ran} is made of was not read: {}",
                found.said().trim()
            )));
        }
        let found = String::from_utf8_lossy(&found.stdout).into_owned();
        // Each begins with its commit.
        let mut files = found
            .split_terminator('\0')
            .filter_map(|file| file.split_once(':'));
        Ok(files.any(|(_, file)| changed.contains(file)))
    }
}
