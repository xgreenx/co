//! `co git`: the real git, run in place of this process with the words of a call that the shim did not judge itself. The
//! files that a commit takes are formatted first, and the commit that a push sends is checked first.

use std::{
    env,
    ffi::OsString,
    io::{
        self,
        Write as _,
    },
    process::ExitCode,
};

use clap::Args;
use co_command::git::{
    GitCall,
    GitShim,
};
use co_core::Refusal;
use co_run::Lanes;

use super::{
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

impl GitArgs {
    /// Runs git in place of this process; returns only where the call is refused or git does not start.
    pub(crate) fn run(self, company: &Company<'_>) -> Result<ExitCode, Refusal> {
        let cwd = env::current_dir()
            .map_err(|error| Refusal::new(format!("this process's folder: {error}")))?;
        let mut env = company.env().clone();
        // `bin/co` set the variable for this call alone: a co that git's hooks run from another checkout serves its own.
        env.0.remove(&OsString::from(CHECKOUT));
        let Some(real) = env.clone().real().which_real("git", &cwd) else {
            // Standard error may be closed; the exit code still says that git did not run.
            writeln!(io::stderr(), "co: no git on PATH besides its shim").ok();
            return Ok(ExitCode::from(NOT_FOUND));
        };
        let checkout = company.main_checkout()?;
        let git = GitShim {
            real: &real,
            env: &env,
            checkout: &checkout,
        };
        let call = git.judged(GitCall::of(self.words))?;
        if let Some(refusal) = Held::by_the_stop(company, (&call, &cwd), None)? {
            return Err(refusal);
        }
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
        let format = {
            let lanes = || Ok(Lanes::of(company.build())?);
            let home = company.records_home();
            home.and_then(|home| Format::before(git, &call, (&cwd, &home), lanes))
        };
        let said = match format {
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
