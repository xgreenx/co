//! co's git settings, the ones `.claude/settings.json` gives every session, and how a session's variables differ from
//! them.

use std::{
    collections::BTreeMap,
    error::Error,
    ffi::OsString,
    fs,
    path::Path,
    process::Command,
};

use co_command::git::{
    Difference,
    GitSettings,
    PublicClones,
};
use co_core::{
    Env,
    company::CHECKOUT,
};

/// A session's git variables.
trait Session {
    /// The session's environment: these variables, and `others` beside them.
    fn with(self, others: &[(&str, &str)]) -> Env;
}

impl Session for BTreeMap<String, String> {
    fn with(self, others: &[(&str, &str)]) -> Env {
        let others = others
            .iter()
            .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()));
        Env(self
            .into_iter()
            .chain(others)
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .collect())
    }
}

#[test]
fn the_settings_send_github_s_credentials_to_the_app_alone_and_refuse_ssh() {
    let env = GitSettings::SESSION.env();
    let at = |name: &str| env.get(name).map(String::as_str);
    assert_eq!(at("GIT_TERMINAL_PROMPT"), Some("0"));
    assert_eq!(at("GIT_CONFIG_COUNT"), Some("7"));
    assert_eq!(at("GIT_CONFIG_KEY_0"), Some("credential.helper"));
    assert_eq!(
        at("GIT_CONFIG_VALUE_0"),
        Some(""),
        "no helper but the App's"
    );
    assert_eq!(
        at("GIT_CONFIG_VALUE_1"),
        Some(format!("!\"$HOME/{CHECKOUT}/bin/gh-app\" git-credential").as_str())
    );
    assert_eq!(at("GIT_CONFIG_KEY_5"), Some("protocol.ssh.allow"));
    assert_eq!(env.len(), 2 + 2 * 7);
}

/// git itself reads the file, through the one setting a session has for it. Break: end a pattern in `*`, and the private
/// repository beside the public one gets the settings. GitHub takes a name in any case and with more slashes
/// than one.
#[test]
fn a_clone_of_each_public_repository_gets_the_settings_and_no_other_does()
-> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let hooks = home.path().join(&*CHECKOUT).join("build/git-hooks");
    fs::create_dir_all(hooks.join("program"))?;
    fs::write(hooks.join("public.config"), PublicClones.to_string())?;
    fs::write(hooks.join("program/config"), "[user]\n\temail = public\n")?;
    let env = GitSettings::SESSION.env();
    assert_eq!(env["GIT_CONFIG_KEY_6"], "include.path");
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(home.path())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .envs(&env)
            .output()
    };
    assert!(git(&["init", "--quiet", "clone"])?.status.success());
    let email = |address: &str| -> Result<String, Box<dyn Error>> {
        let set = git(&["-C", "clone", "config", "remote.origin.url", address])?;
        assert!(
            set.status.success(),
            "{}",
            String::from_utf8_lossy(&set.stderr)
        );
        Ok(String::from_utf8(
            git(&["-C", "clone", "config", "user.email"])?.stdout,
        )?)
    };
    for (repo, expected) in [
        ("ada/co", "public\n"),
        ("ada/co-page", "public\n"),
        ("Ada//CO", "public\n"),
        ("ada/co-private", ""),
        ("ada/other", ""),
        ("eve/co-x", ""),
    ] {
        for before in [
            "https://github.com/",
            "ssh://git@github.com/",
            "git@github.com:",
            "GitHub.com:",
        ] {
            for after in ["", ".git", "//", ".git/"] {
                let address = format!("{before}{repo}{after}");
                assert_eq!(email(&address)?, expected, "{address}");
            }
        }
    }
    Ok(())
}

/// git itself reads the file. Breaks: name the checkout alone, or its worktrees alone; or end the pattern of the checkout in a
/// slash, and git holds none for it.
#[test]
fn the_checkout_and_its_worktrees_read_the_company_s_own_file_and_no_clone_does()
-> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let checkout = home.path().join(&*CHECKOUT);
    let hooks = checkout.join("build/git-hooks");
    fs::create_dir_all(hooks.join("company"))?;
    fs::write(hooks.join("public.config"), PublicClones.to_string())?;
    fs::write(
        hooks.join("company/config"),
        "[branch]\n\tautoSetupMerge = false\n",
    )?;
    let env = GitSettings::SESSION.env();
    let git = |folder: &Path, args: &[&str]| -> Result<String, Box<dyn Error>> {
        let ran = Command::new("git")
            .args(args)
            .current_dir(folder)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .envs(&env)
            .output()?;
        Ok(String::from_utf8(ran.stdout)?)
    };
    let author = ["-c", "user.name=Ada", "-c", "user.email=ada@example.org"];
    let commit = ["commit", "--quiet", "--allow-empty", "--message=one"];
    git(&checkout, &["init", "--quiet"])?;
    git(&checkout, &[&author[..], &commit].concat())?;
    let (inside, beside) = (checkout.join("trees/a"), home.path().join("b"));
    for tree in [&inside, &beside] {
        let tree = tree.display().to_string();
        git(
            &checkout,
            &["worktree", "add", "--quiet", "--detach", &tree],
        )?;
    }
    let clones = [checkout.join("clone"), home.path().join("clone")];
    for clone in &clones {
        let clone = clone.display().to_string();
        git(&checkout, &["clone", "--quiet", ".", &clone])?;
    }
    let tracks = |folder: &Path| git(folder, &["config", "branch.autoSetupMerge"]);
    for own in [&checkout, &inside, &beside] {
        assert_eq!(tracks(own)?, "false\n", "{}", own.display());
    }
    for clone in &clones {
        assert_eq!(tracks(clone)?, "", "{}", clone.display());
    }
    Ok(())
}

#[test]
fn a_session_given_the_settings_differs_in_nothing_whatever_else_it_holds() {
    let given = GitSettings::SESSION
        .env()
        .with(&[("GIT_PAGER", "cat"), ("HOME", "/h")]);
    assert_eq!(GitSettings::SESSION.first_difference(&given), None);
}

#[test]
fn the_first_variable_by_name_that_differs_is_named_with_its_fix() {
    let mut git = GitSettings::SESSION.env();
    git.insert("GIT_TERMINAL_PROMPT".to_owned(), "1".to_owned());
    git.remove("GIT_CONFIG_KEY_5");
    let differs = GitSettings::SESSION
        .first_difference(&git.with(&[]))
        .expect("a difference");
    assert_eq!(
        differs,
        Difference {
            name: "GIT_CONFIG_KEY_5".to_owned(),
            wanted: Some("protocol.ssh.allow".to_owned()),
        }
    );
    assert_eq!(
        differs.to_string(),
        "GIT_CONFIG_KEY_5: set .claude/settings.json's env entry to \"protocol.ssh.allow\""
    );
}
