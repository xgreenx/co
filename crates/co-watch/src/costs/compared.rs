//! A version's first full hour against that of the version before.

use std::collections::BTreeMap;
use std::fmt;

use co_core::TEAM_LEAD;
use co_github::Brought;
use co_messages::members::KeptStaff;
use co_messages::messages::record::Wake;

use super::{Cost, CostsError, Hour};
use crate::duty::Tell;
use crate::program::Program;

/// How many times as much is clearly more.
const TIMES: f64 = 1.5;
/// How often a command has to have run in both hours for its middle time to say something.
const RUNS: usize = 20;
/// The commands that last as long as what they wait for or run.
const WAITING: [&str; 13] = [
    "agent", "cargo", "claude", "daemon", "forge", "msg wait", "page", "run", "slack", "timeout", "update", "version",
    "webhook",
];

/// What is measured, each with how much more of it in an hour is worth a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Measure {
    /// Processor time, its programs' too, in microseconds: worth a word from one hundredth of a core.
    Core,
    /// Bytes read from a disk.
    Read,
    /// Programs started.
    Programs,
    /// Calls to GitHub.
    GitHub,
    /// A command's middle time, in milliseconds.
    Middle,
}

impl Measure {
    const OF_A_PART: [Measure; 4] = [Measure::Core, Measure::Read, Measure::Programs, Measure::GitHub];

    fn worth(self) -> f64 {
        match self {
            Measure::Core => 36e6,
            Measure::Read => 200e6,
            Measure::Programs => 200.0,
            Measure::GitHub => 60.0,
            Measure::Middle => 100.0,
        }
    }

    fn of(self, cost: &Cost) -> f64 {
        (match self {
            Measure::Core => cost.core_us(),
            Measure::Read => cost.read,
            Measure::Programs => cost.programs,
            Measure::GitHub => cost.github,
            Measure::Middle => 0,
        }) as f64
    }

    /// `amount` in words.
    fn said(self, amount: f64) -> String {
        match self {
            Measure::Core => format!("{:.1} s of processor time", amount / 1e6),
            Measure::Read => format!("{:.0} MB read", amount / 1e6),
            Measure::Programs => format!("{amount:.0} programs started"),
            Measure::GitHub => format!("{amount:.0} calls to GitHub"),
            Measure::Middle => format!("{amount:.0} ms in the middle"),
        }
    }
}

/// A part or a command that costs clearly more than in the version before.
#[derive(Clone, Debug, PartialEq)]
pub struct Costlier {
    /// `duty offers`, `route stages.read`, `co pr state`, or the whole daemon.
    pub what: String,
    measure: Measure,
    before: f64,
    now: f64,
    /// The same for each command that ran in the hour; none for a command's own time.
    each: Option<(f64, f64)>,
}

impl Costlier {
    /// Whether `file` is code of it, by its name: `lastmerge.rs` and `last_merge.rs` are of `duty last-merge`.
    fn is_of(&self, file: &str) -> bool {
        let plain = |text: &str| text.replace(['-', '_'], "");
        let name = self.what.split([' ', '.']).nth(1).map(plain);
        let code = file.strip_suffix(".rs").filter(|file| file.contains("/src/"));
        code.is_some_and(|code| code.split('/').any(|part| Some(plain(part)) == name))
    }
}

impl fmt::Display for Costlier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "- **{}:** {}, ", self.what, self.measure.said(self.now))?;
        if self.before == 0.0 {
            return f.write_str("none before");
        }
        write!(f, "before {}", self.measure.said(self.before))?;
        let Some((before, now)) = self.each else { return Ok(()) };
        write!(f, "; {:.1} times as much for each command that ran", now / before)
    }
}

/// Two versions' first full hours.
pub struct Compared<'h> {
    /// The version's before.
    pub before: &'h Hour,
    /// The version's.
    pub now: &'h Hour,
}

impl<'h> Compared<'h> {
    /// `now` against the first full hour of the last version of `hours` before it that has one.
    pub fn before(hours: &'h [Hour], now: &'h Hour) -> Option<Compared<'h>> {
        let earlier = |hour: &&Hour| hour.is_full() && hour.began < now.began && hour.version != now.version;
        let last = hours.iter().rfind(earlier)?;
        let before = hours
            .iter()
            .find(|hour| hour.is_full() && hour.version == last.version)?;
        Some(Compared { before, now })
    }

    /// What costs clearly more, the most times as much first: an hour of it, and that hour's share for each command that
    /// ran, so neither more commands nor fewer make a part costlier.
    pub fn costlier(&self) -> Vec<Costlier> {
        let nothing = Cost::default();
        let parts = self.now.parts.iter().map(|(part, now)| {
            let before = self.before.parts.get(part).unwrap_or(&nothing);
            (part.as_str(), before, now)
        });
        let whole = ("the whole daemon", &self.before.whole, &self.now.whole);
        let mut found = Vec::new();
        for (what, before, now) in parts.chain([whole]) {
            found.extend(Measure::OF_A_PART.iter().filter_map(|&measure| {
                let runs = |hour: &Hour| hour.runs().max(1) as f64;
                let (before, now) = (measure.of(before), measure.of(now));
                let each = (before / runs(self.before), now / runs(self.now));
                let more = now - before >= measure.worth() && now >= before * TIMES && each.1 >= each.0 * TIMES;
                more.then(|| Costlier {
                    what: what.to_owned(),
                    measure,
                    before,
                    now,
                    each: (before > 0.0).then_some(each),
                })
            }));
        }
        for (command, times) in &self.now.commands {
            let waits = |waiting: &&str| command == *waiting || command.starts_with(&format!("{waiting} "));
            let Some(earlier) = self.before.commands.get(command) else {
                continue;
            };
            if WAITING.iter().any(waits) || times.len().min(earlier.len()) < RUNS {
                continue;
            }
            let (before, now) = (
                f64::from(Middle::of(earlier).middle),
                f64::from(Middle::of(times).middle),
            );
            if now - before >= Measure::Middle.worth() && now >= before * TIMES {
                found.push(Costlier {
                    what: format!("co {command}"),
                    measure: Measure::Middle,
                    before,
                    now,
                    each: None,
                });
            }
        }
        let times = |costlier: &Costlier| costlier.now / costlier.before.max(1.0);
        found.sort_by(|a, b| times(b).total_cmp(&times(a)));
        found
    }

    /// The messages: to each member the costlier parts whose code their requests changed since the version before, as
    /// `program` tells, and to a team lead those that nobody's did.
    pub(crate) fn tells(&self, program: Option<&dyn Program>, staff: &KeptStaff) -> Result<Vec<Tell>, CostsError> {
        let costlier = self.costlier();
        if costlier.is_empty() {
            return Ok(Vec::new());
        }
        let brought = match (program, &self.before.commit) {
            (Some(program), Some(before)) => program.brought(before)?,
            _ => Vec::new(),
        };
        let mut to: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for one in &costlier {
            let of = |brought: &&Brought| brought.files.iter().any(|file| one.is_of(file));
            let changed: Vec<&Brought> = brought.iter().filter(of).collect();
            let authors = staff.read(|index, roster| {
                let author = |brought: &&Brought| {
                    let task = index.task_of(&(&brought.pr).into()).ok().flatten()?;
                    let member = task.member_id(task.prs.get(&brought.pr)?);
                    let here = roster.by_session(member).is_some();
                    here.then(|| (member.to_owned(), format!("{one}\n  Changed by {}", brought.pr)))
                };
                changed.iter().filter_map(author).collect::<Vec<_>>()
            })?;
            if authors.is_empty() {
                to.entry(TEAM_LEAD.to_owned()).or_default().push(one.to_string());
            }
            for (author, line) in authors {
                to.entry(author).or_default().push(line);
            }
        }
        let tell = |(address, lines): (String, Vec<String>)| {
            let text = format!(
                "co {} costs clearly more than {} in the first hour that each served:\n{}\nFind out why, and mend it or \
                 answer why it is worth that. `co costs` shows all of it.",
                self.now.version,
                self.before.version,
                lines.join("\n")
            );
            Tell::ask(address, text, Wake::Now)
        };
        Ok(to.into_iter().map(tell).collect())
    }
}

/// The middle and the slowest of some times.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Middle {
    pub(crate) middle: u32,
    pub(crate) slowest: u32,
}

impl Middle {
    pub(crate) fn of(times: &[u32]) -> Middle {
        let mut times = times.to_vec();
        times.sort_unstable();
        Middle {
            middle: times.get(times.len() / 2).copied().unwrap_or_default(),
            slowest: times.last().copied().unwrap_or_default(),
        }
    }
}
