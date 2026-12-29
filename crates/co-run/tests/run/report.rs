//! What a run on another machine tells of its tests: the script around each test program, and what is read of its report.

use std::{
    fs,
    io::Write as _,
    os::unix::fs::PermissionsExt as _,
    path::Path,
    time::Duration,
};

use base64::{
    Engine as _,
    engine::general_purpose::STANDARD,
};
use co_core::Build;
use co_run::{
    Ended,
    Job,
    Machine,
    Offers,
    Parcel,
    Part,
    Reach,
    Report,
    Runners,
    Stays,
    Tested,
};
use flate2::{
    Compression,
    write::GzEncoder,
};
use tempfile::TempDir;

use crate::away::{
    Bench,
    Outcome,
};

/// The settings of the sample company.
const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../co-fixtures/build");
const COMMIT: &str = "1111111111111111111111111111111111111111";

/// How a command ended, and its log.
pub(crate) type End = (Result<Ended, Stays>, String);

/// A machine whose programs are scripts of the shell, before those of the system.
pub(crate) struct Programs(TempDir);

impl Programs {
    pub(crate) fn of(programs: &[(&str, &str)]) -> Outcome<Programs> {
        let folder = tempfile::tempdir()?;
        for (name, script) in programs {
            let file = folder.path().join(name);
            fs::write(&file, format!("#!/bin/bash\n{script}\n"))?;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755))?;
        }
        Ok(Programs(folder))
    }

    pub(crate) fn folder(&self) -> &Path {
        self.0.path()
    }

    /// How a member's `command` ends whose job does `sent`.
    pub(crate) fn runs(&self, command: &[&str], sent: Vec<String>) -> Outcome<End> {
        self.runs_after("0", command, sent)
    }

    /// The same in a shell that runs for so many `seconds` already.
    pub(crate) fn runs_after(
        &self,
        seconds: &str,
        command: &[&str],
        sent: Vec<String>,
    ) -> Outcome<End> {
        let job = Job {
            repo: "acme/tool".parse()?,
            commit: COMMIT.parse()?,
            shown: None,
            private: None,
            hosted: None,
            runners: Runners::of(&Build::at(SAMPLE))?,
            command: command.iter().map(|word| (*word).to_owned()).collect(),
        };
        let words = Report::of(&job.commit).command(sent, &job.runners);
        let words = shlex::try_join(words.iter().map(String::as_str))?;
        let folder = self.folder().display();
        let call = self.folder().join("call.sh");
        let word = "0123456789abcdef0123456789abcdef";
        fs::write(
            &call,
            format!(
                "cat > /dev/null\necho 'started 7 {word}'\ncd '{folder}'\nexport PATH='{folder}':\"$PATH\" SECONDS={seconds}\n\
                 {words} < /dev/null 2>&1\ncode=$?\necho\necho \"ended {word} $code 9\"\nexit $code\n"
            ),
        )?;
        let machine = Machine {
            call: Reach::Program(vec!["/bin/sh".to_owned(), call.display().to_string()]),
            opens: Duration::from_secs(20),
            silent: Duration::from_secs(60),
            kept: 2_000_000,
        };
        let mut log = Vec::new();
        let ends = machine.run(
            &job,
            |_| Ok(Parcel::Tar(b"the files".to_vec())),
            &self.folder().join("7.waits"),
            &mut [Part {
                command: &job.command,
                log: &mut log,
                offers: &mut Offers::default(),
            }],
        );
        let end = ends.and_then(|mut ends| ends.remove(0));
        Ok((end, String::from_utf8(log)?))
    }

    fn tells(&self, command: &[&str]) -> Outcome<End> {
        let sent = command.iter().map(|word| (*word).to_owned());
        self.runs(command, sent.collect())
    }
}

/// The end with `code` of a command that ran so many `tests`.
fn ran(code: i32, tests: u64) -> Result<Ended, Stays> {
    ended(code, Tested::Ran(tests))
}

fn ended(code: i32, tested: Tested) -> Result<Ended, Stays> {
    Ok(Ended {
        code,
        tested: Some(tested),
    })
}

fn here(why: &str) -> Result<Ended, Stays> {
    Err(Stays::Here(why.to_owned()))
}

fn none() -> Result<Ended, Stays> {
    here("no test ran on the other machine's Linux")
}

/// A line of the machine's script.
fn mark(what: &str) -> String {
    format!("report on {COMMIT}: {what}")
}

/// `report` as the script sends it.
fn packed(report: &[u8]) -> Outcome<String> {
    let mut packs = GzEncoder::new(Vec::new(), Compression::best());
    packs.write_all(report)?;
    Ok(STANDARD.encode(packs.finish()?))
}

/// A cargo whose nextest writes its report as `$tests`, `$skipped` and `$code` say, none without the first, and whose text
/// says something else. Its own runner tells of four tests.
fn cargo(settings: &str) -> String {
    format!(
        "{settings}\ncase \"$1 $2\" in\n  'nextest --version') ;;\n  'nextest run')\n    [ \"$3\" = --tool-config-file ] || exit 9\n    \
         to=$(sed -n 's/^path = \"\\(.*\\)\"$/\\1/p' \"${{4#co:}}\")\n    \
         [ -z \"$tests\" ] || printf '<?xml version=\"1.0\" encoding=\"UTF-8\"?>\\n<testsuites name=\"nextest-run\" tests=\"%s\" skipped=\"%s\" failures=\"0\">\\n' \"$tests\" \"$skipped\" > \"$to\"\n    \
         echo 'test result: ok. 90 passed; 0 failed;'\n    printf '     Summary [   0.018s] 70 tests run: 70 passed'\n    exit $code ;;\n  \
         'test '*) echo \"own $*\"; echo 'test result: ok. 3 passed; 1 failed; 0 ignored' ;;\n  *) exit 1 ;;\nesac"
    )
}

/// Breaks: take a run that passed and whose report lies elsewhere for one of no test; read nextest's text, or a line that a test prints; count a skipped test; leave out the texts' own tests, which
/// run after it; or show a reader the machine's lines.
#[test]
fn nextest_s_report_and_the_tests_in_texts_are_summed() -> Outcome {
    let bench = Bench::open()?;
    bench.commit(&[(".config/nextest.toml", "")])?;
    let whole = ["cargo", "test", "--workspace"];
    let one = ["cargo", "test", "--test", "one"];
    let sent =
        |command: &[&str]| -> Outcome<_> { Ok(bench.job(&bench.run(command)?)?.command) };
    let of = |settings: &str| Programs::of(&[("cargo", &cargo(settings))]);
    let programs = of("tests=9 skipped=2 code=100")?;
    let (end, log) = programs.runs(&whole, sent(&whole)?)?;
    assert_eq!(end, ran(100, 11), "{log}");
    assert!(log.contains("Summary [   0.018s] 70 tests run"), "{log}");
    assert!(log.contains("; 11 tests ran, on Linux"), "{log}");
    assert!(!log.contains("report on"), "{log}");
    let (end, log) = programs.runs(&one, sent(&one)?)?;
    assert_eq!(end, ran(100, 7), "{log}");
    for (settings, end) in [
        ("tests=0 skipped=0 code=0", none()),
        ("tests= code=0", ended(0, Tested::Unknown)),
        ("tests= code=4", none()),
        ("tests= code=101", ended(101, Tested::Unknown)),
        ("tests=many skipped=0 code=0", ended(0, Tested::Unknown)),
    ] {
        let told = of(settings)?.runs(&one, sent(&one)?)?;
        assert_eq!(told.0, end, "{settings}: {}", told.1);
    }
    // Without nextest cargo runs them itself.
    let old = Programs::of(&[(
        "cargo",
        "[ \"$1\" = test ] || exit 1\necho 'test result: ok. 3 passed; 1 failed; 0 ignored'",
    )])?;
    assert_eq!(old.runs(&one, sent(&one)?)?.0, ran(0, 4));
    Ok(())
}

/// Breaks: count what was skipped; send a commit whose files do not compile to this machine; take a red run without a report
/// for the commit's fault; or leave out the report where the command names a reporter of its own.
#[test]
fn playwright_s_report_tells_its_tests() -> Outcome {
    let page = |stats: &str, code: u8| {
        format!(
            "case \"$*\" in *--reporter=list,json | *--reporter=dot,json | *'--reporter dot,json') ;; *) exit 9 ;; esac\n\
             echo '  208 passed (6.6m)'\n[ -z '{stats}' ] || echo '{{{stats}}}' > \"$PLAYWRIGHT_JSON_OUTPUT_NAME\"\nexit {code}"
        )
    };
    let test = ["npx", "playwright", "test"];
    let mixed = "\"stats\": {\"expected\": 4, \"unexpected\": 1, \"flaky\": 1, \"skipped\": 7}, \"errors\": []";
    let mixed = page(mixed, 1);
    let programs = Programs::of(&["npx", "pnpm", "yarn"].map(|name| (name, &*mixed)))?;
    for started in [
        "yarn playwright test",
        "yarn exec playwright test",
        "pnpm playwright test",
        "pnpm exec playwright test",
        "pnpm -C . playwright test",
        "pnpm -C . exec playwright test",
    ] {
        let words: Vec<&str> = started.split(' ').collect();
        let (end, log) = programs.tells(&words)?;
        assert_eq!(end, ran(1, 6), "{started}: {log}");
    }
    for own in [&[][..], &["--reporter=dot"], &["--reporter", "dot"]] {
        let (end, log) = programs.tells(&[&test[..], own].concat())?;
        assert_eq!(end, ran(1, 6), "{own:?}: {log}");
    }
    let zero =
        "\"stats\": {\"expected\": 0, \"unexpected\": 0, \"flaky\": 0, \"skipped\": 2}";
    let broken =
        format!("{zero}, \"errors\": [{{\"message\": \"it does not compile\"}}]");
    for (stats, code, end) in [
        (zero, 0, none()),
        (&broken, 1, ran(1, 0)),
        (
            "",
            1,
            here("the browser tests did not start on the other machine"),
        ),
        ("\"stats\": 7", 1, ended(1, Tested::Unknown)),
    ] {
        let programs = Programs::of(&[("npx", &page(stats, code))])?;
        assert_eq!(programs.tells(&test)?.0, end, "{stats}");
    }
    Ok(())
}

/// The lines are what forge 1.7.1 prints. Breaks: take a run of none for one that is not known; or a build that fails for
/// one of none.
#[test]
fn forge_s_text_tells_its_tests() -> Outcome {
    let sums = |passed: u8, failed: u8| {
        format!(
            "Suite result: ok. 1 passed; 1 failed; 1 skipped; finished in 8.31ms\n\n\
             Ran 3 test suites in 18.70ms (24.45ms CPU time): {passed} tests passed, {failed} failed, 2 skipped (5 total tests)"
        )
    };
    let skipped = sums(0, 0);
    for (said, code, end) in [
        (sums(2, 1).as_str(), 1, ran(1, 3)),
        (&skipped, 0, none()),
        (
            "No tests found in project! Forge looks for functions that start with `test`",
            0,
            none(),
        ),
        ("Error: Compiler run failed:", 1, ended(1, Tested::Unknown)),
    ] {
        let programs =
            Programs::of(&[("forge", &format!("echo '{said}'\nexit {code}"))])?;
        fs::create_dir(programs.folder().join("within"))?;
        let command = ["env", "-C", "within", "forge", "test"];
        assert_eq!(programs.tells(&command)?.0, end, "{said}");
    }
    let builds = Programs::of(&[("forge", "echo \"$1\"")])?;
    assert_eq!(
        builds.tells(&["forge", "build"])?.0,
        ended(0, Tested::Nothing)
    );
    Ok(())
}

/// Breaks: say that no test ran where a word of cargo or forge that is not known may have run some; or miss the tests of a
/// cargo that a toolchain is named for.
#[test]
fn a_command_that_is_not_known_leaves_its_tests_open() -> Outcome {
    let said = "echo 'test result: ok. 3 passed; 0 failed'";
    let programs = Programs::of(&[("cargo", said), ("forge", said)])?;
    for (command, tested) in [
        (&["cargo", "+nightly", "test"][..], Tested::Ran(3)),
        (&["cargo", "t"], Tested::Ran(3)),
        (&["cargo", "+nightly", "check"], Tested::Nothing),
        (&["cargo", "fmt", "--check"], Tested::Nothing),
        (&["cargo", "verify"], Tested::Unknown),
        (&["cargo", "+nightly", "nextest", "run"], Tested::Unknown),
        (&["forge", "coverage"], Tested::Unknown),
    ] {
        let (end, log) = programs.tells(command)?;
        assert_eq!(end, ended(0, tested), "{command:?}: {log}");
    }
    Ok(())
}

/// Break: begin the line of a program where the one before it did not end, and its tests are not read.
#[test]
fn a_program_is_told_behind_an_open_line() -> Outcome {
    let programs =
        Programs::of(&[("cargo", "echo 'test result: ok. 3 passed; 0 failed'")])?;
    let script =
        r#"printf open; bash -c "$CO_REPORT" report "$CO_MARK" cargo cargo test"#;
    let (end, log) = programs.tells(&["bash", "-c", script])?;
    assert_eq!(end, ran(0, 3), "{log}");
    assert!(!log.contains("report on"), "{log}");
    Ok(())
}

/// A program of the settings that ends with `code`. It writes `report`, as one of its kind did, where the word that begins with
/// `flag` says, and none where that is missing or stands behind `--`. What it prints tells another number.
fn reporting(flag: &str, report: &str, code: u8) -> Outcome<Programs> {
    let script = format!(
        "to=\nfor word in \"$@\"; do case $word in --) break ;; {flag}*) to=${{word#*=}} ;; esac; done\n\
         [ -z \"$to\" ] || cat \"${{0%/*}}/report\" > \"$to\"\necho \"words $*\"\necho '=== 91 fine, 0 poor ==='\nexit {code}"
    );
    let names = ["pytest", "python3", "npx", "pnpm", "vitest", "jest"];
    let programs = Programs::of(&names.map(|name| (name, script.as_str())))?;
    fs::write(programs.folder().join("report"), report)?;
    Ok(programs)
}

const PYTEST: &str = "--junitxml=";
const VITEST: &str = "--outputFile.json=";
const JEST: &str = "--outputFile=";

/// Breaks: count by the last line that the program prints; count a skipped test, or one that an output names; pass over one that is
/// expected to fail; count a report that
/// breaks off; know the program only as the first word; hand its flags on behind `--`; or run a file here that does not compile.
#[test]
fn a_program_of_the_settings_is_counted_by_its_report() -> Outcome {
    let of_jest = include_str!("reports/jest.json");
    let of_pytest = include_str!("reports/pytest.xml");
    let of_vitest = include_str!("reports/vitest.json");
    let printed = "<testsuites><testsuite><testcase name=\"a\"><system-out><![CDATA[<testcase name=\"b\"/>]]></system-out></testcase></testsuite></testsuites>";
    let (cut, _) = of_pytest
        .rsplit_once("</testsuites>")
        .expect("the last tag of the report");
    let broken = [
        include_str!("reports/pytest-broken.xml"),
        include_str!("reports/vitest-broken.json"),
        include_str!("reports/jest-broken.json"),
    ];
    let nothing = [
        include_str!("reports/pytest-none.xml"),
        include_str!("reports/vitest-none.json"),
        include_str!("reports/jest-none.json"),
    ];
    for (command, flag, report, code, end) in [
        ("pytest -q", PYTEST, of_pytest, 1, ran(1, 5)),
        ("python3 -m pytest", PYTEST, of_pytest, 1, ran(1, 5)),
        ("pytest -m slow", PYTEST, of_pytest, 1, ran(1, 5)),
        ("pytest -- test_oven.py", PYTEST, of_pytest, 1, ran(1, 5)),
        ("env -C . pytest", PYTEST, of_pytest, 1, ran(1, 5)),
        ("pytest", PYTEST, printed, 0, ran(0, 1)),
        ("pytest", PYTEST, broken[0], 2, ran(2, 1)),
        ("pytest", PYTEST, nothing[0], 5, none()),
        ("npx vitest run", VITEST, of_vitest, 1, ran(1, 3)),
        ("./vitest run", VITEST, broken[1], 1, ran(1, 0)),
        ("vitest run", VITEST, nothing[1], 1, none()),
        ("pnpm -C . exec jest", JEST, of_jest, 1, ran(1, 3)),
        ("pnpm jest", JEST, of_jest, 1, ran(1, 3)),
        ("jest", JEST, broken[2], 1, ran(1, 0)),
        ("jest", JEST, nothing[2], 1, none()),
        ("jest", JEST, "[]", 0, ended(0, Tested::Unknown)),
        ("pytest", PYTEST, "<html/>", 0, ended(0, Tested::Unknown)),
        ("pytest", PYTEST, "<testsuites/>", 5, none()),
        ("pytest", PYTEST, cut, 1, ended(1, Tested::Unknown)),
        ("pytest", "--else=", of_pytest, 0, ended(0, Tested::Unknown)),
    ] {
        let words: Vec<&str> = command.split(' ').collect();
        let (told, log) = reporting(flag, report, code)?.tells(&words)?;
        assert_eq!(told, end, "{command}, {flag}: {log}");
        assert!(!log.contains("report on"), "{log}");
    }
    Ok(())
}

/// Break: give a command that only names the program its flags, or say how many tests that ran.
#[test]
fn a_command_that_names_a_program_and_starts_another_stays_as_it_is() -> Outcome {
    let programs = reporting(PYTEST, include_str!("reports/pytest.xml"), 0)?;
    for command in [
        &["pnpm", "run", "jest"][..],
        &["pnpm", "-C", ".", "run", "jest"],
        &["python3", "install.py", "pytest"],
        &["python3", "--", "npx", "jest"],
        &["python3", "install.py", "playwright", "test"],
        &["bash", "-c", "\"$@\"", "tries", "python3", "-m", "pytest"],
    ] {
        let (end, log) = programs.tells(command)?;
        let open = Ended {
            code: 0,
            tested: None,
        };
        assert_eq!(end, Ok(open), "{log}");
        let own = match command {
            ["bash", ..] => "words -m pytest\n".to_owned(),
            _ => format!("words {}\n", command[1..].join(" ")),
        };
        assert!(log.contains(&own), "{log}");
    }
    Ok(())
}

/// Break: say of a script that no test ran, where it started a program that nobody told of here.
#[test]
fn a_script_whose_program_is_not_told_of_leaves_its_tests_open() -> Outcome {
    let programs = Programs::of(&[("pytest", "echo '3 passed in 0.01s'")])?;
    let (end, log) = programs.tells(&["bash", "-c", "pytest"])?;
    let open = Ended {
        code: 0,
        tested: None,
    };
    assert_eq!(end, Ok(open), "{log}");
    Ok(())
}

/// Breaks: tell of a missing package by a word that a build printed; send a broken manifest or a stale lock file to this
/// machine; ask where the build passed; or leave the lock file that cargo writes for the next command.
#[test]
fn what_a_build_lacks_is_asked_of_cargo() -> Outcome {
    let lacks = here("the other machine lacks a dependency of this commit");
    for (reads, resolves, builds, end, asks) in [
        (0, 0, 101, ended(101, Tested::Nothing), true),
        (101, 101, 101, ended(101, Tested::Nothing), false),
        (0, 101, 101, lacks, true),
        (0, 101, 0, ended(0, Tested::Nothing), false),
    ] {
        let cargo = format!(
            "case \"$*\" in\n  *' --manifest-path=one/Cargo.toml') ;;\n  check*) echo offline; exit {builds} ;;\n  *) exit 9 ;;\nesac\n\
             case \"$*\" in\n  locate-project*) echo \"$PWD/Cargo.toml\" ;;\n  *--no-deps*) exit {reads} ;;\n  \
             *'--filter-platform one-of-them'*) echo new > Cargo.lock; touch asked; exit {resolves} ;;\n  *) exit {builds} ;;\nesac"
        );
        let programs =
            Programs::of(&[("cargo", &cargo), ("rustc", "echo 'host: one-of-them'")])?;
        let lock = programs.folder().join("Cargo.lock");
        fs::write(&lock, "its own")?;
        let command = [
            "cargo",
            "check",
            "--locked",
            "--manifest-path",
            "one/Cargo.toml",
        ];
        let (told, log) = programs.tells(&command)?;
        let case = format!("{reads} {resolves} {builds}: {log}");
        assert_eq!(told, end, "{case}");
        assert_eq!(programs.folder().join("asked").exists(), asks, "{case}");
        assert_eq!(fs::read_to_string(&lock)?, "its own", "{case}");
    }
    Ok(())
}

/// Breaks: unpack a report without an end; let one that is not whole change how the run ended, or stand for none; or take a
/// line that a test prints for one of the machine.
#[test]
fn a_report_that_does_not_read_leaves_the_number_unknown() -> Outcome {
    let whole = packed(
        br#"{"stats": {"expected": 4, "unexpected": 0, "flaky": 0}, "errors": []}"#,
    )?;
    let cut = &whole[..whole.len() / 2 / 4 * 4];
    let mut vast = br#"{"stats": {"expected": 4, "unexpected": 0, "flaky": 0}}"#.to_vec();
    vast.resize(16_000_001, b' ');
    let vast = packed(&vast)?;
    let other = "report on 2222222222222222222222222222222222222222: starts cargo";
    let start = mark("starts playwright");
    let piece = |piece: &str| mark(&format!("report {piece}"));
    let (half, rest) = whole.split_at(20);
    let over = mark("ended 1");
    for (lines, tested) in [
        (
            vec![start.clone(), piece(half), piece(rest), over.clone()],
            Tested::Ran(4),
        ),
        (
            vec![start.clone(), piece(cut), over.clone()],
            Tested::Unknown,
        ),
        (
            vec![start.clone(), piece(&vast), over.clone()],
            Tested::Unknown,
        ),
        (
            vec![start.clone(), piece("too-large"), over],
            Tested::Unknown,
        ),
        (vec![start, piece(&whole)], Tested::Unknown),
        (vec![other.to_owned()], Tested::Nothing),
    ] {
        // The machine's own script is not there, so the command prints what that would.
        let text = lines.join("\n");
        let programs =
            Programs::of(&[("npx", &format!("cat <<'END'\n{text}\nEND\nexit 1"))])?;
        let sent = ["npx", "playwright"].map(str::to_owned).to_vec();
        let (end, log) = programs.runs(&["npx", "playwright", "test"], sent)?;
        assert_eq!(end, ended(1, tested), "{log}");
        assert_eq!(log.contains(other), lines == [other], "{log}");
    }
    let large = "head -c 16000001 /dev/zero > \"$PLAYWRIGHT_JSON_OUTPUT_NAME\"; exit 1";
    let programs = Programs::of(&[("npx", large)])?;
    let (end, log) = programs.tells(&["npx", "playwright", "test"])?;
    assert_eq!(end, ended(1, Tested::Unknown));
    assert!(log.len() < 1_000, "{log}");
    Ok(())
}

/// Breaks: hand each start the same file, so that the last package's report stands for all; or hand npm the words for a
/// report, which it keeps for itself.
#[test]
fn a_program_that_starts_in_each_package_or_by_npm_is_counted_by_its_text() -> Outcome {
    let packages =
        "for tests in 3 1; do echo \"      Tests  $tests passed ($tests)\"; done";
    for command in [
        "pnpm -r exec vitest run",
        "pnpm --filter=./packages/* exec vitest run",
        "pnpm --filter door exec vitest run",
        "pnpm recursive exec vitest run",
        "yarn workspaces foreach -A exec vitest run",
        "lerna exec vitest run",
        "npm exec vitest run",
    ] {
        let names = ["pnpm", "yarn", "lerna", "npm"];
        let programs = Programs::of(&names.map(|name| (name, packages)))?;
        let words: Vec<&str> = command.split(' ').collect();
        let (end, log) = programs.tells(&words)?;
        assert_eq!(end, ran(0, 4), "{command}: {log}");
        assert!(!log.contains("outputFile"), "{command}: {log}");
    }
    Ok(())
}

/// Breaks: run a program without a report by the script; or take what its text says for nothing.
#[test]
fn a_command_that_starts_its_tests_by_itself_is_read_by_its_text() -> Outcome {
    let own = ["pnpm", "test"].map(str::to_owned).to_vec();
    let runners = Runners::of(&Build::at(SAMPLE))?;
    assert_eq!(
        Report::of(&COMMIT.parse()?).command(own.clone(), &runners),
        own
    );
    for (said, tested) in [
        (
            "packages/popup test:       Tests  2 failed | 10 passed (12)",
            Some(Tested::Ran(12)),
        ),
        (
            "      Tests  1 failed (1)\n      Tests  4 passed (4)",
            Some(Tested::Ran(5)),
        ),
        ("test result: ok. 2 passed; 0 failed", Some(Tested::Ran(2))),
        (
            "\u{2139} tests 37\n\u{2139} suites 0",
            Some(Tested::Ran(37)),
        ),
        ("# tests 3\n# pass 1", Some(Tested::Ran(3))),
        ("it is done", None),
    ] {
        let programs = Programs::of(&[("pnpm", &format!("echo '{said}'\nexit 1"))])?;
        let (end, log) = programs.tells(&["pnpm", "test"])?;
        assert_eq!(end, Ok(Ended { code: 1, tested }), "{log}");
    }
    Ok(())
}

/// Breaks: ask for a report that the settings do not name; or let a row of the settings stand beside the one of its name.
#[test]
fn a_row_of_the_settings_takes_the_place_of_the_one_that_co_ships() -> Outcome {
    let words = ["pytest".to_owned()];
    let report = Report::of(&COMMIT.parse()?);
    let shipped = Runners::default();
    assert_eq!(report.command(words.to_vec(), &shipped), words);
    let folder = tempfile::tempdir()?;
    let row =
        "[[runner]]\nname = \"forge test\"\nsummary = '^baked'\nnumber = '(\\d+)'\n";
    fs::write(folder.path().join("tests.toml"), row)?;
    let own = Runners::of(&Build::at(folder.path()))?;
    let forge = "Ran 1 test suite in 1ms (1ms CPU time): 3 tests passed, 0 failed, 0 skipped (3 total tests)";
    assert_eq!((shipped.ran(forge), own.ran(forge)), (Some(3), None));
    assert_eq!(
        (own.ran("baked 2"), own.ran("3 passed in 0.01s")),
        (Some(2), Some(3))
    );
    Ok(())
}

/// Breaks: forget how co names a failed test once a row counts them its own way; or take a pattern that holds no name.
#[test]
fn a_row_of_the_settings_says_which_line_names_a_failed_test() -> Outcome {
    let folder = tempfile::tempdir()?;
    let read = |row: &str| -> Outcome<Result<Runners, String>> {
        fs::write(folder.path().join("tests.toml"), row)?;
        let read = Runners::of(&Build::at(folder.path()));
        Ok(read.map_err(|error| error.to_string()))
    };
    let counts = "[[runner]]\nname = \"go test\"\neach = '^baked'\n";
    let line = "--- FAIL: TestLamp (0.00s)";
    assert_eq!(read(counts)??.failed(line), Some("TestLamp"));
    let own = read(&format!("{counts}failed = '^burnt (\\w+)'\n"))??;
    assert_eq!(
        (own.failed(line), own.failed("burnt bread")),
        (None, Some("bread"))
    );
    let alone = read("[[runner]]\nname = \"go test\"\nfailed = '^burnt (\\w+)'\n")??;
    assert_eq!(
        (alone.ran("=== RUN   TestLamp"), alone.failed("burnt bread")),
        (Some(1), Some("bread"))
    );
    let nameless = read(&format!("{counts}failed = '^burnt'\n"))?;
    let why = nameless.err().ok_or("it is taken")?;
    assert!(
        why.contains("the `failed` of the runner \"go test\" has no group"),
        "{why}"
    );
    Ok(())
}
