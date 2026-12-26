//! The main checkout moved to main: forward alone, and only to settings that the program which runs here reads as well as
//! those it has.

use std::{
    fs,
    io,
    os::unix::process::CommandExt as _,
    path::PathBuf,
    process::{
        Command as Process,
        Stdio,
    },
    sync::Arc,
};

use co_core::{
    Build,
    Env,
    Home,
    ORIGIN_MAIN,
    Refusal,
    Sha,
};
use co_github::FetchesMain as _;
use co_watch::followmain::{
    Comes,
    Followed,
    Follows,
};

use super::{
    expected::{
        Expected,
        FILE,
    },
    head::HeadCheck,
    named::{
        NewestMains,
        Own,
    },
    staff::RollCall,
};
use crate::{
    cmd::update::{
        turn::Turn,
        version::UNDER_WAY,
    },
    provenance::Provenance,
};

/// How a line of a commit's message begins that keeps the checkout from it.
const NOT_YET: &str = "Not yet:";

/// The company's main checkout.
pub struct MainCheckout<C> {
    /// The company's repository, as `owner/name`.
    pub repository: String,
    /// Its folder.
    pub folder: PathBuf,
    /// The home whose skills the check knows.
    pub home: Home,
    /// What tells how a commit came to main.
    pub comes: C,
    /// Where `co version` keeps its lock.
    pub versions: PathBuf,
    /// The staff whose members the settings may name.
    pub staff: Arc<dyn RollCall + Send + Sync>,
    /// What holds the files that the settings may name.
    pub mains: NewestMains,
}

impl<C: Comes> Follows for MainCheckout<C> {
    fn follow(&self) -> Result<Followed, Refusal> {
        let env = Env::current();
        let check = HeadCheck {
            repository: &self.repository,
            checkout: &self.folder,
            home: &self.home,
            env: &env,
            staff: &*self.staff,
        };
        let git = |words: &[&str]| check.git(words, None).map_err(Refusal::new);
        let held = |why: String| Ok(Followed::Held(why));
        let main = format!("+refs/heads/main:{ORIGIN_MAIN}");
        self.folder.fetches_main(|| {
            git(&["fetch", "--quiet", "--no-tags", "origin", &main]).map(drop)
        })?;
        let (here, main) = (
            git(&["rev-parse", "HEAD"])?,
            git(&["rev-parse", ORIGIN_MAIN])?,
        );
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
        let not_yet =
            git(&["log", "--format=%h %s", &format!("--grep=^{NOT_YET}"), &new])?;
        if !not_yet.is_empty() {
            return held(format!(
                "A merge says `{NOT_YET}`, so somebody pulls it by hand:\n{not_yet}"
            ));
        }
        let commits: Vec<Sha> = git(&["rev-list", "--first-parent", &new])?
            .lines()
            .map(|commit| commit.parse().map_err(Refusal::of))
            .collect::<Result<_, _>>()?;
        if let Some(otherwise) = self.comes.otherwise(&commits) {
            return held(format!(
                "What lies on main came otherwise than by a merge of the company's own:\n{otherwise}\nLook at each, then \
                 pull by hand."
            ));
        }
        // Held until the move is over, so that no version begins in between.
        let at = |e: io::Error| Refusal::new(format!("{}: {e}", self.versions.display()));
        let Some(turn) = Turn::of_a_move(&self.versions).map_err(at)? else {
            let which =
                fs::read_to_string(self.versions.join(UNDER_WAY)).unwrap_or_default();
            return Ok(Followed::Waits(format!(
                "`co version {}` is under way.",
                which.trim()
            )));
        };
        // Its text names no commit of main: each merge would make it another cause, which never stands at two looks.
        if let Some(faults) = check.new_between(&here, &main).map_err(Refusal::new)? {
            return held(format!(
                "`co settings check` of {}, which runs here, finds on main what the checkout has not:{faults}",
                Provenance::here()
            ));
        }
        let followed = self.forward(&env, &main);
        drop(turn);
        followed
    }

    fn astray(&self) -> Option<Vec<String>> {
        let build = Build::at(self.folder.join("build"));
        // One that does not read is told by `co settings check` as a fault, and holds the checkout back.
        let expected = build.read::<Expected>(FILE).ok();
        let mut astray = self.staff.roll().strangers(&build, expected.as_ref())?;
        astray.extend(self.mains.lacking(Own {
            repository: &self.repository,
            root: &self.folder,
        }));
        Some(astray)
    }
}

impl<C> MainCheckout<C> {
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
        Ok(Followed::Held(format!(
            "git does not move it: {}",
            why.trim()
        )))
    }
}
