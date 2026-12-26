//! `co docker`: who holds the virtual machine Docker runs in, and a member's own hold of it.

use std::{
    fmt,
    process::ExitCode,
    time::Duration,
};

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    Refusal,
    TaskId,
    daemon::{
        Daemon,
        ask,
    },
};
use co_docker::{
    AskExtend,
    AskHold,
    Because,
    DockerRules,
    DockerWords,
    DoneRoute,
    ExtendRoute,
    Given,
    Held,
    HoldRoute,
    Holder,
    LookRoute,
    Mount,
    Power,
    Stands,
};
use co_messages::queue::QueueCheck;
use jiff::{
    SignedDuration,
    Timestamp,
};

mod started;

use self::started::Started;
pub(crate) use self::started::Taker;
use super::msg::Print as _;
use crate::{
    Checked,
    Command,
    Context,
};

/// How long a look waits.
pub(crate) const LOOK: Duration = Duration::from_secs(30);

/// How long a hold waits: a stop on its way may take 13 minutes and the start after it 5.
const TURN: Duration = Duration::from_secs(20 * 60);

/// `co docker`: how the machine stands, or docker with its own words. Behind `run` and `create` stand the name and the
/// labels of the member and its task, where the words give no others; all else is docker's as it is typed.
#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct DockerArgs {
    #[command(subcommand)]
    act: Option<DockerAct>,
    /// Docker's own words, such as `run --rm postgres:18`.
    #[arg(
        trailing_var_arg = true,
        allow_hyphen_values = true,
        value_name = "DOCKER'S WORDS"
    )]
    words: Vec<String>,
}

/// What a member does with its hold.
#[derive(Debug, Subcommand)]
enum DockerAct {
    /// Hold the machine for a task: it starts when it is off, and this returns once Docker answers. When every hold has
    /// ended, the containers are stopped and the machine goes off, whether or not the session still runs.
    Hold(HoldArgs),
    /// Hold it longer, from now on.
    Extend(ExtendArgs),
    /// End your hold. Stop your containers first. Copy out their results, then remove the ones you made, each by its
    /// name: never a volume, never somebody else's container.
    Done(DoneArgs),
}

/// `co docker hold`.
#[derive(Debug, Args)]
struct HoldArgs {
    /// The task it is for.
    task: TaskId,
    /// What for, in one line.
    #[arg(long, value_parser = |text: &str| Because::try_from(text.to_owned()))]
    because: Because,
    /// For how long, such as `20m`; without it the longest time the settings allow.
    #[arg(long = "for")]
    span: Option<SignedDuration>,
}

/// `co docker extend`.
#[derive(Debug, Args)]
struct ExtendArgs {
    /// The task of your hold.
    task: TaskId,
    /// How long from now on; without it the longest time the settings allow.
    #[arg(long = "for")]
    span: Option<SignedDuration>,
}

/// `co docker done`.
#[derive(Debug, Args)]
struct DoneArgs {
    /// The task of your hold.
    task: TaskId,
}

/// A moment, as a member reads it.
struct Moment(Timestamp);

impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.strftime("%H:%M UTC"))
    }
}

/// A hold just given, with what its holder must know.
struct Taken {
    task: TaskId,
    held: Held,
    given: Given,
}

impl fmt::Display for Taken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Taken { task, held, given } = self;
        writeln!(
            f,
            "Docker answers; you hold its machine for {task} until {}.",
            Moment(held.until)
        )?;
        if held.stopped {
            writeln!(
                f,
                "It was on its way off: the containers that ran in it were stopped."
            )?;
        }
        if !held.running.is_empty() {
            writeln!(
                f,
                "These containers run already: {}.",
                held.running.join(", ")
            )?;
        }
        writeln!(f, "{}", Seen(&given.mounts))?;
        writeln!(
            f,
            "Longer: `co docker extend {task}`. Finished: `co docker done {task}`."
        )
    }
}

/// What the containers see of this computer.
struct Seen<'a>(&'a [Mount]);

impl fmt::Display for Seen<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            [] => write!(f, "Its containers see no folder of this computer."),
            mounts => write!(
                f,
                "Its containers see these folders of this computer, and any other path as an empty one: {}.",
                mounts
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

/// How the machine stands, printed.
struct Shown {
    stands: Stands,
    now: Timestamp,
}

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Shown { stands, now } = self;
        let power = match stands.power {
            Power::Unknown => "does not say whether it runs",
            Power::Off => "is off",
            Power::Starting => "starts",
            Power::On => "is on",
            Power::Stopping => "goes off",
        };
        write!(f, "Docker's machine {power}")?;
        match stands.on_since {
            Some(since) => writeln!(f, ", since {}.", Moment(since))?,
            None => writeln!(f, ".")?,
        }
        let Given {
            cores,
            memory_gib,
            mounts,
            ..
        } = &stands.given;
        writeln!(
            f,
            "It gets {cores} cores and {memory_gib} GiB. {}",
            Seen(mounts)
        )?;
        for hold in &stands.holds {
            match &hold.holder {
                Holder::Member { name, task } => write!(f, "- {name} for {task}")?,
                Holder::Owner => write!(f, "- the owner")?,
            }
            write!(f, ", until {}", Moment(hold.until))?;
            match &hold.because {
                Some(because) => writeln!(f, ": {}", because.as_str())?,
                None => writeln!(f)?,
            }
        }
        if !stands.holds.is_empty() {
            writeln!(
                f,
                "Work without a hold of its own is cut off when the last of these ends."
            )?;
        }
        if let Some(off) = stands.off_at {
            writeln!(f, "Nobody holds it: it goes off at {}.", Moment(off))?;
        }
        if let Some(old) = stands.kernel.as_ref().and_then(|kernel| kernel.old(*now)) {
            writeln!(f, "{old}")?;
        }
        Ok(())
    }
}

impl DockerArgs {
    fn answer(self, daemon: &dyn Daemon, now: Timestamp) -> Result<String, Refusal> {
        Ok(match self.act {
            None => {
                let stands = ask::<LookRoute>(daemon, &(), LOOK)?;
                Shown { stands, now }.to_string()
            }
            Some(DockerAct::Hold(HoldArgs {
                task,
                because,
                span,
            })) => {
                let asked = AskHold {
                    task: task.clone(),
                    because,
                    span,
                };
                // Asked first, so that its failure leaves nobody holding the machine.
                let given = ask::<LookRoute>(daemon, &(), LOOK)?.given;
                let held = ask::<HoldRoute>(daemon, &asked, TURN)?;
                Taken { task, held, given }.to_string()
            }
            Some(DockerAct::Extend(ExtendArgs { task, span })) => {
                let until = ask::<ExtendRoute>(daemon, &AskExtend { task, span }, TURN)?;
                format!("Your hold ends at {}.\n", Moment(until))
            }
            Some(DockerAct::Done(DoneArgs { task })) => {
                match ask::<DoneRoute>(daemon, &task, TURN)? {
                    true => format!("Your hold for {task} has ended.\n"),
                    false => format!("You hold nothing for {task}.\n"),
                }
            }
        })
    }
}

impl Command for DockerArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        if !self.words.is_empty() {
            let started = Started {
                words: DockerWords(self.words),
                company: &ctx.company,
            };
            return Err(started.go());
        }
        if DockerRules::of(ctx.company.build())?.is_none() {
            return Err(Refusal::new(
                "no `docker.toml` describes a machine, so co neither starts nor stops one",
            ));
        }
        let text = self.answer(ctx.company.daemon()?, ctx.company.now())?;
        ctx.out.print(text)?;
        Ok(ExitCode::SUCCESS)
    }
}
