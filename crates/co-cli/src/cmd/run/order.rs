//! `co run again` and `co run stop`: a manager has a GitHub workflow run started once more or ended.

use std::time::Duration;

use clap::Args;
use co_core::{
    Refusal,
    RunRef,
    daemon::{
        Daemon,
        ask,
    },
};
use co_github::Seen;
use co_messages::{
    messages::record::MessageId,
    msg::order::{
        OnRun,
        RunOrder,
        RunOrderRoute,
    },
};

/// How long the daemon may take: it reads the run, acts, and asks GitHub again for up to 15 seconds for what became
/// of it.
const ACTED: Duration = Duration::from_secs(60);

/// The run an order is about.
#[derive(Debug, Args)]
pub struct OrderArgs {
    /// https://github.com/<owner>/<repo>/actions/runs/<id>; with --re it may only repeat the message's own.
    pub run: Option<RunRef>,
    /// The message that asked for it, `M-…`: the run is the one it names.
    #[arg(long)]
    pub re: Option<MessageId>,
}

impl OrderArgs {
    /// Orders `does` of `daemon`, and says what GitHub showed.
    pub fn run(self, daemon: &dyn Daemon, does: OnRun) -> Result<String, Refusal> {
        let OrderArgs { run, re } = self;
        let order = RunOrder { does, run, re };
        let seen = ask::<RunOrderRoute>(daemon, &order, ACTED)?;
        Ok(match seen {
            Seen::Done { link, .. } => format!("done: {}\n", link.unwrap_or_default()),
            Seen::Runs { link, .. } => format!("runs: {link}\n"),
            Seen::Waits { why, .. } => format!("waits: {why}\n"),
            Seen::NotDone { why } => return Err(Refusal::new(format!("not done: {why}"))),
            Seen::Unknown { why, .. } => format!("not known yet: {why}\n"),
        })
    }
}
