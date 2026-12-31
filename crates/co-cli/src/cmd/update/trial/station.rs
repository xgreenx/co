//! Whether a program under trial makes the index of callers of a small project, as the daemon has it made: started by a
//! link, in the sandbox of its own builds. The project has a call, a build script and a package from git.

use std::{
    fmt,
    fs::{
        self,
        File,
    },
    io,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command as Process,
        Stdio,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_callers::STOP;
use co_core::{
    Command,
    CommandRunner as _,
    Done,
    Env,
    Exited,
    IfThere as _,
    Refusal,
    StartsAlone as _,
    System,
};
use co_sys::{
    FreeSpace as _,
    NewSession as _,
};

use crate::cmd::{
    daemon::compiler::beside::{
        Came,
        INDEX,
    },
    update::{
        CURRENT,
        version::Tail,
    },
};

/// The files of the project.
const FILES: [(&str, &str); 4] = [
    ("Cargo.toml", include_str!("station/manifest.toml")),
    ("Cargo.lock", include_str!("station/lock.toml")),
    ("build.rs", include_str!("station/build.txt")),
    ("src/main.rs", include_str!("station/main.txt")),
];
/// The function that the project calls.
const CALLED: &[u8] = b"depart";
/// What serves its packages.
const HOSTS: [&str; 3] = [
    "https://github.com/xgreenx/co/info/refs?service=git-upload-pack",
    "https://index.crates.io/config.json",
    "https://static.crates.io/crates/thiserror/thiserror-2.0.21.crate",
];
/// How long a host may take to answer, and one call of git.
const CALL: Duration = Duration::from_secs(30);
/// How long a build that was told to stop may take to end all that runs in its sandbox.
const STOPS: Duration = Duration::from_secs(30);
/// The fewest bytes free on the disk with which it begins.
const FREE: u64 = 2_000_000_000;

/// The trial of the index.
#[derive(Clone, Debug)]
pub struct Station {
    /// The program.
    pub program: PathBuf,
    /// Its folder, which is there and holds nothing yet.
    pub folder: PathBuf,
    /// The compiler that the program is told to take.
    pub toolchain: PathBuf,
    /// The addresses that have to answer before it is a fault that no index comes.
    pub hosts: Vec<String>,
    /// How long the build may take.
    pub longest: Duration,
}

/// What came of it, where the program did no wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Indexed {
    /// An index of so many bytes.
    Made(usize),
    /// Nothing was tried, and why, which is no fault of the program.
    NotTried(String),
}

impl Station {
    /// The trial of `program` in `folder`, with the newest compiler laid in `toolchains`: the program came from that. None
    /// where none is laid, as where another company or a test of ours tries a program.
    pub fn of(
        program: &Path,
        folder: PathBuf,
        toolchains: &Path,
    ) -> io::Result<Option<Station>> {
        let Some(laid) = fs::read_dir(toolchains).if_there()? else {
            return Ok(None);
        };
        let mut newest = None;
        for entry in laid {
            let entry = entry?;
            let name = entry.file_name();
            let numbers = name
                .to_str()
                .map(|name| name.split('.').map(str::parse::<u32>));
            let version =
                numbers.and_then(|numbers| numbers.collect::<Result<Vec<_>, _>>().ok());
            if let Some(version) = version.filter(|version| version.len() == 3) {
                newest = newest.max(Some((version, entry.path())));
            }
        }
        let Some((_, toolchain)) = newest else {
            return Ok(None);
        };
        Ok(Some(Station {
            program: program.to_owned(),
            folder,
            toolchain: toolchain.canonicalize()?,
            hosts: HOSTS.map(str::to_owned).to_vec(),
            longest: Duration::from_secs(5 * 60),
        }))
    }

    /// Has the program make the index; refused where it does wrong.
    pub fn run(&self) -> Result<Indexed, Refusal> {
        let free = self.folder.free_space().map_err(self.at())?;
        if free < FREE {
            return Ok(Indexed::NotTried(format!(
                "{} MB are free on the disk, and it needs {}",
                free / 1_000_000,
                FREE / 1_000_000
            )));
        }
        if let Some(why) = self.silent()? {
            return Ok(Indexed::NotTried(why));
        }
        match self.index() {
            // A host may have gone meanwhile.
            Err(fault) => match self.silent()? {
                Some(why) => Ok(Indexed::NotTried(why)),
                None => Err(fault),
            },
            tried => tried,
        }
    }

    fn at(&self) -> impl Fn(io::Error) -> Refusal {
        let folder = self.folder.display().to_string();
        move |error| Refusal::new(format!("{folder}: {error}"))
    }

    /// Why no package may come: a host that does not answer.
    fn silent(&self) -> Result<Option<String>, Refusal> {
        for host in &self.hosts {
            let most = CALL.as_secs().to_string();
            let words = [
                "/usr/bin/curl",
                "-q",
                "-sS",
                "--fail",
                "--max-time",
                &most,
                "-o",
                "/dev/null",
                host,
            ];
            let asks =
                Command::new(words.map(str::to_owned), CALL + Duration::from_secs(5));
            if let Err(why) = System::default().run(&asks).and_then(Done::checked) {
                return Ok(Some(format!("{host} does not answer: {why}")));
            }
        }
        Ok(None)
    }

    /// Makes a repository of the project, and answers its folder and its commit.
    fn lay(&self) -> Result<(PathBuf, String), Refusal> {
        let project = self.folder.join("station");
        fs::create_dir_all(project.join("src")).map_err(self.at())?;
        for (name, text) in FILES {
            fs::write(project.join(name), text).map_err(self.at())?;
        }
        let git = |args: &[&str]| {
            let known = ["-c", "user.name=trial", "-c", "user.email=trial@localhost"];
            let git = Command::git(known.iter().chain(args), CALL).cwd(&project);
            System::default().run(&git).and_then(Done::checked)
        };
        git(&["init", "--quiet"])?;
        git(&["add", "--all"])?;
        git(&["commit", "--quiet", "--message", "A station"])?;
        let commit = git(&["rev-parse", "HEAD"])?.stdout;
        Ok((project, String::from_utf8_lossy(&commit).trim().to_owned()))
    }

    fn index(&self) -> Result<Indexed, Refusal> {
        let (project, commit) = self.lay()?;
        let build = self.folder.join("build");
        let (came, said) = (build.with_extension("came"), self.folder.join("said"));
        let program = self.folder.join(CURRENT);
        fs::create_dir(&build).map_err(self.at())?;
        symlink(&self.program, &program).map_err(self.at())?;
        let log = File::create(&said).map_err(self.at())?;
        // Each step of the build is a line with its time once it has ended.
        let mut env = Env::current();
        env.0
            .insert("RUST_LOG".into(), "warn,co_callers=info".into());
        let began = Instant::now();
        let mut child = Process::new(&program)
            .args(["callers", "make", "--toolchain"])
            .args([&self.toolchain, &build])
            .arg(&commit)
            .arg(&came)
            .current_dir(&project)
            .env_clear()
            .envs(env.0)
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(self.at())?)
            .stderr(log)
            .new_session()
            .start_alone()
            .map_err(self.at())?;
        let words = || {
            let text = fs::read(&said).unwrap_or_default();
            Tail(&String::from_utf8_lossy(&text)).to_string()
        };
        if let Err(watch) = Exited::watch(&child).within(self.longest) {
            // The program ends what runs in its sandbox, and then itself.
            File::create(build.with_extension(STOP)).map_err(self.at())?;
            if watch.within(STOPS).is_err() {
                child.kill().map_err(self.at())?;
            }
            child.wait().map_err(self.at())?;
            return Err(Refusal::new(format!(
                "it took longer than {:?}. It said last:\n{}",
                began.elapsed().min(self.longest),
                words()
            )));
        }
        let ended = child.wait().map_err(self.at())?;
        let told = fs::read(&came).if_there().map_err(self.at())?;
        let told = told.map(|told| serde_json::from_slice(&told));
        match told.transpose() {
            Ok(Some(Came::Index)) => {
                let index = fs::read(came.with_extension(INDEX)).map_err(self.at())?;
                match index.windows(CALLED.len()).any(|word| word == CALLED) {
                    true => Ok(Indexed::Made(index.len())),
                    false => Err(Refusal::new(
                        "the index does not hold `depart`, which the project calls",
                    )),
                }
            }
            Ok(Some(Came::NotNow(why))) => Ok(Indexed::NotTried(why)),
            Ok(Some(Came::Never(why))) => Err(Refusal::new(format!(
                "the build says that the project gives none: {why}"
            ))),
            Ok(Some(Came::Failed(why))) => {
                Err(Refusal::new(format!("the build failed: {why}")))
            }
            Ok(None) => Err(Refusal::new(format!(
                "the build ended with {ended} and does not tell what came of it:\n{}",
                words()
            ))),
            Err(error) => Err(Refusal::new(format!(
                "the build tells what this trial does not know: {error}"
            ))),
        }
    }
}

impl fmt::Display for Indexed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Indexed::Made(bytes) => {
                write!(f, "it made an index of callers of {bytes} bytes")
            }
            Indexed::NotTried(why) => write!(f, "no index of callers was tried: {why}"),
        }
    }
}
