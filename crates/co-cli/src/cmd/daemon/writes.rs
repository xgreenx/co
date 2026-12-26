//! The members' writes of the store, which the daemon applies.

use std::{
    convert::Infallible,
    sync::Arc,
};

use co_core::{
    Refusal,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route as _,
    },
};
use co_messages::{
    answer::Identify,
    members::KeptStaff,
};
use co_review::hands::{
    Applied,
    Giver,
    NotHanded,
    WriteRoute,
};
use co_store::store::{
    Hand,
    Handed,
    NotOurs,
    Store,
    StoreError,
};
use serde_json::value::RawValue;

/// Applies a write under the store's lock once each of its lines may come from its caller.
pub struct Writes {
    /// The store.
    pub store: Arc<Store>,
    /// The members and their roles.
    pub staff: Arc<KeptStaff>,
    /// Which member asks.
    pub identify: Arc<dyn Identify>,
}

/// Why a write is not applied.
#[derive(Debug, thiserror::Error)]
enum NotApplied {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Shape(#[from] NotOurs),
    #[error(transparent)]
    Hands(#[from] NotHanded),
    #[error("{0}")]
    Staff(Refusal),
}

impl Writes {
    fn apply(&self, caller: &Caller, handed: &Handed) -> Applied {
        let asking = match self.identify.asking(caller) {
            Ok(asking) => asking,
            Err(why) => {
                tracing::warn!(pid = caller.pid, %why, "co daemon: a write comes from no member");
                return Applied::Refused(why.to_string());
            }
        };
        let applied = self.store.take(handed, |handed| {
            let members = self.staff.members().map_err(NotApplied::Staff)?;
            let giver = Giver {
                asking: &asking,
                directory: &members.directory,
                store: self.store.reading(),
            };
            Ok::<_, NotApplied>(giver.may(handed)?)
        });
        match applied {
            Ok(hand) => {
                if let Hand::Moved(path) = &hand {
                    tracing::info!(member = %asking.name, path, "co daemon: a write is stale");
                }
                Applied::Took(hand)
            }
            Err(why) => {
                tracing::warn!(member = %asking.name, %why, "co daemon: a write is refused");
                Applied::Refused(why.to_string())
            }
        }
    }
}

impl Handler for Writes {
    fn routes(&self) -> &'static [&'static str] {
        &[WriteRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        WriteRoute::reply(ask, |handed| {
            Ok::<_, Infallible>(self.apply(caller, &handed))
        })
    }
}
