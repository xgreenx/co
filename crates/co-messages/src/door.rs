//! The door of the owner's page. A browser signs in by proofs of the owner's list. From then on it proves itself with two
//! passes, one to look and one to press, which nobody else holds.

use std::{
    io,
    net::IpAddr,
    path::PathBuf,
};

use co_core::{
    At,
    MANAGER,
    Refusal,
    Way,
    daemon::Route,
};
use co_session::prompt::Prompted;
use co_store::called::called;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    answer::Asking,
    members::Staff,
};

mod desk;
mod pass;
mod passkey;
mod provider;
mod signed_in;
mod turns;

pub use desk::{
    BringRoute,
    Brings,
    BroughtBy,
    CloseRoute,
    DoorNews,
    EnrollRoute,
    JoinsRoute,
    LeaveRoute,
    Leaving,
    NoSignIn,
    ProveRoute,
    ProvenWith,
    Proves,
    ProviderButton,
    ReopenRoute,
    SignInDesk,
    SignInStart,
    SignOut,
    SignOutRoute,
    SignedInRoute,
    SignedOut,
    SignsOut,
    StartRoute,
    TakeNewRoute,
    TakeOffRoute,
};
pub(crate) use pass::Random;
pub use pass::{
    BrowserLabel,
    EntryCode,
    NotABrowserLabel,
    NotAPass,
    NotAnEntryCode,
    Pass,
    PassDigest,
};
pub use passkey::{
    Encoded,
    Made,
    Passkey,
    PasskeyError,
    PasskeyKey,
    Passkeys,
    Purpose,
    Signed,
    Told,
};
pub use provider::{
    BACK,
    Claim,
    Code,
    Errand,
    Leaves,
    NotACode,
    NotASecret,
    PageSecret,
    ProviderError,
    Providers,
    Returns,
    Trip,
    Vouched,
};
pub use signed_in::{
    Brought,
    BrowserHere,
    Closed,
    Company,
    Ended,
    Enrolled,
    Holds,
    Joined,
    Joins,
    Let,
    Listed,
    NewProof,
    Proof,
    ProofKind,
    Proven,
    SignInError,
    SignIns,
    SignedIn,
    Stood,
};
pub use turns::Turns;

/// What a person typed to a member, as the member's own conversation holds it.
pub trait Chats: Send + Sync {
    /// The prompts of `member`'s conversation, oldest first.
    fn typed(&self, member: &str) -> Result<Vec<Prompted>, Refusal>;

    /// The prompt in which a person typed `code` to the member `asking`, at `since` or later.
    fn types(
        &self,
        asking: &Asking,
        code: &EntryCode,
        since: Timestamp,
    ) -> Result<String, DoorError> {
        let typed = self.typed(asking.member.as_str())?;
        let mut shown = typed
            .iter()
            .filter(|prompt| {
                prompt.person
                    && Timestamp::try_from(prompt.at).is_ok_and(|at| at >= since)
            })
            .filter(|prompt| code.stands_in(&prompt.words));
        let pasted = shown.clone().next().is_some();
        let prompt = shown.find(|prompt| code.stands_in(&prompt.own()));
        prompt.map(|prompt| prompt.uuid.clone()).ok_or_else(|| {
            let why = if pasted {
                DoorError::Pasted
            } else {
                DoorError::Untyped
            };
            why(code.clone())
        })
    }
}

impl Asking {
    /// Refuses whoever is no manager.
    fn manages(&self, staff: &dyn Staff) -> Result<(), DoorError> {
        match staff.reach()?.directory.is_manager(self.member.as_str()) {
            true => Ok(()),
            false => Err(DoorError::NotManager),
        }
    }
}

/// What a browser asks at one of the page's two doors.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Through<A> {
    /// The way it came by, as the page's server tells from its own socket. One that it does not name counts as the
    /// internet.
    #[serde(default, deserialize_with = "Way::known")]
    pub way: Way,
    /// What it asks.
    pub ask: A,
}

/// Whether the page answers there now; refused while it does not.
pub struct AnswersRoute;

impl Route for AnswersRoute {
    const NAME: &'static str = "door.answers";
    type Ask = Through<()>;
    type Answer = ();
    const WRITES: bool = false;
}

/// A browser at the door.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Knock {
    /// The address of its device, as the proxy before the page names it.
    pub device: IpAddr,
    /// What the browser calls itself.
    pub browser: BrowserLabel,
}

/// A browser that is signed in. When it signed in tells it apart from an earlier one of its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Browser {
    /// Its name.
    pub name: BrowserLabel,
    /// Since when it is signed in.
    pub since: At,
}

/// A look at the owner's page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// The pass the browser looks with.
    pub pass: Pass,
    /// Whether the owner does something, as loading the page. A page that stands open asks by itself, which keeps no
    /// browser signed in.
    pub uses: bool,
}

/// Whether a pass lets its browser look: the browser's name, or none.
pub struct LookRoute;

impl Route for LookRoute {
    const NAME: &'static str = "door.look";
    type Ask = Through<Look>;
    type Answer = Option<BrowserLabel>;
}

/// Why the door stays as it is.
#[derive(Debug, Error)]
pub enum DoorError {
    /// The caller is no manager.
    #[error("the door of the owner's page is a {}'s", called(MANAGER))]
    NotManager,
    /// No browser shows that code now.
    #[error(
        "no browser waits with the code {0}: a code lasts ten minutes and lets in one browser"
    )]
    NoCode(EntryCode),
    /// The owner did not type it to this manager.
    #[error(
        "nobody typed {0} into your session since that browser asked: a code counts only as the owner types it"
    )]
    Untyped(EntryCode),
    /// It stands in what the owner sent this manager, but pasted.
    #[error(
        "{0} was pasted into your session: a code counts only as the owner types it, so ask them to type it"
    )]
    Pasted(EntryCode),
    /// The file of the browsers does not read, so nobody passes.
    #[error("{0}")]
    Unread(String),
    /// The file can't be written, or the system gives no random bytes.
    #[error("{place}: {source}")]
    Io {
        /// What was read or written.
        place: PathBuf,
        /// Why it failed.
        source: io::Error,
    },
    /// What the caller or the conversation is does not read.
    #[error(transparent)]
    Refused(#[from] Refusal),
}

impl DoorError {
    /// The system gave no random bytes.
    fn undrawn(source: io::Error) -> DoorError {
        DoorError::Io {
            place: pass::RANDOM.into(),
            source,
        }
    }
}

impl From<DoorError> for Refusal {
    fn from(error: DoorError) -> Refusal {
        match error {
            DoorError::Refused(refusal) => refusal,
            other => Refusal::of(other),
        }
    }
}
