//! A `cargo test` that another machine runs by nextest: which commands it takes so, and what each of their ends says.

use std::{
    fs,
    path::PathBuf,
    process::Command,
};

use co_fixtures::Program as _;
use co_run::{
    Digests,
    Lister,
    PickedTests,
};

use crate::away::{
    Bench,
    Outcome,
};

/// By this file a project says that nextest runs its tests.
const SETTINGS: &str = ".config/nextest.toml";
/// What each command for nextest begins with.
const BEGINS: &str = "cargo nextest run --no-fail-fast --no-tests=fail";

impl Bench {
    /// The words that a machine gets for a run of every test that keeps to `names`.
    fn kept_to(&self, names: &[String]) -> Outcome<Vec<String>> {
        let mut what = self.run(&["cargo", "test", "--workspace"])?;
        what.picked = PickedTests::of(names.iter().cloned().collect(), 9_000);
        assert_eq!(
            what.said(),
            format!("cargo test --workspace ({} of 9000 tests)", names.len())
        );
        Ok(self.job(&what)?.command)
    }

    /// The words that the machine gets for `command`.
    fn sent(&self, command: &str) -> Outcome<Vec<String>> {
        let words: Vec<&str> = command.split(' ').collect();
        Ok(self.job(&self.run(&words)?)?.command)
    }

    /// The command for nextest among them, and whether the tests in texts run too; none where nextest does not run it.
    fn by_nextest(&self, command: &str) -> Outcome<Option<(String, bool)>> {
        let words = self.sent(command)?;
        let own = command.split(' ').count();
        if words.join(" ") == command {
            return Ok(None);
        }
        assert_eq!(words[5..7], ["", &own.to_string()], "{command}");
        assert_eq!(words[7..7 + own].join(" "), command);
        Ok(Some((words[7 + own..].join(" "), words[4] == "texts")))
    }
}

/// Breaks: take a word that nextest lacks, drop one that chooses tests, or leave out the tests in texts.
#[test]
fn a_run_of_tests_goes_to_nextest_word_for_word_or_not_at_all() -> Outcome {
    let bench = Bench::open()?;
    bench.commit(&[(SETTINGS, "")])?;
    for (command, words, texts) in [
        (
            "cargo test --workspace --no-fail-fast",
            " --workspace",
            true,
        ),
        ("cargo test -p one --locked", " -p one --locked", true),
        (
            "cargo test --workspace --test=cli --test watch",
            " --workspace --test cli --test watch",
            false,
        ),
        (
            "cargo test --workspace layers::",
            " --workspace layers::",
            true,
        ),
        (
            "cargo test --workspace -- --skip slow",
            " --workspace -- --skip slow",
            true,
        ),
        (
            "cargo test --test cli -- one two --exact --skip three",
            " --test cli -- one two --exact --skip three",
            false,
        ),
        ("cargo test --lib", " --lib", false),
    ] {
        assert_eq!(
            bench.by_nextest(command)?,
            Some((format!("{BEGINS}{words}"), texts)),
            "{command}"
        );
    }
    for command in [
        "cargo test --workspace --doc",
        "cargo test --no-run",
        "cargo test -j 2",
        "cargo test --test cli -- --nocapture",
        "cargo test --test cli -- --test-threads=1",
        "cargo check --workspace",
    ] {
        assert_eq!(bench.by_nextest(command)?, None, "{command}");
    }
    Ok(())
}

/// Breaks: leave out the look for the project's file, or look for it beside the folder.
#[test]
fn only_a_project_with_settings_for_nextest_is_tested_by_it() -> Outcome {
    let bench = Bench::open()?;
    let command = "cargo test --workspace";
    assert_eq!(bench.by_nextest(command)?, None);
    bench.commit(&[(&format!("rust/{SETTINGS}"), "")])?;
    assert_eq!(bench.by_nextest(command)?, None);

    let mut what = bench.run(&["cargo", "test", "--workspace"])?;
    what.folder = PathBuf::from("rust");
    let words = bench.job(&what)?.command;
    assert_eq!(words[..4], ["env", "-C", "rust", "bash"]);
    Ok(())
}

/// Breaks: hide the end of either part, fail where nextest picks no test, test the texts after a build that failed or without the words that pick tests, or
/// need nextest on the machine.
#[test]
fn the_end_is_that_of_the_tests_and_of_those_in_texts() -> Outcome {
    let bench = Bench::open()?;
    bench.commit(&[(SETTINGS, "")])?;
    let words = bench.sent("cargo test --workspace -- --skip slow")?;
    // Whether the machine has nextest, how the tests end there and how those in texts do; then what ran and its end.
    for (has, tests, in_texts, ran, code) in [
        (true, 0, 0, "nextest texts", 0),
        (true, 100, 0, "nextest texts", 100),
        (true, 100, 101, "nextest texts", 100),
        (true, 0, 101, "nextest texts", 101),
        (true, 101, 0, "nextest", 101),
        (true, 4, 0, "nextest texts", 0),
        (false, 0, 7, "own", 7),
    ] {
        let has = if has { 0 } else { 101 };
        let cargo = format!(
            "cargo() {{ case \"$*\" in
               'nextest --version') return {has} ;;
               'nextest run '*) echo nextest; return {tests} ;;
               'test --doc --workspace -- --skip slow') echo texts ;;
               *) echo own ;;
             esac; return {in_texts}; }}\n"
        );
        let done = Command::new("bash")
            .arg("-c")
            .arg(cargo + &words[2])
            .args(&words[3..])
            .output()?;
        let printed = String::from_utf8(done.stdout)?;
        let told = printed.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!((told.as_str(), done.status.code()), (ran, Some(code)));
    }
    Ok(())
}

/// The tests that a machine built, by the program of each.
struct Built<'n>(&'n [(&'n str, &'n [String])]);

impl Built<'_> {
    /// What `words` run and how they end on a machine that has these tests, and nextest or not: each command of cargo a line,
    /// with how many words stand behind `--exact`, and then these.
    fn ran(
        &self,
        words: &[String],
        has_nextest: bool,
    ) -> Outcome<(String, Option<i32>, String)> {
        let folder = tempfile::tempdir()?;
        let suites = self.0.iter().map(|(program, names)| {
            let names = names
                .iter()
                .map(|name| format!("{name:?}:{{\"ignored\":false}}"));
            let names = names.collect::<Vec<_>>().join(",");
            format!("{program:?}:{{\"testcases\":{{{names}}}}}")
        });
        let suites = suites.collect::<Vec<_>>().join(",");
        let json = format!("{{\"test-count\":0,\"rust-suites\":{{{suites}}}}}\n");
        fs::write(folder.path().join("nextest"), json)?;
        let lines = self.0.iter().map(|(_, names)| {
            let each = names.iter().map(|name| format!("{name}: test\n"));
            format!(
                "{}\n{} tests, 0 benchmarks\n",
                each.collect::<String>(),
                names.len()
            )
        });
        fs::write(folder.path().join("cargo"), lines.collect::<String>())?;
        // The program of the run, which checks what it is asked and answers as `co server picked` does.
        for (lister, name) in [(Lister::Cargo, "cargo"), (Lister::Nextest, "nextest")] {
            let list = fs::read_to_string(folder.path().join(name))?;
            let built = words[5].parse::<Digests>()?.among(lister.names(&list)?);
            let names = built.names.iter().map(|name| format!("{name}\n"));
            fs::write(
                folder.path().join(format!("{name}.names")),
                names.collect::<String>(),
            )?;
            let lacks = built.lacks().unwrap_or_default();
            fs::write(folder.path().join(format!("{name}.lacks")), lacks)?;
        }
        let program = folder.path().join("co");
        program.script(&format!(
            "#!/bin/sh\n[ \"$1 $2 $3\" = 'server picked {}' ] && cmp -s - \"$4\" || exit 9\ncat \"$4.lacks\" >&2\nexec cat \"$4.names\"\n",
            words[5]
        ))?;
        let has = if has_nextest { 0 } else { 1 };
        let cargo = format!(
            "cargo() {{ case \"$*\" in
               'nextest --version') return {has} ;;
               'nextest list --message-format json --workspace') cat nextest; return ;;
               'test --workspace -- --list') cat cargo; return ;;
             esac
             printf 'cargo'
             while [ \"$#\" -gt 0 ] && [ \"$1\" != --exact ]; do printf ' %s' \"$1\"; shift; done
             shift; echo \" $#: $*\"; return 100; }}\n"
        );
        let done = Command::new("bash")
            .current_dir(&folder)
            .env("CO_PROGRAM", &program)
            .arg("-c")
            .arg(cargo + &words[2])
            .args(&words[3..])
            .output()?;
        let told = String::from_utf8(done.stderr)?;
        Ok((String::from_utf8(done.stdout)?, done.status.code(), told))
    }
}

/// Breaks: run every test on a machine or for a project without nextest; test the texts beside the picked ones; hide the end
/// of a run; or call one good that finds none of its tests,
/// or say nothing of one that it does not find.
#[test]
fn a_run_of_every_test_keeps_to_the_picked_ones_with_nextest_and_without() -> Outcome {
    let bench = Bench::open()?;
    let names = ["it_stands", "shims::a_link_stands"].map(str::to_owned);
    let others = ["it_stands_too", "shims::a_link"].map(str::to_owned);
    let without = bench.kept_to(&names)?;
    bench.commit(&[(SETTINGS, "")])?;
    let with = bench.kept_to(&names)?;
    let picks = "-- 2: it_stands shims::a_link_stands\n";
    let own = format!("cargo test --workspace {picks}");
    let nextest = format!("{BEGINS} --workspace {picks}");
    let built = [
        ("one", &names[..1]),
        ("one::two", &names[..]),
        ("two", &others[..]),
    ];
    for (words, has, ran) in [
        (&without, true, &own),
        (&with, false, &own),
        (&with, true, &nextest),
    ] {
        let all = Built(&built).ran(words, has)?;
        assert_eq!(all, (ran.clone(), Some(100), String::new()));
        let (none, code, _) = Built(&[("two", &others)]).ran(words, has)?;
        assert_eq!((none, code), (String::new(), Some(1)));
        // A macro names a test behind the name of its function.
        let made = ["it_stands", "shims::a_link_stands::case_1"].map(str::to_owned);
        let (some, code, told) = Built(&[("one", &made)]).ran(words, has)?;
        assert!(some.ends_with("-- 1: it_stands\n"), "{some}");
        assert_eq!(code, Some(100));
        assert!(
            told.contains("1 of the 2 tests that this run keeps to are not built"),
            "{told}"
        );
    }
    Ok(())
}

/// Breaks: send so much for each test that a machine's order, one line of 32 kB, holds fewer than this; or take more than it
/// holds.
#[test]
fn thousands_of_picked_tests_go_to_another_machine() -> Outcome {
    let bench = Bench::open()?;
    bench.commit(&[(SETTINGS, "")])?;
    let named = |number: usize| format!("{:a<54}{number:06}", "crowded::room::");
    let names: Vec<String> = (0..3_000).map(named).collect();
    let words = bench.kept_to(&names)?;
    let (ran, ..) = Built(&[("one", &names)]).ran(&words, true)?;
    let all = format!("{BEGINS} --workspace -- 3000: {}\n", names.join(" "));
    assert_eq!(ran, all);

    let most = bench.kept_to(&(0..6_000).map(named).collect::<Vec<_>>())?;
    assert!(
        serde_json::to_string(&most)?.len() < 30_000,
        "with the rest of an order"
    );
    assert_eq!(
        PickedTests::of((0..6_001).map(named).collect(), 9_000),
        None
    );
    Ok(())
}
