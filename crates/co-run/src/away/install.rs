//! Brings the program of this version to the other machine, which builds it from the files of its commit.

use std::{
    path::Path,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    Sha,
};

use super::{
    Away,
    Held,
    Machine,
    Stays,
    git::DEADLINE,
    machine::MEMORY,
};
use crate::lent::LentRepo;

/// What the other machine does to have it: the words of its shell.
const INSTALL: &str = include_str!("../../../../server/install.sh");
/// How long that may take: the build there ends after 30 minutes, and another one may come before it.
const INSTALLS: Duration = Duration::from_secs(65 * 60);
/// The code by which ssh says that the call was lost.
const NO_CALL: i32 = 255;
/// How many of its last lines tell why it failed, and how many signs of them.
const TOLD: (usize, usize) = (3, 400);

/// The program of a version on its way there.
pub struct Install<'a> {
    /// What may leave for that machine.
    pub away: Away<'a>,
    /// The commit that the program is built from, in a repository on this machine.
    pub of: Held<'a>,
}

impl Install<'_> {
    /// The call that has the machine of `folder` build the program of `co`.
    pub fn call(folder: &Path, co: &Sha) -> Result<Vec<String>, Stays> {
        let script = shlex::try_quote(INSTALL);
        let script = script.map_err(|error| Stays::here(error.to_string()))?;
        // Within a limit of its own, so that a build that takes too much ends alone.
        let words = format!(
            "XDG_RUNTIME_DIR=/run/user/$(id -u) exec systemd-run --user --scope --quiet -p MemoryMax={MEMORY}% -p MemorySwapMax=0 \
             -p OOMPolicy=continue bash -c {script} install {co} 2>&1"
        );
        Machine::ssh(folder, words)
    }

    /// Has it built there by `call`, and answers once it stands. One that is there already is not built again.
    pub fn goes(&self, call: &[String]) -> Result<(), Stays> {
        let tree = self.away.clears(&self.of)?;
        let repo = LentRepo::empty(self.away.runner, DEADLINE).map_err(Stays::unread)?;
        let objects = repo.objects_of(self.of.git_dir).map_err(Stays::unread)?;
        let objects = objects.ok_or_else(|| Stays::unread("it is not there"))?;
        let packs = ["archive", "--format=tar", tree.as_str()];
        let files = repo.borrows(&objects).git(&packs);
        let files = files
            .and_then(|done| done.checked())
            .map_err(Stays::unread)?;
        let env = [("PATH", "/usr/bin:/bin"), ("HOME", "/var/empty")];
        let env = Env(env.map(|(name, value)| (name.into(), value.into())).into());
        let call = Command::new(call.iter().cloned(), INSTALLS)
            .env(env)
            .input(files.stdout);
        let done = self.away.runner.run(&call).map_err(|error| {
            Stays::Shut(format!(
                "the other machine did not build this version: {error}"
            ))
        })?;
        match done.code {
            Some(0) => Ok(()),
            Some(NO_CALL) | None => Err(Stays::Shut(
                "the other machine is closed or silent".to_owned(),
            )),
            Some(_) => Err(Stays::Here(format!(
                "the other machine did not build this version: {}",
                Stays::last_of(&String::from_utf8_lossy(&done.stdout), TOLD)
            ))),
        }
    }
}
