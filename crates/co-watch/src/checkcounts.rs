//! How the checks of `co check` ended: a line for each on the disk, without a word of its text, and their sums for `co costs`.

use std::{
    fmt,
    io,
    time::Duration,
};

use co_core::{
    At,
    Refusal,
    Repo,
    Sha,
    daemon::{
        Route,
        Serves,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    daylines::DayLines,
    duty::Records,
};

/// How many days of the log stay beside the present one.
const DAYS: i32 = 30;
/// The most that one call tells: a text of checks has room for fewer.
const MOST: usize = 200;

/// `check.ran`: writes down how checks ended.
pub struct CheckRoute;

impl Route for CheckRoute {
    const NAME: &'static str = "check.ran";
    type Ask = Vec<Ran>;
    type Answer = ();
}

/// One check that somebody asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    /// The repository.
    pub repo: Repo,
    /// The commit whose facts answered; none where there were none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<Sha>,
    /// How long it took, the reading of the facts left aside.
    pub took: Duration,
    /// How it ended.
    pub ended: Ended,
}

/// How a check ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ended {
    /// With an answer for each of its places.
    Answered(Places),
    /// Its text does not read, or names what the code has not.
    Refused,
    /// The commit has no facts.
    NoFacts,
}

/// The places of a check, by what it said of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Places {
    /// Those at which it holds.
    pub yes: usize,
    /// Those at which it does not.
    pub no: usize,
    /// Those of which that is not known, or hangs on one call.
    pub open: usize,
}

/// A line of the log.
#[derive(Debug, Serialize, Deserialize)]
struct Line {
    at: At,
    #[serde(flatten)]
    ran: Ran,
}

/// The checks on the disk: a file of JSON lines for each day in UTC, a month of them.
#[derive(Clone, Debug)]
pub struct CheckLog(DayLines);

impl CheckLog {
    /// The log beside the duties' `records`.
    pub fn of(records: &Records) -> CheckLog {
        CheckLog(DayLines {
            folder: records.folder.join("checks"),
            days: DAYS,
        })
    }

    /// Writes down that these `ran`, as of `now`.
    pub fn add(&self, ran: Vec<Ran>, now: Timestamp) -> io::Result<()> {
        let lines = ran.into_iter().map(|ran| Line {
            at: now.into(),
            ran,
        });
        self.0.add(&lines.collect::<Vec<_>>(), now)
    }

    /// The sums of the last `span` before `now`.
    pub fn sums(&self, span: SignedDuration, now: Timestamp) -> io::Result<CheckSums> {
        let lines: Vec<Line> = self.0.last(span, now)?;
        let lines = lines
            .into_iter()
            .filter(|line| Timestamp::from(line.at) > now - span);
        Ok(lines.fold(CheckSums::default(), |sums, line| sums.and(line.ran)))
    }
}

/// How many checks ended how.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckSums {
    /// All that were asked.
    pub asked: usize,
    /// Those with a no.
    pub with_no: usize,
    /// Those without one that left a place open, or had none.
    pub open: usize,
    /// Those whose text was refused.
    pub refused: usize,
    /// Those at a commit without facts.
    pub no_facts: usize,
    /// The places of all.
    pub places: Places,
    /// The longest time that one took.
    pub longest: Duration,
}

impl CheckSums {
    fn and(mut self, ran: Ran) -> CheckSums {
        self.asked += 1;
        self.longest = self.longest.max(ran.took);
        match ran.ended {
            Ended::Refused => self.refused += 1,
            Ended::NoFacts => self.no_facts += 1,
            Ended::Answered(Places { yes, no, open }) => {
                self.places.yes = self.places.yes.saturating_add(yes);
                self.places.no = self.places.no.saturating_add(no);
                self.places.open = self.places.open.saturating_add(open);
                match (yes, no, open) {
                    (_, 1.., _) => self.with_no += 1,
                    (0, 0, 0) | (_, 0, 1..) => self.open += 1,
                    (_, 0, 0) => {}
                }
            }
        }
        self
    }
}

impl fmt::Display for CheckSums {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Places { yes, no, open } = self.places;
        writeln!(
            f,
            "- {} checks: {} with a no, {} without one that left something open, {} whose text was refused, {} at a commit without facts",
            self.asked, self.with_no, self.open, self.refused, self.no_facts
        )?;
        writeln!(
            f,
            "- their places: {no} no, {yes} yes, {open} open; the longest check took {:.1} s",
            self.longest.as_secs_f64()
        )
    }
}

/// Answers [`CheckRoute`].
pub struct ChecksCounted {
    /// Where the lines go.
    pub log: CheckLog,
}

impl Serves for ChecksCounted {
    type Route = CheckRoute;
    type Error = Refusal;

    fn serve(&self, ran: Vec<Ran>) -> Result<(), Refusal> {
        if ran.len() > MOST {
            return Err(Refusal::new(format!("more than {MOST} checks at once")));
        }
        self.log.add(ran, Timestamp::now()).map_err(Refusal::of)
    }
}
