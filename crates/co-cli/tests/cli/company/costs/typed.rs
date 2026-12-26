//! The command lines that are counted, each with what it may ask for, and the commands without one.

use co_fixtures::cost::{Grows, Line, What};

/// A command line as a member types it, and what it may ask for.
pub(super) struct Typed {
    /// The member's key.
    pub(super) by: &'static str,
    /// What follows `co`, as a shell reads it; `$TASK` is a task with a request, `$PR`.
    pub(super) args: &'static str,
    /// Its standard input.
    pub(super) input: &'static str,
    /// What it may ask for.
    pub(super) line: Line,
}

/// A command that the daemon answers, and what it asks of the daemon, by route.
pub(super) struct Asks {
    /// The member's key.
    pub(super) by: &'static str,
    /// What follows `co`, as in [`Typed::args`].
    pub(super) args: &'static str,
    /// The routes, in order.
    pub(super) routes: &'static [&'static str],
}

const fn typed(by: &'static str, args: &'static str) -> Typed {
    Typed {
        by,
        args,
        input: "",
        line: Line {
            of: args,
            first: &[],
            again: &[],
        },
    }
}

const fn asks(by: &'static str, args: &'static str, routes: &'static [&'static str]) -> Asks {
    Asks { by, args, routes }
}

impl Typed {
    /// The same, given `input`.
    const fn given(self, input: &'static str) -> Typed {
        Typed { input, ..self }
    }

    /// The same, which may ask for `may` each time: a command is a program of its own and keeps nothing in memory.
    const fn may(self, may: &'static [Grows]) -> Typed {
        let line = Line {
            first: may,
            again: may,
            ..self.line
        };
        Typed { line, ..self }
    }

    /// The same, which may ask for `again` in place of that when it is typed once more.
    const fn then(self, again: &'static [Grows]) -> Typed {
        let line = Line { again, ..self.line };
        Typed { line, ..self }
    }
}

const fn grows(what: What, each: u64, why: &'static str) -> Grows {
    Grows { what, each, why }
}

/// The files of the task that it names, and those of the company: as many at each size.
const NAMED: Grows = grows(
    What::Files,
    0,
    "the named task's files, the staff's and the decisions' log",
);
const LOGS: Grows = grows(What::Files, 1, "each task's log");
const PLANS: Grows = grows(What::Files, 2, "each task's log and plan");
const STAMPS: Grows = grows(What::Looks, 1, "the time of each task's log");
const STAMPS_TWICE: Grows = grows(
    What::Looks,
    2,
    "breach: the time of each task's log is asked for twice in one command",
);
const NAME_AND_ADDRESS: Grows = grows(
    What::Programs,
    0,
    "git tells the user's name and address, which may change",
);

/// Claude Code's input for `co hook post` after a call of the shell.
const POST: &str = r#"{"session_id":"claude-developer","hook_event_name":"PostToolUse","tool_name":"Bash","tool_use_id":"toolu_1","cwd":"/tmp","transcript_path":"$TRANSCRIPT","tool_input":{"command":"ls"},"tool_response":{"stdout":"a"}}"#;
const PROMPT: &str = r#"{"session_id":"claude-developer","hook_event_name":"UserPromptSubmit","transcript_path":"$TRANSCRIPT","prompt":"go on"}"#;
const WRITE: &str = r#"{"session_id":"claude-developer","hook_event_name":"PreToolUse","tool_name":"Bash","cwd":"/tmp","transcript_path":"$TRANSCRIPT","tool_input":{"command":"ls"}}"#;
const BUILDS: &str = r#"{"session_id":"claude-developer","hook_event_name":"PreToolUse","tool_name":"Bash","cwd":"/tmp","transcript_path":"$TRANSCRIPT","tool_input":{"command":"cargo test --workspace"}}"#;
const FAILED: &str = r#"{"session_id":"claude-developer","hook_event_name":"PostToolUseFailure","tool_name":"Bash","cwd":"/tmp","transcript_path":"$TRANSCRIPT","tool_input":{"command":"ls"},"error":"Exit code 1\nno"}"#;
const START: &str = r#"{"session_id":"claude-developer","hook_event_name":"SessionStart","source":"startup"}"#;
const STOP: &str = r#"{"session_id":"claude-developer","hook_event_name":"Stop","stop_hook_active":false,"transcript_path":"$TRANSCRIPT"}"#;

/// The command lines counted, those that run most often first. They run in this order over one store.
pub(super) const TYPED: &[Typed] = &[
    typed("developer", "hook post").given(POST),
    typed("developer", "hook write").given(WRITE),
    typed("developer", "hook write").given(BUILDS),
    typed("developer", "hook prompt").given(PROMPT),
    typed("developer", "hook failed").given(FAILED),
    typed("developer", "hook stop").given(STOP),
    typed("developer", "roles hook").given(START).may(&[grows(
        What::Programs,
        0,
        "git brings the pinned texts, and lists them",
    )]),
    typed("developer", "hook settings"),
    typed("developer", "hook clones"),
    typed("developer", "msg read M-0001"),
    typed("developer", "msg show M-0001"),
    typed("developer", "msg taken M-0001"),
    typed("developer", "msg send local_manager --notice --body-file -").given("hello"),
    typed("manager", "assign --name team-lead $TASK team-lead local_team-lead").may(&[NAMED]),
    typed("manager", "unassign $TASK team-lead").may(&[NAMED]),
    typed("manager", "assign --name team-lead $TASK team-lead local_team-lead").may(&[NAMED]),
    typed("developer", "next").may(&[PLANS, STAMPS]),
    typed("developer", "queue").may(&[LOGS, STAMPS]),
    typed("developer", "order").may(&[LOGS, STAMPS]),
    typed("developer", "order --all").may(&[PLANS, STAMPS]),
    typed("developer", "order $TASK").may(&[NAMED]),
    typed("developer", "task show $TASK").may(&[LOGS, STAMPS_TWICE]),
    typed("developer", "task quiet").may(&[PLANS, STAMPS]),
    typed("developer", "pr link $TASK $PR").may(&[PLANS, STAMPS_TWICE]),
    typed("team-lead", "pr tag $PR security").may(&[LOGS, STAMPS]),
    typed("developer", "run list"),
    typed("developer", "take $TASK Bar")
        .may(&[
            PLANS,
            grows(
                What::Looks,
                4,
                "breach: the time of each task's log is asked for four times in one take",
            ),
        ])
        .then(&[
            PLANS,
            grows(
                What::Looks,
                3,
                "breach: the time of each task's log is asked for three times before the take is refused",
            ),
        ]),
    typed(
        "developer",
        "finish $TASK Bar --result https://example.org/left --seen 'the page there: it opens' --part 1=done",
    )
    .may(&[
        grows(
            What::Files,
            4,
            "each task's log and plan, and both again as the last commit has them, by which free rows are offered",
        ),
        grows(
            What::Looks,
            3,
            "the time of each task's log: before the write, inside it, and for the post-finish last-row write",
        ),
    ])
    .then(&[NAMED]),
    typed("team-lead", "plan row --set points=2 $TASK/Menu")
        .may(&[LOGS, STAMPS])
        .then(&[NAMED]),
    typed("developer", "plan steps $TASK/Menu").may(&[NAMED]),
    typed("developer", "decision list $TASK").may(&[NAMED]),
    typed("developer", "recall what is a page")
        .may(&[grows(What::Files, 6, "each file of each task is searched"), STAMPS]),
    typed("developer", "tell $TASK --body-file -")
        .given("hello")
        .may(&[NAMED]),
    typed("developer", "gripe slow").may(&[NAMED]),
    typed("developer", "gripes").may(&[NAMED]),
    typed("manager", "gripes end --no 'it is quick' G-0001").may(&[NAMED]),
    typed("developer", "note moment"),
    typed("developer", "cut").may(&[LOGS, STAMPS]),
    typed("developer", "wait list"),
    typed("developer", "knowledge load"),
    typed("developer", "knowledge check"),
    typed("developer", "knowledge pairs"),
    typed("developer", "usage --prices"),
    typed("developer", "harness usage").may(&[NAMED]),
    typed("developer", "names text").given("hello").may(&[NAME_AND_ADDRESS]),
    typed("developer", "names tree .").may(&[NAME_AND_ADDRESS]),
    typed("developer", "shims"),
    typed("manager", "task repos $TASK add ada/other").may(&[NAMED]),
    typed("manager", "task title $TASK Page").may(&[NAMED]),
    typed("manager", "task needed --because used $TASK").may(&[NAMED]),
    typed("manager", "task move $TASK now").may(&[LOGS, STAMPS]),
    typed("manager", "task release $TASK").may(&[NAMED]),
    typed("manager", "remind add 2027-01-02 look").may(&[LOGS, STAMPS]),
    typed("manager", "remind move R-0001 2027-01-03").may(&[LOGS, STAMPS]),
    typed("manager", "remind done R-0001").may(&[LOGS, STAMPS]),
    typed("manager", "order set --base 0 --at 1 $TASK/Menu")
        .may(&[PLANS, STAMPS])
        .then(&[NAMED]),
    typed("manager", "order unset --base 1 $TASK/Menu")
        .may(&[PLANS, STAMPS])
        .then(&[NAMED]),
    typed("manager", "staff hire --name dev-7 local_dev-7 developer").may(&[LOGS, STAMPS]),
    typed("manager", "staff fire dev-7").may(&[LOGS, STAMPS]),
];

/// The commands that the daemon answers: each asks once by each of its routes and reads nothing itself.
pub(super) const ASKS: &[Asks] = &[
    asks("developer", "msg inbox", &["msg.inbox"]),
    asks("developer", "msg unread", &["msg.inbox"]),
    asks("developer", "msg list word", &["msg.find"]),
    asks("developer", "msg prompt", &["msg.prompt"]),
    asks("developer", "take", &["queue.open", "rows.free"]),
    asks("developer", "task list", &["store.board"]),
    asks("developer", "staff list", &["staff.list"]),
    asks("developer", "wait show 1", &["wait.list"]),
    asks("developer", "pr hold --reason no $PR", &["pr.hold"]),
    asks("developer", "pr unhold $PR", &["queue.open", "pr.unhold"]),
    asks(
        "developer",
        "ask --why 'it is' $TASK/Menu 'which paper'",
        &["question.ask"],
    ),
    asks(
        "developer",
        "block --why 'it is' $TASK/Menu 'which paper'",
        &["question.ask"],
    ),
    asks("manager", "page list", &["sign_in.list"]),
    asks("developer", "docker done $TASK", &["docker.done"]),
];

/// The commands without a line: one that gets its line leaves, and none comes in. `disk` can get none: what it reads
/// depends on the programs that run beside it. `staff card` and `task new` ask the repository that holds the program's
/// tables for its main, so what they need is there in one checkout and not in another.
pub(super) const UNMEASURED: &[&str] = &[
    "agent",
    "answer",
    "callers keep",
    "callers of",
    "callers traces",
    "cargo",
    "claude",
    "commands",
    "costs",
    "daemon",
    "decision add",
    "decision confirm",
    "decision end",
    "decision fix",
    "decision show",
    "decision sort",
    "decision work",
    "disk",
    "docker extend",
    "docker hold",
    "forge",
    "gh-app gh",
    "gh-app git-credential",
    "git",
    "github",
    "handover",
    "harness run",
    "hook triggers",
    "leave",
    "lock",
    "memory learned",
    "memory look",
    "memory propose",
    "memory read",
    "msg gate",
    "msg hand",
    "msg move",
    "msg park",
    "msg ring",
    "msg wait",
    "names push",
    "needs",
    "note end",
    "note recheck",
    "page add",
    "page close",
    "page door",
    "page live",
    "page reopen",
    "page secret",
    "page take-new",
    "page take-off",
    "playwright",
    "pr diff",
    "pr halves",
    "pr join",
    "pr merge",
    "pr state",
    "pr take",
    "prs",
    "publish",
    "resolve",
    "roles brief",
    "roles card",
    "roles check",
    "roles gen",
    "roles release",
    "roles review",
    "roles show",
    "roles sync",
    "route",
    "run add",
    "run again",
    "run call",
    "run hold",
    "run out",
    "run stop",
    "run turn",
    "self-merge hand",
    "self-merge list",
    "self-merge off",
    "self-merge on",
    "self-merge try",
    "settings acts",
    "settings check",
    "settings lay",
    "settings web",
    "slack drop",
    "slack forget",
    "slack key",
    "slack look",
    "slack say",
    "staff card",
    "staff hold",
    "staff let",
    "staff lift",
    "staff quiet",
    "step",
    "task copy",
    "task keep-back",
    "task merges",
    "task new",
    "timeout",
    "update duties",
    "update fetch",
    "update try",
    "verdict",
    "version",
    "wait add",
    "wait done",
    "wait edit",
    "webhook",
    "word show",
];
