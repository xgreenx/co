//! The built program in a company from `co init`, asked about public projects of others: who reaches a commit of theirs, which
//! tests it can affect and what the lints find in it.

use std::{
    env,
    error::Error,
    fs,
    io::{
        self,
        BufRead,
        BufReader,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        Command,
        Stdio,
    },
    sync::mpsc::{
        self,
        Receiver,
        RecvTimeoutError,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_callers::{
    CLIPPY,
    Compiler,
};
use co_core::Home;
use tempfile::{
    Builder,
    TempDir,
};

/// The variable that names the program to try.
const PROGRAM: &str = "CO_PROGRAM";
/// Where co keeps what it knows, below the home that the user database names.
const KEPT: [&str; 2] = [".cache/co", ".local/state/co"];
/// How long a project may take until it is read, the build of its indexes included.
const READ: Duration = Duration::from_secs(420);
/// How long the daemon may take until it answers.
const STARTS: Duration = Duration::from_secs(120);

/// A commit of a public project, and what is known of it.
struct Project {
    address: &'static str,
    commit: &'static str,
    /// Each question of `co callers`, with what its answer names; nothing where any answer will do. Which tests a change can
    /// affect is known of Rust alone.
    names: &'static [(&'static str, Option<&'static str>)],
}

const PROJECTS: [Project; 3] = [
    // Rust: the program's own `run` reads `-` as standard input.
    Project {
        address: "https://github.com/sharkdp/hexyl",
        commit: "04d74bae472653625165eec1628afa2fcbc1cdbf",
        names: &[
            ("of", Some("src/main.rs")),
            ("tests", Some("tests")),
            ("lints", None),
        ],
    },
    // Solidity: a library's calls look whether the token has code.
    Project {
        address: "https://github.com/transmissions11/solmate",
        commit: "80d48c6f466a02458dad94ac72e19d0d3b51ca64",
        names: &[
            ("of", Some("SafeTransferLib")),
            ("lints", Some("src/utils/SafeTransferLib.sol")),
        ],
    },
    // TypeScript: a class takes one more kind of request.
    Project {
        address: "https://github.com/sindresorhus/ky",
        commit: "7b7dab8ea124193839700bab0ced7014d38d9080",
        names: &[("of", Some("Ky")), ("lints", None)],
    },
];

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The program to try.
struct Tried {
    program: PathBuf,
    /// The clippy that reads Rust for it; none for a release, which carries its own.
    clippy: Option<PathBuf>,
}

impl Tried {
    /// The one that `CO_PROGRAM` names, else the development build of the checkout `top` with the clippy that was built there.
    fn of(top: &Path) -> Tried {
        match env::var_os(PROGRAM) {
            Some(release) => Tried {
                program: release.into(),
                clippy: None,
            },
            None => Tried {
                program: top.join("target/debug/co"),
                clippy: Some(
                    top.join("clippy")
                        .join(Compiler::SERVES.version())
                        .join("target/release/co-clippy"),
                ),
            },
        }
    }
}

/// A user's first company, with its daemon. Its end removes what co kept for it.
struct Newcomer {
    home: TempDir,
    co: PathBuf,
    clippy: Option<PathBuf>,
    kept: [PathBuf; 2],
    daemon: Option<Daemon>,
}

/// The company's daemon, with each line that it writes.
struct Daemon {
    child: Child,
    lines: Receiver<String>,
}

impl Daemon {
    /// Waits until it writes a line, a while at most; an error once it ended.
    fn moves(&self) -> Outcome {
        match self.lines.recv_timeout(Duration::from_secs(5)) {
            Ok(_) | Err(RecvTimeoutError::Timeout) => Ok(()),
            Err(RecvTimeoutError::Disconnected) => Err("the daemon ended".into()),
        }
    }
}

impl Newcomer {
    /// One with the program `tried`; refused for a user who has a company, whose state it would write into.
    fn with(tried: Tried) -> Outcome<Newcomer> {
        let user = Home::of_user()?;
        let kept = KEPT.map(|folder| user.path().join(folder));
        if let Some(there) = kept.iter().find(|folder| folder.exists()) {
            return Err(format!("this user has a company: {}", there.display()).into());
        }
        // `co init` makes a company below the user's home alone.
        let home = Builder::new().prefix("newcomer-").tempdir_in(user.path())?;
        let mut newcomer = Newcomer {
            co: home.path().join("co"),
            home,
            clippy: tried.clippy,
            kept,
            daemon: None,
        };
        fs::copy(&tried.program, &newcomer.co)?;
        fs::create_dir(newcomer.company())?;
        for (name, value) in [
            ("user.name", "A Stranger"),
            ("user.email", "stranger@example.com"),
        ] {
            newcomer.git(newcomer.home.path(), &["config", "--global", name, value])?;
        }
        newcomer.ask(&newcomer.company(), &["init"])?;
        // The first program has no settings beside it.
        newcomer.co = newcomer.company().join("bin/co");
        let (reads, writes) = io::pipe()?;
        let mut daemon = newcomer.command(&newcomer.co, &newcomer.company());
        daemon
            .arg("daemon")
            .stdout(writes.try_clone()?)
            .stderr(writes);
        let child = daemon.spawn()?;
        // Its own ends of the pipe would keep the lines from ending with the daemon.
        drop(daemon);
        let (tells, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(reads).lines().map_while(Result::ok) {
                println!("daemon: {line}");
                if tells.send(line).is_err() {
                    break;
                }
            }
        });
        newcomer.daemon = Some(Daemon { child, lines });
        newcomer.asks(&newcomer.company(), &["task", "list"], STARTS)?;
        Ok(newcomer)
    }

    fn company(&self) -> PathBuf {
        self.home.path().join("company")
    }

    /// `program` in `folder`, with the user's toolchains and git's settings of the new home.
    fn command(&self, program: &Path, folder: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(folder)
            .env("GIT_CONFIG_GLOBAL", self.home.path().join("gitconfig"))
            .envs(self.clippy.iter().map(|clippy| (CLIPPY, clippy)))
            .stdin(Stdio::null());
        command
    }

    /// What `program` prints for `args`; an error with all it said where it fails.
    fn run(&self, program: &Path, folder: &Path, args: &[&str]) -> Outcome<String> {
        let ran = self.command(program, folder).args(args).output()?;
        let said = String::from_utf8_lossy(&ran.stdout).into_owned();
        if ran.status.success() {
            return Ok(said);
        }
        let wrong = String::from_utf8_lossy(&ran.stderr);
        let program = program.display();
        Err(format!("{program} {args:?}, {}:\n{said}{wrong}", ran.status).into())
    }

    fn git(&self, folder: &Path, args: &[&str]) -> Outcome<String> {
        self.run(Path::new("git"), folder, args)
    }

    fn ask(&self, folder: &Path, args: &[&str]) -> Outcome<String> {
        self.run(&self.co, folder, args)
    }

    /// The first answer of co to `args`; its last refusal where none came `within`.
    fn asks(&self, folder: &Path, args: &[&str], within: Duration) -> Outcome<String> {
        let since = Instant::now();
        loop {
            match self.ask(folder, args) {
                Err(_) if since.elapsed() < within => {
                    self.daemon.as_ref().map_or(Ok(()), Daemon::moves)?;
                }
                answered => return answered,
            }
        }
    }

    /// A clone of `project` that stands at its commit, as one of somebody who made it and has not pushed it.
    fn clones(&self, project: &Project) -> Outcome<PathBuf> {
        let name = project.address.rsplit('/').next().unwrap_or_default();
        let clone = self.home.path().join(name);
        self.git(self.home.path(), &["clone", "-q", project.address, name])?;
        let before = format!("{}^", project.commit);
        self.git(&clone, &["checkout", "-q", "--detach", project.commit])?;
        self.git(&clone, &["update-ref", "refs/remotes/origin/HEAD", &before])?;
        Ok(clone)
    }

    /// What co says of the project in `clone`; an error where one of its languages needs something first. What the company
    /// asks about a change is its own choice, and `co init` leaves that open.
    fn set_up(&self, clone: &Path) -> Outcome<String> {
        let mut asks = self.command(&self.co, clone);
        let told = asks.args(["settings", "project"]).output()?;
        let said = String::from_utf8_lossy(&told.stdout).into_owned();
        let mut languages = said
            .lines()
            .filter(|line| line.starts_with("  - "))
            .peekable();
        let is_ready = languages.peek().is_some()
            && languages.all(|line| line.ends_with(": nothing to set up"));
        if is_ready {
            return Ok(said);
        }
        let wrong = String::from_utf8_lossy(&told.stderr);
        Err(format!("co settings project, {}:\n{said}{wrong}", told.status).into())
    }

    /// Asks each question about `project`, and gives what its answers lack.
    fn reads(&self, project: &Project) -> Outcome<Vec<String>> {
        let clone = self.clones(project)?;
        let has = self.set_up(&clone)?;
        println!("== {}\n{has}", project.address);
        let mut lacks = Vec::new();
        for (question, named) in project.names {
            let said = self.asks(&clone, &["callers", question], READ)?;
            println!("-- co callers {question}\n{said}");
            if let Some(named) = named.filter(|named| !said.contains(named)) {
                lacks.push(format!(
                    "{}: `co callers {question}` does not name {named}",
                    project.address
                ));
            }
        }
        Ok(lacks)
    }
}

impl Drop for Newcomer {
    fn drop(&mut self) {
        if let Some(Daemon { child, .. }) = &mut self.daemon {
            child.kill().and_then(|()| child.wait()).ok();
        }
        for folder in &self.kept {
            fs::remove_dir_all(folder).ok();
        }
    }
}

/// A release's program reads a project in each language that it has never heard of. Breaks: read our own projects alone, or need
/// a setting that `co init` does not write.
#[test]
fn a_new_company_reads_public_projects() -> Outcome {
    let top = fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))?;
    let ran = Command::new("sh")
        .arg("scripts/stranger/compilers.sh")
        .current_dir(&top)
        .status()?;
    assert!(ran.success(), "{ran}");
    let newcomer = Newcomer::with(Tried::of(&top))?;
    let mut lacks = Vec::new();
    for project in &PROJECTS {
        match newcomer.reads(project) {
            Ok(lacking) => lacks.extend(lacking),
            Err(why) => lacks.push(format!("{}: {why}", project.address)),
        }
    }
    assert!(lacks.is_empty(), "{}", lacks.join("\n"));
    Ok(())
}
