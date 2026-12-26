//! The listener: it takes each connection the tunnel opens, checks its request in order, and hands a signed delivery's
//! event to the daemon. Where it had no room for a connection or a body, the time of a request ran out, or the daemon
//! did not take an event, it tells the daemon that a delivery may have failed.

use crate::{
    event::{
        GitHubRoute,
        MissedRoute,
    },
    hook::{
        counts::Counts,
        delivery::{
            Delivery,
            Kind,
        },
        payload::Payload,
        refused::{
            Refused,
            Status,
        },
        secret::{
            Secret,
            Signature,
        },
    },
    request::{
        Bodies,
        Connection,
        RequestHead,
    },
    slots::Slots,
};
use co_core::daemon::{
    Daemon,
    ask,
};
use co_messages::unaccepted::Unaccepted;
use lru::LruCache;
use std::{
    io,
    net::{
        Ipv4Addr,
        TcpListener,
        TcpStream,
    },
    num::NonZeroUsize,
    sync::{
        Condvar,
        Mutex,
        mpsc::{
            self,
            Receiver,
            SyncSender,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::Whole as _;

/// The port on 127.0.0.1 the tunnel forwards `/github` to.
pub const PORT: u16 = 18795;
/// The one path the listener answers.
const PATH: &str = "/github";
/// The largest head read: the request line and every header.
const HEAD_MAX: usize = 16 * 1024;
/// The largest body read: GitHub caps a delivery's payload at 25 MB.
pub const BODY_MAX: usize = 25 * 1024 * 1024;
/// The most body bytes all connections may hold at once: one body at GitHub's cap fits, and an unsigned sender pays in
/// bandwidth for each byte held before the signature check.
pub const BODIES: usize = 32 * 1024 * 1024;
/// How long the answer, which is a few lines, may take to write.
const ANSWER_WRITE: Duration = Duration::from_secs(1);
/// The most connections served at once; past them the listener stops accepting, so the next waits in the kernel's
/// queue until one ends.
pub const CONNECTIONS: usize = 16;
/// How long a connection has to send its head, counted from accept: GitHub sends it at once.
const HEAD_DEADLINE: Duration = Duration::from_secs(2);
/// How long a connection has to send its head and body, counted from accept: well under the 10 s GitHub waits for
/// an answer, so a slot frees itself.
const READ_DEADLINE: Duration = Duration::from_secs(5);
/// How long a connection has to send what it brings, counted from accept.
#[derive(Clone, Copy, Debug)]
pub struct Deadlines {
    /// For its head.
    pub head: Duration,
    /// For its head and body.
    pub read: Duration,
}

impl Default for Deadlines {
    fn default() -> Deadlines {
        Deadlines {
            head: HEAD_DEADLINE,
            read: READ_DEADLINE,
        }
    }
}

/// How long the daemon has to take an event; with the read deadline and the answer's write, GitHub has its answer
/// within its 10 s.
const HAND_OFF: Duration = Duration::from_secs(3);
/// How many delivery ids are kept to drop a redelivery.
const SEEN: NonZeroUsize = NonZeroUsize::new(4096).expect("4096 is not zero");

/// The webhook listener: the secret, the daemon it hands events to, and the deliveries it handed already.
pub struct Listener<D> {
    secret: Secret,
    daemon: D,
    handed: Handed,
    slots: Slots,
    bodies: Bodies,
    counts: Counts,
    deadlines: Deadlines,
}

impl<D: Daemon + Sync> Listener<D> {
    /// A listener checking deliveries with `secret` and handing their events to `daemon`; a connection has until
    /// `deadlines`.
    pub fn new(secret: Secret, daemon: D, deadlines: Deadlines) -> Listener<D> {
        Listener {
            secret,
            daemon,
            handed: Handed::default(),
            slots: Slots::new(CONNECTIONS),
            bodies: Bodies::new(BODIES),
            counts: Counts::default(),
            deadlines,
        }
    }

    /// Binds [`PORT`] on 127.0.0.1, the one address it listens on, and serves it until binding or accepting fails.
    pub fn listen(&self) -> io::Error {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)) {
            Ok(listener) => {
                tracing::info!(port = PORT, "co webhook: listening");
                self.serve(&listener)
            }
            Err(e) => e,
        }
    }

    /// Serves `listener` until the listener fails, each connection on its own thread, at most [`CONNECTIONS`] at once.
    pub fn serve(&self, listener: &TcpListener) -> io::Error {
        // One place: what comes while the daemon is told is told it once more.
        let (missing, missed) = mpsc::sync_channel(1);
        thread::scope(|scope| {
            scope.spawn(|| self.counts.write());
            scope.spawn(move || self.tell(&missed));
            let ended = loop {
                let (slot, waited) = self.slots.take();
                if waited {
                    let _ = missing.try_send(());
                }
                match listener.accept() {
                    Ok((stream, _)) => {
                        let missing = missing.clone();
                        scope.spawn(move || {
                            self.answer(stream, &missing);
                            drop(slot);
                        });
                    }
                    Err(error) => {
                        drop(slot);
                        if let Err(error) = Unaccepted::outlast(error) {
                            break error;
                        }
                        // macOS drops the connection, and what GitHub delivered by it.
                        let _ = missing.try_send(());
                    }
                }
            };
            drop(missing);
            self.counts.end();
            ended
        })
    }

    /// Tells the daemon at each of `missed` that GitHub may hold a failed delivery. A daemon that is down asks GitHub
    /// at its start.
    fn tell(&self, missed: &Receiver<()>) {
        for () in missed {
            if ask::<MissedRoute>(&self.daemon, &(), HAND_OFF).is_err() {
                self.counts.add("missed deliveries untold");
            }
        }
    }

    /// Reads one request off `stream` and answers it; `missing` hears of one GitHub is to send again.
    fn answer(&self, stream: TcpStream, missing: &SyncSender<()>) {
        let accepted = Instant::now();
        let mut connection = Connection::new(stream, accepted + self.deadlines.head);
        let status = match self.take(&mut connection, accepted) {
            Ok(status) => status,
            Err(refused) => {
                if refused.missed() {
                    let _ = missing.try_send(());
                }
                match refused.counted() {
                    Some(reason) => self.counts.add(reason),
                    None => {
                        tracing::warn!(reason = %refused, "co webhook: refused a request")
                    }
                }
                refused.status()
            }
        };
        if connection
            .answer(status.answer().as_bytes(), Instant::now() + ANSWER_WRITE)
            .is_err()
        {
            self.counts.add("answer not written");
        }
    }

    /// The checks in order: the head within its deadline from `accepted`; a POST to `/github`; a length within the
    /// cap; a signature; the body within what [`BODIES`] leaves, within its deadline and
    /// its signature checked in constant time; only then the event's kind, the delivery's id and the body's JSON.
    fn take(
        &self,
        connection: &mut Connection<TcpStream>,
        accepted: Instant,
    ) -> Result<Status, Refused> {
        let head = RequestHead::read(connection, HEAD_MAX)?;
        connection.until(accepted + self.deadlines.read);
        if head.method() != "POST" || head.path() != PATH {
            return Err(Refused::NotHook);
        }
        let length = head.length(BODY_MAX)?;
        let signature = head
            .one("x-hub-signature-256")?
            .ok_or(Refused::Unsigned)?
            .parse::<Signature>()
            .map_err(|_| Refused::Unsigned)?;
        let kind = head
            .one("x-github-event")?
            .ok_or(Refused::NoEvent)?
            .parse::<Kind>();
        let delivery = head.one("x-github-delivery")?.map(str::parse::<Delivery>);
        let mut reserved = self.bodies.reserve();
        let body = connection.body(head.rest, length, &mut reserved)?;
        if !self.secret.signs(&body, &signature) {
            return Err(Refused::Forged);
        }
        let Ok(kind) = kind else {
            tracing::info!(
                "co webhook: a ping or an unwatched event, signed; nothing to hand on"
            );
            return Ok(Status::Accepted);
        };
        let delivery = delivery.and_then(Result::ok).ok_or(Refused::NoDelivery)?;
        let Some(claim) = self.handed.claim(&delivery) else {
            tracing::info!(%delivery, "co webhook: a redelivery, handed on already");
            return Ok(Status::Accepted);
        };
        let event = serde_json::from_slice::<Payload>(&body)?.event(delivery, kind);
        drop(body);
        drop(reserved);
        let Some(event) = event else {
            tracing::warn!(%kind, "co webhook: a signed delivery without what its kind names; nothing to hand on");
            drop(claim);
            return Ok(Status::Accepted);
        };
        ask::<GitHubRoute>(&self.daemon, &event, HAND_OFF)
            .map_err(Refused::Unanswered)?;
        tracing::info!(delivery = event.delivery.as_ref().map(display), %kind, "co webhook: handed a delivery to the daemon");
        claim.keep();
        Ok(Status::Accepted)
    }
}

/// The deliveries handed on or being handed now, the most recent [`SEEN`], and the signal that a hand-off ended.
struct Handed {
    ids: Mutex<LruCache<Delivery, Hand>>,
    ended: Condvar,
}

/// Where a delivery's hand-off stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hand {
    /// A connection is handing it on now.
    Running,
    /// The daemon took it.
    Done,
}

impl Default for Handed {
    fn default() -> Handed {
        Handed {
            ids: Mutex::new(LruCache::new(SEEN)),
            ended: Condvar::new(),
        }
    }
}

impl Handed {
    /// The claim of `delivery`, none once the daemon took it. While another connection hands it on, this waits for
    /// that hand-off: a redelivery is dropped only once the daemon has the event, and hands it on itself when the
    /// first hand-off failed. The wait ends within that connection's [`HAND_OFF`].
    fn claim(&self, delivery: &Delivery) -> Option<Claim<'_>> {
        let mut ids = self.ids.lock().whole();
        loop {
            match ids.get(delivery).copied() {
                Some(Hand::Done) => return None,
                Some(Hand::Running) => ids = self.ended.wait(ids).whole(),
                None => break,
            }
        }
        ids.put(delivery.clone(), Hand::Running);
        drop(ids);
        Some(Claim {
            handed: self,
            delivery: Some(delivery.clone()),
        })
    }

    /// Ends the hand-off of `delivery`: recorded as taken when `taken`, else forgotten, so a redelivery hands it on.
    fn end(&self, delivery: Delivery, taken: bool) {
        let mut ids = self.ids.lock().whole();
        if taken {
            ids.put(delivery, Hand::Done);
        } else {
            ids.pop(&delivery);
        }
        drop(ids);
        self.ended.notify_all();
    }
}

/// A delivery one connection hands on. Dropped before [`Claim::keep`], on a failed hand-off or an early return, it
/// forgets the delivery.
struct Claim<'l> {
    handed: &'l Handed,
    delivery: Option<Delivery>,
}

impl Claim<'_> {
    /// Records the delivery as taken: its hand-off succeeded.
    fn keep(mut self) {
        if let Some(delivery) = self.delivery.take() {
            self.handed.end(delivery, true);
        }
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if let Some(delivery) = self.delivery.take() {
            self.handed.end(delivery, false);
        }
    }
}
