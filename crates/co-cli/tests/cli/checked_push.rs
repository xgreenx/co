//! `git push` through `co git`: a run checks the commit first and sends it once the checks passed, and `co run add`
//! starts no Clippy beside it.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    env,
    fs,
    io::{
        BufRead as _,
        BufReader,
        Read as _,
    },
    path::PathBuf,
    process::{
        Child,
        Command,
        Output,
        Stdio,
    },
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicUsize,
            Ordering::Relaxed,
        },
        mpsc::{
            self,
            RecvTimeoutError,
        },
    },
    thread,
    time::Duration,
};

use co_callers::{
    Index,
    Remarks,
    Shelf,
};
use co_cli::cmd::run::start::QUEUED;
use co_core::{
    At,
    Clock as _,
    Home,
    Pid,
    PrLinked,
    Proc,
    Sha,
    SystemClock,
    daemon::{
        Request,
        Route as _,
        StoreId,
    },
};
use co_fixtures::{
    Program as _,
    github::Repo as _,
    renamed::Renamed,
    tasks::{
        URL,
        pull,
        session,
    },
};
use co_lints::Lint;
use co_messages::envelope::StandsRoute;
use co_run::{
    Cleared,
    Entry,
    Files,
    Lane,
    OfPush,
    Reading,
    Runs,
    Shut,
    State,
    What,
};
use co_watch::{
    crowded::ThroughRoute,
    lints::{
        BelowRoute,
        PushedTo,
    },
    pointed::Pointed,
    pushed::{
        ClippyRoute,
        Looked,
        Pushed,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use nix::{
    sys::{
        signal::{
            Signal,
            kill,
        },
        stat::Mode,
    },
    unistd::{
        self,
        mkfifo,
    },
};
use serde::{
    Deserialize,
    de::IgnoredAny,
};

use crate::{
    pr::Listed,
    run::{
        Case,
        ENGINE,
        Engine as _,
        OpenRequest as _,
        TOOLCHAINS,
        TWO_TESTS,
    },
    stand_in::{
        Answer,
        StandIn,
    },
};

/// The checks of a push in these tests: two side by side, then the tests.
const CHECKS: &str = "away = \"away\"\n\
     push = [[\"cargo clippy --locked\", \"cargo test layers\"], [\"cargo test --workspace\"]]";
/// What leaves a member the tests that they name.
const NAMED: &str = "by_hand = \"named\"";
const LIGHTS: &str = "refs/heads/lights";

/// A company whose pushes of ada/engine are checked by a script in place of the other machine, a clone of it on the branch
/// `lights`, one commit past the main one, and a folder that its pushes go to.
struct Pushes {
    company: Renamed,
    case: Case,
    /// The calls that wait for their push, each ended with the test.
    waiting: RefCell<Vec<Child>>,
}

impl Drop for Pushes {
    fn drop(&mut self) {
        for call in self.waiting.get_mut() {
            call.kill().ok();
            call.wait().ok();
        }
    }
}

impl Pushes {
    fn new() -> Pushes {
        Pushes::with(CHECKS)
    }

    fn with(setting: &str) -> Pushes {
        let (company, case) = Case::scripted(setting);
        let pushes = Pushes {
            company,
            case,
            waiting: RefCell::default(),
        };
        pushes.checks("exit 0");
        let there = pushes.there();
        fs::create_dir(&there).expect("a folder");
        there.run(&["init", "-q", "--bare", "-b", "main"]);
        let clone = pushes.clone();
        fs::write(clone.join("Cargo.toml"), "[workspace]\n").expect("a manifest");
        clone.commit_paths(&["Cargo.toml"], "the manifest");
        clone.run(&["config", "remote.origin.pushurl", &there.to_string_lossy()]);
        let main = clone.head();
        clone.holds_origins("main", &main);
        there.run(&["fetch", "-q", &clone.to_string_lossy(), "main:main"]);
        clone.run(&["checkout", "-q", "-b", "lights"]);
        pushes.commits("lamp");
        pushes
    }

    fn clone(&self) -> PathBuf {
        self.case.path("clone")
    }

    fn there(&self) -> PathBuf {
        self.case.path("there")
    }

    /// Commits a file `name` in the clone; its commit.
    fn commits(&self, name: &str) -> String {
        fs::write(self.clone().join(name), name).expect("a file");
        self.clone().commit_paths(&[name], name);
        self.clone().head()
    }

    /// The other machine writes each command down and ends it as `does` says, a line of the shell with its words in `$*`.
    fn checks(&self, does: &str) {
        let journal = self.case.path("checked");
        let script = format!(
            "#!/bin/sh\nshift 4\necho \"$*\" >> '{}'\n{does}\n",
            journal.display()
        );
        self.company.at("away").script(&script).expect("a script");
    }

    /// The commands that the other machine got, in their order; those of one step stand sorted.
    fn checked(&self) -> Vec<String> {
        let all = fs::read_to_string(self.case.path("checked")).unwrap_or_default();
        let mut all: Vec<String> = all.lines().map(str::to_owned).collect();
        for step in all.chunks_mut(3) {
            let side = step.len().min(2);
            step[..side].sort();
        }
        all
    }

    fn call(&self, words: &[&str]) -> Command {
        let mut co = self.case.co(&self.clone(), "ada");
        co.args(["git", "--"]).args(words);
        co
    }

    fn git(&self, words: &[&str]) -> Output {
        self.call(words).output().expect("co runs")
    }

    /// Starts a push that waits for its checks, and gives what it says up to that.
    #[track_caller]
    fn waits(&self, words: &[&str]) -> String {
        self.starts(self.call(words), "co: not pushed yet: ")
    }

    /// The same for `call`, up to the line that holds `part`.
    #[track_caller]
    fn starts(&self, mut call: Command, part: &str) -> String {
        let mut call = call.stderr(Stdio::piped()).spawn().expect("co runs");
        let mut lines = BufReader::new(call.stderr.take().expect("its words"));
        let mut said = String::new();
        while !said.contains(part) {
            let read = lines.read_line(&mut said).expect("text");
            assert_ne!(read, 0, "it does not wait: {said}");
        }
        self.waiting.borrow_mut().push(call);
        said
    }

    /// Whether a push that waited for its checks sent the branch, and all that it said.
    #[track_caller]
    fn ends(&self, words: &[&str]) -> (bool, String) {
        let ran = self.git(words);
        let said = String::from_utf8(ran.stderr).expect("text");
        let is_pushed = match ran.status.code() {
            Some(0) => true,
            Some(1) => false,
            code => panic!("{words:?} ended with {code:?}: {said}"),
        };
        (is_pushed, said)
    }

    /// What a push says that git makes at once.
    #[track_caller]
    fn goes(&self, words: &[&str]) -> String {
        let ran = self.git(words);
        let said = String::from_utf8(ran.stderr).expect("text");
        assert!(ran.status.success(), "{words:?}: {said}");
        said
    }

    /// What a push says that is refused.
    #[track_caller]
    fn refused(&self, words: &[&str]) -> String {
        let ran = self.git(words);
        let said = String::from_utf8(ran.stderr).expect("text");
        let code = ran.status.code();
        assert!(
            ![Some(0), Some(QUEUED.into())].contains(&code),
            "{words:?}: {said}"
        );
        said
    }

    /// The commit that the ref `name` holds there; nothing where it has no such ref.
    fn tip(&self, name: &str) -> String {
        self.there()
            .git(&["rev-parse", "--verify", "--quiet", name])
            .unwrap_or_default()
            .trim()
            .to_owned()
    }

    fn runs(&self) -> Runs {
        Runs::home(&Home::at(self.case.home.path())).expect("the queue")
    }

    /// The run `id` once it is over.
    fn over(&self, id: u64) -> Entry {
        self.case.ended(id);
        self.runs().one(id).expect("the run").entry
    }

    /// What the owner of run `id` reads once it is over.
    fn tells(&self, id: u64) -> String {
        self.over(id).message().expect("words of its end")
    }

    /// What a reviewer of the clone's commit is told of its checks.
    fn told(&self) -> Option<String> {
        let repo = "ada/engine".parse().expect("a repository");
        let head: Sha = self.clone().head().parse().expect("a commit");
        let since = Files::at(&self.clone(), None, &head)
            .and_then(|files| files.committed_at(SystemClock.now()))
            .expect("its time");
        self.runs()
            .checks_told(&repo, &head, since)
            .expect("the runs")
    }

    /// Has each command whose words hold `part` wait until something is written into the pipe that this gives.
    fn halts(&self, part: &str) -> PathBuf {
        let pipe = self.case.path("goes-on");
        if !pipe.exists() {
            mkfifo(&pipe, Mode::S_IRWXU).expect("a pipe");
        }
        let there = self.case.path("asked");
        if !there.exists() {
            mkfifo(&there, Mode::S_IRWXU).expect("a pipe");
        }
        self.checks(&format!(
            "case \"$*\" in *'{part}'*) echo up > '{}'; read code < '{}'; exit $code;; esac",
            there.display(),
            pipe.display()
        ));
        pipe
    }

    /// Ends the last push that waits, with each process that descends from it.
    fn cut_off(&self) {
        let mut call = self.waiting.borrow_mut().pop().expect("the call");
        let own = Pid(call.id().try_into().expect("a process"));
        let descends = |one: &Proc| {
            let mut above = one.pid.ancestors().into_iter().skip(1);
            above.any(|above| above.pid == own)
        };
        let below: Vec<Proc> = Proc::every().into_iter().filter(descends).collect();
        for one in below {
            // One may have ended by itself since.
            kill(unistd::Pid::from_raw(one.pid.0), Signal::SIGKILL).ok();
        }
        call.kill().expect("it is cut off");
        call.wait().expect("it is gone");
    }

    /// Waits until a command that [`Pushes::halts`] stops is there.
    fn halted(&self) {
        fs::read(self.case.path("asked")).expect("it is there");
    }
}

/// Two requests of the clone's repository: one of the branch `lights`, and [`URL`], whose branch moved on since.
struct Joins {
    pushes: Pushes,
    /// The folder of the `git` that a join starts.
    tools: PathBuf,
}

impl Joins {
    const THEIRS: &'static str = "refs/heads/theirs";
    const HELD: &'static str = "refs/heads/co-join/";

    fn new() -> Joins {
        Joins::of(&Self::listed(), |_| None)
    }

    /// Both requests as GitHub lists them, that of the branch `theirs` first.
    fn listed() -> [Listed<'static>; 2] {
        [
            Listed::of(pull(URL).number, "theirs", "door"),
            Listed::of(31, "lights", "lamp"),
        ]
    }

    /// Those `listed`, where the daemon tells what a join starts anew as `soon` does, given how often that was asked before.
    fn of(
        listed: &[Listed<'_>],
        soon: impl Fn(usize) -> Option<&'static str> + Send + 'static,
    ) -> Joins {
        let pushes = Pushes::new();
        let (clone, there) = (pushes.clone(), pushes.there());
        clone.run(&["checkout", "-q", "-b", "theirs", "main"]);
        let head = pushes.commits("door");
        clone.run(&["push", "-q", &there.to_string_lossy(), "theirs"]);
        clone.run(&["checkout", "-q", "lights"]);
        clone.run(&["branch", "-q", "-D", "theirs"]);
        let case = &pushes.case;
        Listed::told_by_gh(
            &case.path("bin"),
            &case.path("gh-calls"),
            listed,
            (&head, "OPEN"),
        );
        let linked = PrLinked {
            url: pull(URL).into(),
            author: String::new(),
        };
        case.folder
            .append(&case.task, &session("local_grace"), linked.into(), None)
            .expect("the link");
        let tools = case.path("joins");
        fs::create_dir(&tools).expect("a folder");
        let path = env::var("PATH").expect("a PATH");
        let git = format!(
            "#!/bin/sh\nPATH='{}:{}:{path}'\ncase \"$1\" in\n\
             fetch) shift 3; exec git fetch --quiet '{}' \"$@\" ;;\n\
             push) exec '{}' git -- \"$@\" ;;\n*) exec git \"$@\" ;;\nesac\n",
            case.path("builds").display(),
            case.path("bin").display(),
            there.display(),
            pushes.company.at("bin/co").display(),
        );
        tools.join("git").script(&git).expect("a git");
        let stand_in = StandIn {
            home: case.home.path(),
            tasks: case.folder.root(),
        };
        // Nothing waits for its members, and no message is stopped.
        let looks = AtomicUsize::new(0);
        stand_in.serve(
            move |asked: Request<IgnoredAny>| match asked.route.as_str() {
                StandsRoute::NAME => Answer::of(&None::<String>),
                ThroughRoute::NAME => Answer::of(&soon(looks.fetch_add(1, Relaxed))),
                ClippyRoute::NAME | BelowRoute::NAME => Answer::refused("not here"),
                _ => Answer::of(&[(); 0]),
            },
        );
        Joins { pushes, tools }
    }

    /// Whether a join of `lights` went, and all that it said.
    fn joins(&self) -> (bool, String) {
        Self::ended(self.call().output().expect("co runs"))
    }

    /// Whether the join that `ran` went, and all that it said.
    fn ended(ran: Output) -> (bool, String) {
        let said = [ran.stdout, ran.stderr].concat();
        (ran.status.success(), String::from_utf8(said).expect("text"))
    }

    /// The call that joins `lights`.
    fn call(&self) -> Command {
        let case = &self.pushes.case;
        let mut co = case.co(&self.pushes.clone(), "ada");
        let path = env::var("PATH").expect("a PATH");
        let folders = [&self.tools, &case.path("builds"), &case.path("bin")]
            .map(|folder| folder.display().to_string());
        co.env("PATH", format!("{}:{path}", folders.join(":")));
        co.args(["pr", "join", URL]);
        co
    }

    /// The branches that hold a join.
    fn held(&self) -> String {
        let list = ["for-each-ref", "--format=%(refname)", Self::HELD];
        self.pushes.clone().run(&list)
    }
}

/// Breaks: push a merge that no branch holds, which no other machine takes; or leave its branch after the push.
#[test]
fn a_join_into_a_branch_that_moved_on_is_checked() {
    let joins = Joins::new();
    let own = joins.pushes.clone().head();
    let (went, said) = joins.joins();
    assert!(went, "{said}");
    let checks = [
        "cargo clippy --locked",
        "cargo test layers",
        "cargo test --workspace",
    ];
    assert_eq!(joins.pushes.checked(), checks, "{said}");
    let there = joins.pushes.there();
    let parents = there.run(&["log", "-1", "--format=%P", Joins::THEIRS]);
    assert!(parents.trim().ends_with(&own), "{parents}");
    assert_eq!(joins.held(), "");
}

/// Breaks: leave the branch of a push that was refused; or end the next join at a branch that a cut call left.
#[test]
fn a_join_whose_checks_failed_leaves_no_branch_and_the_next_one_goes() {
    let joins = Joins::new();
    let before = joins.pushes.tip(Joins::THEIRS);
    joins.pushes.checks("exit 1");
    let (went, said) = joins.joins();
    assert!(!went, "{said}");
    assert!(!joins.pushes.checked().is_empty(), "{said}");
    assert_eq!(joins.pushes.tip(Joins::THEIRS), before);
    assert_eq!(joins.held(), "");
    let own = joins.pushes.commits("bulb");
    let number = pull(URL).number;
    let left = format!("{}{number}", Joins::HELD);
    joins.pushes.clone().run(&["update-ref", &left, &own]);
    joins.pushes.checks("exit 0");
    let (went, said) = joins.joins();
    assert!(went, "{said}");
    assert_ne!(joins.pushes.tip(Joins::THEIRS), before);
    assert_eq!(joins.held(), "");
}

/// Breaks: push the commits of a join onto a draft that turned ready while they were checked, or onto a request that merged or
/// closed meanwhile; or list that run as one whose check did not start.
#[test]
fn a_join_leaves_a_request_alone_that_moved_on_during_its_checks() {
    let [theirs, own] = Joins::listed();
    let [ready, lights] = Joins::listed();
    let [_, alone] = Joins::listed();
    let cases = [
        (
            [theirs.drafted(), own],
            vec![ready, lights],
            "turned ready while your commits",
        ),
        (Joins::listed(), vec![alone], "is open no more"),
    ];
    for (before, after, why) in cases {
        let joins = Joins::of(&before, |_| None);
        let tip = joins.pushes.tip(Joins::THEIRS);
        let goes_on = joins.pushes.halts("--workspace");
        let mut call = joins.call();
        let call = call.stdout(Stdio::piped()).stderr(Stdio::piped());
        let call = call.spawn().expect("co runs");
        joins.pushes.halted();
        let open = joins.pushes.case.path("bin").join("open.json");
        Listed::told_in(&open, &after);
        fs::write(goes_on, "0\n").expect("the checks go on");
        let (went, said) = Joins::ended(call.wait_with_output().expect("its end"));
        assert!(!went, "{said}");
        assert!(said.contains(why), "{said}");
        assert_eq!(joins.pushes.tip(Joins::THEIRS), tip);
        assert_eq!(joins.held(), "");
        let listed = joins.pushes.case.passes("ada", &["list", "1"]);
        assert!(
            listed.starts_with("1 refused after its checks ("),
            "{listed}"
        );
        assert!(listed.contains(why), "{listed}");
    }
}

/// Break: refuse a join that was asked for with `--anew`, since its request is about to merge.
#[test]
fn a_join_asked_for_anew_goes_into_a_request_that_merges_soon() {
    let joins = Joins::of(&Joins::listed(), |_| Some("its reviews (1 given)"));
    let before = joins.pushes.tip(Joins::THEIRS);
    let ran = joins.call().arg("--anew").output().expect("co runs");
    let (went, said) = Joins::ended(ran);
    assert!(went, "{said}");
    assert_ne!(joins.pushes.tip(Joins::THEIRS), before);
}

/// Breaks: ask only before the checks whether a ready request is about to merge; or push nothing to a draft that stays one.
#[test]
fn a_join_asks_right_before_its_push_whether_the_request_merges_soon() {
    let soon = |looks| (looks > 0).then_some("its reviews (1 given)");
    let joins = Joins::of(&Joins::listed(), soon);
    let before = joins.pushes.tip(Joins::THEIRS);
    let (went, said) = joins.joins();
    assert!(!went, "{said}");
    assert!(!joins.pushes.checked().is_empty(), "{said}");
    assert!(said.contains("merges within minutes"), "{said}");
    assert_eq!(joins.pushes.tip(Joins::THEIRS), before);

    let [theirs, own] = Joins::listed();
    let joins = Joins::of(&[theirs.drafted(), own], |_| None);
    let before = joins.pushes.tip(Joins::THEIRS);
    let (went, said) = joins.joins();
    assert!(went, "{said}");
    assert_ne!(joins.pushes.tip(Joins::THEIRS), before);
}

/// The compiler's remark by which it offers to take out what `lit` does, in the second line of `src/lamp.rs`.
const LIT_ENDS: &str = concat!(
    r#"{"message":"no effect","code":null,"level":"warning","spans":[],"children":["#,
    r#"{"message":"remove it","code":null,"level":"help","spans":[{"file_name":"src/lamp.rs","byte_start":15,"byte_end":17,"#,
    r#""line_start":2,"line_end":2,"column_start":5,"column_end":7,"is_primary":true,"label":null,"expansion":null,"#,
    r#""text":[{"text":"    1;","highlight_start":5,"highlight_end":7}],"suggested_replacement":"","#,
    r#""suggestion_applicability":"MachineApplicable"}],"children":[],"rendered":null}],"rendered":null}"#,
);

/// Breaks: send the branch before its checks are over; start the tests beside Clippy; send what the branch holds by then;
/// leave `-u` out; say nothing of the end; or ask the push's run, which no session starts, who runs it.
#[test]
fn a_push_sends_the_commit_it_checked_once_each_check_passed() {
    let pushes = Pushes::new();
    let commit = pushes.clone().head();
    let goes_on = pushes.halts("clippy");
    let said = pushes.waits(&["push", "-u", "origin", "HEAD"]);
    assert!(said.contains("not pushed yet: run 1 checks "), "{said}");
    pushes.halted();
    assert_eq!(pushes.tip(LIGHTS), "");
    let newer = pushes.commits("bulb");
    fs::write(goes_on, "0\n").expect("it passes");
    let tells = pushes.tells(1);
    assert!(tells.starts_with("**Pushed: "), "{tells}");
    assert!(tells.contains(" to lights of ada/engine**"), "{tells}");
    let owners = [1, 2, 3, 4].map(|id| pushes.over(id).what.owner);
    assert_eq!(owners, ["ada"; 4]);
    assert_eq!(pushes.tip(LIGHTS), commit);
    assert_ne!(commit, newer);
    let checks = [
        "cargo clippy --locked",
        "cargo test layers",
        "cargo test --workspace",
    ];
    assert_eq!(pushes.checked(), checks);
    let follows = |key: &str| {
        let key = format!("branch.lights.{key}");
        pushes.clone().run(&["config", "--get", &key])
    };
    assert_eq!([follows("remote"), follows("merge")], ["origin", LIGHTS]);
}

/// Breaks: take the words by which a push names the other machine for the owner's yes, so that a manager's push runs a
/// stranger's commit; or ask GitHub whose it is for each check.
#[test]
fn a_manager_s_push_starts_no_check_of_a_stranger_s_commit() {
    let pushes = Pushes::new();
    let gh = pushes.case.path("bin/gh");
    gh.answers_open(&pushes.clone().head(), true).expect("a gh");
    pushes.commits("bulb");
    let mut push = pushes.case.co(&pushes.clone(), "manager");
    let push = push.args(["git", "--", "push", "origin", "HEAD"]);
    let ran = push.output().expect("co runs");
    let said = String::from_utf8(ran.stderr).expect("text");
    assert!(!ran.status.success(), "{said}");
    assert!(said.contains("comes from a stranger's fork"), "{said}");
    assert_eq!(pushes.checked(), Vec::<String>::new());
    assert_eq!(pushes.tip(LIGHTS), "");
    let asked = fs::read_to_string(pushes.case.path("bin/gh.asked"));
    assert_eq!(asked.expect("the questions").lines().count(), 1);
}

/// What the daemon is asked during a push.
#[derive(Deserialize)]
#[serde(untagged)]
enum DuringPush {
    Clippy(Pushed),
    Below(PushedTo),
}

/// Breaks: refuse a push for what another open request brought that its branch stands on, one below or two; pass over what the
/// branch adds itself; leave out a request whose commit it does not hold; or let it go unseen where the open ones are not known.
#[test]
fn a_push_on_top_of_open_requests_answers_for_its_own_change() {
    let pushes = Pushes::with(&format!("{CHECKS}\nclippy = \"here\""));
    let modes = Lint::ALL.iter().map(|lint| {
        let mode = match lint.name {
            "growing-function" => "refuse",
            _ => "off",
        };
        format!("[lint.{}]\nmode = \"{mode}\"\n", lint.name)
    });
    let modes = modes.collect::<String>();
    fs::write(pushes.company.at("build/lints.toml"), modes).expect("the settings");
    let below = Arc::new(Mutex::new(Some(BTreeSet::new())));
    let told = Arc::clone(&below);
    let stand_in = StandIn {
        home: pushes.case.home.path(),
        tasks: pushes.case.folder.root(),
    };
    stand_in.serve(move |asked: Request<DuringPush>| match asked.ask {
        DuringPush::Clippy(pushed) => {
            assert_eq!(pushed.branch, "lights");
            Answer::of(&Looked::Said(Remarks::default()))
        }
        DuringPush::Below(to) => {
            assert_eq!(asked.route, BelowRoute::NAME);
            assert_eq!(to.refs, [LIGHTS.to_owned()].into());
            Answer::of(&*told.lock().expect("the requests"))
        }
    });
    let grows = |lines: usize| {
        let text = format!("function page() {{\n{}}}\n", "  go();\n".repeat(lines));
        fs::write(pushes.clone().join("page.js"), text).expect("the code");
        pushes.clone().commit_paths(&["page.js"], "a page");
        let head = pushes.clone().head();
        pushes.keeps(&head, "");
        head.parse::<Sha>().expect("a commit")
    };
    // The main branch holds the page, and only a function that stood before can grow.
    let main = grows(195);
    pushes.clone().holds_origins("main", main.as_str());
    let first = grows(215);
    let second = grows(230);
    let elsewhere = "e".repeat(40).parse::<Sha>().expect("a commit");
    let goes = |stands: Option<Vec<&Sha>>| {
        *below.lock().expect("the requests") =
            stands.map(|all| all.into_iter().cloned().collect());
        pushes.ends(&["push", "origin", "lights"])
    };
    let refuses = |stands: Vec<&Sha>| {
        let (is_pushed, said) = goes(Some(stands));
        assert!(!is_pushed, "{said}");
        assert!(said.contains("- growing-function, page.js:1"), "{said}");
    };
    refuses(vec![&elsewhere]);
    let head = grows(233);
    refuses(vec![&first]);
    let (is_pushed, said) = goes(Some(vec![&first, &second]));
    assert!(is_pushed, "{said}");
    assert_eq!(pushes.tip(LIGHTS), head.to_string());
    grows(236);
    let (_, untold) = goes(None);
    assert!(untold.contains("The lints did not look"), "{untold}");
    assert!(untold.contains("did not read them yet"), "{untold}");
}

/// Breaks: have the other machine run the Clippy that this one answers; ask it once alone while the build goes on; hand the
/// commit over twice, or not at all; name another commit, branch or start; or push what it finds something in.
#[test]
fn a_push_asks_this_machine_for_its_clippy() {
    let pushes = Pushes::with(&format!("{CHECKS}\nclippy = \"here\""));
    let clone = pushes.clone();
    let base = clone.run(&["rev-parse", "main"]);
    let store = StoreId::of(pushes.case.folder.root()).expect("a store");
    let members = Home::at(pushes.case.home.path()).members_dir(&store);
    let (heard, asks) = mpsc::channel();
    let mut told = 0;
    let stand_in = StandIn {
        home: pushes.case.home.path(),
        tasks: pushes.case.folder.root(),
    };
    stand_in.serve(move |asked: Request<Pushed>| {
        assert_eq!(asked.route, ClippyRoute::NAME);
        let Pointed { repo, base, head } = &asked.ask.change;
        let pack = format!("pushed/{repo}/{base}-{head}.pack");
        let is_handed = members.join(pack).exists();
        heard.send((asked.ask, is_handed)).expect("the test hears");
        told += 1;
        Answer::of(&match told {
            1 => Looked::Unknown,
            2 => Looked::UnderWay,
            3 => Looked::Said(Remarks::default()),
            4 => Looked::Said(Remarks {
                said: ["warning: unused `bulb`\n  --> src/bulb.rs:9:1\n".to_owned()]
                    .into(),
                ..Remarks::default()
            }),
            _ => Looked::NotHere("no room".to_owned()),
        })
    });
    let first = clone.head();
    pushes.waits(&["push", "origin", "lights"]);
    let tells = pushes.tells(1);
    assert!(tells.starts_with("**Pushed: "), "{tells}");
    // Those of the first two lines stand sorted.
    let tests = ["cargo test --workspace", "cargo test layers"];
    assert_eq!(pushes.checked(), tests);
    let asked: Vec<(Pushed, bool)> = asks.try_iter().collect();
    let handed: Vec<bool> = asked.iter().map(|(_, is_handed)| *is_handed).collect();
    assert_eq!(handed, [false, true, true]);
    for (pushed, _) in &asked {
        let change = &pushed.change;
        assert_eq!(
            [change.base.as_str(), change.head.as_str()],
            [&base, &first]
        );
        assert_eq!(pushed.branch, "lights");
        assert_eq!(pushed.commits, [change.head.clone()].into());
    }

    pushes.commits("bulb");
    pushes.waits(&["push", "origin", "lights"]);
    let tells = pushes.tells(5);
    assert!(tells.starts_with("**Not pushed: "), "{tells}");
    let unknown = "What reaches the code that it changes is not known: this commit has no build here";
    assert!(tells.contains(unknown), "{tells}");
    let place = "src/bulb.rs:9:1 error: unused `bulb`";
    assert!(tells.contains(place), "{tells}");
    assert_eq!(pushes.tip(LIGHTS), first);

    let third = pushes.commits("candle");
    pushes.waits(&["push", "origin", "lights"]);
    pushes.tells(9);
    assert_eq!(pushes.tip(LIGHTS), third);
    let clippy = pushes.checked();
    assert!(
        clippy.contains(&"cargo clippy --locked".to_owned()),
        "{clippy:?}"
    );
}

/// Breaks: drop what one machine found where the other one is silent, or what the lints refuse; or hold the push where nothing
/// that ended failed.
#[test]
fn what_failed_holds_a_push_whose_other_checks_no_machine_takes() {
    let pushes = Pushes::with(&format!("{CHECKS}\nclippy = \"here\""));
    let lanes = pushes.company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    fs::write(&lanes, format!("push_waits = \"1s\"\n{settings}")).expect("the settings");
    pushes.checks("exit 75");
    pushes.finds_in(1);
    pushes.waits(&["push", "origin", "lights"]);
    let tells = pushes.tells(1);
    assert!(tells.starts_with("**Not pushed: "), "{tells}");
    for part in [
        "src/bulb.rs:9:1 error: unused `bulb`",
        "Not all was checked: the other machine took none of its checks for 1s",
    ] {
        assert!(tells.contains(part), "{part}: {tells}");
    }
    assert_eq!(pushes.tip(LIGHTS), "");

    let clean = pushes.commits("bulb");
    pushes.waits(&["push", "origin", "lights"]);
    let tells = pushes.tells(4);
    assert!(tells.contains("took none of its checks for 1s"), "{tells}");
    assert_eq!(pushes.tip(LIGHTS), clean);
}

/// Every newer run has the checks ask the silent machine once more. Break: count its silence from the last try, and the push
/// waits as long as others add runs.
#[test]
fn a_push_waits_no_longer_for_a_silent_machine_while_newer_runs_come() {
    const NEWER: usize = 100;
    let pushes = Pushes::new();
    let lanes = pushes.company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    fs::write(&lanes, format!("push_waits = \"1s\"\n{settings}")).expect("the settings");
    pushes.checks("sleep 0.3; exit 75");
    let head = pushes.clone().head();
    pushes.waits(&["push", "origin", "lights"]);
    let runs = pushes.runs();
    let newer = What {
        push: None,
        ..runs.one(1).expect("the push").entry.what
    };
    let (is_over, over) = mpsc::channel::<()>();
    let adds = thread::spawn(move || {
        // They come by the clock, as those of other members do.
        let pause = Duration::from_millis(100);
        let more = |_: &usize| over.recv_timeout(pause) == Err(RecvTimeoutError::Timeout);
        let added = (0..NEWER).take_while(more).map(|_| {
            let place = runs.add(newer.clone(), SystemClock.now().into());
            drop(place.expect("a place"));
        });
        added.count()
    });
    let tells = pushes.tells(1);
    is_over.send(()).ok();
    let added = adds.join().expect("the newer runs");
    assert!(tells.contains("took none of its checks for 1s"), "{tells}");
    assert!((1..NEWER).contains(&added), "{added} newer runs");
    assert_eq!(pushes.tip(LIGHTS), head);
}

/// The daemon builds with a toolchain of its own. Breaks: ask for the repository's as the check is queued, or as its turn comes.
#[test]
fn a_push_asks_for_its_clippy_whose_toolchain_is_not_here() {
    let pushes = Pushes::with(&format!("{CHECKS}\nclippy = \"here\""));
    pushes.case.locks(&pushes.company, true, TOOLCHAINS);
    let names = "[toolchain]\nchannel = \"1.2.3\"\n";
    fs::write(pushes.clone().join("rust-toolchain.toml"), names).expect("a file");
    let clone = pushes.clone();
    clone.commit_paths(&["rust-toolchain.toml"], "another toolchain");
    pushes.finds_in(0);
    pushes.waits(&["push", "origin", "lights"]);
    let tells = pushes.tells(1);
    assert!(tells.starts_with("**Pushed: "), "{tells}");
    assert_eq!(pushes.tip(LIGHTS), clone.head());
}

impl Pushes {
    /// This machine's Clippy finds an unused `bulb` in the first `count` commits that it is asked for, and nothing in the later.
    fn finds_in(&self, count: usize) {
        let unused = "warning: unused `bulb`\n  --> src/bulb.rs:9:1\n";
        let mut left = count;
        let stand_in = StandIn {
            home: self.case.home.path(),
            tasks: self.case.folder.root(),
        };
        stand_in.serve(move |_: Request<Pushed>| {
            let said = (left > 0).then(|| unused.to_owned());
            left = left.saturating_sub(1);
            let offers = said.iter().map(|_| LIT_ENDS.to_owned()).collect();
            Answer::of(&Looked::Said(Remarks {
                said: said.into_iter().collect(),
                offers: [(PathBuf::new(), offers)].into(),
                ..Remarks::default()
            }))
        });
    }

    /// Commits `text` as `src/lamp.rs`, whose second and fifth line hold the functions `lit` and `dim`, and keeps the index
    /// that this machine built of it, in which `lints` find what stands there. Its commit.
    fn builds(&self, text: &str, lints: &str) -> String {
        let file = self.clone().join("src/lamp.rs");
        fs::create_dir_all(self.clone().join("src")).expect("a folder");
        fs::write(file, text).expect("the code");
        self.clone().commit_paths(&["src/lamp.rs"], "a lamp");
        let head = self.clone().head();
        self.keeps(&head, lints);
        head
    }

    /// Keeps the index of `commit` with what the `lints` find in it.
    fn keeps(&self, commit: &str, lints: &str) {
        let item = |name: &str, line: u32| {
            format!(
                r#"{{"name":"{name}","at":{{"file":"src/lamp.rs","line":{line}}},"first":{line},"last":{},"what":"function",
                    "test":false,"entry":["command","{name}"],"tested":false,"callers":[]}}"#,
                line + 2
            )
        };
        let index = format!(
            r#"{{"commit":"{commit}","items":[{},{}],"files":["src/lamp.rs"],
                "lints":{{"finds":[{lints}],"stored":[],"copies":[],"uncalled":[]}},
                "remarks":{{"said":[],"more":0,"unread":[]}}}}"#,
            item("lit", 1),
            item("dim", 4)
        );
        let index = Index::read(index.as_bytes()).expect("an index");
        let store = StoreId::of(self.case.folder.root()).expect("a store");
        let state = Home::at(self.case.home.path()).state_dir(&store);
        let shelf = Shelf::of(&state, &"ada/engine".parse().expect("a repository"));
        shelf.keep(&index, None).expect("kept");
    }
}

/// Breaks: leave out the way to the rewrites that the daemon's Clippy offers; push what a lint refuses; tell it apart from
/// what Clippy finds, so that the author mends twice; hold a push for what a lint only asks; leave out the ways to what the push changes, or the question; or tell those of an earlier push again.
#[test]
fn a_push_answers_with_the_lints_and_the_ways_to_what_it_changes() {
    let pushes = Pushes::with(&format!("{CHECKS}\nclippy = \"here\""));
    let modes =
        "[lint.free-function]\nmode = \"refuse\"\n[lint.ask-in-loop]\nmode = \"told\"\n";
    fs::write(pushes.company.at("build/lints.toml"), modes).expect("the settings");
    pushes.keeps(&pushes.clone().run(&["rev-parse", "main"]), "");
    pushes.finds_in(1);
    let find = |lint: &str, says: &str| {
        format!(
            r#"{{"file":"src/lamp.rs","line":1,"lint":"{lint}","key":"{says}","says":"{says}"}}"#
        )
    };
    let code = "fn lit() {\n    1;\n}\nfn dim() {\n    1;\n}\n";
    let asks = find("ask-in-loop", "a loop asks for each lamp");
    let refused = find("free-function", "fn lit belongs on Lamp");
    pushes.builds(code, &format!("{refused},{asks}"));
    pushes.waits(&["push", "origin", "lights"]);
    let tells = pushes.tells(1);
    assert!(tells.starts_with("**Not pushed: "), "{tells}");
    for place in [
        "src/bulb.rs:9:1 error: unused `bulb`",
        "- free-function, src/lamp.rs:1: fn lit belongs on Lamp",
        "`co run mend 2` makes the rewrites that the compiler calls safe for what this run compiled, in src/lamp.rs;",
    ] {
        assert!(tells.contains(place), "{place}: {tells}");
    }
    let [clippy, lints, asked, ways] = [
        "src/bulb.rs:9:1 error",
        "**The lints refuse:**",
        "**The lints ask:**",
        "**Is all done that hangs on this change?**",
    ]
    .map(|part| {
        tells
            .find(part)
            .unwrap_or_else(|| panic!("{part}: {tells}"))
    });
    assert!(clippy < lints && lints < asked && asked < ways, "{tells}");
    assert_eq!(pushes.tip(LIGHTS), "");

    let second = pushes.builds(&code.replacen('1', "2", 1), &asks);
    pushes.waits(&["push", "origin", "lights"]);
    let tells = pushes.tells(5);
    assert!(tells.starts_with("**Pushed: "), "{tells}");
    assert!(
        tells.contains("  - src/lamp.rs:1: a loop asks for each lamp"),
        "{tells}"
    );
    assert!(
        tells.contains("**Is all done that hangs on this change?**"),
        "{tells}"
    );
    for way in ["  command `lit`: lit\n", "  command `dim`: dim\n"] {
        assert!(tells.contains(way), "{way}: {tells}");
    }
    assert_eq!(pushes.tip(LIGHTS), second);

    pushes.builds(&code.replace('1', "2"), &asks);
    pushes.waits(&["push", "origin", "lights"]);
    let tells = pushes.tells(9);
    assert!(tells.contains("  command `dim`: dim\n"), "{tells}");
    assert!(!tells.contains("command `lit`"), "{tells}");
}

/// Breaks: list a push that the lints alone refuse as one whose check did not start; or name the lints where a check failed
/// too.
#[test]
fn the_list_names_the_lints_where_they_alone_refuse_a_push() {
    for (found, listed_as) in [(0, "1 refused by the lints "), (1, "1 refused by `")] {
        let pushes = Pushes::with(&format!("{CHECKS}\nclippy = \"here\""));
        let modes = "[lint.free-function]\nmode = \"refuse\"\n";
        fs::write(pushes.company.at("build/lints.toml"), modes).expect("the settings");
        pushes.keeps(&pushes.clone().run(&["rev-parse", "main"]), "");
        pushes.finds_in(found);
        let refused = r#"{"file":"src/lamp.rs","line":1,"lint":"free-function","key":"lit","says":"fn lit belongs on Lamp"}"#;
        pushes.builds("fn lit() {\n    1;\n}\nfn dim() {\n    1;\n}\n", refused);
        pushes.waits(&["push", "origin", "lights"]);
        let tells = pushes.tells(1);
        assert!(tells.contains("fn lit belongs on Lamp"), "{tells}");
        assert_eq!(pushes.tip(LIGHTS), "");
        let listed = pushes.case.passes("ada", &["list", "1"]);
        assert!(listed.starts_with(listed_as), "{listed}");
    }
}

/// Breaks: say nothing where the other machine ran Clippy, so that its author takes the silence for a clean answer; hold the push
/// for it; or say it of a commit that the lints read.
#[test]
fn a_push_says_that_the_lints_did_not_look_where_no_build_here_ended() {
    let pushes = Pushes::with(&format!("{CHECKS}\nclippy = \"here\""));
    let modes = "[lint.free-function]\nmode = \"refuse\"\n";
    fs::write(pushes.company.at("build/lints.toml"), modes).expect("the settings");
    pushes.keeps(&pushes.clone().run(&["rev-parse", "main"]), "");
    let stand_in = StandIn {
        home: pushes.case.home.path(),
        tasks: pushes.case.folder.root(),
    };
    stand_in.serve(|_: Request<Pushed>| {
        Answer::of(&Looked::NotHere("its build failed".to_owned()))
    });
    let silent = "The lints did not look: this commit has no build here";
    let (is_pushed, said) = pushes.ends(&["push", "origin", "lights"]);
    assert!(is_pushed, "{said}");
    assert!(said.contains(silent), "{said}");
    assert_eq!(pushes.tip(LIGHTS), pushes.clone().head());

    let read = pushes.builds("fn lit() {\n    1;\n}\nfn dim() {\n    1;\n}\n", "");
    let (is_pushed, said) = pushes.ends(&["push", "origin", "lights"]);
    assert!(is_pushed, "{said}");
    assert!(!said.contains("The lints did not look"), "{said}");
    assert_eq!(pushes.tip(LIGHTS), read);
}

/// Breaks: leave the tests out where Clippy failed, so that their author mends twice; push all the same; name one place alone;
/// or list the push without the check that refused it.
#[test]
fn a_red_check_stops_no_later_one_and_pushes_nothing() {
    let pushes = Pushes::new();
    pushes.checks(
        "case \"$*\" in *clippy*) printf 'away: on the other machine, commit 0\\nerror: unused `lamp`\\n  --> src/lamp.rs:3:7\\n   |\\n\\nerror: unused \
         `bulb`\\n  --> src/bulb.rs:9:1\\n'; exit 101;; *--workspace*) exit 101;; esac",
    );
    pushes.waits(&["push", "origin", "lights"]);
    let tells = pushes.tells(1);
    assert!(tells.starts_with("**Not pushed: "), "{tells}");
    for place in [
        "src/lamp.rs:3:7 error: unused `lamp`",
        "src/bulb.rs:9:1 error: unused `bulb`",
        "`cargo clippy --locked`: run ",
        "`cargo test --workspace`: run ",
    ] {
        assert!(tells.contains(place), "{place}: {tells}");
    }
    assert!(!tells.contains("layers"), "{tells}");
    assert_eq!(pushes.tip(LIGHTS), "");
    let checks = [
        "cargo clippy --locked",
        "cargo test layers",
        "cargo test --workspace",
    ];
    assert_eq!(pushes.checked(), checks);
    let listed = pushes.case.passes("ada", &["list", "1"]);
    let refused = "1 refused by `cargo clippy --locked`, run 2 ";
    assert!(listed.starts_with(refused), "{listed}");
    let all = pushes.case.passes("ada", &["list", "--all"]);
    assert!(all.lines().any(|line| line.starts_with(refused)), "{all}");
}

/// Breaks: end before the push is over; print what a step found after the next one began, or once more at the end; print not
/// what it waits for, or a step more than once; end well where nothing was pushed; or leave its end to a message too.
#[test]
fn a_push_waits_for_its_end_and_prints_all_that_was_found() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("clippy");
    pushes.checks(&format!(
        "case \"$*\" in *clippy*) read code < '{0}'; printf 'error: unused `lamp`\\n  --> src/lamp.rs:3:7\\n'; exit $code;; \
         *--workspace*) read code < '{0}'; exit $code;; esac",
        goes_on.display()
    ));
    let mut call = pushes.call(&["push", "origin", "lights"]);
    let mut call = call.stderr(Stdio::piped()).spawn().expect("co runs");
    let mut lines = BufReader::new(call.stderr.take().expect("its words"));
    let mut said = String::new();
    // Each check ends once the push said that it waits for it.
    for (step, code) in [("waits for run 2, ", "101\n"), ("waits for run 4, ", "0\n")] {
        while !said.contains(step) {
            let read = lines.read_line(&mut said).expect("text");
            assert_ne!(read, 0, "{step}: {said}");
        }
        fs::write(&goes_on, code).expect("the check ends");
    }
    lines.read_to_string(&mut said).expect("text");
    let ended = call.wait().expect("its end");
    assert_eq!(ended.code(), Some(1), "{said}");
    let parts = [
        "co: not pushed yet: run 1 checks ",
        "co: the push waits for run 2, `cargo clippy --locked`",
        "src/lamp.rs:3:7 error: unused `lamp`",
        "co: the push waits for run 4, `cargo test --workspace`",
        "**Not pushed: ",
        "\n\nAll that was found: ",
    ];
    let places =
        parts.map(|part| said.find(part).unwrap_or_else(|| panic!("{part}: {said}")));
    assert!(places.is_sorted(), "{places:?}: {said}");
    assert!(!said.contains("What reaches the code"), "{said}");
    let steps = || said.lines().filter(|line| line.contains("waits for run"));
    let once: BTreeSet<&str> = steps().collect();
    assert_eq!(once.len(), steps().count(), "{said}");
    let (_, log) = said.trim_end().rsplit_once(": ").expect("its last line");
    let log = fs::read_to_string(log).expect("the output");
    assert_eq!(said.matches(parts[2]).count(), 1, "{said}");
    assert!(log.contains(parts[2]), "{log}");
    assert_eq!(pushes.tip(LIGHTS), "");

    pushes.checks("exit 0");
    let (is_pushed, said) = pushes.ends(&["push", "origin", "lights"]);
    assert!(is_pushed, "{said}");
    let last = said.lines().last().expect("a line");
    assert!(last.starts_with("**Pushed: "), "{said}");
    assert_eq!(pushes.tip(LIGHTS), pushes.clone().head());
    for id in [1, 5] {
        let reading = pushes.runs().reading(id).expect("who reads it");
        assert_eq!(reading, Reading::Printed, "{id}");
    }
}

/// Breaks: print what the earlier step found once the later one is over; or tell the error of the later one alone, and its
/// author mends what the earlier one found after the next push.
#[test]
fn an_error_in_a_later_step_hides_nothing_that_was_found() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("--workspace");
    pushes.checks(&format!(
        "case \"$*\" in *clippy*) printf 'error: unused `lamp`\\n  --> src/lamp.rs:3:7\\n'; exit 101;; *--workspace*) echo up > \
         '{}'; read code < '{}'; exit $code;; esac",
        pushes.case.path("asked").display(),
        goes_on.display()
    ));
    let call = pushes.call(&["push", "origin", "lights"]);
    // The later check still runs.
    pushes.starts(call, "src/lamp.rs:3:7 error: unused `lamp`");
    pushes.halted();
    let lost = pushes.runs().folder().join("4.json");
    fs::remove_file(&lost).expect("the run of the later check");
    let tells = pushes.tells(1);
    fs::write(goes_on, "0\n").expect("the later check ends");
    assert!(tells.starts_with("**Not pushed: "), "{tells}");
    for part in [
        "src/lamp.rs:3:7 error: unused `lamp`",
        "how the checks of this step ended is not known: ",
    ] {
        assert!(tells.contains(part), "{part}: {tells}");
    }
    assert_eq!(pushes.tip(LIGHTS), "");
}

/// A session ends a command with each process that descends from it. Breaks: end the run with the call; take the end for read by it; or start the
/// checks anew for a second call.
#[test]
fn a_push_whose_call_is_cut_off_goes_on_and_a_message_tells_its_end() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("clippy");
    pushes.waits(&["push", "origin", "lights"]);
    pushes.halted();
    let reading = || pushes.runs().reading(1).expect("who reads it");
    assert_eq!(reading(), Reading::Waits);
    pushes.cut_off();
    assert_eq!(reading(), Reading::Nobody);
    let said = pushes.waits(&["push", "origin", "lights"]);
    assert!(said.contains("run 1 checks "), "{said}");
    pushes.cut_off();
    fs::write(goes_on, "0\n").expect("it passes");
    let tells = pushes.tells(1);
    assert!(tells.starts_with("**Pushed: "), "{tells}");
    assert_eq!(pushes.tip(LIGHTS), pushes.clone().head());
    assert_eq!(reading(), Reading::Nobody);
}

/// Breaks: say nothing of the runs before it; or count one that is over, one that goes on, one that the other machine did not
/// answer, or one by hand, which was added before it and has its turn after it.
#[test]
fn a_push_says_how_many_wait_before_it() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("lamps");
    pushes.case.passes("ada", &added("cargo test lamps"));
    pushes.halted();
    let waits = |push| {
        let what = What {
            lane: Lane::Away,
            push,
            ..What::of("bo", pushes.clone(), ["cargo", "test", "--workspace"])
        };
        let now = At::from(Timestamp::now());
        pushes.runs().add(what, now).expect("it is queued")
    };
    let check = || Some(OfPush::Checks(1));
    let (over, by_hand, before) = (waits(check()), waits(None), waits(check()));
    let unanswered = waits(check());
    drop(over);
    let runs = pushes.runs();
    let mut shut = runs.one(5).expect("the run").entry;
    shut.shut = Some(Shut {
        at: At::from(Timestamp::now()),
        newest: 5,
        others: Vec::new(),
    });
    let shut = serde_json::to_vec(&shut).expect("a run");
    fs::write(runs.folder().join("5.json"), shut).expect("its file");
    let call = pushes.call(&["push", "origin", "lights"]);
    let said = pushes.starts(call, "co: the push waits for ");
    let place =
        "run 7, `cargo clippy --locked`, which waits in the queue behind 1 other\n";
    assert!(said.contains(place), "{said}");
    drop((by_hand, before, unanswered));
    fs::write(goes_on, "0\n").expect("it passes");
    assert!(pushes.tells(6).starts_with("**Pushed: "));
}

/// Break: wait for ever for a run that somebody took out, or say that it was pushed.
#[test]
fn a_push_that_was_taken_out_ends_its_call() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("clippy");
    let call = pushes
        .call(&["push", "origin", "lights"])
        .stderr(Stdio::piped())
        .spawn();
    let call = call.expect("co runs");
    pushes.halted();
    pushes
        .case
        .passes("ada", &["out", "1", "--because", "another way"]);
    let ran = call.wait_with_output().expect("it ends");
    let said = String::from_utf8(ran.stderr).expect("text");
    assert_eq!(ran.status.code(), Some(1), "{said}");
    let why = "**Nothing was pushed:** its run 1 taken out by ada: another way";
    assert!(said.contains(why), "{said}");
    drop(goes_on);
}

/// Break: say that nothing was pushed of a run that died while it sent the commit.
#[test]
fn a_push_whose_run_died_while_it_sent_may_have_gone() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("no check");
    let asked = pushes.case.path("asked");
    let hook = format!(
        "#!/bin/sh\necho up > '{}'\nread code < '{}'\n",
        asked.display(),
        goes_on.display()
    );
    let place = pushes.there().join("hooks/pre-receive");
    place.script(&hook).expect("a hook");
    let call = pushes
        .call(&["push", "origin", "lights"])
        .stderr(Stdio::piped())
        .spawn();
    let call = call.expect("co runs");
    pushes.halted();
    let entry = pushes.runs().one(1).expect("the run").entry;
    let own = entry.process.expect("its process").pid;
    kill(unistd::Pid::from_raw(own.0), Signal::SIGKILL).expect("it dies");
    fs::write(goes_on, "0\n").expect("git goes on");
    let ran = call.wait_with_output().expect("it ends");
    let said = String::from_utf8(ran.stderr).expect("text");
    assert_eq!(ran.status.code(), Some(1), "{said}");
    let why = "**Your push may not have gone:** its run 1 died";
    assert!(said.contains(why), "{said}");
}

/// Break: take the call of another member for the one that its owner reads, so that no message tells the owner.
#[test]
fn a_push_that_another_member_waited_for_too_is_told_to_its_owner() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("clippy");
    let words = ["push", "origin", "lights"];
    pushes.waits(&words);
    pushes.halted();
    let mut other = pushes.case.co(&pushes.clone(), "grace");
    other.args(["git", "--"]).args(words);
    let said = pushes.starts(other, "co: not pushed yet: ");
    assert!(said.contains("Cut off, it hears no more of it"), "{said}");
    let other = pushes.waiting.borrow_mut().pop().expect("grace's call");
    pushes.cut_off();
    let reading = || pushes.runs().reading(1).expect("who reads it");
    assert_eq!(reading(), Reading::Nobody);
    fs::write(goes_on, "0\n").expect("it passes");
    let ran = other.wait_with_output().expect("it ends");
    assert!(ran.status.success(), "it is pushed");
    assert_eq!(reading(), Reading::Nobody);
}

/// Break: keep the message about an end back that was printed where nobody reads any more.
#[test]
fn an_end_that_nobody_could_read_is_told_by_a_message() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("clippy");
    let call = pushes
        .call(&["push", "origin", "lights"])
        .stderr(Stdio::piped())
        .spawn();
    let mut call = call.expect("co runs");
    pushes.halted();
    drop(call.stderr.take());
    fs::write(goes_on, "0\n").expect("it passes");
    assert_eq!(call.wait().expect("it ends").code(), Some(0));
    let reading = pushes.runs().reading(1).expect("who reads it");
    assert_eq!(reading, Reading::Nobody);
}

/// Break: name a check that the job of another one does as if it had its own.
#[test]
fn a_push_names_no_check_that_another_one_s_job_does() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("clippy");
    // The last check halts too: one that ends at once is over before the push looks, and is not named.
    pushes.checks(&format!(
        "case \"$*\" in *clippy*|*--workspace*) echo up > '{}'; read code < '{}'; exit $code;; esac",
        pushes.case.path("asked").display(),
        goes_on.display()
    ));
    let call = pushes
        .call(&["push", "origin", "lights"])
        .stderr(Stdio::piped())
        .spawn();
    let mut call = call.expect("co runs");
    let mut lines = BufReader::new(call.stderr.take().expect("its words"));
    pushes.halted();
    let runs = pushes.runs();
    let carried = What {
        carried_by: Some(2),
        ..runs.one(2).expect("a check").entry.what
    };
    let carried = runs
        .add(carried, SystemClock.now().into())
        .expect("a place");
    fs::write(&goes_on, "0\n").expect("it passes");
    pushes.halted();
    let mut said = String::new();
    while !said.contains("`cargo test --workspace`") {
        let read = lines.read_line(&mut said).expect("text");
        assert_ne!(read, 0, "it names each check: {said}");
    }
    fs::write(goes_on, "0\n").expect("it passes");
    lines.read_to_string(&mut said).expect("text");
    assert!(call.wait().expect("it ends").success(), "{said}");
    let named = format!("waits for run {},", carried.id());
    assert!(!said.contains(&named), "{said}");
}

/// Break: end a push that went as one whose end is not known, since the note of that was not written.
#[test]
fn a_push_whose_end_is_not_noted_as_printed_ends_as_it_went() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("clippy");
    let call = pushes
        .call(&["push", "origin", "lights"])
        .stderr(Stdio::piped())
        .spawn();
    let call = call.expect("co runs");
    pushes.halted();
    let printed = pushes.runs().folder().join("1.printed");
    fs::create_dir(printed).expect("a folder in its place");
    fs::write(goes_on, "0\n").expect("it passes");
    let ran = call.wait_with_output().expect("it ends");
    let said = String::from_utf8(ran.stderr).expect("text");
    assert_eq!(ran.status.code(), Some(0), "{said}");
    assert!(said.contains("**Pushed: "), "{said}");
}

/// Breaks: leave the command out of the words of a push that did not go; let another member change the owner's files, or
/// commit for the owner; take a run without a patch for one; or leave a whole file out for one place that changed.
#[test]
fn a_push_names_the_command_that_makes_the_safe_rewrites() {
    let pushes = Pushes::new();
    let clone = pushes.clone();
    pushes.checks("case \"$*\" in *clippy*) exit 101;; esac");
    let patch = "diff --git a/lamp b/lamp\n--- a/lamp\n+++ b/lamp\n@@ -1 +1 @@\n-lamp\n\\ No newline at end of file\n+bulb\n";
    let head = clone.head();
    let kept = pushes.runs().log(2).with_extension("patch");
    fs::create_dir_all(kept.parent().expect("a folder")).expect("the queue's folder");
    fs::write(&kept, patch).expect("a patch");
    pushes.waits(&["push", "origin", "lights"]);

    let tells = pushes.tells(1);
    assert!(
        tells.contains("  - `co run mend 2` makes the rewrites that the compiler calls safe for what this run compiled, in lamp;"),
        "{tells}"
    );
    let others = pushes.case.refused("grace", &["mend", "2"]);
    assert!(others.contains("run 2 is ada's"), "{others}");
    let holds = || fs::read_to_string(clone.join("lamp")).expect("a file");
    assert_eq!(holds(), "lamp");
    let said = pushes.case.passes("ada", &["mend", "2"]);
    assert!(
        said.starts_with("rewritten, not committed: lamp;"),
        "{said}"
    );
    assert_eq!(holds(), "bulb\n");
    assert_eq!(clone.head(), head);
    let again = pushes.case.passes("ada", &["mend", "2"]);
    assert_eq!(again, "nothing to do, they hold it already: lamp\n");
    fs::write(clone.join("lamp"), "candle").expect("a file");
    let changed = pushes.case.passes("ada", &["mend", "2"]);
    assert_eq!(
        changed,
        "not rewritten where they changed since: lamp; run Clippy again for what is left\n"
    );
    let two = "diff --git a/lamp b/lamp\n--- a/lamp\n+++ b/lamp\n@@ -1,4 +1,4 @@\n-lamp\n+bulb\n 2\n 3\n 4\n@@ -9,4 +9,4 @@\n 9\n 10\n 11\n-lamp\n+bulb\n";
    fs::write(&kept, two).expect("a patch");
    let lines = |first: &str, last: &str| {
        format!("{first}\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n{last}\n")
    };
    fs::write(clone.join("lamp"), lines("candle", "lamp")).expect("a file");
    let partly = pushes.case.passes("ada", &["mend", "2"]);
    assert_eq!(holds(), lines("candle", "bulb"), "{partly}");
    for told in ["rewritten, not committed: lamp;", "changed since: lamp;"] {
        assert!(partly.contains(told), "{partly}");
    }
    let none = pushes.case.refused("ada", &["mend", "3"]);
    assert!(none.contains("offers no rewrite"), "{none}");
}

/// Breaks: check the older commit to its end; leave one of its checks in the queue; or check the same commit twice.
#[test]
fn a_newer_commit_takes_the_place_of_the_one_under_way() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("clippy");
    pushes.waits(&["push", "origin", "lights"]);
    pushes.halted();
    let said = pushes.waits(&["push", "origin", "lights"]);
    assert!(
        said.contains("run 1 checks ") && said.contains(" since "),
        "{said}"
    );
    let newer = pushes.commits("bulb");
    pushes.checks("exit 0");
    let said = pushes.waits(&["push", "origin", "lights"]);
    assert!(said.contains("not pushed yet: run 4 checks "), "{said}");
    for old in [1, 2] {
        let state = pushes.runs().one(old).expect("the run").state;
        assert!(matches!(state, State::Out { .. }), "{old}: {state}");
    }
    let tells = pushes.tells(4);
    assert!(tells.starts_with("**Pushed: "), "{tells}");
    assert_eq!(pushes.tip(LIGHTS), newer);
    drop(goes_on);
}

/// Breaks: have each check of a step be a job; or list one that another's job does as if it had its own.
#[test]
fn the_checks_of_a_step_are_one_job_and_the_list_says_so() {
    let pushes = Pushes::new();
    let runs = pushes.runs();
    let repo = "ada/engine".parse().expect("a repository");
    let clone = pushes.clone();
    let commit = clone.head().parse().expect("a commit");
    let check = |words: &str| What {
        owner: "ada".to_owned(),
        ..What::by_itself(
            (&repo, &clone, &commit),
            words.split(' ').map(str::to_owned).collect(),
        )
    };
    assert!(What::one_job(Vec::new()).is_none());
    let job = What::one_job(vec![check("cargo clippy"), check("cargo test layers")]);
    let job = job.expect("a job");
    let [carried] = &job.carries[..] else {
        panic!("{job:?}");
    };
    let carried = carried.clone();
    assert_eq!(
        (job.said(), carried.said()),
        ("cargo clippy".to_owned(), "cargo test layers".to_owned())
    );
    let now = At::from(Timestamp::now());
    let first = runs.add(job, now).expect("it is queued");
    let second = What {
        carried_by: Some(first.id()),
        ..carried
    };
    assert!(!second.takes_place_there());
    let second = runs.add(second, now).expect("it is queued");
    let listed = pushes.case.passes("ada", &["list"]);
    let told: Vec<&str> = listed
        .lines()
        .filter(|line| line.contains(", in the job of run 1"))
        .collect();
    assert_eq!(told.len(), 1, "{listed}");
    assert!(told[0].contains("cargo test layers"), "{listed}");
    drop((first, second));
}

/// Break: take out the push alone, and its checks go on.
#[test]
fn a_push_taken_out_takes_its_checks_along() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("clippy");
    pushes.waits(&["push", "origin", "lights"]);
    pushes.halted();
    pushes
        .case
        .passes("ada", &["out", "1", "--because", "another way"]);
    for run in [1, 2] {
        let state = pushes.runs().one(run).expect("the run").state;
        assert!(matches!(state, State::Out { .. }), "{run}: {state}");
    }
    assert_eq!(pushes.tip(LIGHTS), "");
    drop(goes_on);
}

/// Breaks: build the checks of a push in the folder of the branch that the clone stands on, not of the one that it sends.
#[test]
fn the_checks_of_a_push_are_runs_of_the_branch_that_it_sends() {
    let pushes = Pushes::new();
    pushes.waits(&["push", "origin", "HEAD:lamps"]);
    pushes.tells(1);
    let branches = [2, 3, 4].map(|id| pushes.over(id).what.branch);
    assert_eq!(branches, ["lamps"; 3].map(|name| Some(name.to_owned())));
}

/// Breaks: take the older push out and name no branch that it alone would have sent; or name one that the newer one sends.
#[test]
fn a_branch_that_the_newer_push_does_not_send_is_named() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("clippy");
    pushes.clone().run(&["branch", "lamps"]);
    pushes.waits(&["push", "origin", "lights", "lamps"]);
    pushes.halted();
    pushes.commits("bulb");
    pushes.checks("exit 0");
    let said = pushes.waits(&["push", "origin", "lights"]);
    let unsent = "nothing sends lamps any more";
    assert!(said.contains(unsent), "{said}");
    let state = pushes.runs().one(1).expect("the run").state;
    assert!(state.to_string().contains(unsent), "{state}");
    pushes.over(4);
    drop(goes_on);
}

/// Breaks: refuse the newer push since the one under way is over by then; or name what that one sent as left behind.
#[test]
fn a_push_that_ends_while_the_newer_one_is_made_holds_nothing_up() {
    let pushes = Pushes::new();
    let clone = pushes.clone();
    // The push under way is known once git asks the remote for its refs.
    let git = format!(
        "#!/bin/sh\ncase \"$*\" in *ls-remote*) '{}' run out 2 --because over >&2 ;; esac\nPATH='{}' exec git \"$@\"\n",
        pushes.company.at("bin/co").display(),
        env::var("PATH").expect("a PATH")
    );
    pushes.case.path("bin/git").script(&git).expect("a git");
    pushes.goes(&["push", "-o", "unchecked=first", "origin", "lights"]);
    pushes.commits("bulb");
    clone.run(&["branch", "lamps"]);
    let goes_on = pushes.halts("clippy");
    pushes.waits(&["push", "origin", "lights", "lamps"]);
    pushes.halted();
    clone.run(&["reset", "-q", "--hard", "main"]);
    let newer = pushes.commits("other");
    pushes.checks("exit 0");
    let said = pushes.waits(&["push", "--force", "origin", "lights"]);
    assert!(!said.contains("nothing sends"), "{said}");
    let state = pushes.runs().one(2).expect("the run").state;
    assert!(state.to_string().ends_with(": over"), "{state}");
    pushes.over(5);
    assert_eq!(pushes.tip(LIGHTS), newer);
    drop(goes_on);
}

/// Breaks: leave a check out without a word; or ask the settings for the tests, which the queue starts without them.
#[test]
fn a_check_that_the_queue_does_not_start_is_named_at_the_push() {
    let pushes = Pushes::with("away = \"away\"");
    let lanes = pushes.company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let (before, after) = settings.split_once("programs = [").expect("a list");
    let (_, after) = after.split_once(']').expect("its end");
    let settings = format!("{before}programs = [\"cargo check\"]{after}");
    fs::write(&lanes, settings).expect("the settings");
    let clippy = "`cargo clippy --workspace --all-targets` checks no push here";
    let tests = "`cargo test --workspace --no-fail-fast` checks no push here";
    let said = pushes.waits(&["push", "origin", "lights"]);
    assert!(said.contains(clippy) && !said.contains(tests), "{said}");
    let left = "`cargo clippy --workspace --all-targets` did not run, since";
    let tells = pushes.tells(1);
    assert!(tells.contains(left), "{tells}");
}

/// Breaks: look for what cleared a commit among the runs since the commit was made, by another clock than this one's; or read
/// those that go on alone.
#[test]
fn a_commit_made_by_a_clock_ahead_of_this_one_is_sent_once() {
    let pushes = Pushes::new();
    let ahead = SystemClock.now() + SignedDuration::from_hours(24);
    let amended = Command::new("git")
        .args(["commit", "-q", "--amend", "-m", "tomorrow"])
        .env("GIT_COMMITTER_DATE", ahead.to_string())
        .current_dir(pushes.clone())
        .status();
    assert!(amended.expect("git runs").success());
    pushes.waits(&["push", "origin", "lights"]);
    let tells = pushes.tells(1);
    assert!(tells.starts_with("**Pushed: "), "{tells}");
    // The next run leaves those that are over behind.
    pushes
        .case
        .passes("ada", &["add", "--", "cargo", "test", "lamps"]);
    pushes.over(5);
    assert!(pushes.told().is_some_and(|told| told.contains("in run 1")));
    pushes.goes(&["push", "origin", "lights:lamps"]);
}

/// The folder of a push may go while its run reads it: the manifest that names the checks is then found no more. Break: take
/// that for a commit that has nothing to check, and its next push goes at once.
#[test]
fn a_push_whose_folder_goes_leaves_its_commit_unchecked() {
    let pushes = Pushes::with("away = \"away\"");
    let clone = pushes.clone();
    let tree = pushes.case.path("tree");
    clone.run(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        &tree.to_string_lossy(),
        "lights",
    ]);
    // The last that a run asks git of the folder before it looks for the manifest.
    let git = format!(
        "#!/bin/sh\nPATH='{path}'\ngit \"$@\"\nended=$?\n\
         case \"$*\" in *--show-prefix*) [ -e '{run}' ] && rm -rf '{tree}';; esac\nexit $ended\n",
        path = env::var("PATH").expect("a PATH"),
        run = pushes.runs().folder().join("1.json").display(),
        tree = tree.display(),
    );
    let bin = pushes.case.path("bin");
    fs::create_dir_all(&bin).expect("a folder");
    bin.join("git").script(&git).expect("a script");
    let mut co = pushes.case.co(&tree, "ada");
    co.args(["git", "--", "push", "origin", "HEAD:refs/heads/lights"]);
    pushes.starts(co, "co: not pushed yet: ");
    let tells = pushes.tells(1);
    assert!(
        tells.starts_with("**Not pushed: ")
            && tells.contains("none of its checks is known any more"),
        "{tells}"
    );
    fs::remove_file(bin.join("git")).expect("git again");
    pushes.waits(&["push", "origin", "lights"]);
}

/// Breaks: say that each check passed where none ran; or have the next push of the commit look again.
#[test]
fn a_push_whose_checks_have_nothing_to_run_says_so() {
    let pushes = Pushes::with("away = \"away\"\npush = [[\"cargo test --workspace\"]]");
    let main = pushes.clone().run(&["rev-parse", "main"]);
    let known = TWO_TESTS.replace(r#"[["src/mac.rs","it_wakes"]]"#, "[]");
    pushes.case.keeps(&known.replace("COMMIT", &main));
    pushes.waits(&["push", "origin", "lights"]);
    let tells = pushes.tells(1);
    assert!(
        tells.starts_with("**Pushed: ")
            && tells.contains("no check had anything to run on it"),
        "{tells}"
    );
    assert_eq!(pushes.checked(), [""; 0]);
    let told = pushes.told().expect("what cleared it");
    assert_eq!(
        told,
        "no check had anything to run on this commit before its push, in run 1\n"
    );
    pushes.goes(&["push", "origin", "lights:lamps"]);
}

/// Breaks: read the commit of the first branch alone; or give a branch the commit of another.
#[test]
fn branches_at_one_commit_go_together_and_at_two_they_do_not() {
    let pushes = Pushes::new();
    let older = pushes.clone().head();
    pushes.clone().run(&["branch", "lamps"]);
    pushes.waits(&["push", "origin", "lights", "lamps"]);
    pushes.over(1);
    assert_eq!(pushes.tip(LIGHTS), older);
    assert_eq!(pushes.tip("refs/heads/lamps"), older);
    pushes.commits("bulb");
    pushes.clone().run(&["branch", "bulbs", &older]);
    let said = pushes.refused(&["push", "origin", "lights", "bulbs"]);
    assert!(said.contains("Push each branch by itself"), "{said}");
    assert_eq!(pushes.tip(LIGHTS), older);
}

/// Break: ask git with the words of the push alone, and `-q` has it name no branch.
#[test]
fn a_push_that_is_to_be_quiet_is_checked_too() {
    let pushes = Pushes::new();
    for (id, quiet) in [(1, "-q"), (5, "--quiet")] {
        let commit = pushes.commits(quiet.trim_start_matches('-'));
        pushes.waits(&["push", quiet, "origin", "lights"]);
        pushes.over(id);
        assert_eq!(pushes.tip(LIGHTS), commit, "{quiet}");
    }
}

/// Breaks: take the push under way out before the new one can start; or force over what the ref holds once the checks can
/// start, whatever git compared.
#[test]
fn a_forced_push_over_another_commit_than_git_compared_leaves_the_one_under_way() {
    let pushes = Pushes::new();
    let clone = pushes.clone();
    let older = clone.head();
    pushes.goes(&["push", "-o", "unchecked=first", "origin", "lights"]);
    pushes.commits("bulb");
    let goes_on = pushes.halts("clippy");
    pushes.waits(&["push", "origin", "lights"]);
    pushes.halted();
    clone.run(&["reset", "-q", "--hard", "main"]);
    pushes.commits("other");
    let hook = clone.join(".git/hooks/pre-push");
    for changes in [format!("{LIGHTS} refs/heads/main"), format!("-d {LIGHTS}")] {
        let there = pushes.there();
        let script = format!(
            "#!/bin/sh\ncat > /dev/null\nenv -u GIT_DIR git --git-dir='{}' update-ref {changes}\n",
            there.display()
        );
        hook.script(&script).expect("a hook");
        let said = pushes.refused(&["push", "--force", "origin", "lights"]);
        assert!(said.contains("nothing was sent"), "{said}");
        let state = pushes.runs().one(2).expect("the run").state;
        assert!(state.open(), "{changes}: {state}");
        there.run(&["update-ref", LIGHTS, &older]);
    }
    fs::write(goes_on, "1\n").expect("it fails");
    pushes.over(2);
}

/// Breaks: say nothing of the signal that ended git; or add to git's own words.
#[test]
fn a_push_whose_git_a_signal_ended_says_so() {
    let pushes = Pushes::new();
    let hook = pushes.clone().join(".git/hooks/pre-push");
    let mine = "co: nothing was sent: ";
    hook.script("#!/bin/sh\nkill -KILL $PPID\n")
        .expect("a hook");
    let said = pushes.refused(&["push", "origin", "lights"]);
    assert!(
        said.ends_with(&format!("{mine}a signal ended git, 9\n")),
        "{said}"
    );
    hook.script("#!/bin/sh\necho too dark >&2\nexit 1\n")
        .expect("a hook");
    let said = pushes.refused(&["push", "origin", "lights"]);
    assert!(said.contains("too dark") && !said.contains(mine), "{said}");
    assert_eq!(pushes.tip(LIGHTS), "");
}

/// Break: have the branch that the clone stands on follow what another one is pushed to.
#[test]
fn the_branch_that_is_pushed_follows_and_no_other() {
    let pushes = Pushes::new();
    pushes.clone().run(&["branch", "lamps"]);
    pushes.waits(&["push", "-u", "origin", "lamps"]);
    let all = pushes.git(&["config", "--get-regexp", "^branch\\."]);
    let all = String::from_utf8(all.stdout).expect("text");
    assert_eq!(
        all,
        "branch.lamps.remote origin\nbranch.lamps.merge refs/heads/lamps\n"
    );
    pushes.over(1);
}

/// Breaks: push by a way of its own, which asks no stop; or ask it of the session that runs git, which is none.
#[test]
fn a_stop_that_comes_during_the_checks_holds_the_push() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("--workspace");
    pushes.case.planned(
        "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n\
         | Brakes: its part | ada (took; was free (developer)) |  | 1 |  | open |\n",
    );
    pushes.waits(&["push", "origin", "lights"]);
    pushes.halted();
    pushes.case.holds_but(&["Lights"]);
    // The stop judges a push to GitHub alone, and holds it before git asks that address.
    let address = "https://github.com/ada/engine.git";
    pushes
        .clone()
        .run(&["remote", "set-url", "--push", "origin", address]);
    fs::write(goes_on, "0\n").expect("it passes");
    let tells = pushes.tells(1);
    assert!(tells.starts_with("**Not pushed: "), "{tells}");
    assert!(tells.contains("nothing was sent: "), "{tells}");
    assert_eq!(pushes.tip(LIGHTS), "");
}

/// Breaks: send the commit past the clone's hook; judge or run the push where the member stood; ask the stop once
/// more, of a session that is none, and say so; or list the push as one that a check refused.
#[test]
fn a_hook_that_refuses_after_the_checks_holds_the_push() {
    let pushes = Pushes::new();
    let goes_on = pushes.halts("--workspace");
    let clone = pushes.clone();
    let mut elsewhere = pushes.case.co(&pushes.there(), "ada");
    elsewhere.args([
        "git",
        "--",
        "-C",
        &clone.to_string_lossy(),
        "push",
        "origin",
        "lights",
    ]);
    pushes.starts(elsewhere, "co: not pushed yet: ");
    pushes.halted();
    clone
        .join(".git/hooks/pre-push")
        .script("#!/bin/sh\necho 'a word of ours' >&2\nexit 1\n")
        .expect("a hook");
    fs::write(goes_on, "0\n").expect("it passes");
    let tells = pushes.tells(1);
    assert!(tells.starts_with("**Not pushed: "), "{tells}");
    assert!(tells.contains("a word of ours"), "{tells}");
    assert!(!tells.contains("the stop"), "{tells}");
    let listed = pushes.case.passes("ada", &["list", "1"]);
    let kept = "1 refused by git or a rule after its checks ";
    assert!(listed.starts_with(kept), "{listed}");
    assert_eq!(pushes.tip(LIGHTS), "");
}

/// Breaks: check a commit again that passed; or take one that failed for one that passed.
#[test]
fn a_commit_that_passed_goes_at_once() {
    let pushes = Pushes::new();
    pushes.checks("exit 1");
    pushes.waits(&["push", "origin", "lights"]);
    pushes.over(1);
    assert_eq!(pushes.told(), None);
    pushes.checks("exit 0");
    pushes.waits(&["push", "origin", "lights"]);
    pushes.over(5);
    assert_eq!(pushes.tip(LIGHTS), pushes.clone().head());
    let told = pushes.told().expect("what passed");
    for check in [
        "in run 5,",
        "`cargo clippy --locked`",
        "`cargo test --workspace`",
    ] {
        assert!(told.contains(check), "{check}: {told}");
    }
    let runs = pushes.runs().all().expect("the runs").len();
    pushes.goes(&["push", "origin", "lights:lamps"]);
    assert_eq!(pushes.tip("refs/heads/lamps"), pushes.clone().head());
    assert_eq!(pushes.runs().all().expect("the runs").len(), runs);
}

/// Breaks: hand git the option; keep no reason; take none; or let the commit's next push go by it too.
#[test]
fn a_push_goes_unchecked_with_a_reason_that_stays() {
    let pushes = Pushes::new();
    let said = pushes.refused(&["push", "-o", "unchecked=", "origin", "lights"]);
    assert!(said.contains("says why"), "{said}");
    let why = "unchecked=main is red";
    let said = pushes.goes(&["push", "-o", why, "origin", "lights"]);
    assert!(
        said.contains("this push is not checked: main is red"),
        "{said}"
    );
    assert_eq!(pushes.tip(LIGHTS), pushes.clone().head());
    let run = pushes.runs().one(1).expect("the run").entry;
    assert_eq!(
        run.cleared,
        Some(Cleared::Unchecked("main is red".to_owned()))
    );
    let told = pushes.told().expect("the reason");
    assert_eq!(told, "it was pushed unchecked: main is red\n");
    assert_eq!(pushes.checked(), [""; 0]);
    pushes.waits(&["push", "origin", "lights:lamps"]);
    pushes.over(2);
}

/// Break: force without a lease, and the commit that somebody pushed during the checks is gone.
#[test]
fn a_forced_push_overwrites_no_commit_that_came_during_its_checks() {
    let pushes = Pushes::new();
    let clone = pushes.clone();
    pushes.goes(&["push", "-o", "unchecked=first", "origin", "lights"]);
    let first = clone.head();
    clone.run(&["commit", "-q", "--amend", "-m", "another lamp"]);
    let said = pushes.refused(&["push", "origin", "lights"]);
    assert!(said.contains("rejected"), "{said}");
    let goes_on = pushes.halts("clippy");
    pushes.waits(&["push", "--force", "origin", "lights"]);
    pushes.halted();
    let theirs = clone.run(&["commit-tree", "-p", &first, "-m", "theirs", "HEAD^{tree}"]);
    let to = pushes.there();
    clone.run(&[
        "push",
        "-q",
        &to.to_string_lossy(),
        &format!("{theirs}:{LIGHTS}"),
    ]);
    fs::write(goes_on, "0\n").expect("it passes");
    let tells = pushes.tells(1 + 1);
    assert!(tells.contains("stale info"), "{tells}");
    assert_eq!(pushes.tip(LIGHTS), theirs);
    pushes.goes(&["push", "-f", "origin", "lights"]);
    assert_eq!(pushes.tip(LIGHTS), clone.head());
}

/// Breaks: take what one branch holds there for what the other does; or ask for the first alone.
#[test]
fn branches_are_forced_together_each_over_what_it_holds() {
    let pushes = Pushes::new();
    let clone = pushes.clone();
    let first = ["push", "-o", "unchecked=first", "origin"];
    pushes.goes(&[&first[..], &["lights"]].concat());
    pushes.commits("bulb");
    pushes.goes(&[&first[..], &["lights:lamps"]].concat());
    let alone = clone.run(&["commit-tree", "-m", "alone", "HEAD^{tree}"]);
    clone.run(&["reset", "-q", "--soft", &alone]);
    pushes.waits(&["push", "--force", "origin", "lights", "lights:lamps"]);
    pushes.over(1 + 2);
    assert_eq!(pushes.tip(LIGHTS), alone);
    assert_eq!(pushes.tip("refs/heads/lamps"), alone);
}

/// Breaks: ask for checks of what no check is for; or start some before the clone's hook searched the commits.
#[test]
fn a_push_of_no_branch_starts_no_check_and_one_that_the_hook_refuses_neither() {
    let pushes = Pushes::new();
    let clone = pushes.clone();
    clone.run(&["tag", "v1"]);
    let said = pushes.goes(&["push", "origin", "v1"]);
    assert!(said.contains("this push is not checked: "), "{said}");
    pushes.goes(&["push", "origin", "lights:main"]);
    pushes.goes(&["push", "--dry-run", "origin", "lights"]);
    pushes.goes(&["push", "-o", "unchecked=first", "origin", "lights"]);
    pushes.goes(&["push", "origin", ":lights"]);
    assert_eq!(pushes.tip(LIGHTS), "");
    clone
        .join(".git/hooks/pre-push")
        .script("#!/bin/sh\necho 'a word of ours' >&2\nexit 1\n")
        .expect("a hook");
    let said = pushes.refused(&["push", "origin", "lights"]);
    assert!(said.contains("a word of ours"), "{said}");
    clone.run(&["branch", "bulbs", "main"]);
    fs::remove_file(clone.join(".git/hooks/pre-push")).expect("no hook");
    let said = pushes.refused(&["push", "origin", "lights", "bulbs"]);
    assert!(said.contains("Push each branch by itself"), "{said}");
    assert_eq!(pushes.checked(), [""; 0]);
}

/// Breaks: hold a push back whose runs no other machine takes; or refuse Clippy there.
#[test]
fn a_repository_whose_runs_stay_here_is_pushed_unchecked() {
    let pushes = Pushes::with(&format!("push = [[\"cargo clippy\"]]\n{NAMED}"));
    let said = pushes.goes(&["push", "origin", "lights"]);
    assert!(
        said.contains("the runs of its repository stay on this machine"),
        "{said}"
    );
    assert_eq!(pushes.tip(LIGHTS), pushes.clone().head());
    pushes.case.passes("ada", &["add", "--", "cargo", "clippy"]);
    pushes.over(1);
}

/// The words after `co run` that add `command`.
fn added(command: &str) -> Vec<&str> {
    ["add", "--"]
        .into_iter()
        .chain(command.split_whitespace())
        .collect()
}

/// Breaks: queue a whole run that a push makes; or refuse a test that its writer names, or a run that no push makes.
#[test]
fn what_a_push_runs_is_not_started_by_hand_but_for_named_tests() {
    let pushes = Pushes::with(&format!("{CHECKS}\n{NAMED}"));
    for (command, whole) in [
        ("cargo clippy -p engine", "Clippy"),
        ("cargo test --workspace --no-fail-fast", "the tests"),
        ("cargo test --workspace --test lamps", "the tests"),
        ("cargo test -p engine", "the tests"),
    ] {
        let said = pushes.case.refused("ada", &added(command));
        let runs = format!("`git push` runs {whole} by itself");
        assert!(said.contains(&runs), "{command}: {said}");
    }
    assert_eq!(pushes.runs().all().expect("the runs").len(), 0);
    for (id, command) in [(1, "cargo test --test lamps a_name"), (2, "cargo check")] {
        pushes.case.passes("ada", &added(command));
        pushes.over(id);
    }
}

/// Breaks: hold the manager, a measurement or a test for this machine alone to the names; or refuse what no push
/// runs, in another workspace of the clone or where the settings say nothing.
#[test]
fn a_whole_run_starts_by_hand_where_the_settings_or_its_reason_let_it() {
    let pushes = Pushes::with(&format!("{CHECKS}\n{NAMED}"));
    let (whole, mac) = (["--", "cargo", "test"], ["add", "--mac", "macos"]);
    let measures = ["add", "--front", "measurement"];
    for (id, name, add) in [
        (1, "manager", &["add"][..]),
        (2, "ada", &mac[..]),
        (3, "ada", &measures[..]),
    ] {
        pushes.case.passes(name, &[add, &whole[..]].concat());
        pushes.over(id);
    }
    let tools = pushes.clone().join("tools");
    fs::create_dir(&tools).expect("a folder");
    fs::write(tools.join("Cargo.toml"), "[workspace]\n").expect("a manifest");
    let ran = pushes
        .case
        .run_in(&tools, "ada", &["add", "--", "cargo", "test"]);
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{said}");
    pushes.over(4);
    let runs = |push: &str| format!("away = \"away\"\npush = {push}\n{NAMED}");
    for (setting, commands) in [
        (CHECKS.to_owned(), &["test"][..]),
        (runs("[]"), &["clippy", "test"]),
        (runs("[[\"cargo clippy\"]]"), &["test"]),
    ] {
        let pushes = Pushes::with(&setting);
        for (id, command) in (1..).zip(commands) {
            pushes.case.passes("ada", &["add", "--", "cargo", command]);
            pushes.over(id);
        }
    }
}

/// Breaks: let Clippy go where the settings leave a member all tests, for a measurement or for this machine; or hold the
/// manager to it.
#[test]
fn clippy_starts_by_hand_for_the_manager_alone() {
    let clippy = ["--", "cargo", "clippy", "-p", "engine"];
    for settings in [CHECKS.to_owned(), format!("{CHECKS}\n{NAMED}")] {
        let pushes = Pushes::with(&settings);
        for add in [
            &["add"][..],
            &["add", "--front", "measurement"],
            &["add", "--mac", "macos"],
        ] {
            let said = pushes.case.refused("ada", &[add, &clippy].concat());
            assert!(said.contains("`git push` runs Clippy by itself"), "{said}");
        }
        assert_eq!(pushes.runs().all().expect("the runs").len(), 0);
        pushes
            .case
            .passes("manager", &[&["add"][..], &clippy].concat());
        pushes.over(1);
    }
}

/// Breaks: run again what passed on the commit; or say so of a command that the settings name since.
#[test]
fn what_passed_on_a_commit_before_its_push_runs_no_second_time() {
    let pushes = Pushes::new();
    pushes.waits(&["push", "origin", "lights"]);
    pushes.over(1);
    let layers = ["add", "--", "cargo", "test", "layers"];
    let said = pushes.case.passes("ada", &layers);
    assert!(said.contains("nothing runs: these words passed"), "{said}");
    pushes.commits("bulb");
    let said = pushes.case.passes("ada", &layers);
    assert!(said.contains(" waits in the "), "{said}");
    pushes.over(5);

    pushes.waits(&["push", "origin", "lights"]);
    pushes.over(6);
    let lanes = pushes.company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let newer = settings.replacen(
        "\"cargo test layers\"",
        "\"cargo test layers\", \"cargo test lamps\"",
        1,
    );
    assert_ne!(newer, settings);
    fs::write(&lanes, newer).expect("the settings");
    let said = pushes
        .case
        .passes("ada", &["add", "--", "cargo", "test", "lamps"]);
    assert!(said.contains(" waits in the "), "{said}");
    pushes.over(10);
}

/// Break: ask git what a push would send behind an option that lacks its value, which takes `--dry-run` for it.
#[test]
fn an_option_without_its_value_sends_nothing() {
    let pushes = Pushes::new();
    pushes
        .there()
        .run(&["config", "receive.advertisePushOptions", "true"]);
    for option in ["-o", "--push-option", "-uo", "--push-opt", "--repo"] {
        let said = pushes.refused(&["push", "origin", "lights", option]);
        assert!(said.contains("requires a value"), "{option}: {said}");
        assert_eq!(pushes.tip(LIGHTS), "", "{option}");
    }
    assert_eq!(pushes.runs().all().expect("the runs").len(), 0);
}

/// Breaks: write the words of a push into the queue as they were typed, checked or not; name the sign-in in the refusal; or
/// let the branch follow a push that is refused.
#[test]
fn a_push_with_a_sign_in_among_its_words_is_written_nowhere() {
    let pushes = Pushes::new();
    let secret = "lamplight";
    let header = &format!("http.extraHeader=lamp: {secret}");
    pushes
        .there()
        .run(&["config", "receive.advertisePushOptions", "true"]);
    let address = &format!("https://{secret}@example.com/a/b");
    let unchecked = "unchecked=main is red";
    for words in [
        &["-c", header, "push", "-u", "origin", "lights"][..],
        &["-c", header, "push", "-o", unchecked, "origin", "lights"],
        &["push", "origin", "lights", "-o", address],
    ] {
        let said = pushes.refused(words);
        assert!(said.contains("credential helper"), "{said}");
        assert!(!said.contains(secret), "{said}");
    }
    assert_eq!(pushes.runs().all().expect("the runs").len(), 0);
    let follows = pushes.git(&["config", "--get-regexp", "^branch\\."]);
    assert_eq!(follows.stdout, b"");
    assert_eq!(pushes.tip(LIGHTS), "");
}

/// Breaks: run any test of a push where nothing tells which it affects; or count it as one whose tests passed.
#[test]
fn a_push_whose_tests_nothing_tells_runs_none_and_says_so() {
    let pushes = Pushes::new();
    let clone = pushes.clone();
    let main = clone.lays_the_engine();
    clone.holds_origins("main", &main);
    pushes.case.keeps(&TWO_TESTS.replace("COMMIT", &main));
    let library = format!("#![no_std]\n{ENGINE}");
    fs::write(clone.join("src/lib.rs"), library).expect("a file");
    clone.commit_paths(&["src/lib.rs"], "without std");
    pushes.waits(&["push", "origin", "lights"]);
    let tells = pushes.tells(1);
    assert!(
        tells.starts_with("**Pushed: ")
            && tells.contains("unchecked, since no test ran: "),
        "{tells}"
    );
    assert_eq!(
        pushes.checked(),
        ["cargo clippy --locked", "cargo test layers"]
    );
    let told = pushes.told().expect("words of its checks");
    assert!(told.contains("no test ran: "), "{told}");
}

impl Pushes {
    /// Has the clone know its branch as pushed, and main one commit further, which holds `text` in `file`; that commit.
    fn main_moves(&self, file: &str, text: &str) -> String {
        let clone = self.clone();
        clone.run(&["update-ref", "refs/remotes/origin/lights", "HEAD"]);
        clone.run(&["checkout", "-q", "--detach", "origin/main"]);
        fs::write(clone.join(file), text).expect("a file");
        clone.commit_paths(&[file], "main goes on");
        let main = clone.head();
        clone.holds_origins("main", &main);
        clone.run(&["checkout", "-q", "lights"]);
        main
    }

    /// Merges the main branch that the clone knows into its branch; the clone.
    fn takes_main_in(&self) -> PathBuf {
        let clone = self.clone();
        clone.run(&["merge", "-q", "--no-edit", "origin/main"]);
        clone
    }
}

/// What a clone goes through before its push.
type Before = fn(&Pushes);

/// What the hint of a push that was not needed begins with.
const NOT_NEEDED: &str = "co: this push only takes `main` in, and nothing conflicted.";

/// Break: say nothing, or refuse the push.
#[test]
fn a_push_that_only_takes_main_in_is_told_that_it_was_not_needed() {
    let pushes = Pushes::new();
    pushes.main_moves("road", "road");
    pushes.takes_main_in();
    let said = pushes.waits(&["push", "origin", "HEAD"]);
    assert!(said.contains(NOT_NEEDED), "{said}");
}

/// One commit goes to both. Break: judge the first branch alone.
#[test]
fn a_push_of_two_branches_hears_no_hint() {
    let pushes = Pushes::new();
    pushes.main_moves("road", "road");
    pushes.takes_main_in();
    let said = pushes.waits(&["push", "origin", "HEAD", "HEAD:refs/heads/lamps"]);
    assert!(!said.contains(NOT_NEEDED), "{said}");
}

/// Breaks: say it of a merge that solved a conflict, of one that was changed by hand, of a commit beside it, of another
/// branch taken in, or of the first push of a branch.
#[test]
fn a_push_with_work_of_its_own_hears_no_hint() {
    let cases: [(&str, Before); 5] = [
        ("a conflict", |pushes| {
            let main = pushes.main_moves("lamp", "another lamp");
            let clone = pushes.clone();
            clone.run(&["merge", "-q", "--no-commit", "-s", "ours", &main]);
            fs::write(clone.join("lamp"), "both lamps").expect("a file");
            clone.commit_paths(&["lamp"], "both");
        }),
        ("a merge changed by hand", |pushes| {
            pushes.main_moves("road", "road");
            let clone = pushes.clone();
            clone.run(&["merge", "-q", "--no-commit", "--no-ff", "origin/main"]);
            fs::write(clone.join("road"), "a wider road").expect("a file");
            clone.commit_paths(&["road"], "wider");
        }),
        ("a commit beside it", |pushes| {
            pushes.main_moves("road", "road");
            pushes.takes_main_in();
            pushes.commits("bulb");
        }),
        ("another branch", |pushes| {
            let other = pushes.main_moves("road", "road");
            let clone = pushes.clone();
            clone.run(&["update-ref", "refs/remotes/origin/roads", &other]);
            clone.run(&[
                "update-ref",
                "refs/remotes/origin/main",
                &format!("{other}~1"),
            ]);
            clone.run(&["merge", "-q", "--no-edit", "origin/roads"]);
        }),
        ("a first push", |pushes| {
            pushes.main_moves("road", "road");
            pushes.takes_main_in().run(&[
                "update-ref",
                "-d",
                "refs/remotes/origin/lights",
            ]);
        }),
    ];
    for (what, does) in cases {
        let pushes = Pushes::new();
        does(&pushes);
        let said = pushes.waits(&["push", "origin", "HEAD"]);
        assert!(!said.contains(NOT_NEEDED), "{what}: {said}");
    }
}
