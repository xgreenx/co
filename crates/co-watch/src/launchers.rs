//! The launchers duty: loads the launcher of a harness member anew where launchd refuses to start it. launchd holds a
//! launcher to the program that it loaded it with, so one that ends once co was replaced starts no more until then.

use std::{
    collections::BTreeMap,
    fs,
    io,
    time::Duration,
};

use co_core::{
    IfThere as _,
    LaunchdJob,
    LauncherRoots,
    Loaded,
    MANAGER,
    MemberName,
    RunError,
};
use co_messages::messages::record::Wake;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    Tell,
};

/// The launchers of the harness members, looked at in turn.
pub struct Launchers {
    /// Their folders, and what asks launchd.
    pub roots: LauncherRoots,
    /// Whether the last pass noted one that the next has to load.
    pub noted: bool,
}

/// A launcher that has to be loaded anew.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unstarted {
    /// The file launchd loaded it from, which it names no more once the launcher is unloaded.
    plist: String,
    /// Whether the manager heard that it does not load.
    told: bool,
}

impl Launchers {
    /// Loads `job` from `plist`, after an unload where launchd still has it.
    fn load(
        &self,
        job: LaunchdJob<'_>,
        plist: &str,
        is_loaded: bool,
    ) -> Result<(), RunError> {
        let launchd = self.roots.launchd.as_ref();
        if is_loaded {
            job.unload(launchd)?;
        }
        LaunchdJob::load(launchd, plist)
    }

    /// The commands by which a person loads `job` from `plist`: launchd refuses to load one that it still has.
    fn by_hand(&self, job: LaunchdJob<'_>, plist: &str) -> String {
        let load = format!("`launchctl bootstrap gui/$(id -u) '{plist}'`");
        match job.loaded(self.roots.launchd.as_ref()) {
            Ok(Some(_)) => {
                format!(
                    "`launchctl bootout gui/$(id -u)/{}`, then {load}",
                    job.label
                )
            }
            Ok(None) | Err(_) => load,
        }
    }
}

impl Duty for Launchers {
    const NAME: &'static str = "launchers";
    const EVERY: Duration = Duration::from_secs(60);
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    /// Written before the launcher is unloaded, so that a pass which is cut leaves the next one its file.
    type Told = BTreeMap<MemberName, Unstarted>;
    type Error = io::Error;

    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.noted.then_some(now)
    }

    fn pass(
        &mut self,
        told: &mut BTreeMap<MemberName, Unstarted>,
        _now: Timestamp,
    ) -> io::Result<Vec<Tell>> {
        self.noted = false;
        let mut tells = Vec::new();
        for folder in fs::read_dir(&self.roots.folder)
            .if_there()?
            .into_iter()
            .flatten()
        {
            let name = folder?.file_name();
            let Some(member) = name.to_str().and_then(|name| name.parse().ok()) else {
                continue;
            };
            let label = LauncherRoots::label(&member);
            let job = LaunchdJob { label: &label };
            let loaded = match job.loaded(self.roots.launchd.as_ref()) {
                Ok(loaded) => loaded,
                Err(error) => {
                    tracing::warn!(%label, %error, "co_watch::launchers: launchd did not answer");
                    continue;
                }
            };
            let is_refused = loaded.as_ref().is_none_or(Loaded::is_refused);
            let Some(unstarted) = told.get_mut(&member).filter(|_| is_refused) else {
                told.remove(&member);
                if let Some(plist) = loaded.filter(|_| is_refused).and_then(|l| l.plist) {
                    let told_not = Unstarted { plist, told: false };
                    told.insert(member, told_not);
                    self.noted = true;
                }
                continue;
            };
            match self.load(job, &unstarted.plist, loaded.is_some()) {
                Ok(()) => {
                    tracing::info!(%label, "co_watch::launchers: loaded anew");
                    told.remove(&member);
                }
                Err(error) => {
                    tracing::warn!(%label, %error, "co_watch::launchers: not loaded");
                    if !unstarted.told {
                        unstarted.told = true;
                        let by_hand = self.by_hand(job, &unstarted.plist);
                        let text = format!(
                            "{member} does not run: launchd starts its launcher no more, and loading it anew failed: \
                             {error}. It is tried again each minute. By hand, in a terminal: {by_hand}"
                        );
                        tells.push(Tell::act(MANAGER, text, Wake::Now));
                    }
                }
            }
        }
        Ok(tells)
    }
}
