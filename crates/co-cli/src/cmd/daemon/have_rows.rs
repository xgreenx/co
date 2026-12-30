//! Which members have a row to work on, as the company tells it.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::Refusal;
use co_messages::msg::held::HaveRows;
use co_store::{
    order::Subtask,
    roster::InHand,
};
use co_watch::calls::RowsAhead;

use super::pressing::LiveLooks;

impl HaveRows for LiveLooks {
    fn with_rows(&self) -> Result<BTreeSet<String>, Refusal> {
        let set = self.settings();
        let company = self.company(&set);
        let roster = company.store.reading().roster()?;
        Ok(company.with_rows(&roster)?)
    }

    fn in_hand(&self) -> Result<BTreeMap<String, InHand>, Refusal> {
        let set = self.settings();
        let company = self.company(&set);
        let roster = company.store.reading().roster()?;
        Ok(company.in_hand(&roster)?)
    }
}

impl RowsAhead for LiveLooks {
    fn row_ahead(&self, member: &str) -> Result<Option<Subtask>, Refusal> {
        let set = self.settings();
        Ok(self.company(&set).row_ahead(member)?)
    }
}
