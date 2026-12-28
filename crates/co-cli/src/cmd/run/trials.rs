//! `co run add --trials`: the change without each of its rules, one patch for each, tested in one run.

use std::{
    collections::BTreeSet,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::Refusal;
use co_run::{
    Files,
    PickedTests,
    Trial,
};

use super::affected::{
    Asks,
    Choice,
};
use crate::Company;

/// By this end of its name a file is a trial.
const PATCH: &str = "patch";

/// The trials that a folder holds.
pub(crate) struct Patches<'p>(pub(crate) &'p Path);

impl Patches<'_> {
    /// The files, by their names.
    fn files(&self) -> Result<Vec<PathBuf>, Refusal> {
        let unread = |error: io::Error| {
            Refusal::new(format!("--trials {}: {error}", self.0.display()))
        };
        let files = fs::read_dir(self.0).map_err(unread)?;
        let files: Result<BTreeSet<PathBuf>, Refusal> =
            files.map(|file| Ok(file.map_err(unread)?.path())).collect();
        let patches: Vec<PathBuf> = files?
            .into_iter()
            .filter(|file| file.extension().is_some_and(|end| end == PATCH))
            .collect();
        if patches.is_empty() {
            return Err(Refusal::new(format!(
                "--trials {}: no `<name>.{PATCH}` is there. For each rule of the change take it out, write `git diff > \
                 <folder>/<what the rule does>.{PATCH}`, and put it back",
                self.0.display()
            )));
        }
        Ok(patches)
    }

    /// What `command` runs for them over the commit that `files` are, those of one file behind each other, so that what is
    /// built for one serves the next.
    pub(crate) fn choice(
        &self,
        command: &[String],
        files: &Files,
        company: &Company<'_>,
    ) -> Result<Choice, Refusal> {
        if !files.is_committed()? {
            return Err(Refusal::new(
                "each trial is held against the commit of the folder, and some files are not committed: `git commit` first",
            ));
        }
        let patches = self.files()?;
        let since = Choice::since(files, company)?;
        if !since.knows_its_own() {
            return Err(Refusal::new(
                "nothing runs: the commit has no list of its tests yet, and without one those that it brings are not known, \
                 which are the first to notice. One is made for the last commit of each open pull request of ours, a draft \
                 too: push it, and add this again some minutes later",
            ));
        }
        let asks = Asks {
            command,
            all: None,
            trial: true,
            of_commit: false,
            since: Some(&since),
        };
        let mut all = 0;
        let mut trials = Vec::new();
        for patch in patches {
            let name = patch.file_stem().unwrap_or_default().to_string_lossy();
            let of = |why: Refusal| Refusal::new(format!("the trial `{name}`: {why}"));
            let (without, changed) = files
                .patched(&patch)
                .map_err(|error| of(Refusal::of(error)))?;
            let tests = match Choice::of(&asks, &without, company).map_err(of)? {
                Choice::Some(picked, _) => {
                    all = picked.all();
                    picked.names().clone()
                }
                Choice::Nothing(_) => BTreeSet::new(),
                Choice::Unlisted(what) => {
                    return Err(of(Refusal::new(format!(
                        "no test ran: {what}, and only the compiler's list of the files as the trial leaves them tells which \
                         tests that affects"
                    ))));
                }
                Choice::Unasked | Choice::All(_) => {
                    return Err(of(Refusal::new("its tests are not picked")));
                }
            };
            let trial = Trial {
                name: name.into_owned(),
                tree: without.tree,
                tests,
            };
            trials.push((changed, trial));
        }
        trials.sort_by(|(one, _), (other, _)| one.cmp(other));
        let trials = trials.into_iter().map(|(_, trial)| trial).collect();
        let Some(picked) = PickedTests::trying(trials, all) else {
            return Err(Refusal::new(
                "the trials together can affect more tests than a run is told of: share them out among two folders",
            ));
        };
        if picked.names().is_empty() {
            let tried = picked.tried("").map(|tried| tried.to_string());
            return Ok(Choice::Nothing(format!(
                "nothing runs: no known test reaches any of them\n{}",
                tried.unwrap_or_default()
            )));
        }
        let said = format!("{picked} run on the change as it is and for the trials\n");
        Ok(Choice::Some(picked, said))
    }
}
