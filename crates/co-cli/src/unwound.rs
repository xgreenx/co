//! A block a termination signal ends through its teardown: the default for SIGTERM and SIGHUP exits at once, so a
//! command would leave its end unrecorded and its folders behind.

use std::{
    collections::BTreeMap,
    fmt,
    io,
    sync::{
        Arc,
        Mutex,
        OnceLock,
        atomic::{
            AtomicBool,
            AtomicUsize,
            Ordering,
        },
    },
    thread::{
        self,
        JoinHandle,
    },
};

use co_core::Whole as _;
use signal_hook::{
    consts::{
        SIGHUP,
        SIGTERM,
    },
    flag::register_conditional_default,
    iterator::{
        Handle,
        Signals,
    },
};

/// Whether no block holds the signals, so each acts as its default: a handler signal-hook installed stays installed
/// once its block ends, and would otherwise swallow them.
static OUTSIDE: OnceLock<Arc<AtomicBool>> = OnceLock::new();
/// The blocks holding the signals now; its lock orders each change of the count with the change of [`OUTSIDE`].
static HOLDING: Mutex<usize> = Mutex::new(0);

/// Holds SIGTERM and SIGHUP while it lives: the first one is recorded, wakes each waiter of [`Unwound::notify`], and
/// leaves the block to end through its teardown and exit with [`Unwound::exit_code`]. Once dropped, the signals act as
/// their defaults again. A signal its caller ignored (`nohup`'s SIGHUP) is held too: no safe call reads its
/// disposition.
#[derive(Debug)]
pub struct Unwound(Holding);

/// The registration: dropped, it stops the listener, which unregisters its hooks.
#[derive(Debug)]
struct Holding {
    heard: Arc<Heard>,
    handle: Handle,
    listener: Option<JoinHandle<()>>,
}

/// What a waiter is told of the first signal.
type Wake = Box<dyn FnOnce(i32) + Send>;

/// What the listener heard, and who waits for it, by the number [`Unwound::notify`] gave each.
#[derive(Default)]
struct Heard {
    caught: AtomicUsize,
    waiting: Mutex<Waiters>,
}

/// The waiters not yet woken, and the number the next one gets.
#[derive(Default)]
struct Waiters {
    each: BTreeMap<u64, Wake>,
    next: u64,
}

/// A waiter of [`Unwound::notify`]: dropped, it no longer waits.
#[must_use = "dropped, the waiter no longer waits"]
pub struct Waiting {
    heard: Arc<Heard>,
    number: Option<u64>,
}

impl Unwound {
    /// The signals a block unwinds on.
    pub const SIGNALS: [i32; 2] = [SIGTERM, SIGHUP];

    /// Holds [`Unwound::SIGNALS`] until it is dropped.
    pub fn hold() -> io::Result<Unwound> {
        let outside = match OUTSIDE.get() {
            Some(outside) => outside.clone(),
            None => {
                let outside = OUTSIDE
                    .get_or_init(|| Arc::new(AtomicBool::new(true)))
                    .clone();
                for signal in Self::SIGNALS {
                    register_conditional_default(signal, outside.clone())?;
                }
                outside
            }
        };
        let mut signals = Signals::new(Self::SIGNALS)?;
        let mut holding = HOLDING.lock().whole();
        *holding += 1;
        outside.store(false, Ordering::SeqCst);
        drop(holding);
        let heard = Arc::new(Heard::default());
        let handle = signals.handle();
        let listening = heard.clone();
        let listener = thread::spawn(move || {
            signals
                .forever()
                .for_each(|signal| listening.record(signal))
        });
        Ok(Unwound(Holding {
            heard,
            handle,
            listener: Some(listener),
        }))
    }

    /// The first signal heard, if any.
    pub fn caught(&self) -> Option<i32> {
        self.0.heard.caught()
    }

    /// The exit status a signal's exit gives, `128 + signum`, once one was heard.
    pub fn exit_code(&self) -> Option<i32> {
        self.caught().map(|signal| 128 + signal)
    }

    /// Tells `wake` the first signal heard, at once when one already was, while the answer lives.
    pub fn notify(&self, wake: impl FnOnce(i32) + Send + 'static) -> Waiting {
        let heard = self.0.heard.clone();
        let mut waiting = heard.waiting.lock().whole();
        let number = match self.caught() {
            Some(signal) => {
                wake(signal);
                None
            }
            None => {
                let number = waiting.next;
                waiting.next += 1;
                waiting.each.insert(number, Box::new(wake));
                Some(number)
            }
        };
        drop(waiting);
        Waiting { heard, number }
    }
}

impl Heard {
    fn caught(&self) -> Option<i32> {
        i32::try_from(self.caught.load(Ordering::SeqCst))
            .ok()
            .filter(|signal| *signal != 0)
    }

    /// Keeps the first signal and wakes each waiter with it; a later one changes nothing.
    fn record(&self, signal: i32) {
        let mut waiting = self.waiting.lock().whole();
        let first = usize::try_from(signal).is_ok_and(|signal| {
            self.caught
                .compare_exchange(0, signal, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        });
        if first {
            for wake in std::mem::take(&mut waiting.each).into_values() {
                wake(signal);
            }
        }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if let Some(number) = self.number {
            let mut waiting = self.heard.waiting.lock().whole();
            waiting.each.remove(&number);
        }
    }
}

impl Drop for Holding {
    fn drop(&mut self) {
        // The last block gives the signals their defaults before its hooks go, so one arriving between is not lost.
        let mut holding = HOLDING.lock().whole();
        *holding -= 1;
        if *holding == 0
            && let Some(outside) = OUTSIDE.get()
        {
            outside.store(true, Ordering::SeqCst);
        }
        drop(holding);
        self.handle.close();
        if let Some(listener) = self.listener.take() {
            // The listener ends once the handle closes; its end drops `Signals`, which unregisters the hooks.
            drop(listener.join());
        }
    }
}

impl fmt::Debug for Heard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let waiting = self.waiting.lock().whole().each.len();
        f.debug_struct("Heard")
            .field("caught", &self.caught())
            .field("waiting", &waiting)
            .finish()
    }
}
