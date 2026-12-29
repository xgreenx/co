//! The trials of a change in one run: what is sent for them, what the machine does with it, and what the answer says.

use std::{
    collections::BTreeSet,
    fs,
    process::Command,
};

use co_core::{
    Clock as _,
    Home,
    Sha,
    SystemClock,
};
use co_fixtures::Program as _;
use co_run::{
    End,
    Files,
    PickedTests,
    State,
    Tested,
    Trial,
    What,
};

use super::{
    Machine as Queue,
    away::{
        Bench,
        EVERY,
        Outcome,
    },
    there::{
        STARTED,
        SentBy as _,
        ends,
    },
};

/// By this file a project says that nextest runs its tests.
const SETTINGS: &str = ".config/nextest.toml";
/// The change: a test holds each of its rules but the last.
const RULES: &str = "rule one\nrule two\nrule three\n";

/// A cargo whose tests read the files as they are, and which builds nothing where they do not compile. Each start leaves
/// what it saw of the rules in `$SAW`.
const CARGO: &str = r#"#!/bin/sh
case "$*" in
  'nextest --version') exit 0 ;;
  'nextest list '*)
    case "$*" in *--tool-config-file=co:/*) echo 'the list has the order' >> "$SAW" ;; esac
    if grep -q broken src/rules.rs; then echo 'error[E0425]: cannot find `rule`' >&2; exit 101; fi
    echo '{"rust-suites":{"tool":{"testcases":{"tests::one":{},"tests::two":{}}}}}' ;;
  'nextest run '*)
    [ ! -e .co-trials ] || exit 9
    echo "$3 $(grep -c rule src/rules.rs) $(ls src | tr '\n' ' ')" >> "$SAW"
    echo 'trials: 9'
    echo '2 fell a_made_up_line'
    echo 'trials: 9' >&2
    echo '2 fell a_made_up_line' >&2
    rules='one two'
    for word; do
      case $word in
        --tool-config-file=co:*)
          cat "${word#*:}" >> "$SAW"
          rules='two one' ;;
      esac
    done
    for rule in $rules; do
      if ! grep -q "rule $rule" src/rules.rs; then
        echo "        FAIL [   0.004s] (1/2) tool tests::$rule"
        echo 'error: test run failed'
        exit 100
      fi
    done ;;
esac
"#;
/// What the machine does with a job before its command starts.
const TAKES: &str = "read -r order\ncase $order in *'\"send\":\"diff\"'*) echo 'base none'; esac\ncat > /dev/null";
/// Ends what does not end, without the wait, once it said what it says before.
const TIMEOUT: &str = "#!/bin/sh\nshift\n\"$@\"\ncode=$?\ngrep -q loop src/rules.rs && exit 124\nexit $code\n";

impl Bench {
    /// A commit of the change, and its trials: the files with these texts in the place of their own, where a text without
    /// a word takes the file away. Each keeps to both tests.
    fn tries(&self, trials: &[(&str, &[(&str, &str)])]) -> Outcome<What> {
        self.commit(&[
            (SETTINGS, ""),
            ("src/rules.rs", RULES),
            ("src/old.rs", "old\n"),
        ])?;
        let tests: BTreeSet<String> =
            ["tests::one", "tests::two"].map(str::to_owned).into();
        let mut all = Vec::new();
        for (name, files) in trials {
            for (file, text) in *files {
                match text.is_empty() {
                    true => drop(self.git(&["rm", "-q", file])?),
                    false => {
                        self.edited(file, text)?;
                    }
                }
            }
            let tree: Sha = self.git(&["write-tree"])?.parse()?;
            self.git(&["reset", "-q", "--hard"])?;
            all.push(Trial {
                name: (*name).to_owned(),
                tree,
                tests: Some(tests.clone()),
            });
        }
        let mut what = self.run(&EVERY)?;
        what.picked = PickedTests::trying(all, 9);
        Ok(what)
    }

    /// What the machine says for the job of `what`, and what each start of the tests there saw. `seconds` is for how long
    /// the job runs already.
    fn did(&self, what: &What, seconds: &str) -> Outcome<(i32, String, String)> {
        let job = self.job(what)?;
        let folder = tempfile::tempdir()?;
        let there = folder.path().join("there");
        let clone = self.place().to_string_lossy().into_owned();
        Bench::git_in(folder.path(), &["clone", "-q", "-n", "-s", &clone, "there"])?;
        Bench::git_in(&there, &["checkout", "-q", job.commit.as_str()])?;
        let programs = folder.path().join("bin");
        fs::create_dir(&programs)?;
        programs.join("cargo").script(CARGO)?;
        programs.join("timeout").script(TIMEOUT)?;
        let saw = folder.path().join("saw");
        // The log of a run holds both outputs.
        let done = Command::new("sh")
            .args(["-c", "exec \"$@\" 2>&1", "sh"])
            .args(&job.command)
            .current_dir(&there)
            .env("PATH", format!("{}:/usr/bin:/bin", programs.display()))
            .env("SAW", &saw)
            .env("SECONDS", seconds)
            .output()?;
        // Whatever the trials did, the change stands there again.
        assert_eq!(
            Bench::git_in(&there, &["status", "--porcelain", "src"])?,
            ""
        );
        let saw = fs::read_to_string(&saw).unwrap_or_default();
        let ran = done.status.code().ok_or("it was killed")?;
        Ok((ran, String::from_utf8(done.stdout)?, saw))
    }
}

trait Tells {
    /// The lines of the table for its trials by `log`, and whether a test fell for each.
    fn told(&self, log: &str) -> Outcome<(Vec<String>, bool)>;
}

impl Tells for What {
    fn told(&self, log: &str) -> Outcome<(Vec<String>, bool)> {
        // As its file has it.
        let read: What = serde_json::from_str(&serde_json::to_string(self)?)?;
        let tried = read.picked.as_ref().and_then(|picked| picked.tried(log));
        let tried = tried.ok_or("no trials")?;
        let lines = tried
            .to_string()
            .lines()
            .skip(2)
            .map(str::to_owned)
            .collect();
        Ok((lines, tried.hold()))
    }
}

/// Breaks: leave a file of one trial for the next; read what a test prints as an answer; call a build that failed, a test
/// without an end or a rule that nothing notices a test that fell; call a trial endless in which a test fell; let the tests see what is laid for the trials; go on
/// past the first test that falls; or leave out the tests on the change as it is.
#[test]
fn each_trial_is_tested_on_the_change_without_its_own_rule_alone() -> Outcome {
    let bench = Bench::open()?;
    let what = bench.tries(&[
        (
            "it does the first",
            &[("src/rules.rs", "rule two\nrule three\n")],
        ),
        (
            "a file comes and one goes",
            &[("src/new.rs", "new\n"), ("src/old.rs", "")],
        ),
        (
            "the third | last",
            &[("src/rules.rs", "rule one\nrule two\n")],
        ),
        ("it compiles", &[("src/rules.rs", "broken\n")]),
        (
            "it ends",
            &[("src/rules.rs", "rule one\nrule two\nrule three\nloop\n")],
        ),
        (
            "one falls and one never ends",
            &[("src/rules.rs", "rule two\nrule three\nloop\n")],
        ),
        (
            "it does the second",
            &[("src/rules.rs", "rule one\nrule three\n")],
        ),
    ])?;
    let (code, log, saw) = bench.did(&what, "0")?;
    assert_eq!(code, 0, "{log}");
    let (lines, hold) = what.told(&log)?;
    assert_eq!(
        lines,
        [
            "| it does the first | `tests::one` fell |",
            "| a file comes and one goes | no test fell |",
            "| the third \\| last | no test fell |",
            "| it compiles | it does not compile: error[E0425]: cannot find `rule` |",
            "| it ends | its tests had not ended after 5 minutes: they take longer, or one never ends |",
            "| one falls and one never ends | `tests::one` fell |",
            "| it does the second | `tests::two` fell |",
        ],
        "{log}"
    );
    assert!(!hold);
    let goes_on = "--no-fail-fast 3 old.rs rules.rs \n";
    let ends = "--fail-fast 2 old.rs rules.rs \n";
    let swapped = "--fail-fast 3 new.rs rules.rs \n";
    let whole = "--fail-fast 3 old.rs rules.rs \n";
    assert_eq!(
        saw,
        [goes_on, ends, swapped, ends, whole, ends, ends].concat()
    );
    Ok(())
}

/// Breaks: give the order of the likely tests to the tests of the change as it is; keep it from those of a trial, or from the list of them;
/// or tell no times.
#[test]
fn a_trial_starts_its_likely_tests_ahead_of_the_others() -> Outcome {
    let bench = Bench::open()?;
    let mut what = bench.tries(&[
        ("both", &[("src/rules.rs", "rule three\n")]),
        ("one", &[("src/rules.rs", "rule two\nrule three\n")]),
    ])?;
    let picked = what.picked.take().ok_or("no trials")?;
    what.picked = Some(picked.first(["one", "two"].map(str::to_owned).into()));
    let (code, log, saw) = bench.did(&what, "0")?;
    assert_eq!(code, 0, "{log}");
    assert_eq!(
        what.told(&log)?.0,
        [
            "| both | `tests::two` fell |",
            "| one | `tests::one` fell |"
        ],
        "{log}"
    );
    let took = |line: &&str| line.contains(" took ") && line.contains("s:");
    assert_eq!(log.lines().filter(took).count(), 2, "{log}");
    let order = "[[profile.default.overrides]]\nfilter = 'test(/(^|::)(one|two)$/)'\npriority = 100\n";
    let listed = "the list has the order\n";
    let ran = |how: &str, many: usize| format!("{how} {many} old.rs rules.rs \n");
    assert_eq!(
        saw,
        [
            &ran("--no-fail-fast", 3),
            listed,
            &ran("--fail-fast", 1),
            order,
            listed,
            &ran("--fail-fast", 2),
            order,
        ]
        .concat()
    );
    Ok(())
}

/// Breaks: keep the change to the tests of the other trials, or a trial to none, where no list tells those of one; or call
/// it a trial that no test reaches.
#[test]
fn a_trial_without_a_list_runs_every_test_of_the_command() -> Outcome {
    let bench = Bench::open()?;
    let mut what = bench.tries(&[])?;
    let trees = [
        bench.edited("src/rules.rs", "rule two\n")?,
        bench.edited("src/rules.rs", "rule one\n")?,
    ];
    let [listed, unlisted] = trees;
    let trial = |name: &str, tree, tests| Trial {
        name: name.to_owned(),
        tree,
        tests,
    };
    let one = ["tests::one".to_owned()].into();
    let trials = vec![
        trial("listed", listed, Some(one)),
        trial("unlisted", unlisted, None),
    ];
    let picked = PickedTests::trying(trials, 9).ok_or("too many")?;
    assert_eq!(
        picked.to_string(),
        "every test that it names, then 2 trials"
    );
    what.picked = Some(picked);
    let job = bench.job(&what)?;
    let laid =
        |file: &str| bench.git(&["show", &format!("{}:.co-trials/{file}", job.commit)]);
    assert_eq!([laid("tests")?, laid("2.tests")?], ["", ""]);
    assert_ne!(laid("1.tests")?, "");
    let (code, log, _) = bench.did(&what, "0")?;
    assert_eq!(code, 0, "{log}");
    let fell = [
        "| listed | `tests::one` fell |",
        "| unlisted | `tests::two` fell |",
    ];
    assert_eq!(what.told(&log)?, (fell.map(str::to_owned).into(), true));
    Ok(())
}

/// Breaks: tell the number of tests of a later job, which ran none on the change as it is; begin a trial that the machine cuts off; test the change again in the second job; or give it a trial that has
/// its answer.
#[test]
fn what_the_first_job_leaves_goes_on_in_the_next() -> Outcome {
    let bench = Bench::open()?;
    let what = bench.tries(&[
        ("one", &[("src/rules.rs", "rule two\n")]),
        ("two", &[("src/rules.rs", "rule one\n")]),
    ])?;
    let (code, log, _) = bench.did(&what, "1400")?;
    assert_eq!(code, 0, "{log}");
    let (lines, hold) = what.told(&log)?;
    assert_eq!(
        lines,
        ["| one | no answer |", "| two | no answer |"],
        "{log}"
    );
    assert!(!hold);

    // The machine answers one trial a job, by its place in that job, and then none.
    let jobs = |answers: &str| {
        let count = bench.folder().join("jobs");
        let sent = bench.folder().join("orders");
        format!(
            "{TAKES}\nprintf '%s\\n' \"$order\" >> '{}'\n{STARTED}\necho >> '{count}'\n\
             report=$(printf '%s' \"$order\" | grep -o 'report on [0-9a-f]*:' | head -n 1)\necho \"$report starts cargo\"\n\
             echo \"test result: ok. $(wc -l < '{count}' | tr -d ' ') passed; 0 failed\"\necho \"$report ended 0\"\n\
             echo 'trials: 1'\ncase $(wc -l < '{count}' | tr -d ' ') in {answers} esac\n{}",
            sent.display(),
            ends(0),
            count = count.display(),
        )
    };
    for (answers, end, table, orders) in [
        (
            "1) echo '1 fell a' ;; 2) echo '1 fell b' ;;",
            End::Passed,
            "| one | `a` fell |\n| two | `b` fell |\n",
            2,
        ),
        (
            "1) echo '1 fell a' ;;",
            End::Failed(Some(1)),
            "| one | `a` fell |\n| two | no answer |\n",
            2,
        ),
    ] {
        let queue = Queue::new();
        let id = queue.sent_by(&bench, what.clone(), &jobs(answers))?;
        let state = queue.ended(id);
        let output = queue.output(id);
        assert_eq!(state, State::Ended(end), "{output}");
        assert!(output.contains(table), "{output}");
        let first = queue.runs.one(id)?.entry.tested;
        assert_eq!(first, Some(Tested::Ran(1)), "that of the change");
        let sent = fs::read_to_string(bench.folder().join("orders"))?;
        let sent: Vec<&str> = sent.lines().collect();
        assert_eq!(sent.len(), orders);
        assert!(sent[0].contains("\"first\",\"2\""), "{}", sent[0]);
        assert!(sent[1].contains("\"again\",\"1\""), "{}", sent[1]);
        for file in ["orders", "jobs"] {
            fs::remove_file(bench.folder().join(file))?;
        }
    }
    Ok(())
}

/// Break: count the losses before a job that ended among those in a row.
#[test]
fn a_job_that_ends_between_two_losses_starts_their_count_anew() -> Outcome {
    let (queue, bench) = (Queue::new(), Bench::open()?);
    let what = What {
        server: Some("a stranger's code".to_owned()),
        ..bench.tries(&[
            ("one", &[("src/rules.rs", "rule two\n")]),
            ("two", &[("src/rules.rs", "rule one\n")]),
        ])?
    };
    for pipe in ["news.up", "news.go"] {
        queue.pipe(pipe);
    }
    let count = bench.folder().join("jobs");
    let call = format!(
        "{TAKES}\n{STARTED}\necho >> '{count}'\n[ $(wc -l < '{count}') -eq 2 ] || exit 75\n\
         echo 'trials: 1'\necho '1 fell a'\n{}",
        ends(0),
        count = count.display(),
    );
    let id = queue.sent_by(&bench, what, &call)?;
    let losses = || -> Outcome<u8> {
        queue.started("news");
        Ok(queue.runs.one(id)?.entry.losses)
    };
    assert_eq!(losses()?, 1);
    let again = || {
        queue.add(queue.what(&["true"]));
        queue.go("news");
    };
    // The job of the second try ends, and the next one is lost.
    for lost in [1, 2] {
        again();
        assert_eq!(losses()?, lost, "{}", queue.output(id));
    }
    again();
    let ended = queue.ended(id);
    assert!(
        matches!(ended, State::Ended(End::Unstarted(_))),
        "{ended:?}"
    );
    Ok(())
}

/// Breaks: try the rules of a change whose own tests fail; or send a trial that no test reaches, or call it held.
#[test]
fn a_change_that_fails_its_tests_is_not_tried_and_a_rule_out_of_reach_is_told() -> Outcome
{
    let bench = Bench::open()?;
    let mut what = bench.tries(&[
        ("one", &[("src/rules.rs", "rule two\n")]),
        ("two", &[("src/rules.rs", "rule one\n")]),
    ])?;
    let red = Bench::open()?;
    red.commit(&[("src/rules.rs", "rule one\n")])?;
    let trees = red.edited("src/rules.rs", "rule two\n")?;
    red.git(&["reset", "-q", "--hard"])?;
    red.commit(&[(SETTINGS, "")])?;
    let mut untried = red.run(&EVERY)?;
    let trial = Trial {
        name: "one".to_owned(),
        tree: trees,
        tests: Some(["tests::one".to_owned()].into()),
    };
    untried.picked = PickedTests::trying(vec![trial], 9);
    let (code, log, saw) = red.did(&untried, "0")?;
    assert_eq!((code, saw.lines().count()), (100, 1), "{log}");
    assert!(
        !untried.told(&log)?.1 && !log.contains("\ntrials: 1"),
        "{log}"
    );

    let call = format!(
        "{TAKES}\n{STARTED}\necho 'test result: FAILED. 1 passed; 1 failed; 0 ignored'\n{}",
        ends(100)
    );
    let queue = Queue::new();
    let id = queue.sent_by(&bench, what.clone(), &call)?;
    assert_eq!(queue.ended(id), State::Ended(End::Failed(Some(100))));
    assert!(
        !queue.output(id).contains("Taken out"),
        "{}",
        queue.output(id)
    );

    let trees = [
        bench.edited("src/rules.rs", "rule two\n")?,
        bench.edited("src/rules.rs", "x\n")?,
    ];
    let [far, near] = trees;
    let trial = |name: &str, tree, tests: &[&str]| Trial {
        name: name.to_owned(),
        tree,
        tests: Some(tests.iter().map(|test| (*test).to_owned()).collect()),
    };
    let trials = vec![trial("far", far, &[]), trial("near", near, &["tests::one"])];
    what.picked = PickedTests::trying(trials, 9);
    let call = format!(
        "{TAKES}\n{STARTED}\necho 'trials: 1'\necho '1 fell tests::one'\n{}",
        ends(0)
    );
    let queue = Queue::new();
    let id = queue.sent_by(&bench, what, &call)?;
    assert_eq!(queue.ended(id), State::Ended(End::Failed(Some(1))));
    let output = queue.output(id);
    let table = "| far | no known test reaches it |\n| near | `tests::one` fell |\n";
    assert!(output.contains(table), "{output}");
    Ok(())
}

/// Breaks: change the checkout or its index; or take a patch for another commit.
#[test]
fn a_patch_changes_a_tree_and_not_the_checkout() -> Outcome {
    let bench = Bench::open()?;
    bench.commit(&[("src/rules.rs", RULES)])?;
    let without = bench.edited("src/rules.rs", "rule one\n")?;
    let patch = bench.folder().join("it-does.patch");
    fs::write(
        &patch,
        bench.git(&["diff", "--cached", "--no-color", "--no-ext-diff"])? + "\n",
    )?;
    bench.git(&["reset", "-q", "--hard"])?;
    let files = Files::of(bench.place(), &Home::at("/nowhere"))?;
    let (patched, changed) = files.patched(&patch)?;
    assert_eq!(patched.tree, without);
    assert_eq!(changed, [std::path::PathBuf::from("src/rules.rs")]);
    assert_eq!(bench.git(&["status", "--porcelain"])?, "");
    bench.commit(&[("src/rules.rs", "other\n")])?;
    let other = Files::of(bench.place(), &Home::at("/nowhere"))?.patched(&patch);
    assert!(other.is_err(), "{other:?}");
    Ok(())
}

/// Breaks: send a trial that names other packages; or one whose lines nobody may read, past the search.
#[test]
fn a_trial_goes_only_where_a_change_may() -> Outcome {
    let bench = Bench::open()?;
    let manifest = "[package]\nname = \"tool\"\n";
    let what = bench.tries(&[("a package", &[("pnpm-lock.yaml", manifest)])])?;
    let why = "the trial a package changes pnpm-lock.yaml";
    bench.stays(why, &what)?;
    let bench = Bench::open()?;
    let what = bench.tries(&[("a word", &[("src/rules.rs", "our-secret-name\n")])])?;
    bench.stays("our-secret-name", &what)?;
    Ok(())
}

/// Break: merge whatever the trials change, and a patch made for the commit's file meets the one of `main`.
#[test]
fn a_change_goes_as_merged_where_its_trials_leave_alone_what_main_changed() -> Outcome {
    let bench = Bench::open()?;
    let lines =
        |first: &str, last: &str| format!("{first}\n2\n3\n4\n5\n6\n7\n8\n{last}\n");
    let base = bench.commit(&[("long.txt", &lines("1", "9"))])?.to_string();
    let main = bench
        .commit(&[("long.txt", &lines("1", "of main"))])?
        .to_string();
    bench.push("trunk")?;
    bench.git(&["reset", "-q", "--hard", &base])?;
    bench.commit(&[(SETTINGS, ""), ("kept.txt", "changed\n")])?;
    bench.push("work")?;
    for (file, text, joins) in [
        ("kept.txt", "without\n".to_owned(), ", merged with"),
        ("long.txt", lines("without", "9"), ", not merged with"),
    ] {
        let tree = bench.edited(file, &text)?;
        bench.git(&["reset", "-q", "--hard"])?;
        let mut what = bench.run(&EVERY)?;
        let trial = Trial {
            name: "it does it".to_owned(),
            tree,
            tests: Some(BTreeSet::from(["tests::one".to_owned()])),
        };
        what.picked = PickedTests::trying(vec![trial], 9);
        let queue = Queue::new();
        let call = format!("{}\n{STARTED}\n{}", bench.hears(&main), ends(1));
        let id = queue.sent_by(&bench, what, &call)?;
        queue.ended(id);
        let log = queue.output(id);
        assert!(log.contains(&format!("{joins} main at {main}")), "{log}");
    }
    Ok(())
}

/// Breaks: write the names into the run's own file, those of the run or of a trial; write one more than once beside it; or
/// say another number of them.
#[test]
fn the_file_of_a_run_stays_small_however_many_tests_it_keeps_to() -> Outcome {
    let queue = Queue::new();
    let what = queue.suite("Ada", false);
    let tree = what.tree.clone().ok_or("no files")?;
    let named = |number: usize| format!("{:a<54}{number:06}", "crowded::room::");
    let names: BTreeSet<String> = (0..3_000).map(named).collect();
    let trials = (0..20).map(|at| Trial {
        name: format!("rule {at}"),
        tree: tree.clone(),
        tests: Some(names.iter().skip(at).cloned().collect()),
    });
    let what = What {
        picked: PickedTests::trying(trials.collect(), 9_000),
        ..what
    };
    let said = what.said();
    let place = queue.runs.add(what, SystemClock.now().into())?;
    let id = place.id();
    let size = |kind: &str| fs::metadata(queue.path(&format!("runs/{id}.{kind}")));
    let own = size("json")?.len();
    assert!(own < 20_000, "{own}");
    let beside = fs::read_to_string(queue.path(&format!("runs/{id}.tests")))?;
    assert_eq!(beside.matches(&named(7)).count(), 1);
    assert_eq!(queue.runs.one(id)?.entry.what.said(), said);
    queue.leaves(place);
    Ok(())
}

impl Queue {
    /// A run that writes the words it gets into `told`, and keeps to these tests.
    fn tells_its_words(&self, names: &[&str]) -> What {
        let told = self.path("told").display().to_string();
        let script = format!("echo \"$*\" > '{told}'");
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        What {
            picked: PickedTests::of(names, 9),
            ..self.what(&["sh", "-c", &script, "sh"])
        }
    }
}

/// Breaks: start a run without the names that lie beside its file; lose those of a run that an earlier version wrote with
/// the names inside; or lose which tests its trials start first.
#[test]
fn a_run_starts_with_the_names_beside_its_file_or_inside_it() -> Outcome {
    for is_old in [false, true] {
        let queue = Queue::new();
        let mut what = queue.tells_its_words(&["one", "two"]);
        let likely = BTreeSet::from(["two".to_owned()]);
        what.picked = what.picked.map(|picked| picked.first(likely.clone()));
        let place = queue.runs.add(what, SystemClock.now().into())?;
        let beside = queue.path(&format!("runs/{}.tests", place.id()));
        if is_old {
            queue.writes(place.entry());
            fs::remove_file(&beside)?;
        }
        let id = queue.begins(place, &[]);
        queue.ended(id);
        assert_eq!(queue.state(id), State::Ended(End::Passed));
        let told = fs::read_to_string(queue.path("told"))?;
        assert_eq!(told, "-- --exact one two\n", "{is_old}");
        assert!(beside.exists(), "{is_old}");
        let kept = queue.runs.one(id)?.entry.what.picked.ok_or("no tests")?;
        assert_eq!(kept.likely(), &likely, "{is_old}");
    }
    Ok(())
}

/// The version before also named tests in a trial of which it was not known whether they notice it. It ran none of them, so a
/// run that waits since then keeps to the same tests.
///
/// Break: refuse a trial that names such tests, or lose one that it runs.
#[test]
fn a_run_with_trials_of_the_version_before_keeps_to_its_tests() -> Outcome {
    let before = include_str!("../stored/co_run.picked.PickedTests.json");
    let picked: PickedTests = serde_json::from_str(before)?;
    let trial = |name: &str, tree: &str, test: &str| -> Outcome<Trial> {
        Ok(Trial {
            name: name.to_owned(),
            tree: tree.repeat(40).parse()?,
            tests: Some([test.to_owned()].into()),
        })
    };
    let trials = vec![
        trial("it goes", "a", "tests::one")?,
        trial("it stops", "b", "tests::two")?,
    ];
    assert_eq!(Some(picked), PickedTests::trying(trials, 9));
    Ok(())
}

/// Breaks: start a run, which then runs every test, where the file with the names is gone or has others.
#[test]
fn a_run_whose_names_are_gone_or_others_never_starts() -> Outcome {
    let breaks = [
        ("two", "two", true),
        ("two", "six", false),
        ("trials\":[", "trials\":[null", false),
        ("two", "two", false),
    ];
    for (at, (old, new, is_gone)) in breaks.into_iter().enumerate() {
        let queue = Queue::new();
        let what = queue.tells_its_words(&["one", "two"]);
        let place = queue.runs.add(what, SystemClock.now().into())?;
        let beside = queue.path(&format!("runs/{}.tests", place.id()));
        let text = fs::read_to_string(&beside)?;
        fs::write(&beside, text.replace(old, new))?;
        if is_gone {
            fs::remove_file(&beside)?;
        }
        let id = queue.begins(place, &[]);
        queue.ended(id);
        let is_whole = at == 3;
        assert_eq!(queue.path("told").exists(), is_whole, "{at}");
        let died = State::Died { building: false };
        assert_eq!(queue.state(id) == died, !is_whole, "{at}");
    }
    Ok(())
}

/// Break: send a job that keeps to no test, where the names lie beside the run's file and nobody read them.
#[test]
fn a_job_whose_names_nobody_read_stays() -> Outcome {
    let bench = Bench::open()?;
    let tries = bench.tries(&[("one", &[("src/rules.rs", "rule two\n")])])?;
    let picks = What {
        picked: PickedTests::of(["tests::one".to_owned()].into(), 9),
        ..tries.clone()
    };
    for what in [tries, picks] {
        let queue = Queue::new();
        let place = queue.runs.add(what, SystemClock.now().into())?;
        let read = queue.runs.one(place.id())?.entry.what;
        let stays = bench.job(&read).err().ok_or("it goes")?.to_string();
        assert_eq!(
            stays,
            "the names of its tests lie beside the run's file and were not read"
        );
        queue.leaves(place);
    }
    Ok(())
}
