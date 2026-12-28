//! What a member starts by hand before a push where the settings leave them the tests that they name.

use co_core::Refusal;
use co_run::{
    Files,
    Lanes,
    WholeRun,
};
use co_store::roster::Directory;

use super::{
    AddArgs,
    Queue,
};

impl Queue<'_, '_> {
    /// Refuses `asked` over `files` where it is a whole run that a push of them makes by itself, and the settings leave a
    /// member the tests that they name. The manager starts any, and so does whoever measures, takes a line out for a trial
    /// or has tests that this machine alone answers.
    pub(crate) fn leaves_to_push(
        &self,
        asked: &AddArgs,
        files: &Files,
        lanes: &Lanes,
    ) -> Result<(), Refusal> {
        let Some(whole) = WholeRun::of(&asked.command) else {
            return Ok(());
        };
        let is_named_only = files
            .repo
            .as_ref()
            .is_some_and(|repo| lanes.names_by_hand(repo));
        if !is_named_only
            || asked.trial
            || asked.mac.is_some() && whole != WholeRun::Clippy
            || files.is_apart(&asked.command)
        {
            return Ok(());
        }
        let measures = asked
            .front
            .as_deref()
            .map(|reason| lanes.front(reason))
            .transpose()?
            .is_some_and(|front| front.alone);
        let company = self.company;
        if measures || Directory::managed_by(company.reader()?, company.session()?)? {
            return Ok(());
        }
        let steps = lanes.push(&files.clone, files.repo.as_ref());
        let runs = steps
            .iter()
            .flatten()
            .any(|command| WholeRun::of(command) == Some(whole));
        if !runs || self.stays(files, &steps, lanes)?.is_some() {
            return Ok(());
        }
        Err(Refusal::new(format!(
            "not queued: `git push` runs {whole} by itself, on the commit that it sends. Commit and push: a message names each \
             place that fails, and nothing is sent before it passed. {}",
            whole.by_name()
        )))
    }
}
