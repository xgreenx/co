//! `cut`: the staff-cut judge over sessions' usage stops.

use std::{
    io::Write,
    process::ExitCode,
    time::SystemTime,
};

use clap::Subcommand;
use co_core::{
    Home,
    Refusal,
    company::OWNER,
};
use co_messages::queue::QueueCheck;
use co_session::{
    conversation::Reads,
    cuts::Verdict,
};
use co_store::{
    roster::{
        Directory,
        DirectoryError,
        Roster,
        RosterError,
        Session,
    },
    store::ReadStore,
};
use thiserror::Error;

use crate::{
    Checked,
    Command,
    Company,
    Context,
    NO,
    cmd::{
        msg::{
            Print,
            ring::Machine,
        },
        run::stopped::Stopped,
    },
};

/// `cut`: the staff-cut judge over sessions' usage stops.
#[derive(Debug, Subcommand)]
pub enum LimitsArgs {
    /// Whether this session's turn was cut with the staff's (exit 0: go on) or waits for the owner (exit 3).
    Cut,
}

impl Command for LimitsArgs {
    fn queue(&self) -> QueueCheck {
        match self {
            LimitsArgs::Cut => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, _: Checked<Self>) -> Result<ExitCode, Refusal> {
        match self {
            LimitsArgs::Cut => {
                let verdict = Cut::of(&ctx.company, ctx.company.reader()?)?;
                let out: &mut dyn Write = ctx.out;
                out.print(format_args!("{}\n", verdict.line))?;
                Ok(if verdict.on {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(NO)
                })
            }
        }
    }
}

/// Why the staff's cuts cannot be told.
#[derive(Debug, Error)]
enum Unread {
    /// The staff log.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The tasks or the staff log.
    #[error(transparent)]
    Directory(#[from] DirectoryError),
    /// The members' conversations, by the ringer's `ring.json` or the session records, or this member's rows.
    #[error(transparent)]
    Refused(#[from] Refusal),
}

/// What `co cut` tells the session that runs it.
struct Cut<'a> {
    store: &'a ReadStore,
    home: Home,
    session: &'a Session,
    company: &'a Company<'a>,
}

impl Cut<'_> {
    /// The verdict on the session running the command, read from `store`. What does not read says wait: the
    /// owner lifts a wait, while a member that went on past a stop of its own would act against it.
    fn of(company: &Company<'_>, store: &ReadStore) -> Result<Verdict, Refusal> {
        let cut = Cut {
            store,
            home: company.records_home()?,
            session: company.session()?,
            company,
        };
        Ok(cut.verdict().unwrap_or_else(Verdict::untold))
    }

    /// The owner's hold first, where it stops every turn or each row of this member; then, once this member's newest marker
    /// has settled, the cuts' verdict on it. After each wait the hold and the markers are read anew: a hold or a marker
    /// written during it counts as an earlier one does.
    fn verdict(&self) -> Result<Verdict, Unread> {
        let reads = Reads::default();
        loop {
            let roster = Roster::of(self.store)?;
            if let Some(hold) = roster.full_hold() {
                return Ok(Self::wait(hold.to_string()));
            }
            let directory = Directory::load(self.store)?;
            let Some(me) = directory.member(self.session) else {
                return Ok(Self::wait(format!(
                    "cannot tell: this session is no member; wait for {OWNER}"
                )));
            };
            let stopped = Stopped::of(self.store, directory.label(me))?;
            if let Some(stopped) = stopped.filter(Stopped::holds_each_row) {
                return Ok(Self::wait(stopped.hold().to_string()));
            }
            let staff = Machine::staff(&self.home, &directory, &roster)?;
            let cuts = staff.at(self.now(), &reads);
            let left = cuts.settles(me);
            if left.is_zero() {
                return Ok(cuts.judge(me, |member| directory.label(member).to_owned()));
            }
            // The other members' markers of the same cut are written within the settle time of this one, and no event
            // says the last of them came: so a wait to the settle deadline.
            self.company.clock().sleep(left);
        }
    }

    /// Now, by the company's clock.
    fn now(&self) -> SystemTime {
        SystemTime::from(self.company.now())
    }

    /// A verdict to wait, reading `line`.
    fn wait(line: String) -> Verdict {
        Verdict { on: false, line }
    }
}
