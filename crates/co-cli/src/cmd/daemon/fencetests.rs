//! Who runs the tests of `co` on this machine: a call of `co version` beside the daemon.

use std::{
    io,
    path::PathBuf,
    thread,
};

use co_callers::Tested;
use co_core::Refusal;
use co_watch::fencetests::{
    Fenced,
    RunsTests,
    SuiteTests,
    Tests,
    Whole,
};

use super::{
    Daemon,
    common::Common,
    serves::Serves,
};
use crate::cmd::update::{
    BUILDS,
    own::Beside,
    version::{
        ByDaemon,
        Trials,
        Way,
    },
};

/// What starts the call.
pub struct LiveTests {
    /// The main checkout.
    main: PathBuf,
    /// The log of the last call.
    log: PathBuf,
    /// Which it runs.
    tested: Tested,
}

impl RunsTests for LiveTests {
    fn start(&self) -> io::Result<()> {
        let beside = Beside {
            main: &self.main,
            log: &self.log,
        };
        let which = match self.tested {
            Tested::Fenced => "--fence-tests",
            Tested::All => "--whole-suite",
        };
        let mut call = beside.start(&["version", "next", "--by-itself", which])?;
        // Without somebody who waits, the system keeps its end as long as the daemon runs.
        thread::Builder::new()
            .name("tests of co".to_owned())
            .spawn(move || call.wait())
            .map(drop)
    }
}

impl Daemon {
    /// The duty that has the tests run that start a fence; none over a copy of the store, nor where `version.toml` has this
    /// machine build no version.
    pub(crate) fn fence_tests(
        &self,
        common: &Common<'_>,
    ) -> Result<Option<SuiteTests<Fenced, LiveTests>>, Refusal> {
        let builds = self.builds_here()?;
        builds
            .map(|_| self.tests(Tested::Fenced, Fenced(common.proven_heard.clone())))
            .transpose()
    }

    /// The one that has the whole suite run; none too where `version.toml` names no time for it.
    pub(crate) fn whole_suite(
        &self,
    ) -> Result<Option<SuiteTests<Whole, LiveTests>>, Refusal> {
        let from = self.builds_here()?.and_then(|next| next.whole_suite);
        from.map(|from| self.tests(Tested::All, Whole(from)))
            .transpose()
    }

    /// How the daemon brings the versions where this machine builds them.
    fn builds_here(&self) -> Result<Option<ByDaemon>, Refusal> {
        match self.serves {
            Serves::Company => Ok(Trials::of(&self.build)?.next.filter(|next| next.here)),
            _ => Ok(None),
        }
    }

    fn tests<T: Tests>(
        &self,
        tested: Tested,
        tests: T,
    ) -> Result<SuiteTests<T, LiveTests>, Refusal> {
        let builds = self.home.work().join(BUILDS);
        let runs = LiveTests {
            main: self.main.clone(),
            log: Way::tests_log(&builds, tested),
            tested,
        };
        let end = Way::tests_end(&builds, tested);
        let unlaid = |e| Refusal::new(format!("{}: {e}", end.display()));
        SuiteTests::of(tests, runs, end.clone()).map_err(unlaid)
    }
}
