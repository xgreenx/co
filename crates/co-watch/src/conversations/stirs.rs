//! The moment that a chat is no longer as it was. Claude writes in the record of its process that the turn ended, after its hooks
//! ran, and removes the record as the process ends.

use std::{
    collections::BTreeMap,
    io,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
    thread,
};

use co_core::{
    Pid,
    SessionRecord,
    SessionRecords,
    Whole as _,
};

use crate::{
    kernel::Kernel,
    watcher::Input,
};

/// The records that are awaited, each as it was read, by its file.
#[derive(Default)]
struct Awaited(BTreeMap<PathBuf, SessionRecord>);

impl Awaited {
    /// Whether the process of the record in `file` rests now and did not when that was read, or is gone. It is awaited no more
    /// then.
    fn ends(&mut self, records: &SessionRecords, file: &PathBuf) -> bool {
        let Some(seen) = self.0.get(file) else {
            return false;
        };
        let now = seen.pid.and_then(|pid| records.record(Pid(pid)));
        let ends = match now {
            Some(now) => now.status.as_deref() == Some("idle") && now != *seen,
            // One that is being written does not read either.
            None => !file.exists(),
        };
        if ends {
            self.0.remove(file);
        }
        ends
    }
}

/// Rings once a process that is awaited rests between two turns, or is gone.
pub struct Stirs {
    records: SessionRecords,
    awaited: Arc<Mutex<Awaited>>,
    kernel: Kernel,
    rings: Arc<dyn Fn() + Send + Sync>,
}

impl Stirs {
    /// Those by `records`, each of which `rings`.
    pub fn of(
        records: SessionRecords,
        rings: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Stirs> {
        let rings: Arc<dyn Fn() + Send + Sync> = Arc::new(rings);
        let (inputs, heard) = mpsc::channel();
        let kernel = Kernel::start(inputs)?;
        let awaited = Arc::<Mutex<Awaited>>::default();
        let (known, read, stirred) =
            (Arc::clone(&awaited), records.clone(), Arc::clone(&rings));
        // It ends with the kernel's listener.
        thread::Builder::new()
            .name("co-chat-stirs".into())
            .spawn(move || {
                for input in heard {
                    let (Input::Changed(file) | Input::Dropped(file)) = input else {
                        continue;
                    };
                    if known.lock().whole().ends(&read, &file) {
                        stirred();
                    }
                }
            })?;
        Ok(Stirs {
            records,
            awaited,
            kernel,
            rings,
        })
    }

    /// Awaits the process of the record `seen`. Where the record is another one by now, it rings at once.
    pub fn awaits(&self, seen: SessionRecord) {
        let Some(pid) = seen.pid else {
            return;
        };
        let file = self.records.0.join(format!("{pid}.json"));
        self.awaited.lock().whole().0.insert(file.clone(), seen);
        if let Err(error) = self.kernel.follow(&file) {
            tracing::debug!(%error, "the record of a chat's process is not followed");
        }
        if self.awaited.lock().whole().ends(&self.records, &file) {
            (self.rings)();
        }
    }
}
