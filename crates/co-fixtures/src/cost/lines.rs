//! The lines of the duties, the commands and the start of `co`.

use super::{Grows, Line, What};

impl Line {
    /// The line of `piece`.
    #[track_caller]
    pub fn of(piece: &str) -> &'static Line {
        LINES.iter().find(|line| line.of == piece).expect("a line")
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
    Line {
        of: "calls",
        first: &[
            LOG,
            STAMP,
            Grows {
                what: What::Calls,
                each: 3,
                why: "breach: the base, the parents of the head and the files of each request are asked for by a call each",
            },
            Grows {
                what: What::Asked,
                each: 4,
                why: "the head, its parents, the base and the files of each request",
            },
        ],
        again: &[],
    },
    Line {
        of: "overtime",
        first: &[
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
            STAMP,
        ],
        again: &[
            Grows {
                what: What::Files,
                each: 1,
                why: "breach: each plan is read again though none changed",
            },
            STAMP,
        ],
    },
    Line {
        of: "published",
        first: &[
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
            Grows {
                what: What::Looks,
                each: 2,
                why: "breach: a turn asks twice for the time of each task's log",
            },
        ],
        again: &[
            Grows {
                what: What::Files,
                each: 1,
                why: "breach: each plan is read again though none changed",
            },
            Grows {
                what: What::Looks,
                each: 2,
                why: "breach: a turn asks twice for the time of each task's log",
            },
        ],
    },
    Line {
        of: "runs-over",
        first: &[
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
            Grows {
                what: What::Looks,
                each: 2,
                why: "breach: a turn asks twice for the time of each task's log",
            },
        ],
        again: &[
            Grows {
                what: What::Files,
                each: 1,
                why: "breach: each plan is read again though none changed",
            },
            Grows {
                what: What::Looks,
                each: 2,
                why: "breach: a turn asks twice for the time of each task's log",
            },
        ],
    },
    Line {
        of: "still-needed",
        first: &[
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
            STAMP,
        ],
        again: &[
            Grows {
                what: What::Files,
                each: 1,
                why: "breach: each plan is read again though none changed",
            },
            STAMP,
        ],
    },
    Line {
        of: "resolved",
        first: &[
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
            Grows {
                what: What::Looks,
                each: 2,
                why: "breach: a turn asks twice for the time of each task's log",
            },
        ],
        again: &[
            Grows {
                what: What::Files,
                each: 1,
                why: "breach: each plan is read again though none changed",
            },
            STAMP,
        ],
    },
    Line {
        of: "rowfree",
        first: &[
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
            Grows {
                what: What::Looks,
                each: 2,
                why: "breach: a turn asks twice for the time of each task's log",
            },
        ],
        again: &[
            Grows {
                what: What::Files,
                each: 1,
                why: "breach: each plan is read again though none changed",
            },
            Grows {
                what: What::Looks,
                each: 2,
                why: "breach: a turn asks twice for the time of each task's log",
            },
        ],
    },
    Line {
        of: "gripes",
        first: &[],
        again: &[],
    },
    Line {
        of: "unjudged-notes",
        first: &[],
        again: &[],
    },
    Line {
        of: "store-link",
        first: &[],
        again: &[],
    },
    Line {
        of: "unbegun",
        first: &[LOG, STAMP],
        again: &[],
    },
    Line {
        of: "run-ends",
        first: &[LOG, STAMP],
        again: &[],
    },
    Line {
        of: "left-approvals",
        first: &[LOG, STAMP],
        again: &[],
    },
    Line {
        of: "weekly",
        first: &[LOG, STAMP],
        again: &[],
    },
];

/// The duties without a line: one that gets its line leaves, and none comes in.
const UNMEASURED: &[&str] = &[
    "alerts",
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
    "left-free",
    "locked sessions",
    "lost-page-entries",
    "note-sources",
    "offers",
    "old-rehearsals",
    "own-login",
    "passed-keys",
    "power",
    "runs",
    "safeguards",
    "selfmerge",
    "slow-builds",
    "starts",
    "stuck",
    "toolless",
    "train",
    "unmerged",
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
            (false, false) => faults.push(format!("the duty `{name}` has no line in co_fixtures::cost::lines")),
            (true, true) => faults.push(format!("the duty `{name}` has a line and still counts as unmeasured")),
            _ => {}
        }
    }
    let gone = UNMEASURED.iter().filter(|name| !duties.contains(name));
    faults.extend(gone.map(|name| format!("no duty is called `{name}`")));
    faults
}
