//! co's git settings, the ones `.claude/settings.json` gives every session, and how a session's variables differ from
//! them.

use std::collections::BTreeMap;
use std::ffi::OsString;

use co_command::git::{Difference, GitSettings};
use co_core::Env;
use co_core::company::{CHECKOUT, PROGRAM_REPOSITORY};

/// A session's git variables.
trait Session {
    /// The session's environment: these variables, and `others` beside them.
    fn with(self, others: &[(&str, &str)]) -> Env;
}

impl Session for BTreeMap<String, String> {
    fn with(self, others: &[(&str, &str)]) -> Env {
        let others = others.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned()));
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
    assert_eq!(at("GIT_CONFIG_COUNT"), Some("9"));
    assert_eq!(at("GIT_CONFIG_KEY_0"), Some("credential.helper"));
    assert_eq!(at("GIT_CONFIG_VALUE_0"), Some(""), "no helper but the App's");
    assert_eq!(
        at("GIT_CONFIG_VALUE_1"),
        Some(format!("!\"$HOME/{CHECKOUT}/bin/gh-app\" git-credential").as_str())
    );
    assert_eq!(at("GIT_CONFIG_KEY_5"), Some("protocol.ssh.allow"));
    assert_eq!(env.len(), 2 + 2 * 9);
}

#[test]
fn a_clone_of_the_program_s_repository_includes_its_own_settings() {
    let env = GitSettings::SESSION.env();
    for (n, address) in [
        (6, format!("**/{PROGRAM_REPOSITORY}")),
        (7, format!("**/{PROGRAM_REPOSITORY}.git")),
        (8, format!("git@github.com:{PROGRAM_REPOSITORY}*")),
    ] {
        assert_eq!(
            env[&format!("GIT_CONFIG_KEY_{n}")],
            format!("includeIf.hasconfig:remote.*.url:{address}.path")
        );
        assert_eq!(
            env[&format!("GIT_CONFIG_VALUE_{n}")],
            format!("~/{CHECKOUT}/build/git-hooks/program/config")
        );
    }
}

#[test]
fn a_session_given_the_settings_differs_in_nothing_whatever_else_it_holds() {
    let given = GitSettings::SESSION.env().with(&[("GIT_PAGER", "cat"), ("HOME", "/h")]);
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
