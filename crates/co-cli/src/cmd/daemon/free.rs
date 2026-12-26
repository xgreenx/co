//! What a member can take now, as the daemon answers it from the plans it keeps.

use co_core::Refusal;
use co_messages::answer::{
    Answer,
    Asking,
};
use co_review::free::{
    FreeRoute,
    Offered,
};
use co_store::roster::Session;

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
