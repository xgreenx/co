//! What a member can take now, and who changes the same code as what it took, as the daemon answers them from what it
//! keeps.

use std::{
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    Refusal,
    Subject,
};
use co_messages::answer::{
    Answer,
    Asking,
};
use co_review::free::{
    FreeRoute,
    Offered,
};
use co_store::{
    roster::Session,
    task::Tasks as _,
};
use co_watch::{
    alsochanged::{
        AlsoChanged,
        AlsoChangedRoute,
        NamedFiles,
    },
    standings::OpenRequests,
};

use super::pressing::LiveLooks;

/// The free rows of the member that asks.
pub struct Free {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
}

impl Answer<FreeRoute> for Free {
    fn answer(&self, asking: &Asking, (): ()) -> Result<Offered, Refusal> {
        let set = self.looks.settings();
        let mut company = self.looks.company(&set);
        company.session = Session {
            id: asking.member.as_str().to_owned(),
            claude: None,
        };
        let roster = company.store.roster()?;
        Ok(company.can_take(company.standing(&roster)?)?)
    }
}

/// The requests under review that change functions of the files a member's rows name.
pub struct AlsoChanges {
    /// The company over the daemon's mailroom, which knows whose each request is.
    pub looks: LiveLooks,
    /// What GitHub last told of the open requests.
    pub standings: Arc<OpenRequests>,
    /// The folder below which the traces of each are kept.
    pub state: PathBuf,
}

impl Answer<AlsoChangedRoute> for AlsoChanges {
    fn answer(&self, _: &Asking, named: NamedFiles) -> Result<AlsoChanged, Refusal> {
        let mut found = named.also_changed(&*self.standings, &self.state)?;
        if found.0.is_empty() {
            return Ok(found);
        }
        let set = self.looks.settings();
        let company = self.looks.company(&set);
        let (tasks, roster) = (company.store.tasks()?, company.store.roster()?);
        for one in &mut found.0 {
            let task = tasks.task_of(&Subject::from(&one.request));
            let author = task.and_then(|task| {
                Some(task.name_of(task.self_reviewer(&one.request)?, &roster))
            });
            one.author = author.map(str::to_owned);
        }
        Ok(found)
    }
}
