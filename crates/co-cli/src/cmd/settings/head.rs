//! The settings check at a merge into the company's own repository: the tree that merging the request into a freshly
//! fetched main makes, laid in a folder of its own, is checked as `co settings check` checks a checkout.

use std::fs;
use std::path::Path;
use std::time::Duration;

use co_core::{Command, CommandRunner as _, Env, Home, ORIGIN_MAIN, Refusal, System};
use co_github::Merging;
use co_review::merge::{HeadFiles, MergeRequest};

use super::check::Found;

/// How long fetching and laying a tree may take, each step.
const LAY: Duration = Duration::from_secs(120);

/// The check of a request into the company's repository, made in the company's main checkout.
pub struct HeadCheck<'a> {
    /// The company's repository, as `owner/name`.
    pub repository: &'a str,
    /// The main checkout: its `origin` holds main and the head.
    pub checkout: &'a Path,
    /// The home whose skills the search for our names knows.
    pub home: &'a Home,
    /// What git runs with and the page the settings name is fetched with.
    pub env: &'a Env,
}

impl HeadFiles for HeadCheck<'_> {
    /// Refuses a request whose merge with main conflicts, or has a fault that main itself doesn't have; main's own
    /// faults are told. A request by the owner's yes, a revert among them, merges and has its faults told.
    fn lets(&self, request: &MergeRequest) -> Result<Option<String>, Refusal> {
        let MergeRequest { pr, sha, .. } = request;
        if !pr.repo.as_str().eq_ignore_ascii_case(self.repository) {
            return Ok(None);
        }
        let unchecked = |why: String| Refusal::new(format!("{pr} is not merged: its merge is not checked: {why}"));
        let main = self.fetched(sha.as_str()).map_err(unchecked)?;
        let tree = match Merging::of(self.checkout, &main, sha.as_str()).map_err(|e| unchecked(e.to_string()))? {
            Merging::Clean(tree) => tree,
            Merging::Conflicts { files, .. } => {
                let files = files.join(", ");
                return Err(Refusal::new(format!(
                    "{pr} is not merged: {sha} conflicts with main at {main} in {files}"
                )));
            }
        };
        let merged = self.found(&tree).map_err(unchecked)?;
        if merged.wrong().is_empty() {
            return Ok(None);
        }
        let before = self.found(&format!("{main}^{{tree}}")).map_err(unchecked)?;
        let listed = |faults: &[&str]| faults.iter().map(|fault| format!("\n- {fault}")).collect::<String>();
        let had: Vec<&str> = before.wrong().iter().map(String::as_str).collect();
        let had = listed(&had);
        let new = merged.beyond(&before);
        if new.is_empty() {
            return Ok(Some(format!(
                "`co settings check` finds at main {main}, and nothing more at the merge:{had}"
            )));
        }
        let new = listed(&new);
        if request.decision.is_some() || request.reverts.is_some() {
            return Ok(Some(format!(
                "{pr} merges by the owner's yes; `co settings check` finds at its merge with main {main}:{new}"
            )));
        }
        let had = match before.wrong().is_empty() {
            true => String::new(),
            false => format!("\nMain has these already, which stop no merge:{had}"),
        };
        Err(Refusal::new(format!(
            "{pr} is not merged: `co settings check` finds at its merge with main {main}:{new}{had}"
        )))
    }
}

impl HeadCheck<'_> {
    /// Runs git with `words` in the main checkout, `index` its index where given: what it printed.
    fn git(&self, words: &[&str], index: Option<&Path>) -> Result<String, String> {
        let mut argv = vec!["git".to_owned(), "-C".to_owned(), self.checkout.display().to_string()];
        argv.extend(words.iter().map(|word| (*word).to_owned()));
        let mut env = self.env.clone();
        if let Some(index) = index {
            env.0.insert("GIT_INDEX_FILE".into(), index.into());
        }
        let done = System::default()
            .run(&Command::new(argv, LAY).env(env))
            .map_err(|e| e.to_string())?;
        let done = done.checked().map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned())
    }

    /// Fetches main and `sha` into the main checkout: main's commit.
    fn fetched(&self, sha: &str) -> Result<String, String> {
        let main = format!("+refs/heads/main:{ORIGIN_MAIN}");
        self.git(&["fetch", "--quiet", "--no-tags", "origin", &main, sha], None)?;
        self.git(
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{ORIGIN_MAIN}^{{commit}}"),
            ],
            None,
        )
    }

    /// What `co settings check` finds in `tree`, laid by an index of its own: every file is laid, whatever a
    /// `.gitattributes` asks of an archive, and a link is laid as a file that holds its target, which leads nowhere.
    fn found(&self, tree: &str) -> Result<Found, String> {
        let folder = tempfile::tempdir().map_err(|e| e.to_string())?;
        let (index, laid) = (folder.path().join("index"), folder.path().join("tree"));
        fs::create_dir(&laid).map_err(|e| e.to_string())?;
        self.git(&["read-tree", "--end-of-options", tree], Some(&index))?;
        let prefix = format!("--prefix={}/", laid.display());
        self.git(
            &["-c", "core.symlinks=false", "checkout-index", "--all", &prefix],
            Some(&index),
        )?;
        Found::at(&laid, self.home, self.env).map_err(|e| e.to_string())
    }
}
