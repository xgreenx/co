//! The decisions log as last read, for whatever asks it again and again.

use std::sync::{
    Arc,
    Mutex,
};

use co_core::{
    FileStamp,
    Whole as _,
};
use co_store::{
    log::LogRow as _,
    store::{
        CURRENT,
        ReadStore,
        StoreError,
    },
};

use super::{
    Ledger,
    Line,
};
use crate::log::LogError;

/// The decisions of a store, read again only once their log changed.
pub struct KeptLedger {
    store: Arc<ReadStore>,
    read: Mutex<Option<ReadLedger>>,
}

/// The decisions as one read found them.
#[derive(Clone)]
pub struct ReadLedger {
    /// The decisions; none without a log.
    pub ledger: Arc<Ledger>,
    /// How their log stood before the read; none where there was none.
    pub stamp: Option<FileStamp>,
}

impl KeptLedger {
    /// Those of `store`, not read yet.
    pub fn of(store: Arc<ReadStore>) -> KeptLedger {
        KeptLedger {
            store,
            read: Mutex::default(),
        }
    }

    /// How the log of `store` stands now; none where there is none.
    pub fn stamp(store: &ReadStore) -> Result<Option<FileStamp>, StoreError> {
        let path = store.root().join(Line::FOLDER).join(CURRENT);
        FileStamp::of(&path).map_err(|source| StoreError::Io { path, source })
    }

    /// The decisions as the log holds them now. The file is stamped before it is read, so a line written meanwhile has
    /// the next call read it again.
    pub fn read(&self) -> Result<ReadLedger, LogError> {
        let stamp = KeptLedger::stamp(&self.store)?;
        let mut kept = self.read.lock().whole();
        if let Some(read) = kept.as_ref().filter(|read| read.stamp == stamp) {
            return Ok(read.clone());
        }
        let read = ReadLedger {
            ledger: Arc::new(Ledger::of(&*self.store)?),
            stamp,
        };
        *kept = Some(read.clone());
        Ok(read)
    }
}
