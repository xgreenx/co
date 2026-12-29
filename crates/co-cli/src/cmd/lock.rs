//! `lock`: the switch of the lock of macOS that members' commands start under, and the look for what it leaves open.

use std::{
    error::Error,
    fmt,
    path::PathBuf,
    process::ExitCode,
};

use clap::Args;
use co_command::lock::{
    Gap,
    Lock,
    LockFolder,
    writing::Writable,
};
use co_core::{
    Build,
    Refusal,
    System,
};
use co_messages::queue::QueueCheck;

use crate::{
    Checked,
    Command,
    Company,
    Context,
    NO,
    cmd::{
        hook::{
            closed::Walked,
            shelltoml::ShellToml,
        },
        msg::Print as _,
    },
};

/// `co lock on`, `co lock off` and `co lock check`.
#[derive(Debug, Args)]
pub struct LockArgs {
    /// What to do with the lock.
    #[arg(value_enum)]
    act: Act,
    /// With `check`: names each path in place of a count.
    #[arg(long)]
    paths: bool,
}

/// What is done with the lock.
#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum Act {
    /// Members' commands start under it from the next one on; what it leaves open is printed.
    On,
    /// Every command starts without it from the next one on.
    Off,
    /// Goes through everything in the closed places and counts what can be read, or written, under the lock all the same.
    Check,
}

impl LockArgs {
    fn refused(error: &dyn Error) -> Refusal {
        Refusal::new(format!("co lock: {error}"))
    }

    /// The lock of the main checkout's table; none where it has none.
    pub(crate) fn table(company: &Company<'_>) -> Result<Option<Lock>, Refusal> {
        let build = Build::at(company.main_checkout()?.join("build"));
        let shell = ShellToml::of(&build).map_err(|e| LockArgs::refused(&e))?;
        Ok(shell.lock)
    }
}

/// What a locked command can write of the places closed to writing.
struct Writing {
    found: Writable,
    /// Whether the paths are named, or only counted.
    named: bool,
}

impl Writing {
    /// The folders of the job files that launchd reads, beside the one of the home.
    const JOBS: [&'static str; 2] = ["/Library/LaunchAgents", "/Library/LaunchDaemons"];

    /// What `lock` leaves open to writing in the home of `folder`.
    fn of(lock: &Lock, folder: &LockFolder, named: bool) -> Result<Writing, Refusal> {
        let home = folder.home();
        let own = home.join("Library/LaunchAgents");
        let jobs: Vec<PathBuf> = [own]
            .into_iter()
            .chain(Writing::JOBS.map(PathBuf::from))
            .collect();
        let found = lock.writable(home, &jobs, &System::default());
        let found = found.map_err(|error| match named {
            true => LockArgs::refused(&error),
            false => Refusal::new(format!(
                "co lock: a place closed to writing did not read, `co lock check --paths` says which: {}",
                error.kind()
            )),
        })?;
        Ok(Writing { found, named })
    }

    fn is_empty(&self) -> bool {
        self.found.second.is_empty() && self.found.programs.is_empty()
    }

    /// What is printed of it, a line each.
    fn lines(&self) -> Vec<String> {
        let Writable {
            second,
            programs,
            unread,
        } = &self.found;
        let mut lines = Vec::new();
        if self.named {
            lines.extend(second.iter().map(|file| {
                format!("{}: has a name outside the kept places", file.display())
            }));
            lines.extend(programs.iter().map(|program| {
                format!(
                    "{}: launchd's job {} starts it or looks for a program there",
                    program.file.display(),
                    program.job
                )
            }));
        }
        lines.push(format!(
            "files closed to writing that have a name outside those places: {}",
            second.len()
        ));
        lines.push(format!(
            "programs of launchd's jobs, and folders they look for one in, that a locked command writes: {}",
            programs.len()
        ));
        if *unread > 0 {
            lines.push(format!(
                "job files that did not read, so nobody knows what they start: {unread}"
            ));
        }
        lines
    }
}

/// What the lock leaves open, as the one who asks may read it.
pub(crate) struct Gaps {
    found: Vec<Gap>,
    /// What the last walk found at any depth.
    walked: Walked,
    /// How many of these lie in the members' work folders.
    in_work: usize,
    /// Whether the places are named, or only counted.
    named: bool,
}

impl Gaps {
    /// What `lock` leaves open in the home of `folder`. Where nobody can tell who asks, the places are only counted.
    pub(crate) fn of(
        ctx: &Context<'_>,
        lock: Option<&Lock>,
        folder: &LockFolder,
    ) -> Result<Gaps, Refusal> {
        let named = ctx.company.is_lead_or_terminal().unwrap_or_else(|error| {
            tracing::warn!(%error, "co lock: nobody can tell who asks, so the places are counted");
            false
        });
        Gaps::told(ctx, lock, folder, named)
    }

    /// The same, with the places named where `named` says so.
    fn told(
        ctx: &Context<'_>,
        lock: Option<&Lock>,
        folder: &LockFolder,
        named: bool,
    ) -> Result<Gaps, Refusal> {
        // A lock is laid before a new company has its store, and then no walk has been.
        let state = ctx.company.state_dir().ok();
        let walked = lock
            .map(|lock| {
                Walked::of(lock, folder.home(), state.as_deref(), ctx.company.now())
            })
            .unwrap_or_default();
        let found = lock
            .map(|lock| lock.gaps(folder.home(), &walked.paths))
            .transpose();
        let work = ctx.company.home()?.work();
        let found = found.map_err(|error| match named {
            true => LockArgs::refused(&error),
            false => Refusal::new(format!(
                "co lock: a closed place did not read, `co lock check --paths` says which: {}",
                error.kind()
            )),
        })?;
        Ok(Gaps {
            found: found.unwrap_or_default(),
            in_work: {
                let paths = walked.paths.iter();
                paths.filter(|path| path.starts_with(&work)).count()
            },
            walked,
            named,
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    /// What is printed of them, a line each.
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut lines = match (self.named, self.found.len()) {
            (_, 0) => Vec::new(),
            (true, _) => self.found.iter().map(ToString::to_string).collect(),
            (false, count) => {
                let ways = Ways { count, new: false };
                vec![format!(
                    "{ways}: `co lock check --paths` names them to a team lead"
                )]
            }
        };
        if self.walked.unsought > 0 {
            lines.push(format!(
                "{} of the places at any depth: no walk of the last two hours looked for them, so nobody knows what \
                 reads there; the daemon walks each hour",
                self.walked.unsought
            ));
        }
        lines
    }
}

/// A count of ways into closed places.
pub(crate) struct Ways {
    pub(crate) count: usize,
    /// Whether nobody heard of them yet.
    pub(crate) new: bool,
}

impl fmt::Display for Ways {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let new = if self.new { "new " } else { "" };
        let ways = if self.count == 1 { "way" } else { "ways" };
        write!(f, "{} {new}{ways} into closed places", self.count)
    }
}

impl Command for LockArgs {
    /// The way back from a lock that stops good commands waits on no queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// A command under the lock can neither write the switch nor look into a closed place, so macOS refuses a member.
    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let folder =
            LockFolder::of(ctx.company.home()?).map_err(|e| LockArgs::refused(&e))?;
        let switch = |on| folder.switch(on).map_err(|e| LockArgs::refused(&e));
        match self.act {
            Act::On | Act::Off if self.paths => {
                return Err(Refusal::new("co lock: `--paths` goes with `check`"));
            }
            Act::Off => {
                switch(false)?;
                ctx.out
                    .print("the lock is off from the next command on\n")?;
                return Ok(ExitCode::SUCCESS);
            }
            Act::On => {
                switch(true)?;
                ctx.out.print("the lock holds from the next command on\n")?;
            }
            Act::Check if !ctx.company.is_lead_or_terminal()? => {
                return Err(Refusal::new(
                    "co lock check: a member's command can't look into a closed place: ask a team lead to run it",
                ));
            }
            Act::Check => {}
        }
        let table = LockArgs::table(&ctx.company)?;
        let gaps = match self.act {
            Act::Check => Gaps::told(ctx, table.as_ref(), &folder, self.paths)?,
            Act::On | Act::Off => Gaps::of(ctx, table.as_ref(), &folder)?,
        };
        for line in gaps.lines() {
            ctx.out.print(format_args!("{line}\n"))?;
        }
        if let (Act::Check, Some(began), found @ 1..) =
            (self.act, gaps.walked.began, gaps.walked.paths.len())
        {
            ctx.out.print(format_args!(
                "{found} closed at any depth, by the walk at {}; {} of them in members' work folders\n",
                began.strftime("%H:%M UTC"),
                gaps.in_work
            ))?;
        }
        if !matches!(self.act, Act::Check) {
            return Ok(ExitCode::SUCCESS);
        }
        let read = gaps.is_empty() && gaps.walked.unsought == 0;
        if read {
            ctx.out
                .print("nothing in the closed places reads under the lock\n")?;
        }
        let writing = table
            .map(|lock| Writing::of(&lock, &folder, self.paths))
            .transpose()?;
        for line in writing.iter().flat_map(Writing::lines) {
            ctx.out.print(format_args!("{line}\n"))?;
        }
        Ok(match read && writing.is_none_or(|found| found.is_empty()) {
            true => ExitCode::SUCCESS,
            false => ExitCode::from(NO),
        })
    }
}
