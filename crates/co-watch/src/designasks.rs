//! The question about the design of a request's code: an agent with an empty memory answers it before the request's
//! architect is called. A seat of an architect waits for it on the board of the calls; this duty has it asked, once for a
//! request, and the event that every try leaves in the task lets the seat go.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    convert::Infallible,
    io,
    mem,
    sync::Arc,
    thread::{
        self,
        ScopedJoinHandle,
    },
    time::Duration,
};

use co_core::{
    PullRequestRef,
    Refusal,
    ShapeAsked,
};
use co_sys::FileLock;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    calls::{
        CallBoard,
        CallNews,
        WaitsForDesign,
    },
    duty::{
        Duty,
        News,
        Tell,
    },
};

/// How many are asked side by side.
const AT_ONCE: usize = 3;
/// How often the question about one request is begun: a daemon that ends in the middle of it has paid for it.
const STARTS: u8 = 2;
/// How often the event is tried before the seat goes without the answer.
const WRITES: u8 = 3;
/// How long a request's starts are known: a request whose seat waited so long ago is over, or asked.
const KNOWN: SignedDuration = SignedDuration::from_hours(24);
/// The longest without a look at the board, whose news brings one at once.
const EVERY: Duration = Duration::from_secs(60 * 60);
/// How long until an event that did not write is tried again.
const AGAIN: SignedDuration = SignedDuration::from_secs(5);

/// What came of a question.
#[derive(Debug)]
pub enum Came {
    /// An answer, or why there is none, which is not written yet.
    Asked(Unwritten),
    /// The task holds an answer about this commit already: a member asked.
    Stood,
}

/// What came of a question and is not written yet.
#[derive(Debug)]
pub struct Unwritten {
    /// What came.
    pub asked: ShapeAsked,
    /// Keeps everybody else from a question about the request until it is written; none where nobody was asked.
    pub turn: Option<FileLock>,
}

/// Who asks, and who writes down what came of it.
pub trait AsksDesigns: Send + Sync + 'static {
    /// Asks about the code of `of` as it stands now, and waits for the end. Without an answer it holds why.
    fn ask(&self, of: &WaitsForDesign) -> Came;

    /// What stands for a try that brought no answer, for `why`.
    fn unanswered(&self, of: &WaitsForDesign, why: &str) -> ShapeAsked;

    /// Writes `asked` into the task of `of`.
    fn note(&self, of: &WaitsForDesign, asked: &ShapeAsked) -> Result<(), Refusal>;
}

/// The duty over the seats that wait on `board`.
pub struct DesignAsks {
    /// The seats.
    pub board: CallBoard,
    /// Has the calls looked at again, once a seat goes without an answer.
    pub news: CallNews,
    /// Who asks.
    pub asks: Arc<dyn AsksDesigns>,
    /// What this process is about.
    pub work: Work,
}

/// What a pass leaves for the next one of the same process.
#[derive(Debug, Default)]
pub struct Work {
    /// Those whose start is written down, to be asked.
    begun: Vec<WaitsForDesign>,
    /// What came of a question and is not written yet, and how often that failed.
    unwritten: Vec<(WaitsForDesign, Unwritten, u8)>,
    /// Those that are over: the board shows them until the calls are looked at again.
    over: BTreeSet<PullRequestRef>,
    /// When there is something to do again.
    next: Option<Timestamp>,
}

/// How often a request's question was begun, and when it was last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Begun {
    starts: u8,
    at: Timestamp,
}

/// The questions that were begun, by the links of their requests.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AsksTold(BTreeMap<String, Begun>);

impl DesignAsks {
    /// Writes what came of `of`; tried again at the next pass where that fails, and given up after [`WRITES`].
    fn write(&mut self, of: WaitsForDesign, came: Unwritten, failed: u8) {
        if let Err(error) = self.asks.note(&of, &came.asked) {
            let failed = failed + 1;
            if failed < WRITES {
                self.work.unwritten.push((of, came, failed));
                return;
            }
            tracing::warn!(%error, pr = %of.pr, "co daemon: the answer about a design did not write: its architect is called without it");
            self.board.give_up(&of.pr);
            self.news.all();
        }
        self.work.over.insert(of.pr);
    }

    /// Asks about each of `begun` side by side, and waits for all.
    fn ask(&self, begun: Vec<WaitsForDesign>) -> Vec<(WaitsForDesign, Came)> {
        let asks = &self.asks;
        thread::scope(|scope| {
            let asking: Vec<_> = begun
                .iter()
                .map(|of| scope.spawn(move || asks.ask(of)))
                .collect();
            let ended: Vec<_> = asking.into_iter().map(ScopedJoinHandle::join).collect();
            begun
                .iter()
                .zip(ended)
                .map(|(of, came)| {
                    let broke = |_| {
                        Came::Asked(Unwritten {
                            asked: asks.unanswered(of, "the question broke off"),
                            turn: None,
                        })
                    };
                    (of.clone(), came.unwrap_or_else(broke))
                })
                .collect()
        })
    }
}

impl Duty for DesignAsks {
    const NAME: &'static str = "design-asks";
    const EVERY: Duration = EVERY;
    /// It tells nobody.
    const WAITS: bool = false;
    type Told = AsksTold;
    type Error = Infallible;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.work.next
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.board.waits_news())
    }

    /// Writes down which of the waiting requests it begins, and asks about them at the pass after it: what a pass tells is
    /// on the disk before the next one, so a daemon that ends in the middle of a question knows of it.
    fn pass(
        &mut self,
        told: &mut AsksTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        for (of, came, failed) in mem::take(&mut self.work.unwritten) {
            self.write(of, came, failed);
        }
        // Somebody may have taken the seat since, or stopped the work.
        let waiting = self.board.waiting();
        let mut begun = mem::take(&mut self.work.begun);
        begun.retain(|of| {
            let waits = waiting.contains(of);
            if !waits && let Some(begun) = told.0.get_mut(&of.pr.to_string()) {
                begun.starts = begun.starts.saturating_sub(1);
            }
            waits
        });
        for (of, came) in self.ask(begun) {
            match came {
                Came::Asked(came) => self.write(of, came, 0),
                Came::Stood => {
                    self.news.all();
                    self.work.over.insert(of.pr);
                }
            }
        }

        told.0
            .retain(|_, begun| now.duration_since(begun.at) < KNOWN);
        let waiting = self.board.waiting();
        self.work
            .over
            .retain(|pr| waiting.iter().any(|of| of.pr == *pr));
        for of in waiting {
            let mut unwritten = self.work.unwritten.iter();
            if self.work.over.contains(&of.pr) || unwritten.any(|(one, ..)| *one == of) {
                continue;
            }
            let starts = told.0.get(&of.pr.to_string()).map_or(0, |one| one.starts);
            if starts >= STARTS {
                let why = "the daemon ended in the middle of the question each time";
                let asked = self.asks.unanswered(&of, why);
                self.write(of, Unwritten { asked, turn: None }, 0);
            } else if self.work.begun.len() < AT_ONCE {
                let starts = starts + 1;
                told.0.insert(of.pr.to_string(), Begun { starts, at: now });
                self.work.begun.push(of);
            }
        }
        self.work.next = if !self.work.begun.is_empty() {
            Some(now)
        } else if !self.work.unwritten.is_empty() {
            Some(now + AGAIN)
        } else {
            None
        };
        Ok(Vec::new())
    }
}
