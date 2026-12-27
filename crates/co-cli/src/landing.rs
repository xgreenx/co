//! A forward step's wait for the line of the model's answer that runs it. Claude Code
//! writes that line after the call it
//! holds has started, so messages the model answered may still stand as unread when the step looks at its queue.

use std::{
    path::Path,
    sync::mpsc::{
        self,
        RecvTimeoutError,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::Refusal;
use co_messages::queue::Item;
use co_watch::kernel::Kernel;

/// The open items that alone hold a step back, all unread messages one transcript holds.
pub(crate) struct Landing<'a> {
    transcript: &'a Path,
}

impl<'a> Landing<'a> {
    /// How long a step waits for the model's line. A call alone in its answer has it 0.1 s after its start; one of
    /// several has it once the whole answer is written.
    pub(crate) const DEADLINE: Duration = Duration::from_secs(5);

    /// The landing `open` waits on; none when `open` is empty or holds an item the model's line would not clear.
    pub(crate) fn of(open: &'a [Item]) -> Option<Landing<'a>> {
        let mut transcripts = open.iter().map(|item| match item {
            Item::Unread { landed, .. } => landed.as_deref(),
            Item::Ask { .. } | Item::Learned { .. } => None,
        });
        let transcript = transcripts.next()??;
        transcripts
            .all(|other| other == Some(transcript))
            .then_some(Landing { transcript })
    }

    /// The caller's open items as `look` names them, looked at again at each write to the transcript until they wait on
    /// no landing or `deadline` passes. The first look follows the subscription, so
    /// no line between the two is missed.
    pub(crate) fn wait(
        &self,
        deadline: Duration,
        look: impl Fn() -> Result<Vec<Item>, Refusal>,
    ) -> Result<Vec<Item>, Refusal> {
        let until = Instant::now() + deadline;
        let (inputs, heard) = mpsc::channel();
        let followed =
            Kernel::start(inputs)
                .map_err(|e| e.to_string())
                .and_then(|kernel| match kernel.follow(self.transcript) {
                    Ok(()) => Ok(kernel),
                    Err(e) => Err(e.to_string()),
                });
        let kernel = match followed {
            Ok(kernel) => kernel,
            Err(error) => {
                tracing::warn!(%error, "a step does not wait for the model's line");
                return look();
            }
        };
        let open = loop {
            let open = look()?;
            if Landing::of(&open).is_none() {
                break open;
            }
            match heard.recv_timeout(until.saturating_duration_since(Instant::now())) {
                // One look answers every write heard by now.
                Ok(_) => heard.try_iter().for_each(drop),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                    break open
                }
            }
        };
        drop(kernel);
        Ok(open)
    }
}
