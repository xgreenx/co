//! The files of a run as they go to another machine.

use std::path::Path;

use co_core::{
    Command,
    CommandRunner,
    Env,
    Sha,
};
use tempfile::TempDir;

use super::{
    Stays,
    git::DEADLINE,
};

/// The program that lays the files of a tree, those of its submodules too, into a folder. It reads the clone's objects
/// alone, so no setting of the clone starts a program.
const FILES: &str = include_str!("../../../../server/files.sh");

/// The files of a tree, packed.
pub(crate) struct Files(Vec<u8>);

impl Files {
    /// Those of `tree` in `clone`.
    pub(crate) fn of(
        clone: &Path,
        tree: &Sha,
        runner: &dyn CommandRunner,
    ) -> Result<Files, Stays> {
        let unmade = |error: &dyn std::fmt::Display| {
            Stays::Here(format!("its files are not packed: {error}"))
        };
        let folder = TempDir::new().map_err(|error| unmade(&error))?;
        let words = |path: &Path| path.to_string_lossy().into_owned();
        let lays = [
            "/bin/bash".to_owned(),
            "-c".to_owned(),
            FILES.to_owned(),
            "files.sh".to_owned(),
            words(clone),
            tree.as_str().to_owned(),
            words(folder.path()),
        ];
        let packs = ["/usr/bin/tar", "-cf", "-", "-C"]
            .map(str::to_owned)
            .into_iter()
            .chain([words(folder.path()), ".".to_owned()]);
        let ran = |argv: Vec<String>| {
            let mut env = Env::current().real().for_repo();
            // What macOS keeps beside a file stays here.
            env.0.insert("COPYFILE_DISABLE".into(), "1".into());
            let command = Command::new(argv, DEADLINE).env(env);
            let done = runner.run(&command).and_then(|done| done.checked());
            done.map_err(|error| unmade(&error))
        };
        ran(lays.into())?;
        ran(packs.collect()).map(|done| Files(done.stdout))
    }

    /// As a tar.
    pub(crate) fn tar(&self) -> &[u8] {
        &self.0
    }
}
