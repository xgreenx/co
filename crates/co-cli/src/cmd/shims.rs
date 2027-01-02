//! `shims` and `gh-app`: the gh and git shims and the GitHub App token.

use std::{
    cell::OnceCell,
    env,
    fs,
    io::{
        self,
        Read,
        Write,
    },
    iter,
    os::unix::ffi::OsStrExt as _,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    time::Duration,
};

use clap::Subcommand;
use co_command::{
    ghapp::{
        AppConfig,
        Operation,
        handed,
    },
    git::{
        GitSettings,
        PublicClones,
    },
    push::PushSearch,
    reads::{
        ANSWER,
        Answered,
        Read as OwnersRead,
        ReadRoute,
        Shown,
    },
    shim::{
        Advice,
        Approving,
        Expanded,
        GhCall,
        Opening,
        OpeningKind,
        Public,
        Shim,
    },
};
use co_core::{
    Acts,
    Build,
    Clock as _,
    Command as Run,
    CommandRunner as _,
    Env,
    GitDir,
    Home,
    Pid,
    Proc,
    Refusal,
    Repo,
    System,
    SystemClock,
    daemon::ask,
};
use co_github::{
    FoundRepo,
    GitHub,
    LoginFile as _,
    MainRow,
    PLACE,
    PullRequest,
};
use co_lints::{
    Gap,
    Kept,
    Linted,
};
use co_messages::queue::QueueCheck;
use co_review::answers::{
    Callers,
    CodeChecks,
    NoCallers,
};
use co_store::roster::Session;
use co_watch::{
    crowded::{
        CrowdAsk,
        CrowdRoute,
        NewDraft,
        NoDraftRoute,
    },
    placeline::Tip,
};

use crate::{
    Checked,
    Command,
    Company,
    Context,
    cmd::{
        callers::InClone,
        changed::Changed,
        env_file::{
            EnvFile,
            StartLine,
        },
        hook::lines::Lines,
        run::Queue,
    },
};

mod apart_push;
mod format;
pub mod formatters;
pub(crate) mod git;
pub(crate) mod push_stop;
mod tools;
mod workflow;

pub use tools::Tools;

use git::{
    GitArgs,
    GitSshArgs,
};

/// `shims` and `gh-app`: the gh and git shims and the GitHub App token.
#[derive(Debug, Subcommand)]
pub enum ShimsArgs {
    /// SessionStart: has the daemon put the checkout's bin/shims, and bin/builds where it has one, first on PATH for
    /// every Bash command of the session, or says why PATH stays as it is, and says which git variable the session
    /// was given otherwise than co's git settings, and when the file they include for the clones of public repositories
    /// is not the one co prints. Without `app.toml` the company has no App, and neither is said.
    Shims,
    /// The GitHub App's logins: gh's, and git's credential helper.
    #[command(subcommand)]
    GhApp(GhAppArgs),
    /// Runs the real git, as `bin/shims/git` hands it over: with the https and file transports, ssh to the hosts of the
    /// company's projects, and traces that hide credentials. Refused: a push that skips its search or that the owner's stop holds, and, in the company's checkout,
    /// what would change its settings or push past the check of its address.
    Git(GitArgs),
    /// Starts ssh for git, which runs it in ssh's place: for a fetch from a host that a project of the company has as its
    /// origin, and for a push to where that project pushes. Any other call is refused.
    #[command(hide = true)]
    GitSsh(GitSshArgs),
}

impl Command for ShimsArgs {
    fn queue(&self) -> QueueCheck {
        match self {
            // git and gh run it on every call, and they run with no gate or refusal; a session's start runs
            // `shims` before it reads anything.
            ShimsArgs::Shims
            | ShimsArgs::GhApp(_)
            | ShimsArgs::Git(_)
            | ShimsArgs::GitSsh(_) => QueueCheck::Read,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        match self {
            ShimsArgs::Shims => {
                // Claude Code sets the session's variables from `.claude/settings.json` before SessionStart runs.
                let env = ctx.company.env();
                let app = AppConfig::named(ctx.company.build());
                if app && let Some(differs) = GitSettings::SESSION.first_difference(env) {
                    writeln!(
                        ctx.out,
                        "co shims: the session's git settings differ from co's at {differs}"
                    )
                    .map_err(|e| Refusal::new(format!("shims: {e}")))?;
                }
                let clones = ctx.company.build().path().join("git-hooks/public.config");
                // git says nothing of an included file that is missing.
                if app
                    && fs::read_to_string(&clones).ok() != Some(PublicClones.to_string())
                {
                    writeln!(
                        ctx.out,
                        "co shims: {} is not what `co hook clones` prints, so the company's checkout may lack its settings, and a \
                         clone of a public repository its hooks and address: write it there",
                        clones.display()
                    )
                    .map_err(|e| Refusal::new(format!("shims: {e}")))?;
                }
                let checkout = Checkout::of_binary()
                    .map_err(|e| Refusal::new(format!("shims: {e}")))?;
                if !checkout.shims().is_dir() {
                    if !app {
                        return Ok(ExitCode::SUCCESS);
                    }
                    writeln!(
                        ctx.out,
                        "co shims: no folder {}, so PATH stays as it is. Make it with an executable `gh` that runs \
                         `co gh-app gh \"$@\"`: gh then acts as the company's GitHub App",
                        checkout.shims().display()
                    )
                    .map_err(|e| Refusal::new(format!("shims: {e}")))?;
                } else if let Some(env_file) = EnvFile::of(env)
                    && let Err(why) = ctx.company.starts(env_file, StartLine::Path)
                {
                    writeln!(
                        ctx.out,
                        "co shims: PATH stays as it is, so git and gh are not the company's in this session: {why}"
                    )
                    .map_err(|e| Refusal::new(format!("shims: {e}")))?;
                }
                Ok(ExitCode::SUCCESS)
            }
            ShimsArgs::GhApp(call) => Ok(call.run(&ctx.company)),
            ShimsArgs::Git(call) => call.run(&ctx.company),
            ShimsArgs::GitSsh(call) => call.run(&ctx.company),
        }
    }
}

/// A checkout with a `bin` of the company's programs.
pub struct Checkout(pub PathBuf);

impl Checkout {
    /// The checkout this binary lives in, as `bin/co` finds its own: the folder above its `bin`, its links resolved.
    pub fn of_binary() -> io::Result<Checkout> {
        let binary = env::current_exe()?.canonicalize()?;
        binary
            .parent()
            .and_then(Path::parent)
            .map(|checkout| Checkout(checkout.to_owned()))
            .ok_or_else(|| {
                io::Error::other(format!(
                    "{} lies in no checkout's bin",
                    binary.display()
                ))
            })
    }

    /// The folder of the programs that stand before the real ones on PATH.
    pub fn shims(&self) -> PathBuf {
        self.0.join("bin").join("shims")
    }

    /// The folder of the stand-ins of cargo and forge, which co steps past for the builds it starts.
    fn builds(&self) -> PathBuf {
        self.0.join("bin").join("builds")
    }

    /// The line that puts this checkout's `bin/shims`, its `bin/builds` where it has one, and the folder of links of
    /// `tools` first on PATH, and takes the folders `tools` hides off it; each path single-quoted for the shell. Claude
    /// Code sources it before each Bash command, and again from each later start's file, so it leaves a PATH that
    /// already begins with them as it is.
    pub fn export(&self, tools: &Tools) -> Vec<u8> {
        let builds = Some(self.builds()).filter(|builds| builds.is_dir());
        let mut first = Vec::new();
        for folder in iter::once(self.shims())
            .chain(builds)
            .chain(iter::once(tools.folder.clone()))
        {
            first.extend_from_slice(&folder.quoted());
            first.push(b':');
        }
        let mut line = b"case \":$PATH:\" in :".to_vec();
        line.extend_from_slice(&first);
        line.extend_from_slice(
            b"*) ;; *) PATH=$(printf %s \"$PATH\" | awk -v RS=: -v ORS=:",
        );
        let mut stays = vec!["1".to_owned()];
        for (at, hidden) in tools.hidden.iter().enumerate() {
            line.extend_from_slice(format!(" -v f{at}=").as_bytes());
            line.extend_from_slice(&hidden.quoted());
            stays.push(format!("$0 != f{at}"));
        }
        let stays = format!(" '{}'); export PATH=", stays.join(" && "));
        line.extend_from_slice(stays.as_bytes());
        line.extend_from_slice(&first);
        line.extend_from_slice(b"\"${PATH%:}\" ;; esac\n");
        line
    }
}

/// A path as the shell reads it.
trait Quoted {
    /// It single-quoted.
    fn quoted(&self) -> Vec<u8>;
}

impl Quoted for Path {
    fn quoted(&self) -> Vec<u8> {
        let mut quoted = vec![b'\''];
        for &byte in self.as_os_str().as_bytes() {
            match byte {
                b'\'' => quoted.extend_from_slice(b"'\\''"),
                byte => quoted.push(byte),
            }
        }
        quoted.push(b'\'');
        quoted
    }
}

/// A call of `gh-app`, as `bin/gh-app` takes it.
#[derive(Debug, Subcommand)]
pub enum GhAppArgs {
    /// git's credential helper; git runs it, with get, store or erase. It gives the App's token where `acts.toml` has
    /// the App push, and nothing where it names the owner.
    GitCredential {
        /// get, store or erase; any other is ignored, as gitcredentials(7) asks of a helper.
        operation: Operation,
    },
    /// The real gh, as `bin/shims/gh` runs it: a read on the owner's login or the App's, and a write on the login
    /// `acts.toml` names for it: a merge on the owner's where it names none, every other on the App's.
    #[command(disable_help_flag = true)]
    Gh {
        /// gh's arguments.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

impl GhAppArgs {
    /// Answers the call with the App `build`'s `app.toml` names, git's request read from standard input: exit 0,
    /// or 1 with `gh-app: <why>` on standard error, as `bin/gh-app` answers.
    fn run(self, company: &Company<'_>) -> ExitCode {
        let (env, build) = (company.env(), company.build());
        let answered = match self {
            GhAppArgs::GitCredential { operation } => {
                Self::credential(&operation, company)
            }
            GhAppArgs::Gh { args } => {
                return RealGh {
                    args,
                    company,
                    env,
                    build,
                    linted: OnceCell::new(),
                    kept: OnceCell::new(),
                }
                .run();
            }
        };
        match answered {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                // Standard error may be closed; the exit code still says the call failed.
                writeln!(io::stderr(), "gh-app: {e}").ok();
                ExitCode::FAILURE
            }
        }
    }

    /// Answers git's helper call. A push to a repository strangers read gets a login only from a clone that searches
    /// it: `git push` runs no hook, and says nothing, where its settings name none.
    fn credential(operation: &Operation, company: &Company<'_>) -> Result<(), Refusal> {
        let build = company.build();
        let mut request = String::new();
        io::stdin()
            .read_to_string(&mut request)
            .map_err(|e| Refusal::new(format!("git's request: {e}")))?;
        if *operation == Operation::Get {
            let search = PushSearch::of(build)?;
            let cwd = env::current_dir()
                .map_err(|e| Refusal::new(format!("this process's folder: {e}")))?;
            search.check(&request, &cwd, company.env())?;
        }
        Ok(operation.answer(
            &company.app(),
            &Acts::installed(build),
            &request,
            &mut io::stdout(),
        )?)
    }
}

/// The program of `co` that opens a pull request itself, which has no author to ask. It is counted among the open ones all
/// the same.
pub const OPENS: CoCommand = CoCommand(&["page", "live"]);

/// A command of `co`, by its words.
#[derive(Clone, Copy, Debug)]
pub struct CoCommand(pub &'static [&'static str]);

impl CoCommand {
    /// Whether it started the first of `chain`, a process and its ancestors: its parent is this command, run by the same
    /// executable. The kernel names both, so no argument or variable of a call says it.
    pub fn started(self, chain: &[Proc]) -> bool {
        let [own, parent, ..] = chain else {
            return false
        };
        let words = parent
            .argv
            .iter()
            .skip(1)
            .map(String::as_str)
            .take(self.0.len());
        !own.exe.is_empty() && parent.exe == own.exe && words.eq(self.0.iter().copied())
    }
}

/// How long git may take to name the files a branch changes.
const CHANGED: Duration = Duration::from_secs(10);

/// How long the daemon may take to judge a pull request: it may have to ask GitHub first.
const JUDGED: Duration = Duration::from_secs(30);

/// What becomes of a call before gh starts here.
enum ByDaemon {
    /// The daemon's gh ran.
    Shown(Shown),
    /// Nothing runs, and why.
    Not(String),
    /// gh runs in this process.
    Own,
}

/// A call of the real gh.
struct RealGh<'a> {
    /// gh's arguments.
    args: Vec<String>,
    /// The company of the caller.
    company: &'a Company<'a>,
    /// Its environment.
    env: &'a Env,
    /// The company's `build/`.
    build: &'a Build,
    /// What the lints say of the request that the call opens, once they were asked.
    linted: OnceCell<Option<Linted>>,
    /// The same of the checks that its repository keeps.
    kept: OnceCell<Option<Kept>>,
}

impl RealGh<'_> {
    /// Runs it in place of this process, from this folder, once what is wrong with the
    /// text it writes stands on standard
    /// error; returns once the daemon ran it, or when it could not, with `gh-app: <why>` there.
    fn run(&self) -> ExitCode {
        let ran = match env::current_dir() {
            Err(e) => Err(format!("this process's folder cannot be read: {e}")),
            Ok(cwd) => match (self.env.which_real("gh", &cwd), cwd.to_str()) {
                (None, _) => Err("no gh on PATH besides its shim".to_owned()),
                (_, None) => Err(format!("{} is no UTF-8 path", cwd.display())),
                (Some(real), Some(folder)) => {
                    self.exec(&real.display().to_string(), folder)
                }
            },
        };
        let why = match ran {
            Ok(code) => return code,
            Err(why) => why,
        };
        // Standard error may be closed; the exit code still says the call failed.
        writeln!(io::stderr(), "gh-app: {why}").ok();
        ExitCode::FAILURE
    }

    /// Runs `real` from the folder `cwd` in place of this process, as [`RealGh::run`] says; returns only why it
    /// could not, or gh's exit code where the daemon ran it.
    fn exec(&self, real: &str, cwd: &str) -> Result<ExitCode, String> {
        // gh finds its settings and its login under HOME, which a command can set for itself.
        let home = match Home::of_user() {
            Ok(home) => home,
            Err(e) => return Err(format!("this user's home folder: {e}")),
        };
        let public = match Public::of(self.build, &home) {
            Ok(public) => public,
            Err(e) => {
                return Err(format!(
                    "the public repositories, in build/company.toml: {e}"
                ))
            }
        };
        let mut env = self.env.clone();
        env.0.insert("HOME".into(), home.path().into());
        let acts = Acts::installed(self.build);
        let shim = Shim {
            real,
            env: &env,
            cwd,
            public: public.as_ref(),
            acts: &acts,
        };
        let Advice {
            lines,
            text,
            mut input,
        } = match shim.advice(&self.args, &mut io::stdin(), |args| {
            match self.asked(&OwnersRead::of(args, &shim).ok()?) {
                Ok(Answered::Shown(shown)) => Some(shown),
                // A look at a login is not worth a wait for a place.
                Ok(Answered::Full) | Err(_) => None,
            }
        }) {
            Ok(advice) => advice,
            Err(e) => return Err(format!("standard input could not be kept for gh: {e}")),
        };
        if self.company.session().is_ok() {
            let has_author = !OPENS.started(&Pid::own().ancestors());
            let (approving, kept) = shim
                .approving(&self.args, input, &mut io::stdin())
                .map_err(|e| e.to_string())?;
            if let Some(approving) = approving.filter(|_| has_author) {
                self.may_approve(&approving)
                    .map_err(|why| why.to_string())?;
            }
            let (opening, kept) = match shim.opening(&self.args, kept, &mut io::stdin()) {
                Ok(opening) => opening,
                Err(e) => return Err(e.to_string()),
            };
            input = kept;
            if let Some(opening) = opening {
                let text = text.unwrap_or_default();
                let unasked = has_author.then(|| self.stays_draft(&opening)).flatten();
                if let Some(why) = unasked.or_else(|| self.goes_into(&opening, &text)) {
                    return Err(why);
                }
            }
        }
        for line in lines {
            // Standard error may be closed; gh still runs.
            writeln!(io::stderr(), "gh-app: {line}").ok();
        }
        match self.by_daemon(&shim) {
            ByDaemon::Shown(shown) => {
                // Who reads this output may have closed it, as `head` does; the exit code is gh's all the same.
                io::stdout().write_all(shown.out.as_bytes()).ok();
                io::stderr().write_all(shown.err.as_bytes()).ok();
                Ok(ExitCode::from(shown.code))
            }
            ByDaemon::Not(why) => Err(why),
            ByDaemon::Own => {
                self.note_start(&shim);
                let app = handed::ByDaemon {
                    call: shim.asked(&self.args),
                    ..self.company.app()
                };
                Err(shim
                    .exec_gh(&self.args, input, &mut io::stdin(), &app)
                    .to_string())
            }
        }
    }

    /// Notes a call that starts a workflow for the hook of the conversation that made it. gh starts all the same where that
    /// fails: it is logged.
    fn note_start(&self, shim: &Shim<'_>) {
        // An error here is one that gh's own start tells.
        let Ok(Expanded::Args(args)) = shim.expand_gh(&self.args) else {
            return;
        };
        if !GhCall::of(&args).is_ok_and(GhCall::starts_workflow) {
            return;
        }
        let session = Session::from_env(self.company.env(), None).ok();
        let conversation = session.and_then(|session| session.claude?.parse().ok());
        // The hook looks under the home that its session has, whatever home gh runs with.
        if let (Some(conversation), Ok(home)) = (conversation, Home::of_env())
            && let Err(error) = Lines::of(&home).note_start(&conversation)
        {
            tracing::warn!(%error, "gh-app: that this call starts a workflow is not noted");
        }
    }

    /// What the daemon answers to a read on the owner's login. One that it doesn't run, gh runs in this process; where no
    /// daemon answers, gh does so as long as the login is open to it: the App sees such a read in part alone.
    fn by_daemon(&self, shim: &Shim<'_>) -> ByDaemon {
        // An error here is one that gh's own start tells.
        let Ok(Some(read)) = shim.owners_read(&self.args) else {
            return ByDaemon::Own;
        };
        let read = match read {
            Ok(read) => read,
            // gh reads it here, with the App's token where the owner's login is closed.
            Err(why) => {
                if shim.env.login_closed() {
                    // Standard error may be closed; gh still runs.
                    writeln!(io::stderr(), "gh-app: {why}, so the App reads").ok();
                }
                return ByDaemon::Own;
            }
        };
        loop {
            match self.asked(&read) {
                Ok(Answered::Shown(shown)) => return ByDaemon::Shown(shown),
                // It waits here, as each wait in the daemon would hold a connection that others need.
                Ok(Answered::Full) => SystemClock.sleep(PLACE),
                Err(why) if shim.env.login_closed() => return ByDaemon::Not(why),
                Err(why) => {
                    tracing::debug!(%why, "gh-app: gh reads in this process");
                    return ByDaemon::Own;
                }
            }
        }
    }

    /// The daemon's answer to `read`, or why it gave none.
    fn asked(&self, read: &OwnersRead) -> Result<Answered, String> {
        let daemon = self.company.socket().map_err(|why| why.to_string())?;
        ask::<ReadRoute>(daemon, read, ANSWER).map_err(|why| why.to_string())
    }

    /// Refuses a member's call that approves a pull request where it is not theirs to approve, and where the call does not
    /// tell which one it is.
    fn may_approve(&self, approving: &Approving) -> Result<(), Refusal> {
        let Approving::Of(pr) = approving else {
            return Err(Refusal::new(
                "nothing is approved: this call does not tell which pull request it approves. `gh pr review <link> \
                 --approve` does",
            ));
        };
        let github = self.company.github()?;
        Ok(self.company.reviewing()?.may_approve(&github, pr)?)
    }

    /// Why a member's call that opens a pull request to its reviewers does not run: its author has questions to answer
    /// first. One in a repository where the caller has no open task runs; so does one for which the questions do not
    /// read, which standard error says.
    fn stays_draft(&self, opening: &Opening) -> Option<String> {
        self.unasked(opening).unwrap_or_else(|why| {
            // Standard error may be closed; gh still runs.
            writeln!(
                io::stderr(),
                "gh-app: the author's questions were not looked at: {why}"
            )
            .ok();
            None
        })
    }

    /// Why a member's call that opens a pull request with `text` does not run: it has a place that a lint
    /// refuses, or its repository has as many ready as it may have, and it goes into the nearest one. Where that does not
    /// read, one that may bring a draft more waits, and any other runs, which standard error says.
    fn goes_into(&self, opening: &Opening, text: &str) -> Option<String> {
        self.crowded(opening, text).unwrap_or_else(|why| {
            if opening.kind.may_draft() {
                return Some(format!(
                    "no draft is opened: how many there are was not read: {why}. Send the command again once they can be \
                     counted"
                ));
            }
            // Standard error may be closed; gh still runs.
            writeln!(
                io::stderr(),
                "gh-app: the other open requests were not looked at: {why}"
            )
            .ok();
            None
        })
    }

    /// The same for `opening`: drafts are counted in every repository, ready ones where the main branch is watched or the
    /// caller works on a task.
    fn crowded(&self, opening: &Opening, text: &str) -> Result<Option<String>, Refusal> {
        let named = opening.repo.as_deref().map(str::parse::<Repo>);
        let repo = match named {
            Some(Ok(repo)) => repo,
            _ if opening.kind.may_draft() => {
                return Err(Refusal::new("the call names no repository of GitHub"));
            }
            _ => return Ok(None),
        };
        let co = self.company.looking()?;
        if !opening.kind.may_draft() {
            let rows = MainRow::all(self.build)?;
            let watched = rows.iter().any(|row| row.repo == repo);
            if !watched && !co.works_in(&repo)? {
                return Ok(None);
            }
        }
        let cwd = env::current_dir()
            .map_err(|e| Refusal::new(format!("this process's folder: {e}")))?;
        let mut unbuilt = None;
        let mut text = text.to_owned();
        let mut draft = opening.kind == OpeningKind::Drafted;
        let (own, tip, changed) = match &opening.kind {
            OpeningKind::Ready(named) => {
                let own = self.opened(
                    &self.company.github()?,
                    opening,
                    named.as_deref(),
                    &cwd,
                )?;
                let queue = Queue::of(self.company)?;
                let pushes = queue.runs.pushing_to(&repo, &own.head_branch)?;
                if let Some(push) = pushes.first() {
                    let (pr, id) = (&own.reference, push.entry.id);
                    return Ok(Some(format!(
                        "{pr} stays a draft: run {id} of {owner} still checks a push to its branch. A message tells {owner} \
                         its end: run `gh pr ready {pr}` again then",
                        owner = push.entry.what.owner
                    )));
                }
                let rules = self.company.lint_rules()?;
                let linted = self.linted(&own);
                let passed = co.lints_passed(&own.reference, &own.head_sha)?;
                let stop = linted.and_then(|linted| linted.stops(&rules, &passed));
                let stop = match stop {
                    None | Some(Gap::NotYet(_)) => {
                        let kept = self.kept(&own)?;
                        let of = self.company.kept_rules()?;
                        let of = of.of_repo(&repo);
                        let by_kept = kept.zip(of).and_then(|(kept, of)| kept.stops(of));
                        // What its author mends is told first.
                        by_kept
                            .filter(|gap| stop.is_none() || matches!(gap, Gap::Author(_)))
                            .or(stop)
                    }
                    stop => stop,
                };
                let pr = &own.reference;
                match &stop {
                    None => {}
                    Some(Gap::NotYet(why)) => {
                        // From this ask on, its build goes before those that nobody asked for.
                        let wait = self.company.turn(&own);
                        unbuilt = Some(format!("{pr} stays a draft: {why}; {wait}"));
                    }
                    Some(gap @ Gap::Author(_)) => {
                        return Ok(Some(format!("{pr} stays a draft: {}", gap.told(pr))));
                    }
                    Some(gap @ (Gap::Base(_) | Gap::Tool(_))) => {
                        return Ok(Some(format!(
                            "{pr} stays a draft: {}\nThen run `gh pr ready {pr}` again.",
                            gap.told(pr)
                        )));
                    }
                }
                let tip = Tip {
                    branch: own.head_branch,
                    head: own.head_sha,
                };
                (Some(own.reference), Some(tip), Changed::default())
            }
            OpeningKind::BackToDraft(named) => {
                let github = self.company.github()?;
                let own = self.opened(&github, opening, named.as_deref(), &cwd)?;
                let back = NewDraft::Back(own.reference);
                return Ok(ask::<NoDraftRoute>(self.company.daemon()?, &back, JUDGED)?);
            }
            // It is not among the open ones, so it counts as one more.
            OpeningKind::Reopened(named) => {
                let github = self.company.github()?;
                let closed = self.opened(&github, opening, Some(named), &cwd)?;
                let told = github.issue_text(&closed.reference)?;
                text = told.body.unwrap_or_default();
                draft = closed.draft;
                let tip = Tip {
                    branch: closed.head_branch,
                    head: closed.head_sha,
                };
                (None, Some(tip), Changed::default())
            }
            // It stands on a branch that GitHub makes, so the folder tells nothing of it.
            OpeningKind::Reverted { draft: as_draft } => {
                draft = *as_draft;
                (None, None, Changed::default())
            }
            OpeningKind::Created | OpeningKind::Drafted | OpeningKind::Api => {
                let of_folder = self
                    .tip(&cwd)
                    .and_then(|tip| Ok((tip, self.changed(&cwd, &repo)?)));
                let (tip, changed) = of_folder.unwrap_or_else(|why| {
                    // Standard error may be closed; the open requests are counted all the same.
                    writeln!(
                        io::stderr(),
                        "gh-app: the branch of this folder was not looked at: {why}"
                    )
                    .ok();
                    (None, Changed::default())
                });
                (None, tip, changed)
            }
        };
        let Changed { files, lines } = changed;
        let change = CrowdAsk {
            repo,
            own,
            files,
            lines,
            text,
            tip,
            draft,
            unbuilt: unbuilt.is_some(),
        };
        let crowded = ask::<CrowdRoute>(self.company.daemon()?, &change, JUDGED);
        // What is not built stays a draft, also by a daemon that knows no such change or does not answer.
        match unbuilt {
            Some(unbuilt) => Ok(Some(match crowded {
                Ok(Some(line)) => format!("{unbuilt}. {line}"),
                Ok(None) | Err(_) => {
                    format!("{unbuilt}. Send the command again once it is built")
                }
            })),
            None => Ok(crowded?),
        }
    }

    /// The pull request that `opening` puts before its reviewers: the one `named`, else that of the branch the folder
    /// `cwd` stands on.
    fn opened(
        &self,
        github: &impl GitHub,
        opening: &Opening,
        named: Option<&str>,
        cwd: &Path,
    ) -> Result<PullRequest, Refusal> {
        let named = match named {
            Some(named) => named.to_owned(),
            None => {
                let tip = self.tip(cwd)?;
                tip.ok_or_else(|| Refusal::new("the folder is on no branch"))?
                    .branch
            }
        };
        let repo = opening.repo.as_ref().map(|repo| repo.parse()).transpose()?;
        Ok(github.pull_request(Some(&named), repo.as_ref(), cwd)?)
    }

    /// What the commits of the folder `cwd` change since they left the default branch of `repo`, its origin.
    fn changed(&self, cwd: &Path, repo: &Repo) -> Result<Changed, Refusal> {
        let clone = GitDir::of(cwd).ok_or_else(|| {
            Refusal::new(format!("{} is no checkout of git", cwd.display()))
        })?;
        let github = self.company.github()?;
        let found = FoundRepo::asked(repo, &clone, &github);
        let since = Changed::since(&found.map_err(Refusal::of)?.main.name);
        let args = [&Changed::ARGS[..], &[&since]].concat();
        Ok(Changed::from(self.git(cwd, &args)?.as_str()))
    }

    /// The branch that the folder `cwd` stands on, with its commit; none where it stands on none.
    fn tip(&self, cwd: &Path) -> Result<Option<Tip>, Refusal> {
        let lines =
            self.git_lines(cwd, &["rev-parse", "HEAD", "--abbrev-ref", "HEAD"])?;
        let [head, branch] = lines.as_slice() else {
            return Ok(None);
        };
        let head = head.parse().map_err(Refusal::of)?;
        Ok((branch != "HEAD").then(|| Tip {
            branch: branch.clone(),
            head,
        }))
    }

    /// The lines that git answers `args` with in the folder `cwd`.
    fn git_lines(&self, cwd: &Path, args: &[&str]) -> Result<Vec<String>, Refusal> {
        let told = self.git(cwd, args)?;
        Ok(told.lines().map(str::to_owned).collect())
    }

    fn git(&self, cwd: &Path, args: &[&str]) -> Result<String, Refusal> {
        let git = self
            .env
            .which_real("git", cwd)
            .ok_or_else(|| Refusal::new("no git on PATH besides its shim"))?;
        let argv = iter::once(git.display().to_string())
            .chain(args.iter().map(|&arg| arg.to_owned()));
        let done = System::default()
            .run(&Run::new(argv, CHANGED).cwd(cwd))?
            .checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }

    /// What the lints say of `pr`; none where they don't read it, or the daemon does not tell, which standard error says.
    fn linted(&self, pr: &PullRequest) -> Option<&Linted> {
        let linted = self.linted.get_or_init(|| {
            self.company.linted(pr).unwrap_or_else(|why| {
                // Standard error may be closed; gh still runs.
                writeln!(io::stderr(), "gh-app: the lints did not look at it: {why}")
                    .ok();
                None
            })
        });
        linted.as_ref()
    }

    /// What the checks that its repository keeps say of `pr`; none where it keeps none.
    fn kept(&self, pr: &PullRequest) -> Result<Option<&Kept>, Refusal> {
        if self.kept.get().is_none() {
            let kept = self.company.kept(pr)?;
            self.kept.set(kept).ok();
        }
        Ok(self.kept.get().and_then(Option::as_ref))
    }

    /// The same for `opening`, of a member's call. One through the API runs for no member: it tells neither whether it
    /// brings a draft nor, by GraphQL, in which repository.
    fn unasked(&self, opening: &Opening) -> Result<Option<String>, Refusal> {
        if opening.kind == OpeningKind::Api {
            return Ok(Some(
                "nothing is sent: a pull request is opened by `gh pr create --draft` and `gh pr ready <link>`, which ask \
                 its author the questions on it first, and opened again by `gh pr reopen <link>`. `gh pr ready --undo <link>` \
                 makes it a draft again, and `gh pr revert --draft <link>` opens one that takes it back. Each counts the open \
                 ones"
                    .to_owned(),
            ));
        }
        let co = self.company.looking()?;
        let Ok(repo) = opening.repo.as_deref().map(str::parse::<Repo>).transpose() else {
            return Ok(None);
        };
        let Some(task) = co.asked_in(repo.as_ref())? else {
            return Ok(None);
        };
        match &opening.kind {
            OpeningKind::Created | OpeningKind::Reverted { draft: false } => {
                Ok(Some(format!(
                    "nothing is opened: a pull request starts as a draft, and its author answers the questions on it before \
                 anybody reviews it. Add `--draft`; then `co pr link {task} <link> --row <row>` asks them, and `gh pr \
                 ready <link>` opens it once they are answered"
                )))
            }
            OpeningKind::Api
            | OpeningKind::Drafted
            | OpeningKind::Reverted { draft: true }
            | OpeningKind::BackToDraft(_)
            | OpeningKind::Reopened(_) => Ok(None),
            OpeningKind::Ready(named) => {
                let cwd = env::current_dir()
                    .map_err(|e| Refusal::new(format!("this process's folder: {e}")))?;
                let github = self.company.github()?;
                let pr = self.opened(&github, opening, named.as_deref(), &cwd)?;
                let linted = match self.company.lint_rules()?.ask() {
                    true => self.linted(&pr),
                    false => None,
                };
                let followed = InClone::at(self.company, &cwd);
                let callers: &dyn Callers =
                    followed.as_ref().map_or(&NoCallers, |clone| clone);
                let kept = self.kept(&pr)?;
                let checks = CodeChecks { linted, kept };
                let why = co.stays_draft(&github, &pr, callers, checks)?;
                Ok(why.map(|why| format!("{} stays a draft: {why}", pr.reference)))
            }
        }
    }
}
