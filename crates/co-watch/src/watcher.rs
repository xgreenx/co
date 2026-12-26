//! The watcher's loop: it blocks until a source posts an input or its next deadline falls due, and spends nothing
//! while neither happens.

use std::{
    path::PathBuf,
    sync::mpsc::{
        self,
        Receiver,
        RecvTimeoutError,
        Sender,
    },
    time::Instant,
};

use crate::deadline::Deadlines;

/// What a source posts to the loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// A followed file or folder changed: written, grown, cut, renamed or removed.
    Changed(PathBuf),
    /// A followed path was replaced by something that is not followed: a link, a socket, or a file that did not open.
    /// The kernel's log names why; the loop tells the team lead, as no change there is heard any more.
    Dropped(PathBuf),
    /// A followed process exited, by its pid.
    Exited(u32),
    /// A source of a duty's own told of a change.
    News,
    /// The time asked of the kernel has come.
    Due,
    /// The named source's thread ended on an error or a panic its log names: nothing it hears reaches the loop any
    /// more, so the watcher stops rather than run deaf.
    Stopped(&'static str),
}

/// A source thread's hold on the loop's channel: dropped without `withdraw`, by an error or a panic, it posts
/// `Input::Stopped` with the source's name, so the loop never waits on a source that hears nothing.
#[derive(Debug)]
pub struct StopNotice {
    source: &'static str,
    inputs: Option<Sender<Input>>,
}

impl StopNotice {
    /// The notice `source` posts to `inputs` if its thread ends unasked.
    pub fn new(source: &'static str, inputs: Sender<Input>) -> StopNotice {
        StopNotice {
            source,
            inputs: Some(inputs),
        }
    }

    /// The source stopped because it was asked to, or because the loop is gone: nothing is posted.
    pub fn withdraw(mut self) {
        self.inputs = None;
    }
}

impl Drop for StopNotice {
    fn drop(&mut self) {
        if let Some(inputs) = self.inputs.take()
            && inputs.send(Input::Stopped(self.source)).is_err()
        {
            tracing::debug!(
                source = self.source,
                "the watcher's loop was gone before its source stopped"
            );
        }
    }
}

/// What the loop does next.
#[derive(Debug, PartialEq, Eq)]
pub enum Next<K> {
    /// An input arrived.
    Input(Input),
    /// These keys fell due, earliest first.
    Due(Vec<K>),
}

/// The loop's inputs and deadlines. It keeps a sender of its own, so its channel never closes while it runs.
#[derive(Debug)]
pub struct Watch<K> {
    sender: Sender<Input>,
    inputs: Receiver<Input>,
    deadlines: Deadlines<K>,
}

impl<K: Ord + Clone> Watch<K> {
    /// A loop with no input and no deadline.
    pub fn new() -> Watch<K> {
        let (sender, inputs) = mpsc::channel();
        Watch {
            sender,
            inputs,
            deadlines: Deadlines::new(),
        }
    }

    /// A sender a source posts its inputs through.
    pub fn sender(&self) -> Sender<Input> {
        self.sender.clone()
    }

    /// The deadlines the loop waits for beside its inputs.
    pub fn deadlines(&mut self) -> &mut Deadlines<K> {
        &mut self.deadlines
    }
}

/// The loop never ends: each step blocks until the next input arrives or a deadline falls due, and a deadline already
/// due comes first.
impl<K: Ord + Clone> Iterator for Watch<K> {
    type Item = Next<K>;

    fn next(&mut self) -> Option<Next<K>> {
        loop {
            let now = Instant::now();
            let due = self.deadlines.due(now);
            if !due.is_empty() {
                return Some(Next::Due(due));
            }
            let waited = match self.deadlines.next() {
                Some(at) => self.inputs.recv_timeout(at.saturating_duration_since(now)),
                None => self.inputs.recv().map_err(RecvTimeoutError::from),
            };
            match waited {
                Ok(input) => return Some(Next::Input(input)),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    unreachable!("the loop holds a sender of its own channel")
                }
            }
        }
    }
}

impl<K: Ord + Clone> Default for Watch<K> {
    fn default() -> Watch<K> {
        Watch::new()
    }
}
