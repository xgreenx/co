//! `co run` on the command line: what it refuses to start, who may take a run out or hold the queue, and the owner's
//! hold of all work, which holds the queue too, and of all work but some rows, which holds the runs of the others.

use std::{
    error::Error,
    fs::{
        self,
        File,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
    },
    os::unix::fs::{
        MetadataExt as _,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Output,
    },
    time::Duration,
};

use co_callers::{
    Index,
    Shelf,
};
use co_cli::cmd::{
    hook::{
        lines::Lines,
        post::Conversation,
    },
    run::{
        names::NameSearch,
        order::OrderArgs,
        start::QUEUED,
    },
};
use co_command::names::Names;
use co_core::{
    At,
    Build,
    Env,
    Home,
    Pid,
    PrOutside,
    RoleKey,
    RunRef,
    Sha,
    company::OWNER,
    daemon::{
        Request,
        StoreId,
    },
};
use co_fixtures::{
    Program as _,
    github::Repo,
    renamed::{
        Renamed,
        TRUNK,
    },
    tasks::{
        TaskFolder,
        pull,
        session,
    },
};
use co_github::Seen;
use co_messages::{
    envelope::MessageId,
    msg::order::{
        OnRun,
        RunOrder,
        RunOrderRoute,
    },
};
use co_run::{
    Adder,
    End,
    Entry,
    Kept,
    KeptPrograms,
    ProgramFolders,
    Readers,
    Runs,
    Search as _,
    Tested,
};
use co_store::{
    log::LogRow as _,
    roster::{
        Began,
        Change,
        Except,
        FOLDER,
        Holds,
        StartedPrograms,
    },
    store::{
        StoreError,
        Write,
    },
    task::TaskFile,
};
use co_watch::pointed::{
    Before,
    PointAsk,
    Pointing,
};
use jiff::Timestamp;
use nix::{
    sys::stat::Mode,
    unistd::mkfifo,
};
use tempfile::TempDir;

use crate::{
    msg::Scripted,
    ran::short_home,
    stand_in::{
        Answer,
        StandIn,
    },
};

#[cfg(target_os = "macos")]
mod sandbox;

/// The moment of each line of the staff log.
const AT: &str = "2026-12-17T10:00:00+00:00";
/// More GB than any disk has free.
const FULL: u64 = 1_000_000_000;

/// A company with a manager, a team lead and two developers, a clone, and a `cargo` that notes its words.
pub(crate) struct Case {
    pub(crate) folder: TaskFolder,
    pub(crate) home: TempDir,
    program: PathBuf,
    /// The task the company works on.
    pub(crate) task: String,
}

/// What a stand-in for `gh` answers of a repository's open requests, by the first words of the question: there are none.
const NONE_OPEN: &str = r#"*"The open pull requests of a repository"*)
echo '{"data":{"repository":{"pullRequests":{"nodes":[]}}}}'; exit ;;"#;

/// The toolchain rustup names for each folder in these cases.
const STABLE: &str = "stable";

/// rustup's folder of toolchains, as the lock names it.
pub(crate) const TOOLCHAINS: &str = "~/.rustup/toolchains";

/// The toolchain that a repository's settings name for its format.
const FORMAT: &str = "nightly-2026-08-10";

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        let task = folder.create("Engine", &session("local_manager")).id;
        let case = Case {
            folder,
            home: short_home(),
            program: env!("CARGO_BIN_EXE_co").into(),
            task,
        };
        for (name, role) in [
            ("lead", "team-lead"),
            ("ada", "developer"),
            ("grace", "developer"),
        ] {
            case.staff(Change::Hired {
                at: at(),
                session: format!("local_{name}"),
                name: name.to_owned(),
                role: role.to_owned(),
                harness: "claude".to_owned(),
            });
        }
        for folder in ["bin", "builds", "clone"] {
            fs::create_dir(case.path(folder)).expect("a folder");
        }
        case.path("clone").init("main");
        let cargo = format!(
            "#!/bin/sh\necho \"cargo $*\" >> '{}'\n",
            case.path("journal").display()
        );
        case.path("bin/cargo").script(&cargo).expect("a program");
        case.path("bin/gh")
            .stand_in(&format!(
                "#!/bin/sh\ncase \"$*\" in\n{NONE_OPEN}\nesac\nexit 1\n"
            ))
            .expect("a program");
        case.toolchains();
        case
    }

    /// rustup's toolchains [`STABLE`] and [`FORMAT`], whose cargo writes into the journal, the second with its name as
    /// `+toolchain` would put it, and writes into `got` the first folder of its PATH and each variable of rustup, cargo and
    /// rustc that it got; a rustup that names `stable` for each folder, or the one `--toolchain` names; a forge that writes
    /// into the journal; and the daemon's copies of the three, laid as the daemon lays them.
    fn toolchains(&self) {
        let journal = self.path("journal");
        for (name, says) in [
            (STABLE, "cargo".to_owned()),
            (FORMAT, format!("cargo +{FORMAT}")),
        ] {
            let cargo = self.path(&format!(".rustup/toolchains/{name}/bin/cargo"));
            fs::create_dir_all(cargo.parent().expect("a folder")).expect("its folder");
            cargo
                .script(&format!(
                    "#!/bin/sh\necho \"{says} $*\" >> '{}'\n\
                     {{ echo \"${{PATH%%:*}}\"; env | grep -E '^(RUSTUP_|CARGO|RUSTC|RUSTFLAGS)' | sort; }} > '{}'\n",
                    journal.display(),
                    self.path("got").display()
                ))
                .expect("a cargo");
        }
        let rustup = self.path(".cargo/bin/rustup");
        fs::create_dir_all(rustup.parent().expect("a folder")).expect("its folder");
        rustup
            .script(&format!(
                "#!/bin/sh\n[ \"$2\" = --toolchain ] && t=$3 || t=${{RUSTUP_TOOLCHAIN:-{STABLE}}}\n\
                 echo \"$HOME/.rustup/toolchains/$t/bin/cargo\"\n"
            ))
            .expect("a rustup");
        let kept = self.kept();
        let forge = self.path(".foundry/bin/forge");
        fs::create_dir_all(forge.parent().expect("a folder")).expect("its folder");
        forge
            .script(&format!(
                "#!/bin/sh\necho \"forge $*\" >> '{}'\n",
                journal.display()
            ))
            .expect("a forge");
        for name in [STABLE, FORMAT] {
            kept.lay(&Kept::Cargo(name.parse().expect("a toolchain")))
                .expect("a copy");
        }
        kept.lay(&Kept::Forge).expect("a copy of forge");
    }

    /// The daemon's copies.
    pub(crate) fn kept(&self) -> KeptPrograms {
        let home = Home::at(self.home.path());
        let store = StoreId::of(self.folder.root()).expect("a store");
        KeptPrograms::of(&home, &home.state_dir(&store), ProgramFolders::default())
    }

    /// Has the cargo and the forge of the user's folders refuse to start, as the lock has them, and leaves no other on the
    /// PATH of `co run add <args>` by `name`, which it gives.
    fn closed(&self, name: &str, args: &[&str]) -> Command {
        fs::remove_file(self.path("bin/cargo")).ok();
        let refuses = "#!/bin/sh\necho 'Operation not permitted' >&2\nexit 1\n";
        self.path(".cargo/bin/cargo")
            .script(refuses)
            .expect("a cargo");
        let mut command = self.command(&self.path("clone"), name, &["add"]);
        let bin = self.path("bin");
        command
            .args(args)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        command
    }

    /// A company of its own whose settings give the clone's repository `setting`, the script of a lane.
    pub(crate) fn scripted(setting: &str) -> (Renamed, Case) {
        let company = Renamed::open().expect("a company");
        let lanes = company.at("build/lanes.toml");
        let settings = fs::read_to_string(&lanes).expect("the settings");
        let of = "[repo.\"ada/engine\"]\n";
        assert!(settings.contains(of), "{settings}");
        fs::write(
            &lanes,
            settings.replacen(of, &format!("{of}{setting}\n"), 1),
        )
        .expect("the settings");
        company.at("").init(TRUNK);
        company
            .at("bin/co")
            .copy_of(Path::new(env!("CARGO_BIN_EXE_co")))
            .expect("the program");
        let case = Case {
            program: company.at("bin/co"),
            ..Case::new()
        };
        case.path("clone").run(&[
            "remote",
            "add",
            "origin",
            "https://github.com/ada/engine.git",
        ]);
        (company, case)
    }

    /// A company with a folder for another machine, which is not there, and a clone of a project that its settings name
    /// nowhere.
    fn strange() -> (Renamed, Case) {
        let (company, case) = Case::scripted("");
        case.settings(
            &company,
            "[leaves]\nmachine = \"work/other\"\nunseen = []\nthreads = 4\n",
        );
        let loom = "https://github.com/grace/loom.git";
        case.path("clone")
            .run(&["remote", "set-url", "origin", loom]);
        (company, case)
    }

    /// A company whose runs of the clone's repository go over a copy. Its main lane has two places, and `cargo` is a
    /// shell with `script`.
    fn copied(script: &str) -> (Renamed, Case) {
        let (company, case) = Case::scripted("copy = true");
        let lanes = company.at("build/lanes.toml");
        let settings = fs::read_to_string(&lanes).expect("the settings");
        assert!(settings.contains("\nmain = 1\n"), "{settings}");
        let copies = "\n[copies]\njobs = 6\nenv = { ENGINE = \"on\" }\n\n[copies.cargo.profile.dev]\nincremental = false\n";
        let settings = settings.replacen("\nmain = 1\n", "\nmain = 2\n", 1) + copies;
        fs::write(&lanes, settings).expect("the settings");
        case.path("bin/cargo")
            .script(&format!("#!/bin/sh\nset -eu\n{script}\n"))
            .expect("a program");
        fs::write(case.path("clone/Cargo.toml"), "[workspace]\n").expect("the manifest");
        (company, case)
    }

    /// The case whose company has another machine for what runs on Linux, and a commit in its clone.
    fn with_a_commit() -> (Renamed, Case, String) {
        let (company, case) = Case::copied("");
        case.settings(
            &company,
            "[leaves]\nmachine = \"work/other\"\nunseen = []\nthreads = 4\n",
        );
        let commit = case.path("clone").commit_all("a change");
        let commit = commit.trim().to_owned();
        (company, case, commit)
    }

    /// The words that add a test of `commit` that macOS alone answers.
    fn of_commit(commit: &str) -> [&str; 9] {
        [
            "add", "--mac", "macos", "--commit", commit, "--", "cargo", "test", "a_name",
        ]
    }

    /// The case whose clone has a test that starts a sandbox, `a_door_stays_shut`.
    fn with_a_door() -> (Renamed, Case) {
        let (company, case) = Case::scripted("");
        let lanes = company.at("build/lanes.toml");
        let settings = fs::read_to_string(&lanes).expect("the settings");
        let of = "[repo.\"ada/engine\"]";
        let leaves = "[leaves]\nmachine = \"work/other\"\nunseen = []\nthreads = 4\n\n\
                      [leaves.hosted.\"ada/engine\"]\nstarts = [\"sandbox-exec\"]\n";
        fs::write(&lanes, settings.replacen(of, &format!("{leaves}\n{of}"), 1))
            .expect("the settings");
        let clone = case.path("clone");
        fs::create_dir(clone.join("tests")).expect("a folder");
        let test = "#[cfg(target_os = \"macos\")]\n#[test]\nfn a_door_stays_shut() {\n    starts(\"sandbox-exec\");\n}\n";
        fs::write(clone.join("tests/door.rs"), test).expect("a file");
        clone.commit_paths(&["tests/door.rs"], "a door");
        (company, case)
    }

    /// Adds `more` to the settings of the queue.
    pub(crate) fn settings(&self, company: &Renamed, more: &str) {
        let lanes = company.at("build/lanes.toml");
        let settings = fs::read_to_string(&lanes).expect("the settings");
        fs::write(&lanes, format!("{settings}\n{more}")).expect("the settings");
    }

    /// Has `clone` name `program` for the fetch of what it lacks; gives the file that stands once that started.
    fn names_a_fetcher(&self, clone: &Path) -> PathBuf {
        let started = self.path("started");
        let program = self.path("program");
        let script = format!("#!/bin/sh\necho up >> '{}'\nexec cat\n", started.display());
        program.script(&script).expect("a script");
        for (key, value) in [
            ("remote.near.promisor", "true"),
            ("remote.near.uploadpack", &program.display().to_string()),
            ("remote.near.url", &clone.display().to_string()),
        ] {
            clone.run(&["config", key, value]);
        }
        started
    }

    /// The folder of a lane's copy, `lane` with its place.
    fn copy(&self, lane: &str) -> PathBuf {
        Home::at(self.home.path()).work().join("copies").join(lane)
    }

    /// Has the company's lock, where it is `on`, close `kept` to its developers.
    pub(crate) fn locks(&self, company: &Renamed, on: bool, kept: &str) {
        let lock = format!(
            "[lock]\non = {on}\nwho = {{ all-but = [\"team-lead\"] }}\nplaces = []\nkept = [\"{kept}\"]\n"
        );
        fs::write(company.at("build/shell.toml"), lock).expect("the settings");
    }

    /// Adds a test by its name and waits for its end.
    fn tests(&self, id: u64) {
        let said = self.passes(
            "ada",
            &["add", "--", "cargo", "test", "-p", "engine", "a_name"],
        );
        assert!(said.contains("on the files as they are now"), "{said}");
        self.passed(id);
    }

    /// Waits for the end of run `id`, which passes: the queue says why another one did not.
    pub(crate) fn passed(&self, id: u64) {
        self.ended(id);
        let listed = self.passes("ada", &["list", "--all"]);
        let passed = listed.contains(&format!("{id} passed"));
        assert!(passed, "{listed}");
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    /// One more line of the staff log.
    fn staff(&self, change: Change) {
        let line = change.line().expect("a line");
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .expect("a write");
    }

    /// The chat of `member` runs a conversation that was given `actions`, the last of them after the others.
    fn given(&self, member: &str, actions: &[&str]) {
        let roster = self.folder.store().reading().roster().expect("the staff");
        let session = &roster.member(member).expect("a member").session;
        self.staff(Change::Began(Began {
            at: at(),
            session: session.clone(),
            conversation: "c-1".to_owned(),
            empty: true,
        }));
        for known in 1..=actions.len() {
            let known = &actions[..known];
            self.staff(Change::Holds(Holds {
                at: at(),
                session: session.clone(),
                conversation: "c-1".to_owned(),
                actions: known
                    .iter()
                    .map(|name| name.parse().expect("an action"))
                    .collect(),
                begun: known.len() == 1,
                given: Vec::new(),
            }));
        }
    }

    /// The task's plan: ada works on `Brakes` and `Wheels`, grace on `Lights`.
    fn plans(&self) {
        let plan = "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n\
                    | Brakes: its part | ada (took; was free (developer)) |  | 1 |  | open |\n\
                    | Wheels: its part | ada |  | 1 |  | open |\n\
                    | Lights: its part | grace |  | 1 |  | open |\n";
        self.planned(plan);
    }

    /// The task's plan is `plan`.
    pub(crate) fn planned(&self, plan: &str) {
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
    pub(crate) fn holds_but(&self, except: &[&str]) {
        self.holds_but_for(
            except
                .iter()
                .map(|row| format!("{}/{row}", self.task))
                .collect(),
        );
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

    pub(crate) fn run_in(&self, folder: &Path, name: &str, args: &[&str]) -> Output {
        self.command(folder, name, args).output().expect("co runs")
    }

    /// `co run` with `args`, typed in a terminal in the clone: no session's name is in its environment.
    fn typed(&self, args: &[&str]) -> Output {
        self.typing(args).output().expect("co runs")
    }

    fn typing(&self, args: &[&str]) -> Command {
        let mut command = self.command(&self.path("clone"), "", args);
        command.env_remove("CLAUDE_CODE_HOST_SESSION_ID");
        command
    }

    fn command(&self, folder: &Path, name: &str, args: &[&str]) -> Command {
        let mut command = self.co(folder, name);
        command.arg("run").args(args);
        command
    }

    /// `co` as the member `name` starts it in `folder`, with the stand-ins of `builds` and then the programs of `bin`
    /// before the machine's PATH.
    pub(crate) fn co(&self, folder: &Path, name: &str) -> Command {
        let path = std::env::var("PATH").expect("a PATH");
        let mut command = Command::new(&self.program);
        command
            .current_dir(folder)
            .env_clear()
            .env(
                "PATH",
                format!(
                    "{}:{}:{path}",
                    self.path("builds").display(),
                    self.path("bin").display()
                ),
            )
            .env("HOME", self.home.path())
            .env("CO_STORE", self.folder.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{name}"));
        command
    }

    pub(crate) fn passes(&self, name: &str, args: &[&str]) -> String {
        let ran = self.run(name, args);
        assert!(
            ran.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
        String::from_utf8(ran.stdout).expect("text")
    }

    pub(crate) fn refused(&self, name: &str, args: &[&str]) -> String {
        let ran = self.run(name, args);
        assert!(!ran.status.success(), "{args:?} passed");
        String::from_utf8(ran.stderr).expect("text")
    }

    /// Waits until the process of run `id` is gone.
    pub(crate) fn ended(&self, id: u64) {
        let lock = Home::at(self.home.path())
            .work()
            .join(format!("runs/{id}.lock"));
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

    /// Lays the index `text` of a commit of ada/engine where the queue reads it.
    pub(crate) fn keeps(&self, text: &str) {
        self.keeps_in(Shelf::clone, text);
    }

    /// The same on the shelf that `of` finds from the daemon's own.
    fn keeps_in(&self, of: impl FnOnce(&Shelf) -> Shelf, text: &str) {
        let store = StoreId::of(self.folder.root()).expect("a store");
        let state = Home::at(self.home.path()).state_dir(&store);
        let index = Index::read(text.as_bytes()).expect("an index");
        let repo = "ada/engine".parse().expect("a repository");
        let shelf = of(&Shelf::of(&state, &repo));
        shelf.keep(&index, None).expect("kept");
    }

    /// Commits the clone's files as ada/engine's, and has GitHub's check of that commit end with `conclusion`.
    fn checked(&self, conclusion: &str) {
        self.path("clone").run(&[
            "remote",
            "add",
            "origin",
            "https://github.com/ada/engine.git",
        ]);
        self.tested(conclusion, None);
    }

    /// The same in a clone that has its remote, with a job `Tests` that ends with `conclusion` too and writes `log`.
    fn tested(&self, conclusion: &str, log: Option<&str>) {
        let clone = self.path("clone");
        fs::write(clone.join("engine.rs"), "fn main() {}\n").expect("a file");
        clone.commit_paths(&["engine.rs"], "engine");
        let commit = clone.head();
        let runs = format!(
            r#"{{"workflow_runs":[{{"id":7,"html_url":"https://github.com/ada/engine/actions/runs/7","path":".github/workflows/ci.yml","head_repository":{{"full_name":"ada/engine"}},"head_branch":"brakes","head_sha":"{commit}","event":"pull_request","status":"completed","conclusion":"{conclusion}","run_attempt":1,"run_started_at":"2026-12-17T10:00:00Z","updated_at":"2026-12-17T10:00:00Z"}}]}}"#
        );
        let tests = match log {
            Some(_) => format!(
                r#",{{"id":10,"name":"Tests","status":"completed","conclusion":"{conclusion}","run_attempt":1,"runner_id":1}}"#
            ),
            None => String::new(),
        };
        let jobs = format!(
            r#"{{"jobs":[{{"id":8,"name":"ci","status":"completed","conclusion":"{conclusion}","run_attempt":1,"runner_id":1}},{{"id":9,"name":"Lint","status":"completed","conclusion":"{conclusion}","run_attempt":1,"runner_id":1}}{tests}]}}"#
        );
        let script = [
            "#!/bin/sh".to_owned(),
            "case \"$*\" in".to_owned(),
            format!("*\"actions/runs?head_sha={commit}\"*) echo '{runs}' ;;"),
            format!("*\"actions/runs/7/jobs\"*) echo '{jobs}' ;;"),
            format!(
                "*\"actions/jobs/10/logs\"*) printf '%s' '{}' ;;",
                log.unwrap_or_default()
            ),
            NONE_OPEN.to_owned(),
            "*) echo \"no stand-in for gh $*\" >&2; exit 1 ;;".to_owned(),
            "esac\n".to_owned(),
        ]
        .join("\n");
        self.path("bin/gh")
            .stand_in(&script)
            .expect("the stand-in gh");
    }

    pub(crate) fn journal(&self) -> String {
        fs::read_to_string(self.path("journal")).unwrap_or_default()
    }

    /// `co <program> --stand-in <args>` in the clone, as a stand-in of `bin/builds` calls it for ada.
    fn stand_in(&self, program: &str, args: &[&str]) -> Output {
        let mut command = self.co(&self.path("clone"), "ada");
        command
            .arg(program)
            .arg("--stand-in")
            .args(args)
            .output()
            .expect("co runs")
    }
}

fn at() -> At {
    AT.parse().expect("a moment")
}

#[test]
fn a_run_is_added_runs_by_itself_and_stays_listed_with_its_end() {
    let case = Case::new();
    case.passes(
        "ada",
        &["add", "--", "cargo", "test", "-p", "engine", "a_name"],
    );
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

/// Breaks: list a run that nobody named, or keep the order of the numbers; or pass one over that there is not.
#[test]
fn a_list_of_numbers_tells_of_these_runs_alone() {
    let case = Case::new();
    for (id, name) in (1..).zip(["one", "two", "three"]) {
        case.passes("ada", &["add", "--", "cargo", "test", "-p", "engine", name]);
        case.ended(id);
    }
    let listed = case.passes("ada", &["list", "3", "1"]);
    let lines: Vec<&str> = listed.lines().collect();
    assert!(
        lines.len() == 2
            && lines[0].starts_with("3 passed")
            && lines[1].starts_with("1 passed"),
        "{listed}"
    );
    let said = case.refused("ada", &["list", "1", "9"]);
    assert!(said.contains("the queue has no run 9"), "{said}");
}

/// Breaks: leave out what failed, or that a run goes on; or ask the queue's folder for more than the runs named; or name the
/// output of a run that has not ended, and its owner watches it.
#[test]
fn a_run_shows_its_end_with_each_place_that_failed() {
    let (_company, case) = Case::scripted("");
    case.path("bin/cargo")
        .script(
            "#!/bin/sh\necho 'test turns::first ... FAILED'\necho 'test turns::second ... ok'\n\
             echo 'test result: FAILED. 1 passed; 1 failed; 0 ignored'\nexit 101\n",
        )
        .expect("a cargo");
    let added = case.passes(
        "ada",
        &["add", "--", "cargo", "test", "-p", "engine", "turns"],
    );
    case.ended(1);
    let log = Home::at(case.home.path()).work().join("runs/1.log");
    assert!(
        added.contains("Its end comes to you as a message"),
        "{added}"
    );
    assert!(added.contains("`co run show 1` prints it too"), "{added}");
    assert!(!added.contains(&log.display().to_string()), "{added}");
    assert_eq!(
        case.passes("ada", &["show", "1"]),
        format!(
            "**Run 1 failed, exit code 101, 2 tests ran:** `cargo test -p engine turns`; its output: {}\n  - turns::first\n",
            log.display()
        )
    );
    let said = case.refused("ada", &["show", "9"]);
    assert!(said.contains("the queue has no run 9"), "{said}");
}

/// Breaks: promise a message to whoever is not on the staff, or keep it from a member; or turn such a caller away from
/// `co run show` while its run waits.
#[test]
fn a_caller_that_no_message_reaches_is_told_to_ask_for_the_end() {
    let case = Case::new();
    let hold = ["hold", "--front", "measurement", "--because", "quiet"];
    case.passes("lead", &hold);
    let add = ["add", "--", "cargo", "test", "-p", "engine", "a_name"];
    let strange = case.passes("nobody", &add);
    let own = case.passes("ada", &add);
    let shown = case.passes("nobody", &["show", "2"]);
    let both = case.passes("ada", &["show", "2", "3"]);
    case.passes("lead", &["out", "1", "--because", "over"]);
    case.ended(2);
    case.ended(3);
    let asks = "No message tells the end of run 2, whose owner is not on the staff: `co run show 2` prints it once the run \
                is over.\n";
    let hears = "A message tells the owner of a run its end";
    assert!(strange.ends_with(asks), "{strange}");
    assert!(!strange.contains("as a message"), "{strange}");
    assert!(own.contains("Its end comes to you as a message"), "{own}");
    assert!(shown.ends_with(asks) && !shown.contains(hears), "{shown}");
    assert!(both.contains(asks) && both.contains(hears), "{both}");
    let end = case.passes("nobody", &["show", "2"]);
    assert!(end.starts_with("**Run 2 passed"), "{end}");
}

/// Breaks: refuse to list or show an open run whose owner the staff does not tell, or say whom a message reaches.
#[test]
fn an_open_run_is_told_though_the_staff_does_not_read() {
    let case = Case::new();
    let hold = ["hold", "--front", "measurement", "--because", "quiet"];
    case.passes("lead", &hold);
    let add = ["add", "--", "cargo", "test", "-p", "engine", "a_name"];
    case.passes("ada", &add);
    let staff = case.folder.root().join("staff/events.jsonl");
    let held = fs::read(&staff).expect("the staff");
    fs::write(&staff, "{\n").expect("a staff that does not read");
    let told = ["list", "show"].map(|verb| case.passes("ada", &[verb, "2"]));
    fs::write(&staff, held).expect("the staff");
    case.passes("lead", &["out", "1", "--because", "over"]);
    case.ended(2);
    for told in told {
        assert!(told.contains("a_name"), "{told}");
        assert!(!told.contains("message tells"), "{told}");
    }
}

/// Breaks: list the end of a run alone; take a number that is not known for none; ask for one where no test program
/// started, or of a run that never began.
#[test]
fn a_listed_run_says_how_many_tests_ran() {
    let case = Case::new();
    let file = Home::at(case.home.path()).work().join("runs/1.json");
    case.passes(
        "ada",
        &["add", "--", "cargo", "test", "-p", "engine", "a_name"],
    );
    case.ended(1);
    let ended: Entry =
        serde_json::from_slice(&fs::read(&file).expect("its file")).expect("a run");
    let test = ended.what.command.clone();
    let check = ["cargo", "check"].map(str::to_owned).to_vec();
    let unkept = ", how many tests ran is not known here, its output may tell";
    let failed = || End::Failed(Some(1));
    for (command, end, tested, told) in [
        (&test, End::Passed, None, unkept),
        (&test, failed(), None, unkept),
        (&check, End::Passed, None, ""),
        (&test, End::Moved, None, ""),
        (&test, End::Passed, Some(Tested::Ran(0)), ", no test ran"),
        (&test, End::Passed, Some(Tested::Ran(1)), ", 1 test ran"),
        (&test, failed(), Some(Tested::Ran(52)), ", 52 tests ran"),
        (
            &test,
            End::Passed,
            Some(Tested::Unknown),
            ", how many tests ran is not known",
        ),
        (&test, End::Passed, Some(Tested::Nothing), ""),
    ] {
        let mut entry = ended.clone();
        entry.what.command.clone_from(command);
        let head = format!("1 {end} ");
        entry.end = Some(end);
        entry.tested = tested;
        fs::write(&file, serde_json::to_string(&entry).expect("a document"))
            .expect("its file");
        let listed = case.passes("ada", &["list", "1"]);
        let (minutes, _) = listed
            .strip_prefix(&head)
            .and_then(|rest| rest.split_once(", short lane, ada, clone"))
            .unwrap_or_else(|| panic!("{head:?}: {listed}"));
        let (_, tests) = minutes.split_once(" min").expect("its minutes");
        assert_eq!(tests, told, "{listed}");
    }
}

/// Break: count by cargo's, nextest's and Playwright's lines alone, and leave out the runners that the settings name.
#[test]
fn a_run_here_is_counted_by_the_runners_of_the_settings() {
    let (company, case) = Case::scripted("");
    case.path("bin/cargo")
        .script("#!/bin/sh\necho '2 baked, 1 burnt, 4 raw'\n")
        .expect("a cargo");
    let settings = "[[runner]]\nname = \"oven\"\nsummary = 'raw$'\nnumber = '(\\d+) (?:baked|burnt)'\n";
    fs::write(company.at("build/tests.toml"), settings).expect("the settings");
    case.passes(
        "ada",
        &["add", "--", "cargo", "test", "-p", "engine", "a_name"],
    );
    case.ended(1);
    let listed = case.passes("ada", &["list", "1"]);
    assert!(listed.contains(" min, 3 tests ran, "), "{listed}");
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
        assert!(said.contains("`programs` of `build/lanes.toml`"), "{said}");
    }
    assert_eq!(
        case.passes("ada", &["list", "--all"]),
        "the queue is empty\n"
    );
}

/// Breaks: queue the run for this machine; or leave the harness of the clone's owner out of account, or that of one who
/// left the staff.
#[test]
fn a_run_for_another_machine_alone_is_never_queued_for_this_one() {
    let case = Case::new();
    let test = ["--", "cargo", "test", "a_name"];
    let said = case.refused(
        "ada",
        &[&["add", "--server", "an outsider's code"], &test[..]].concat(),
    );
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
            assert!(
                runs || said.contains("joan's, who works in codex"),
                "{said}"
            );
        }
    }
    case.ended(4);
    let listed = case.passes("ada", &["list", "--all"]);
    assert_eq!(listed.lines().count(), 4, "{listed}");
}

/// A company whose own store no variable tells, so that its queue lies below the home that the user database records, and a
/// member whose program has another `HOME`.
struct OtherHome {
    company: Renamed,
    case: Case,
    /// The members' work folder, as the settings name it below the user's home.
    work: PathBuf,
    /// The member's `HOME`.
    own: PathBuf,
}

impl OtherHome {
    fn open() -> OtherHome {
        let (company, case) = Case::copied("echo \"$HOME\" >> \"$JOURNAL\"");
        let root = case.home.path().canonicalize().expect("the folder");
        let above = "../".repeat(OtherHome::users().path().components().count() - 1);
        let work = root.join("work");
        let below = work.strip_prefix("/").expect("a path").display();
        let file = company.at("bin/co.toml");
        let settings = fs::read_to_string(&file).expect("the settings");
        let named = settings.replacen(
            "work = \"company-work\"",
            &format!("work = \"{above}{below}\""),
            1,
        );
        assert_ne!(named, settings, "the sample names no work folder");
        fs::write(&file, named).expect("the settings");
        company.leaves_github().expect("a company on this computer");
        for (name, role, harness) in [
            ("manager", "manager", "claude"),
            ("joan", "developer", "codex"),
        ] {
            case.staff(Change::Hired {
                at: at(),
                session: format!("local_{name}"),
                name: name.to_owned(),
                role: role.to_owned(),
                harness: harness.to_owned(),
            });
        }
        symlink(case.folder.root(), company.at(".tasks")).expect("the store");
        // So deep that the way to the work folder leads elsewhere from here.
        let own = root.join("a/home/of/its/own/below/all/others");
        fs::create_dir_all(&own).expect("its home");
        OtherHome {
            company,
            case,
            work,
            own,
        }
    }

    fn users() -> Home {
        Home::of_user().expect("this user's home")
    }

    /// Adds a test of what `clone` holds now: whether it was queued, and what co said.
    fn adds(&self, clone: &Path) -> (bool, String) {
        let commit = clone.commit_all("a change");
        let mut command = self
            .case
            .command(clone, "", &Case::of_commit(commit.trim()));
        command
            .env_remove("CO_STORE")
            .env_remove("CLAUDE_CODE_HOST_SESSION_ID")
            .env("HOME", &self.own)
            .env("JOURNAL", self.case.path("journal"));
        let ran = command.output().expect("co runs");
        let said = String::from_utf8_lossy(&ran.stderr).into_owned();
        (ran.status.success(), said)
    }
}

/// Breaks: look below `HOME` for the queue; or hand that `HOME` on to what runs.
#[test]
fn a_member_with_a_home_of_its_own_adds_to_the_one_queue() {
    let other = OtherHome::open();
    let (is_queued, said) = other.adds(&other.case.path("clone"));
    assert!(is_queued, "{said}");

    let lock = other.work.join("runs/1.lock");
    let lock = File::open(lock).expect("its run is in the one queue");
    lock.lock_shared().expect("it ends");
    let queue = Runs::at(other.work.join("runs")).expect("the queue");
    let end = queue.one(1).expect("the run").entry.end;
    assert_eq!(end, Some(End::Passed));
    let users = OtherHome::users();
    assert_eq!(
        other.case.journal(),
        format!("{}\n", users.path().display())
    );
    let left = fs::read_dir(&other.own).expect("its home").count();
    assert_eq!(left, 0, "the queue wrote below the member's home");
}

/// Break: look below `HOME` for the members' work folders.
#[test]
fn code_of_another_vendor_s_member_stays_off_this_machine_whatever_home_is_set() {
    let other = OtherHome::open();
    let clone = other.work.join("joan/clone");
    fs::create_dir_all(&clone).expect("a folder");
    clone.init("main");
    let engine = "https://github.com/ada/engine.git";
    clone.run(&["remote", "add", "origin", engine]);
    fs::write(clone.join("Cargo.toml"), "[workspace]\n").expect("the manifest");
    let (is_queued, said) = other.adds(&clone);
    assert!(
        !is_queued && said.contains("joan's, who works in codex"),
        "{said}"
    );
}

/// The toolchain stands below the member's `HOME` alone, where no run looks for it. Break: look there, and one that stands in
/// the user's home is missed.
#[test]
fn a_toolchain_is_looked_for_in_the_user_s_home_whatever_home_is_set() {
    let other = OtherHome::open();
    let lock = format!(
        "[lock]\non = true\nwho = {{ all-but = [\"team-lead\"] }}\nplaces = []\nkept = [\"{TOOLCHAINS}\"]\n"
    );
    fs::write(other.company.at("build/shell.toml"), lock).expect("the settings");
    let channel = "0.0.1";
    let own = other.own.join(".rustup/toolchains").join(channel);
    fs::create_dir_all(own).expect("a toolchain of its own");
    let clone = other.case.path("clone");
    let names = format!("[toolchain]\nchannel = \"{channel}\"\n");
    fs::write(clone.join("rust-toolchain.toml"), names).expect("a toolchain file");
    let (is_queued, said) = other.adds(&clone);
    let missing = format!("the Rust toolchain {channel} is not on this machine");
    assert!(!is_queued && said.contains(&missing), "{said}");
}

/// Breaks: record no role; take one for whoever is no member; or take the reason that a clone of another harness brings for
/// the adder's own.
#[test]
fn a_run_records_its_adder_s_role_and_whether_they_send_it() {
    let (company, case) = Case::scripted("away = \"away\"");
    company.at("away").script("#!/bin/sh\n").expect("a script");
    case.staff(Change::Hired {
        at: at(),
        session: "local_joan".to_owned(),
        name: "joan".to_owned(),
        role: "developer".to_owned(),
        harness: "codex".to_owned(),
    });
    let joans = Home::at(case.home.path()).work().join("joan/clone");
    fs::create_dir_all(&joans).expect("a folder");
    joans.init("main");
    let engine = "https://github.com/ada/engine.git";
    joans.run(&["remote", "add", "origin", engine]);
    let clone = case.path("clone");
    let runs = Runs::home(&Home::at(case.home.path())).expect("the queue");
    let test = ["--", "cargo", "test", "a_name"];
    let sent = ["add", "--server", "nobody reads it"];
    for (id, folder, name, add, role, sends) in [
        (1, &clone, "lead", &sent[..1], Some("team-lead"), false),
        (2, &clone, "ada", &sent[..], Some("developer"), true),
        (3, &joans, "ada", &sent[..1], Some("developer"), false),
        (4, &clone, "nobody", &sent[..1], None, false),
    ] {
        let ran = case.run_in(folder, name, &[add, &test[..]].concat());
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{id}: {said}");
        case.ended(id);
        let what = runs.one(id).expect("the run").entry.what;
        let role = role.map(RoleKey::from);
        assert_eq!(what.adder, Adder { role }, "{id}");
        assert_eq!(what.server.is_some(), sends || id == 3, "{id}");
    }
}

/// Breaks: look for the chat by the name of who adds the run, and no run knows the review that it was started from; or know no
/// piece once the chat's conversation was given a second one.
#[test]
fn a_run_records_the_piece_that_its_adder_s_chat_works_on() {
    let (company, case) = Case::scripted("away = \"away\"");
    company.at("away").script("#!/bin/sh\n").expect("a script");
    let review = "developer/review/ada/engine#7";
    let work = &format!("developer/work/{}/Brakes", case.task);
    let runs = Runs::home(&Home::at(case.home.path())).expect("the queue");
    let adds = |id: u64| {
        case.passes("ada", &["add", "--", "cargo", "test", "a_name"]);
        case.ended(id);
        runs.one(id).expect("the run").entry.what.action
    };
    case.plans();
    case.given("ada", &[review]);
    assert_eq!(adds(1).as_deref(), Some(review));
    case.given("ada", &[review, work]);
    assert_eq!(adds(2).as_ref(), Some(work));
}

/// Breaks: say of a run that starts in its folder that it takes the files as they are now; or say so where the other
/// machine may send it back to one; or name the order of the other machine for a run here, or for none.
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
            company
                .at("script")
                .script("#!/bin/sh\n")
                .expect("a script");
        }
        let said = case.passes("ada", &["add", "--", "cargo", "test", "a_name"]);
        assert!(said.contains(says), "{setting}: {said}");
        assert!(!said.contains("short runs go first"), "{setting}: {said}");
        case.ended(1);
        let named = ["add", "--", "cargo", "test", "-p", "engine", "a_name"];
        let said = case.passes("ada", &named);
        let goes_first = said.contains(
            "waits in the away lane, where short runs go first, three for each",
        );
        assert_eq!(goes_first, setting.starts_with("away"), "{setting}: {said}");
        case.ended(2);
    }
}

/// Breaks: hear nothing of the queue's folder; leave out of the list what the run waits for; queue a run that its adder has
/// to mend; or say of one for that machine alone that it runs here.
#[test]
fn a_run_for_another_machine_alone_goes_there_once_another_run_did() {
    let (company, case) = Case::scripted("away = \"away\"");
    let [asked, answer] = ["asked", "answer"].map(|name| case.path(name));
    for pipe in [&asked, &answer] {
        mkfifo(pipe, Mode::S_IRWXU).expect("a pipe");
    }
    let (up, code) = (asked.display(), answer.display());
    let script =
        format!("#!/bin/sh\necho up > '{up}'\nread code < '{code}'\nexit $code\n");
    company.at("away").script(&script).expect("a script");
    let test = ["--", "cargo", "test", "a_name"];
    case.passes(
        "ada",
        &[&["add", "--server", "an outsider's code"], &test[..]].concat(),
    );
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

    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let leaves = "[leaves]\nunseen = []\nthreads = 4\n\n[repo.\"ada/engine\"]";
    fs::write(
        &lanes,
        settings.replacen("[repo.\"ada/engine\"]", leaves, 1),
    )
    .expect("the settings");
    let here = ["add", "--", "cargo", "test", "/opt/name"];
    let said = case.passes("ada", &here);
    let why = "\nit runs on this machine: \"/opt/name\" is a place on this machine\nrun 3 waits";
    assert!(said.contains(why), "{said}");
    fs::read(&asked).expect("the third is there");
    fs::write(&answer, "75\n").expect("it is sent back");
    case.ended(3);
    assert_eq!(case.journal(), "cargo test /opt/name\n");
    let strange = [
        "add",
        "--server",
        "an outsider's code",
        "--",
        "cargo",
        "test",
        "/opt/name",
    ];
    let said = case.refused("ada", &strange);
    assert!(
        said.contains("it runs on another machine alone (an outsider's code)"),
        "{said}"
    );

    let kept = leaves.replacen("[leaves]\n", "[leaves]\nhere = [\"ada/engine\"]\n", 1);
    fs::write(&lanes, settings.replacen("[repo.\"ada/engine\"]", &kept, 1))
        .expect("the settings");
    let there = [
        "add",
        "--server",
        "an outsider's code",
        "--",
        "cargo",
        "test",
        "a_name",
    ];
    let said = case.refused("ada", &there);
    assert!(said.contains("keeps ada/engine on this one"), "{said}");
}

/// A test that starts a sandbox runs in no member's session. Breaks: queue it all the same; ask for files that no commit
/// holds; leave the row or a word of the command out of the ask; or have it ask for what may never run on this machine.
#[test]
fn a_test_that_starts_a_sandbox_is_asked_of_the_manager() {
    let (_company, case) = Case::with_a_door();
    let clone = case.path("clone");
    let commit = clone.head();

    let words = [
        "add",
        "--task",
        "T-0001",
        "--",
        "cargo",
        "test",
        "stays_shut",
        "--",
        "$name",
    ];
    let said = case.refused("ada", &words);
    let place = clone.canonicalize().expect("the clone");
    let run = format!(
        "- Outside any sandbox, since a run starts in the sandbox of whoever adds it: cd {} && co run add --task T-0001 --commit {} --mac macos -- cargo test stays_shut -- '$name'\n",
        place.display(),
        commit.trim()
    );
    for part in [
        "co msg send manager --ask --body-file - <<'ASK'\n",
        commit.trim(),
        &run,
    ] {
        assert!(said.contains(part), "{part} in {said}");
    }

    let never = [
        "add",
        "--server",
        "an outsider's code",
        "--",
        "cargo",
        "test",
        "stays_shut",
    ];
    let said = case.refused("ada", &never);
    assert!(
        said.contains("it may never run on this machine (an outsider's code)"),
        "{said}"
    );
    assert!(!said.contains("co msg send"), "{said}");

    let door = clone.join("tests/door.rs");
    let test = fs::read_to_string(&door).expect("the test");
    fs::write(&door, format!("{test}\n")).expect("a file");
    let said = case.refused("ada", &words);
    assert!(said.contains("commit your files first"), "{said}");
    assert!(!said.contains("co msg send"), "{said}");
    assert_eq!(
        case.passes("ada", &["list"]).matches("cargo test").count(),
        0
    );
}

/// Breaks: queue it for a member; leave out the message for the manager; or refuse it where no other machine takes the rest.
#[test]
fn a_test_for_macos_alone_is_asked_of_the_manager_where_a_server_takes_the_rest() {
    let test = ["add", "--mac", "macos", "--", "cargo", "test", "opens"];
    let (_company, case) = Case::with_a_door();
    let said = case.refused("ada", &test);
    assert!(
        said.contains("what cannot run on Linux is the chef's"),
        "{said}"
    );
    assert!(said.contains("co msg send manager --ask"), "{said}");
    let (_company, case) = Case::copied("");
    case.passes("ada", &test);
    case.ended(1);
}

/// Whoever read a commit starts it and nothing else. Breaks: run the files that lie in the clone; start a program that the
/// clone's own settings or attributes name; run what the clone puts in the commit's place; take another commit for one that the clone lacks; or start in the clone's
/// folder, also where no line of the settings has the repository's runs go over a copy.
#[test]
fn a_run_of_a_commit_takes_nothing_from_the_folder_it_is_added_in() {
    let (company, case) = Case::copied("cat read.rs >> \"$HOME/journal\"");
    let clone = case.path("clone");
    fs::write(clone.join("read.rs"), "as it was read\n").expect("a file");
    let commit = clone.commit_all("a change");
    let commit = commit.trim();

    fs::write(clone.join("read.rs"), "as it is now\n").expect("a file");
    fs::write(clone.join("more.rs"), "as it is now\n").expect("a file");
    let other = clone.commit_all("another change");
    clone.run(&["replace", commit, other.trim()]);
    let started = case.names_a_fetcher(&clone);
    let program = case.path("program").display().to_string();
    for (key, value) in [
        ("core.fsmonitor", program.as_str()),
        ("filter.odd.clean", &program),
        ("filter.odd.smudge", &program),
        ("diff.external", &program),
    ] {
        clone.run(&["config", key, value]);
    }
    fs::write(clone.join(".git/info/attributes"), "* filter=odd\n").expect("a file");

    let test = [
        "--mac", "macos", "--", "cargo", "test", "-p", "engine", "a_name",
    ];
    let said = case.passes("ada", &[&["add", "--commit", commit], &test[..]].concat());
    assert!(
        said.contains(&format!("on the files of the commit {commit}")),
        "{said}"
    );
    case.ended(1);
    assert_eq!(case.journal(), "as it was read\n");
    assert!(!started.exists(), "a program of the clone's settings ran");

    let lacks = "a".repeat(40);
    let said = case.refused("ada", &[&["add", "--commit", &lacks], &test[..]].concat());
    assert!(said.contains(&format!("holds no commit {lacks}")), "{said}");
    assert!(!started.exists(), "a program of the clone's settings ran");

    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let settings = settings.replace("copy = true", "");
    fs::write(&lanes, settings).expect("the settings");
    case.passes("ada", &[&["add", "--commit", commit], &test[..]].concat());
    case.ended(2);
    assert_eq!(case.journal(), "as it was read\n".repeat(2));
    assert!(!started.exists(), "a program of the clone's settings ran");
}

/// Breaks: start the command before its packages are there; take those that lie in the clone; let a package run a script of its
/// own; read the settings in the home of whoever adds the run; make what the command does not need, or has no files here; go on
/// where a step failed; or make anything for a repository whose runs all go over a copy, or for the folder's own files.
#[test]
fn a_run_of_a_commit_makes_what_the_repository_needs() {
    let script = "echo \"$(cat ../made 2>/dev/null || echo nothing) $(ls ../node_modules 2>/dev/null || true)\" >> \"$JOURNAL\"";
    let (company, case) = Case::copied(script);
    let rows = "[[repository.\"ada/engine\".made]]\nfrom = [\"package.json\", \"lock\"]\n\
                run = 'echo \"$npm_config_ignore_scripts $pnpm_config_ignore_scripts ${HOME##*/} $(ls -A \"$HOME\" | wc -l | tr -d \" \")\" > made'\n\
                [[repository.\"ada/engine\".made]]\nfrom = [\"none\"]\nrun = \"echo absent >> made\"\n\
                [[repository.\"ada/engine\".made]]\nfrom = [\"lock\"]\nrun = \"echo other >> made\"\nwhen = \"^npx \"\n\
                [[repository.\"ada/engine\".made]]\nfrom = [\"lock\"]\nrun = \"[ ! -e fails ]; true\"\n";
    fs::write(company.at("build/server.toml"), rows).expect("the rows");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let journal = case.path("journal").display().to_string();
    let named = format!("env = {{ JOURNAL = {journal:?}, ENGINE");
    let copied = settings.replacen("env = { ENGINE", &named, 1);
    assert_ne!(copied, settings);
    let alone = copied.replace("copy = true", "");
    fs::write(&lanes, &alone).expect("the settings");

    let clone = case.path("clone");
    fs::create_dir(clone.join("page")).expect("a folder");
    for (file, text) in [
        (".gitignore", "node_modules\n"),
        ("lock", ""),
        ("page/Cargo.toml", "[workspace]\n"),
    ] {
        fs::write(clone.join(file), text).expect("a file");
    }
    let commit = clone.commit_all("a page");
    fs::create_dir(clone.join("node_modules")).expect("a folder");
    fs::write(clone.join("node_modules/theirs"), "").expect("a file");
    fs::write(case.path(".npmrc"), "script-shell=theirs\n").expect("a file");

    let test = ["--mac", "macos", "--", "cargo", "test", "a_name"];
    let of_commit = [&["add", "--commit", commit.trim()], &test[..]].concat();
    let page = clone.join("page");
    let adds = |words: &[&str]| {
        let ran = case.run_in(&page, "ada", words);
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{said}");
    };
    adds(&of_commit);
    case.passed(1);
    assert_eq!(case.journal(), "true true home 0 \n");

    fs::write(&lanes, &copied).expect("the settings");
    adds(&of_commit);
    case.passed(2);
    adds(&[&["add"], &test[..]].concat());
    case.passed(3);
    assert_eq!(case.journal(), "true true home 0 \nnothing \nnothing \n");

    fs::write(&lanes, &alone).expect("the settings");
    let fails = rows.replace("[ ! -e fails ]; true", "false; true");
    fs::write(company.at("build/server.toml"), fails).expect("the rows");
    adds(&of_commit);
    case.ended(4);
    let listed = case.passes("ada", &["list", "--all"]);
    assert!(listed.contains("failed"), "{listed}");
    assert_eq!(case.journal().lines().count(), 3, "the command started");
}

/// Breaks: start a commit without the files of its submodules; name a command that is refused, to whoever adds the run or to a
/// member who asks the manager for it; or start the run of a clone without a repository in its folder.
#[test]
fn a_commit_that_no_copy_can_hold_is_told_what_to_do_instead() {
    let (_company, case) = Case::with_a_door();
    let clone = case.path("clone");
    fs::write(clone.join("Cargo.toml"), "[workspace]\n").expect("the manifest");
    let head = clone.commit_all("a manifest");
    let link = format!("160000,{},lib/part", head.trim());
    clone.run(&["update-index", "--add", "--cacheinfo", &link]);
    clone.run(&["commit", "-q", "-m", "a part"]);
    fs::create_dir_all(clone.join("lib/part")).expect("a folder");
    let commit = clone.head();
    let test = ["--mac", "macos", "--", "cargo", "test", "opens"];
    let of_commit = [&["add", "--commit", commit.trim()], &test[..]].concat();
    for words in [&of_commit[..], &[&["add"], &test[..]].concat()] {
        let said = case.refused("ada", words);
        assert!(
            said.contains("holds no submodule, and this one has lib/part"),
            "{said}"
        );
        assert!(!said.contains("co run add"), "{said}");
    }

    clone.run(&["remote", "remove", "origin"]);
    let said = case.refused("ada", &of_commit);
    assert!(said.contains("git remote add origin"), "{said}");
    assert_eq!(
        case.passes("ada", &["list", "--all"]),
        "the queue is empty\n"
    );
}

/// Breaks: refuse the test of a commit that somebody types in a terminal; add it for anybody but the manager; run the files
/// that lie in the clone; or take there a run of the folder, or one for another reason or for none.
#[test]
fn a_commits_test_for_macos_is_the_managers_in_a_terminal() {
    let (company, case) = Case::copied("cat read.rs >> \"$HOME/journal\"");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let reasons = "reasons = [\"macos\"";
    assert!(settings.contains(reasons), "{settings}");
    let settings = settings.replacen(reasons, "reasons = [\"store\", \"macos\"", 1);
    fs::write(&lanes, settings).expect("the settings");
    let clone = case.path("clone");
    fs::write(clone.join("read.rs"), "as it was read\n").expect("a file");
    let commit = clone.commit_all("a change");
    let commit = commit.trim();
    fs::write(clone.join("read.rs"), "as it is now\n").expect("a file");

    let test = ["--", "cargo", "test", "-p", "engine", "a_name"];
    for words in [
        &["--mac", "macos"][..],
        &["--mac", "store", "--commit", commit],
        &[],
    ] {
        let ran = case.typed(&[&["add"], words, &test[..]].concat());
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(!ran.status.success(), "{words:?} passed");
        assert!(
            said.contains("run inside a Claude Code session"),
            "{words:?}: {said}"
        );
    }
    let words = ["add", "--mac", "macos", "--commit", commit];
    let ran = case.typed(&[&words[..], &test[..]].concat());
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{said}");
    case.ended(1);
    assert_eq!(case.journal(), "as it was read\n");
    let listed = case.passes("ada", &["list", "--all"]);
    assert!(listed.contains("manager"), "{listed}");
}

/// Breaks: take the test of a commit from a member's session; refuse it to the manager's; or take a program that runs as the
/// manager of a store that `CO_STORE` names for the company's.
#[test]
fn a_commits_test_for_macos_is_taken_from_the_managers_session_alone() {
    let (_company, case, commit) = Case::with_a_commit();
    let words = Case::of_commit(&commit);
    let said = case.refused("ada", &words);
    assert!(
        said.contains("what cannot run on Linux is the chef's"),
        "{said}"
    );

    let home = Home::at(case.home.path());
    let store = StoreId::of(case.folder.root()).expect("a store");
    let programs = StartedPrograms::of(&home.state_dir(&store));
    let own = Pid::own().read().expect("this process").start();
    let manager = "manager".parse().expect("a name");
    programs.keep(&manager, &own).expect("a record");
    let ran = case.typed(&words);
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(!ran.status.success(), "{said}");
    assert!(said.contains("run inside a Claude Code session"), "{said}");
    fs::remove_dir_all(home.state_dir(&store).join("started")).expect("no program");

    case.passes("manager", &words);
    case.ended(1);
}

/// Breaks: let a member say it; refuse it to the manager in a terminal; or leave what was compiled.
#[test]
fn the_manager_alone_has_a_request_compiled_from_nothing() {
    let (_company, case) = Case::copied("");
    let kept = case.copy("kept-commit").join("short/ada/engine/r7/target");
    fs::create_dir_all(&kept).expect("a folder");
    let words = ["anew", "ada/engine", "--request", "7"];
    let said = case.refused("ada", &words);
    assert!(said.contains("alone says what is compiled"), "{said}");
    assert!(kept.exists());
    let ran = case.typed(&words);
    assert!(ran.status.success(), "{ran:?}");
    assert!(!kept.exists());
}

/// Breaks: run it over the copy of the lane's other runs; leave what lies in its own copy before it, or after it; or let the
/// compiler's cache or the packages that others unpacked answer it.
#[test]
fn a_run_of_a_commit_meets_nothing_that_another_run_left() {
    let script = "echo \"$(cat read.rs), $(ls ../../../target 2>/dev/null || true), ${RUSTC_WRAPPER-any}, ${CARGO_HOME-any}\" >> \"$HOME/journal\"\n\
                  git update-index --skip-worktree read.rs\necho changed > read.rs\n\
                  mkdir -p ../../../target\necho left > ../../../target/left";
    let (_company, case) = Case::copied(script);
    let clone = case.path("clone");
    fs::write(clone.join("read.rs"), "as it was read\n").expect("a file");
    let commit = clone.commit_all("a change");
    let test = [
        "--mac", "macos", "--", "cargo", "test", "-p", "engine", "a_name",
    ];
    case.passes("ada", &[&["add"], &test[..]].concat());
    case.ended(1);
    let of_commit = [&["add", "--commit", commit.trim()], &test[..]].concat();
    case.passes("ada", &of_commit);
    case.ended(2);
    let own = case.copy("short-commit");
    let left = |folder: &Path| fs::read_dir(folder).expect("a folder").count();
    assert_eq!(left(&own), 0);
    // A run that was killed clears nothing.
    fs::create_dir(own.join("target")).expect("a folder");
    fs::write(own.join("target/left"), "left\n").expect("a file");
    case.passes("ada", &of_commit);
    case.ended(3);
    let journal = case.journal();
    let runs: Vec<&str> = journal.lines().skip(1).collect();
    let line = format!("as it was read, , , {}", own.join("cargo").display());
    assert_eq!(runs, [&line; 2], "{journal}");
}

/// Breaks: look for programs where whoever adds the run does; hand on a variable of theirs that names a program; lay the
/// files by a git that reads their settings; start a program from a folder that is not kept; leave out what was done, or a
/// folder of the settings without a word; wait
/// for somebody to make the folder of the run; or do the same to a run of the folder's own files.
#[test]
fn a_run_of_a_commit_takes_no_program_that_its_caller_names() {
    let script = "echo \"$PATH|${LANG-}|$TMPDIR|${RUSTC-}${RUSTUP_TOOLCHAIN-}${GIT_CONFIG_GLOBAL-}\" >> \"$HOME/journal\"";
    let (company, case) = Case::copied(script);
    let clone = case.path("clone");
    let commit = clone.commit_all("a change");
    let programs = case.path(".cargo/bin");
    fs::create_dir_all(&programs).expect("a folder");
    fs::copy(case.path("bin/cargo"), programs.join("cargo")).expect("a program");
    // This cargo is a program of its own, none of rustup's, so it has no copy.
    fs::remove_file(programs.join("rustup")).expect("removed");
    // By these settings git looks for the clone where nothing is.
    let settings = case.path("settings");
    let elsewhere = format!(
        "[url \"/nowhere/\"]\n\tinsteadOf = \"{}\"\n",
        clone.display()
    );
    fs::write(&settings, elsewhere).expect("the settings");
    let adds = |files: &[&str]| {
        let mut add = case.co(&clone, "ada");
        add.args(["run", "add", "--mac", "macos"])
            .args(files)
            .args(["--", "cargo", "test", "-p", "engine", "a_name"])
            .env("LANG", "C")
            .env("TMPDIR", case.home.path())
            .env("RUSTC", "theirs")
            .env("RUSTUP_TOOLCHAIN", "theirs")
            .env("GIT_CONFIG_GLOBAL", &settings);
        let ran = add.output().expect("co");
        assert!(ran.status.success(), "{ran:?}");
    };
    let of_commit = ["--commit", commit.trim()];
    let keeps = |folder: &str| {
        let table = format!(
            "program_folders = [\"~/.cargo/bin\", \"~/.node/bin\", \"~/.open/bin\", \"~/.gone/bin\"]\n\n\
             [lock]\non = true\nwho = {{ only = [\"one\"] }}\nplaces = []\nkept = [\"{folder}\", \"~/.node\"]\n"
        );
        fs::write(company.at("build/shell.toml"), table).expect("the table");
    };
    for folder in [".node/bin", ".node/lib", ".open/bin"] {
        fs::create_dir_all(case.path(folder)).expect("a folder");
    }
    fs::write(case.path(".node/lib/npm.js"), "").expect("a program");
    symlink("../lib/npm.js", case.path(".node/bin/npm")).expect("a link");

    keeps("~/.cargo/bin");
    let place = case.copy("short-commit");
    assert!(!place.exists(), "the run makes its own folder");
    adds(&of_commit);
    case.passed(1);
    let output = Home::at(case.home.path()).work().join("runs/1.log");
    let log = fs::read_to_string(output).expect("its output");
    let journal = case.journal();
    let (path, rest) = journal.trim().split_once('|').expect(&log);
    let temporary = place.join("t");
    assert_eq!(rest, format!("C|{}|", temporary.display()), "{journal}");
    let programs = programs.canonicalize().expect("a folder");
    let folders: Vec<&str> = path.split(':').collect();
    let home = case.home.path().canonicalize().expect("the home");
    let kept = [programs, home.join(".node/bin")];
    assert_eq!(
        folders[..2],
        kept.each_ref().map(|one| one.to_str().expect("text"))
    );
    let others = folders.iter().skip(2).filter(|one| {
        !["/usr/bin", "/bin", "/usr/sbin", "/sbin"].contains(one)
            && !one.ends_with("/Developer/usr/bin")
            && !one.ends_with("/XcodeDefault.xctoolchain/usr/bin")
    });
    assert_eq!(others.count(), 0, "{journal}");
    let looks = format!("it looks for its programs in {path}\n");
    assert!(log.contains(&looks), "{log}");
    for (folder, why) in [
        (".open/bin", "is not kept whole by the lock"),
        (".gone/bin", "is not there"),
    ] {
        let said = format!("`program_folders`: {} {why}\n", home.join(folder).display());
        assert!(log.contains(&said), "{log}");
    }
    let mut lines = log.lines();
    let left = lines.find_map(|line| {
        line.strip_prefix("it does not get these variables of its caller: ")
    });
    let left: Vec<&str> = left.expect(&log).split(", ").collect();
    for name in ["RUSTC", "RUSTUP_TOOLCHAIN", "GIT_CONFIG_GLOBAL"] {
        assert!(left.contains(&name), "{log}");
    }
    assert!(!left.contains(&"LANG"), "{log}");

    keeps("~/none");
    adds(&of_commit);
    case.ended(2);
    let listed = case.passes("ada", &["list", "--all"]);
    let said = "`cargo` is in no folder of programs that a run of a commit looks in: /";
    assert!(listed.contains(said), "{listed}");
    assert_eq!(case.journal(), journal);

    adds(&[]);
    case.ended(3);
    let theirs = format!(
        "|C|{}|theirstheirs{}\n",
        case.home.path().display(),
        settings.display()
    );
    assert!(case.journal().ends_with(&theirs), "{}", case.journal());
    let node = format!(":{}", case.path(".node/bin").display());
    let line = case.journal().lines().last().map(str::to_owned);
    assert!(
        line.is_some_and(|line| line.contains(&node)),
        "{}",
        case.journal()
    );
}

/// Break: look through the folders of programs for a run of the folder's own files too.
#[test]
fn a_folder_of_programs_that_does_not_read_stops_a_run_of_a_commit_alone() {
    let (company, case) = Case::copied("echo ran >> \"$HOME/journal\"");
    let commit = case.path("clone").commit_all("a change");
    let programs = case.path(".cargo/bin");
    fs::create_dir_all(&programs).expect("a folder");
    symlink("itself", programs.join("itself")).expect("a link");
    let table = "[lock]\non = true\nwho = { only = [\"one\"] }\nplaces = []\nkept = [\"~/.cargo/bin\"]\n";
    fs::write(company.at("build/shell.toml"), table).expect("the table");
    let test = [
        "--mac", "macos", "--", "cargo", "test", "-p", "engine", "a_name",
    ];
    let of_commit = [&["add", "--commit", commit.trim()], &test[..]].concat();
    let said = case.refused("ada", &of_commit);
    assert!(said.contains("the programs in "), "{said}");
    case.passes("ada", &[&["add"], &test[..]].concat());
    case.ended(1);
    assert_eq!(case.journal(), "ran\n");
}

/// Breaks: borrow the objects of the clone, by which a file under the id of another is laid as it stands; or let git
/// fetch what the clone lacks, by the program that its settings name.
#[test]
fn a_run_of_a_commit_starts_on_no_file_that_is_not_the_commit_s() {
    for is_forged in [true, false] {
        let (_company, case) = Case::copied("cat read.rs >> \"$HOME/journal\"");
        let clone = case.path("clone");
        fs::write(clone.join("read.rs"), "as it was read\n").expect("a file");
        let commit = clone.commit_all("a change");
        let started = case.names_a_fetcher(&clone);
        let object = |id: &str| {
            let (folder, rest) = id.trim().split_at(2);
            clone.join(".git/objects").join(folder).join(rest)
        };
        let read = object(&clone.run(&["rev-parse", "HEAD:read.rs"]));
        fs::remove_file(&read).expect("it goes");
        if is_forged {
            fs::write(case.path("other"), "another file\n").expect("a file");
            let other = case.path("other").display().to_string();
            let other = object(&clone.run(&["hash-object", "-w", &other]));
            fs::copy(other, &read).expect("under its id");
        }
        let test = [
            "--mac", "macos", "--", "cargo", "test", "-p", "engine", "a_name",
        ];
        let of_commit = [&["add", "--commit", commit.trim()], &test[..]].concat();
        case.passes("ada", &of_commit);
        case.ended(1);
        assert_eq!(case.journal(), "", "{is_forged}");
        assert!(!started.exists(), "a program of the clone's settings ran");
    }
}

/// Break: let git fetch what the clone lacks by now, by the program that its settings name.
#[test]
fn a_tree_that_went_while_its_run_waited_is_fetched_by_no_program_of_the_clone() {
    let (_company, case) =
        Case::copied("echo up > \"$HOME/up\"\nread line < \"$HOME/go\"");
    let [up, go] = ["up", "go"].map(|name| case.path(name));
    for pipe in [&up, &go] {
        mkfifo(pipe, Mode::S_IRWXU).expect("a pipe");
    }
    let (clone, other) = (case.path("clone"), case.path("other"));
    clone.copy_to(&other);
    fs::write(other.join("read.rs"), "one more\n").expect("a file");
    other.commit_all("a change");
    let started = case.names_a_fetcher(&other);
    let test = ["add", "--", "cargo", "test", "-p", "engine", "a_name"];
    case.passes("ada", &test);
    fs::read(&up).expect("the first goes");
    assert!(case.run_in(&other, "ada", &test).status.success());

    // What the call that added it asked of the clone is not looked at here.
    let _ = fs::remove_file(&started);
    let tree = other.run(&["rev-parse", "HEAD^{tree}"]);
    let (folder, rest) = tree.trim().split_at(2);
    fs::remove_file(other.join(".git/objects").join(folder).join(rest)).expect("it goes");
    fs::write(&go, "go\n").expect("the first ends");
    case.ended(2);
    assert!(!started.exists(), "a program of the clone's settings ran");
}

/// Break: let GitHub's Linux jobs answer a test that macOS alone runs, where the words pick one of Linux too.
#[test]
fn a_test_for_macos_alone_takes_no_answer_of_linux() {
    let (company, case) = Case::scripted("");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let ci = "ci = { check = \"ci\", covers = [\"cargo test\"] }";
    let named = "ci = { check = \"ci\", tests = \"Tests\", covers = [\"cargo test\"] }";
    let of = "[repo.\"ada/engine\"]";
    let leaves = "[leaves]\nunseen = []\nthreads = 4\n\n\
                  [leaves.hosted.\"ada/engine\"]\nstarts = [\"sandbox-exec\"]\n";
    assert!(settings.contains(ci), "{settings}");
    let settings = settings.replacen(ci, named, 1);
    fs::write(&lanes, settings.replacen(of, &format!("{leaves}\n{of}"), 1))
        .expect("the settings");
    let clone = case.path("clone");
    fs::create_dir(clone.join("tests")).expect("a folder");
    let test = "#[cfg(target_os = \"macos\")]\n#[test]\nfn a_door_stays_shut() {\n    starts(\"sandbox-exec\");\n}\n";
    fs::write(clone.join("tests/door.rs"), test).expect("a file");
    clone.commit_paths(&["tests/door.rs"], "a door");
    let log = "2026-12-17T10:00:00.0000000Z         PASS [   0.004s] (1/1) engine::suite a_lid::stays_shut\n";
    case.tested("success", Some(log));

    let words = ["add", "--front", "pin", "--", "cargo", "test", "stays_shut"];
    let said = case.refused("ada", &words);
    assert!(said.contains("a test of it starts a sandbox"), "{said}");
}

/// Breaks: queue a run of every test as before, though the settings share it out; say nothing where GitHub does not take
/// it; or ask GitHub's Linux machines for files that a request's own check tests now.
#[test]
fn a_whole_run_that_github_does_not_take_says_why() {
    let (company, case) = Case::scripted("");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let of = "[repo.\"ada/engine\"]";
    let leaves = "[leaves]\nunseen = []\nthreads = 4\n\n\
                  [leaves.whole.\"ada/engine\"]\nbranch = \"linux/\"\ntests = \"Tests\"\n";
    fs::write(&lanes, settings.replacen(of, &format!("{leaves}\n{of}"), 1))
        .expect("the settings");
    let why = "GitHub's Linux machines do not take it: a run in front for its pin needs this machine\n";
    for (words, told) in [
        ("cargo test --workspace", true),
        ("cargo test a_name", false),
    ] {
        let mut add = vec!["add", "--front", "pin", "--"];
        add.extend(words.split(' '));
        let said = case.passes("ada", &add);
        assert_eq!(said.contains(why), told, "{words}: {said}");
    }
    case.ended(2);

    case.tested("success", None);
    let gh = case.path("bin/gh");
    let over = gh.text().expect("the stand-in gh");
    let going = over.replace(
        r#""status":"completed","conclusion":"success""#,
        r#""status":"in_progress","conclusion":null"#,
    );
    assert_ne!(going, over);
    gh.stand_in(&going).expect("the stand-in gh");
    let whole = [
        "add",
        "--front",
        "pin",
        "--",
        "cargo",
        "test",
        "--workspace",
    ];
    let said = case.passes("ada", &whole);
    assert!(
        said.contains("GitHub tests this commit") && !said.contains(why),
        "{said}"
    );
    case.ended(3);
}

/// Breaks: say nothing of a machine that is not there, and its adder waits for one; or name one to a company that has none.
#[test]
fn a_run_without_another_machine_runs_here_and_says_so_where_one_is_named() {
    let (company, case) = Case::scripted("");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let of = "[repo.\"ada/engine\"]";
    for (machine, named) in [("", false), ("machine = \"work/other\"\n", true)] {
        let leaves = "unseen = []\nthreads = 4\n";
        let written =
            settings.replacen(of, &format!("[leaves]\n{machine}{leaves}\n{of}"), 1);
        fs::write(&lanes, written).expect("the settings");
        let said = case.passes("ada", &["add", "--", "cargo", "test", "a_name"]);
        let told = "it runs on this machine: there is no other machine\n";
        assert_eq!(said.contains(told), named, "{said}");
    }
    case.ended(2);
}

/// Breaks: ask a line of settings for a project of other people; refuse its run for the other machine alone; or run that
/// one here.
#[test]
fn a_project_that_no_settings_name_asks_the_other_machine_and_then_runs_here() {
    let (_company, case) = Case::strange();
    let test = ["--", "cargo", "test", "a_name"];

    let said = case.passes("ada", &[&["add"], &test[..]].concat());
    assert!(
        said.contains("it runs on this machine: there is no other machine\nrun 1 waits in the away lane"),
        "{said}"
    );
    case.ended(1);
    assert_eq!(case.journal(), "cargo test a_name\n");

    let here = ["add", "--mac", "its tests ask this screen"];
    let said = case.passes("ada", &[&here, &test[..]].concat());
    assert!(!said.contains("away lane"), "{said}");
    case.ended(2);
    assert_eq!(case.journal(), "cargo test a_name\n".repeat(2));

    let there = ["add", "--server", "a stranger's code"];
    let said = case.passes("ada", &[&there, &test[..]].concat());
    assert!(
        said.contains("it waits for the other machine: there is no other machine"),
        "{said}"
    );
    case.passes("ada", &["out", "3", "--because", "seen"]);
    case.ended(3);
    assert_eq!(case.journal(), "cargo test a_name\n".repeat(2));
}

/// Breaks: read no commit after `--program`, as the daemon names it; or take any word for one.
#[test]
fn a_call_for_a_program_there_names_its_commit() {
    let (_company, case) = Case::strange();
    let commit = "5e".repeat(20);
    let said = case.refused("ada", &["call", "--program", &commit]);
    assert!(
        said.contains("co run call: there is no other machine"),
        "{said}"
    );
    let said = case.refused("ada", &["call", "--program", "main"]);
    assert!(said.contains("invalid value 'main'"), "{said}");
}

/// Breaks: start a test here that lacks what the settings say it needs; send one away whose environment has it; ask the same
/// of a run that is no test; or pass over a test behind a program's own options.
#[test]
fn a_test_that_needs_what_is_not_here_waits_for_the_other_machine() {
    let (company, case) = Case::scripted("needs = [\"DATABASE_URL\"]");
    case.settings(
        &company,
        "[leaves]\nmachine = \"work/other\"\nunseen = []\nthreads = 4\n",
    );
    let test = ["add", "--", "cargo", "test", "a_name"];
    let behind_options = ["add", "--", "pnpm", "--filter", "web", "test"];
    for (id, test) in [(1, &test[..]), (2, &behind_options)] {
        let said = case.passes("ada", test);
        assert!(said.contains("it waits for the other machine"), "{said}");
        case.passes("ada", &["out", &id.to_string(), "--because", "seen"]);
        case.ended(id);
    }

    let clone = case.path("clone");
    let has = case
        .command(&clone, "ada", &test)
        .env("DATABASE_URL", "postgres://here")
        .output()
        .expect("co runs");
    let said = String::from_utf8_lossy(&has.stdout);
    assert!(said.contains("it runs on this machine"), "{said}");
    case.ended(3);
    let said = case.passes("ada", &["add", "--", "cargo", "check"]);
    assert!(!said.contains("it waits for the other machine"), "{said}");
    case.ended(4);
}

/// A `gh` that knows open requests, somebody's.
pub(crate) trait OpenRequest {
    /// Writes one that answers with request 7, which holds `commit`, from a fork or not. Each question about the open ones
    /// leaves a line in the file `gh.asked` beside it.
    fn answers_open(&self, commit: &str, fork: bool) -> io::Result<()> {
        self.answers_each(&[(&[commit], fork)])
    }

    /// The same with a request for each of `requests`, from 7 on: the commits that it holds, and whether it is from a fork.
    fn answers_each(&self, requests: &[(&[&str], bool)]) -> io::Result<()>;
}

impl OpenRequest for Path {
    fn answers_each(&self, requests: &[(&[&str], bool)]) -> io::Result<()> {
        let request = |(number, (commits, fork)): (usize, &(&[&str], bool))| {
            let commits = commits
                .iter()
                .map(|commit| format!(r#"{{"commit":{{"oid":"{commit}"}}}}"#));
            let commits = commits.collect::<Vec<_>>().join(",");
            format!(
                r#"{{"number":{number},"title":"One","body":"","isDraft":false,
                "createdAt":"2026-12-20T10:00:00Z","headRefName":"one","baseRefName":"main","isCrossRepository":{fork},
                "author":{{"login":"somebody","__typename":"User"}},"additions":1,"deletions":0,"files":{{"nodes":[]}},
                "commits":{{"nodes":[{commits}]}}}}"#
            )
        };
        let nodes = (7..)
            .zip(requests)
            .map(request)
            .collect::<Vec<_>>()
            .join(",");
        let answer = format!(
            r#"{{"data":{{"repository":{{"pullRequests":{{"nodes":[{nodes}]}}}}}}}}"#
        );
        self.script(&format!(
            "#!/bin/sh\ncase \"$*\" in *isCrossRepository*) echo >> \"$0.asked\";; esac\ncat <<'END'\n{answer}\nEND\n"
        ))
    }
}

/// Breaks: start the code of a stranger's request, or work on top of it, before the owner lets it; let a member say that he
/// did; stop the manager; or start it where GitHub does not say whose the commits are.
#[test]
fn a_stranger_s_commit_starts_by_the_manager_alone() {
    let (company, case) = Case::scripted("");
    case.settings(
        &company,
        "[leaves]\nmachine = \"work/other\"\nunseen = []\nthreads = 4\n",
    );
    let clone = case.path("clone");
    let commit = |text: &str| {
        fs::write(clone.join("notes.md"), text).expect("a file");
        clone.commit_all("notes")
    };
    let main = commit("of main");
    clone.holds_origins("main", &main);
    let strangers = commit("of a stranger");
    let answers = |fork: bool| {
        let gh = case.path("bin/gh");
        gh.answers_open(&strangers, fork).expect("a gh");
    };
    let test = ["--", "cargo", "test", "a_name"];
    let add = [&["add"], &test[..]].concat();
    let lets = [&["add", "--server", "the owner lets it"], &test[..]].concat();
    answers(true);
    for on_top in ["on top of it", "and once more"] {
        for args in [&add, &lets] {
            let said = case.refused("ada", args);
            assert!(
                said.contains("pull/7 comes from a stranger's fork"),
                "{said}"
            );
        }
        commit(on_top);
    }
    case.passes("manager", &lets);
    case.path("bin/gh")
        .script("#!/bin/sh\nexit 1\n")
        .expect("a gh");
    case.refused("ada", &add);
    answers(false);
    case.passes("ada", &add);
    clone.run(&["checkout", "-q", "--detach", &main]);
    case.path("bin/gh")
        .script("#!/bin/sh\nexit 1\n")
        .expect("a gh");
    case.passes("ada", &add);
}

/// Break: let the names of the base pass for files that GitHub shows, or stop them on the way to our own machine.
#[test]
fn a_name_of_the_base_stops_only_what_github_shows() {
    let (company, case) = Case::scripted("");
    let clone = case.path("clone");
    let commit = |text: &str| {
        fs::write(clone.join("notes.md"), text).expect("a file");
        let made: Sha = clone.commit_all("notes").parse().expect("a commit");
        made
    };
    let base = commit("Lovelace\n");
    let same = commit("Lovelace, once more\n");
    let new = commit("Lovelace and LovelaceNew\n");
    // Whoever made these commits is the owner.
    let owner = clone.run(&["log", "-1", "--format=[user]%nname = %an%nemail = %ae"]);
    fs::write(case.home.path().join(".gitconfig"), owner).expect("their settings");
    let mut env = Env::current();
    env.0.insert("HOME".into(), case.home.path().into());
    let names = Names::of(
        &Build::at(company.at("build")),
        &Home::at(case.home.path()),
        env,
    );
    let search = NameSearch(names.expect("the names"));
    let finds = |commit, readers| {
        search
            .finds(&clone, &base, commit, readers)
            .expect("it searches")
    };
    assert_eq!(finds(&same, Readers::Machine), None);
    let shown = finds(&same, Readers::Anybody).expect("a find");
    assert!(shown.contains("notes.md:1: Lovelace"), "{shown}");
    let stays = finds(&new, Readers::Machine).expect("a find");
    assert!(stays.ends_with("notes.md:1: LovelaceNew"), "{stays}");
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
    assert_eq!(
        case.passes("ada", &["list", "--all"]),
        "the queue is empty\n"
    );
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
        said.lines()
            .last()
            .is_some_and(|line| line.starts_with("run 2 waits")),
        "{said}"
    );
    case.ended(2);
    assert_eq!(case.journal(), "cargo test\ncargo test -p engine a_name\n");
}

/// Break: end the turn with an answer that GitHub gave at once: no run ends later, so no message ever tells it.
#[test]
fn a_turn_ends_with_a_run_that_waits_and_not_with_githubs_answer()
-> Result<(), Box<dyn Error>> {
    let case = Case::new();
    case.checked("success");
    let conversation: Conversation = "claude-ada".parse()?;
    let lines = Lines::of(&Home::at(case.home.path()));
    let ends = |args: &[&str]| -> Result<(String, bool), Box<dyn Error>> {
        let mut call = case.co(&case.path("clone"), "ada");
        let ran = call.env("CLAUDE_CODE_SESSION_ID", "claude-ada").args(args);
        let ran = ran.output()?;
        assert!(ran.status.success(), "{args:?}: {ran:?}");
        let is_last = lines.take_last(&conversation, Timestamp::UNIX_EPOCH)?;
        Ok((String::from_utf8(ran.stdout)?, is_last))
    };
    let add = ["run", "add", "--last"];
    let test = ["--", "cargo", "test"];
    for answered in [
        &[&add[..], &test].concat()[..],
        &["--last", "cargo", "test"],
    ] {
        let (said, is_last) = ends(answered)?;
        assert!(said.starts_with("not queued: on GitHub"), "{said}");
        assert!(!is_last, "{answered:?}");
    }
    let (said, is_last) = ends(&[&add[..], &["--mac", "macos"], &test].concat())?;
    assert!(is_last, "a message tells its end: {said}");
    case.ended(1);
    Ok(())
}

/// Breaks: queue all tests of files that GitHub has not seen, and they take the machine from the tests that only it
/// runs; or take any words for a reason.
#[test]
fn a_whole_run_that_github_would_answer_waits_for_it() {
    let case = Case::new();
    case.checked("success");
    fs::write(case.path("clone/engine.rs"), "fn main() { }\n").expect("a change");
    for (whole, why) in [
        (&["cargo", "test"][..], ""),
        (&["cargo", "test", "-p", "engine"], ""),
        (&["cargo", "test", "--workspace"], "all tests run: "),
    ] {
        let said = case.refused("ada", &[&["add", "--"], whole].concat());
        assert!(said.contains("has not seen these files"), "{said}");
        assert!(said.contains(why), "{said}");
    }
    let said = case.refused(
        "ada",
        &["add", "--mac", "CI is slow", "--", "cargo", "test"],
    );
    assert!(said.contains("the reasons: macos"), "{said}");
    assert_eq!(
        case.passes("ada", &["list", "--all"]),
        "the queue is empty\n"
    );
    case.passes("ada", &["add", "--front", "pin", "--", "cargo", "test"]);
    case.ended(1);
}

/// Break: have one call ask GitHub for the jobs of its commit at each place that needs them.
#[test]
fn one_call_asks_github_for_the_jobs_of_a_commit_once() {
    let (_company, case) = Case::scripted("");
    case.tested("success", None);
    let (gh, asked) = (case.path("bin/gh"), case.path("asked"));
    let script = gh.text().expect("the stand-in gh");
    // A run's own process asks again at its turn, so each line names the process that asks.
    let notes = format!("#!/bin/sh\necho \"$PPID $*\" >> '{}'\n", asked.display());
    gh.stand_in(&script.replacen("#!/bin/sh\n", &notes, 1))
        .expect("the stand-in gh");
    let said = case.passes(
        "ada",
        &["add", "--", "cargo", "test", "-p", "engine", "a_name"],
    );
    assert!(said.contains("run 1 waits"), "{said}");
    case.ended(1);
    let asked = fs::read_to_string(asked).expect("what gh was asked");
    let mut lines: Vec<&str> = asked.lines().collect();
    let all = lines.len();
    lines.sort_unstable();
    lines.dedup();
    assert!(all >= 2 && lines.len() == all, "{asked}");
}

/// Break: ask GitHub for a measurement too, and it ends without a number.
#[test]
fn a_run_that_goes_alone_never_takes_githubs_answer() {
    let case = Case::new();
    case.checked("success");
    let said = case.passes(
        "ada",
        &["add", "--front", "measurement", "--", "cargo", "test"],
    );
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
    let hold = |front, span| {
        [
            "hold",
            "--front",
            front,
            "--because",
            "quiet",
            "--for",
            span,
        ]
    };
    case.refused("ada", &hold("measurement", "20m"));
    let longer = case.refused("lead", &hold("measurement", "21m"));
    assert!(longer.contains("lasts 20m at most"), "{longer}");
    let beside = case.refused("lead", &hold("pin", "20m"));
    assert!(beside.contains("does not go alone"), "{beside}");
    case.passes(
        "lead",
        &["hold", "--front", "measurement", "--because", "quiet"],
    );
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

/// Breaks: say nothing of the tests that go on there, or of those that it does not list yet; name a run that is over; or
/// keep a run in because GitHub is silent.
#[test]
fn a_run_taken_out_says_what_goes_on_at_github() {
    let case = Case::new();
    case.checked("success");
    let gh = case.path("bin/gh");
    let over = gh.text().expect("the stand-in gh");
    let going = over.replace(
        r#""status":"completed","conclusion":"success""#,
        r#""status":"in_progress","conclusion":null"#,
    );
    assert_ne!(going, over);
    let none_open = format!("#!/bin/sh\ncase \"$*\" in\n{NONE_OPEN}\nesac\n");
    let silent = format!("{none_open}echo 'no way there' >&2\nexit 1\n");
    let unlisted = format!("{none_open}echo '{{\"workflow_runs\":[]}}'\n");
    let commit = case.path("clone").head();
    let runs = Home::at(case.home.path()).work().join("runs");
    case.passes(
        "lead",
        &["hold", "--front", "measurement", "--because", "quiet"],
    );

    let link = "https://github.com/ada/engine/actions/runs/7";
    let told = format!(
        "its tests go on at GitHub: {link}; the manager ends them: `co run stop {link}`\n"
    );
    let unsaid = "GitHub did not say whether its tests go on there: ";
    let later = format!(
        "GitHub lists no tests of its commit {commit} yet, and they may still begin there\n"
    );
    for (id, (script, says)) in (2..).zip([
        (&going, told.as_str()),
        (&over, ""),
        (&silent, unsaid),
        (&unlisted, later.as_str()),
    ]) {
        case.passes("ada", &["add", "--", "cargo", "check"]);
        // As the process of a run lays it before it pushes.
        fs::write(runs.join(format!("{commit}.github")), format!("{id}\n"))
            .expect("a file");
        gh.stand_in(script).expect("the stand-in gh");
        let id = id.to_string();
        let said = case.passes("ada", &["out", &id, "--because", "answered"]);
        let rest = said.strip_prefix(&format!("run {id} is out\n"));
        let rest = rest.unwrap_or_else(|| panic!("{said}"));
        assert!(rest.starts_with(says), "{said}");
        assert_eq!(rest.is_empty(), says.is_empty(), "{said}");
    }

    gh.stand_in(&going).expect("the stand-in gh");
    case.passes("ada", &["add", "--", "cargo", "check"]);
    let here = case.passes("ada", &["out", "6", "--because", "answered"]);
    assert_eq!(here, "run 6 is out\n");
}

#[test]
fn the_owner_s_hold_set_after_a_run_was_added_holds_it_until_the_lift() {
    let case = Case::new();
    case.passes(
        "lead",
        &["hold", "--front", "measurement", "--because", "quiet"],
    );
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
fn a_run_of_a_stopped_row_is_refused_with_the_rows_that_go_on_and_the_command_that_runs()
{
    let case = Case::new();
    case.plans();
    case.holds_but(&["Brakes"]);
    let task = case.task.as_str();
    for args in [
        &["add", "--task", task, "--", "cargo", "test"][..],
        &["add", "--", "cargo", "test"],
    ] {
        let refused = case.refused("grace", args);
        assert!(
            refused.contains(&format!("but for {task}/Brakes")),
            "{refused}"
        );
        let again = format!("`co run add --task {task} --row Brakes -- cargo test`");
        assert!(refused.contains(&again), "{refused}");
    }
    let refused = case.refused(
        "ada",
        &[
            "add", "--task", task, "--row", "Wheels", "--", "cargo", "test",
        ],
    );
    assert!(refused.contains("not queued: held by"), "{refused}");
    assert_eq!(
        case.passes("ada", &["list", "--all"]),
        "the queue is empty\n"
    );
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
    case.passes(
        "grace",
        &["add", "--task", &case.task, "--", "cargo", "test"],
    );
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
    assert_eq!(
        case.journal(),
        "cargo test\ncargo check\ncargo test brakes\n"
    );
}

/// Breaks: hold the run that the review of a request from outside needs; or let one go for a row that changes files.
#[test]
fn a_run_for_the_review_of_a_request_from_outside_goes_under_a_stop() {
    let case = Case::new();
    let theirs = "https://github.com/ada/engine/pull/1";
    let plan = format!(
        "| task | owner | files | after | points | feature | state |\n|---|---|---|---|---|---|---|\n\
         | Brakes: its part | grace |  |  | 1 |  | open |\n\
         | Theirs: the review of {theirs} | ada | review {theirs} |  | 1 |  | open |\n\
         | Mends: what {theirs} lacks | ada | ada/engine: a.rs |  | 1 |  | open |\n"
    );
    case.planned(&plan);
    let outside = PrOutside {
        url: pull(theirs),
        author: "hedy".to_owned(),
    };
    let lead = session("local_lead");
    case.folder
        .append(&case.task, &lead, outside.into(), None)
        .expect("a write");
    case.holds_but(&["Brakes"]);
    let add = |row: &'static str| {
        [
            "add", "--task", &case.task, "--row", row, "--", "cargo", "test",
        ]
        .map(str::to_owned)
    };
    let [theirs, mends] = ["Theirs", "Mends"].map(add);
    case.passes("ada", &theirs.each_ref().map(String::as_str));
    case.ended(1);
    let refused = case.refused("ada", &mends.each_ref().map(String::as_str));
    assert!(refused.contains("not queued: held by"), "{refused}");
    assert_eq!(case.journal(), "cargo test\n");
}

#[test]
fn a_reviewer_s_run_goes_for_a_task_with_a_row_that_goes_on_and_no_other() {
    let case = Case::new();
    case.plans();
    case.holds_but(&["Brakes"]);
    case.passes(
        "lead",
        &["add", "--task", &case.task, "--", "cargo", "test"],
    );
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
        &[
            "add", "--task", &case.task, "--row", "Doors", "--", "cargo", "test",
        ],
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
    case.passes(
        "lead",
        &["hold", "--front", "measurement", "--because", "quiet"],
    );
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

/// Breaks: run in the clone itself; leave a file there that a command made, or one the clone has no more; keep a file as
/// a command changed it; or write each file anew, and cargo builds everything again.
#[test]
fn a_run_goes_over_a_copy_that_holds_the_clone_s_files_and_no_other() {
    let script = "ls >> \"$HOME/journal\"\ncat changed.rs >> \"$HOME/journal\"\necho made > made.rs\n\
                  echo ignored > made.log\necho spoilt > changed.rs";
    let (_company, case) = Case::copied(script);
    let clone = case.path("clone");
    for name in ["changed.rs", "gone.rs", "same.rs"] {
        fs::write(clone.join(name), format!("{name}\n")).expect("a file");
    }
    fs::write(clone.join(".gitignore"), "*.log\n").expect("the ignored names");
    case.tests(1);
    let first = "Cargo.toml\nchanged.rs\ngone.rs\nsame.rs\nchanged.rs\n";
    assert_eq!(case.journal(), first);
    assert!(!clone.join("made.rs").exists());
    let same = case.copy("short").join("files/ada/engine/same.rs");
    let before = fs::metadata(&same).expect("its copy");

    fs::remove_file(clone.join("gone.rs")).expect("it goes");
    case.tests(2);
    let second = "Cargo.toml\nchanged.rs\nsame.rs\nchanged.rs\n";
    assert_eq!(case.journal(), format!("{first}{second}"));
    let after = fs::metadata(&same).expect("its copy");
    assert_eq!(
        (before.ino(), before.mtime_nsec()),
        (after.ino(), after.mtime_nsec())
    );
}

/// A session's PATH holds no folder with the real cargo or forge; its git is the machine's, since the one of the system may be
/// older than co needs. Breaks: give a run in the clone, a run over a copy or a
/// script by hand the PATH of whoever adds it.
#[test]
fn what_co_starts_finds_cargo_and_forge_where_the_caller_has_neither_on_path() {
    let script = "echo \"cargo $*\" >> \"$HOME/journal\"";
    let own = tempfile::tempdir().expect("a folder");
    let git = Env::current().real_tool("git", own.path());
    symlink(git, own.path().join("git")).expect("its git");
    for (company, case) in [Case::scripted(""), Case::copied(script)] {
        let real = case.path(".cargo/bin/cargo");
        fs::rename(case.path("bin/cargo"), real).expect("the real cargo");
        let lanes = company.at("build/lanes.toml");
        let settings = fs::read_to_string(&lanes).expect("the settings");
        let settings = format!("by_hand = [\"vendor.sh\"]\n{settings}");
        fs::write(&lanes, settings).expect("the settings");
        case.path("clone/vendor.sh")
            .script("#!/bin/sh\nset -e\ncargo build\nforge build\n")
            .expect("a script");
        let test = ["add", "--", "cargo", "test", "-p", "engine", "a_name"];
        for words in [&test[..], &["hand", "./vendor.sh"]] {
            let ran = case
                .command(&case.path("clone"), "ada", words)
                .env("PATH", format!("{}:/usr/bin:/bin", own.path().display()))
                .output()
                .expect("co runs");
            let said = String::from_utf8_lossy(&ran.stderr);
            assert!(ran.status.success(), "{words:?}: {said}");
            if words[0] == "add" {
                case.ended(1);
            }
        }
        let journal = case.journal();
        let ran: Vec<_> = journal.lines().collect();
        assert!(
            matches!(ran[..], [test, "cargo build", "forge build"] if test.starts_with("cargo test")),
            "{journal}"
        );
    }
}

/// Break: lay the files once and give up, and no run goes there again.
#[test]
fn a_copy_whose_git_a_command_broke_is_made_anew() {
    let (_company, case) = Case::copied("echo none > .git/index");
    case.tests(1);
    case.tests(2);
}

/// Break: keep the copy's git as a command left it, or only where it is a folder.
#[test]
fn a_program_that_a_command_named_in_its_copy_s_git_starts_in_no_later_run() {
    let named = "mkdir -p .git/info\necho '* filter=mark' > .git/info/attributes\n\
                 git config filter.mark.smudge \"touch '$HOME/marked'; cat\"\n";
    for elsewhere in [
        "",
        "mv .git \"$HOME/other\"; ln -s \"$HOME/other\" .git",
        "mv .git \"$HOME/other\"; echo \"gitdir: $HOME/other\" > .git",
        "cp -R .git \"$HOME/other\"; echo \"$HOME/other\" > .git/commondir",
    ] {
        let (_company, case) = Case::copied(&format!("{named}{elsewhere}"));
        case.tests(1);
        fs::write(case.path("clone/Cargo.toml"), "[workspace]\nmembers = []\n")
            .expect("the manifest");
        case.tests(2);
        let laid =
            fs::read_to_string(case.copy("short").join("files/ada/engine/Cargo.toml"))
                .expect("its copy");
        assert_eq!(laid, "[workspace]\nmembers = []\n");
        assert!(!case.path("marked").exists(), "{elsewhere}");
    }
}

/// Breaks: give both places one build output or one number of jobs; let the caller's own settings of cargo through; or
/// leave out what the company set.
#[test]
fn each_place_of_a_lane_builds_with_its_own_settings() {
    let script = "echo \"$ENGINE $RUST_TEST_THREADS ${CARGO_TARGET_DIR-none} ${CARGO_PROFILE_DEV_DEBUG-none}\" > \"$2.up\"\n\
                  read line < \"$2.go\"";
    let (_company, case) = Case::copied(script);
    let pipes = ["1.up", "1.go", "2.up", "2.go"].map(|name| case.path(name));
    for pipe in &pipes {
        mkfifo(pipe, Mode::S_IRWXU).expect("a pipe");
    }
    // Two runs of one clone never go side by side.
    let clone = case.path("clone");
    clone.copy_to(&case.path("other"));
    let mut said = Vec::new();
    for (id, [up, _]) in [(1, [&pipes[0], &pipes[1]]), (2, [&pipes[2], &pipes[3]])] {
        let clone = if id == 1 {
            clone.clone()
        } else {
            case.path("other")
        };
        let name = case.path(&id.to_string());
        let command = [
            "add",
            "--mac",
            "macos",
            "--",
            "cargo",
            "test",
            &name.to_string_lossy(),
        ];
        let mut add = case.command(&clone, "ada", &command);
        add.env("CARGO_TARGET_DIR", "elsewhere")
            .env("CARGO_PROFILE_DEV_DEBUG", "2");
        assert!(add.status().expect("co runs").success());
        said.push(fs::read_to_string(up).expect("it goes"));
    }
    for (id, go) in [(1, &pipes[1]), (2, &pipes[3])] {
        fs::write(go, "go\n").expect("it ends");
        case.ended(id);
    }
    assert_eq!(said, ["on 6 none none\n", "on 3 none none\n"]);
    for (lane, jobs) in [("main", 6), ("main-2", 3)] {
        let place = case.copy(lane);
        let settings = fs::read_to_string(place.join(".cargo/config.toml"))
            .expect("cargo's settings");
        let target = place.join("target");
        for line in [
            format!("target-dir = {:?}", target.display().to_string()),
            format!("jobs = {jobs}"),
            "incremental = false".to_owned(),
        ] {
            assert!(
                settings.lines().any(|set| set == line),
                "{line}: {settings}"
            );
        }
    }
}

/// Break: queue it, and cargo says so once its turn came.
#[test]
fn a_cargo_command_in_no_package_is_refused_before_it_waits() {
    let (_company, case) = Case::copied("true");
    case.tests(1);
    fs::remove_file(case.path("clone/Cargo.toml")).expect("it goes");
    let said = case.refused(
        "ada",
        &["add", "--", "cargo", "test", "-p", "engine", "a_name"],
    );
    assert!(said.contains("is in no package"), "{said}");
}

/// Breaks: let rustup say it once the turn came; refuse where rustup may fetch the toolchain, which it may where the lock
/// closes nothing and for whoever the lock leaves out; or ask it of a run with a toolchain of the caller's, of another
/// program, or for another machine alone.
#[test]
fn a_run_whose_toolchain_is_missing_is_refused_with_the_way_on() {
    let (company, case) = Case::strange();
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let programs = "programs = [\"cargo test\", ";
    assert!(settings.contains(programs), "{settings}");
    let more = format!("{programs}\"forge test\", ");
    fs::write(&lanes, settings.replacen(programs, &more, 1)).expect("the settings");
    case.locks(&company, true, TOOLCHAINS);
    let names = "[toolchain]\nchannel = \"1.2.3\"\ncomponents = [\"clippy\"]\n";
    fs::write(case.path("clone/rust-toolchain.toml"), names).expect("a toolchain file");
    let test = ["--", "cargo", "test", "a_name"];
    let here = ["add", "--mac", "its tests ask this screen"];
    for add in [&["add"][..], &here] {
        let said = case.refused("ada", &[add, &test[..]].concat());
        assert!(
            said.contains("not queued: the Rust toolchain 1.2.3 is not on this machine")
                && said.contains("`rustup toolchain install 1.2.3 --no-self-update --profile minimal --component clippy`"),
            "{said}"
        );
    }
    let there = ["add", "--server", "a stranger's code"];
    case.passes("ada", &[&there, &test[..]].concat());
    case.passes("ada", &["out", "1", "--because", "seen"]);
    case.ended(1);

    // The lock holds neither of the two.
    let cargo = [&here, &test[..]].concat();
    for (id, free) in [(2, "lead"), (3, "nobody")] {
        case.passes(free, &cargo);
        case.ended(id);
    }
    // rustup reads the variable in place of the file.
    let mut other = case.command(&case.path("clone"), "ada", &cargo);
    other.env("RUSTUP_TOOLCHAIN", STABLE);
    assert!(other.status().expect("co runs").success());
    case.ended(4);
    // First on PATH, so the machine's own forge never stands in for it.
    let forge = format!(
        "#!/bin/sh\necho \"forge $*\" >> '{}'\n",
        case.path("journal").display()
    );
    case.path("bin/forge").script(&forge).expect("a program");
    case.passes("ada", &[&here[..], &["--", "forge", "test"]].concat());
    case.ended(5);
    for (id, on, kept) in [(6, false, TOOLCHAINS), (7, true, "~/.rustup/tmp")] {
        case.locks(&company, on, kept);
        case.passes("ada", &cargo);
        case.ended(id);
    }
    let cargo = "cargo test a_name\n";
    let told = format!("{}forge test\n{}", cargo.repeat(3), cargo.repeat(2));
    assert_eq!(case.journal(), told);
}

/// Break: look only as the run is added, and one that waited, or that the other machine sent back, ends with rustup's words.
#[test]
fn a_run_whose_toolchain_is_missing_at_its_turn_says_so() {
    let (company, case) =
        Case::copied("echo up > \"$HOME/up\"\nread line < \"$HOME/go\"");
    let [up, go] = ["up", "go"].map(|name| case.path(name));
    for pipe in [&up, &go] {
        mkfifo(pipe, Mode::S_IRWXU).expect("a pipe");
    }
    let (clone, other) = (case.path("clone"), case.path("other"));
    clone.copy_to(&other);
    let names = "[toolchain]\nchannel = \"1.2.3\"\n";
    fs::write(other.join("rust-toolchain.toml"), names).expect("a toolchain file");
    let test = ["add", "--", "cargo", "test", "-p", "engine", "a_name"];
    case.passes("ada", &test);
    fs::read(&up).expect("the first goes");
    assert!(case.run_in(&other, "ada", &test).status.success());

    case.locks(&company, true, TOOLCHAINS);
    fs::write(&go, "go\n").expect("the first ends");
    case.ended(2);
    let listed = case.passes("ada", &["list", "--all"]);
    assert!(
        listed.contains("1 passed")
            && listed
                .contains("2 not run: the Rust toolchain 1.2.3 is not on this machine"),
        "{listed}"
    );
}

/// Break: look at the clone only while the copy is laid, and its loss costs the copy: cargo builds everything again.
#[test]
fn a_clone_that_went_while_its_run_waited_costs_no_copy() {
    let (_company, case) =
        Case::copied("echo up > \"$HOME/up\"\nread line < \"$HOME/go\"");
    let [up, go] = ["up", "go"].map(|name| case.path(name));
    for pipe in [&up, &go] {
        mkfifo(pipe, Mode::S_IRWXU).expect("a pipe");
    }
    let (clone, other) = (case.path("clone"), case.path("other"));
    clone.copy_to(&other);
    let test = ["add", "--", "cargo", "test", "-p", "engine", "a_name"];
    case.passes("ada", &test);
    fs::read(&up).expect("the first goes");
    let laid = case.copy("short").join("files/ada/engine/Cargo.toml");
    let before = fs::metadata(&laid).expect("its copy").ino();
    assert!(case.run_in(&other, "ada", &test).status.success());

    fs::remove_dir_all(&other).expect("the clone goes");
    fs::write(&go, "go\n").expect("the first ends");
    case.ended(2);

    let listed = case.passes("ada", &["list", "--all"]);
    assert!(
        listed.contains("1 passed") && !listed.contains("2 passed"),
        "{listed}"
    );
    assert_eq!(fs::metadata(&laid).expect("the copy stands").ino(), before);
}

/// Breaks: start the run; have what was compiled there go for its room; or say nothing of why.
#[test]
fn no_run_starts_on_a_disk_under_its_floor() {
    let (company, case) = Case::copied("echo ran >> \"$HOME/journal\"");
    case.settings(&company, &format!("[copies.room]\nleast_gb = {FULL}\n"));
    let target = case.copy("short").join("target");
    fs::create_dir_all(&target).expect("its output");
    case.passes(
        "ada",
        &["add", "--", "cargo", "test", "-p", "engine", "a_name"],
    );
    case.ended(1);
    let listed = case.passes("ada", &["list", "--all"]);
    let why = format!("GB free on the disk, and no run starts with fewer than {FULL}");
    assert!(
        listed.contains("1 not run: ") && listed.contains(&why),
        "{listed}"
    );
    assert_eq!(case.journal(), "");
    assert!(target.exists());
}

/// Breaks: look for the file when the run is added; leave out a job, a thread, the words before it or a variable; go
/// quietly without the file; or don't list it.
#[test]
fn a_run_goes_quietly_while_the_file_stands_at_its_turn() {
    let script = "echo \"${CARGO_BUILD_JOBS-all} $RUST_TEST_THREADS ${SLOW-no} ${CACHE-no}\" >> \"$HOME/journal\"\n\
                  echo up > \"$HOME/up\"\nread line < \"$HOME/go\"";
    let (company, case) = Case::copied(script);
    case.settings(
        &company,
        "[quiet]\nbefore = [\"env\", \"SLOW=yes\"]\nenv = { CACHE = \"own\" }\n",
    );
    let (page, quiet) = (company.at("build/page.toml"), case.path("quiet"));
    let look = fs::read_to_string(&page).expect("the page's settings");
    fs::write(&page, format!("quiet = {quiet:?}\n{look}")).expect("the page's settings");
    let [up, go] = ["up", "go"].map(|name| case.path(name));
    for pipe in [&up, &go] {
        mkfifo(pipe, Mode::S_IRWXU).expect("a pipe");
    }
    for id in 1..=2 {
        case.passes(
            "ada",
            &["add", "--", "cargo", "test", "-p", "engine", "a_name"],
        );
        if id == 1 {
            fs::read(&up).expect("the first goes");
        }
    }
    // The second waits by now, or finds the file when it begins to: at its turn it stands.
    fs::write(&quiet, "").expect("the file");
    fs::write(&go, "go\n").expect("the first ends");
    fs::read(&up).expect("the second goes");
    fs::remove_file(&quiet).expect("the file goes");
    fs::write(&go, "go\n").expect("the second ends");
    case.ended(2);
    assert_eq!(case.journal(), "all 6 no no\n1 1 yes own\n");
    let listed = case.passes("ada", &["list", "--all"]);
    let quiet: Vec<bool> = listed
        .lines()
        .map(|line| line.contains(", quiet,"))
        .collect();
    assert_eq!(quiet, [false, true], "{listed}");
}

/// Breaks: read no `[silent]`; or end a quiet run too, which works slowly.
#[test]
fn a_silent_run_ends_unless_it_goes_quietly() {
    let (company, case) = Case::copied(
        "if [ \"$RUST_TEST_THREADS\" = 1 ]; then sleep 0.2; else read line < \"$HOME/never\"; fi",
    );
    case.settings(&company, "[silent]\nafter = \"1ms\"\n");
    let (page, quiet) = (company.at("build/page.toml"), case.path("quiet"));
    let look = fs::read_to_string(&page).expect("the page's settings");
    fs::write(&page, format!("quiet = {quiet:?}\n{look}")).expect("the page's settings");
    mkfifo(&case.path("never"), Mode::S_IRWXU).expect("a pipe");
    let test = ["add", "--", "cargo", "test", "-p", "engine", "a_name"];
    case.passes("ada", &test);
    case.ended(1);
    fs::write(&quiet, "").expect("the file");
    case.passes("ada", &test);
    case.ended(2);
    let listed = case.passes("ada", &["list", "--all"]);
    let silent: Vec<bool> = listed
        .lines()
        .map(|line| line.contains("ended: it said nothing for 1ms"))
        .collect();
    assert_eq!(silent, [true, false], "{listed}");
    assert!(listed.contains("2 passed"), "{listed}");
}

/// Break: let git look for the copy's repository, and it takes the one around it and writes over its files.
#[test]
fn a_copy_without_its_git_leaves_the_repository_around_it_alone() {
    let (_company, case) = Case::copied(
        "if mkdir \"$HOME/first\" 2>/dev/null; then\nrm .git/HEAD\necho up > \"$HOME/up\"\nread line < \"$HOME/go\"\nfi",
    );
    let [up, go] = ["up", "go"].map(|name| case.path(name));
    for pipe in [&up, &go] {
        mkfifo(pipe, Mode::S_IRWXU).expect("a pipe");
    }
    let around = case.home.path().to_owned();
    around.init("main");
    around.run(&[
        "remote",
        "add",
        "origin",
        "https://github.com/ada/engine.git",
    ]);
    fs::write(around.join(".gitignore"), "*\n!Cargo.toml\n").expect("the ignored names");
    fs::write(around.join("Cargo.toml"), "[workspace]\n").expect("the manifest");
    let test = ["add", "--", "cargo", "test", "-p", "engine", "a_name"];
    for _ in 0..2 {
        assert!(case.run_in(&around, "ada", &test).status.success());
    }
    fs::read(&up).expect("the first goes");
    fs::write(around.join("Cargo.toml"), "edited since\n").expect("an edit");

    fs::write(&go, "go\n").expect("the first ends");
    case.ended(2);

    assert_eq!(
        fs::read_to_string(around.join("Cargo.toml")).expect("the file"),
        "edited since\n"
    );
    let listed = case.passes("ada", &["list", "--all"]);
    assert!(listed.contains("2 passed"), "{listed}");
}

/// Breaks: search nothing, and the push refuses the files after the wait; search a private repository too; hold up a test
/// called by its name; search what git ignores, which no push sends; or refuse what the public `main` holds already, or
/// pass over a change of it.
#[test]
fn a_public_clone_that_names_the_company_is_refused_before_it_waits() {
    let (company, case) = Case::copied("true");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    fs::write(&lanes, settings + "\n[repo.\"ada/co\"]\ncopy = true\n")
        .expect("the settings");
    let (private, public) = (case.path("clone"), case.path("public"));
    fs::write(private.join("notes.md"), "As Lovelace said.\n").expect("a file");
    private.copy_to(&public);
    public.run(&[
        "remote",
        "set-url",
        "origin",
        "https://github.com/ada/co.git",
    ]);

    let whole = ["add", "--mac", "macos", "--", "cargo", "test"];
    let refused = case.run_in(&public, "ada", &whole);
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(
        !refused.status.success() && said.contains("notes.md:1: Lovelace"),
        "{said}"
    );

    let named = ["add", "--", "cargo", "test", "-p", "engine", "a_name"];
    let ignoring = case.path("ignoring");
    public.copy_to(&ignoring);
    fs::write(ignoring.join(".gitignore"), "notes.md\n").expect("the ignored names");
    for (folder, command) in [
        (&public, &named[..]),
        (&private, &whole[..]),
        (&ignoring, &whole[..]),
    ] {
        let added = case.run_in(folder, "ada", command);
        assert!(
            added.status.success(),
            "{}",
            String::from_utf8_lossy(&added.stderr)
        );
    }

    let merged = case.path("merged");
    public.copy_to(&merged);
    merged.run(&["add", "notes.md"]);
    merged.run(&["commit", "-q", "-m", "Notes"]);
    merged.holds_origins("trunk", "HEAD");
    let added = case.run_in(&merged, "ada", &whole);
    assert!(
        added.status.success(),
        "{}",
        String::from_utf8_lossy(&added.stderr)
    );
    fs::write(merged.join("notes.md"), "Lovelace said more.\n").expect("a change");
    let refused = case.run_in(&merged, "ada", &whole);
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(
        !refused.status.success() && said.contains("notes.md:1: Lovelace"),
        "{said}"
    );
    for id in 1..=4 {
        case.ended(id);
    }
}

/// A manager's order on a GitHub run goes to the daemon as typed, and prints what GitHub showed; a refusal of
/// GitHub's ends the command with its words.
///
/// Break: send the order as a stop where `co run again` was typed, or wait for the daemon no longer than a read.
#[test]
fn an_order_on_a_github_run_asks_the_daemon_and_says_what_github_showed() {
    let run: RunRef = "https://github.com/ada/company/actions/runs/7"
        .parse()
        .expect("a run");
    let re: MessageId = "M-0012".parse().expect("a message");
    let args = || OrderArgs {
        run: Some(run.clone()),
        re: Some(re),
    };
    let runs = Seen::Runs {
        link: run.to_string(),
        waits: false,
    };
    let refused = Seen::NotDone {
        why: "the run goes on".to_owned(),
    };
    let daemon = Scripted::new().then(&runs).then(&refused);
    assert_eq!(
        args().run(&daemon, OnRun::Again),
        Ok(format!("runs: {run}\n"))
    );
    let (asked, waited) = daemon.asked::<RunOrderRoute>(0);
    assert_eq!(
        waited,
        Duration::from_secs(60),
        "the daemon reads, acts and asks GitHub again"
    );
    let typed = RunOrder {
        does: OnRun::Again,
        run: Some(run.clone()),
        re: Some(re),
    };
    assert_eq!(asked, typed);
    let stopped = args()
        .run(&daemon, OnRun::Stop)
        .map_err(|refusal| refusal.to_string());
    assert_eq!(stopped, Err("not done: the run goes on".to_owned()));
    assert_eq!(daemon.asked::<RunOrderRoute>(1).0.does, OnRun::Stop);
}

/// `co cargo fmt` starts the copy of the toolchain that the repository's settings name for the format, a stand-in's call
/// too; each other command the folder's toolchain, and one that names a toolchain is refused. Breaks: leave the setting
/// out; start a named toolchain; or format with the folder's toolchain.
#[test]
fn co_cargo_formats_with_the_toolchain_that_the_settings_name() {
    let (company, case) = Case::scripted("format = \"nightly-2026-08-10\"");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    fs::write(&lanes, format!("by_hand = [\"cargo fmt\"]\n{settings}"))
        .expect("the settings");
    let cargo = |args: &[&str]| {
        let mut command = case.co(&case.path("clone"), "ada");
        let ran = command.arg("cargo").args(args).output().expect("co runs");
        assert!(
            ran.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
    };
    cargo(&["fmt", "--all"]);
    cargo(&["--stand-in", "fmt", "--check"]);
    cargo(&["tree"]);
    let named = case
        .co(&case.path("clone"), "ada")
        .args(["cargo", "+stable", "fmt"])
        .output()
        .expect("co runs");
    let said = String::from_utf8_lossy(&named.stderr);
    assert!(said.contains("never `+stable`"), "{said}");
    assert_eq!(
        case.journal(),
        "cargo +nightly-2026-08-10 fmt --all\ncargo +nightly-2026-08-10 fmt --check\ncargo tree\n"
    );
}

/// Breaks: look for rustup where no line of the settings names it, or start cargo with none found.
#[test]
fn co_cargo_finds_rustup_in_the_folders_of_the_settings() {
    let (company, case) = Case::scripted("");
    let moved = case.path(".tools/bin");
    fs::create_dir_all(&moved).expect("a folder");
    fs::rename(case.path(".cargo/bin/rustup"), moved.join("rustup")).expect("a move");
    let tree = |folder: &str| {
        let table = format!("program_folders = [\"~/.none/bin\", \"{folder}\"]\n");
        fs::write(company.at("build/shell.toml"), table).expect("the table");
        let mut command = case.co(&case.path("clone"), "ada");
        command.args(["cargo", "tree"]).output().expect("co runs")
    };
    let found = tree("~/.tools/bin");
    assert!(found.status.success(), "{found:?}");
    assert_eq!(case.journal(), "cargo tree\n");
    let lost = tree("~/.cargo/bin");
    let said = String::from_utf8_lossy(&lost.stderr);
    assert!(
        said.contains("holds rustup: .none/bin, .cargo/bin"),
        "{said}"
    );
    assert_eq!(case.journal(), "cargo tree\n");
}

/// `co playwright` starts Playwright as npx finds it in the project: a test that the queue starts goes into it as `npx
/// playwright test`, a report opens at once with `npx --yes=false`, which installs no Playwright (it may start one from
/// npx's cache or a global install), and the rest is refused. Breaks: start `playwright` from PATH, where the project
/// keeps none; queue it without npx, which the queue's list names; open a report without `--yes=false`; or start a
/// browser's download at once.
#[test]
fn co_playwright_queues_its_tests_and_opens_its_report_at_once() {
    let (company, case) = Case::scripted("");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let programs = "programs = [\"cargo test\", \"cargo check\", \"cargo clippy\"]";
    assert!(settings.contains(programs), "{settings}");
    let listed = settings.replacen(
        programs,
        "programs = [\"cargo test\", \"npx playwright test\"]",
        1,
    );
    fs::write(&lanes, listed).expect("the settings");
    let npx = format!(
        "#!/bin/sh\necho \"npx $*\" >> '{}'\n",
        case.path("journal").display()
    );
    case.path("bin/npx").script(&npx).expect("a program");
    let playwright = |args: &[&str]| {
        let mut command = case.co(&case.path("clone"), "ada");
        command
            .arg("playwright")
            .args(args)
            .output()
            .expect("co runs")
    };
    let queued = playwright(&["test", "--project", "chromium"]);
    assert!(
        queued.status.success(),
        "{}",
        String::from_utf8_lossy(&queued.stderr)
    );
    case.ended(1);
    assert_eq!(case.journal(), "npx playwright test --project chromium\n");
    let report = playwright(&["show-report"]);
    assert!(
        report.status.success(),
        "{}",
        String::from_utf8_lossy(&report.stderr)
    );
    assert_eq!(
        case.journal(),
        "npx playwright test --project chromium\nnpx --yes=false playwright show-report\n"
    );
    let download = playwright(&["install", "chromium"]);
    assert!(!download.status.success());
    let said = String::from_utf8_lossy(&download.stderr);
    assert!(
        said.contains(
            "`npx playwright install chromium` is neither started by the queue nor light"
        ),
        "{said}"
    );
}

/// A program that `[start]` of the settings names starts as cargo does: a light option at once, the rest through the queue
/// with its words in their order, and what the row's own help is not, too. Without its real program a light command ends
/// with 127, and its stand-in is not called again. Breaks: know the shipped programs alone; start `just build` at once; or
/// leave the stand-ins on PATH.
#[test]
fn a_program_of_the_settings_starts_at_once_or_through_the_queue() {
    let (company, case) = Case::scripted("");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let programs = "programs = [\"cargo test\", \"cargo check\", \"cargo clippy\"]";
    assert!(settings.contains(programs), "{settings}");
    let row = "[start.just]\nstart = [\"just\"]\nlight = [\"--list\"]\n";
    let settings =
        settings.replacen(programs, "programs = [\"cargo test\", \"just\"]", 1);
    fs::write(&lanes, format!("{settings}\n{row}")).expect("the settings");
    let journal = case.path("journal").display().to_string();
    for name in ["cargo", "just"] {
        let stand_in =
            format!("#!/bin/sh\n# co shim\necho \"stand-in $*\" >> '{journal}'\n");
        case.path(&format!("builds/{name}"))
            .script(&stand_in)
            .expect("a stand-in");
    }
    let gone = case.stand_in("just", &["--list"]);
    assert_eq!(gone.status.code(), Some(127));
    assert_eq!(case.journal(), "");
    case.path("bin/just")
        .script(&format!("#!/bin/sh\necho \"just $*\" >> '{journal}'\n"))
        .expect("a program");
    let listed = case.stand_in("just", &["--list"]);
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    assert_eq!(case.journal(), "just --list\n");
    let queued = case.stand_in("just", &["-q", "build", "--help"]);
    assert_eq!(queued.status.code(), Some(i32::from(QUEUED)));
    case.ended(1);
    assert_eq!(case.journal(), "just --list\njust -q build --help\n");
}

/// `pnpm test` goes into the queue and ends with its code; every other pnpm command becomes the real pnpm with its words,
/// its exit code and the caller's PATH, where a build that a script starts still meets its stand-in. Without a real pnpm
/// it ends with 127. Breaks: refuse `pnpm install`; start the stand-in again; take the stand-ins off PATH; ask for a word
/// behind the name; or start the test at once.
#[test]
fn pnpm_queues_its_tests_and_runs_the_rest_as_typed() {
    let case = Case::new();
    let journal = case.path("journal").display().to_string();
    for name in ["cargo", "pnpm"] {
        case.path(&format!("builds/{name}"))
            .script(&format!(
                "#!/bin/sh\n# co shim\necho \"stand-in {name} $*\" >> '{journal}'\n"
            ))
            .expect("a stand-in");
    }
    // The machine may have a pnpm of its own on PATH.
    let gone = case
        .co(&case.path("clone"), "ada")
        .env("PATH", case.path("builds"))
        .args(["pnpm", "--stand-in", "install"])
        .output()
        .expect("co runs");
    assert_eq!(gone.status.code(), Some(127), "{gone:?}");
    assert_eq!(case.journal(), "");
    case.path("bin/pnpm")
        .script(&format!(
            "#!/bin/sh\necho \"pnpm $*\" >> '{journal}'\n[ \"$1\" != build ] || cargo build\n\
             [ \"$1\" != lint ] || exit 3\n"
        ))
        .expect("a program");
    for (words, code) in [
        (&["install", "--frozen-lockfile"][..], 0),
        (&["build"], 0),
        (&["lint"], 3),
        (&[], 0),
    ] {
        let ran = case.stand_in("pnpm", words);
        assert_eq!(ran.status.code(), Some(code), "{words:?}: {ran:?}");
    }
    let typed = "pnpm install --frozen-lockfile\npnpm build\nstand-in cargo build\npnpm lint\npnpm \n";
    assert_eq!(case.journal(), typed);
    let queued = case.stand_in("pnpm", &["test", "--run"]);
    assert_eq!(queued.status.code(), Some(i32::from(QUEUED)), "{queued:?}");
    case.ended(1);
    assert_eq!(case.journal(), format!("{typed}pnpm test --run\n"));
}

/// What runs as it is typed stays in its clone where `[guard]` says so, and a call that is to end the turn is refused, since co
/// is gone before the program ends. Breaks: start the program before the guard is asked; or drop `--last` without a word.
#[test]
fn what_runs_as_typed_keeps_to_its_guard_and_ends_no_turn() {
    let (company, case) = Case::scripted("");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let guard = "[guard.pnpm]\npast_clone = { install = [\"--dir\"] }\n";
    fs::write(&lanes, format!("{settings}\n{guard}")).expect("the settings");
    let journal = case.path("journal").display().to_string();
    case.path("bin/pnpm")
        .script(&format!("#!/bin/sh\necho \"pnpm $*\" >> '{journal}'\n"))
        .expect("a program");
    for (words, why) in [
        (
            &["pnpm", "--dir", "/elsewhere", "install"][..],
            "leave out `--dir`",
        ),
        (&["pnpm", "--last", "build"], "Leave `--last` out"),
        (&["--last", "pnpm", "build"], "Leave `--last` out"),
    ] {
        let mut command = case.co(&case.path("clone"), "ada");
        let ran = command.args(words).output().expect("co runs");
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(
            !ran.status.success() && said.contains(why),
            "{words:?}: {said}"
        );
    }
    assert_eq!(case.journal(), "");
    let ran = case.stand_in("pnpm", &["install", "--last"]);
    assert!(ran.status.success(), "{ran:?}");
    assert_eq!(case.journal(), "pnpm install --last\n");
}

/// The run of a commit holds what its repository's row names, and one whose words need none of it holds nothing. Breaks: read
/// the row on the other machine alone, or leave `alone_when` out.
#[test]
fn a_run_holds_what_the_row_of_its_repository_names() {
    let (company, case) = Case::copied("true");
    let row = "[repository.\"ada/engine\"]\nalone = \"port-1\"\nalone_when = \"opens\"\n";
    fs::write(company.at("build/server.toml"), row).expect("the row");
    let clone = case.path("clone");
    fs::write(clone.join("page"), "").expect("a file");
    let commit = clone.commit_all("a page");
    for (id, test, held) in [(1, "opens", Some("port-1")), (2, "a_name", None)] {
        let words = ["add", "--commit", commit.trim(), "--mac", "macos", "--"];
        case.passes("ada", &[&words[..], &["cargo", "test", test]].concat());
        case.ended(id);
        let runs = Runs::home(&Home::at(case.home.path())).expect("the queue");
        let entry = runs.one(id).expect("the run").entry;
        let found = entry.what.held.map(|held| held.to_string());
        assert_eq!(found.as_deref(), held, "{test}");
    }
    let listed = case.passes("ada", &["list", "--all"]);
    assert_eq!(listed.matches(", holds port-1").count(), 1, "{listed}");
}

/// A mistyped command gets clap's hint, also where the settings don't read, which is said beside it. Breaks: answer with
/// a list of programs, or stop at the settings.
#[test]
fn a_mistyped_command_gets_a_hint_whatever_the_settings_say() {
    let (company, case) = Case::scripted("");
    let mistyped = || {
        let mut command = case.co(&case.path("clone"), "ada");
        let ran = command.args(["qeue", "list"]).output().expect("co runs");
        assert_eq!(ran.status.code(), Some(2));
        String::from_utf8_lossy(&ran.stderr).into_owned()
    };
    let said = mistyped();
    assert!(said.contains("unrecognized subcommand 'qeue'"), "{said}");
    assert!(said.contains("'queue'"), "{said}");
    fs::write(company.at("build/lanes.toml"), "programs = 1\n").expect("the settings");
    let said = mistyped();
    assert!(said.contains("unrecognized subcommand 'qeue'"), "{said}");
    assert!(said.contains("lanes.toml"), "{said}");
}

/// `co cargo` puts what the queue starts into it, its command read behind options and by its short name, and the run
/// finds the real cargo behind its stand-in; a light command starts at once, past the stand-in too; what acts in the
/// owner's name, and all else, is refused. Breaks: leave the stand-ins' folder on the PATH of a run, or of what starts at
/// once; read the command as the second word; start at once what is not light; count a version behind a command as a
/// question; queue another toolchain; or let a publish through.
#[test]
fn co_cargo_queues_what_the_queue_starts_runs_light_commands_and_refuses_the_rest() {
    let case = Case::new();
    let stand_in = format!(
        "#!/bin/sh\n# co shim\necho \"stand-in $*\" >> '{}'\nexit 2\n",
        case.path("journal").display()
    );
    case.path("builds/cargo")
        .script(&stand_in)
        .expect("a stand-in");
    let forge = format!(
        "#!/bin/sh\necho \"forge $*\" >> '{}'\n",
        case.path("journal").display()
    );
    case.path("bin/forge").script(&forge).expect("a program");
    let start = |program: &str, args: &[&str]| {
        let mut command = case.co(&case.path("clone"), "ada");
        command.arg(program).args(args).output().expect("co runs")
    };
    let cargo = |args: &[&str]| start("cargo", args);
    let queued = cargo(&["-q", "t", "-p", "engine", "a_name"]);
    assert!(
        queued.status.success(),
        "{}",
        String::from_utf8_lossy(&queued.stderr)
    );
    case.ended(1);
    assert_eq!(case.journal(), "cargo test -q -p engine a_name\n");
    let now = cargo(&["metadata", "--no-deps"]);
    assert!(
        now.status.success(),
        "{}",
        String::from_utf8_lossy(&now.stderr)
    );
    let version = cargo(&["-V"]);
    assert!(
        version.status.success(),
        "{}",
        String::from_utf8_lossy(&version.stderr)
    );
    let configured = start("forge", &["--root", "x", "config"]);
    assert!(
        configured.status.success(),
        "{}",
        String::from_utf8_lossy(&configured.stderr)
    );
    let ran = "cargo test -q -p engine a_name\ncargo metadata --no-deps\ncargo -V\nforge --root x config\n";
    assert_eq!(case.journal(), ran);
    let listed = case.passes("ada", &["list", "--all"]);
    assert_eq!(
        listed
            .lines()
            .filter(|line| line.contains("cargo metadata"))
            .count(),
        0,
        "{listed}"
    );
    let heavy: [(&str, &[&str]); 5] = [
        ("cargo", &["install", "x"]),
        ("cargo", &["install", "x", "--version", "1.0.0"]),
        ("cargo", &["--locked", "rustc"]),
        ("cargo", &["fix"]),
        ("forge", &["build"]),
    ];
    for (program, words) in heavy {
        let refused = start(program, words);
        assert!(!refused.status.success(), "{program} {words:?}");
        let said = String::from_utf8_lossy(&refused.stderr);
        assert!(
            said.contains("is neither started by the queue nor light"),
            "{words:?}: {said}"
        );
    }
    let toolchain = cargo(&["+nightly", "t", "-p", "engine", "a_name"]);
    assert!(!toolchain.status.success());
    let said = String::from_utf8_lossy(&toolchain.stderr);
    assert!(said.contains("never `+nightly`"), "{said}");
    let owners: [&[&str]; 5] = [
        &["publish"],
        &["-q", "publish"],
        &["--locked", "publish"],
        &["--config", "x=1", "publish"],
        &["--color", "never", "yank", "a"],
    ];
    for words in owners {
        let refused = cargo(words);
        assert!(!refused.status.success(), "{words:?}");
        let said = String::from_utf8_lossy(&refused.stderr);
        assert!(
            said.contains("acts in the owner's name"),
            "{words:?}: {said}"
        );
    }
    assert_eq!(case.journal(), ran);
}

/// A stand-in's call whose run goes into the queue ends without success and says that no result is there yet, so a
/// script stops; a light one ends with the program's own code. Breaks: end a stand-in's queued call with 0; or end a light
/// one with the queue's code.
#[test]
fn a_stand_in_s_queued_call_ends_without_a_result_and_a_light_one_with_its_own() {
    let case = Case::new();
    let start = |args: &[&str]| {
        let mut command = case.co(&case.path("clone"), "ada");
        command
            .arg("cargo")
            .arg("--stand-in")
            .args(args)
            .output()
            .expect("co runs")
    };
    let queued = start(&["t", "-p", "engine", "a_name"]);
    assert_eq!(queued.status.code(), Some(i32::from(QUEUED)));
    let said = String::from_utf8_lossy(&queued.stdout);
    assert!(said.contains("cargo: no result yet"), "{said}");
    case.ended(1);
    let light = start(&["metadata", "--no-deps"]);
    assert!(
        light.status.success(),
        "{}",
        String::from_utf8_lossy(&light.stderr)
    );
    assert_eq!(
        case.journal(),
        "cargo test -p engine a_name\ncargo metadata --no-deps\n"
    );
}

/// A stand-in's call that GitHub's jobs answered queues nothing, says the answer and ends with it, so a script goes on.
/// Break: tell it that the run is in the queue, or end it with the queue's code.
#[test]
fn a_stand_in_s_call_that_github_answered_ends_with_the_answer() {
    let case = Case::new();
    case.checked("success");
    let answered = case.stand_in("cargo", &["test"]);
    let said = String::from_utf8_lossy(&answered.stdout);
    assert_eq!(answered.status.code(), Some(0), "{said}");
    assert!(said.starts_with("not queued: on GitHub"), "{said}");
    assert!(!said.contains("no result yet"), "{said}");
    assert_eq!(
        case.passes("ada", &["list", "--all"]),
        "the queue is empty\n"
    );
    assert_eq!(case.journal(), "");
}

/// A stand-in's call whose named test failed on GitHub ends without success, so `cargo test && git push` stops. Break:
/// end it with 0, as a passed answer does.
#[test]
fn a_stand_in_s_call_that_github_answered_red_ends_without_success() {
    let (company, case) = Case::scripted("");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let ci = "ci = { check = \"ci\", covers = [\"cargo test\"] }";
    assert!(settings.contains(ci), "{settings}");
    let named = "ci = { check = \"ci\", tests = \"Tests\", covers = [\"cargo test\"] }";
    fs::write(&lanes, settings.replacen(ci, named, 1)).expect("the settings");
    let log = "2026-12-17T10:00:00.0000000Z         FAIL [   0.004s] (1/1) engine::suite turns::second\n";
    case.tested("failure", Some(log));
    let answered = case.stand_in("cargo", &["test", "-p", "engine", "turns::second"]);
    let said = String::from_utf8_lossy(&answered.stdout);
    assert_eq!(answered.status.code(), Some(1), "{said}");
    assert!(
        said.contains("these failed: engine::suite turns::second"),
        "{said}"
    );
    assert!(!said.contains("no result yet"), "{said}");
    assert_eq!(case.journal(), "");
}

/// A light command starts at once for a stand-in and for `co cargo` typed by hand alike. Breaks: refuse a stand-in's
/// `cargo clean`, refuse either one's `cargo update`, or keep a light list for each.
#[test]
fn a_stand_in_and_co_cargo_start_the_same_light_commands() {
    let case = Case::new();
    let cleaned = case.stand_in("cargo", &["clean", "-p", "engine"]);
    assert!(
        cleaned.status.success(),
        "{}",
        String::from_utf8_lossy(&cleaned.stderr)
    );
    let updated = case.stand_in("cargo", &["update", "--dry-run"]);
    assert!(
        updated.status.success(),
        "{}",
        String::from_utf8_lossy(&updated.stderr)
    );
    let by_hand = case
        .co(&case.path("clone"), "ada")
        .args(["cargo", "update", "--dry-run"])
        .output()
        .expect("co runs");
    assert!(
        by_hand.status.success(),
        "{}",
        String::from_utf8_lossy(&by_hand.stderr)
    );
    assert_eq!(
        case.journal(),
        "cargo clean -p engine\ncargo update --dry-run\ncargo update --dry-run\n"
    );
}

/// A light command starts the daemon's copy of the folder's toolchain with the session's own settings of rustup left
/// out, so `RUSTUP_TOOLCHAIN` picks no other toolchain, with the toolchain's programs first on PATH, its rustc and the
/// sessions' own CARGO_HOME. Breaks: pass the session's settings of rustup, cargo or rustc to rustup or to the copy; leave
/// the toolchain's programs off PATH, or RUSTC out; or give the copy the shared CARGO_HOME.
#[test]
fn a_light_command_starts_the_copy_of_the_folder_s_toolchain() {
    let case = Case::new();
    let ran = case
        .co(&case.path("clone"), "ada")
        .args(["cargo", "tree"])
        .env("RUSTUP_TOOLCHAIN", FORMAT)
        .env("CARGO_HOME", case.path(".cargo"))
        .env("CARGO_TARGET_DIR", case.path("elsewhere"))
        .env("RUSTC_WRAPPER", "wrapper")
        .output()
        .expect("co runs");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(case.journal(), "cargo tree\n");
    let store = StoreId::of(case.folder.root()).expect("a store");
    let own = Home::at(case.home.path()).members_dir(&store).join("cargo");
    assert!(
        own.is_dir(),
        "the sessions' CARGO_HOME at {}",
        own.display()
    );
    let got = fs::read_to_string(case.path("got")).expect("what cargo got");
    let programs = case.path(&format!(".rustup/toolchains/{STABLE}/bin"));
    assert_eq!(
        got,
        format!(
            "{0}\nCARGO_HOME={1}\nRUSTC={0}/rustc\nRUSTC_WORKSPACE_WRAPPER=\nRUSTC_WRAPPER=\nRUSTFLAGS=\n",
            programs.display(),
            own.display()
        )
    );
}

/// The real cargo in a clone whose settings name both wrappers and flags that no rustc takes, beside a variable, a target's
/// flags and an alias that stay, and a `cargo-fmt` in the sessions' CARGO_HOME. Breaks: leave out one of the three
/// variables; refuse a setting that starts nothing; or leave the folder of that `cargo-fmt` off PATH, and cargo takes it
/// before the toolchain's.
#[test]
fn a_light_command_keeps_to_the_toolchain() {
    let (company, case) = Case::scripted("");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    fs::write(&lanes, format!("by_hand = [\"cargo fmt\"]\n{settings}"))
        .expect("the settings");
    let real = Path::new(env!("CARGO"));
    for name in ["cargo", "rustc"] {
        let program = case.path(&format!(".rustup/toolchains/{STABLE}/bin/{name}"));
        let real = real.with_file_name(name);
        program
            .script(&format!("#!/bin/sh\nexec '{}' \"$@\"\n", real.display()))
            .expect("a program");
    }
    let kept = case.kept();
    kept.lay(&Kept::Cargo(STABLE.parse().expect("a toolchain")))
        .expect("a copy");
    let started = case.path("started");
    let wrapper = case.path("wrapper");
    wrapper
        .script(&format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\nexec \"$@\"\n",
            started.display()
        ))
        .expect("a wrapper");
    let clone = case.path("clone");
    for (file, text) in [
        (
            "Cargo.toml",
            "[package]\nname = \"engine\"\nedition = \"2024\"\n[workspace]\n".to_owned(),
        ),
        ("src/lib.rs", String::new()),
        (
            ".cargo/config.toml",
            format!(
                "paths = []\n[http]\ntimeout = 30\n[net]\nretry = 2\n[term]\ncolor = \"never\"\n\
                 [profile.dev]\nopt-level = 1\n[build]\nrustc-wrapper = '{0}'\nrustc-workspace-wrapper = '{0}'\nrustflags = [\"--no-such\"]\n\
                 [env]\nRUSTC_BOOTSTRAP = \"1\"\n[target.'cfg(unix)']\nrustflags = [\"--no-such\"]\n\
                 [alias]\nxtask = \"run -p xtask --\"\n",
                wrapper.display()
            ),
        ),
    ] {
        let path = clone.join(file);
        fs::create_dir_all(path.parent().expect("its folder")).expect("a folder");
        fs::write(path, text).expect("a file");
    }
    for command in ["generate-lockfile", "tree", "metadata", "fetch", "clean"] {
        let ran = case
            .co(&clone, "ada")
            .args(["cargo", command])
            .output()
            .expect("co runs");
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{command}: {said}");
        assert!(!started.exists(), "{command} started a wrapper");
    }
    let store = StoreId::of(case.folder.root()).expect("a store");
    let own = Home::at(case.home.path()).members_dir(&store).join("cargo");
    let formatted = case.path("formatted");
    for (folder, says) in [
        (
            case.path(&format!(".rustup/toolchains/{STABLE}/bin")),
            &formatted,
        ),
        (own.join("bin"), &started),
    ] {
        fs::create_dir_all(&folder).expect("a folder");
        folder
            .join("cargo-fmt")
            .script(&format!("#!/bin/sh\necho fmt >> '{}'\n", says.display()))
            .expect("a program");
    }
    let ran = case
        .co(&clone, "ada")
        .args(["cargo", "fmt"])
        .output()
        .expect("co runs");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{said}");
    assert!(formatted.exists() && !started.exists(), "{said}");
}

/// Each setting of a checkout by which cargo starts a program or takes in a library of its own is refused before cargo
/// starts, in either file, in a folder above, in the home and in the sessions' CARGO_HOME, and so is an option that reads
/// settings from elsewhere. Breaks: leave out one key, or pass one that nobody knows; leave out one file, one of the folders or one option; or look for an alias by
/// the long name alone.
#[test]
fn a_light_command_is_refused_where_the_checkout_starts_more() {
    const NEW: &str = ".cargo/config.toml";
    const OLD: &str = ".cargo/config";
    const SESSIONS: &str = "config.toml";
    let ways: [(&str, &str, &[&str], &str); 17] = [
        (
            NEW,
            "[registry]\ncredential-provider = [\"own\"]",
            &["fetch"],
            "`registry.credential-provider`",
        ),
        (
            NEW,
            "[registries.a]\ncredential-provider = \"own\"",
            &["tree"],
            "`registries.a.credential-provider`",
        ),
        (
            OLD,
            "[registry]\nglobal-credential-providers = [\"own\"]",
            &["fetch"],
            "`registry.global-credential-providers`",
        ),
        (
            NEW,
            "[credential-alias]\na = [\"own\"]",
            &["fetch"],
            "`credential-alias`",
        ),
        (NEW, "include = [\"more.toml\"]", &["tree"], "`include`"),
        (NEW, "[host]\nrunner = \"own\"", &["metadata"], "`host`"),
        (
            NEW,
            "[of-a-later-cargo]\nrunner = \"own\"",
            &["tree"],
            "`of-a-later-cargo`",
        ),
        (
            NEW,
            "[env]\nDYLD_INSERT_LIBRARIES = \"own\"",
            &["metadata"],
            "`env.DYLD_INSERT_LIBRARIES`",
        ),
        (
            OLD,
            "[env]\nLD_PRELOAD = { value = \"own\", relative = true }",
            &["metadata"],
            "`env.LD_PRELOAD`",
        ),
        (NEW, "[alias]\nfmt = \"run\"", &["fmt"], "`alias.fmt`"),
        (
            NEW,
            "[alias]\nxtask = \"run\"",
            &["xtask", "--help"],
            "`alias.xtask`",
        ),
        (NEW, "[alias]\nt = \"run\"", &["t", "--help"], "`alias.t`"),
        (
            "../.cargo/config.toml",
            "include = \"more.toml\"",
            &["tree"],
            "`include`",
        ),
        (
            "../../.cargo/config.toml",
            "[env]\nLD_PRELOAD = \"own\"",
            &["tree"],
            "`env.LD_PRELOAD`",
        ),
        (
            SESSIONS,
            "[env]\nLD_PRELOAD = \"own\"",
            &["tree"],
            "`env.LD_PRELOAD`",
        ),
        (
            NEW,
            "",
            &["--config", "more.toml", "tree"],
            "leave out `--config`",
        ),
        (NEW, "", &["-C../other", "tree"], "leave out `-C../other`"),
    ];
    for (file, settings, words, says) in ways {
        let (company, case) = Case::scripted("format = \"nightly-2026-08-10\"");
        let lanes = company.at("build/lanes.toml");
        let lanes_said = fs::read_to_string(&lanes).expect("the settings");
        fs::write(&lanes, format!("by_hand = [\"cargo fmt\"]\n{lanes_said}"))
            .expect("the settings");
        let start = case.path("clone/below");
        fs::create_dir(&start).expect("a folder");
        let store = StoreId::of(case.folder.root()).expect("a store");
        let sessions = Home::at(case.home.path()).members_dir(&store).join("cargo");
        let file = match file {
            SESSIONS => sessions.join(file),
            _ => start.join(file),
        };
        fs::create_dir_all(file.parent().expect("its folder")).expect("a folder");
        fs::write(&file, settings).expect("cargo's settings");
        let refused = case
            .co(&start, "ada")
            .arg("cargo")
            .args(words)
            .output()
            .expect("co runs");
        let said = String::from_utf8_lossy(&refused.stderr);
        assert!(!refused.status.success(), "{settings}: {words:?}");
        assert!(said.contains(says), "{settings}: {words:?}: {said}");
        assert_eq!(case.journal(), "", "{settings}: {words:?}");
    }
}

/// A run starts the daemon's copy where the original refuses: over the clone, over the lane's copy and for a commit, with
/// the toolchain that its folder or its caller's variable names, whose programs all that it starts finds. Breaks: start
/// the original in one of them; let a caller name the toolchain of a commit's run; or put the toolchain's own cargo first.
#[test]
fn a_run_starts_the_copy_of_the_toolchain_that_is_named() {
    let test = ["--", "cargo", "test", "-p", "engine", "a_name"];
    let clone = || Case::scripted("");
    let copy = || Case::copied("exit 1");
    type Made<'a> = &'a dyn Fn() -> (Renamed, Case);
    let cases: [(Made<'_>, bool, Option<&str>, &str); 4] = [
        (&clone, false, None, "cargo"),
        (&clone, false, Some(FORMAT), "cargo +nightly-2026-08-10"),
        (&copy, false, None, "cargo"),
        (&copy, true, Some(FORMAT), "cargo"),
    ];
    for (at, (made, of_commit, variable, says)) in cases.into_iter().enumerate() {
        let (company, case) = made();
        case.locks(&company, true, "~/.cargo/bin");
        fs::write(case.path("clone/read.rs"), "").expect("a file");
        let commit = case.path("clone").commit_all("a change");
        let commit = ["--mac", "macos", "--commit", commit.trim()];
        let commit = if of_commit { &commit[..] } else { &[] };
        let mut add = case.closed("ada", &[commit, &test[..]].concat());
        add.envs(variable.map(|named| ("RUSTUP_TOOLCHAIN", named)));
        let ran = add.output().expect("co runs");
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{at}: {said}");
        case.passed(1);
        assert_eq!(
            case.journal(),
            format!("{says} test -p engine a_name\n"),
            "{at}"
        );
        let toolchain = if says == "cargo" { STABLE } else { FORMAT };
        let copies = case.kept().copies.join("cargo").join(toolchain);
        let got = fs::read_to_string(case.path("got")).expect("what cargo got");
        let first = Path::new(got.lines().next().expect("a folder"));
        assert_eq!(
            first.canonicalize().expect("a folder"),
            copies.canonicalize().expect("the copy's folder"),
            "{at}: {got}"
        );
        let names = format!("RUSTUP_TOOLCHAIN={toolchain}");
        assert!(got.lines().any(|line| line == names), "{at}: {got}");
    }
}

/// Rustup's cargo alone reads the word `+<toolchain>`, which the queue starts where the settings list `cargo` whole. Breaks: hand it to the copy, or start that of another toolchain than
/// the word names, whatever the caller's variable says.
#[test]
fn a_run_starts_the_copy_of_the_toolchain_that_its_command_names() {
    let (company, case) = Case::scripted("");
    case.locks(&company, true, "~/.cargo/bin");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let every = settings.replacen("programs = [", "programs = [\"cargo\", ", 1);
    fs::write(&lanes, every).expect("the settings");
    let word = format!("+{FORMAT}");
    let mut add = case.closed(
        "ada",
        &["--", "cargo", &word, "test", "-p", "engine", "a_name"],
    );
    let ran = add
        .env("RUSTUP_TOOLCHAIN", STABLE)
        .output()
        .expect("co runs");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{said}");
    case.passed(1);
    assert_eq!(
        case.journal(),
        format!("cargo {word} test -p engine a_name\n")
    );
    let got = fs::read_to_string(case.path("got")).expect("what cargo got");
    let names = format!("RUSTUP_TOOLCHAIN={FORMAT}");
    assert!(got.lines().any(|line| line == names), "{got}");
}

/// Breaks: put the copies first for a team lead, whom the lock does not hold, or for a company whose lock is off or closes other
/// folders: rustup no longer chooses the toolchain there.
#[test]
fn a_run_starts_the_original_where_the_lock_does_not_close_it() {
    for (name, on, kept) in [
        ("lead", true, "~/.cargo/bin"),
        ("ada", false, "~/.cargo/bin"),
        ("ada", true, "~/.cargo/registry"),
    ] {
        let (company, case) = Case::scripted("");
        case.locks(&company, on, kept);
        let mut add =
            case.closed(name, &["--", "cargo", "test", "-p", "engine", "a_name"]);
        case.path(".cargo/bin/cargo")
            .script(&format!(
                "#!/bin/sh\necho \"original $*\" >> '{}'\n",
                case.path("journal").display()
            ))
            .expect("a cargo");
        let ran = add.output().expect("co runs");
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{name}, {kept}: {said}");
        case.passed(1);
        assert_eq!(
            case.journal(),
            "original test -p engine a_name\n",
            "{name}, {kept}"
        );
    }
}

/// A script works on the files as they were queued, wherever it lays them. Break: ask rustup in the clone, which may have changed
/// since, for the toolchain.
#[test]
fn a_run_by_a_script_takes_the_toolchain_that_its_files_name() {
    let (company, case) = Case::scripted("run = \"over.sh\"");
    case.locks(&company, true, "~/.cargo/bin");
    let over = "#!/bin/sh\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n";
    company.at("over.sh").script(over).expect("a script");
    fs::write(case.path("clone/rust-toolchain"), format!("{FORMAT}\n")).expect("a file");
    let ran = case
        .closed("ada", &["--", "cargo", "test", "-p", "engine", "a_name"])
        .output()
        .expect("co runs");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{said}");
    case.passed(1);
    assert_eq!(
        case.journal(),
        format!("cargo +{FORMAT} test -p engine a_name\n")
    );
}

/// A run of a member to whom the lock closes the shared registry unpacks into the sessions' own CARGO_HOME; one of a team
/// lead, whom the lock does not hold, takes nothing that a session wrote. Breaks: give either the other's.
#[test]
fn a_run_unpacks_where_the_lock_lets_its_member_write() {
    for (name, theirs) in [("ada", true), ("lead", false)] {
        let (company, case) = Case::scripted("");
        case.locks(&company, true, "~/.cargo");
        let mut add =
            case.closed(name, &["--", "cargo", "test", "-p", "engine", "a_name"]);
        let shared = case.path(".cargo");
        if !theirs {
            let cargo = case.path(&format!(".rustup/toolchains/{STABLE}/bin/cargo"));
            fs::copy(cargo, shared.join("bin/cargo")).expect("a cargo");
        }
        let ran = add.env("CARGO_HOME", &shared).output().expect("co runs");
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{name}: {said}");
        case.passed(1);
        let store = StoreId::of(case.folder.root()).expect("a store");
        let own = Home::at(case.home.path()).members_dir(&store).join("cargo");
        let home = if theirs { &own } else { &shared };
        let got = fs::read_to_string(case.path("got")).expect("what cargo got");
        let names = format!("CARGO_HOME={}", home.display());
        assert!(got.lines().any(|line| line == names), "{name}: {got}");
        assert_eq!(own.is_dir(), theirs, "{name}");
    }
}

/// Breaks: start Foundry's own forge in a run, which the lock refuses.
#[test]
fn a_run_starts_the_copy_of_forge() {
    let (company, case) = Case::scripted("");
    case.locks(&company, true, "~/.foundry/bin");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let programs = settings.replacen("programs = [", "programs = [\"forge test\", ", 1);
    fs::write(&lanes, programs).expect("the settings");
    let journal = case.path("journal");
    let says = format!("#!/bin/sh\necho \"$0 $*\" >> '{}'\n", journal.display());
    case.path(".foundry/bin/forge")
        .script(&says)
        .expect("a forge");
    let copy = case.kept().lay(&Kept::Forge).expect("a copy");
    let ran = case
        .closed("ada", &["--", "forge", "test"])
        .output()
        .expect("co runs");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{said}");
    case.passed(1);
    assert_eq!(case.journal(), format!("{} test\n", copy.display()));
}

/// Where rustup names no toolchain, the run starts the cargo of its PATH, and its log says why it has no copy. Breaks: end
/// the run there, or say nothing.
#[test]
fn a_run_without_a_copy_starts_the_cargo_of_its_path_and_says_why() {
    let (company, case) = Case::scripted("");
    case.locks(&company, true, "~/.cargo/bin");
    let mut add = case.closed("ada", &["--", "cargo", "test", "-p", "engine", "a_name"]);
    let rustup = "#!/bin/sh\necho 'no default toolchain' >&2\nexit 1\n";
    case.path(".cargo/bin/rustup")
        .script(rustup)
        .expect("a rustup");
    let ran = add.output().expect("co runs");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{said}");
    case.ended(1);
    let log = Home::at(case.home.path()).work().join("runs/1.log");
    let log = fs::read_to_string(log).expect("the log");
    assert!(
        log.contains("cargo starts without the daemon's copy: rustup names no toolchain here: no default toolchain")
            && log.contains("Operation not permitted"),
        "{log}"
    );
}

/// A package that cargo left half unpacked in the sessions' CARGO_HOME goes aside before the copy starts, and a whole one
/// stays. Breaks: start the copy first, or look into the CARGO_HOME of the session that called.
#[test]
fn a_half_unpacked_package_of_the_sessions_cargo_home_goes_aside_before_cargo_starts() {
    let case = Case::new();
    let store = StoreId::of(case.folder.root()).expect("a store");
    let own = Home::at(case.home.path()).members_dir(&store).join("cargo");
    let sources = own.join("registry/src/index.crates.io-0123456789abcdef");
    for (package, file) in [("whole-1.0.0", ".cargo-ok"), ("half-1.2.2", ".env")] {
        fs::create_dir_all(sources.join(package)).expect("a package");
        fs::write(sources.join(package).join(file), "").expect("its file");
    }
    let ran = case
        .co(&case.path("clone"), "ada")
        .args(["cargo", "tree"])
        .env("CARGO_HOME", case.path(".cargo"))
        .output()
        .expect("co runs");
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert_eq!(case.journal(), "cargo tree\n");
    assert!(sources.join("whole-1.0.0/.cargo-ok").exists());
    assert!(!sources.join("half-1.2.2").exists());
    let aside = own.join("registry/aside/index.crates.io-0123456789abcdef");
    let moved: Vec<_> = fs::read_dir(&aside)
        .expect("the packages aside")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    assert!(
        matches!(moved.as_slice(), [one] if one.join(".env").exists()),
        "{moved:?}"
    );
}

/// A stand-in's command that is neither light nor the queue's is refused, as `co cargo` refuses it, and the refusal
/// names the way on. Breaks: start a stand-in's `cargo install` or `cargo package` at once, or refuse them without a way.
#[test]
fn a_stand_in_refuses_what_is_neither_light_nor_queued() {
    let case = Case::new();
    let ways: [(&[&str], &str); 3] = [
        (
            &["install", "cargo-deny", "--locked"],
            "`co run add`, or ask the lead",
        ),
        (&["package"], "a help, a version or a list"),
        (&["fix"], "a help, a version or a list"),
    ];
    for (words, way) in ways {
        let refused = case.stand_in("cargo", words);
        assert!(!refused.status.success(), "{words:?}");
        let said = String::from_utf8_lossy(&refused.stderr);
        assert!(
            said.contains("is neither started by the queue nor light")
                && said.contains(way),
            "{words:?}: {said}"
        );
    }
    assert_eq!(case.journal(), "");
}

/// A stand-in's `forge fmt` starts at once in its clone, and one pointed past it, or `forge install`, is refused with the
/// way on. Breaks: refuse `forge fmt`, start it with `--root` or `--config-path`, or start `forge install`.
#[test]
fn a_stand_in_formats_solidity_in_its_clone_alone() {
    let case = Case::new();
    let forge = format!(
        "#!/bin/sh\necho \"forge $*\" >> '{}'\n",
        case.path("journal").display()
    );
    case.path("bin/forge").script(&forge).expect("a program");
    let formatted = case.stand_in("forge", &["fmt", "--check"]);
    assert!(
        formatted.status.success(),
        "{}",
        String::from_utf8_lossy(&formatted.stderr)
    );
    let refused: [(&[&str], &str); 4] = [
        (&["fmt", "--root", "/elsewhere"], "leave out `--root`"),
        (
            &["fmt", "--root=/elsewhere"],
            "leave out `--root=/elsewhere`",
        ),
        (
            &["--config-path", "/x.toml", "fmt"],
            "leave out `--config-path`",
        ),
        (&["install", "a/b"], "ask the lead"),
    ];
    for (words, way) in refused {
        let said = case.stand_in("forge", words);
        assert!(!said.status.success(), "{words:?}");
        let said = String::from_utf8_lossy(&said.stderr);
        assert!(said.contains(way), "{words:?}: {said}");
    }
    assert_eq!(case.journal(), "forge fmt --check\n");
}

/// A light command that removes files stays in its clone: `cargo clean` names no other target folder, manifest,
/// settings or folder to start in. Break: leave `clean` out of `past_clone`, or match the short `-C` only when it stands
/// alone.
#[test]
fn a_light_command_that_removes_files_stays_in_its_clone() {
    let case = Case::new();
    let refused: [&[&str]; 7] = [
        &["clean", "--target-dir", "/elsewhere"],
        &["clean", "--target-dir=/elsewhere"],
        &["clean", "--manifest-path", "/elsewhere/Cargo.toml"],
        &["clean", "--config", "build.target-dir='/elsewhere'"],
        &["-C", "/elsewhere", "clean"],
        &["-C/elsewhere", "clean"],
        &["--config=build.target-dir='/elsewhere'", "clean"],
    ];
    for words in refused {
        let said = case.stand_in("cargo", words);
        assert!(!said.status.success(), "{words:?}");
        let said = String::from_utf8_lossy(&said.stderr);
        assert!(
            said.contains("writes in the clone it starts in alone: leave out"),
            "{words:?}: {said}"
        );
    }
    let cleaned = case.stand_in("cargo", &["clean"]);
    assert!(
        cleaned.status.success(),
        "{}",
        String::from_utf8_lossy(&cleaned.stderr)
    );
    assert_eq!(case.journal(), "cargo clean\n");
}

/// A stand-in's command that acts in the owner's name stays refused. Break: start a stand-in's `cargo publish`.
#[test]
fn a_stand_in_refuses_what_is_the_owner_s() {
    let case = Case::new();
    let refused = case.stand_in("cargo", &["publish"]);
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("acts in the owner's name"), "{said}");
    assert_eq!(case.journal(), "");
}

/// A stand-in's command that the settings add to the queue's programs goes into the queue. Break: start a stand-in's
/// `cargo miri test` at once once `programs` names it.
#[test]
fn a_stand_in_queues_what_the_settings_add() {
    let (company, case) = Case::scripted("");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let programs = "programs = [\"cargo test\", \"cargo check\", \"cargo clippy\"]";
    assert!(settings.contains(programs), "{settings}");
    fs::write(
        &lanes,
        settings.replacen(programs, "programs = [\"cargo test\", \"cargo miri\"]", 1),
    )
    .expect("the settings");
    let queued = case.stand_in("cargo", &["miri", "test"]);
    assert_eq!(queued.status.code(), Some(i32::from(QUEUED)));
    case.ended(1);
    assert_eq!(case.journal(), "cargo miri test\n");
}

/// `co run hand` starts a script that `by_hand` names with the real cargo before the stand-in, as the script writes its
/// build into the clone, and refuses any other. Breaks: leave the stand-ins on the script's PATH, or start a script the
/// settings don't name.
#[test]
fn hand_starts_a_named_script_past_the_stand_ins() {
    let (company, case) = Case::scripted("");
    let lanes = company.at("build/lanes.toml");
    let settings = fs::read_to_string(&lanes).expect("the settings");
    let programs = "programs = [\"cargo test\", \"cargo check\", \"cargo clippy\"]";
    assert!(settings.contains(programs), "{settings}");
    let named = format!("{programs}\nby_hand = [\"vendor.sh\"]");
    fs::write(&lanes, settings.replacen(programs, &named, 1)).expect("the settings");
    let stand_in = format!(
        "#!/bin/sh\n# co shim\necho \"stand-in $*\" >> '{}'\nexit 75\n",
        case.path("journal").display()
    );
    case.path("builds/cargo")
        .script(&stand_in)
        .expect("a stand-in");
    let script = "#!/bin/sh\nset -e\ncargo build --release\n";
    case.path("clone/vendor.sh")
        .script(script)
        .expect("a script");
    case.path("clone/other.sh")
        .script(script)
        .expect("a script");
    let started = case
        .command(&case.path("clone"), "ada", &["hand", "./vendor.sh"])
        .output()
        .expect("co runs");
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    assert_eq!(case.journal(), "cargo build --release\n");
    let refused = case
        .command(&case.path("clone"), "ada", &["hand", "./other.sh"])
        .output()
        .expect("co runs");
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(
        said.contains("`other.sh` is not named by `by_hand`"),
        "{said}"
    );
    assert_eq!(case.journal(), "cargo build --release\n");
}

/// Breaks: read every task's log to compute `caller.leads` during `co run add`, or to tell whether the review that its chat
/// works on is over; read the staff log more than once; or
/// scan all tasks when `--task` and `--row` name a row excepted from a partial hold.
#[test]
fn add_reads_no_task_logs_and_reads_the_staff_once() {
    let case = Case::new();
    for number in 0..5 {
        case.folder
            .create(&format!("Other {number}"), &session("local_manager"));
    }
    let counts = |args: &[&str]| -> (u64, u64) {
        let mut command = case.command(&case.path("clone"), "ada", args);
        command.env("RUST_LOG", "co_cli=debug");
        let output = command.output().expect("co runs");
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        let used = stderr
            .lines()
            .find_map(|line| {
                line.split_once("what the command asked of the system ")
                    .map(|(_, rest)| rest)
            })
            .expect("the counts line");
        let count = |name: &str| -> u64 {
            used.split(' ')
                .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
                .and_then(|value| value.parse().ok())
                .expect("a count")
        };
        (count("files"), count("looks"))
    };

    case.given("ada", &["developer/review/ada/engine#7"]);
    let (files, looks) =
        counts(&["add", "--", "cargo", "test", "-p", "engine", "a_name"]);
    case.ended(1);
    assert_eq!(
        (files, looks),
        (1, 0),
        "only staff/events.jsonl once, zero task looks"
    );

    case.plans();
    case.holds_but(&["Brakes"]);
    let (files, looks) = counts(&[
        "add", "--task", &case.task, "--row", "Brakes", "--", "cargo", "test", "-p",
        "engine", "a_name",
    ]);
    case.ended(2);
    assert_eq!(
        (files, looks),
        (4, 0),
        "only staff/events.jsonl, the named task's plan.md and twice the file of the run before, zero task looks"
    );
}

/// The index of a commit whose `one` and `two` each have a test.
pub(crate) const TWO_TESTS: &str = r#"{"commit":"COMMIT","items":[],"tests":{"commit":"COMMIT","files":[],"left_out":[["src/mac.rs","it_wakes"]],"lacks":[],
  "scripts":{},"links":{"packages":{"":{"name":"engine","workspace":"",
  "targets":{"src/lib.rs":"Library","tests/engine.rs":{"Test":"engine"}}}},"pieces":[
    {"package":"engine","name":"engine one().","file":"src/lib.rs","first":1,"last":3,"test":null,"for_tests":false,
     "uses":[],"by_trait":[],"means":0,"stands_for":null,"reads":[]},
    {"package":"engine","name":"engine two().","file":"src/lib.rs","first":5,"last":7,"test":null,"for_tests":false,
     "uses":[],"by_trait":[],"means":0,"stands_for":null,"reads":[]},
    {"package":"engine","name":"engine reads_one().","file":"tests/engine.rs","first":1,"last":4,
     "test":"engine::engine","for_tests":true,"uses":[0],"by_trait":[],"means":0,"stands_for":null,"reads":[]},
    {"package":"engine","name":"engine reads_two().","file":"tests/engine.rs","first":6,"last":9,
     "test":"engine::engine","for_tests":true,"uses":[1],"by_trait":[],"means":0,"stands_for":null,"reads":[]}]}}}"#;

/// The code that [`TWO_TESTS`] reads.
pub(crate) const ENGINE: &str =
    "pub fn one() -> u8 {\n    1\n}\n\npub fn two() -> u8 {\n    2\n}\n";

/// A clone with the engine.
pub(crate) trait Engine {
    /// Commits it with its two tests; the commit.
    fn lays_the_engine(&self) -> String;
}

impl Engine for PathBuf {
    fn lays_the_engine(&self) -> String {
        let tests = "#[test]\nfn reads_one() {\n    engine::one();\n}\n\n#[test]\nfn reads_two() {\n    engine::two();\n}\n";
        for folder in ["src", "tests"] {
            fs::create_dir(self.join(folder)).expect("a folder");
        }
        for (file, text) in [
            ("Cargo.toml", "[package]\nname = \"engine\"\n"),
            ("README.md", "An engine.\n"),
            ("src/lib.rs", ENGINE),
            ("src/mac.rs", "#[test]\nfn it_wakes() {}\n"),
            ("tests/engine.rs", tests),
        ] {
            fs::write(self.join(file), text).expect("a file");
        }
        self.commit_all("the engine")
    }
}

/// Break: say of a run without a list no more than that, or that the daemon makes one now, while that build waits.
#[test]
fn a_run_without_a_list_says_what_goes_before_the_build_of_one() {
    let (_company, case) = Case::scripted("");
    let clone = case.path("clone");
    let main = clone.lays_the_engine();
    clone.holds_origins("main", &main);
    fs::write(clone.join("src/lib.rs"), ENGINE.replace("    1", "    3"))
        .expect("a file");
    let stand_in = StandIn {
        home: case.home.path(),
        tasks: case.folder.root(),
    };
    stand_in.serve(|_: Request<PointAsk>| {
        Answer::of(&Pointing::Behind(Before {
            own: true,
            others: 1,
        }))
    });
    // A run of this machine alone, which GitHub's jobs do not answer.
    let here = [
        "add",
        "--mac",
        "macos",
        "--",
        "cargo",
        "test",
        "--workspace",
    ];
    let said = case.passes("ada", &here);
    let when = "the daemon makes one after builds of its own and 1 other build";
    assert!(said.contains(when), "{said}");
    case.ended(1);
}

/// Breaks: read the lists of the daemon's own look alone, or take one that no commit of main has.
#[test]
fn a_run_picks_its_tests_by_a_list_that_a_command_had_made() {
    let (_company, case) = Case::scripted("");
    let clone = case.path("clone");
    let main = clone.lays_the_engine();
    clone.holds_origins("main", &main);
    fs::write(clone.join("src/lib.rs"), ENGINE.replace("    1", "    3"))
        .expect("a file");
    // A run of this machine alone, which GitHub's jobs do not answer.
    let here = [
        "add",
        "--mac",
        "macos",
        "--",
        "cargo",
        "test",
        "--workspace",
    ];
    let said = case.passes("ada", &here);
    assert!(said.contains("has a list of its tests"), "{said}");
    case.ended(1);

    case.keeps_in(Shelf::pointed, &TWO_TESTS.replace("COMMIT", &main));

    let every = ["add", "--", "cargo", "test", "--workspace"];
    let said = case.passes("ada", &every);
    assert!(said.contains("1 of 2 tests run, those that"), "{said}");
    case.ended(2);
}

/// Break: have git fetch nothing for the member's own clone, and a function that it lacks as main has it picks no test.
#[test]
fn a_clone_that_fetches_on_demand_has_the_tests_of_its_change_picked() {
    let (_company, case) = Case::scripted("");
    let main = case.path("clone").lays_the_engine();
    case.path("clone").holds_origins("main", &main);
    case.keeps(&TWO_TESTS.replace("COMMIT", &main));
    let (clone, partial) = (case.path("clone"), case.path("partial"));
    fs::write(clone.join("src/lib.rs"), ENGINE.replace("    1", "    3"))
        .expect("a file");
    clone.commit_all("one is three");
    for key in ["uploadpack.allowFilter", "uploadpack.allowAnySHA1InWant"] {
        clone.run(&["config", key, "true"]);
    }
    let from = format!("file://{}", clone.display());
    let to = partial.display().to_string();
    clone.run(&[
        "clone",
        "-q",
        "-o",
        "near",
        "--filter=blob:none",
        &from,
        &to,
    ]);
    let origin = clone.run(&["remote", "get-url", "origin"]);
    partial.run(&["remote", "add", "origin", &origin]);
    partial.holds_origins("main", &main);
    let lacks = partial.run(&["rev-list", "--objects", "--missing=print", &main]);
    assert!(lacks.contains("\n?"), "it holds all: {lacks}");

    let every = ["add", "--", "cargo", "test", "--workspace"];
    let ran = case.run_in(&partial, "ada", &every);
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(said.contains("1 of 2 tests run, those that"), "{said}");
    case.ended(1);
}

/// Break: pick the tests of a commit over its clone, where a file that git may not fetch leaves some out.
#[test]
fn a_run_of_a_commit_runs_every_test_that_it_names() {
    let (_company, case) = Case::copied("");
    let main = case.path("clone").lays_the_engine();
    case.path("clone").holds_origins("main", &main);
    case.keeps(&TWO_TESTS.replace("COMMIT", &main));
    let clone = case.path("clone");
    fs::write(clone.join("src/lib.rs"), ENGINE.replace("    1", "    3"))
        .expect("a file");
    let commit = clone.commit_all("one is three");
    let every = ["--", "cargo", "test", "--workspace"];
    let of_commit = [&["add", "--mac", "macos", "--commit", &commit], &every[..]];
    let said = case.passes("ada", &of_commit.concat());
    assert!(said.contains("all tests run: which of them a"), "{said}");
    case.ended(1);
}

/// Breaks: leave the names in a commit unread, or let git fetch what the clone lacks for that, by the program that its
/// settings name.
#[test]
fn the_names_in_a_commit_are_read_by_no_program_of_the_clone() {
    let (company, case) = Case::copied("");
    let settings = company.at("bin/co.toml");
    let text = fs::read_to_string(&settings).expect("the settings");
    let public = text.replacen("public = [", "public = [\"ada/engine\", ", 1);
    assert_ne!(public, text);
    fs::write(&settings, public).expect("the settings");
    let clone = case.path("clone");
    fs::write(clone.join("read.rs"), "// Lovelace\n").expect("a file");
    let commit = clone.commit_all("a change");
    let every = ["--", "cargo", "test", "--workspace"];
    let of_commit = [&["add", "--mac", "macos", "--commit", &commit], &every[..]];
    let said = case.refused("ada", &of_commit.concat());
    assert!(said.contains("not queued: "), "{said}");

    let started = case.names_a_fetcher(&clone);
    let read = clone.run(&["rev-parse", "HEAD:read.rs"]);
    let (folder, rest) = read.split_at(2);
    fs::remove_file(clone.join(".git/objects").join(folder).join(rest)).expect("it goes");
    let said = case.refused("ada", &of_commit.concat());
    assert!(said.contains("nothing was searched: "), "{said}");
    assert!(!started.exists(), "a program of the clone's settings ran");
}

/// Breaks: start a test that cargo does not run in the folder; or say nothing of it.
#[test]
fn a_run_keeps_to_the_tests_of_the_workspace_that_its_folder_lies_in() {
    let (_company, case) = Case::scripted("");
    let clone = case.path("clone");
    let own = "pub fn one() -> u8 {\n    1\n}\n";
    for folder in ["src", "tests", "rust/src", "rust/tests"] {
        fs::create_dir_all(clone.join(folder)).expect("a folder");
    }
    let test = |name: &str| format!("#[test]\nfn {name}() {{\n    one();\n}}\n");
    for (file, text) in [
        ("src/lib.rs", own.to_owned()),
        ("tests/engine.rs", test("reads_one")),
        ("rust/src/lib.rs", own.to_owned()),
        ("rust/tests/wheel.rs", test("it_turns")),
    ] {
        fs::write(clone.join(file), text).expect("a file");
    }
    let main = clone.commit_all("two workspaces");
    clone.holds_origins("main", &main);
    let index = [
        ("COMMIT", main.as_str()),
        (r#"[["src/mac.rs","it_wakes"]]"#, "[]"),
        (
            r#""packages":{"#,
            r#""packages":{"rust":{"name":"wheel","workspace":"rust",
              "targets":{"rust/src/lib.rs":"Library","rust/tests/wheel.rs":{"Test":"wheel"}}},"#,
        ),
        (
            r#""package":"engine","name":"engine two().","file":"src/lib.rs","first":5,"last":7"#,
            r#""package":"wheel","name":"wheel one().","file":"rust/src/lib.rs","first":1,"last":3"#,
        ),
        (
            r#""package":"engine","name":"engine reads_two().","file":"tests/engine.rs","first":6,"last":9,
     "test":"engine::engine""#,
            r#""package":"wheel","name":"wheel it_turns().","file":"rust/tests/wheel.rs","first":1,"last":4,
     "test":"wheel::wheel""#,
        ),
    ];
    let index = index.iter().fold(TWO_TESTS.to_owned(), |text, (old, new)| {
        assert!(text.contains(old), "{old}");
        text.replace(old, new)
    });
    let store = StoreId::of(case.folder.root()).expect("a store");
    let state = Home::at(case.home.path()).state_dir(&store);
    let repo = "ada/engine".parse().expect("a repository");
    let index = Index::read(index.as_bytes()).expect("an index");
    Shelf::of(&state, &repo).keep(&index, None).expect("kept");

    let other = own.replace("    1", "    3");
    fs::write(clone.join("rust/src/lib.rs"), &other).expect("a file");
    let said = |folder: &str| {
        let ran = case
            .co(&clone.join(folder), "ada")
            .args(["run", "add", "--", "cargo", "test", "--workspace"])
            .output()
            .expect("co runs");
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        String::from_utf8(ran.stdout).expect("text")
    };
    let there =
        "1 that it can affect lies in the workspace in `rust/`: run it from there";
    let top = said("");
    assert!(top.contains("none of the 1 tests"), "{top}");
    assert!(top.contains(there), "{top}");
    let below = said("rust/src");
    assert!(below.contains("1 of 1 tests run"), "{below}");
    assert!(!below.contains("workspace in"), "{below}");
    case.ended(1);
    fs::write(clone.join("src/lib.rs"), &other).expect("a file");
    let both = said("");
    assert!(
        both.contains("1 of 1 tests run") && both.contains(there),
        "{both}"
    );
    let below = said("rust");
    let there = "1 that it can affect lies in the workspace at the top of the clone";
    assert!(below.contains(there), "{below}");
}

/// Breaks: run all of a test file, or start one that the change does not reach; run it whole where what it affects is not known; run
/// every test where a few are affected, or any where nothing tells which; name those only in what is said; start a run of none; leave
/// out why all of them run, or that some are not known; hold a commit that has a list against main's alone; leave out that no code
/// names a changed file; put names behind words that a test program reads otherwise; or let `--all` stand beside a command that names
/// its tests.
#[test]
fn a_run_of_every_test_keeps_to_those_that_the_change_in_the_folder_can_affect() {
    let (_company, case) = Case::scripted("");
    let clone = case.path("clone");
    let lib = ENGINE;
    let main = clone.lays_the_engine();
    clone.holds_origins("main", &main);
    fs::write(clone.join("src/lib.rs"), lib.replace("    1", "    3")).expect("a file");
    let every = ["add", "--", "cargo", "test", "--workspace"];
    // GitHub's jobs answer a run of all tests, but for one that this machine alone answers.
    let here = [
        "add",
        "--mac",
        "macos",
        "--",
        "cargo",
        "test",
        "--workspace",
    ];
    let said = case.passes("ada", &here);
    let none = format!(
        "all tests run: no commit of main at or before {} has",
        &main[..7]
    );
    assert!(said.contains(&none), "{said}");
    case.ended(1);

    case.keeps(&TWO_TESTS.replace("COMMIT", &main));
    let said = case.passes("ada", &every);
    assert!(said.contains("1 of 2 tests run, those that"), "{said}");
    assert!(said.contains("not known of 1 more, "), "{said}");
    assert!(!said.contains("no code names"), "{said}");
    case.ended(2);
    let listed = case.passes("ada", &["list", "2"]);
    assert!(
        listed.contains("cargo test --workspace (1 of 2 tests)"),
        "{listed}"
    );
    let all = [
        "add",
        "--mac",
        "macos",
        "--all",
        "the last one",
        "--",
        "cargo",
        "test",
        "--workspace",
    ];
    let said = case.passes("ada", &all);
    assert!(said.contains("all tests run: the last one\n"), "{said}");
    case.ended(3);
    let said = case.passes("ada", &[&here[..], &["--", "--nocapture"]].concat());
    assert!(
        said.contains("all tests run: the names of some would"),
        "{said}"
    );
    case.ended(4);
    let whole = "cargo test --workspace\n";
    let picked = "cargo test --workspace -- --exact reads_one\n";
    let printed = "cargo test --workspace -- --nocapture\n";
    assert_eq!(case.journal(), [whole, picked, whole, printed].concat());

    let of = |file: &'static str, words: &[&'static str]| {
        [
            &["add"],
            words,
            &["--", "cargo", "test", "--workspace", "--test", file],
        ]
        .concat()
    };
    let said = case.passes("ada", &of("engine", &[]));
    assert!(said.contains("1 of 2 tests run, those that"), "{said}");
    case.ended(5);
    let picked = "cargo test --workspace --test engine -- --exact reads_one\n";
    assert!(case.journal().ends_with(picked));
    // Cargo itself says that there is no such file.
    let said = case.passes("ada", &of("other", &[]));
    assert!(said.contains("the list has no test in `other`: it has none at this commit, or did not compile"), "{said}");
    case.ended(6);
    assert!(
        case.journal()
            .ends_with("cargo test --workspace --test other\n")
    );

    // Only a list of the changed files tells what this affects.
    fs::write(clone.join("src/lib.rs"), format!("#![no_std]\n{ENGINE}")).expect("a file");
    let of_file = [
        "add",
        "--",
        "cargo",
        "test",
        "--workspace",
        "--test",
        "other",
    ];
    for words in [&every[..], &of_file[..]] {
        let said = case.refused("ada", words);
        assert!(said.contains("no test ran: "), "{said}");
        assert!(said.contains("or name the test: "), "{said}");
    }
    fs::write(clone.join("src/lib.rs"), lib.replace("    1", "    3")).expect("a file");

    let commit = clone.commit_all("one is three");
    // A commit that has a list is told by that too: here the test of `one` is none any more.
    let of_commit = TWO_TESTS.replace("COMMIT", &commit);
    let of_one = r#""test":"engine::engine","for_tests":true,"uses":[0]"#;
    case.keeps(&of_commit.replace(of_one, r#""test":null,"for_tests":true,"uses":[0]"#));
    let said = case.passes("ada", &every);
    assert!(said.contains("can affect none of the 1 tests"), "{said}");
    fs::write(clone.join("src/lib.rs"), lib).expect("a file");
    clone.commit_all("one is one");

    fs::write(clone.join("src/lib.rs"), lib).expect("a file");
    fs::write(clone.join("README.md"), "One engine.\n").expect("a file");
    let said = case.passes("ada", &every);
    assert!(
        said.contains("nothing runs: ") && said.contains("none of the 2"),
        "{said}"
    );
    assert!(
        said.contains("no code names 1 of the changed files"),
        "{said}"
    );
    assert_eq!(case.passes("ada", &["list", "--all"]).lines().count(), 6);
    let named = [
        "add",
        "--all",
        "the last one",
        "--",
        "cargo",
        "test",
        "reads_one",
    ];
    let said = case.refused("ada", &named);
    assert!(
        said.contains("`--all` is for a run of every test"),
        "{said}"
    );
}

/// A system takes one megabyte of arguments at most. Break: hand the run to its process as an argument.
#[test]
fn a_run_of_more_tests_than_an_argument_holds_starts() {
    let (company, case) = Case::scripted("away = \"away\"");
    company
        .at("away")
        .script("#!/bin/sh\nexit 0\n")
        .expect("a script");
    let clone = case.path("clone");
    let commit = clone.lays_the_engine();
    clone.holds_origins("main", &commit);
    let long = format!("reads_{}", "x".repeat(1 << 20));
    case.keeps(
        &TWO_TESTS
            .replace("COMMIT", &commit)
            .replace(r#"[["src/mac.rs","it_wakes"]]"#, "[]")
            .replace("reads_one", &long),
    );
    fs::write(clone.join("src/lib.rs"), ENGINE.replace("    1", "    3"))
        .expect("a file");
    let every = [
        "add",
        "--server",
        "its name is no argument",
        "--",
        "cargo",
        "test",
        "--workspace",
    ];
    let said = case.passes("ada", &every);
    assert!(said.contains("1 of 2 tests run"), "{said}");
    case.ended(1);
}
