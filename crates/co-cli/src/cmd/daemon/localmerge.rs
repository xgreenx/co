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
    CompanySession,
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
use co_lints::Gap;
use co_messages::answer::{
    Answer,
    Asking,
};
use co_review::{
    company::Company,
    holds::HeadLints,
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
use co_watch::{
    lints::HeadLooks,
    turns::TurnServed,
};
use jiff::Timestamp;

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
    /// Has a change built whose merge waits for the lints alone.
    pub turns: Arc<TurnServed>,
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
}

/// What the lints said of a change whose merge is asked for. Where they have not read it, its build goes before all others,
/// and whoever asks hears once it merges.
struct Awaited<'l> {
    session: &'l CompanySession,
    looks: &'l HeadLooks,
    turns: &'l TurnServed,
}

impl HeadLints for Awaited<'_> {
    fn stops(
        &self,
        change: &ChangeName,
        head: &Sha,
        passed: &UnreadFiles,
    ) -> Result<Option<Gap>, Refusal> {
        let by = (self.session, Timestamp::now());
        Ok(self.looks.awaited(self.turns, (change, head), passed, by))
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
            lints: Box::new(Awaited {
                session: &asking.member,
                looks: &looks.lints,
                turns: &self.turns,
            }),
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
