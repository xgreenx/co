//! What started a daemon over a copy of a store. A test or a trial that is killed ends nothing that it started, so its
//! daemon hears of that end from the kernel and ends too.

use std::{
    io,
    os::unix::process::parent_id,
    sync::mpsc,
    thread,
};

use co_watch::{
    kernel::Kernel,
    watcher::Input,
};
use rustix::process::{
    Signal,
    getpid,
    kill_process,
};

/// The process that takes over the children of one that ended.
const INIT: u32 = 1;

/// The process that started this one, followed while this lives.
pub(crate) struct Starter {
    /// Tells its end.
    _kernel: Kernel,
}

impl Starter {
    /// Has this process end by SIGTERM, which its [`Unwound`](crate::unwound::Unwound) hears, once what started it is gone.
    /// Refused where that is gone already.
    pub(crate) fn followed() -> io::Result<Starter> {
        let starter = parent_id();
        if starter == INIT {
            return Err(io::Error::other("it is gone already"));
        }
        let (inputs, heard) = mpsc::channel();
        let kernel = Kernel::start(inputs)?;
        kernel.await_exit(starter)?;
        thread::Builder::new()
            .name("co starter".to_owned())
            .spawn(move || {
                if heard.iter().any(|input| input == Input::Exited(starter))
                    && let Err(error) = kill_process(getpid(), Signal::TERM)
                {
                    tracing::error!(%error, "co daemon: what started it is gone, and it goes on");
                }
            })?;
        Ok(Starter { _kernel: kernel })
    }
}
