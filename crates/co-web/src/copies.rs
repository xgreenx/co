//! One read at the daemon for all the pages that ask the same at once, as they do when a change wakes them.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use co_page::follow::Marks;

use crate::follow::Follower;
use crate::question::{NoAnswer, Question};
use crate::text::Text;

/// How long a copy serves. An answer may name the time, so it grows old without a change too.
const AGE: Duration = Duration::from_secs(2);

/// A question and its query.
type Asked = (Question, String);
/// Where the copy of one ask lies. Whoever reads it at the daemon holds the lock, and the others wait there.
type Place = Arc<Mutex<Option<Kept>>>;

/// The daemon's latest answers. A lock is taken after a panic of its holder too: a copy is only ever set whole.
#[derive(Default)]
pub(crate) struct Copies {
    places: Mutex<BTreeMap<Asked, Place>>,
}

/// What came of one read.
struct Kept {
    /// The marks before the read, so a change during it is not taken for read.
    marks: Marks,
    ended: Instant,
    outcome: Result<Arc<Text>, NoAnswer>,
}

impl Kept {
    /// Whether nothing changed since the read, as far as the pages know.
    fn serves(&self, marks: Option<Marks>) -> bool {
        marks == Some(self.marks) && self.ended.elapsed() < AGE
    }
}

impl Copies {
    /// The outcome of `read`, or of one another page has just made for the same ask.
    ///
    /// Before the follower holds marks there is no copy: a page could pair what was read before a change with the marks
    /// after it, and would never read again.
    pub(crate) fn outcome(
        &self,
        asked: Asked,
        follower: &Follower,
        read: impl FnOnce() -> Result<Arc<Text>, NoAnswer>,
    ) -> Result<Arc<Text>, NoAnswer> {
        if follower.marks().is_none() {
            return read();
        }
        let place = self.place(asked);
        let mut copy = place.lock().unwrap_or_else(PoisonError::into_inner);
        // Another page may have read, and the marks moved, while this one waited for the lock.
        let marks = follower.marks();
        if let Some(kept) = copy.as_ref().filter(|kept| kept.serves(marks)) {
            return kept.outcome.clone();
        }
        let outcome = read();
        *copy = marks.map(|marks| Kept {
            marks,
            ended: Instant::now(),
            outcome: outcome.clone(),
        });
        outcome
    }

    /// Forgets every answer: something was written.
    pub(crate) fn forget(&self) {
        self.places.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Where the copy for `asked` lies. The places nobody uses and whose copy is too old go.
    fn place(&self, asked: Asked) -> Place {
        let mut places = self.places.lock().unwrap_or_else(PoisonError::into_inner);
        places.retain(|_, place| {
            Arc::strong_count(place) > 1
                || place
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_ref()
                    .is_some_and(|copy| copy.ended.elapsed() < AGE)
        });
        Arc::clone(places.entry(asked).or_default())
    }
}
