//! What keeps a member's act from being done, gathered from several checks: one answer names all of it.

use co_core::Refusal;

use crate::company::CompanyError;

/// The refusals of the checks asked so far.
#[derive(Debug, Default)]
pub struct Lacks(Option<Refusal>);

impl Lacks {
    /// What `check` gave; none where it refused, which is kept. An error that is no refusal ends the act at once.
    pub fn of<T>(
        &mut self,
        check: Result<T, CompanyError>,
    ) -> Result<Option<T>, CompanyError> {
        match check {
            Ok(given) => Ok(Some(given)),
            Err(CompanyError::Refused(why)) => {
                self.add(why);
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// Keeps `why` beside the others.
    pub fn add(&mut self, why: Refusal) {
        self.0 = Some(match self.0.take() {
            Some(first) => first.and(why),
            None => why,
        });
    }

    /// Refused with each that was kept, a line for each.
    pub fn none(self) -> Result<(), Refusal> {
        self.0.map_or(Ok(()), Err)
    }
}
