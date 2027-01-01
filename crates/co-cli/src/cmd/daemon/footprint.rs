//! `daemon.memory`: the daemon counts what it keeps in memory when this route asks it, and tells its whole footprint
//! beside the counted tables, so the bytes no table names stand out.

use std::{
    process,
    sync::Arc,
};

use co_core::{
    Refusal,
    daemon::{
        CountsMemory,
        HeldMemory,
        MemoryRoute,
        Serves,
    },
};
use co_sys::Process;
use co_watch::standings::OpenRequests;

/// Answers what the daemon keeps in memory now, each counted table counting only itself on demand.
pub struct TellsMemory {
    /// What GitHub last told of the open requests, whose file diffs are the table it counts.
    pub standings: Arc<OpenRequests>,
}

impl Serves for TellsMemory {
    type Route = MemoryRoute;
    type Error = Refusal;

    fn serve(&self, (): ()) -> Result<HeldMemory, Refusal> {
        let footprint = Process(process::id().cast_signed()).memory();
        Ok(HeldMemory::of(
            footprint,
            &[&*self.standings as &dyn CountsMemory],
        ))
    }
}
