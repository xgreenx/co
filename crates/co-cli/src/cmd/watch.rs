//! `next`, what waits on the caller, `costs`, what co itself costs, `github`, what the daemon asked of GitHub, and
//! `webhook`, the server for GitHub's webhook deliveries.

use clap::Subcommand;
use co_command::ghapp::AppConfig;
use co_core::{
    Refusal,
    Routing,
    daemon,
    daemon::{
        HeldMemory,
        MemoryRoute,
        StoreId,
    },
};
use co_ledger::{
    decisions::Ledger,
    gripes::Minutes,
};
use co_messages::queue::QueueCheck;
use co_review::{
    answers::CountsLints as _,
    helped::HelpDays,
    joined::Joined,
    keptanswers::CountsKept as _,
};
use co_store::{
    raised::TaskQuestions,
    task::Tasks as _,
};
use co_sys::Bytes;
use co_watch::{
    checkcounts::CheckLog,
    conflicts::ConflictsTold,
    costs::{
        Stretches,
        Table,
    },
    duty::Records,
    githubcalls::{
        CallLog,
        Report,
    },
    hook::{
        Deadlines,
        Listener,
        Secret,
    },
    next::{
        Next,
        NextRoute,
        Reads,
    },
    placeline::Waited,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use std::{
    fmt,
    io::Write,
    process::ExitCode,
    time::Duration,
};

use crate::{
    Checked,
    Command,
    Company,
    Context,
    cmd::{
        msg::{
            ANSWER,
            Print,
        },
        update::Job,
    },
};

/// The file the owner writes the App's webhook secret to, in the watcher's folder: mode 600, 64 hex characters.
const WEBHOOK_SECRET: &str = "github-webhook-secret";

/// How far back `costs` counts what was joined, who helped and what was checked.
const JOINED: SignedDuration = SignedDuration::from_hours(7 * 24);

/// `next`, `costs`, `github` and `webhook`.
#[derive(Debug, Subcommand)]
pub enum WatchArgs {
    /// What waits on you: your moves on open tasks, the asks you owe an answer, and the PRs of your moves whose CI
    /// failed at their head.
    Next,
    /// What co itself costs: its daemon by part and its commands by name, in the last full eight minutes, the dearest
    /// first, and what costs clearly more than in each of the three versions before. Then what joining pull requests
    /// spared in the last seven days, a line for each repository: every piece that went into a request after its link
    /// counts as one that would have had the same reviews and one run of ci in a request of its own. Then for each of these
    /// days how many requests somebody else than their author helped with (`co pr helped`) or put a change into, and how
    /// long the finished branches waited that got a place or went into another request. Then how the checks of `co check` ended, and their places. Last, what the daemon holds in
    /// memory now: its whole footprint, the file diffs it keeps for the open requests, and the bytes no table counts yet.
    Costs,
    /// What the co daemon asked of GitHub in the last hour: each login's calls by the part that made them and by route,
    /// beside what GitHub says is used of its limits.
    #[command(name = "github")]
    GitHub {
        /// the last 24 hours, with the calls of each hour
        #[arg(long)]
        day: bool,
    },
    /// Listen on the port of 127.0.0.1 that `port` of app.toml names, 18795 without it, behind a tunnel at /github, for the GitHub App's webhook deliveries, and
    /// hand each signed one to the co daemon.
    Webhook,
}

impl Command for WatchArgs {
    fn queue(&self) -> QueueCheck {
        match self {
            // Reads, and a server launchd starts, which waits on no one's queue.
            WatchArgs::Next
            | WatchArgs::Costs
            | WatchArgs::GitHub { .. }
            | WatchArgs::Webhook => QueueCheck::Read,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        match self {
            WatchArgs::Next => ctx.company.print_next(&mut *ctx.out),
            WatchArgs::Costs => ctx.company.costs(&mut *ctx.out),
            WatchArgs::GitHub { day } => ctx.company.print_github(day, &mut *ctx.out),
            WatchArgs::Webhook => ctx.company.webhook(),
        }
    }
}

impl Company<'_> {
    /// Reads the secret, binds the port and serves until accepting fails. It runs as a launchd agent, which restarts
    /// it.
    fn webhook(&self) -> Result<ExitCode, Refusal> {
        Job::Webhook.begin(self.build());
        let secret = Secret::read(&self.records_home()?.watcher().join(WEBHOOK_SECRET))
            .map_err(|e| Refusal::new(format!("co webhook: {e}")))?;
        let daemon = self.socket()?.clone();
        let port = AppConfig::port(self.build()).map_err(Refusal::of)?;
        let stopped = Listener::new(secret, daemon, Deadlines::default()).listen(port);
        Err(Refusal::new(format!(
            "co webhook: 127.0.0.1:{port}: {stopped}"
        )))
    }

    /// Prints the newest version's last full eight minutes, or its first while that goes on, what joining spared, what
    /// came of each lint's finds, and what the daemon holds in memory now, as the daemon counts it on demand.
    fn costs(&self, out: &mut dyn Write) -> Result<ExitCode, Refusal> {
        let home = self.records_home()?;
        let reader = self.reader()?;
        let id = StoreId::of(reader.root())?;
        let stretches = Stretches::of(&home, &id);
        let Some(stretch) = stretches.newest()? else {
            self.print_held(out)?;
            return Err(Refusal::new(
                "co costs: the daemon wrote no eight minutes down yet",
            ));
        };
        let compared = stretches.compared(&stretch.version)?;
        let table = Table { stretch, compared };
        out.print(table)?;
        let since = Timestamp::now() - JOINED;
        let tasks = reader.tasks()?;
        let joined = Joined::of(&tasks.tasks, since.into());
        if !joined.0.is_empty() {
            out.print(format_args!("\njoined in the last seven days\n{joined}"))?;
        }
        let waits =
            Waited::kept(home.state_dir(&id).join(Waited::FILE)).map_err(Refusal::of)?;
        let waits = waits
            .iter()
            .map(|one| (one.until, Minutes::from(one.time())));
        let helped = HelpDays::of(&tasks.tasks, waits, since.into());
        if !helped.0.is_empty() {
            out.print(format_args!(
                "\nhelped in the last seven days, by day in UTC\n{helped}"
            ))?;
        }
        let lints = reader.lint_counts(Timestamp::now())?;
        if !lints.0.is_empty() {
            out.print(format_args!(
                "\nwhat the lints found in the last thirty days\n{lints}"
            ))?;
        }
        let rules = self.kept_rules()?;
        let kept = reader.kept_counts(Timestamp::now(), &rules)?;
        if !kept.0.is_empty() {
            out.print(format_args!(
                "\nwhat the kept checks found in the last thirty days\n{kept}"
            ))?;
        }
        let checks = CheckLog::of(&Records::of(&home, &id));
        let checks = checks.sums(JOINED, Timestamp::now()).map_err(Refusal::of)?;
        if checks.asked > 0 {
            out.print(format_args!(
                "\nwhat `co check` was asked in the last seven days\n{checks}"
            ))?;
        }
        self.print_held(out)?;
        Ok(ExitCode::SUCCESS)
    }

    /// Prints what the daemon holds in memory now, and at once that it was not read where none answers.
    fn print_held(&self, out: &mut dyn Write) -> Result<(), Refusal> {
        let Ok(daemon) = self.socket() else {
            return Ok(());
        };
        let daemon = daemon.clone().restarting_within(Duration::ZERO);
        match daemon::ask::<MemoryRoute>(&daemon, &(), ANSWER) {
            Ok(memory) => out.print(format_args!(
                "\nwhat the daemon holds now\n{}",
                HeldMemoryLines(&memory)
            ))?,
            Err(error) => out.print(format_args!(
                "\nwhat the daemon holds now: not read: {error}\n"
            ))?,
        }
        Ok(())
    }

    /// Prints what the daemon of this store wrote down of its calls.
    fn print_github(&self, day: bool, out: &mut dyn Write) -> Result<ExitCode, Refusal> {
        let id = StoreId::of(self.reader()?.root())?;
        let log = CallLog::of(&Records::of(&self.records_home()?, &id));
        let report = Report::of(&log, day, Timestamp::now()).map_err(|error| {
            Refusal::new(format!(
                "co github: the daemon's calls do not read: {error}"
            ))
        })?;
        out.print(report)?;
        Ok(ExitCode::SUCCESS)
    }

    /// Prints the owner's hold while one stands, then what waits on the caller.
    fn print_next(&self, out: &mut dyn Write) -> Result<ExitCode, Refusal> {
        let next = self.next()?;
        if let Some(hold) = &next.hold {
            out.print(format_args!("{hold}\n"))?;
        }
        out.print(next)?;
        Ok(ExitCode::SUCCESS)
    }

    /// What waits on the caller: folded here with no carry on a `CO_STORE` folder, whose PRs GitHub does not hold, else
    /// the daemon's.
    fn next(&self) -> Result<Next, Refusal> {
        let refused = |error: String| Refusal::new(format!("co next: {error}"));
        if self.copy_folder().is_none() {
            return daemon::ask::<NextRoute>(self.daemon()?, &(), ANSWER)
                .map_err(|error| refused(error.to_string()));
        }
        let ledger =
            Ledger::of(&**self.reader()?).map_err(|error| refused(error.to_string()))?;
        let routing =
            Routing::load(self.build()).map_err(|error| refused(error.to_string()))?;
        let limits = self
            .build()
            .limits_by(&routing)
            .map_err(|error| refused(error.to_string()))?;
        let reads = Reads {
            ledger: Some(&ledger),
            store: self.reader()?,
            staff: None,
            limits: &limits,
            build: self.build(),
            asks_word: routing.asks_word,
            told: None,
            conflicts: Some(&ConflictsTold::default()),
            movers: None,
            holds: &|_| Ok(Vec::new()),
            questions: &|_| Ok(TaskQuestions::default()),
        };
        Next::of(&self.session()?.id, &reads, self.queue()?)
            .map_err(|error| refused(error.to_string()))
    }
}

/// What the daemon holds as `co costs` prints it: the whole footprint, a line for each counted table (its kind, how
/// many entries and how many of an open or not-yet-told request, the bytes it holds and its largest single entry), and
/// the bytes no table names yet.
pub struct HeldMemoryLines<'h>(
    /// What it holds.
    pub &'h HeldMemory,
);

impl fmt::Display for HeldMemoryLines<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(footprint) = self.0.footprint {
            writeln!(f, "footprint {}", Bytes(footprint))?;
        }
        if self.0.tables.is_empty() {
            writeln!(f, "- no table holds anything yet")?;
        }
        for table in &self.0.tables {
            let entries = if table.entries == 1 {
                "entry"
            } else {
                "entries"
            };
            write!(f, "- {}: {} {entries}", table.kind, table.entries)?;
            if let Some(open) = table.open {
                write!(f, ", {open} open or not told yet")?;
            }
            write!(f, ", {}", Bytes(table.bytes as u64))?;
            if let Some(largest) = table.largest {
                write!(f, ", the largest {}", Bytes(largest as u64))?;
            }
            writeln!(f)?;
        }
        if let Some(unnamed) = self.0.unnamed() {
            writeln!(f, "- not counted yet: {}", Bytes(unnamed))?;
        }
        Ok(())
    }
}
