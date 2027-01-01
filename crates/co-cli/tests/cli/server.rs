//! `co` on a machine that has no company.

use std::{
    error::Error,
    fs,
    io::Write as _,
    process::{
        Command,
        Output,
        Stdio,
    },
};

use co_fixtures::Program as _;
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The home of a machine without a company.
trait Serves {
    /// What the program answers to `order`, where `systemd-run` is this script.
    fn answers(&self, systemd: &str, order: &str) -> Outcome<Output>;
}

impl Serves for TempDir {
    fn answers(&self, systemd: &str, order: &str) -> Outcome<Output> {
        let programs = self.path().join("bin");
        fs::create_dir_all(&programs)?;
        programs.join("systemd-run").script(systemd)?;
        let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["server", "run", "--memory", "40"])
            .env_clear()
            .env("HOME", self.path())
            .env("PATH", format!("{}:/usr/bin:/bin", programs.display()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // One that refuses at once reads no order.
        let _ = child
            .stdin
            .take()
            .ok_or("no input")?
            .write_all(order.as_bytes());
        Ok(child.wait_with_output()?)
    }
}

/// Breaks: read the order before the limit stands, run without one, or ask for the settings of a company.
#[test]
fn a_run_begins_within_a_memory_limit_of_its_own() -> Outcome {
    let home = tempfile::tempdir()?;
    let within = "#!/bin/bash\nwhile [[ $1 == -* ]]; do\n  [ \"$1\" != -p ] || { echo \"$2\" >> \"$HOME/limits\"; shift; }\n  \
                  shift\ndone\nexec \"$@\"\n";
    let done = home.answers(within, "cargo test\n")?;
    let said = String::from_utf8(done.stdout)?;
    assert!(
        said.starts_with("refused: the order does not read"),
        "{said}"
    );
    assert_eq!(done.status.code(), Some(2));
    let limits = "MemoryMax=40%\nMemorySwapMax=0\nOOMPolicy=continue\n";
    // Once for the trial, once for the run.
    assert_eq!(
        fs::read_to_string(home.path().join("limits"))?,
        limits.repeat(2)
    );
    let none = "#!/bin/bash\necho 'Failed to connect to bus' >&2\necho 'No medium found' >&2\nexit 1\n";
    let done = home.answers(none, "cargo test\n")?;
    let why = "refused: a run gets no memory limit of its own: Failed to connect to bus No medium found\n";
    assert_eq!(String::from_utf8(done.stdout)?, why);
    assert_eq!(done.status.code(), Some(2));
    Ok(())
}

/// Break: tell a sum that was written down at the build, which says nothing of the bytes in the program.
#[test]
fn the_program_names_the_clippy_that_it_carries() -> Outcome {
    let home = tempfile::tempdir()?;
    let done = Command::new(env!("CARGO_BIN_EXE_co"))
        .arg("carried-clippy")
        .env_clear()
        .env("HOME", home.path())
        .output()?;
    let sum = String::from_utf8(done.stdout)?;
    assert!(done.status.success() && sum.len() == 65, "{sum}");
    // A build of the tests carries none.
    let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n";
    assert_eq!(sum, empty);
    Ok(())
}

/// Breaks: ask for the settings of a company; read the list of one program as the other's; or say nothing of a test that is not
/// built there.
#[test]
fn a_machine_without_a_company_names_the_picked_tests_that_it_built() -> Outcome {
    let home = tempfile::tempdir()?;
    // The first three bytes of the SHA-256 of `it_stands`, then of `shims::a_link_stands`.
    let digests = "ndPMTEXL";
    let nextest = r#"{"test-count":3,"rust-suites":{
        "one":{"testcases":{"it_stands":{"ignored":false},"other":{"ignored":true}}},
        "two":{"testcases":{"shims::a_link_stands":{"ignored":false},"it_stands":{"ignored":false}}}}}"#;
    let cargo =
        "it_stands: test\nother: test\nquick: benchmark\n\n2 tests, 1 benchmark\n";
    let lacks = "1 of the 2 tests that this run keeps to are not built here by that name and do not run: code for another \
                 system, or a test that a macro names\n";
    for (lister, list, names, says, code) in [
        (
            "nextest",
            nextest,
            "it_stands\nshims::a_link_stands\n",
            "",
            0,
        ),
        ("cargo", cargo, "it_stands\n", lacks, 0),
        ("nextest", cargo, "", "co server: ", 1),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["server", "picked", digests, lister])
            .env_clear()
            .env("HOME", home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or("no input")?
            .write_all(list.as_bytes())?;
        let done = child.wait_with_output()?;
        assert_eq!(String::from_utf8(done.stdout)?, names, "{lister}");
        let said = String::from_utf8(done.stderr)?;
        assert!(
            said.starts_with(says) && said.is_empty() == says.is_empty(),
            "{said}"
        );
        assert_eq!(done.status.code(), Some(code), "{lister}");
    }
    Ok(())
}
