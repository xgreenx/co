//! The settings check at a merge into the company's own repository: the tree that merging the request into a freshly
//! fetched main makes, laid in a folder of its own, is checked as `co settings check` checks a checkout.

use std::{
    fs,
    path::Path,
    time::Duration,
};

use co_core::{
    Build,
    Command,
    CommandRunner as _,
    Env,
    Home,
    LIMITS,
    NamesChange,
    PullRequestRef,
    Refusal,
    Repo,
    Sha,
    System,
    company::{
        main_fetched,
        main_ref,
        remote,
    },
};
use co_github::{
    FetchesMain as _,
    Merging,
};
use co_review::merge::{
    Files,
    HeadFiles,
    MergeRequest,
};

use super::{
    check::Found,
    expected::FILE,
    staff::{
        RollCall,
        StaffRoll,
    },
};
use crate::{
    cmd::{
        hook::shelltoml::FILE as SHELL,
        update::{
            BUILDS,
            pin::{
                PIN,
                Pin,
            },
            proofs::{
                Proofs,
                Tried,
            },
        },
    },
    provenance::Provenance,
};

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
    /// The members the settings may name, asked where a request changes the files that name them.
    pub staff: &'a dyn RollCall,
}

impl HeadFiles for HeadCheck<'_> {
    fn checks(&self, repo: &Repo) -> bool {
        repo.as_str().eq_ignore_ascii_case(self.repository)
    }

    fn lets(&self, request: &MergeRequest) -> Result<Files, Refusal> {
        self.merging(&request.pr, &request.sha)
    }
}

impl HeadCheck<'_> {
    /// What it finds at the merge of `pr` at `sha`: that it conflicts with main, or is faulty where its merge has a fault
    /// that main itself doesn't have. It tells main's own faults.
    pub(crate) fn merging(
        &self,
        pr: &PullRequestRef,
        sha: &Sha,
    ) -> Result<Files, Refusal> {
        match self.checks(&pr.repo) {
            true => self.merging_own(pr, sha),
            false => Ok(Files::Elsewhere),
        }
    }

    /// [`HeadCheck::merging`] of `pr`, a change of the company's own repository.
    pub(crate) fn merging_own(
        &self,
        pr: &impl NamesChange,
        sha: &Sha,
    ) -> Result<Files, Refusal> {
        let unchecked = |why: String| {
            Refusal::new(format!(
                "{pr} is not merged: its merge is not checked: {why}"
            ))
        };
        let main = self.fetched(sha.as_str()).map_err(unchecked)?;
        let tree = match Merging::of(self.checkout, &main, sha.as_str())
            .map_err(|e| unchecked(e.to_string()))?
        {
            Merging::Clean(tree) => tree,
            Merging::Conflicts { files, .. } => {
                let files = files.join(", ");
                return Ok(Files::Conflicts(format!(
                    "{pr} is not merged: {sha} conflicts with main at {main} in {files}"
                )));
            }
        };
        let named = self
            .git(
                &[
                    "diff",
                    "--name-only",
                    &main,
                    &tree,
                    "--",
                    &format!("build/{LIMITS}"),
                    &format!("build/{FILE}"),
                    &format!("build/{SHELL}"),
                    &format!("build/{}", Build::ROLES),
                ],
                None,
            )
            .map_err(unchecked)?;
        // Main's own names are told as the main checkout follows it.
        let staff = match named.is_empty() {
            true => StaffRoll::Unread,
            false => self.staff.roll(),
        };
        let merged = self.found(&tree, &staff).map_err(unchecked)?;
        let strangers = merged.strangers();
        if merged.wrong().is_empty() && strangers.is_empty() {
            return Ok(Files::Clean(format!(
                "`co settings check` passes at the merge with main {main}"
            )));
        }
        if merged.wrong().is_empty() {
            return Ok(Files::Pass(format!(
                "`co settings check` passes at the merge with main {main}.{strangers}"
            )));
        }
        let before = self
            .found(&format!("{main}^{{tree}}"), &staff)
            .map_err(unchecked)?;
        let had = before.listed(before.wrong());
        let laid = self
            .laid_by_version(sha.as_str(), &tree)
            .map_err(unchecked)?;
        let own: Vec<String> = laid.iter().map(|file| Found::differs(file)).collect();
        let mut new = merged.beyond(&before);
        new.retain(|fault| !own.iter().any(|own| own == fault));
        if new.is_empty() && !laid.is_empty() {
            return Ok(Files::Pass(format!(
                "`co settings check` finds nothing more at the merge than the texts that the version it names laid in its \
                 trial here: {}{had}{strangers}",
                laid.join(", ")
            )));
        }
        if new.is_empty() {
            return Ok(Files::Pass(format!(
                "`co settings check` finds at main {main}, and nothing more at the merge:{had}{strangers}"
            )));
        }
        let new = merged.listed(new);
        let had = match before.wrong().is_empty() {
            true => String::new(),
            false => format!("\nMain has these already, which stop no merge:{had}"),
        };
        Ok(Files::Faulty(format!(
            "`co settings check` of {}, which runs here, finds at the merge of {pr} with main:{new}{had}{strangers}",
            Provenance::here()
        )))
    }

    /// The files that a version of co laid in its trial on this machine, where `sha` is the very commit that this trial
    /// passed and the merge's `tree` holds them as they are there; none for any other request, whatever its pin names.
    fn laid_by_version(&self, sha: &str, tree: &str) -> Result<Vec<String>, String> {
        // A request without the pin brings no version.
        let Ok(manifest) = self.git(&["show", &format!("{sha}:{PIN}")], None) else {
            return Ok(Vec::new());
        };
        let Ok(Some(pin)) = Pin::of(&manifest) else {
            return Ok(Vec::new());
        };
        let folder = Proofs::folder_in(&self.home.work().join(BUILDS));
        let tried = Tried::of(&folder, &pin.source()).map_err(|e| e.to_string())?;
        let laid = tried
            .filter(|tried| tried.head.as_str() == sha)
            .map_or_else(Vec::new, |tried| tried.laid);
        // One that a way back took away is in neither.
        let entry = |of: &str, file: &str| self.git(&["ls-tree", of, "--", file], None);
        // Main may have changed a file since.
        for file in &laid {
            if entry(tree, file)? != entry(sha, file)? {
                return Ok(Vec::new());
            }
        }
        Ok(laid)
    }

    /// What `co settings check` finds in the tree of `to` that it does not find in that of `from`, a line each; none where
    /// it finds nothing new.
    pub(crate) fn new_between(
        &self,
        from: &str,
        to: &str,
    ) -> Result<Option<String>, String> {
        // The merge asked the staff for each name that a request brought.
        let after = self.found(&format!("{to}^{{tree}}"), &StaffRoll::Unread)?;
        if after.wrong().is_empty() {
            return Ok(None);
        }
        let new =
            after.beyond(&self.found(&format!("{from}^{{tree}}"), &StaffRoll::Unread)?);
        Ok((!new.is_empty()).then(|| after.listed(new)))
    }

    /// Runs git with `words` in the main checkout, `index` its index where given: what it printed.
    pub(crate) fn git(
        &self,
        words: &[&str],
        index: Option<&Path>,
    ) -> Result<String, String> {
        let checkout = self.checkout.display().to_string();
        let argv = ["-C", &checkout].into_iter().chain(words.iter().copied());
        let mut env = self.env.clone();
        if let Some(index) = index {
            env.0.insert("GIT_INDEX_FILE".into(), index.into());
        }
        let done = System::default()
            .run(&Command::git(argv, LAY).env(env))
            .map_err(|e| e.to_string())?;
        let done = done.checked().map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned())
    }

    /// Fetches main and `sha` into the main checkout, in a company with a remote: main's commit.
    fn fetched(&self, sha: &str) -> Result<String, String> {
        let main = main_fetched();
        let fetch = ["fetch", "--quiet", "--no-tags", "origin", &main, sha];
        if remote() {
            self.checkout
                .fetches_main(|| self.git(&fetch, None).map(drop))?;
        }
        self.git(
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{}^{{commit}}", main_ref()),
            ],
            None,
        )
    }

    /// What `co settings check` finds in `tree`, laid by an index of its own: every file is laid, whatever a
    /// `.gitattributes` asks of an archive, and a link is laid as a file that holds its target, which leads nowhere.
    fn found(&self, tree: &str, staff: &StaffRoll) -> Result<Found, String> {
        let folder = tempfile::tempdir().map_err(|e| e.to_string())?;
        let (index, laid) = (folder.path().join("index"), folder.path().join("tree"));
        fs::create_dir(&laid).map_err(|e| e.to_string())?;
        self.git(&["read-tree", "--end-of-options", tree], Some(&index))?;
        let prefix = format!("--prefix={}/", laid.display());
        self.git(
            &[
                "-c",
                "core.symlinks=false",
                "checkout-index",
                "--all",
                &prefix,
            ],
            Some(&index),
        )?;
        Found::at(&laid, self.home, self.env, staff).map_err(|e| e.to_string())
    }
}
