use co_core::Refusal;

use super::Starting;

impl Starting<'_> {
    /// Starts what has the tests run that macOS alone runs, where this machine builds the versions of `co`.
    pub(crate) fn fence_tests(&mut self) -> Result<(), Refusal> {
        match self.common.daemon.fence_tests(self.common)? {
            Some(tests) => self.start(tests),
            None => Ok(()),
        }
    }
}
