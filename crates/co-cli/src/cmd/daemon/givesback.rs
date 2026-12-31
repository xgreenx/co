//! The rows the daemon gives back or hands on, as the company writes them.

use co_core::{
    At,
    ChangeName,
    Left,
    Refusal,
    TaskId,
};
use co_store::task::{
    HandedOver,
    Handover,
};
use co_watch::{
    rounds::HandsOver,
    rowfree::TakesBack,
};

use super::pressing::LiveLooks;

impl TakesBack for LiveLooks {
    fn take_back(
        &self,
        task: &TaskId,
        taken: Option<At>,
        left: Left,
    ) -> Result<(), Refusal> {
        self.company(&self.settings())
            .take_back(task, taken, left)?;
        Ok(())
    }
}

impl HandsOver for LiveLooks {
    fn hand_over(
        &self,
        task: &TaskId,
        change: &ChangeName,
        begins: &Handover,
    ) -> Result<HandedOver, Refusal> {
        let set = self.settings();
        Ok(self.company(&set).hand_over(task, change, begins)?)
    }
}
