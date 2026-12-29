//! `co callers traces`: every way between what a change changes and the entry points.

use std::io::{
    self,
    Write,
};

use clap::Args;
use co_callers::{
    Count,
    Step,
    TraceShelf,
    Traces,
    Way,
};
use co_core::{
    Refusal,
    Sha,
    ShortSha as _,
    System,
};

use super::{
    By,
    Named,
    followed::{
        Answered,
        Change,
        Needs,
    },
};
use crate::Context;

/// How many traces `--all` prints in one run: a name of a large project can have millions.
const ALL: usize = 10_000;
/// How many bytes they may be: one trace there can have a hundred steps.
const BYTES: usize = 16 << 20;

/// How many ways to one name a push tells, and how many bytes in all.
const BRIEF: usize = 3;
const BRIEF_BYTES: usize = 8 * 1024;

/// `co callers traces [<head or link>] [--since <base>] [--name <name>] [--all]`
#[derive(Debug, Args)]
pub struct TracesArgs {
    /// The change's last commit, or the link of a pull request, which is read in any folder: by the traces that the daemon
    /// kept of it last, where there are some.
    #[arg(default_value = "HEAD")]
    of: Change,
    /// The commit it starts from, in place of where it left origin's main, or the base of the request.
    #[arg(long)]
    since: Option<String>,
    /// Tell this changed name alone, once for each of several.
    #[arg(long, value_name = "NAME")]
    name: Vec<String>,
    /// Print every trace, up to 10,000 or 16 MiB in all, and how many are left out.
    #[arg(long)]
    all: bool,
    /// How many traces of a name are printed without `--all`.
    #[arg(long, default_value_t = 10)]
    most: usize,
}

impl TracesArgs {
    /// `traces` of a change since `since` for whoever pushed it: the shortest of each name, and how to print the rest.
    pub(crate) fn brief(traces: &Traces, since: &Sha) -> Result<String, Refusal> {
        let all = TracesArgs {
            of: Change::Commit(traces.head.to_string()),
            since: Some(since.to_string()),
            name: Vec::new(),
            all: false,
            most: BRIEF,
        };
        let mut text = Vec::new();
        all.write(traces, false, &mut text)
            .map_err(|error| Refusal::new(format!("co callers: {error}")))?;
        let mut text = String::from_utf8_lossy(&text).into_owned();
        if text.len() > BRIEF_BYTES {
            let end = text.floor_char_boundary(BRIEF_BYTES);
            let end = text[..end].rfind('\n').map_or(0, |end| end + 1);
            let left = text[end..].lines().count();
            text.truncate(end);
            text.push_str(&format!(
                "{left} more lines: `co callers traces {} --since {since}`\n",
                traces.head
            ));
        }
        Ok(text)
    }

    /// Writes them to the command's output, one by one.
    pub fn tell(&self, ctx: &mut Context<'_>) -> Result<(), Refusal> {
        let (traces, kept) = match self.kept(ctx)? {
            Some(kept) => (kept, true),
            None => (self.made(ctx)?, false),
        };
        Named {
            names: self.name.iter().map(String::as_str).collect(),
            of: &self.of,
            since: self.since.as_deref(),
        }
        .among(&traces.head, || {
            traces.changed().map(|(changed, _)| changed)
        })?;
        match self.write(&traces, kept, ctx.out) {
            // Whoever read them has read enough.
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
            written => {
                written.map_err(|error| Refusal::new(format!("co callers: {error}")))
            }
        }
    }

    /// Those that the daemon kept of the request last; none for a commit, nor from another start than the request's own.
    fn kept(&self, ctx: &Context<'_>) -> Result<Option<Traces>, Refusal> {
        match &self.of {
            Change::Request(pr) if self.since.is_none() => {
                Ok(TraceShelf::of(&ctx.company.state_dir()?, pr).newest()?)
            }
            Change::Request(_) | Change::Commit(_) => Ok(None),
        }
    }

    fn made(&self, ctx: &Context<'_>) -> Result<Traces, Refusal> {
        let followed = self.of.followed(self.since.as_deref(), ctx)?;
        let traces = followed.told(Needs::Calls, ctx, |shelf| {
            Ok(shelf.traces(&followed.asked(), &System::default())?)
        })?;
        match traces {
            Answered::Now(traces) => Ok(traces),
            Answered::Waits(waits) => {
                let again = format!("co callers traces {}", self.of);
                Err(followed.no_index(&waits, &again)?)
            }
        }
    }

    fn write(&self, traces: &Traces, kept: bool, out: &mut dyn Write) -> io::Result<()> {
        let since = self.since.as_ref().map(|since| format!(" --since {since}"));
        let since = since.unwrap_or_default();
        if kept {
            writeln!(
                out,
                "The traces of its commit {}, the last one that has them.",
                traces.head.short_sha()
            )?;
        }
        let (mut told, mut left, mut bytes) = (false, ALL, BYTES);
        for (changed, at) in traces.changed() {
            if !(self.name.is_empty() || self.name.iter().any(|name| name == changed)) {
                continue;
            }
            told = true;
            let count = traces.count((changed, at));
            let few = matches!(count, Count::All(count) if count <= self.most);
            match count {
                Count::All(0) => {
                    writeln!(out, "{changed}, {at}: no entry point known")?;
                }
                Count::All(1) => writeln!(out, "{changed}, {at}: 1 trace")?,
                count => writeln!(out, "{changed}, {at}: {count} traces")?,
            }
            // Once the bound is reached, each further name shows its shortest ones.
            if few || self.all && left > 0 && bytes > 0 {
                let mut printed = 0;
                let mut each = traces.each((changed, at));
                let mut whole = false;
                while few || printed < left && bytes > 0 {
                    let Some(way) = each.next() else {
                        whole = true;
                        break;
                    };
                    let line = OneLine(&way, changed).to_string();
                    writeln!(out, "  {line}")?;
                    bytes = bytes.saturating_sub(line.len());
                    printed += 1;
                }
                left = left.saturating_sub(printed);
                match count.without(printed) {
                    _ if whole => {}
                    Count::All(0) => {}
                    Count::MoreThan(0) => writeln!(
                        out,
                        "  others may be left out: one run prints {ALL} or 16 MiB at the most"
                    )?,
                    rest => writeln!(
                        out,
                        "  {rest} left out: one run prints {ALL} or 16 MiB at the most"
                    )?,
                }
                continue;
            }
            let shortest = traces.shortest((changed, at));
            let shown = shortest.len().min(self.most);
            writeln!(
                out,
                "  the shortest from {shown} of {} entry points:",
                shortest.len()
            )?;
            for way in shortest.iter().take(self.most) {
                writeln!(out, "  {}", OneLine(way, changed))?;
            }
            writeln!(
                out,
                "  every one: `co callers traces {}{since} --name '{changed}' --all`",
                self.of
            )?;
        }
        if !told {
            writeln!(
                out,
                "It changes no such function and no such constant outside tests."
            )?;
        }
        for circle in traces.loops() {
            let more = match circle.len().saturating_sub(self.most) {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            let names: Vec<&str> = circle.into_iter().take(self.most).collect();
            writeln!(
                out,
                "In a circle, each once on a trace: {}{more}.",
                names.join(", ")
            )?;
        }
        let by = By {
            index: &traces.index,
            source: traces.source,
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
        write!(f, "{} `{}`: ", way.entry.kind, way.entry.name)?;
        for Step {
            name, at, unsure, ..
        } in way.through.iter().rev()
        {
            write!(
                f,
                "{name}, {at}{} > ",
                if *unsure { ", unsure" } else { "" }
            )?;
        }
        f.write_str(changed)
    }
}
