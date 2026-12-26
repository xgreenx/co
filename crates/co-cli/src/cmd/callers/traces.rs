//! `co callers traces`: every way between what a change changes and the entry points.

use std::io::{self, Write};

use clap::Args;
use co_callers::{Asked, Count, Step, TraceShelf, Traces, Way};
use co_core::{PullRequestRef, Refusal, ShortSha as _, System};

use super::{By, Here, name};
use crate::Context;

/// `co callers traces [<head or link>] [--since <base>] [--name <name>] [--all]`
#[derive(Debug, Args)]
pub struct TracesArgs {
    /// The change's last commit, or the link of a pull request whose traces the daemon kept.
    #[arg(default_value = "HEAD")]
    of: String,
    /// The commit it starts from, in place of where it left origin's main.
    #[arg(long)]
    since: Option<String>,
    /// Tell this changed name alone, once for each of several.
    #[arg(long, value_name = "NAME")]
    name: Vec<String>,
    /// Print every trace, however many there are.
    #[arg(long)]
    all: bool,
    /// How many traces of a name are printed without `--all`.
    #[arg(long, default_value_t = 10)]
    most: usize,
}

impl TracesArgs {
    /// Writes them to the command's output, one by one.
    pub fn tell(&self, ctx: &mut Context<'_>) -> Result<(), Refusal> {
        let traces = match self.of.parse::<PullRequestRef>() {
            Ok(pr) => TraceShelf::of(&ctx.company.state_dir()?, &pr)
                .newest()?
                .ok_or_else(|| Refusal::new(format!("co callers: no traces of {pr} are kept")))?,
            Err(_) => self.made(ctx)?,
        };
        match self.write(&traces, ctx.out) {
            // Whoever read them has read enough.
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
            written => written.map_err(|error| Refusal::new(format!("co callers: {error}"))),
        }
    }

    fn made(&self, ctx: &Context<'_>) -> Result<Traces, Refusal> {
        let here = Here::now()?;
        let (base, head) = here.ends(&self.of, self.since.as_deref())?;
        let asked = Asked {
            clone: &here.clone,
            base,
            head,
        };
        for shelf in here.shelves(ctx)? {
            if let Some(traces) = shelf.traces(&asked, &System::default())? {
                return Ok(traces);
            }
        }
        Err(Here::no_index(&asked.base))
    }

    fn write(&self, traces: &Traces, out: &mut dyn Write) -> io::Result<()> {
        let since = self.since.as_ref().map(|since| format!(" --since {since}"));
        let since = since.unwrap_or_default();
        if self.of.parse::<PullRequestRef>().is_ok() {
            writeln!(
                out,
                "The traces of its commit {}, the last one that has them.",
                traces.head.short_sha()
            )?;
        }
        let mut told: Vec<&str> = Vec::new();
        for (changed, at) in traces.changed() {
            if told.contains(&changed) || !(self.name.is_empty() || self.name.iter().any(|name| name == changed)) {
                continue;
            }
            told.push(changed);
            let count = traces.count(changed);
            let few = matches!(count, Count::All(count) if count <= self.most);
            match count {
                Count::All(0) => writeln!(out, "{changed}, {at}: no entry point known")?,
                Count::All(1) => writeln!(out, "{changed}, {at}: 1 trace")?,
                count => writeln!(out, "{changed}, {at}: {count} traces")?,
            }
            if self.all || few {
                for way in traces.each(changed) {
                    writeln!(out, "  {}", OneLine(&way, changed))?;
                }
                continue;
            }
            let shortest = traces.shortest(changed);
            let shown = shortest.len().min(self.most);
            writeln!(out, "  the shortest from {shown} of {} entry points:", shortest.len())?;
            for way in shortest.iter().take(self.most) {
                writeln!(out, "  {}", OneLine(way, changed))?;
            }
            writeln!(
                out,
                "  every one: `co callers traces {}{since} --name '{changed}' --all`",
                self.of
            )?;
        }
        if told.is_empty() {
            writeln!(out, "It changes no such function and no such constant outside tests.")?;
        }
        for circle in traces.loops() {
            let more = match circle.len().saturating_sub(self.most) {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            let names: Vec<&str> = circle.into_iter().take(self.most).collect();
            writeln!(out, "In a circle, each once on a trace: {}{more}.", names.join(", "))?;
        }
        let by = By {
            index: &traces.index,
            behind: traces.behind,
            gaps: &traces.gaps,
        };
        write!(out, "{by}")
    }
}

/// A trace from its entry point down to the changed name, on one line.
struct OneLine<'w>(&'w Way, &'w str);

impl std::fmt::Display for OneLine<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let OneLine(way, changed) = self;
        write!(f, "{} `{}`: ", name(way.entry.kind), way.entry.name)?;
        for Step { name, at, unsure, .. } in way.through.iter().rev() {
            write!(f, "{name}, {at}{} > ", if *unsure { ", unsure" } else { "" })?;
        }
        f.write_str(changed)
    }
}
