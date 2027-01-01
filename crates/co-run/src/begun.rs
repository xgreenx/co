//! An answer that is asked for on a thread of its own.

use std::{
    sync::{
        Arc,
        LazyLock,
    },
    thread,
};

/// Waits for the thread.
type Waits<T> = Box<dyn FnOnce() -> Option<T> + Send>;

/// The answer of a thread, for each who asks for it.
pub struct Begun<T>(Arc<LazyLock<Option<T>, Waits<T>>>);

impl<T> Clone for Begun<T> {
    fn clone(&self) -> Begun<T> {
        Begun(Arc::clone(&self.0))
    }
}

impl<T: Send + 'static> Begun<T> {
    /// Has a thread ask by `ask`.
    pub fn by(ask: impl FnOnce() -> T + Send + 'static) -> Begun<T> {
        let asking = thread::spawn(ask);
        Begun(Arc::new(LazyLock::new(Box::new(|| asking.join().ok()))))
    }

    /// The answer, once it is there; none where the thread panicked.
    pub fn came(&self) -> Option<&T> {
        LazyLock::force(&self.0).as_ref()
    }
}
