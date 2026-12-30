//! `co git`: the real git, run in place of this process with the words of a call that the shim did not judge itself. The
//! files that a commit takes are formatted first, and the commit that a push sends is checked first. `co git-ssh`: ssh, as
//! that git starts it.

use std::{
    env,
    ffi::OsString,
    io::{
        self,
        Write as _,
    },
    os::unix::ffi::OsStringExt as _,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use clap::Args;
use co_command::{
    ghapp::AppConfig,
    git::{
        GitCall,
        GitShim,
        Projects,
        SshCheck,
    },
};
use co_core::{
    Env,
    Refusal,
    company::places,
};

use super::{
    Quoted as _,
    format::Format,
    push_stop::Held,
};
use crate::{
    Company,
    cmd::{
        roles::CHECKOUT,
        run::push::{
            Next,
            Pushing,
        },
    },
};

/// What a shell ends with where it finds no program.
const NOT_FOUND: u8 = 127;

/// `co git -- <git's words>`.
#[derive(Debug, Args)]
pub struct GitArgs {
    /// git's words, as the shim got them.
    #[arg(last = true)]
    words: Vec<OsString>,
}

/// The git of this machine, and what a call of it runs with.
pub(crate) struct RealGit {
    real: PathBuf,
    env: Env,
    checkout: PathBuf,
    ssh: Option<SshCheck>,
}

impl RealGit {
    /// The first git on PATH from `cwd` that is no shim of the company's; none where there is none.
    pub(crate) fn of(
        company: &Company<'_>,
        cwd: &Path,
    ) -> Result<Option<RealGit>, Refusal> {
        let mut env = company.env().clone();
        // `bin/co` set the variable for this call alone: a co that git's hooks run from another checkout serves its own.
        env.0.remove(&OsString::from(CHECKOUT));
        let Some(real) = env.clone().real().which_real("git", cwd) else {
            return Ok(None);
        };
        let ssh = company.ssh_check(&real, &env)?;
        Ok(Some(RealGit {
            real,
            env,
            checkout: company.main_checkout()?,
            ssh,
        }))
    }

    pub(crate) fn shim(&self) -> GitShim<'_> {
        GitShim {
            real: &self.real,
            env: &self.env,
            checkout: &self.checkout,
            ssh: self.ssh.as_ref(),
        }
    }
}

impl GitArgs {
    /// Runs git in place of this process; returns only where the call is refused or git does not start.
    pub(crate) fn run(self, company: &Company<'_>) -> Result<ExitCode, Refusal> {
        let cwd = env::current_dir()
            .map_err(|error| Refusal::new(format!("this process's folder: {error}")))?;
        let Some(real) = RealGit::of(company, &cwd)? else {
            // Standard error may be closed; the exit code still says that git did not run.
            writeln!(io::stderr(), "co: no git on PATH besides its shim").ok();
            return Ok(ExitCode::from(NOT_FOUND));
        };
        let git = real.shim();
        let call = git.judged(GitCall::of(self.words))?;
        if let Some(refusal) = Held::by_the_stop(company, git, (&call, &cwd), None)? {
            return Err(refusal);
        }
        if let Some(refusal) = company.pushes_apart(git, (&call, &cwd))? {
            return Err(refusal);
        }
        company.pushes_strange(git, (&call, &cwd))?;
        let pushing = Pushing {
            company,
            git,
            cwd: &cwd,
        };
        let call = match pushing.checked(call)? {
            Next::Goes(call) => call,
            Next::Ends(code) => return Ok(code),
        };
        if let Some(advice) = git.advice(&call)? {
            // Standard error may be closed; git still runs.
            writeln!(io::stderr(), "co: {advice}").ok();
        }
        let said = match Format::before(company, git, &call, &cwd) {
            Ok(Some(format)) => format.run(),
            Ok(None) => Ok(None),
            Err(why) => Err(why),
        };
        if let Some(said) = said
            .unwrap_or_else(|why| Some(format!("this commit is not formatted: {why}")))
        {
            // Standard error may be closed; git still runs.
            writeln!(io::stderr(), "co: {said}").ok();
        }
        Err(git.exec(&call).into())
    }
}

/// `co git-ssh -- <ssh's words>`.
#[derive(Debug, Args)]
pub struct GitSshArgs {
    /// ssh's words, as git gives them.
    #[arg(last = true)]
    words: Vec<String>,
}

impl GitSshArgs {
    /// Runs ssh in place of this process; returns only where the call is refused or ssh does not start.
    pub(crate) fn run(self, company: &Company<'_>) -> Result<ExitCode, Refusal> {
        let env = company.env().clone().real();
        let real = env.real_tool("git", Path::new("/"));
        let checkouts = company.project_checkouts()?;
        let projects = company.projects(&real, &env, &checkouts);
        Err(projects.dial(&self.words).into())
    }
}

impl Company<'_> {
    /// The checkouts of the company's projects: its own main one, and that of each `[[repository]]`.
    fn project_checkouts(&self) -> Result<Vec<PathBuf>, Refusal> {
        let mut checkouts = vec![self.main_checkout()?];
        if !places().is_empty() {
            let home = self.records_home()?;
            checkouts.extend(places().iter().map(|place| place.folder(&home)));
        }
        checkouts.sort();
        checkouts.dedup();
        Ok(checkouts)
    }

    /// Those of `checkouts`, asked by `git`.
    fn projects<'a>(
        &self,
        git: &'a Path,
        env: &'a Env,
        checkouts: &'a [PathBuf],
    ) -> Projects<'a> {
        Projects {
            git,
            env,
            checkouts,
            app: AppConfig::named(self.build()),
        }
    }

    /// The check that git starts in place of ssh; none where no project has an ssh address as its origin.
    fn ssh_check(&self, git: &Path, env: &Env) -> Result<Option<SshCheck>, Refusal> {
        let checkouts = self.project_checkouts()?;
        if self.projects(git, env, &checkouts).origins().is_empty() {
            return Ok(None);
        }
        let program = env::current_exe()
            .map_err(|error| Refusal::new(format!("this program: {error}")))?;
        Ok(Some(SshCheck::by(OsString::from_vec(program.quoted()))))
    }
}
