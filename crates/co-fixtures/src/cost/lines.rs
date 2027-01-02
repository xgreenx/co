//! The lines of the duties, the commands and the start of `co`.

use super::{
    Grows,
    Line,
    What,
};

/// The line of `piece`.
#[track_caller]
pub fn line(piece: &str) -> &'static Line {
    LINES.iter().find(|line| line.of == piece).expect("a line")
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

const TALLY: Grows = Grows {
    what: What::Tallies,
    each: 1,
    why: "the verdicts on each request are gone through once",
};

/// What each measured piece may ask for.
const LINES: &[Line] = &[
    Line {
        of: "acted",
        first: &[],
        again: &[],
    },
    Line {
        of: "start",
        first: &[
            Grows {
                what: What::Files,
                each: 2,
                why: "the duties' first turns read each task's log and plan once",
            },
            Grows {
                what: What::Looks,
                each: 1,
                why: "the duties share one look at the time of each task's log",
            },
        ],
        again: &[],
    },
    Line {
        of: "pr link",
        first: &[Grows {
            what: What::Asked,
            each: 1,
            why: "the text of each changed file",
        }],
        again: &[Grows {
            what: What::Files,
            each: 0,
            why: "the task's log and the record of the answers",
        }],
    },
    Line {
        of: "app-approvals",
        first: &[
            LOG,
            STAMP,
            Grows {
                what: What::Asked,
                each: 1,
                why: "who opened each request, all in one call",
            },
        ],
        again: &[],
    },
    Line {
        of: "coworkers",
        first: &[
            LOG,
            STAMP,
            Grows {
                what: What::Asked,
                each: 5,
                why: "the head of each coworker's request in one call, then what people wrote on it and whose verdicts a push carries",
            },
            Grows {
                what: What::Calls,
                each: 4,
                why: "what people wrote on a request, and which verdicts a push carries, is read for it alone",
            },
            TALLY,
        ],
        again: &[],
    },
    Line {
        of: "lead-last",
        first: &[
            LOG,
            STAMP,
            Grows {
                what: What::Asked,
                each: 1,
                why: "the ends of each request, all in one call",
            },
            TALLY,
        ],
        again: &[],
    },
    Line {
        of: "rounds",
        first: &[
            LOG,
            STAMP,
            Grows {
                what: What::Asked,
                each: 1,
                why: "the ends of each request, all in one call",
            },
            TALLY,
        ],
        again: &[],
    },
    Line {
        of: "authorless",
        first: &[
            LOG,
            STAMP,
            Grows {
                what: What::Asked,
                each: 3,
                why: "the merge state, the checks and the ends of each request, each kind in one call",
            },
            TALLY,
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
        again: &[STAMP],
    },
    Line {
        of: "left-rows",
        first: &[LOG, STAMP],
        again: &[],
    },
    Line {
        of: "look-tells",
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
                each: 2,
                why: "the checks of each open request in one call, its merge state and activity together in another",
            },
            Grows {
                what: What::Tallies,
                each: 2,
                why: "whose turn each request is, and what counts at the head that GitHub names",
            },
        ],
        again: &[
            STAMP,
            Grows {
                what: What::Calls,
                each: 0,
                why: "one call for the checks at the event's commit, and one for the merge state where they move it",
            },
            Grows {
                what: What::Asked,
                each: 0,
                why: "the event's request alone",
            },
        ],
    },
    Line {
        of: "approved",
        first: &[
            LOG,
            STAMP,
            Grows {
                what: What::Asked,
                each: 3,
                why: "the head, the files and the ends of each approved request, each kind in one call",
            },
            TALLY,
        ],
        again: &[
            Grows {
                what: What::Calls,
                each: 0,
                why: "one call for the heads, one for the files and one for the bases, which can move",
            },
            Grows {
                what: What::Asked,
                each: 3,
                why: "the head, the files and the base of each approved request",
            },
            TALLY,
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
        again: &[],
    },
    Line {
        of: "left-findings",
        first: &[LOG, STAMP],
        again: &[],
    },
    Line {
        of: "calls",
        first: &[
            LOG,
            Grows {
                what: What::Looks,
                each: 2,
                why: "the staff's copy of the store and the look at who has which seat each ask for the time of each log, where the \
                      program does not write the store alone",
            },
            Grows {
                what: What::Asked,
                each: 3,
                why: "the head, the ends and the files of each request, each kind in one call",
            },
            Grows {
                what: What::Tallies,
                each: 2,
                why: "the verdicts at each head, and what each reviewer has still to read",
            },
        ],
        again: &[Grows {
            what: What::Looks,
            each: 1,
            why: "who has which seat is read from the logs in each pass",
        }],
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
        again: &[STAMP],
    },
    Line {
        of: "openers",
        first: &[
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
            STAMP,
        ],
        again: &[STAMP],
    },
    Line {
        of: "published",
        first: &[
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
            STAMP,
        ],
        again: &[STAMP],
    },
    Line {
        of: "runs-over",
        first: &[
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
            STAMP,
        ],
        again: &[STAMP],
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
        again: &[STAMP],
    },
    Line {
        of: "resolved",
        first: &[
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
            STAMP,
        ],
        again: &[],
    },
    Line {
        of: "rowfree",
        first: &[
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
            STAMP,
        ],
        again: &[STAMP],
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
        of: "unseated",
        first: &[LOG, STAMP, TALLY],
        // One that was judged is not gone through.
        again: &[TALLY],
    },
    Line {
        of: "store-link",
        first: &[],
        again: &[],
    },
    Line {
        of: "piece-asks",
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
        again: &[STAMP],
    },
    Line {
        of: "weekly",
        first: &[LOG, STAMP],
        again: &[],
    },
    Line {
        of: "closed places",
        first: &[],
        again: &[],
    },
    Line {
        of: "disk-space",
        first: &[],
        again: &[],
    },
    Line {
        of: "github-calls",
        first: &[],
        again: &[],
    },
    Line {
        of: "lost-page-entries",
        first: &[],
        again: &[],
    },
    Line {
        of: "own-login",
        first: &[],
        again: &[],
    },
    Line {
        of: "passed-keys",
        first: &[],
        again: &[],
    },
    Line {
        of: "runs",
        first: &[],
        again: &[],
    },
    Line {
        of: "starts",
        first: &[],
        again: &[],
    },
    Line {
        of: "crowded",
        first: &[
            STAMP,
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log once, and the plan of each open request while more are open than may be",
            },
            Grows {
                what: What::Asked,
                each: 1,
                why: "the checks of each open request, in one call, while more are open than may be",
            },
        ],
        again: &[],
    },
    Line {
        of: "selfmerge",
        first: &[
            Grows {
                what: What::Calls,
                each: 3,
                why: "breach: the files of each request, its reviews and who touched it are asked for one by one",
            },
            Grows {
                what: What::Asked,
                each: 5,
                why: "the same, and the checks of 25 requests and the state of 5, each in one call",
            },
            Grows {
                what: What::Looks,
                each: 4,
                why: "breach: each judgement asks four times for the time of each task's log",
            },
            TALLY,
        ],
        again: &[],
    },
    Line {
        of: "offers",
        first: &[
            LOG,
            STAMP,
            Grows {
                what: What::Asked,
                each: 1,
                why: "the head of each merge line, all in one call",
            },
        ],
        again: &[],
    },
];

/// The duties without a line, each with why: one that gets its line leaves.
const UNMEASURED: &[(&str, &str)] = &[
    ("alerts", "it reads the alerts of a cluster"),
    (
        "callers-index",
        "it asks for the runs of a workflow, which the tests' company has none of",
    ),
    (
        "company-checks",
        "it starts the programs that the settings name",
    ),
    ("conflicts", "git tries each merge in a clone"),
    ("costs", "it reads the hours that a version served"),
    ("daily", "it reads the numbers of a cluster"),
    ("cache-ends", "it reads transcripts"),
    ("dayreader", "it reads transcripts"),
    (
        "deploys",
        "it asks for the runs of a workflow, which the tests' company has none of",
    ),
    (
        "design-asks",
        "it starts a claude for each request that waits for an answer",
    ),
    (
        "disk-clean",
        "it reads the disk's folders, whatever tasks there are",
    ),
    (
        "exchange",
        "it looks at the chats whose next piece begins, and at the few exchanges under way",
    ),
    ("fence-tests", "it reads one file and starts a program"),
    (
        "finished-folders",
        "it reads the disk's folders, whatever tasks there are; GitHub is asked once for all of a repository",
    ),
    (
        "first-looks",
        "its judge stands in `co-cli`, out of reach of the tests that count; it judges each request once",
    ),
    (
        "follow-main",
        "it asks git in the main checkout, and GitHub once for all new commits",
    ),
    (
        "content-seats",
        "it stands in `co-cli`, out of reach of the tests that count; a head it read is not asked for again",
    ),
    (
        "draft-reviews",
        "it stands in `co-cli`, out of reach of the tests that count; it reads the forms of the members",
    ),
    (
        "hosted-ends",
        "it asks GitHub for the runs that wait for its Mac, whatever tasks there are",
    ),
    (
        "guard-runs",
        "it stands in `co-cli`, out of reach of the tests that count; git reads each request once",
    ),
    (
        "idle-lints",
        "it stands in `co-cli`, out of reach of the tests that count",
    ),
    (
        "launchers",
        "it asks launchd for each member of another harness, whatever tasks there are",
    ),
    ("lint-gaps", "it reads what the lints said, in memory"),
    ("lints", "git reads each change in a copy"),
    (
        "left-branches",
        "it asks git for the branches that runs pushed, whatever tasks there are",
    ),
    (
        "left-copies",
        "it lists the folder of the copies that runs start over, whatever tasks there are",
    ),
    (
        "left-free",
        "it stands in `co-cli`, out of reach of the tests that count",
    ),
    (
        "lock-gaps",
        "it goes through the places that a machine closes",
    ),
    ("locked sessions", "it reads the sessions' own records"),
    (
        "memory-described",
        "it stands in `co-cli`, out of reach of the tests that count; a text that was described is not asked about again",
    ),
    (
        "note-sources",
        "it grows with the notes, which the tests' company has none of",
    ),
    ("off-role", "it reads transcripts"),
    ("old-rehearsals", "it lists the folder of the rehearsals"),
    (
        "old-settings",
        "it reads one file, and what the hooks told the daemon",
    ),
    ("power", "it asks the machine for its battery"),
    (
        "recordings",
        "it reads the queue and two folders for each repository in work, and asks git where one of these or main moved, whatever tasks there are",
    ),
    (
        "request-reads",
        "it reads what the last look at GitHub left in memory",
    ),
    ("safeguards", "it reads transcripts"),
    (
        "slow-builds",
        "it reads the staff's log and one file, however many tasks there are",
    ),
    (
        "stuck",
        "it reads the sessions' own records, and the transcript of a member at a question",
    ),
    ("toolless", "it reads transcripts"),
    ("train", "it reads one file and starts a program"),
    ("trials", "it reads the settings, whatever tasks there are"),
    (
        "unbuilt",
        "it reads one small file for each open request, whatever tasks there are",
    ),
    (
        "unread-rows",
        "it reads the plans and the decisions anew only after one of them changed",
    ),
    ("unmerged", "it reads nothing and turns one switch off"),
    ("watches", "it starts the programs that the settings name"),
    (
        "weekly-pace",
        "it reads what the accounts used, out of transcripts",
    ),
];

/// What is wrong with the lists above, where `duties` are all that the daemon may run: a duty in none of them or in
/// both, or a name that no duty has.
pub fn unlisted<'d>(duties: impl IntoIterator<Item = &'d str>) -> Vec<String> {
    let duties: Vec<&str> = duties.into_iter().collect();
    let measured = |name: &str| LINES.iter().any(|line| line.of == name);
    let excused = |name: &str| UNMEASURED.iter().any(|(duty, _)| *duty == name);
    let mut faults = Vec::new();
    for name in &duties {
        match (measured(name), excused(name)) {
            (false, false) => faults.push(format!(
                "the duty `{name}` has no line in co_fixtures::cost::lines, nor a reason there"
            )),
            (true, true) => faults.push(format!("the duty `{name}` has a line and still counts as unmeasured")),
            _ => {}
        }
    }
    let gone = UNMEASURED
        .iter()
        .map(|(name, _)| name)
        .filter(|name| !duties.contains(name));
    faults.extend(gone.map(|name| format!("no duty is called `{name}`")));
    faults
}
