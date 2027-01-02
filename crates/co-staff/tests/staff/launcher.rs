//! A harness member's launcher, run against an `sh` script standing in for a vendor's CLI: one process per summon,
//! resumed on the conversation the first one named, at its turn's start or end, a crash loop's halt and its one
//! notice, the lock, the reload and the memories a summon carries.

use std::{
    collections::BTreeMap,
    error::Error,
    fs::{
        self,
        OpenOptions,
    },
    io::{
        self,
        Read,
        Write,
    },
    net::{
        Shutdown,
        SocketAddr,
    },
    os::unix::{
        fs::{
            PermissionsExt as _,
            symlink,
        },
        net::UnixStream,
        process::ExitStatusExt as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    sync::{
        Arc,
        Condvar,
        Mutex,
        MutexGuard,
        mpsc,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_adapters::{
    Adapter,
    AdapterError,
    Ask,
    Card,
    Conversation,
    Counted,
    Ended,
    Guarding,
    Heard,
    Output,
    Turn,
    Vendor,
    Written,
    program::{
        Locks,
        Program,
        STATE,
    },
    usage::{
        ReadUsage,
        UsageRead,
    },
};
use co_core::{
    CliTokens,
    CompanySession,
    LauncherRecord,
    LimitWindow,
    Pid,
    PlanLimit,
    RunError,
    SharedRecord,
    StartLead,
    daemon::Unanswered,
};
use co_fixtures::{
    crowded::{
        At,
        Crowded,
    },
    group::{
        FORKS,
        KILLS,
    },
    member_name,
};
use co_messages::envelope::MessageId;
use co_staff::{
    doorbell::{
        Doorbell,
        RING_TIMEOUT,
    },
    harness::{
        guard::{
            Answer,
            ServiceCheck,
        },
        launcher::{
            Exit,
            Launch,
            LaunchError,
            Launcher,
            Mail,
            SEAT,
            Stopper,
            Timing,
            Unread,
        },
    },
};
use co_sys::{
    FileLock,
    NewSession as _,
};
use co_usage::TurnLine;
use jiff::Timestamp;
use tempfile::TempDir;

/// A CLI that names its conversation, keeps the summon's prompt, and ends its turn.
const DONE: &str = r#"conv=${1:-c-$$}
echo "resume=$1 env=$ZV_ENV" >> "$HOME/starts"
echo "started $conv"
cat >> "$HOME/prompts"
echo "ended done"
"#;

/// A CLI that exits before its turn ends.
const CRASH: &str = r#"echo "resume=$1" >> "$HOME/starts"
exit 3
"#;

/// A CLI whose plan refuses its first turn. Its second one keeps what the launcher's record says meanwhile. The launcher puts a
/// new file in the record's place as the turn starts: `cp` of Linux copies nothing of a file that is replaced so, and `cat`
/// reads the one it opened to its end.
const REFUSED: &str = r#"echo "started ${1:-c-1}"
[ -e "$HOME/record.json" ] || { : > "$HOME/record.json"; echo "ended limited"; exit 1; }
cat "$HOME/../record.json" > "$HOME/record.json"
cat > /dev/null
echo "ended done"
"#;

/// A CLI that says it holds no sign-in as often as `$HOME/no` has lines, then breaks as often as `$HOME/breaks` has,
/// and then ends its turns.
const ASKED: &str = r#"echo x >> "$HOME/starts"
said() { [ -e "$HOME/$1" ] && wc -l < "$HOME/$1" || echo 0; }
n=$(wc -l < "$HOME/starts") no=$(said no) breaks=$(said breaks)
if [ $n -le $no ]; then echo "no sign-in" >&2; echo "ended failed"; exit 1; fi
[ $n -gt $((no + breaks)) ] || exit 3
cat > /dev/null
echo "ended done"
"#;

/// A CLI that says twice that it holds no sign-in before each turn it ends.
const WAVERING: &str = r#"echo x >> "$HOME/starts"
if [ $(($(wc -l < "$HOME/starts") % 3)) -ne 0 ]; then echo "no sign-in" >&2; echo "ended failed"; exit 1; fi
cat > /dev/null
echo "ended done"
"#;

/// A CLI that has lost each conversation it resumes, and starts a new one otherwise.
const FORGETFUL: &str = r#"echo "resume=$1" >> "$HOME/starts"
if [ -n "$1" ]; then echo "no such thread" >&2; exit 1; fi
echo "started c-$$"
cat >> "$HOME/prompts"
echo "ended done"
"#;

/// A CLI that names its conversation only as its turn ends.
const FINISHING: &str = r#"echo "resume=$1" >> "$HOME/starts"
cat >> "$HOME/prompts"
echo "finished ${1:-c-$$}"
"#;

/// A CLI that counts each model call, and exits before its first turn ends.
const CALLS: &str = r#"echo "started c-1"
echo "call 10 5 1"
[ -e "$HOME/once" ] || { : > "$HOME/once"; exit 3; }
echo "call 20 6 2"
echo "ended done"
"#;

/// A CLI that counts its whole conversation at each turn's end.
const GROWING: &str = r#"echo "started c-kept"
echo x >> "$HOME/turns"
case $(wc -l < "$HOME/turns" | tr -d ' ') in
  1) echo "all 100 40 7" ;;
  *) echo "all 130 90 9" ;;
esac
echo "ended done"
"#;

/// A CLI that names its conversation and then prints nothing.
const SILENT: &str = r#"echo "resume=$1" >> "$HOME/starts"
echo "started ${1:-c-$$}"
exec sleep 30
"#;

/// A CLI that needs longer to end than a check waits for it, and says so as it is stopped. A stop before it wrote `trapped`
/// ends it without a word.
const LINGERING: &str = r#"trap 'echo x > "$HOME/stopping"; sleep 1; exit 0' TERM
echo x > "$HOME/trapped"
while :; do sleep 0.1; done
"#;

/// A CLI that says over the pipe `$HOME/held` that it runs, and then does what `$HOME/forks` says.
const FORKING: &str = r#"mkfifo "$HOME/held"
exec 3> "$HOME/held"
echo up >&3
. "$HOME/forks"
"#;

/// How long the plan of [`REFUSED`] refuses turns.
const LIFTS: Duration = Duration::from_millis(100);

const FAST: Timing = Timing {
    backoff_first: Duration::from_millis(10),
    backoff_max: Duration::from_millis(40),
    crash_window: Duration::from_secs(60),
    crash_ends: 3,
    turn_quiet: Duration::from_secs(10),
    limit_first: Duration::from_millis(10),
    limit_max: Duration::from_millis(40),
    stop: Duration::from_secs(2),
};

/// How long a test waits for a step of the launcher before it fails.
const PATIENCE: Duration = Duration::from_secs(15);

/// The vendor's adapter, its CLI an `sh` script, each done turn noted in the mailbox.
struct Script {
    sh: &'static str,
    mailbox: Mailbox,
    program: Program,
    /// The settings of a CLI that serves on this machine; none for the scripts that serve nowhere.
    guard: Option<Guarding>,
    /// The record the usage read's process is noted in, as the real program's is.
    record: Arc<SharedRecord>,
    /// The shell the usage read runs as its process, noted in the record so the check has a pid; none for a read that
    /// starts none.
    usage: Option<&'static str>,
}

/// How a serving CLI is set up in a test: its settings, the check of its ports, and the usage read's process.
struct Serving {
    guard: Guarding,
    check: Arc<dyn ServiceCheck>,
    usage: Option<&'static str>,
}

/// A usage read that starts the shell `sh` as its process and notes it in the record, as the real program does, so
/// the launcher's service check has a pid to look at.
struct ServingUsage {
    record: Arc<SharedRecord>,
    sh: &'static str,
}

impl ReadUsage for ServingUsage {
    fn read(&self, _env: &[(&'static str, String)]) -> Result<UsageRead, AdapterError> {
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg(self.sh)
            .new_session()
            .spawn()
            .expect("the usage process");
        self.record.started(Pid(child.id().cast_signed()));
        drop(child.wait());
        self.record.ended();
        Ok(UsageRead {
            limits: vec![Plan::limit()],
            answer: "{}".to_owned(),
        })
    }
}

/// A stand-in for the launcher's service check: it reports `ports` and answers every probe `Answer::Open(status)`, so
/// a test can make the check pass or fail without a real socket or `lsof`.
struct Answering {
    ports: Vec<u16>,
    status: u16,
}

impl ServiceCheck for Answering {
    fn ports(&self, _pid: Pid) -> io::Result<Vec<SocketAddr>> {
        Ok(self
            .ports
            .iter()
            .map(|&port| SocketAddr::from(([127, 0, 0, 1], port)))
            .collect())
    }

    fn probe(&self, _address: SocketAddr, _ask: &Ask) -> Answer {
        Answer::Open(self.status)
    }
}

/// The check of a service that the CLI opens itself: no port shows before the CLI wrote its start to `starts`, as no
/// process listens before it runs.
struct Begun {
    starts: PathBuf,
    service: Answering,
}

impl ServiceCheck for Begun {
    fn ports(&self, pid: Pid) -> io::Result<Vec<SocketAddr>> {
        match fs::read_to_string(&self.starts) {
            Ok(starts) if !starts.is_empty() => self.service.ports(pid),
            Ok(_) => Ok(Vec::new()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    fn probe(&self, address: SocketAddr, ask: &Ask) -> Answer {
        self.service.probe(address, ask)
    }
}

/// A check that tells when its probe began, and answers it with the status that it is handed then.
struct Held {
    begun: mpsc::Sender<()>,
    status: Mutex<mpsc::Receiver<u16>>,
}

impl ServiceCheck for Held {
    fn ports(&self, _pid: Pid) -> io::Result<Vec<SocketAddr>> {
        Ok(vec![SocketAddr::from(([127, 0, 0, 1], 9001))])
    }

    fn probe(&self, _address: SocketAddr, _ask: &Ask) -> Answer {
        let _ = self.begun.send(());
        let status = self.status.lock().expect("one probe at a time");
        match status.recv_timeout(PATIENCE) {
            Ok(401) => Answer::Refused,
            Ok(status) => Answer::Open(status),
            Err(error) => Answer::Blind(error.to_string()),
        }
    }
}

impl Held {
    /// The check, what tells that its probe began, and what hands it a status.
    fn open() -> (Arc<Held>, mpsc::Receiver<()>, mpsc::Sender<u16>) {
        let (begun, begins) = mpsc::channel();
        let (answers, status) = mpsc::channel();
        let held = Held {
            begun,
            status: Mutex::new(status),
        };
        (Arc::new(held), begins, answers)
    }
}

/// The check for a launcher whose CLI serves nowhere: its guard is none, so it is never asked.
fn unused_check() -> Arc<dyn ServiceCheck> {
    Arc::new(Answering {
        ports: Vec::new(),
        status: 0,
    })
}

/// The member's lock: laid, or not.
struct Laid(bool);

impl Locks for Laid {
    fn lead(&self, _program: &Path) -> Result<StartLead, Box<dyn Error + Send + Sync>> {
        match self.0 {
            true => Ok(StartLead::default()),
            false => Err("the lock is not laid".into()),
        }
    }
}

impl Script {
    /// What the CLI's status answers: `stands`, `missing`, or nothing in time.
    fn says(status: &str) -> Result<(), AdapterError> {
        match status {
            "stands" => Ok(()),
            "missing" => Err(AdapterError::SignIn {
                vendor: Vendor::Kimi,
                why: "is missing: ruby-9 needs `kimi login`".to_owned(),
            }),
            _ => Err(AdapterError::Run {
                vendor: Vendor::Kimi,
                source: RunError::Timeout {
                    program: "kimi".to_owned(),
                    deadline: PATIENCE,
                },
            }),
        }
    }
}

impl Adapter for Script {
    fn vendor(&self) -> Vendor {
        Vendor::Kimi
    }

    fn program(&self) -> &Program {
        &self.program
    }

    fn guard(&self) -> Option<Guarding> {
        self.guard.clone()
    }

    fn env(&self) -> Vec<(&'static str, String)> {
        vec![("ZV_ENV", "set".to_owned())]
    }

    /// As `$HOME/setups` says, a status a line, each for one setup; done once none is left.
    fn setup(&mut self, card: &Card, home: &Path) -> Result<Vec<Written>, AdapterError> {
        let path = home.join("setups");
        if let Some((status, left)) = fs::read_to_string(&path)
            .unwrap_or_default()
            .split_once('\n')
        {
            fs::write(&path, left).expect("the setups left");
            Script::says(status)?;
        }
        Ok(vec![Written {
            path: PathBuf::from("agent/card.md"),
            text: card.text.clone(),
        }])
    }

    /// By `$HOME/status`: `stands`, `missing`, or no answer.
    fn signed_in(&self, _card: &Card, home: &Path) -> Result<(), AdapterError> {
        Script::says(&fs::read_to_string(home.join("status")).expect("the status"))
    }

    fn skills(&self) -> PathBuf {
        PathBuf::from("agent/skills")
    }

    fn turn(
        &mut self,
        _card: &Card,
        conversation: Option<&Conversation>,
        prompt: &str,
    ) -> Result<Turn, AdapterError> {
        let resumed = conversation
            .map(|conversation| conversation.0.clone())
            .unwrap_or_default();
        Ok(Turn {
            args: ["-c", self.sh, "sh", &resumed].map(str::to_owned).into(),
            stdin: format!("{prompt}\n").into_bytes(),
        })
    }

    fn heard(&mut self, from: Output, line: &str) -> Option<Heard> {
        if let Some(conversation) = line.strip_prefix("started ") {
            return Some(Heard::Started(Conversation(conversation.to_owned())));
        }
        if let Some(conversation) = line.strip_prefix("finished ") {
            self.mailbox.step(|steps| steps.done += 1);
            return Some(Heard::Finished(Conversation(conversation.to_owned())));
        }
        match (from, line) {
            (Output::Stdout, "ended done") => {
                self.mailbox.step(|steps| steps.done += 1);
                Some(Heard::Ended(Ended::Done))
            }
            (Output::Stdout, "ended failed") => {
                Some(Heard::Ended(Ended::Failed("no answer".to_owned())))
            }
            (Output::Stdout, "ended limited") => Some(Heard::Ended(Ended::Limited {
                error: "the plan's limit".to_owned(),
                refresh: Some(Timestamp::now() + LIFTS),
            })),
            (Output::Stderr, "no such thread") => Some(Heard::Lost),
            (Output::Stderr, "no sign-in") => Some(Heard::SignedOut),
            (Output::Stderr, _) => None,
            (Output::Stdout, _) => Some(Heard::Unread(line.to_owned())),
        }
    }

    fn model(&self) -> &str {
        "script-1"
    }

    fn counted(&self, line: &str) -> Option<Counted> {
        let (kind, counts) = line.split_once(' ')?;
        let of = match kind {
            "call" => Counted::Call,
            "all" => Counted::Conversation,
            _ => return None,
        };
        let mut counts = counts
            .split(' ')
            .map(|count| count.parse().expect("a count"));
        let mut next = || counts.next().expect("three counts");
        Some(of(tokens(next(), next(), next())))
    }

    fn usage(&self) -> Box<dyn ReadUsage> {
        match self.usage {
            Some(sh) => Box::new(ServingUsage {
                record: Arc::clone(&self.record),
                sh,
            }),
            None => Box::new(Plan {
                home: self.record.folder().join(STATE),
            }),
        }
    }
}

/// The daemon, which notes at each ask for messages whether the launcher's record says that the plan refuses turns.
struct Watching<'m> {
    place: &'m Place,
    mailbox: &'m Mailbox,
    refused: Mutex<Vec<bool>>,
}

impl Mail for Watching<'_> {
    fn unread(&self) -> Result<Unread, Unanswered> {
        let refused = self.place.record().refused_until.is_some();
        self.refused.lock().expect("the asks").push(refused);
        self.mailbox.unread()
    }

    fn tell_managers(&self, text: &str) -> Result<(), Unanswered> {
        self.mailbox.tell_managers(text)
    }
}

/// The vendor's report of its plan's usage: one limit, each read noted in the CLI's home with the env it was given.
struct Plan {
    home: PathBuf,
}

impl Plan {
    fn limit() -> PlanLimit {
        PlanLimit {
            group: "code".to_owned(),
            window: LimitWindow::Week,
            used: 0.25,
            reset: Some("2026-12-21T00:00:00Z".parse().expect("a time")),
        }
    }
}

impl ReadUsage for Plan {
    fn read(&self, env: &[(&'static str, String)]) -> Result<UsageRead, AdapterError> {
        let path = self.home.join("reads");
        let noted = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut reads| writeln!(reads, "{env:?}"));
        noted.map_err(|source| AdapterError::Io { path, source })?;
        Ok(UsageRead {
            limits: vec![Plan::limit()],
            answer: "{}".to_owned(),
        })
    }
}

/// The daemon, which the launcher's steps reach: a test waits on them here.
#[derive(Clone, Default)]
struct Mailbox {
    steps: Arc<Mutex<Steps>>,
    stepped: Arc<Condvar>,
}

/// The ids the daemon answers, and what the launcher did.
#[derive(Default)]
struct Steps {
    unread: Vec<MessageId>,
    /// How often the launcher asked for unread messages.
    asks: usize,
    /// How many turns the CLI ended as done.
    done: usize,
    /// How many of them were over at the launcher's last ask: their process gone, their record kept.
    over: usize,
    /// The managers' notices.
    told: Vec<String>,
}

impl Mailbox {
    fn holding(ids: &[u64]) -> Mailbox {
        let mailbox = Mailbox::default();
        mailbox.hold(ids);
        mailbox
    }

    fn hold(&self, ids: &[u64]) {
        let ids = ids
            .iter()
            .map(|id| format!("M-{id:04}").parse().expect("a message id"))
            .collect();
        self.step(|steps| steps.unread = ids);
    }

    fn told(&self) -> Vec<String> {
        self.steps().told.clone()
    }

    fn steps(&self) -> MutexGuard<'_, Steps> {
        self.steps.lock().expect("the steps")
    }

    /// Notes a step and wakes the test that waits for one.
    fn step<T>(&self, step: impl FnOnce(&mut Steps) -> T) -> T {
        let noted = step(&mut self.steps());
        self.stepped.notify_all();
        noted
    }

    /// Waits until `reached` holds of the steps, or fails the test naming `what`.
    fn wait(&self, what: &str, reached: impl Fn(&Steps) -> bool) {
        let (steps, waited) = self
            .stepped
            .wait_timeout_while(self.steps(), PATIENCE, |steps| !reached(steps))
            .expect("the steps");
        drop(steps);
        assert!(!waited.timed_out(), "waited {PATIENCE:?} for {what}");
    }

    /// Waits until the launcher asked for unread messages `asks` times.
    fn asked(&self, asks: usize) {
        self.wait(&format!("ask {asks}"), |steps| steps.asks >= asks);
    }

    /// Waits until done turn `turn` is over and the launcher asked for the next messages.
    fn over(&self, turn: usize) {
        self.wait(&format!("the end of done turn {turn}"), |steps| {
            steps.over >= turn
        });
    }
}

impl Mail for Mailbox {
    fn unread(&self) -> Result<Unread, Unanswered> {
        let ids = self.step(|steps| {
            steps.asks += 1;
            steps.over = steps.done;
            steps.unread.clone()
        });
        Ok(match ids.is_empty() {
            true => Unread::Nothing,
            false => Unread::Ids(ids),
        })
    }

    fn tell_managers(&self, text: &str) -> Result<(), Unanswered> {
        self.step(|steps| steps.told.push(text.to_owned()));
        Ok(())
    }
}

/// The folders one launcher keeps: its own, the member's work, the skills, and the ring sockets'.
struct Place {
    root: TempDir,
    sockets: TempDir,
    doorbell: Doorbell,
}

impl Place {
    fn new() -> Place {
        let root = tempfile::tempdir().expect("a temp folder");
        // A socket's path holds at most 104 bytes on macOS.
        let sockets = tempfile::Builder::new()
            .prefix("zv")
            .tempdir_in("/tmp")
            .expect("a sockets folder");
        let doorbell = Doorbell::at(sockets.path(), RING_TIMEOUT);
        for folder in ["work", "skills/plain-words/tools"] {
            fs::create_dir_all(root.path().join(folder)).expect("a folder");
        }
        fs::write(
            root.path().join("skills/plain-words/SKILL.md"),
            "plain words",
        )
        .expect("a skill");
        let tool = root.path().join("skills/plain-words/tools/check.sh");
        fs::write(&tool, "exit 0").expect("a tool of the skill");
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).expect("it runs");
        Place {
            root,
            sockets,
            doorbell,
        }
    }

    fn folder(&self) -> PathBuf {
        self.root.path().join("co-harness").join("ruby-9")
    }

    /// Records the conversation `c-kept`, begun on `card`.
    fn keep_conversation(&self, card: &str) {
        fs::create_dir_all(self.folder()).expect("the launcher's folder");
        let mut record = LauncherRecord::default();
        record.bind(card);
        record.conversation = "c-kept".to_owned();
        record.save(&self.folder()).expect("the record written");
    }

    /// Writes a file of the CLI's home.
    fn keep_state(&self, file: &str, text: &str) {
        let home = self.folder().join("state");
        fs::create_dir_all(&home).expect("the CLI's home");
        fs::write(home.join(file), text).expect("a file of the CLI's home");
    }

    fn record(&self) -> LauncherRecord {
        LauncherRecord::read(&self.folder()).expect("the launcher's record")
    }

    /// The turns the launcher wrote down: the messages each was summoned for and what it used.
    fn turns(&self) -> Vec<(Vec<String>, CliTokens)> {
        let text =
            fs::read_to_string(self.folder().join("usage.jsonl")).unwrap_or_default();
        text.lines()
            .map(|line| serde_json::from_str::<TurnLine>(line).expect("a turn"))
            .inspect(|turn| assert_eq!(turn.model, "script-1"))
            .map(|turn| (turn.asked, turn.tokens))
            .collect()
    }

    fn state(&self, file: &str) -> String {
        fs::read_to_string(self.folder().join("state").join(file)).unwrap_or_default()
    }

    fn launch<'m>(&'m self, sh: &'static str, mailbox: &'m Mailbox) -> Launch<'m> {
        self.launch_under(Laid(true), sh, mailbox, None)
    }

    /// A launcher whose CLI serves on this machine: a turn starts only once `check` finds every port refuses a
    /// tokenless call.
    fn launch_serving<'m>(
        &'m self,
        sh: &'static str,
        mailbox: &'m Mailbox,
        guard: Guarding,
        check: Arc<dyn ServiceCheck>,
    ) -> Launch<'m> {
        let serving = Serving {
            guard,
            check,
            usage: None,
        };
        self.launch_under(Laid(true), sh, mailbox, Some(serving))
    }

    /// A launcher whose CLI serves, and whose usage read starts the process `usage` that `check` then looks at; no
    /// turn runs.
    fn launch_reading<'m>(
        &'m self,
        mailbox: &'m Mailbox,
        guard: Guarding,
        check: Arc<dyn ServiceCheck>,
        usage: &'static str,
    ) -> Launch<'m> {
        let serving = Serving {
            guard,
            check,
            usage: Some(usage),
        };
        self.launch_under(Laid(true), DONE, mailbox, Some(serving))
    }

    /// A launcher whose CLI starts under `lock`; `serving` says whether it serves on this machine and how it is
    /// checked.
    fn launch_under<'m>(
        &'m self,
        lock: Laid,
        sh: &'static str,
        mailbox: &'m Mailbox,
        serving: Option<Serving>,
    ) -> Launch<'m> {
        let record = Arc::new(SharedRecord::at(self.folder()));
        let program = Program::new(
            "/bin/sh".into(),
            self.root.path().join("work"),
            Arc::new(lock),
            Arc::clone(&record),
        );
        let (guard, check, usage) = match serving {
            Some(serving) => (Some(serving.guard), serving.check, serving.usage),
            None => (None, unused_check(), None),
        };
        Launch {
            member: member_name("ruby-9"),
            session: session(),
            record: Arc::clone(&record),
            doorbell: &self.doorbell,
            card: Card {
                role: "red-team".to_owned(),
                name: member_name("ruby-9"),
                text: "the red team's card".to_owned(),
            },
            skills: vec![self.root.path().join("skills/plain-words")],
            co: "/home/bin/co".to_owned(),
            build: None,
            adapter: Box::new(Script {
                sh,
                mailbox: mailbox.clone(),
                program,
                guard,
                record,
                usage,
            }),
            check,
            mail: mailbox,
            timing: FAST,
        }
    }

    /// Runs a launcher with one message, whose CLI ends its turn, until it halts or that turn is over: the managers' notices.
    fn told_by_a_halt_or_a_done_turn(&self) -> Vec<String> {
        self.told_under(Laid(true))
    }

    /// The same, the CLI under `lock`.
    fn told_under(&self, lock: Laid) -> Vec<String> {
        let mailbox = Mailbox::holding(&[1]);
        let launcher = self
            .launch_under(lock, DONE, &mailbox, None)
            .open()
            .expect("the launcher opens");
        let stop = StopOnDrop(launcher.stopper());

        thread::scope(|scope| {
            scope.spawn(|| {
                let stop = stop;
                mailbox.wait("a halt or a done turn", |steps| {
                    !steps.told.is_empty() || steps.over > 0
                });
                drop(stop);
            });
            launcher.run()
        });

        mailbox.told()
    }

    fn ring(&self) {
        assert!(
            self.doorbell.ring(&session()),
            "the launcher listens in {}",
            self.sockets.path().display()
        );
    }

    /// Rings, and waits until the ring is in the launcher's queue, ahead of a stop sent after it. The launcher reads
    /// one connection at a time and queues its ring before it takes the next, so once it closed a second one, or is
    /// gone with its socket, it has the first.
    fn queue_ring(&self) {
        self.ring();
        let Ok(mut second) =
            UnixStream::connect(self.sockets.path().join(format!("{}.sock", session())))
        else {
            return;
        };
        second
            .set_read_timeout(Some(PATIENCE))
            .expect("a time limit");
        drop(second.shutdown(Shutdown::Write));
        if let Err(error) = second.read_to_end(&mut Vec::new()) {
            assert_ne!(
                error.kind(),
                io::ErrorKind::WouldBlock,
                "the launcher reads its socket"
            );
        }
    }
}

fn tokens(input: u64, cache_read: u64, output: u64) -> CliTokens {
    CliTokens {
        input,
        cache_read,
        output,
    }
}

fn session() -> CompanySession {
    "local_ruby-9".parse().expect("a session")
}

/// Stops the launcher when the test's driver ends, its checks failed or not.
struct StopOnDrop(Stopper);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.stop(15);
    }
}

/// Running a launcher until the managers hear a notice.
trait Halts {
    /// Runs the launcher until the managers hear a notice, then stops it: the notices they heard.
    fn halted(self, mailbox: &Mailbox) -> Vec<String>;
}

impl Halts for Launcher<'_> {
    fn halted(self, mailbox: &Mailbox) -> Vec<String> {
        let stop = StopOnDrop(self.stopper());
        thread::scope(|scope| {
            scope.spawn(|| {
                let stop = stop;
                mailbox.wait("the managers' notice", |steps| !steps.told.is_empty());
                drop(stop);
            });
            self.run()
        });
        mailbox.told()
    }
}

#[test]
fn each_summon_resumes_the_conversation_the_first_one_named() {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[1]);
    let launcher = place
        .launch(DONE, &mailbox)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    let exit = thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            mailbox.over(1);
            mailbox.hold(&[1, 2]);
            place.ring();
            mailbox.over(2);
            drop(stop);
        });
        launcher.run()
    });

    assert_eq!(exit, Exit::Signal(15));
    let starts: Vec<String> = place.state("starts").lines().map(str::to_owned).collect();
    let first = place.record().conversation;
    assert!(first.starts_with("c-"), "{first:?}");
    assert_eq!(
        starts,
        [
            "resume= env=set".to_owned(),
            format!("resume={first} env=set")
        ]
    );
    let prompts = place.state("prompts");
    assert_eq!(prompts.matches("M-0001").count(), 1, "{prompts}");
    assert_eq!(prompts.matches("M-0002").count(), 1, "{prompts}");
    assert_eq!(place.state("agent/card.md"), "the red team's card");
    assert_eq!(
        place.state("agent/skills/plain-words/SKILL.md"),
        "plain words"
    );
    let tool = place
        .folder()
        .join("state/agent/skills/plain-words/tools/check.sh");
    let tool = fs::metadata(tool).expect("the skill's tool");
    assert_eq!(tool.permissions().mode() & 0o777, 0o755);
    let record = place.record();
    assert_eq!(
        (record.launcher, record.harness, record.busy),
        (None, None, false)
    );
    assert!(mailbox.told().is_empty(), "{:?}", mailbox.told());
}

#[test]
fn a_turns_end_keeps_the_plans_limits_read_once_while_fresh() {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[1]);
    let launcher = place
        .launch(DONE, &mailbox)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            mailbox.over(1);
            mailbox.hold(&[1, 2]);
            place.ring();
            mailbox.over(2);
            drop(stop);
        });
        launcher.run()
    });

    let record = place.record();
    assert_eq!(record.limits, [Plan::limit()]);
    assert!(record.limits_at.is_some(), "{record:?}");
    assert_eq!(place.state("reads"), "[(\"ZV_ENV\", \"set\")]\n");
}

/// Breaks: open a folder or a file of the CLI's home through a link; put the file in the place of a link without a word; or
/// summon the member all the same.
#[test]
fn a_link_on_the_way_to_a_file_of_the_setup_halts_the_member_and_nothing_is_written_through_it()
 {
    for (link, leads_to_a_file) in [
        ("state", false),
        ("state/agent", false),
        ("state/agent/card.md", true),
        ("state/agent/skills", false),
        ("state/agent/skills/plain-words", false),
        ("state/agent/skills/plain-words/SKILL.md", true),
    ] {
        let place = Place::new();
        let outside = place.root.path().join("outside");
        fs::create_dir(&outside).expect("a folder outside");
        let theirs = outside.join("theirs");
        fs::write(&theirs, "theirs").expect("a file outside");
        let at = place.folder().join(link);
        fs::create_dir_all(at.parent().expect("a folder above")).expect("the folders");
        let leads = if leads_to_a_file { &theirs } else { &outside };
        symlink(leads, &at).expect("a link");

        let told = place.told_by_a_halt_or_a_done_turn();

        assert_eq!(told.len(), 1, "a link at {link:?}: {told:?}");
        assert!(told[0].contains("a link"), "a link at {link:?}: {told:?}");
        assert_eq!(place.state("starts"), "", "a link at {link:?}");
        let text = fs::read_to_string(&theirs).expect("the file outside");
        assert_eq!(text, "theirs", "a link at {link:?}");
        let through = ["agent", "state/agent", "card.md", "plain-words", "SKILL.md"]
            .map(|written| outside.join(written).exists());
        assert_eq!(through, [false; 5], "a link at {link:?}");
    }
}

/// Break: open the launcher's folder by its path, and the lock and the record are written where a link in its place leads.
#[test]
fn a_link_in_the_place_of_the_launchers_folder_opens_no_launcher() {
    let place = Place::new();
    let outside = place.root.path().join("outside");
    fs::create_dir(&outside).expect("a folder outside");
    let above = place.folder();
    fs::create_dir_all(above.parent().expect("a folder above")).expect("the folder");
    symlink(&outside, place.folder()).expect("a link");
    let mailbox = Mailbox::holding(&[1]);

    let refused = place.launch(DONE, &mailbox).open().err();

    let refused = refused.expect("no launcher opens").to_string();
    assert!(refused.contains("a link"), "{refused}");
    let written = fs::read_dir(&outside).expect("the folder outside").count();
    assert_eq!(written, 0);
}

/// Break: start the CLI without its lock, or go on to summon the member.
#[test]
fn a_member_whose_lock_is_not_laid_is_halted_and_nothing_starts() {
    let place = Place::new();

    let told = place.told_under(Laid(false));

    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("the lock is not laid"), "{told:?}");
    assert_eq!(place.state("starts"), "");
}

/// Break: summon the member beside a person's start of its CLI, and two renew one sign-in.
#[test]
fn a_summon_waits_for_the_end_of_a_start_by_hand() {
    let place = Place::new();
    fs::create_dir_all(place.folder()).expect("the launcher's folder");
    let by_hand = FileLock::try_open(&place.folder().join(SEAT));
    let by_hand = by_hand.expect("the lock").expect("nobody holds it");
    let mailbox = Mailbox::holding(&[1]);
    let launcher = place
        .launch(DONE, &mailbox)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            place.queue_ring();
            assert_eq!(
                (mailbox.steps().asks, place.state("reads")),
                (0, String::new())
            );
            drop(by_hand);
            mailbox.over(1);
            drop(stop);
        });
        launcher.run()
    });

    assert_eq!(place.state("starts").lines().count(), 1);
    let free = FileLock::try_open(&place.folder().join(SEAT)).expect("the lock");
    assert!(free.is_some(), "a person may start the CLI again");
}

/// What a start by hand left running holds the lock as it did. Breaks: wait without a word; tell of it again; or summon the
/// member no more.
#[test]
fn a_start_by_hand_that_does_not_end_is_told_once() {
    let place = Place::new();
    fs::create_dir_all(place.folder()).expect("the launcher's folder");
    let seat = place.folder().join(SEAT);
    let by_hand = FileLock::try_open(&seat).expect("the lock");
    let mailbox = Mailbox::holding(&[1]);
    let quick = Timing {
        turn_quiet: Duration::from_millis(300),
        ..FAST
    };
    let launcher = Launch {
        timing: quick,
        ..place.launch(DONE, &mailbox)
    }
    .open()
    .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            mailbox.wait("the managers' notice", |steps| !steps.told.is_empty());
            place.queue_ring();
            drop(by_hand);
            mailbox.over(1);
            drop(stop);
        });
        launcher.run()
    });

    let told = mailbox.told();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains(&format!("`lsof '{}'`", seat.display())),
        "{told:?}"
    );
    assert_eq!(place.state("starts").lines().count(), 1);
}

/// Break: end only what ran a turn, and a status or a read of the usage that outlived its launcher renews the sign-in beside
/// the next one.
#[test]
fn what_a_former_launcher_left_is_ended_also_where_no_turn_ran() {
    let place = Place::new();
    fs::create_dir_all(place.folder()).expect("the launcher's folder");
    let mut left = Command::new("/bin/sleep")
        .arg("60")
        .new_session()
        .spawn()
        .expect("a process");
    let record = SharedRecord::at(place.folder());
    record.started(Pid(left.id().cast_signed()));
    assert!(!place.record().busy);
    let mailbox = Mailbox::holding(&[]);

    let launcher = place.launch(DONE, &mailbox).open();

    let ended = left.wait().expect("its end");
    assert_eq!(ended.signal(), Some(9));
    assert_eq!(place.record().harness, None);
    drop(launcher.expect("the launcher opens"));
}

/// Breaks: record no refusal, and a member at its limit looks as if it rested; or keep the refusal after a done turn.
#[test]
fn a_refusal_by_the_plans_limit_stands_in_the_record_until_a_turn_is_done() {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[1]);
    let launcher = place
        .launch(REFUSED, &mailbox)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());
    let before = Timestamp::now();

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            mailbox.over(1);
            drop(stop);
        });
        launcher.run()
    });

    let refused =
        LauncherRecord::read(&place.folder().join("state")).expect("the kept record");
    let until = refused.refused_until.expect("the refusal");
    assert!(until >= before + LIFTS, "{until}");
    assert_eq!(place.record().refused_until, None);
}

/// Whoever asks meanwhile reads the record. Break: leave the save to the read of the usage, which a fresh one skips, and the
/// refusal is written only as the next turn starts.
#[test]
fn a_refusal_is_in_the_record_before_the_next_turn_though_the_usage_is_fresh() {
    let place = Place::new();
    fs::create_dir_all(place.folder()).expect("the launcher's folder");
    let read = LauncherRecord {
        limits_at: Some(Timestamp::now()),
        ..LauncherRecord::default()
    };
    read.save(&place.folder()).expect("the record written");
    let mailbox = Mailbox::holding(&[1]);
    let watching = Watching {
        place: &place,
        mailbox: &mailbox,
        refused: Mutex::default(),
    };
    let launcher = Launch {
        mail: &watching,
        ..place.launch(REFUSED, &mailbox)
    }
    .open()
    .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            mailbox.over(1);
            drop(stop);
        });
        launcher.run()
    });

    let refused = watching.refused.lock().expect("the asks");
    assert_eq!(*refused, [false, true, false]);
    assert_eq!(place.state("reads"), "");
}

#[test]
fn a_launcher_with_no_mail_keeps_the_plans_limits_before_any_turn() {
    let place = Place::new();
    // A member's CLI home, signed in by its earlier turns.
    fs::create_dir_all(place.folder().join("state")).expect("the CLI's home");
    let mailbox = Mailbox::holding(&[]);
    let launcher = place
        .launch(DONE, &mailbox)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            mailbox.asked(1);
            drop(stop);
        });
        launcher.run()
    });

    let record = place.record();
    assert_eq!(record.limits, [Plan::limit()]);
    assert_eq!(place.state("prompts"), "");
    assert_eq!(place.state("reads"), "[(\"ZV_ENV\", \"set\")]\n");
}

#[test]
fn a_conversation_named_as_its_turn_ends_is_resumed_and_the_turn_done() {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[1]);
    let launcher = place
        .launch(FINISHING, &mailbox)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            mailbox.over(1);
            mailbox.hold(&[1, 2]);
            place.ring();
            mailbox.over(2);
            drop(stop);
        });
        launcher.run()
    });

    let first = place.record().conversation;
    assert!(first.starts_with("c-"), "{first:?}");
    let starts: Vec<String> = place.state("starts").lines().map(str::to_owned).collect();
    assert_eq!(starts, ["resume=".to_owned(), format!("resume={first}")]);
    let prompts = place.state("prompts");
    assert_eq!(prompts.matches("M-0001").count(), 1, "{prompts}");
    assert!(mailbox.told().is_empty(), "{:?}", mailbox.told());
}

#[test]
fn a_turns_calls_make_one_line_with_the_messages_it_was_summoned_for_a_failed_turns_too()
{
    let place = Place::new();
    let mailbox = Mailbox::holding(&[1]);
    let launcher = place
        .launch(CALLS, &mailbox)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            mailbox.over(1);
            drop(stop);
        });
        launcher.run()
    });

    let asked = vec!["M-0001".to_owned()];
    assert_eq!(
        place.turns(),
        [
            (asked.clone(), tokens(10, 5, 1)),
            (asked, tokens(30, 11, 3))
        ]
    );
}

#[test]
fn a_count_of_the_whole_conversation_is_written_as_what_each_turn_added() {
    for (known, first) in [(false, Some(tokens(100, 40, 7))), (true, None)] {
        let place = Place::new();
        if known {
            // A conversation from before the record held a count: what its next turn added is not known.
            place.keep_conversation("the red team's card");
        }
        let mailbox = Mailbox::holding(&[1]);
        let launcher = place
            .launch(GROWING, &mailbox)
            .open()
            .expect("the launcher opens");
        let stop = StopOnDrop(launcher.stopper());

        thread::scope(|scope| {
            scope.spawn(|| {
                let stop = stop;
                mailbox.over(1);
                mailbox.hold(&[1, 2]);
                place.ring();
                mailbox.over(2);
                drop(stop);
            });
            launcher.run()
        });

        let first = first.map(|tokens| (vec!["M-0001".to_owned()], tokens));
        let second = (vec!["M-0002".to_owned()], tokens(30, 50, 2));
        let turns: Vec<_> = first.into_iter().chain([second]).collect();
        assert_eq!(
            place.turns(),
            turns,
            "a conversation kept from before: {known}"
        );
    }
}

/// Breaks: leave `counted` out of the record's file; or keep it as a changed card starts a new conversation.
#[test]
fn a_count_goes_on_after_a_restart_and_begins_at_zero_on_another_card() {
    for (card, second) in [
        ("the red team's card", tokens(30, 50, 2)),
        ("a newer card", tokens(130, 90, 9)),
    ] {
        let place = Place::new();
        for (turn, card) in [(1, "the red team's card"), (2, card)] {
            let mailbox = Mailbox::holding(&[turn]);
            let mut launch = place.launch(GROWING, &mailbox);
            launch.card.text = card.to_owned();
            let launcher = launch.open().expect("the launcher opens");
            let stop = StopOnDrop(launcher.stopper());
            thread::scope(|scope| {
                scope.spawn(|| {
                    let stop = stop;
                    mailbox.over(1);
                    drop(stop);
                });
                launcher.run()
            });
        }

        let turns = [
            (vec!["M-0001".to_owned()], tokens(100, 40, 7)),
            (vec!["M-0002".to_owned()], second),
        ];
        assert_eq!(place.turns(), turns, "started again on {card:?}");
    }
}

#[test]
fn a_conversation_started_on_another_card_is_not_resumed() {
    for (card, resumed) in [("the red team's card", "c-kept"), ("an older card", "")] {
        let place = Place::new();
        place.keep_conversation(card);
        let mailbox = Mailbox::holding(&[1]);
        let launcher = place
            .launch(DONE, &mailbox)
            .open()
            .expect("the launcher opens");
        let stop = StopOnDrop(launcher.stopper());

        thread::scope(|scope| {
            scope.spawn(|| {
                let stop = stop;
                mailbox.over(1);
                drop(stop);
            });
            launcher.run()
        });

        let first = place.state("starts").lines().next().map(str::to_owned);
        assert_eq!(
            first,
            Some(format!("resume={resumed} env=set")),
            "the conversation began on {card:?}"
        );
    }
}

#[test]
fn a_second_launcher_for_the_member_is_refused() {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[]);
    let first = place
        .launch(DONE, &mailbox)
        .open()
        .expect("the first launcher opens");

    let second = place
        .launch(DONE, &mailbox)
        .open()
        .err()
        .expect("the lock is held");

    assert!(
        matches!(second, LaunchError::Held(ref lock) if *lock == place.folder().join("lock")),
        "{second:?}"
    );
    drop(first);
}

/// A record cut short may name a CLI that still runs, so no second one starts beside it. Break: take a record that does
/// not parse for one that names no process.
#[test]
fn a_launcher_whose_record_does_not_read_is_refused_and_the_record_stays() {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[]);
    let file = place.folder().join(LauncherRecord::FILE);
    fs::create_dir_all(place.folder()).expect("the launcher's folder");
    fs::write(&file, r#"{"pid": 4242, "sta"#).expect("a record cut short");

    let refused = place
        .launch(DONE, &mailbox)
        .open()
        .err()
        .expect("no launcher opens");

    assert!(
        matches!(refused, LaunchError::Io { ref path, .. } if *path == file),
        "{refused:?}"
    );
    assert_eq!(
        fs::read_to_string(&file).expect("the record"),
        r#"{"pid": 4242, "sta"#
    );
}

#[test]
fn failed_summons_in_a_row_halt_the_member_with_one_notice() {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[1]);
    let launcher = place
        .launch(CRASH, &mailbox)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            mailbox.wait("the managers' notice", |steps| !steps.told.is_empty());
            place.ring();
            mailbox.hold(&[1, 2]);
            place.queue_ring();
            drop(stop);
        });
        launcher.run()
    });

    let told = mailbox.told();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0]
            .starts_with("launcher for ruby-9: its kimi CLI failed 3 summons in a row"),
        "{told:?}"
    );
    assert_eq!(place.state("starts").lines().count(), 3);
    assert_eq!(
        mailbox.steps().asks,
        3,
        "a halted member's mail is not asked for"
    );
}

/// The managers' notices of a launcher whose CLI says `no` times that it holds no sign-in, its status saying `status`,
/// then breaks `breaks` times and then ends its turns: once it halted or a turn was done.
fn told_after(status: &str, no: usize, breaks: usize) -> Vec<String> {
    let place = Place::new();
    place.keep_state("status", status);
    for (file, times) in [("no", no), ("breaks", breaks)] {
        place.keep_state(file, &"x\n".repeat(times));
    }
    let mailbox = Mailbox::holding(&[1]);
    let launcher = place
        .launch(ASKED, &mailbox)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            mailbox.wait("a halt or a done turn", |steps| {
                steps.told.iter().any(|told| told.contains("no more")) || steps.over > 0
            });
            drop(stop);
        });
        launcher.run()
    });

    mailbox.told()
}

#[test]
fn a_sign_in_is_missing_once_the_status_said_so_at_every_summon_in_a_row() {
    let told = told_after("missing", 3, 0);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with(
            "launcher for ruby-9: kimi's sign-in is missing: ruby-9 needs `kimi login`; its own status said so at 3 \
             summons in a row."
        ),
        "{told:?}"
    );
}

#[test]
fn a_cli_that_breaks_among_answers_of_no_sign_in_is_told_as_broken() {
    let told = told_after("missing", 2, 1);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0]
            .starts_with("launcher for ruby-9: its kimi CLI failed 3 summons in a row"),
        "{told:?}"
    );
}

#[test]
fn a_sign_in_found_at_a_later_summon_halts_nobody() {
    assert_eq!(told_after("missing", 2, 0), [] as [String; 0]);
}

/// Break: count such a summon toward the crash loop, and the member halts at the third.
#[test]
fn a_sign_in_the_status_does_not_miss_halts_nobody_and_is_told_once() {
    for (status, says) in [
        ("stands", "its own status says the sign-in stands"),
        (
            "late",
            "its own status gave no answer: kimi: kimi ran past 15s and was ended",
        ),
    ] {
        let told = told_after(status, 5, 0);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(
            told[0].starts_with(&format!(
                "launcher for ruby-9: its kimi CLI asked for a sign-in at 3 summons in a row, and {says}."
            )),
            "{told:?}"
        );
    }
}

/// Break: summon again after the backoff of a failed summon.
#[test]
fn a_summon_after_one_the_status_does_not_miss_waits_the_longest_backoff() {
    let place = Place::new();
    place.keep_state("status", "stands");
    place.keep_state("no", "x\nx\n");
    let mailbox = Mailbox::holding(&[1]);
    let longest = Duration::from_millis(400);
    let launcher = Launch {
        timing: Timing {
            backoff_max: longest,
            ..FAST
        },
        ..place.launch(ASKED, &mailbox)
    }
    .open()
    .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    let began = Instant::now();
    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            mailbox.over(1);
            drop(stop);
        });
        launcher.run()
    });

    let took = began.elapsed();
    assert!(
        took >= longest * 2,
        "two refused summons and a done turn took {took:?}"
    );
}

/// Break: keep the count of such summons as a turn is done.
#[test]
fn a_done_turn_ends_the_row_of_summons_that_asked_for_a_sign_in() {
    let place = Place::new();
    place.keep_state("status", "stands");
    let mailbox = Mailbox::holding(&[1]);
    let launcher = place
        .launch(WAVERING, &mailbox)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            mailbox.over(1);
            mailbox.hold(&[1, 2]);
            place.ring();
            mailbox.over(2);
            drop(stop);
        });
        launcher.run()
    });

    assert_eq!(place.state("starts").lines().count(), 6);
    assert_eq!(mailbox.told(), [] as [String; 0]);
}

/// Break: halt on such a setup, as on one that can't write its files.
#[test]
fn a_setup_without_a_sign_in_or_an_answer_counts_as_one_failed_summon() {
    for status in ["missing", "late"] {
        for (setups, halted) in [(2, false), (3, true)] {
            let place = Place::new();
            place.keep_state("setups", &format!("{status}\n").repeat(setups));
            let told = place.told_by_a_halt_or_a_done_turn();
            assert_eq!(
                told.len(),
                usize::from(halted),
                "{setups} setups said {status}: {told:?}"
            );
            assert_eq!(
                place.state("starts").is_empty(),
                halted,
                "{setups} setups said {status}"
            );
        }
    }
}

#[test]
fn a_summon_the_launcher_stops_counts_toward_no_crash_loop() {
    let place = Place::new();
    place.keep_conversation("the red team's card");
    let mailbox = Mailbox::holding(&[1]);
    let quick = Timing {
        turn_quiet: Duration::from_millis(300),
        ..FAST
    };
    let launcher = Launch {
        timing: quick,
        ..place.launch(SILENT, &mailbox)
    }
    .open()
    .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            // Three failed summons halt the member: the fourth ask comes only if the stopped ones count as none.
            mailbox.asked(4);
            drop(stop);
        });
        launcher.run()
    });

    assert!(mailbox.told().is_empty(), "{:?}", mailbox.told());
    assert!(
        place
            .state("starts")
            .lines()
            .all(|start| start == "resume=c-kept"),
        "each summon resumes the conversation the stopped ones kept: {}",
        place.state("starts")
    );
    assert_eq!(place.record().conversation, "c-kept");
}

#[test]
fn a_moved_build_ends_the_launcher_between_turns() {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[1]);
    let link = place.root.path().join("co-current");
    symlink("build-a", &link).expect("the build link");
    let launcher = Launch {
        build: Some(link.clone()),
        ..place.launch(DONE, &mailbox)
    }
    .open()
    .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    let exit = thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            mailbox.over(1);
            fs::remove_file(&link).expect("the old link removed");
            symlink("build-b", &link).expect("the new link");
            mailbox.hold(&[1, 2]);
            place.queue_ring();
            drop(stop);
        });
        launcher.run()
    });

    assert_eq!(exit, Exit::Reload);
    assert!(
        !place.state("prompts").contains("M-0002"),
        "{}",
        place.state("prompts")
    );
    assert!(mailbox.told().is_empty(), "{:?}", mailbox.told());
}

#[test]
fn a_lost_conversation_is_started_anew_at_once() {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[1]);
    // A failed summon waits a minute, far past the test's patience: only a lost conversation's new start comes at once.
    let slow = Timing {
        backoff_first: Duration::from_secs(60),
        backoff_max: Duration::from_secs(60),
        ..FAST
    };
    let launcher = Launch {
        timing: slow,
        ..place.launch(FORGETFUL, &mailbox)
    }
    .open()
    .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            for (round, ids) in [[1, 2], [1, 3], [1, 4]].into_iter().enumerate() {
                mailbox.over(round + 1);
                mailbox.hold(&ids);
                place.ring();
            }
            mailbox.over(4);
            drop(stop);
        });
        launcher.run()
    });

    assert!(mailbox.told().is_empty(), "{:?}", mailbox.told());
    let starts = place.state("starts");
    let resumed = starts.lines().filter(|start| *start != "resume=").count();
    assert_eq!((starts.lines().count(), resumed), (7, 3), "{starts}");
    assert!(
        place.state("prompts").contains("M-0004"),
        "{}",
        place.state("prompts")
    );
}

/// macOS drops a connection it has no descriptor for, and the ring with it. Break: go on after a failed accept without a
/// ring.
#[test]
fn a_ring_the_launcher_has_no_descriptor_for_is_heard() {
    let Some(process) =
        Crowded::child("launcher::a_ring_the_launcher_has_no_descriptor_for_is_heard")
    else {
        return;
    };
    let place = Place::new();
    let mailbox = Mailbox::holding(&[]);
    let launcher = place
        .launch(DONE, &mailbox)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());
    let path = place.sockets.path().join(format!("{}.sock", session()));

    thread::scope(|scope| {
        scope.spawn(|| {
            let (stop, process) = (stop, process);
            mailbox.asked(1);
            let knock = process.knock(&At::Unix(&path));
            mailbox.asked(2);
            drop(knock);
            drop(stop);
        });
        launcher.run()
    });
}

/// A CLI that serves on this machine and whose service answers a tokenless call is halted before its prompt. Break:
/// feed the prompt and summon on though the check failed.
#[test]
fn a_service_that_answers_without_a_token_halts_the_member_before_the_prompt() {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[1]);
    // The one port answers 200 to a tokenless call, so the check fails.
    let check = Arc::new(Begun {
        starts: place.folder().join("state/starts"),
        service: Answering {
            ports: vec![9001],
            status: 200,
        },
    });
    let launcher = place
        .launch_serving(DONE, &mailbox, serving_guard(), check)
        .open()
        .expect("the launcher opens");

    let told = launcher.halted(&mailbox);

    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains("did not pass its check"),
        "the halt names why: {told:?}"
    );
    // The CLI started, but its stdin was closed with no prompt, so it ran the turn on nothing.
    assert_eq!(place.state("prompts"), "", "no prompt was fed");
    assert_eq!(place.state("starts").lines().count(), 1, "summoned once");
}

/// The usage read starts the CLI, which serves on this machine too; a port of it that answers a tokenless call halts
/// the member. Break: only log the failed read, and the next turn would start.
#[test]
fn a_usage_reads_service_that_answers_without_a_token_halts_the_member() {
    let place = Place::new();
    // A signed-in CLI home, so the launcher reads usage at its start, with no turn.
    fs::create_dir_all(place.folder().join("state")).expect("the CLI's home");
    let mailbox = Mailbox::holding(&[]);
    // Its one port answers 200 to a tokenless call, so the check of the usage read fails.
    let check = Arc::new(Answering {
        ports: vec![9001],
        status: 200,
    });
    let launcher = place
        .launch_reading(&mailbox, serving_guard(), check, "sleep 1")
        .open()
        .expect("the launcher opens");

    let told = launcher.halted(&mailbox);

    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("did not pass its check"), "{told:?}");
}

/// A usage read whose process opens no port before it ends is no fault: the member is not halted and the limits are
/// read. Break: take a read that showed no port for a service that answered.
#[test]
fn a_usage_read_that_opens_no_port_does_not_halt_the_member() {
    let place = Place::new();
    fs::create_dir_all(place.folder().join("state")).expect("the CLI's home");
    let mailbox = Mailbox::holding(&[]);
    // No port ever shows, so the check ends as `Gone`.
    let check = Arc::new(Answering {
        ports: Vec::new(),
        status: 200,
    });
    let launcher = place
        .launch_reading(&mailbox, serving_guard(), check, "exit 0")
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let stop = stop;
            // The read ends and its limits are written; a halt would have killed it first and written none.
            assert!(
                waited(|| !place.record().limits.is_empty()),
                "the usage read completed"
            );
            drop(stop);
        });
        launcher.run()
    });

    assert!(mailbox.told().is_empty(), "{:?}", mailbox.told());
    assert_eq!(place.record().limits, [Plan::limit()]);
}

/// Break: feed the prompt as the CLI starts, or never.
#[test]
fn a_service_that_wants_a_token_lets_the_prompt_in() {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[1]);
    let (check, begins, answers) = Held::open();
    let launcher = place
        .launch_serving(DONE, &mailbox, serving_guard(), check)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let (stop, begins) = (stop, begins);
            begins.recv_timeout(PATIENCE).expect("the check began");
            assert_eq!(place.state("prompts"), "", "no prompt before the answer");
            answers.send(401).expect("the probe waits");
            mailbox.over(1);
            drop(stop);
        });
        launcher.run()
    });

    assert!(
        place.state("prompts").contains("M-0001"),
        "the prompt went in"
    );
    assert!(mailbox.told().is_empty(), "{:?}", mailbox.told());
}

/// No port ever shows, so the check waits for its whole window. Break: check on the launcher's own loop, or leave the check
/// waiting for a process that the launcher stops, and the stop waits as long.
#[test]
fn a_stop_during_the_check_of_a_turn_waits_for_no_port() {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[1]);
    let check = Arc::new(Answering {
        ports: Vec::new(),
        status: 200,
    });
    let launcher = place
        .launch_serving(DONE, &mailbox, serving_guard(), check)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    let (exit, took) = thread::scope(|scope| {
        let driver = scope.spawn(|| {
            let stop = stop;
            assert!(waited(|| place.record().busy), "the turn runs");
            drop(stop);
            Instant::now()
        });
        let exit = launcher.run();
        let ended = Instant::now();
        (exit, ended - driver.join().expect("the driver"))
    });

    assert_eq!(exit, Exit::Signal(15));
    assert!(took < Duration::from_secs(5), "the stop took {took:?}");
    assert!(mailbox.told().is_empty(), "{:?}", mailbox.told());
    assert_eq!(place.state("prompts"), "", "no prompt was fed");
}

/// The port is asked as the launcher stops the CLI. Breaks: take a port that closes by that for a fault, or pass over one that
/// answers without a token.
#[test]
fn a_stop_during_the_check_halts_for_an_answer_and_not_for_a_closed_port() {
    for (answer, halts) in [(None, false), (Some(200), true)] {
        let told = told_as_stopped(answer);
        assert_eq!(told.len(), usize::from(halts), "{answer:?}: {told:?}");
    }
}

/// What the managers hear of a launcher that is stopped while it asks the port of its CLI, which answers with the status
/// `answer` once it is being stopped, or closes.
fn told_as_stopped(answer: Option<u16>) -> Vec<String> {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[1]);
    let (check, begins, answers) = Held::open();
    let launcher = place
        .launch_serving(LINGERING, &mailbox, serving_guard(), check)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let (stop, begins, answers) = (stop, begins, answers);
            begins.recv_timeout(PATIENCE).expect("the check began");
            assert!(waited(|| !place.state("trapped").is_empty()), "it runs");
            drop(stop);
            assert!(waited(|| !place.state("stopping").is_empty()), "it stops");
            if let Some(status) = answer {
                answers.send(status).expect("the probe waits");
            }
        });
        launcher.run()
    });

    mailbox.told()
}

/// Breaks: kill the group of the CLI once, and on macOS a command that it starts at that moment lives on.
#[test]
fn a_cli_that_is_killed_leaves_no_command_it_was_starting() {
    for nth in 0..KILLS {
        let place = Place::new();
        place.keep_state("forks", FORKS);
        let mailbox = Mailbox::holding(&[1]);
        let mut launch = place.launch(FORKING, &mailbox);
        launch.timing.stop = Duration::from_millis(20);
        let launcher = launch.open().expect("the launcher opens");
        let stop = StopOnDrop(launcher.stopper());

        thread::scope(|scope| {
            scope.spawn(|| {
                let stop = stop;
                let held = place.folder().join("state/held");
                assert!(waited(|| held.exists()), "it runs");
                let mut held = fs::File::open(held).expect("the pipe");
                held.read_exact(&mut [0; 3]).expect("its word");
                let began = Instant::now();
                drop(stop);
                // The pipe ends once nobody of the group holds it.
                held.read_to_end(&mut Vec::new()).expect("its end");
                assert!(
                    began.elapsed() < Duration::from_secs(40),
                    "the group of kill {nth} lives on"
                );
            });
            launcher.run()
        });
    }
}

/// The CLI ends while its port is asked, and only then the port answers without a token. Break: tell of the exit ahead of what
/// the check found, and the next summon starts.
#[test]
fn a_fault_found_after_the_turns_process_ended_halts_the_member() {
    let place = Place::new();
    let mailbox = Mailbox::holding(&[1]);
    let (check, begins, answers) = Held::open();
    let crash = "echo x >> \"$HOME/starts\"\nsleep 0.5\nexit 3\n";
    let launcher = place
        .launch_serving(crash, &mailbox, serving_guard(), check)
        .open()
        .expect("the launcher opens");
    let stop = StopOnDrop(launcher.stopper());

    thread::scope(|scope| {
        scope.spawn(|| {
            let (stop, begins) = (stop, begins);
            begins.recv_timeout(PATIENCE).expect("the check began");
            let ended = || !place.record().harness_runs();
            assert!(waited(ended), "the process ended");
            answers.send(200).expect("the probe waits");
            mailbox.wait("the managers' notice", |steps| !steps.told.is_empty());
            drop(stop);
        });
        launcher.run()
    });

    let told = mailbox.told();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("did not pass its check"), "{told:?}");
    assert_eq!(place.state("starts").lines().count(), 1, "summoned once");
}

/// The read's process ends while its port is asked, and only then the port answers without a token. Break: let the read end
/// before its check, and the next summon starts, or the launcher ends without a word of the fault.
#[test]
fn a_fault_found_after_the_usage_read_ended_halts_the_member() {
    for stops in [false, true] {
        halts_after_the_read(stops);
    }
}

/// Checks that the member is halted before a summon, the launcher stopped ahead of the port's answer where it `stops`.
fn halts_after_the_read(stops: bool) {
    let place = Place::new();
    fs::create_dir_all(place.folder().join("state")).expect("the CLI's home");
    let mailbox = Mailbox::holding(&[1]);
    let (check, begins, answers) = Held::open();
    let launcher = place
        .launch_reading(&mailbox, serving_guard(), check, "sleep 0.5")
        .open()
        .expect("the launcher opens");
    let stop = Some(StopOnDrop(launcher.stopper()));

    thread::scope(|scope| {
        scope.spawn(|| {
            let (mut stop, begins) = (stop, begins);
            begins.recv_timeout(PATIENCE).expect("the check began");
            let ended = || place.record().harness.is_none();
            assert!(waited(ended), "the read ended");
            if stops {
                drop(stop.take());
            }
            // A launcher that waits for no check has the time to end, or to summon.
            let (_waker, waiter) = mpsc::channel::<()>();
            let _ = waiter.recv_timeout(Duration::from_millis(300));
            let _ = answers.send(200);
            mailbox.wait("the managers' notice", |steps| !steps.told.is_empty());
            drop(stop);
        });
        launcher.run()
    });

    let told = mailbox.told();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("did not pass its check"), "{told:?}");
    assert_eq!(place.state("starts"), "", "no summon started");
}

/// The settings of a serving CLI whose one port the check asks.
fn serving_guard() -> Guarding {
    Guarding {
        clear: "unset -m 'SAMPLE_*'".to_owned(),
        ports: 1,
        ask: Ask {
            path: "/probe/read".to_owned(),
            body: "{}".to_owned(),
            headers: BTreeMap::new(),
        },
    }
}

/// Waits up to [`PATIENCE`] for `cond`, polling on a channel's timeout rather than sleeping.
fn waited(cond: impl Fn() -> bool) -> bool {
    let (_waker, waiter) = mpsc::channel::<()>();
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        let _ = waiter.recv_timeout(Duration::from_millis(20));
    }
    cond()
}
