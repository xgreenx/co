//! A new home on this Mac with the program in it, and the sandbox that holds all it starts.

use std::{
    env,
    ffi::OsStr,
    fs::{
        self,
        File,
    },
    io,
    net::TcpListener,
    os::unix::process::CommandExt as _,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        Command,
        ExitStatus,
        Stdio,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Exited,
    StartsAlone as _,
};
use rustix::process::{
    Pid,
    Signal,
    kill_process,
    kill_process_group,
};
use thiserror::Error;

use crate::{
    members::{
        Member,
        TASK,
    },
    proof::Proof,
};

/// Where people install what macOS lacks. A stranger may have neither.
const INSTALLED: [&str; 2] = ["/opt/homebrew", "/usr/local"];
/// How long one command may take.
const CALL: Duration = Duration::from_secs(120);
/// How long the work of both members may take.
const WORK: Duration = Duration::from_secs(300);
/// How often a file is looked for that nothing tells of.
const LOOKS: Duration = Duration::from_millis(200);

/// Why a step did not do what a stranger needs of it.
#[derive(Debug, Error)]
pub(crate) enum Stopped {
    #[error("{0}")]
    Failed(String),
    #[error("it was interrupted")]
    Interrupted,
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl Stopped {
    fn why(why: impl Into<String>) -> Stopped {
        Stopped::Failed(why.into())
    }
}

/// What a step prints, if anything.
type Step = Result<String, Stopped>;
/// A step by its name.
type NamedStep<'p> = (&'static str, fn(&mut Stranger<'p>) -> Step);

pub(crate) struct Stranger<'p> {
    proof: &'p Proof,
    pub(crate) home: PathBuf,
    company: PathBuf,
    pub(crate) co: PathBuf,
    daemon: Option<Child>,
}

/// `argv` as a person types it, with `co` for the program at `co`.
fn typed(argv: &[&OsStr], co: &Path) -> String {
    let words = argv.iter().map(|word| match *word == co {
        true => "co".into(),
        false => word.to_string_lossy(),
    });
    let words: Vec<_> = words.collect();
    let words = words.iter().map(AsRef::as_ref);
    shlex::try_join(words.clone()).unwrap_or_else(|_| words.collect::<Vec<_>>().join(" "))
}

impl<'p> Stranger<'p> {
    /// One in the empty folder `home`.
    pub(crate) fn new(
        proof: &'p Proof,
        home: &Path,
        program: &Path,
    ) -> io::Result<Stranger<'p>> {
        let own = Stranger {
            proof,
            home: home.to_owned(),
            company: home.join("company"),
            co: home.join("co"),
            daemon: None,
        };
        fs::create_dir(&own.company)?;
        fs::create_dir(home.join("tmp"))?;
        // Its permissions go with it.
        fs::copy(program, &own.co)?;
        Ok(own)
    }

    /// The steps, in their order.
    pub(crate) const STEPS: [NamedStep<'p>; 6] = [
        (
            "the sandbox has no network, no `gh`, nothing installed and no file of the user",
            Self::closed,
        ),
        ("the program starts", Self::starts),
        (
            "`co init` makes a company of an empty folder",
            Self::makes_a_company,
        ),
        (
            "`co daemon` serves the first task",
            Self::serves_the_first_task,
        ),
        (
            "`co start` launches two members",
            Self::launches_two_members,
        ),
        (
            "a change is merged once it is reviewed",
            Self::merges_a_reviewed_change,
        ),
    ];

    /// Starts a command in the company's folder. What it prints goes to the file `log` of the home.
    fn begin(&self, argv: &[&OsStr], log: &str) -> io::Result<Child> {
        let (program, words) = argv.split_first().ok_or(io::ErrorKind::InvalidInput)?;
        let out = File::options()
            .append(true)
            .create(true)
            .open(self.home.join(log))?;
        Command::new(program)
            .args(words)
            .current_dir(&self.company)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", &self.proof.path)
            .env("TMPDIR", self.home.join("tmp"))
            .env("LANG", "en_US.UTF-8")
            .stdin(Stdio::null())
            .stdout(out.try_clone()?)
            .stderr(out)
            .process_group(0)
            .start_alone()
    }

    /// Starts it as the sandbox holds it, behind the words of `outside`.
    fn begin_held(
        &self,
        outside: &[&OsStr],
        argv: &[&OsStr],
        log: &str,
    ) -> io::Result<Child> {
        let of = |name: &str, folder: &Path| format!("{name}={}", folder.display());
        let (home, user) = (of("HOME", &self.home), of("USER", &self.proof.user));
        let given =
            ["/usr/bin/sandbox-exec", "-D", &home, "-D", &user, "-f"].map(OsStr::new);
        self.begin(
            &[outside, &given, &[self.proof.profile.as_os_str()], argv].concat(),
            log,
        )
    }

    /// How `child` ended, which leads a process group of its own. None when it took longer than [`CALL`]: then, and at an
    /// interrupt, it is killed with its group.
    fn ends(&self, child: &mut Child) -> Result<Option<ExitStatus>, Stopped> {
        let until = Instant::now() + CALL;
        let mut exited = Exited::watch(child);
        let in_time = loop {
            match exited.within(LOOKS) {
                Ok(_) => break true,
                Err(_) if self.proof.interrupt.came() || Instant::now() > until => {
                    break false
                }
                Err(still) => exited = still,
            }
        };
        if !in_time {
            // It is not waited for yet, so the number is still its own. The group may be gone already.
            kill_process_group(Pid::from_child(child), Signal::KILL).ok();
            child.kill()?;
        }
        let ended = child.wait()?;
        self.goes_on()?;
        Ok(in_time.then_some(ended))
    }

    /// Fails once the proof is interrupted.
    fn goes_on(&self) -> Result<(), Stopped> {
        match self.proof.interrupt.came() {
            true => Err(Stopped::Interrupted),
            false => Ok(()),
        }
    }

    /// Runs a command to its end and gives what it printed.
    fn run(&self, argv: &[&OsStr]) -> Result<String, Stopped> {
        let log = "command.log";
        fs::write(self.home.join(log), "")?;
        let said = typed(argv, &self.co);
        let mut child = self.begin_held(&[], argv, log)?;
        let Some(ended) = self.ends(&mut child)? else {
            return Err(Stopped::Failed(format!(
                "`{said}` did not end within {CALL:?}:\n{}",
                self.read(log)
            )));
        };
        match ended.success() {
            true => Ok(self.read(log)),
            false => {
                let how = ended
                    .code()
                    .map_or_else(|| ended.to_string(), |code| code.to_string());
                Err(Stopped::Failed(format!(
                    "`{said}` ended with {how}:\n{}",
                    self.read(log)
                )))
            }
        }
    }

    /// The same, of plain words.
    fn runs(&self, words: &[&str]) -> Result<String, Stopped> {
        self.run(&words.iter().map(OsStr::new).collect::<Vec<_>>())
    }

    /// The same, of `co`.
    fn asks(&self, words: &[&str]) -> Result<String, Stopped> {
        let words = words.iter().map(OsStr::new);
        self.run(
            &[self.co.as_os_str()]
                .into_iter()
                .chain(words)
                .collect::<Vec<_>>(),
        )
    }

    /// Fails unless this Mac runs the command and the sandbox does not.
    fn refused(&self, argv: &[&OsStr]) -> Result<(), Stopped> {
        let (program, words) = argv
            .split_first()
            .ok_or_else(|| Stopped::why("no command"))?;
        let mut bare = Command::new(program);
        bare.args(words)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        let ended = self.ends(&mut bare.start_alone()?)?;
        if !ended.is_some_and(|ended| ended.success()) {
            return Err(Stopped::Failed(format!(
                "`{}` fails without the sandbox too, so it proves nothing of it",
                program.display()
            )));
        }
        match self.run(argv) {
            Ok(_) => Err(Stopped::Failed(format!(
                "the sandbox let `{}` through",
                typed(argv, &self.co)
            ))),
            Err(Stopped::Failed(_)) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn read(&self, log: &str) -> String {
        let bytes = fs::read(self.home.join(log)).unwrap_or_default();
        String::from_utf8_lossy(&bytes).trim().to_owned()
    }

    fn closed(&mut self) -> Step {
        let server = TcpListener::bind(("127.0.0.1", 0))?;
        let port = server.local_addr()?.port().to_string();
        self.refused(
            &["/usr/bin/nc", "-z", "-w", "5", "127.0.0.1", &port].map(OsStr::new),
        )?;
        let path = env::var_os("PATH").unwrap_or_default();
        let mut programs = env::split_paths(&path).map(|folder| folder.join("gh"));
        if let Some(gh) = programs.find(|gh| gh.is_file()) {
            self.refused(&[gh.as_os_str(), OsStr::new("--version")])?;
        }
        let file = tempfile::Builder::new()
            .prefix("stranger-")
            .tempfile_in(&self.proof.user)?;
        for program in ["/bin/cat", "/usr/bin/touch"] {
            self.refused(&[OsStr::new(program), file.path().as_os_str()])?;
        }
        for folder in INSTALLED.iter().filter(|folder| Path::new(folder).is_dir()) {
            self.refused(&["/bin/ls", folder].map(OsStr::new))?;
        }
        for (name, value) in [
            ("user.name", "A Stranger"),
            ("user.email", "stranger@example.com"),
        ] {
            self.runs(&["git", "config", "--global", name, value])?;
        }
        Ok(String::new())
    }

    fn starts(&mut self) -> Step {
        self.asks(&["--version"])
    }

    fn makes_a_company(&mut self) -> Step {
        self.asks(&["init"])?;
        self.runs(&["git", "rev-parse", "--verify", "main^{commit}"])?;
        // The first program has no settings beside it.
        self.co = self.company.join("bin").join("co");
        Ok(String::new())
    }

    fn serves_the_first_task(&mut self) -> Step {
        let argv = [self.co.as_os_str(), OsStr::new("daemon")];
        let daemon = self.begin_held(&[], &argv, "daemon.log")?;
        self.daemon = Some(daemon);
        let until = Instant::now() + CALL;
        let listed = loop {
            match self.asks(&["task", "list"]) {
                Ok(listed) => break listed,
                Err(why) if !self.serves()? || Instant::now() > until => return Err(why),
                Err(_) => self.waits()?,
            }
        };
        match listed.contains(TASK) {
            true => Ok(String::new()),
            false => Err(Stopped::Failed(format!(
                "`co task list` names no {TASK}:\n{listed}"
            ))),
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "what runs in the sandbox tells nobody outside but by its files"
    )]
    fn waits(&self) -> Result<(), Stopped> {
        thread::sleep(LOOKS);
        self.goes_on()
    }

    /// Whether the daemon still runs.
    fn serves(&mut self) -> io::Result<bool> {
        match &mut self.daemon {
            Some(daemon) => Ok(daemon.try_wait()?.is_none()),
            None => Ok(false),
        }
    }

    fn launches_two_members(&mut self) -> Step {
        for member in Member::ALL {
            let role = member.role();
            let script = self.home.join(format!("{role}.sh"));
            fs::write(&script, member.script(self, self.proof.refused))?;
            let starts = [self.co.as_os_str()]
                .into_iter()
                .chain(["start", role, "--"].map(OsStr::new));
            let starts: Vec<_> = starts.collect();
            let work = [OsStr::new("/bin/sh"), script.as_os_str()];
            // It may stay until its member ends, or leave the member to the daemon.
            self.begin_held(&starts, &work, &format!("start-{role}.log"))?;
        }
        Ok(String::new())
    }

    fn merges_a_reviewed_change(&mut self) -> Step {
        let until = Instant::now() + WORK;
        // By name, as a line tells them.
        let mut waits = vec![Member::Developer, Member::Reviewer];
        while !waits.is_empty() {
            for member in waits.clone() {
                let role = member.role();
                match self.read(&format!("{role}.ended")).as_str() {
                    "" => {}
                    "0" => waits.retain(|other| *other != member),
                    code => {
                        return Err(Stopped::Failed(format!(
                            "the {role} ended with {code}"
                        )))
                    }
                }
            }
            if !self.serves()? {
                return Err(Stopped::why("the daemon ended"));
            }
            if Instant::now() > until {
                let roles: Vec<_> = waits.iter().map(|member| member.role()).collect();
                let roles = roles.join(" and the ");
                return Err(Stopped::Failed(format!(
                    "no end of the {roles} within {WORK:?}"
                )));
            }
            self.waits()?;
        }
        let head = self.read("opened");
        self.runs(&["git", "merge-base", "--is-ancestor", &head, "main"])?;
        Ok(String::new())
    }

    /// What the daemon and the members said.
    pub(crate) fn logs(&self) -> String {
        let names = [
            "daemon",
            "start-developer",
            "developer",
            "start-reviewer",
            "reviewer",
        ];
        let said = names.iter().filter_map(|name| {
            let said = self.read(&format!("{name}.log"));
            (!said.is_empty()).then(|| format!("--- {name}\n{said}"))
        });
        said.collect::<Vec<_>>().join("\n")
    }

    /// Ends the daemon, and with it the members that it launched.
    pub(crate) fn end(&mut self) -> io::Result<()> {
        let Some(mut daemon) = self.daemon.take() else {
            return Ok(());
        };
        if daemon.try_wait()?.is_none() {
            // Nobody has waited for it, so the number is still its own.
            kill_process(Pid::from_child(&daemon), Signal::TERM)?;
            if Exited::watch(&daemon)
                .within(Duration::from_secs(10))
                .is_err()
            {
                daemon.kill()?;
            }
            daemon.wait()?;
        }
        Ok(())
    }
}
