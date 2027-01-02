//! What becomes of the folders that tests made, once their process is gone.

use std::fs;

use co_core::{
    Clock as _,
    System,
    SystemClock,
    TestFolder,
};
use co_disk::{
    Answers,
    Disk,
    Finished,
    FinishedRules,
    Open,
    Round,
    RunLog,
    Users,
    UsersError,
    Work,
};
use co_fixtures::github::FakeGitHub;
use jiff::SignedDuration;

use crate::Home;

/// The process that made the folder of each test here.
const MAKER: u32 = 7;
/// The folder of a test.
const LEFT: &str = "tmp/coAbCdEf";

impl Home {
    /// A round by `[finished]` with `more`, beside the processes `open`, in which the folders of work stay. It deletes, unless
    /// all work is `stopped`.
    pub(crate) fn ended(
        &self,
        more: &str,
        open: Option<&[Open]>,
        stopped: bool,
    ) -> Round {
        let rules: FinishedRules = toml::from_str(&format!(
            "rests = \"1h\"\ntrial = \"72h\"\nrebuilt = [\"target\"]\n{more}"
        ))
        .expect("the settings");
        let disk = Disk {
            rules: &self.rules,
            home: self.folder.path(),
            runner: &System::default(),
            unpressed: None,
        };
        let finished = Finished {
            disk: &disk,
            rules: &rules,
            github: &FakeGitHub::default(),
            address: &format!("file://{}", self.path("github").display()),
            users: &|| match open {
                Some(open) => Ok(Users {
                    open: open.to_vec(),
                    ..Users::default()
                }),
                None => Err(UsersError::NoFiles),
            },
            closed: &|_| false,
            stopped: &|| stopped,
            work: &Work::default(),
            now: SystemClock.now() + SignedDuration::from_hours(48),
        };
        let log = RunLog::at(self.path("log"));
        finished
            .round(&Default::default(), &mut Answers::default(), Some(&log))
            .expect("a round")
    }

    /// The folder of a test, with a file deep in it.
    fn of_test() -> Home {
        let home = Home::new();
        home.write(&format!("{LEFT}/{}", TestFolder::MARK), "7\n");
        home.write(&format!("{LEFT}/home/co"), &"x".repeat(5000));
        home
    }

    /// The round over the folders of tests beside `open`.
    fn tests(&self, open: Option<&[Open]>) -> Round {
        self.ended("tests = \"tmp\"", open, false)
    }

    /// Something that the process `pid` has open at `path`.
    pub(crate) fn opened(&self, pid: u32, path: &str) -> Open {
        Open {
            pid,
            program: "engine".to_owned(),
            path: fs::canonicalize(self.path(path)).expect("it is there"),
        }
    }
}

/// Breaks: go by the folder's name, and another program's goes; or leave the folder of a test that was killed.
#[test]
fn the_folder_of_a_test_goes_once_its_process_is_gone() {
    let home = Home::of_test();
    home.write("tmp/coGhIjKl/notes", "another program's");
    home.write("tmp/plain", "a file");
    let round = home.tests(Some(&[]));
    let [ends] = round.ends.as_slice() else {
        panic!("{round:?}")
    };
    assert!(ends.name.ends_with(LEFT), "{ends:?}");
    assert_eq!(ends.why, "its test ended");
    assert!(ends.bytes.is_some_and(|bytes| bytes >= 5000), "{ends:?}");
    let left = fs::read_dir(home.path("tmp")).expect("the folder");
    assert_eq!(left.count(), 2, "nothing stands aside");
    assert!(home.path("tmp/coGhIjKl/notes").exists());
}

/// Breaks: ask of the maker alone, and what a test started loses its files; ask of open files alone, and a test that has
/// none open now does; or take an answer that did not come for "nobody".
#[test]
fn the_folder_of_a_test_stays_while_a_process_has_it() {
    let home = Home::of_test();
    let maker = home.opened(MAKER, "work/ada/engine");
    let child = home.opened(8, &format!("{LEFT}/home/co"));
    for (open, why) in [
        (Some(vec![maker]), None),
        (Some(vec![child]), Some("engine is using it (process 8)")),
        (
            None,
            Some("we can't tell who uses it: lsof named no open file"),
        ),
    ] {
        let round = home.tests(open.as_deref());
        assert_eq!(round.ends, []);
        let of_test = round.stays.iter().find(|stay| stay.name.ends_with(LEFT));
        assert_eq!(of_test.map(|stay| stay.why.as_str()), why);
        assert!(home.path(LEFT).join("home/co").exists());
    }
}

/// Breaks: delete under the owner's stop, or where the settings name no place.
#[test]
fn the_folders_of_tests_stay_without_the_setting_and_under_a_stop() {
    let home = Home::of_test();
    assert_eq!(home.ended("", Some(&[]), false).ends, []);
    assert_eq!(home.ended("tests = \"tmp\"", Some(&[]), true).ends, []);
    assert!(home.path(LEFT).exists());
}
