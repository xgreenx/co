//! What went wrong in a row's work, by the records the company has of it: what its end asks its owner about.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    Body,
    Decision,
    PullRequestRef,
    RoleKey,
    Sha,
};
use co_store::task::{
    TAKE_BACK,
    Task,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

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
    /// From when on a run that names no row is one of this row: the take, or the owner's last end of another row of the
    /// task, so that two rows held together do not both count it.
    pub rowless_since: Timestamp,
}

impl RunsOf<'_> {
    /// Whether a run for the row named `row`, or for none, that was added at `added` belongs to this row. A run belongs to one
    /// row alone; how long each row waited for it is another question, which the clock of the running rows answers.
    pub fn takes_in(&self, row: Option<&str>, added: Timestamp) -> bool {
        match row {
            Some(row) => row == self.row && added >= self.since,
            None => added >= self.rowless_since,
        }
    }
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
    /// The member's own review said yes, and another of its role found something there.
    Overlooked {
        /// On this pull request.
        pr: PullRequestRef,
        /// Who found it.
        by: String,
        /// What, in one line.
        finding: String,
    },
    /// The member took its own yes back.
    OwnBack {
        /// On this pull request.
        pr: PullRequestRef,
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
            What::Round {
                pr,
                by,
                findings: 0,
            } => write!(f, "{by} asked for changes on {pr}")?,
            What::Round { pr, by, findings } => write!(
                f,
                "{by} asked for changes on {pr}, with {findings} finding(s)"
            )?,
            What::TakenBack { pr, by } => write!(f, "{by} took a yes on {pr} back")?,
            What::Overlooked { pr, by, finding } => {
                return write!(f, "you said yes to {pr}, and {by} found there: {finding}");
            }
            What::OwnBack { pr } => {
                return write!(f, "you took your yes on {pr} back at the same commit")
            }
            What::Again { command, times } => {
                write!(f, "`{command}` ended red {times} times")?
            }
            What::Red { times } => write!(f, "{times} runs ended red")?,
        }
        write!(f, ": {} min", self.took.as_mins())
    }
}

/// A reviewer's seat at a pull request: the member and its position.
type Place<'a> = (&'a PullRequestRef, &'a str, &'a RoleKey);

/// A reviewer's no that has no yes after it yet.
struct Open {
    since: Timestamp,
    findings: usize,
    /// Whether it took back a yes that had stood for longer than [`TAKE_BACK`].
    after_yes: bool,
}

/// A reviewer's last word on a pull request.
enum Said<'a> {
    /// Its yes.
    Yes {
        /// Since when it stands at that commit: the same yes said again stands no shorter.
        since: Timestamp,
        /// The commit.
        sha: Option<&'a Sha>,
    },
    /// Its no.
    No(Open),
}

/// The records of a row's work, as its owner ends it.
#[derive(Clone, Copy, Debug)]
pub struct Work<'w> {
    /// Its task.
    pub task: &'w Task,
    /// The owner's member id.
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
            task,
            owner,
            prs,
            now,
            ..
        } = self;
        let mut met = Vec::new();
        // By member and position.
        let mut said: BTreeMap<Place<'_>, Said<'_>> = BTreeMap::new();
        let mut names: BTreeMap<&str, &str> = BTreeMap::new();
        let mut settled: BTreeMap<&PullRequestRef, Timestamp> = BTreeMap::new();
        for event in &task.events {
            let at = Timestamp::from(event.at);
            if let Body::PrSettled(end) = &event.body
                && let Some(pr) = end.url.of(task).link()
            {
                settled.insert(pr, at);
            }
            let Body::Verdict(verdict) = &event.body else {
                continue
            };
            let Some(pr) = verdict.subject.of(task).link() else {
                continue;
            };
            let member = task.member_id(&event.session);
            if member == owner || !prs.contains(pr) || verdict.beside.is_some() {
                continue;
            }
            names.insert(member, task.reviewer(member, verdict));
            let sha = verdict.sha.as_ref();
            for lifted in verdict.lifts.keys() {
                let place = (pr, lifted.as_str(), &verdict.role);
                let yes = Said::Yes { since: at, sha };
                if let Some(Said::No(open)) = said.insert(place, yes) {
                    met.extend(open.ended(place, &names, at));
                }
            }
            let place = (pr, member, &verdict.role);
            match verdict.decision {
                Decision::Changes => {
                    let findings = verdict.findings.len();
                    let after_yes = match said.get_mut(&place) {
                        Some(Said::No(open)) => {
                            open.findings += findings;
                            continue;
                        }
                        Some(Said::Yes { since, .. }) => at > *since + TAKE_BACK,
                        None => false,
                    };
                    let open = Open {
                        since: at,
                        findings,
                        after_yes,
                    };
                    said.insert(place, Said::No(open));
                }
                Decision::Approve => {
                    let since = match said.get(&place) {
                        Some(Said::Yes { since, sha: of }) if *of == sha => *since,
                        _ => at,
                    };
                    let yes = Said::Yes { since, sha };
                    if let Some(Said::No(open)) = said.insert(place, yes) {
                        met.extend(open.ended(place, &names, at));
                    }
                }
            }
        }
        for (place, last) in said {
            if let Said::No(open) = last {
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
        let (again, rest): (Vec<_>, Vec<_>) = by_command
            .into_iter()
            .partition(|(_, (times, _))| *times >= AGAIN);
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
            .fold(SignedDuration::ZERO, |all, (_, (_, took))| {
                all.saturating_add(*took)
            });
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
        (pr, member, _): Place<'_>,
        names: &BTreeMap<&str, &str>,
        until: Timestamp,
    ) -> Option<Met> {
        // A no on a request that is settled ends as it begins.
        let took = until.max(self.since).duration_since(self.since);
        let by = names.get(member).copied().unwrap_or(member).to_owned();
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
