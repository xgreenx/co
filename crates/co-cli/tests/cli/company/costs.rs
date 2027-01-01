//! What each command and each hook asks of GitHub and of the system, run as the program over 10 and over 300 tasks that
//! hold a request each. A command is typed twice in a row.
//!
//! [`TYPED`] has what each may ask for; a command that it leaves out is named in [`UNMEASURED`].

mod typed;

use std::{
    env,
    path::Path,
    thread,
};

use clap::CommandFactory as _;
use co_cli::Cli;
use co_core::{
    TakeSaid,
    Taken,
};
use co_fixtures::{
    Program as _,
    cost::{
        Cost,
        FEW,
        HoldsCosts as _,
        MANY,
    },
    github::Called,
    store,
    tasks::{
        AT,
        step,
    },
};
use co_messages::queue::{
    MergeLook,
    MergeLookRoute,
    OpenRoute,
};
use co_review::state::{
    Remembered,
    StateRoute,
};
use co_sys::Used;
use serde::de::IgnoredAny;

use self::typed::{
    ASKS,
    TYPED,
    UNMEASURED,
};
use super::*;

/// The folder of the clone beside the programs.
const CLONE: &str = "clone";
/// The folder beside them that holds a file for each call of `gh` and `git`, named by its process.
const CALLS: &str = "calls";
/// The file of a review, beside them.
const REVIEW: &str = "review.json";
/// A review that finds nothing.
const FINDS_NOTHING: &str = r#"{"decision":"approve","read":"whole","findings":[],"components":[{"name":"callers","held":true,"why":"none changed", "shown": ["a.rs:1"]}]}"#;
/// The line that `co` logs as it ends, before its counts.
const ASKED: &str = "what the command asked of the system ";
/// How the kernel names the bytes that a process and those it waited for read.
const READ: &str = "rchar: ";
/// How many bytes more for one task more go unnamed: numbers and names that grow by a digit.
const UNNAMED: u64 = 64;

/// The plan of each task.
const ROWS: &str = "| task | owner | files | points | after | state |\n|---|---|---|---|---|---|\n\
| Menu: the page | developer (took) | company: a | 1 | | open |\n\
| Bar: the bar | free (developer) | company: b | 1 | | open |\n";

/// A company at work: its members, and tasks with a row at work and a request.
struct Firm {
    case: Case,
    /// The programs `gh` and `git`, which write down each call.
    programs: TempDir,
    path: OsString,
    transcript: String,
    /// The head of each request.
    head: String,
}

/// A run of a command.
struct Counted {
    ran: Ran,
    /// Whether it said what it asked for.
    said: bool,
    cost: Cost,
    /// The bytes that it and its programs read; none where the kernel does not say.
    read: Option<u64>,
    /// The calls of `gh` and `git`, in no order.
    calls: Vec<String>,
}

/// What `gh` answers of each open request: one commit, `head`, on `base`.
struct GitHubAnswers<'a> {
    head: &'a str,
    base: &'a str,
}

impl GitHubAnswers<'_> {
    /// The shell lines that answer a call of `gh` from the files that this writes to `folder`; any other call fails.
    fn script(&self, folder: &Path) -> String {
        let viewed = r#"{"url":"$URL","headRefOid":"$HEAD","baseRefName":"main","baseRefOid":"$BASE","author":{"login":"ada"},"changedFiles":1,"state":"OPEN","headRefName":"the-page","isDraft":false}"#
            .replace("$URL", &format!("https://github.com/{REPO}/pull/100"));
        let files = r#"[{"filename":"a.txt","status":"modified","patch":"@@ -1 +1 @@\n-one\n+two","additions":1,"deletions":1,"changes":2}]"#;
        let compared = format!(
            r#"{{"status":"ahead","ahead_by":1,"behind_by":0,"files":{files},"merge_base_commit":{{"sha":"$BASE"}}}}"#
        );
        let answers = [
            ("view", "'pr view '*", viewed.as_str()),
            ("edit", "'pr edit '*", ""),
            ("compare", "'api repos/'*/compare/*", &compared),
            ("files", "'api '*/pulls/*/files*", files),
            (
                "graphql",
                "'api graphql '*",
                include_str!("costs/graphql.json"),
            ),
            (
                "text",
                "'api repos/'*/issues/100",
                r#"{"created_at":"2026-12-17T10:00:00Z","body":"Why it is."}"#,
            ),
            (
                "repository",
                "'api repos/'*",
                r#"{"default_branch":"main"}"#,
            ),
        ];
        let mut script = "case \"$*\" in\n".to_owned();
        for (name, call, answer) in answers {
            let file = folder.join(name);
            let answer = answer
                .replace("$HEAD", self.head)
                .replace("$BASE", self.base);
            fs::write(&file, answer).expect("an answer");
            script += &format!("{call}) cat '{}' ;;\n", file.display());
        }
        script + "*) exit 1 ;;\nesac"
    }
}

impl Firm {
    /// One with `size` tasks, and a conversation of ten long lines for each.
    fn of(size: usize) -> Firm {
        let case = Case::new();
        for role in ["manager", "developer", "team-lead", "architect"] {
            case.hire(role, role);
        }
        // A change of the developer needs a review by another one.
        case.hire("peer", "developer");
        let (manager, member) = (session("local_manager"), session("local_developer"));
        for number in 0..size {
            let task = case.folder.create("A page", &manager).id;
            fs::write(case.folder.root().join(&*task).join("plan.md"), ROWS)
                .expect("a plan");
            let url = format!("https://github.com/{REPO}/pull/{}", 100 + number);
            let taken = Taken {
                role: "developer".to_owned(),
                member: member.id.clone(),
                name: "developer".to_owned(),
                row: "Menu".to_owned(),
                repos: vec![REPO.to_owned()],
                word: None,
                leaves: None,
                said: TakeSaid::default(),
            };
            let row = PrRow {
                url: pull(&url).into(),
                row: "Menu".to_owned(),
                beside: Vec::new(),
            };
            for body in [
                step(Step::Execution, ""),
                taken.into(),
                linked(&url),
                row.into(),
            ] {
                case.folder
                    .append(&task, &member, body, None)
                    .expect("an event");
            }
        }
        // The owner's line in the intake of `$TASK` that `decision none` says holds no decision.
        let intake = format!("- **{}, 2026-12-18, chat:** \"Can it wait?\"\n", &*OWNER);
        fs::write(case.folder.root().join("T-0002").join("intake.md"), intake)
            .expect("an intake");
        case.folder
            .append("T-0002", &manager, chatted(None).into(), None)
            .expect("a message");
        let programs = TempDir::new().expect("a folder");
        fs::write(programs.path().join(REVIEW), FINDS_NOTHING).expect("a review");
        let [base, head] = Firm::commits(&programs.path().join(CLONE));
        let line = format!(
            "{{\"type\":\"user\",\"message\":\"{}\"}}\n",
            "x".repeat(1000)
        );
        let answer = r#"{"type":"assistant","message":{"usage":{"input_tokens":9}}}"#;
        let transcript = case.home.path().join("transcript.jsonl");
        fs::write(&transcript, format!("{}{answer}\n", line.repeat(10 * size)))
            .expect("a transcript");
        let real = env::var_os("PATH").unwrap_or_default();
        let git = env::split_paths(&real)
            .map(|at| at.join("git"))
            .find(|git| git.exists());
        let git = format!("exec '{}' \"$@\"", git.expect("a git").display());
        let gh = GitHubAnswers {
            head: &head,
            base: &base,
        };
        for (name, then) in [
            ("gh", gh.script(programs.path()).as_str()),
            ("git", git.as_str()),
        ] {
            let calls = programs.path().join(CALLS);
            // A file for each call: two go out at once, and a shell writes a long line in several parts.
            let script = format!(
                "#!/bin/sh\nprintf '%s' \"{name} $*\" > '{}'/$$\n{then}\n",
                calls.display()
            );
            programs
                .path()
                .join(name)
                .script(&script)
                .expect("a program");
        }
        let paths = iter::once(programs.path().to_owned()).chain(env::split_paths(&real));
        Firm {
            path: env::join_paths(paths).expect("a path"),
            transcript: transcript.display().to_string(),
            head,
            case,
            programs,
        }
    }

    /// Makes `clone` a clone of the company's repository on the branch `brakes`, at the head of a request: the commit it
    /// starts from, and the head. Its remote `public` is one that strangers read.
    fn commits(clone: &Path) -> [String; 2] {
        clone.init("main");
        let address = format!("https://github.com/{REPO}.git");
        clone.run(&["remote", "add", "origin", &address]);
        clone.run(&["remote", "add", "public", "https://github.com/ada/co.git"]);
        fs::write(clone.join("Cargo.toml"), "[workspace]\n").expect("a file");
        let mail = ["AUTHOR", "COMMITTER"]
            .map(|who| (format!("GIT_{who}_EMAIL"), "ada@users.noreply.github.com"));
        let commits = ["one\n", "two\n"].map(|text| {
            fs::write(clone.join("a.txt"), text).expect("a file");
            for args in [&["add", "."][..], &["commit", "-q", "-m", "The page"]] {
                let mut git = store::command(clone);
                let ended = git.args(args).envs(mail.clone()).status();
                assert!(ended.expect("git runs").success(), "{args:?}");
            }
            clone.head()
        });
        clone.run(&["update-ref", "refs/remotes/origin/main", &commits[0]]);
        let [head, main] =
            ["HEAD", "main"].map(|name| format!("refs/remotes/origin/{name}"));
        clone.run(&["symbolic-ref", &head, &main]);
        clone.run(&["switch", "-q", "-c", "brakes"]);
        commits
    }

    /// `co <args>` typed by `local_<key>` in a shell, `input` on its standard input.
    fn types(&self, key: &str, args: &str, input: &str) -> Counted {
        let calls = self.programs.path().join(CALLS);
        fs::create_dir(&calls).expect("a folder for the calls");
        let script = format!(
            "\"$CO\" {args}; code=$?; cat /proc/$$/io >&2 2>/dev/null; exit $code"
        );
        let ran = Ran::given(
            Command::new("/bin/sh")
                .args(["-c", &script])
                .current_dir(self.programs.path().join(CLONE))
                .env_clear()
                .env("CO", Path::new(env!("CARGO_BIN_EXE_co")))
                .env("PATH", &self.path)
                .env("HOME", self.case.home.path())
                .env("CO_STORE", self.case.folder.root())
                .env("RUST_LOG", "co_cli=debug")
                .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{key}"))
                .env("CLAUDE_CODE_SESSION_ID", format!("claude-{key}"))
                .env("TASK", "T-0002")
                .env("HEAD", &self.head)
                .env("REVIEW", self.programs.path().join(REVIEW))
                .env("PR", format!("https://github.com/{REPO}/pull/100")),
            &input
                .replace("$TRANSCRIPT", &self.transcript)
                .replace("$HEAD", &self.head),
        );
        let made = fs::read_dir(&calls).expect("the calls");
        let made = made.map(|call| {
            fs::read_to_string(call.expect("a call").path()).expect("its words")
        });
        let made: Vec<String> = made.collect();
        fs::remove_dir_all(&calls).expect("the calls are read");
        let github = Called {
            calls: made.iter().filter(|call| call.starts_with("gh ")).count(),
            ..Called::default()
        };
        let told = |name: &str| {
            ran.err
                .lines()
                .find_map(|line| Some(line.split_once(name)?.1.to_owned()))
        };
        let used = told(ASKED).unwrap_or_default();
        let count = |name: &str| {
            let of = used
                .split(' ')
                .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='));
            of.and_then(|count| count.parse().ok()).unwrap_or_default()
        };
        let cost = Cost {
            calls: BTreeMap::from([("gh", github)]),
            used: Used {
                programs: count("programs"),
                files: count("files"),
                bytes: count("bytes"),
                looks: count("looks"),
                tallies: count("tallies"),
                ..Used::default()
            },
        };
        let read = told(READ).and_then(|bytes| bytes.trim().parse().ok());
        let said = !used.is_empty();
        Counted {
            ran,
            said,
            cost,
            read,
            calls: made,
        }
    }
}

/// `measure` at each of the two sizes, side by side.
fn at_each_size<T: Send>(measure: impl Fn(usize) -> T + Sync) -> [T; 2] {
    thread::scope(|scope| {
        let sizes = [FEW, MANY].map(|size| {
            scope.spawn({
                let measure = &measure;
                move || measure(size)
            })
        });
        sizes.map(|size| size.join().expect("a size"))
    })
}

/// A command that does not name what grows may not read more bytes either, whichever way it reads them: so a hook of
/// each step reads no whole log. None makes a call of `gh` or `git` twice in one run.
///
/// Breaks: read the tasks in `co queue`'s way for the caller's name alone; read the whole transcript in a hook.
#[test]
fn a_command_asks_for_what_its_line_says() {
    // Both sizes share the copy of the pinned texts, which stands beside the program: the first to ask makes it.
    let hook = TYPED
        .iter()
        .find(|typed| typed.args == "roles hook")
        .expect("a line");
    Firm::of(1).types(hook.by, hook.args, hook.input);
    let sizes = at_each_size(|size| {
        let firm = Firm::of(size);
        let _post = firm.case.daemon();
        let twice = |typed: &typed::Typed| {
            [(), ()].map(|()| firm.types(typed.by, typed.args, typed.input))
        };
        TYPED.iter().map(twice).collect::<Vec<_>>()
    });
    let [few, many] = &sizes;
    let mut faults = Vec::new();
    for (typed, (few, many)) in TYPED.iter().zip(few.iter().zip(many)) {
        let mut wrong = Vec::new();
        for [first, _] in [few, many] {
            if first.ran.code != Some(0) && !typed.args.starts_with("cut") {
                wrong.push(format!("it failed: {}", first.ran.err));
            }
            if !first.said {
                wrong.push("it said no counts".to_owned());
            }
            let once: BTreeSet<&String> = first.calls.iter().collect();
            if once.len() < first.calls.len() {
                wrong.push(format!("one call twice: {:?}", first.calls));
            }
        }
        let costs = |of: &[Counted; 2]| of.each_ref().map(|counted| counted.cost.clone());
        wrong.extend(typed.line.broken_by(&costs(few), &costs(many)));
        let named = typed.line.first.iter().any(|grows| grows.each > 0);
        if let (false, Some(few), Some(many)) = (named, few[0].read, many[0].read)
            && many.saturating_sub(few) > UNNAMED * (MANY - FEW) as u64
        {
            wrong.push(format!(
                "it read {few} bytes, and {many} at the larger size, through no counted read"
            ));
        }
        if !wrong.is_empty() {
            let calls = [few, many].map(|size| size.each_ref().map(|ran| &ran.calls));
            faults.push(format!(
                "co {}: {wrong:#?}, by the calls {calls:#?}",
                typed.args
            ));
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// A conversation that no answer of the model ends yet: the hook looks for one back to the first line. The kernel tells
/// what was read on Linux alone.
///
/// Break: read a new chunk for each line back.
#[test]
fn the_end_of_a_turn_reads_a_transcript_once() {
    let firm = Firm::of(1);
    let _post = firm.case.daemon();
    let lines = format!("{}\n", "x".repeat(1000)).repeat(2000);
    fs::write(&firm.transcript, &lines).expect("a transcript");
    let ended = TYPED
        .iter()
        .find(|typed| typed.args == "hook stop")
        .expect("the hook");
    let Counted { ran, read, .. } = firm.types(ended.by, ended.args, ended.input);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let once = 2 * lines.len() as u64;
    assert!(
        read.is_none_or(|read| read < once),
        "{read:?} of {}",
        lines.len()
    );
}

/// Breaks: have `co msg inbox` read the store before it asks; or judge a request in `co self-merge try` itself.
#[test]
fn a_command_that_the_daemon_answers_asks_it_once_and_reads_nothing() {
    let firm = Firm::of(FEW);
    let stand_in = StandIn {
        home: firm.case.home.path(),
        tasks: firm.case.folder.root(),
    };
    let asked = Arc::new(Mutex::new(Vec::new()));
    let routes = Arc::clone(&asked);
    let kept = Remembered {
        next: None,
        text: "it is open\n".to_owned(),
        at: AT.parse().expect("a moment"),
        head: None,
        facts: None,
    };
    let judged = MergeLook {
        text: "nothing keeps it\n".to_owned(),
        mover: None,
        at: AT.parse().expect("a moment"),
        old: false,
        failed: None,
    };
    stand_in.serve(move |request: Request<IgnoredAny>| {
        routes
            .lock()
            .expect("the routes")
            .push(request.route.clone());
        match request.route.as_str() {
            OpenRoute::NAME => Answer::of(&Vec::<Item>::new()),
            StateRoute::NAME => Answer::of(&Some(&kept)),
            MergeLookRoute::NAME => Answer::of(&judged),
            _ => Answer::refused("not today"),
        }
    });
    let mut faults = Vec::new();
    for line in ASKS {
        let Counted {
            ran, said, cost, ..
        } = firm.types(line.by, line.args, line.input);
        let asked: Vec<String> = asked.lock().expect("the routes").drain(..).collect();
        let whole = said && cost.used == Used::default() && asked == line.routes;
        if !whole {
            faults.push(format!(
                "co {}: asked {asked:?}, {cost:?}, {}",
                line.args, ran.err
            ));
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// Break: ask for the head once more where the verdict is recorded.
#[test]
fn a_verdict_asks_github_once_for_each_thing() {
    let desk = Desk::new();
    desk.approve(&["developer", "security-auditor", "team-lead"]);
    for key in ["architect", "peer"] {
        let ((), Cost { calls, .. }) =
            Cost::of(&desk.github, || drop(desk.judge(key, &["approve"])));
        let once = Called {
            calls: 1,
            items: 1,
            ..Called::default()
        };
        let each = ["changed_files", "pull_request", "tips"];
        let each = each.map(|read| (read, once.clone()));
        assert_eq!(calls, BTreeMap::from(each), "{key}");
    }
}

/// Break: give `co` a new command and no line.
#[test]
fn each_command_has_a_line_of_what_it_may_ask_for() {
    /// A command that may have others under it.
    trait Leaves {
        /// The last commands under it, each with the names `above` it.
        fn leaves(&self, above: &str) -> Vec<String>;
    }

    impl Leaves for clap::Command {
        fn leaves(&self, above: &str) -> Vec<String> {
            let named = |under: &clap::Command| format!("{above}{}", under.get_name());
            let under = self.get_subcommands();
            under
                .flat_map(|under| match under.has_subcommands() {
                    true => under.leaves(&format!("{} ", named(under))),
                    false => vec![named(under)],
                })
                .collect()
        }
    }
    let commands = Cli::command().leaves("");
    let lines: Vec<&str> = TYPED
        .iter()
        .map(|typed| typed.args)
        .chain(ASKS.iter().map(|asks| asks.args))
        .collect();
    let mut faults = Vec::new();
    for command in &commands {
        let counted = lines
            .iter()
            .any(|line| *line == command || line.starts_with(&format!("{command} ")));
        match (counted, UNMEASURED.contains(&command.as_str())) {
            (false, false) => faults.push(format!("`co {command}` has no line")),
            (true, true) => faults.push(format!(
                "`co {command}` has a line and still counts as unmeasured"
            )),
            _ => {}
        }
    }
    let gone = UNMEASURED
        .iter()
        .filter(|name| !commands.iter().any(|command| command == *name));
    faults.extend(gone.map(|name| format!("no command is called `{name}`")));
    assert_eq!(faults, Vec::<String>::new());
}
