//! The settings check at a merge into the company's own repository: the request's head files, laid in a folder of
//! their own, are checked as `co settings check` checks a checkout.

use std::fs;
use std::path::Path;
use std::time::Duration;

use co_core::{Command, CommandRunner as _, Env, Refusal, System};
use co_review::merge::{HeadFiles, MergeRequest};

use super::SEARCH;
use super::check::Found;

/// How long fetching the head and laying its files may take.
const LAY: Duration = Duration::from_secs(120);

/// The check of a request into the company's repository, its files taken from the company's main checkout.
pub struct HeadCheck<'a> {
    /// The company's repository, as `owner/name`.
    pub repository: &'a str,
    /// The main checkout: its `origin` holds the head, and its search for our names is the one that runs, since a
    /// program of the head is not run before its merge.
    pub checkout: &'a Path,
    /// What the page the settings name is fetched with.
    pub env: &'a Env,
}

impl HeadFiles for HeadCheck<'_> {
    fn lets(&self, request: &MergeRequest) -> Result<(), Refusal> {
        let MergeRequest { pr, sha, .. } = request;
        if !pr.repo.as_str().eq_ignore_ascii_case(self.repository) {
            return Ok(());
        }
        let unchecked =
            |why: String| Refusal::new(format!("{pr} is not merged: its files at {sha} are not checked: {why}"));
        let folder = tempfile::tempdir().map_err(|e| unchecked(e.to_string()))?;
        let (archive, head) = (folder.path().join("head.tar"), folder.path().join("head"));
        fs::create_dir(&head).map_err(|e| unchecked(e.to_string()))?;
        self.lay(sha.as_str(), &archive, &head).map_err(unchecked)?;
        let found = Found::at(&head, self.env, None, &self.checkout.join(SEARCH))?;
        match found.wrong().is_empty() {
            true => Ok(()),
            false => Err(Refusal::new(format!(
                "{pr} is not merged: `co settings check` finds at {sha}:\n{found}"
            ))),
        }
    }
}

impl HeadCheck<'_> {
    /// Fetches `sha` into the main checkout and lays its files at `head`, through `archive`. A head that holds a link is
    /// not laid: a link laid in the folder would lead the check to a file the head does not hold.
    fn lay(&self, sha: &str, archive: &Path, head: &Path) -> Result<(), String> {
        let git = |words: &[&str]| -> Result<Vec<u8>, String> {
            let mut argv = vec!["git".to_owned(), "-C".to_owned(), self.checkout.display().to_string()];
            argv.extend(words.iter().map(|word| (*word).to_owned()));
            let done = System::default()
                .run(&Command::new(argv, LAY))
                .map_err(|e| e.to_string())?;
            done.checked().map(|done| done.stdout).map_err(|e| e.to_string())
        };
        git(&["fetch", "--quiet", "origin", sha])?;
        let tree = git(&["ls-tree", "-r", "-z", sha])?;
        let link = tree.split(|byte| *byte == 0).find_map(|entry| {
            let held = entry.strip_prefix(b"120000 ")?;
            held.splitn(2, |byte| *byte == b'\t').nth(1)
        });
        if let Some(path) = link {
            return Err(format!("{} is a link", String::from_utf8_lossy(path)));
        }
        git(&["archive", "--output", &archive.display().to_string(), sha])?;
        let argv = [
            "tar",
            "-xf",
            &archive.display().to_string(),
            "-C",
            &head.display().to_string(),
        ];
        let done = System::default()
            .run(&Command::new(argv.map(str::to_owned), LAY))
            .map_err(|e| e.to_string())?;
        done.checked().map(drop).map_err(|e| e.to_string())
    }
}
