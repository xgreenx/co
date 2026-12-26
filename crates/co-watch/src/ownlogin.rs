//! Reads of GitHub on the login `gh` holds, where the App has the account and gave no token for it. They use up the
//! owner's own limit, so the leads hear of it, once a day at most for an account.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt;
use std::mem;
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

/// The accounts the App gave no reading token for since the last look, each with the last reason. Its clones share them.
#[derive(Clone, Debug, Default)]
pub struct Refused(Arc<Mutex<BTreeMap<String, String>>>);

impl Refused {
    /// Notes that no token came for `account`.
    pub fn note(&self, account: &str, why: &impl fmt::Display) {
        self.0.lock().whole().insert(account.to_owned(), why.to_string());
    }

    fn take(&self) -> BTreeMap<String, String> {
        mem::take(&mut *self.0.lock().whole())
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
    type Told = OwnLoginTold;
    type Error = Infallible;

    fn every(&self, _: Timestamp) -> Duration {
        EVERY
    }

    fn pass(&mut self, told: &mut OwnLoginTold, now: Timestamp) -> Result<Vec<Tell>, Infallible> {
        told.0
            .retain(|_, at| now.duration_since((*at).into()).unsigned_abs() < QUIET);
        let mut tells = Vec::new();
        for (account, why) in self.refused.take() {
            if told.0.contains_key(&account) {
                continue;
            }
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
