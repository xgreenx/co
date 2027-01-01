//! A value that a running service goes by, which changes as it runs.

use std::{
    fmt,
    sync::{
        Arc,
        Mutex,
        RwLock,
    },
};

use crate::Whole as _;

/// A value shared by the parts that go by it: a clone gives the same one. A part asks once at the start of a turn and
/// goes by that answer to its end.
pub struct Live<T>(Arc<Held<T>>);

struct Held<T> {
    now: RwLock<Arc<T>>,
    hearers: Mutex<Vec<Box<dyn Fn() + Send>>>,
}

impl<T> Live<T> {
    /// The value that counts now.
    pub fn now(&self) -> Arc<T> {
        Arc::clone(&self.0.now.read().whole())
    }

    /// Calls `hears` after each change, on the thread that made it.
    pub fn on_change(&self, hears: impl Fn() + Send + 'static) {
        self.0.hearers.lock().whole().push(Box::new(hears));
    }
}

impl<T: PartialEq> Live<T> {
    /// Goes by `value` from now on. Whether it is another one than before: nobody hears of the same.
    pub fn take(&self, value: T) -> bool {
        let mut now = self.0.now.write().whole();
        if **now == value {
            return false;
        }
        *now = Arc::new(value);
        // Who hears of it asks for it.
        drop(now);
        for hears in self.0.hearers.lock().whole().iter() {
            hears();
        }
        true
    }
}

impl<T> Clone for Live<T> {
    fn clone(&self) -> Live<T> {
        Live(Arc::clone(&self.0))
    }
}

impl<T> From<T> for Live<T> {
    fn from(value: T) -> Live<T> {
        Live(Arc::new(Held {
            now: RwLock::new(Arc::new(value)),
            hearers: Mutex::default(),
        }))
    }
}

impl<T: Default> Default for Live<T> {
    fn default() -> Live<T> {
        Live::from(T::default())
    }
}

impl<T: fmt::Debug> fmt::Debug for Live<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Live").field(&self.now()).finish()
    }
}
