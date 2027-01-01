//! Which callers of the daemon run the installed `co`, and who they are for its log.

use std::{
    path::Path,
    process,
    sync::Arc,
};

use co_core::{
    Pid,
    Refusal,
    daemon::Caller,
};
use co_github::Part;
use co_messages::answer::Identify;
use co_sys::Process;

/// What only the installed `co` may ask: it searches a push and a run before it asks.
#[derive(Clone)]
pub struct Installed {
    /// Which member asks, for the log.
    pub identify: Arc<dyn Identify>,
}

impl Installed {
    /// Who `caller` is, for the log, where it runs a program of the daemon's own folder. A process that outlives its
    /// session, as a run's own does, has nobody above it.
    pub fn asker(&self, caller: &Caller) -> Result<String, Refusal> {
        let folder = |pid: i32| Process(pid).file()?.parent().map(Path::to_owned);
        let (theirs, own) = (folder(caller.pid), folder(process::id().cast_signed()));
        // Looked at after the program: a pid that another process took since the connect holds another version.
        let same = Process(caller.pid).version() == Some(caller.pid_version);
        if !same || own.is_none() || theirs != own {
            return Err(Refusal::new("this goes to the installed co alone"));
        }
        Ok(match self.identify.asking(caller) {
            Ok(asking) => asking.name.to_string(),
            Err(_) => {
                let chain = Pid(caller.pid).ancestors();
                let programs = chain
                    .iter()
                    .filter_map(|above| Path::new(&above.exe).file_name()?.to_str());
                format!(
                    "no session, {}: {}",
                    caller.pid,
                    programs.collect::<Vec<_>>().join(" of ")
                )
            }
        })
    }

    /// Whom the calls of `caller` to GitHub are counted for.
    pub fn part(&self, caller: &Caller) -> Part {
        match self.identify.asking(caller) {
            Ok(asking) => Part::member(&asking.name.to_string()),
            Err(_) => Part::member("without a session"),
        }
    }
}
