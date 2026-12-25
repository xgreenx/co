//! `co run` on the command line: what it refuses to start, who may take a run out or hold the queue, and the owner's
//! hold of all work, which holds the queue too, and of all work but some rows, which holds the runs of the others.

use std::fs::{self, File};
use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use co_core::company::OWNER;
use co_core::{At, Home};
use co_fixtures::Program as _;
use co_fixtures::github::Repo;
use co_fixtures::renamed::Renamed;
use co_fixtures::tasks::{TaskFolder, session};
use co_store::log::LogRow as _;
use co_store::roster::{Change, Except, FOLDER};
use co_store::store::{StoreError, Write};
use co_store::task::TaskFile;
use nix::sys::stat::Mode;
use nix::unistd::mkfifo;
use tempfile::TempDir;

/// The moment of each line of the staff log.
const AT: &str = "2026-12-17T10:00:00+00:00";

/// A company with a manager, a team lead and two developers, a clone, and a `cargo` that notes its words.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    program: PathBuf,
    /// The task the company works on.
    task: String,
}

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        let task = folder.create("Engine", &session("local_manager")).id;
        let case = Case {
            folder,
            home: tempfile::tempdir().expect("a home"),
            program: env!("CARGO_BIN_EXE_co").into(),
            task,
        };
        for (name, role) in [("lead", "team-lead"), ("ada", "developer"), ("grace", "developer")] {
            case.staff(Change::Hired {
                at: at(),
                session: format!("local_{name}"),
                name: name.to_owned(),
                role: role.to_owned(),
                harness: "claude".to_owned(),
            });
        }
        for folder in ["bin", "clone"] {
            fs::create_dir(case.path(folder)).expect("a folder");
        }
        case.path("clone").init("main");
        let cargo = format!("#!/bin/sh\necho \"cargo $*\" >> '{}'\n", case.path("journal").display());
        case.path("bin/cargo").script(&cargo).expect("a program");
        case
    }

    /// A company of its own whose settings give the clone's repository `setting`, the script of a lane.
    fn scripted(setting: &str) -> (Renamed, Case) {
        let company = Renamed::open().expect("a company");
        let lanes = company.at("build/lanes.toml");
        let settings = fs::read_to_string(&lanes).expect("the settings");
        let of = "[repo.\"ada/engine\"]\n";
        assert!(settings.contains(of), "{settings}");
        fs::write(&lanes, settings.replacen(of, &format!("{of}{setting}\n"), 1)).expect("the settings");
        company.at("").init("main");
        company
            .at("bin/co")
            .copy_of(Path::new(env!("CARGO_BIN_EXE_co")))
            .expect("the program");
        let case = Case {
            program: company.at("bin/co"),
            ..Case::new()
        };
        case.path("clone")
            .run(&["remote", "add", "origin", "https://github.com/ada/engine.git"]);
        (company, case)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    /// One more line of the staff log.
    fn staff(&self, change: Change) {
        let line = change.line().expect("a line");
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line]))
            .expect("a write");
    }

    /// The task's plan: ada works on `Brakes` and `Wheels`, grace on `Lights`.
    fn plans(&self) {
        let plan = "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n\
                    | Brakes: its part | ada (took; was free (developer)) |  | 1 |  | open |\n\
                    | Wheels: its part | ada |  | 1 |  | open |\n\
                    | Lights: its part | grace |  | 1 |  | open |\n";
        let store = self.folder.store();
        let write = |write: &mut Write<'_>| {
            write.replace(
                &self.task,
                TaskFile::Plan,
                |_| Ok::<_, StoreError>(plan.to_owned()),
                "plan",
            )
        };
        store.write(write).expect("a plan");
    }

    /// The owner stops all work but the rows `except` of the task.
    fn holds_but(&self, except: &[&str]) {
        self.holds_but_for(except.iter().map(|row| format!("{}/{row}", self.task)).collect());
    }

    /// The owner stops all work but `except`.
    fn holds_but_for(&self, except: Except) {
        self.staff(Change::Held {
            at: at(),
            entry: "0a1b2c3d-0000-4000-8000-000000000003".to_owned(),
            words: "stop all work but these".to_owned(),
            except,
        });
    }

    /// `co run <args>` by the member `name`, in the clone.
    fn run(&self, name: &str, args: &[&str]) -> Output {
        self.run_in(&self.path("clone"), name, args)
    }

    fn run_in(&self, folder: &Path, name: &str, args: &[&str]) -> Output {
        let path = std::env::var("PATH").expect("a PATH");
        Command::new(&self.program)
            .arg("run")
            .args(args)
            .current_dir(folder)
            .env_clear()
            .env("PATH", format!("{}:{path}", self.path("bin").display()))
            .env("HOME", self.home.path())
            .env("CO_STORE", self.folder.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{name}"))
            .output()
            .expect("co runs")
    }

    fn passes(&self, name: &str, args: &[&str]) -> String {
        let ran = self.run(name, args);
        assert!(
            ran.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
        String::from_utf8(ran.stdout).expect("text")
    }

    fn refused(&self, name: &str, args: &[&str]) -> String {
        let ran = self.run(name, args);
        assert!(!ran.status.success(), "{args:?} passed");
        String::from_utf8(ran.stderr).expect("text")
    }

    /// Waits until the process of run `id` is gone.
    fn ended(&self, id: u64) {
        let lock = Home::at(self.home.path()).work().join(format!("runs/{id}.lock"));
        // A run that waits anew has a new lock in the old one's place.
        loop {
            let held = File::open(&lock).expect("a lock");
            held.lock_shared().expect("it ends");
            let stands = fs::metadata(&lock).expect("the lock").ino();
            if held.metadata().expect("the lock").ino() == stands {
                return;
            }
        }
    }

    /// Commits the clone's files as ada/engine's, and has GitHub's check of that commit end with `conclusion`.
    fn checked(&self, conclusion: &str) {
        let clone = self.path("clone");
        fs::write(clone.join("engine.rs"), "fn main() {}\n").expect("a file");
        clone.run(&["remote", "add", "origin", "https://github.com/ada/engine.git"]);
        clone.commit_paths(&["engine.rs"], "engine");
        let commit = clone.head();
        let runs = format!(
            r#"{{"workflow_runs":[{{"id":7,"html_url":"https://github.com/ada/engine/actions/runs/7","path":".github/workflows/ci.yml","head_repository":{{"full_name":"ada/engine"}},"head_branch":"brakes","head_sha":"{commit}","event":"pull_request","status":"completed","conclusion":"{conclusion}","run_attempt":1,"run_started_at":"2026-12-17T10:00:00Z","updated_at":"2026-12-17T10:00:00Z"}}]}}"#
        );
        let jobs = format!(
            r#"{{"jobs":[{{"id":8,"name":"ci","status":"completed","conclusion":"{conclusion}","run_attempt":1,"runner_id":1}},{{"id":9,"name":"Lint","status":"completed","conclusion":"{conclusion}","run_attempt":1,"runner_id":1}}]}}"#
        );
        let script = [
            "#!/bin/sh".to_owned(),
            "case \"$*\" in".to_owned(),
            format!("*\"actions/runs?head_sha={commit}\"*) echo '{runs}' ;;"),
            format!("*\"actions/runs/7/jobs\"*) echo '{jobs}' ;;"),
            "*) echo \"no stand-in for gh $*\" >&2; exit 1 ;;".to_owned(),
            "esac\n".to_owned(),
        ]
        .join("\n");
        self.path("bin/gh").script(&script).expect("the stand-in gh");
    }

    fn journal(&self) -> String {
        fs::read_to_string(self.path("journal")).unwrap_or_default()
    }
}

fn at() -> At {
    AT.parse().expect("a moment")
}

#[test]
fn a_run_is_added_runs_by_itself_and_stays_listed_with_its_end() {
    let case = Case::new();
    case.passes("ada", &["add", "--", "cargo", "test", "-p", "engine", "a_name"]);
    case.ended(1);
    assert_eq!(case.journal(), "cargo test -p engine a_name\n");
    assert_eq!(case.passes("ada", &["list"]), "the queue is empty\n");
    let listed = case.passes("ada", &["list", "--all"]);
    assert!(listed.starts_with("1 passed"), "{listed}");
    assert!(
        listed.contains("short lane, ada, clone: cargo test -p engine a_name"),
        "{listed}"
    );
}

#[test]
fn a_program_the_settings_do_not_list_is_refused_and_not_queued() {
    let case = Case::new();
    for command in [["cargo", "publish"], ["forge", "script"]] {
        let said = case.refused("ada", &["add", "--", command[0], command[1]]);
        assert!(
            said.contains(&format!("does not start `{}`", command.join(" "))),
            "{said}"
        );
    }
    assert_eq!(case.passes("ada", &["list", "--all"]), "the queue is empty\n");
}

/// Breaks: queue the run for this machine; or leave the harness of the clone's owner out of account, or that of one who
/// left the staff.
#[test]
fn a_run_for_another_machine_alone_is_never_queued_for_this_one() {
    let case = Case::new();
    let test = ["--", "cargo", "test", "a_name"];
    let said = case.refused("ada", &[&["add", "--server", "an outsider's code"], &test[..]].concat());
    assert!(said.contains("(an outsider's code)"), "{said}");
    case.staff(Change::Hired {
        at: at(),
        session: "local_joan".to_owned(),
        name: "joan".to_owned(),
        role: "developer".to_owned(),
        harness: "codex".to_owned(),
    });
    let work = Home::at(case.home.path()).work();
    let gone = Change::Fired {
        at: at(),
        name: "joan".to_owned(),
    };
    for (folder, runs, left) in [
        ("joan/clone", false, None),
        ("joanna/clone", true, None),
        ("ada/clone", true, None),
        ("joan/other", false, Some(gone)),
    ] {
        if let Some(gone) = left {
            case.staff(gone);
        }
        let folder = work.join(folder);
        fs::create_dir_all(&folder).expect("a folder");
        folder.init("main");
        for mac in [&["--mac", "macos"][..], &[]] {
            let ran = case.run_in(&folder, "ada", &[&["add"], mac, &test[..]].concat());
            let said = String::from_utf8_lossy(&ran.stderr).into_owned();
            assert_eq!(ran.status.success(), runs, "{said}");
            assert!(runs || said.contains("joan's, who works in codex"), "{said}");
        }
    }
    case.ended(4);
    let listed = case.passes("ada", &["list", "--all"]);
    assert_eq!(listed.lines().count(), 4, "{listed}");
}

/// Breaks: say of a run that starts in its folder that it takes the files as they are now; or say so where the other
/// machine may send it back to one.
#[test]
fn a_run_says_whether_an_edit_of_its_folder_keeps_it_from_starting() {
    for (setting, scripts, says) in [
        (
            "run = \"script\"",
            true,
            ", on the files as they are now; keep the folder",
        ),
        (
            "away = \"script\"",
            true,
            ", in the folder itself: change no file there",
        ),
        ("", false, ", in the folder itself: change no file there"),
    ] {
        let (company, case) = Case::scripted(setting);
        if scripts {
            company.at("script").script("#!/bin/sh\n").expect("a script");
        }
        let said = case.passes("ada", &["add", "--", "cargo", "test", "a_name"]);
        assert!(said.contains(says), "{setting}: {said}");
        case.ended(1);
    }
}

/// Breaks: hear nothing of the queue's folder; leave out of the list what the run waits for; queue a run without
/// asking the other machine's script first; or say of one for that machine alone that it runs here.
#[test]
fn a_run_for_another_machine_alone_goes_there_once_another_run_did() {
    let (company, case) = Case::scripted("away = \"away\"");
    let [asked, answer] = ["asked", "answer"].map(|name| case.path(name));
    for pipe in [&asked, &answer] {
        mkfifo(pipe, Mode::S_IRWXU).expect("a pipe");
    }
    let (up, code) = (asked.display(), answer.display());
    let ask = "case \"$1 $*\" in --ask*unknown*) cat > \"$0.asked\"; echo 'git does not know x.rs'; exit 77 ;;\n\
               --ask*logs*) echo 'it reads our logs'; exit 75 ;;\n--ask*) exit 0 ;;\nesac";
    let script = format!("#!/bin/sh\n{ask}\necho up > '{up}'\nread code < '{code}'\nexit $code\n");
    company.at("away").script(&script).expect("a script");
    let test = ["--", "cargo", "test", "a_name"];
    case.passes("ada", &[&["add", "--server", "an outsider's code"], &test[..]].concat());
    case.passes("ada", &[&["add"], &test[..]].concat());

    fs::read(&asked).expect("the first is there");
    fs::write(&answer, "75\n").expect("closed");
    fs::read(&asked).expect("the second is there");
    let listed = case.passes("ada", &["list"]);
    let waits = "1 waiting 0 min, away lane, until the other machine answers another run or a new one is added";
    assert!(listed.contains(waits), "{listed}");
    fs::write(&answer, "0\n").expect("open");
    fs::read(&asked).expect("the first is there again");
    fs::write(&answer, "0\n").expect("open");
    case.ended(1);
    let listed = case.passes("ada", &["list", "--all"]);
    assert_eq!(listed.matches("passed").count(), 2, "{listed}");
    assert_eq!(case.journal(), "");

    let unknown = ["add", "--", "cargo", "test", "an_unknown_name"];
    let said = case.refused("ada", &unknown);
    assert!(said.contains("not queued: git does not know x.rs"), "{said}");
    assert!(!case.passes("ada", &["list", "--all"]).contains("unknown"), "queued");
    let asked_of = fs::read_to_string(company.at("away.asked")).expect("the run it was asked of");
    assert!(asked_of.contains(r#""repo":"ada/engine""#), "{asked_of}");
    let said = case.passes("ada", &["add", "--", "cargo", "test", "a_name_in_logs"]);
    assert!(
        said.contains("\nit runs on this machine: it reads our logs\nrun 3 waits"),
        "{said}"
    );
    fs::read(&asked).expect("the third is there");
    fs::write(&answer, "75\n").expect("it is sent back");
    case.ended(3);
    assert_eq!(case.journal(), "cargo test a_name_in_logs\n");

    let strange = [
        "add",
        "--server",
        "an outsider's code",
        "--",
        "cargo",
        "test",
        "a_name_in_logs",
    ];
    let said = case.passes("ada", &strange);
    let waits = "\nit waits for the other machine: it reads our logs\nrun 4 waits";
    assert!(said.contains(waits), "{said}");
    fs::read(&asked).expect("the fourth is there");
    fs::write(&answer, "0\n").expect("open");
    case.ended(4);
}

/// Break: say that the run waits before the line on GitHub, and who reads the last line alone takes it for refused.
#[test]
fn a_commit_that_passed_on_github_is_not_queued_unless_only_the_mac_answers() {
    let case = Case::new();
    case.checked("success");
    let said = case.passes("ada", &["add", "--", "cargo", "test"]);
    let link = "https://github.com/ada/engine/actions/runs/7";
    assert!(
        said.starts_with(&format!(
            "not queued: on GitHub, on Linux, with the commit merged into its base, every job passed: {link}\n"
        )),
        "{said}"
    );
    assert_eq!(case.passes("ada", &["list", "--all"]), "the queue is empty\n");
    case.passes("ada", &["add", "--mac", "macos", "--", "cargo", "test"]);
    case.ended(1);
    assert_eq!(case.journal(), "cargo test\n");
    // GitHub tested the commit, not what was changed since.
    fs::write(case.path("clone/engine.rs"), "fn main() { }\n").expect("a change");
    let named = ["add", "--", "cargo", "test", "-p", "engine", "a_name"];
    let said = case.passes("ada", &named);
    assert!(
        said.starts_with("GitHub has not tested these files, so this run does"),
        "{said}"
    );
    assert!(
        said.lines().last().is_some_and(|line| line.starts_with("run 2 waits")),
        "{said}"
    );
    case.ended(2);
    assert_eq!(case.journal(), "cargo test\ncargo test -p engine a_name\n");
}

/// Breaks: queue all tests of files that GitHub has not seen, and they take the machine from the tests that only it
/// runs; or take any words for a reason.
#[test]
fn a_whole_run_that_github_would_answer_waits_for_it() {
    let case = Case::new();
    case.checked("success");
    fs::write(case.path("clone/engine.rs"), "fn main() { }\n").expect("a change");
    for whole in [&["cargo", "test"][..], &["cargo", "test", "-p", "engine"]] {
        let said = case.refused("ada", &[&["add", "--"], whole].concat());
        assert!(said.contains("has not seen these files"), "{said}");
    }
    let said = case.refused("ada", &["add", "--mac", "CI is slow", "--", "cargo", "test"]);
    assert!(said.contains("the reasons: macos"), "{said}");
    assert_eq!(case.passes("ada", &["list", "--all"]), "the queue is empty\n");
    case.passes("ada", &["add", "--front", "pin", "--", "cargo", "test"]);
    case.ended(1);
}

/// Break: ask GitHub for a measurement too, and it ends without a number.
#[test]
fn a_run_that_goes_alone_never_takes_githubs_answer() {
    let case = Case::new();
    case.checked("success");
    let said = case.passes("ada", &["add", "--front", "measurement", "--", "cargo", "test"]);
    assert!(said.starts_with("run 1 waits"), "{said}");
    case.ended(1);
    assert_eq!(case.journal(), "cargo test\n");
}

#[test]
fn a_commit_whose_jobs_failed_runs_and_hears_which() {
    let case = Case::new();
    case.checked("failure");
    let said = case.passes("ada", &["add", "--", "cargo", "test"]);
    assert!(said.contains("GitHub's jobs failed: Lint: "), "{said}");
    case.ended(1);
    assert_eq!(case.journal(), "cargo test\n");
}

#[test]
fn a_member_takes_out_its_own_run_and_a_lead_or_the_manager_anybodys() {
    let case = Case::new();
    let hold = |front, span| ["hold", "--front", front, "--because", "quiet", "--for", span];
    case.refused("ada", &hold("measurement", "20m"));
    let longer = case.refused("lead", &hold("measurement", "21m"));
    assert!(longer.contains("lasts 20m at most"), "{longer}");
    let beside = case.refused("lead", &hold("pin", "20m"));
    assert!(beside.contains("does not go alone"), "{beside}");
    case.passes("lead", &["hold", "--front", "measurement", "--because", "quiet"]);
    case.passes("ada", &["add", "--", "cargo", "test"]);
    case.passes("ada", &["add", "--", "cargo", "check"]);
    let said = case.refused("grace", &["out", "2", "--because", "mine first"]);
    assert!(said.contains("run 2 is ada's"), "{said}");
    case.refused("ada", &["out", "1", "--because", "mine first"]);
    case.passes("ada", &["out", "2", "--because", "answered"]);
    case.passes("manager", &["out", "3", "--because", "answered"]);
    case.passes("lead", &["out", "1", "--because", "over"]);
    case.ended(2);
    case.ended(3);
    assert_eq!(case.passes("ada", &["list"]), "the queue is empty\n");
    let log = Home::at(case.home.path()).work().join("runs/2.log");
    let listed = case.passes("ada", &["list", "--all"]);
    assert!(
        listed.contains(&format!("cargo test; its output: {}\n", log.display())),
        "{listed}"
    );
    assert_eq!(case.journal(), "");
}

#[test]
fn the_owner_s_hold_set_after_a_run_was_added_holds_it_until_the_lift() {
    let case = Case::new();
    case.passes("lead", &["hold", "--front", "measurement", "--because", "quiet"]);
    // A pipe in place of its log: it ends with the run, so a run that the hold does not stop turns this red.
    let log = Home::at(case.home.path()).work().join("runs/2.log");
    mkfifo(&log, Mode::S_IRWXU).expect("a pipe");
    case.passes("ada", &["add", "--", "cargo", "test"]);
    let mut said = BufReader::new(File::open(log).expect("its log")).lines();
    case.staff(Change::Held {
        at: at(),
        entry: "0a1b2c3d-0000-4000-8000-000000000001".to_owned(),
        words: "stop all work".to_owned(),
        except: Default::default(),
    });
    case.passes("lead", &["out", "1", "--because", "over"]);
    let held = said.any(|line| {
        line.expect("a line")
            .contains("the run starts by itself after the lift")
    });
    assert!(held, "it ran");
    fs::write(case.path("journal"), "lifted\n").expect("a note");
    case.staff(Change::Lifted {
        at: at(),
        entry: "0a1b2c3d-0000-4000-8000-000000000002".to_owned(),
        words: "go on".to_owned(),
        stops: None,
    });
    said.for_each(drop);
    case.ended(2);
    assert_eq!(case.journal(), "lifted\ncargo test\n");
}

#[test]
fn a_run_of_a_stopped_row_is_refused_with_the_rows_that_go_on_and_the_command_that_runs() {
    let case = Case::new();
    case.plans();
    case.holds_but(&["Brakes"]);
    let task = case.task.as_str();
    for args in [
        &["add", "--task", task, "--", "cargo", "test"][..],
        &["add", "--", "cargo", "test"],
    ] {
        let refused = case.refused("grace", args);
        assert!(refused.contains(&format!("but for {task}/Brakes")), "{refused}");
        let again = format!("`co run add --task {task} --row Brakes -- cargo test`");
        assert!(refused.contains(&again), "{refused}");
    }
    let refused = case.refused(
        "ada",
        &["add", "--task", task, "--row", "Wheels", "--", "cargo", "test"],
    );
    assert!(refused.contains("not queued: held by"), "{refused}");
    assert_eq!(case.passes("ada", &["list", "--all"]), "the queue is empty\n");
}

/// Breaks: look for a row in the list to name the way out, and a task that goes on whole is offered to nobody; or hold a
/// run of its rows, which the list doesn't name.
#[test]
fn a_run_under_a_stop_that_leaves_a_task_out_is_offered_for_it_and_runs_in_it() {
    let case = Case::new();
    case.plans();
    case.holds_but_for(["T-9999".to_owned()].into());
    let refused = case.refused("grace", &["add", "--", "cargo", "test"]);
    assert!(
        refused.contains("`co run add --task T-9999 -- cargo test`"),
        "{refused}"
    );
    case.holds_but_for([case.task.clone()].into());
    case.passes("grace", &["add", "--task", &case.task, "--", "cargo", "test"]);
    case.ended(1);
    assert_eq!(case.journal(), "cargo test\n");
}

#[test]
fn a_run_of_a_member_with_a_row_that_goes_on_runs() {
    let case = Case::new();
    case.plans();
    case.holds_but(&["Brakes"]);
    let task = case.task.as_str();
    case.passes("ada", &["add", "--", "cargo", "test"]);
    case.ended(1);
    case.passes("ada", &["add", "--task", task, "--", "cargo", "check"]);
    case.ended(2);
    case.passes(
        "grace",
        &[
            "add", "--task", task, "--row", "Brakes", "--", "cargo", "test", "brakes",
        ],
    );
    case.ended(3);
    assert_eq!(case.journal(), "cargo test\ncargo check\ncargo test brakes\n");
}

#[test]
fn a_reviewer_s_run_goes_for_a_task_with_a_row_that_goes_on_and_no_other() {
    let case = Case::new();
    case.plans();
    case.holds_but(&["Brakes"]);
    case.passes("lead", &["add", "--task", &case.task, "--", "cargo", "test"]);
    case.ended(1);
    let other = case.folder.create("Gearbox", &session("local_manager")).id;
    let refused = case.refused("lead", &["add", "--task", &other, "--", "cargo", "test"]);
    assert!(refused.contains("not queued: held by"), "{refused}");
    assert!(
        refused.contains(&format!("--task {} --row Brakes", case.task)),
        "{refused}"
    );
    assert_eq!(case.journal(), "cargo test\n");
}

#[test]
fn a_row_that_the_task_s_plan_does_not_have_is_refused() {
    let case = Case::new();
    case.plans();
    let refused = case.refused(
        "ada",
        &["add", "--task", &case.task, "--row", "Doors", "--", "cargo", "test"],
    );
    assert!(
        refused.contains(&format!("{} has no row Doors", case.task)),
        "{refused}"
    );
}

#[test]
fn a_waiting_run_of_a_stopped_row_is_taken_out_at_its_turn() {
    let case = Case::new();
    case.plans();
    case.passes("lead", &["hold", "--front", "measurement", "--because", "quiet"]);
    case.passes("grace", &["add", "--", "cargo", "test"]);
    case.holds_but(&["Brakes"]);
    case.passes("lead", &["out", "1", "--because", "over"]);
    case.ended(2);
    let listed = case.passes("grace", &["list", "--all"]);
    assert!(
        listed.contains(&format!("taken out by {OWNER}'s stop: held by")),
        "{listed}"
    );
    assert_eq!(case.journal(), "");
}
