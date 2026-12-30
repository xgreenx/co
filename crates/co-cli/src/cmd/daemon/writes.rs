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
    answer::{
        Asking,
        Identify,
    },
    members::KeptStaff,
};
use co_review::hands::{
    Applied,
    Giver,
    NotHanded,
    WriteRoute,
};
use co_store::{
    roster::{
        Roster,
        TellsConversation,
    },
    store::{
        Hand,
        Handed,
        NotOurs,
        Store,
        StoreError,
    },
};
use serde_json::value::RawValue;

use super::together::Together;

/// Applies a write under the store's lock once each of its lines may come from its caller. Those that arrive while others
/// are applied go together into the next commit.
pub struct Writes {
    store: Arc<Store>,
    /// The members and their roles.
    staff: Arc<KeptStaff>,
    /// Which member asks.
    identify: Arc<dyn Identify>,
    line: Together<Given, Applied>,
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

/// Where a write comes from.
#[derive(Debug)]
struct Source {
    caller: Caller,
    asking: Asking,
}

/// The conversation that a caller asks from.
struct Asks<'w> {
    identify: &'w dyn Identify,
    caller: &'w Caller,
}

impl TellsConversation for Asks<'_> {
    fn conversation(&self, roster: &Roster) -> Option<String> {
        self.identify.conversation(self.caller, roster)
    }
}

/// A write that a member hands over.
#[derive(Debug)]
pub struct Given {
    from: Source,
    handed: Handed,
}

impl Writes {
    /// The writes of `store`, whose givers `identify` names among `staff`.
    pub fn of(
        store: Arc<Store>,
        staff: Arc<KeptStaff>,
        identify: Arc<dyn Identify>,
    ) -> Writes {
        Writes {
            store,
            staff,
            identify,
            line: Together::default(),
        }
    }

    fn apply(&self, caller: &Caller, handed: Handed) -> Applied {
        let asking = match self.identify.asking(caller) {
            Ok(asking) => asking,
            Err(why) => {
                tracing::warn!(pid = caller.pid, %why, "co daemon: a write comes from no member");
                return Applied::Refused(why.to_string());
            }
        };
        let from = Source {
            caller: *caller,
            asking,
        };
        let given = Given { from, handed };
        let applied = self.line.done(given, |all| self.apply_all(all));
        applied.unwrap_or_else(|| {
            let why = "the daemon failed at it: look whether the write stands before you give it again";
            Applied::Refused(why.to_owned())
        })
    }

    /// Applies the writes that arrived together, in one commit; what became of each.
    fn apply_all(&self, all: Vec<Given>) -> Vec<Applied> {
        let (froms, handed): (Vec<Source>, Vec<Handed>) =
            all.into_iter().map(|one| (one.from, one.handed)).unzip();
        let made = self.store.take_all(&handed, |at, handed| {
            let members = self.staff.members().map_err(NotApplied::Staff)?;
            let giver = Giver {
                asking: &froms[at].asking,
                directory: &members.directory,
                store: self.store.reading(),
                conversation: &Asks {
                    identify: &*self.identify,
                    caller: &froms[at].caller,
                },
            };
            Ok::<_, NotApplied>(giver.may(handed)?)
        });
        let told = froms.iter().zip(made).map(|(Source { asking, .. }, made)| match made {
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
        });
        told.collect()
    }
}

impl Handler for Writes {
    fn routes(&self) -> &'static [&'static str] {
        &[WriteRoute::NAME]
    }

    fn handle(&self, caller: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        WriteRoute::reply(ask, |handed| {
            Ok::<_, Infallible>(self.apply(caller, handed))
        })
    }
}
