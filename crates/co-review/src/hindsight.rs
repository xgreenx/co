//! What went wrong in a row's work, by the records the company has of it: what its end asks its owner about.

use std::collections::BTreeMap;
use std::fmt;

use co_core::{Body, Decision, Event, PullRequestRef, Subject};
use jiff::{SignedDuration, Timestamp};

/// How long a round or the red runs of a row take before they are asked about.
const LONG: SignedDuration = SignedDuration::from_mins(30);
/// How many findings of one reviewer are asked about, however short the round.
const FINDINGS: usize = 3;
/// How often one command ends red before it is asked about.
const AGAIN: usize = 5;
/// The most that one end asks about.
const MOST: usize = 5;

/// A run of a whole test program or check that its command failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedRun {
    /// The command, as it was typed.
    pub command: String,
    /// How long it ran.
    pub took: SignedDuration,
}

/// Whose runs of which row, and since when.
#[derive(Clone, Copy, Debug)]
pub struct RunsOf<'a> {
    /// The member's name.
    pub owner: &'a str,
    /// The task.
    pub task: &'a str,
    /// The row's id.
    pub row: &'a str,
    /// When its owner took it.
    pub since: Timestamp,
}

/// What the runs for a row came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowRuns {
    /// The whole runs that failed.
    pub red: Vec<RedRun>,
    /// How long one of them, of any end, waited for its turn; a time in which two waited counts once.
    pub waited: SignedDuration,
}

/// The machine's record of runs, as far as the end of a row reads it.
pub trait TellsRuns: fmt::Debug {
    /// The runs of the row. A record that does not read holds up no end, so it is as one without a run.
    fn runs(&self, of: RunsOf<'_>) -> RowRuns;
}

/// One thing that went wrong, with the time it took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Met {
    /// What.
    pub what: What,
    /// How long it took.
    pub took: SignedDuration,
}

/// What went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// A reviewer asked for changes.
    Round {
        /// Of this pull request.
        pr: PullRequestRef,
        /// The reviewer.
        by: String,
        /// With so many findings.
        findings: usize,
    },
    /// A reviewer took a yes back.
    TakenBack {
        /// On this pull request.
        pr: PullRequestRef,
        /// The reviewer.
        by: String,
    },
    /// One command ended red again and again.
    Again {
        /// The command.
        command: String,
        /// How often.
        times: usize,
    },
    /// Red runs took long together.
    Red {
        /// How many.
        times: usize,
    },
}

impl fmt::Display for Met {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.what {
            What::Round { pr, by, findings: 0 } => write!(f, "{by} asked for changes on {pr}")?,
            What::Round { pr, by, findings } => {
                write!(f, "{by} asked for changes on {pr}, with {findings} finding(s)")?
            }
            What::TakenBack { pr, by } => write!(f, "{by} took a yes on {pr} back")?,
            What::Again { command, times } => write!(f, "`{command}` ended red {times} times")?,
            What::Red { times } => write!(f, "{times} runs ended red")?,
        }
        write!(f, ": {} min", self.took.as_mins())
    }
}

/// A reviewer's no that has no yes after it yet.
struct Open {
    since: Timestamp,
    findings: usize,
    after_yes: bool,
}

/// The records of a row's work, as its owner ends it.
#[derive(Clone, Copy, Debug)]
pub struct Work<'w> {
    /// The events of its task.
    pub events: &'w [Event],
    /// The owner's session.
    pub owner: &'w str,
    /// The pull requests it leaves.
    pub prs: &'w [PullRequestRef],
    /// Its red runs.
    pub red: &'w [RedRun],
    /// When it ends.
    pub now: Timestamp,
}

impl Work<'_> {
    /// What of its reviews and runs is worth a question, the dearest first, [`MOST`] at most. A no that no yes followed
    /// lasted until its pull request was settled, or until now.
    pub fn met(self) -> Vec<Met> {
        let mut met = self.reviews();
        met.extend(self.runs());
        met.sort_by_key(|met| std::cmp::Reverse(met.took));
        met.truncate(MOST);
        met
    }

    fn reviews(self) -> Vec<Met> {
        let Work {
            events,
            owner,
            prs,
            now,
            ..
        } = self;
        let mut met = Vec::new();
        // Each reviewer's last word on each pull request: none after a yes.
        let mut said: BTreeMap<(&PullRequestRef, &str), Option<Open>> = BTreeMap::new();
        let mut names: BTreeMap<&str, &str> = BTreeMap::new();
        let mut settled: BTreeMap<&PullRequestRef, Timestamp> = BTreeMap::new();
        for event in events {
            let at = Timestamp::from(event.at);
            if let Body::PrSettled(end) = &event.body {
                settled.insert(&end.url, at);
            }
            let Body::Verdict(verdict) = &event.body else { continue };
            let Subject::PullRequest(pr) = &verdict.subject else {
                continue;
            };
            if event.session == owner || !prs.contains(pr) || verdict.beside.is_some() {
                continue;
            }
            if !verdict.name.is_empty() {
                names.insert(&event.session, &verdict.name);
            }
            let place = (pr, event.session.as_str());
            match verdict.decision {
                Decision::Changes => {
                    let after_yes = matches!(said.get(&place), Some(None));
                    let open = said.entry(place).or_default().get_or_insert(Open {
                        since: at,
                        findings: 0,
                        after_yes,
                    });
                    open.findings += verdict.findings.len();
                }
                Decision::Approve => {
                    if let Some(Some(open)) = said.insert(place, None) {
                        met.extend(open.ended(place, &names, at));
                    }
                }
            }
        }
        for (place, open) in said {
            if let Some(open) = open {
                let until = settled.get(place.0).copied().unwrap_or(now);
                met.extend(open.ended(place, &names, until));
            }
        }
        met
    }

    /// The commands that ended red again and again, and all other red runs together where they took long.
    fn runs(self) -> Vec<Met> {
        let mut by_command: BTreeMap<&str, (usize, SignedDuration)> = BTreeMap::new();
        for run in self.red {
            let (times, took) = by_command.entry(&run.command).or_default();
            *times += 1;
            *took = took.saturating_add(run.took);
        }
        let (again, rest): (Vec<_>, Vec<_>) = by_command.into_iter().partition(|(_, (times, _))| *times >= AGAIN);
        let mut met: Vec<Met> = again
            .into_iter()
            .map(|(command, (times, took))| Met {
                what: What::Again {
                    command: command.to_owned(),
                    times,
                },
                took,
            })
            .collect();
        let times = rest.iter().map(|(_, (times, _))| times).sum();
        let took = rest
            .iter()
            .fold(SignedDuration::ZERO, |all, (_, (_, took))| all.saturating_add(*took));
        if took >= LONG {
            met.push(Met {
                what: What::Red { times },
                took,
            });
        }
        met
    }
}

impl Open {
    /// What it came to once its reviewer said yes, or its row ended, at `until`; none where it is not worth a question.
    fn ended(
        self,
        (pr, session): (&PullRequestRef, &str),
        names: &BTreeMap<&str, &str>,
        until: Timestamp,
    ) -> Option<Met> {
        let took = until.duration_since(self.since);
        let by = names.get(session).copied().unwrap_or(session).to_owned();
        let pr = pr.clone();
        let what = match self.after_yes {
            true => What::TakenBack { pr, by },
            false if took >= LONG || self.findings >= FINDINGS => What::Round {
                pr,
                by,
                findings: self.findings,
            },
            false => return None,
        };
        Some(Met { what, took })
    }
}
