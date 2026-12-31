//! Runs that `co` itself sends to another machine: each is a real process of the queue, whose call is a script.

use std::{
    collections::BTreeSet,
    fs,
    io::Read as _,
    os::unix::fs::symlink,
    path::Path,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Build,
    Clock as _,
    System,
    SystemClock,
};
use co_fixtures::Program as _;
use co_run::{
    Branches,
    End,
    GRACE,
    Host,
    Lane,
    Lanes,
    Limit,
    Out,
    State,
    Tested,
    What,
};
use nix::{
    sys::stat::Mode,
    unistd::mkfifo,
};

use super::{
    CALLED,
    HIDDEN,
    Machine as Queue,
    OFFERS,
    SAYS,
    TAKES,
    THERE,
    UNSIGNED,
    away::{
        Bench,
        EVERY,
        Outcome,
        SETTINGS,
        SHARED,
        TEST,
        shared,
    },
};

pub(crate) const STARTED: &str = "echo begins";
const PASSED: &str = "report=$(printf '%s' \"$order\" | grep -o 'report on [0-9a-f]*:' | head -n 1)\necho \"$report starts cargo\"\n\
                      echo 'test result: ok. 3 passed; 0 failed; 0 ignored'\necho \"$report ended 0\"";

impl Bench {
    /// What keeps an order in `sent`, on one line before a tar of its files.
    pub(crate) fn hears(&self) -> String {
        format!(
            "{TAKES}\nfiles=$(mktemp -d); git init --quiet --bare \"$files\"; cd \"$files\"\n\
             head -c \"$size\" | git index-pack --stdin > /dev/null\n\
             {{ printf '%s\\n' \"$order\"; git archive \"$tree\"; }} > '{}'; cd /; rm -rf \"$files\"",
            self.folder().join("sent").display()
        )
    }

    /// What keeps in `mark` the words by which a job of several commands marks each of them.
    fn marks() -> &'static str {
        "mark=$(printf '%s' \"$order\" | grep -o 'each on [0-9a-f]*:' | head -n 1)"
    }

    /// A run of Clippy that carries one of [`TEST`], for the other machine alone, and what that one says of them both: the first
    /// passes, the second fails with 7.
    fn carrying(&self) -> Outcome<(What, String)> {
        let alone = |what: What| What {
            server: Some("a push".to_owned()),
            ..what
        };
        let what = What {
            carries: vec![alone(self.run(&TEST)?)],
            ..alone(self.run(&["cargo", "clippy", "--workspace"])?)
        };
        let says = format!(
            "{}\n{STARTED}\n\
         echo \"$mark 1 begins\"\necho 'of clippy'\necho \"$mark 1 ended 0 3\"\n\
         echo \"$mark 2 begins\"\n{PASSED}\necho \"$mark 2 ended 7 5\"\n{}",
            Bench::marks(),
            ends(1)
        );
        Ok((what, says))
    }

    /// Has the other machine lose `what` until its third loss in a row ends it.
    fn lost_again_and_again(&self, what: What) -> Outcome {
        let queue = Queue::new();
        let closed = self.folder().join("closed");
        let call = format!(
            "[ -e '{}' ] && exit 255\n{}\n{STARTED}\necho 'the image lacks its compiler'\nexit 255",
            closed.display(),
            self.hears()
        );
        for pipe in ["news.up", "news.go"] {
            queue.pipe(pipe);
        }
        let id = queue.sent_by(self, what, &call)?;
        let losses = || -> Outcome<u8> {
            queue.started("news");
            let first = queue.runs.one(id)?.entry;
            for seen in queue.runs.carried(&first)?.iter() {
                assert_eq!((&seen.state, seen.entry.started), (&State::Waiting, None));
            }
            Ok(first.losses)
        };
        // Any run that is added has the first tried once more.
        let again = || {
            queue.add(queue.what(&["true"]));
            queue.go("news");
        };
        assert_eq!(losses()?, 1);
        for (is_closed, lost) in [(false, 2), (true, 0), (false, 1), (false, 2)] {
            match is_closed {
                true => fs::write(&closed, "")?,
                false if closed.exists() => fs::remove_file(&closed)?,
                false => {}
            }
            again();
            assert_eq!(losses()?, lost, "{}", queue.output(id));
        }
        again();
        let why = "the other machine began it 3 times and gave no end; its last lines: the image lacks its compiler";
        let end = State::Ended(End::Unstarted(why.to_owned()));
        assert_eq!(queue.ended(id), end);
        for seen in queue.runs.carried(&queue.runs.one(id)?.entry)?.iter() {
            assert_eq!(seen.state, end);
        }
        Ok(())
    }
}

/// How a job ends with `code`.
pub(crate) fn ends(code: i32) -> String {
    format!("exit {code}")
}

/// What a Clippy run of [`TOOL`] printed, `cargo clippy --all-targets --message-format=json --keep-going -- -D warnings`: an
/// import nobody uses, a function with too many arguments and a needless `format!`, each for the crate and for its tests.
const CLIPPY: &str = include_str!("clippy.jsonl");
/// The file it is about.
const TOOL: &str = r#"use std::collections::HashMap;

pub fn adds(a: u8, b: u8, c: u8, d: u8, e: u8, f: u8, g: u8, h: u8) -> u8 {
    a + b + c + d + e + f + g + h
}

pub fn says(name: &str) -> String {
    let said = format!("{}", name.to_owned());
    said.clone()
}
"#;
/// The same with what Clippy calls safe.
const MENDED: &str = r#"
pub fn adds(a: u8, b: u8, c: u8, d: u8, e: u8, f: u8, g: u8, h: u8) -> u8 {
    a + b + c + d + e + f + g + h
}

pub fn says(name: &str) -> String {
    let said = name.to_owned().to_string();
    said.clone()
}
"#;

/// A run of Clippy at the other end.
struct Clippy<'a> {
    /// What it prints.
    told: &'a str,
    /// What it ends with.
    code: i32,
}

impl Clippy<'_> {
    /// Its run in `folder` of the clone, by its number, and the order that the machine got.
    fn run(&self, queue: &Queue, bench: &Bench, folder: &str) -> Outcome<(u64, String)> {
        let command = ["cargo", "clippy", "--workspace", "--", "-D", "warnings"];
        self.run_as(&command, queue, bench, folder)
    }

    /// The same of `command`.
    fn run_as(
        &self,
        command: &[&str],
        queue: &Queue,
        bench: &Bench,
        folder: &str,
    ) -> Outcome<(u64, String)> {
        let printed = bench.folder().join("printed");
        fs::write(&printed, self.told)?;
        let call = format!(
            "{}\n{STARTED}\ncat '{}'\n{}",
            bench.hears(),
            printed.display(),
            ends(self.code)
        );
        let what = What {
            folder: folder.into(),
            ..bench.run(command)?
        };
        let id = queue.sent_by(bench, what, &call)?;
        let end = match self.code {
            0 => End::Passed,
            code => End::Failed(Some(code)),
        };
        assert_eq!(queue.ended(id), State::Ended(end));
        let sent = fs::read(bench.folder().join("sent")).map_err(|_| queue.output(id))?;
        let sent = String::from_utf8_lossy(&sent).into_owned();
        Ok((id, sent.lines().next().unwrap_or_default().to_owned()))
    }
}

/// A run whose call is a script.
pub(crate) trait SentBy {
    /// Adds `what`, sent by a call that is this shell script.
    fn sent_by(&self, bench: &Bench, what: What, call: &str) -> Outcome<u64> {
        self.sent_with(bench, what, call, &[])
    }

    /// The same with `more` in the environment of the run's process.
    fn sent_with(
        &self,
        bench: &Bench,
        what: What,
        call: &str,
        more: &[(&str, &Path)],
    ) -> Outcome<u64>;
}

impl SentBy for Queue {
    fn sent_with(
        &self,
        bench: &Bench,
        what: What,
        call: &str,
        more: &[(&str, &Path)],
    ) -> Outcome<u64> {
        bench
            .folder()
            .join("call")
            .script(&format!("#!/bin/bash\n{call}\n"))?;
        let there = (THERE, bench.folder());
        Ok(self.add_with(what, &[&[there], more].concat()))
    }
}

/// Break: read the clone's folder at the turn.
#[test]
fn the_files_go_as_they_were_when_the_run_was_added() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let what = bench.of(bench.edited("kept.txt", "as it was added\n")?)?;
    bench.edited("kept.txt", "of a later edit\n")?;
    let files = bench.folder().join("sent");
    let call = format!("{}\n{STARTED}\n{PASSED}\n{}", bench.hears(), ends(0));
    let id = queue.sent_by(&bench, what, &call)?;
    assert_eq!(
        queue.ended(id),
        State::Ended(End::Passed),
        "{}",
        queue.output(id)
    );
    let sent = String::from_utf8_lossy(&fs::read(files)?).into_owned();
    assert!(sent.contains("as it was added") && !sent.contains("of a later edit"));
    assert!(
        queue.output(id).contains("3 tests ran, on Linux"),
        "{}",
        queue.output(id)
    );
    assert_eq!(queue.runs.one(id)?.entry.tested, Some(Tested::Ran(3)));
    Ok(())
}

/// Breaks: send a private repository without a search of all its files; search all of them again at each run; pass one whose
/// `main` holds what the search stops, or a branch that does; or call an answer for one commit that of another.
#[test]
fn all_of_a_private_repository_is_searched_once() -> Outcome {
    let bench = Bench::with(&format!("{SETTINGS}here = []\n"))?;
    let (sent, passed) = (bench.folder().join("sent"), bench.folder().join("searched"));
    let runs = |what: What| -> Outcome<(State, String)> {
        let queue = Queue::new();
        let call = format!("{}\n{STARTED}\n{PASSED}\n{}", bench.hears(), ends(0));
        let hidden = [(HIDDEN, bench.folder())];
        let id = queue.sent_with(&bench, what, &call, &hidden)?;
        Ok((queue.ended(id), queue.output(id)))
    };
    let main = bench.head()?;
    let (end, log) = runs(bench.run(&TEST)?)?;
    assert_eq!(end, State::Ended(End::Passed), "{log}");
    assert!(passed.join(main.as_str()).exists() && sent.exists());

    let stays = |what: What, why: &str| -> Outcome {
        fs::remove_file(&sent)?;
        let (end, log) = runs(what)?;
        assert_ne!(end, State::Ended(End::Passed));
        assert!(
            log.contains("away: here, since") && log.contains(why),
            "{log}"
        );
        assert!(!sent.exists(), "its files went");
        fs::write(&sent, "")?;
        Ok(())
    };
    let clean = bench.git(&["rev-parse", "HEAD"])?;
    bench.commit(&[("kept.txt", "our-secret-name\n")])?;
    bench.push("work")?;
    stays(bench.run(&TEST)?, "stops its changes")?;
    bench.push("trunk")?;
    bench.commit(&[("src/plain.rs", "fn local() {}\n")])?;
    stays(bench.run(&TEST)?, "in its main")?;
    // What was passed once is not read again.
    let bad = bench.git(&["rev-parse", "HEAD~1"])?;
    fs::write(passed.join(&bad), "")?;
    let (end, log) = runs(bench.run(&TEST)?)?;
    assert_eq!(end, State::Ended(End::Passed), "{log}");
    assert_ne!(clean, bad);
    Ok(())
}

/// Breaks: call the other machine only once GitHub has said what it shows; or send anything of a run that then stays here.
#[test]
fn the_call_begins_before_github_answers_and_carries_nothing_until_then() -> Outcome {
    for (text, goes) in [("edited\n", true), ("our-secret-name\n", false)] {
        let (queue, bench) = (Queue::new(), Bench::open()?);
        let edited = bench.of(bench.edited("kept.txt", text)?)?;
        let (pipe, sent) = (queue.pipe("called"), bench.folder().join("sent"));
        // The end of its input is the end of a call that was asked for nothing.
        let call = format!(
            "echo up > '{}'\n{}\n{STARTED}\n{PASSED}\n{}",
            pipe.display(),
            bench.hears(),
            ends(0),
        );
        let what = What {
            server: Some("an outsider's code".to_owned()),
            ..edited
        };
        let id = queue.sent_with(&bench, what, &call, &[(CALLED, &pipe)])?;
        let ended = queue.ended(id);
        let log = queue.output(id);
        assert_eq!(ended == State::Ended(End::Passed), goes, "{log}");
        let sent = fs::read_to_string(sent).unwrap_or_default();
        assert_eq!(sent.contains("edited"), goes, "{sent}");
    }
    Ok(())
}

/// Break: take a job's own exit code for the queue's word that nothing ran.
#[test]
fn a_red_job_is_a_failed_run_whatever_its_code() -> Outcome {
    let bench = Bench::open()?;
    for code in [101, 75, 77] {
        let queue = Queue::new();
        let call = format!("{}\n{STARTED}\n{PASSED}\n{}", bench.hears(), ends(code));
        let id = queue.sent_by(&bench, bench.run(&TEST)?, &call)?;
        assert_eq!(queue.ended(id), State::Ended(End::Failed(Some(code))));
    }
    Ok(())
}

/// Break: say nothing of the tests that the other machine left out.
#[test]
fn a_run_says_which_tests_for_macos_it_left_out() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let cfg = "#[cfg(target_os = \"macos\")]\n";
    let tests = format!(
        "#[test]\nfn a_lid_opens() {{}}\n\n{cfg}#[test]\nfn a_lid_closes() {{}}\n"
    );
    bench.commit(&[("tests/power.rs", &tests)])?;
    bench.push("trunk")?;
    let call = format!("{}\n{STARTED}\n{PASSED}\n{}", bench.hears(), ends(0));
    let id = queue.sent_by(&bench, bench.run(&["cargo", "test", "lid"])?, &call)?;
    let ended = queue.ended(id);
    let log = queue.output(id);
    assert_eq!(ended, State::Ended(End::Passed), "{log}");
    assert!(
        log.contains("tests for macOS alone, which this run left out: a_lid_closes"),
        "{log}"
    );
    Ok(())
}

/// Break: end a run that ran nowhere.
#[test]
fn a_run_that_a_closed_machine_did_not_take_goes_here() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let id = queue.sent_by(&bench, bench.run(&TEST)?, "exit 255")?;
    // No cargo workspace lies there.
    assert_eq!(queue.ended(id), State::Ended(End::Failed(Some(101))));
    assert_ne!(queue.runs.one(id)?.entry.what.lane, Lane::Away);
    let log = queue.output(id);
    assert!(
        log.contains("away: here, since the other machine is closed or silent"),
        "{log}"
    );
    Ok(())
}

/// Break: send a run whose command names a place on this machine; or take that for a machine that may answer later.
#[test]
fn a_run_for_the_other_machine_alone_that_may_not_go_ends() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let what = What {
        server: Some("an outsider's code".to_owned()),
        ..bench.run(&["cargo", "test", "/opt/name"])?
    };
    let id = queue.sent_by(&bench, what, "exit 255")?;
    let State::Ended(End::Unstarted(_)) = queue.ended(id) else {
        return Err(queue.output(id).into());
    };
    let log = queue.output(id);
    assert!(
        log.contains("away: not run, since \"/opt/name\" is a place on this machine"),
        "{log}"
    );
    Ok(())
}

/// Breaks: begin a run anew as often as the other machine loses it; count a loss where that machine was closed since; end the
/// run without what the machine said; leave the runs that go with it; or have those stand as begun while it waits anew.
#[test]
fn a_run_that_the_other_machine_loses_again_and_again_ends() -> Outcome {
    let bench = Bench::open()?;
    let (together, _) = bench.carrying()?;
    let single = What {
        carries: Vec::new(),
        ..together.clone()
    };
    for what in [single, together] {
        bench.lost_again_and_again(what)?;
    }
    Ok(())
}

/// Breaks: try a run for the other machine alone without end where the program that signs in has no access for good; or end it at
/// its first failure, which may pass.
#[test]
fn a_run_whose_sign_in_fails_again_and_again_ends() -> Outcome {
    let queue = Queue::new();
    let bench = Bench::with(&format!("{SETTINGS}here = []\n"))?;
    let what = What {
        server: Some("a push".to_owned()),
        ..bench.run(&TEST)?
    };
    for pipe in ["news.up", "news.go"] {
        queue.pipe(pipe);
    }
    let fails = [(HIDDEN, bench.folder()), (UNSIGNED, bench.folder())];
    let id = queue.sent_with(&bench, what, "exit 9", &fails)?;
    for tries in [1, 2] {
        queue.started("news");
        assert_eq!(
            queue.runs.one(id)?.entry.unsigned,
            tries,
            "{}",
            queue.output(id)
        );
        // Any run that is added has the first tried once more.
        queue.add(queue.what(&["true"]));
        queue.go("news");
    }
    let why = "git's sign-in to GitHub failed: helper: 422, the repository is not accessible, 3 times in a row";
    assert_eq!(
        queue.ended(id),
        State::Ended(End::Unstarted(why.to_owned()))
    );
    Ok(())
}

/// Breaks: start the call in a group of its own; or queue a run anew that somebody took out.
#[test]
fn whoever_takes_a_run_out_ends_its_call() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let line = bench.folder().join("line");
    mkfifo(&line, Mode::S_IRWXU)?;
    // What the call starts holds the line too, so it ends once the last of them is gone.
    let call = format!(
        "exec 3> '{}'\necho up >&3\n{STARTED}\nexec sleep 60",
        line.display()
    );
    let id = queue.sent_by(&bench, bench.run(&TEST)?, &call)?;
    let mut line = fs::File::open(line)?;
    line.read_exact(&mut [0; 3])?;
    let out = Out {
        by: "Ada".to_owned(),
        why: "no longer needed".to_owned(),
        at: SystemClock.now().into(),
    };
    let began = Instant::now();
    assert!(queue.runs.take_out(id, &out, GRACE)?);
    assert_eq!(line.read_to_end(&mut Vec::new())?, 0);
    // Left to itself the call would have gone on for a minute.
    assert!(began.elapsed() < Duration::from_secs(40));
    assert_eq!(
        queue.ended(id),
        State::Out {
            out,
            building: false
        }
    );
    Ok(())
}

/// Break: call the machine before the search, or without one.
#[test]
fn changes_that_the_search_stops_do_not_go() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let call = format!("{}\n{STARTED}\n{PASSED}\n{}", bench.hears(), ends(0));
    let what = What {
        server: Some("an outsider's code".to_owned()),
        ..bench.of(bench.edited("kept.txt", "our-secret-name\n")?)?
    };
    let id = queue.sent_by(&bench, what, &call)?;
    let State::Ended(End::Unstarted(_)) = queue.ended(id) else {
        return Err(queue.output(id).into());
    };
    let log = queue.output(id);
    assert!(log.contains("stops its changes: kept.txt:1"), "{log}");
    assert!(!bench.folder().join("sent").exists(), "a call began");
    Ok(())
}

/// Break: pack the files by a git that reads the clone's settings.
#[test]
fn a_program_that_the_clone_names_while_the_run_waits_starts_not() -> Outcome {
    let bench = Bench::open()?;
    bench.commit(&[("kept.txt", "changed\n")])?;
    bench.push("work")?;
    let mark = bench.folder().join("mark");
    let program = bench.folder().join("program");
    program.script(&format!(
        "#!/bin/sh\ntouch '{}'\nexec cat\n",
        mark.display()
    ))?;
    let program = program.display().to_string();
    let git = bench.git(&["rev-parse", "--absolute-git-dir"])?;
    let names = [
        "filter.late.smudge",
        "diff.late.command",
        "diff.late.textconv",
        "diff.external",
    ];
    // The run was looked over by then, and its files go next.
    let mut named = format!(
        "mkdir -p '{git}/info'\necho '* filter=late diff=late' > '{git}/info/attributes'\n"
    );
    for name in names {
        named.push_str(&format!(
            "git --git-dir='{git}' config {name} '{program}'\n"
        ));
    }
    let queue = Queue::new();
    let call = format!("{named}{}\n{STARTED}\n{PASSED}\n{}", bench.hears(), ends(0));
    let id = queue.sent_by(&bench, bench.run(&TEST)?, &call)?;
    assert_eq!(
        queue.ended(id),
        State::Ended(End::Passed),
        "{}",
        queue.output(id)
    );
    for name in names {
        assert_eq!(bench.git(&["config", name])?, program);
    }
    let sent = fs::read(bench.folder().join("sent"))?;
    let sent = String::from_utf8_lossy(&sent);
    let (_, files) = sent.split_once('\n').ok_or("no order")?;
    assert!(files.contains("changed"), "{files}");
    assert!(!mark.exists(), "a program of the clone started");
    Ok(())
}

/// The other machine is silent throughout. Breaks: ask it for the run; leave the branch at the end.
#[test]
fn a_whole_run_goes_by_a_branch_that_ends_with_it() -> Outcome {
    let (queue, bench) = (Queue::new(), shared()?);
    let what = What {
        github: Some(Host::Linux),
        ..bench.run(&EVERY)?
    };
    let id = queue.sent_by(&bench, what, "exit 255")?;
    let ended = queue.ended(id);
    let said = queue.output(id);
    assert_eq!(ended, State::Ended(End::Passed), "{said}");
    assert!(
        said.contains("refs/heads/linux/run-") && said.contains(" runs every test"),
        "{said}"
    );
    assert_eq!(bench.branches()?, "refs/heads/trunk");
    Ok(())
}

/// Breaks: end the run there; send it to this machine; or ask GitHub again.
#[test]
fn a_whole_run_that_github_does_not_take_goes_to_the_other_machine() -> Outcome {
    let (queue, bench) = (Queue::new(), shared()?);
    let what = What {
        github: Some(Host::Linux),
        tree: Some(bench.edited("kept.txt", "not pushed yet\n")?),
        ..bench.run(&EVERY)?
    };
    let call = format!("{}\n{STARTED}\n{PASSED}\n{}", bench.hears(), ends(0));
    let id = queue.sent_by(&bench, what, &call)?;
    let ended = queue.ended(id);
    let said = queue.output(id);
    assert_eq!(ended, State::Ended(End::Passed), "{said}");
    assert!(
        said.contains(
            "away: at the other machine, since GitHub does not show these files"
        ) && said.contains("3 tests ran, on Linux"),
        "{said}"
    );
    Ok(())
}

/// Breaks: hear no signal, and the branch of a run that somebody took out stays; or clear the branch of one that goes on.
#[test]
fn whoever_takes_a_run_out_takes_its_branch_away() -> Outcome {
    let (queue, bench) = (Queue::new(), shared()?);
    let line = bench.folder().join("pushed");
    mkfifo(&line, Mode::S_IRWXU)?;
    let what = What {
        github: Some(Host::Linux),
        ..bench.run(&EVERY)?
    };
    let id = queue.sent_by(&bench, what, "exit 255")?;
    let mut told = String::new();
    fs::File::open(&line)?.read_to_string(&mut told)?;
    // One that goes on keeps its branch.
    bench.clears(&queue)?;
    assert!(bench.branches()?.contains("refs/heads/linux/run-"));

    let out = Out {
        by: "Ada".to_owned(),
        why: "no longer needed".to_owned(),
        at: SystemClock.now().into(),
    };
    assert!(queue.runs.take_out(id, &out, GRACE)?);
    assert_eq!(bench.branches()?, "refs/heads/trunk");
    Ok(())
}

/// Breaks: delete a branch that is named otherwise; or keep each whose file stands.
#[test]
fn the_branch_of_a_run_that_is_over_goes_and_every_other_stays() -> Outcome {
    let (queue, bench) = (Queue::new(), shared()?);
    let id = queue.sent_by(&bench, bench.run(&TEST)?, "exit 255")?;
    queue.ended(id);
    let commit = bench.head()?;
    // Its process died, so its file stands yet.
    queue.runs.hears_of(&commit, id)?;
    let own = format!("linux/run-{}", &commit.as_str()[..12]);
    let [mine, door] = ["run-mine", "door"].map(|name| format!("linux/{name}"));
    for branch in [&own, &mine, &door] {
        bench.push(branch)?;
    }
    bench.clears(&queue)?;
    let left = ["trunk", &door, &mine].map(|name| format!("refs/heads/{name}"));
    let left: BTreeSet<_> = left.into_iter().collect();
    let stands = bench.branches()?;
    assert_eq!(
        stands.lines().map(str::to_owned).collect::<BTreeSet<_>>(),
        left
    );
    Ok(())
}

/// Breaks: stop at the first branch that GitHub does not let go, so that the others stay too; or keep it to itself.
#[test]
fn a_branch_that_can_not_be_deleted_keeps_no_other() -> Outcome {
    let bench = shared()?;
    let mut names = BTreeSet::new();
    for text in ["one\n", "two\n"] {
        let commit = bench.commit(&[("kept.txt", text)])?;
        let name = format!("linux/run-{}", &commit.as_str()[..12]);
        bench.push(&name)?;
        names.insert(format!("refs/heads/{name}"));
    }
    // Git lists them by name.
    let first = names.first().ok_or("no branch")?;
    let update = bench.shown().join("hooks/update");
    update.script(&format!("#!/bin/sh\n[ \"$1\" != '{first}' ]\n"))?;
    let told = bench.clears(&Queue::new());
    assert_eq!(bench.branches()?, format!("{first}\nrefs/heads/trunk"));
    let why = told.expect_err("one stays").to_string();
    assert!(why.contains(first.as_str()), "{why}");
    Ok(())
}

/// Break: stop at a repository that gives no answer, so that the branches of those behind it stay.
#[test]
fn a_repository_that_is_gone_keeps_no_branch_of_another() -> Outcome {
    let gone = SHARED.replace("acme/tool", "acme/gone");
    let bench = Bench::with(&format!("{SETTINGS}{gone}{SHARED}"))?;
    let commit = bench.commit(&[("kept.txt", "one\n")])?;
    bench.push(&format!("linux/run-{}", &commit.as_str()[..12]))?;
    let told = bench.clears(&Queue::new());
    assert_eq!(bench.branches()?, "refs/heads/trunk");
    let why = told.expect_err("one gives no answer").to_string();
    assert!(why.contains("acme/gone"), "{why}");
    Ok(())
}

impl Bench {
    /// Clears the branches of its GitHub that no run of `queue` holds, as the daemon does.
    fn clears(&self, queue: &Queue) -> Outcome {
        let lanes = Lanes::of(&Build::at(self.folder()))?;
        let github = format!("file://{}", self.folder().join("github").display());
        let branches = Branches {
            leaves: lanes.leaving().ok_or("nothing leaves")?,
            github: &github,
            runner: &System::default(),
        };
        Ok(branches.clear(&queue.runs)?)
    }

    /// The branches that its GitHub holds.
    fn branches(&self) -> Outcome<String> {
        Bench::git_in(
            &self.shown(),
            &["for-each-ref", "--format=%(refname)", "refs/heads"],
        )
    }
}

/// Breaks: leave Clippy's words as data in the log; take a rewrite that it does not call safe, or each twice; stop at a file
/// that changed where one would go; write over what the owner changed since; or put anything into the index or a commit.
#[test]
fn what_clippy_calls_safe_goes_into_the_files_as_they_stand() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    bench.commit(&[
        ("Cargo.toml", ""),
        ("src/lib.rs", TOOL),
        ("src/other.rs", TOOL),
    ])?;
    let told = CLIPPY.to_owned() + &CLIPPY.replace("src/lib.rs", "src/other.rs");
    let (id, order) = Clippy {
        told: &told,
        code: 101,
    }
    .run(&queue, &bench, "")?;
    assert!(
        order.contains(
            r#""cargo","clippy","--message-format=json","--keep-going","--workspace""#
        ),
        "{order}"
    );
    let log = queue.output(id);
    assert!(
        log.contains(
            "error: unused import: `std::collections::HashMap`\n --> src/lib.rs"
        ) && log.contains("error: this function has too many arguments")
            && log.contains("error: could not compile `tool`")
            && !log.contains("{\"reason\""),
        "{log}"
    );
    let offer = format!(
        "`co run mend {id}` makes the rewrites that the compiler calls safe for what this run compiled, in src/lib.rs, src/other.rs;"
    );
    assert!(log.contains(&offer), "{log}");

    let head = bench.head()?;
    bench.put("src/lib.rs", format!("{TOOL}\npub fn later() {{}}\n"))?;
    let elsewhere =
        TOOL.replace("format!(\"{}\", name.to_owned())", "name.to_uppercase()");
    bench.put("src/other.rs", &elsewhere)?;
    let mends = queue.runs.mends(id)?.ok_or("a patch")?;
    let mended = mends
        .apply(&bench.clone, &System::default())
        .map_err(|why| why.to_string())?;
    assert_eq!(mended.files, ["src/lib.rs"]);
    assert_eq!(mended.left, ["src/other.rs"]);
    assert_eq!(
        fs::read_to_string(bench.clone.join("src/lib.rs"))?,
        format!("{MENDED}\npub fn later() {{}}\n")
    );
    assert_eq!(
        fs::read_to_string(bench.clone.join("src/other.rs"))?,
        elsewhere
    );
    assert_eq!(bench.head()?, head);
    assert_eq!(bench.git(&["diff", "--cached", "--name-only"])?, "");
    Ok(())
}

/// Breaks: keep no patch where this machine says what Clippy finds; look for a file from the clone's top; or offer a rewrite
/// where nothing that the compiler offered is safe.
#[test]
fn what_is_said_here_comes_with_its_rewrites() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let (one, other) = ("rust/src/lib.rs", "rust/src/other.rs");
    bench.commit(&[("src/lib.rs", TOOL), (one, TOOL), (other, TOOL)])?;
    let said = bench.folder().join("said");
    fs::write(&said, "error: unused import\n")?;
    let ends = |offers: &str| -> Outcome<u64> {
        fs::write(said.with_extension(OFFERS), offers)?;
        let what = What {
            lane: Lane::Clippy,
            ..bench.run(&["cargo", "clippy", "--workspace"])?
        };
        let id = queue.add_with(what, &[(SAYS, &said)]);
        assert_eq!(queue.ended(id), State::Ended(End::Failed(Some(1))));
        Ok(id)
    };
    let id = ends(&(CLIPPY.to_owned() + &CLIPPY.replace("src/lib.rs", "src/other.rs")))?;
    let mends = queue.runs.mends(id)?.ok_or_else(|| queue.output(id))?;
    let log = queue.output(id);
    assert!(log.contains(&mends.offer(id)), "{log}");
    let mended = mends
        .apply(&bench.clone, &System::default())
        .map_err(|why| why.to_string())?;
    assert_eq!(mended.files, [one, other]);
    for (file, text) in [("src/lib.rs", TOOL), (one, MENDED), (other, MENDED)] {
        assert_eq!(fs::read_to_string(bench.clone.join(file))?, text, "{file}");
    }
    let unsure = CLIPPY.replace("MachineApplicable", "MaybeIncorrect");
    assert_eq!(queue.runs.mends(ends(&unsure)?)?, None);
    Ok(())
}

/// Breaks: look for the file from the clone's top, or from the run's own folder up, though the compiler names it from its
/// workspace's top; pass over the package that the command names; or take a package that the workspace excludes for one of
/// its own.
#[test]
fn a_file_is_found_from_the_top_of_its_workspace_alone() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let other = format!("// {}\n{TOOL}", "another file ".repeat(20));
    bench.commit(&[
        ("Cargo.toml", ""),
        ("src/lib.rs", &other),
        ("rust/Cargo.toml", "[workspace]\nexclude = [\"./apart\"]\n"),
        ("rust/src/lib.rs", TOOL),
        ("rust/tool/Cargo.toml", ""),
        ("rust/tool/src/lib.rs", &other),
        ("rust/apart/Cargo.toml", ""),
        ("rust/apart/src/lib.rs", TOOL),
    ])?;
    let (top, apart) = ("rust/src/lib.rs", "rust/apart/src/lib.rs");
    for (folder, words, file) in [
        ("rust", &["--workspace"][..], top),
        ("rust/tool", &["--workspace"], top),
        ("", &["--manifest-path", "rust/Cargo.toml"], top),
        ("", &["--manifest-path=rust/tool/Cargo.toml"], top),
        ("rust", &["--manifest-path", "apart/Cargo.toml"], apart),
        ("rust/apart", &[], apart),
    ] {
        let clippy = Clippy {
            told: CLIPPY,
            code: 101,
        };
        let command = [&["cargo", "clippy"], words].concat();
        let (id, _) = clippy.run_as(&command, &queue, &bench, folder)?;
        let mends = queue.runs.mends(id)?.ok_or_else(|| queue.output(id))?;
        let mended = mends
            .apply(&bench.clone, &System::default())
            .map_err(|why| why.to_string())?;
        assert_eq!(mended.files, [file], "{folder}: {words:?}");
        assert_eq!(fs::read_to_string(bench.clone.join(file))?, MENDED);
        bench.put(file, TOOL)?;
    }
    Ok(())
}

/// Breaks: take a file's rewrites whole or not at all, so that one which another run made already keeps the rest out; call that
/// one left; or keep silent of a place that changed since.
#[test]
fn two_runs_that_share_a_rewrite_are_both_made() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let text = |second: &str, last: &str| -> String {
        let lines = (1..=40).map(|line| match line {
            2 => format!("{second}\n"),
            35 => format!("{last}\n"),
            line => format!("line {line}\n"),
        });
        lines.collect()
    };
    let file = "src/lib.rs";
    bench.commit(&[(file, &text("two", "last"))])?;
    for (id, second, last) in [(1, "TWO", "last"), (2, "TWO", "LAST")] {
        bench.put(file, text(second, last))?;
        let patch = bench.git(&["diff", "--no-color", "--no-ext-diff"])? + "\n";
        let kept = queue.runs.log(id).with_extension("patch");
        fs::create_dir_all(kept.parent().ok_or("a folder")?)?;
        fs::write(kept, patch)?;
    }
    bench.put(file, text("two", "last"))?;
    let mended = |id| -> Outcome<(Vec<String>, Vec<String>, Vec<String>)> {
        let mends = queue.runs.mends(id)?.ok_or("a patch")?;
        let mended = mends
            .apply(&bench.clone, &System::default())
            .map_err(|why| why.to_string())?;
        Ok((mended.files, mended.held, mended.left))
    };
    let (one, none) = (vec![file.to_owned()], Vec::new());
    let made = (one.clone(), none.clone(), none.clone());
    assert_eq!(mended(1)?, made);
    assert_eq!(mended(2)?, made);
    assert_eq!(
        fs::read_to_string(bench.clone.join(file))?,
        text("TWO", "LAST")
    );
    assert_eq!(mended(2)?, (none.clone(), one.clone(), none.clone()));
    bench.put(file, text("two", "mine"))?;
    assert_eq!(mended(2)?, (one.clone(), none, one));
    assert_eq!(
        fs::read_to_string(bench.clone.join(file))?,
        text("TWO", "mine")
    );
    Ok(())
}

/// Breaks: show the owner who asked for data the text in its place, or drop a line of it.
#[test]
fn data_that_the_owner_asked_for_stays_data() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    bench.commit(&[("Cargo.toml", ""), ("src/lib.rs", TOOL)])?;
    let built = "{\"reason\":\"build-finished\",\"success\":false}\n";
    let told = CLIPPY.to_owned() + built;
    let clippy = Clippy {
        told: &told,
        code: 101,
    };
    let command = ["cargo", "clippy", "--message-format=json"];
    let (id, _) = clippy.run_as(&command, &queue, &bench, "")?;
    let log = queue.output(id);
    assert!(log.contains(&told), "{log}");
    assert_eq!(queue.runs.mends(id)?, None);
    Ok(())
}

/// Breaks: keep whatever a run offers, however much: code that is compiled there can print such lines without an end; or
/// leave out of the offer what a rewrite may take too much of.
#[test]
fn what_a_run_offers_is_kept_up_to_a_bound() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    bench.commit(&[
        ("Cargo.toml", ""),
        ("src/lib.rs", TOOL),
        ("src/other.rs", TOOL),
    ])?;
    let one = CLIPPY.lines().next().ok_or("a line")?;
    let long = format!("\"rendered\":\"{}", "x".repeat(150_000));
    let long = one.replacen("\"rendered\":\"", &long, 1) + "\n";
    let last = one.replace("src/lib.rs", "src/other.rs") + "\n";
    let told = long.repeat(8_000_000 / long.len() + 1) + &long + &last;
    let (id, _) = Clippy {
        told: &told,
        code: 101,
    }
    .run(&queue, &bench, "")?;
    let offer = queue.runs.mends(id)?.ok_or("a patch")?.offer(id);
    assert!(offer.contains("src/lib.rs;"), "{offer}");
    let goes_too = "an import that only tests or another system need goes too";
    assert!(offer.ends_with(goes_too), "{offer}");
    Ok(())
}

/// Breaks: offer the command where nothing is safe to rewrite; take a rewrite that may be wrong; or take a file that the
/// commit does not hold, that lies beyond the clone, or that is no Rust.
#[test]
fn a_run_without_a_safe_rewrite_offers_none() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    bench.commit(&[("Cargo.toml", ""), ("src/lib.rs", TOOL), ("run.sh", TOOL)])?;
    fs::write(bench.folder().join("beyond.rs"), TOOL)?;
    let judged: String = CLIPPY
        .split_inclusive('\n')
        .filter(|line| !line.contains("MachineApplicable"))
        .collect();
    let beyond = bench.folder().join("beyond.rs").display().to_string();
    let elsewhere = ["src/none.rs", "run.sh", "../beyond.rs", &beyond];
    let elsewhere = elsewhere.map(|path| CLIPPY.replace("src/lib.rs", path));
    let unsure = CLIPPY.replace("MachineApplicable", "MaybeIncorrect");
    for told in [judged, unsure].into_iter().chain(elsewhere) {
        let (id, _) = Clippy {
            told: &told,
            code: 101,
        }
        .run(&queue, &bench, "")?;
        assert!(queue.output(id).contains("too many arguments"));
        assert!(
            !queue.output(id).contains("co run mend"),
            "{}",
            queue.output(id)
        );
        assert_eq!(queue.runs.mends(id)?, None);
    }
    let (id, _) = Clippy {
        told: CLIPPY,
        code: 0,
    }
    .run(&queue, &bench, "")?;
    assert_eq!(queue.runs.mends(id)?, None);
    Ok(())
}

/// What Clippy prints of a rewrite that puts a line before all others of `src/lib.rs`.
fn adds() -> String {
    CLIPPY
        .split_inclusive('\n')
        .filter(|line| line.contains("unused import"))
        .map(|line| {
            line.replace("\"byte_end\":31", "\"byte_end\":0").replace(
                "\"suggested_replacement\":\"\"",
                "\"suggested_replacement\":\"// one\\n\"",
            )
        })
        .collect()
}

/// Break: take a link for a file: the rewrite then changes where it leads.
#[test]
fn a_link_is_no_file_to_rewrite() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    symlink("kept.txt", bench.clone.join("link.rs"))?;
    bench.git(&["add", "link.rs"])?;
    bench.git(&["commit", "-q", "--no-verify", "-m", "a link"])?;
    // A run that changes a link stays here.
    bench.push("trunk")?;
    bench.commit(&[("Cargo.toml", ""), ("src/lib.rs", TOOL)])?;
    let (id, _) = Clippy {
        told: &adds().replace("src/lib.rs", "link.rs"),
        code: 101,
    }
    .run(&queue, &bench, "")?;
    assert_eq!(queue.runs.mends(id)?, None);
    Ok(())
}

/// Break: put each rewrite into what the one before made: one is told for the crate and for its tests, and what it adds
/// stands twice.
#[test]
fn what_is_told_twice_is_written_once() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    bench.commit(&[("Cargo.toml", ""), ("src/lib.rs", TOOL)])?;
    let adds = adds();
    assert_eq!(adds.matches("// one").count(), 2, "{adds}");
    let (id, _) = Clippy {
        told: &adds,
        code: 101,
    }
    .run(&queue, &bench, "")?;
    let mends = queue.runs.mends(id)?.ok_or("a patch")?;
    mends
        .apply(&bench.clone, &System::default())
        .map_err(|why| why.to_string())?;
    assert_eq!(
        fs::read_to_string(bench.clone.join("src/lib.rs"))?,
        format!("// one\n{TOOL}")
    );
    Ok(())
}

/// Breaks: ask a run for data whose owner reads its messages in a form of their own; ask a command that is not Clippy's, or
/// look for the options of cargo among those of the compiler; or say an option twice.
#[test]
fn clippy_alone_is_asked_for_its_words_as_data() -> Outcome {
    let bench = Bench::open()?;
    let data = "--message-format=json";
    let on = "--keep-going";
    for (command, goes) in [
        (
            &["cargo", "clippy", "--locked"][..],
            &["cargo", "clippy", data, on, "--locked"][..],
        ),
        (&["cargo", "clippy", on], &["cargo", "clippy", data, on]),
        (
            &["cargo", "clippy", "--message-format=short"],
            &["cargo", "clippy", "--message-format=short"],
        ),
        (
            &["cargo", "clippy", "--", "--message-format=short"],
            &["cargo", "clippy", data, on, "--", "--message-format=short"],
        ),
        (&["cargo", "check"], &["cargo", "check"]),
    ] {
        assert_eq!(bench.job(&bench.run(command)?)?.command, goes);
    }
    Ok(())
}

/// Breaks: ask for a place for each; send a job for each; give both the job's own end; or mix their logs.
#[test]
fn runs_that_go_together_take_one_place_and_end_each_by_itself() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let (what, says) = bench.carrying()?;
    let jobs = bench.folder().join("jobs");
    let call = format!(
        "echo job >> '{}'\n{}\n{says}",
        jobs.display(),
        bench.hears()
    );
    let id = queue.sent_by(&bench, what, &call)?;
    assert_eq!(
        queue.ended(id),
        State::Ended(End::Passed),
        "{}",
        queue.output(id)
    );
    let first = queue.runs.one(id)?.entry;
    let [second] = &queue.runs.carried(&first)?[..] else {
        return Err(queue.output(id).into());
    };
    assert_eq!(second.state, State::Ended(End::Failed(Some(7))));
    assert_eq!(second.entry.what.command, TEST);
    assert!(first.what.takes_place_there());
    assert!(!second.entry.what.takes_place_there());
    assert_eq!(second.entry.started, first.started);
    assert_eq!(fs::read_to_string(&jobs)?, "job\n");
    let (own, other) = (queue.output(id), queue.output(second.entry.id));
    assert!(
        own.contains("of clippy") && !own.contains("3 passed"),
        "{own}"
    );
    assert!(
        other.contains("3 passed") && !other.contains("of clippy"),
        "{other}"
    );
    Ok(())
}

/// Breaks: count a job that the machine ended past its time as lost, and it begins anew; give each run the job's code; or say
/// nothing of a command that it did not reach.
#[test]
fn a_job_ended_past_its_time_ends_in_the_command_under_way() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let (what, _) = bench.carrying()?;
    let [test] = &what.carries[..] else {
        return Err("one run goes along".into());
    };
    let what = What {
        carries: vec![test.clone(), test.clone()],
        ..what.clone()
    };
    let call = format!(
        "{}\n{}\n{STARTED}\necho \"$mark 1 begins\"\necho \"$mark 1 ended 0 3\"\necho \"$mark 2 begins\"\necho 'of the test'\n{}",
        bench.hears(),
        Bench::marks(),
        ends(252)
    );
    let id = queue.sent_by(&bench, what, &call)?;
    assert_eq!(
        queue.ended(id),
        State::Ended(End::Passed),
        "{}",
        queue.output(id)
    );
    let first = queue.runs.one(id)?.entry;
    let [second, third] = &queue.runs.carried(&first)?[..] else {
        return Err(queue.output(id).into());
    };
    assert_eq!(second.state, State::Ended(End::Cut(Limit::Time)));
    let State::Ended(End::Unstarted(_)) = &third.state else {
        return Err(format!("{:?}", third.state).into());
    };
    let said = queue.output(third.entry.id);
    assert!(said.contains("it was not reached: "), "{said}");
    assert_eq!(first.losses, 0);
    Ok(())
}

/// Break: count the job as lost. It then begins anew until its push has waited long enough, and the commit goes out unchecked.
#[test]
fn a_job_whose_own_script_fails_is_a_failed_run_for_each() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let (what, _) = bench.carrying()?;
    let call = format!(
        "{}\n{STARTED}\necho 'no space is left'\n{}",
        bench.hears(),
        ends(1)
    );
    let id = queue.sent_by(&bench, what, &call)?;
    let failed = State::Ended(End::Failed(Some(1)));
    assert_eq!(queue.ended(id), failed, "{}", queue.output(id));
    let first = queue.runs.one(id)?.entry;
    let [second] = &queue.runs.carried(&first)?[..] else {
        return Err(queue.output(id).into());
    };
    assert_eq!(second.state, failed);
    for run in [id, second.entry.id] {
        let said = queue.output(run);
        assert!(said.contains("its last lines: no space is left"), "{said}");
    }
    assert_eq!(first.losses, 0);
    Ok(())
}

/// Breaks: end the runs of a job that nobody took; or start only the first of them when the machine answers.
#[test]
fn runs_that_go_together_wait_together_for_a_closed_machine() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let (what, says) = bench.carrying()?;
    let tried = bench.folder().join("tried");
    let call = format!(
        "if [ ! -e '{0}' ]; then touch '{0}'; exit 255; fi\n{1}\n{says}",
        tried.display(),
        bench.hears()
    );
    for pipe in ["news.up", "news.go"] {
        queue.pipe(pipe);
    }
    let id = queue.sent_by(&bench, what, &call)?;
    queue.started("news");
    let waits = queue.runs.one(id)?.entry;
    for seen in queue.runs.carried(&waits)?.iter() {
        assert_eq!((&seen.state, seen.entry.started), (&State::Waiting, None));
        // With a place of its own it would keep the next one waiting for ever.
        assert!(!seen.entry.what.takes_place_there());
    }
    // Another run has the machine answer again.
    let other = queue.sent_by(
        &bench,
        bench.run(&TEST)?,
        &format!("{}\n{STARTED}\n{PASSED}\n{}", bench.hears(), ends(0)),
    )?;
    assert_eq!(queue.ended(other), State::Ended(End::Passed));
    bench
        .folder()
        .join("call")
        .script(&format!("#!/bin/bash\n{call}\n"))?;
    queue.go("news");
    assert_eq!(
        queue.ended(id),
        State::Ended(End::Passed),
        "{}",
        queue.output(id)
    );
    let carried = queue.runs.carried(&queue.runs.one(id)?.entry)?;
    let states: Vec<&State> = carried.iter().map(|seen| &seen.state).collect();
    assert_eq!(states, [&State::Ended(End::Failed(Some(7)))]);
    Ok(())
}

/// Break: run it on the files of another commit than its own.
#[test]
fn a_run_on_other_files_than_its_job_s_is_not_run() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let (what, _) = bench.carrying()?;
    bench.commit(&[("kept.txt", "another\n")])?;
    let other = What {
        server: Some("a push".to_owned()),
        ..bench.run(&TEST)?
    };
    let what = What {
        carries: vec![other],
        ..what
    };
    let call = format!("{}\n{STARTED}\n{}", bench.hears(), ends(0));
    let id = queue.sent_by(&bench, what, &call)?;
    assert_eq!(
        queue.ended(id),
        State::Ended(End::Passed),
        "{}",
        queue.output(id)
    );
    let [other] = &queue.runs.carried(&queue.runs.one(id)?.entry)?[..] else {
        return Err(queue.output(id).into());
    };
    let State::Ended(End::Unstarted(_)) = &other.state else {
        return Err(format!("{:?}", other.state).into());
    };
    let said = queue.output(other.entry.id);
    assert!(said.contains("its files are others"), "{said}");
    Ok(())
}

/// Breaks: leave one of them in the queue once the job is out; or say of one that its process died.
#[test]
fn a_run_taken_out_takes_those_of_its_job_along() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let line = bench.folder().join("line");
    mkfifo(&line, Mode::S_IRWXU)?;
    let (what, _) = bench.carrying()?;
    let call = format!(
        "exec 3> '{}'\necho up >&3\n{STARTED}\nexec sleep 60",
        line.display()
    );
    let id = queue.sent_by(&bench, what, &call)?;
    fs::File::open(line)?.read_exact(&mut [0; 3])?;
    let carried = queue.runs.carried(&queue.runs.one(id)?.entry)?;
    let [second] = &carried[..] else {
        return Err(queue.output(id).into());
    };
    let out = Out {
        by: "Ada".to_owned(),
        why: "no longer needed".to_owned(),
        at: SystemClock.now().into(),
    };
    assert!(queue.runs.take_out(second.entry.id, &out, GRACE)?);
    for id in [id, second.entry.id] {
        let State::Out { out: said, .. } = queue.ended(id) else {
            return Err(format!("run {id}: {}", queue.output(id)).into());
        };
        assert_eq!(said, out);
    }
    Ok(())
}

/// Breaks: send a run what other words need, or leave out what its own do; lay the usual row over that of the repository; or start
/// the script where there are rows, or rows where there are none.
#[test]
fn a_run_takes_along_what_its_words_need() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let says = Clippy { told: "", code: 0 };
    let order = |command: &[&str]| -> Outcome<String> {
        Ok(says.run_as(command, &queue, &bench, "")?.1)
    };
    let check = ["cargo", "check"];
    assert!(order(&check)?.contains("\"row\":null"));

    let rows = bench.folder().join("rows");
    let usual = "[usual]\ntools = { loom = \"1.0\", shed = \"2.0\" }\n\
                 [[usual.made]]\nfrom = [\"lock\"]\nrun = \"installs\"\n";
    fs::write(&rows, usual)?;
    let sent = order(&check)?;
    assert!(sent.contains("\"loom\":\"1.0\""), "{sent}");
    assert!(sent.contains("\"run\":\"installs\""), "{sent}");

    let own = "[\"acme/Tool\"]\ntools = { loom = \"1.5\" }\nalone = \"port-1\"\nalone_when = \"^cargo test\"\n\
               [[\"acme/Tool\".made]]\nfrom = [\".\"]\nrun = \"builds\"\n\
               [[\"acme/Tool\".made]]\nfrom = [\".\"]\nrun = \"fills\"\nwhen = \"^cargo test\"\n";
    fs::write(&rows, format!("{usual}{own}"))?;
    for (command, tests) in [(check, false), (["cargo", "test"], true)] {
        let sent = order(&command)?;
        assert!(sent.contains(r#"{"loom":"1.5","shed":"2.0"}"#), "{sent}");
        assert!(sent.contains("\"run\":\"builds\""), "{sent}");
        assert!(!sent.contains("installs"), "{sent}");
        for word in ["\"run\":\"fills\"", "\"alone\":\"port-1\""] {
            assert_eq!(sent.contains(word), tests, "{word}: {sent}");
        }
    }
    Ok(())
}
