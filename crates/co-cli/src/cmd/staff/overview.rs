//! `co staff overview`: what goes on now, on one page: who works on what, the open requests, the holds, the caller's
//! promises, the next rows and the asks that wait on it.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    Beginning as _,
    HookRoom,
    OneLine as _,
    Refusal,
    daemon::{
        self,
        Route,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    Context,
    cmd::{
        msg::{
            ANSWER,
            Print as _,
        },
        staff::manager::Section,
    },
};

/// `staff.overview`: what goes on now, for the member that asks.
pub struct OverviewRoute;

impl Route for OverviewRoute {
    const NAME: &'static str = "staff.overview";
    type Ask = ();
    type Answer = Overview;
    const WRITES: bool = false;
}

/// `staff.requests`: how the open requests stand that the member who asks goes on with, by what the daemon keeps of them.
pub struct RequestsRoute;

impl Route for RequestsRoute {
    const NAME: &'static str = "staff.requests";
    type Ask = ();
    type Answer = Part;
    const WRITES: bool = false;
}

/// `co staff overview`.
#[derive(Debug, Args)]
pub struct OverviewArgs {}

/// What goes on now, in parts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overview {
    /// The parts, in the order they are read.
    pub parts: Vec<Part>,
}

/// A part of the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// Its heading and its entries, the first ones first.
    section: Section,
    /// What of `co` prints all of it, such as `order --all`; none where nothing does.
    all: Option<String>,
}

impl Part {
    /// The most characters of an entry: the command that prints all of them has the rest.
    const ENTRY: usize = 400;

    /// The part under `heading`, all of which `co <all>` prints; where its entries did not read, it says why.
    pub fn of(
        heading: &str,
        all: Option<&str>,
        entries: Result<Vec<String>, Refusal>,
    ) -> Part {
        let entries = entries.unwrap_or_else(|why| vec![format!("not read: {why}")]);
        let lines = entries
            .iter()
            .map(|entry| entry.one_line().first_words(Part::ENTRY))
            .collect();
        Part::whole(heading, all, lines)
    }

    /// [`Part::of`] whose `lines` stand as they are.
    pub fn whole(heading: &str, all: Option<&str>, lines: Vec<String>) -> Part {
        Part {
            section: Section {
                heading: format!("{heading}:"),
                lines,
            },
            all: all.map(str::to_owned),
        }
    }

    /// Whether it has no entry.
    pub(crate) fn is_empty(&self) -> bool {
        self.section.lines.is_empty()
    }

    /// The first entries that fit `room`, with the number of the others.
    pub(crate) fn within(&self, mut room: HookRoom, co: &str) -> String {
        if self.section.lines.is_empty() {
            return format!("{} none\n", self.section.heading);
        }
        let all = self.all.as_ref().map(|all| format!(": `{co} {all}`"));
        let all = all.unwrap_or_default();
        let more = |left_out| format!("  {left_out} more{all}\n");
        let whole = self.section.fitted(room);
        if whole.left_out == 0 {
            return whole.text;
        }
        room.take(&more(self.section.lines.len()));
        let fitted = self.section.fitted(room);
        let heading = match fitted.text.is_empty() {
            true => format!("{}\n", self.section.heading),
            false => String::new(),
        };
        format!("{heading}{}{}", fitted.text, more(fitted.left_out))
    }
}

impl Overview {
    /// The page in `room`: each part has an equal share of it, and what a short one leaves goes to the longer ones.
    pub fn text(&self, co: &str, mut room: HookRoom) -> String {
        let whole = |part: &Part| part.within(HookRoom::endless(), co).len();
        let mut parts: Vec<(usize, &Part)> = self.parts.iter().enumerate().collect();
        parts.sort_by_key(|(_, part)| whole(part));
        let mut left = parts.len();
        let mut texts: Vec<(usize, String)> = Vec::new();
        for (place, part) in parts {
            let text = part.within(room.share(left), co);
            room.take(&text);
            left -= 1;
            texts.push((place, text));
        }
        texts.sort();
        texts.into_iter().map(|(_, text)| text).collect()
    }
}

impl OverviewArgs {
    /// Prints the page, no longer than one that a session's start holds.
    pub(crate) fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let overview = daemon::ask::<OverviewRoute>(ctx.company.daemon()?, &(), ANSWER)?;
        ctx.out.print(overview.text("co", HookRoom::hook()))?;
        Ok(ExitCode::SUCCESS)
    }
}
