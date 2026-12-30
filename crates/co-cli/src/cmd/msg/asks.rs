//! `co msg hand`, `park` and `gate`: what a member does with an ask but answer it, and the switch of the gate that
//! holds its steps until then.

use super::{
    ANSWER,
    Mail,
    Print as _,
    send::{
        BodyFile,
        Sent,
    },
};
use clap::Args;
use co_core::{
    Refusal,
    Refuses,
    daemon::ask,
};
use co_messages::{
    envelope::MessageId,
    messages::record::Until,
    queue::{
        Gate,
        GateRoute,
        Gating,
        QueueCheck,
        Resolve,
        ResolveRoute,
        Resolved,
        Stop,
    },
};
use std::{
    fmt,
    process::ExitCode,
};

/// `co msg hand`.
#[derive(Debug, Args)]
pub struct Hand {
    /// The ask of yours, `M-…`.
    pub item: MessageId,
    /// The team lead or manager who takes it on, by name or session.
    pub to: String,
    /// Your words to that member; - reads standard input.
    #[arg(long)]
    pub body_file: BodyFile,
}

impl Hand {
    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let hand = Resolve::Hand {
            item: self.item,
            to: self.to.parse()?,
            text: self.body_file.read()?,
        };
        let sent = ask::<ResolveRoute>(mail.daemon, &hand, ANSWER)?
            .sent()
            .map_err(Unexpected::Parked)?;
        mail.out.print(Sent {
            address: &self.to,
            sent: &sent,
        })?;
        Ok(ExitCode::SUCCESS)
    }
}

/// `co msg park`.
#[derive(Debug, Args)]
pub struct Park {
    /// The ask of yours, `M-…`.
    pub item: MessageId,
    /// What returns it: a message's id whose answer it waits for, a pull request's link, a row with its task (`T-0001
    /// Menu`), a question (`Q-0001`, or `Q-0001 yes` for that answer), a release (`release:owner/name@tag`) or a run of
    /// the queue (`run 128`). A time is none.
    #[arg(long)]
    pub until: Until,
    /// Why it waits. The one who asked hears it.
    #[arg(long)]
    pub reason: String,
}

impl Park {
    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let park = Resolve::Park {
            item: self.item,
            until: self.until,
            reason: self.reason,
        };
        match ask::<ResolveRoute>(mail.daemon, &park, ANSWER)? {
            Resolved::Parked(until) => mail
                .out
                .print(format!("parked {} until {until}\n", self.item))?,
            Resolved::Sent(sent) | Resolved::Plain(sent) => {
                return Err(Unexpected::Sent(sent.id).into())
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// `co msg gate`.
#[derive(Debug, Args)]
pub struct GateSwitch {
    /// `on` or `off`.
    #[arg(value_enum)]
    pub gate: GateArg,
}

/// The ask gate's switch, as `co msg gate` reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum GateArg {
    /// Each new ask keeps its member's turn from ending until resolved.
    On,
    /// Asks keep no turn from ending.
    Off,
}

impl From<GateArg> for Gate {
    fn from(gate: GateArg) -> Gate {
        match gate {
            GateArg::On => Gate::On,
            GateArg::Off => Gate::Off,
        }
    }
}

impl GateSwitch {
    /// How it meets the caller's queue: a stop, so a gate that holds too much always turns off.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Stop(Stop::Gate)
    }

    /// Runs it, to the exit code it ends with.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let gating = ask::<GateRoute>(mail.daemon, &Gate::from(self.gate), ANSWER)?;
        mail.out.print(Switched {
            gate: self.gate,
            gating: &gating,
        })?;
        Ok(ExitCode::SUCCESS)
    }
}

/// The line `co msg gate` prints: the switch, its moment, and each member told of its older asks.
struct Switched<'a> {
    gate: GateArg,
    gating: &'a Gating,
}

impl fmt::Display for Switched<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.gate {
            GateArg::On => write!(f, "the ask gate stands from {}", self.gating.at)?,
            GateArg::Off => write!(f, "the ask gate is off from {}", self.gating.at)?,
        }
        for told in &self.gating.told {
            write!(f, "; told {} of {} older ask(s)", told.member, told.asks)?;
        }
        writeln!(f)
    }
}

/// A resolution the daemon answered with the other kind than asked: a daemon of another co.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Unexpected {
    /// A message, for a park.
    #[error("the daemon answered a park with message {0}: it runs another co")]
    Sent(MessageId),
    /// A park, for a message.
    #[error("the daemon answered a message with a park until {0}: it runs another co")]
    Parked(Until),
}

impl Refuses for Unexpected {}
