//! `co msg wait`: ends when a message comes, one wait per session.

use super::{
    Mail,
    Print as _,
};
use crate::{
    NO,
    cmd::update::CURRENT,
};
use clap::Args;
use co_core::{
    HoldError,
    Home,
    Own,
    Pid,
    Refusal,
    daemon::{
        Daemon,
        Unanswered,
        ask,
    },
};
use co_messages::{
    envelope::{
        Arrived,
        MessageId,
        WaitAsk,
        WaitRoute,
    },
    queue::QueueCheck,
};
use co_staff::{
    doorbell::INBOX,
    wake::WAKE,
};
use co_sys::Process;
use jiff::SignedDuration;
use std::{
    env,
    os::unix::{
        fs::MetadataExt,
        process::CommandExt,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        self,
        ExitCode,
    },
    str::FromStr,
    time::Duration,
};
use thiserror::Error;

/// What a wait run by the watcher's wake answers: claude lives until its background commands end, so a wait would
/// keep the wake, and the app's session off its mail, for the rest of the wake's limit.
const WAKE_ENDS: &str = "This run is a wake: it ends once its inbox is answered, and the watcher wakes you for the next message.\n";

/// How long `co msg wait` waits, from `8h`, `30m` or `90s`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeout(Duration);

/// A text that is no time to wait.
#[derive(Debug, PartialEq, Eq, Error)]
#[error("{0:?}: a whole number of h, m or s, as in 8h")]
pub struct TimeoutError(String);

impl FromStr for Timeout {
    type Err = TimeoutError;

    fn from_str(text: &str) -> Result<Timeout, TimeoutError> {
        let refused = || TimeoutError(text.to_owned());
        let span: SignedDuration = text.parse().map_err(|_| refused())?;
        Duration::try_from(span).map(Timeout).map_err(|_| refused())
    }
}

/// How much longer than its poll one wait may take to answer. The daemon answers none when the poll ends, so only a
/// daemon that stopped answering runs this out.
const ANSWER_MARGIN: Duration = Duration::from_secs(10);

/// `co msg wait`.
#[derive(Debug, Args)]
pub struct Wait {
    /// For scripts: give up after this long, as in 8h, 30m, 90s; a member's wait takes none.
    #[arg(long)]
    pub timeout: Option<Timeout>,
    /// Stop this session's own message wait.
    #[arg(long)]
    pub stop: bool,
    /// Whether this run is a wake the watcher launched.
    #[arg(skip = std::env::var_os(WAKE).is_some())]
    pub wake: bool,
}

impl Wait {
    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let own = Wait::own(mail.home, mail.session.as_str());
        if self.stop {
            let stopped = own.stop().map_err(|e| {
                Refusal::new(format!("cannot stop your message wait: {e}"))
            })?;
            let line = match stopped {
                Some(pid) => format!("stopped your message wait (pid {})\n", pid.0),
                None => "no message wait of yours is running\n".to_owned(),
            };
            mail.out.print(line)?;
            return Ok(ExitCode::SUCCESS);
        }
        if self.wake {
            mail.out.print(WAKE_ENDS)?;
            return Ok(ExitCode::SUCCESS);
        }
        let held = match own.hold() {
            Ok(held) => held,
            Err(HoldError::Held(pid)) => {
                mail.out.print(format!(
                    "your message wait already runs (pid {}): keep it, or end it with co msg wait --stop\n",
                    pid.0
                ))?;
                return Ok(ExitCode::SUCCESS);
            }
            Err(HoldError::Io(e)) => {
                return Err(Refusal::new(format!(
                    "cannot record your message wait: {e}"
                )))
            }
        };
        let arrived = self.arrived(mail.daemon);
        if let Err(Unanswered::Refused(reason)) = &arrived
            && let Some(current) = Wait::rebuilt()
        {
            // The record names this pid, which the exec keeps, so `--stop` finds the wait the new binary runs. A
            // script's `--timeout` starts again there.
            let failed = process::Command::new(&current)
                .args(env::args_os().skip(1))
                .exec();
            drop(held);
            return Err(Refusal::new(format!(
                "{reason}; and {} did not start: {failed}",
                current.display()
            )));
        }
        drop(held);
        let (line, code) = match arrived? {
            Some(arrived) => {
                let ids = arrived
                    .ids
                    .iter()
                    .map(MessageId::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                (
                    format!(
                        "{} unread messages ({ids}): their text comes with your next tool call, or co msg inbox prints it\n",
                        arrived.ids.len()
                    ),
                    ExitCode::SUCCESS,
                )
            }
            None => (
                format!(
                    "no message within {:.0} s; run co msg wait again\n",
                    self.timeout.map_or(0.0, |timeout| timeout.0.as_secs_f64())
                ),
                ExitCode::from(NO),
            ),
        };
        mail.out.print(line)?;
        Ok(code)
    }
}

impl Wait {
    /// The messages that arrived, asked for one poll at a time; none once the polls asked cover `--timeout`. The
    /// daemon answers none only when a poll ends, so each empty poll counts as waited in full, and a wait with no
    /// timeout asks until a message comes. A poll answered past its deadline is an empty one: a poll changes nothing,
    /// and a daemon slowed by load answers the next. Polls ask as the wait's first until the daemon answers one, so
    /// what is unread when the wait starts ends it at once.
    fn arrived(&self, daemon: &dyn Daemon) -> Result<Option<Arrived>, Unanswered> {
        let mut left = self.timeout.map(|timeout| timeout.0);
        let mut first = true;
        loop {
            let poll = left.map_or(WaitRoute::POLL, |left| left.min(WaitRoute::POLL));
            match ask::<WaitRoute>(daemon, &WaitAsk { poll, first }, poll + ANSWER_MARGIN)
            {
                Ok(Some(arrived)) => return Ok(Some(arrived)),
                Ok(None) => first = false,
                Err(Unanswered::Late(after)) => {
                    tracing::warn!(
                        ?after,
                        "co_cli::cmd::msg::Wait::arrived: the daemon answered no poll in time; asking again"
                    );
                }
                Err(unanswered) => return Err(unanswered),
            }
            if let Some(left) = left.as_mut() {
                *left -= poll;
                if left.is_zero() {
                    return Ok(None);
                }
            }
        }
    }

    /// The binary `co update` last built, when it is not the one running: the update builds each tree into the folder
    /// of the binaries and turns `co-current` there to it, so a wait the daemon refuses as the build before it runs
    /// that one in its place. None while the link names this binary, or with no link beside it. The two are compared
    /// as files, so a running binary the update has since removed is not the current one.
    fn rebuilt() -> Option<PathBuf> {
        let running = Process(Pid::own().0).file()?;
        let current = running.parent()?.join(CURRENT).canonicalize().ok()?;
        let file =
            |path: &Path| path.metadata().ok().map(|meta| (meta.dev(), meta.ino()));
        (file(&running) != file(&current)).then_some(current)
    }

    /// The record under `home` of the message wait of `session`, which `--stop` finds.
    pub(crate) fn own(home: &Home, session: &str) -> Own {
        Own::new(home.cache(INBOX).join(format!("{session}.msg-wait.json")))
    }
}
