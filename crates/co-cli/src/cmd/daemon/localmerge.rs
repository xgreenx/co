//! `change.merge`: the daemon alone moves the main branch of a repository that stands on this computer.

use std::{
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    ChangeId,
    ChangeName,
    Env,
    Home,
    Refusal,
    Sha,
    UnreadFiles,
    Whole as _,
    company::{
        REPOSITORY,
        places,
    },
};
use co_lints::{
    Gap,
    LintRules,
};
use co_messages::answer::{
    Answer,
    Asking,
};
use co_review::{
    company::Company,
    merge::{
        Files,
        local::{
            AsksBeforeMerge,
            EndedRun,
            Local,
            LocalMerge,
            LocalMergeRoute,
        },
    },
};
use co_run::{
    NamedTests,
    Runs,
};
use co_store::{
    roster::Session,
    store::Store,
};

use co_watch::lints::Linter;

use super::pressing::LiveLooks;
use crate::{
    cmd::settings::head::HeadCheck,
    main_head::MainHead,
};

/// Merges the changes that members ask for, one at a time.
pub struct LocalMerges {
    /// The company over the daemon's store.
    pub looks: LiveLooks,
    /// The members, whom the company's settings may name.
    pub store: Arc<Store>,
    /// The company's main checkout.
    pub main: PathBuf,
    /// The home that every checkout is below.
    pub home: Home,
    /// Reads what a change adds.
    pub linter: Linter,
    /// Held from the first look at a change until its end is written.
    pub line: Mutex<()>,
}

/// What a merge asks of this machine.
struct Asks<'l> {
    merges: &'l LocalMerges,
    env: &'l Env,
}

impl AsksBeforeMerge for Asks<'_> {
    fn last_run(
        &self,
        tree: &str,
        folder: &Path,
        words: &str,
        since: At,
    ) -> Result<Option<EndedRun>, Refusal> {
        let runs = Runs::home(&self.merges.home)?;
        let last = runs.last_of(tree, folder, words, since)?;
        Ok(last.map(|(id, passed)| EndedRun { id, passed }))
    }

    fn whole_run(&self, words: &str) -> String {
        NamedTests::whole_run(words, "a merge asks for every test")
    }

    fn settings(&self, change: &ChangeName, head: &Sha) -> Result<Files, Refusal> {
        let LocalMerges {
            main, home, store, ..
        } = self.merges;
        let check = HeadCheck {
            repository: &REPOSITORY,
            checkout: main,
            home,
            env: self.env,
            staff: &**store,
        };
        check.merging_own(change, head)
    }

    /// The merge waits for no build and no other try: what keeps a lint from reading is told, but for the change itself.
    fn lints(
        &self,
        clone: &Path,
        sides: (&Sha, &Sha),
        paths: &[&str],
    ) -> Result<Files, Refusal> {
        let linter = &self.merges.linter;
        let rules = LintRules::of(&linter.build).map_err(Refusal::of)?;
        let linted = linter
            .unshown(&rules, clone, sides, paths)
            .map_err(Refusal::of)?;
        Ok(match linted.stops(&rules, &UnreadFiles::default()) {
            Some(Gap::Author(why)) => Files::Faulty(why),
            Some(Gap::Tool(why) | Gap::NotYet(why)) => Files::Pass(why),
            None => Files::Clean("the lints find nothing".to_owned()),
        })
    }
}

impl Answer<LocalMergeRoute> for LocalMerges {
    /// Who merges, what is reviewed and what is tested stand in the main branch's newest commit: neither an edit in the
    /// checkout nor the change itself says so.
    fn answer(&self, asking: &Asking, change: ChangeId) -> Result<LocalMerge, Refusal> {
        let looks = &self.looks;
        let _alone = self.line.lock().whole();
        let env = Env::current();
        let set = looks.settings();
        let gated = MainHead::of(&env, &self.main).gated(&set.config)?;
        let asker = Company {
            config: &gated,
            session: Session {
                id: asking.member.to_string(),
                claude: None,
            },
            ..looks.company(&set)
        };
        let local = Local {
            places: places(),
            home: &self.home,
            asks: &Asks {
                merges: self,
                env: &env,
            },
        };
        let cleared = asker.clears(&local, change)?;
        cleared.moves()?;
        looks.company(&set).merged_here(&cleared)?;
        let merge = cleared.told();
        tracing::info!(member = %asking.name, %change, head = %merge.head, "co daemon: a change is merged");
        Ok(merge)
    }
}
