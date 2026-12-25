//! `shims` and `gh-app`: the gh and git shims and the GitHub App token.

use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Subcommand;
use co_command::ghapp::{App, AppConfig, GhApp, Operation};
use co_command::git::{GitSettings, PublicClones};
use co_command::push::PushSearch;
use co_command::shim::{Advice, Public, Shim};
use co_core::company::PUBLIC_REPOSITORIES;
use co_core::{Acts, Build, Env, Home, Refusal};
use co_messages::queue::QueueCheck;

use crate::cmd::env_file::EnvFile;
use crate::{Checked, Command, Context};

/// `shims` and `gh-app`: the gh and git shims and the GitHub App token.
#[derive(Debug, Subcommand)]
pub enum ShimsArgs {
    /// SessionStart: puts the checkout's bin/shims first on PATH for every Bash command of the session, or says what
    /// belongs there when it is missing, and says which git variable the session was given otherwise than co's git
    /// settings, and when the file they include for the clones of public repositories is not the one co prints. Without
    /// `app.toml` the company has no App, and neither is said.
    Shims,
    /// The GitHub App's installation tokens: GH_TOKEN for gh, and git's credential helper.
    #[command(subcommand)]
    GhApp(GhAppArgs),
}

impl Command for ShimsArgs {
    fn queue(&self) -> QueueCheck {
        match self {
            // git and gh run it on every call, and they run with no gate or refusal; a session's start runs
            // `shims` before it reads anything.
            ShimsArgs::Shims | ShimsArgs::GhApp(_) => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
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
                    && !PUBLIC_REPOSITORIES.is_empty()
                    && fs::read_to_string(&clones).ok() != Some(PublicClones.to_string())
                {
                    writeln!(
                        ctx.out,
                        "co shims: {} is not what `co hook clones` prints, so a clone of a public repository may lack its \
                         hooks and address: write it there",
                        clones.display()
                    )
                    .map_err(|e| Refusal::new(format!("shims: {e}")))?;
                }
                let checkout = Checkout::of_binary().map_err(|e| Refusal::new(format!("shims: {e}")))?;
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
                } else if let Some(env_file) = EnvFile::of(env) {
                    env_file
                        .append(&checkout.export())
                        .map_err(|e| Refusal::new(format!("shims: {}: {e}", env_file.0.display())))?;
                }
                Ok(ExitCode::SUCCESS)
            }
            ShimsArgs::GhApp(call) => Ok(call.run(ctx.company.env(), ctx.company.build())),
        }
    }
}

/// The checkout this binary lives in, as `bin/co` finds its own: the folder above its `bin`, its links resolved.
pub struct Checkout(PathBuf);

impl Checkout {
    /// The checkout of the running binary.
    pub fn of_binary() -> io::Result<Checkout> {
        let binary = env::current_exe()?.canonicalize()?;
        binary
            .parent()
            .and_then(Path::parent)
            .map(|checkout| Checkout(checkout.to_owned()))
            .ok_or_else(|| io::Error::other(format!("{} lies in no checkout's bin", binary.display())))
    }

    /// The folder of the programs that stand before the real ones on PATH.
    fn shims(&self) -> PathBuf {
        self.0.join("bin").join("shims")
    }

    /// The line that puts this checkout's `bin/shims` first on PATH, single-quoted for the shell.
    pub fn export(&self) -> Vec<u8> {
        let shims = self.shims();
        let mut line = b"export PATH='".to_vec();
        for &byte in shims.as_os_str().as_bytes() {
            match byte {
                b'\'' => line.extend_from_slice(b"'\\''"),
                byte => line.push(byte),
            }
        }
        line.extend_from_slice(b"':\"$PATH\"\n");
        line
    }
}

/// A call of `gh-app`, as `bin/gh-app` takes it.
#[derive(Debug, Subcommand)]
pub enum GhAppArgs {
    /// Print an installation token for one repository: GH_TOKEN for gh.
    Token {
        /// owner/name
        repo: String,
    },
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
    fn run(self, env: &Env, build: &Build) -> ExitCode {
        let answered = match self {
            GhAppArgs::Token { repo } => Self::answer(&GhApp::Token(repo), build, &mut io::stdin()),
            GhAppArgs::GitCredential { operation } => Self::credential(operation, env, build),
            GhAppArgs::Gh { args } => return RealGh { args, env, build }.run(),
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

    /// Answers `call` with the App `build`'s `app.toml` names.
    fn answer(call: &GhApp, build: &Build, input: &mut dyn Read) -> Result<(), Refusal> {
        let app = App::new(AppConfig::load(build).map_err(|e| Refusal::new(e.to_string()))?);
        call.answer(&app, &Acts::installed(build), input, &mut io::stdout())
            .map_err(|e| Refusal::new(e.to_string()))
    }

    /// Answers git's helper call. A push to a repository strangers read gets a login only from a clone that searches
    /// it: `git push` runs no hook, and says nothing, where its settings name none.
    fn credential(operation: Operation, env: &Env, build: &Build) -> Result<(), Refusal> {
        let mut request = String::new();
        io::stdin()
            .read_to_string(&mut request)
            .map_err(|e| Refusal::new(e.to_string()))?;
        if operation == Operation::Get {
            let search = PushSearch::of(build).map_err(|e| Refusal::new(e.to_string()))?;
            let cwd = env::current_dir().map_err(|e| Refusal::new(e.to_string()))?;
            let checked = search.check(&request, &cwd, env);
            checked.map_err(|e| Refusal::new(e.to_string()))?;
        }
        Self::answer(&GhApp::Credential(operation), build, &mut request.as_bytes())
    }
}

/// A call of the real gh.
struct RealGh<'a> {
    /// gh's arguments.
    args: Vec<String>,
    /// Its environment.
    env: &'a Env,
    /// The company's `build/`.
    build: &'a Build,
}

impl RealGh<'_> {
    /// Runs it in place of this process, from this folder, once what is wrong with the
    /// text it writes stands on standard
    /// error; returns only when it could not, with `gh-app: <why>` there.
    fn run(&self) -> ExitCode {
        let why = match env::current_dir() {
            Err(e) => format!("this process's folder cannot be read: {e}"),
            Ok(cwd) => match (self.env.which_real("gh", &cwd), cwd.to_str()) {
                (None, _) => "no gh on PATH besides its shim".to_owned(),
                (_, None) => format!("{} is no UTF-8 path", cwd.display()),
                (Some(real), Some(folder)) => self.exec(&real.display().to_string(), folder),
            },
        };
        // Standard error may be closed; the exit code still says the call failed.
        writeln!(io::stderr(), "gh-app: {why}").ok();
        ExitCode::FAILURE
    }

    /// Runs `real` from the folder `cwd` in place of this process, as [`RealGh::run`] says; returns only why it
    /// could not.
    fn exec(&self, real: &str, cwd: &str) -> String {
        let public = match Public::of(self.build) {
            Ok(public) => public,
            Err(e) => return format!("the public repositories, in build/company.toml: {e}"),
        };
        // gh finds its settings and its login under HOME, which a command can set for itself.
        let mut env = self.env.clone();
        match Home::of_user() {
            Ok(home) => env.0.insert("HOME".into(), home.path().into()),
            Err(e) => return format!("this user's home folder: {e}"),
        };
        let acts = Acts::installed(self.build);
        let shim = Shim {
            real,
            env: &env,
            cwd,
            public: public.as_ref(),
            acts: &acts,
        };
        let Advice { lines, input } = match shim.advice(&self.args, &mut io::stdin()) {
            Ok(advice) => advice,
            Err(e) => return format!("standard input could not be kept for gh: {e}"),
        };
        for line in lines {
            // Standard error may be closed; gh still runs.
            writeln!(io::stderr(), "gh-app: {line}").ok();
        }
        shim.exec_gh(&self.args, input, &mut io::stdin(), self.build)
            .to_string()
    }
}
