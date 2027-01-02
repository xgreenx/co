//! The command lines that are counted, each with what it may ask for, and the commands without one.

use co_fixtures::cost::{
    Grows,
    Line,
    What,
};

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
    /// Its standard input.
    pub(super) input: &'static str,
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

const fn asks(
    by: &'static str,
    args: &'static str,
    routes: &'static [&'static str],
) -> Asks {
    Asks {
        by,
        args,
        input: "",
        routes,
    }
}

impl Asks {
    /// The same, given `input`.
    const fn given(self, input: &'static str) -> Asks {
        Asks { input, ..self }
    }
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
const ASKED_OF_GITHUB: Grows = grows(
    What::Calls,
    0,
    "GitHub tells what the daemon does not keep of the request",
);
const GH_AND_GIT: Grows = grows(
    What::Programs,
    0,
    "gh, for each call, and git, which tells what the clone holds",
);
const VERDICTS: Grows = grows(
    What::Tallies,
    0,
    "the verdicts on the request named, or on those of the task named",
);
const NAME_AND_ADDRESS: Grows = grows(
    What::Programs,
    0,
    "git tells the user's name and address, which may change",
);

/// Claude Code's input for `co hook post` after a call of the shell.
const POST: &str = r#"{"session_id":"claude-developer","hook_event_name":"PostToolUse","tool_name":"Bash","tool_use_id":"toolu_1","cwd":"/tmp","transcript_path":"$TRANSCRIPT","tool_input":{"command":"ls"},"tool_response":{"stdout":"a"}}"#;
const PROMPT: &str = r#"{"session_id":"claude-developer","hook_event_name":"UserPromptSubmit","transcript_path":"$TRANSCRIPT","prompt":"go on"}"#;
/// A file tool's write into a memory folder, the one call for which the hook reads a setting.
const WRITE: &str = r#"{"session_id":"claude-developer","hook_event_name":"PreToolUse","tool_name":"Write","cwd":"/tmp","transcript_path":"$TRANSCRIPT","tool_input":{"file_path":"~/.claude/projects/a/memory/b.md","content":"a"}}"#;
const FAILED: &str = r#"{"session_id":"claude-developer","hook_event_name":"PostToolUseFailure","tool_name":"Bash","cwd":"/tmp","transcript_path":"$TRANSCRIPT","tool_input":{"command":"ls"},"error":"Exit code 1\nno"}"#;
const START: &str = r#"{"session_id":"claude-developer","hook_event_name":"SessionStart","source":"startup"}"#;
const STOP: &str = r#"{"session_id":"claude-developer","hook_event_name":"Stop","stop_hook_active":false,"transcript_path":"$TRANSCRIPT"}"#;
const COMPACT: &str = r#"{"session_id":"claude-developer","hook_event_name":"PreCompact","trigger":"auto","transcript_path":"$TRANSCRIPT"}"#;

/// What git gives its hook before a push of a new branch.
const PUSHED: &str = "refs/heads/the-page $HEAD refs/heads/the-page 0000000000000000000000000000000000000000\n";

/// The command lines counted, those that run most often first. They run in this order over one store.
pub(super) const TYPED: &[Typed] = &[
    typed("developer", "hook post").given(POST),
    typed("developer", "hook write").given(WRITE),
    typed("developer", "hook prompt").given(PROMPT),
    typed("developer", "hook failed").given(FAILED),
    typed("developer", "hook stop").given(STOP),
    typed("developer", "roles hook").given(START).may(&[grows(
        What::Programs,
        0,
        "git brings the pinned texts, and lists them",
    )]),
    typed("developer", "hook compact").given(COMPACT),
    typed("developer", "hook settings"),
    typed("developer", "hook clones"),
    typed("developer", "msg read M-0001"),
    typed("developer", "msg show M-0001"),
    typed("developer", "msg taken M-0001"),
    typed("developer", "msg send local_manager --notice --body-file -").given("hello"),
    typed("manager", "assign --name team-lead $TASK team-lead local_team-lead").may(&[NAMED]),
    typed("manager", "unassign $TASK team-lead").may(&[NAMED]),
    typed("manager", "assign --name team-lead $TASK team-lead local_team-lead").may(&[NAMED]),
    typed("developer", "next").may(&[LOGS, STAMPS]),
    typed("developer", "queue").may(&[LOGS, STAMPS]),
    typed("developer", "order").may(&[LOGS, STAMPS]),
    typed("developer", "order --all").may(&[PLANS, STAMPS]),
    typed("developer", "order $TASK").may(&[PLANS, STAMPS]),
    typed("developer", "task show $TASK").may(&[LOGS, STAMPS]),
    typed("developer", "task quiet").may(&[PLANS, STAMPS]),
    typed("developer", "pr link $TASK $PR").may(&[NAMED]),
    typed("developer", "change open $TASK --body-file -")
        .given("The brakes hold on a wet road.")
        .may(&[
            PLANS,
            grows(
                What::Looks,
                2,
                "the time of each task's log: for the number that is next, and for the row that it takes",
            ),
            VERDICTS,
            GH_AND_GIT,
        ])
        .then(&[LOGS, STAMPS, VERDICTS, GH_AND_GIT]),
    typed("developer", "look built $TASK Menu $TASK/Bar || [ $? = 1 ]").may(&[NAMED]),
    typed("developer", "pr says $PR --waits main").may(&[ASKED_OF_GITHUB, GH_AND_GIT]),
    // It writes the blank form, which names the row; typed again, it is refused for the gaps.
    typed("developer", "pr hand $PR")
        .may(&[LOGS, STAMPS, ASKED_OF_GITHUB, GH_AND_GIT])
        .then(&[NAMED, ASKED_OF_GITHUB, GH_AND_GIT]),
    typed("team-lead", "pr tag $PR security").may(&[LOGS, STAMPS]),
    typed("team-lead", "pr helped $PR mended --took 10m").may(&[LOGS, STAMPS]),
    typed("manager", "pr hand-up $PR why").may(&[LOGS, STAMPS]),
    // It ends with 1: no lint of the company runs.
    typed("team-lead", "pr pass $PR --file a/b.rs --because no || [ $? = 1 ]")
        .may(&[LOGS, STAMPS, ASKED_OF_GITHUB, GH_AND_GIT]),
    typed("developer", "run list"),
    // It ends with 1: no run is kept there.
    typed("developer", "run show 1 || [ $? = 1 ]"),
    // It ends with 1: no run is kept there.
    typed("developer", "run mend 1 || [ $? = 1 ]").may(&[grows(
        What::Files,
        0,
        "the staff's log, which names who asks",
    )]),
    typed("developer", "take $TASK Bar")
        .may(&[PLANS, STAMPS])
        .then(&[NAMED]),
    // It ends with 1: the row builds no point of the owner.
    typed("developer", "point $TASK Bar 'P-0001.1=as asked' || [ $? = 1 ]").may(&[NAMED]),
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
        .may(&[PLANS, STAMPS])
        .then(&[NAMED]),
    typed("developer", "plan steps $TASK/Menu").may(&[NAMED]),
    typed("developer", "decision list $TASK").may(&[NAMED]),
    typed("developer", "recall what is a page")
        .may(&[grows(What::Files, 5, "each file of each task is searched"), STAMPS]),
    typed("developer", "tell $TASK --body-file -")
        .given("hello")
        .may(&[NAMED]),
    typed("developer", "findings known").may(&[LOGS, STAMPS]),
    typed("developer", "findings known --weeks").may(&[LOGS, STAMPS]),
    typed("developer", "gripe slow").may(&[NAMED]),
    typed("developer", "gripes").may(&[NAMED]),
    typed("manager", "gripes end --no 'it is quick' G-0001").may(&[NAMED]),
    typed("manager", "decision none .tasks/$TASK/intake.md:1 --because question").may(&[NAMED]),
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
    typed("manager", "task thread T-0002/Menu").may(&[NAMED]),
    typed("developer", "research new wallet"),
    typed("developer", "research run wallet || [ $? = 1 ]"),
    typed("developer", "research show wallet || [ $? = 1 ]"),
    typed("developer", "research agree wallet --dollars 1 || [ $? = 1 ]"),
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
    typed("manager", "staff persona dev-7 --body-file -")
        .given("You test first.")
        .may(&[LOGS, STAMPS]),
    typed("manager", "staff rest dev-7 --because sick").may(&[LOGS, STAMPS]),
    typed("manager", "staff rest dev-7 --end").may(&[LOGS, STAMPS]),
    typed("manager", "staff size full").may(&[LOGS, STAMPS]),
    typed("manager", "staff fire dev-7").may(&[LOGS, STAMPS]),
    typed("developer", "pr state $PR").may(&[LOGS, STAMPS_TWICE, VERDICTS, ASKED_OF_GITHUB, GH_AND_GIT]),
    typed("architect", "pr diff $PR").may(&[LOGS, STAMPS_TWICE, ASKED_OF_GITHUB, GH_AND_GIT]),
    typed("developer", "pr words $PR").may(&[ASKED_OF_GITHUB, GH_AND_GIT]),
    // It ends with 1: no daemon answers it.
    typed("team-lead", "pr theirs || [ $? = 1 ]"),
    // It ends with 1: a member opened the request.
    typed("team-lead", "pr reply $PR || [ $? = 1 ]").may(&[LOGS, STAMPS]),
    typed("architect", "verdict $TASK $PR --sha $HEAD --findings $REVIEW").may(&[
        LOGS,
        grows(
            What::Looks,
            5,
            "breach: the time of each task's log is asked for five times in one verdict",
        ),
        VERDICTS,
        ASKED_OF_GITHUB,
        GH_AND_GIT,
    ]),
    typed("developer", "names push public").given(PUSHED).may(&[grows(
        What::Programs,
        0,
        "git tells the commits that go out and their texts",
    )]),
    // The sample's settings turn no lint on, so nothing is asked about the change.
    typed("developer", "callers lints --since HEAD~1"),
    typed("developer", "callers uses --since HEAD~1").may(&[grows(
        What::Programs,
        0,
        "git tells what the change does and who uses its names",
    )]),
    // It ends with 1: no commit of the clone has an index.
    typed("developer", "code start || [ $? = 1 ]").may(&[grows(
        What::Programs,
        0,
        "git names the last commit, whose index is looked for",
    )]),
    // It ends with 2: no build left facts of a commit of the clone.
    typed("developer", "check || [ $? = 2 ]")
        .given("check it stops\nfind  call of stop\nmust  in start\n")
        .may(&[grows(
            What::Programs,
            0,
            "git names the last commit, whose facts are looked for",
        )]),
    typed("developer", "commands"),
    typed("developer", "unreleased"),
    typed("developer", "free-functions")
        .given(r#"{"lints":[],"bounds":{"lines":200,"words":50},"files":[]}"#),
    typed("developer", "carried-clippy"),
    typed("developer", "settings acts ."),
    // It ends with 3: the sample's settings ask nothing about the ways to a change.
    typed("developer", "settings project || [ $? = 3 ]").then(&[grows(
        What::Programs,
        0,
        "git tells whether the clone holds Rust",
    )]),
    typed("developer", "github"),
    typed("developer", "take T-0003 Bar")
        .may(&[PLANS, STAMPS])
        .then(&[NAMED]),
    typed("developer", "summary T-0003 Bar --body-file -")
        .given("The bar is built.")
        .may(&[NAMED]),
    typed(
        "developer",
        "leave --why w --done d --left l --tried t --known k --changes none --no-clone T-0003/Bar 'Which docs?'",
    )
    .may(&[PLANS])
    .then(&[NAMED]),
    typed("manager", "task keep-back $TASK").may(&[NAMED, VERDICTS]),
    typed("manager", "task merges $TASK off").may(&[NAMED]),
    typed("manager", "staff quiet on").may(&[LOGS, STAMPS]),
];

/// What git asks its credential helper before a push.
const LOGIN: &str = "protocol=https\nhost=github.com\npath=ada/company.git\n";

/// The commands that the daemon answers: each asks once by each of its routes and reads nothing itself.
pub(super) const ASKS: &[Asks] = &[
    asks("developer", "msg inbox", &["msg.inbox"]),
    asks("developer", "msg unread", &["msg.inbox"]),
    asks("developer", "msg list word", &["msg.find"]),
    asks("developer", "msg prompt", &["msg.prompt"]),
    asks(
        "developer",
        "msg shortened c-1 --after 40000",
        &["member.shortened"],
    ),
    asks("developer", "msg relaid c-1", &["member.relaid"]),
    asks("developer", "msg taken M-0001", &["msg.taken"]),
    asks(
        "developer",
        "msg send local_manager --notice --body-file -",
        &["msg.send"],
    ),
    asks(
        "developer",
        "msg send local_manager --re M-0001 --body-file -",
        &["queue.resolve"],
    ),
    asks("developer", "take", &["queue.open", "rows.free"]),
    asks("developer", "task list", &["store.board"]),
    asks("developer", "staff list", &["staff.list"]),
    asks("developer", "staff overview", &["staff.overview"]),
    asks("developer", "wait show 1", &["wait.list"]),
    asks(
        "developer",
        "findings known --row",
        &["queue.open", "findings.row"],
    ),
    asks("developer", "pr first oven --because main", &["pr.first"]),
    asks("developer", "pr apart oven --because main", &["pr.apart"]),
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
    asks("developer", "slack ask --file /dev/stdin", &["slack.basis"])
        .given("[[question]]\ntext = \"Why?\"\n"),
    asks("developer", "docker done $TASK", &["docker.done"]),
    asks("developer", "aws session test", &["aws.session"]),
    asks("developer", "gh-app git-credential get", &["gh.token"]).given(LOGIN),
    asks(
        "developer",
        "pr state $PR",
        &["pr.state", "pr.settings", "calls.read", "pr.place"],
    ),
    asks("developer", "prs --json", &["prs.read"])
        .given(r#"{"prs":["https://github.com/ada/company/pull/100"]}"#),
    asks("developer", "pr take", &["calls.take"]),
    asks(
        "developer",
        "start developer -- /usr/bin/true",
        &["staff.start"],
    ),
    asks("developer", "pr leave $PR", &["calls.leave"]),
    asks("developer", "change take", &["calls.take"]),
    asks("developer", "change leave C-0001", &["calls.leave"]),
    asks(
        "developer",
        "change merge C-0001",
        &["queue.open", "change.merge"],
    ),
    asks(
        "developer",
        "self-merge try $PR",
        &["self_merge.look", "self_merge.standing"],
    ),
    asks("developer", "word show W-0001", &["word.show"]),
    asks("developer", "slack thread S-0007", &["slack.thread"]),
    asks("developer", "answer Q-0001 yes", &["question.answer"]),
    asks("developer", "docker extend $TASK", &["docker.extend"]),
    asks(
        "developer",
        "docker hold --because b $TASK",
        &["docker.look"],
    ),
    asks("manager", "page add K7P4-Q2MX", &["sign_in.enroll"]),
    asks("manager", "page close", &["sign_in.close"]),
    asks("manager", "page reopen", &["sign_in.reopen"]),
    asks("manager", "page take-new", &["sign_in.take_new"]),
    asks("manager", "page take-off 1", &["sign_in.take_off"]),
    asks("developer", "msg wait", &["msg.wait"]),
    asks(
        "developer",
        "msg park --until M-0002 --reason r M-0001",
        &["queue.resolve"],
    ),
    asks("manager", "msg gate on", &["queue.gate"]),
    asks("manager", "memory on", &["memory.switch"]),
    asks("developer", "memory off", &["memory.switch"]),
    asks("developer", "action T-0001/Menu", &["action.held"]),
    asks("developer", "wait add --recommend r look", &["wait.add"]),
    asks("developer", "wait done 1", &["wait.done"]),
    asks("developer", "wait edit --what look 1", &["wait.edit"]),
];

/// The commands without a line: one that gets its line leaves, and none comes in. `disk` can get none: what it reads
/// depends on the programs that run beside it. `staff card` and `task new` ask the repository that holds the program's
/// tables for its main, so what they need is there in one checkout and not in another. `pr merge`, `pr join` and the
/// others of `self-merge` refuse a copy of the store, `plan split` asks GitHub for a merge, `pr design` pushes a branch
/// there, and `run add` starts a run that outlives it. `init` runs before a company has settings, and so says no counts.
/// `git-ssh` and `run hand` start a program whose asks are its own. `yes` takes no run without a
/// terminal.
pub(super) const UNMEASURED: &[&str] = &[
    "agent",
    "callers keep",
    "callers make",
    "callers of",
    "callers tests",
    "callers traces",
    "callers unsorted",
    "claude",
    "costs",
    "daemon",
    "decision add",
    "decision confirm",
    "decision end",
    "decision fix",
    "decision show",
    "decision sort",
    "decision tie",
    "decision word",
    "decision work",
    "disk",
    "gh-app gh",
    "git",
    "git-ssh",
    "handover",
    "harness cli",
    "harness run",
    "hook bring",
    "hook brought",
    "hook triggers",
    "init",
    "kept-checks",
    "lock",
    "look fails",
    "look later",
    "memory learned",
    "memory encode",
    "memory fit",
    "memory look",
    "memory near",
    "memory propose",
    "memory read",
    "msg hand",
    "needs",
    "note end",
    "note recheck",
    "page door",
    "page live",
    "page secret",
    "plan split",
    "pr design",
    "pr join",
    "pr merge",
    "pr push",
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
    "run anew",
    "run call",
    "run hand",
    "run hold",
    "run out",
    "run stop",
    "run turn",
    "self-merge hand",
    "self-merge list",
    "self-merge off",
    "self-merge on",
    "server check",
    "server picked",
    "server prepare",
    "server run",
    "settings check",
    "settings lay",
    "settings stamp",
    "settings web",
    "shape ask",
    "shape not",
    "shape taken",
    "slack done",
    "slack drop",
    "slack forget",
    "slack key",
    "slack look",
    "slack say",
    "staff card",
    "staff hold",
    "staff let",
    "staff lift",
    "step",
    "task copy",
    "task new",
    "task repository",
    "timeout",
    "update duties",
    "update fetch",
    "update samples",
    "update try",
    "version",
    "webhook",
    "yes",
];
