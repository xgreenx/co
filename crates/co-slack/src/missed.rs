//! The places and threads that are still to be looked through for what was said while nobody listened, over a restart.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};

use co_core::{SlackConversation, SlackTime};
use serde::{Deserialize, Serialize};

/// The file with them, in the application's folder.
pub const MISSED: &str = "missed";

/// A place, or one of its threads, to look through.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Look {
    /// The place.
    pub(crate) conversation: SlackConversation,
    /// The thread; none for what stands outside of all.
    pub(crate) thread: Option<SlackTime>,
    /// The newest message heard there before.
    pub(crate) last: SlackTime,
    /// How often it was added while it waited. Whoever looked through it before the newest break is not done with it.
    #[serde(skip)]
    added: u32,
}

impl Look {
    pub(crate) fn of(conversation: SlackConversation, thread: Option<SlackTime>, last: SlackTime) -> Look {
        Look {
            conversation,
            thread,
            last,
            added: 0,
        }
    }

    fn is_where(&self, other: &Look) -> bool {
        (&self.conversation, self.thread) == (&other.conversation, other.thread)
    }
}

/// Those that wait. They are written down, since a message heard now hides what was said before it.
pub(crate) struct Missed {
    file: PathBuf,
    waiting: Mutex<Vec<Look>>,
    changed: Condvar,
}

impl Missed {
    /// Those that `folder` holds.
    pub(crate) fn of(folder: &Path) -> Missed {
        let file = folder.join(MISSED);
        let waiting = match fs::read(&file) {
            Ok(text) => serde_json::from_slice(&text)
                .inspect_err(|error| tracing::warn!(%error, "slack: what is to be looked through does not read"))
                .unwrap_or_default(),
            Err(error) => {
                if error.kind() != ErrorKind::NotFound {
                    tracing::warn!(%error, "slack: what is to be looked through does not read");
                }
                Vec::new()
            }
        };
        Missed {
            file,
            waiting: Mutex::new(waiting),
            changed: Condvar::new(),
        }
    }

    /// Adds `looks`. One that waits already keeps the older message it starts from.
    pub(crate) fn add(&self, looks: impl IntoIterator<Item = Look>) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        for look in looks {
            match waiting.iter_mut().find(|known| known.is_where(&look)) {
                Some(known) => {
                    known.last = known.last.min(look.last);
                    known.added = known.added.wrapping_add(1);
                }
                None => waiting.push(look),
            }
        }
        self.write(&waiting);
        self.changed.notify_one();
    }

    /// The first of them, once there is one. It waits on until it is [`done`](Missed::done).
    pub(crate) fn first(&self) -> Look {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(first) = waiting.first() {
                return first.clone();
            }
            waiting = self.changed.wait(waiting).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Takes `look` out, unless it was added again meanwhile.
    pub(crate) fn done(&self, look: &Look) {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.retain(|known| known != look);
        self.write(&waiting);
    }

    fn write(&self, waiting: &[Look]) {
        let write = || -> io::Result<()> {
            let spare = self.file.with_extension("new");
            fs::write(&spare, serde_json::to_vec(waiting)?)?;
            fs::rename(&spare, &self.file)
        };
        if let Err(error) = write() {
            tracing::warn!(%error, "slack: what is to be looked through is not written down");
        }
    }
}
