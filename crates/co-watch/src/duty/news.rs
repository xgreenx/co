//! What has a duty look before its time: a bell that another part of the daemon rings, and a count that moved.

use std::{
    io,
    sync::{
        Arc,
        Mutex,
        mpsc::{
            self,
            Receiver,
            SyncSender,
        },
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::Whole as _;
use co_messages::messages::{
    mailroom::Mailroom,
    room::{
        Part,
        Room,
    },
};

use super::News;

/// How long one wait for a count lasts before the next begins: the room wakes it at each change.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);

/// Has a duty look, once for however often it was rung since the last look.
#[derive(Clone, Debug)]
pub struct Bell(SyncSender<()>);

impl Bell {
    /// A bell, and what its duty waits on.
    pub fn hung() -> (Bell, BellNews) {
        // One place: a ring that waits already covers the next.
        let (bell, rung) = mpsc::sync_channel(1);
        (Bell(bell), BellNews(Arc::new(Mutex::new(Some(rung)))))
    }

    /// Rings it.
    pub fn ring(&self) {
        // Full or closed: a look is due already, or nobody looks.
        let _ = self.0.try_send(());
    }
}

/// What waits on a [`Bell`]: the first who asks for its news takes it.
#[derive(Clone, Debug)]
pub struct BellNews(Arc<Mutex<Option<Receiver<()>>>>);

impl BellNews {
    /// Its rings; none once they were taken.
    pub fn taken(&self) -> Option<Box<dyn News>> {
        let rung = self.0.lock().whole().take();
        rung.map(|rung| Box::new(rung) as Box<dyn News>)
    }
}

impl News for Receiver<()> {
    fn wait(&mut self) -> io::Result<()> {
        self.recv().map_err(io::Error::other)
    }
}

/// Has a duty look each time that what it counts in the room is other than before.
pub struct CountNews<T, F> {
    room: Arc<Room>,
    /// The count at the last look.
    seen: Option<T>,
    count: F,
}

impl<T: PartialEq + Send, F: Fn(&Room, &Mailroom) -> T + Send> CountNews<T, F> {
    /// Those of `count` in `room` since it was `seen`; without that, the first wait ends at once.
    pub fn since(seen: Option<T>, room: &Arc<Room>, count: F) -> CountNews<T, F> {
        CountNews {
            room: Arc::clone(room),
            seen,
            count,
        }
    }
}

impl CountNews<u64, fn(&Room, &Mailroom) -> u64> {
    /// The changes of the tasks and the staff's folder. The first wait ends at once.
    pub(crate) fn of_the_store(
        room: &Arc<Room>,
    ) -> CountNews<u64, fn(&Room, &Mailroom) -> u64> {
        CountNews::since(None, room, |room, _| room.moves(Part::Store))
    }
}

impl CountNews<[u64; 2], fn(&Room, &Mailroom) -> [u64; 2]> {
    /// What may change which reviews an open request needs, and which it has: the changes of the tasks, and each look at the
    /// open requests, which follows other settings and a new list of files. The first wait ends at once.
    pub(crate) fn of_the_reviews(
        room: &Arc<Room>,
    ) -> CountNews<[u64; 2], fn(&Room, &Mailroom) -> [u64; 2]> {
        CountNews::since(None, room, |room, _| {
            [Part::Store, Part::Looks].map(|part| room.moves(part))
        })
    }
}

impl<T: PartialEq + Send, F: Fn(&Room, &Mailroom) -> T + Send> News for CountNews<T, F> {
    fn wait(&mut self) -> io::Result<()> {
        loop {
            let (room, seen, count) = (&self.room, &self.seen, &self.count);
            let now = room.wait(Instant::now() + IDLE, |mailroom| {
                Some(count(room, mailroom)).filter(|now| seen.as_ref() != Some(now))
            });
            if now.is_some() {
                self.seen = now;
                return Ok(());
            }
        }
    }
}
