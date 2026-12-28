//! Who runs the tests that start a fence: a call of `co version` beside the daemon.

use std::{
    io,
    path::PathBuf,
    thread,
};

use co_core::Refusal;
use co_watch::fencetests::{
    FenceTests,
    RunsTests,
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
}

impl RunsTests for LiveTests {
    fn start(&self) -> io::Result<()> {
        let beside = Beside {
            main: &self.main,
            log: &self.log,
        };
        let words = ["version", "next", "--by-itself", "--fence-tests"];
        let mut call = beside.start(&words)?;
        // Without somebody who waits, the system keeps its end as long as the daemon runs.
        thread::Builder::new()
            .name("fence tests".to_owned())
            .spawn(move || call.wait())
            .map(drop)
    }
}

impl Daemon {
    /// The duty that has these tests run; none over a copy of the store, nor where `version.toml` has this machine build
    /// no version.
    pub(crate) fn fence_tests(
        &self,
        common: &Common<'_>,
    ) -> Result<Option<FenceTests<LiveTests>>, Refusal> {
        let builds_here = || -> Result<bool, Refusal> {
            Ok(Trials::of(&self.build)?.next.is_some_and(|next| next.here))
        };
        if self.serves != Serves::Company || !builds_here()? {
            return Ok(None);
        }
        let builds = self.home.work().join(BUILDS);
        let runs = LiveTests {
            main: self.main.clone(),
            log: Way::fence_tests_log(&builds),
        };
        let end = Way::fence_tests_end(&builds);
        let unlaid = |e| Refusal::new(format!("{}: {e}", end.display()));
        FenceTests::of(runs, end.clone(), common.proven_heard.clone())
            .map(Some)
            .map_err(unlaid)
    }
}
