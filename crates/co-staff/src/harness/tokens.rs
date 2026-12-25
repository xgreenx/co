//! Counting with the tokens a vendor's CLI reports.

use co_core::CliTokens;

/// Two counts taken together.
pub(crate) trait Tally: Sized {
    /// Both counts in one.
    fn plus(self, more: Self) -> Self;

    /// What was added since `earlier`; none where a count fell, so `earlier` is no earlier count of the same thing.
    fn since(self, earlier: Self) -> Option<Self>;
}

impl Tally for CliTokens {
    fn plus(self, more: CliTokens) -> CliTokens {
        CliTokens {
            input: self.input.saturating_add(more.input),
            cache_read: self.cache_read.saturating_add(more.cache_read),
            output: self.output.saturating_add(more.output),
        }
    }

    fn since(self, earlier: CliTokens) -> Option<CliTokens> {
        Some(CliTokens {
            input: self.input.checked_sub(earlier.input)?,
            cache_read: self.cache_read.checked_sub(earlier.cache_read)?,
            output: self.output.checked_sub(earlier.output)?,
        })
    }
}
