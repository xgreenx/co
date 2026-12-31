//! The machine's disk, as the manager frees it.

use std::sync::Arc;

use co_messages::answer::Served;
use co_page::disk::asked::{
    AskedDisk,
    FreeRoute,
};

use super::Handlers;
use crate::cmd::daemon::{
    Serves,
    common::Common,
};

impl Common<'_> {
    /// The handler of the manager's clean-up of the disk; none for a daemon over a copy of the store, whose managers are not
    /// this machine's.
    pub fn disk_frees(&self) -> Handlers {
        if self.daemon.serves != Serves::Company {
            return Vec::new();
        }
        let disk = AskedDisk {
            looks: self.disk.clone(),
            staff: self.staff.clone(),
        };
        vec![Arc::new(Served::<FreeRoute, _>::of(
            disk,
            self.identify.clone(),
        ))]
    }
}
