//! What a member starts by hand before a push: no Clippy, and the tests that they name where the settings leave them those.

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
    /// Refuses `asked` over `files` where a push of them makes that run by itself: Clippy always, and another one where the
    /// settings leave a member the tests that they name. The manager starts any. Whoever measures, takes a line out for a
    /// trial or has tests that this machine alone answers starts all but Clippy.
    pub(crate) fn leaves_to_push(
        &self,
        asked: &AddArgs,
        files: &Files,
        lanes: &Lanes,
    ) -> Result<(), Refusal> {
        let steps = lanes.push(&files.clone, files.repo.as_ref());
        let Some(whole) = WholeRun::within(&asked.command, &steps) else {
            return Ok(());
        };
        let is_free = whole != WholeRun::Clippy && self.is_free(asked, files, lanes)?;
        let company = self.company;
        if is_free
            || files.is_apart(&asked.command)
            || Directory::managed_by(company.reader()?, company.session()?)?
            || self.stays(files, &steps, lanes)?.is_some()
        {
            return Ok(());
        }
        Err(Refusal::new(format!(
            "not queued: `git push` runs {whole} by itself, on the commit that it sends. Commit and push: that call names each \
             place that fails, and nothing is sent before it passed. {}",
            whole.by_name()
        )))
    }

    /// Whether `asked` over `files` may be a whole run of tests: the settings do not leave a member the named ones alone, or
    /// it measures, is a trial or stays on this machine.
    fn is_free(
        &self,
        asked: &AddArgs,
        files: &Files,
        lanes: &Lanes,
    ) -> Result<bool, Refusal> {
        let front = asked.front.as_deref().map(|reason| lanes.front(reason));
        let measures = front.transpose()?.is_some_and(|front| front.alone);
        let repo = files.repo.as_ref();
        let is_named_only = repo.is_some_and(|repo| lanes.names_by_hand(repo));
        Ok(!is_named_only || asked.tries() || asked.mac.is_some() || measures)
    }
}
