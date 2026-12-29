//! A version built on this machine: which clippy its program is given, and what is refused before anything is built. The two
//! builds themselves are tested where their fence is.

use std::{
    error::Error,
    fs,
    sync::Mutex,
    time::Duration,
};

use co_callers::{
    Compiler,
    MakeError,
    Tested,
};
use co_cli::cmd::{
    daemon::compiler::Carried,
    update::{
        here::Here,
        stepsback::StepsBack,
    },
};
use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
    Sha,
    System,
};
use co_fixtures::github::Repo as _;
use co_sys::Behind;
use tempfile::TempDir;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

const SERVES: Compiler = Compiler::SERVES;

/// The commits of a main branch, whose compiler is another than ours, so that each build ends once its files lie there.
struct Main {
    history: TempDir,
}

impl Main {
    fn new() -> Outcome<Main> {
        let main = Main {
            history: tempfile::tempdir()?,
        };
        main.history.path().init("main");
        Ok(main)
    }

    /// A commit that writes `text` to `file` too.
    fn commit(&self, file: &str, text: &str) -> Outcome<Sha> {
        let at = self.history.path();
        let chosen = "[toolchain]\nchannel = \"1.0.0\"\n";
        for (file, text) in [("rust-toolchain.toml", chosen), (file, text)] {
            let file = at.join(file);
            fs::create_dir_all(file.parent().ok_or("no folder")?)?;
            fs::write(file, text)?;
        }
        Ok(at.commit_all(file).parse()?)
    }

    /// The build by `compiler` that `commit` and its tests begin with, by its folder, where the program that serves is of `serves` and
    /// carries `packed`.
    fn begins_with(
        &self,
        commit: &Sha,
        compiler: Compiler,
        serves: Option<&str>,
        packed: &'static [u8],
    ) -> Outcome<&'static str> {
        let folder = tempfile::tempdir()?;
        let folder = folder.path();
        let runner = System::default();
        let here = Here {
            history: self.history.path(),
            folder,
            compiler,
            toolchain: folder,
            carried: Carried {
                packed,
                ..Carried::OURS
            },
            serves,
            runner: StepsBack::of(&runner),
        };
        let refused = here.build(commit).map(drop);
        assert!(
            matches!(&refused, Err(MakeError::OtherCompiler { named }) if named == "1.0.0"),
            "{refused:?}"
        );
        let began = |name: &str| folder.join(name).exists();
        let keeps = began("program");
        // The tests of the commit read their code with the same clippy as its program carries.
        fs::remove_dir_all(folder.join(if keeps { "program" } else { "clippy" }))?;
        here.tests(commit, Tested::Fenced, folder)
            .map(drop)
            .expect_err("another compiler");
        assert_eq!((began("tests"), began("clippy")), (keeps, !keeps));
        Ok(match keeps {
            true => "program",
            false => "clippy",
        })
    }
}

#[test]
fn a_version_takes_the_clippy_that_serves_only_where_its_code_is_the_same() -> Outcome {
    let main = Main::new()?;
    let first = main.commit("clippy/src/main.rs", "fn main() {}\n")?;
    let short = &first.as_str()[..8];
    let serves = Some(short);
    let other = main.commit("crates/co-cli/src/main.rs", "fn main() {}\n")?;
    assert_eq!(
        main.begins_with(&other, SERVES, serves, b"packed")?,
        "program"
    );
    // The clippy that serves links the compiler that serves.
    let before = Compiler::V1_100_1;
    assert_eq!(
        main.begins_with(&other, before, serves, b"packed")?,
        "clippy"
    );
    // A program that carries none, and one of a commit that nobody knows.
    assert_eq!(main.begins_with(&other, SERVES, serves, b"")?, "clippy");
    assert_eq!(main.begins_with(&other, SERVES, None, b"packed")?, "clippy");
    let gone = Some("00000000");
    assert_eq!(main.begins_with(&other, SERVES, gone, b"packed")?, "clippy");
    for file in ["clippy/src/lints.rs", "crates/co-facts/src/lib.rs"] {
        let changed = main.commit(file, "// other\n")?;
        assert_eq!(
            main.begins_with(&changed, SERVES, serves, b"packed")?,
            "clippy",
            "{file}"
        );
    }
    Ok(())
}

/// The system, which notes the words of each program it starts.
#[derive(Default)]
struct Noted(Mutex<Vec<Vec<String>>>);

impl CommandRunner for Noted {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let mut noted = self.0.lock().expect("whole");
        noted.push(command.argv().to_vec());
        System::default().run(command)
    }
}

/// Break: start a program of the build beside those that somebody waits for.
#[test]
fn a_version_builds_behind_what_somebody_waits_for() -> Outcome {
    let main = Main::new()?;
    let commit = main.commit("crates/co-cli/src/main.rs", "fn main() {}\n")?;
    let folder = tempfile::tempdir()?;
    let noted = Noted::default();
    let here = Here {
        history: main.history.path(),
        folder: folder.path(),
        compiler: SERVES,
        toolchain: folder.path(),
        carried: Carried::OURS,
        serves: None,
        runner: StepsBack::of(&noted),
    };
    here.build(&commit).map(drop).expect_err("another compiler");
    let noted = noted.0.into_inner()?;
    let behind = |words: &Vec<String>| {
        let starts = Behind::Awaited.words().iter();
        words.iter().zip(starts).all(|(word, start)| word == start)
    };
    assert!(!noted.is_empty() && noted.iter().all(behind), "{noted:?}");
    Ok(())
}

/// Break: name what puts a program behind the others where the program itself fails.
#[test]
fn a_program_that_steps_back_fails_by_its_own_name() -> Outcome {
    let fails = ["sh", "-c", "exit 3"].map(str::to_owned);
    let runner = System::default();
    let done =
        StepsBack::of(&runner).run(&Command::new(fails, Duration::from_secs(60)))?;
    assert_eq!((done.program.as_str(), done.succeeded()), ("sh", false));
    Ok(())
}
