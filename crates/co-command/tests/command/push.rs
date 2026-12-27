//! git gets a login for a push to a repository strangers read only in a clone whose hook searches what it sends.

use std::{
    error::Error,
    ffi::OsString,
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    process::Command,
};

use co_command::{
    git::{
        GitSettings,
        PublicClones,
    },
    push::{
        PushSearch,
        Unsearched,
    },
};

use co_core::{
    Env,
    company::CHECKOUT,
};
use co_fixtures::Program as _;
use tempfile::TempDir;

type Outcome = Result<(), Box<dyn Error>>;

/// A home whose checkout holds the hooks of the public repositories' clones, and one clone under a session's settings.
struct Clone {
    home: TempDir,
    env: Env,
}

impl Clone {
    /// The clone of `repo`.
    fn of(repo: &str) -> Result<Clone, Box<dyn Error>> {
        let home = tempfile::tempdir()?;
        let mut env: Vec<(OsString, OsString)> = vec![
            ("PATH".into(), "/usr/bin:/bin".into()),
            ("HOME".into(), home.path().into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ];
        env.extend(
            GitSettings::SESSION
                .env()
                .into_iter()
                .map(|(n, v)| (n.into(), v.into())),
        );
        let clone = Clone {
            home,
            env: Env(env.into_iter().collect()),
        };
        fs::create_dir_all(clone.hooks())?;
        fs::write(clone.settings(), PublicClones.to_string())?;
        fs::write(
            clone.hooks().join("config"),
            format!("[core]\n\thooksPath = ~/{CHECKOUT}/build/git-hooks/program\n"),
        )?;
        clone
            .hooks()
            .join("pre-push")
            .script("#!/bin/sh\nexit 1\n")?;
        clone.git(&["init", "-q", "."])?;
        clone.git(&[
            "remote",
            "add",
            "origin",
            &format!("https://github.com/{repo}.git"),
        ])?;
        Ok(clone)
    }

    fn hooks(&self) -> PathBuf {
        self.home
            .path()
            .join(&*CHECKOUT)
            .join("build/git-hooks/program")
    }

    /// The file that a session's settings include.
    fn settings(&self) -> PathBuf {
        self.hooks().with_file_name("public.config")
    }

    fn git(&self, args: &[&str]) -> Outcome {
        let mut git = Command::new("git");
        git.args(args).current_dir(self.home.path());
        let done = git.env_clear().envs(&self.env.0).output()?;
        match done.status.success() {
            true => Ok(()),
            false => Err(String::from_utf8(done.stderr)?.into()),
        }
    }

    /// The answer to git's request for a login for `repo`, made here.
    fn asks(&self, repo: &str) -> Result<(), Unsearched> {
        let public = ["ada/co", "ada/co-page"].map(|repo| repo.parse().expect("a repo"));
        let search = PushSearch::new(public.into(), self.hooks());
        let request = format!("protocol=https\nhost=github.com\npath={repo}.git\n");
        search.check(&request, self.home.path(), &self.env)
    }

    /// Whether it is refused for the hooks that don't run.
    fn refuses(&self, repo: &str) -> bool {
        matches!(self.asks(repo), Err(Unsearched::OtherHooks { .. }))
    }
}

/// Breaks, each in turn: look at one of the repositories alone; or refuse a repository that strangers don't read.
#[test]
fn a_clone_of_a_public_repository_pushes_with_its_search() -> Outcome {
    for repo in ["ada/co", "Ada/Co-Page"] {
        let clone = Clone::of(repo)?;
        clone.asks(repo)?;
        fs::remove_file(clone.settings())?;
        assert!(clone.refuses(repo), "{repo}");
        clone.asks("ada/co-private")?;
    }
    Ok(())
}

/// Breaks, each in turn: take any hooks for the company's; or a file that git doesn't run for a hook.
#[test]
fn a_push_that_runs_no_search_gets_no_login() -> Outcome {
    // By its address, from another repository's clone.
    assert!(Clone::of("ada/other")?.refuses("ada/co"));

    let mut clone = Clone::of("ada/co")?;
    fs::write(clone.settings(), "[includeIf \"has")?;
    assert!(clone.refuses("ada/co"), "settings that do not read");
    fs::write(clone.settings(), PublicClones.to_string())?;
    clone.asks("ada/co")?;

    let hook = clone.hooks().join("pre-push");
    fs::set_permissions(&hook, Permissions::from_mode(0o644))?;
    assert!(clone.refuses("ada/co"), "a hook that git does not run");
    hook.script("#!/bin/sh\nexit 1\n")?;
    // As `git -c core.hooksPath=/nowhere push` hands it on.
    let given = (
        "GIT_CONFIG_PARAMETERS".into(),
        "'core.hooksPath'='/nowhere'".into(),
    );
    clone.env.0.extend([given]);
    assert!(clone.refuses("ada/co"), "other hooks");
    Ok(())
}
