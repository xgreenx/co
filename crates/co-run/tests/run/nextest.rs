//! A `cargo test` that another machine runs by nextest: which commands it takes so, and what each of their ends says.

use std::{
    path::PathBuf,
    process::Command,
};

use co_run::PickedTests;

use crate::away::{
    Bench,
    Outcome,
};

/// By this file a project says that nextest runs its tests.
const SETTINGS: &str = ".config/nextest.toml";
/// What each command for nextest begins with.
const BEGINS: &str = "cargo nextest run --no-fail-fast --no-tests=pass";

impl Bench {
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

/// Breaks: hide the end of either part, test the texts after a build that failed or without the words that pick tests, or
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

/// Breaks: run every test on a machine or for a project without nextest; test the texts beside the picked ones; or hide the
/// end of a run.
#[test]
fn a_run_of_every_test_keeps_to_the_picked_ones_with_nextest_and_without() -> Outcome {
    let bench = Bench::open()?;
    let command = "cargo test --workspace";
    let sent = |bench: &Bench| -> Outcome<Vec<String>> {
        let names = ["shims::a_link_stands", "it_stands"].map(str::to_owned);
        let mut what = bench.run(&command.split(' ').collect::<Vec<_>>())?;
        what.picked = PickedTests::of(names.into(), 9)?;
        assert_eq!(what.said(), "cargo test --workspace (2 of 9 tests)");
        Ok(bench.job(&what)?.command)
    };
    let without = sent(&bench)?;
    bench.commit(&[(SETTINGS, "")])?;
    let with = sent(&bench)?;
    let picks = "-- --exact it_stands shims::a_link_stands";
    let own = format!("{command} {picks}\n");
    let nextest = format!("{BEGINS} --workspace {picks}\n");
    for (words, has, ran) in [(&without, 0, &own), (&with, 1, &own), (&with, 0, &nextest)]
    {
        let cargo = format!(
            "cargo() {{ [ \"$*\" = 'nextest --version' ] && return {has}; echo \"cargo $*\"; return 100; }}\n"
        );
        let done = Command::new("bash")
            .arg("-c")
            .arg(cargo + &words[2])
            .args(&words[3..])
            .output()?;
        assert_eq!(&String::from_utf8(done.stdout)?, ran);
        assert_eq!(done.status.code(), Some(100));
    }
    let many = (0..20_000).map(|number| format!("a::test_{}", number * 7_919));
    assert_eq!(PickedTests::of(many.collect(), 20_000)?, None);
    Ok(())
}
