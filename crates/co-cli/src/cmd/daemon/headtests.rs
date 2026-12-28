//! `pr.tested`: whether the tests of a request that GitHub runs no check of passed, by the runs of this computer.

use std::path::Path;

use co_core::{
    At,
    Env,
    Home,
    Refusal,
    Sha,
};
use co_github::{
    Compare,
    Copies,
};
use co_messages::answer::{
    Answer,
    Asking,
};
use co_review::{
    change::Checkout,
    tested::{
        EndedRun,
        TellsTested,
        TestRuns,
        Tested,
        TestedRoute,
        UncheckedHead,
        Untested,
    },
};
use co_run::{
    NamedTests,
    Runs,
};
use co_store::settings::SettingsSet;

use super::pressing::LiveLooks;
use crate::main_head::MainHead;

/// The test runs that the queue below a home keeps.
pub struct HomeRuns<'h>(pub &'h Home);

impl TestRuns for HomeRuns<'_> {
    fn last_run(
        &self,
        tree: &str,
        folder: &Path,
        words: &str,
        since: At,
    ) -> Result<Option<EndedRun>, Refusal> {
        let last = Runs::home(self.0)?.last_of(tree, folder, words, since)?;
        Ok(last.map(|(id, passed)| EndedRun { id, passed }))
    }

    fn whole_run(&self, words: &str) -> String {
        NamedTests::whole_run(words, "a merge asks for every test")
    }
}

/// Reads the head of a request in the copy of its repository, and the runs on its files.
pub struct HeadRuns<'l> {
    /// The company's settings.
    pub set: &'l SettingsSet,
    /// Its main checkout.
    pub main: &'l Path,
    /// The home of the runs.
    pub home: &'l Home,
    /// The copies of the repositories; one that lacks a commit fetches it.
    pub copies: &'l Copies,
}

impl HeadRuns<'_> {
    /// By the rows that the main branch held at its last fetch: an edit in the checkout asks for no fewer runs.
    fn read(&self, head: &UncheckedHead) -> Result<Tested, Refusal> {
        let env = Env::current();
        let main = MainHead::of(&env, self.main);
        let gated = main.gated_at(&main.pin()?, &self.set.config)?;
        let UncheckedHead {
            pr,
            sha,
            base,
            fork,
            task,
        } = head;
        let read = |folder: &Path, start: &Sha, compare: &Compare| {
            let paths: Vec<&str> = compare.paths().into_iter().collect();
            Untested {
                repo: &pr.repo,
                base: start.as_str(),
                head: sha,
                paths: &paths,
                clone: &Checkout::at(folder),
                task: task.as_deref(),
                fork: *fork,
            }
            .stands(&gated.approvals.merge, &HomeRuns(self.home))
        };
        let stands = self.copies.reading(&pr.repo, (base, sha), read);
        stands.map_err(Refusal::of)?
    }
}

impl TellsTested for HeadRuns<'_> {
    fn tested(&self, head: &UncheckedHead) -> Tested {
        self.read(head).unwrap_or_else(|error| {
            tracing::warn!(pr = %head.pr, %error, "co daemon: whether its tests passed is not known");
            Tested::Owed(format!("whether its tests passed is not known: {error}"))
        })
    }
}

/// Answers a merge that a command makes.
pub struct TestedHeads(pub LiveLooks);

impl Answer<TestedRoute> for TestedHeads {
    fn answer(&self, _: &Asking, head: UncheckedHead) -> Result<Tested, Refusal> {
        let set = self.0.settings();
        Ok(self.0.company(&set).tests.tested(&head))
    }
}
