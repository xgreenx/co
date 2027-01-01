//! The wish of a person or a job that the proof ends early.

use std::{
    io,
    sync::{
        Arc,
        atomic::{
            AtomicBool,
            Ordering,
        },
    },
};

use signal_hook::{
    consts::{
        SIGHUP,
        SIGINT,
        SIGTERM,
    },
    flag,
};

/// Whether the proof is to end before its last step. It then still ends what it started and removes what it made.
#[derive(Clone, Debug, Default)]
pub struct Interrupt(Arc<AtomicBool>);

impl Interrupt {
    /// One that comes with SIGINT, SIGTERM or SIGHUP. From then on none of them ends this process by itself.
    pub fn by_signal() -> io::Result<Interrupt> {
        let interrupt = Interrupt::default();
        for signal in [SIGINT, SIGTERM, SIGHUP] {
            flag::register(signal, interrupt.0.clone())?;
        }
        Ok(interrupt)
    }

    /// Whether it came.
    pub(crate) fn came(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}
