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
    GitCall,
    GitSettings,
    GitShim,
    Pinned,
    PublicClones,
    PushWords,
    Sent,
    SignIn,
    Would,
};
use co_core::{
    Env,
    Sha,
    company::CHECKOUT,
};
use co_fixtures::Program as _;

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

/// Breaks: take the first of `--x` and `--no-x`; read an option by its whole name alone; or take the value of another one for
/// it.
#[test]
fn the_last_of_an_option_and_its_no_counts() -> Result<(), Box<dyn Error>> {
    let push = |line: &str| {
        let words = format!("push {line} origin lights");
        PushWords::of(&GitCall::of(words.split_whitespace().map(OsString::from)))
            .ok_or("a push")
    };
    type Reads = fn(&PushWords) -> bool;
    let options: [(&str, &str, Reads); 7] = [
        ("--delete", "--no-delete", PushWords::deletes),
        ("-d", "--no-del", PushWords::deletes),
        ("--dry-run", "--no-dry-run", PushWords::is_dry),
        ("-n", "--no-dry", PushWords::is_dry),
        ("--all", "--no-branches", PushWords::is_of_every_branch),
        ("--mirr", "--no-mirror", PushWords::is_of_every_branch),
        ("-u", "--no-set-upstream", PushWords::sets_upstream),
    ];
    for (on, off, reads) in options {
        assert!(reads(&push(on)?), "{on}");
        assert!(reads(&push(&format!("{off} {on}"))?), "{off} {on}");
        assert!(!reads(&push(&format!("{on} {off}"))?), "{on} {off}");
        assert!(!reads(&push(&format!("-o {on}"))?), "-o {on}");
    }
    let unchecked = push("-o unchecked=red --no-push-option")?.unchecked;
    assert_eq!(unchecked, None);
    Ok(())
}

/// Breaks: take the shim's own setting for a sign-in, or let another one pass; read the option of a value; or take the name
/// that ssh asks for, or an `@` in a path, for a password.
#[test]
fn the_words_of_a_call_that_may_be_a_sign_in_are_found_by_their_place() {
    let found =
        |line: &str| GitCall::of(line.split_whitespace().map(OsString::from)).sign_in();
    for line in [
        "-c http.extraHeader=word push",
        "-C there -c core.hooksPath=hooks -c a.b=c push origin",
        "--config-env http.extraHeader=WORD push",
        "--config-env=http.extraHeader=WORD push",
    ] {
        assert_eq!(found(line), Some(SignIn::Setting), "{line}");
    }
    for (scheme, name) in [("https", "ada"), ("https", "ada:"), ("ssh", "ada:")] {
        for before in ["push ", "push --repo="] {
            let line = format!("{before}{scheme}://{name}@example.com/a/b lights");
            assert_eq!(found(&line), Some(SignIn::Address), "{line}");
        }
    }
    for line in [
        "-C -c push origin lights",
        "-c core.hooksPath=hooks push origin lights",
        "push ssh://git@example.com/a/b lights",
        "push https://example.com/a@b/c lights",
        "push git@example.com:a/b lights",
    ] {
        assert_eq!(found(line), None, "{line}");
    }
}

/// Break: hand the push options to the dry run too, whose remote may be gone before git writes them.
#[test]
fn what_a_push_would_do_is_asked_without_its_push_options() -> Result<(), Box<dyn Error>>
{
    let folder = tempfile::tempdir()?;
    let real = folder.path().join("git");
    real.script("#!/bin/sh\necho \"$*\"\nexit 1\n")?;
    let env = Env([("PATH".into(), "/usr/bin:/bin".into())].into());
    let git = GitShim {
        real: &real,
        env: &env,
        checkout: folder.path(),
        ssh: None,
    };
    for options in [
        "-o ci.skip",
        "-oci.skip",
        "--push-option ci.skip",
        "--push-option=ci.skip",
    ] {
        let line = format!("push -v {options} --receive-pack there origin lights");
        let call = GitCall::of(line.split_whitespace().map(OsString::from));
        let push = PushWords::of(&call).ok_or("a push")?;
        let Would::Fail(done) = git.would(&call, &push, folder.path())? else {
            return Err("it ends with 1".into());
        };
        assert_eq!(
            String::from_utf8(done.stdout)?,
            "push -v --receive-pack there --dry-run --porcelain --no-quiet -- origin lights\n",
            "{options}"
        );
    }
    Ok(())
}

/// Breaks: read `-fu` as one option; take the value of an option for the remote; hand git the reason; or send the refspecs of
/// before beside the new ones.
#[test]
fn a_push_is_read_by_its_words_and_sent_again_by_commit() -> Result<(), Box<dyn Error>> {
    let call = |line: &str| GitCall::of(line.split_whitespace().map(OsString::from));
    let push = |line: &str| PushWords::of(&call(line)).ok_or("a push");
    assert_eq!(PushWords::of(&call("commit -m push")), None);
    for line in [
        "push -fu origin lights",
        "push --force --set-upstream origin lights",
        "push --repo=origin -u -f -- origin lights",
        "push --recurse-submodules check -u origin lights",
        "push --recurse check --no-set-upstream --set-up origin lights",
        "push --repo elsewhere --no-repo -u origin lights",
    ] {
        let words = push(line)?;
        assert_eq!(words.remote, Some("origin".into()), "{line}");
        assert_eq!(words.refspecs, ["lights"], "{line}");
        assert!(words.sets_upstream() && !words.is_dry(), "{line}");
    }
    for line in [
        "push -o unchecked=red -o ci.skip origin",
        "push --push-option unchecked=red -oci.skip origin",
        "push -ounchecked=red --push-option=ci.skip origin",
    ] {
        let words = push(line)?;
        assert_eq!(words.unchecked.as_deref(), Some("red"), "{line}");
        let sent = words.for_git(call(line));
        let sent = sent.words().map(|word| word.to_string_lossy().into_owned());
        let sent: Vec<String> = sent.collect();
        assert!(
            !sent.iter().any(|word| word.contains("unchecked")),
            "{sent:?}"
        );
        assert!(sent.iter().any(|word| word.contains("ci.skip")), "{sent:?}");
        assert_eq!(words.remote, Some("origin".into()), "{line}");
    }
    let line = "-C elsewhere -c a.b=c push --force -v origin +lights";
    let (id, there): (Sha, Sha) = ("a".repeat(40).parse()?, "b".repeat(40).parse()?);
    let sent = Sent {
        over: Some("b".repeat(7)),
        from: "refs/heads/lights".to_owned(),
        to: "refs/heads/lights".to_owned(),
        commit: Some(id.clone()),
    };
    let refs = [Pinned {
        sent: &sent,
        from: id.to_string(),
        replaces: Some(there.clone()),
    }];
    let again = push(line)?.of_refs(&call(line), "origin", &refs);
    let again: Vec<String> = again
        .words()
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    let lease = format!("--force-with-lease=refs/heads/lights:{there}");
    let refspec = format!("{id}:refs/heads/lights");
    let words = [
        "-c", "a.b=c", "push", "-v", &lease, "--", "origin", &refspec,
    ];
    assert_eq!(again, words);
    Ok(())
}
