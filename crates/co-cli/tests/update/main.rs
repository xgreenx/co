//! `co update`: the binary of the commit the main checkout pins or of its committed `build/rust`, built when no binary names its tree, turned
//! to once it starts, its launchd jobs restarted, and what stops it told to the managers once per tree and step
//! through the daemon's `update.failed`. The update cases are build/tests/test_entry.py's, against a cargo and a
//! launchctl stood in for, and a curl that asks a server of the test in GitHub's place.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    env,
    error::Error,
    ffi::{
        OsStr,
        OsString,
    },
    fs::{
        self,
        OpenOptions,
        Permissions,
    },
    io::{
        self,
        BufRead as _,
        BufReader,
        Write,
    },
    mem,
    net::TcpListener,
    num::NonZeroUsize,
    os::unix::{
        fs::{
            OpenOptionsExt as _,
            PermissionsExt as _,
            symlink,
        },
        net::UnixListener,
    },
    path::{
        Path,
        PathBuf,
    },
    process::{
        Child,
        Command,
        ExitCode,
        Stdio,
    },
    sync::{
        Arc,
        LazyLock,
        Mutex,
        MutexGuard,
        atomic::{
            AtomicBool,
            AtomicUsize,
            Ordering,
        },
        mpsc::{
            self,
            Receiver,
            Sender,
        },
    },
    thread,
    time::Duration,
};

use clap::{
    CommandFactory,
    Parser,
    error::ErrorKind,
};
use co_callers::{
    Compiler,
    FencedError,
    MakeError,
    Results,
};
use co_cli::{
    Cli,
    Company,
    Context,
    cmd::{
        daemon::{
            Daemon,
            managers::Managers,
        },
        settings::{
            Read,
            Setting,
        },
        toolchain::OwnToolchains,
        update::{
            CommandPath,
            CommandsArgs,
            Failed,
            FailedRoute,
            Found,
            Job,
            Noted,
            Only,
            Page,
            Serving,
            Source,
            Step,
            Tell,
            Told,
            Took,
            Tree,
            Update,
            UpdateArgs,
            Waits,
            faults::{
                Fault,
                Faults,
                Grown,
            },
            fetch::Sum,
            here::Built,
            live::{
                Live,
                Offer,
                Offered,
                Requests,
            },
            notes::MergeNotes,
            own::{
                Builds,
                Unbuilt,
                Wanted,
                Work,
            },
            proofs::Proofs,
            trial::{
                Passed,
                Reviews,
                Tries,
                station::Indexed,
            },
            turn::Turn,
            unpinned::Takes,
            version::{
                VersionArgs,
                Way,
            },
            waited::Waited,
        },
    },
    happened::{
        Happened,
        What,
        Words,
    },
    unwound::Unwound,
};
use co_command::{
    laid::{
        self,
        Laid,
    },
    shim::{
        Opening,
        OpeningKind,
        Shim,
    },
};
use co_core::{
    Acts,
    At,
    Build,
    Clock as _,
    Env,
    Home,
    IfThere as _,
    PrState,
    PullRequestRef,
    Refusal,
    ReleaseRef,
    Repo,
    RunError,
    Sha,
    ShortSha as _,
    StaffLimits,
    SystemClock,
    VersionTried,
    WATCHER,
    Whole as _,
    company::{
        MAIN,
        PROGRAM_REPOSITORY,
        REPOSITORY,
        remote,
    },
    daemon::{
        Route,
        Socket,
        Unanswered,
        ask,
    },
};
use co_fixtures::{
    Prepared,
    Program,
    daemon::Played,
    github::{
        FakeGitHub,
        Repo as _,
        ci_at,
        opened,
    },
    renamed::Renamed,
    settings::settings,
    staff::hired,
    store::GitStore,
    tasks::{
        AT,
        Stopped,
    },
};
use co_github::{
    ActionsRun,
    CheckStands,
    Commit,
    Conclusion,
    HeadCheck,
    JobAttempt,
    Landed,
    Outcome,
    PullRequest,
    RunEvent,
    RunStatus,
    WorkflowRun,
    crowd::Change,
};
use co_messages::{
    doubles::{
        OpenPrs,
        Planted,
        Unasked,
    },
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        record::Sent,
        room::Room,
    },
    send::{
        Secrets,
        Sending,
    },
};
use co_review::merge::{
    Asks as _,
    MergeRequest,
};
use co_run::{
    Places,
    Runs,
};
use co_store::{
    order::Subtask,
    origin::NAMED,
    store::Store,
};
use co_sys::FileLock;
use co_watch::{
    duty::Records,
    fencetests,
    train::{
        End,
        LastCall,
    },
};
use co_web::Served;
use jiff::{
    SignedDuration,
    Timestamp,
};
use nix::{
    libc::O_NONBLOCK,
    sys::stat::Mode,
    unistd::mkfifo,
};
use rustix::process::getuid;
use serde::{
    Deserialize,
    Serialize,
};
use sha2::{
    Digest,
    Sha256,
};
use tempfile::TempDir;

#[cfg(target_os = "macos")]
mod sandbox;

/// A stand-in for cargo: it writes a binary into cargo's target folder, under a configured target triple as cargo does,
/// names it in a compiler-artifact line as cargo writes one, after a line that is not JSON, one that is no object and a
/// library's artifact and before another binary's, counts its builds, takes SLOW seconds when set, and with MOVE set
/// commits a change to build/rust during its first build; with EDIT set it leaves other text in build/company.toml
/// before it reads its settings; its `install` writes the binary into cargo's install root, and as cargo does for two
/// commits of one repository, installs again what its target folder already holds. The binary prints the tree it was
/// built from, lists `msg`, `msg send` and `msg wait` as its commands, and like clap refuses an unknown flag; its
/// --help fails when BROKEN is set, the --help of the words LACKS names fails, and the words LATE names take three seconds. Its `settings` lists `acts/acts.toml`,
/// `limits.toml` and `roles.toml`, refuses with UNREAD's words when set, and is not among its commands when OLD is set. Its `settings
/// acts` and `settings web` refuse a folder whose list holds the word `unread`, and are not among its commands when
/// UNCHECKED is set.
const CARGO: &str = r#"#!/bin/sh
echo build >> "$BUILDS"
echo "$PWD $*" > "$SETTINGS.argv"
[ -z "$SLOW" ] || sleep "$SLOW"
out="${CARGO_TARGET_DIR:-target}/${CARGO_BUILD_TARGET:+$CARGO_BUILD_TARGET/}release"
[ "$1" != install ] || out=$CARGO_INSTALL_ROOT/bin
mkdir -p "$out"
printf '#!/bin/sh\n[ "$*" != "$LACKS --help" ] || exit 2\n[ -z "$LATE" ] || [ "$*" != "$LATE" ] || sleep 3\ncase "$1" in --help) [ -z "$BROKEN" ] || exit 1 ;; commands) printf "msg\\nmsg send\\nmsg wait\\n"; [ -n "$OLD" ] || echo settings; [ -n "$OLD$UNCHECKED" ] || printf "settings acts\\nsettings lay\\nsettings web\\n"; exit ;; settings) [ "$2" != lay ] || { [ "$3" = --help ] || echo "$0 $*" >> "$LAID"; exit; }; [ "$2" != acts ] || { ! grep -qs unread "$3/acts.toml"; exit; }; [ "$2" != web ] || { ! grep -qs unread "$3/page.json"; exit; }; [ -z "$2" ] || exit 0; [ -z "$UNREAD" ] || { echo "$UNREAD" >&2; exit 1; }; printf "acts/acts.toml\\nlimits.toml\\nroles.toml\\n"; exit ;; -*) exit 2 ;; esac\necho "built %s"\n' \
  "$CO_TREE" > "$out/co"
[ -z "$EDIT" ] || echo edited > ../company.toml
cp "$CO_SETTINGS" "$SETTINGS"
echo "$CO_BUILD" > "$SETTINGS.build"
if [ "$1" = install ]; then
  [ ! -f "$CARGO_TARGET_DIR/compiled" ] || cp "$CARGO_TARGET_DIR/compiled" "$out/co"
  cp "$out/co" "$CARGO_TARGET_DIR/compiled"
fi
chmod +x "$out/co"
echo "a build script's line"
echo "[1]"
profile='"profile":{"opt_level":"3","debuginfo":0,"debug_assertions":false,"overflow_checks":false,"test":false}'
printf '{"reason":"compiler-artifact","package_id":"path+file:///r/co-core#0.1.0","manifest_path":"/r/co-core/Cargo.toml","target":{"kind":["lib"],"crate_types":["lib"],"name":"co_core","src_path":"/r/co-core/src/lib.rs","edition":"2024","doc":true,"doctest":true,"test":true},%s,"features":[],"filenames":["/r/libco_core.rlib"],"executable":null,"fresh":false}\n' \
  "$profile"
printf '{"reason":"compiler-artifact","package_id":"path+file:///r/co-cli#0.1.0","manifest_path":"/r/co-cli/Cargo.toml","target":{"kind":["bin"],"crate_types":["bin"],"name":"co","src_path":"/r/co-cli/src/main.rs","edition":"2024","doc":true,"doctest":false,"test":true},%s,"features":[],"filenames":["%s"],"executable":"%s","fresh":false}\n' \
  "$profile" "$out/co" "$out/co"
printf '{"reason":"compiler-artifact","package_id":"path+file:///r/co-gen#0.1.0","manifest_path":"/r/co-gen/Cargo.toml","target":{"kind":["bin"],"crate_types":["bin"],"name":"co-gen","src_path":"/r/co-gen/src/main.rs","edition":"2024","doc":true,"doctest":false,"test":true},%s,"features":[],"filenames":["%s"],"executable":"%s","fresh":false}\n' \
  "$profile" "$out/co-gen" "$out/co-gen"
if [ -n "$MOVE" ] && [ "$(wc -l < "$BUILDS")" -eq 1 ]; then
  echo moved > lib.rs && git -c user.name=t -c user.email=t@t -c commit.gpgsign=false commit -qam moved &&
    git update-ref refs/remotes/origin/main HEAD
fi
[ -z "$FAIL" ]
"#;

/// The jobs of this company that launchd may have, in the order they restart.
const EVERY_JOB: [Job; 4] = [Job::Webhook, Job::Page, Job::Slack, Job::Daemon];

/// Those that read the limits at their start.
const BY_LIMITS: [Job; 3] = [Job::Webhook, Job::Page, Job::Daemon];

/// A stand-in for launchctl: it logs each call; every job but the one ABSENT names is loaded when LOADED is set, the job
/// STALE names prints a stale code requirement and its plist path, the kickstart of the job KICK_FAILS names fails, and so
/// does every bootstrap when BOOTSTRAP_FAILS is set. The job KICK_LATE names runs the process in `$LAUNCHES.pid`; its
/// kickstart puts PID_NOW there, turns the link CURRENT to SERVES where that is set, and does not end. The second question after
/// that has the process become the program CURRENT_BIN, by the file TURNS where that is set, and waits for it.
const LAUNCHCTL: &str = r#"#!/bin/sh
echo "$*" >> "$LAUNCHES"
case "$1" in
print) [ -n "$LOADED" ] || exit 1
  case "$2" in */"$ABSENT") exit 1 ;; */"$STALE")
    printf '%s\n' "gui/0/$STALE = {" "	path = /agents/$STALE.plist" "	properties = keepalive | runatload | inferred program | needs LWCR update | managed LWCR | has LWCR" "}" ;; */"$KICK_LATE")
    [ ! -s "$LAUNCHES.pid" ] || echo "	pid = $(cat "$LAUNCHES.pid")"
    if [ -n "$TURNS" ] && [ "$(cat "$LAUNCHES.pid")" = "$PID_NOW" ]; then
      if mkdir "$TURNS.seen" 2>/dev/null; then exit; fi
      touch "$TURNS"
      until ps -p "$PID_NOW" -o command= | grep -q "^$CURRENT_BIN"; do sleep 0.05; done
    fi ;;
  esac ;;
bootstrap) [ -z "$BOOTSTRAP_FAILS" ] ;;
kickstart) case "$3" in */"$KICK_FAILS") exit 1 ;; */"$KICK_LATE")
    printf %s "$PID_NOW" > "$LAUNCHES.pid"
    [ -z "$SERVES" ] || ln -sfn "$SERVES" "$CURRENT"
    exec sleep 60 ;;
  esac ;;
esac
"#;

/// The system's curl, asked for the address in RELEASES in GitHub's place, where no certificate stands.
const CURL: &str = r#"#!/bin/sh
sed -E -e "s#https://(api\.)?github.com/#http://$RELEASES/#" -e 's|"=https"|"=http"|' | /usr/bin/curl "$@"
"#;

/// A stand-in for git: the system's, and once it has named the commit's settings, the pull to the commit PULLED.
const PULLING: &str = r#"#!/bin/sh
export PATH="${PATH#*:}"
git "$@" || exit
case "$*" in rev-parse*build/company.toml)
  git reset -q --hard "$PULLED" ;;
esac
"#;

/// A stand-in for git: the system's, for which each repository of GitHub's is a folder of PAGES.
const PAGES: &str = r#"#!/bin/sh
export PATH="${PATH#*:}"
for arg; do
  shift
  case "$arg" in https://github.com/*) arg="$PAGES/${arg#https://github.com/}" ;; esac
  set -- "$@" "$arg"
done
exec git "$@"
"#;

/// The program of a release: like the one [`CARGO`] writes, it answers what an update asks of it.
const RELEASED: &str = r#"#!/bin/sh
if [ "$*" = "settings lay ." ]; then
  ! grep -qs '^# lays' build/version.toml || { echo new > build/laid.txt; echo build/laid.txt; }
  exit
fi
case "$1" in --help) ;; commands) printf "msg\nmsg send\nsettings\n" ;; settings) printf "limits.toml\n" ;; msg) ;; *) echo "built by GitHub" ;; esac
"#;

/// A program like [`RELEASED`], of another version.
const WRONG: &str = r#"#!/bin/sh
[ "$*" != "settings lay ." ] || exit 0
case "$1" in --help) ;; commands) printf "msg\nmsg send\nsettings\n" ;; settings) printf "limits.toml\n" ;; msg) ;; *) echo "built of another version" ;; esac
"#;

/// The workflow file that builds the program of each release.
const RELEASES: &str = ".github/workflows/release.yml";

/// What the names of the files beside a binary end with.
const ITS: [&str; 3] = [".toml", ".acts", ".web"];

/// A free-space floor no disk meets.
const NO_DISK: u64 = u64::MAX;

/// The managers as an update tells them: each failure, with the launchctl calls made before it; refusing every
/// telling when `deaf`, as a stopped daemon does.
struct Heard {
    launches: PathBuf,
    deaf: bool,
    failures: Mutex<Vec<(Failed, Vec<String>)>>,
    /// What the daemon answers that is to take new settings; without one it knows no such ask.
    took: Option<Took>,
    /// The daemon that serves once the jobs restarted.
    serving: Option<Serving>,
    /// Why it lets no draft be opened.
    full: Option<Full>,
    /// What comes to main as it is asked whether a draft may be opened.
    lands: Option<Lands>,
}

/// A commit that comes to the main of the company's repository while a call goes on.
#[derive(Clone)]
struct Lands {
    origin: PathBuf,
    commit: String,
}

impl Lands {
    fn now(&self) {
        self.origin
            .run(&["update-ref", "refs/heads/main", &self.commit]);
    }
}

/// Why no draft is opened, from the first ask that finds no place.
struct Full {
    why: String,
    /// How many asks find a place before.
    places: AtomicUsize,
}

impl Full {
    fn answers(&self) -> Option<String> {
        let takes = |left: usize| left.checked_sub(1);
        self.places
            .try_update(Ordering::Relaxed, Ordering::Relaxed, takes)
            .is_err()
            .then(|| self.why.clone())
    }
}

impl Tell for Heard {
    fn no_draft(&self, _: &Repo) -> Result<Option<String>, Refusal> {
        if let Some(lands) = &self.lands {
            lands.now();
        }
        match self.deaf {
            true => Err(Refusal::new("co daemon not answering")),
            false => Ok(self.full.as_ref().and_then(Full::answers)),
        }
    }

    fn serving(&self) -> Result<Option<Serving>, Refusal> {
        Ok(self.serving.clone())
    }

    fn take(&self) -> Result<Took, Refusal> {
        self.took
            .clone()
            .ok_or_else(|| Refusal::new("no route settings.take"))
    }

    fn tell(&self, failed: &Failed) -> Result<Told, Refusal> {
        let launched = fs::read_to_string(&self.launches)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect();
        self.failures
            .lock()
            .whole()
            .push((failed.clone(), launched));
        if self.deaf {
            return Err(Refusal::new("co daemon not answering"));
        }
        Ok(Told::Now)
    }
}

/// An update's output that hands on each piece as it is written.
struct Handed(Sender<String>);

impl Write for Handed {
    fn write(&mut self, piece: &[u8]) -> io::Result<usize> {
        self.0
            .send(String::from_utf8_lossy(piece).into_owned())
            .map_err(io::Error::other)?;
        Ok(piece.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// One update: its answer, what it wrote, and what the managers heard.
struct Ran {
    result: Result<(), Failed>,
    out: String,
    err: String,
    heard: Vec<(Failed, Vec<String>)>,
}

impl Ran {
    /// The step that stopped it; none when it went through.
    fn stopped(&self) -> Option<Step> {
        self.result.as_ref().err().map(|failed| failed.step)
    }

    /// What the managers were told.
    fn told(&self) -> Vec<Failed> {
        self.heard
            .iter()
            .map(|(failed, _)| failed.clone())
            .collect()
    }
}

/// One test here updates at a time on Linux. An update runs the binary it has just copied, and Linux runs no file a
/// child that another test forked meanwhile still holds open for writing.
static UPDATES: Mutex<()> = Mutex::new(());

/// A main checkout with a committed build/rust and an empty bin, cargo and launchctl stood in for.
struct Checkout {
    _alone: Option<MutexGuard<'static, ()>>,
    _folder: TempDir,
    root: PathBuf,
    bin: PathBuf,
    builds: PathBuf,
    launches: PathBuf,
    env: Env,
    /// Where the compiler lies that an update starts; none has it start the one on PATH.
    toolchains: Option<OwnToolchains>,
    /// Which program an update installs once the checkout pins none.
    takes: Takes,
    /// How long an update waits for the answers of a new program.
    waits: Waits,
    /// What the page's server says; none has it serve what it is asked for.
    says: Mutex<Option<Served>>,
    /// Whether the update ends where it asks the page's server.
    ends: AtomicBool,
    /// The files each job reads at its start, by its name, each by its path in the checkout; `build/limits.toml` for
    /// one not named.
    reads: Mutex<BTreeMap<String, Vec<PathBuf>>>,
}

/// The page's server says what the test has it say, and else the commit it is asked for.
impl Page for Checkout {
    fn serves(&self, commit: &Sha, _: Duration) -> Result<Served, Refusal> {
        assert!(!self.ends.load(Ordering::SeqCst), "the update ends here");
        let says = self.says.lock().whole().clone();
        Ok(says.unwrap_or_else(|| Served::Commit(commit.clone())))
    }
}

impl Checkout {
    fn open() -> Checkout {
        static MAIN: Prepared = Prepared::new("main-checkout", |root| {
            root.init("main");
            fs::write(
                root.join(".gitignore"),
                "/build/rust/target\n/bin/co-*\n/bin/.co-*\n",
            )?;
            fs::create_dir_all(root.join("build").join("rust"))?;
            fs::write(root.join("build").join("rust").join("lib.rs"), "one")?;
            fs::write(root.join("build").join("company.toml"), "one")?;
            root.commit_paths(&["."], "one");
            root.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
            Ok(())
        });
        let alone = cfg!(target_os = "linux").then(|| UPDATES.lock().whole());
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path().join("main");
        MAIN.copy(&root).expect("the main checkout");
        let bin = root.join("bin");
        fs::create_dir(&bin).expect("bin");
        let tools = folder.path().join("tools");
        fs::create_dir(&tools).expect("tools");
        for (name, script) in [("cargo", CARGO), ("launchctl", LAUNCHCTL), ("curl", CURL)]
        {
            let tool = tools.join(name);
            tool.script(script).expect("the tool");
        }
        let builds = folder.path().join("builds");
        let launches = folder.path().join("launches");
        let mut env = Env::current().real();
        env.0.remove(&OsString::from("CO_STORE"));
        let mut path = tools.into_os_string();
        path.push(":");
        path.push(
            env.0
                .get(&OsString::from("PATH"))
                .cloned()
                .unwrap_or_default(),
        );
        for (name, value) in [
            ("PATH", path),
            ("BUILDS", builds.clone().into_os_string()),
            ("LAUNCHES", launches.clone().into_os_string()),
            ("SETTINGS", folder.path().join("settings").into_os_string()),
            ("LAID", folder.path().join("laid").into_os_string()),
        ] {
            env.0.insert(OsString::from(name), value);
        }
        let checkout = Checkout {
            _alone: alone,
            _folder: folder,
            root,
            bin,
            builds,
            launches,
            env,
            toolchains: None,
            takes: Takes::default(),
            waits: Waits::default(),
            says: Mutex::new(None),
            ends: AtomicBool::new(false),
            reads: Mutex::new(BTreeMap::new()),
        };
        // Every job runs, as on a machine the company works on.
        checkout.started(EVERY_JOB);
        checkout
    }

    /// Has `job` read `files` of the checkout from its next start on.
    fn reading(&self, job: Job, files: &[&str]) {
        let files = files.iter().map(PathBuf::from).collect();
        self.reads.lock().whole().insert(job.to_string(), files);
    }

    /// Writes the notes of `jobs` in `bin`, as each writes them at its start: what it found where it read. Those of a job that
    /// can't are written as an update writes them.
    fn started(&self, jobs: impl IntoIterator<Item = Job>) {
        let reads = self.reads.lock().whole().clone();
        for job in jobs {
            if job.opened().is_some() {
                job.note_ahead(&self.root).expect("the notes");
                continue;
            }
            let mut noted = Noted::new(self.bin.join(job.notes()));
            noted.write().expect("the notes");
            let limits = [PathBuf::from("build/limits.toml")];
            for file in reads
                .get(&job.to_string())
                .map_or(&limits[..], Vec::as_slice)
            {
                let path = self.root.join(file);
                let found = Found::Missing.of(fs::read(&path).ok());
                noted.note(Source::Disk, &path, found).expect("the notes");
            }
        }
    }

    /// The names of every job's notes in `bin`.
    fn notes() -> impl Iterator<Item = String> {
        EVERY_JOB.into_iter().map(|job| job.notes().to_owned())
    }

    /// The jobs that launchd started anew in `launches`, each as often as it did.
    fn restarted(launches: &[String]) -> Vec<Job> {
        let uid = getuid().as_raw();
        let loads = |job: Job| {
            [
                job.kickstart(),
                format!("bootstrap gui/{uid} /agents/{job}.plist"),
            ]
        };
        launches
            .iter()
            .filter_map(|line| {
                EVERY_JOB.into_iter().find(|job| loads(*job).contains(line))
            })
            .collect()
    }

    fn git(&self, args: &[&str]) -> String {
        self.root.run(args)
    }

    /// Commits `text` as build/rust's one file: the tree it makes.
    fn commit(&self, text: &str) -> Tree {
        fs::write(self.root.join("build").join("rust").join("lib.rs"), text)
            .expect("the file");
        self.root.commit_paths(&["build"], text);
        self.merged();
        self.tree()
    }

    /// Commits `text` as the settings, build/rust unchanged: the name of the binary built with them.
    fn settle(&self, text: &str) -> Tree {
        self.set(text);
        self.tree()
    }

    /// Commits `text` as the settings.
    fn set(&self, text: &str) {
        fs::write(self.root.join("build").join("company.toml"), text)
            .expect("the settings");
        self.git(&["commit", "-qam", text]);
        self.merged();
    }

    /// Commits `text` as the limits, which the services read at their start and no build does.
    fn limit(&self, text: &str) {
        fs::write(self.root.join("build").join("limits.toml"), text).expect("the limits");
        self.root.commit_paths(&["build"], text);
        self.merged();
    }

    /// Makes origin's main, as this checkout last saw it, hold HEAD.
    fn merged(&self) {
        self.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    }

    /// The name of the binary of HEAD.
    fn tree(&self) -> Tree {
        let sources =
            self.git(&["rev-parse", "HEAD:build/rust", "HEAD:build/company.toml"]) + "\n";
        hex::encode(Sha256::digest(sources))
            .parse()
            .expect("a name")
    }

    /// Commits `line` as the `co-cli` of build/co's manifest.
    fn depend(&self, line: &str) {
        self.manifest(&format!("[dependencies]\nco-cli = {line}\n"));
    }

    /// Commits `text` as build/co's manifest.
    fn manifest(&self, text: &str) {
        let folder = self.root.join("build").join("co");
        fs::create_dir_all(&folder).expect("build/co");
        fs::write(folder.join("Cargo.toml"), text).expect("the manifest");
        self.git(&["add", "-A", "build"]);
        self.git(&["commit", "-qm", "the pin", "--allow-empty"]);
        self.merged();
    }

    /// Pins `rev` of the company's `program`.
    fn pin(&self, rev: &str) {
        self.depend(&format!(
            r#"{{ git = "https://github.com/{PROGRAM_REPOSITORY}", rev = "{rev}" }}"#
        ));
    }

    /// Pins HEAD of the company's `program` with `release` under `[package.metadata.co]`, and answers it.
    fn release(&self, release: &str) -> String {
        let rev = self.root.head();
        self.release_at(&rev, release);
        rev
    }

    /// Pins `rev` with `release`, built of it.
    fn release_at(&self, rev: &str, release: &str) {
        self.release_built(rev, rev, release);
    }

    /// Pins `rev` with `release`, built of the commit `built`.
    fn release_built(&self, rev: &str, built: &str, release: &str) {
        self.release_lines(
            rev,
            &format!("[package.metadata.co]\ncommit = \"{built}\"\n{release}\n"),
        );
    }

    /// Pins `rev` with the `lines` of its release.
    fn release_lines(&self, rev: &str, lines: &str) {
        self.manifest(&format!(
            "{lines}[dependencies]\n\
             co-cli = {{ git = \"https://github.com/{PROGRAM_REPOSITORY}\", rev = \"{rev}\" }}\n"
        ));
    }

    /// An update to the pinned `rev`, whose release `server` holds with the record of each program that `co`'s own
    /// workflow built of it, on a disk with under `min_free` bytes free.
    fn fetch(&self, rev: &str, server: &Releases, min_free: u64) -> Ran {
        let records =
            [RELEASED, WRONG].map(|program| (program, (own(rev), RELEASES.to_owned())));
        self.fetch_with(rev, server, min_free, records)
    }

    /// An update to the pinned `rev`, whose release `server` holds, with these signed `records` of what built a program.
    fn fetch_with<'a>(
        &self,
        rev: &str,
        server: &Releases,
        min_free: u64,
        records: impl IntoIterator<Item = (&'a str, (Commit, String))>,
    ) -> Ran {
        let mut github = self.github(rev, vec![checked(rev)]);
        let records = records.into_iter();
        github.built_of = records.map(|(program, of)| (program.into(), of)).collect();
        self.update_at(server, min_free, &github)
    }

    /// An update with GitHub's releases at `server`, where `github` reads the signed records.
    fn update_at(&self, server: &Releases, min_free: u64, github: &FakeGitHub) -> Ran {
        let mut env = self.env.clone();
        env.0
            .insert(OsString::from("RELEASES"), OsString::from(&server.address));
        let heard = Heard {
            launches: self.launches.clone(),
            deaf: false,
            failures: Mutex::new(Vec::new()),
            took: None,
            serving: None,
            full: None,
            lands: None,
        };
        self.update_by(&env, &heard, min_free, github)
    }

    /// The name of the binary of `rev` with HEAD's settings.
    fn pinned(&self, rev: &str) -> Tree {
        self.named(rev)
    }

    /// The name of the binary whose checksum is `program`'s, fetched for `rev` with HEAD's settings.
    fn fetched(&self, rev: &str, program: &str) -> Tree {
        self.named(&format!("{rev}\n{}", hex::encode(Sha256::digest(program))))
    }

    fn named(&self, rev: &str) -> Tree {
        let sources = format!(
            "{rev}\n{}\n",
            self.git(&["rev-parse", "HEAD:build/company.toml"])
        );
        hex::encode(Sha256::digest(sources))
            .parse()
            .expect("a name")
    }

    /// An update that reads a pinned commit's checks from `github`.
    fn update_from(&self, github: &FakeGitHub) -> Ran {
        let heard = Heard {
            launches: self.launches.clone(),
            deaf: false,
            failures: Mutex::new(Vec::new()),
            took: None,
            serving: None,
            full: None,
            lands: None,
        };
        self.update_by(&self.env, &heard, 0, github)
    }

    /// GitHub, whose `program` repository has this checkout's history and the checks `runs` of `rev`.
    fn github(&self, rev: &str, runs: Vec<ActionsRun>) -> FakeGitHub {
        let mut github = FakeGitHub::cloned(&self.root);
        for run in &runs {
            github
                .attempts
                .insert((PROGRAM_REPOSITORY.to_owned(), run.id), run.jobs());
        }
        github
            .head_runs_at
            .insert((PROGRAM_REPOSITORY.to_owned(), rev.to_owned()), runs);
        github
    }

    /// Where the last build ran, and its arguments.
    fn built_with(&self) -> String {
        fs::read_to_string(self._folder.path().join("settings.argv")).expect("a build")
    }

    /// The settings the last build was given.
    fn settings(&self) -> String {
        fs::read_to_string(self._folder.path().join("settings")).expect("a build")
    }

    /// Each call that had a program lay git's hooks: the program and its arguments.
    fn laid(&self) -> Vec<String> {
        let laid =
            fs::read_to_string(self._folder.path().join("laid")).unwrap_or_default();
        laid.lines().map(str::to_owned).collect()
    }

    /// The folder of tables the last build was given.
    fn tables(&self) -> PathBuf {
        let named = fs::read_to_string(self._folder.path().join("settings.build"))
            .expect("a build");
        PathBuf::from(named.trim_end())
    }

    /// Lays a compiler in a folder of its own, and settings of cargo's above the checkout. The file it gives gets a line from
    /// each cargo and rustc of rustup's that starts, though they stand first on PATH, and from a cargo that finds the
    /// settings.
    fn own_compiler(&mut self) -> PathBuf {
        let folder = self._folder.path().canonicalize().expect("a folder");
        let marks = folder.join("marks");
        let toolchains = folder.join("co-update").join("toolchains");
        let bin = toolchains.join(Compiler::SERVES.version()).join("bin");
        let home = folder.join("home");
        let rustups = home.join(".cargo").join("bin");
        let settings = folder.join(".cargo");
        for made in [&bin, &rustups, &settings] {
            fs::create_dir_all(made).expect("a folder");
        }
        fs::write(
            settings.join("config.toml"),
            "[build]\nrustc-wrapper = \"w\"\n",
        )
        .expect("cargo's settings");
        let stand_in = folder.join("cargo-stand-in");
        fs::rename(folder.join("tools").join("cargo"), &stand_in).expect("cargo moves");
        let marks_at = marks.display();
        let cargo = format!(
            "#!/bin/sh\nat=$PWD\nwhile [ \"$at\" != / ]; do\n  [ ! -f \"$at/.cargo/config.toml\" ] || echo \"settings $*\" >> '{marks_at}'\n  at=$(dirname \"$at\")\ndone\nrustc\nexec '{}' \"$@\"\n",
            stand_in.display()
        );
        bin.join("cargo").script(&cargo).expect("its cargo");
        bin.join("rustc").script("#!/bin/sh\n").expect("its rustc");
        for name in ["cargo", "rustc"] {
            let marking = format!("#!/bin/sh\necho \"{name} $*\" >> '{marks_at}'\n");
            rustups.join(name).script(&marking).expect("rustup's");
        }
        let env = &mut self.env.0;
        let path = env.remove(OsStr::new("PATH")).unwrap_or_default();
        let path = env::join_paths([rustups].into_iter().chain(env::split_paths(&path)));
        env.insert("PATH".into(), path.expect("a PATH"));
        env.insert("HOME".into(), home.into());
        self.toolchains = Some(OwnToolchains {
            folder: toolchains,
            compiler: Compiler::SERVES,
            archives: &[],
        });
        marks
    }

    /// Runs an update with `vars` set over the checkout's environment.
    fn update(&self, vars: &[(&str, &str)]) -> Ran {
        self.update_told(vars, false, 0)
    }

    /// An update beside a daemon that answers `took` when it is to take new settings.
    fn update_taking(&self, took: Option<Took>) -> Ran {
        let mut env = self.env.clone();
        env.0.insert(OsString::from("LOADED"), OsString::from("1"));
        let heard = Heard {
            launches: self.launches.clone(),
            deaf: false,
            failures: Mutex::default(),
            took,
            serving: None,
            full: None,
            lands: None,
        };
        self.update_by(&env, &heard, 0, &FakeGitHub::new())
    }

    /// An update with `vars` set, told by managers that refuse every telling when `deaf`, refused under `min_free`
    /// bytes free on the disk.
    fn update_told(&self, vars: &[(&str, &str)], deaf: bool, min_free: u64) -> Ran {
        let mut env = self.env.clone();
        for (name, value) in vars {
            env.0.insert(OsString::from(name), OsString::from(value));
        }
        let heard = Heard {
            launches: self.launches.clone(),
            deaf,
            failures: Mutex::new(Vec::new()),
            took: None,
            serving: None,
            full: None,
            lands: None,
        };
        self.update_by(&env, &heard, min_free, &FakeGitHub::new())
    }

    /// An update that finds the daemon `serving` once the jobs restarted; launchd has no job of ours.
    fn update_beside(&self, serving: Serving) -> Ran {
        let heard = Heard {
            launches: self.launches.clone(),
            deaf: false,
            failures: Mutex::default(),
            took: None,
            serving: Some(serving),
            full: None,
            lands: None,
        };
        self.update_by(&self.env, &heard, 0, &FakeGitHub::new())
    }

    /// An update in `env` that reads a pinned commit's checks from `github`.
    fn update_by(
        &self,
        env: &Env,
        heard: &Heard,
        min_free: u64,
        github: &FakeGitHub,
    ) -> Ran {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let update = Update {
            checkout: self.root.clone(),
            builds: self._folder.path().join("co-update"),
            toolchains: self.toolchains.clone(),
            github,
            env,
            tell: heard,
            page: self,
            min_free,
            takes: self.takes.clone(),
            waits: self.waits,
        };
        let launched = self.launches().len();
        let serves = || fs::read_link(self.bin.join("co-current")).ok();
        let before = serves();
        let result = update.run(&mut out, &mut err);
        // The update itself writes the notes of a job whose sandbox keeps it from that.
        let restarted = Checkout::restarted(&self.launches()[launched..]);
        self.started(restarted.into_iter().filter(|job| job.opened().is_none()));
        // What launchd did not have then runs by the new program from its next start on.
        if serves() != before && !env.0.contains_key(OsStr::new("LOADED")) {
            self.started(EVERY_JOB.into_iter().filter(|job| job.opened().is_some()));
        }
        Ran {
            result,
            out: String::from_utf8(out).expect("its output"),
            err: String::from_utf8(err).expect("its errors"),
            heard: heard.failures.lock().whole().drain(..).collect(),
        }
    }

    /// The binary `co-current` names.
    fn current(&self) -> String {
        fs::read_link(self.bin.join("co-current"))
            .expect("the link")
            .display()
            .to_string()
    }

    /// What `co-current` prints when run.
    fn serves(&self) -> String {
        let out = Command::new(self.bin.join("co-current"))
            .output()
            .expect("it runs");
        String::from_utf8(out.stdout)
            .expect("its output")
            .trim()
            .to_owned()
    }

    fn names(&self, prefix: &str) -> BTreeSet<String> {
        fs::read_dir(&self.bin)
            .expect("bin")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .filter(|name| name.starts_with(prefix))
            .collect()
    }

    /// The binaries in bin.
    fn binaries(&self) -> BTreeSet<String> {
        let mut binaries = self.names("co-");
        binaries.retain(|name| {
            name != "co-current" && ITS.iter().all(|its| !name.ends_with(its))
        });
        binaries
    }

    /// The settings files in bin, each with its text.
    fn beside(&self) -> BTreeMap<String, String> {
        let files = self
            .names("co-")
            .into_iter()
            .filter(|name| name.ends_with(".toml"));
        files
            .map(|name| {
                let text =
                    fs::read_to_string(self.bin.join(&name)).expect("the settings");
                (name, text)
            })
            .collect()
    }

    /// Commits `files` as all of `build/acts`, each with its permissions.
    fn act(&self, files: &[(&str, &str, u32)]) {
        let acts = self.root.join("build").join("acts");
        fs::remove_dir_all(&acts)
            .if_there()
            .expect("the old ones go");
        fs::create_dir(&acts).expect("the folder");
        for (name, text, mode) in files {
            fs::write(acts.join(name), text).expect("the file");
            fs::set_permissions(acts.join(name), Permissions::from_mode(*mode))
                .expect("its permissions");
        }
        self.root.commit_paths(&["build"], "the acts");
        self.merged();
    }

    /// What stands beside `tree`'s binary for the acts, each file with its text and permissions.
    fn acts(&self, tree: &Tree) -> BTreeMap<String, (String, u32)> {
        let folder = Acts::beside(&self.bin.join(format!("co-{tree}")));
        let entries = fs::read_dir(folder).if_there().expect("the folder reads");
        entries
            .into_iter()
            .flatten()
            .map(|entry| {
                let entry = entry.expect("an entry");
                let text = fs::read_to_string(entry.path()).expect("the file");
                let mode = entry
                    .metadata()
                    .expect("its permissions")
                    .permissions()
                    .mode()
                    & 0o777;
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    (text, mode),
                )
            })
            .collect()
    }

    /// The restart markers in bin.
    fn markers(&self) -> BTreeSet<String> {
        self.names(".co-restart-")
    }

    fn builds(&self) -> usize {
        fs::read_to_string(&self.builds).map_or(0, |builds| builds.lines().count())
    }

    /// Each call launchctl was asked, in order.
    fn launches(&self) -> Vec<String> {
        fs::read_to_string(&self.launches)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// Each kickstart launchctl ran.
    fn kicks(&self) -> Vec<String> {
        self.launches()
            .into_iter()
            .filter(|line| line.starts_with("kickstart"))
            .collect()
    }
}

/// A server that gives its answers in their order, one a connection, and then hears nobody any more.
struct Releases {
    address: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Releases {
    fn open(answers: Vec<String>) -> Releases {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let address = listener.local_addr().expect("its address").to_string();
        let asked = Arc::new(Mutex::default());
        let log: Arc<Mutex<Vec<String>>> = Arc::clone(&asked);
        thread::spawn(move || {
            for answer in answers {
                let (mut stream, _) = listener.accept().expect("curl connects");
                let mut head =
                    BufReader::new(stream.try_clone().expect("the stream")).lines();
                let request = head.next().expect("a request").expect("its line");
                while head
                    .next()
                    .is_some_and(|line| !line.expect("a header").is_empty())
                {
                }
                log.lock().expect("the log").push(request);
                stream
                    .write_all(answer.as_bytes())
                    .expect("the answer is sent");
            }
        });
        Releases { address, asked }
    }

    /// The answer that holds `program`.
    fn holds(program: &str) -> String {
        let length = program.len();
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{program}"
        )
    }

    /// The first line of each request until now.
    fn asked(&self) -> Vec<String> {
        self.asked.lock().expect("the log").clone()
    }
}

/// The lines of a pin for version 0.2.0 with the checksum of `program` for each platform a test runs on.
fn release_of(program: &str) -> String {
    let sum = hex::encode(Sha256::digest(program));
    format!(
        "version = \"0.2.0\"\nsha256.aarch64-apple-darwin = \"{sum}\"\n\
         sha256.x86_64-unknown-linux-gnu = \"{sum}\"\nsha256.aarch64-unknown-linux-gnu = \"{sum}\""
    )
}

/// A process of the test, killed when this drops.
struct Ended(Child);

impl Drop for Ended {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

/// A launchd label's kickstart, as launchctl is asked it.
trait Kickstart {
    fn kickstart(self) -> String;
}

impl Kickstart for Job {
    fn kickstart(self) -> String {
        format!("kickstart -k gui/{}/{self}", getuid().as_raw())
    }
}

/// A tree's failure at a step.
trait Fails {
    fn failed(&self, step: Step) -> Failed;
}

impl Fails for Tree {
    fn failed(&self, step: Step) -> Failed {
        Failed {
            tree: Some(self.clone()),
            step,
        }
    }
}

/// The commit `rev` of `co`'s own repository.
fn own(rev: &str) -> Commit {
    Commit {
        repo: PROGRAM_REPOSITORY.parse().expect("a repository"),
        rev: sha(rev),
    }
}

/// The commit `text` names.
fn sha(text: &str) -> Sha {
    text.parse().expect("a sha")
}

/// A run of the checks of `rev` on its repository's main that ended in success.
fn checked(rev: &str) -> ActionsRun {
    ActionsRun {
        path: ".github/workflows/ci.yml".to_owned(),
        head_repo: PROGRAM_REPOSITORY.to_owned(),
        head_branch: "main".to_owned(),
        head_sha: sha(rev),
        status: RunStatus::Completed,
        conclusion: Some(Conclusion::Success),
        event: RunEvent::Other,
        id: 7,
        attempt: 1,
    }
}

/// A run of the checks.
trait Jobs {
    /// Its jobs, which end as it did: one of its tests, and its gate after it.
    fn jobs(&self) -> Vec<JobAttempt>;
}

impl Jobs for ActionsRun {
    fn jobs(&self) -> Vec<JobAttempt> {
        ["Its tests", "ci"]
            .map(|name| JobAttempt {
                id: 0,
                name: name.to_owned(),
                attempt: self.attempt,
                machine: true,
                status: RunStatus::Completed,
                conclusion: self.conclusion.clone(),
                started: None,
                ended: None,
            })
            .into()
    }
}

/// The way there and back: a revert of the pin serves the kept binary of build/rust, and the pin again its own, with
/// no build and no question to GitHub. Break: leave what cargo compiled and installed.
#[test]
fn builds_the_pinned_commit_and_goes_back_with_the_pin() {
    let checkout = Checkout::open();
    checkout.depend(r#"{ path = "../rust/crates/co-cli" }"#);
    let own = checkout.tree();
    assert_eq!(checkout.update(&[]).result, Ok(()));
    assert_eq!(checkout.serves(), format!("built {own}"));

    let rev = checkout.root.head();
    checkout.pin(&rev);
    let ran = checkout.update_from(&checkout.github(&rev, vec![checked(&rev)]));

    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    let pinned = checkout.pinned(&rev);
    assert_eq!(checkout.current(), format!("co-{pinned}"));
    assert_eq!(checkout.serves(), format!("built {pinned}"));
    let left = ["target", "out"].map(|name| {
        let builds = checkout._folder.path().join("co-update");
        builds.join(name).exists()
    });
    assert_eq!(left, [false; 2]);
    assert_eq!(checkout.settings(), "one");
    assert_eq!(checkout.tables(), checkout.root.join("build"));
    let (folder, argv) = checkout
        .built_with()
        .trim_end()
        .split_once(' ')
        .map(|(f, a)| (f.to_owned(), a.to_owned()))
        .expect("a call");
    assert_eq!(
        argv,
        format!(
            "install --git https://github.com/{PROGRAM_REPOSITORY} --rev {rev} --locked --force co-cli"
        )
    );
    assert!(Path::new(&folder).ends_with("main/build/co"), "{folder}");
    assert!(
        !checkout
            .root
            .join("build")
            .join("rust")
            .join("target")
            .join("co-update")
            .exists()
    );

    checkout.git(&["revert", "--no-edit", "HEAD"]);
    checkout.merged();
    let silent = FakeGitHub::new();
    assert_eq!(checkout.update_from(&silent).result, Ok(()));
    assert_eq!(checkout.serves(), format!("built {own}"));
    checkout.pin(&rev);
    assert_eq!(checkout.update_from(&silent).result, Ok(()));
    assert_eq!(checkout.serves(), format!("built {pinned}"));
    assert_eq!(checkout.builds(), 2);
}

/// The build of an update starts the real cargo, past the stand-in that sends a member's cargo to the queue. Break: build
/// with the caller's PATH as it is.
#[test]
fn an_update_builds_past_the_stand_in_of_cargo() {
    let checkout = Checkout::open();
    checkout.depend(r#"{ path = "../rust/crates/co-cli" }"#);
    let stand_ins = checkout._folder.path().join("stand-ins");
    fs::create_dir(&stand_ins).expect("a folder");
    stand_ins
        .join("cargo")
        .script("#!/bin/sh\n# co shim\nexit 2\n")
        .expect("a stand-in");
    let path = checkout
        .env
        .0
        .get(&OsString::from("PATH"))
        .cloned()
        .unwrap_or_default();
    let path = format!("{}:{}", stand_ins.display(), path.to_string_lossy());

    let ran = checkout.update(&[("PATH", &path)]);

    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    assert_eq!(checkout.builds(), 1);
}

/// The program that serves lays git's hooks at each update, one that builds nothing too, so a hook that went missing
/// comes back. Break: lay them only where the link turns, or with the program that ran the update.
#[test]
fn each_update_has_the_serving_program_lay_gits_hooks() {
    let checkout = Checkout::open();
    checkout.depend(r#"{ path = "../rust/crates/co-cli" }"#);
    assert_eq!(checkout.update(&[]).result, Ok(()));
    assert_eq!(checkout.update(&[]).result, Ok(()));

    assert_eq!(checkout.builds(), 1);
    let program = checkout.bin.join(checkout.current());
    let line = format!(
        "{} settings lay --hooks {}",
        program.display(),
        checkout.root.display()
    );
    assert_eq!(checkout.laid(), [line.clone(), line]);
}

/// A company set up by hand keeps its program as a plain file at `bin/co-current`: the first update puts its link
/// there. Break: refuse a `bin/co-current` that is no link.
#[test]
fn the_first_update_puts_its_link_over_a_program_copied_by_hand() {
    let checkout = Checkout::open();
    checkout.depend(r#"{ path = "../rust/crates/co-cli" }"#);
    fs::write(checkout.bin.join("co-current"), "copied by hand").expect("the program");
    let own = checkout.tree();

    assert_eq!(checkout.update(&[]).result, Ok(()));
    assert_eq!(checkout.serves(), format!("built {own}"));
    assert!(checkout.bin.join("co-current").is_symlink());
}

/// A release's page, as GitHub's REST interface gives it.
#[derive(Serialize)]
struct ReleasePage {
    tag_name: String,
    target_commitish: String,
    assets: Vec<PageFile>,
}

/// A file of a release there.
#[derive(Serialize)]
struct PageFile {
    name: String,
    digest: Option<String>,
}

impl ReleasePage {
    /// The answer that names `version`, with the SHA-256 of `program` for each of `platforms`.
    fn answer(version: &str, program: &str, platforms: &[&str]) -> String {
        let digest = format!("sha256:{}", hex::encode(Sha256::digest(program)));
        let file = |name: String, digest: Option<&String>| PageFile {
            name,
            digest: digest.cloned(),
        };
        let programs = platforms.iter().flat_map(|platform| {
            [
                file(format!("co-{platform}"), Some(&digest)),
                file(format!("co-{platform}.sha256"), None),
            ]
        });
        let page = ReleasePage {
            tag_name: version.to_owned(),
            target_commitish: "a".repeat(40),
            assets: programs.collect(),
        };
        Releases::holds(&serde_json::to_string(&page).expect("a page"))
    }

    /// The same for each platform a test runs on.
    fn of(version: &str, program: &str) -> String {
        let platforms = [
            "aarch64-apple-darwin",
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu",
        ];
        ReleasePage::answer(version, program, &platforms)
    }
}

impl Checkout {
    /// A company as `co init` makes it: its files name no co, and `program` stands as a plain file at `bin/co-current`.
    fn of_its_own(program: &str) -> Checkout {
        let checkout = Checkout::open();
        checkout.git(&["rm", "-rq", "build/rust"]);
        checkout.git(&["commit", "-qm", "a company of its own"]);
        checkout.merged();
        checkout
            .bin
            .join("co-current")
            .script(program)
            .expect("the program");
        checkout
    }

    /// An update that takes `takes`, with GitHub at `server`, where `github` reads the signed records.
    fn takes(&mut self, takes: Takes, server: &Releases, github: &FakeGitHub) -> Ran {
        self.takes = takes;
        self.update_at(server, NO_DISK, github)
    }

    /// The name of the binary that is `program`, whatever release it came from, with HEAD's settings.
    fn holds(&self, program: &str) -> Tree {
        self.named(&hex::encode(Sha256::digest(program)))
    }
}

/// The newest numbered version, for a program of version 0.1.0.
fn newest() -> Takes {
    Takes::Newest {
        than: Some("0.1.0".parse().expect("a version")),
    }
}

/// The signed records of [`RELEASED`] and [`WRONG`], built of the commit that a [`ReleasePage`] names.
fn recorded() -> FakeGitHub {
    let of = || (own(&"a".repeat(40)), RELEASES.to_owned());
    let mut github = FakeGitHub::new();
    github.built_of = [RELEASED, WRONG]
        .map(|program| (program.into(), of()))
        .into();
    github
}

/// Breaks: ask for the newest where a version is named, or for a pin; write over the program that `co init` laid; name
/// no way back; or say that it takes the version that serves.
#[test]
fn a_company_without_a_pin_takes_the_newest_version_and_goes_back() {
    let mut checkout = Checkout::of_its_own(WRONG);
    let github = recorded();
    let server = Releases::open(vec![
        ReleasePage::of("0.2.0", RELEASED),
        Releases::holds(RELEASED),
    ]);
    let ran = checkout.takes(newest(), &server, &github);
    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    assert_eq!(checkout.serves(), "built by GitHub");
    let (new, old) = (checkout.holds(RELEASED), checkout.holds(WRONG));
    assert_eq!(checkout.current(), format!("co-{new}"));
    let asked = server.asked();
    let page = format!("GET /repos/{PROGRAM_REPOSITORY}/releases/latest ");
    assert!(asked[0].starts_with(&page), "{asked:?}");
    let file = format!("GET /{PROGRAM_REPOSITORY}/releases/download/0.2.0/co-");
    assert!(asked[1].starts_with(&file), "{asked:?}");
    assert_eq!(checkout.git(&["status", "--porcelain"]), "");

    let old = checkout.bin.join(format!("co-{old}"));
    let back = format!("`{} update --to <version>`", old.display());
    assert!(ran.out.contains(&back), "{}", ran.out);
    let beside = fs::read_to_string(old.with_extension("toml")).expect("its settings");
    assert_eq!(beside, "one");
    let said = Command::new(&old).arg("version").output().expect("it runs");
    assert_eq!(said.stdout, b"built of another version\n");

    let server = Releases::open(vec![
        ReleasePage::of("0.1.0", WRONG),
        Releases::holds(WRONG),
    ]);
    let earlier = Takes::Version("0.1.0".parse().expect("a version"));
    let ran = checkout.takes(earlier.clone(), &server, &github);
    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    assert_eq!(checkout.serves(), "built of another version");
    let page = format!("GET /repos/{PROGRAM_REPOSITORY}/releases/tags/0.1.0 ");
    assert!(server.asked()[0].starts_with(&page), "{:?}", server.asked());

    let server = Releases::open(vec![ReleasePage::of("0.1.0", WRONG)]);
    let ran = checkout.takes(earlier, &server, &github);
    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    assert!(ran.out.contains("0.1.0 serves already"), "{}", ran.out);
    assert_eq!(server.asked().len(), 1);
}

/// Breaks: ask GitHub, which gives no answer here; or name the binary by more than its program and its settings.
#[test]
fn new_settings_keep_the_version_of_a_company_without_a_pin() {
    let mut checkout = Checkout::of_its_own(WRONG);
    let silent = Releases::open(Vec::new());
    for settings in ["one", "two"] {
        checkout.set(&format!("{settings} "));
        let ran = checkout.takes(Takes::Served, &silent, &recorded());
        assert_eq!(ran.result, Ok(()), "{}", ran.err);
        let its = format!("co-{}", checkout.holds(WRONG));
        assert_eq!(checkout.current(), its);
        let beside = checkout.beside();
        assert_eq!(
            beside.get(&format!("{its}.toml")),
            Some(&format!("{settings} "))
        );
        assert_eq!(checkout.serves(), "built of another version");
    }
}

/// Break: name a kept program by the pin that it came by.
#[test]
fn a_company_that_drops_its_pin_keeps_its_program() {
    let mut checkout = Checkout::of_its_own(WRONG);
    let rev = checkout.release(&release_of(RELEASED));
    let server = Releases::open(vec![Releases::holds(RELEASED)]);
    let ran = checkout.fetch(&rev, &server, NO_DISK);
    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    checkout.git(&["rm", "-rq", "build/co"]);
    checkout.git(&["commit", "-qm", "no pin"]);
    checkout.merged();
    let ran = checkout.takes(Takes::Served, &server, &recorded());
    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    assert_eq!(checkout.serves(), "built by GitHub");
    assert_eq!(
        checkout.current(),
        format!("co-{}", checkout.holds(RELEASED))
    );
}

/// Breaks: take a state of main for a version; go back to an older one; or fetch the program that serves.
#[test]
fn no_newer_version_leaves_the_one_that_serves() {
    for (named, program) in [
        ("main-aaaaaaaa", RELEASED),
        ("0.0.9", RELEASED),
        ("0.1.0", RELEASED),
        ("0.1.0", WRONG),
    ] {
        let mut checkout = Checkout::of_its_own(WRONG);
        let server = Releases::open(vec![ReleasePage::of(named, program)]);
        let ran = checkout.takes(newest(), &server, &recorded());
        assert_eq!(ran.result, Ok(()), "{named}: {}", ran.err);
        assert!(ran.out.contains(named), "{}", ran.out);
        assert_eq!(checkout.serves(), "built of another version", "{named}");
        assert_eq!(server.asked().len(), 1, "{named}");
    }
}

/// Breaks: take what comes under a version for its program; run it where GitHub's record names another commit; build it in
/// place of a program that the version lacks; or touch the program that serves.
#[test]
fn a_version_that_is_not_proven_leaves_the_program_that_serves() {
    let page = || ReleasePage::of("0.2.0", RELEASED);
    let other = || Releases::holds("another program");
    let elsewhere = || {
        let mut github = recorded();
        let built = (own(&"b".repeat(40)), RELEASES.to_owned());
        github.built_of.insert(RELEASED.into(), built);
        github
    };
    let nowhere = ReleasePage::answer("0.2.0", RELEASED, &["riscv64-unknown-elf"]);
    let refused =
        "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    for (answers, github, step, why) in [
        (
            vec![page(), other(), other()],
            recorded(),
            Step::Other,
            "SHA-256",
        ),
        (
            vec![page(), Releases::holds(RELEASED)],
            elsewhere(),
            Step::Record,
            "a record of",
        ),
        (vec![nowhere], recorded(), Step::Other, "has no program for"),
        (vec![refused.to_owned()], recorded(), Step::Other, "403"),
    ] {
        let mut checkout = Checkout::of_its_own(WRONG);
        let ran = checkout.takes(newest(), &Releases::open(answers), &github);
        assert_eq!(ran.stopped(), Some(step), "{why}: {}", ran.err);
        assert!(ran.err.contains(why), "{why}: {}", ran.err);
        assert!(!checkout.bin.join("co-current").is_symlink(), "{why}");
        assert_eq!(checkout.serves(), "built of another version", "{why}");
        assert_eq!(checkout.builds(), 0, "{why}");
    }
}

/// Break: stop where nobody is signed in to `gh`, or say nothing of it.
#[test]
fn a_company_whose_owner_has_no_account_updates_by_the_hash_alone() {
    let mut checkout = Checkout::of_its_own(WRONG);
    let server = Releases::open(vec![
        ReleasePage::of("0.2.0", RELEASED),
        Releases::holds(RELEASED),
    ]);
    let mut github = FakeGitHub::new();
    github.signed_out = true;
    let ran = checkout.takes(newest(), &server, &github);
    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    assert_eq!(checkout.serves(), "built by GitHub");
    assert!(ran.out.contains("nobody is signed in"), "{}", ran.out);
}

/// Break: install a version that is typed over the one that the company's files name.
#[test]
fn a_company_whose_files_name_its_co_takes_no_other_version() {
    let mut checkout = Checkout::open();
    let silent = Releases::open(Vec::new());
    let typed = Takes::Version("0.1.0".parse().expect("a version"));
    let refuses = |checkout: &mut Checkout, file: &str| {
        let ran = checkout.takes(typed.clone(), &silent, &recorded());
        assert_eq!(ran.stopped(), Some(Step::Other), "{}", ran.err);
        let says = format!("{file} says which co this company runs");
        assert!(ran.err.contains(&says), "{}", ran.err);
    };
    refuses(&mut checkout, "build/rust");
    checkout.pin(&checkout.root.head());
    refuses(&mut checkout, "build/co/Cargo.toml");
}

/// Break: build into a target folder that is not emptied, and the first pin's program is served.
#[test]
fn a_new_pin_serves_its_own_commit() {
    let checkout = Checkout::open();
    let first = checkout.root.head();
    checkout.pin(&first);
    let ran = checkout.update_from(&checkout.github(&first, vec![checked(&first)]));
    assert_eq!(ran.result, Ok(()), "{}", ran.err);

    let second = checkout.root.head();
    checkout.pin(&second);
    let ran = checkout.update_from(&checkout.github(&second, vec![checked(&second)]));

    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    assert_eq!(
        checkout.serves(),
        format!("built {}", checkout.pinned(&second))
    );
}

/// GitHub sends whoever asks for a release's file on to another address. A program that was fetched needs no room for a
/// build. Break: look at the disk before the fetch, or leave `location` out of what curl is asked.
#[test]
fn installs_the_program_github_built() {
    let checkout = Checkout::open();
    let rev = checkout.release(&release_of(RELEASED));
    let elsewhere = "HTTP/1.1 302 Found\r\nLocation: /elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    let server = Releases::open(vec![elsewhere.to_owned(), Releases::holds(RELEASED)]);
    let ran = checkout.fetch(&rev, &server, NO_DISK);

    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    assert_eq!(checkout.serves(), "built by GitHub");
    let tree = checkout.fetched(&rev, RELEASED);
    assert_eq!(checkout.current(), format!("co-{tree}"));
    assert_eq!(
        checkout.beside(),
        BTreeMap::from([(format!("co-{tree}.toml"), "one".to_owned())])
    );
    assert_eq!(checkout.builds(), 0);
    let asked = server.asked();
    let file = format!("GET /{PROGRAM_REPOSITORY}/releases/download/0.2.0/co-");
    assert!(asked[0].starts_with(&file), "{asked:?}");
    assert!(asked[1].starts_with("GET /elsewhere "), "{asked:?}");
}

/// A program cut on its way, or one an attacker put there, never runs, and nothing is built in its place: the cause is
/// not known. Break: take `Other` for a file that is not there, and it is built here.
#[test]
fn a_program_of_another_checksum_is_fetched_twice_and_stops_the_update() {
    let checkout = Checkout::open();
    assert_eq!(checkout.update(&[]).result, Ok(()));
    let serves = checkout.serves();
    let rev = checkout.release(&release_of(RELEASED));
    let ran = "touch \"$BUILDS.ran\"\n";
    let other = Releases::holds(&format!("#!/bin/sh\n{ran}"));
    let gone = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        .to_owned();
    for second in [other.clone(), gone] {
        let server = Releases::open(vec![other.clone(), second]);
        let ran = checkout.fetch(&rev, &server, 0);

        let failed = checkout.fetched(&rev, RELEASED).failed(Step::Checksum);
        assert_eq!(ran.told(), [failed], "{}", ran.err);
        assert_eq!(server.asked().len(), 2);
        assert_eq!(checkout.serves(), serves);
        assert_eq!(checkout.binaries().len(), 1);
        assert_eq!(
            checkout.names(".co-"),
            [".co-update.lock".to_owned()]
                .into_iter()
                .chain(Checkout::notes())
                .collect()
        );
        assert_eq!(checkout.builds(), 1);
    }
    assert!(!checkout.builds.with_extension("ran").exists());
    let server = Releases::open(vec![other, Releases::holds(RELEASED)]);
    assert_eq!(checkout.fetch(&rev, &server, 0).result, Ok(()));
    assert_eq!(checkout.serves(), "built by GitHub");
}

/// Break: name the program after its commit and settings alone, and the first one stays.
#[test]
fn a_corrected_checksum_brings_its_own_program() {
    let checkout = Checkout::open();
    let rev = checkout.release(&release_of(WRONG));
    let server = Releases::open(vec![Releases::holds(WRONG)]);
    assert_eq!(checkout.fetch(&rev, &server, 0).result, Ok(()));
    checkout.release_at(&rev, &release_of(RELEASED));
    let server = Releases::open(vec![Releases::holds(RELEASED)]);
    assert_eq!(checkout.fetch(&rev, &server, 0).result, Ok(()));
    assert_eq!(checkout.serves(), "built by GitHub");
}

/// Breaks: ask for no record; leave its commit or its workflow file out of what is asked; run the program before the
/// answer; or leave it in `bin`.
#[test]
fn a_program_without_the_record_of_its_release_never_runs() {
    let program = format!("{RELEASED}\ntouch \"$BUILDS.ran\"\n")
        .replace("case", "touch \"$BUILDS.ran\"; case");
    let checkout = Checkout::open();
    assert_eq!(checkout.update(&[]).result, Ok(()));
    let serves = checkout.serves();
    let rev = checkout.release(&release_of(&program));
    let other = own(&"a".repeat(40));
    let cases = [
        (None, "no record"),
        (Some((other, RELEASES)), "aaaa"),
        (Some((own(&rev), ".github/workflows/ci.yml")), "ci.yml"),
        (
            Some((own(&rev), ".github/workflows/release.yml-old")),
            "release.yml-old",
        ),
    ];
    for (record, said) in cases {
        let server = Releases::open(vec![Releases::holds(&program)]);
        let record = record.map(|(of, by)| (program.as_str(), (of, by.to_owned())));
        let ran = checkout.fetch_with(&rev, &server, 0, record);

        let failed = checkout.fetched(&rev, &program).failed(Step::Record);
        assert_eq!(ran.told(), [failed], "{}", ran.err);
        assert!(ran.err.contains(said), "{}", ran.err);
        assert_eq!(checkout.serves(), serves);
        assert_eq!(checkout.binaries().len(), 1);
        let staged = checkout.names(".co-");
        assert!(!staged.iter().any(|name| name.len() > 60), "{staged:?}");
        assert_eq!(checkout.builds(), 1);
    }
    assert!(!checkout.builds.with_extension("ran").exists());
}

impl Checkout {
    /// Keeps `program` as the one of `rev` whose record says `lines`, among the versions that this machine keeps, and answers
    /// where it lies.
    fn keeps(&self, rev: &str, lines: (&str, &str), program: &str) -> PathBuf {
        let builds = self._folder.path().join("co-update");
        let own = builds.join("versions").join(rev);
        fs::create_dir_all(&own).expect("its folder");
        let (version, built) = lines;
        let sum = hex::encode(Sha256::digest(program));
        let sums = [
            "aarch64-apple-darwin",
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu",
        ]
        .map(|platform| format!("\"{platform}\":\"{sum}\""))
        .join(",");
        let record = format!(
            "{{\"version\":\"{version}\",\"commit\":\"{rev}\"{built},\"sha256\":{{{sums}}}}}"
        );
        fs::write(own.join("release.json"), record).expect("its record");
        let kept = own.join("program");
        fs::write(&kept, program).expect("the program");
        kept
    }
}

/// How the record of a program that this machine built says so.
const HERE: &str = ",\"built\":\"here\"";

/// Breaks: ask GitHub for its record, fetch it, or build it anew.
#[test]
fn installs_the_program_that_this_machine_built() {
    let checkout = Checkout::open();
    let rev = checkout.release(&format!("built = \"here\"\n{}", release_of(RELEASED)));
    checkout.keeps(&rev, ("0.2.0", HERE), RELEASED);
    let server = Releases::open(Vec::new());
    let ran = checkout.fetch_with(&rev, &server, NO_DISK, []);

    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    assert_eq!(checkout.serves(), "built by GitHub");
    assert_eq!(checkout.builds(), 0);
}

/// Breaks: compare the pin with the record alone, or with the file alone; follow a link; take a program that GitHub built
/// for one of this machine; or build one where none is kept.
#[test]
fn a_program_that_is_not_the_one_this_machine_kept_never_serves() {
    let checkout = Checkout::open();
    assert_eq!(checkout.update(&[]).result, Ok(()));
    let serves = checkout.serves();
    let rev = checkout.release(&format!("built = \"here\"\n{}", release_of(RELEASED)));
    let stops = |step, said: &str| {
        let server = Releases::open(Vec::new());
        let ran = checkout.fetch_with(&rev, &server, 0, []);
        let failed = checkout.fetched(&rev, RELEASED).failed(step);
        assert_eq!(ran.told(), [failed], "{}", ran.err);
        assert!(ran.err.contains(said), "{}", ran.err);
        assert_eq!(checkout.serves(), serves);
        assert_eq!(checkout.builds(), 1);
    };
    stops(Step::Fetch, "no record");
    let kept = checkout.keeps(&rev, ("0.2.0", ""), RELEASED);
    stops(Step::Fetch, "no record");
    checkout.keeps(&rev, ("0.2.0", HERE), WRONG);
    fs::write(&kept, RELEASED).expect("the pinned program");
    stops(Step::Checksum, "has the SHA-256");
    checkout.keeps(&rev, ("0.2.0", HERE), RELEASED);
    fs::write(&kept, WRONG).expect("a changed program");
    stops(Step::Checksum, "has the SHA-256");
    let beside = kept.with_extension("beside");
    fs::write(&beside, RELEASED).expect("a program beside it");
    fs::remove_file(&kept).expect("room for a link");
    symlink(&beside, &kept).expect("a link");
    stops(Step::Fetch, "keeps no program");
}

/// Break: take the program that this machine built of a commit where the pin names GitHub's.
#[test]
fn a_kept_program_stands_in_for_no_release_without_its_record() {
    let checkout = Checkout::open();
    assert_eq!(checkout.update(&[]).result, Ok(()));
    let serves = checkout.serves();
    let rev = checkout.release(&release_of(RELEASED));
    checkout.keeps(&rev, ("0.2.0", HERE), RELEASED);
    let server = Releases::open(vec![Releases::holds(RELEASED)]);
    let ran = checkout.fetch_with(&rev, &server, 0, []);

    let failed = checkout.fetched(&rev, RELEASED).failed(Step::Record);
    assert_eq!(ran.told(), [failed], "{}", ran.err);
    assert_eq!(checkout.serves(), serves);
}

/// Break: build here what was not fetched, or say nothing of it.
#[test]
fn a_program_that_is_not_there_stops_the_update() {
    let gone = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    let cut = Releases::holds(RELEASED);
    let cut = &cut[..cut.len() - 9];
    let another = format!(
        "version = \"0.2.0\"\nsha256.a-toaster = \"{}\"",
        "0".repeat(64)
    );
    let cases = [
        (release_of(RELEASED), vec![gone.to_owned()], "404"),
        (
            release_of(RELEASED),
            vec![cut.to_owned()],
            "was not fetched",
        ),
        (release_of(RELEASED), vec![], "was not fetched"),
        (
            "version = \"0.2.0\"".to_owned(),
            vec![],
            "no checksum of 0.2.0",
        ),
        (another, vec![], "no checksum of 0.2.0"),
    ];
    for (release, answers, said) in cases {
        let checkout = Checkout::open();
        let rev = checkout.release(&release);
        let ran = checkout.fetch(&rev, &Releases::open(answers), 0);
        assert_eq!(ran.stopped(), Some(Step::Fetch), "{}", ran.err);
        assert_eq!(checkout.builds(), 0);
        assert!(ran.err.contains(said), "{}", ran.err);
    }
}

/// The lines of a release that stay in the manifest as the pin moves on fetch nothing, and the log says why. Break:
/// fetch without a look at the release's commit.
#[test]
fn a_release_of_another_commit_is_not_the_pin_s() {
    let checkout = Checkout::open();
    let old = checkout.root.head();
    checkout.git(&["commit", "-qm", "a repair", "--allow-empty"]);
    let rev = checkout.root.head();
    checkout.release_built(&rev, &old, &release_of(RELEASED));
    let server = Releases::open(vec![Releases::holds(RELEASED)]);
    let ran = checkout.fetch(&rev, &server, 0);
    assert_eq!(ran.stopped(), Some(Step::Fetch), "{}", ran.err);
    assert_eq!(server.asked(), Vec::<String>::new());
    assert_eq!(checkout.builds(), 0);
    assert!(
        ran.err.contains(&format!("was built of {old}")),
        "{}",
        ran.err
    );
}

/// A state of `main` is a release like a numbered one, and its name has its commit. Break: fetch without a look at the
/// name, and the program of another state comes in under this commit.
#[test]
fn a_state_of_main_is_pinned_by_the_name_that_has_its_commit() {
    let fetched = |state: Option<&str>| {
        let checkout = Checkout::open();
        let rev = checkout.root.head();
        let name = format!("main-{}", state.unwrap_or(&rev[..8]));
        checkout.release(&release_of(RELEASED).replace("0.2.0", &name));
        let server = Releases::open(vec![Releases::holds(RELEASED)]);
        let ran = checkout.fetch(&rev, &server, 0);
        (name, ran, server.asked())
    };
    let (name, ran, asked) = fetched(None);
    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    assert!(
        asked[0].contains(&format!("/releases/download/{name}/co-")),
        "{asked:?}"
    );

    let (name, ran, asked) = fetched(Some("00000000"));
    assert_eq!(ran.stopped(), Some(Step::Fetch), "{}", ran.err);
    assert_eq!(asked, Vec::<String>::new());
    assert!(
        ran.err.contains(&format!("{name} is no release of")),
        "{}",
        ran.err
    );
}

/// Break: read `[package.metadata.co]` as an `Option` that is none where it does not read.
#[test]
fn a_release_named_by_half_stops_the_update() {
    let sum = "a".repeat(64);
    let cases = [
        (
            format!("sha256.aarch64-apple-darwin = \"{sum}\""),
            "version",
        ),
        (
            format!(
                "version = \"0.2.0\"\nsha256.aarch64-apple-darwin = \"{}\"",
                &sum[1..]
            ),
            "no SHA-256",
        ),
        (
            format!(
                "version = \"0.2.0\"\nsha256.aarch64-apple-darwin = \"{}\"",
                sum.to_uppercase()
            ),
            "no SHA-256",
        ),
        (
            format!("version = \"0.2.0\"\nsha265.aarch64-apple-darwin = \"{sum}\""),
            "sha265",
        ),
        ("version = \"0.2.0/../../else\"".to_owned(), "no version"),
        ("version = \"main-0123abc\"".to_owned(), "no version"),
        ("version = \"main-0123ABCD\"".to_owned(), "no version"),
        (
            "version = \"main-0123abcd/../0.2.0\"".to_owned(),
            "no version",
        ),
    ];
    for (release, said) in cases {
        let checkout = Checkout::open();
        let rev = checkout.release(&release);
        let ran = checkout.fetch(&rev, &Releases::open(vec![]), 0);
        assert_eq!(ran.stopped(), Some(Step::Unproven), "{release}");
        assert!(ran.err.contains(said), "{}", ran.err);
        assert_eq!(checkout.builds(), 0);
    }
}

/// Break: leave out a condition of `Checks::among` or of `Pin::prove`, and its case builds.
#[test]
fn a_commit_without_main_s_passed_checks_is_not_built() {
    let checkout = Checkout::open();
    let rev = checkout.root.head();
    let side = checkout.git(&["commit-tree", "-m", "side", "HEAD^{tree}", "-p", "HEAD"]);
    assert_eq!(checkout.update(&[]).result, Ok(()));
    let serves = checkout.serves();
    let passed = checked(&rev);
    let red = ActionsRun {
        conclusion: Some(Conclusion::Failure),
        id: 8,
        ..passed.clone()
    };
    let mut unanswered = checkout.github(&rev, vec![passed.clone()]);
    unanswered.fail_after = Some(0);
    let cases = [
        (&rev, vec![], "the newest: none"),
        (&rev, vec![red.clone(), passed.clone()], "is red on main"),
        (
            &rev,
            vec![ActionsRun {
                conclusion: Some(Conclusion::Skipped),
                ..passed.clone()
            }],
            "the newest: skipped",
        ),
        (
            &rev,
            vec![ActionsRun {
                status: RunStatus::InProgress,
                conclusion: None,
                ..passed.clone()
            }],
            "the newest: in_progress",
        ),
        (
            &rev,
            vec![ActionsRun {
                path: ".github/workflows/other.yml".to_owned(),
                ..passed.clone()
            }],
            "newest: none",
        ),
        (
            &rev,
            vec![ActionsRun {
                head_repo: "a/fork".to_owned(),
                ..passed.clone()
            }],
            "newest: none",
        ),
        (
            &rev,
            vec![ActionsRun {
                head_branch: "side".to_owned(),
                ..passed.clone()
            }],
            "newest: none",
        ),
        (
            &rev,
            vec![ActionsRun {
                event: RunEvent::PullRequest,
                ..passed.clone()
            }],
            "newest: none",
        ),
        (
            &side,
            vec![checked(&side)],
            "is not on its repository's main",
        ),
    ]
    .map(|(rev, runs, why)| (rev, checkout.github(rev, runs), why));

    for (rev, github, why) in
        cases
            .iter()
            .chain([&(&rev, unanswered, "GitHub did not say")])
    {
        checkout.pin(rev);
        let ran = checkout.update_from(github);
        assert_eq!(
            ran.told(),
            [checkout.pinned(rev).failed(Step::Unproven)],
            "{why}: {}",
            ran.err
        );
        assert!(ran.err.contains(why), "{why}: {}", ran.err);
        assert_eq!(checkout.serves(), serves);
    }
    assert_eq!(checkout.builds(), 1);
    assert_eq!(
        checkout
            .update_from(
                &checkout.github(&rev, vec![passed, ActionsRun { id: 6, ..red }])
            )
            .result,
        Ok(())
    );
}

/// A commit on main whose run passed.
struct Pushed {
    checkout: Checkout,
    /// The commit.
    rev: String,
    github: FakeGitHub,
}

/// Its run.
const LINUX: u64 = 7;

impl Pushed {
    fn open() -> Pushed {
        let checkout = Checkout::open();
        let rev = checkout.root.head();
        Pushed {
            github: checkout.github(&rev, vec![checked(&rev)]),
            checkout,
            rev,
        }
    }

    /// The commit's runs.
    fn runs(&mut self) -> &mut Vec<ActionsRun> {
        let at = (PROGRAM_REPOSITORY.to_owned(), self.rev.clone());
        self.github.head_runs_at.entry(at).or_default()
    }

    /// The run `id`.
    fn run(&mut self, id: u64) -> &mut ActionsRun {
        self.runs()
            .iter_mut()
            .find(|run| run.id == id)
            .expect("a run")
    }

    /// The jobs of `run`: the attempt, the name, whether it got a machine, and how it ended, empty while it has not.
    fn tries(&mut self, run: u64, jobs: &[(u64, &str, bool, &str)]) {
        let jobs = jobs
            .iter()
            .map(|&(attempt, name, machine, ended)| JobAttempt {
                id: 0,
                name: name.to_owned(),
                attempt,
                machine,
                status: RunStatus::Completed,
                conclusion: ended.parse().ok(),
                started: None,
                ended: None,
            });
        self.github
            .attempts
            .insert((PROGRAM_REPOSITORY.to_owned(), run), jobs.collect());
    }

    /// An update that pins the commit.
    fn update(&self) -> Ran {
        self.checkout.pin(&self.rev);
        self.checkout.update_from(&self.github)
    }
}

/// GitHub ends a run as cancelled where one job got no machine, though another try at it passed.
/// Break: ask the run for its conclusion.
#[test]
fn a_run_on_main_passed_when_its_gate_did() {
    const TESTS: &str = "Tests on Linux";
    let cases: [&[(u64, &str, bool, &str)]; 3] = [
        &[
            (1, TESTS, false, "cancelled"),
            (1, "Tests on Linux, second try", true, "success"),
            (1, "ci", true, "success"),
        ],
        &[
            (1, TESTS, true, "failure"),
            (1, "ci", true, "failure"),
            (2, TESTS, true, "success"),
            (2, "ci", true, "success"),
        ],
        &[
            (1, TESTS, true, "failure"),
            (1, "ci", true, "failure"),
            (2, TESTS, false, "cancelled"),
            (2, "Tests on Linux, second try", true, "success"),
            (2, "ci", true, "success"),
        ],
    ];
    for tries in cases {
        let mut scene = Pushed::open();
        scene.run(LINUX).conclusion = Some(Conclusion::Cancelled);
        scene.run(LINUX).attempt = tries.last().expect("a try").0;
        scene.tries(LINUX, tries);
        let ran = scene.update();
        assert_eq!(ran.result, Ok(()), "{tries:?}: {}", ran.err);
    }
}

/// Break: leave out a condition of `Checks::red`, or take a gate of an older attempt, and its case is built.
#[test]
fn a_red_job_or_an_open_gate_on_main_stops_the_update() {
    const TESTS: &str = "Tests on Linux";
    const LINTS: &str = "Lints on Linux";
    let red = "is red on main";
    let open = "no run of .github/workflows/ci.yml on main that ended in success";
    type Change = fn(&mut Pushed);
    let cases: [(&str, &str, Change); 9] = [
        ("a red test", red, |s| {
            s.tries(
                LINUX,
                &[(1, TESTS, true, "failure"), (1, "ci", true, "failure")],
            )
        }),
        ("a test that hung", red, |s| {
            s.tries(LINUX, &[(1, TESTS, true, "timed_out")])
        }),
        ("a stop by a person", open, |s| {
            s.tries(LINUX, &[(1, TESTS, true, "cancelled")])
        }),
        ("one red while another waits", red, |s| {
            s.tries(LINUX, &[(1, LINTS, true, "failure"), (1, TESTS, false, "")]);
        }),
        ("a red before an attempt with no machine", red, |s| {
            s.tries(
                LINUX,
                &[(1, TESTS, true, "failure"), (2, TESTS, false, "cancelled")],
            );
        }),
        ("a red before one that runs", red, |s| {
            s.tries(LINUX, &[(1, TESTS, true, "failure"), (2, TESTS, true, "")]);
        }),
        ("a red job under a passed gate", red, |s| {
            s.tries(
                LINUX,
                &[(1, TESTS, true, "timed_out"), (1, "ci", true, "success")],
            );
        }),
        ("a red run before one that waits", red, |s| {
            s.tries(LINUX, &[(1, TESTS, true, "failure")]);
            let waits = ActionsRun {
                event: RunEvent::Other,
                id: LINUX + 1,
                ..s.run(LINUX).clone()
            };
            s.runs().push(waits);
        }),
        ("a gate of an older attempt", open, |s| {
            s.run(LINUX).attempt = 2
        }),
    ];
    for (case, why, change) in cases {
        let mut scene = Pushed::open();
        change(&mut scene);
        let ran = scene.update();
        let stopped = scene.checkout.pinned(&scene.rev).failed(Step::Unproven);
        assert_eq!(ran.told(), [stopped], "{case}: {}", ran.err);
        assert!(ran.err.contains(why), "{case}: {}", ran.err);
        assert_eq!(scene.checkout.builds(), 0, "{case}");
    }
}

/// Break: take a branch or a short commit for a pin, and what is built changes with no review.
#[test]
fn a_line_that_names_no_whole_commit_stops_the_update() {
    let checkout = Checkout::open();
    let rev = "0123456789abcdef0123456789abcdef01234567";
    for line in [
        r#"{ git = "https://github.com/o/co", branch = "main" }"#.to_owned(),
        r#"{ git = "https://github.com/o/co", rev = "0123456" }"#.to_owned(),
        format!(r#"{{ git = "https://elsewhere.example/o/co", rev = "{rev}" }}"#),
        format!(
            r#"{{ git = "https://github.com/{PROGRAM_REPOSITORY}", rev = "{rev}", path = "../rust/crates/co-cli" }}"#
        ),
        r#""1""#.to_owned(),
    ] {
        checkout.depend(&line);
        let ran = checkout.update(&[]);
        assert_eq!(
            ran.told(),
            [Failed {
                tree: None,
                step: Step::Unproven
            }],
            "{line}: {}",
            ran.err
        );
        assert!(
            ran.err.contains("build/co/Cargo.toml"),
            "{line}: {}",
            ran.err
        );
    }
    assert!(!checkout.bin.join("co-current").exists());
}

/// Break: take the pin's own repository for the company's, and its passed checks let another's code be built.
#[test]
fn a_commit_of_another_repository_is_not_built() {
    let checkout = Checkout::open();
    let rev = checkout.root.head();
    let other = "o/other";
    checkout.depend(&format!(
        r#"{{ git = "https://github.com/{other}", rev = "{rev}" }}"#
    ));
    let mut github = FakeGitHub::cloned(&checkout.root);
    let passed = ActionsRun {
        head_repo: other.to_owned(),
        ..checked(&rev)
    };
    github
        .head_runs_at
        .insert((other.to_owned(), rev), vec![passed.clone()]);
    github
        .attempts
        .insert((other.to_owned(), passed.id), passed.jobs());

    let ran = checkout.update_from(&github);

    let stopped = Failed {
        tree: None,
        step: Step::Unproven,
    };
    assert_eq!(ran.told(), [stopped], "{}", ran.err);
    assert!(ran.err.contains(&*PROGRAM_REPOSITORY), "{}", ran.err);
    assert_eq!(checkout.builds(), 0);
}

#[test]
fn builds_the_committed_tree_and_turns_the_symlink() {
    let checkout = Checkout::open();
    let tree = checkout.tree();

    let ran = checkout.update(&[]);

    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    assert_eq!(checkout.current(), format!("co-{tree}"));
    assert_eq!(checkout.serves(), format!("built {tree}"));
    assert!(
        ran.out.contains(&format!("co-current -> co-{tree}")),
        "{}",
        ran.out
    );
}

#[test]
fn keeps_the_current_and_the_one_before() {
    let checkout = Checkout::open();
    let first = checkout.tree();
    checkout.update(&[]);
    let second = checkout.commit("two");
    checkout.update(&[]);
    assert_eq!(
        checkout.binaries(),
        [format!("co-{first}"), format!("co-{second}")].into()
    );

    let third = checkout.commit("three");
    checkout.update(&[]);

    assert_eq!(
        checkout.binaries(),
        [format!("co-{second}"), format!("co-{third}")].into()
    );
    assert_eq!(checkout.current(), format!("co-{third}"));
}

/// Names the file by which the program that a test runs tells that it runs, until its input ends.
const RUNS: &str = "CO_TEST_RUNS";

/// A build of an index starts its program again for each crate. Breaks: remove one that runs; or keep it after its end.
#[test]
fn a_program_that_runs_stays_until_its_end() {
    if let Some(runs) = env::var_os(RUNS) {
        fs::write(runs, "").expect("it tells");
        io::stdin().read_line(&mut String::new()).expect("its end");
        return;
    }
    let checkout = Checkout::open();
    checkout.update(&[]);
    let first = checkout.current();
    let program = checkout.root.join("bin").join(&first);
    checkout.commit("two");
    checkout.update(&[]);
    fs::remove_file(&program).expect("the first one");
    let own = env::current_exe().expect("this program");
    fs::copy(&own, &program).expect("a copy");
    let told = checkout._folder.path().join("runs");
    mkfifo(&told, Mode::S_IRUSR | Mode::S_IWUSR).expect("a pipe");
    let mut runs = Command::new(&program)
        .args(["--exact", "a_program_that_runs_stays_until_its_end"])
        .env(RUNS, &told)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .expect("it starts");
    fs::read(&told).expect("it runs");

    checkout.commit("three");
    checkout.update(&[]);
    let while_it_runs = checkout.binaries().contains(&first);
    drop(runs.stdin.take());
    runs.wait().expect("its end");
    checkout.commit("four");
    checkout.update(&[]);

    assert!(while_it_runs);
    assert!(!checkout.binaries().contains(&first));
}

#[test]
fn an_unchanged_tree_builds_nothing_and_keeps_the_one_before() {
    let checkout = Checkout::open();
    let first = checkout.tree();
    checkout.update(&[]);
    let second = checkout.commit("two");
    checkout.update(&[]);

    checkout.update(&[]);

    assert_eq!(checkout.builds(), 2);
    assert_eq!(
        checkout.binaries(),
        [format!("co-{first}"), format!("co-{second}")].into()
    );
}

#[test]
fn refuses_uncommitted_changes_and_a_failed_build_keeps_the_current() {
    let checkout = Checkout::open();
    let first = checkout.tree();
    checkout.update(&[]);
    fs::write(
        checkout.root.join("build").join("rust").join("lib.rs"),
        "edited",
    )
    .expect("an edit");

    let edited = checkout.update(&[]);

    assert_eq!(edited.stopped(), Some(Step::Uncommitted));
    assert!(edited.err.contains("uncommitted changes"), "{}", edited.err);
    checkout.commit("two");
    let broken = checkout.update(&[("FAIL", "1")]);
    assert_eq!(broken.stopped(), Some(Step::Build));
    assert!(broken.err.contains("still serves"), "{}", broken.err);
    assert_eq!(checkout.current(), format!("co-{first}"));
}

#[test]
fn an_update_waits_for_the_running_one_then_builds_the_tree_it_left() {
    let checkout = Checkout::open();
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(checkout.bin.join(".co-update.lock"))
        .expect("the lock");
    lock.lock().expect("held");

    thread::scope(|scope| {
        let (says, said) = mpsc::channel();
        let checkout = &checkout;
        let waiting = scope.spawn(move || {
            let heard = Heard {
                launches: checkout.launches.clone(),
                deaf: false,
                failures: Mutex::new(Vec::new()),
                took: None,
                serving: None,
                full: None,
                lands: None,
            };
            let update = Update {
                checkout: checkout.root.clone(),
                builds: checkout._folder.path().join("co-update"),
                toolchains: None,
                github: &FakeGitHub::new(),
                env: &checkout.env,
                tell: &heard,
                page: checkout,
                min_free: 0,
                takes: Takes::default(),
                waits: Waits::default(),
            };
            let mut err = Vec::new();
            let result = update.run(&mut Handed(says), &mut err);
            (result, String::from_utf8_lossy(&err).into_owned())
        });
        let mut first = String::new();
        while !first.ends_with('\n')
            && let Ok(piece) = said.recv_timeout(Duration::from_secs(60))
        {
            first += &piece;
        }
        let tree = checkout.commit("two");
        lock.unlock().expect("released");
        let (result, err) = waiting.join().expect("the update");

        // Judged once the lock is free: a panic before that leaves the scope waiting for the update for good.
        assert_eq!(first, "co update: waiting for the update that runs\n");
        assert_eq!(result, Ok(()), "{err}");
        assert_eq!(checkout.current(), format!("co-{tree}"));
    });
}

#[test]
fn two_updates_at_once_build_the_tree_once() {
    let checkout = Checkout::open();

    let ran: Vec<Ran> = thread::scope(|scope| {
        let updates: Vec<_> = (0..2)
            .map(|_| scope.spawn(|| checkout.update(&[("SLOW", "1")])))
            .collect();
        updates
            .into_iter()
            .map(|update| update.join().expect("an update"))
            .collect()
    });

    for one in &ran {
        assert_eq!(one.result, Ok(()), "{}", one.err);
    }
    assert_eq!(
        checkout.builds(),
        1,
        "the second update waits for the first, then finds its binary"
    );
}

#[test]
fn a_tree_that_moves_during_the_build_is_built_again() {
    let checkout = Checkout::open();

    let ran = checkout.update(&[("MOVE", "1")]);

    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    let tree = checkout.tree();
    assert_eq!(checkout.current(), format!("co-{tree}"));
    assert_eq!(checkout.serves(), format!("built {tree}"));
    assert_eq!(checkout.binaries(), [format!("co-{tree}")].into());
}

#[test]
fn builds_in_build_rust_target_whatever_cargo_target_dir_says() {
    let checkout = Checkout::open();
    let elsewhere = checkout.root.with_file_name("elsewhere");

    let ran = checkout.update(&[("CARGO_TARGET_DIR", &elsewhere.display().to_string())]);

    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    let built = checkout
        .root
        .join("build")
        .join("rust")
        .join("target")
        .join("release")
        .join("co");
    assert!(built.exists());
    assert!(!elsewhere.exists());
}

/// The tree's binary is built before, under no floor, so `co update`'s own floor, 43 GB, asks nothing of this machine's
/// disk.
#[test]
fn a_worktree_updates_the_main_checkout_even_with_a_test_store() {
    let checkout = Checkout::open();
    assert_eq!(checkout.update(&[]).result, Ok(()));
    fs::remove_file(checkout.bin.join("co-current")).expect("no binary serves");
    let worktree = checkout.root.with_file_name("wt");
    checkout.git(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        &worktree.display().to_string(),
    ]);
    let mut env = checkout.env.clone();
    env.0
        .insert(OsString::from("CO_STORE"), OsString::from("/nowhere"));
    let mut out = Vec::new();
    let mut ctx = Context {
        company: Company::new(&env, Build::at(worktree.join("build")), SystemClock),
        out: &mut out,
    };

    let code = ctx.run(UpdateArgs::default()).expect("an update");

    assert_eq!(code, ExitCode::SUCCESS);
    assert_eq!(checkout.current(), format!("co-{}", checkout.tree()));
    assert!(!worktree.join("bin").join("co-current").exists());
}

#[test]
fn copies_the_binary_cargo_names_under_a_target_triple() {
    let checkout = Checkout::open();

    let ran = checkout.update(&[("CARGO_BUILD_TARGET", "aarch64-apple-darwin")]);

    assert_eq!(ran.result, Ok(()), "{}", ran.err);
    assert_eq!(checkout.serves(), format!("built {}", checkout.tree()));
}

#[test]
fn a_failed_git_read_is_a_refusal_naming_the_read() {
    let checkout = Checkout::open();
    checkout.git(&["rm", "-q", "--cached", "build/company.toml"]);
    checkout.git(&["commit", "-qm", "gone"]);
    let head = checkout.root.head();

    let ran = checkout.update(&[]);

    assert_eq!(
        ran.result,
        Err(Failed {
            tree: None,
            step: Step::Other
        })
    );
    assert!(
        ran.err.contains(&format!(
            "co update: git rev-parse {head}:build/rust {head}:build/company.toml failed"
        )),
        "{}",
        ran.err
    );
}

impl Checkout {
    /// `co update` with `only`, in this checkout, and what it printed.
    fn only(&self, env: &Env, only: Only) -> Result<String, Refusal> {
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(env, Build::at(self.root.join("build")), SystemClock),
            out: &mut out,
        };
        let asked = UpdateArgs {
            only: Some(only),
            ..UpdateArgs::default()
        };
        assert_eq!(ctx.run(asked)?, ExitCode::SUCCESS);
        Ok(String::from_utf8(out).expect("text"))
    }
}

/// Breaks: print the lines, or leave the file, without the record; print a checksum that is not the file's, or a line
/// that a pin does not read; or write over a file that stands there.
#[test]
fn a_version_no_pin_names_is_fetched_with_its_record_and_its_lines() {
    let checkout = Checkout::open();
    let rev = checkout.root.head();
    let file = checkout.root.with_file_name("tried");
    let fetch = |proven: bool| {
        let gh = checkout.root.with_file_name("tools").join("gh");
        let ends = if proven { 0 } else { 1 };
        gh.stand_in(&format!("#!/bin/sh\nexit {ends}\n"))
            .expect("the tool");
        let server = Releases::open(vec![Releases::holds(RELEASED)]);
        let mut env = checkout.env.clone();
        env.0
            .insert(OsString::from("RELEASES"), OsString::from(&server.address));
        let (version, commit) = ("0.2.0".parse().expect("a version"), sha(&rev));
        let file = file.clone();
        checkout.only(
            &env,
            Only::Fetch {
                version,
                commit,
                file,
            },
        )
    };
    let refused = fetch(false).expect_err("no record").to_string();
    assert!(refused.contains("did not prove"), "{refused}");
    assert!(!file.exists());

    let lines = fetch(true).expect("the lines");
    assert_eq!(fs::read_to_string(&file).expect("the program"), RELEASED);
    checkout.release_lines(&rev, &lines);
    let server = Releases::open(vec![Releases::holds(RELEASED)]);
    assert_eq!(checkout.fetch(&rev, &server, 0).result, Ok(()));
    assert_eq!(
        checkout.current(),
        format!("co-{}", checkout.fetched(&rev, RELEASED))
    );

    fs::write(&file, "mine").expect("a file");
    for proven in [true, false] {
        let refused = fetch(proven).expect_err("a file stands there").to_string();
        assert!(refused.contains("exists"), "{refused}");
        assert_eq!(fs::read_to_string(&file).expect("the file"), "mine");
    }
}

#[test]
fn takes_a_version_or_keeps_the_one_that_serves() {
    assert!(Cli::try_parse_from(["co", "update"]).is_ok());
    assert!(Cli::try_parse_from(["co", "update", "now"]).is_err());
    for (args, reads) in [
        (&["--to", "0.2.0"][..], true),
        (&["--keep"], true),
        (&["--to", "0.2.0", "--keep"], false),
        (&["--to", "the newest"], false),
        (&["--keep", "duties"], false),
    ] {
        let parsed = Cli::try_parse_from([&["co", "update"], args].concat());
        assert_eq!(parsed.is_ok(), reads, "{args:?}");
    }
}

#[test]
fn prunes_staging_files_and_leaves_other_files_alone() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    fs::write(
        checkout.bin.join(format!(".co-{}", "0".repeat(40))),
        "left by a killed update",
    )
    .expect("a copy");

    checkout.update(&[]);

    assert_eq!(
        checkout.names(".co-"),
        [".co-update.lock".to_owned()]
            .into_iter()
            .chain(Checkout::notes())
            .collect()
    );
    fs::write(checkout.bin.join("co-notes"), "a member's file").expect("a file");
    fs::write(
        checkout.bin.join("co-cafe"),
        "a hex name too short for a tree",
    )
    .expect("a file");
    checkout.commit("two");
    checkout.update(&[]);
    assert!(checkout.bin.join("co-notes").exists());
    assert!(checkout.bin.join("co-cafe").exists());
}

#[test]
fn a_binary_that_does_not_start_never_becomes_current() {
    let checkout = Checkout::open();

    let ran = checkout.update(&[("BROKEN", "1")]);

    assert_eq!(ran.stopped(), Some(Step::Serve));
    assert!(
        ran.err.contains("does not serve `co --help` (exit 1)"),
        "{}",
        ran.err
    );
    assert!(!checkout.bin.join("co-current").exists());
    assert_eq!(checkout.binaries(), BTreeSet::new());
    assert_eq!(
        checkout.markers(),
        BTreeSet::new(),
        "no job restarts onto a binary that never served"
    );
}

/// Breaks: give up on a new program whose first start is slow; or wait as long for each answer after it.
#[test]
fn a_new_program_may_take_long_for_its_first_answer_alone() {
    let waits = Waits {
        first: Duration::from_secs(60),
        later: Duration::from_secs(2),
        ..Waits::default()
    };
    let slow = |words: &str| {
        let checkout = Checkout {
            waits,
            ..Checkout::open()
        };
        checkout.update(&[("LATE", words)])
    };
    let first = slow("--help");
    assert_eq!(first.stopped(), None, "{}", first.err);
    let later = slow("msg wait --help");
    assert_eq!(later.stopped(), Some(Step::Serve));
    assert!(
        later.err.contains("does not serve `co msg wait --help`"),
        "{}",
        later.err
    );
    let ours = Waits::default();
    assert!(ours.first > ours.later);
}

#[test]
fn a_kept_binary_that_does_not_start_stays_for_the_next_try() {
    let checkout = Checkout::open();
    let first = checkout.tree();
    checkout.update(&[]);
    checkout.commit("two");
    checkout.update(&[]);
    assert_eq!(checkout.commit("one"), first);

    let ran = checkout.update(&[("BROKEN", "1")]);

    assert!(
        ran.err.contains("does not serve `co --help`"),
        "{}",
        ran.err
    );
    assert!(checkout.binaries().contains(&format!("co-{first}")));
}

#[test]
fn a_binary_lacking_a_command_it_lists_never_becomes_current() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    let first = checkout.current();
    let two = checkout.commit("two");

    let ran = checkout.update(&[("LACKS", "msg wait")]);

    assert_eq!(ran.stopped(), Some(Step::Serve));
    assert!(
        ran.err
            .contains("does not serve `co msg wait --help` (exit 2)"),
        "{}",
        ran.err
    );
    assert_eq!(checkout.current(), first);
    assert!(!checkout.binaries().contains(&format!("co-{two}")));
}

#[test]
fn commands_lists_every_command_hidden_itself_each_answering_its_help() {
    let mut env = Env::current().real();
    env.0
        .insert(OsString::from("CO_STORE"), OsString::from("/nowhere"));
    let mut out = Vec::new();
    let mut ctx = Context {
        company: Company::new(&env, Build::compiled(), SystemClock),
        out: &mut out,
    };

    let code = ctx.run(CommandsArgs {}).expect("the commands");

    assert_eq!(code, ExitCode::SUCCESS);
    let listed: Vec<CommandPath> = String::from_utf8(out)
        .expect("text")
        .lines()
        .map(|line| {
            let Ok(path) = line.parse();
            path
        })
        .collect();
    assert_eq!(listed, CommandPath::every());
    let named: BTreeSet<String> = listed.iter().map(ToString::to_string).collect();
    for command in [
        "daemon", "update", "commands", "msg", "msg send", "msg wait", "gh-app",
    ] {
        assert!(named.contains(command), "{command} in {named:?}");
    }
    assert!(
        !named.contains("gh-app gh"),
        "gh-app gh hands --help to the real gh, so asking it would run gh"
    );
    for path in &listed {
        let argv = format!("co {path} --help");
        let asked = Cli::try_parse_from(argv.split(' ')).map(|_| ());
        assert_eq!(
            asked.map_err(|e| e.kind()),
            Err(ErrorKind::DisplayHelp),
            "{argv}"
        );
    }
    let cli = Cli::command();
    let commands = cli.find_subcommand("commands").expect("co commands");
    assert!(commands.is_hide_set());
}

#[test]
fn a_moved_link_restarts_each_loaded_job_the_daemon_last() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    assert_eq!(checkout.kicks(), Vec::<String>::new(), "no job is loaded");
    assert_eq!(
        checkout.markers(),
        BTreeSet::new(),
        "a job not loaded keeps no marker"
    );
    checkout.commit("two");

    checkout.update(&[("LOADED", "1")]);
    checkout.update(&[("LOADED", "1")]);

    assert_eq!(checkout.kicks(), EVERY_JOB.map(Kickstart::kickstart));
    assert_eq!(checkout.markers(), BTreeSet::new());
}

/// Breaks: end the update without a word of a daemon that launchd did not start; or name one that runs the new program.
#[test]
fn a_daemon_that_launchd_did_not_start_is_named_with_its_old_program() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    let first = checkout.bin.join(checkout.current());
    checkout.commit("two");
    let by = |program: &Path| Serving {
        pid: 4242,
        program: Some(program.canonicalize().expect("the program")),
    };

    let ran = checkout.update_beside(by(&first));

    assert_eq!(ran.stopped(), None, "{}", ran.err);
    let last = ran.out.lines().last().expect("a last line");
    let name = first.file_name().and_then(OsStr::to_str).expect("its name");
    for said in [name, "`kill 4242`", "co-current daemon`"] {
        assert!(last.contains(said), "{said}: {last}");
    }

    let second = checkout.bin.join(checkout.current());
    let ran = checkout.update_beside(by(&second));

    assert!(!ran.out.contains("still serves"), "{}", ran.out);
}

/// Break: read the pid from anything but the socket, or take a socket that nobody listens at for an error.
#[test]
fn the_daemon_that_serves_is_known_by_its_socket() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("co.sock");
    assert_eq!(Serving::at(&path)?, None);

    let listener = UnixListener::bind(&path)?;
    let this = Serving {
        pid: std::process::id().cast_signed(),
        program: Some(env::current_exe()?.canonicalize()?),
    };
    assert_eq!(Serving::at(&path)?, Some(this));

    drop(listener);
    fs::remove_file(&path)?;
    Played::ended(&path);
    assert_eq!(Serving::at(&path)?, None);
    Ok(())
}

/// The daemon reads files of docs/ by paths that go up from the settings, and docs/org.md at each use. Breaks: ask git for
/// such a path as it is, and every merge restarts the daemon; or take docs/org.md for one it read at its start.
#[test]
fn a_merge_that_changes_nothing_the_daemon_read_leaves_it_alone() {
    let checkout = Checkout::open();
    checkout.reading(
        Job::Daemon,
        &["build/../docs/org.md", "build/../docs/start.md"],
    );
    let docs = checkout.root.join("docs");
    fs::create_dir(&docs).expect("docs");
    let merge = |file: &str, text: &str| {
        fs::write(docs.join(file), text).expect("a file");
        checkout.root.commit_paths(&["docs"], text);
        checkout.merged();
    };
    merge("org.md", "one");
    merge("start.md", "one");
    checkout.update(&[("LOADED", "1")]);
    let kicks = checkout.kicks().len();

    merge("flow.md", "two");
    let ran = checkout.update(&[("LOADED", "1")]);
    assert_eq!(ran.out, "");
    assert_eq!(checkout.kicks().len(), kicks);

    merge("org.md", "three");
    checkout.update(&[("LOADED", "1")]);
    assert_eq!(checkout.kicks().len(), kicks);

    merge("start.md", "three");
    checkout.update(&[("LOADED", "1")]);
    assert_eq!(checkout.kicks()[kicks..], [Job::Daemon.kickstart()]);
}

/// Break: take a job that launchd does not have for one that failed to restart.
#[test]
fn a_machine_without_the_page_s_service_restarts_the_others_and_the_update_stands() {
    let checkout = Checkout::open();

    let ran = checkout.update(&[("LOADED", "1"), ("ABSENT", &Job::Page.to_string())]);

    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(
        checkout.kicks(),
        [Job::Webhook, Job::Slack, Job::Daemon].map(Kickstart::kickstart)
    );
    assert_eq!(checkout.markers(), BTreeSet::new());
}

/// Break: leave out the restart on changed settings, and a merged limit holds for no service until the next build.
#[test]
fn changed_settings_restart_each_job_that_reads_them_once_and_build_nothing() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    checkout.limit("one");

    let ran = checkout.update(&[("LOADED", "1")]);
    checkout.update(&[("LOADED", "1")]);

    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(checkout.kicks(), BY_LIMITS.map(Kickstart::kickstart));
    assert_eq!(checkout.markers(), BTreeSet::new());
    assert_eq!(checkout.builds(), 1);
}

/// Breaks: mark every job once any noted setting changed, and a new limit starts the page anew; or leave out the file that
/// did it.
#[test]
fn a_changed_setting_restarts_only_the_jobs_that_read_it() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    checkout.reading(Job::Page, &["build/page.toml"]);
    checkout.started(EVERY_JOB);
    checkout.limit("one");

    let ran = checkout.update(&[("LOADED", "1")]);
    checkout.update(&[("LOADED", "1")]);

    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(
        checkout.kicks(),
        [Job::Webhook, Job::Daemon].map(Kickstart::kickstart)
    );
    assert!(
        ran.out.contains(&format!(
            "the settings {}, {} read changed",
            Job::Webhook,
            Job::Daemon
        )),
        "{}",
        ran.out
    );
    let limits = checkout.root.join("build/limits.toml");
    let why = format!(
        "{} read {} as it no longer is\n",
        Job::Daemon,
        limits.display()
    );
    assert!(ran.out.contains(&why), "{}", ran.out);
}

/// Breaks, each in turn: look at each file the daemon noted, and a new question starts it anew; leave out the same files
/// for every job, and the page never hears of one it keeps.
#[test]
fn a_setting_the_daemon_reads_at_each_use_starts_nothing_anew() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    let live = Setting::ALL
        .into_iter()
        .filter(|setting| setting.when_read() == Read::AtEachUse);
    let files: Vec<String> = live
        .map(|setting| format!("build/{}", setting.file()))
        .collect();
    let mut read: Vec<&str> = files.iter().map(String::as_str).collect();
    read.extend([
        "build/compiles.toml",
        "build/expected.toml",
        "build/limits.toml",
    ]);
    for job in EVERY_JOB {
        checkout.reading(job, &[]);
    }
    checkout.reading(Job::Daemon, &read);
    checkout.reading(Job::Page, &["build/questions.toml"]);
    checkout.started(EVERY_JOB);
    for file in read.iter().filter(|file| **file != "build/limits.toml") {
        fs::write(checkout.root.join(file), "new").expect("a setting");
    }
    checkout.root.commit_paths(&["build"], "new");
    checkout.merged();

    let ran = checkout.update(&[("LOADED", "1")]);

    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(checkout.kicks(), [Job::Page.kickstart()]);

    checkout.started([Job::Page]);
    checkout.limit("one");
    checkout.update(&[("LOADED", "1")]);
    let after = [Job::Page, Job::Daemon].map(Kickstart::kickstart);
    assert_eq!(checkout.kicks(), after, "a limit is kept from the start");
}

/// A new limit reaches the daemon that runs. Breaks, each in turn: start it anew all the same; start it where it refused
/// the new settings, which a start would end at; or leave it with the old ones where it can't take them.
#[test]
fn the_daemon_takes_a_new_limit_as_it_runs() {
    let daemon = [Job::Daemon].map(Kickstart::kickstart);
    for (took, kicks, said) in [
        (
            Some(Took::These(vec!["limits.toml".to_owned()])),
            &[][..],
            "the daemon goes by the new limits.toml as it runs",
        ),
        (Some(Took::Nothing), &[], ""),
        (Some(Took::NeedsStart), &daemon, "read changed"),
        (None, &daemon, "read changed"),
    ] {
        let checkout = Checkout::open();
        checkout.update(&[]);
        for job in EVERY_JOB {
            checkout.reading(
                job,
                if job == Job::Daemon {
                    &["build/limits.toml"]
                } else {
                    &[]
                },
            );
        }
        checkout.started(EVERY_JOB);
        checkout.limit("one");

        let ran = checkout.update_taking(took.clone());

        assert_eq!(ran.stopped(), None, "{took:?}: {}", ran.err);
        assert_eq!(checkout.kicks(), kicks, "{took:?}");
        assert!(ran.out.contains(said), "{took:?}: {}", ran.out);
    }

    let checkout = Checkout::open();
    checkout.update(&[]);
    checkout.limit("one");
    let ran = checkout.update_taking(Some(Took::Refused(
        "routing.toml does not parse".to_owned(),
    )));
    assert_eq!(ran.stopped(), Some(Step::Settings));
    assert!(
        ran.err.contains(
            "the daemon goes on by the settings it has: routing.toml does not parse"
        ),
        "{}",
        ran.err
    );
    assert_eq!(checkout.kicks(), Vec::<String>::new());
}

/// Break: take a missing file for one that stands, and the page reads no new `page.toml` until it starts for another reason.
#[test]
fn a_setting_a_job_found_missing_restarts_it_once_it_stands() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    for job in EVERY_JOB {
        checkout.reading(
            job,
            if job == Job::Page {
                &["build/page.toml"]
            } else {
                &[]
            },
        );
    }
    checkout.started(EVERY_JOB);
    fs::write(checkout.root.join("build").join("page.toml"), "one")
        .expect("the page's settings");
    checkout
        .root
        .commit_paths(&["build"], "the page's settings");
    checkout.merged();

    checkout.update(&[("LOADED", "1")]);
    checkout.update(&[("LOADED", "1")]);

    assert_eq!(checkout.kicks(), [Job::Page.kickstart()]);
}

/// Break: take a job without notes for one whose settings stand, and a job that never noted keeps old settings.
#[test]
fn a_job_without_notes_that_read_restarts_with_every_update() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    fs::remove_file(checkout.bin.join(Job::Page.notes())).expect("the page's notes");
    fs::write(checkout.bin.join(Job::Slack.notes()), "half a note")
        .expect("the notes of Slack's application");

    checkout.update(&[("LOADED", "1")]);

    assert_eq!(
        checkout.kicks(),
        [Job::Page, Job::Slack].map(Kickstart::kickstart)
    );
}

/// A setting read from origin's main is compared with origin's main: the checkout may be behind it.
/// Break: compare it with the commit of the checkout, and a site merged on GitHub leaves the page on the old one.
#[test]
fn a_setting_read_from_origin_s_main_is_compared_with_origin_s_main() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    let page = checkout.root.join("build").join("page.toml");
    fs::write(&page, "one").expect("the page's settings");
    checkout.root.commit_paths(&["build"], "one");
    checkout.merged();
    let mut noted = Noted::new(checkout.bin.join(Job::Page.notes()));
    noted
        .note(Source::Main, &page, Found::text("one"))
        .expect("the page's notes");

    checkout.update(&[("LOADED", "1")]);
    assert_eq!(
        checkout.kicks(),
        Vec::<String>::new(),
        "origin's main holds what the page read"
    );

    fs::write(&page, "two").expect("the page's settings");
    checkout.root.commit_paths(&["build"], "two");
    checkout.merged();
    checkout.git(&["reset", "-q", "--hard", "HEAD~1"]);
    checkout.update(&[("LOADED", "1")]);

    assert_eq!(checkout.kicks(), [Job::Page.kickstart()]);
}

/// A job may hold the text it read first of a file it read again since: each find counts.
/// Break: note a later find in the place of the earlier, and the page keeps its first `page.toml` once it read the new one.
#[test]
fn a_job_that_read_a_file_twice_restarts_when_either_text_is_gone() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    let page = checkout.root.join("build").join("page.toml");
    fs::write(&page, "two").expect("the page's settings");
    checkout.root.commit_paths(&["build"], "two");
    checkout.merged();
    let mut noted = Noted::new(checkout.bin.join(Job::Page.notes()));
    for text in ["one", "two"] {
        noted
            .note(Source::Disk, &page, Found::text(text))
            .expect("the page's notes");
    }

    checkout.update(&[("LOADED", "1")]);

    assert_eq!(checkout.kicks(), [Job::Page.kickstart()]);
}

/// The daemon checks a commit's settings in a folder that it lays for that and takes away again. Break: note what a job
/// reads outside its checkout.
#[test]
fn settings_read_in_a_folder_that_went_away_restart_nothing() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    let laid = TempDir::new().expect("a folder");
    let limits = laid.path().join("build").join("limits.toml");
    let mut noted = Noted::new(checkout.bin.join(Job::Daemon.notes()));
    noted
        .note(
            Source::Disk,
            &checkout.root.join("build").join("none.toml"),
            Found::Missing,
        )
        .expect("the daemon's notes");
    noted
        .note(Source::Disk, &limits, Found::text("one"))
        .expect("the daemon's notes");
    drop(laid);

    checkout.update(&[("LOADED", "1")]);

    assert_eq!(checkout.kicks(), Vec::<String>::new());
}

/// A build names its checkout by its own folder and `..`. Breaks: compare the two paths as they are written; or note what
/// another folder's build reads.
#[test]
fn a_job_notes_what_its_own_build_reads_and_no_other() {
    let (checkout, other) = (
        TempDir::new().expect("a folder"),
        TempDir::new().expect("a folder"),
    );
    let [build, laid] = [&checkout, &other].map(|folder| {
        let build = folder.path().join("build");
        fs::create_dir(&build).expect("build");
        fs::write(build.join("limits.toml"), "one = 1\n").expect("a setting");
        Build::at(build)
    });
    fs::create_dir(checkout.path().join("bin")).expect("bin");

    Job::Page.begin(&build);
    for build in [&build, &laid] {
        build.text("limits.toml").expect("the setting");
    }

    let noted = Noted::of(&checkout.path().join("bin").join(Job::Page.notes()))
        .expect("the notes");
    let read: Vec<&PathBuf> = noted.disk.keys().collect();
    assert_eq!(read, [&checkout.path().join("build").join("limits.toml")]);
}

/// Break: ask the index for the settings, and the services restart for a change nobody committed.
#[test]
fn staged_settings_restart_nothing_until_they_are_committed() {
    let checkout = Checkout::open();
    checkout.limit("one");
    checkout.update(&[]);
    checkout.started(EVERY_JOB);
    fs::write(checkout.root.join("build").join("limits.toml"), "two")
        .expect("the limits");
    checkout.git(&["add", "build/limits.toml"]);

    let ran = checkout.update(&[("LOADED", "1")]);

    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(checkout.kicks(), Vec::<String>::new());

    checkout.limit("two");
    checkout.update(&[("LOADED", "1")]);
    assert_eq!(checkout.kicks(), BY_LIMITS.map(Kickstart::kickstart));
}

/// Break: restart before the settings are read, and one bad line leaves every member without the daemon.
#[test]
fn settings_that_do_not_read_restart_nothing_until_they_do() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    checkout.limit("bad");
    let unread = "co settings: build/limits.toml: limits.toml does not parse";

    let ran = checkout.update(&[("LOADED", "1"), ("UNREAD", unread)]);

    assert_eq!(ran.told(), [checkout.tree().failed(Step::Settings)]);
    assert!(ran.err.contains(unread), "{}", ran.err);
    assert_eq!(checkout.kicks(), Vec::<String>::new());
    assert_eq!(checkout.markers(), BTreeSet::new());

    checkout.limit("good");
    checkout.update(&[("LOADED", "1")]);
    assert_eq!(checkout.kicks(), BY_LIMITS.map(Kickstart::kickstart));
}

/// A new binary that cannot read the settings would leave the daemon down after its restart.
#[test]
fn a_binary_that_does_not_read_the_settings_never_becomes_current() {
    let checkout = Checkout::open();
    let one = checkout.tree();
    checkout.update(&[]);
    checkout.commit("two");

    let ran =
        checkout.update(&[("LOADED", "1"), ("UNREAD", "limits.toml does not parse")]);

    assert_eq!(ran.stopped(), Some(Step::Settings), "{}", ran.err);
    assert_eq!(checkout.serves(), format!("built {one}"));
    assert_eq!(checkout.kicks(), Vec::<String>::new());
}

/// A pin turned back to a co without `co settings` still serves.
#[test]
fn a_binary_without_the_settings_command_becomes_current() {
    let checkout = Checkout::open();

    let ran = checkout.update(&[
        ("OLD", "1"),
        ("UNREAD", "unrecognized subcommand"),
        ("LOADED", "1"),
    ]);

    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(checkout.kicks().len(), EVERY_JOB.len());
}

/// A copy of the sample company's `build/`.
struct Sample(TempDir);

impl Sample {
    fn copied() -> Sample {
        let sample = Sample(tempfile::tempdir().expect("a folder"));
        // Beside the settings, the file that one of them names.
        let files = Setting::ALL.map(Setting::file);
        for file in files.into_iter().chain(["exchange-begins.jsonl"]) {
            let folder = sample.0.path().join(file);
            fs::create_dir_all(folder.parent().expect("a folder")).expect("its folder");
            fs::copy(
                Build::compiled().path().join(file),
                sample.0.path().join(file),
            )
            .expect("a copy");
        }
        sample
    }

    fn reads(&self, setting: Setting) -> bool {
        setting.read(&Build::at(self.0.path())).is_ok()
    }
}

/// Break: leave out one arm's read, and that file's bad line is found by the restarted daemon.
#[test]
fn each_setting_reads_as_the_sample_has_it_and_not_once_it_is_broken() {
    for setting in Setting::ALL {
        let sample = Sample::copied();
        assert!(sample.reads(setting), "{setting}");

        fs::write(sample.0.path().join(setting.file()), "no = [toml").expect("the file");

        assert!(!sample.reads(setting), "{setting}");
    }
}

/// Break: leave out the read of `lanes.toml`, and the next build or test finds the bad key.
#[test]
fn a_misspelt_key_of_the_queue_is_told_with_its_file() {
    let sample = Sample::copied();
    let file = sample.0.path().join(Setting::Lanes.file());
    let listed = fs::read_to_string(&file).expect("the file");
    fs::write(&file, listed.replace("programs", "programms")).expect("the file");

    let why = Setting::Lanes
        .read(&Build::at(sample.0.path()))
        .expect_err("a misspelt key")
        .to_string();

    assert!(
        why.contains("lanes.toml") && why.contains("programms"),
        "{why}"
    );
}

/// Breaks, each in turn: read past a key of `routing.toml` that nobody knows; keep silent of a switch that the file leaves
/// out, one in a table that is there too, and a guard is off without a word; name one that such a table says;
/// or read a file that need not be there.
#[test]
fn a_slip_in_a_switch_is_told() {
    let sample = Sample::copied();
    let build = Build::at(sample.0.path());
    let unsaid = |setting: Setting| setting.unsaid(&build).expect("the file reads");
    let slips = [(
        Setting::Routing,
        "asks_split = false",
        "ask_split = true",
        "asks_split",
    )];
    for (setting, line, slip, switch) in slips {
        let mut left_out = unsaid(setting);
        assert!(!left_out.iter().any(|key| key == switch), "{setting}");
        let file = sample.0.path().join(setting.file());
        let said = fs::read_to_string(&file).expect("the file");
        assert!(said.contains(line), "{setting}");

        fs::write(&file, said.replacen(line, "", 1)).expect("the file");
        assert!(sample.reads(setting), "{setting} may leave it out");
        left_out.push(switch.to_owned());
        left_out.sort_unstable();
        let mut now = unsaid(setting);
        now.sort_unstable();
        assert_eq!(now, left_out);

        fs::write(&file, said.replacen(line, slip, 1)).expect("the file");
        let why = setting.read(&build).expect_err("a slip").to_string();
        let key = slip.split(' ').next().expect("a key");
        assert!(why.contains(&format!("unknown field `{key}`")), "{why}");
    }
    let routing = sample.0.path().join(Setting::Routing.file());
    let said = fs::read_to_string(Build::compiled().path().join(Setting::Routing.file()))
        .expect("the file");
    fs::write(
        &routing,
        said.replacen("discovery = true", "discover = true", 1),
    )
    .expect("the file");
    assert!(!sample.reads(Setting::Routing), "a question's slip");

    assert_eq!(
        unsaid(Setting::Page),
        ["site.sign_in.providers", "speech", "stumbles"]
    );
    let shell = "[lock]\non = false\nwho = { only = [\"one\"] }\nplaces = []\n";
    fs::write(sample.0.path().join(Setting::Shell.file()), shell).expect("the file");
    assert_eq!(unsaid(Setting::Shell), Vec::<String>::new());

    fs::remove_file(sample.0.path().join(Setting::SecondLook.file())).expect("the file");
    assert_eq!(unsaid(Setting::SecondLook), Vec::<String>::new());
}

/// Break: leave a file out of [`Setting::ALL`], and its mistake is found by the command that reads it. The program
/// reads `company.toml` at each start, before any command.
#[test]
fn every_file_of_a_companys_settings_is_read() {
    let mut files: Vec<String> = fs::read_dir(Build::compiled().path())
        .expect("the sample")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .into_string()
                .expect("a name")
        })
        .filter(|name| name.ends_with(".toml") && name != "company.toml")
        .collect();
    files.push("acts/acts.toml".to_owned());
    files.sort();

    assert_eq!(files, Setting::ALL.map(Setting::file));
}

/// The daemon starts without a duty's file and not without the first three; a command refuses without the others.
#[test]
fn only_the_files_the_services_start_with_must_be_there() {
    let needed: Vec<&str> = Setting::ALL
        .into_iter()
        .filter(|setting| {
            let sample = Sample::copied();
            fs::remove_file(sample.0.path().join(setting.file())).expect("the file");
            !sample.reads(*setting)
        })
        .map(Setting::file)
        .collect();

    assert_eq!(
        needed,
        [
            "approvals.toml",
            "harness.toml",
            "lanes.toml",
            "limits.toml",
            "memory.toml",
            "notes.toml",
            "projects.toml",
            "routing.toml",
            "triggers.toml"
        ]
    );
}

/// Break: print the others too, and a new hint for the sessions restarts every service.
#[test]
fn only_the_files_the_services_read_once_restart_them() {
    let others: Vec<&str> = Setting::ALL
        .into_iter()
        .filter(|setting| setting.when_read() == Read::AtEachUse)
        .map(Setting::file)
        .collect();

    assert_eq!(
        others,
        [
            "asks.toml",
            "aws.toml",
            "buttons.toml",
            "consents.toml",
            "disk.toml",
            "exchange.toml",
            "fresh.toml",
            "harness.toml",
            "lanes.toml",
            "lints.toml",
            "memory.toml",
            "names.toml",
            "outside.toml",
            "projects.toml",
            "questions.toml",
            "recall.toml",
            "research.toml",
            "scopes.toml",
            "server.toml",
            "shape.toml",
            "shell.toml",
            "sizes.toml",
            "slack.toml",
            "tests.toml",
            "triggers.toml",
            "unreleased.toml",
            "wake.toml"
        ]
    );
}

/// A job launchd holds to the old binary's code requirement is loaded again from its plist; a kickstart would spawn the
/// new binary against that requirement, which launchd refuses with EX_CONFIG.
#[test]
fn a_job_with_a_stale_code_requirement_is_loaded_again_from_its_plist() {
    let checkout = Checkout::open();

    checkout.update(&[("LOADED", "1"), ("STALE", &Job::Slack.to_string())]);

    let uid = getuid().as_raw();
    let launches = checkout.launches();
    let job = Job::Slack.to_string();
    let slack: Vec<&String> =
        launches.iter().filter(|line| line.contains(&job)).collect();
    assert_eq!(
        slack,
        [
            &format!("print gui/{uid}/{job}"),
            &format!("bootout gui/{uid}/{job}"),
            &format!("bootstrap gui/{uid} /agents/{job}.plist"),
        ]
    );
    assert_eq!(
        checkout.kicks(),
        [Job::Webhook, Job::Page, Job::Daemon].map(Kickstart::kickstart),
        "the other jobs are kickstarted"
    );
    assert_eq!(checkout.markers(), BTreeSet::new());
}

/// A new binary in between keeps the job's marker. Break: write the plist after the bootout, or the markers anew.
#[test]
fn a_job_an_update_left_unloaded_is_loaded_by_the_next() {
    let checkout = Checkout::open();
    let job = Job::Slack.to_string();
    checkout.update(&[("LOADED", "1"), ("STALE", &job), ("BOOTSTRAP_FAILS", "1")]);
    assert_eq!(checkout.markers(), [".co-restart-slack".to_owned()].into());
    checkout.settle("two");

    checkout.update(&[]);

    let uid = getuid().as_raw();
    let bootstrap = format!("bootstrap gui/{uid} /agents/{job}.plist");
    let loads: Vec<String> = checkout
        .launches()
        .into_iter()
        .filter(|line| line.starts_with("bootstrap"))
        .collect();
    assert_eq!(loads, [bootstrap.clone(), bootstrap]);
    assert_eq!(checkout.markers(), BTreeSet::new());
}

#[test]
fn a_restart_that_did_not_take_is_retried_by_the_next_update() {
    let checkout = Checkout::open();

    checkout.update(&[("LOADED", "1"), ("KICK_FAILS", &Job::Daemon.to_string())]);

    assert_eq!(checkout.markers(), [".co-restart-daemon".to_owned()].into());
    checkout.update(&[("LOADED", "1")]);
    assert_eq!(checkout.markers(), BTreeSet::new());
    let daemon = Job::Daemon.kickstart();
    assert_eq!(
        checkout
            .kicks()
            .iter()
            .filter(|line| **line == daemon)
            .count(),
        2
    );
}

/// launchd may start a job after launchctl ran out of its time. Breaks: take the end of launchctl's time for a job that did
/// not restart; or for one that did, whatever process launchd runs for it.
#[test]
fn a_restart_that_outlasts_launchctl_is_judged_by_the_process_that_runs() {
    let job = Job::Slack;
    let tests = env::current_exe().expect("this test binary");
    let waits = |program: &Path| {
        let mut waits = Command::new(program);
        waits.args(["--ignored", "--exact", "a_process_that_waits"]);
        let waits = waits.stdin(Stdio::piped()).stdout(Stdio::null());
        Ended(waits.spawn().expect("a process"))
    };
    for (is_new, serves, wrong) in [
        (Some(true), true, None),
        (Some(true), false, Some("its new process")),
        (Some(false), true, Some("from before still runs")),
        (None, true, Some("no process of it runs")),
    ] {
        let checkout = Checkout {
            waits: Waits {
                launchd: Duration::from_secs(3),
                ..Waits::default()
            },
            ..Checkout::open()
        };
        let program = checkout.bin.join("program");
        // macOS ends a copy of one of its own programs at its start.
        program.copy_of(&tests).expect("a program");
        let [before, new] = [&tests, &program].map(|program| waits(program));
        let pid = |of: &Ended| of.0.id().to_string();
        fs::write(checkout.launches.with_extension("pid"), pid(&before))
            .expect("the process from before");
        let now = is_new.map(|is_new| pid(if is_new { &new } else { &before }));
        let current = checkout.bin.join("co-current").display().to_string();

        let ran = checkout.update(&[
            ("LOADED", "1"),
            ("KICK_LATE", &job.to_string()),
            ("PID_NOW", &now.unwrap_or_default()),
            ("SERVES", if serves { "program" } else { "" }),
            ("CURRENT", &current),
        ]);

        let Some(wrong) = wrong else {
            assert_eq!(ran.told(), [], "{}", ran.err);
            assert_eq!(checkout.markers(), BTreeSet::new());
            assert!(!ran.err.contains("did not restart"), "{}", ran.err);
            continue;
        };
        assert_eq!(ran.told(), [checkout.tree().failed(Step::Restart(job))]);
        assert_eq!(checkout.markers(), [".co-restart-slack".to_owned()].into());
        assert!(ran.err.contains(wrong), "{wrong}: {}", ran.err);
    }
}

/// A shell starts the application in Slack and then becomes it, under one pid. Breaks: take what runs in that stretch for another
/// program, so that the managers hear of a restart that goes well and the next update does it again; or take a shell that
/// stays one for a restart.
#[test]
fn a_process_that_still_starts_is_looked_at_again_before_it_is_told() {
    let job = Job::Slack;
    let tests = env::current_exe().expect("this test binary");
    for turns in [true, false] {
        let checkout = Checkout {
            waits: Waits {
                launchd: Duration::from_secs(3),
                begins: Duration::ZERO,
                ..Waits::default()
            },
            ..Checkout::open()
        };
        let program = checkout.bin.canonicalize().expect("bin").join("program");
        program.copy_of(&tests).expect("a program");
        let go = checkout.launches.with_extension("turns");
        let shell = format!(
            "until [ -e '{}' ]; do sleep 0.05; done; exec '{}' --ignored --exact a_process_that_waits",
            go.display(),
            program.display()
        );
        let mut new = Command::new("/bin/sh");
        new.args(["-c", &shell])
            .stdin(Stdio::piped())
            .stdout(Stdio::null());
        let new = Ended(new.spawn().expect("a process"));

        let ran = checkout.update(&[
            ("LOADED", "1"),
            ("KICK_LATE", &job.to_string()),
            ("PID_NOW", &new.0.id().to_string()),
            ("SERVES", "program"),
            (
                "CURRENT",
                &checkout.bin.join("co-current").display().to_string(),
            ),
            ("CURRENT_BIN", &program.display().to_string()),
            (
                "TURNS",
                &if turns {
                    go.display().to_string()
                } else {
                    String::new()
                },
            ),
        ]);

        if turns {
            assert_eq!(ran.told(), [], "{}", ran.err);
            assert_eq!(checkout.markers(), BTreeSet::new());
        } else {
            assert_eq!(ran.told(), [checkout.tree().failed(Step::Restart(job))]);
            assert!(ran.err.contains("still starts and runs"), "{}", ran.err);
        }
    }
}

/// What launchd runs for the job in the cases above: it ends once its input closes, which the end of its test does.
#[test]
#[ignore = "the case of a restart that outlasts launchctl starts it"]
fn a_process_that_waits() {
    io::copy(&mut io::stdin(), &mut io::sink()).expect("its input reads");
}

/// The sandbox of the application in Slack lets it write no notes. Breaks: leave them out, and each update starts it anew;
/// note fewer files than it reads; or note what it does not read.
#[test]
fn the_application_in_slack_restarts_only_where_what_it_reads_changed() {
    let checkout = Checkout::open();
    fs::remove_file(checkout.bin.join(Job::Slack.notes())).expect("no notes");
    let update = || {
        let before = checkout.kicks().len();
        let ran = checkout.update(&[("LOADED", "1")]);
        assert_eq!(ran.stopped(), None, "{}", ran.err);
        let slack = Job::Slack.kickstart();
        checkout.kicks()[before..].contains(&slack)
    };
    assert!(update(), "a new program");
    assert!(!update(), "nothing changed");
    checkout.limit("one");
    assert!(!update(), "it reads no limits");
    for file in Job::Slack.opened().expect("its files") {
        let path = checkout.root.join("build").join(file);
        fs::create_dir_all(path.parent().expect("its folder")).expect("its folder");
        fs::write(path, "new").expect("the file");
        checkout.root.commit_paths(&["build"], file);
        checkout.merged();
        assert!(update(), "{file} changed");
        assert!(!update(), "{file} is as it read it");
    }

    // An update writes the settings beside the program anew where they read otherwise.
    let beside = checkout.bin.join(checkout.current() + ".toml");
    let settles = fs::read(&beside).expect("the settings beside the program");
    fs::write(&beside, "before").expect("other settings");
    let notes = checkout.bin.join(Job::Slack.notes());
    let noted = Noted::of(&notes).expect("its notes");
    let paths: Vec<PathBuf> = noted.disk.into_keys().collect();
    Noted::ahead(notes.clone(), paths.clone()).expect("the notes");
    assert!(update(), "the settings beside the program changed");
    assert_eq!(fs::read(&beside).expect("the settings"), settles);
    assert!(!update(), "it read those");

    let fewer = paths.into_iter().skip(1);
    Noted::ahead(notes, fewer).expect("the notes of a version that opened less");
    assert!(update(), "a file that it goes by is in no note");
    assert!(!update(), "each is noted");
}

/// Breaks: open another table to the application, and no update starts it anew when that changes; or leave out the sandbox,
/// and the application goes on in the old one.
#[test]
fn the_files_noted_for_the_application_in_slack_are_its_sandbox_and_what_that_opens() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../co-fixtures");
    let places =
        laid::Places::at(&fixtures, [".cargo/bin"]).expect("the company's places");
    let sandbox = Laid::SlackSandbox.text(&places);
    let mut read: BTreeSet<&str> = sandbox
        .split('"')
        .filter_map(|path| path.split_once("/build/"))
        .map(|(_, file)| file)
        .collect();
    read.extend(Laid::SlackSandbox.path().strip_prefix("build/"));
    let noted = Job::Slack.opened().expect("its files");
    assert_eq!(read, noted.iter().copied().collect());
}

#[test]
fn a_failed_listener_restart_keeps_its_marker_and_is_told_before_the_daemon_restarts() {
    let checkout = Checkout::open();
    let tree = checkout.tree();

    let ran =
        checkout.update(&[("LOADED", "1"), ("KICK_FAILS", &Job::Webhook.to_string())]);

    assert_eq!(ran.result, Ok(()), "the binary moved, so the update stands");
    assert_eq!(
        checkout.markers(),
        [".co-restart-webhook".to_owned()].into()
    );
    let [(told, launched)] = ran.heard.as_slice() else {
        panic!("one telling: {:?}", ran.told());
    };
    assert_eq!(*told, tree.failed(Step::Restart(Job::Webhook)));
    assert!(
        !launched.contains(&Job::Daemon.kickstart()),
        "the daemon the update started with hears it: {launched:?}"
    );
    assert!(
        ran.err
            .contains(&format!("{} did not restart", Job::Webhook)),
        "{}",
        ran.err
    );
}

/// An exported `CO_UPDATE_MIN_FREE` lowers no floor. Break: `Update::floor` takes the floor from that variable.
#[test]
fn too_little_free_space_builds_nothing_and_the_current_binary_keeps_serving() {
    let checkout = Checkout::open();
    let first = checkout.tree();
    checkout.update(&[]);
    let second = checkout.commit("two");

    let ran = checkout.update_told(&[("CO_UPDATE_MIN_FREE", "0")], false, NO_DISK);

    assert_eq!(ran.result, Err(second.failed(Step::Disk)));
    assert!(
        ran.err
            .contains(" GB a build needs; co-current still serves"),
        "{}",
        ran.err
    );
    assert_eq!(checkout.builds(), 1);
    assert_eq!(checkout.current(), format!("co-{first}"));
    assert_eq!(checkout.serves(), format!("built {first}"));
}

#[test]
fn a_failed_build_or_restart_tells_the_managers() {
    let checkout = Checkout::open();
    let tree = checkout.tree();

    let build = checkout.update(&[("FAIL", "1")]);
    let restart =
        checkout.update(&[("LOADED", "1"), ("KICK_FAILS", &Job::Daemon.to_string())]);
    let quiet = checkout.update(&[]);

    assert_eq!(build.told(), [tree.failed(Step::Build)]);
    assert_eq!(restart.told(), [tree.failed(Step::Restart(Job::Daemon))]);
    assert_eq!(
        quiet.told(),
        [],
        "a job not loaded is not restarted, so nothing failed"
    );
}

#[test]
fn a_failure_past_the_refusals_tells_the_managers() {
    let checkout = Checkout::open();
    // A folder where the update stages `co-current`'s link: the swap cannot remove it.
    fs::create_dir_all(checkout.bin.join(".co-current").join("held"))
        .expect("the folder");

    let ran = checkout.update(&[]);

    assert_eq!(ran.told(), [checkout.tree().failed(Step::Other)]);
    assert!(ran.err.contains("/bin/.co-current: "), "{}", ran.err);
}

#[test]
fn a_failure_the_daemon_does_not_hear_still_stops_the_update_and_says_so() {
    let checkout = Checkout::open();

    let ran = checkout.update_told(&[("FAIL", "1")], true, 0);

    assert_eq!(ran.stopped(), Some(Step::Build));
    assert!(
        ran.err
            .contains("the managers were not told (co daemon not answering)"),
        "{}",
        ran.err
    );
}

/// Each binary has its own settings beside it, which leave with it. An update writes those that are missing. Break:
/// write the checkout's file, or write only beside a binary it built.
#[test]
fn each_binary_stands_beside_the_settings_of_its_commit() {
    let checkout = Checkout::open();
    let one = checkout.tree();
    checkout.update(&[("EDIT", "1")]);
    assert_eq!(
        checkout.beside(),
        BTreeMap::new(),
        "an update that stopped wrote none"
    );
    checkout.git(&["checkout", "--", "build/company.toml"]);
    checkout.update(&[]);
    assert_eq!(
        checkout.beside(),
        [(format!("co-{one}.toml"), "one".to_owned())].into()
    );

    fs::remove_file(checkout.bin.join(format!("co-{one}.toml")))
        .expect("the settings go");
    checkout.update(&[]);
    assert_eq!(
        checkout.beside(),
        [(format!("co-{one}.toml"), "one".to_owned())].into()
    );

    let two = checkout.settle("two");
    checkout.update(&[]);
    let three = checkout.settle("three");
    checkout.update(&[]);
    assert_eq!(
        checkout.beside(),
        [
            (format!("co-{two}.toml"), "two".to_owned()),
            (format!("co-{three}.toml"), "three".to_owned()),
        ]
        .into()
    );
}

/// A table that reads, as far as the binaries here can tell.
const TABLE: (&str, &str, u32) = ("acts.toml", "[act]\nmerge = \"owner\"\n", 0o644);

/// An update reads one commit, whatever is pulled while it runs; the next one takes what was pulled. Break: read the acts
/// from HEAD.
#[test]
fn a_pull_during_an_update_waits_for_the_next() {
    let checkout = Checkout::open();
    checkout.act(&[TABLE]);
    let before = checkout.tree();
    assert_eq!(checkout.update(&[]).stopped(), None);
    let read = checkout.acts(&before);
    let head = checkout.root.head();
    checkout.act(&[("acts.toml", "[act]\nmerge = \"app\"\n", 0o644)]);
    let after = checkout.settle("two");
    let pulled = checkout.root.head();
    checkout.git(&["reset", "-q", "--hard", &head]);
    let git = checkout._folder.path().join("tools").join("git");
    git.script(PULLING).expect("git");

    let ran = checkout.update(&[("PULLED", &pulled)]);

    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(checkout.root.head(), pulled);
    assert_eq!(checkout.current(), format!("co-{before}"));
    assert_eq!(checkout.acts(&before), read);
    fs::remove_file(git).expect("git goes");
    let ran = checkout.update(&[]);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(checkout.current(), format!("co-{after}"));
    assert_ne!(checkout.acts(&after), read);
}

/// Who does an act changes with an update alone, to what is merged: tables, programs and the App's settings. Breaks, each
/// in turn: copy the checkout's folder; copy no `app.toml`; write over the folder instead of putting a new one there.
#[test]
fn the_acts_stand_beside_the_binary_as_they_are_merged() {
    let checkout = Checkout::open();
    let tree = checkout.tree();
    checkout.update(&[]);
    assert_eq!(checkout.acts(&tree), BTreeMap::new());
    let table = Acts::beside(Path::new("bin").join(format!("co-{tree}")).as_path())
        .join("acts.toml");
    checkout.reading(Job::Daemon, &[table.to_str().expect("a path")]);
    checkout.started([Job::Daemon]);

    let build = checkout.root.join("build");
    fs::write(build.join("app.toml"), "the App").expect("the App's settings");
    checkout.act(&[TABLE, ("roll", "#!/bin/sh\n", 0o777)]);
    let ran = checkout.update(&[("LOADED", "1")]);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    let app = ("app.toml".to_owned(), ("the App".to_owned(), 0o600));
    let merged: BTreeMap<_, _> = [
        app.clone(),
        ("acts.toml".to_owned(), (TABLE.1.to_owned(), 0o600)),
        ("roll".to_owned(), ("#!/bin/sh\n".to_owned(), 0o700)),
    ]
    .into();
    assert_eq!(checkout.acts(&tree), merged);
    assert_eq!(
        checkout.kicks(),
        [Job::Daemon.kickstart()],
        "the daemon reads the table at its start"
    );

    fs::write(
        build.join("acts").join("acts.toml"),
        "[act]\nmerge = \"app\"\n",
    )
    .expect("an edit");
    fs::remove_file(build.join("app.toml")).expect("another");
    let ran = checkout.update(&[("LOADED", "1")]);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(checkout.acts(&tree), merged, "nobody merged the edits");
    assert_eq!(checkout.kicks(), [Job::Daemon.kickstart()]);

    fs::write(build.join("app.toml"), "the App").expect("the App's settings");
    checkout.act(&[("acts.toml", "", 0o644)]);
    checkout.update(&[]);
    assert_eq!(
        checkout.acts(&tree),
        [app, ("acts.toml".to_owned(), (String::new(), 0o600))].into(),
        "the program went"
    );

    checkout.git(&["rm", "-rqf", "build/acts", "build/app.toml"]);
    checkout.git(&["commit", "-qm", "no acts"]);
    checkout.merged();
    checkout.update(&[]);
    assert!(!Acts::beside(&checkout.bin.join(checkout.current())).exists());
    assert_eq!(
        checkout.names(".co-").len(),
        1 + EVERY_JOB.len(),
        "no staging folder stays, beside the notes"
    );
    assert_eq!(checkout.builds(), 1);
}

/// A table that doesn't read would stop the fetch that brings its mend. Breaks, each in turn: put the folder there before
/// it is read; read it for the binary that serves and not for a new one.
#[test]
fn acts_that_do_not_read_leave_the_last_good_ones() {
    let checkout = Checkout::open();
    let one = checkout.tree();
    checkout.act(&[TABLE]);
    checkout.update(&[]);
    let good = checkout.acts(&one);
    assert_eq!(good.len(), 1);

    checkout.act(&[("acts.toml", "unread", 0o644)]);
    let ran = checkout.update(&[("LOADED", "1")]);
    assert_eq!(ran.stopped(), Some(Step::Settings), "{}", ran.err);
    assert_eq!(ran.told(), [one.failed(Step::Settings)]);
    assert_eq!(checkout.acts(&one), good);

    let two = checkout.commit("two");
    let ran = checkout.update(&[("LOADED", "1")]);
    assert_eq!(ran.stopped(), Some(Step::Settings), "{}", ran.err);
    assert_eq!(
        (checkout.current(), checkout.acts(&one)),
        (format!("co-{one}"), good.clone())
    );
    assert_eq!(checkout.kicks(), Vec::<String>::new());
    assert_eq!(
        checkout.names(".co-").len(),
        1 + EVERY_JOB.len(),
        "no staging folder stays, beside the notes"
    );

    checkout.act(&[TABLE]);
    let ran = checkout.update(&[]);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(
        (checkout.current(), checkout.acts(&two)),
        (format!("co-{two}"), good)
    );
}

/// A pin that goes back brings a binary that can't be asked. Break: put the folder there unread for it.
#[test]
fn acts_are_read_for_a_binary_that_has_no_command_for_it() {
    let checkout = Checkout::open();
    let tree = checkout.tree();
    checkout.act(&[("acts.toml", "[act]\nmerge = \"nobody\"\n", 0o644)]);
    let ran = checkout.update(&[("UNCHECKED", "1")]);
    assert_eq!(ran.stopped(), Some(Step::Settings), "{}", ran.err);
    assert!(ran.err.contains("[act] merge"), "{}", ran.err);

    checkout.act(&[TABLE]);
    let ran = checkout.update(&[("UNCHECKED", "1")]);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(checkout.acts(&tree).len(), 1);
}

/// A link would lead to a file that no review saw. Break: write a link's target as the file's text.
#[test]
fn a_link_among_the_acts_stops_the_update() {
    let checkout = Checkout::open();
    checkout.act(&[TABLE]);
    let link = checkout.root.join("build").join("acts").join("roll");
    symlink("/usr/bin/true", link).expect("the link");
    checkout.root.commit_paths(&["build"], "a link");
    checkout.merged();

    let ran = checkout.update(&[]);

    assert_eq!(ran.stopped(), Some(Step::Settings), "{}", ran.err);
    assert!(
        ran.err.contains("build/acts/roll is no plain file"),
        "{}",
        ran.err
    );
}

/// Break: remove files alone, and each build leaves its folder for good.
#[test]
fn the_acts_leave_with_their_binary() {
    let checkout = Checkout::open();
    let one = checkout.tree();
    checkout.act(&[TABLE]);
    checkout.update(&[]);
    let two = checkout.commit("two");
    checkout.update(&[]);
    fs::create_dir(Acts::beside(&checkout.bin.join(format!(".co-{one}"))))
        .expect("left by a killed update");
    let three = checkout.commit("three");
    checkout.update(&[]);

    assert_eq!(
        [&one, &two, &three].map(|tree| checkout.acts(tree).len()),
        [0, 1, 1]
    );
    assert_eq!(
        checkout.names(".co-").len(),
        1 + EVERY_JOB.len(),
        "beside the notes"
    );
}

/// The request that brought the page's newest commit.
const PAGE_REQUEST: &str = "https://github.com/example/page/pull/3";
/// The checks of a request whose tests all passed.
const PASSED: [&str; 2] = ["ci", "browsers"];

/// A main checkout whose settings name a page, and that page's repository.
struct Paged {
    checkout: Checkout,
    /// The folder of GitHub's repositories.
    pages: PathBuf,
}

impl Paged {
    /// The page's repository.
    const REPO: &str = "example/page";

    fn open() -> Paged {
        let checkout = Checkout::open();
        let folder = checkout._folder.path();
        folder.join("tools").join("git").script(PAGES).expect("git");
        let pages = folder.join("pages");
        let paged = Paged { checkout, pages };
        fs::create_dir_all(paged.repo().join("page")).expect("the page's folder");
        paged.repo().init("main");
        paged
    }

    fn repo(&self) -> PathBuf {
        self.pages.join(Paged::REPO)
    }

    /// Commits `text` as the page's list, and a file in a folder of its own.
    fn draw(&self, text: &str) -> String {
        let page = self.repo().join("page");
        fs::create_dir_all(page.join("shared")).expect("a folder");
        fs::write(page.join("shared").join("a.js"), "a").expect("a file");
        fs::write(page.join("page.json"), text).expect("the list");
        fs::write(self.repo().join("README.md"), "no part of the page").expect("a file");
        self.repo().commit_all(text)
    }

    /// Names `rev` of the page in the settings.
    fn name(&self, rev: &str) {
        let text = format!("repository = \"{}\"\ncommit = \"{rev}\"\n", Paged::REPO);
        fs::write(self.checkout.root.join("build").join("web.toml"), text)
            .expect("the settings");
        self.checkout.root.commit_paths(&["build"], "the page");
        self.checkout.merged();
    }

    /// The files of `rev`.
    fn tree(&self, rev: &str) -> Sha {
        sha(&self.repo().run(&["rev-parse", &format!("{rev}^{{tree}}")]))
    }

    /// `github` says that a request brought `rev`, whose head had the same files and passed `checks`.
    fn brings(&self, github: &mut FakeGitHub, rev: &str, checks: &[&str]) {
        let pr: PullRequestRef = PAGE_REQUEST.parse().expect("a link");
        let mut ci = ci_at(rev, None, "page", "main");
        let passed = |name: &&str| HeadCheck {
            name: (*name).to_owned(),
            stands: CheckStands::Ended {
                outcome: Some(Outcome::Passed),
                started: None,
                ended: None,
            },
        };
        ci.checks = checks.iter().map(passed).collect();
        github.ci.insert(pr.to_string(), ci);
        let landed = Landed {
            commit: sha(rev),
            tree: self.tree(rev),
            parent: Some(sha(rev)),
            pr: Some(pr),
        };
        let repo = Paged::REPO.to_owned();
        github
            .holds
            .insert((repo.clone(), rev.to_owned(), rev.to_owned()));
        github.merged_in.entry(repo).or_default().push(landed);
    }

    /// An update with `vars` set, where GitHub says that `proven` is on the page's main with its checks passed.
    fn update(&self, vars: &[(&str, &str)], proven: &[&str]) -> Ran {
        self.update_by(vars, &self.github(proven))
    }

    /// The same, with all that GitHub says.
    fn update_by(&self, vars: &[(&str, &str)], github: &FakeGitHub) -> Ran {
        let checkout = &self.checkout;
        let env = self.env(vars);
        let heard = Heard {
            launches: checkout.launches.clone(),
            deaf: false,
            failures: Mutex::new(Vec::new()),
            took: None,
            serving: None,
            full: None,
            lands: None,
        };
        checkout.update_by(&env, &heard, 0, github)
    }

    /// The checkout's environment with `vars`, where GitHub's repositories are folders.
    fn env(&self, vars: &[(&str, &str)]) -> Env {
        let mut env = self.checkout.env.clone();
        let pages = [("PAGES", self.pages.as_os_str())].into_iter();
        for (name, value) in
            pages.chain(vars.iter().map(|&(name, value)| (name, value.as_ref())))
        {
            env.0.insert(OsString::from(name), value.to_owned());
        }
        env
    }

    /// GitHub, which says that `proven` is on the page's main with its checks passed.
    fn github(&self, proven: &[&str]) -> FakeGitHub {
        let mut github = FakeGitHub::cloned(self.repo());
        for rev in proven {
            let run = ActionsRun {
                head_repo: Paged::REPO.to_owned(),
                ..checked(rev)
            };
            let at = Paged::REPO.to_owned();
            github
                .holds
                .insert((at.clone(), (*rev).to_owned(), "main".to_owned()));
            github.attempts.insert((at.clone(), run.id), run.jobs());
            github
                .head_runs_at
                .insert((at, (*rev).to_owned()), vec![run]);
        }
        github
    }

    /// The folder that `tree`'s page stands in, and its list; none without a page.
    fn serves(&self, tree: &Tree) -> Option<(String, String)> {
        let link = self.checkout.bin.join(format!("co-{tree}.web"));
        let folder = fs::read_link(&link).if_there().expect("a link or none")?;
        let list = fs::read_to_string(link.join("page.json")).expect("the page's list");
        Some((folder.display().to_string(), list))
    }
}

/// Each program finds the page that the settings name beside it, though the page is fetched once; a new page restarts
/// its server alone. Breaks, each in turn: link a page only when it was fetched; mark every job for a page; leave the
/// link that no settings name; remove the folder of a page that the program before still has.
#[test]
fn the_page_that_the_settings_name_is_laid_beside_each_program() {
    let paged = Paged::open();
    let checkout = &paged.checkout;
    let (first, second) = (paged.draw("first"), paged.draw("second"));
    let laid = |rev: &str, list: &str| Some((format!("web-{rev}"), list.to_owned()));
    let one = checkout.tree();
    paged.name(&first);
    let ran = paged.update(&[], &[&first]);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(paged.serves(&one), laid(&first, "first"));
    let folder = checkout.bin.join(format!("web-{first}"));
    assert_eq!(
        fs::read_to_string(folder.join("shared").join("a.js")).expect("a file"),
        "a"
    );
    assert_eq!(
        fs::read_dir(&folder).expect("the page").count(),
        2,
        "the page alone"
    );

    let two = checkout.commit("two");
    let ran = paged.update(&[], &[]);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(
        paged.serves(&two),
        laid(&first, "first"),
        "nobody asked GitHub again"
    );

    paged.name(&second);
    let ran = paged.update(&[("LOADED", "1")], &[&second]);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(
        (paged.serves(&one), paged.serves(&two)),
        (laid(&first, "first"), laid(&second, "second"))
    );
    assert_eq!(checkout.kicks(), [Job::Page.kickstart()]);

    let three = checkout.commit("three");
    paged.update(&[], &[]);
    assert_eq!(checkout.names("web-"), [format!("web-{second}")].into());

    checkout.git(&["rm", "-qf", "build/web.toml"]);
    checkout.git(&["commit", "-qm", "no page"]);
    checkout.merged();
    let ran = paged.update(&[("LOADED", "1")], &[]);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(paged.serves(&three), None);
    assert_eq!(
        checkout.kicks(),
        [Job::Page.kickstart(), Job::Page.kickstart()]
    );
}

/// Whatever is wrong with a page, the program and the page of before go on serving. Breaks, each in turn: prove
/// nothing; link the folder before the program read it; write a link's target as a file; fetch without `fsckObjects`.
#[test]
fn a_page_that_cannot_be_served_leaves_the_one_before() {
    let paged = Paged::open();
    let checkout = &paged.checkout;
    let repo = paged.repo();
    let good = paged.draw("good");
    let one = checkout.tree();
    paged.name(&good);
    assert_eq!(paged.update(&[], &[&good]).stopped(), None);
    let stands = paged.serves(&one);
    assert!(stands.is_some());

    let unproven = paged.draw("unproven");
    let unread = paged.draw("unread");
    symlink("/usr/bin/true", repo.join("page").join("roll.js")).expect("a link");
    let linked = paged.draw("linked");
    let list = repo.run(&["rev-parse", &format!("{good}:page/page.json")]);
    let planted = |entries: &str| {
        let file = repo.join("entries");
        fs::write(&file, entries).expect("the entries");
        let made = Command::new("git")
            .arg("mktree")
            .arg("--missing")
            .current_dir(&repo)
            .stdin(fs::File::open(&file).expect("the entries"))
            .output()
            .expect("git runs");
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
        String::from_utf8(made.stdout)
            .expect("an id")
            .trim()
            .to_owned()
    };
    let page = |entries: &str| {
        let root = planted(&format!("040000 tree {}\tpage\n", planted(entries)));
        repo.run(&["commit-tree", "-m", "planted", &root])
    };
    let submodule = page(&format!(
        "160000 commit {good}\tother\n100644 blob {list}\tpage.json\n"
    ));
    let above = planted(&format!("100644 blob {list}\tout.js\n"));
    let above = page(&format!(
        "040000 tree {above}\t..\n100644 blob {list}\tpage.json\n"
    ));

    let two = checkout.commit("two");
    for (rev, proven, why) in [
        (&unproven, vec![], "has no run of"),
        (&unread, vec![unread.as_str()], "settings web"),
        (
            &linked,
            vec![linked.as_str()],
            "page/roll.js is no plain file",
        ),
        (
            &submodule,
            vec![submodule.as_str()],
            "page/other is no plain file",
        ),
        (&above, vec![above.as_str()], "was not fetched"),
    ] {
        paged.name(rev);
        let ran = paged.update(&[("LOADED", "1")], &proven);
        assert_eq!(ran.told(), [two.failed(Step::Page)], "{why}: {}", ran.err);
        assert!(ran.err.contains(why), "{why}: {}", ran.err);
        assert_eq!(checkout.current(), format!("co-{one}"));
        assert_eq!(
            (paged.serves(&one), paged.serves(&two)),
            (stands.clone(), None)
        );
        assert_eq!(checkout.names(".web-"), BTreeSet::new(), "{why}");
    }
    assert_eq!(checkout.kicks(), Vec::<String>::new());
    assert!(!checkout.bin.join("out.js").exists());
}

/// Break: ask for the checks on main alone of the page that is laid.
#[test]
fn an_update_lays_a_page_whose_tests_passed_before_its_merge() {
    let paged = Paged::open();
    let checkout = &paged.checkout;
    let page = paged.draw("one");
    paged.name(&page);
    let update = |checks: &[&str]| {
        let mut github = paged.github(&[]);
        let main = "main".to_owned();
        github
            .holds
            .insert((Paged::REPO.to_owned(), page.clone(), main));
        paged.brings(&mut github, &page, checks);
        paged.update_by(&[("LOADED", "1")], &github)
    };
    let waits = update(&["ci"]);
    assert!(
        waits.err.contains("`browsers` has not passed"),
        "{}",
        waits.err
    );

    let ran = update(&PASSED);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    let laid = Some((format!("web-{page}"), "one".to_owned()));
    assert_eq!(paged.serves(&checkout.tree()), laid);
}

/// A page whose server does not answer with it goes, the one before stands again, and later updates leave it away until
/// the settings name another. Breaks, each in turn: ask nobody; leave the link where it is; restart the server once
/// alone; forget which page was put back; take a server that names no commit for one that failed.
#[test]
fn a_page_that_does_not_answer_gives_way_to_the_one_before() {
    let paged = Paged::open();
    let checkout = &paged.checkout;
    let (good, bad, next) = (paged.draw("good"), paged.draw("bad"), paged.draw("next"));
    let laid = |rev: &str, list: &str| Some((format!("web-{rev}"), list.to_owned()));
    let loaded = [("LOADED", "1")];
    let says = |served: Option<Served>| *checkout.says.lock().whole() = served;
    let one = checkout.tree();
    paged.name(&good);
    assert_eq!(paged.update(&[], &[&good]).stopped(), None);

    paged.name(&bad);
    for (served, why) in [
        (Served::Nobody, "nobody answers".to_owned()),
        (
            Served::Commit(good.parse().expect("a commit")),
            format!("it serves {good}"),
        ),
    ] {
        fs::remove_file(checkout.bin.join(".co-page-put-back"))
            .if_there()
            .expect("none or gone");
        let before = checkout.kicks().len();
        says(Some(served));
        let ran = paged.update(&loaded, &[&bad]);
        assert_eq!(
            ran.told(),
            [one.failed(Step::PutBack)],
            "{why}: {}",
            ran.err
        );
        assert!(ran.err.contains(&why), "{why}: {}", ran.err);
        assert_eq!(paged.serves(&one), laid(&good, "good"), "{why}");
        let page = Job::Page.kickstart();
        assert_eq!(checkout.kicks()[before..], [page.clone(), page], "{why}");
    }

    let kicks = checkout.kicks();
    let ran = paged.update(&loaded, &[&bad]);
    assert_eq!(
        (ran.stopped(), checkout.kicks()),
        (None, kicks),
        "{}",
        ran.err
    );
    says(None);
    let two = checkout.commit("two");
    let ran = paged.update(&loaded, &[&bad]);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(
        paged.serves(&two),
        laid(&good, "good"),
        "a new program has the page that stood"
    );

    paged.name(&next);
    says(Some(Served::Unnamed));
    let ran = paged.update(&loaded, &[&next]);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert!(ran.err.contains("names no commit"), "{}", ran.err);
    assert_eq!(paged.serves(&two), laid(&next, "next"));
}

/// An update that ends before the page's server answered is followed by one that restarts it, asks and puts back the
/// page before. Break: ask only for a page that this update laid.
#[test]
fn the_update_after_one_that_ended_early_asks_for_the_page() {
    let paged = Paged::open();
    let checkout = &paged.checkout;
    let (good, bad) = (paged.draw("good"), paged.draw("bad"));
    let loaded = [("LOADED", "1")];
    let one = checkout.tree();
    paged.name(&good);
    assert_eq!(paged.update(&loaded, &[&good]).stopped(), None);
    paged.name(&bad);
    checkout.ends.store(true, Ordering::SeqCst);
    let ended = thread::scope(|scope| {
        scope
            .spawn(|| paged.update(&loaded, &[&bad]))
            .join()
            .is_err()
    });
    assert!(ended);
    checkout.ends.store(false, Ordering::SeqCst);
    assert_eq!(
        paged.serves(&one),
        Some((format!("web-{bad}"), "bad".to_owned()))
    );

    *checkout.says.lock().whole() = Some(Served::Nobody);
    let ran = paged.update(&loaded, &[&bad]);

    assert_eq!(ran.told(), [one.failed(Step::PutBack)], "{}", ran.err);
    assert_eq!(
        paged.serves(&one),
        Some((format!("web-{good}"), "good".to_owned()))
    );
    let kicks = checkout.kicks();
    let ran = paged.update(&loaded, &[&bad]);
    assert_eq!(
        (ran.stopped(), checkout.kicks()),
        (None, kicks),
        "{}",
        ran.err
    );
}

/// A page before that the program no longer reads is not put back: the managers hear that the owner may have none, and
/// the next update asks again. Break: put it back unread.
#[test]
fn a_page_before_that_the_program_does_not_read_is_not_put_back() {
    let paged = Paged::open();
    let checkout = &paged.checkout;
    let (old, new) = (paged.draw("old"), paged.draw("new"));
    let loaded = [("LOADED", "1")];
    let one = checkout.tree();
    let stands = Some((format!("web-{new}"), "new".to_owned()));
    paged.name(&old);
    assert_eq!(paged.update(&loaded, &[&old]).stopped(), None);
    let list = checkout.bin.join(format!("web-{old}")).join("page.json");
    fs::write(list, "unread").expect("a list from before");
    paged.name(&new);

    *checkout.says.lock().whole() = Some(Served::Nobody);
    let ran = paged.update(&loaded, &[&new]);
    assert_eq!(ran.told(), [one.failed(Step::Unanswered)], "{}", ran.err);
    assert_eq!(paged.serves(&one), stands);
    *checkout.says.lock().whole() = None;
    let kicks = checkout.kicks().len();
    let ran = paged.update(&loaded, &[&new]);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(
        checkout.kicks()[kicks..],
        [Job::Page.kickstart()],
        "it is asked once more"
    );
    assert_eq!(paged.serves(&one), stands);
}

/// A pin that goes back brings a program that knows no page. Break: lay it all the same, unread.
#[test]
fn a_program_that_knows_no_page_gets_none() {
    let paged = Paged::open();
    let rev = paged.draw("a page");
    paged.name(&rev);
    let ran = paged.update(&[("UNCHECKED", "1")], &[&rev]);
    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(paged.serves(&paged.checkout.tree()), None);
}

/// Break: name the binary by `build/rust` alone, and changed settings build nothing. Break: hand cargo the checkout's
/// file, and an edit during the build is compiled in.
#[test]
fn changed_settings_are_built_from_their_commit() {
    let checkout = Checkout::open();
    checkout.update(&[]);
    assert_eq!(checkout.settings(), "one");

    let two = checkout.settle("two");
    let ran = checkout.update(&[
        ("CO_SETTINGS", "/a/file/of/the/callers"),
        ("CO_BUILD", "/a/folder/of/the/callers"),
    ]);

    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(checkout.serves(), format!("built {two}"));
    assert_eq!(checkout.settings(), "two");
    assert_eq!(checkout.tables(), checkout.root.join("build"));

    checkout.settle("three");
    let during = checkout.update(&[("EDIT", "1")]);
    assert_eq!(during.stopped(), Some(Step::Uncommitted), "{}", during.err);
    assert_eq!(checkout.settings(), "three", "the build read the commit's");

    let edited = checkout.update(&[]);
    assert_eq!(edited.stopped(), Some(Step::Uncommitted), "{}", edited.err);
    assert_eq!(checkout.serves(), format!("built {two}"));
}

/// Break: leave out the ancestor check, and a commit no pull request holds becomes the co of every member.
#[test]
fn refuses_a_commit_origin_s_main_lacks() {
    let checkout = Checkout::open();
    let merged = checkout.tree();
    checkout.update(&[]);
    fs::write(
        checkout.root.join("build").join("rust").join("lib.rs"),
        "local",
    )
    .expect("the file");
    checkout.git(&["commit", "-qam", "local"]);

    let ran = checkout.update(&[]);

    assert_eq!(ran.told(), [checkout.tree().failed(Step::OffMain)]);
    assert!(
        ran.err.contains("HEAD is not in refs/remotes/origin/main"),
        "{}",
        ran.err
    );
    assert_eq!(checkout.serves(), format!("built {merged}"));

    checkout.merged();
    assert_eq!(checkout.update(&[]).stopped(), None);
}

/// The suite runs this again as a program of such a company, whose checkout has another main of an `origin`. Break: ask
/// origin's main whether it holds HEAD.
#[test]
fn a_company_without_a_remote_serves_what_its_own_main_holds() {
    if remote() {
        let alone = Renamed::alone().expect("the company");
        let test = "a_company_without_a_remote_serves_what_its_own_main_holds";
        return alone.passes(&[test]).expect("its suite");
    }
    let checkout = Checkout::open();
    checkout.git(&["switch", "-q", "-c", &MAIN]);
    fs::write(checkout.root.join("build/rust/lib.rs"), "local").expect("the file");
    checkout.git(&["commit", "-qam", "local"]);

    let ran = checkout.update(&[]);

    assert_eq!(ran.stopped(), None, "{}", ran.err);
    assert_eq!(checkout.serves(), format!("built {}", checkout.tree()));
}

/// Break: read every exit of git but 0 as a HEAD that origin's main lacks.
#[test]
fn a_history_git_cannot_read_is_no_head_off_main() {
    let checkout = Checkout::open();
    let served = checkout.tree();
    checkout.update(&[]);
    let head = checkout.root.head();
    let [lost, tip] = ["lost", "tip"].map(|text| {
        checkout.commit(text);
        checkout.root.head()
    });
    checkout.git(&["reset", "-q", "--hard", &head]);
    checkout.git(&["update-ref", "refs/remotes/origin/main", &tip]);
    let (folder, file) = lost.split_at(2);
    fs::remove_file(checkout.root.join(".git/objects").join(folder).join(file))
        .expect("the commit goes");

    let ran = checkout.update(&[]);

    assert!(
        ran.err
            .contains("git cannot tell whether HEAD is in refs/remotes/origin/main"),
        "{}",
        ran.err
    );
    assert_eq!(checkout.serves(), format!("built {served}"));
}

#[test]
fn refuses_off_main() {
    let checkout = Checkout::open();
    checkout.git(&["checkout", "-q", "-b", "side"]);

    let side = checkout.update(&[]);

    assert_eq!(side.told(), [checkout.tree().failed(Step::OffMain)]);
    assert!(side.err.contains("on side, not main"), "{}", side.err);
    checkout.git(&["checkout", "-q", "--detach"]);
    let detached = checkout.update(&[]);
    assert!(
        detached.err.contains("on a detached HEAD, not main"),
        "{}",
        detached.err
    );
    assert!(!checkout.bin.join("co-current").exists());
}

#[test]
fn every_job_keeps_a_marker_until_it_restarted() {
    let checkout = Checkout::open();

    checkout.update(&[("LOADED", "1"), ("KICK_FAILS", &Job::Slack.to_string())]);

    assert_eq!(checkout.markers(), [".co-restart-slack".to_owned()].into());
    checkout.update(&[]);
    assert_eq!(
        checkout.markers(),
        BTreeSet::new(),
        "an unloaded job needs no restart"
    );
}

/// Secrets that holds none and counts the texts it checks: one per log tail read.
#[derive(Default)]
struct Counted(AtomicUsize);

impl Secrets for Counted {
    fn secret(&self, _: &str) -> Option<String> {
        self.0.fetch_add(1, Ordering::Relaxed);
        None
    }
}

/// The daemon's side: its mailroom, a store hiring two managers and a developer, its home with the update log, and
/// its own folder.
struct Office {
    _folder: TempDir,
    home: Home,
    state: PathBuf,
    room: Arc<Room>,
    store: Arc<Store>,
}

/// Two managers and a developer.
static STAFF: LazyLock<String> = LazyLock::new(|| {
    [
        hired(
            "2026-12-17T10:00:00+00:00",
            "local_m1",
            "manager-1",
            "manager",
        ),
        hired(
            "2026-12-17T10:00:00+00:00",
            "local_m2",
            "manager-2",
            "manager",
        ),
        hired(
            "2026-12-17T10:00:00+00:00",
            "local_dev",
            "dev-1",
            "developer",
        ),
    ]
    .map(|line| line + "\n")
    .concat()
});

impl Office {
    fn open() -> Office {
        let folder = tempfile::tempdir().expect("a folder");
        let tasks = folder.path().join("tasks");
        fs::create_dir_all(tasks.join("staff")).expect("the staff folder");
        fs::write(tasks.join("staff").join("events.jsonl"), &*STAFF).expect("the staff");
        let state = folder.path().join("state");
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let at: At = AT.parse().expect("a moment");
        let mailroom =
            Mailroom::start(&state.join("messages"), &history, at).expect("a start");
        Office {
            home: Home::at(folder.path().join("home")),
            state,
            room: Arc::new(Room::of(mailroom)),
            store: Arc::new(Store::folder(tasks)),
            _folder: folder,
        }
    }

    /// The route's handler, as a daemon starting now makes it.
    fn managers(&self) -> Managers {
        self.managers_checking(Arc::new(Planted))
    }

    /// [`Office::managers`] checking each log tail for a credential with `secrets`.
    fn managers_checking(&self, secrets: Arc<dyn Secrets>) -> Managers {
        let sending = Sending {
            room: Arc::clone(&self.room),
            staff: Arc::clone(self.store.reading()) as Arc<_>,
            secrets,
            settlements: Arc::new(OpenPrs),
            hearing: Arc::new(Unasked),
            clock: Arc::new(Stopped),
            settings: settings(StaffLimits::default()),
        };
        Managers::of(&sending, &self.home, &self.state)
    }

    /// Writes the update log.
    fn log(&self, text: &str) -> PathBuf {
        let log = self.home.work().join("co-update").join("update.log");
        fs::create_dir_all(log.parent().expect("its folder")).expect("the log's folder");
        fs::write(&log, text).expect("the log");
        log
    }

    /// The messages `member` got.
    fn inbox(&self, member: &str) -> Vec<Sent> {
        let written = self.room.read(|mailroom| mailroom.written());
        written.messages(member).expect("the log")
    }
}

#[test]
fn a_failure_tells_each_manager_once_until_its_tree_or_step_changes() {
    let office = Office::open();
    let managers = office.managers();
    let x: Tree = "1".repeat(40).parse().expect("a tree");
    let y: Tree = "2".repeat(40).parse().expect("a tree");

    let told = [
        managers.tell(&x.failed(Step::Build)),
        managers.tell(&x.failed(Step::Build)),
        managers.tell(&x.failed(Step::Disk)),
        managers.tell(&y.failed(Step::Disk)),
    ];

    assert_eq!(
        told.map(|told| told.expect("an answer")),
        [Told::Now, Told::Before, Told::Now, Told::Now]
    );
    for manager in ["local_m1", "local_m2"] {
        let inbox = office.inbox(manager);
        let texts: Vec<&str> = inbox
            .iter()
            .map(|sent| sent.text.lines().next().unwrap_or_default())
            .collect();
        assert_eq!(
            texts,
            [
                format!(
                    "co update: the build of co at {x} failed; co-current still serves"
                ),
                format!(
                    "co update: the disk has under the free space a build of co at {x} needs; co-current still serves"
                ),
                format!(
                    "co update: the disk has under the free space a build of co at {y} needs; co-current still serves"
                ),
            ],
            "{manager}"
        );
        assert!(
            inbox
                .iter()
                .all(|sent| sent.sender == WATCHER && !sent.notice),
            "{inbox:?}"
        );
    }
    assert_eq!(office.inbox("local_dev"), []);
}

/// The failure told last is answered before the log is read, as each merge on main repeats it. Break: `Managers::tell`
/// reads the log's tail before it compares the failure with the one told last.
#[test]
fn the_failure_told_last_reads_no_log() {
    let office = Office::open();
    office.log("cargo: building\n");
    let checked = Arc::new(Counted::default());
    let managers = office.managers_checking(checked.clone());
    let x: Tree = "1".repeat(40).parse().expect("a tree");

    let told = [Step::Build, Step::Build]
        .map(|step| managers.tell(&x.failed(step)).expect("an answer"));

    assert_eq!(told, [Told::Now, Told::Before]);
    assert_eq!(checked.0.load(Ordering::Relaxed), 1);
}

#[test]
fn the_failure_told_last_outlasts_a_daemon_restart() {
    let office = Office::open();
    let x: Tree = "1".repeat(40).parse().expect("a tree");
    office
        .managers()
        .tell(&x.failed(Step::Build))
        .expect("told");

    let again = office.managers().tell(&x.failed(Step::Build));

    assert_eq!(again.expect("an answer"), Told::Before);
    assert_eq!(office.inbox("local_m1").len(), 1);
}

#[test]
fn the_message_carries_the_update_log_s_last_ten_lines() {
    let office = Office::open();
    let log = office.log(&(1..=12).map(|n| format!("line {n}\n")).collect::<String>());
    let x: Tree = "1".repeat(40).parse().expect("a tree");

    office
        .managers()
        .tell(&x.failed(Step::Build))
        .expect("told");

    let [sent] = office.inbox("local_m1").try_into().expect("one message");
    let lines = (3..=12)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        sent.text,
        format!(
            "co update: the build of co at {x} failed; co-current still serves\n\nThe last lines of {}:\n{lines}",
            log.display()
        )
    );
}

#[test]
fn a_log_tail_holding_a_credential_is_left_out() {
    let office = Office::open();
    office.log("cargo: building\nGH_TOKEN=ghp_planted\n");
    let x: Tree = "1".repeat(40).parse().expect("a tree");

    office
        .managers()
        .tell(&x.failed(Step::Build))
        .expect("told");

    let [sent] = office.inbox("local_m1").try_into().expect("one message");
    assert!(!sent.text.contains("ghp_planted"), "{}", sent.text);
    assert!(
        sent.text.ends_with("(left out: they hold a credential)"),
        "{}",
        sent.text
    );
}

/// `update.failed` asked with words of the caller's own.
struct Worded;

/// A failure with a text field.
#[derive(Serialize, Deserialize)]
struct WordedFailure {
    tree: Option<Tree>,
    step: Step,
    text: String,
}

impl Route for Worded {
    const NAME: &'static str = FailedRoute::NAME;
    type Ask = WordedFailure;
    type Answer = Told;
}

/// The origin of a checkout that names a page, where requests are opened and merged.
struct Origin {
    paged: Paged,
    folder: PathBuf,
    /// The page's commits, oldest first; the main checkout names the first.
    pages: Vec<String>,
    /// The commits of the page whose checks passed.
    passed: Vec<usize>,
    /// The checks that passed on the request of the newest one.
    checked: &'static [&'static str],
    /// The branch and text of each request.
    requests: Mutex<Vec<(String, String)>>,
    /// Whether the requests have their approvals.
    approved: bool,
    /// The row that they are for.
    row: Option<Subtask>,
}

/// A request that a double is offered.
trait Drafted {
    /// What a double keeps of it: refused where the call would open it to its reviewers, or where its text lets it be
    /// held for the requests that are ready beside it, by the rules of `co gh-app`.
    fn drafted(&self) -> Result<(String, String), Refusal>;
}

impl Drafted for Offer<'_> {
    fn drafted(&self) -> Result<(String, String), Refusal> {
        assert_eq!(self.repo.as_str(), &*REPOSITORY);
        let shim = Shim {
            real: "/nowhere/gh",
            env: &Env::default(),
            cwd: "/",
            public: None,
            acts: &Acts::read(Path::new("/nowhere"), true),
        };
        let (opening, _) = shim
            .opening(&self.call(), None, &mut io::empty())
            .map_err(|e| Refusal::new(e.to_string()))?;
        match opening {
            Some(Opening {
                kind: OpeningKind::Drafted,
                ..
            }) => {}
            other => {
                return Err(Refusal::new(format!(
                    "a pull request starts as a draft: {other:?}"
                )))
            }
        }
        let change = Change {
            own: None,
            branch: Some(self.branch),
            files: &[],
            text: self.body,
        };
        assert!(change.brings_version(), "{}: nothing joins it", self.branch);
        Ok((self.branch.to_owned(), self.body.to_owned()))
    }
}

/// A request that a double opened.
trait Linked {
    /// What `co pr link` prints of it for `row`.
    fn linked(&self, row: &Subtask) -> String;
}

impl Linked for Offered<'_> {
    fn linked(&self, row: &Subtask) -> String {
        let Offered { pr, branch, head } = self;
        format!(
            "{pr} at {head} of {branch} is for {row}. left: Where does the old name still stand?\n"
        )
    }
}

impl Requests for Origin {
    fn visibility(&self, _: &Repo) -> Result<String, Refusal> {
        unreachable!("a design alone asks it")
    }

    fn open(&self, offer: &Offer<'_>) -> Result<PullRequestRef, Refusal> {
        let mut requests = self.requests.lock().whole();
        requests.push(offer.drafted()?);
        Ok(Origin::link(requests.len()))
    }

    fn link(&self, offered: &Offered<'_>, row: &Subtask) -> Result<String, Refusal> {
        Ok(offered.linked(row))
    }

    fn merge(&self, pr: &PullRequestRef, head: &Sha) -> Result<(), Refusal> {
        if !self.approved {
            return Err(Refusal::new(format!("{pr} waits for an approval")));
        }
        self.folder
            .run(&["update-ref", "refs/heads/main", head.as_str()]);
        Ok(())
    }

    fn close(&self, _: &PullRequestRef, _: &str) -> Result<(), Refusal> {
        unreachable!("the page closes none")
    }
}

impl Origin {
    fn link(number: usize) -> PullRequestRef {
        let link = format!("https://github.com/{}/pull/{number}", REPOSITORY);
        link.parse().expect("a link")
    }

    /// One whose page has three commits, the last with no passed checks.
    fn open() -> Origin {
        let paged = Paged::open();
        let pages: Vec<_> = ["one", "two", "three"].map(|text| paged.draw(text)).into();
        paged.name(&pages[0]);
        let main = &paged.checkout;
        let folder = paged.pages.join(&*REPOSITORY);
        fs::create_dir_all(folder.parent().expect("an owner's folder"))
            .expect("the owner's folder");
        main.root.copy_to(&folder);
        let address = format!("https://github.com/{}", REPOSITORY);
        main.git(&["remote", "add", "origin", &address]);
        let instead = format!("url.{}.insteadOf", folder.display());
        main.git(&["config", &instead, &address]);
        Origin {
            paged,
            folder,
            pages,
            passed: vec![0, 1],
            requests: Mutex::default(),
            checked: &[],
            approved: false,
            row: None,
        }
    }

    /// `co page live`: what it prints, or why it stopped.
    fn live(&self) -> Result<String, Refusal> {
        let passed: Vec<_> = self
            .passed
            .iter()
            .map(|&page| self.pages[page].as_str())
            .collect();
        let mut github = self.paged.github(&passed);
        let landed = self.pages.iter().rev().map(|page| Landed {
            commit: sha(page),
            tree: self.paged.tree(page),
            parent: None,
            pr: None,
        });
        github
            .merged_in
            .insert(Paged::REPO.to_owned(), landed.skip(1).collect());
        let newest = self.pages.last().expect("a page");
        self.paged.brings(&mut github, newest, self.checked);
        let landed = github.merged_in.get_mut(Paged::REPO).expect("the commits");
        landed.rotate_right(1);
        for (at, (branch, _)) in self.requests.lock().whole().iter().enumerate() {
            let head = self.folder.run(&["rev-parse", branch]);
            let link = Origin::link(at + 1);
            let request = PullRequest {
                head_branch: branch.clone(),
                ..opened(link.clone(), head)
            };
            github.prs.insert(link.to_string(), request);
        }
        let folder = self.folder.display().to_string();
        let env = self.paged.env(&[
            ("GIT_AUTHOR_NAME", "t"),
            ("GIT_AUTHOR_EMAIL", "t@t"),
            ("GIT_COMMITTER_NAME", "t"),
            ("GIT_COMMITTER_EMAIL", "t@t"),
            (NAMED, &folder),
        ]);
        let live = Live {
            main: self.paged.checkout.root.clone(),
            env: &env,
            github: &github,
            requests: self,
            page: &self.paged.checkout,
            row: self.row.clone(),
        };
        let mut out = Vec::new();
        live.run(&mut out)?;
        Ok(String::from_utf8(out).expect("its output"))
    }

    /// Commits a change of each of `files` of `build/`.
    fn settings(&self, files: &[&str]) {
        for file in files {
            fs::write(self.folder.join("build").join(file), "two").expect("the settings");
        }
        self.folder.commit_all("other settings");
    }

    /// The commit of the main checkout, and what is not committed there.
    fn main(&self) -> (String, String) {
        let git = |args| self.paged.checkout.git(args);
        (git(&["rev-parse", "HEAD"]), git(&["status", "--porcelain"]))
    }
}

/// The page's newest commit whose checks passed gets a request that changes the one line which names it, and a newer
/// one whose checks have not is named. With the approvals in, the same command merges the request, pulls it and hears the
/// server; once more, it opens nothing. Break: take the newest commit without a look at its checks.
#[test]
fn a_page_goes_live_once_its_request_has_its_approvals() {
    let mut origin = Origin::open();
    let before = origin.main();
    let [one, two, three] = [0, 1, 2].map(|page| origin.pages[page].clone());
    let branch = format!("page-{}", two.short_sha());

    let opened = origin.live().expect("a request");
    let waits = origin.live().expect_err("an approval is missing");

    let link = Origin::link(1);
    assert!(
        opened.contains(&format!("passed over: example/page@{three} has no run")),
        "{opened}"
    );
    assert!(
        opened.contains(&format!("{link} names example/page@{two}\n")),
        "{opened}"
    );
    assert_eq!(waits, Refusal::new(format!("{link} waits for an approval")));
    assert_eq!(origin.main(), before, "nothing moves in the main checkout");
    let requests = origin.requests.lock().whole().clone();
    let [(at, body)] = &requests[..] else {
        panic!("one request: {requests:?}")
    };
    assert_eq!(*at, branch);
    assert!(
        body.contains(&two) && body.contains(&one) && !body.contains(&three),
        "{body}"
    );
    let changed = origin
        .folder
        .run(&["diff", "--numstat", &format!("main..{branch}")]);
    assert_eq!(changed, "1\t1\tbuild/web.toml");
    let message = origin.folder.run(&["log", "-1", "--format=%B", &branch]);
    assert!(message.ends_with("Signed-off-by: t <t@t>"), "{message}");

    origin.approved = true;
    let live = origin.live().expect("live");
    let head = origin.folder.run(&["rev-parse", &branch]);
    let done = format!("merged {link}\npulled {head}\nlive: example/page@{two}\n");
    assert!(live.ends_with(&done), "{live}");
    assert_eq!(origin.main(), (head, String::new()));
    let again = origin.live().expect("live already");
    assert!(
        again.ends_with(&format!("live: example/page@{two}\n"))
            && !again.contains("pulled"),
        "{again}"
    );
    assert_eq!(origin.requests.lock().whole().len(), 1);
}

/// The page's newest commit goes live before its checks on main have ended, where they passed on its files before the merge.
/// Breaks, each in turn: ask for those on main alone; or leave out of the request on what the commit is proven.
#[test]
fn a_page_goes_live_at_once_where_its_tests_passed_before_the_merge() {
    let origin = Origin::open();
    let [two, three] = [1, 2].map(|page| origin.pages[page].clone());
    let unproven = origin.live().expect("a request");
    assert!(
        unproven.contains(&format!("passed over: example/page@{three} has no run")),
        "{unproven}"
    );
    assert!(
        unproven.contains(&format!("names example/page@{two}\n")),
        "{unproven}"
    );

    drop(origin);
    let mut origin = Origin::open();
    let three = origin.pages[2].clone();
    origin.checked = &PASSED;
    let opened = origin.live().expect("a request");
    assert!(
        opened.contains(&format!("names example/page@{three}\n")),
        "{opened}"
    );
    let requests = origin.requests.lock().whole().clone();
    let body = &requests[0].1;
    let stands =
        format!("before the merge on the same files, at the head of {PAGE_REQUEST}");
    assert!(body.contains(&stands), "{body}");
    assert!(
        body.contains("`co page live` after it bring the page before back"),
        "{body}"
    );
    origin.approved = true;
    let live = origin.live().expect("live");
    assert!(
        live.ends_with(&format!("live: example/page@{three}\n")),
        "{live}"
    );
}

/// A commit that changes no file of the page gets no request, and the next one that does brings it along. Breaks, each in
/// turn: ask whether any file changed; compare with the commit before alone; or say nothing of it.
#[test]
fn a_commit_that_changes_nothing_of_the_page_gets_no_request() {
    let mut origin = Origin::open();
    let one = origin.pages[0].clone();
    let repo = origin.paged.repo();
    let beside = |text: &str| {
        fs::write(repo.join("README.md"), text).expect("a file");
        repo.commit_all(text)
    };
    // The page is again as the settings name it.
    origin.paged.draw("one");
    let same = beside("other checks");
    origin.pages = vec![one.clone(), same.clone()];
    let none = origin.live().expect("nothing to bring");
    let said = format!(
        "example/page@{same} changes nothing of the page since {one}: no request\n"
    );
    assert!(none.contains(&said), "{none}");
    assert!(
        none.ends_with(&format!("live: example/page@{one}\n")),
        "{none}"
    );
    assert_eq!(*origin.requests.lock().whole(), []);

    let drawn = origin.paged.draw("four");
    let after = beside("more checks");
    origin.pages.extend([drawn.clone(), after.clone()]);
    origin.passed = vec![0, 1, 2, 3];
    let opened = origin.live().expect("a request");
    assert!(
        opened.contains(&format!("names example/page@{after}\n")),
        "{opened}"
    );
    let requests = origin.requests.lock().whole().clone();
    let body = &requests[0].1;
    assert!(body.contains(&drawn) && body.contains(&same), "{body}");
}

/// A request that waits when a newer commit's checks pass goes in first, and the newer one gets its own after it. Break:
/// look for the newest commit's request alone.
#[test]
fn a_newer_page_waits_until_the_request_before_it_is_merged() {
    let mut origin = Origin::open();
    let [two, three] = [1, 2].map(|page| origin.pages[page].clone());
    origin.live().expect("a request");
    origin.passed.push(2);
    origin.approved = true;

    let first = origin.live().expect("live");
    let second = origin.live().expect("a request");

    let done = format!(
        "live: example/page@{two}\nexample/page@{three} is newer: run `co page live` again\n"
    );
    assert!(first.ends_with(&done), "{first}");
    let link = Origin::link(2);
    assert!(
        second.contains(&format!("{link} names example/page@{three}\n")),
        "{second}"
    );
}

/// A pull that brings settings a service reads only at its start is refused with the main checkout as it was, since it
/// restarts every service; of a file read at each use it says nothing. Break: pull without a look at the other files.
#[test]
fn a_page_does_not_go_live_by_a_pull_that_brings_settings_read_at_the_start() {
    let mut origin = Origin::open();
    origin.approved = true;
    origin.settings(&["company.toml", "lanes.toml", "routing.toml"]);
    let before = origin.main();

    origin.live().expect("a request");
    let refused = origin.live().expect_err("the settings changed");

    assert!(
        refused
            .to_string()
            .contains("restarts every service: build/company.toml, build/routing.toml."),
        "{refused}"
    );
    assert_eq!(origin.main(), before);
}

/// Settings that are read at each use come with the page. Break: refuse every table of `build/`.
#[test]
fn a_page_goes_live_by_a_pull_that_brings_settings_read_at_each_use() {
    let mut origin = Origin::open();
    origin.approved = true;
    origin.settings(&["lanes.toml"]);

    origin.live().expect("a request");
    let live = origin.live().expect("live");

    assert!(
        live.ends_with(&format!("live: example/page@{}\n", origin.pages[1])),
        "{live}"
    );
}

/// A server that serves another commit after the pull is a failure that names both. Break: take any answer for the
/// page.
#[test]
fn a_page_that_the_server_put_back_is_not_live() {
    let mut origin = Origin::open();
    origin.approved = true;
    let one = origin.pages[0].clone();
    *origin.paged.checkout.says.lock().whole() = Some(Served::Commit(sha(&one)));

    origin.live().expect("a request");
    let refused = origin.live().expect_err("the page before serves");

    let told = refused.to_string();
    assert!(
        told.contains(&format!(
            "serves {one}, not example/page@{}",
            origin.pages[1]
        )),
        "{told}"
    );
}

/// A company whose main names a first version, the origin where its requests stand, and co's repository, which tags a
/// second one.
struct Versions {
    checkout: Checkout,
    /// The company's repository.
    origin: PathBuf,
    /// The first version's commit, whose program was built here, and those of 0.3.0 and 0.4.0, whose programs GitHub built.
    commits: Vec<String>,
    server: Releases,
    /// The branch and the text of each request; one that merged has no branch any more.
    requests: Mutex<Vec<(String, String)>>,
    /// Whether the requests have their approvals.
    approved: bool,
    /// Whether a request merges as one commit, not as a merge of two.
    squashes: bool,
    /// Whether GitHub has 0.3.0's commit no longer, so that it does not install.
    gone: bool,
    /// The programs that were tried.
    tried: Mutex<Vec<PathBuf>>,
    /// Whether a trial fails.
    faulty: bool,
    /// Whether no link succeeds.
    unlinked: bool,
    /// The row that the requests are for.
    row: Option<Subtask>,
    /// The version whose release is a draft; an empty text is none.
    draft: &'static str,
    /// Whether somebody closed the requests that are open.
    closed: bool,
    /// The requests that `co` closed, each with what it said there.
    ended: Mutex<Vec<(PullRequestRef, String)>>,
    /// Whether GitHub refuses to close one.
    stuck: bool,
    /// Whether the daemon calls.
    by_itself: bool,
    /// Whether a call says `--again`.
    again: bool,
    /// Whether GitHub tells what became of them.
    told: bool,
    /// Whether the open requests are drafts, as nobody made them ready.
    drafts: bool,
    /// Why the daemon lets no draft be opened.
    full: Option<String>,
    /// How many asks of a call find a place before.
    places: usize,
    /// Whether the daemon does not answer.
    deaf: bool,
    /// What GitHub has of the commits after the first, and what comes of their builds here.
    here: ByMachine,
    /// How long a look waits for a duty that fails to work again.
    works_within: Duration,
    /// The runs of other workflows than the checks.
    beside: Vec<ActionsRun>,
    /// What comes to main before a trial begins.
    before_trial: Option<Lands>,
    /// What comes to main during a trial.
    in_trial: Option<Lands>,
}

/// The commits after the first version of which GitHub has no program, and the builds of them on this machine.
#[derive(Default)]
struct ByMachine {
    /// Whether each passed its checks, the oldest commit first.
    passed: Vec<bool>,
    /// The places of those whose checks go on.
    checking: Vec<usize>,
    /// The places of those that GitHub's list of the newest runs lacks: the runs of the commit alone tell.
    old: Vec<usize>,
    /// Whether GitHub refuses that list.
    refused: bool,
    /// Whether the checks that went on failed meanwhile.
    fell: AtomicBool,
    /// Why builds were ended that went on.
    stopped: Mutex<Vec<String>>,
    /// What a build waits for once its turn came, after it said that it goes on.
    goes_on: Mutex<Option<(Sender<()>, Receiver<()>)>>,
    /// Whether main moves on to the branch `later` while a build waits for its turn.
    lands: bool,
    /// Why the next builds give no program, the last one first.
    fails: Mutex<Vec<Unbuilt>>,
    /// The commits that were built.
    built: Mutex<Vec<String>>,
    /// What comes of the tests for macOS alone.
    results: Results,
    /// Whether a call had a build start that did not begin yet.
    starts: Mutex<bool>,
    /// What a build waits for before its turn, once it said that it waits.
    turn: Mutex<Option<(Sender<()>, Receiver<()>)>>,
}

impl Requests for Versions {
    fn visibility(&self, _: &Repo) -> Result<String, Refusal> {
        unreachable!("a design alone asks it")
    }

    fn open(&self, offer: &Offer<'_>) -> Result<PullRequestRef, Refusal> {
        let mut requests = self.requests.lock().whole();
        requests.push(offer.drafted()?);
        Ok(Origin::link(requests.len()))
    }

    fn link(&self, offered: &Offered<'_>, row: &Subtask) -> Result<String, Refusal> {
        if self.unlinked {
            return Err(Refusal::new("T-0001 has no row Menu"));
        }
        Ok(offered.linked(row))
    }

    fn merge(&self, pr: &PullRequestRef, head: &Sha) -> Result<(), Refusal> {
        if !self.approved {
            return Err(Refusal::new(format!("{pr} waits for an approval")));
        }
        let tree = format!("{head}^{{tree}}");
        let mut merge = vec![
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit-tree",
            &tree,
        ];
        merge.extend(["-m", "merged", "-p", "main"]);
        if !self.squashes {
            merge.extend(["-p", head.as_str()]);
        }
        let merged = self.origin.run(&merge);
        self.origin.run(&["update-ref", "refs/heads/main", &merged]);
        for (at, (branch, _)) in self.requests.lock().whole().iter_mut().enumerate() {
            if Origin::link(at + 1) == *pr {
                branch.clear();
            }
        }
        Ok(())
    }

    fn close(&self, pr: &PullRequestRef, why: &str) -> Result<(), Refusal> {
        if self.stuck {
            return Err(Refusal::new(format!("{pr} does not close")));
        }
        self.ended.lock().whole().push((pr.clone(), why.to_owned()));
        Ok(())
    }
}

impl Versions {
    /// One with these settings in `version.toml`.
    fn open(settings: &str) -> Versions {
        let checkout = Checkout::open();
        let folder = checkout._folder.path().to_owned();
        let program = folder.join("program");
        fs::create_dir_all(program.join("changes"))
            .expect("a folder, and that of the notes");
        program.init("main");
        for (file, text) in [
            (
                "crates/co-cli/Cargo.toml",
                "[package]\nname = \"co-cli\"\ndescription = \"co\"\nversion = \"0.3.0\"\n",
            ),
            (
                "Cargo.lock",
                "[[package]]\nname = \"co-cli\"\nversion = \"0.3.0\"\n",
            ),
        ] {
            let path = program.join(file);
            fs::create_dir_all(path.parent().expect("its folder")).expect("a folder");
            fs::write(path, text).expect("a file");
        }
        let commits = [
            ("one", None),
            ("two", Some("0.3.0")),
            ("three", Some("0.4.0")),
        ]
        .map(|(text, tag)| {
            fs::write(program.join("co"), text).expect("a file");
            let commit = program.commit_all(text);
            // A tag that is an object of its own has another id than its commit.
            if let Some(tag) = tag {
                program.run(&[
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "tag",
                    "-a",
                    "-m",
                    tag,
                    tag,
                ]);
            }
            commit
        });
        let build = checkout.root.join("build");
        fs::create_dir_all(build.join("co")).expect("a folder");
        fs::write(build.join("co").join("Cargo.lock"), "one").expect("the lock file");
        fs::write(build.join("version.toml"), settings).expect("the settings");
        checkout.pin(&commits[0]);
        let ran = checkout.update_from(&Versions::github(&checkout, &commits));
        assert_eq!(ran.stopped(), None, "{}", ran.err);
        let origin = folder.join("origin");
        checkout.root.copy_to(&origin);
        origin.run(&["checkout", "-q", "--detach"]);
        let address = format!("https://github.com/{}", REPOSITORY);
        checkout.git(&["remote", "add", "origin", &address]);
        for (at, name) in [
            (&origin, address),
            (&program, format!("https://github.com/{PROGRAM_REPOSITORY}")),
        ] {
            checkout.git(&["config", &format!("url.{}.insteadOf", at.display()), &name]);
        }
        Versions {
            checkout,
            origin,
            commits: commits.into(),
            server: Releases::open(vec![Releases::holds(RELEASED); 12]),
            requests: Mutex::default(),
            approved: false,
            squashes: false,
            gone: false,
            tried: Mutex::default(),
            faulty: false,
            unlinked: false,
            row: None,
            draft: "0.4.0",
            closed: false,
            ended: Mutex::default(),
            stuck: false,
            by_itself: false,
            again: false,
            told: true,
            drafts: false,
            full: None,
            places: 0,
            deaf: false,
            here: ByMachine::default(),
            works_within: AGAIN,
            beside: Vec::new(),
            before_trial: None,
            in_trial: None,
        }
    }

    /// One whose daemon has this machine build, where GitHub has no program of the three commits after the first version,
    /// each of which `passed` its checks or not.
    fn without_releases(passed: [bool; 3]) -> Versions {
        let mut versions = Versions::open(&format!("{BY_DAEMON}here = true\n"));
        let program = versions.checkout._folder.path().join("program");
        program.run(&["tag", "-d", "0.3.0", "0.4.0"]);
        fs::write(program.join("co"), "four").expect("a file");
        versions.commits[2] = program.commit_all("four");
        versions.here.passed = passed.into();
        versions.by_itself = true;
        versions
    }

    /// The version that a state of main at the commit in the place `at` has.
    fn state_of(&self, at: usize) -> String {
        format!("main-{}", &self.commits[at][..8])
    }

    /// GitHub, which says that each of `commits` is on the main of co's repository with its checks passed.
    fn github(checkout: &Checkout, commits: &[String]) -> FakeGitHub {
        let mut github = FakeGitHub::cloned(&checkout.root);
        for rev in commits {
            let run = checked(rev);
            let at = PROGRAM_REPOSITORY.to_owned();
            github
                .holds
                .insert((at.clone(), rev.clone(), "main".to_owned()));
            github.attempts.insert((at.clone(), run.id), run.jobs());
            github.head_runs_at.insert((at, rev.clone()), vec![run]);
        }
        github
    }

    /// `co version <to>`: what it prints, or why it stopped.
    fn go(&self, to: &str) -> Result<String, Refusal> {
        self.go_on(to, None)
    }

    /// `co version <to>`, with `--seen <seen>`.
    fn go_on(&self, to: &str, seen: Option<&str>) -> Result<String, Refusal> {
        self.called(to, seen, None)
    }

    /// `co version next --done <done>`.
    fn done(&self, done: &str) -> Result<String, Refusal> {
        self.called("next", None, Some(done))
    }

    /// The merge of `head` into co's repository.
    fn merge_of(head: &str) -> MergeRequest {
        MergeRequest {
            pr: format!("https://github.com/{PROGRAM_REPOSITORY}/pull/9")
                .parse()
                .expect("a request"),
            sha: sha(head),
            unnamed: None,
            read: None,
            decision: None,
            reverts: None,
        }
    }

    /// What a merge of `head` whose call says `done` asks of the company; its answer is kept as before the merge starts.
    fn asked_at_merge(&self, head: &str, done: Option<&str>) -> Result<(), String> {
        let (_, env) = self.world();
        let builds = self.checkout._folder.path().join("co-update");
        let notes = MergeNotes::of((&self.checkout.root, &env, &builds), done);
        let asked = notes.lets(&Versions::merge_of(head));
        let asked = asked.map_err(|why| why.to_string())?;
        let asked = asked.ok_or("it asked nothing")?;
        notes.keeps(&asked).map_err(|why| why.to_string())
    }

    /// Merges `head` into co's main as a call that says `done` does, or why it stopped.
    fn at_merge(&self, head: &str, done: Option<&str>) -> Result<(), String> {
        self.asked_at_merge(head, done)?;
        let program = self.checkout._folder.path().join("program");
        let user = ["-c", "user.name=t", "-c", "user.email=t@t"];
        let merge = match self.squashes {
            true => vec!["merge", "-q", "--squash", head],
            false => vec!["merge", "-q", "--no-ff", "-m", "merged", head],
        };
        program.run(&[&user[..], &merge].concat());
        if self.squashes {
            program.commit_all("merged");
        }
        Ok(())
    }

    /// 0.5.0 comes out, with a note on what the company has to do.
    fn asks(&mut self) {
        self.asks_as(1);
    }

    /// 0.5.0 comes out so, its commit in the place `at` of the commits.
    fn asks_as(&mut self, at: usize) {
        self.commits[at] = self.noted();
    }

    /// Brings 0.5.0 out so; its commit.
    fn noted(&self) -> String {
        let program = self.checkout._folder.path().join("program");
        fs::write(
            program.join("changes").join("a-key.do.md"),
            "- **Name a key** in `x.toml`.\n",
        )
        .expect("a note");
        let commit = program.commit_all("a release");
        program.run(&["tag", "0.5.0"]);
        commit
    }

    /// Has the trial of 0.3.0 tell its begin at the first of these pipes, wait for a line at the second and run `end`, with
    /// `rest` after it in `version.toml`.
    fn holds_trial(&self, end: &str, rest: &str) -> [PathBuf; 2] {
        let versions = self.checkout._folder.path().join("co-update/versions");
        let own = versions.join(&self.commits[1]);
        fs::create_dir_all(&own).expect("a folder");
        let pipes = [own.join("up"), own.join("go")];
        for pipe in &pipes {
            mkfifo(pipe, Mode::S_IRUSR | Mode::S_IWUSR).expect("a pipe");
        }
        let [up, go] = pipes.each_ref().map(|pipe| pipe.display());
        let trial = format!(
            "trial = [[\"/bin/sh\", \"-c\", \"echo up > '{up}'; read word < '{go}'; {end}\"]]\n{rest}"
        );
        self.committed("build/version.toml", &trial);
        pipes
    }

    /// Whether `head` may merge by itself.
    fn merges(&self, head: &str) -> Result<(), Refusal> {
        let (github, env) = self.world();
        let builds = self.checkout._folder.path().join("co-update");
        Proofs::of(&self.checkout.root, &env, &github, &builds).merges(&sha(head))
    }

    /// The move to another version that `head` is.
    fn version(&self, head: &str) -> Result<VersionTried, Refusal> {
        let (github, env) = self.world();
        let builds = self.checkout._folder.path().join("co-update");
        let proofs = Proofs::of(&self.checkout.root, &env, &github, &builds);
        proofs.version(&Origin::link(1), &sha(head))
    }

    /// Whether `head` waits for the checks of its version.
    fn waits(&self, head: &str) -> bool {
        let (github, env) = self.world();
        let builds = self.checkout._folder.path().join("co-update");
        Proofs::of(&self.checkout.root, &env, &github, &builds)
            .unchecked(&sha(head))
            .expect("GitHub's answer")
    }

    /// GitHub as it stands, and the environment that a call runs with.
    fn world(&self) -> (FakeGitHub, Env) {
        let there = if self.gone {
            &self.commits[..1]
        } else {
            &self.commits[..]
        };
        let mut github = Versions::github(&self.checkout, there);
        for run in &self.beside {
            let at = (PROGRAM_REPOSITORY.to_owned(), run.head_sha.to_string());
            github.head_runs_at.entry(at).or_default().push(run.clone());
        }
        let built = [(RELEASED, &self.commits[1]), (WRONG, &self.commits[2])];
        github.built_of = built
            .map(|(program, commit)| (program.into(), (own(commit), RELEASES.to_owned())))
            .into();
        let program = self.checkout._folder.path().join("program");
        let newest = if self.here.lands { "later" } else { "main" };
        let merged = program.run(&["log", "--first-parent", "--format=%H", newest]);
        github.merged_in.insert(
            PROGRAM_REPOSITORY.to_owned(),
            merged
                .lines()
                .map(|rev| Landed {
                    commit: sha(rev),
                    tree: sha(rev),
                    parent: None,
                    pr: None,
                })
                .collect(),
        );
        for tag in program
            .run(&["tag"])
            .lines()
            .filter(|tag| *tag != self.draft)
        {
            let repo = PROGRAM_REPOSITORY.parse().expect("a repository");
            github.published.insert(ReleaseRef {
                repo,
                tag: tag.to_owned(),
            });
        }
        self.here.at(&merged, &mut github);
        for (at, (branch, _)) in self.requests.lock().whole().iter().enumerate() {
            if !branch.is_empty() {
                let link = Origin::link(at + 1);
                let mut request =
                    opened(link.clone(), self.origin.run(&["rev-parse", branch]));
                request.head_branch = branch.clone();
                request.draft = self.drafts;
                let ended = self.ended.lock().whole();
                if self.closed || ended.iter().any(|(pr, _)| *pr == link) {
                    request.state = PrState::Closed;
                    if self.told {
                        github.states.insert(link.to_string(), PrState::Closed);
                    }
                } else {
                    github.states.insert(link.to_string(), PrState::Open);
                }
                github.prs.insert(link.to_string(), request);
            } else {
                github
                    .states
                    .insert(Origin::link(at + 1).to_string(), PrState::Merged);
            }
        }
        let origin = self.origin.display().to_string();
        let mut env = self.checkout.env.clone();
        for (name, value) in [
            ("GIT_AUTHOR_NAME", "t"),
            ("GIT_AUTHOR_EMAIL", "t@t"),
            ("GIT_COMMITTER_NAME", "t"),
            ("GIT_COMMITTER_EMAIL", "t@t"),
            ("RELEASES", &self.server.address),
            (NAMED, &origin),
        ] {
            env.0.insert(OsString::from(name), OsString::from(value));
        }
        (github, env)
    }

    /// `co version <to>` with what `--seen` and `--done` say.
    fn called(
        &self,
        to: &str,
        seen: Option<&str>,
        done: Option<&str>,
    ) -> Result<String, Refusal> {
        let mut out = Vec::new();
        self.writes(to, (seen, done), &mut out)?;
        Ok(String::from_utf8(out).expect("its output"))
    }

    /// `co version <to>` with what `--seen` and `--done` say, its output written to `out` as it comes.
    fn writes(
        &self,
        to: &str,
        said: (Option<&str>, Option<&str>),
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        self.calls(to, said, Does::Goes, out)
    }

    /// The same, or what else a call that the daemon starts does.
    fn calls(
        &self,
        to: &str,
        (seen, done): (Option<&str>, Option<&str>),
        does: Does,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let (github, env) = self.world();
        let heard = Heard {
            launches: self.checkout.launches.clone(),
            deaf: self.deaf,
            failures: Mutex::default(),
            took: None,
            serving: None,
            full: self.full.clone().map(|why| Full {
                why,
                places: AtomicUsize::new(self.places),
            }),
            lands: self.before_trial.clone(),
        };
        let work = self.checkout._folder.path();
        let way = Way {
            update: Update {
                checkout: self.checkout.root.clone(),
                builds: work.join("co-update"),
                toolchains: self.checkout.toolchains.clone(),
                github: &github,
                env: &env,
                tell: &heard,
                page: &self.checkout,
                min_free: 0,
                takes: Takes::default(),
                waits: Waits::default(),
            },
            requests: self,
            trial: self,
            builds: self,
            work,
            state: &work.join("state"),
            works_within: self.works_within,
            up_within: Duration::from_secs(3),
        };
        match does {
            Does::Goes => {}
            Does::Builds => return way.builds_own(out),
            Does::Tests => return way.tests_fence(out),
            Does::AsksTests => return way.asks_tests(out),
        }
        // The daemon calls no other.
        let by_itself = self.by_itself && to == "next";
        let args = VersionArgs {
            to: to.parse().expect("a version, back or next"),
            seen: seen.map(str::to_owned),
            done: done.map(str::to_owned),
            again: self.again,
            row: self.row.clone(),
            by_itself,
            builds: false,
            fence_tests: false,
        };
        if by_itself {
            way.reports(&args, out)
        } else {
            way.go(&args, out)
        }
    }

    /// Merges the request `number` and installs nothing, as a call that ends there.
    fn merged(&self, number: usize) {
        let branch = self.requests.lock().whole()[number - 1].0.clone();
        let head = self
            .origin
            .run(&["rev-parse", &branch])
            .parse()
            .expect("a commit");
        self.merge(&Origin::link(number), &head)
            .expect("its approvals");
    }

    /// Commits `text` as `path` on origin's main.
    fn committed(&self, path: &str, text: &str) {
        self.origin.run(&["checkout", "-q", "main"]);
        fs::write(self.origin.join(path), text).expect("a file");
        self.origin.commit_all(path);
        self.origin.run(&["checkout", "-q", "--detach"]);
    }

    /// What the daemon reads of the last call; none where no call wrote any.
    fn told(&self) -> Option<End> {
        let file = self
            .checkout
            ._folder
            .path()
            .join("co-update/versions/next.json");
        let last = fs::read(file).ok()?;
        Some(
            serde_json::from_slice::<LastCall>(&last)
                .expect("its end")
                .end,
        )
    }

    /// How far the daemon came: a build that a call had start goes on to its end, and one that wrote it has another call
    /// begin.
    fn end(&self) -> End {
        let end = self.once();
        match self.built() {
            true => self.once(),
            false => end,
        }
    }

    /// Does the build that a call had start, which `why` puts off: the daemon hears nothing of it.
    fn puts_off(&self, why: &str) {
        let why = Unbuilt::Later(Refusal::new(why));
        self.here.fails.lock().whole().push(why);
        assert!(!self.built());
    }

    /// Does the build that a call had start, if one did, and says whether that has the daemon call again.
    fn built(&self) -> bool {
        if !mem::take(&mut *self.here.starts.lock().whole()) {
            return false;
        }
        let ended = self
            .checkout
            ._folder
            .path()
            .join("co-update/versions/built");
        fs::remove_file(&ended).if_there().expect("it goes");
        self.calls("next", (None, None), Does::Builds, &mut io::stderr())
            .expect("a build");
        ended.exists()
    }

    /// How far one call of the daemon came.
    fn once(&self) -> End {
        self.go("next").expect("an answer");
        self.told().expect("the last call")
    }

    /// The branches of origin that a version's request may have.
    fn branches(&self) -> String {
        self.origin.run(&[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads/co-*",
        ])
    }
}

impl Tries for Versions {
    /// Notes the program, and passes unless the trial is to fail.
    fn run(&self, program: &Path) -> Result<Passed, Refusal> {
        self.tried.lock().whole().push(program.to_owned());
        if let Some(lands) = &self.in_trial {
            lands.now();
        }
        match self.faulty {
            true => Err(Refusal::new("gate: a take is not refused")),
            false => Ok(Passed::Read {
                records: 3,
                reviews: Reviews::NoStore,
                index: Indexed::NotTried("no compiler".to_owned()),
            }),
        }
    }
}

impl ByMachine {
    /// Has `github` tell of it, whose main holds the commits `merged`, the newest first.
    fn at(&self, merged: &str, github: &mut FakeGitHub) {
        let commits: Vec<_> = merged.lines().rev().skip(1).collect();
        for place in self.old.iter().filter(|place| !self.passed[**place]) {
            let red = ActionsRun {
                id: 8,
                conclusion: Some(Conclusion::Failure),
                ..checked(commits[*place])
            };
            let repo = PROGRAM_REPOSITORY.to_owned();
            github.attempts.insert((repo.clone(), red.id), red.jobs());
            let at = (repo, commits[*place].to_owned());
            github.head_runs_at.insert(at, vec![red]);
        }
        for place in self.checking.iter().filter(|place| !self.passed[**place]) {
            let going = ActionsRun {
                id: 9,
                status: RunStatus::InProgress,
                conclusion: None,
                ..checked(commits[*place])
            };
            let repo = PROGRAM_REPOSITORY.to_owned();
            github
                .attempts
                .insert((repo.clone(), going.id), going.jobs());
            let at = (repo, commits[*place].to_owned());
            github.head_runs_at.insert(at, vec![going]);
        }
        let runs = commits
            .iter()
            .zip(&self.passed)
            .enumerate()
            .filter(|(place, _)| !self.old.contains(place))
            .map(|(place, (rev, passed))| WorkflowRun {
                id: 7,
                workflow: "ci.yml".to_owned(),
                event: RunEvent::Other,
                head: sha(rev),
                head_repo: PROGRAM_REPOSITORY.to_owned(),
                url: String::new(),
                started: Timestamp::UNIX_EPOCH.into(),
                changed: Timestamp::UNIX_EPOCH.into(),
                conclusion: match passed {
                    true => Some(Conclusion::Success),
                    false if self.checking.contains(&place) => {
                        let fell = self.fell.load(Ordering::SeqCst);
                        fell.then_some(Conclusion::Failure)
                    }
                    false => Some(Conclusion::Cancelled),
                },
                attempt: 1,
            });
        let repo: &str = &PROGRAM_REPOSITORY;
        let asked = [repo, "ci.yml", "push", "main"].map(str::to_owned);
        let known = github.workflow_runs.get_mut().expect("its runs");
        known.insert(asked, runs.collect());
        if self.refused {
            let gone = github.gone_workflows.get_mut().expect("what is gone");
            gone.insert("ci.yml".to_owned());
        }
    }

    /// The commits that were built since the last look.
    fn taken(&self) -> Vec<String> {
        mem::take(&mut *self.built.lock().whole())
    }
}

/// What a call of `co version` does.
#[derive(Clone, Copy)]
enum Does {
    /// It brings a version.
    Goes,
    /// It builds one here.
    Builds,
    /// It runs the tests for macOS alone.
    Tests,
    /// It has the daemon run them.
    AsksTests,
}

impl Versions {
    /// How far a call that runs the tests of a fence came; none where nothing was written.
    fn fences(&self) -> Option<fencetests::End> {
        self.calls("next", (None, None), Does::Tests, &mut io::stderr())
            .expect("a call");
        let folder = self.checkout._folder.path().join("co-update/versions");
        let last = fencetests::LastCall::read(&folder.join("fence-tests.json"));
        last.expect("its end").map(|last| last.end)
    }
}

/// Breaks: give both one clone, so that a build waits though a place is free; let it wait behind the tests, unseen; or end
/// what somebody else asked for.
#[test]
fn a_build_waits_for_the_tests_of_macos_alone_only_where_no_place_is_free() {
    let folder = tempfile::tempdir().expect("a folder");
    let versions = folder.path().join("versions");
    let queue = Runs::at(folder.path().join("runs")).expect("the queue");
    let wanted = |folder: &str| Wanted {
        commit: Commit {
            repo: "ada/engine".parse().expect("a repository"),
            rev: "a".repeat(40).parse().expect("a commit"),
        },
        history: versions.join("history.git"),
        folder: versions.join(folder),
    };
    let two = NonZeroUsize::new(2).expect("two places");
    let now = || SystemClock.now().into();
    let tests = Work::Tests.run(&wanted("fence-tests"));
    let words = tests.command.clone();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let tests = queue.add(tests, now()).expect("a place");
    let same = co_run::What::of("ada", versions.join("ada"), words.clone());
    let same = queue.add(same, now()).expect("a place");
    let own = queue.added_by_co(&words).expect("a look");
    let own: Vec<u64> = own.iter().map(|seen| seen.entry.id).collect();
    assert_eq!(own, [tests.id()]);
    drop(same);

    let build = Work::Build.run(&wanted("own/build"));
    let build = queue.add(build, now()).expect("a place");
    let (mut build, _log) = build.taken(&queue).expect("its turn");
    let main = |main| Places {
        main,
        ..Places::default()
    };
    assert!(!build.is_behind(main(two)).expect("a look"));
    assert!(build.is_behind(main(NonZeroUsize::MIN)).expect("a look"));
}

impl Builds for Versions {
    fn start(&self) -> Result<(), Refusal> {
        *self.here.starts.lock().whole() = true;
        Ok(())
    }

    /// Leaves a file in the folder of the version, and gives the program that GitHub would have built.
    fn build(
        &self,
        wanted: &mut Wanted,
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Unbuilt>,
    ) -> Result<Built, Unbuilt> {
        let turn = self.here.turn.lock().whole().take();
        if let Some((waits, comes)) = turn {
            waits.send(()).expect("who hears that it waits");
            comes.recv().expect("its turn");
        }
        if self.here.lands {
            let program = self.checkout._folder.path().join("program");
            program.run(&["update-ref", "refs/heads/main", "later"]);
        }
        if let Some(newer) = newer(&wanted.commit)? {
            *wanted = newer;
        }
        let goes_on = self.here.goes_on.lock().whole().take();
        if let Some((goes, ends)) = goes_on {
            goes.send(()).expect("who hears that it goes on");
            ends.recv().expect("its end");
        }
        let rev = wanted.commit.rev.to_string();
        let kind = wanted.history.run(&["cat-file", "-t", &rev]);
        assert_eq!(kind, "commit");
        fs::create_dir_all(&wanted.folder).expect("a folder");
        fs::write(wanted.folder.join("left"), "").expect("a file");
        self.here.built.lock().whole().push(rev);
        match self.here.fails.lock().whole().pop() {
            Some(why) => Err(why),
            None => Ok(Built {
                program: RELEASED.into(),
                sum: hex::encode(Sha256::digest(RELEASED))
                    .parse::<Sum>()
                    .expect("a SHA-256"),
                compiler: Compiler::SERVES,
            }),
        }
    }

    fn tests(
        &self,
        wanted: &mut Wanted,
        newer: &dyn Fn(&Commit) -> Result<Option<Wanted>, Unbuilt>,
    ) -> Result<Results, Unbuilt> {
        self.build(wanted, newer)?;
        Ok(self.here.results.clone())
    }

    fn stop(&self, why: &str) -> Result<(), Refusal> {
        self.here.stopped.lock().whole().push(why.to_owned());
        Ok(())
    }
}

/// Without a release the newest commit that passed its checks is built here, tried, merged and served as any version is.
/// Breaks: build the oldest; merge only what has a tag.
#[test]
fn a_version_without_a_release_is_built_here_and_serves() {
    let mut versions = Versions::without_releases([true; 3]);
    let end = versions.end();
    assert!(
        matches!(&end, End::Opened(opened) if opened.pr == Origin::link(1)),
        "{end:?}"
    );
    assert_eq!(versions.here.taken(), [versions.commits[2].clone()]);
    let version = versions.state_of(2);
    let branch = format!("co-{version}");
    assert_eq!(versions.branches(), branch);
    let body = versions.requests.lock().whole()[0].1.clone();
    assert!(body.contains("no signed record"), "{body}");
    let own = versions.checkout._folder.path().join("co-update/versions");
    let own = own.join(&versions.commits[2]);
    assert!(own.join("program").exists());

    let head = versions.origin.run(&["rev-parse", &branch]);
    versions.merges(&head).expect("it is sound");
    versions.approved = true;
    versions.merged(1);
    assert_eq!(versions.end(), End::Live);
    assert_eq!(versions.checkout.serves(), "built by GitHub");
    assert_eq!(versions.here.taken(), [""; 0]);
}

/// Commits of tests and workflows alone bring no version, and the next one that changes more brings them along. Breaks, each
/// in turn: build the newest whatever it changes; compare it with the commit before alone; take each folder
/// `tests/` for one of tests; or say nothing of it.
#[test]
fn commits_of_tests_and_workflows_alone_bring_no_version() {
    let mut versions = Versions::without_releases([true; 3]);
    assert!(matches!(versions.end(), End::Opened(_)));
    versions.here.taken();
    versions.approved = true;
    versions.merged(1);
    assert_eq!(versions.end(), End::Live);
    let named = own(&versions.commits[2]);

    let program = versions.checkout._folder.path().join("program");
    let lands = |versions: &mut Versions, path: &str| {
        let file = program.join(path);
        fs::create_dir_all(file.parent().expect("a folder")).expect("its folder");
        fs::write(&file, path).expect("a file");
        versions.here.passed.push(true);
        let commit = program.commit_all(path);
        versions.commits.push(commit.clone());
        commit
    };
    for path in [
        "crates/co-cli/tests/cli/main.rs",
        ".github/workflows/ci.yml",
    ] {
        let same = lands(&mut versions, path);
        let said = versions.go("next").expect("an answer");
        let passed = format!("passed over {same}: since {named} only tests");
        assert_eq!(said.matches(&passed).count(), 1, "{said}");
        assert_eq!(versions.told(), Some(End::Newest));
        assert!(!versions.built(), "{path}");
    }

    lands(&mut versions, "crates/co-cli/src/tests/of_a_module.rs");
    let newest = lands(&mut versions, "crates/co-cli/tests/cli/more.rs");
    let end = versions.end();
    assert!(matches!(end, End::Opened(_)), "{end:?}");
    assert_eq!(versions.here.taken(), [newest]);
}

/// One build waits for its turn while main moves on by two commits. Breaks: build what was the newest as the wait began;
/// drop it for one whose checks did not pass; go on with the newer one before its notes are looked at.
#[test]
fn a_build_that_waits_gives_its_turn_to_the_newest_commit_that_passed() {
    for (passed, built) in [([true, true, true], 2), ([true, false, false], 1)] {
        let mut versions = Versions::without_releases(passed);
        let program = versions.checkout._folder.path().join("program");
        program.run(&["branch", "later", "main"]);
        program.run(&["update-ref", "refs/heads/main", &versions.commits[1]]);
        versions.here.lands = true;

        let end = versions.end();

        assert_eq!(versions.here.taken(), [versions.commits[built].clone()]);
        assert!(matches!(end, End::Opened(_)), "{end:?}");
    }
}

/// The checks of the newest commit go on as its build begins. Breaks: wait for them before the build or the trial; say that
/// they passed; merge before they did; build anything beside the open request, a commit that lands later included; build it
/// again once they passed.
#[test]
fn a_version_is_built_and_tried_beside_its_checks_and_merges_after_them() {
    let mut versions = Versions::without_releases([true, false, false]);
    versions.here.checking = vec![2];
    let end = versions.end();
    assert!(matches!(end, End::Opened(_)), "{end:?}");
    assert_eq!(versions.here.taken(), versions.commits[2..]);
    let body = versions.requests.lock().whole()[0].1.clone();
    assert!(body.contains("merges once that passed"), "{body}");
    assert!(!body.contains("passed there"), "{body}");
    let branch = format!("co-{}", versions.state_of(2));
    let head = versions.origin.run(&["rev-parse", &branch]);
    let early = versions.merges(&head).expect_err("they go on").to_string();
    assert!(early.contains("has no run of"), "{early}");
    assert!(versions.waits(&head));

    let program = versions.checkout._folder.path().join("program");
    fs::write(program.join("co"), "five").expect("a file");
    program.commit_all("five");
    versions.here.passed.push(false);
    versions.here.checking.push(3);
    assert_eq!(versions.once(), End::Waits);
    assert!(!versions.built() && versions.here.taken().is_empty());

    versions.here.passed[2] = true;
    assert!(!versions.waits(&head));
    versions.merges(&head).expect("they passed");
    assert_eq!(versions.once(), End::Waits);
    versions.approved = true;
    versions.merged(1);
    assert_eq!(versions.once(), End::Live);
    assert_eq!(versions.requests.lock().whole().len(), 1);
}

/// The checks fail, or GitHub drops them, while the request is open. Breaks: leave the request open; wait for `--done` after
/// it is closed, or where GitHub did not close it at once; take the program of that commit again.
#[test]
fn a_request_whose_checks_did_not_pass_is_closed_and_the_way_goes_on() {
    for (fell, said) in [(true, "failed"), (false, "were dropped")] {
        let mut versions = Versions::without_releases([true, false, false]);
        versions.here.checking = vec![2];
        let opened = versions.end();
        assert!(matches!(opened, End::Opened(_)), "{opened:?}");
        assert_eq!(versions.here.taken(), versions.commits[2..]);

        match fell {
            true => versions.here.fell.store(true, Ordering::SeqCst),
            false => versions.here.checking.clear(),
        }
        versions.stuck = true;
        let missed = versions.once();
        assert!(
            matches!(&missed, End::Missed(why) if why.contains("does not close")),
            "{missed:?}"
        );
        versions.stuck = false;
        let end = versions.end();

        assert!(
            matches!(&end, End::Opened(opened) if opened.pr == Origin::link(2)),
            "{end:?}"
        );
        assert_eq!(versions.here.taken(), [versions.commits[1].clone()]);
        let ended = versions.ended.lock().whole().clone();
        let [(pr, why)] = &ended[..] else {
            panic!("{ended:?}");
        };
        assert_eq!(*pr, Origin::link(1));
        assert!(why.contains(said), "{why}");
        assert_eq!(versions.once(), End::Waits);
    }
}

/// More commits landed since the last call than GitHub lists. Breaks: take what the list lacks for a commit that passed, or for
/// one whose checks go on, so that no later version comes; say nothing of a failed build whose checks passed.
#[test]
fn a_commit_that_the_newest_runs_lack_is_asked_for_alone() {
    let faults = || Unbuilt::Faulty(MakeError::Refused("no program".to_owned()));
    for (fails, passes) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut versions = Versions::without_releases([true, false, false]);
        versions.here.checking = vec![2];
        if fails {
            versions.here.fails.lock().whole().push(faults());
        }
        assert_eq!(versions.end() == End::Newest, fails);
        assert_eq!(versions.here.taken(), versions.commits[2..]);

        versions.here.checking.clear();
        versions.here.old = vec![2];
        versions.here.passed[2] = passes;
        let end = versions.end();
        let taken = versions.here.taken();
        match (fails, passes) {
            (true, true) => assert!(matches!(end, End::Stopped(_)), "{end:?}"),
            (false, true) => assert_eq!(end, End::Waits),
            _ => assert!(matches!(end, End::Opened(_)), "{end:?}"),
        }
        let other = (!passes).then(|| versions.commits[1].clone());
        assert_eq!(taken, Vec::from_iter(other), "{fails} {passes}");
    }
}

/// Break: go round without an end after a knock that was not written whole.
#[test]
fn an_empty_knock_is_none() {
    let versions = Versions::without_releases([false; 3]);
    let folder = versions.checkout._folder.path().join("co-update/versions");
    fs::create_dir_all(&folder).expect("a folder");
    fs::write(folder.join("knock"), "").expect("a file");
    let said = versions.go("next").expect("an answer");
    assert_eq!(said.matches("nothing newer than").count(), 1, "{said}");
}

/// The checks may end during the trial. Breaks: end with a request that was opened before a call knocked; or go on after one
/// that was opened by hand, for the next call merges it.
#[test]
fn a_call_of_the_daemon_that_opened_a_request_looks_again_after_a_knock() {
    for by_itself in [true, false] {
        let mut versions = Versions::open("");
        versions.by_itself = by_itself;
        let folder = versions.checkout._folder.path().join("co-update/versions");
        fs::create_dir_all(&folder).expect("a folder");
        let knock = Timestamp::now() + Duration::from_secs(1);
        fs::write(folder.join("knock"), knock.to_string()).expect("a file");

        let said = versions.go("next").expect("an answer");

        // The stand-in's answers are from before the call. So a second look, and no first one, asks it for a request that it
        // does not know.
        let looks_again = said.contains("GitHub does not tell what became of");
        assert_eq!(looks_again, by_itself, "{said}");
    }
}

/// Break: end with what stood before another call knocked, which no news tells again; look again for the daemon alone.
#[test]
fn a_call_that_heard_a_knock_looks_again() {
    let mut versions = Versions::without_releases([true, false, false]);
    versions.here.checking = vec![2];
    let fault = MakeError::Refused("no program".to_owned());
    let fails = Unbuilt::Faulty(fault);
    versions.here.fails.lock().whole().push(fails);
    assert_eq!(versions.end(), End::Newest);
    let folder = versions.checkout._folder.path().join("co-update/versions");
    for by_itself in [true, false] {
        versions.by_itself = by_itself;
        let knock = Timestamp::now() + Duration::from_secs(2);
        fs::write(folder.join("knock"), knock.to_string()).expect("a file");

        let said = versions.go("next").expect("an answer");

        assert!(said.matches("the checks of main-").count() > 1, "{said}");
        assert!(Timestamp::now() >= knock);
    }
}

/// Breaks: try the program of a commit whose checks failed before its trial; build none in its place.
#[test]
fn a_program_whose_checks_failed_gives_way_to_another_commit() {
    let mut versions = Versions::without_releases([true, false, false]);
    versions.here.checking = vec![2];
    assert_eq!(versions.once(), End::Newest);
    assert!(versions.built());
    assert_eq!(versions.here.taken(), versions.commits[2..]);

    versions.here.checking.clear();
    let end = versions.end();
    assert!(matches!(end, End::Opened(_)), "{end:?}");
    assert_eq!(versions.here.taken(), [versions.commits[1].clone()]);
}

/// Breaks: let a build go on whose checks failed; end one whose checks go on.
#[test]
fn a_build_ends_once_the_checks_of_its_commit_failed() {
    let mut versions = Versions::without_releases([true, false, false]);
    versions.here.checking = vec![2];
    let (goes, going) = mpsc::channel();
    let (end, ends) = mpsc::channel();
    versions.here.goes_on = Mutex::new(Some((goes, ends)));
    assert_eq!(versions.once(), End::Newest);
    let stopped = || mem::take(&mut *versions.here.stopped.lock().whole());

    thread::scope(|scope| {
        // Gone with whatever fails here, so that the build ends too.
        let end = end;
        let build = scope.spawn(|| versions.built());
        going
            .recv_timeout(Duration::from_secs(20))
            .expect("the build goes on");
        versions.once();
        assert_eq!(stopped(), [""; 0], "its checks go on");
        versions.here.fell.store(true, Ordering::SeqCst);
        versions.once();
        let why = format!("the checks of {} did not pass", versions.commits[2]);
        assert_eq!(stopped(), [why]);
        end.send(()).expect("the build");
        build.join().expect("the build");
    });
}

/// A build fails while the checks of its commit go on. Breaks: stop the way before they ended, or where they failed too;
/// build it again meanwhile; say nothing of it once they passed.
#[test]
fn a_failed_build_stops_the_way_only_where_the_checks_passed() {
    for passes in [true, false] {
        let mut versions = Versions::without_releases([true, false, false]);
        versions.here.checking = vec![2];
        let fault = MakeError::Refused("no program".to_owned());
        let fails = Unbuilt::Faulty(fault);
        versions.here.fails.lock().whole().push(fails);
        assert_eq!(versions.end(), End::Newest);
        assert_eq!(versions.end(), End::Newest);
        assert_eq!(versions.here.taken(), versions.commits[2..]);

        versions.here.checking.clear();
        versions.here.passed[2] = passes;
        let end = versions.end();
        let taken = versions.here.taken();
        if passes {
            assert!(
                matches!(&end, End::Stopped(why) if why.contains("no program")),
                "{end:?}"
            );
            assert_eq!(taken, [""; 0]);
        } else {
            assert!(matches!(end, End::Opened(_)), "{end:?}");
            assert_eq!(taken, [versions.commits[1].clone()]);
        }
    }
}

/// Breaks: test a commit that did not pass its checks; the one of a call that waited, once main moved on; the same one
/// again; or one of a member's choice; or remove what the build compiled.
#[test]
fn the_tests_of_a_fence_run_once_at_the_newest_commit_that_passed() {
    let mut versions = Versions::without_releases([true; 3]);
    let program = versions.checkout._folder.path().join("program");
    program.run(&["branch", "later", "main"]);
    program.run(&["update-ref", "refs/heads/main", &versions.commits[1]]);
    versions.here.lands = true;
    versions.here.results = Results {
        red: ["co-callers callers sandbox::fence::closes".to_owned()].into(),
        late: ["co-cli cli sandbox::waits".to_owned()].into(),
        left: ["co-callers callers sandbox::node::reads".to_owned()].into(),
        said: "what they say\n".to_owned(),
    };
    let ran = |end: Option<fencetests::End>| match end {
        Some(fencetests::End::Ran { commit, red, left }) => (commit, red, left),
        other => panic!("{other:?}"),
    };
    let (commit, red, left) = ran(versions.fences());
    let results = &versions.here.results;
    assert_eq!(commit.as_str(), versions.commits[2]);
    let failed: BTreeSet<String> = results.red.union(&results.late).cloned().collect();
    assert_eq!((&red, &left), (&failed, &results.left));
    assert_eq!(versions.here.taken(), [versions.commits[2].clone()]);
    let folder = versions.checkout._folder.path().join("co-update/versions");
    let said =
        fs::read_to_string(folder.join("fence-tests.txt")).expect("what they said");
    for line in [
        "what they say",
        "failed: co-callers callers sandbox::fence::closes",
        "not ended when the time was over: co-cli cli sandbox::waits",
        "no `node`: co-callers callers sandbox::node::reads",
    ] {
        assert!(said.contains(line), "{said}");
    }
    assert!(
        folder.join("fence-tests/left").exists(),
        "the next run takes what this one built"
    );

    versions.fences();
    assert_eq!(
        versions.here.taken(),
        [""; 0],
        "it ran at this commit before"
    );
    // Only one checkout stands at a time on Linux.
    drop(versions);

    let versions = Versions::without_releases([true, false, false]);
    let (commit, ..) = ran(versions.fences());
    assert_eq!(
        commit.as_str(),
        versions.commits[1],
        "the later ones did not pass"
    );
}

/// Breaks: have the call that asks run them itself; pass over a commit that they ran at before; run them at each call after one
/// was asked for; forget an ask whose tests gave way; or take one where no daemon runs them.
#[test]
fn tests_of_a_fence_that_somebody_asks_for_run_again_at_one_commit() {
    let versions = Versions::without_releases([true; 3]);
    let asks = || {
        let mut out = Vec::new();
        versions
            .calls("next", (None, None), Does::AsksTests, &mut out)
            .map(|()| String::from_utf8(out).expect("its output"))
    };
    let settings = versions.checkout.root.join("build/version.toml");
    let held = fs::read_to_string(&settings).expect("the settings");
    fs::write(&settings, held.replace("here = true\n", "")).expect("the settings");
    let refused = asks().expect_err("this machine builds no version");
    assert!(refused.to_string().contains("version.toml"), "{refused}");
    fs::write(&settings, held).expect("the settings");
    versions.fences();
    versions.here.taken();

    let said = asks().expect("an ask");
    let folder = versions.checkout._folder.path().join("co-update/versions");
    for file in ["fence-tests.json", "fence-tests.txt"] {
        let file = folder.join(file).display().to_string();
        assert!(said.contains(&file), "{said}");
    }
    assert_eq!(versions.here.taken(), [""; 0], "the call starts none");
    versions.here.fails.lock().whole().push(Unbuilt::GivesWay);
    versions.fences();
    versions.here.taken();
    for runs in [1, 0] {
        versions.fences();
        assert_eq!(versions.here.taken().len(), runs);
    }
}

/// Each commit passes its checks and changes one file. Breaks: run them for each commit; pass by a change of a test for macOS
/// alone, of the code that they answer for, or of a file that says how a sandbox starts, also where the change takes that out;
/// run them again after a test failed, where nothing of theirs changed; or run them again at one commit.
#[test]
fn the_tests_of_a_fence_run_only_where_a_change_touches_them() {
    let mut versions = Versions::without_releases([true; 3]);
    let program = versions.checkout._folder.path().join("program");
    versions.fences();
    versions.here.taken();
    for (file, text, runs) in [
        ("crates/engine/src/lib.rs", "// nothing of theirs", false),
        ("crates/engine/tests/engine/plain.rs", "// a test", false),
        ("crates/engine/tests/engine/macos/one.rs", "// a test", true),
        ("crates/engine/src/lib.rs", "// (version 1)", true),
        ("crates/engine/src/lib.rs", "// nothing any more", true),
        ("crates/co-callers/src/fenced.rs", "// a fence", true),
        ("crates/co-callers/src/fenced", "no file of theirs", false),
        ("crates/co-sys/src/other/one.rs", "// below a folder", true),
        ("crates/engine/src/lib.rs", "// a test fails here", false),
    ] {
        let path = program.join(file);
        fs::create_dir_all(path.parent().expect("its folder")).expect("a folder");
        fs::write(&path, text).expect("a file");
        let commit = program.commit_all("a change");
        versions.commits.push(commit.clone());
        versions.here.passed.push(true);
        versions.fences();
        let taken = versions.here.taken();
        assert_eq!(taken == [commit], runs, "{file}: {text}: {taken:?}");
        assert_eq!(taken.is_empty(), !runs, "{file}: {text}");
    }
    versions.here.results.red =
        ["co-callers callers sandbox::fence::closes".into()].into();
    for (file, runs) in [
        ("crates/co-sys/src/lib.rs", 1),
        ("a.md", 0),
        ("crates/co-sys/src/lib.rs", 1),
    ] {
        let path = program.join(file);
        fs::create_dir_all(path.parent().expect("its folder")).expect("a folder");
        fs::write(&path, format!("// {}", versions.commits.len())).expect("a file");
        versions.commits.push(program.commit_all("a change"));
        versions.here.passed.push(true);
        versions.fences();
        versions.fences();
        assert_eq!(versions.here.taken().len(), runs, "{file}");
    }
}

/// Breaks: tell of tests that gave way to a build as of ones that do not run; say nothing of them; count from the last call
/// that gave way; or leave their commit for good.
#[test]
fn tests_of_a_fence_that_gave_way_to_a_build_are_tried_again() {
    let versions = Versions::without_releases([true; 3]);
    let gives_way = || {
        versions.here.fails.lock().whole().push(Unbuilt::GivesWay);
        versions.fences()
    };
    let first = gives_way();
    assert!(
        matches!(first, Some(fencetests::End::GaveWay { .. })),
        "{first:?}"
    );
    assert_eq!(gives_way(), first);
    versions.here.taken();
    let end = versions.fences();
    assert!(matches!(end, Some(fencetests::End::Ran { .. })), "{end:?}");
    assert_eq!(versions.here.taken(), [versions.commits[2].clone()]);
}

/// Breaks: take a build that did not come for tests that passed, or for ones that ran; or leave the commit for good.
#[test]
fn tests_of_a_fence_that_did_not_run_are_tried_again() {
    let versions = Versions::without_releases([true; 3]);
    let full = Unbuilt::Later(Refusal::new("the disk is full"));
    versions.here.fails.lock().whole().push(full);
    let end = versions.fences();
    let Some(fencetests::End::NotRun { commit, why }) = end else {
        panic!("{end:?}")
    };
    assert_eq!(commit.expect("its commit").as_str(), versions.commits[2]);
    assert_eq!(why, "the disk is full");
    versions.here.taken();
    let end = versions.fences();
    assert!(matches!(end, Some(fencetests::End::Ran { .. })), "{end:?}");
    assert_eq!(versions.here.taken(), [versions.commits[2].clone()]);
}

/// Breaks: build a commit that did not pass its checks; build where the settings do not say so; or stop there at a list of
/// runs that nothing needs.
#[test]
fn a_commit_is_built_once_its_checks_passed_and_where_the_settings_say_so() {
    let mut versions = Versions::without_releases([true, false, false]);
    let settings = versions.checkout.root.join("build/version.toml");
    let held = fs::read_to_string(&settings).expect("the settings");
    fs::write(&settings, held.replace("here = true\n", "")).expect("the settings");
    versions.here.refused = true;
    assert_eq!(versions.end(), End::Newest);
    fs::write(&settings, held).expect("the settings");
    assert!(matches!(versions.end(), End::Missed(_)));
    versions.here.refused = false;
    versions.here.passed = vec![false; 3];
    assert_eq!(versions.end(), End::Newest);
    assert_eq!(versions.here.taken(), [""; 0]);

    versions.here.passed[0] = true;
    assert!(matches!(versions.end(), End::Opened(_)));
    assert_eq!(versions.here.taken(), [versions.commits[1].clone()]);
}

/// Breaks: leave a version for a build that took too long on a busy machine, or for tools that the machine lacks; or build
/// again at each call what does not compile or takes more than it may.
#[test]
fn only_a_fault_of_the_code_leaves_a_version() {
    let failed = |code| RunError::Failed {
        program: "cargo".to_owned(),
        code,
        stderr: "error".to_owned(),
    };
    let faulty = |error: MakeError| matches!(Unbuilt::from(error), Unbuilt::Faulty(_));
    assert!(faulty(MakeError::Run(failed(Some(101)))));
    assert!(!faulty(MakeError::Run(failed(None))));
    let past = || RunError::PastBound("it took more memory".to_owned());
    assert!(faulty(MakeError::Run(past())));
    assert!(faulty(MakeError::Unfetched(past())));
    assert!(!faulty(MakeError::Unfetched(failed(Some(101)))));
    let lacks = FencedError::Run(failed(Some(69)));
    assert!(!faulty(MakeError::Fenced(lacks)));
}

/// Breaks: build again at each call what does not compile; leave a version for a disk that was full, or have the daemon look
/// at once, so that one build follows the other; build what another compiler builds as a fault of its own.
#[test]
fn a_build_that_failed_is_not_repeated_and_one_that_was_cut_is() {
    let versions = Versions::without_releases([true; 3]);
    let newest = &versions.commits[2..];
    let fails = |why| versions.here.fails.lock().whole().push(why);

    fails(Unbuilt::Elsewhere(MakeError::OtherCompiler {
        named: "2.0.0".to_owned(),
    }));
    assert_eq!(versions.end(), End::Newest);
    assert_eq!(versions.here.taken(), newest);
    fails(Unbuilt::Later(Refusal::new("the disk is full")));
    assert_eq!(versions.end(), End::Newest);
    assert_eq!(versions.here.taken(), newest);

    let long = format!("{}no program", "Compiling one more\n".repeat(100));
    fails(Unbuilt::Faulty(MakeError::Refused(long)));
    assert_eq!(versions.once(), End::Newest);
    assert!(versions.built(), "the daemon hears of its end");
    let end = versions.once();
    assert!(
        matches!(&end, End::Stopped(why) if why.contains("this machine does not build it") && why.contains("no program")),
        "{end:?}"
    );
    assert!(
        matches!(&end, End::Stopped(why) if why.lines().count() < 30),
        "{end:?}"
    );
    assert_eq!(versions.here.taken(), newest);
    assert!(matches!(versions.end(), End::Stopped(_)));
    assert_eq!(versions.here.taken(), [""; 0]);
}

/// All versions build at one path, where cargo finds what the one before compiled. Breaks: remove it before a build or after
/// it, one that was cut included; or give no program where a folder there does not read.
#[test]
fn the_next_build_finds_what_the_one_before_compiled() {
    let versions = Versions::without_releases([true; 3]);
    let kept = versions.checkout._folder.path().join("co-update/versions");
    let build = kept.join("build");
    fs::create_dir_all(build.join("program/target")).expect("a folder");
    symlink("nowhere", build.join("clippy")).expect("a link");

    assert_eq!(versions.once(), End::Newest);
    assert!(versions.built(), "a program");
    assert!(build.join("program/target").exists());
    assert!(build.join("left").exists(), "what this one built");
}

/// Breaks: tell of the first build that was put off; tell of the second to a call alone, which another one takes back while
/// the third goes on; tell each in words of its own.
#[test]
fn builds_put_off_in_a_row_stop_the_way_until_one_gives_a_program() {
    let versions = Versions::without_releases([true; 3]);
    let stop = |end: End| match end {
        End::Stopped(why) => why,
        end => panic!("it goes on: {end:?}"),
    };

    assert_eq!(versions.once(), End::Newest);
    versions.puts_off("the disk is full");
    assert_eq!(versions.once(), End::Newest);
    versions.puts_off("it took too long");
    let told = stop(versions.once());
    assert!(told.contains("it took too long"), "{told}");
    // The third one goes on.
    assert_eq!(stop(versions.once()), told);
    versions.puts_off("no network");
    assert_eq!(stop(versions.once()), told);

    assert!(versions.built(), "a program");
    assert!(matches!(versions.once(), End::Opened(_)));
}

/// Breaks: tell of a compiler that this program lacks in the log alone; say that builds go on; count one with a full disk.
#[test]
fn a_version_whose_compiler_this_program_lacks_is_told_once_until_a_build_begins() {
    let versions = Versions::without_releases([true; 3]);
    let lacks = |named: &str| {
        let named = named.to_owned();
        let why = Unbuilt::Elsewhere(MakeError::OtherCompiler { named });
        versions.here.fails.lock().whole().push(why);
        assert!(!versions.built());
    };

    assert_eq!(versions.once(), End::Newest);
    lacks("2.0.0");
    assert_eq!(versions.once(), End::Newest);
    lacks("2.0.0");
    let told = versions.once();
    assert!(
        matches!(&told, End::Stopped(why) if why.contains("built by Rust 2.0.0") && !why.contains("goes on")),
        "{told:?}"
    );
    lacks("2.0.0");
    assert_eq!(versions.once(), told);

    versions.puts_off("the disk is full");
    assert_eq!(versions.once(), End::Newest);
    assert!(versions.built(), "a program");
    assert!(matches!(versions.once(), End::Opened(_)));
}

/// Break: go on counting after a build that ended with a fault of the code.
#[test]
fn a_build_put_off_after_a_fault_of_the_code_is_the_first_one() {
    let mut versions = Versions::without_releases([true; 3]);
    assert_eq!(versions.once(), End::Newest);
    versions.puts_off("the disk is full");
    assert_eq!(versions.once(), End::Newest);
    let fault = MakeError::Refused("no program".to_owned());
    let fails = &versions.here.fails;
    fails.lock().whole().push(Unbuilt::Faulty(fault));
    assert!(versions.built(), "the daemon hears of it");
    assert!(matches!(versions.once(), End::Stopped(_)));
    versions.again = true;
    assert_eq!(versions.once(), End::Answered);
    versions.again = false;
    assert_eq!(versions.once(), End::Newest);

    versions.puts_off("the disk is full");

    assert_eq!(versions.once(), End::Newest);
}

/// Break: go on counting from the version before.
#[test]
fn a_build_put_off_after_a_version_of_github_s_is_the_first_one() {
    let mut versions = Versions::without_releases([true; 3]);
    assert_eq!(versions.once(), End::Newest);
    versions.puts_off("the disk is full");
    let program = versions.checkout._folder.path().join("program");
    program.run(&["tag", "0.4.0", &versions.commits[2]]);
    versions.draft = "";
    versions.commits[1] = versions.commits[2].clone();
    versions.approved = true;
    assert!(matches!(versions.once(), End::Opened(_)));
    versions.merged(1);
    assert_eq!(versions.once(), End::Live);
    fs::write(program.join("co"), "five").expect("a file");
    versions.commits[1] = program.commit_all("five");
    versions.here.passed.push(true);
    assert_eq!(versions.once(), End::Newest);

    versions.puts_off("the disk is full");

    assert_eq!(versions.once(), End::Newest);
}

/// The build of the next version goes on beside the look at the one that serves. Breaks: build in the call that looks, so that
/// it reads the log late; or have that call hear of no build that ended.
#[test]
fn a_version_is_built_beside_the_look_at_the_one_before() {
    let mut versions = Versions::watched("3s", "true");
    let settings = versions.checkout.root.join("build/version.toml");
    let held = fs::read_to_string(&settings).expect("the settings");
    fs::write(settings, held + "here = true\n").expect("the settings");
    versions.draft = "0.4.0";
    versions.here.passed = vec![false, true];
    versions.by_itself = true;
    versions.merged(1);
    let (read, mut write) = io::pipe().expect("a pipe");
    let mut lines = BufReader::new(read)
        .lines()
        .map(|line| line.expect("a line"));

    thread::scope(|scope| {
        let versions = &versions;
        let look = scope.spawn(move || {
            let look = versions.writes("next", (None, None), &mut write);
            look.map_err(|e| e.to_string())
        });
        lines
            .find(|line| line.contains("this machine builds it"))
            .expect("a build starts");
        assert_eq!(versions.here.taken(), [""; 0]);
        assert!(versions.built(), "the daemon hears of its end");
        // The call that the daemon starts then finds the look under way.
        versions.go("next").expect("a knock");
        look.join().expect("the look").expect("its end");
    });

    assert_eq!(versions.told(), Some(End::Live));
    assert_eq!(versions.here.taken(), versions.commits[2..]);
    assert_eq!(versions.requests.lock().whole().len(), 2);
}

/// Breaks: hold the turn of the versions while a build waits for its own, so that the way back is shut; or begin a second
/// build beside it.
#[test]
fn a_way_back_goes_through_while_a_build_waits_for_its_turn() {
    let mut versions = Versions::without_releases([true; 3]);
    versions.approved = true;
    assert!(matches!(versions.end(), End::Opened(_)));
    versions.merged(1);
    assert_eq!(versions.end(), End::Live);
    versions.here.taken();
    let program = versions.checkout._folder.path().join("program");
    fs::write(program.join("co"), "five").expect("a file");
    versions.commits[1] = program.commit_all("five");
    versions.here.passed.push(true);
    let (waits, waiting) = mpsc::channel();
    let (goes, comes) = mpsc::channel();
    versions.here.turn = Mutex::new(Some((waits, comes)));

    let said = versions.go("next").expect("an answer");
    assert!(said.contains("this machine builds it"), "{said}");
    thread::scope(|scope| {
        // Gone with whatever fails here, so that the build ends too.
        let goes = goes;
        let build = scope.spawn(|| versions.built());
        waiting
            .recv_timeout(Duration::from_secs(20))
            .expect("the build waits for its turn");
        assert_eq!(versions.once(), End::Newest);
        let second = mem::take(&mut *versions.here.starts.lock().whole());
        assert!(!second, "one build goes on");
        versions.go("back").expect("a request");
        goes.send(()).expect("the build");
        assert!(build.join().expect("the build"));
    });
    assert_eq!(versions.requests.lock().whole().len(), 2);
}

/// Break: build at a member's call, or leave the daemon asleep after one that says to try again.
#[test]
fn the_daemon_alone_builds_a_version() {
    let mut versions = Versions::without_releases([true; 3]);
    versions.by_itself = false;
    let said = versions.go("next").expect("an answer");
    assert!(
        said.contains("the daemon has this machine build it"),
        "{said}"
    );
    assert_eq!(versions.told(), Some(End::Answered));

    versions.by_itself = true;
    let fault = MakeError::Refused("no program".to_owned());
    versions
        .here
        .fails
        .lock()
        .whole()
        .push(Unbuilt::Faulty(fault));
    assert!(matches!(versions.end(), End::Stopped(_)));
    (versions.by_itself, versions.again) = (false, true);
    let said = versions.go("next").expect("an answer");
    assert!(said.contains("the daemon goes on"), "{said}");
    assert_eq!(versions.told(), Some(End::Answered));
    assert_eq!(versions.here.taken(), versions.commits[2..]);
    (versions.by_itself, versions.again) = (true, false);
    assert!(matches!(versions.end(), End::Opened(_)));
    assert_eq!(versions.here.taken(), versions.commits[2..]);
}

/// A version is tried in a checkout of its own, gets a request, and serves once that has its approvals; the way back brings
/// the program before in the same way. Breaks: open the request before the trial; install without the merge; go back to
/// the version that serves.
#[test]
fn a_version_goes_live_and_back_once_its_request_has_its_approvals() {
    let mut versions = Versions::open(
        "trial = [[\"/bin/sh\", \"-c\", \"\\\"$CO_TRIED\\\" settings > tried\"]]\n\
         passed = [[\"/bin/sh\", \"-c\", \"echo $CO_VERSION of $CO_COMMIT is no draft >&2; exit 1\"]]\n",
    );
    let (first, before) = (versions.checkout.current(), versions.checkout.root.head());

    let opened = versions.go("0.3.0").expect("a request");
    let waits = versions
        .go("0.3.0")
        .expect_err("an approval is missing")
        .to_string();

    let link = Origin::link(1);
    assert!(opened.contains(&format!("{link} names ")), "{opened}");
    assert!(
        waits.contains("the step `merge`") && waits.contains("waits for an approval"),
        "{waits}"
    );
    assert_eq!(
        (versions.checkout.current(), versions.checkout.root.head()),
        (first.clone(), before)
    );
    let changed = versions
        .origin
        .run(&["diff", "--name-only", "main", "co-0.3.0"]);
    assert_eq!(changed, "build/co/Cargo.toml");
    let body = versions.requests.lock().whole()[0].1.clone();
    assert!(
        body.contains(&versions.commits[1])
            && body.contains(&versions.commits[0])
            && body.contains("served a manager and two members"),
        "{body}"
    );

    versions.approved = true;
    let live = versions.go("0.3.0").expect("live");
    let second = versions.checkout.current();
    let program =
        fs::read_to_string(versions.checkout.bin.join(&second)).expect("the program");
    assert!(
        live.ends_with(&format!("live: {}\n", own(&versions.commits[1]))),
        "{live}"
    );
    assert_eq!(program, RELEASED);
    let told = format!("0.3.0 of {} is no draft", versions.commits[1]);
    assert!(live.contains(&told), "{live}");

    versions.go("back").expect("a request");
    assert_eq!(versions.checkout.current(), second);
    let live = versions.go("back").expect("live");
    assert!(
        live.ends_with(&format!("live: {}\n", own(&versions.commits[0]))),
        "{live}"
    );
    assert_eq!(versions.checkout.current(), first);
    for commit in &versions.commits[..2] {
        let own = versions
            .checkout
            ._folder
            .path()
            .join("co-update/versions")
            .join(commit);
        assert!(own.join("tried.json").exists() && !own.join("checkout").exists());
    }
    // The version before is not tried again: it has served.
    let tried = versions.tried.lock().whole().clone();
    assert_eq!(tried.len(), 1);
}

/// A checkout's own program is built, and a pinned one installed, by the compiler of its own folder. Breaks: leave rustup's
/// folder before it on `PATH`; or start cargo in the checkout, above which others may write its settings.
#[test]
fn an_update_builds_with_the_compiler_of_its_own_folder() {
    for pinned in [false, true] {
        let mut checkout = Checkout::open();
        if pinned {
            checkout.depend(r#"{ path = "../rust/crates/co-cli" }"#);
        }
        let marks = checkout.own_compiler();

        let ran = checkout.update(&[]);

        assert_eq!(ran.result, Ok(()), "{}", ran.err);
        assert_eq!(checkout.builds(), 1);
        assert_eq!(
            fs::read_to_string(&marks).unwrap_or_default(),
            "",
            "{pinned}"
        );
    }
}

/// Breaks: have `cargo update` start in the checkout; or have a trial find rustup's compiler.
#[test]
fn a_version_is_pinned_and_tried_with_the_compiler_of_its_own_folder() {
    let mut versions = Versions::open("trial = [[\"rustc\", \"--version\"]]\n");
    let marks = versions.checkout.own_compiler();

    let opened = versions.go("0.3.0").expect("a request");

    assert!(opened.contains(&Origin::link(1).to_string()), "{opened}");
    assert_eq!(fs::read_to_string(&marks).unwrap_or_default(), "");
}

/// The daemon starts a version with launchd's `PATH`, which has no cargo. Break: start cargo with the caller's own `PATH`.
#[test]
fn a_version_finds_cargo_where_rustup_puts_it() {
    let mut versions =
        Versions::open("trial = [[\"/bin/sh\", \"-c\", \"cargo --version\"]]\n");
    let folder = versions.checkout._folder.path().to_owned();
    let (tools, home) = (folder.join("tools"), folder.join("home"));
    fs::create_dir_all(home.join(".cargo/bin")).expect("rustup's folder");
    fs::rename(tools.join("cargo"), home.join(".cargo/bin/cargo")).expect("cargo moves");
    let env = &mut versions.checkout.env.0;
    env.remove(&OsString::from("CARGO_HOME"));
    env.insert("HOME".into(), home.into());
    env.insert(
        "PATH".into(),
        format!("{}:/usr/bin:/bin", tools.display()).into(),
    );

    let opened = versions.go("0.3.0").expect("a request");

    assert!(opened.contains(&Origin::link(1).to_string()), "{opened}");
}

/// A version that lays another text brings it in its own request, which then changes more than the pin. Breaks: lay
/// nothing; leave the text out of the request; hand it to the daemon as one that merges by itself.
#[test]
fn a_version_brings_the_texts_that_it_lays() {
    let mut versions = Versions::open("# lays another text\n");
    versions.by_itself = true;

    let End::Opened(opened) = versions.end() else {
        panic!("no request");
    };

    let head = versions.origin.run(&["rev-parse", "co-0.3.0"]);
    let changed = versions
        .origin
        .run(&["diff", "--name-only", "main", "co-0.3.0"]);
    assert_eq!(changed, "build/co/Cargo.toml\nbuild/laid.txt");
    assert_eq!(opened.laid, ["build/laid.txt"]);
    let body = versions.requests.lock().whole()[0].1.clone();
    assert!(
        body.contains("`build/laid.txt` is the text that this version lays"),
        "{body}"
    );
    // A draft that no call of the daemon offered yet is told of with the same texts.
    versions.drafts = true;
    assert_eq!(versions.end(), End::Opened(opened));
    let refused = versions
        .merges(&head)
        .expect_err("more than the pin")
        .to_string();
    assert!(
        refused.ends_with("changes build/laid.txt, which is no part of the pin"),
        "{refused}"
    );
}

/// Another program of the company fetches main at the same push, so git gives the ref up. Break: end at a fetch that
/// failed though the ref moved.
#[test]
fn a_version_goes_on_where_another_fetch_moved_main_under_its_own() {
    let versions = Versions::open("trial = []\n");
    let git = versions.checkout._folder.path().join("tools/git");
    // The first fetch of main finds the ref changed under it.
    git.script(
        "#!/bin/sh\nmet=\"${0%/*}/met\"\ncase \"$*\" in\n*fetch*:refs/remotes/origin/main)\n  if [ ! -e \"$met\" ]; then\n    : > \"$met\"\n    \
         /usr/bin/git update-ref -d refs/remotes/origin/main\n    echo 'cannot lock ref' >&2\n    exit 1\n  fi ;;\nesac\nexec /usr/bin/git \"$@\"\n",
    )
    .expect("a git");

    let opened = versions.go("0.3.0").expect("a request");

    assert!(git.with_file_name("met").exists());
    assert!(opened.contains(&Origin::link(1).to_string()), "{opened}");
}

/// Breaks: take the newest version before the open request; take a draft for a release.
#[test]
fn next_ends_the_open_request_before_a_newer_version_begins() {
    let mut versions = Versions::open("");
    let opened = versions.go("next").expect("a request");
    versions.draft = "";
    let waits = versions
        .go("next")
        .expect_err("an approval is missing")
        .to_string();
    versions.approved = true;
    let live = versions.go("next").expect("live");
    versions.draft = "0.4.0";
    let after = versions.go("next").expect("an answer");

    assert!(opened.starts_with("next: `co version 0.3.0`\n"), "{opened}");
    assert!(waits.contains("waits for an approval"), "{waits}");
    assert!(
        live.ends_with(&format!("live: {}\n", own(&versions.commits[1]))),
        "{live}"
    );
    assert_eq!(
        after,
        format!("nothing newer than {} is out\n", own(&versions.commits[1]))
    );
    assert_eq!(versions.requests.lock().whole().len(), 1);
}

impl Versions {
    /// A company that tried 0.4.0, whose request 1 is not merged yet and whose commit is told beside it; 0.3.0 is the newest
    /// version that GitHub shows from here on.
    fn with_newer_tried() -> (Versions, String) {
        let mut versions = Versions::open(BY_DAEMON);
        let answers = [&[WRONG][..], &[RELEASED], &[WRONG; 4]].concat();
        versions.server =
            Releases::open(answers.into_iter().map(Releases::holds).collect());
        versions.approved = true;
        versions.go("0.4.0").expect("a request");
        let head = versions.origin.run(&["rev-parse", "co-0.4.0"]);
        (versions, head.trim().to_owned())
    }

    /// A company whose main came to name 0.4.0 while the request of 0.3.0 stood open, which is request 2.
    fn with_older_open() -> Versions {
        let (versions, _) = Versions::with_newer_tried();
        versions.go("0.3.0").expect("a request");
        versions.merged(1);
        versions
    }

    /// Whether the merge of `head`, a request of the company's own repository, is let through.
    fn lets_merge(
        &self,
        head: &str,
        reverts: Option<PullRequestRef>,
    ) -> Result<(), String> {
        let (_, env) = self.world();
        let builds = self.checkout._folder.path().join("co-update");
        let request = MergeRequest {
            pr: Origin::link(2),
            reverts,
            ..Versions::merge_of(head)
        };
        let asked = MergeNotes::of((&self.checkout.root, &env, &builds), None)
            .lets(&request)
            .map_err(|why| why.to_string())?;
        assert_eq!(asked, None);
        Ok(())
    }
}

/// The request of a newer version merges after a call read main and before it looks for open requests, or during the trial.
/// Breaks: try the older version though main moved before; open its request though main moved during its trial.
#[test]
fn a_version_gets_no_request_once_main_names_a_newer_one() {
    for (in_trial, tried) in [(false, 1), (true, 2)] {
        let (mut versions, commit) = Versions::with_newer_tried();
        // It merged: GitHub shows its request as open no more.
        versions.requests.lock().whole()[0].0.clear();
        if !in_trial {
            versions.server = Releases::open(vec![Releases::holds(WRONG); 4]);
        }
        let lands = Some(Lands {
            origin: versions.origin.clone(),
            commit,
        });
        match in_trial {
            true => versions.in_trial = lands,
            false => versions.before_trial = lands,
        }
        versions.by_itself = true;

        let end = versions.once();

        assert_eq!(end, End::Live, "in the trial: {in_trial}");
        assert_eq!(versions.requests.lock().whole().len(), 1);
        assert_eq!(versions.tried.lock().whole().len(), tried);
        assert!(!versions.branches().contains("co-0.3.0"));
    }
}

/// Breaks: try the older version anew over the newer one, which has it merge; leave its request open; take the closed request
/// for somebody's no.
#[test]
fn an_open_request_that_lies_behind_main_is_closed() {
    let mut versions = Versions::with_older_open();
    let tried = versions.tried.lock().whole().len();
    versions.by_itself = true;

    let live = versions.once();
    let newest = versions.once();

    assert_eq!((live, newest), (End::Live, End::Newest));
    assert_eq!(versions.tried.lock().whole().len(), tried);
    let ended = versions.ended.lock().whole().clone();
    let [(pr, why)] = &ended[..] else {
        panic!("{ended:?}");
    };
    assert_eq!(*pr, Origin::link(2));
    let [older, newer] = [1, 2].map(|at| own(&versions.commits[at]));
    assert_eq!(
        *why,
        format!(
            "Main names {newer} by now, which is newer than {older} and holds all of it."
        )
    );
}

/// Breaks: bring an older version by its number; let a merge by hand or the daemon's own take main back; refuse the request of
/// `co version back`, one that takes a named merge back, or a branch that began before main's last move.
#[test]
fn only_a_way_back_takes_main_to_an_older_version() {
    let versions = Versions::with_older_open();
    let began_before = versions.origin.run(&["rev-parse", "main~1"]);
    let refused = versions.go("0.3.0").expect_err("it is older").to_string();
    // Its pin over what main names now, as another trial would leave it.
    versions.origin.run(&["checkout", "-q", "main"]);
    versions
        .origin
        .run(&["checkout", "-q", "co-0.3.0", "--", "build/co/Cargo.toml"]);
    versions.origin.run(&["checkout", "-q", "--detach"]);
    let head = versions.origin.commit_all("older");
    let tried = versions
        .checkout
        ._folder
        .path()
        .join("co-update/versions")
        .join(&versions.commits[1])
        .join("tried.json");
    fs::write(&tried, format!("{{\"head\":\"{head}\",\"back\":false}}"))
        .expect("its trial");

    let by_hand = versions.lets_merge(&head, None).expect_err("it is older");
    let by_itself = versions.merges(&head).expect_err("it is older").to_string();
    versions
        .lets_merge(&head, Some(Origin::link(1)))
        .expect("the owner's yes");
    versions
        .lets_merge(began_before.trim(), None)
        .expect("it moves no pin");
    versions.go("0.4.0").expect("live");
    versions.go("back").expect("a request");
    let back = versions
        .branches()
        .lines()
        .find(|branch| branch.starts_with("co-back-"))
        .map(|branch| versions.origin.run(&["rev-parse", branch]))
        .expect("its branch");
    versions.lets_merge(back.trim(), None).expect("a way back");
    assert!(versions.version(back.trim()).expect("its trial").moves.back);

    let [older, newer] = [1, 2].map(|at| own(&versions.commits[at]));
    let behind = format!("{older} lies behind {newer}, which main names");
    for why in [refused, by_hand, by_itself] {
        assert!(
            why.contains(&behind) && why.contains("`co version back`"),
            "{why}"
        );
    }
}

/// Break: take a version that serves for one that passed its look.
#[test]
fn next_looks_again_before_a_newer_version_begins() {
    let mut versions = Versions::open("look = [[\"/bin/test\", \"-e\", \"looks-well\"]]");
    versions.go("next").expect("a request");
    versions.approved = true;
    versions.go("next").expect_err("the look fails");
    versions.draft = "";
    let again = versions.go("next").expect_err("the look fails").to_string();
    fs::write(versions.checkout.root.join("looks-well"), "").expect("a file");
    let live = versions.go("next").expect("live");

    assert!(again.contains("the step `look`"), "{again}");
    assert!(
        live.starts_with("next: `co version 0.3.0`\n") && live.contains("live: "),
        "{live}"
    );
    assert_eq!(versions.requests.lock().whole().len(), 1);
}

/// Breaks: try it again without an answer; try it again after one.
#[test]
fn next_waits_for_an_answer_after_a_trial_that_failed() {
    let mut versions = Versions::open("");
    versions.faulty = true;
    let failed = versions
        .go("next")
        .expect_err("the trial fails")
        .to_string();
    versions.faulty = false;
    let waits = versions.go("next").expect_err("no answer yet").to_string();
    let done = versions.done("the next one mends it").expect("an answer");
    let unasked = versions
        .done("again")
        .expect_err("nothing waits")
        .to_string();

    for told in [failed, waits] {
        assert!(
            told.contains("a take is not refused")
                && told.contains("co version next --done"),
            "{told}"
        );
    }
    assert!(done.starts_with("nothing newer than "), "{done}");
    assert!(unasked.contains("nothing waits for --done"), "{unasked}");
    assert_eq!(versions.tried.lock().whole().len(), 1);
}

/// Break: wait for an answer about the version that serves.
#[test]
fn next_goes_on_once_a_version_that_failed_its_trial_went_live_by_its_number() {
    let mut versions = Versions::open("");
    versions.faulty = true;
    versions.go("next").expect_err("the trial fails");
    versions.faulty = false;
    versions.approved = true;
    versions.go("0.3.0").expect("a request");
    versions.go("0.3.0").expect("live");

    let next = versions.go("next").expect("an answer");
    assert!(next.starts_with("nothing newer than "), "{next}");
}

/// Break: wait for an answer about a version that is older than the one that serves.
#[test]
fn next_goes_on_once_a_newer_version_than_the_one_that_failed_went_live() {
    let mut versions = Versions::open("");
    versions.faulty = true;
    versions.go("next").expect_err("the trial fails");
    versions.faulty = false;
    versions.approved = true;
    versions.draft = "";
    versions.server = Releases::open(vec![Releases::holds(WRONG); 4]);
    versions.go("0.4.0").expect("a request");
    versions.go("0.4.0").expect("live");
    let next = versions.go("next").expect("an answer");
    assert!(next.starts_with("nothing newer than "), "{next}");
}

/// Break: take the version that the company left for the newest.
#[test]
fn next_does_not_bring_back_what_the_company_went_back_from() {
    let mut versions = Versions::open("");
    versions.approved = true;
    for to in ["0.3.0", "0.3.0", "back", "back"] {
        versions.go(to).expect("a step");
    }
    let waits = versions.go("next").expect_err("no answer yet").to_string();
    let done = versions.done("a newer one mends it").expect("an answer");

    assert!(
        waits.contains(&format!(
            "{}: the company went back from it",
            versions.commits[1]
        )),
        "{waits}"
    );
    assert!(done.starts_with("nothing newer than "), "{done}");
}

/// Its trial failed for a cause elsewhere, which is mended. Breaks: pass the version over; take `--again` where nothing waits.
#[test]
fn next_tries_a_version_again_once_its_cause_is_mended() {
    let mut versions = Versions::open("");
    versions.faulty = true;
    let failed = versions
        .go("next")
        .expect_err("the trial fails")
        .to_string();
    versions.faulty = false;
    versions.again = true;
    let opened = versions.go("next").expect("a request");
    let unasked = versions.go("next").expect_err("nothing waits").to_string();

    assert!(failed.contains("`co version next --again`"), "{failed}");
    assert!(opened.contains(&Origin::link(1).to_string()), "{opened}");
    assert!(
        unasked.contains("nothing waits for --done or --again"),
        "{unasked}"
    );
    assert_eq!(versions.tried.lock().whole().len(), 2);
}

/// What the company went back for is mended elsewhere. Each case with and without a call before that names the way back.
/// Breaks: leave the version anew in the call that tries it; ask for `--again` before the way back is known.
#[test]
fn next_tries_a_version_again_that_the_company_went_back_from() {
    for asked_before in [true, false] {
        let mut versions = Versions::open("");
        versions.approved = true;
        for to in ["0.3.0", "0.3.0", "back", "back"] {
            versions.go(to).expect("a step");
        }
        if asked_before {
            let waits = versions.go("next").expect_err("no answer yet").to_string();
            assert!(waits.contains("`co version next --again`"), "{waits}");
        }
        versions.again = true;
        let opened = versions.go("next").expect("a request");
        versions.again = false;
        let live = versions.go("next").expect("live");

        assert!(opened.contains(&Origin::link(3).to_string()), "{opened}");
        assert!(
            live.starts_with("next: `co version 0.3.0`\n") && live.contains("live: "),
            "{live}"
        );
    }
}

/// The daemon's call finds the way back anew. Breaks: forget with the answer that the version was left; keep `--again`
/// past the trial that it asks for.
#[test]
fn the_daemon_tries_a_version_again_that_the_company_went_back_from() {
    let mut versions = Versions::open(BY_DAEMON);
    versions.approved = true;
    for to in ["0.3.0", "0.3.0", "back", "back"] {
        versions.go(to).expect("a step");
    }
    let again = |versions: &mut Versions| {
        versions.by_itself = false;
        versions.again = true;
        versions.go("next").expect("an answer");
        assert_eq!(versions.told(), Some(End::Answered));
        versions.by_itself = true;
        versions.again = false;
        versions.end()
    };
    versions.faulty = true;
    let before = versions.tried.lock().whole().len();
    let failed = again(&mut versions);
    let waits = versions.end();
    assert_eq!(versions.tried.lock().whole().len(), before + 1);
    versions.faulty = false;
    let opened = again(&mut versions);

    for stopped in [failed, waits] {
        assert!(
            matches!(&stopped, End::Stopped(why) if why.contains("a take is not refused")),
            "{stopped:?}"
        );
    }
    assert!(matches!(&opened, End::Opened(_)), "{opened:?}");
}

/// The way back from a version that laid another text undoes that text too, and says so: the check before a merge lets a
/// text pass by that word alone. Break: name none.
#[test]
fn a_way_back_names_the_texts_that_it_undoes() {
    let mut versions = Versions::open("# lays another text\n");
    versions.approved = true;
    versions.go("0.3.0").expect("a request");
    versions.go("0.3.0").expect("live");

    versions.go("back").expect("a request");

    let (branch, body) = versions.requests.lock().whole()[1].clone();
    let changed = versions
        .origin
        .run(&["diff", "--name-only", "main", &branch]);
    assert_eq!(changed, "build/co/Cargo.toml\nbuild/laid.txt");
    assert!(body.contains("- `build/laid.txt` goes back too."), "{body}");
}

/// The settings of a company whose daemon brings the versions.
const BY_DAEMON: &str = "[next]\nrow = \"T-0001/Menu\"\n";

/// Where the daemon brings the versions it goes on after a call by hand. Break: write nothing of such a call.
#[test]
fn the_daemon_goes_on_where_a_call_by_hand_ended() {
    let mut versions = Versions::open(BY_DAEMON);
    let opened = versions.go("0.3.0").expect("a request");
    let offered = versions.told();
    versions.approved = true;
    versions.go("0.3.0").expect("live");

    assert!(opened.contains("the daemon links it"), "{opened}");
    assert!(
        matches!(&offered, Some(End::Opened(opened)) if opened.pr == Origin::link(1)),
        "{offered:?}"
    );
    assert_eq!(versions.told(), Some(End::Live));
}

impl Versions {
    /// A company whose 0.3.0 has its request and its approvals, and serves for `after` before its log is read; 0.4.0 is out.
    /// Each look runs `look` in the work folder first.
    fn watched(after: &str, look: &str) -> Versions {
        let mut versions = Versions::open(&format!(
            "look = [[\"/bin/sh\", \"-c\", \"cd .. && {look}\"]]\n\
         log = {{ file = \"daemon.log\", after = \"{after}\", before = \"1h\" }}\n{BY_DAEMON}"
        ));
        let answers = [&[RELEASED; 3][..], &[WRONG; 4]].concat();
        versions.server =
            Releases::open(answers.into_iter().map(Releases::holds).collect());
        fs::write(versions.checkout._folder.path().join("daemon.log"), "")
            .expect("the log");
        versions.draft = "";
        versions.approved = true;
        versions.go("0.3.0").expect("a request");
        versions
    }
}

/// The next version has its request before the look at the one that serves ends, and merges only once that passed. Breaks:
/// sleep until the log is read; merge beside a look that failed; go to the open request before the look.
#[test]
fn the_next_version_is_tried_during_the_look_and_merges_after_it() {
    let versions = Versions::watched(
        "2s",
        "date -u '+%Y-%m-%dT%H:%M:%S.999Z ERROR co_door: a broken pipe' >> daemon.log",
    );

    let failed = versions.go("0.3.0").expect_err("a new fault").to_string();

    let next = Origin::link(2);
    assert!(failed.contains("the step `look`"), "{failed}");
    assert!(
        matches!(versions.told(), Some(End::Opened(opened)) if opened.pr == next),
        "{:?}",
        versions.told()
    );
    let head = versions.origin.run(&["rev-parse", "co-0.4.0"]);
    let early = versions
        .merges(&head)
        .expect_err("the look failed")
        .to_string();
    let serves = own(&versions.commits[1]);
    assert_eq!(
        early,
        format!("{serves}, which serves, has not passed its look")
    );

    let again = versions
        .go("next")
        .expect_err("the fault stands")
        .to_string();
    assert!(again.contains("the step `look`"), "{again}");
    let live = versions
        .go_on("next", Some("a caller went away"))
        .expect("live");
    assert!(live.ends_with(&format!("live: {serves}\n")), "{live}");
    versions.merges(&head).expect("the look passed");
    assert_eq!(versions.requests.lock().whole().len(), 2);
}

/// The version after one that the company went back from holds its fault, though its request was open before. Breaks: go on
/// with that request before an answer; let it merge as it was tried; open a second one.
#[test]
fn a_way_back_has_the_open_request_of_the_next_version_wait_for_an_answer() {
    let mut versions = Versions::watched(
        "2s",
        "date -u '+%Y-%m-%dT%H:%M:%S.999Z ERROR co_door: a broken pipe' >> daemon.log",
    );
    versions.go("0.3.0").expect_err("a new fault");
    let origin = versions.origin.clone();
    let head = || origin.run(&["rev-parse", "co-0.4.0"]);
    let before = head();

    versions.go("back").expect("a request");
    versions.go("back").expect("live");

    let asks = versions.go("next").expect_err("no answer yet").to_string();
    assert!(asks.contains("the company went back from it"), "{asks}");
    let early = versions
        .merges(&before)
        .expect_err("another main")
        .to_string();
    assert_eq!(
        early,
        format!("{before} was tried over another version than main names now")
    );
    versions.done("0.4.0 mends it").expect("an answer");
    versions.by_itself = true;
    let anew = versions.go("next").expect("a trial");
    assert!(anew.contains("it is tried anew"), "{anew}");
    assert!(
        matches!(versions.told(), Some(End::Opened(opened))
            if opened.pr == Origin::link(2) && opened.head.as_str() == head()),
        "{:?}",
        versions.told()
    );
    assert_ne!(head(), before);
    versions
        .merges(&head())
        .expect("it was tried over what main names");
    assert_eq!(versions.requests.lock().whole().len(), 3);
}

/// A trial of the next version that fails is told by the call after the look, which says in whole seconds how long it still
/// reads the log. Breaks: end the look with it; say the time to the millisecond.
#[test]
fn a_look_passes_beside_a_next_version_that_fails_its_trial() {
    let mut versions = Versions::watched("2s", "true");
    versions.faulty = true;

    let live = versions.go("0.3.0").expect("live");

    assert!(live.contains("the next version waits: "), "{live}");
    let left = live
        .lines()
        .find_map(|line| line.strip_prefix("serves; its log is read in "))
        .expect(&live);
    assert!(!left.contains("ms"), "{live}");
    assert!(
        live.ends_with(&format!("live: {}\n", own(&versions.commits[1]))),
        "{live}"
    );
    assert_eq!(versions.told(), Some(End::Live));
    let stopped = versions.go("next").expect_err("no answer yet").to_string();
    assert!(stopped.contains("a take is not refused"), "{stopped}");
}

/// Break: look for the next version once alone, as the look begins.
#[test]
fn a_version_that_comes_out_during_the_look_is_tried_then() {
    let mut versions = Versions::watched("3s", "true");
    versions.by_itself = true;
    versions.merged(1);
    let answers = [&[RELEASED][..], &[WRONG; 4]].concat();
    versions.server = Releases::open(answers.into_iter().map(Releases::holds).collect());
    let folder = versions.checkout._folder.path().join("co-update/versions");
    let known = folder.join("known.json");
    // The first look for a newer version reads this, and stops at it.
    assert!(
        Command::new("mkfifo")
            .arg(&known)
            .status()
            .expect("mkfifo")
            .success()
    );

    let (ends, ended) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(|| ends.send(versions.go("next").map_err(|e| e.to_string())));
        // A pipe that nobody reads yet does not open so.
        let mut pipe = OpenOptions::new();
        pipe.write(true).custom_flags(O_NONBLOCK);
        let mut read = loop {
            match (
                pipe.open(&known),
                ended.recv_timeout(Duration::from_millis(20)),
            ) {
                (Ok(read), _) => break read,
                (Err(_), Err(mpsc::RecvTimeoutError::Timeout)) => {}
                (Err(_), ended) => {
                    panic!("it ended without a look for a newer version: {ended:?}")
                }
            }
        };
        read.write_all(b"no table").expect("the look reads it");
        drop(read);
        fs::remove_file(&known).expect("the pipe");
        versions.go("next").expect("it knocks");
        ended.recv().expect("the first one").expect("live");
    });

    assert_eq!(versions.told(), Some(End::Live));
    assert_eq!(versions.requests.lock().whole().len(), 2);
}

/// An answer is kept while the log of the version before is still to be read, and the call that waits for it goes on.
/// Breaks: refuse the answer as long as that call is under way; tell that call nothing; take an answer that nothing asked
/// for.
#[test]
fn an_answer_beside_a_look_has_the_next_version_tried_at_once() {
    let mut versions = Versions::watched("5s", "true");
    versions.asks_as(2);
    let (read, mut write) = io::pipe().expect("a pipe");
    let mut lines = BufReader::new(read)
        .lines()
        .map(|line| line.expect("a line"));
    let next = Origin::link(2);

    thread::scope(|scope| {
        let versions = &versions;
        let look = scope.spawn(move || {
            versions
                .writes("0.3.0", (None, None), &mut write)
                .map_err(|e| e.to_string())
        });
        lines
            .find(|line| line.starts_with("the next version waits: "))
            .expect("the note stops it");
        let kept = versions.done("named it").expect("an answer");
        lines
            .find(|line| line.starts_with(&format!("{next} names ")))
            .expect("the request of the next version");
        let unasked = versions.done("named it").expect_err("no question");

        assert!(
            kept.contains("the daemon goes on with `co version 0.5.0`"),
            "{kept}"
        );
        assert_eq!(
            unasked.to_string(),
            "stopped at the step `checks`: nothing waits for --done or --again"
        );
        look.join().expect("the look").expect("live");
    });
    assert_eq!(versions.told(), Some(End::Live));
}

/// Break: hand the daemon a request that the call links itself.
#[test]
fn a_request_linked_by_hand_is_not_the_daemon_s() {
    let mut versions = Versions::open(BY_DAEMON);
    versions.row = Some("T-0001/Menu".parse().expect("a row"));
    versions.go("0.3.0").expect("a request");
    assert_eq!(versions.told(), None);
}

/// Break: write how far a call came where no daemon reads it.
#[test]
fn a_call_by_hand_is_told_to_no_daemon_where_members_bring_the_versions() {
    let versions = Versions::open("");
    versions.go("0.3.0").expect("a request");
    assert_eq!(versions.told(), None);
}

/// Breaks: write nothing where a trial fails; take a question that had no answer for a stop, or a wait for
/// somebody's word for such a question.
#[test]
fn a_call_of_the_daemon_writes_what_stopped_it() {
    let mut versions = Versions::open("");
    versions.by_itself = true;
    versions.approved = true;
    versions.faulty = true;
    let away = versions.origin.with_extension("away");
    fs::rename(&versions.origin, &away).expect("no origin");
    let missed = versions.once();
    fs::rename(&away, &versions.origin).expect("the origin again");
    let stopped = versions.once();

    assert!(matches!(&missed, End::Missed(_)), "{missed:?}");
    for stopped in [stopped, versions.once()] {
        assert!(
            matches!(&stopped, End::Stopped(why) if why.contains("a take is not refused")),
            "{stopped:?}"
        );
    }
}

/// Breaks: open a request beside as many drafts as may be; try the version first; or take it for a step that a later call may
/// pass, of which a lead hears at the second one alone.
#[test]
fn a_version_stops_where_no_draft_more_may_be_open() {
    let mut versions = Versions::open("");
    versions.by_itself = true;
    let why = "acme/company has 3 drafts: 5, 6, 7";
    versions.full = Some(why.to_owned());
    let stopped = versions.once();
    assert!(
        matches!(&stopped, End::Stopped(said) if said.contains(why)),
        "{stopped:?}"
    );
    assert!(versions.requests.lock().whole().is_empty());
    assert!(versions.tried.lock().whole().is_empty(), "no trial ran");

    versions.full = None;
    let opened = versions.once();
    assert!(matches!(&opened, End::Opened(_)), "{opened:?}");
}

/// Break: look at the open drafts before the trial alone.
#[test]
fn a_version_stops_where_the_last_place_was_taken_during_its_trial() {
    let mut versions = Versions::open("");
    versions.by_itself = true;
    let why = "acme/company has 3 drafts: 5, 6, 7";
    versions.full = Some(why.to_owned());
    versions.places = 1;
    let stopped = versions.once();
    assert!(
        matches!(&stopped, End::Stopped(said) if said.contains(why)),
        "{stopped:?}"
    );
    assert_eq!(versions.tried.lock().whole().len(), 1, "its trial ran");
    assert!(versions.requests.lock().whole().is_empty());
}

/// Break: stop where the daemon does not tell how many drafts are open.
#[test]
fn a_version_goes_on_beside_a_daemon_that_does_not_answer() {
    let mut versions = Versions::open("");
    versions.by_itself = true;
    versions.deaf = true;
    let opened = versions.once();
    assert!(matches!(&opened, End::Opened(_)), "{opened:?}");
}

/// Break: merge the open request.
#[test]
fn a_call_of_the_daemon_merges_nothing_and_writes_how_far_it_came() {
    let mut versions = Versions::open("");
    versions.by_itself = true;
    versions.approved = true;
    let opened = versions.once();
    let waits = versions.once();
    let stood = versions.branches();
    versions.merged(1);
    let live = versions.once();
    let newest = versions.once();

    assert!(
        matches!(&opened, End::Opened(opened) if opened.pr == Origin::link(1)),
        "{opened:?}"
    );
    assert_eq!((waits, stood.as_str()), (End::Waits, "co-0.3.0"));
    assert_eq!((live, newest), (End::Live, End::Newest));
}

/// Breaks: open the request of a version anew once somebody closed it; take a read that failed for one that nobody closed.
#[test]
fn next_takes_a_closed_request_for_a_no() {
    let mut versions = Versions::open("");
    versions.go("next").expect("a request");
    versions.closed = true;
    versions.told = false;
    let unread = versions
        .go("next")
        .expect_err("no answer of GitHub")
        .to_string();
    versions.told = true;
    let waits = versions.go("next").expect_err("no answer yet").to_string();
    let done = versions.done("the next one is better").expect("an answer");

    assert!(unread.contains("does not tell what became of"), "{unread}");
    assert!(
        waits.contains("the request of 0.3.0, was closed"),
        "{waits}"
    );
    assert!(done.starts_with("nothing newer than "), "{done}");
    assert_eq!(versions.requests.lock().whole().len(), 1);
}

/// A release takes the notes of its changes into one text, so a note counts though the version has its file no longer.
/// Breaks: read the files of the version alone; ask of a note twice; open one by the name that git puts in quotes.
#[test]
fn next_waits_until_the_company_did_what_a_note_says() {
    let mut versions = Versions::open("");
    let program = versions.checkout._folder.path().join("program");
    let note = program.join("changes").join("a \"clé\".do.md");
    fs::write(&note, "- **Name a key** in `x.toml`.\n").expect("a note");
    program.commit_all("a change");
    fs::remove_file(&note).expect("no note");
    versions.commits[1] = program.commit_all("a release");
    program.run(&["tag", "0.5.0"]);

    let waits = versions.go("next").expect_err("no answer yet").to_string();
    let tried = versions.tried.lock().whole().len();
    let opened = versions.done("named it").expect("a request");
    versions.approved = true;
    let live = versions.go("next").expect("live");

    assert!(
        waits.contains(
            "0.5.0 asks something of the company:\n- **Name a key** in `x.toml`."
        ),
        "{waits}"
    );
    assert_eq!(tried, 0);
    assert!(opened.starts_with("next: `co version 0.5.0`\n"), "{opened}");
    assert!(live.contains("live: "), "{live}");
}

/// The merge into co's repository asks what its note says, and the version stops for no note that was answered there.
/// Breaks: let a merge with a note pass without an answer, or one with an answer to nothing; take the notes that main has
/// already for its own; key the answer by a commit; keep it for each note of the version; or say nothing of the answer as
/// the version passes it.
#[test]
fn a_note_answered_at_its_merge_stops_no_version() {
    for squashes in [false, true] {
        let mut versions = Versions::open("");
        versions.squashes = squashes;
        let program = versions.checkout._folder.path().join("program");
        let note = |name: &str, text: &str| {
            // git keeps no empty folder over a change of the branch.
            fs::create_dir_all(program.join("changes")).expect("a folder");
            fs::write(program.join("changes").join(name), text).expect("a note");
            program.commit_all(name)
        };
        let plain = program.run(&["rev-parse", "main"]).trim().to_owned();
        note("old.do.md", "- **Lay the lock.**\n");
        program.run(&["checkout", "-q", "-b", "a-key", &plain]);
        let head = note("a-key.do.md", "- **Name a key** in `x.toml`.\n");
        program.run(&["checkout", "-q", "main"]);

        let unasked = versions
            .at_merge(&plain, Some("named it"))
            .expect_err("it asks nothing");
        let waits = versions.at_merge(&head, None).expect_err("no answer yet");
        versions
            .at_merge(&head, Some("lead-1 names it"))
            .expect("merged");
        versions.commits[1] = program.run(&["rev-parse", "main"]).trim().to_owned();
        program.run(&["tag", "0.5.0"]);
        let open = versions.go("next").expect_err("one is open").to_string();
        let opened = versions.done("laid it").expect("a request");

        assert!(unasked.contains("leave out --done"), "{unasked}");
        assert!(
            waits.contains(
                "asks something of the company:\n- **Name a key** in `x.toml`.\n"
            ) && waits.contains("--done \"")
                && !waits.contains("Lay the lock"),
            "{waits}"
        );
        assert!(
            open.contains("Lay the lock") && !open.contains("Name a key"),
            "{open}"
        );
        assert!(opened.starts_with("next: `co version 0.5.0`\n"), "{opened}");
        let answered = "- **Name a key** in `x.toml`.\n  - Answer: lead-1 names it\n";
        let request = versions.requests.lock().whole()[0].1.clone();
        for text in [&opened, &request] {
            assert!(text.contains(answered), "{text}");
        }
    }
}

/// A later merge may ask more by a note that main has already. Breaks: ask of new notes alone, at the merge or at the
/// version; key an answer by the path alone; or print an older text of the note.
#[test]
fn a_changed_note_is_asked_again() {
    let mut versions = Versions::open("");
    let program = versions.checkout._folder.path().join("program");
    let first = "- **Name a key** in `x.toml`.\n";
    let more = format!("{first}- **Delete the old one.**\n");
    let on_branch = |name: &str, text: &str| {
        program.run(&["checkout", "-q", "-b", name]);
        fs::create_dir_all(program.join("changes")).expect("a folder");
        fs::write(program.join("changes/a-key.do.md"), text).expect("a note");
        let head = program.commit_all(name);
        program.run(&["checkout", "-q", "main"]);
        head
    };
    let one = on_branch("one", first);
    versions.at_merge(&one, Some("named it")).expect("merged");
    let two = on_branch("two", &more);

    let waits = versions.at_merge(&two, None).expect_err("it asks more");
    // It merges on GitHub, where nobody is asked.
    program.run(&["merge", "-q", "--ff-only", &two]);
    versions.commits[1] = two;
    program.run(&["tag", "0.5.0"]);
    let open = versions.go("next").expect_err("no answer yet").to_string();
    versions.done("deleted it").expect("a request");

    assert!(waits.contains(&more), "{waits}");
    assert!(open.contains(&more), "{open}");
    assert_eq!(open.matches("Name a key").count(), 1, "{open}");
}

/// GitHub may leave it open how a merge ended. Break: keep the answer once the merge is known.
#[test]
fn an_answer_outlasts_a_merge_whose_end_is_not_known() {
    let mut versions = Versions::open("");
    let program = versions.checkout._folder.path().join("program");
    program.run(&["checkout", "-q", "-b", "a-key"]);
    let head = versions.noted();
    program.run(&["checkout", "-q", "main"]);

    versions
        .asked_at_merge(&head, Some("named it"))
        .expect("an answer");
    program.run(&["merge", "-q", "--ff-only", &head]);
    versions.commits[1] = head;
    let opened = versions.go("next").expect("a request");

    assert!(opened.contains("  - Answer: named it\n"), "{opened}");
}

/// The session of who answers may start no sandbox. Breaks: try the version in the call that answers; tell the daemon
/// nothing; lose the answer.
#[test]
fn the_daemon_goes_on_after_an_answer() {
    let mut versions = Versions::open(BY_DAEMON);
    versions.asks();
    let tried = |versions: &Versions| versions.tried.lock().whole().len();

    let noted = versions.done("named it").expect("an answer");
    assert_eq!(
        (versions.told(), tried(&versions)),
        (Some(End::Answered), 0)
    );
    versions.by_itself = true;
    versions.faulty = true;
    let failed = versions.end();
    versions.by_itself = false;
    versions.faulty = false;
    versions.again = true;
    let again = versions.go("next").expect("an answer");
    assert_eq!(
        (versions.told(), tried(&versions)),
        (Some(End::Answered), 1)
    );
    versions.by_itself = true;
    versions.again = false;
    let opened = versions.end();

    for said in [noted, again] {
        assert!(
            said.contains("the daemon goes on with `co version 0.5.0`")
                && said.contains("co-update/versions/next.log"),
            "{said}"
        );
    }
    assert!(matches!(&failed, End::Stopped(_)), "{failed:?}");
    assert!(matches!(&opened, End::Opened(_)), "{opened:?}");
}

/// A trial that fails is kept beside what was answered while it ran. Break: write what the call knew before its trial.
#[test]
fn an_answer_during_a_trial_outlasts_its_end() {
    let versions = Versions::open(BY_DAEMON);
    let [up, go] = versions.holds_trial("false", BY_DAEMON);

    thread::scope(|scope| {
        let first = scope.spawn(|| versions.go("next").map_err(|e| e.to_string()));
        fs::read_to_string(&up).expect("the trial runs");
        versions.noted();
        let kept = versions.done("named it");
        fs::write(&go, "go\n").expect("the trial goes on");
        let failed = first.join().expect("the first one").expect_err("it fails");

        let kept = kept.expect("an answer");
        assert!(kept.contains("goes on with `co version 0.5.0`"), "{kept}");
        assert!(failed.contains("the step `trial`"), "{failed}");
    });
    let past = versions.done("passed over").expect("one answer is left");

    assert!(past.contains("goes on with `co version 0.5.0`"), "{past}");
}

/// The daemon's request is for the row of the settings. Break: leave a call with a row of its own to the daemon.
#[test]
fn an_answer_with_a_row_opens_the_request_itself() {
    let mut versions = Versions::open(BY_DAEMON);
    versions.asks();
    versions.row = Some("T-0001/Menu".parse().expect("a row"));
    let opened = versions.done("named it").expect("a request");

    assert!(opened.starts_with("next: `co version 0.5.0`\n"), "{opened}");
    assert!(opened.contains("T-0001/Menu"), "{opened}");
    assert_eq!(versions.tried.lock().whole().len(), 1);
    assert_eq!(versions.requests.lock().whole().len(), 1);
    assert_eq!(versions.told(), None);
}

/// A version that came by its number has notes that nobody answered. Break: name `--done` alone, which passes the version
/// over.
#[test]
fn a_note_of_a_version_tried_again_is_answered_beside_again() {
    let mut versions = Versions::open("");
    versions.asks();
    versions.approved = true;
    for to in ["0.5.0", "0.5.0", "back", "back"] {
        versions.go(to).expect("a step");
    }

    versions.again = true;
    let waits = versions.go("next").expect_err("no answer yet").to_string();
    let opened = versions.done("named it").expect("a request");

    assert!(
        waits.contains("`co version next --again --done "),
        "{waits}"
    );
    assert!(opened.starts_with("next: `co version 0.5.0`\n"), "{opened}");
}

/// Break: merge on the trial's word alone.
#[test]
fn a_version_merges_only_while_its_program_is_the_pinned_one() {
    let mut versions = Versions::open("");
    versions.go("0.3.0").expect("a request");
    versions.approved = true;
    versions.server = Releases::open(vec![Releases::holds(WRONG); 4]);
    let refused = versions
        .go("0.3.0")
        .expect_err("another program")
        .to_string();

    assert!(refused.contains("the step `merge`"), "{refused}");
    assert_eq!(versions.branches(), "co-0.3.0");
}

/// Breaks: take the first change for the middle one; count from the version that main named, whatever passed a look.
#[test]
fn a_version_says_how_long_its_changes_waited() {
    let at = |minute: i64| {
        Timestamp::from_second(1_800_000_000 + 60 * minute).expect("a moment")
    };
    let waited = Waited::of(at(100), [at(90), at(10), at(80)])
        .expect("three changes")
        .to_string();
    assert_eq!(
        waited,
        "changes: 3; from a merge to serving: 20 min in the middle, 90 min at worst"
    );
    assert_eq!(Waited::of(at(100), []), None);

    let mut versions = Versions::open("");
    versions.draft = "";
    versions.approved = true;
    let answers = [&[RELEASED; 3][..], &[WRONG; 4]].concat();
    versions.server = Releases::open(answers.into_iter().map(Releases::holds).collect());
    versions.go("0.3.0").expect("a request");
    let first = versions.go("0.3.0").expect("live");
    versions.go("0.4.0").expect("a request");
    let second = versions.go("0.4.0").expect("live");
    assert!(
        !first.contains("changes: "),
        "nothing passed before: {first}"
    );
    assert!(
        second.contains("changes: 1; from a merge to serving: "),
        "{second}"
    );
}

/// What the daemon reads again right before it merges a version. Breaks: leave out the trial's record, the files, or the
/// program of the pinned checksum; look at the files of the last commit alone.
#[test]
fn the_daemon_merges_the_commit_that_passed_its_trial_and_changes_the_pin_alone() {
    let mut versions = Versions::open("");
    versions.go("0.3.0").expect("a request");
    let head = versions.origin.run(&["rev-parse", "co-0.3.0"]);
    versions.merges(&head).expect("it passed");
    let moved = versions.version(&head).expect("it passed");
    assert_eq!(
        [&moved.head, &moved.moves.from, &moved.moves.to].map(Sha::as_str),
        [&*head, &versions.commits[0], &versions.commits[1]]
    );
    assert!(!moved.moves.back);

    let made = |tree: &str, parent: &str| {
        let commit = [
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit-tree",
            tree,
            "-m",
            "more",
        ];
        let made = versions
            .checkout
            .git(&[&commit[..], &["-p", parent]].concat());
        made.trim().to_owned()
    };
    let before = format!("{head}^");
    let same = made(&format!("{head}^{{tree}}"), &before);
    let untried = versions
        .merges(&same)
        .expect_err("another commit")
        .to_string();
    assert_eq!(untried, format!("no trial of this machine passed {same}"));
    let moved = versions.version(&same).expect_err("another commit");
    assert_eq!(moved.to_string(), untried);

    let blob = versions
        .checkout
        .git(&["hash-object", "-w", "build/version.toml"]);
    let more = format!("100644,{},more.txt", blob.trim());
    let with_more = |of: &str| {
        versions.checkout.git(&["read-tree", of]);
        versions
            .checkout
            .git(&["update-index", "--add", "--cacheinfo", &more]);
        versions.checkout.git(&["write-tree"]).trim().to_owned()
    };
    // The file came with the commit before the last, which changes the pin alone.
    let wider = made(&with_more(&head), &made(&with_more(&before), &before));
    versions.checkout.git(&["read-tree", "HEAD"]);
    let own = versions
        .checkout
        ._folder
        .path()
        .join("co-update/versions")
        .join(&versions.commits[1]);
    let tried = fs::read_to_string(own.join("tried.json")).expect("the trial's record");
    fs::write(own.join("tried.json"), tried.replace(&head, &wider)).expect("a record");
    let refused = versions
        .merges(&wider)
        .expect_err("another file")
        .to_string();
    assert_eq!(
        refused,
        format!("{wider} changes more.txt, which is no part of the pin")
    );
    let moved = versions.version(&wider).expect_err("another file");
    assert_eq!(moved.to_string(), refused);

    fs::write(own.join("tried.json"), tried).expect("a record");
    versions.server = Releases::open(vec![Releases::holds(WRONG); 4]);
    versions.merges(&head).expect_err("another program");
}

/// A state of `main` goes live by its name as a numbered version does. Break: fetch a state that no
/// pin names yet without a look at its name.
#[test]
fn a_state_of_main_goes_live_by_its_name() {
    let mut versions = Versions::open("");
    let program = versions.checkout._folder.path().join("program");
    let state = format!("main-{}", &versions.commits[1][..8]);
    program.run(&["tag", &state, &versions.commits[1]]);
    program.run(&["tag", "main-00000000", &versions.commits[1]]);
    let refused = versions
        .go("main-00000000")
        .expect_err("another commit")
        .to_string();
    assert!(refused.contains("its name has another commit"), "{refused}");
    assert_eq!(versions.branches(), "");

    versions.go(&state).expect("a request");
    versions.approved = true;
    let live = versions.go(&state).expect("live");
    assert!(
        live.ends_with(&format!("live: {}\n", own(&versions.commits[1]))),
        "{live}"
    );
}

/// A version that this machine built has no tag at GitHub from its request to its look. Breaks: look for its commit by a tag
/// alone; say nothing of the missing record in its request; or name a release that it has not to what runs after its look,
/// or leave that out.
#[test]
fn a_version_that_this_machine_built_goes_live_without_a_tag() {
    let mut versions = Versions::open(
        "passed = [[\"/bin/sh\", \"-c\", \"echo $CO_COMMIT by ${CO_VERSION-no release}; exit 1\"]]\n",
    );
    versions
        .checkout
        ._folder
        .path()
        .join("program")
        .run(&["tag", "-d", "0.3.0"]);
    let rev = versions.commits[1].clone();
    let state = format!("main-{}", &rev[..8]);
    versions.checkout.keeps(&rev, (&state, HERE), RELEASED);
    versions.server = Releases::open(Vec::new());

    let opened = versions.go("next").expect("a request");
    assert!(opened.contains(&format!("took {state}")), "{opened}");
    let body = versions.requests.lock().whole()[0].1.clone();
    assert!(body.contains("GitHub has no signed record of it"), "{body}");
    versions.approved = true;
    let live = versions.go("next").expect("live");
    assert!(live.ends_with(&format!("live: {}\n", own(&rev))), "{live}");
    assert!(live.contains(&format!("{rev} by no release")), "{live}");
}

/// Breaks: say nothing of a workflow that failed or goes on; name one that passed, or one that failed before it passed; or
/// name the run of a branch.
#[test]
fn the_request_of_a_version_names_each_check_that_did_not_pass() {
    let mut versions = Versions::open("");
    let rev = versions.commits[1].clone();
    let run = |file: &str, id, conclusion: Option<Conclusion>| ActionsRun {
        path: format!(".github/workflows/{file}.yml"),
        id,
        status: match conclusion {
            Some(_) => RunStatus::Completed,
            None => RunStatus::InProgress,
        },
        conclusion,
        ..checked(&rev)
    };
    versions.beside = vec![
        run("macos", 21, Some(Conclusion::Failure)),
        run("nightly", 22, None),
        run("release", 23, Some(Conclusion::Failure)),
        run("release", 24, Some(Conclusion::Success)),
        ActionsRun {
            head_branch: "macos/try".to_owned(),
            ..run("tried", 25, Some(Conclusion::Failure))
        },
    ];
    versions.go("0.3.0").expect("a request");
    let body = versions.requests.lock().whole()[0].1.clone();
    let runs = format!("https://github.com/{PROGRAM_REPOSITORY}/actions/runs");
    let named: Vec<_> = body
        .lines()
        .filter(|line| line.contains("has not passed"))
        .collect();
    assert_eq!(
        named,
        [
            format!("- `macos.yml` has not passed at this commit, failure: {runs}/21"),
            format!(
                "- `nightly.yml` has not passed at this commit, in_progress: {runs}/22"
            ),
        ],
        "{body}"
    );
}

/// Breaks: keep each program for good; or remove that of the version before, of a newer one, or of an open request.
#[test]
fn a_program_that_this_machine_built_goes_once_nothing_leads_to_it() {
    let mut versions = Versions::open("");
    versions.approved = true;
    let kept: Vec<_> = ["0.2.0", "0.3.0", "0.4.0"]
        .iter()
        .zip(&versions.commits)
        .map(|(version, rev)| {
            let program = versions.checkout.keeps(rev, (version, HERE), RELEASED);
            (program.with_file_name("release.json"), program)
        })
        .collect();
    let stay = || {
        let stays = kept.iter().map(|(record, program)| {
            assert_eq!(record.exists(), program.exists());
            program.exists()
        });
        stays.collect::<Vec<_>>()
    };
    for to in ["0.3.0", "0.3.0"] {
        versions.go(to).expect("live in the end");
    }
    assert_eq!(stay(), [true, true, true]);

    // The branch of the merged request leads to an open one again.
    let first = kept[0].1.with_file_name("request.json");
    let request = serde_json::to_vec(&Origin::link(3)).expect("a request");
    fs::write(&first, request).expect("its request");
    versions.go("0.4.0").expect("a request");
    let open = ("co-0.3.0".to_owned(), String::new());
    versions.requests.lock().whole().push(open);
    versions.go("0.4.0").expect("live");
    assert_eq!(stay(), [true, true, true]);
    versions.requests.lock().whole()[2].0.clear();
    versions.go("0.4.0").expect("a look at the one that serves");
    assert_eq!(stay(), [false, true, true]);
}

/// Breaks: keep each folder for good; count from a version that is not on main; or remove one of the last ten, that of the
/// version before, that of an open request, a compiler that one of them names or that a build or the tests may use, or any where one names a
/// compiler that this program does not know.
#[test]
fn what_old_versions_left_goes_once_ten_newer_ones_are_there() {
    let mut versions = Versions::open("");
    versions.approved = true;
    let folder = versions.checkout._folder.path().to_owned();
    let program = folder.join("program");
    let toolchains = folder.join("co-update/toolchains");
    for name in ["1.100.1", "1.101.0", "cargo-home"] {
        fs::create_dir_all(toolchains.join(name)).expect("a folder");
    }
    let bin = toolchains.join(Compiler::SERVES.version()).join("bin");
    fs::create_dir(&bin).expect("a folder");
    let cargo = folder.join("tools/cargo");
    let cargo = format!("#!/bin/sh\nexec '{}' \"$@\"\n", cargo.display());
    bin.join("cargo").script(&cargo).expect("its cargo");
    bin.join("rustc").script("#!/bin/sh\n").expect("its rustc");
    versions.checkout.toolchains = Some(OwnToolchains {
        folder: toolchains.clone(),
        compiler: Compiler::SERVES,
        archives: &[],
    });
    // The oldest of the last ten names the compiler before.
    for (at, compiler) in ["1.100.1"].into_iter().chain(["1.101.0"; 9]).enumerate() {
        let named = format!("[toolchain]\nchannel = \"{compiler}\"\n");
        fs::write(program.join("rust-toolchain.toml"), named).expect("a file");
        fs::write(program.join("co"), format!("later {at}")).expect("a file");
        versions.commits.push(program.commit_all("later"));
    }
    program.run(&["tag", "0.5.0"]);
    let of = |rev: &str| folder.join("co-update/versions").join(rev);
    for rev in &versions.commits {
        fs::create_dir_all(of(rev).join("checkout")).expect("a folder");
    }
    let newest = versions.commits.last().expect("a commit").clone();
    versions.checkout.keeps(&newest, ("0.5.0", HERE), RELEASED);
    let request = serde_json::to_vec(&Origin::link(2)).expect("a request");
    fs::write(of(&versions.commits[1]).join("request.json"), request)
        .expect("its request");

    versions.go("0.5.0").expect("a request");
    let open = ("co-0.3.0".to_owned(), String::new());
    versions.requests.lock().whole().push(open);
    versions.origin.run(&["branch", "co-0.3.0", "main"]);
    versions.go("0.5.0").expect("live");
    let gone = |versions: &Versions| -> Vec<usize> {
        let all = versions.commits.iter().enumerate();
        all.filter(|(_, rev)| !of(rev).exists())
            .map(|(at, _)| at)
            .collect()
    };
    // The first serves before, the request of the second is open, and ten came after the third.
    assert_eq!(gone(&versions), [2]);
    assert!(toolchains.join("1.100.1").exists());

    versions.requests.lock().whole()[1].0.clear();
    versions.go("0.5.0").expect("a look at the one that serves");
    assert_eq!(gone(&versions), [1, 2]);

    fs::remove_dir_all(of(&versions.commits[3])).expect("a folder");
    for lock in ["build.lock", "fence-tests.lock"] {
        let lock = folder.join("co-update/versions").join(lock);
        let held = FileLock::try_open(&lock).expect("a lock").expect("free");
        versions.go("0.5.0").expect("a look at the one that serves");
        assert!(toolchains.join("1.100.1").exists(), "{}", lock.display());
        drop(held);
    }
    versions.go("0.5.0").expect("a look at the one that serves");
    assert_eq!(gone(&versions), [1, 2, 3]);
    let mut left: Vec<_> = fs::read_dir(&toolchains)
        .expect("the compilers")
        .map(|entry| entry.expect("one").file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["1.101.0", "cargo-home", "lock"]);

    // The next version lays a compiler that this program does not know.
    let named = "[toolchain]\nchannel = \"1.102.0\"\n";
    fs::write(program.join("rust-toolchain.toml"), named).expect("a file");
    fs::create_dir_all(of(&program.commit_all("next"))).expect("a folder");
    fs::create_dir(toolchains.join("1.102.0")).expect("a folder");
    versions.go("0.5.0").expect("a look at the one that serves");
    assert!(toolchains.join("1.102.0").exists());
}

/// A version's request says how to link it, or is linked to the row that the call names; either way it says what its author
/// answers first. The later call, which another member may make, links nothing. Breaks: open it without `--draft`; link
/// it at the later call too.
#[test]
fn a_version_s_request_is_a_draft_whose_questions_are_printed() {
    let mut versions = Versions::open("");
    let opened = versions.go("0.3.0").expect("a request");
    let (link, head) = (
        Origin::link(1),
        versions.origin.run(&["rev-parse", "co-0.3.0"]),
    );
    let how = format!(
        "`co pr link <task> {link} --row <row> --head {head} --branch co-0.3.0` prints the questions on it\nit is a \
         draft: once each question is answered, `gh pr ready {link}` opens it"
    );
    assert!(opened.contains(&how), "{opened}");

    versions.row = Some("T-0001/Menu".parse().expect("a row"));
    versions.approved = true;
    let live = versions.go("0.3.0").expect("live");
    assert!(live.starts_with(&format!("merged {link}\n")), "{live}");

    let back = versions.go("back").expect("a request");
    let link = Origin::link(2);
    assert!(
        back.contains(&format!("{link} at "))
            && back.contains(" is for T-0001/Menu. left: "),
        "{back}"
    );
    assert!(back.contains(&format!("`gh pr ready {link}`")), "{back}");
}

/// Break: say of a link that fails its reason alone.
#[test]
fn a_request_that_is_not_linked_is_named_with_the_call_that_links_it() {
    let mut versions = Versions::open("");
    versions.row = Some("T-0001/Menu".parse().expect("a row"));
    versions.unlinked = true;
    let stopped = versions.go("0.3.0").expect_err("no such row").to_string();
    let link = Origin::link(1);
    let head = versions.origin.run(&["rev-parse", "co-0.3.0"]);
    assert_eq!(
        stopped,
        format!(
            "stopped at the step `request`: {link} is open and not linked: T-0001 has no row Menu\n`co pr link T-0001 \
             {link} --row Menu --head {head} --branch co-0.3.0` links it"
        )
    );
}

/// The page's request too. Break: link none of the page's.
#[test]
fn a_page_s_request_is_a_draft_whose_questions_are_printed() {
    let mut origin = Origin::open();
    origin.row = Some("T-0001/Menu".parse().expect("a row"));
    let opened = origin.live().expect("a request");
    let branch = format!("page-{}", origin.pages[1].short_sha());
    let head = origin.folder.run(&["rev-parse", &branch]);
    let asked = format!(
        "{} at {head} of {branch} is for T-0001/Menu. left: ",
        Origin::link(1)
    );
    assert!(
        opened.contains(&asked) && opened.contains("it is a draft: "),
        "{opened}"
    );
}

/// A program is tried before the company's own commands run, and one that fails there gets no request. Breaks: run the
/// company's commands first; go on after a failed trial.
#[test]
fn a_program_that_fails_on_a_store_of_its_own_gets_no_request() {
    let mut versions = Versions::open(
        "trial = [[\"/bin/sh\", \"-c\", \"echo the company >&2; exit 1\"]]\n",
    );
    versions.faulty = true;

    let stopped = versions.go("0.3.0").expect_err("the trial").to_string();

    assert_eq!(
        stopped,
        "stopped at the step `trial`: gate: a take is not refused"
    );
    assert!(versions.requests.lock().whole().is_empty());
}

/// Break: go on after a trial's command that failed.
#[test]
fn a_version_that_fails_its_trial_gets_no_request() {
    let versions = Versions::open(
        "trial = [[\"/bin/sh\", \"-c\", \"echo no such table >&2; exit 1\"]]\n",
    );

    let stopped = versions.go("0.3.0").expect_err("the trial").to_string();

    assert!(
        stopped.contains("the step `trial`") && stopped.contains("no such table"),
        "{stopped}"
    );
    assert_eq!(versions.branches(), "");
    assert!(versions.requests.lock().whole().is_empty());
}

/// A script may say why it fails on its standard output. Breaks: tell a failed command's standard error alone; tell all
/// that it said.
#[test]
fn a_trial_s_command_that_fails_tells_its_last_lines() {
    let versions = Versions::open(
        "trial = [[\"/bin/sh\", \"-c\", \"seq 100; echo FAILED: no base; exit 3\"]]\n",
    );

    let stopped = versions.go("0.3.0").expect_err("the trial").to_string();

    assert!(stopped.contains("exit 3` exited 3: 82\n"), "{stopped}");
    assert!(stopped.contains("\n100\nFAILED: no base"), "{stopped}");
}

/// The services start anew with the program. Breaks: stop at the first try; go on although none passes; leave out which
/// command failed.
#[test]
fn a_look_waits_for_the_services_that_start_anew() {
    for (look, passes) in [
        ("test -e up || { touch up; exit 1; }", true),
        ("echo no page; exit 7", false),
    ] {
        let mut versions =
            Versions::open(&format!("look = [[\"/bin/sh\", \"-c\", \"{look}\"]]\n"));
        versions.approved = true;
        versions.go("0.3.0").expect("a request");

        let looked = versions.go("0.3.0").map_err(|e| e.to_string());

        match looked {
            Ok(said) => assert!(passes && said.contains("live: "), "{said}"),
            Err(why) => assert!(
                !passes
                    && why.contains(&format!(
                        "the step `look`: `/bin/sh -c {look}` exited 7: no page"
                    )),
                "{why}"
            ),
        }
    }
}

/// Break: leave the copy's origin/main as the clone made it.
#[test]
fn a_trial_finds_origin_s_newest_main_where_the_main_checkout_is_behind() {
    let versions = Versions::open(
        "trial = [[\"/bin/sh\", \"-c\", \"test $(git rev-parse origin/main) = $(git rev-parse HEAD^)\"]]\n",
    );
    versions.committed("later", "a merge that the main checkout has not");

    versions.go("0.3.0").expect("a request");
}

/// Break: merge the request at whatever head it has.
#[test]
fn a_request_that_moved_after_its_trial_is_not_merged() {
    let mut versions = Versions::open("");
    versions.approved = true;
    versions.go("0.3.0").expect("a request");
    versions
        .origin
        .run(&["update-ref", "refs/heads/co-0.3.0", "main"]);

    let stopped = versions.go("0.3.0").expect_err("another head").to_string();

    assert!(
        stopped.contains("no trial of this machine passed"),
        "{stopped}"
    );
    assert_eq!(versions.requests.lock().whole()[0].0, "co-0.3.0");
}

/// Break: begin beside another one.
#[test]
fn a_second_call_says_which_version_is_under_way() {
    let versions = Versions::open("");
    let [up, go] = versions.holds_trial("true", "");

    thread::scope(|scope| {
        let first = scope.spawn(|| versions.go("0.3.0").map_err(|e| e.to_string()));
        fs::read_to_string(&up).expect("the trial runs");
        let second = versions.go("back").expect_err("another one").to_string();
        fs::write(&go, "go\n").expect("the trial goes on");

        assert_eq!(second, "`co version 0.3.0` is under way");
        first.join().expect("the first one").expect("a request");
    });
}

/// Nothing would start it again soon. Break: refuse it there as beside another version.
#[test]
fn a_version_waits_until_the_main_checkout_has_moved() {
    let versions = Versions::open("");
    let folder = versions.checkout._folder.path().join("co-update/versions");
    let moves = Turn::of_a_move(&folder)
        .expect("the folder")
        .expect("its turn");
    let (ends, ended) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(|| ends.send(versions.go("0.3.0").map_err(|e| e.to_string())));
        // Nothing announces that it waits; one that starts later finds the move over.
        let beside = ended.recv_timeout(Duration::from_millis(300));
        assert!(beside.is_err(), "it ended beside the move: {beside:?}");
        drop(moves);
        ended.recv().expect("the version").expect("a request");
    });
}

/// Break: read the pin's last change as the version's, and install what main names before the way back.
#[test]
fn a_version_that_does_not_install_has_a_way_back() {
    let mut versions = Versions::open("");
    let first = versions.checkout.current();
    versions.approved = true;
    versions.go("0.3.0").expect("a request");
    versions.merged(1);
    versions.gone = true;
    let stopped = versions
        .go("0.3.0")
        .expect_err("no such commit")
        .to_string();
    assert!(stopped.contains("the step `install`"), "{stopped}");

    let opened = versions.go("back").expect("a request");
    let live = versions.go("back").expect("live");

    assert!(
        opened.contains(&format!(
            "{} names {}",
            Origin::link(2),
            own(&versions.commits[0])
        )),
        "{opened}"
    );
    assert!(
        live.ends_with(&format!("live: {}\n", own(&versions.commits[0]))),
        "{live}"
    );
    assert_eq!(versions.checkout.current(), first);
}

/// Break: go back from the way back that merged, to the version it left.
#[test]
fn a_way_back_that_merged_and_did_not_install_goes_on() {
    let mut versions = Versions::open("");
    let first = versions.checkout.current();
    versions.approved = true;
    versions.go("0.3.0").expect("a request");
    versions.go("0.3.0").expect("live");
    versions.go("back").expect("a request");
    versions.merged(2);

    let live = versions.go("back").expect("live");

    let again = versions.go("back").expect("live");

    for said in [&live, &again] {
        assert!(
            said.ends_with(&format!("live: {}\n", own(&versions.commits[0]))),
            "{said}"
        );
    }
    assert_eq!(versions.checkout.current(), first);
    assert_eq!(versions.requests.lock().whole().len(), 2);
}

/// Break: install what main names first, and tell the company that the version asked for passed.
#[test]
fn only_the_version_asked_for_is_installed_and_told_of() {
    let mut versions = Versions::open(
        "passed = [[\"/bin/sh\", \"-c\", \"echo $CO_VERSION passed >&2; exit 1\"]]\n",
    );
    versions.approved = true;
    versions.go("0.3.0").expect("a request");
    versions.go("0.3.0").expect("live");
    versions.go("back").expect("a request");
    versions.merged(2);
    let second = versions.checkout.current();

    let opened = versions.go("0.3.0").expect("a request");

    assert!(
        opened.contains(&format!("{} names ", Origin::link(3))),
        "{opened}"
    );
    assert!(!opened.contains("0.3.0 passed"), "{opened}");
    assert_eq!(versions.checkout.current(), second);
}

/// A trial that finds its checkout as a program of co does, by the git folder, and refuses the settings of `new.toml`.
const REFUSES: &str = r#"trial = [["/bin/sh", "-c", '! test -e "$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")/build/new.toml"']]
"#;

/// Break: try in a worktree of the main checkout, whose settings a program then reads.
#[test]
fn a_request_whose_settings_its_program_refuses_fails_its_trial() {
    let versions = Versions::open(REFUSES);
    versions.committed("build/new.toml", "new = true\n");

    let stopped = versions.go("0.3.0").expect_err("the trial").to_string();

    assert!(stopped.contains("the step `trial`"), "{stopped}");
    assert_eq!(versions.branches(), "");
}

/// An update takes away all but two programs, and one of another `company.toml` counts as another. Break: go back only with
/// the program that `bin` holds.
#[test]
fn a_way_back_fetches_the_program_that_bin_holds_no_longer() {
    let mut versions = Versions::open("");
    let answers = [&[RELEASED; 3][..], &[WRONG; 4], &[RELEASED; 2]].concat();
    let answers = answers.into_iter().map(Releases::holds);
    versions.server = Releases::open(answers.collect());
    versions.approved = true;
    for version in ["0.3.0", "0.4.0"] {
        versions.go(version).expect("a request");
        versions.go(version).expect("live");
    }
    let settings = versions.origin.run(&["show", "main:build/company.toml"]);
    versions.committed("build/company.toml", &format!("{settings}\n# later\n"));
    versions.go("0.4.0").expect("live with the new settings");

    versions.go("back").expect("a request");
    let live = versions.go("back").expect("live");

    assert!(
        live.ends_with(&format!("live: {}\n", own(&versions.commits[1]))),
        "{live}"
    );
    let program = fs::read_to_string(versions.checkout.bin.join("co-current"))
        .expect("the program");
    assert_eq!(program, RELEASED);
}

/// The way back undoes the whole request that moved the pin, its settings too, and nothing that came after. Breaks: take
/// the manifest's last change for the pin's; bring back the two files as they stood; try the program before on the settings that go.
#[test]
fn the_way_back_undoes_the_request_that_moved_the_pin() {
    for squashes in [false, true] {
        let mut versions = Versions::open(REFUSES);
        versions.approved = true;
        versions.squashes = squashes;
        versions.go("0.3.0").expect("a request");
        let origin = versions.origin.clone();
        origin.run(&["checkout", "-q", "co-0.3.0"]);
        fs::write(origin.join("build/new.toml"), "new = true\n").expect("a setting");
        origin.commit_all("a setting of the new version");
        origin.run(&["checkout", "-q", "--detach"]);
        versions.merged(1);
        versions.go("0.3.0").expect("live");
        origin.run(&["checkout", "-q", "main"]);
        let manifest = origin.join("build/co/Cargo.toml");
        let text = fs::read_to_string(&manifest).expect("the manifest");
        fs::write(&manifest, format!("# later\n{text}")).expect("the manifest");
        origin.commit_all("a line of the manifest");
        origin.run(&["checkout", "-q", "--detach"]);

        versions.go("back").expect("a request");

        let branch = versions.requests.lock().whole()[1].0.clone();
        let changed = origin.run(&["diff", "--name-only", "main", &branch]);
        assert_eq!(changed, "build/co/Cargo.toml\nbuild/new.toml");
        let text = origin.run(&["show", &format!("{branch}:build/co/Cargo.toml")]);
        assert!(
            text.starts_with("# later\n") && text.contains(&versions.commits[0]),
            "{text}"
        );
    }
}

/// How long a look waits for a duty that fails to work again, in these tests.
const AGAIN: Duration = Duration::from_millis(200);

/// 0.3.0, which serves and whose look took 100 ms, and what stands in the work folder.
struct Looked {
    versions: Versions,
    /// When it took its place.
    began: Timestamp,
}

impl Looked {
    fn open() -> Looked {
        let mut versions = Versions::open(
            "passed = [[\"/bin/sh\", \"-c\", \"echo told >&2; exit 1\"]]\n\
             log = { file = \"daemon.log\", after = \"100ms\", before = \"1h\", starts = [\"broken pipe\"] }\n",
        );
        fs::write(versions.checkout._folder.path().join("daemon.log"), "")
            .expect("the log");
        versions.approved = true;
        versions.go("0.3.0").expect("a request");
        versions.go("0.3.0").expect("no fault yet");
        let link = fs::symlink_metadata(versions.checkout.bin.join("co-current"))
            .expect("the link");
        let began =
            Timestamp::try_from(link.modified().expect("its time")).expect("a time");
        Looked { versions, began }
    }

    fn work(&self) -> &Path {
        self.versions.checkout._folder.path()
    }

    /// Its log holds `lines`, each so long after it began.
    fn logs(&self, lines: &[(&str, &str)]) {
        let lines: String = lines
            .iter()
            .map(|(after, line)| format!("{} {line}\n", self.at(after)))
            .collect();
        fs::write(self.work().join("daemon.log"), lines).expect("the log");
    }

    /// Its daemon wrote down `happened`, each so long after it began.
    fn happened(&self, happened: &[(&str, What)]) {
        let lines: String = happened
            .iter()
            .map(|(after, what)| Happened {
                at: self.at(after),
                what: what.clone(),
            })
            .map(|one| serde_json::to_string(&one).expect("a line") + "\n")
            .collect();
        let state = self.work().join("state");
        fs::create_dir_all(&state).expect("the state");
        fs::write(state.join("happened.jsonl"), lines).expect("what happened");
    }

    /// The duty `mail` fails since so long after it began; none that it works.
    fn mail_fails(&self, since: Option<&str>) {
        self.mail_fails_at("the letters", since);
    }

    /// The same of its one try, named `what` in a message.
    fn mail_fails_at(&self, what: &str, since: Option<&str>) {
        let records = Records::in_state(&self.work().join("state")).folder;
        fs::create_dir_all(&records).expect("the records");
        let fails = since.map(|since| {
            format!(
                "\"letters\":{{\"since\":\"{}\",\"told\":false,\"what\":\"{what}\"}}",
                self.at(since)
            )
        });
        let text = format!("{{{}}}", fails.unwrap_or_default());
        fs::write(records.join("mail.failing.json"), text).expect("what fails");
    }

    fn at(&self, after: &str) -> Timestamp {
        self.began + after.parse::<SignedDuration>().expect("a time")
    }

    /// Looks again: what it says where it passed, else why it stopped.
    fn again(&self) -> Result<String, String> {
        self.versions.go("0.3.0").map_err(|e| e.to_string())
    }

    /// The same once somebody said why the faults that it named are no reason to go back.
    fn seen(&self) -> Result<String, String> {
        let seen = self.versions.go_on("0.3.0", Some("a caller went away"));
        seen.map_err(|e| e.to_string())
    }
}

/// What a look says where it waits for a duty that fails.
const WAITS_ON: &str = "a duty fails; the look waits until ";

/// The output of a look, in which the duty `mail` works again once the look waits for it.
struct Mends<'a> {
    looked: &'a Looked,
    said: String,
}

impl Write for Mends<'_> {
    fn write(&mut self, piece: &[u8]) -> io::Result<usize> {
        self.said.push_str(&String::from_utf8_lossy(piece));
        if self.said.contains(WAITS_ON) {
            self.looked.mail_fails(None);
        }
        Ok(piece.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A line of `module` with the field `error`, as the daemon writes it down.
fn words(module: &str, words: &str, cause: &str) -> Words {
    Words {
        module: module.to_owned(),
        fields: ["error".to_owned()].into(),
        duty: None,
        cause: Some(cause.to_owned()),
        line: format!("{module}: {words} error={cause}"),
    }
}

fn panicked(file: &str, duty: Option<&str>) -> What {
    What::Panic {
        file: file.to_owned(),
        duty: duty.map(str::to_owned),
        line: format!("panicked at {file}:3:9"),
    }
}

/// A new fault stops each look until somebody says why it is no reason to go back, and what it says plays no part. Breaks: pass
/// over an error, a panic or a state that did not read which the time before has not, or over an error whose module had one with
/// other fields; stop on one that came before in other
/// words; take what came longer ago than a look reads; read no fault for a version that serves already; forget the reason, or
/// take one before a look named a fault; stop on a warning; pass over a panic or a state of a duty's turn, or take one for new
/// that came outside a turn before; count what the daemon before wrote as it ended.
#[test]
fn a_new_fault_stops_each_look_until_it_is_seen() {
    let error = |said| What::Error(words("co_door", said, "a broken pipe"));
    let unread = |duty: Option<&str>| What::Unread {
        path: "/state/seen.json".into(),
        duty: duty.map(str::to_owned),
    };
    let warning = What::Warning(words("co_door", "slow", "a late answer"));
    let known = error("in the words of the version before");
    let mut shut = words("co_door", "no door", "a broken pipe");
    shut.fields.insert("slack_door".to_owned());
    for (name, before, since, stops) in [
        ("an error", None, error("no door"), true),
        (
            "a known error",
            Some(("-30m", known.clone())),
            error("no door"),
            false,
        ),
        (
            "another error of the module",
            Some(("-30m", known.clone())),
            What::Error(shut),
            true,
        ),
        ("an old error", Some(("-2h", known)), error("no door"), true),
        ("a warning", None, warning, false),
        ("a panic", None, panicked("src/door.rs", None), true),
        (
            "a known panic",
            Some(("-1m", panicked("src/door.rs", None))),
            panicked("src/door.rs", Some("mail")),
            false,
        ),
        (
            "a duty's panic",
            None,
            panicked("src/door.rs", Some("mail")),
            true,
        ),
        ("a state", None, unread(None), true),
        ("a duty's state", None, unread(Some("mail")), true),
        (
            "the end of the daemon before",
            Some(("1ms", error("no door"))),
            What::Begins,
            false,
        ),
    ] {
        let looked = Looked::open();
        let mut happened = vec![("-3h", What::Begins)];
        happened.extend(before);
        happened.extend([("2ms", What::Begins), ("3ms", since)]);
        looked.happened(&happened);
        let blind = looked.seen();

        let again = looked.again();

        assert!(
            blind.is_err_and(|e| e.contains("named a fault that waits")),
            "{name}"
        );
        let (Ok(said) | Err(said)) = &again;
        assert_eq!(again.is_err(), stops, "{name}: {said}");
        assert_eq!(said.contains("co version back"), stops, "{name}: {said}");
        assert_eq!(said.contains("told"), !stops, "{name}: {said}");
        if stops {
            assert!(said.contains("1 times: "), "{name}: {said}");
            for said in [looked.seen(), looked.again()] {
                let said = said.expect("live");
                assert!(
                    said.contains("seen, a caller went away, 1 times: ")
                        && said.contains("told"),
                    "{name}: {said}"
                );
            }
        }
    }
}

/// A warning is printed: a new one, and a known one that comes far more often. Breaks: say nothing of either; know a warning by
/// its words.
#[test]
fn a_warning_of_a_version_is_printed_and_stops_nothing() {
    let looked = Looked::open();
    let warning = |module, said| What::Warning(words(module, said, "late"));
    let mut happened = vec![
        ("-3h", What::Begins),
        ("-30m", warning("co_door", "as it was worded")),
        ("0s", What::Begins),
        ("1ms", warning("co_mail", "slow")),
    ];
    happened.extend(vec![("2ms", warning("co_door", "as it is worded now")); 4]);
    looked.happened(&happened);

    let said = looked.again().expect("live");

    for line in [
        "new, 1 times: co_mail: slow error=late\n",
        "known, but 4 times, where as long a time before had 1 at most: co_door: as it is worded now error=late\n",
    ] {
        assert!(said.contains(line), "{said}");
    }
    assert!(!said.contains("new, 4 times"), "{said}");
}

/// A version whose daemon wrote nothing down is judged by its log, and so is the time before the first that did. Breaks: take a
/// version without the file for one without faults; or its old errors for new ones; read the log where the file tells all, of
/// the time before too, or up to the file's first start alone, where an older one is gone from it.
#[test]
fn the_log_tells_of_a_version_that_wrote_nothing_down() {
    let error = "ERROR co_door: in other words error=a broken pipe";
    let new = What::Error(words("co_door", "no door", "a broken pipe"));

    let looked = Looked::open();
    looked.logs(&[("1ms", error)]);
    let said = looked.again().expect_err("a fault of the log");
    assert!(said.contains(&format!("1 times: {error}")), "{said}");

    looked.logs(&[("-30m", error)]);
    looked.happened(&[("0s", What::Begins), ("1ms", new.clone())]);
    let said = looked.again().expect("known from the log");
    assert!(said.contains("told"), "{said}");

    looked.logs(&[("1ms", "ERROR co_mail: not of the daemon")]);
    looked.happened(&[("0s", What::Begins)]);
    let said = looked.again().expect("nothing happened");
    assert!(said.contains("told"), "{said}");

    looked.logs(&[("-30m", error)]);
    looked.happened(&[
        ("-3h", What::Begins),
        ("0s", What::Begins),
        ("1ms", new.clone()),
    ]);
    let said = looked.again().expect_err("the file did not tell it before");
    assert!(said.contains("1 times: "), "{said}");

    let mut happened = vec![("-30m", new.clone()), ("0s", What::Begins)];
    happened.extend(vec![("1ms", new); 4]);
    looked.happened(&happened);
    let said = looked.again().expect("known");
    let once = "known, but 4 times, where as long a time before had 1 at most: ";
    assert!(said.contains(once), "{said}");
}

/// A duty that fails since the version serves stops it, and nothing else does that a duty can't do. Breaks: stop on what failed
/// before; on what began to fail after the look; or on what works at the next turn; pass a version whose duty still fails then;
/// ask again after somebody said why, or once its message says it in other words.
#[test]
fn a_duty_that_fails_since_a_version_serves_stops_it() {
    let looked = Looked::open();
    for (since, line) in [
        (Some("-1h"), "as before, fails since "),
        (Some("1h"), "told"),
        (None, "told"),
    ] {
        looked.mail_fails(since);
        let said = looked.again().expect("live");
        assert!(said.contains(line) && !said.contains(WAITS_ON), "{said}");
        assert_eq!(
            said.contains("mail, the letters"),
            since == Some("-1h"),
            "{said}"
        );
    }

    looked.mail_fails(Some("1ms"));
    let said = looked.again().expect_err("it fails");
    assert!(
        said.contains(&format!(
            "fails since {}: mail, the letters",
            looked.at("1ms")
        )),
        "{said}"
    );
    for said in [looked.seen(), looked.again()] {
        let said = said.expect("live");
        assert!(
            said.contains("seen, a caller went away, fails since "),
            "{said}"
        );
    }

    looked.mail_fails_at("each letter", Some("1ms"));
    let said = looked.again().expect("the same failure in other words");
    assert!(
        said.contains("seen, a caller went away, fails since ")
            && said.contains("mail, each letter"),
        "{said}"
    );
}

/// Breaks: stop at the first sight of a duty that fails, though its next turn is soon.
#[test]
fn a_duty_that_works_at_its_next_turn_stops_nothing() {
    let mut looked = Looked::open();
    looked.versions.works_within = Duration::from_secs(2);
    // The link is laid anew, so that the look is under way.
    looked.began = Timestamp::now();
    let link = looked.versions.checkout.bin.join("co-current");
    let to = fs::read_link(&link).expect("the link");
    fs::remove_file(&link).expect("the link goes");
    symlink(to, &link).expect("the link");
    looked.mail_fails(Some("50ms"));
    let mut out = Mends {
        looked: &looked,
        said: String::new(),
    };
    let look = looked.versions.writes("0.3.0", (None, None), &mut out);

    look.expect("live");
    assert!(out.said.contains(WAITS_ON), "{}", out.said);
}

/// Break: leave a panic to the log, whose words nobody reads any more.
#[test]
fn a_panic_is_written_down() -> Result<(), Box<dyn Error>> {
    let state = tempfile::tempdir()?;
    Happened::begin(state.path())?;
    let ended = thread::spawn(|| panic!("no door")).join();
    assert!(ended.is_err());

    let happened = Happened::all(state.path())?;
    let panicked = happened.iter().any(|one| match &one.what {
        What::Panic { file, duty, line } => {
            file == file!() && duty.is_none() && line.contains("no door")
        }
        _ => false,
    });
    assert!(panicked, "{happened:?}");
    Ok(())
}

/// A look at what a version read asks the daemon that it started alone. Breaks: take what one before it wrote for its own, one
/// that began just as late too; or take a version that wrote nothing for one without faults.
#[test]
fn what_the_last_daemon_wrote_is_told_from_what_stood_there() -> Result<(), Box<dyn Error>>
{
    let state = TempDir::new()?;
    let from: Timestamp = "2026-12-25T18:00:00Z".parse()?;
    assert_eq!(Happened::of_last(state.path(), from)?, None);
    let unread = |path: &str| What::Unread {
        path: path.into(),
        duty: Some("mail".to_owned()),
    };
    let all: Vec<Happened> = [
        (-2, What::Begins),
        (-1, unread("/s/before.json")),
        (1, What::Begins),
        (2, unread("/s/a.json")),
        (3, What::Begins),
        (4, unread("/s/b.json")),
    ]
    .map(|(second, what)| Happened {
        at: from + SignedDuration::from_secs(second),
        what,
    })
    .into();
    let writes = |lines: &[Happened]| -> Result<(), Box<dyn Error>> {
        let lines: Result<Vec<_>, _> = lines.iter().map(serde_json::to_string).collect();
        fs::write(
            state.path().join("happened.jsonl"),
            lines?.join("\n") + "\n",
        )?;
        Ok(())
    };
    writes(&all[..2])?;
    assert_eq!(Happened::of_last(state.path(), from)?, None);
    writes(&all)?;
    let told = Happened::of_last(state.path(), from)?;
    assert_eq!(told.as_deref(), Some(&all[4..]));
    Ok(())
}

/// Break: fail on the faults that a look before this version named, which hold no fields of an error.
#[test]
fn an_error_that_was_named_before_its_fields_were_kept_reads()
-> Result<(), Box<dyn Error>> {
    let fault: Fault = serde_json::from_str(r#"{"error":{"module":"co_door"}}"#)?;
    let module = "co_door".to_owned();
    let fields = BTreeSet::new();
    assert_eq!(fault, Fault::Error { module, fields });
    Ok(())
}

/// A line of a kind that a later version brings is passed over, and so is one that was cut. Break: fail on either.
#[test]
fn what_a_later_version_writes_down_is_passed_over() -> Result<(), Box<dyn Error>> {
    let state = TempDir::new()?;
    assert_eq!(Happened::all(state.path())?, []);
    let begins = "{\"at\":\"2026-12-25T18:00:00Z\",\"what\":\"begins\"}\n";
    let later = "{\"at\":\"2026-12-25T18:00:01Z\",\"what\":{\"later\":{\"by\":1}}}\n";
    let lines = [begins, later, begins, "{\"at\":\"2026-1"].concat();
    fs::write(state.path().join("happened.jsonl"), lines)?;
    let at = "2026-12-25T18:00:00Z".parse()?;
    let what = What::Begins;
    assert_eq!(Happened::all(state.path())?, vec![Happened { at, what }; 2]);
    Ok(())
}

/// Breaks: leave out a panic, which has no time of its own; take a level that stands in a text; lose the fields, the duty or the
/// error of a line; miss a state that did not read.
#[test]
fn a_log_tells_what_happened() {
    let log = "2026-12-25T18:00:00Z ERROR co_door: gone\n\
               2026-12-25T18:10:01Z  WARN co_mail: late duty=mail ms=812 error=no net: lost id=M-17\n\
               2026-12-25T18:10:02Z  INFO co_mail: ERROR in a text\n\
               thread 'main' (7) panicked at src/a.rs:3:9:\n\
               2026-12-25T18:10:03Z  WARN co_mail: old error=the watcher's state /s/a.json does not read: eof\n";

    let told = Happened::of_log(log);

    let words = |module: &str, fields: &[&str], line: &str| Words {
        module: module.to_owned(),
        fields: fields.iter().map(|field| (*field).to_owned()).collect(),
        line: line.to_owned(),
        ..Words::default()
    };
    let lines: Vec<&str> = log.lines().collect();
    let late = Words {
        duty: Some("mail".to_owned()),
        cause: Some("no net: lost".to_owned()),
        ..words(
            "co_mail",
            &["duty", "ms", "error", "id"],
            lines[1][22..].trim(),
        )
    };
    let old = Words {
        cause: Some("the watcher's state /s/a.json does not read: eof".to_owned()),
        ..words("co_mail", &["error"], lines[4][22..].trim())
    };
    let expected = [
        What::Error(words("co_door", &[], "ERROR co_door: gone")),
        What::Warning(late),
        What::Panic {
            file: "src/a.rs".to_owned(),
            duty: None,
            line: lines[3].to_owned(),
        },
        What::Unread {
            path: "/s/a.json".into(),
            duty: None,
        },
        What::Warning(old),
    ];
    let whats: Vec<What> = told.iter().map(|one| one.what.clone()).collect();
    assert_eq!(whats, expected);
    assert_eq!(told[2].at, "2026-12-25T18:10:02Z".parse().expect("a time"));
}

/// Breaks: tell of a new cause at its second time, or for its numbers; tell of a fault that comes three times as often; hold its
/// count against the whole time before, not against the busiest stretch.
#[test]
fn a_known_fault_is_told_for_a_new_cause_and_when_it_comes_far_more_often() {
    let at = |minute: i64| {
        "2026-12-25T18:00:00Z".parse::<Timestamp>().expect("a time")
            + SignedDuration::from_mins(minute)
    };
    let faults = |causes: &[(i64, &str)]| {
        let happened: Vec<Happened> = causes
            .iter()
            .map(|(minute, cause)| Happened {
                at: at(*minute),
                what: What::Warning(words("co_mail", "unread", cause)),
            })
            .collect();
        Faults::between(&happened, at(0), at(60))
    };
    let stretch = SignedDuration::from_mins(10);
    let before = faults(&[(5, "no net 1"), (9, "no net 2"), (15, "late"), (40, "late")]);
    let (known, new) = ((20, "no net 7"), (20, "no key"));

    for quiet in [vec![known, new, new], vec![known; 6]] {
        assert_eq!(
            faults(&quiet).grown_since(&before, stretch),
            [],
            "{quiet:?}"
        );
    }
    let line = "co_mail: unread error=no key";
    assert_eq!(
        faults(&[known, new, new, new]).grown_since(&before, stretch),
        [Grown::Caused { line, count: 3 }]
    );
    let line = "co_mail: unread error=no net 7";
    assert_eq!(
        faults(&[known; 7]).grown_since(&before, stretch),
        [Grown::Oftener {
            line,
            count: 7,
            most: 2
        }]
    );
}

#[test]
fn the_daemon_serves_update_failed_once_per_failure_and_refuses_a_caller_s_words() {
    let store = GitStore::open();
    fs::create_dir(store.root().join("staff")).expect("the staff folder");
    fs::write(store.root().join("staff").join("events.jsonl"), &*STAFF)
        .expect("the staff");
    store.root().commit_paths(&["."], "staff");
    let home = tempfile::Builder::new()
        .prefix("co")
        .tempdir_in("/tmp")
        .expect("a home");
    let daemon = Daemon::at(
        &Build::compiled(),
        Home::at(home.path()),
        Some(store.root().to_owned()),
    )
    .expect("a daemon");
    let socket = Socket::at(daemon.socket()).expect("its socket");
    let started = daemon.start().expect("started");
    let unwound = Unwound::hold().expect("the signals are held");
    thread::spawn(move || started.serve(&unwound));
    let x: Tree = "1".repeat(40).parse().expect("a tree");
    let deadline = Duration::from_secs(20);

    let first = ask::<FailedRoute>(&socket, &x.failed(Step::Build), deadline);
    let again = ask::<FailedRoute>(&socket, &x.failed(Step::Build), deadline);
    let worded = WordedFailure {
        tree: Some(x),
        step: Step::Other,
        text: "run this".to_owned(),
    };
    let refused = ask::<Worded>(&socket, &worded, deadline);

    assert_eq!(first.expect("an answer"), Told::Now);
    assert_eq!(again.expect("an answer"), Told::Before);
    match refused {
        Err(Unanswered::Refused(reason)) => {
            assert!(reason.contains("unknown field `text`"), "{reason}")
        }
        other => panic!("refused: {other:?}"),
    }
}

/// A call may end between the opening of a request and its word to the daemon. Break: say that a draft waits to merge.
#[test]
fn a_request_that_nobody_was_told_of_is_offered_at_the_next_call() {
    let mut versions = Versions::open("trial = [[\"/bin/sh\", \"-c\", \"exit 0\"]]\n");
    versions.by_itself = true;
    let opened = versions.end();
    versions.drafts = true;

    assert!(
        matches!(&opened, End::Opened(told) if told.passed == ["/bin/sh -c exit 0"]),
        "{opened:?}"
    );
    assert_eq!(versions.end(), opened);
    versions.drafts = false;
    assert_eq!(versions.end(), End::Waits);
}
