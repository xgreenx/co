//! The rows the daemon gives back, as the company writes them.

use co_core::{
    At,
    Left,
    Refusal,
    TaskId,
};
use co_watch::rowfree::TakesBack;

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
