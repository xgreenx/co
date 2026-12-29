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
    NamedTests,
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
/// The most tests that run ahead of the others: a trial that none of them notices takes as much longer as they do.
const LIKELY: usize = 40;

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
        let Some(named) = NamedTests::by_files(command) else {
            return Err(Choice::picks_itself());
        };
        // The tests that the commit brings are the first to notice, and its own list alone has them all.
        let since = match Choice::since(files, company) {
            Ok(since) if !since.knows_its_own() => {
                Err("the commit has no list of its tests".to_owned())
            }
            since => since.map_err(|why| why.to_string()),
        };
        // The change's own tests are the first to notice what it loses. Where they are not known the trials run without them.
        let brought = Choice::tests_since_main(files, company).unwrap_or_default();
        let mut all = 0;
        let mut trials = Vec::new();
        let mut unlisted = None;
        for patch in patches {
            let name = patch.file_stem().unwrap_or_default().to_string_lossy();
            let of = |why: Refusal| Refusal::new(format!("the trial `{name}`: {why}"));
            let (without, changed) = files
                .patched(&patch)
                .map_err(|error| of(Refusal::of(error)))?;
            let picked = since.as_ref().map_err(String::clone).and_then(|since| {
                let asks = Asks {
                    command,
                    all: None,
                    trial: true,
                    of_commit: false,
                    since: Some(since),
                };
                Choice::made(&asks, &named, &without, company)
                    .map_err(|why| why.to_string())
            });
            let mut not_known = BTreeSet::new();
            let tests = match picked {
                Ok(Choice::Some { picked, untold, .. }) => {
                    all = picked.all();
                    not_known = untold;
                    Some(picked.names().clone())
                }
                Ok(Choice::Nothing(_)) => Some(BTreeSet::new()),
                Ok(Choice::Unasked | Choice::All(_)) => None,
                Ok(Choice::Unlisted(no_list)) => {
                    unlisted.get_or_insert(no_list.to_string());
                    None
                }
                Err(why) => {
                    unlisted.get_or_insert(why);
                    None
                }
            };
            // One that the change as it is does not run may fail without the trial too.
            let is_brought = |test: &&String| {
                test.rsplit("::")
                    .next()
                    .is_some_and(|name| brought.contains(name))
            };
            let mut likely: BTreeSet<String> = match &tests {
                Some(tests) => tests.iter().filter(is_brought).cloned().collect(),
                None => brought.clone(),
            };
            if likely.len() > LIKELY {
                likely.clear();
            }
            let trial = Trial {
                name: name.into_owned(),
                tree: without.tree,
                tests,
                untold: not_known,
                likely,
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
        if let Some(why) = &unlisted
            && named.whole_crates()
        {
            return Err(Refusal::new(format!(
                "nothing runs: {why}, so each trial runs every test that the command names. Name the test files that have to \
                 notice: `--test <file>`, once for each"
            )));
        }
        if picked.names().is_empty() && !picked.is_every() {
            let tried = picked.tried("").map(|tried| tried.to_string());
            return Ok(Choice::Nothing(format!(
                "nothing runs: no known test reaches any of them\n{}",
                tried.unwrap_or_default()
            )));
        }
        let why =
            unlisted.map(|why| format!("{why}: each trial runs until a test falls\n"));
        let said = format!(
            "{picked} run on the change as it is and for the trials\n{}",
            why.unwrap_or_default()
        );
        Ok(Choice::Some {
            picked,
            // Each trial has its own.
            untold: BTreeSet::new(),
            said,
        })
    }
}
