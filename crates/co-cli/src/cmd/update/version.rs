//! `co version`: a version of co goes live, or the one before it comes back. Each run goes on from where things stand, as
//! GitHub, the main checkout and `bin` say: it tries the version with its pin, opens the request that names it, merges
//! it once its approvals are in, updates, and looks at what serves. It stops at the first step that fails, and says which.
//! `co version next` finds by itself which version that is.

use std::{
    ffi::OsString,
    fmt,
    fs,
    io::{
        self,
        Write,
    },
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    str::FromStr,
    time::{
        Duration,
        Instant,
    },
};

use clap::Args;
use co_callers::ScriptPrograms;
use co_core::{
    Build,
    Clock as _,
    Command,
    CommandRunner as _,
    Done,
    IfThere as _,
    Pid,
    Positions,
    Proc,
    PullRequestRef,
    Refusal,
    Replace as _,
    Repo,
    RunRef,
    Sha,
    ShortSha as _,
    Switches,
    System,
    SystemClock,
    company::{
        MAIN,
        ORIGIN_MAIN,
        PROGRAM_REPOSITORY,
        Settings,
    },
};
use co_github::{
    Commit,
    GitHub,
    Standing,
};
use co_messages::queue::QueueCheck;
use co_store::{
    order::Subtask,
    store::Store,
};
use co_watch::{
    diskspace::Room,
    duty::{
        Fails,
        RETRY,
        Records,
    },
    train::{
        End,
        Opened,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    BUILDS,
    BUILT,
    CURRENT,
    CompanyDaemon,
    SETTINGS,
    Tree,
    Update,
    Waits,
    beside::ACTS,
    faults::{
        Fault,
        Faults,
    },
    fetch::{
        Release,
        Version,
    },
    live::{
        CompanyRequests,
        Offer,
        Offered,
        Requests,
    },
    notes::Behind,
    own::{
        Builds,
        InQueue,
    },
    pin::{
        FOLDER,
        LOCKED,
        PIN,
        Pin,
    },
    proofs::{
        CHECKOUT,
        Proofs,
        Tried,
        Versions,
    },
    trial::{
        Trial,
        Tries,
    },
    turn::Turn,
    unpinned::Takes,
};
use crate::{
    Checked,
    Command as CliCommand,
    Context,
    cmd::{
        msg::Print as _,
        run::Queue,
        toolchain::OwnToolchains,
    },
    git_in::{
        CHECKED,
        GitIn,
    },
    happened::{
        Happened,
        What,
    },
};

/// The settings of a version's trial and of the look at it, in the build folder.
const FILE: &str = "version.toml";
/// The link of its request, in the folder of its trial.
pub(crate) const REQUEST: &str = "request.json";
/// The new faults that its looks named, beside it.
const FAULTS: &str = "new-faults.json";
/// Where a way that is under way is to.
pub(crate) const UNDER_WAY: &str = "under-way";
/// When it passed its look, beside it.
pub(crate) const LIVE: &str = "live.json";
/// How long one command of a trial or a look may take.
const TRIED: Duration = Duration::from_secs(60 * 60);
/// How long the services of a new program may take to answer a look, and the wait between two tries.
const UP_WITHIN: Duration = Duration::from_secs(60);
const TRY_AGAIN: Duration = Duration::from_secs(1);
/// How the branch of each request begins.
pub(crate) const BRANCH: &str = "co-";
/// How the rest of a way back's begins.
const BACK: &str = "back-";
/// The variable that names a trial's command the program under trial.
const PROGRAM: &str = "CO_TRIED";
/// The variable that names the number of the version that passed to a command; unset where GitHub has no release of it.
const NUMBER: &str = "CO_VERSION";
/// The variable that names its commit.
const COMMIT: &str = "CO_COMMIT";

/// `co version`.
#[derive(Debug, Args)]
pub struct VersionArgs {
    /// The version to bring live, such as 0.3.0 or main-1a2b3c4d, `back` for the one before the version that main names, or
    /// `next`: a look that has not passed first, then the open request of a version, else the newest version that is out.
    pub to: To,
    /// You looked at the faults that the last look named, and they are no reason to go back: why. It is kept with them, and
    /// the look goes on.
    #[arg(long, value_name = "WHY")]
    pub seen: Option<String>,
    /// With `next`: what you did about what stopped it, a note on what a company has to do, a trial that failed or a way
    /// back. It is kept, and `next` goes on past it: in the daemon where that brings the versions, unless `--row`
    /// is given.
    #[arg(long, value_name = "WHAT", conflicts_with = "seen")]
    pub done: Option<String>,
    /// With `next`: try the version again that a failed trial or a way back left, once what stopped it is mended elsewhere.
    /// `--done` beside it answers a note of that version. It goes on where `--done` does.
    #[arg(long, conflicts_with = "seen")]
    pub again: bool,
    /// With `next`, as the daemon calls it: an open request is left to the daemon, which merges it, and how far this call
    /// came is written down for it.
    #[arg(long, hide = true, conflicts_with_all = ["seen", "done", "again", "row"])]
    pub by_itself: bool,
    /// With `next --by-itself`, as that call starts it: builds the next version on this machine, beside whatever way is under
    /// way.
    #[arg(long, hide = true, requires = "by_itself")]
    pub builds: bool,
    /// With `next`: has the daemon run the tests for macOS alone, of the newest commit whose checks passed, also where they
    /// ran at it before. It brings no version, and says where their result will stand.
    #[arg(long, conflicts_with_all = ["builds", "seen", "done", "again", "row"])]
    pub fence_tests: bool,
    /// The row of a task that its request is for, such as T-0001/Menu: the call that opens the request links it there, with
    /// its caller as the author, and prints the questions on it.
    #[arg(long)]
    pub row: Option<Subtask>,
}

/// Where a version goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum To {
    /// To this one.
    Version(Version),
    /// To the one before.
    Back,
    /// To the one that comes next.
    Next,
}

impl FromStr for To {
    type Err = String;

    fn from_str(text: &str) -> Result<To, String> {
        match text {
            "back" => Ok(To::Back),
            "next" => Ok(To::Next),
            version => version.parse().map(To::Version),
        }
    }
}

impl To {
    /// Where the request on `branch` goes; none where no request of a version has such a branch.
    pub(crate) fn of_branch(branch: &str) -> Option<To> {
        let name = branch.strip_prefix(BRANCH)?;
        let back = name.strip_prefix(BACK);
        if back.is_some_and(|rev| {
            !rev.is_empty() && rev.bytes().all(|byte| byte.is_ascii_hexdigit())
        }) {
            return Some(To::Back);
        }
        name.parse().ok().map(To::Version)
    }
}

impl fmt::Display for To {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            To::Version(version) => version.fmt(f),
            To::Back => f.write_str("back"),
            To::Next => f.write_str("next"),
        }
    }
}

/// A step, by the name its failure is told with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Checks,
    /// It waits for a word of whoever brings the versions.
    Answer,
    Fetch,
    Pin,
    /// This machine gives no program of it.
    Build,
    Trial,
    Request,
    /// As many drafts are open as may be.
    Drafts,
    Merge,
    Install,
    Look,
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Stage::Checks => "checks",
            Stage::Answer => "answer",
            Stage::Fetch => "fetch",
            Stage::Pin => "pin",
            Stage::Build => "build",
            Stage::Trial => "trial",
            Stage::Request => "request",
            Stage::Drafts => "drafts",
            Stage::Merge => "merge",
            Stage::Install => "install",
            Stage::Look => "look",
        })
    }
}

impl Stage {
    /// Whether a later call may pass what stopped here, as a question to GitHub that had no answer.
    pub(crate) fn may_pass(self) -> bool {
        match self {
            Stage::Checks | Stage::Fetch | Stage::Request | Stage::Merge => true,
            Stage::Answer
            | Stage::Pin
            | Stage::Build
            | Stage::Trial
            | Stage::Drafts
            | Stage::Install
            | Stage::Look => false,
        }
    }
}

/// Why the way of a version ended before its end.
#[derive(Debug)]
pub(crate) struct Halt {
    /// The step that failed; none where the way itself could not go on, as when its words did not print.
    pub(crate) stage: Option<Stage>,
    pub(crate) why: Refusal,
}

impl From<Refusal> for Halt {
    fn from(why: Refusal) -> Halt {
        Halt { stage: None, why }
    }
}

impl From<Halt> for Refusal {
    fn from(halt: Halt) -> Refusal {
        halt.why
    }
}

/// Names the step that a refusal stopped.
pub(crate) trait At<T> {
    fn at(self, stage: Stage) -> Result<T, Halt>;
}

impl<T, E: fmt::Display> At<T> for Result<T, E> {
    fn at(self, stage: Stage) -> Result<T, Halt> {
        self.map_err(|why| Halt {
            stage: Some(stage),
            why: Refusal::new(format!("stopped at the step `{stage}`: {why}")),
        })
    }
}

/// `version.toml`: how a company tries a version and looks at it once it serves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trials {
    /// The commands that try a version before its request is opened, each as its words, in a checkout that names it.
    #[serde(default)]
    trial: Vec<Vec<String>>,
    /// The commands that look at the version once it serves, in the main checkout.
    #[serde(default)]
    look: Vec<Vec<String>>,
    /// The commands that run once a version passed its look, with [`NUMBER`] and [`COMMIT`]. One that fails is told of, and
    /// the version stays live.
    #[serde(default)]
    passed: Vec<Vec<String>>,
    /// The log whose new faults are named; without it none is read.
    log: Option<Log>,
    /// Has the daemon bring each version by itself; without it a member calls `co version`.
    pub next: Option<ByDaemon>,
    /// Has the daemon move the main checkout to main at each merge; without it a member pulls there.
    #[serde(default)]
    pub follow: bool,
}

/// How the daemon brings the versions.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ByDaemon {
    /// The row of a task that each request is for.
    pub row: Subtask,
    /// Whether this machine builds the next version, where GitHub has no program of it, beside the checks of its commit.
    #[serde(default)]
    pub here: bool,
}

/// The log that a look reads.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Log {
    /// The file, from the company's work folder.
    file: PathBuf,
    /// How long it is read after an install.
    after: SignedDuration,
    /// How long before the install a fault has to be missing to count as new.
    before: SignedDuration,
    /// Without effect: a fault is known by where it is, not by its words.
    #[serde(default)]
    starts: Vec<String>,
}

impl Switches for Trials {
    fn switches(&self) -> Positions {
        let Trials {
            next,
            follow,
            trial: _,
            look: _,
            passed: _,
            log: _,
        } = self;
        // `here` says how `next` gets a program, and is no feature of its own.
        [("next", next.is_some()), ("follow", *follow)]
            .map(|(key, is_on)| (key.to_owned(), is_on.into()))
            .into()
    }
}

impl Trials {
    /// The file, from the root of the main checkout.
    pub(crate) const FILE: &str = "build/version.toml";

    /// Those that `text`, the file's, holds.
    pub(crate) fn read(text: &str) -> Result<Trials, Refusal> {
        toml::from_str(text).map_err(|e| Refusal::new(format!("{}: {e}", Trials::FILE)))
    }

    /// The commands that try a version, each as a line.
    fn commands(&self) -> Vec<String> {
        self.trial.iter().map(|command| command.join(" ")).collect()
    }

    /// Those in `build`; without the file nothing is tried and nothing looked at.
    pub fn of(build: &Build) -> Result<Trials, Refusal> {
        Ok(build.read_if_there(FILE)?.unwrap_or_default())
    }
}

/// That a version passed its look.
#[derive(Serialize, Deserialize)]
pub(crate) struct Passed {
    /// When.
    pub(crate) at: Timestamp,
}

/// Where the main checkout stands.
pub(crate) struct Stands {
    /// The commit of origin's main.
    pub(crate) head: Sha,
    /// The version that it names.
    pub(crate) named: Commit,
    /// Whether that one serves.
    pub(crate) serves: bool,
}

/// The new faults that the looks at a version named.
#[derive(Default, Serialize, Deserialize)]
struct Named(Vec<Seen>);

/// One of them, with why it is no reason to go back once somebody said so.
#[derive(Serialize, Deserialize)]
struct Seen {
    fault: Fault,
    why: Option<String>,
}

impl Named {
    /// Why `fault` is no reason to go back; none where nobody said so.
    fn why(&self, fault: &Fault) -> Option<&str> {
        self.0
            .iter()
            .find(|seen| seen.fault == *fault)?
            .why
            .as_deref()
    }

    /// Names `fault`, which waits for a word.
    fn name(&mut self, fault: &Fault) {
        if self.0.iter().all(|seen| seen.fault != *fault) {
            self.0.push(Seen {
                fault: fault.clone(),
                why: None,
            });
        }
    }
}

/// The way of a version into the main checkout and onto its services.
pub struct Way<'a> {
    /// The update that installs it.
    pub update: Update<'a>,
    /// Where the request is opened and merged.
    pub requests: &'a dyn Requests,
    /// Who tries its program.
    pub trial: &'a dyn Tries,
    /// Who builds a program that GitHub does not have.
    pub builds: &'a dyn Builds,
    /// The members' work folder, which holds the log.
    pub work: &'a Path,
    /// The state of the company's daemon.
    pub state: &'a Path,
    /// How long a look waits for a duty that fails to work again.
    pub works_within: Duration,
    /// How long the restarted services may take to pass a look.
    pub up_within: Duration,
}

impl CliCommand for VersionArgs {
    fn queue(&self) -> QueueCheck {
        match self.to {
            // The daemon's call has no messages of its own.
            To::Next if self.by_itself => QueueCheck::Read,
            To::Version(_) | To::Next => QueueCheck::Forward,
            // It is called where the version that serves misbehaves, and waits on nobody's messages.
            To::Back => QueueCheck::Read,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let main = ctx.company.main_checkout()?;
        let tell = CompanyDaemon {
            tasks: Store::company_folder(&main),
        };
        let github = ctx.company.owners_github()?;
        let env = ctx.company.env();
        let home = ctx.company.home()?.clone();
        let work = home.work();
        let place = home.path().to_owned();
        let trial = Trial::at(home, &main);
        let toolchains = OwnToolchains::of(&work.join(BUILDS));
        let queue = Queue::of(&ctx.company)?;
        let builds = InQueue {
            queue: &queue,
            toolchains: toolchains.clone(),
            env,
            main: &main,
            versions: Proofs::folder_in(&work.join(BUILDS)),
            scripts: ScriptPrograms::place(&place),
        };
        let way = Way {
            update: Update {
                checkout: main.clone(),
                builds: work.join(BUILDS),
                toolchains,
                github: &github,
                env,
                tell: &tell,
                page: &tell,
                min_free: Room::for_update(ctx.company.build(), &mut io::stderr())
                    .update(),
                takes: Takes::Served,
                waits: Waits::default(),
            },
            requests: &CompanyRequests { main: &main, env },
            trial: &trial,
            builds: &builds,
            work: &work,
            state: &ctx.company.state_dir()?,
            works_within: RETRY,
            up_within: UP_WITHIN,
        };
        if self.builds {
            way.builds_own(ctx.out)?;
        } else if self.fence_tests {
            if self.to != To::Next {
                return Err(Refusal::new("--fence-tests is for `co version next`"));
            }
            let in_session = || Pid::own().ancestors().iter().any(Proc::is_claude);
            if !self.by_itself {
                way.asks_tests(ctx.out)?;
            } else if in_session() {
                // It asks for nothing: a daemon below a session would hear the ask, and call this again.
                return Err(Refusal::new(
                    "these tests start sandboxes, which start in no session of Claude Code: `co version next --fence-tests` \
                     has the daemon run them",
                ));
            } else {
                way.tests_fence(ctx.out)?;
            }
        } else if self.by_itself {
            way.reports(&self, ctx.out)?;
        } else {
            way.go(&self, ctx.out)?;
        }
        Ok(ExitCode::SUCCESS)
    }
}

impl Way<'_> {
    /// Goes as far as it can, saying each step on `out`. Refused while another one is under way, but for an answer that the
    /// daemon goes on after.
    pub fn go(&self, args: &VersionArgs, out: &mut dyn Write) -> Result<(), Refusal> {
        if let Some(end) = self.goes(args, out)? {
            // The daemon goes on from here: it offers a request that nobody linked, and looks for the next version.
            if args.row.is_none() && self.by_daemon()? {
                self.ended(end)?;
            }
            return Ok(());
        }
        if args.to == To::Next && self.leaves_to_daemon(args)? {
            return Ok(self.answers_beside(args, out)?);
        }
        let other = fs::read_to_string(self.folder().join(UNDER_WAY)).unwrap_or_default();
        Err(Refusal::new(format!(
            "`co version {}` is under way",
            other.trim()
        )))
    }

    /// How far it came; none where another call is under way. It looks again after a call that found it under way: a build
    /// and the checks of its commit may end together, or these during the trial, and nothing rings again after both. A call
    /// by hand that opened a request ends with it, since the next one merges.
    pub(crate) fn goes(
        &self,
        args: &VersionArgs,
        out: &mut dyn Write,
    ) -> Result<Option<End>, Halt> {
        // An answer is taken once.
        let answers = args.done.is_some() || args.again;
        loop {
            let began = Timestamp::now();
            let end = self.goes_once(args, out)?;
            let looks_again = match &end {
                Some(End::Newest) => !answers,
                Some(End::Opened(_)) => args.by_itself,
                _ => false,
            };
            if !looks_again || !self.knocked_since(began)? {
                return Ok(end);
            }
        }
    }

    fn goes_once(
        &self,
        args: &VersionArgs,
        out: &mut dyn Write,
    ) -> Result<Option<End>, Halt> {
        let folder = self.folder();
        let unwritten = |e: io::Error| Refusal::new(format!("{}: {e}", folder.display()));
        let Some(_turn) = Turn::of_a_way(&folder).map_err(unwritten)? else {
            return Ok(None);
        };
        folder
            .join(UNDER_WAY)
            .replace_with(args.to.to_string().as_bytes())
            .map_err(unwritten)?;
        let way = if args.to == To::Next {
            self.next(args, out)
        } else if args.done.is_some() {
            Err(Refusal::new("--done is for what stopped `co version next`").into())
        } else if args.again {
            Err(Refusal::new("--again is for `co version next`").into())
        } else if args.by_itself {
            Err(Refusal::new("--by-itself is for `co version next`").into())
        } else {
            self.stands().and_then(|stands| self.on(&stands, args, out))
        };
        Ok(Some(way?))
    }

    /// What main names now, and whether it serves.
    pub(crate) fn stands(&self) -> Result<Stands, Halt> {
        let main = self.main();
        let head = main.fetched().at(Stage::Checks)?;
        let named = main
            .git(&["show", &format!("{head}:{PIN}")])
            .at(Stage::Checks)?;
        let named = Way::pin(&named).at(Stage::Checks)?;
        let serves = self.serves(&named).at(Stage::Checks)?;
        Ok(Stands {
            head,
            named,
            serves,
        })
    }

    /// Goes on to the version that `args` name.
    pub(crate) fn on(
        &self,
        stands: &Stands,
        args: &VersionArgs,
        out: &mut dyn Write,
    ) -> Result<End, Halt> {
        let to = &args.to;
        let main = self.main();
        let Stands {
            head,
            named,
            serves,
        } = stands;
        // Once main is back at a version, the one before main's last move is the one it left.
        let went_back = *to == To::Back && self.went_back(named).at(Stage::Checks)?;
        if !went_back {
            let next = Next::of(to, &main, self.proofs().versions(), (head, named))
                .at(Stage::Checks)?;
            if next.commit != *named {
                if args.seen.is_some() {
                    return Err(format!(
                        "--seen is for the faults of {named}, which main names"
                    ))
                    .at(Stage::Checks);
                }
                return self.requested(&next, args, out);
            }
        }
        if let Some(why) = &args.seen {
            self.seen(named, why).at(Stage::Look)?;
        }
        if *serves {
            self.look(named, to, out)?;
        } else {
            self.install(head, named, to, out)?;
        }
        Ok(End::Live)
    }

    /// Whether main came to `version` by a way back.
    pub(crate) fn went_back(&self, version: &Commit) -> Result<bool, Refusal> {
        Ok(self
            .proofs()
            .tried(version)?
            .is_some_and(|tried| tried.back))
    }

    /// Whether the settings have the daemon bring the versions.
    pub(crate) fn by_daemon(&self) -> Result<bool, Refusal> {
        Ok(self.daemon()?.is_some())
    }

    /// How the daemon brings the versions; none where a member does.
    pub(crate) fn daemon(&self) -> Result<Option<ByDaemon>, Refusal> {
        let trials = Trials::of(&Build::at(self.update.checkout.join(BUILT)))?;
        Ok(trials.next)
    }

    /// Opens the request of `next`, or merges the open one and installs what it names.
    fn requested(
        &self,
        next: &Next,
        args: &VersionArgs,
        out: &mut dyn Write,
    ) -> Result<End, Halt> {
        let to = &args.to;
        let main = self.main();
        let ours = main.repository()?;
        let (version, named) = (&next.commit, &next.named);
        if matches!(next.made, Made::Release(_))
            && self.kept().is_behind(version, named).at(Stage::Checks)?
        {
            let behind = Behind {
                version: version.clone(),
                named: named.clone(),
            };
            return Err(Refusal::from(behind)).at(Stage::Checks);
        }
        // The open request that is to name the version anew.
        let mut again = None;
        if let Some(request) = self
            .update
            .github
            .open_pr(&ours, &next.branch)
            .at(Stage::Request)?
        {
            let request = request.to_string();
            let open = self
                .update
                .github
                .pull_request(Some(&request), None, main.folder);
            let open = open.at(Stage::Request)?;
            let tried = self.proofs().tried(&next.commit).at(Stage::Merge)?;
            let Some(tried) = tried.filter(|tried| tried.head == open.head_sha) else {
                let why = format!(
                    "{request} stands at {}, which no trial of this machine passed: close it and call again",
                    open.head_sha
                );
                return Err(why).at(Stage::Merge);
            };
            if !self.proofs().stands(&open.head_sha).at(Stage::Merge)? {
                out.print(format_args!(
                    "main went back since {request} was tried: it is tried anew\n"
                ))?;
                again = Some(open.reference);
            } else if args.by_itself && open.draft {
                // As it was opened: the call that did ended before it told the daemon, which makes it ready.
                out.print(format_args!("{request} is open and not offered yet\n"))?;
                let trials =
                    Trials::of(&Build::at(main.folder.join(BUILT))).at(Stage::Request)?;
                return Ok(End::Opened(Opened {
                    laid: tried.laid,
                    pr: open.reference,
                    head: open.head_sha,
                    passed: trials.commands(),
                }));
            } else if args.by_itself {
                out.print(format_args!("{request} waits to merge\n"))?;
                return Ok(End::Waits);
            } else {
                match next.made {
                    Made::Release(_) => self.proofs().sound(&next.commit, &open.head_sha),
                    // It brings what has served.
                    Made::Merge(_) => {
                        next.commit.prove(self.update.github).map_err(Refusal::from)
                    }
                }
                .at(Stage::Merge)?;
                self.requests
                    .merge(&open.reference, &open.head_sha)
                    .at(Stage::Merge)?;
                out.print(format_args!("merged {request}\n"))?;
                let head = main.fetched().at(Stage::Install)?;
                self.install(&head, &next.commit, to, out)?;
                return Ok(End::Live);
            }
        }
        self.has_passed(next).at(Stage::Checks)?;
        let Some(opened) = self.offered(next, again, out)? else {
            out.print(format_args!(
                "main names another version by now: this call opens no request of {}\n",
                next.commit
            ))?;
            // A call that goes on looks at once, and one that waits beside a look hears it.
            self.knocks()?;
            return Ok(End::Newest);
        };
        let link = &opened.pr;
        out.print(format_args!("{link} names {}\n", next.commit))?;
        if args.by_itself {
            return Ok(End::Opened(opened));
        }
        if args.row.is_none() && self.by_daemon().at(Stage::Request)? {
            out.print(format_args!(
                "the daemon links it, opens it to its reviewers and goes on\n"
            ))?;
            return Ok(End::Opened(opened));
        }
        let offered = Offered {
            pr: link,
            branch: &next.branch,
            head: &opened.head,
        };
        offered
            .asks(self.requests, args.row.as_ref(), out)
            .at(Stage::Request)?;
        out.print(format_args!(
            "once the approvals that `co pr state {link}` asks for are in, run `co version {to}` again: \
             it merges the request and installs the version\n"
        ))?;
        Ok(End::Opened(opened))
    }

    /// Whether the checks of `next` passed. While they go on, one that this machine built is tried beside them and merges
    /// after them; any other is refused until they passed.
    fn has_passed(&self, next: &Next) -> Result<bool, Refusal> {
        let commit = &next.commit;
        if matches!(next.made, Made::Release(_))
            && self.ours(commit)?.is_some()
            && self.standing(commit, &self.checked(&commit.repo))? == Standing::UnderWay
        {
            return Ok(false);
        }
        commit.prove(self.update.github)?;
        Ok(true)
    }

    /// The folder of the trials, one for each commit.
    pub(crate) fn folder(&self) -> PathBuf {
        Proofs::folder_in(&self.update.builds)
    }

    /// What this machine kept of the versions.
    pub(crate) fn proofs(&self) -> Proofs<'_> {
        let Update {
            checkout,
            env,
            github,
            builds,
            ..
        } = &self.update;
        Proofs::of(checkout, env, *github, builds)
    }

    /// Keeps `why` with each fault of `version` that a look named and nobody answered yet.
    fn seen(&self, version: &Commit, why: &str) -> Result<(), Refusal> {
        let mut named: Named = self.proofs().kept(version, FAULTS)?.unwrap_or_default();
        let mut open = named
            .0
            .iter_mut()
            .filter(|seen| seen.why.is_none())
            .peekable();
        if open.peek().is_none() {
            return Err(Refusal::new(format!(
                "no look at {version} named a fault that waits for --seen"
            )));
        }
        open.for_each(|seen| seen.why = Some(why.to_owned()));
        self.proofs().keep(version, FAULTS, &named)
    }

    pub(crate) fn main(&self) -> GitIn<'_> {
        GitIn::of(&self.update.checkout, self.update.env)
    }

    /// The commit that a pin's `manifest` names.
    fn pin(manifest: &str) -> Result<Commit, Refusal> {
        let pin = Pin::of(manifest).map_err(Refusal::of)?;
        pin.map(Pin::source)
            .ok_or_else(|| Refusal::new(format!("{PIN} pins no commit")))
    }

    /// The version that the pin at `head` names; none where it names a commit alone.
    pub(crate) fn pinned(&self, head: &Sha) -> Result<Option<Version>, Refusal> {
        let manifest = self.main().git(&["show", &format!("{head}:{PIN}")])?;
        let pin = Pin::of(&manifest).map_err(Refusal::of)?;
        Ok(pin.and_then(|pin| pin.version().cloned()))
    }

    /// Whether the main checkout pins `version` and its link leads to that program.
    fn serves(&self, version: &Commit) -> Result<bool, Refusal> {
        let checkout = &self.update.checkout;
        let link = fs::read_link(checkout.join("bin").join(CURRENT)).if_there();
        let link = link.map_err(|e| Refusal::new(format!("{CURRENT}: {e}")))?;
        let pinned = Way::pin(&self.main().git(&["show", &format!("HEAD:{PIN}")])?)?;
        Ok(pinned == *version && link == Some(Tree::in_files(checkout)?.binary().into()))
    }

    /// Makes the pin of `next` on `head` in a checkout of its own, tries it there and opens its request, or has the open
    /// one, `again`, name it; none where main came to name another version since it was read, before the trial or during it.
    fn offered(
        &self,
        next: &Next,
        again: Option<PullRequestRef>,
        out: &mut dyn Write,
    ) -> Result<Option<Opened>, Halt> {
        let main = self.main();
        if again.is_none() {
            // Before the trial, which every call would run in vain.
            self.has_place(&main.repository()?, out)?;
        }
        if self.has_moved(next)? {
            return Ok(None);
        }
        let answered = match next.made {
            Made::Release(_) => {
                self.answered(&next.named, &next.commit).at(Stage::Pin)?
            }
            Made::Merge(_) => String::new(),
        };
        if !answered.is_empty() {
            out.print(format_args!(
                "asked of the company, and answered:\n{answered}"
            ))?;
        }
        let own = self.proofs().own(&next.commit);
        let checkout = own.join(CHECKOUT);
        let bin = checkout.join("bin");
        fs::create_dir_all(&own).at(Stage::Pin)?;
        self.leave(&checkout).at(Stage::Pin)?;
        let shown = checkout.display().to_string();
        // A program finds its company's settings through the git folder that a checkout shares, so this one has its own.
        let from = main.folder.display().to_string();
        main.git(&[
            "clone",
            "--quiet",
            "--shared",
            "--no-checkout",
            &from,
            &shown,
        ])
        .at(Stage::Pin)?;
        let there = GitIn::of(&checkout, self.update.env);
        there
            .git(&["remote", "set-url", "origin", &main.address()?])
            .at(Stage::Pin)?;
        there
            .git(&["checkout", "--quiet", "--detach", next.on.as_str()])
            .at(Stage::Pin)?;
        // The clone took the main checkout's own branch for origin's main, and that one may be behind.
        there
            .git(&["update-ref", &ORIGIN_MAIN, next.on.as_str()])
            .at(Stage::Pin)?;
        fs::create_dir_all(&bin).at(Stage::Pin)?;
        let laid = bin.join(CURRENT);
        let ours = self.ours(&next.commit).at(Stage::Fetch)?;
        match &next.made {
            Made::Release(version) => {
                let release = match &ours {
                    Some(ours) => {
                        let origins = self.update.origins();
                        ours.lay(&next.commit, &origins, &laid).at(Stage::Fetch)?;
                        out.print(format_args!(
                            "took {version}, which this machine built\n"
                        ))?;
                        ours.clone()
                    }
                    None => {
                        let release = Release::unpinned(
                            version.clone(),
                            &next.commit,
                            self.update.github,
                            self.update.env,
                            &laid,
                        );
                        let release = release.at(Stage::Fetch)?;
                        out.print(format_args!(
                            "fetched {version} with its signed record\n"
                        ))?;
                        self.proofs()
                            .released(&next.commit, &release)
                            .at(Stage::Fetch)?;
                        release
                    }
                };
                let manifest = checkout.join(PIN);
                let text = fs::read_to_string(&manifest).at(Stage::Pin)?;
                let text = release.pinned_in(&text, &next.named).at(Stage::Pin)?;
                fs::write(&manifest, text).at(Stage::Pin)?;
                let words = ["update", "--quiet", "--workspace"];
                let (cargo, folder) = self
                    .update
                    .cargo(&words, &checkout.join(FOLDER))
                    .at(Stage::Pin)?;
                self.ran(&cargo, &folder, &[]).at(Stage::Pin)?;
            }
            Made::Merge(merge) => {
                // A merge is undone against its first parent; git takes no `-m` for a squash, which has one.
                let mut revert = vec!["revert", "--no-commit"];
                let parents = there.git(&["rev-list", "--parents", "-1", merge.as_str()]);
                if parents.at(Stage::Pin)?.split_whitespace().count() > 2 {
                    revert.extend(["-m", "1"]);
                }
                revert.push(merge.as_str());
                there.git(&revert).at(Stage::Pin)?;
                let before = self
                    .update
                    .checkout
                    .join("bin")
                    .join(Tree::in_files(&checkout)?.binary());
                if before.exists() {
                    fs::copy(&before, &laid)
                        .map_err(|e| {
                            format!("{}, the program before: {e}", before.display())
                        })
                        .at(Stage::Fetch)?;
                } else {
                    let text = fs::read_to_string(checkout.join(PIN)).at(Stage::Pin)?;
                    let pin = Pin::of(&text).at(Stage::Pin)?;
                    pin.and_then(|pin| pin.lay(&self.update.origins(), &laid))
                        .ok_or_else(|| {
                            format!(
                                "bin holds {} no longer and its pin names no release: open a request that puts the pin \
                                 back by hand, and `co update` builds it",
                                next.commit
                            )
                        })
                        .at(Stage::Fetch)?
                        .at(Stage::Fetch)?;
                }
            }
        }
        // It reads the settings beside it and the tables in `build` beside its folder.
        let program = bin.join(Tree::in_files(&checkout)?.binary());
        fs::rename(&laid, &program).at(Stage::Pin)?;
        fs::copy(checkout.join(SETTINGS), Settings::beside(&program)).at(Stage::Pin)?;
        there.git(&["add", "--", PIN, LOCKED]).at(Stage::Pin)?;
        let laid = match next.made {
            Made::Release(_) => {
                let laid = self.lays(&program, &checkout).at(Stage::Pin)?;
                if !laid.is_empty() {
                    let add: Vec<&str> = ["add", "--"]
                        .into_iter()
                        .chain(laid.iter().map(String::as_str))
                        .collect();
                    there.git(&add).at(Stage::Pin)?;
                }
                laid
            }
            // Its commit undoes them with the pin, and git has them ready for it.
            Made::Merge(_) => {
                let undone = there
                    .git(&["diff", "--cached", "--name-only", "-z"])
                    .at(Stage::Pin)?;
                let beside = undone
                    .split_terminator('\0')
                    .filter(|path| ![PIN, LOCKED].contains(path));
                beside.map(str::to_owned).collect()
            }
        };
        there
            .git(&["commit", "--quiet", "--signoff", "-m", &next.title()])
            .at(Stage::Pin)?;
        let tried = there.commit("HEAD").at(Stage::Pin)?;
        let mut commands =
            vec![vec![program.display().to_string(), "settings".to_owned()]];
        if checkout.join(ACTS).exists() {
            commands.push(
                [&program.display().to_string(), "settings", "acts", ACTS]
                    .map(str::to_owned)
                    .to_vec(),
            );
        }
        let trials = Trials::of(&Build::at(checkout.join(BUILT))).at(Stage::Trial)?;
        self.passes(&commands, &program, &checkout, out)?;
        // The version before has served; a fault of the one that serves must not wait for a trial of it.
        let took = match next.made {
            Made::Release(_) => {
                let began = Instant::now();
                let passed = self.trial.run(&program).at(Stage::Trial)?;
                let took = began.elapsed();
                out.print(format_args!(
                    "served a store of its own in {} s and {passed}\n",
                    took.as_secs()
                ))?;
                Some(took)
            }
            Made::Merge(_) => None,
        };
        self.passes(&trials.trial, &program, &checkout, out)?;
        let record = Tried {
            head: tried.clone(),
            back: matches!(next.made, Made::Merge(_)),
            laid: laid.clone(),
        };
        self.proofs()
            .passed(&next.commit, &record)
            .at(Stage::Trial)?;
        if again.is_none() {
            // Others opened theirs during the trial.
            self.has_place(&main.repository()?, out)?;
        }
        if self.has_moved(next)? {
            return Ok(None);
        }
        main.git(&["fetch", "--quiet", "--no-write-fetch-head", &shown, "HEAD"])
            .at(Stage::Request)?;
        let to = format!("+{tried}:refs/heads/{}", next.branch);
        self.main()
            .within(CHECKED)
            .git(&["push", "--quiet", &main.address()?, &to])
            .at(Stage::Request)?;
        let body = next.body(
            &trials,
            &Shown {
                laid: &laid,
                took,
                ours: ours.is_some(),
                // Where they failed meanwhile the next look closes the request.
                has_passed: matches!(self.has_passed(next), Ok(true)),
                unpassed: next.unpassed(self.update.github),
                answered,
            },
        );
        let offer = Offer {
            repo: &main.repository()?,
            branch: &next.branch,
            title: &next.title(),
            body: &body,
        };
        // One that is open got its new commit by the push.
        let request = again.map_or_else(|| self.requests.open(&offer), Ok);
        let request = request.at(Stage::Request)?;
        self.proofs()
            .keep(&next.commit, REQUEST, &request)
            .at(Stage::Request)?;
        Ok(Some(Opened {
            pr: request,
            head: tried,
            passed: trials.commands(),
            laid,
        }))
    }

    /// Whether main names another version by now than the one that `next` comes after. A way back goes on: it undoes one merge,
    /// whatever came after it.
    fn has_moved(&self, next: &Next) -> Result<bool, Halt> {
        match next.made {
            Made::Release(_) => Ok(self.stands()?.named != next.named),
            Made::Merge(_) => Ok(false),
        }
    }

    /// Stops where `repo` has as many drafts as may be. Without the daemon's answer it goes on: the way back from a version
    /// whose daemon does not answer needs a request too.
    fn has_place(&self, repo: &Repo, out: &mut dyn Write) -> Result<(), Halt> {
        match self.update.tell.no_draft(repo) {
            Ok(None) => Ok(()),
            Ok(Some(why)) => Err(why).at(Stage::Drafts),
            Err(why) => Ok(out.print(format_args!(
                "the open drafts of {repo} were not looked at: {why}\n"
            ))?),
        }
    }

    /// The version of `commit` that this machine built; none where it built none.
    pub(crate) fn ours(&self, commit: &Commit) -> Result<Option<Release>, Refusal> {
        let kept = self.proofs().versions().release(&commit.rev)?;
        Ok(kept.filter(Release::is_ours))
    }

    /// Has `program` lay its own texts in `checkout`: the files that it wrote.
    fn lays(&self, program: &Path, checkout: &Path) -> Result<Vec<String>, Refusal> {
        let lay =
            [&program.display().to_string(), "settings", "lay", "."].map(str::to_owned);
        let done = self.ran(&lay, checkout, &[])?;
        Ok(String::from_utf8_lossy(&done.stdout)
            .lines()
            .map(str::to_owned)
            .collect())
    }

    /// Runs `commands` in `checkout`, each told of the `program` under trial.
    fn passes(
        &self,
        commands: &[Vec<String>],
        program: &Path,
        checkout: &Path,
        out: &mut dyn Write,
    ) -> Result<(), Halt> {
        for command in commands {
            self.ran(
                command,
                checkout,
                &[(PROGRAM, program.as_os_str().to_owned())],
            )
            .at(Stage::Trial)?;
            out.print(format_args!("passed: {}\n", command.join(" ")))?;
        }
        Ok(())
    }

    /// Takes away the `checkout` of a trial.
    fn leave(&self, checkout: &Path) -> Result<(), Refusal> {
        let gone = fs::remove_dir_all(checkout).if_there();
        gone.map(drop)
            .map_err(|e| Refusal::new(format!("{}: {e}", checkout.display())))
    }

    /// Brings `head`, which names `version`, into the main checkout, updates, and looks at what serves.
    fn install(
        &self,
        head: &Sha,
        version: &Commit,
        to: &To,
        out: &mut dyn Write,
    ) -> Result<(), Halt> {
        let main = self.main();
        let branch = main.git(&["branch", "--show-current"]).at(Stage::Install)?;
        if branch.trim() != MAIN {
            return Err(format!(
                "the main checkout is on {:?}, not {MAIN}",
                branch.trim()
            ))
            .at(Stage::Install);
        }
        main.git(&["merge", "--ff-only", "--quiet", head.as_str()])
            .at(Stage::Install)?;
        // The hook of the merge may update too: this waits for that one and finds its work done.
        let mut said = Vec::new();
        let updated = self.update.run(out, &mut said);
        updated
            .map_err(|_| String::from_utf8_lossy(&said).trim().to_owned())
            .at(Stage::Install)?;
        out.print(format_args!("installed {version}\n"))?;
        self.leave(&self.proofs().own(version).join(CHECKOUT))?;
        self.look(version, to, out)
    }

    /// Looks at `version`, which serves: its own word on the settings, the company's looks, what its duties can't do, and the
    /// faults since it serves that the time before has not. A later call finds the same faults.
    fn look(&self, version: &Commit, to: &To, out: &mut dyn Write) -> Result<(), Halt> {
        let checkout = &self.update.checkout;
        let program = checkout.join("bin").join(CURRENT);
        let trials = Trials::of(&Build::at(checkout.join(BUILT))).at(Stage::Look)?;
        let reads = [program.display().to_string(), "settings".to_owned()];
        let named = [(PROGRAM, program.as_os_str().to_owned())];
        self.ran(&reads, checkout, &named).at(Stage::Look)?;
        for command in &trials.look {
            self.passes_once_up(command, checkout, &named)
                .at(Stage::Look)?;
        }
        if let Some(log) = &trials.log {
            let began = self.serves_since().at(Stage::Look)?;
            // Nothing tells that a fault stays away: the time has to pass.
            let left = (began + log.after).duration_since(Timestamp::now());
            if left.is_positive() {
                let shown = SignedDuration::from_secs(left.as_secs());
                out.print(format_args!("serves; its log is read in {shown:#}\n"))?;
                self.waits(version, began + log.after, out)
                    .at(Stage::Look)?;
            }
            let mut named: Named = self
                .proofs()
                .kept(version, FAULTS)
                .at(Stage::Look)?
                .unwrap_or_default();
            let mut stops = Vec::new();
            for fails in self.fails(version, (began, log.after), &named, out)? {
                let since = fails.since;
                let line = format!("fails since {since}: {fails}");
                let fault = Fault::Duty {
                    duty: fails.duty,
                    key: fails.key,
                };
                match named.why(&fault) {
                    _ if since < began => {
                        out.print(format_args!("as before, {line}\n"))?
                    }
                    Some(why) => out.print(format_args!("seen, {why}, {line}\n"))?,
                    None => {
                        named.name(&fault);
                        stops.push(line);
                    }
                }
            }
            let (before, since) =
                log.around((self.work, self.state), began).at(Stage::Look)?;
            for grown in since.grown_since(&before, log.after) {
                out.print(format_args!("{grown}\n"))?;
            }
            for new in since.new_since(&before) {
                match named.why(new.fault) {
                    _ if !new.fault.stops() => out.print(format_args!("new, {new}\n"))?,
                    Some(why) => out.print(format_args!("seen, {why}, {new}\n"))?,
                    None => {
                        named.name(new.fault);
                        stops.push(new.to_string());
                    }
                }
            }
            if !stops.is_empty() {
                self.proofs()
                    .keep(version, FAULTS, &named)
                    .at(Stage::Look)?;
                let why = format!(
                    "it has faults that the time before had not:\n{}\n`co version back` takes a version back; \
                     `co version {to} --seen \"<why>\"` goes on once you looked at them",
                    stops.join("\n")
                );
                return Err(why).at(Stage::Look);
            }
        }
        if let To::Version(number) = to {
            let is_ours = self.ours(version).at(Stage::Look)?.is_some();
            let number = (!is_ours).then(|| (NUMBER, number.to_string().into()));
            let mut told = vec![(COMMIT, OsString::from(version.rev.as_str()))];
            told.extend(number);
            for command in &trials.passed {
                if let Err(why) = self.ran(command, checkout, &told) {
                    out.print(format_args!(
                        "live, but `{}` failed: {why}\n",
                        command.join(" ")
                    ))?;
                }
            }
        }
        match self.waited(version) {
            Ok(Some(waited)) => out.print(format_args!("{waited}\n"))?,
            Ok(None) => {}
            Err(why) => out.print(format_args!(
                "nobody knows how long its changes waited: {why}\n"
            ))?,
        }
        let passed = Passed {
            at: Timestamp::now(),
        };
        self.proofs().keep(version, LIVE, &passed).at(Stage::Look)?;
        if let Err(why) = self.drops_old(version) {
            out.print(format_args!("what old versions left stays: {why}\n"))?;
        }
        out.print(format_args!("live: {version}\n"))?;
        Ok(())
    }

    /// What the duties can't do at the end of the look at `version`, which `began` and is `after` long: all but what began to fail
    /// later. Where one began to fail in the look and nobody has `named` why that is no reason to go back, it waits for what
    /// works again. That is long enough for a duty whose whole turn failed. One thing that failed in a turn is tried again at
    /// the duty's own pace, which may be later, and one that is gone by then is not tried any more: `--seen` answers both.
    fn fails(
        &self,
        version: &Commit,
        (began, after): (Timestamp, SignedDuration),
        named: &Named,
        out: &mut dyn Write,
    ) -> Result<Vec<Fails>, Halt> {
        let end = began + after;
        let read = || {
            let mut fails = Records::in_state(self.state).fails().map_err(Refusal::of)?;
            fails.retain(|fails| fails.since < end);
            Ok::<_, Refusal>(fails)
        };
        let fails = read().at(Stage::Look)?;
        let waits = |fails: &Fails| {
            let fault = Fault::Duty {
                duty: fails.duty.clone(),
                key: fails.key.clone(),
            };
            fails.since >= began && named.why(&fault).is_none()
        };
        let again = end + self.works_within;
        if !fails.iter().any(waits) || again <= Timestamp::now() {
            return Ok(fails);
        }
        out.print(format_args!(
            "a duty fails; the look waits until {again:.0} for what works again\n"
        ))?;
        self.waits(version, again, out).at(Stage::Look)?;
        read().at(Stage::Look)
    }

    /// When the program that serves took its place: the time of its link.
    pub(crate) fn serves_since(&self) -> Result<Timestamp, Refusal> {
        let link = self.update.checkout.join("bin").join(CURRENT);
        let unread = |why: String| Refusal::new(format!("{}: {why}", link.display()));
        let laid = fs::symlink_metadata(&link).and_then(|link| link.modified());
        Timestamp::try_from(laid.map_err(|e| unread(e.to_string()))?)
            .map_err(|e| unread(e.to_string()))
    }

    /// Runs `command` as [`Way::ran`] does, again and again while it fails, for as long as the services may take. They
    /// start anew with the program, and none of them tells when it answers.
    fn passes_once_up(
        &self,
        command: &[String],
        folder: &Path,
        vars: &[(&str, OsString)],
    ) -> Result<Done, Refusal> {
        let began = Instant::now();
        loop {
            let ran = self.ran(command, folder, vars);
            if ran.is_ok() || began.elapsed() + TRY_AGAIN > self.up_within {
                return ran;
            }
            SystemClock.sleep(TRY_AGAIN);
        }
    }

    /// Runs `command` in `folder` with `vars`; its words where it fails.
    fn ran(
        &self,
        command: &[String],
        folder: &Path,
        vars: &[(&str, OsString)],
    ) -> Result<Done, Refusal> {
        let mut env = self.update.env_of_builds()?;
        for (name, value) in vars {
            env.0.insert(name.into(), value.clone());
        }
        let run = Command::new(command.iter().cloned(), TRIED)
            .cwd(folder)
            .env(env);
        let done = System::default().run(&run)?;
        if done.succeeded() {
            return Ok(done);
        }
        // A script says why it fails on either output.
        let said = format!("{}\n{}", String::from_utf8_lossy(&done.stdout), done.said());
        let ended = done.code.map_or("ended by a signal".to_owned(), |code| {
            format!("exited {code}")
        });
        Err(Refusal::new(format!(
            "`{}` {ended}: {}",
            command.join(" "),
            Tail(&said)
        )))
    }
}

/// The last lines of what a command said.
pub(crate) struct Tail<'a>(pub(crate) &'a str);

impl Tail<'_> {
    const LINES: usize = 20;
}

impl fmt::Display for Tail<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lines: Vec<&str> = self
            .0
            .lines()
            .filter(|line| !line.trim().is_empty())
            .collect();
        f.write_str(&lines[lines.len().saturating_sub(Self::LINES)..].join("\n"))
    }
}

impl Log {
    /// The faults in the time before `began` and in the time after it, of the daemon whose state is `state` and whose log lies in
    /// `work`. The log tells of the time that the daemon's file does not cover: of a version that wrote none. In the file the
    /// time after begins with the new daemon, since the one before writes there until it ends.
    fn around(
        &self,
        (work, state): (&Path, &Path),
        began: Timestamp,
    ) -> Result<(Faults, Faults), Refusal> {
        let file = work.join(&self.file);
        let unread =
            |file: &Path, e: io::Error| Refusal::new(format!("{}: {e}", file.display()));
        let log = fs::read(&file).map_err(|e| unread(&file, e))?;
        let logged = Happened::of_log(&String::from_utf8_lossy(&log));
        let told = Happened::all(state).map_err(|e| unread(state, e))?;
        let begins = |one: &&Happened| one.what == What::Begins;
        let covered = told.first().map(|one| one.at);
        let uncovered = |one: &&Happened| covered.is_none_or(|from| one.at < from);
        let earlier = logged.iter().filter(uncovered).chain(&told);
        let before = Faults::between(earlier, began - self.before, began);
        let mut begun = told.iter().filter(begins).map(|one| one.at);
        let (later, from) = match begun.find(|at| *at >= began) {
            Some(at) => (&told, at),
            None => (&logged, began),
        };
        Ok((before, Faults::between(later, from, began + self.after)))
    }
}

/// What the request of a version is made from.
enum Made {
    /// The version's program, GitHub's or the one that this machine built.
    Release(Version),
    /// The merge that moved the pin away from it.
    Merge(Sha),
}

/// What the request of a version tells of it beside its commit.
struct Shown<'a> {
    /// The texts that it lays, which come with the request.
    laid: &'a [String],
    /// How long the program's own trial ran.
    took: Option<Duration>,
    /// Whether this machine built it.
    ours: bool,
    /// Whether its checks passed on main; those of one that this machine built may go on.
    has_passed: bool,
    /// The lines on the checks that did not pass at its commit.
    unpassed: String,
    /// The notes on what it asks of the company, each with its answer.
    answered: String,
}

/// The version to go to.
pub(crate) struct Next {
    /// The commit of origin's main that its request stands on.
    on: Sha,
    /// The version that main names there.
    named: Commit,
    pub(crate) commit: Commit,
    made: Made,
    /// The branch of its request.
    branch: String,
}

impl Next {
    /// That of `to`, where origin's main stands at `head`: the commit of a version is the one that `versions` keep, else the
    /// one of its tag.
    pub(crate) fn of(
        to: &To,
        main: &GitIn<'_>,
        versions: &Versions,
        (head, named): (&Sha, &Commit),
    ) -> Result<Next, Refusal> {
        match to {
            To::Version(version) => {
                let repo = PROGRAM_REPOSITORY.parse()?;
                let mut commit = Commit {
                    repo,
                    rev: head.clone(),
                };
                let next = |commit| Next {
                    on: head.clone(),
                    named: named.clone(),
                    commit,
                    made: Made::Release(version.clone()),
                    branch: format!("{BRANCH}{version}"),
                };
                if let Some(rev) = versions.commit(version)? {
                    commit.rev = rev;
                    return Ok(next(commit));
                }
                let tag = format!("refs/tags/{version}");
                let told = main.git(&[
                    "ls-remote",
                    &commit.url(),
                    &tag,
                    &format!("{tag}^{{}}"),
                ])?;
                // The commit of a tag that is an object of its own stands on the line after it.
                let rev = told
                    .lines()
                    .last()
                    .and_then(|line| line.split_whitespace().next());
                let rev = rev.ok_or_else(|| {
                    Refusal::new(format!("{} has no version {version}", commit.repo))
                })?;
                commit.rev = rev
                    .parse()
                    .map_err(|e| Refusal::new(format!("{tag}: {e}")))?;
                Ok(next(commit))
            }
            To::Next => Err(Refusal::new("`next` is no version")),
            To::Back => {
                let touched = main.git(&[
                    "log",
                    "--first-parent",
                    "--format=%H",
                    head.as_str(),
                    "--",
                    PIN,
                ])?;
                let moved = touched.lines().find_map(|merge| {
                    let before = main.git(&["show", &format!("{merge}^:{PIN}")]);
                    match before.and_then(|text| Way::pin(&text)) {
                        Ok(before) if before == *named => None,
                        before => Some(before.map(|before| (merge, before))),
                    }
                });
                let (moved, before) = moved.ok_or_else(|| {
                    Refusal::new(format!("main never named another version than {named}"))
                })??;
                let moved: Sha = moved
                    .parse()
                    .map_err(|e| Refusal::new(format!("{moved}: {e}")))?;
                Ok(Next {
                    on: head.clone(),
                    named: named.clone(),
                    commit: before,
                    branch: format!("{BRANCH}{BACK}{}", moved.short_sha()),
                    made: Made::Merge(moved),
                })
            }
        }
    }

    fn title(&self) -> String {
        let short = self.commit.rev.short_sha();
        match &self.made {
            Made::Release(version) => format!("chore(co): move co to {version}, {short}"),
            Made::Merge(_) => format!("chore(co): take co back to {short}"),
        }
    }

    /// A line for each run at its commit that did not pass. An answer that GitHub fails to give is said there too: it holds
    /// no request up.
    fn unpassed(&self, github: &dyn GitHub) -> String {
        match self.commit.unpassed(github) {
            Ok(runs) => runs
                .iter()
                .map(|run| {
                    let link = RunRef {
                        repo: self.commit.repo.clone(),
                        id: run.id,
                    };
                    let (workflow, state) = (run.workflow(), run.state());
                    format!(
                        "- `{workflow}` has not passed at this commit, {state}: {link}\n"
                    )
                })
                .collect(),
            Err(why) => {
                format!("- Which checks did not pass at this commit: {why}\n")
            }
        }
    }

    /// The text of its request.
    fn body(&self, trials: &Trials, shown: &Shown<'_>) -> String {
        let Shown {
            laid,
            took,
            ours,
            has_passed,
            unpassed,
            answered,
        } = shown;
        let (checked, waits) = match has_passed {
            true => (", and its `ci` passed there", ""),
            false => (
                "",
                "- Its `ci` on `main`, which goes on: this request merges once that passed.\n",
            ),
        };
        let answered = match answered.as_str() {
            "" => String::new(),
            answered => format!("**Asked of the company**\n{answered}\n"),
        };
        let (why, changes) = match &self.made {
            Made::Release(version) => (
                format!("The company's `co` moves to version {version}."),
                format!("`{LOCKED}` goes with it."),
            ),
            Made::Merge(merge) => (
                format!("The company's `co` goes back to the version before {merge}."),
                format!("All else that {merge} changed is undone with it."),
            ),
        };
        let laid: String = laid
            .iter()
            .map(|file| match self.made {
                Made::Release(_) => {
                    format!("\n- `{file}` is the text that this version lays.")
                }
                Made::Merge(_) => format!("\n- `{file}` goes back too."),
            })
            .collect();
        let served = took.map_or_else(String::new, |took| {
            let took = took.as_secs();
            format!("- The program served a manager and two members on a store of its own, in {took} s.\n")
        });
        let unsigned = match (&self.made, *ours) {
            (Made::Release(_), true) => {
                "- What built the program: this company's own machine did, and GitHub has no signed record of it.\n"
            }
            _ => "",
        };
        let passed: String = trials
            .trial
            .iter()
            .map(|command| format!("- `{}`: passed.\n", command.join(" ")))
            .collect();
        format!(
            "{why}\n\n**Changes**\n- `{PIN}` names {}/commit/{} in place of `{}`. {changes}{laid}\n\n\
             {answered}**Verified**\n- The commit is on `main` of its repository{checked}.\n- The program reads \
             the settings of this request.\n{served}{passed}\n**Not verified**\n{waits}{unpassed}{unsigned}- The program on the live store: `co version` \
             looks at it once it serves.\n",
            self.commit.url(),
            self.commit.rev,
            self.named.rev,
        )
    }
}
