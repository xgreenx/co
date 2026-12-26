//! Reads of GitHub on the login `gh` holds, where the App has the account and gave no token for it. They use up the
//! owner's own limit, so the leads hear of it, once a day at most for an account.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use co_core::{At, Whole as _};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::duty::{Duty, Tell};

/// How often the refusals are looked at.
const EVERY: Duration = Duration::from_secs(60);
/// How long nobody is told again of an account.
const QUIET: Duration = Duration::from_secs(24 * 60 * 60);

/// The accounts the App gave no reading token for since the leads last heard, each with the last reason. Its clones share
/// them.
#[derive(Clone, Debug, Default)]
pub struct Refused(Arc<Mutex<BTreeMap<String, String>>>);

impl Refused {
    /// Notes that no token came for `account`.
    pub fn note(&self, account: &str, why: &impl fmt::Display) {
        self.0.lock().whole().insert(account.to_owned(), why.to_string());
    }

    /// Those of them that `told` does not hold; the others are forgotten.
    fn untold(&self, told: &OwnLoginTold) -> BTreeMap<String, String> {
        let mut refused = self.0.lock().whole();
        refused.retain(|account, _| !told.0.contains_key(account));
        refused.clone()
    }
}

/// The duty over `refused`.
pub struct OwnLogin {
    /// What the reads were refused.
    pub refused: Refused,
}

/// When the leads heard of each account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnLoginTold(BTreeMap<String, At>);

impl Duty for OwnLogin {
    const NAME: &'static str = "own-login";
    const EVERY: Duration = EVERY;
    type Told = OwnLoginTold;
    type Error = Infallible;

    fn pass(&mut self, told: &mut OwnLoginTold, now: Timestamp) -> Result<Vec<Tell>, Infallible> {
        // A look whose messages did not go out leaves `told` as it was, and the next one finds them here.
        let refused = self.refused.untold(told);
        told.0
            .retain(|_, at| now.duration_since((*at).into()).unsigned_abs() < QUIET);
        let mut tells = Vec::new();
        for (account, why) in refused {
            tells.extend(Tell::leads(&format!(
                "**The daemon reads GitHub for `{account}` on the owner's own login:** the App gave no reading token: \
                 {why}. The reads go on and use up the owner's limit. Mend what it names; while it lasts you hear of it \
                 once a day."
            )));
            told.0.insert(account, now.into());
        }
        Ok(tells)
    }
}
