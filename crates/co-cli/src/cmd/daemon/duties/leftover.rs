use std::sync::Arc;

use co_core::{
    ChangeName,
    Refusal,
    Repo,
    TaskId,
};
use co_messages::answer::{
    Answer,
    Asking,
};
use co_review::leftover::{
    FindingsRowRoute,
    Which,
};
use co_watch::leftover::{
    LeftoverDuty,
    WritesLeftover,
};

use super::Starting;
use crate::cmd::daemon::{
    common::Common,
    pressing::LiveLooks,
};

/// Writes the rows as the daemon.
pub(crate) struct LiveLeftover(pub(crate) LiveLooks);

impl WritesLeftover for LiveLeftover {
    fn write(
        &self,
        task: &TaskId,
        change: &ChangeName,
    ) -> Result<Option<String>, Refusal> {
        let set = self.0.settings();
        Ok(self.0.company(&set).leave_over(task, change)?)
    }

    fn due(&self) -> Result<Vec<TaskId>, Refusal> {
        let set = self.0.settings();
        Ok(self.0.company(&set).later_due()?)
    }

    fn write_later(&self, task: &TaskId) -> Result<Vec<String>, Refusal> {
        let set = self.0.settings();
        let mut company = self.0.company(&set);
        Ok(company.leave_for_later(task, Which::Due, self.0.github())?)
    }
}

impl Answer<FindingsRowRoute> for LiveLeftover {
    fn answer(
        &self,
        asking: &Asking,
        repo: Option<Repo>,
    ) -> Result<Vec<String>, Refusal> {
        let set = self.0.settings();
        let mut company = self.0.company(&set);
        let (asks, github) = (asking.member.as_str(), self.0.github());
        Ok(company.leave_all_for_later(asks, repo.as_ref(), github)?)
    }
}

impl Starting<'_> {
    /// Starts [`LeftoverDuty`].
    pub(crate) fn leftover(&mut self) -> Result<(), Refusal> {
        let Common {
            daemon,
            staff,
            room,
            ..
        } = self.common;
        let leftover = LeftoverDuty {
            staff: Arc::clone(staff),
            settings: daemon.settings.clone(),
            sends: self.duties.sends.clone(),
            writer: LiveLeftover(daemon.offers(room, staff).looks),
            tried: Vec::new(),
        };
        self.start(leftover)
    }
}
