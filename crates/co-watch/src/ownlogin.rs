//! Reads of GitHub on the login `gh` holds, where the App has the account and gave no token for it. They use up the
//! owner's own limit, so the leads hear of it, once a day at most for an account.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    fmt,
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    At,
    Whole as _,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    Tell,
};

/// How often the refusals are looked at.
const EVERY: Duration = Duration::from_secs(60);
/// How long nobody is told again of an account.
const QUIET: Duration = Duration::from_secs(24 * 60 * 60);

/// The accounts the App gave no reading token for. Its clones share them.
#[derive(Clone, Debug, Default)]
pub struct Refused(Arc<Mutex<Accounts>>);

#[derive(Debug, Default)]
struct Accounts {
    /// Those that nobody was told of yet, each with the last reason.
    untold: BTreeMap<String, String>,
    /// Those that the log names; none where nothing is logged.
    logged: Option<BTreeSet<String>>,
}

impl Refused {
    /// None yet; the log names each once.
    pub fn logged() -> Refused {
        let accounts = Accounts {
            logged: Some(BTreeSet::new()),
            ..Accounts::default()
        };
        Refused(Arc::new(Mutex::new(accounts)))
    }

    /// Notes that no token came for `account`.
    pub fn note(&self, account: &str, why: &impl fmt::Display) {
        let mut accounts = self.0.lock().whole();
        accounts.untold.insert(account.to_owned(), why.to_string());
        let logged = accounts.logged.as_mut();
        if logged.is_some_and(|logged| logged.insert(account.to_owned())) {
            tracing::warn!(account, %why, "the App gave no reading token: GitHub is read on the login that gh holds");
        }
    }

    /// Those that `told` does not hold; the others are forgotten, since their message is out.
    fn untold(&self, told: &OwnLoginTold) -> BTreeMap<String, String> {
        let mut accounts = self.0.lock().whole();
        accounts
            .untold
            .retain(|account, _| !told.0.contains_key(account));
        accounts.untold.clone()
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
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = OwnLoginTold;
    type Error = Infallible;

    fn pass(
        &mut self,
        told: &mut OwnLoginTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        let untold = self.refused.untold(told);
        told.0
            .retain(|_, at| now.duration_since((*at).into()).unsigned_abs() < QUIET);
        let mut tells = Vec::new();
        for (account, why) in untold {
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
