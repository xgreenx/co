//! The queries that sqlx runs, by the event it logs at the end of each.

use tracing::subscriber::DefaultGuard;
use tracing::{Event, Subscriber};
use tracing_subscriber::layer::{Context, SubscriberExt as _};
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::{Layer, registry};

use crate::Counter;

/// Where sqlx logs its queries.
const TARGET: &str = "sqlx::query";

/// Counts the queries of its thread until it is dropped.
#[must_use = "the count ends where it is dropped"]
#[derive(Debug)]
pub struct Counting {
    _subscriber: DefaultGuard,
}

struct Queries<K> {
    counter: Counter<K>,
    what: K,
}

impl<S: Subscriber, K: Ord + Copy + Send + Sync + 'static> Layer<S> for Queries<K> {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        if event.metadata().target() == TARGET {
            self.counter.add(self.what, 1);
        }
    }
}

impl<K: Ord + Copy + Send + Sync + 'static> Counter<K> {
    /// Counts each query of sqlx as one `what`, as long as the answer lives. While it does, this thread logs nowhere
    /// else.
    ///
    /// - **One thread:** it hears the queries that its own thread polls. Under tokio the test needs the current-thread
    ///   runtime, which `#[tokio::test]` gives by itself; a query of another thread is missed.
    /// - **Postgres, not SQLite:** sqlx runs a query of SQLite on a thread of its own, whose events are not heard.
    /// - **Statements logged:** connections made with `disable_statement_logging`, or with a level that the program's
    ///   build leaves out, tell nothing.
    ///
    /// Where nothing is heard, a line that names `what` is red, and one that leaves it out passes: name it in each line.
    pub fn queries(&self, what: K) -> Counting {
        let queries = Queries {
            counter: self.clone(),
            what,
        };
        Counting {
            _subscriber: registry().with(queries).set_default(),
        }
    }
}
