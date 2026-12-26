//! What a piece of `co` asks of GitHub and of the system, held at two sizes of what it works on.
//!
//! A [`Line`] names what may grow with the size, by how much and why. The growth it names is exact, so a mend lowers
//! its number too. A repeat, before which nothing changed, asks only for what its line names.

use std::collections::BTreeMap;

use co_core::Used;

use crate::github::{Called, FakeGitHub};

/// The smaller size.
pub const FEW: usize = 10;
/// The larger size.
pub const MANY: usize = 300;

/// What a count is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// Calls of GitHub.
    Calls,
    /// Pull requests asked about in them; a call about anything else counts one.
    Asked,
    /// Programs started.
    Programs,
    /// Files of the store read.
    Files,
    /// Files of the store looked at for a change.
    Looks,
}

impl What {
    const ALL: [What; 5] = [What::Calls, What::Asked, What::Programs, What::Files, What::Looks];
}

/// What one run asked for on its thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    /// The calls of GitHub, by what they read.
    pub calls: BTreeMap<&'static str, Called>,
    /// What it asked of the system.
    pub used: Used,
}

impl Cost {
    /// What `run` asks for, of `github` and of the system, beside what it answers.
    pub fn of<T>(github: &FakeGitHub, run: impl FnOnce() -> T) -> (T, Cost) {
        github.take_calls();
        let before = Used::so_far();
        let answer = run();
        let used = Used::so_far() - before;
        let calls = github.take_calls();
        (answer, Cost { calls, used })
    }

    fn count(&self, what: What) -> u64 {
        let calls = |of: fn(&Called) -> usize| self.calls.values().map(of).sum::<usize>() as u64;
        match what {
            What::Calls => calls(|called| called.calls),
            What::Asked => calls(|called| called.items),
            What::Programs => self.used.programs,
            What::Files => self.used.files,
            What::Looks => self.used.looks,
        }
    }
}

/// A count that a run may ask for, `each` more for one more of what it works on.
#[derive(Clone, Copy, Debug)]
pub struct Grows {
    /// What is counted.
    pub what: What,
    /// By how much it grows; 0 for one that stays the same at each size.
    pub each: u64,
    /// Why it may, or what is wrong where it should not.
    pub why: &'static str,
}

/// What a piece of `co` may ask for.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    /// The piece: a duty, a command or a hook, by its name.
    pub of: &'static str,
    /// What its first run may.
    pub first: &'static [Grows],
    /// What a repeat may, before which nothing changed but what the line's test says.
    pub again: &'static [Grows],
}

impl Line {
    /// The line of `piece`.
    #[track_caller]
    pub fn of(piece: &str) -> &'static Line {
        LINES.iter().find(|line| line.of == piece).expect("a line")
    }

    /// Fails unless the first run and the repeat ask for what the line says: `few` at [`FEW`], `many` at [`MANY`].
    #[track_caller]
    pub fn holds(&self, few: &[Cost; 2], many: &[Cost; 2]) {
        let faults = self.broken(few, many);
        assert!(faults.is_empty(), "{}: {faults:#?}\n{few:?}\n{many:?}", self.of);
    }

    /// Where the first run and the repeat ask for something else than the line says.
    pub fn broken(&self, few: &[Cost; 2], many: &[Cost; 2]) -> Vec<String> {
        let mut faults = Line::faults(self.first, &few[0], &many[0], false);
        let again = Line::faults(self.again, &few[1], &many[1], true);
        faults.extend(again.into_iter().map(|fault| format!("again: {fault}")));
        faults
    }

    /// [`Line::holds`] for a piece that has no repeat, such as a start.
    #[track_caller]
    pub fn holds_first(&self, few: &Cost, many: &Cost) {
        let faults = Line::faults(self.first, few, many, false);
        assert!(faults.is_empty(), "{}: {faults:#?}\n{few:?}\n{many:?}", self.of);
    }

    fn faults(may: &[Grows], few: &Cost, many: &Cost, repeat: bool) -> Vec<String> {
        let fault = |what: What| {
            let (few, many) = (few.count(what), many.count(what));
            let named = may.iter().find(|grows| grows.what == what);
            let each = named.map_or(0, |grows| grows.each);
            let grew = many.saturating_sub(few).div_ceil((MANY - FEW) as u64);
            if grew != each {
                let why = named.map_or("no reason", |grows| grows.why);
                return Some(format!(
                    "{what:?} grow by {grew} for each, from {few} to {many}; the line says {each}: {why}"
                ));
            }
            let idle = repeat && named.is_none() && many > 0;
            idle.then(|| format!("{what:?}: {many}, though nothing changed"))
        };
        What::ALL.into_iter().filter_map(fault).collect()
    }
}

const LOG: Grows = Grows {
    what: What::Files,
    each: 1,
    why: "a start reads each task's log once",
};
const STAMP: Grows = Grows {
    what: What::Looks,
    each: 1,
    why: "a look at the store asks for the time of each task's log",
};

/// What each measured piece may ask for.
const LINES: &[Line] = &[
    Line {
        of: "start",
        first: &[
            Grows {
                what: What::Files,
                each: 10,
                why: "breach: the duties' first turns read each task's log once and its plan nine times",
            },
            Grows {
                what: What::Looks,
                each: 12,
                why: "breach: nine duties ask for the time of each task's log, three of them twice",
            },
        ],
        again: &[],
    },
    Line {
        of: "pr link",
        first: &[
            Grows {
                what: What::Calls,
                each: 1,
                why: "breach: the text of each changed file is read by a call of its own",
            },
            Grows {
                what: What::Asked,
                each: 1,
                why: "the text of each changed file",
            },
        ],
        again: &[Grows {
            what: What::Files,
            each: 0,
            why: "the task's log and the record of the answers",
        }],
    },
    Line {
        of: "lead-last",
        first: &[
            LOG,
            STAMP,
            Grows {
                what: What::Calls,
                each: 1,
                why: "breach: the parents of each head are asked for by a call of their own, once for a head",
            },
            Grows {
                what: What::Asked,
                each: 2,
                why: "the parents of each head and the base of each request",
            },
        ],
        again: &[],
    },
    Line {
        of: "authorless",
        first: &[
            LOG,
            Grows {
                what: What::Looks,
                each: 2,
                why: "breach: a turn that tells anything looks at each task's log twice",
            },
            Grows {
                what: What::Calls,
                each: 1,
                why: "breach: the parents of each head are asked for by a call of their own, once for a head",
            },
            Grows {
                what: What::Asked,
                each: 4,
                why: "the merge state, the checks and the base of each request, and the parents of its head",
            },
        ],
        again: &[],
    },
    Line {
        of: "leadless",
        first: &[
            STAMP,
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
        ],
        again: &[
            STAMP,
            Grows {
                what: What::Files,
                each: 1,
                why: "breach: each plan is read again though none changed",
            },
        ],
    },
    Line {
        of: "left-rows",
        first: &[LOG, STAMP],
        again: &[],
    },
    Line {
        of: "reminders",
        first: &[],
        again: &[],
    },
    Line {
        of: "open-requests",
        first: &[
            LOG,
            STAMP,
            Grows {
                what: What::Asked,
                each: 3,
                why: "the checks, the merge state and the activity of each open request, each kind in one call",
            },
        ],
        again: &[
            STAMP,
            Grows {
                what: What::Calls,
                each: 0,
                why: "one call for the checks, one for the merge state at the event's commit",
            },
            Grows {
                what: What::Asked,
                each: 1,
                why: "breach: the checks of every open request are asked for again, not only of the event's",
            },
        ],
    },
    Line {
        of: "approved",
        first: &[
            LOG,
            STAMP,
            Grows {
                what: What::Calls,
                each: 1,
                why: "breach: the parents of each head are asked for by a call of their own, once for a head",
            },
            Grows {
                what: What::Asked,
                each: 3,
                why: "the head, its parents and the base of each approved request",
            },
        ],
        again: &[
            Grows {
                what: What::Calls,
                each: 0,
                why: "one call for the heads and one for the bases, which can move",
            },
            Grows {
                what: What::Asked,
                each: 2,
                why: "the head and the base of each approved request",
            },
        ],
    },
    Line {
        of: "last-merge",
        first: &[
            STAMP,
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
        ],
        again: &[Grows {
            what: What::Files,
            each: 1,
            why: "breach: each plan is read again though none changed",
        }],
    },
];

/// The duties without a line: one that gets its line leaves, and none comes in.
const UNMEASURED: &[&str] = &[
    "alerts",
    "calls",
    "closed places",
    "company-checks",
    "conflicts",
    "crowded",
    "daily",
    "dayreader",
    "deploys",
    "disk-space",
    "drill",
    "github-calls",
    "gripes",
    "left-approvals",
    "left-free",
    "locked sessions",
    "lost-page-entries",
    "note-sources",
    "offers",
    "old-rehearsals",
    "overtime",
    "own-login",
    "passed-keys",
    "power",
    "published",
    "resolved",
    "rowfree",
    "run-ends",
    "runs",
    "runs-over",
    "safeguards",
    "selfmerge",
    "slow-builds",
    "starts",
    "still-needed",
    "store-link",
    "stuck",
    "toolless",
    "unbegun",
    "unjudged-notes",
    "unmerged",
    "weekly",
    "weekly-pace",
];

/// What is wrong with the lists above, where `duties` are all that the daemon may run: a duty in none of them or in
/// both, or a name that no duty has.
pub fn unlisted<'d>(duties: impl IntoIterator<Item = &'d str>) -> Vec<String> {
    let duties: Vec<&str> = duties.into_iter().collect();
    let measured = |name: &str| LINES.iter().any(|line| line.of == name);
    let mut faults = Vec::new();
    for name in &duties {
        match (measured(name), UNMEASURED.contains(name)) {
            (false, false) => faults.push(format!("the duty `{name}` has no line in co_fixtures::cost")),
            (true, true) => faults.push(format!("the duty `{name}` has a line and still counts as unmeasured")),
            _ => {}
        }
    }
    let gone = UNMEASURED.iter().filter(|name| !duties.contains(name));
    faults.extend(gone.map(|name| format!("no duty is called `{name}`")));
    faults
}
