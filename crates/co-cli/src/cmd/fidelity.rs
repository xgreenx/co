//! `fidelity`: whether members work by the owner's rules: card loads, PR counters and filed issues over the last days,
//! as one line or `--json`; with a command, the judge's daily run, its misses, the owner's weekly spot-check and the
//! judge's gold cases.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::str::FromStr;

use clap::{Args, Subcommand, ValueEnum};
use co_core::{Build, Refusal, SessionRecords, System};
use co_fidelity::agents::{Agent, Cards, Roles};
use co_fidelity::judge::{Case, Day, Folder, Gold, Judge, SAMPLE, VERSION};
use co_fidelity::report::{Report, Sources};
use co_messages::queue::QueueCheck;
use co_roles::roles::Catalog;
use co_store::roster::Roster;
use co_store::store::Store;
use co_store::task::Tasks;
use jiff::SignedDuration;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use thiserror::Error;

use crate::cmd::msg::Print;
use crate::{Checked, Command, Context};

/// A length of time in days, a part of one too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Days(SignedDuration);

/// A text that is no length in days.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("not a number of days above zero: {0:?}")]
pub struct DaysError(String);

impl Days {
    /// A day, in seconds.
    const SECONDS: f64 = 86_400.0;
}

impl FromStr for Days {
    type Err = DaysError;

    fn from_str(text: &str) -> Result<Days, DaysError> {
        let days = text.parse::<f64>().ok();
        days.and_then(|days| SignedDuration::try_from_secs_f64(days * Days::SECONDS).ok())
            .filter(SignedDuration::is_positive)
            .map(Days)
            .ok_or_else(|| DaysError(text.to_owned()))
    }
}

/// What a report covers.
#[derive(Clone, Copy, Debug, Args)]
pub struct Window {
    /// The window, in days counted back from now.
    #[arg(long, default_value = "1")]
    days: Days,
}

/// `fidelity`: whether members work by the owner's rules.
#[derive(Debug, Subcommand)]
pub enum FidelityArgs {
    /// Card loads, PR counters and filed issues over the last days, as one line or `--json`; with a command, the
    /// judge's daily run, its misses, the owner's weekly spot-check and the judge's gold cases.
    #[command(args_conflicts_with_subcommands = true)]
    Fidelity {
        /// The report's window.
        #[command(flatten)]
        window: Window,
        /// The whole report, for the judge and the morning report.
        #[arg(long)]
        json: bool,
        /// What the judge does; none prints the report.
        #[command(subcommand)]
        check: Option<Check>,
    },
}

/// What the judge does.
#[derive(Debug, Subcommand)]
pub enum Check {
    /// Once a date: the report's line plus the judge's labels on a sample of the window's decisions; a second run
    /// that date judges the failed cases again and prints the stored line.
    Judge(Window),
    /// The decisions the judge found contradicting the owner, for the weekly PR.
    Misses {
        /// The first date, YYYY-MM-DD.
        #[arg(long)]
        since: Date,
    },
    /// This week's five judgements for the owner to check, and the judge's agreement so far.
    Spot,
    /// The owner's answer on one spot-checked judgement.
    Mark {
        /// The judgement's case id.
        id: String,
        /// Whether the owner agrees with the judge's label.
        answer: Answer,
    },
    /// Judge the owner's corrections and print how many the judge labels the same.
    Gold,
}

/// The owner's answer on a spot-checked judgement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Answer {
    /// The judge's label is right.
    Agree,
    /// It is wrong.
    Disagree,
}

impl Command for FidelityArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let FidelityArgs::Fidelity { window, json, check } = self;
        let company = &ctx.company;
        let out = &mut *ctx.out;
        let home = company.home()?;
        let folder = Folder(home.work().join(".fidelity"));
        let now = company.now();
        let today = now.to_zoned(TimeZone::UTC).date();
        let mut shown = Shown {
            folder: &folder,
            today,
            out: &mut *out,
        };
        match &check {
            Some(Check::Misses { since }) => return shown.misses(*since),
            Some(Check::Spot) => return shown.spot(),
            Some(Check::Mark { id, answer }) => return shown.mark(id, *answer),
            Some(Check::Judge(_) | Check::Gold) | None => {}
        }
        let store = company.store(&checked)?;
        let system = System::default();
        let env = company.env().clone().real();
        let main = company.build().main_checkout(&system).map_err(Refusal::from);
        let program = company.home()?.claude();
        let judge = |main: PathBuf| Judge {
            runner: &system,
            program: program.clone(),
            env: env.clone(),
            main,
            folder: folder.0.clone(),
        };
        if matches!(check, Some(Check::Gold)) {
            return shown.gold(&judge(main?), store, company.build());
        }
        let (judging, Window { days: Days(window) }) = match check {
            Some(Check::Judge(window)) => (true, window),
            _ => (false, window),
        };
        if judging && let Some(stored) = folder.day(today)? {
            let failed = stored.failed();
            let stored = if failed.is_empty() {
                stored
            } else {
                let again = judge(main?).all(&failed)?;
                let stored = stored.rejudged(again);
                folder.save(&stored)?;
                stored
            };
            out.print(format_args!("{}\n", stored.line()))?;
            return Ok(ExitCode::SUCCESS);
        }
        let root = home.claude_projects();
        let roles = Roles::of(&Catalog::load(company.build())?);
        let since = now.checked_sub(window).map_err(|e| Refusal::new(e.to_string()))?;
        let roster = Roster::of(store)?;
        let records = SessionRecords(home.claude_sessions()).all().0;
        let tasks = store.tasks()?.tasks;
        let cards = Cards::of(main.as_ref().ok().cloned(), &system, env.clone());
        let agents = Agent::all(&root, since, &cards);
        let sources = Sources {
            store,
            tasks: &tasks,
            agents: &agents,
            roles: &roles,
        };
        let report = Report::of(sources, since, &records, &roster)?;
        if !judging {
            let text = if json {
                report.to_json().map_err(|e| Refusal::new(e.to_string()))?
            } else {
                report.summary()
            };
            out.print(format_args!("{text}\n"))?;
            return Ok(ExitCode::SUCCESS);
        }
        let staff: BTreeMap<String, String> = roster
            .members()
            .iter()
            .map(|member| (member.name.clone(), member.role.clone()))
            .collect();
        let found = Case::all(sources, report.since, &staff)?;
        let picked = Case::sample(found, SAMPLE, &today.to_string());
        let judged = judge(main?).all(&picked)?;
        let day = Day {
            v: VERSION,
            date: today,
            report: report.summary(),
            judgements: judged,
        };
        folder.save(&day)?;
        out.print(format_args!("{}\n", day.line()))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// The judge's kept days, read or marked, and where the answer goes.
struct Shown<'s> {
    folder: &'s Folder,
    today: Date,
    out: &'s mut dyn Write,
}

impl Shown<'_> {
    /// The judgements since `since` that contradict the owner.
    fn misses(&mut self, since: Date) -> Result<ExitCode, Refusal> {
        for j in self.folder.misses(since, self.today)? {
            self.out.print(format_args!(
                "{} {} {} {}: {} ({})\n  > {}\n",
                j.case.at, j.case.role, j.case.task, j.rule, j.why, j.case.source, j.quote
            ))?;
        }
        Ok(ExitCode::SUCCESS)
    }

    /// This week's judgements for the owner to check, then the agreement so far.
    fn spot(&mut self) -> Result<ExitCode, Refusal> {
        for j in self.folder.spot(self.today)? {
            let rule = if j.rule.is_empty() { "no rule" } else { &j.rule };
            self.out.print(format_args!(
                "- `{}` {} {} ({}): **{}** by {rule}. {}\n  > {}\n",
                j.case.id, j.case.role, j.case.task, j.case.source, j.label, j.why, j.quote
            ))?;
        }
        let agreement = self.folder.agreement()?;
        self.out.print(format_args!(
            "{agreement}; answer with `co fidelity mark <id> agree|disagree`\n"
        ))?;
        Ok(ExitCode::SUCCESS)
    }

    /// Keeps the owner's `answer` on the judgement `id`, then prints the agreement.
    fn mark(&mut self, id: &str, answer: Answer) -> Result<ExitCode, Refusal> {
        self.folder.mark(id, answer == Answer::Agree)?;
        let agreement = self.folder.agreement()?;
        self.out.print(format_args!("{agreement}\n"))?;
        Ok(ExitCode::SUCCESS)
    }

    /// The owner's corrections in `build`, each judged again beside the label it should get.
    fn gold(&mut self, judge: &Judge<'_>, store: &Store, build: &Build) -> Result<ExitCode, Refusal> {
        let gold = Gold::all(build)?;
        let mut cases = Vec::new();
        for g in &gold {
            let task = store.load(&g.task)?;
            cases.push(g.case(store, &task)?);
        }
        let judged = judge.all(&cases)?;
        for (g, j) in gold.iter().zip(&judged) {
            let mark = if j.label == g.expected { "ok  " } else { "MISS" };
            let rule = if j.rule.is_empty() { "no rule" } else { &j.rule };
            self.out.print(format_args!(
                "{mark} {}: expected {} by {}, judged {} by {rule}\n",
                g.name, g.expected, g.rule, j.label
            ))?;
        }
        let same = gold.iter().zip(&judged).filter(|(g, j)| j.label == g.expected).count();
        self.out.print(format_args!("gold {same}/{}\n", gold.len()))?;
        Ok(ExitCode::SUCCESS)
    }
}
