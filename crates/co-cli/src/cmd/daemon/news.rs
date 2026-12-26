//! The news of the tasks a member runs that the owner has not been told, as the daemon answers it.

use std::sync::Arc;

use co_core::{
    Build,
    Refusal,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route as _,
    },
};
use co_messages::{
    answer::Identify,
    members::KeptStaff,
};
use co_page::HiddenTasks as _;
use co_review::news::{
    GivenNews,
    Looking,
    NewsRoute,
};
use co_shown::Screens;
use co_store::store::Store;
use jiff::Timestamp;
use serde_json::value::RawValue;

use super::pressing::LiveLooks;

/// Names members the news of the tasks they run, each task's log recording it once the member has it.
pub struct News {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// The tasks and the roster.
    pub store: Arc<Store>,
    /// Which member asks.
    pub identify: Arc<dyn Identify>,
    /// The staff, under whose list the page shows a task.
    pub staff: Arc<KeptStaff>,
    /// The judge of what the page never shows.
    pub screens: Arc<dyn Screens>,
    /// The build, which names each project's repositories.
    pub build: Build,
}

impl News {
    /// The news of the member that `caller` asks for.
    fn untold(&self, caller: &Caller) -> Result<Option<GivenNews>, Refusal> {
        let asking = self.identify.asking(caller)?;
        let store = self.store.reading();
        let roster = store.roster()?;
        let Some(member) = roster.by_session(asking.member.as_str()) else {
            return Ok(None);
        };
        let set = self.looks.settings();
        let company = self.looks.company(&set);
        // Every turn of every member ends here: the page is read only for one the company names news to.
        if !company
            .config
            .routing
            .news
            .serves(&member.name, &member.role)
        {
            return Ok(None);
        }
        let hidden = self.staff.hidden_tasks(&*self.screens, &self.build)?;
        let looking = Looking {
            member,
            hidden: &hidden,
            now: Timestamp::now(),
        };
        let news = company.untold(&looking)?;
        Ok(news.map(|news| news.given(member)))
    }
}

impl Handler for News {
    fn routes(&self) -> &'static [&'static str] {
        &[NewsRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        NewsRoute::reply(ask, |()| self.untold(caller))
    }

    fn reached(&self, _: &str, answer: &RawValue) {
        let recorded = serde_json::from_str::<Option<GivenNews>>(answer.get())
            .map_err(|error| {
                Refusal::new(format!("the named news does not read: {error}"))
            })
            .and_then(|news| match news {
                Some(news) => Ok(self
                    .looks
                    .company(&self.looks.settings())
                    .news_reached(news)?),
                None => Ok(()),
            });
        if let Err(error) = recorded {
            tracing::warn!(%error, "co daemon: named news is not recorded, so its member hears of it again");
        }
    }
}
