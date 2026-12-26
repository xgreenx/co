//! The main checkout moved to main: forward alone, and only to settings that the program which runs here reads as well as
//! those it has.

use std::fs;
use std::io;
use std::os::unix::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Command as Process, Stdio};

use co_core::{Env, Home, ORIGIN_MAIN, Refusal};
use co_sys::FileLock;
use co_watch::followmain::{Followed, Follows};

use super::head::HeadCheck;
use crate::cmd::update::version::UNDER_WAY;
use crate::provenance::Provenance;

/// How a line of a commit's message begins that keeps the checkout from it.
const NOT_YET: &str = "Not yet:";

/// The company's main checkout.
pub struct MainCheckout {
    /// The company's repository, as `owner/name`.
    pub repository: String,
    /// Its folder.
    pub folder: PathBuf,
    /// The home whose skills the check knows.
    pub home: Home,
    /// Where `co version` keeps its lock.
    pub versions: PathBuf,
}

impl Follows for MainCheckout {
    fn follow(&self) -> Result<Followed, Refusal> {
        let env = Env::current();
        let check = HeadCheck {
            repository: &self.repository,
            checkout: &self.folder,
            home: &self.home,
            env: &env,
        };
        let git = |words: &[&str]| check.git(words, None).map_err(Refusal::new);
        let held = |why: String| Ok(Followed::Held(why));
        git(&[
            "fetch",
            "--quiet",
            "--no-tags",
            "origin",
            &format!("+refs/heads/main:{ORIGIN_MAIN}"),
        ])?;
        let (here, main) = (git(&["rev-parse", "HEAD"])?, git(&["rev-parse", ORIGIN_MAIN])?);
        if here == main {
            return Ok(Followed::AtMain);
        }
        let branch = git(&["branch", "--show-current"])?;
        if branch != "main" {
            return held(format!("It is on {branch:?}, not on main."));
        }
        let own = git(&["log", "--format=%h %s", &format!("{main}..{here}")])?;
        if !own.is_empty() {
            return held(format!("It has commits that main has not:\n{own}"));
        }
        // Files that git does not know are none of its concern: git itself refuses to write over one.
        let by_hand = git(&["diff", "--name-only", "HEAD"])?;
        if !by_hand.is_empty() {
            return held(format!("Files were changed there by hand:\n{by_hand}"));
        }
        let new = format!("{here}..{main}");
        let not_yet = git(&["log", "--format=%h %s", &format!("--grep=^{NOT_YET}"), &new])?;
        if !not_yet.is_empty() {
            return held(format!(
                "A merge says `{NOT_YET}`, so somebody pulls it by hand:\n{not_yet}"
            ));
        }
        // Held until the move is over, so that no version begins in between.
        let at = |e: io::Error| Refusal::new(format!("{}: {e}", self.versions.display()));
        fs::create_dir_all(&self.versions).map_err(at)?;
        let Some(_no_version) = FileLock::try_open(&self.versions.join("lock")).map_err(at)? else {
            let which = fs::read_to_string(self.versions.join(UNDER_WAY)).unwrap_or_default();
            return held(format!("`co version {}` is under way.", which.trim()));
        };
        if let Some(faults) = check.new_between(&here, &main).map_err(Refusal::new)? {
            return held(format!(
                "`co settings check` of {}, which runs here, finds at {main} what the checkout has not:{faults}",
                Provenance::here()
            ));
        }
        self.forward(&env, &main)
    }
}

impl MainCheckout {
    /// Moves it to `main`, which its commit leads to.
    fn forward(&self, env: &Env, main: &str) -> Result<Followed, Refusal> {
        let moved = Process::new(env.real_tool("git", &self.folder))
            .args(["merge", "--ff-only", "--quiet", main])
            .current_dir(&self.folder)
            .env_clear()
            .envs(&env.0)
            .stdin(Stdio::null())
            // The hook leaves an update behind that may start the daemon anew: in a group of its own it outlives that.
            .process_group(0)
            .output()
            .map_err(|e| Refusal::new(format!("git merge: {e}")))?;
        if moved.status.success() {
            tracing::info!(%main, "the main checkout follows main");
            return Ok(Followed::AtMain);
        }
        let why = String::from_utf8_lossy(&moved.stderr);
        Ok(Followed::Held(format!("git does not move it: {}", why.trim())))
    }
}
