//! `cut`: the staff-cut judge over sessions' usage stops.

use std::io::Write;
use std::process::ExitCode;
use std::thread;
use std::time::SystemTime;

use clap::Subcommand;
use co_core::company::OWNER;
use co_core::{Home, Refusal};
use co_messages::queue::QueueCheck;
use co_session::conversation::Reads;
use co_session::cuts::{self, Verdict};
use co_store::roster::{Directory, DirectoryError, Roster, RosterError, Session};
use co_store::store::Store;
use co_watch::state::StateError;
use thiserror::Error;

use crate::cmd::msg::Print;
use crate::cmd::msg::ring::Machine;
use crate::{Checked, Command, Company, Context};

/// `cut`: the staff-cut judge over sessions' usage stops.
#[derive(Debug, Subcommand)]
pub enum LimitsArgs {
    /// Whether this session's turn was cut with the staff's (exit 0: go on) or waits for the owner (exit 1).
    Cut,
}

impl Command for LimitsArgs {
    fn queue(&self) -> QueueCheck {
        match self {
            LimitsArgs::Cut => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        match self {
            LimitsArgs::Cut => {
                let verdict = Cut::of(&ctx.company, ctx.company.store(&checked)?)?;
                let out: &mut dyn Write = ctx.out;
                out.print(format_args!("{}\n", verdict.line))?;
                Ok(if verdict.on {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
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
    /// The ringer's `ring.json`.
    #[error(transparent)]
    State(#[from] StateError),
}

/// What `co cut` tells the session that runs it.
struct Cut<'a> {
    store: &'a Store,
    home: Home,
    session: &'a Session,
    company: &'a Company<'a>,
}

impl Cut<'_> {
    /// Python's `_cut` for the session running the command, read from `store`. What does not read says wait: the
    /// owner lifts a wait, while a member that went on past a stop of its own would act against it.
    fn of(company: &Company<'_>, store: &Store) -> Result<Verdict, Refusal> {
        let cut = Cut {
            store,
            home: company.records_home()?,
            session: company.session()?,
            company,
        };
        Ok(cut
            .verdict()
            .unwrap_or_else(|why| Self::wait(format!("cannot tell: {why}; wait for {OWNER}"))))
    }

    /// The owner's hold first; then, once this member's newest marker has settled, the cuts' verdict on it.
    fn verdict(&self) -> Result<Verdict, Unread> {
        if let Some(hold) = Roster::of(self.store)?.hold {
            return Ok(Self::wait(hold.to_string()));
        }
        let directory = Directory::load(self.store)?;
        let Some(me) = directory.member(self.session) else {
            return Ok(Self::wait(format!(
                "cannot tell: this session is no member; wait for {OWNER}"
            )));
        };
        let reads = Reads::default();
        // The other members' markers of the same cut are written within the settle time of this one, and no event
        // says the last of them came: so one wait to the settle deadline, then the cuts read again, as Python's do.
        let left = self.staff(&directory)?.at(self.now(), &reads).settles(me);
        if !left.is_zero() {
            #[expect(clippy::disallowed_methods, reason = "no event says the last marker of a cut came")]
            thread::sleep(left);
        }
        let label = |member: &str| directory.label(member).to_owned();
        Ok(self.staff(&directory)?.at(self.now(), &reads).judge(me, label))
    }

    /// The cuts of `directory`'s staff, with the staff log's lifts as they stand now.
    fn staff(&self, directory: &Directory) -> Result<cuts::Staff, Unread> {
        Ok(Machine::staff(&self.home, directory, &Roster::of(self.store)?)?)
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
