//! The daemon's `version.rehearse` route, which starts the rehearsal of a version's duties.

use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::process::Command as Process;
use std::sync::{Arc, Mutex};

use co_core::company::PROGRAM_REPOSITORY;
use co_core::daemon::Serves;
use co_core::{Refusal, Sha, Whole as _};
use co_github::{Commit, GitHub};

use super::apart::Apart as _;
use crate::cmd::update::duties::{Rehearse, RehearseRoute};
use crate::cmd::update::fetch::WORKFLOW;
use crate::cmd::update::proofs::Proofs;
use crate::cmd::update::version::Way;

/// The handler of [`RehearseRoute`]: `co update duties`, started by the daemon, since a sandbox starts in no other one and
/// a member's command may stand in its own. It names the program from the commit and starts it on GitHub's signed record
/// alone, so nobody has it run another: whoever writes in the folder of the trials could lay one there.
pub struct Rehearsals<G> {
    /// Where the program's signed record is.
    pub github: Arc<G>,
    /// The program of `co`.
    pub co: PathBuf,
    /// The main checkout.
    pub main: PathBuf,
    /// The folder that the updates build in.
    pub builds: PathBuf,
    /// The versions under rehearsal.
    pub under_way: Arc<Mutex<BTreeSet<Sha>>>,
}

impl<G: GitHub + Send + Sync> Serves for Rehearsals<G> {
    type Route = RehearseRoute;
    type Error = Refusal;

    /// Starts nothing for a version whose rehearsal is under way.
    fn serve(&self, Rehearse { version, commit }: Rehearse) -> Result<(), Refusal> {
        let program = Proofs::program(&self.builds, &commit)?;
        let source = Commit {
            repo: PROGRAM_REPOSITORY.parse()?,
            rev: commit.clone(),
        };
        self.github.built(&program, &source, WORKFLOW).map_err(Refusal::of)?;
        if !self.under_way.lock().whole().insert(commit.clone()) {
            return Ok(());
        }
        let ends = {
            let (under_way, commit) = (Arc::clone(&self.under_way), commit.clone());
            move || {
                under_way.lock().whole().remove(&commit);
            }
        };
        let started = Process::new(&self.co)
            .args(["update", "duties", &version.to_string(), commit.as_str()])
            .arg(program)
            .current_dir(&self.main)
            .start_apart(&Way::report(&self.builds, &commit), ends);
        started.map_err(|e: io::Error| {
            self.under_way.lock().whole().remove(&commit);
            Refusal::new(format!("the rehearsal of the duties did not start: {e}"))
        })
    }
}
