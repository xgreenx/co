//! GitHub's webhook deliveries. The listener, `co webhook`: a tunnel brings each delivery to 127.0.0.1:18795, where
//! its size is capped, its signature checked against the secret, and only then its kind, repository, number and head
//! read and handed to the daemon as a [`GitHubEvent`](crate::event::GitHubEvent). It holds the secret and nothing
//! else. The daemon's [`Notices`] route reads each event's PR again on GitHub and tells the member who linked it; of
//! one that requests the owner's review and no open task links, the review task's lead; and of an issue
//! `build/issues.toml` watches, the address it names.

mod arrivals;
mod counts;
mod delivery;
pub(crate) mod left;
mod linked;
mod listener;
mod logged;
mod notices;
mod payload;
mod pushed;
mod reach;
mod refused;
mod released;
mod reports;
mod requests;
mod secret;
mod trunk;

pub use arrivals::{
    Arrivals,
    Misses,
};
pub use delivery::{
    Delivery,
    Kind,
    NotADelivery,
    Unwatched,
};
pub use listener::{
    BODIES,
    BODY_MAX,
    CONNECTIONS,
    Deadlines,
    Listener,
    PORT,
};
pub use notices::{
    Approves,
    Full,
    GitHubPorts,
    GitHubSettlements,
    Ledgers,
    Notices,
    Notify,
    RoomNotices,
    Settles,
    TaskSettles,
    Unlinked,
    WorkerReads,
};
pub use reach::{
    Reach,
    Wakeable,
};
pub use refused::Status;
pub use reports::{
    AGAIN,
    AN_HOUR,
    Addressed,
    IssueWatch,
    READINGS,
    Reports,
    WatchedIssues,
};
pub use requests::Reviews;
pub use secret::{
    NotASignature,
    Secret,
    SecretError,
    Signature,
};
