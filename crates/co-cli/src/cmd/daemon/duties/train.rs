use co_core::Refusal;

use super::Starting;

impl Starting<'_> {
    /// Starts what brings the versions of `co`, where the settings name the row that their requests are for.
    pub(crate) fn train(&mut self) -> Result<(), Refusal> {
        let common = self.common;
        match common.daemon.train(common, self.duties.sends.clone())? {
            Some(train) => self.start(train),
            None => Ok(()),
        }
    }
}
