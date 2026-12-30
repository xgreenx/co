//! Which asks their members have begun: a tool call of a member's that names a pull request begins each open ask of
//! its queue that links it. Kept in the daemon's memory alone.

use std::{
    collections::{
        BTreeSet,
        HashSet,
    },
    sync::{
        Mutex,
        MutexGuard,
    },
};

use co_core::{
    CompanySession,
    PullRequestRef,
    Whole as _,
};

use crate::messages::{
    inbox::Mail,
    record::MessageId,
};

/// The asks begun, each with the member that holds it.
#[derive(Debug, Default)]
pub struct Begun(Mutex<HashSet<(String, MessageId)>>);

impl Begun {
    /// Marks begun each open ask of `mail`, `member`'s, that links a pull request numbered in `requests`. The number
    /// alone decides: one of another repository keeps an ask with its member, and moves none.
    pub fn mark(
        &self,
        mail: &Mail<'_>,
        member: &CompanySession,
        requests: &BTreeSet<u64>,
    ) {
        if requests.is_empty() {
            return;
        }
        let named = |text: &str| {
            PullRequestRef::linked(text).any(|pr| requests.contains(&pr.number))
        };
        let asks = mail.open().filter(|ask| named(&ask.sent.text));
        self.asks()
            .extend(asks.map(|ask| (member.as_str().to_owned(), ask.sent.id)));
    }

    /// Whether `member` has begun its ask `id`.
    pub fn holds(&self, member: &str, id: MessageId) -> bool {
        self.asks().contains(&(member.to_owned(), id))
    }

    /// Forgets each ask that is not in `open`.
    pub fn keep(&self, open: &BTreeSet<(String, MessageId)>) {
        self.asks().retain(|ask| open.contains(ask));
    }

    fn asks(&self) -> MutexGuard<'_, HashSet<(String, MessageId)>> {
        self.0.lock().whole()
    }
}
