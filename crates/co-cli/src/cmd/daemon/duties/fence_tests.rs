use co_core::Refusal;

use super::Starting;

impl Starting<'_> {
    /// Starts what has the tests run that start a fence, where this machine builds the versions of `co`.
    pub(crate) fn fence_tests(&mut self) -> Result<(), Refusal> {
        match self.common.daemon.fence_tests(self.common)? {
            Some(tests) => self.start(tests),
            None => Ok(()),
        }
    }

    /// Starts what has the whole suite run, where `version.toml` names a time for it.
    pub(crate) fn whole_suite(&mut self) -> Result<(), Refusal> {
        match self.common.daemon.whole_suite()? {
            Some(tests) => self.start(tests),
            None => Ok(()),
        }
    }
}
