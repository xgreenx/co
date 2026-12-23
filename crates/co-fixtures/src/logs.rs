//! What a part of a test logs through `tracing`.

use std::io;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use tracing::subscriber::NoSubscriber;
use tracing::{Dispatch, Level};
use tracing_subscriber::fmt::MakeWriter;

/// A second subscriber beside each capture. While only one is alive, `tracing` keeps for good what the first thread to
/// reach a line says of it, and another test's thread, which has no subscriber, says nobody wants it; with two alive it
/// asks them all.
static BESIDE: LazyLock<Dispatch> = LazyLock::new(|| Dispatch::new(NoSubscriber::new()));

/// The warnings a part of a test logs.
#[derive(Clone, Default)]
pub struct Warnings(Arc<Mutex<Vec<u8>>>);

impl io::Write for Warnings {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Warnings {
    /// What every thread of the process logs from now on, at INFO and above; for a test alone in its process, once.
    pub fn everywhere() -> Warnings {
        let warnings = Warnings::default();
        tracing_subscriber::fmt()
            .with_max_level(Level::INFO)
            .with_writer(warnings.clone())
            .with_ansi(false)
            .without_time()
            .init();
        warnings
    }

    /// What was logged so far.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
    }

    /// What `work` returned, and the warnings it logged.
    pub fn during<T>(work: impl FnOnce() -> T) -> (T, String) {
        Warnings::at(Level::INFO, work)
    }

    /// What `work` returned, and what it logged at `level` and above.
    pub fn at<T>(level: Level, work: impl FnOnce() -> T) -> (T, String) {
        LazyLock::force(&BESIDE);
        let warnings = Warnings::default();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(level)
            .with_writer(warnings.clone())
            .with_ansi(false)
            .without_time()
            .finish();
        let value = tracing::subscriber::with_default(subscriber, work);
        (value, warnings.text())
    }
}

impl<'a> MakeWriter<'a> for Warnings {
    type Writer = Warnings;

    fn make_writer(&'a self) -> Warnings {
        self.clone()
    }
}
